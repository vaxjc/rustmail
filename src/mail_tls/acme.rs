//! Automatic MX certificate with ACME (Let's Encrypt).
//!
//! - HTTP-01 challenge: RustMail's web server responds at `/.well-known/acme-challenge/{token}`
//!   (the MX name must reach RustMail on port 80, directly or through the proxy).
//! - DNS-01 challenge: if Cloudflare is connected and manages the MX's zone, RustMail publishes and
//!   then deletes the `_acme-challenge.<mx>` TXT.
//! - Renewal 30 days before expiry; if it fails, retries with growing waits (1 h → 24 h).
//! - The certificate key is kept across renewals so the DANE record (TLSA 3 1 1)
//!   doesn't change. There's always a "next key" ready: its TLSA is published before rotating.

use super::{
    TlsHub,
    cert::{self, CertInfo, Source},
};
use crate::{cloudflare, db::Db, settings, util};
use instant_acme::{
    Account, AccountCredentials, AuthorizationStatus, ChallengeType, Identifier, LetsEncrypt, NewAccount, NewOrder, OrderStatus,
    RetryPolicy,
};
use rcgen::PublicKeyData;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::sync::watch;
use tracing::{info, warn};

/// Settings editable from Admin (`mail_tls_acme` key in `settings`).
pub const SETTINGS_KEY: &str = "mail_tls_acme";
/// ACME account credentials per directory (production and staging are different accounts).
const ACCOUNTS_KEY: &str = "mail_tls_acme_accounts";
/// Key rotation requested: the next issuance uses the "next key".
const ROTATE_KEY: &str = "mail_tls_acme_rotate";

/// Renewed when 30 days or less remain.
pub const RENEW_BEFORE_SECS: i64 = 30 * 86400;
/// Even if renewal isn't due, it's checked again at least every 12 h.
const MAX_SLEEP_SECS: i64 = 12 * 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ChallengeKind {
    /// DNS-01 if Cloudflare manages the MX's zone; otherwise, HTTP-01.
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "http-01")]
    Http01,
    #[serde(rename = "dns-01")]
    Dns01,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct AcmeSettings {
    #[serde(default)]
    pub enabled: bool,
    /// Contact for CA notices (optional).
    #[serde(default)]
    pub email: String,
    /// Let's Encrypt staging directory (certificates not valid for senders).
    #[serde(default)]
    pub staging: bool,
    #[serde(default)]
    pub challenge: ChallengeKind,
    /// Own ACME directory (e.g. Pebble in tests). Takes precedence over `staging`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directory_url: Option<String>,
}

impl AcmeSettings {
    pub fn directory(&self) -> String {
        match &self.directory_url {
            Some(u) if !u.trim().is_empty() => u.trim().to_string(),
            _ if self.staging => LetsEncrypt::Staging.url().to_string(),
            _ => LetsEncrypt::Production.url().to_string(),
        }
    }
}

/// Status shown in Admin.
#[derive(Debug, Clone, Serialize, Default)]
pub struct AcmeStatus {
    pub running: bool,
    pub last_attempt_at: Option<i64>,
    pub last_success_at: Option<i64>,
    pub last_error: Option<String>,
    /// Consecutive failures (for the wait between retries).
    pub failures: u32,
    pub next_check_at: Option<i64>,
    /// Method used in the last attempt: `http-01` or `dns-01`.
    pub last_method: Option<String>,
    /// Renewal requested by hand ("Renew now").
    #[serde(skip)]
    pub force: bool,
}

pub async fn load_settings(db: &Db, defaults: &AcmeSettings) -> anyhow::Result<AcmeSettings> {
    Ok(settings::get::<AcmeSettings>(db, SETTINGS_KEY).await?.unwrap_or_else(|| defaults.clone()))
}

pub async fn save_settings(db: &Db, s: &AcmeSettings) -> anyhow::Result<()> {
    settings::set(db, SETTINGS_KEY, s).await
}

pub async fn rotation_pending(db: &Db) -> anyhow::Result<bool> {
    Ok(settings::get::<bool>(db, ROTATE_KEY).await?.unwrap_or(false))
}

pub async fn request_rotation(db: &Db) -> anyhow::Result<()> {
    settings::set(db, ROTATE_KEY, &true).await
}

