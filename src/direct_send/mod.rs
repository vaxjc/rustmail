//! Envío desde el propio servidor («entrega directa»), sin relay ni Postfix.
//!
//! Flujo: `send::deliver_remote` (modo `direct`) o el servidor de envío autenticado (rol `relay`)
//! llaman a [`enqueue`], que crea una fila de `direct_queue` por dominio de destino. El
//! [`engine::Engine`] las reparte: límites por remitente/dominio y calentamiento de la IP, firma
//! DKIM, MTA-STS, MX por preferencia (o A/AAAA si no hay MX), STARTTLS, reintentos con espera
//! creciente hasta ~5 días y aviso de no entrega (DSN, en español) al remitente.
//!
//! Piezas: [`net`] (DNS y red, con un doble para pruebas), [`client`] (cliente SMTP),
//! [`dkim`], [`mta_sts`], [`limits`], [`dsn`], [`readiness`] («¿Puede este servidor enviar
//! correo?») y [`submission`] (587/465 con usuario y contraseña para el rol `relay`).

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

/// Claves de la tabla `settings`.
pub const SEND_MODE: &str = "send_mode";
pub const DIRECT_SETTINGS: &str = "direct_send";
pub const PAUSE: &str = "direct_pause";
pub const ROLE: &str = "server_role";

/// Cómo sale el correo hacia Internet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SendMode {
    /// A través de un proveedor (Amazon SES, Cloudflare, ZeptoMail, otro SMTP).
    #[default]
    Relay,
    /// Este servidor entrega directamente en los MX de destino.
    Direct,
}

/// Papel de esta instalación.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// RustMail completa: correo, calendario, reuniones…
    #[default]
    Full,
    /// Servidor de envío dedicado para otras instalaciones de RustMail.
    Relay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum IpFamily {
    /// Solo IPv4 (por defecto: muchas IPv6 de VPS no tienen PTR y los grandes buzones las rechazan).
    #[default]
    Ipv4,
    Ipv6,
    Both,
}

/// Ajustes del envío directo (Administración → Envío y recepción).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DirectSettings {
    /// Nombre en EHLO; vacío = el nombre del servidor de correo (`RUSTMAIL_HOSTNAME`).
    pub ehlo_name: String,
    pub ip_family: IpFamily,
    /// IP de origen opcional (debe estar en este servidor; con Docker requiere red del host).
    pub bind_ipv4: String,
    pub bind_ipv6: String,
    /// IP pública si la detección automática no sirve (NAT).
    pub public_ip: String,
    /// Conexiones simultáneas por dominio de destino.
    pub per_destination: u32,
    /// Entregas simultáneas en total.
    pub concurrency: u32,
    /// Destinatarios por hora y por día para cada remitente y cada dominio remitente (0 = sin límite).
    pub sender_hour: u32,
    pub sender_day: u32,
    pub domain_hour: u32,
    pub domain_day: u32,
    /// Plan de calentamiento de la IP: tope diario de destinatarios, día a día.
    pub warmup: bool,
    pub warmup_schedule: Vec<u32>,
    pub warmup_started_at: Option<i64>,
    /// Pico: si en 10 minutos se encolan más destinatarios que esto, se pausa todo y se avisa.
    pub spike_10min: u32,
    /// Tiempo máximo en cola antes de rendirse y avisar al remitente.
    pub max_age_hours: u32,
    /// Aviso de «retrasado» al remitente tras estas horas (0 = no avisar).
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
    /// Comprueba lo que llega de la administración. Devuelve un mensaje en español si algo no vale.
    pub fn validate(&self) -> Result<(), String> {
        if !self.ehlo_name.is_empty() && !util::valid_domain(&self.ehlo_name) {
            return Err("El nombre EHLO debe ser un nombre de dominio completo, p. ej. mail.empresa.com".into());
        }
        for (ip, v4) in [(&self.bind_ipv4, true), (&self.bind_ipv6, false)] {
            if !ip.is_empty() {
                match ip.parse::<std::net::IpAddr>() {
                    Ok(a) if a.is_ipv4() == v4 => {}
                    _ => return Err(format!("«{ip}» no es una dirección {} válida", if v4 { "IPv4" } else { "IPv6" })),
                }
            }
        }
        if !self.public_ip.is_empty() && self.public_ip.parse::<std::net::IpAddr>().is_err() {
            return Err("La IP pública no es válida".into());
        }
        if !(1..=20).contains(&self.per_destination) {
            return Err("Las conexiones por destino deben estar entre 1 y 20".into());
        }
        if !(1..=200).contains(&self.concurrency) {
            return Err("Las entregas simultáneas deben estar entre 1 y 200".into());
        }
        if !(1..=720).contains(&self.max_age_hours) {
            return Err("El tiempo máximo en cola debe estar entre 1 y 720 horas".into());
        }
        if self.warmup_schedule.len() > 60 || self.warmup_schedule.contains(&0) {
            return Err("El plan de calentamiento admite hasta 60 días con valores mayores que 0".into());
        }
        Ok(())
    }

    pub fn ehlo<'a>(&'a self, hostname: &'a str) -> &'a str {
        if self.ehlo_name.is_empty() { hostname } else { &self.ehlo_name }
    }
}

