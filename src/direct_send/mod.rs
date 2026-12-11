//! Sending from the server itself ("direct delivery"), without a relay or Postfix.
//!
//! Flow: `send::deliver_remote` (`direct` mode) or the authenticated submission server (`relay` role)
//! call [`enqueue`], which creates one `direct_queue` row per destination domain. The
//! [`engine::Engine`] dispatches them: per-sender/domain limits and IP warm-up, DKIM
//! signing, MTA-STS, MX by preference (or A/AAAA if there's no MX), STARTTLS, retries with growing
//! waits for up to ~5 days and a non-delivery notice (DSN) to the sender.
//!
//! Pieces: [`net`] (DNS and network, with a test double), [`client`] (SMTP client),
//! [`dkim`], [`mta_sts`], [`limits`], [`dsn`], [`readiness`] ("Can this server send
//! mail?") and [`submission`] (587/465 with username and password for the `relay` role).

pub mod client;
pub mod dkim;
pub mod dsn;
pub mod engine;
pub mod limits;
pub mod mta_sts;
pub mod net;
pub mod readiness;
mod runtime;
pub mod submission;

use crate::{blob::BlobStore, db::Db, settings, util};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub use engine::Engine;
pub use runtime::{cli_check, render, start};

/// Keys in the `settings` table.
pub const SEND_MODE: &str = "send_mode";
pub const DIRECT_SETTINGS: &str = "direct_send";
pub const PAUSE: &str = "direct_pause";
pub const ROLE: &str = "server_role";

/// How mail goes out to the Internet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SendMode {
    /// Through a provider (Amazon SES, Cloudflare, ZeptoMail, another SMTP).
    #[default]
    Relay,
    /// This server delivers directly to the destination MX hosts.
    Direct,
}

/// Role of this installation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Full RustMail: mail, calendar, meetings…
    #[default]
    Full,
    /// Dedicated sending server for other RustMail installations.
    Relay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum IpFamily {
    /// IPv4 only (default: many VPS IPv6 addresses have no PTR and large mailbox providers reject them).
    #[default]
    Ipv4,
    Ipv6,
    Both,
}

/// Direct sending settings (Admin → Sending and receiving).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DirectSettings {
    /// EHLO name; empty = the mail server's name (`RUSTMAIL_HOSTNAME`).
    pub ehlo_name: String,
    pub ip_family: IpFamily,
    /// Optional source IP (must be on this server; with Docker it requires host networking).
    pub bind_ipv4: String,
    pub bind_ipv6: String,
    /// Public IP if automatic detection doesn't work (NAT).
    pub public_ip: String,
    /// Simultaneous connections per destination domain.
    pub per_destination: u32,
    /// Simultaneous deliveries in total.
    pub concurrency: u32,
    /// Recipients per hour and per day for each sender and each sending domain (0 = no limit).
    pub sender_hour: u32,
    pub sender_day: u32,
    pub domain_hour: u32,
    pub domain_day: u32,
    /// IP warm-up plan: daily recipient cap, day by day.
    pub warmup: bool,
    pub warmup_schedule: Vec<u32>,
    pub warmup_started_at: Option<i64>,
    /// Spike: if more recipients than this are queued in 10 minutes, everything is paused and a notice is sent.
    pub spike_10min: u32,
    /// Maximum time in the queue before giving up and notifying the sender.
    pub max_age_hours: u32,
    /// "Delayed" notice to the sender after these hours (0 = don't notify).
    pub delay_notice_hours: u32,
}

pub const DEFAULT_WARMUP: [u32; 14] = [50, 100, 150, 250, 400, 600, 900, 1300, 1800, 2500, 3500, 5000, 7000, 10000];

impl Default for DirectSettings {
    fn default() -> Self {
        Self {
            ehlo_name: String::new(),
            ip_family: IpFamily::Ipv4,
            bind_ipv4: String::new(),
            bind_ipv6: String::new(),
            public_ip: String::new(),
            per_destination: 2,
            concurrency: 10,
            sender_hour: 100,
            sender_day: 500,
            domain_hour: 300,
            domain_day: 2000,
            warmup: true,
            warmup_schedule: DEFAULT_WARMUP.to_vec(),
            warmup_started_at: None,
            spike_10min: 300,
            max_age_hours: 120,
            delay_notice_hours: 4,
        }
    }
}