/// Can a public certificate be requested for this name?
pub fn public_name_problem(host: &str) -> Option<String> {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    if h.parse::<std::net::IpAddr>().is_ok() {
        return Some("the server name is an IP; ACME needs a DNS name".into());
    }
    if !h.contains('.') || !util::valid_domain(&h) {
        return Some(format!("\"{h}\" isn't a public DNS name"));
    }
    for suffix in [".localhost", ".local", ".test", ".example", ".invalid", ".internal", ".lan", ".home.arpa"] {
        if h.ends_with(suffix) || h == suffix.trim_start_matches('.') {
            return Some(format!("\"{h}\" isn't a public name: a CA can't verify it (change RUSTMAIL_HOSTNAME)"));
        }
    }
    None
}

// ---------- Scheduling (pure, tested) ----------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    Renew(String),
    /// Seconds until the next check.
    Wait(i64),
}

/// Wait after `n` consecutive failures: 1 h, 2 h, 4 h… up to 24 h.
pub fn backoff_secs(failures: u32) -> i64 {
    if failures == 0 {
        return 0;
    }
    (3600i64 << (failures - 1).min(5)).min(86400)
}

/// Decides whether a certificate should be requested now and, if not, when to check again.
pub fn plan(now: i64, cert: Option<&CertInfo>, host: &str, want_staging: bool, st: &AcmeStatus) -> Plan {
    if st.force {
        return Plan::Renew("renewal requested from Admin".into());
    }
    let need = match cert {
        None => Some("there's no certificate".to_string()),
        Some(c) if c.source != Source::Acme => Some("the current certificate isn't from ACME".into()),
        Some(c) if !c.covers(host) => Some(format!("the certificate doesn't cover {host}")),
        Some(c) if c.staging && !want_staging => Some("the certificate is a test (staging) one and a real one is now requested".into()),
        Some(c) if c.not_after - now <= RENEW_BEFORE_SECS => Some(format!("expires in {} day(s)", ((c.not_after - now).max(0)) / 86400)),
        Some(_) => None,
    };
    match (need, cert) {
        (Some(reason), _) => {
            if st.failures > 0 {
                if let Some(last) = st.last_attempt_at {
                    let retry_at = last + backoff_secs(st.failures);
                    if now < retry_at {
                        return Plan::Wait(retry_at - now);
                    }
                }
            }
            Plan::Renew(reason)
        }
        (None, Some(c)) => Plan::Wait((c.not_after - RENEW_BEFORE_SECS - now).clamp(60, MAX_SLEEP_SECS)),
        (None, None) => Plan::Wait(MAX_SLEEP_SECS),
    }
}

// ---------- Files ----------

fn acme_dir(hub: &TlsHub) -> PathBuf {
    hub.options().dir.join("acme")
}

struct Paths {
    chain: PathBuf,
    key: PathBuf,
    next_key: PathBuf,
}

fn paths(hub: &TlsHub) -> Paths {
    let d = acme_dir(hub);
    Paths { chain: d.join("cert.pem"), key: d.join("cert-key.pem"), next_key: d.join("next-key.pem") }
}

fn write_private(path: &Path, data: &[u8]) -> anyhow::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    {
        use std::io::Write;
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn new_key() -> anyhow::Result<rcgen::KeyPair> {
    Ok(rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256)?)
}

