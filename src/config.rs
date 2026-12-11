use std::{net::SocketAddr, path::PathBuf};

/// Configuración por variables de entorno, con valores por defecto seguros.
#[derive(Clone, Debug)]
pub struct Config {
    pub smtp_addr: SocketAddr,
    /// Nombre con el que nos presentamos en el saludo SMTP y en Authentication-Results.
    pub hostname: String,
    pub database_url: String,
    pub blob_dir: PathBuf,
    pub limits: SmtpLimits,
    /// Verificar SPF/DKIM/DMARC por DNS. Se desactiva en tests y en desarrollo sin red.
    pub verify_auth: bool,
    pub workers: usize,
    pub http_addr: SocketAddr,
    /// URL pública para enlaces (invitaciones, reuniones).
    pub base_url: String,
    /// Relay SMTP para correo externo: `smtp://usuario:clave@host:587` (o `smtps://`).
    pub relay_url: Option<String>,
    pub web_dir: PathBuf,
    /// Lista JSON de servidores ICE (STUN/TURN) para las reuniones.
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
    /// Comandos inválidos permitidos antes de cortar la conexión (anti-abuso).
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

/// Base de datos por defecto (relativa al directorio de trabajo).
pub const DEFAULT_DATABASE_URL: &str = "sqlite://data/rustmail.db?mode=rwc";
/// Nombre de la BD antes de llamarse RustMail (crate `mailcore`).
const LEGACY_DB_FILE: &str = "mailcore.db";

/// Si la URL apunta a `…/rustmail.db` y ese archivo no existe pero sí `…/mailcore.db` en la misma
/// carpeta (instalación anterior al cambio de nombre), usa el antiguo y lo avisa.
pub fn legacy_db_fallback(url: &str) -> String {
    let Some(file) = crate::crypto::kek::db_file(url) else { return url.to_string() };
    if file.exists() || file.file_name().and_then(|n| n.to_str()) != Some("rustmail.db") {
        return url.to_string();
    }
    let old = file.with_file_name(LEGACY_DB_FILE);
    if !old.exists() {
        return url.to_string();
    }
    crate::envvar::notice(&format!("se usa la base de datos antigua {} (renómbrala a {} o define RUSTMAIL_DATABASE_URL)", old.display(), file.display()));
    let (old_s, new_s) = (old.to_string_lossy().into_owned(), file.to_string_lossy().into_owned());
    url.replacen(&new_s, &old_s, 1)
}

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
            database_url: legacy_db_fallback(&var("RUSTMAIL_DATABASE_URL", DEFAULT_DATABASE_URL)),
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