/// Pausa del envío (por un pico o a mano).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PauseState {
    pub paused: bool,
    pub reason: String,
    pub at: i64,
    /// Ya se avisó por correo a los administradores.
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

/// Cambia el modo de envío. Al pasar a directo por primera vez empieza el calentamiento de la IP.
pub async fn set_send_mode(db: &Db, mode: SendMode) -> anyhow::Result<()> {
    settings::set(db, SEND_MODE, &mode).await?;
    if mode == SendMode::Direct {
        let mut s = direct_settings(db).await?;
        if s.warmup_started_at.is_none() {
            s.warmup_started_at = Some(util::now());
            settings::set(db, DIRECT_SETTINGS, &s).await?;
        }
        // Claves DKIM para todos los dominios de la organización (si aún no las tienen).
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

/// Lee al arrancar las variables del instalador (ver docs/configuracion.md):
/// `RUSTMAIL_ROLE`, `RUSTMAIL_SEND_MODE`/`RUSTMAIL_SEND`, `RUSTMAIL_DIRECT_*`,
/// `RUSTMAIL_PUBLIC_IP` y la credencial inicial `RUSTMAIL_SUBMISSION_USER`/`_PASSWORD`.
/// Lo guardado desde la web manda, salvo el rol, que siempre viene del entorno.
pub async fn init_from_env(db: &Db) -> anyhow::Result<Role> {
    let role = match env(&["RUSTMAIL_ROLE"]).as_deref() {
        Some("relay") => Role::Relay,
        Some("full") | None => Role::Full,
        Some(other) => anyhow::bail!("RUSTMAIL_ROLE debe ser «full» o «relay» (no «{other}»)"),
    };
    settings::set(db, ROLE, &role).await?;
    let stored: Option<SendMode> = settings::get(db, SEND_MODE).await?;
    if role == Role::Relay {
        // Un servidor de envío dedicado siempre entrega directamente.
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
        for (key, field) in [("RUSTMAIL_DIRECT_BIND_IPV4", &mut s.bind_ipv4), ("RUSTMAIL_DIRECT_BIND_IPV6", &mut s.bind_ipv6), ("RUSTMAIL_PUBLIC_IP", &mut s.public_ip)] {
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
            submission::create_credential(db, &user, &pass, &domains, Some("Creada por el instalador")).await?;
            tracing::info!(user, "credencial de envío creada desde el entorno");
        }
    }
    Ok(role)
}

/// Destinatario dentro de una fila de la cola.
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

/// Pone en la cola directa un mensaje ya guardado en el almacén. Idempotente: el mismo
/// (blob, remitente, destinatarios) no se encola dos veces. Devuelve cuántas filas nuevas hay.
pub async fn enqueue(db: &Db, blob_key: &str, size: usize, from: &str, recipients: &[String], source: &str) -> anyhow::Result<usize> {
    enqueue_ext(db, blob_key, size, from, recipients, source, false).await
}

pub(crate) async fn enqueue_ext(db: &Db, blob_key: &str, size: usize, from: &str, recipients: &[String], source: &str, is_dsn: bool) -> anyhow::Result<usize> {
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
             VALUES (?, ?, ?, ?, ?, ?, ?, 'queued', ?, ?, ?, ?, ?, ?, ?, ?)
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

/// Enganche de `send::deliver_remote` en modo directo: guarda en la cola directa (sin red).
pub async fn enqueue_outbound(db: &Db, blobs: &dyn BlobStore, blob_key: &str, from: &str, recipients: &[String]) -> anyhow::Result<()> {
    let size = blobs.get(blob_key).await.map(|b| b.len()).unwrap_or(0);
    let n = enqueue(db, blob_key, size, from, recipients, "local").await?;
    tracing::info!(rcpts = recipients.len(), filas = n, "correo externo en la cola de entrega directa");
    Ok(())
}