fn read_key(path: &Path) -> anyhow::Result<Option<rcgen::KeyPair>> {
    match std::fs::read_to_string(path) {
        Ok(pem) => Ok(Some(rcgen::KeyPair::from_pem(&pem)?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// The next key (created if missing) and its TLSA, to publish it before rotating.
pub fn next_key_tlsa(hub: &TlsHub) -> anyhow::Result<String> {
    let p = paths(hub);
    let key = match read_key(&p.next_key)? {
        Some(k) => k,
        None => {
            let k = new_key()?;
            write_private(&p.next_key, k.serialize_pem().as_bytes())?;
            k
        }
    };
    Ok(cert::tlsa_311(&cert::spki_hash(&key.subject_public_key_info())))
}

/// Loads the last stored ACME certificate, if any.
pub fn load_stored(hub: &TlsHub) -> anyhow::Result<()> {
    let p = paths(hub);
    if !p.chain.exists() || !p.key.exists() {
        return Ok(());
    }
    let info = hub.install_pem(&std::fs::read(&p.chain)?, &std::fs::read(&p.key)?, Source::Acme)?;
    info!(subject = info.subject, not_after = info.not_after, "stored ACME certificate loaded");
    Ok(())
}

// ---------- Scheduler ----------

pub async fn run_scheduler(hub: TlsHub, db: Db, mut shutdown: watch::Receiver<bool>) {
    loop {
        if *shutdown.borrow() {
            return;
        }
        let settings = match load_settings(&db, &hub.options().acme_defaults).await {
            Ok(s) => s,
            Err(e) => {
                warn!(error = %e, "ACME: could not read the settings");
                AcmeSettings::default()
            }
        };
        let wait = if !settings.enabled {
            hub.update_status(|s| {
                s.next_check_at = None;
                s.force = false;
            });
            MAX_SLEEP_SECS
        } else {
            let now = util::now();
            let p = plan(now, hub.info().as_ref(), hub.hostname(), settings.staging || settings.directory_url.is_some(), &hub.status());
            match p {
                Plan::Wait(secs) => secs,
                Plan::Renew(reason) => {
                    info!(reason, host = hub.hostname(), "ACME: requesting certificate");
                    attempt(&hub, &db, &settings).await;
                    // After an attempt, it's rescheduled (success → long wait; failure → growing wait).
                    continue;
                }
            }
        };
        hub.update_status(|s| s.next_check_at = settings.enabled.then_some(util::now() + wait));
        tokio::select! {
            _ = shutdown.changed() => return,
            _ = hub.wait_wake() => {}
            _ = tokio::time::sleep(Duration::from_secs(wait.max(1) as u64)) => {}
        }
    }
}

/// One issuance attempt, with the status updated before and after.
pub async fn attempt(hub: &TlsHub, db: &Db, settings: &AcmeSettings) {
    hub.update_status(|s| {
        s.running = true;
        s.force = false;
        s.last_attempt_at = Some(util::now());
    });
    let result = issue(hub, db, settings).await;
    hub.update_status(|s| {
        s.running = false;
        match &result {
            Ok(_) => {
                s.last_success_at = Some(util::now());
                s.last_error = None;
                s.failures = 0;
            }
            Err(e) => {
                s.last_error = Some(format!("{e:#}"));
                s.failures = s.failures.saturating_add(1);
            }
        }
    });
    match result {
        Ok(info) => {
            info!(subject = info.subject, not_after = info.not_after, issuer = info.issuer, "ACME: certificate issued and installed")
        }
        Err(e) => warn!(error = %format!("{e:#}"), "ACME: could not obtain the certificate"),
    }
}

async fn account(db: &Db, settings: &AcmeSettings) -> anyhow::Result<Account> {
    let directory = settings.directory();
    let builder = || -> anyhow::Result<instant_acme::AccountBuilder> {
        Ok(match crate::envvar::var("RUSTMAIL_ACME_CA_ROOT").ok().filter(|v| !v.is_empty()) {
            // Own root for a test directory (Pebble).
            Some(root) => Account::builder_with_root(root)?,
            None => Account::builder()?,
        })
    };
    let mut accounts: BTreeMap<String, serde_json::Value> = settings::get(db, ACCOUNTS_KEY).await?.unwrap_or_default();
    if let Some(v) = accounts.get(&directory) {
        let creds: AccountCredentials = serde_json::from_value(v.clone())?;
        return Ok(builder()?.from_credentials(creds).await?);
    }
    let contact = (!settings.email.trim().is_empty()).then(|| format!("mailto:{}", settings.email.trim()));
    let contacts: Vec<&str> = contact.iter().map(String::as_str).collect();
    let (acc, creds) = builder()?
        .create(&NewAccount { contact: &contacts, terms_of_service_agreed: true, only_return_existing: false }, directory.clone(), None)
        .await?;
    accounts.insert(directory, serde_json::to_value(&creds)?);
    settings::set(db, ACCOUNTS_KEY, &accounts).await?;
    Ok(acc)
}

/// Cloudflare connected and with the MX's zone: (client, zone id).
async fn cloudflare_for(hub: &TlsHub, db: &Db) -> anyhow::Result<Option<(cloudflare::Client, String)>> {
    let Some(conn) = settings::get::<cloudflare::Connection>(db, cloudflare::SETTINGS_KEY).await? else {
        return Ok(None);
    };
    let cl = cloudflare::Client::new(&hub.options().cloudflare_api, &conn.token);
    Ok(cl.zone_for(hub.hostname()).await.map_err(|e| anyhow::anyhow!(e.message))?.map(|z| (cl, z.id)))
}

/// Requests a certificate for the MX and installs it. Always cleans up the challenges.
pub async fn issue(hub: &TlsHub, db: &Db, settings: &AcmeSettings) -> anyhow::Result<CertInfo> {
    let host = hub.hostname().to_ascii_lowercase();
    if settings.directory_url.is_none() {
        if let Some(p) = public_name_problem(&host) {
            anyhow::bail!("{p}");
        }
    }
    if hub.options().uses_files() {
        anyhow::bail!("there's a certificate configured via files (RUSTMAIL_TLS_CERT): ACME isn't used");
    }
    let cf =
        match settings.challenge {
            ChallengeKind::Http01 => None,
            ChallengeKind::Dns01 => Some(cloudflare_for(hub, db).await?.ok_or_else(|| {
                anyhow::anyhow!("DNS-01 needs Cloudflare connected with the zone for {host} (Admin → Domains → Cloudflare)")
            })?),
            ChallengeKind::Auto => cloudflare_for(hub, db).await.unwrap_or(None),
        };
    let method = if cf.is_some() { "dns-01" } else { "http-01" };
    hub.update_status(|s| s.last_method = Some(method.into()));

    let acc = account(db, settings).await?;
    let ids = [Identifier::Dns(host.clone())];
    let mut order = acc.new_order(&NewOrder::new(&ids)).await?;

    let mut tokens: Vec<String> = Vec::new();
    let mut txt_ids: Vec<String> = Vec::new();
    let result: anyhow::Result<()> = async {
        let mut auths = order.authorizations();
        while let Some(a) = auths.next().await {
            let mut authz = a?;
            match authz.status {
                AuthorizationStatus::Pending => {}
                AuthorizationStatus::Valid => continue,
                s => anyhow::bail!("authorization in unexpected state: {s:?}"),
            }
            match &cf {
                None => {
                    let mut ch = authz
                        .challenge(ChallengeType::Http01)
                        .ok_or_else(|| anyhow::anyhow!("the CA doesn't offer the HTTP-01 challenge"))?;
                    hub.set_challenge(&ch.token, ch.key_authorization().as_str());
                    tokens.push(ch.token.clone());
                    ch.set_ready().await?;
                }
                Some((cl, zone)) => {
                    let mut ch = authz
                        .challenge(ChallengeType::Dns01)
                        .ok_or_else(|| anyhow::anyhow!("the CA doesn't offer the DNS-01 challenge"))?;
                    let rec = cloudflare::DnsRecord {
                        id: None,
                        kind: "TXT".into(),
                        name: format!("_acme-challenge.{host}"),
                        content: ch.key_authorization().dns_value(),
                        priority: None,
                        ttl: Some(60),
                    };
                    let created = cl.create_dns(zone, &rec).await.map_err(|e| anyhow::anyhow!(e.message))?;
                    if let Some(id) = created.id {
                        txt_ids.push(id);
                    }
                    // Cloudflare publishes in seconds; leave some margin for its authoritative servers.
                    tokio::time::sleep(Duration::from_secs(15)).await;
                    ch.set_ready().await?;
                }
            }
        }
        let status = order.poll_ready(&RetryPolicy::new().timeout(Duration::from_secs(120))).await?;
        if status != OrderStatus::Ready {
            anyhow::bail!("the CA didn't validate the challenge ({status:?}){}", authz_hint(method, &host));
        }
        Ok(())
    }
    .await;
    for t in &tokens {
        hub.remove_challenge(t);
    }
    if let Some((cl, zone)) = &cf {
        for id in &txt_ids {
            if let Err(e) = cl.delete_dns(zone, id).await {
                warn!(error = %e.message, "ACME: could not delete the challenge TXT");
            }
        }
    }
    result?;

    // Key: the usual one (stable TLSA) or the next one if a rotation was requested.
    let p = paths(hub);
    let rotate = rotation_pending(db).await?;
    let key = if rotate {
        match read_key(&p.next_key)? {
            Some(k) => k,
            None => new_key()?,
        }
    } else {
        match read_key(&p.key)? {
            Some(k) => k,
            None => new_key()?,
        }
    };
    let params = rcgen::CertificateParams::new(vec![host.clone()])?;
    let csr = params.serialize_request(&key)?;
    order.finalize_csr(csr.der()).await?;
    let chain = order.poll_certificate(&RetryPolicy::new().timeout(Duration::from_secs(120))).await?;

    let key_pem = key.serialize_pem();
    let info = hub.install_pem(chain.as_bytes(), key_pem.as_bytes(), Source::Acme)?;
    write_private(&p.key, key_pem.as_bytes())?;
    write_private(&p.chain, chain.as_bytes())?;
    if rotate || !p.next_key.exists() {
        let next = new_key()?;
        write_private(&p.next_key, next.serialize_pem().as_bytes())?;
        settings::remove(db, ROTATE_KEY).await?;
    }
    Ok(info)
}

fn authz_hint(method: &str, host: &str) -> String {
    match method {
        "http-01" => format!(": check that http://{host}/.well-known/acme-challenge/ reaches RustMail on port 80 (MX A record and proxy)"),
        _ => format!(": check that the Cloudflare token can edit the DNS for the {host} zone"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cert(not_after: i64, staging: bool) -> CertInfo {
        CertInfo {
            source: Source::Acme,
            subject: "mx.empresa.com".into(),
            names: vec!["mx.empresa.com".into()],
            issuer: "Let's Encrypt (R11)".into(),
            not_before: 0,
            not_after,
            spki_sha256: String::new(),
            self_signed: false,
            staging,
        }
    }

    #[test]
    fn renewal_planning() {
        let now = 1_000_000_000;
        let ok = AcmeStatus::default();
        // No certificate: now.
        assert!(matches!(plan(now, None, "mx.empresa.com", false, &ok), Plan::Renew(_)));
        // 60 days left: wait (at most 12 h per round).
        let c = cert(now + 60 * 86400, false);
        assert_eq!(plan(now, Some(&c), "mx.empresa.com", false, &ok), Plan::Wait(MAX_SLEEP_SECS));
        // 30 days and 1 hour left: wakes up right when the 30 are reached.
        let c = cert(now + 30 * 86400 + 3600, false);
        assert_eq!(plan(now, Some(&c), "mx.empresa.com", false, &ok), Plan::Wait(3600));
        // 29 days left: renew.
        let c = cert(now + 29 * 86400, false);
        assert!(matches!(plan(now, Some(&c), "mx.empresa.com", false, &ok), Plan::Renew(r) if r.contains("29")));
        // Another name, or staging when a real one is wanted: renew.
        let c = cert(now + 80 * 86400, false);
        assert!(matches!(plan(now, Some(&c), "mail.otra.com", false, &ok), Plan::Renew(_)));
        let c = cert(now + 80 * 86400, true);
        assert!(matches!(plan(now, Some(&c), "mx.empresa.com", false, &ok), Plan::Renew(_)));
        assert!(matches!(plan(now, Some(&c), "mx.empresa.com", true, &ok), Plan::Wait(_)));
        // Forced.
        let forced = AcmeStatus { force: true, ..Default::default() };
        assert!(matches!(plan(now, Some(&cert(now + 80 * 86400, false)), "mx.empresa.com", false, &forced), Plan::Renew(_)));
    }

    #[test]
    fn retries_back_off() {
        let now = 2_000_000_000;
        let failed = |n: u32, ago: i64| AcmeStatus { failures: n, last_attempt_at: Some(now - ago), ..Default::default() };
        assert_eq!(backoff_secs(0), 0);
        assert_eq!(backoff_secs(1), 3600);
        assert_eq!(backoff_secs(2), 7200);
        assert_eq!(backoff_secs(10), 86400);
        // A failure 10 min ago: wait the 50 remaining until the hour.
        assert_eq!(plan(now, None, "mx.empresa.com", false, &failed(1, 600)), Plan::Wait(3000));
        // Once the wait has passed, it's retried.
        assert!(matches!(plan(now, None, "mx.empresa.com", false, &failed(1, 3601)), Plan::Renew(_)));
        // Many failures: never more than a day.
        assert_eq!(plan(now, None, "mx.empresa.com", false, &failed(9, 0)), Plan::Wait(86400));
    }

    #[test]
    fn names_and_directories() {
        assert!(public_name_problem("mx.localhost").is_some());
        assert!(public_name_problem("mail.empresa.test").is_some());
        assert!(public_name_problem("203.0.113.5").is_some());
        assert!(public_name_problem("localhost").is_some());
        assert!(public_name_problem("mail.empresa.com").is_none());
        let s = AcmeSettings { staging: true, ..Default::default() };
        assert!(s.directory().contains("staging"));
        let s = AcmeSettings { directory_url: Some("https://127.0.0.1:14000/dir".into()), staging: true, ..Default::default() };
        assert_eq!(s.directory(), "https://127.0.0.1:14000/dir");
        assert!(AcmeSettings::default().directory().contains("acme-v02.api.letsencrypt.org"));
        let json = serde_json::to_string(&ChallengeKind::Dns01).unwrap();
        assert_eq!(json, "\"dns-01\"");
    }

    #[test]
    fn next_key_is_stable_until_rotation() {
        let dir = tempfile::tempdir().unwrap();
        let mut opts = super::super::TlsOptions::disabled("mx.empresa.com");
        opts.dir = dir.path().to_path_buf();
        let hub = TlsHub::new(opts);
        let a = next_key_tlsa(&hub).unwrap();
        let b = next_key_tlsa(&hub).unwrap();
        assert_eq!(a, b);
        assert!(a.starts_with("3 1 1 "));
    }
}
