use std::{net::SocketAddr, path::PathBuf};

/// Configuration from environment variables, with safe defaults.
#[derive(Clone, Debug)]
pub struct Config {
    pub smtp_addr: SocketAddr,
    /// Name we introduce ourselves with in the SMTP greeting and in Authentication-Results.
    pub hostname: String,
    pub database_url: String,
    pub blob_dir: PathBuf,
    pub limits: SmtpLimits,
    /// Verify SPF/DKIM/DMARC via DNS. Disabled in tests and in offline development.
    pub verify_auth: bool,
    pub workers: usize,
    pub http_addr: SocketAddr,
    /// Public URL for links (invitations, meetings).
    pub base_url: String,
    /// SMTP relay for external mail: `smtp://user:password@host:587` (or `smtps://`).
    pub relay_url: Option<String>,
    pub web_dir: PathBuf,
    /// JSON list of ICE servers (STUN/TURN) for meetings.
    pub ice_servers: serde_json::Value,
    pub secure_cookies: bool,
}

#[derive(Clone, Debug)]
pub struct SmtpLimits {
    pub max_message_bytes: usize,
    pub max_recipients: usize,
    pub max_clients: usize,
    pub max_connections_per_ip: usize,
    pub idle_timeout_secs: u64,
    /// Invalid commands allowed before dropping the connection (anti-abuse).
    pub max_errors: usize,
}

impl Default for SmtpLimits {
    fn default() -> Self {
        Self {
            max_message_bytes: 25 * 1024 * 1024,
            max_recipients: 50,
            max_clients: 500,
            max_connections_per_ip: 10,
            idle_timeout_secs: 60,
            max_errors: 10,
        }
    }
}

/// Default database (local PostgreSQL, database and role `rustmail`). Set `RUSTMAIL_DATABASE_URL`.
pub const DEFAULT_DATABASE_URL: &str = "postgres://rustmail@localhost:5432/rustmail";

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        let var = |k: &str, d: &str| crate::envvar::var(k).unwrap_or_else(|_| d.to_string());
        let mut limits = SmtpLimits::default();
        if let Ok(v) = crate::envvar::var("RUSTMAIL_MAX_MESSAGE_BYTES") {
            limits.max_message_bytes = v.parse()?;
        }
        Ok(Self {
            smtp_addr: var("RUSTMAIL_SMTP_ADDR", "0.0.0.0:2525").parse()?,
            hostname: var("RUSTMAIL_HOSTNAME", "mx.localhost"),
            database_url: var("RUSTMAIL_DATABASE_URL", DEFAULT_DATABASE_URL),
            blob_dir: var("RUSTMAIL_BLOB_DIR", "data/blobs").into(),
            limits,
            verify_auth: var("RUSTMAIL_VERIFY_AUTH", "true") == "true",
            workers: var("RUSTMAIL_WORKERS", "4").parse()?,
            http_addr: var("RUSTMAIL_HTTP_ADDR", "127.0.0.1:8080").parse()?,
            base_url: var("RUSTMAIL_BASE_URL", "http://localhost:8080"),
            relay_url: crate::envvar::var("RUSTMAIL_RELAY_URL").ok().filter(|v| !v.is_empty()),
            web_dir: var("RUSTMAIL_WEB_DIR", "web/dist").into(),
            ice_servers: serde_json::from_str(&var("RUSTMAIL_ICE_SERVERS", r#"[{"urls":["stun:stun.cloudflare.com:3478"]}]"#))?,
            secure_cookies: var("RUSTMAIL_BASE_URL", "http://").starts_with("https://"),
        })
    }
}
