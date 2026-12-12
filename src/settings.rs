//! Settings editable from the admin console (`settings` table, JSON values).
//! What's stored here takes precedence over environment variables.

use crate::db::Db;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

pub const RELAY: &str = "relay";
pub const INBOUND_MODE: &str = "inbound_mode";
pub const INBOUND_SECRET: &str = "inbound_secret";
pub const ICE_SERVERS: &str = "ice_servers";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Security {
    /// Implicit TLS (465).
    Tls,
    /// Mandatory STARTTLS (587).
    Starttls,
    /// No encryption: only for relays on the same machine or a private network.
    None,
}

/// Outbound SMTP server (Amazon SES, Resend, Postmark…).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Relay {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: String,
    pub security: Security,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InboundMode {
    /// Internet mail arrives via direct SMTP on port 25.
    Smtp,
    /// Cloudflare Email Routing receives it and a Worker forwards it to `/api/inbound`.
    Cloudflare,
}

/// Settings that hold secrets (passwords of SMTP relays such as SES or ZeptoMail, AI keys,
/// Cloudflare and S3/R2 keys, shared secrets, ACME accounts…): stored fully encrypted
/// (`"enc:v1:…"`, see `crate::crypto::secret`). By name, besides the existing ones, any
/// key containing "secret", "token", "password", "credential" or "api_key".
pub const SENSITIVE: [&str; 10] = [
    RELAY,
    INBOUND_SECRET,
    "cloudflare",
    "ai",
    "drive",
    "privacy_proxy_secret",
    "mail_tls_acme_accounts",
    "backup_s3",
    "oidc",
    crate::push::SETTINGS_KEY,
];

pub fn is_sensitive(key: &str) -> bool {
    SENSITIVE.contains(&key) || ["secret", "token", "password", "credential", "api_key"].iter().any(|w| key.contains(w))
}

/// Purpose (AAD) for encrypting a setting: an encrypted value can't be moved to another key.
pub fn secret_purpose(key: &str) -> String {
    format!("settings:{key}")
}

/// JSON value as stored: encrypted if the setting is sensitive and there is a master key.
pub async fn encode_value(db: &Db, key: &str, json: String) -> anyhow::Result<String> {
    if !is_sensitive(key) {
        return Ok(json);
    }
    let sealed = crate::crypto::secret::seal(db, &secret_purpose(key), &json).await?;
    Ok(if crate::crypto::secret::is_sealed(&sealed) { serde_json::to_string(&sealed)? } else { json })
}

/// Plaintext JSON of a stored value (decrypts if needed; old plaintext values are accepted).
pub async fn decode_value(db: &Db, key: &str, raw: String) -> anyhow::Result<String> {
    if raw.starts_with("\"enc:v1:") {
        let sealed: String = serde_json::from_str(&raw)?;
        return crate::crypto::secret::open(db, &secret_purpose(key), &sealed).await;
    }
    Ok(raw)
}

pub async fn get<T: DeserializeOwned>(db: &Db, key: &str) -> anyhow::Result<Option<T>> {
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = $1").bind(key).fetch_optional(db).await?;
    Ok(match raw {
        Some(v) => Some(serde_json::from_str(&decode_value(db, key, v).await?)?),
        None => None,
    })
}

pub async fn set<T: Serialize>(db: &Db, key: &str, value: &T) -> anyhow::Result<()> {
    let value = encode_value(db, key, serde_json::to_string(value)?).await?;
    sqlx::query("INSERT INTO settings (key, value) VALUES ($1, $2) ON CONFLICT(key) DO UPDATE SET value = excluded.value")
        .bind(key)
        .bind(value)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn remove(db: &Db, key: &str) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM settings WHERE key = $1").bind(key).execute(db).await?;
    Ok(())
}

pub async fn relay(db: &Db) -> anyhow::Result<Option<Relay>> {
    get(db, RELAY).await
}

pub async fn inbound_mode(db: &Db) -> anyhow::Result<InboundMode> {
    Ok(get(db, INBOUND_MODE).await?.unwrap_or(InboundMode::Smtp))
}

pub fn new_secret() -> String {
    let bytes: [u8; 32] = rand::random();
    hex::encode(bytes)
}

/// Secret shared with the Cloudflare Worker; created the first time it's requested.
pub async fn inbound_secret(db: &Db) -> anyhow::Result<String> {
    if let Some(s) = get::<String>(db, INBOUND_SECRET).await? {
        return Ok(s);
    }
    let s = new_secret();
    // If two requests race, the first to write wins and both read the same one.
    sqlx::query("INSERT INTO settings (key, value) VALUES ($1, $2) ON CONFLICT(key) DO NOTHING")
        .bind(INBOUND_SECRET)
        .bind(encode_value(db, INBOUND_SECRET, serde_json::to_string(&s)?).await?)
        .execute(db)
        .await?;
    Ok(get(db, INBOUND_SECRET).await?.unwrap_or(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn roundtrip_and_secret_is_stable() {
        let tdb = crate::db::testing::new().await;
        let db = tdb.pool.clone();
        assert!(relay(&db).await.unwrap().is_none());
        assert_eq!(inbound_mode(&db).await.unwrap(), InboundMode::Smtp);
        let r =
            Relay { host: "smtp.ejemplo.com".into(), port: 587, username: "u".into(), password: "p".into(), security: Security::Starttls };
        set(&db, RELAY, &r).await.unwrap();
        assert_eq!(relay(&db).await.unwrap().unwrap().port, 587);
        let a = inbound_secret(&db).await.unwrap();
        assert_eq!(a.len(), 64);
        assert_eq!(inbound_secret(&db).await.unwrap(), a);
        remove(&db, RELAY).await.unwrap();
        assert!(relay(&db).await.unwrap().is_none());
    }
}
