//! MTA-STS (RFC 8461): tells senders that the domain's MX offers TLS with a valid certificate
//! and that they must not deliver in plaintext (`enforce` mode) or should only report failures (`testing`).
//!
//! RustMail serves the policy at `https://mta-sts.<domain>/.well-known/mta-sts.txt`, choosing the
//! domain from the `Host` header (HTTPS is provided by the reverse proxy or Cloudflare). The `id` in the
//! `_mta-sts` TXT is a digest of the policy: it changes as soon as the policy changes.
//!
//! When it's turned off, `mode: none` keeps being served for `max_age`, as the RFC requires, so
//! senders that had it cached find out before it disappears.

use crate::{db::Db, settings::InboundMode, util};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Receiving via Cloudflare Email Routing: its MX hosts have valid public certificates.
pub const CLOUDFLARE_MX_PATTERN: &str = "*.mx.cloudflare.net";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Off,
    Testing,
    Enforce,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::Testing => "testing",
            Mode::Enforce => "enforce",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "off" => Some(Mode::Off),
            "testing" => Some(Mode::Testing),
            "enforce" => Some(Mode::Enforce),
            _ => None,
        }
    }

    /// Default `max_age`: one day while testing, one week while enforcing.
    pub fn default_max_age(self) -> i64 {
        match self {
            Mode::Enforce => 604_800,
            _ => 86_400,
        }
    }
}

/// `max_age` limits we accept (RFC 8461: up to 31,557,600 s, one year).
pub const MIN_MAX_AGE: i64 = 3600;
pub const MAX_MAX_AGE: i64 = 31_557_600;

/// Stored setting for a domain.
#[derive(Debug, Clone, Serialize, Default)]
pub struct DomainPolicy {
    pub mode: Mode,
    pub max_age: i64,
    /// When it was turned off (to keep serving `mode: none` for `max_age`).
    pub retired_at: Option<i64>,
}

/// What's published right now for the domain.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Served {
    /// `testing`, `enforce` or `none` (withdrawal).
    pub mode: String,
    pub mx: Vec<String>,
    pub max_age: i64,
    pub text: String,
    pub id: String,
    /// If it's being withdrawn: until when the records must be kept.
    pub retire_until: Option<i64>,
}

/// MX hosts the policy must list, depending on how mail is received.
pub fn mx_patterns(mode: InboundMode, hostname: &str) -> Vec<String> {
    match mode {
        InboundMode::Smtp => vec![hostname.trim_end_matches('.').to_ascii_lowercase()],
        InboundMode::Cloudflare => vec![CLOUDFLARE_MX_PATTERN.to_string()],
    }
}

/// Policy text (CRLF lines, as the RFC requires).
pub fn policy_text(mode: &str, mx: &[String], max_age: i64) -> String {
    let mut s = format!("version: STSv1\r\nmode: {mode}\r\n");
    for m in mx {
        s.push_str(&format!("mx: {m}\r\n"));
    }
    s.push_str(&format!("max_age: {max_age}\r\n"));
    s
}

/// TXT `id`: 20 alphanumeric characters derived from the policy (changes if the policy changes).
pub fn policy_id(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))[..20].to_string()
}

pub fn txt_record(id: &str) -> String {
    format!("v=STSv1; id={id}")
}

/// Policy served for a setting, or `None` if nothing is published.
pub fn served(p: &DomainPolicy, mx: &[String], now: i64) -> Option<Served> {
    let (mode, retire_until) = match p.mode {
        Mode::Testing | Mode::Enforce => (p.mode.as_str().to_string(), None),
        Mode::Off => match p.retired_at {
            Some(t) if now < t + p.max_age => ("none".to_string(), Some(t + p.max_age)),
            _ => return None,
        },
    };
    let text = policy_text(&mode, mx, p.max_age);
    let id = policy_id(&text);
    Some(Served { mode, mx: mx.to_vec(), max_age: p.max_age, text, id, retire_until })
}

pub async fn get(db: &Db, domain_id: &str) -> anyhow::Result<DomainPolicy> {
    let row: Option<(String, i64, Option<i64>)> =
        sqlx::query_as("SELECT mode, max_age, retired_at FROM mta_sts_policies WHERE domain_id = $1")
            .bind(domain_id)
            .fetch_optional(db)
            .await?;
    Ok(match row {
        Some((mode, max_age, retired_at)) => DomainPolicy { mode: Mode::parse(&mode).unwrap_or_default(), max_age, retired_at },
        None => DomainPolicy { mode: Mode::Off, max_age: Mode::Off.default_max_age(), retired_at: None },
    })
}