impl DirectSettings {
    /// Checks what comes from the admin console. Returns a message if something isn't valid.
    pub fn validate(&self) -> Result<(), String> {
        if !self.ehlo_name.is_empty() && !util::valid_domain(&self.ehlo_name) {
            return Err("The EHLO name must be a fully qualified domain name, e.g. mail.empresa.com".into());
        }
        for (ip, v4) in [(&self.bind_ipv4, true), (&self.bind_ipv6, false)] {
            if !ip.is_empty() {
                match ip.parse::<std::net::IpAddr>() {
                    Ok(a) if a.is_ipv4() == v4 => {}
                    _ => return Err(format!("\"{ip}\" isn't a valid {} address", if v4 { "IPv4" } else { "IPv6" })),
                }
            }
        }
        if !self.public_ip.is_empty() && self.public_ip.parse::<std::net::IpAddr>().is_err() {
            return Err("The public IP isn't valid".into());
        }
        if !(1..=20).contains(&self.per_destination) {
            return Err("Connections per destination must be between 1 and 20".into());
        }
        if !(1..=200).contains(&self.concurrency) {
            return Err("Simultaneous deliveries must be between 1 and 200".into());
        }
        if !(1..=720).contains(&self.max_age_hours) {
            return Err("Maximum time in the queue must be between 1 and 720 hours".into());
        }
        if self.warmup_schedule.len() > 60 || self.warmup_schedule.contains(&0) {
            return Err("The warm-up plan allows up to 60 days with values greater than 0".into());
        }
        Ok(())
    }

    pub fn ehlo<'a>(&'a self, hostname: &'a str) -> &'a str {
        if self.ehlo_name.is_empty() { hostname } else { &self.ehlo_name }
    }
}

/// Sending pause (due to a spike or manual).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PauseState {
    pub paused: bool,
    pub reason: String,
    pub at: i64,
    /// Administrators have already been notified by email.
    #[serde(default)]
    pub notified: bool,
}

pub async fn send_mode(db: &Db) -> anyhow::Result<SendMode> {
    Ok(settings::get(db, SEND_MODE).await?.unwrap_or_default())
}

pub async fn role(db: &Db) -> anyhow::Result<Role> {
    Ok(settings::get(db, ROLE).await?.unwrap_or_default())
}

pub async fn direct_settings(db: &Db) -> anyhow::Result<DirectSettings> {
    Ok(settings::get(db, DIRECT_SETTINGS).await?.unwrap_or_default())
}

pub async fn pause_state(db: &Db) -> anyhow::Result<PauseState> {
    Ok(settings::get(db, PAUSE).await?.unwrap_or_default())
}

/// Changes the sending mode. When switching to direct for the first time, IP warm-up starts.
pub async fn set_send_mode(db: &Db, mode: SendMode) -> anyhow::Result<()> {
    settings::set(db, SEND_MODE, &mode).await?;
    if mode == SendMode::Direct {
        let mut s = direct_settings(db).await?;
        if s.warmup_started_at.is_none() {
            s.warmup_started_at = Some(util::now());
            settings::set(db, DIRECT_SETTINGS, &s).await?;
        }
        // DKIM keys for all of the organization's domains (if they don't have them yet).
        let domains: Vec<String> = sqlx::query_scalar("SELECT name FROM domains ORDER BY name").fetch_all(db).await?;
        for d in domains {
            dkim::ensure_keys(db, &d).await?;
        }
    }
    Ok(())
}

fn env(keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| crate::envvar::var(k).ok()).map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

/// Reads the installer's variables at startup (see docs/configuration.md):
/// `RUSTMAIL_ROLE`, `RUSTMAIL_SEND_MODE`/`RUSTMAIL_SEND`, `RUSTMAIL_DIRECT_*`,
/// `RUSTMAIL_PUBLIC_IP` and the initial credential `RUSTMAIL_SUBMISSION_USER`/`_PASSWORD`.
/// What's saved from the web app takes precedence, except the role, which always comes from the environment.
pub async fn init_from_env(db: &Db) -> anyhow::Result<Role> {
    let role = match env(&["RUSTMAIL_ROLE"]).as_deref() {
        Some("relay") => Role::Relay,
        Some("full") | None => Role::Full,
        Some(other) => anyhow::bail!("RUSTMAIL_ROLE must be \"full\" or \"relay\" (not \"{other}\")"),
    };
    settings::set(db, ROLE, &role).await?;
    let stored: Option<SendMode> = settings::get(db, SEND_MODE).await?;
    if role == Role::Relay {
        // A dedicated sending server always delivers directly.
        if stored != Some(SendMode::Direct) {
            set_send_mode(db, SendMode::Direct).await?;
        }
    } else if stored.is_none() && env(&["RUSTMAIL_SEND_MODE", "RUSTMAIL_SEND"]).as_deref() == Some("direct") {
        set_send_mode(db, SendMode::Direct).await?;
    }
    if settings::get::<DirectSettings>(db, DIRECT_SETTINGS).await?.is_none() || env(&["RUSTMAIL_DIRECT_IP_FAMILY"]).is_some() {
        let mut s = direct_settings(db).await?;
        let mut changed = false;
        if let Some(f) = env(&["RUSTMAIL_DIRECT_IP_FAMILY"]) {
            s.ip_family = match f.as_str() {
                "ipv6" => IpFamily::Ipv6,
                "both" | "ambas" => IpFamily::Both,
                _ => IpFamily::Ipv4,
            };
            changed = true;
        }
        for (key, field) in [
            ("RUSTMAIL_DIRECT_BIND_IPV4", &mut s.bind_ipv4),
            ("RUSTMAIL_DIRECT_BIND_IPV6", &mut s.bind_ipv6),
            ("RUSTMAIL_PUBLIC_IP", &mut s.public_ip),
        ] {
            if let Some(v) = env(&[key]) {
                *field = v;
                changed = true;
            }
        }
        if changed {
            s.validate().map_err(anyhow::Error::msg)?;
            settings::set(db, DIRECT_SETTINGS, &s).await?;
        }
    }
    if let (Some(user), Some(pass)) = (env(&["RUSTMAIL_SUBMISSION_USER"]), env(&["RUSTMAIL_SUBMISSION_PASSWORD"])) {
        let domains: Vec<String> = env(&["RUSTMAIL_SUBMISSION_DOMAINS"])
            .map(|v| v.split([',', ' ']).map(|d| d.trim().to_lowercase()).filter(|d| !d.is_empty()).collect())
            .unwrap_or_default();
        if submission::credential_by_name(db, &user).await?.is_none() {
            submission::create_credential(db, &user, &pass, &domains, Some("Created by the installer")).await?;
            tracing::info!(user, "submission credential created from the environment");
        }
    }
    Ok(role)
}

