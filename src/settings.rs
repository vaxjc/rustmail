//! Ajustes editables desde la administración (tabla `settings`, valores JSON).
//! Lo guardado aquí tiene prioridad sobre las variables de entorno.

use crate::db::Db;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

pub const RELAY: &str = "relay";
pub const INBOUND_MODE: &str = "inbound_mode";
pub const INBOUND_SECRET: &str = "inbound_secret";
pub const ICE_SERVERS: &str = "ice_servers";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Security {
    /// TLS implícito (465).
    Tls,
    /// STARTTLS obligatorio (587).
    Starttls,
    /// Sin cifrado: solo para relays en la misma máquina o red privada.
    None,
}

/// Servidor SMTP de salida (Amazon SES, Resend, Postmark…).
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
    /// El correo de Internet llega por SMTP directo al puerto 25.
    Smtp,
    /// Lo recibe Cloudflare Email Routing y un Worker lo reenvía a `/api/inbound`.
    Cloudflare,
}

/// Ajustes que guardan secretos (contraseñas de relays SMTP como SES o ZeptoMail, claves de IA, de
/// Cloudflare y de S3/R2, secretos compartidos, cuentas ACME…): se guardan cifrados enteros
/// (`"enc:v1:…"`, ver `crate::crypto::secret`). Por nombre, además de los que ya existen, cualquier
/// clave que contenga «secret», «token», «password», «credential» o «api_key».
pub const SENSITIVE: [&str; 8] = [RELAY, INBOUND_SECRET, "cloudflare", "ai", "drive", "privacy_proxy_secret", "mail_tls_acme_accounts", "backup_s3"];

pub fn is_sensitive(key: &str) -> bool {
    SENSITIVE.contains(&key) || ["secret", "token", "password", "credential", "api_key"].iter().any(|w| key.contains(w))
}

/// Propósito (AAD) del cifrado de un ajuste: un valor cifrado no se puede mover a otra clave.
pub fn secret_purpose(key: &str) -> String {
    format!("settings:{key}")
}

/// Valor JSON tal cual se guarda: cifrado si el ajuste es sensible y hay clave maestra.
pub async fn encode_value(db: &Db, key: &str, json: String) -> anyhow::Result<String> {
    if !is_sensitive(key) {
        return Ok(json);
    }
    let sealed = crate::crypto::secret::seal(db, &secret_purpose(key), &json).await?;
    Ok(if crate::crypto::secret::is_sealed(&sealed) { serde_json::to_string(&sealed)? } else { json })
}

/// JSON en claro de un valor guardado (descifra si hace falta; los valores antiguos en claro valen).
pub async fn decode_value(db: &Db, key: &str, raw: String) -> anyhow::Result<String> {
    if raw.starts_with("\"enc:v1:") {
        let sealed: String = serde_json::from_str(&raw)?;
        return crate::crypto::secret::open(db, &secret_purpose(key), &sealed).await;
    }
    Ok(raw)
}

pub async fn get<T: DeserializeOwned>(db: &Db, key: &str) -> anyhow::Result<Option<T>> {
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = ?")
        .bind(key)
        .fetch_optional(db)
        .await?;
    Ok(match raw {
        Some(v) => Some(serde_json::from_str(&decode_value(db, key, v).await?)?),
        None => None,
    })
}

pub async fn set<T: Serialize>(db: &Db, key: &str, value: &T) -> anyhow::Result<()> {
    let value = encode_value(db, key, serde_json::to_string(value)?).await?;
    sqlx::query("INSERT INTO settings (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value")
        .bind(key)
        .bind(value)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn remove(db: &Db, key: &str) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM settings WHERE key = ?").bind(key).execute(db).await?;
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

/// Secreto compartido con el Worker de Cloudflare; se crea la primera vez que se pide.
pub async fn inbound_secret(db: &Db) -> anyhow::Result<String> {
    if let Some(s) = get::<String>(db, INBOUND_SECRET).await? {
        return Ok(s);
    }
    let s = new_secret();
    // Si dos peticiones compiten, gana la primera que escribe y ambas leen la misma.
    sqlx::query("INSERT INTO settings (key, value) VALUES (?, ?) ON CONFLICT(key) DO NOTHING")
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
        let db = crate::db::connect("sqlite::memory:").await.unwrap();
        assert!(relay(&db).await.unwrap().is_none());
        assert_eq!(inbound_mode(&db).await.unwrap(), InboundMode::Smtp);
        let r = Relay { host: "smtp.ejemplo.com".into(), port: 587, username: "u".into(), password: "p".into(), security: Security::Starttls };
        set(&db, RELAY, &r).await.unwrap();
        assert_eq!(relay(&db).await.unwrap().unwrap().port, 587);
        let a = inbound_secret(&db).await.unwrap();
        assert_eq!(a.len(), 64);
        assert_eq!(inbound_secret(&db).await.unwrap(), a);
        remove(&db, RELAY).await.unwrap();
        assert!(relay(&db).await.unwrap().is_none());
    }
}