/// Stores the mode. Going from active to `off` starts the withdrawal; re-enabling cancels it.
pub async fn set(db: &Db, domain_id: &str, mode: Mode, max_age: i64) -> anyhow::Result<DomainPolicy> {
    let old = get(db, domain_id).await?;
    let now = util::now();
    let retired_at = match (old.mode, mode) {
        (Mode::Testing | Mode::Enforce, Mode::Off) => Some(now),
        (_, Mode::Off) => old.retired_at,
        _ => None,
    };
    // On withdrawal, the max_age senders had cached is kept.
    let max_age = if mode == Mode::Off && old.mode != Mode::Off { old.max_age.max(max_age) } else { max_age };
    sqlx::query(
        "INSERT INTO mta_sts_policies (domain_id, mode, max_age, retired_at, updated_at) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT(domain_id) DO UPDATE SET mode = excluded.mode, max_age = excluded.max_age,
            retired_at = excluded.retired_at, updated_at = excluded.updated_at",
    )
    .bind(domain_id)
    .bind(mode.as_str())
    .bind(max_age)
    .bind(retired_at)
    .bind(now)
    .execute(db)
    .await?;
    get(db, domain_id).await
}

/// `mta-sts.empresa.com:443` → `empresa.com`.
pub fn domain_from_host(host: &str) -> Option<String> {
    let host = host.trim().to_ascii_lowercase();
    let host = match host.rsplit_once(':') {
        Some((h, port)) if port.chars().all(|c| c.is_ascii_digit()) => h.to_string(),
        _ => host,
    };
    let d = host.trim_end_matches('.').strip_prefix("mta-sts.")?;
    (!d.is_empty() && d.contains('.')).then(|| d.to_string())
}

/// Policy for the request with this `Host`, if the domain is ours and has it active.
pub async fn policy_for_host(db: &Db, host: &str, hostname: &str) -> anyhow::Result<Option<Served>> {
    let Some(domain) = domain_from_host(host) else {
        return Ok(None);
    };
    let Some(id) = sqlx::query_scalar::<_, String>("SELECT id FROM domains WHERE name = $1").bind(&domain).fetch_optional(db).await? else {
        return Ok(None);
    };
    let p = get(db, &id).await?;
    let mode = crate::settings::inbound_mode(db).await?;
    Ok(served(&p, &mx_patterns(mode, hostname), util::now()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_id_and_host() {
        let mx = vec!["mx.empresa.com".to_string()];
        let t = policy_text("testing", &mx, 86400);
        assert_eq!(t, "version: STSv1\r\nmode: testing\r\nmx: mx.empresa.com\r\nmax_age: 86400\r\n");
        let id = policy_id(&t);
        assert_eq!(id.len(), 20);
        assert!(id.chars().all(|c| c.is_ascii_alphanumeric()));
        assert_ne!(id, policy_id(&policy_text("enforce", &mx, 86400)));
        assert_ne!(id, policy_id(&policy_text("testing", &mx, 604800)));
        assert_eq!(txt_record("abc"), "v=STSv1; id=abc");
        assert_eq!(domain_from_host("MTA-STS.Empresa.com:443").as_deref(), Some("empresa.com"));
        assert_eq!(domain_from_host("mta-sts.empresa.com."), Some("empresa.com".into()));
        assert_eq!(domain_from_host("correo.empresa.com"), None);
        assert_eq!(domain_from_host("mta-sts.localhost"), None);
        assert_eq!(mx_patterns(InboundMode::Cloudflare, "mx.x.com"), vec![CLOUDFLARE_MX_PATTERN.to_string()]);
    }

    #[test]
    fn retirement_serves_none_until_max_age() {
        let mx = vec!["mx.empresa.com".to_string()];
        let off = DomainPolicy { mode: Mode::Off, max_age: 86400, retired_at: None };
        assert!(served(&off, &mx, 1000).is_none());
        let retiring = DomainPolicy { mode: Mode::Off, max_age: 86400, retired_at: Some(1000) };
        let s = served(&retiring, &mx, 2000).unwrap();
        assert_eq!(s.mode, "none");
        assert_eq!(s.retire_until, Some(87400));
        assert!(served(&retiring, &mx, 87400).is_none());
        let on = DomainPolicy { mode: Mode::Enforce, max_age: 604800, retired_at: None };
        assert_eq!(served(&on, &mx, 0).unwrap().mode, "enforce");
    }
}
