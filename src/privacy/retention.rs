//! Registros mínimos: cuánto tiempo guarda RustMail las direcciones IP.
//!
//! Ajuste de la organización «Retención de IPs» (Administración → Privacidad): 0 (no registrar
//! IPs), 7, 30 (por defecto) o 90 días. Afecta a:
//! - `messages.remote_ip`: IP del servidor que nos entregó cada correo;
//! - `jobs.payload` de los trabajos de recepción terminados (llevan esa misma IP);
//! - `sessions.ip`: desde dónde se abrió cada sesión;
//! - `security_events.ip`: inicios de sesión y cambios de seguridad.
//!
//! Con 0 días no se escriben (se guarda NULL). En todos los casos una tarea periódica borra las
//! IP más antiguas que el plazo. Los contadores de intentos fallidos (`auth_throttle`) usan la IP
//! solo durante su ventana de 15 minutos y se borran al caducar (ver `crate::security`).

use crate::{db::Db, settings, util};
use serde::Serialize;
use std::time::Duration;
use tokio::sync::watch;

pub const KEY: &str = "privacy_ip_retention_days";
pub const DEFAULT_DAYS: i64 = 30;
pub const ALLOWED_DAYS: [i64; 4] = [0, 7, 30, 90];
const EVERY: Duration = Duration::from_secs(3600);

pub async fn retention_days(db: &Db) -> anyhow::Result<i64> {
    Ok(settings::get::<i64>(db, KEY).await?.filter(|d| ALLOWED_DAYS.contains(d)).unwrap_or(DEFAULT_DAYS))
}

pub async fn set_retention_days(db: &Db, days: i64) -> anyhow::Result<()> {
    anyhow::ensure!(ALLOWED_DAYS.contains(&days), "plazo no permitido");
    settings::set(db, KEY, &days).await
}

/// IP que se puede guardar ahora (None si la organización no registra IPs).
pub async fn storable_ip(db: &Db, ip: Option<&str>) -> Option<String> {
    let ip = ip?;
    match retention_days(db).await {
        Ok(0) => None,
        Ok(_) => Some(ip.to_string()),
        // Ante la duda (BD con problemas), no guardar.
        Err(_) => None,
    }
}

#[derive(Debug, Default, Clone, Serialize, PartialEq, Eq)]
pub struct Cleaned {
    pub messages: u64,
    pub sessions: u64,
    pub security_events: u64,
    pub jobs: u64,
}

/// Borra las IP más antiguas que el plazo configurado (con 0 días, todas).
pub async fn cleanup(db: &Db) -> anyhow::Result<Cleaned> {
    let days = retention_days(db).await?;
    cleanup_older_than(db, util::now() - days * 86400).await
}

pub async fn cleanup_older_than(db: &Db, cutoff: i64) -> anyhow::Result<Cleaned> {
    let messages = sqlx::query("UPDATE messages SET remote_ip = NULL WHERE remote_ip IS NOT NULL AND received_at <= ?")
        .bind(cutoff)
        .execute(db)
        .await?
        .rows_affected();
    let sessions = sqlx::query("UPDATE sessions SET ip = NULL WHERE ip IS NOT NULL AND created_at <= ?")
        .bind(cutoff)
        .execute(db)
        .await?
        .rows_affected();
    let security_events = sqlx::query("UPDATE security_events SET ip = NULL WHERE ip IS NOT NULL AND created_at <= ?")
        .bind(cutoff)
        .execute(db)
        .await?
        .rows_affected();
    // Trabajos de recepción ya terminados: la IP se cambia por 0.0.0.0 (sigue siendo válida si un
    // administrador reintenta el trabajo; la comprobación SPF de ese reintento fallaría, como debe).
    let jobs = sqlx::query(
        "UPDATE jobs SET payload = json_set(payload, '$.remote_ip', '0.0.0.0')
         WHERE kind = 'inbound' AND status IN ('done', 'dead') AND created_at <= ?
           AND json_valid(payload) AND json_extract(payload, '$.remote_ip') NOT IN ('0.0.0.0', '127.0.0.1')",
    )
    .bind(cutoff)
    .execute(db)
    .await?
    .rows_affected();
    Ok(Cleaned { messages, sessions, security_events, jobs })
}

/// Tarea periódica (cada hora) lanzada desde `main`.
pub async fn run_cleaner(db: Db, mut stop: watch::Receiver<bool>) {
    loop {
        match cleanup(&db).await {
            Ok(c) if c != Cleaned::default() => {
                tracing::info!(mensajes = c.messages, sesiones = c.sessions, eventos = c.security_events, trabajos = c.jobs, "IPs antiguas borradas");
            }
            Ok(_) => {}
            Err(e) => tracing::warn!(error = %e, "no se pudo limpiar las IPs antiguas"),
        }
        tokio::select! {
            _ = tokio::time::sleep(EVERY) => {}
            _ = stop.changed() => return,
        }
    }
}