/// Recipient within a queue row.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Recipient {
    pub address: String,
    /// pending | sent | failed
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Puts a message already saved in the store into the direct queue. Idempotent: the same
/// (blob, sender, recipients) isn't queued twice. Returns how many new rows there are.
pub async fn enqueue(db: &Db, blob_key: &str, size: usize, from: &str, recipients: &[String], source: &str) -> anyhow::Result<usize> {
    enqueue_ext(db, blob_key, size, from, recipients, source, false).await
}

pub(crate) async fn enqueue_ext(
    db: &Db,
    blob_key: &str,
    size: usize,
    from: &str,
    recipients: &[String],
    source: &str,
    is_dsn: bool,
) -> anyhow::Result<usize> {
    let mut sorted: Vec<String> = recipients.iter().map(|r| util::normalize_address(r)).filter(|r| r.contains('@')).collect();
    sorted.sort();
    sorted.dedup();
    let idem = hex::encode(Sha256::digest(format!("{blob_key}\n{from}\n{}", sorted.join(","))));
    let mut by_domain: std::collections::BTreeMap<String, Vec<Recipient>> = Default::default();
    for r in sorted {
        let d = util::domain_of(&r).unwrap_or_default();
        by_domain.entry(d).or_default().push(Recipient { address: r, status: "pending".into(), code: None, message: None });
    }
    let s = direct_settings(db).await?;
    let now = util::now();
    let sender_domain = util::domain_of(from).unwrap_or_default();
    let mut created = 0;
    for (domain, rcpts) in by_domain {
        let n = sqlx::query(
            "INSERT INTO direct_queue (id, idem_key, blob_key, env_from, sender_domain, rcpt_domain, recipients, status, next_attempt_at,
                 is_dsn, source, size, rcpt_count, created_at, updated_at, expires_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, 'queued', $8, $9, $10, $11, $12, $13, $14, $15)
             ON CONFLICT(idem_key, rcpt_domain) DO NOTHING",
        )
        .bind(util::new_id("dq"))
        .bind(&idem)
        .bind(blob_key)
        .bind(from)
        .bind(&sender_domain)
        .bind(&domain)
        .bind(serde_json::to_string(&rcpts)?)
        .bind(now)
        .bind(is_dsn)
        .bind(source)
        .bind(size as i64)
        .bind(rcpts.len() as i64)
        .bind(now)
        .bind(now)
        .bind(now + s.max_age_hours as i64 * 3600)
        .execute(db)
        .await?
        .rows_affected();
        created += n as usize;
    }
    if created > 0 && !is_dsn {
        limits::spike_check(db, &s).await?;
    }
    Ok(created)
}

/// Hook for `send::deliver_remote` in direct mode: saves to the direct queue (no network).
pub async fn enqueue_outbound(db: &Db, blobs: &dyn BlobStore, blob_key: &str, from: &str, recipients: &[String]) -> anyhow::Result<()> {
    let size = blobs.get(blob_key).await.map(|b| b.len()).unwrap_or(0);
    let n = enqueue(db, blob_key, size, from, recipients, "local").await?;
    tracing::info!(rcpts = recipients.len(), rows = n, "external mail in the direct delivery queue");
    Ok(())
}
