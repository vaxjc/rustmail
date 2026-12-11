//! Límites de envío de la organización: destinatarios por mensaje, tiempo mínimo entre envíos y cupo
//! diario por usuario. Se aplican en `send::send_message_ext`, por donde pasan la web, la API, el MCP,
//! la CLI (que usa la API), las invitaciones del calendario y los envíos programados.
//!
//! Una cuenta robada o un script mal hecho no puede convertir RustMail en un emisor de spam: el cupo
//! cuenta destinatarios (cada uno es una entrega) en las últimas 24 horas, ventana deslizante.

use crate::{db::Db, send::SendError, settings, users::User, util};
use serde::{Deserialize, Serialize};

pub const KEY: &str = "send_limits";
pub const DEFAULT_MAX_RECIPIENTS: u32 = 100;
pub const DEFAULT_MIN_INTERVAL_SECS: u32 = 0;
pub const DEFAULT_DAILY_RECIPIENTS: u32 = 1000;
/// Topes de lo que el administrador puede configurar.
pub const MAX_RECIPIENTS_CAP: u32 = 1000;
pub const MAX_INTERVAL_CAP: u32 = 3600;
pub const MAX_DAILY_CAP: u32 = 100_000;
const DAY: i64 = 24 * 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendLimits {
    /// Destinatarios (Para + CC + CCO) por mensaje.
    #[serde(default = "d_max")]
    pub max_recipients: u32,
    /// Segundos mínimos entre dos envíos del mismo usuario. 0 = sin límite.
    #[serde(default)]
    pub min_interval_secs: u32,
    /// Destinatarios por usuario en 24 horas. 0 = sin límite.
    #[serde(default = "d_daily")]
    pub daily_recipients: u32,
}

fn d_max() -> u32 {
    DEFAULT_MAX_RECIPIENTS
}
fn d_daily() -> u32 {
    DEFAULT_DAILY_RECIPIENTS
}

impl Default for SendLimits {
    fn default() -> Self {
        Self { max_recipients: DEFAULT_MAX_RECIPIENTS, min_interval_secs: DEFAULT_MIN_INTERVAL_SECS, daily_recipients: DEFAULT_DAILY_RECIPIENTS }
    }
}

impl SendLimits {
    /// Comprueba los valores que llegan del panel. `Err` lleva el mensaje para el administrador.
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=MAX_RECIPIENTS_CAP).contains(&self.max_recipients) {
            return Err(format!("Los destinatarios por mensaje deben estar entre 1 y {MAX_RECIPIENTS_CAP}"));
        }
        if self.min_interval_secs > MAX_INTERVAL_CAP {
            return Err(format!("El tiempo entre envíos no puede pasar de {MAX_INTERVAL_CAP} segundos"));
        }
        if self.daily_recipients > MAX_DAILY_CAP {
            return Err(format!("El cupo diario no puede pasar de {MAX_DAILY_CAP} destinatarios (0 = sin límite)"));
        }
        if self.daily_recipients != 0 && self.daily_recipients < self.max_recipients {
            return Err("El cupo diario no puede ser menor que los destinatarios por mensaje".into());
        }
        Ok(())
    }
}

pub async fn get(db: &Db) -> anyhow::Result<SendLimits> {
    Ok(settings::get(db, KEY).await?.unwrap_or_default())
}

pub async fn set(db: &Db, l: &SendLimits) -> anyhow::Result<()> {
    settings::set(db, KEY, l).await
}

fn limit(msg: String) -> SendError {
    SendError::Invalid(msg)
}

fn rate_limited(msg: String, retry_after: Option<i64>) -> SendError {
    SendError::RateLimited { msg, retry_after: retry_after.map(|s| s.max(1)) }
}

fn plural(n: i64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// «dentro de 3 h 5 min» / «dentro de 40 s».
fn wait_text(secs: i64) -> String {
    let secs = secs.max(1);
    if secs < 60 {
        return format!("dentro de {}", plural(secs, "segundo", "segundos"));
    }
    let mins = (secs + 59) / 60;
    let (h, m) = (mins / 60, mins % 60);
    match (h, m) {
        (0, m) => format!("dentro de {m} min"),
        (h, 0) => format!("dentro de {h} h"),
        (h, m) => format!("dentro de {h} h {m} min"),
    }
}

/// Destinatarios de un mensaje frente al máximo de la organización.
pub async fn check_recipients(db: &Db, n: usize) -> Result<(), SendError> {
    let l = get(db).await?;
    if n > l.max_recipients as usize {
        return Err(limit(format!(
            "Demasiados destinatarios: has puesto {n} y el máximo por mensaje es {}. Divide el envío en varios mensajes o usa una lista de distribución.",
            l.max_recipients
        )));
    }
    Ok(())
}

/// Ritmo y cupo diario del usuario antes de enviar `n` destinatarios más.
pub async fn check_rate(db: &Db, user: &User, n: usize) -> Result<(), SendError> {
    let l = get(db).await?;
    let now = util::now();
    if l.min_interval_secs > 0 {
        let last: Option<i64> = sqlx::query_scalar("SELECT MAX(sent_at) FROM send_log WHERE user_id = ?")
            .bind(&user.id)
            .fetch_one(db)
            .await
            .map_err(anyhow::Error::from)?;
        if let Some(last) = last {
            let wait = last + l.min_interval_secs as i64 - now;
            if wait > 0 {
                return Err(rate_limited(
                    format!(
                        "Espera {} antes de enviar otro mensaje: tu organización limita el ritmo de envío a uno cada {}.",
                        plural(wait, "segundo", "segundos"),
                        plural(l.min_interval_secs as i64, "segundo", "segundos")
                    ),
                    Some(wait),
                ));
            }
        }
    }
    if l.daily_recipients > 0 {
        let used: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(recipients), 0) FROM send_log WHERE user_id = ? AND sent_at > ?")
            .bind(&user.id)
            .bind(now - DAY)
            .fetch_one(db)
            .await
            .map_err(anyhow::Error::from)?;
        let cap = l.daily_recipients as i64;
        if used + n as i64 > cap {
            // Cuándo habrá sitio: al salir de la ventana los envíos más antiguos.
            let rows: Vec<(i64, i64)> = sqlx::query_as("SELECT sent_at, recipients FROM send_log WHERE user_id = ? AND sent_at > ? ORDER BY sent_at")
                .bind(&user.id)
                .bind(now - DAY)
                .fetch_all(db)
                .await
                .map_err(anyhow::Error::from)?;
            let mut left = used + n as i64 - cap;
            let mut free_at = now + DAY;
            for (at, r) in rows {
                left -= r;
                if left <= 0 {
                    free_at = at + DAY;
                    break;
                }
            }
            // Un mensaje con más destinatarios que todo el cupo no cabe nunca: sin `Retry-After`.
            let retry = (n as i64 <= cap).then_some(free_at - now);
            let when = match retry {
                None => "cuando lo amplíe un administrador".to_string(),
                Some(secs) => wait_text(secs),
            };
            return Err(rate_limited(
                format!(
                    "Has alcanzado el límite diario de envío de tu organización ({} en 24 horas; llevas {used}). Podrás enviar de nuevo {when}.",
                    plural(cap, "destinatario", "destinatarios")
                ),
                retry,
            ));
        }
    }
    Ok(())
}

/// Apunta un envío hecho (y borra lo que ya no cuenta para ninguna ventana).
pub async fn record(db: &Db, user: &User, n: usize) -> anyhow::Result<()> {
    let now = util::now();
    sqlx::query("INSERT INTO send_log (user_id, sent_at, recipients) VALUES (?, ?, ?)")
        .bind(&user.id)
        .bind(now)
        .bind(n as i64)
        .execute(db)
        .await?;
    sqlx::query("DELETE FROM send_log WHERE user_id = ? AND sent_at <= ?").bind(&user.id).bind(now - 2 * DAY).execute(db).await?;
    Ok(())
}

/// Uso del usuario en las últimas 24 horas (destinatarios).
pub async fn used_today(db: &Db, user_id: &str) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar("SELECT COALESCE(SUM(recipients), 0) FROM send_log WHERE user_id = ? AND sent_at > ?")
        .bind(user_id)
        .bind(util::now() - DAY)
        .fetch_one(db)
        .await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation_and_text() {
        assert!(SendLimits::default().validate().is_ok());
        assert!(SendLimits { max_recipients: 0, ..Default::default() }.validate().is_err());
        assert!(SendLimits { max_recipients: 5000, ..Default::default() }.validate().is_err());
        assert!(SendLimits { min_interval_secs: 7200, ..Default::default() }.validate().is_err());
        assert!(SendLimits { daily_recipients: 50, ..Default::default() }.validate().is_err());
        assert!(SendLimits { daily_recipients: 0, ..Default::default() }.validate().is_ok());
        assert_eq!(wait_text(30), "dentro de 30 segundos");
        assert_eq!(wait_text(3600 + 5 * 60), "dentro de 1 h 5 min");
        assert_eq!(wait_text(7200), "dentro de 2 h");
        // Valores guardados antes de un campo nuevo: el que falta toma su valor por defecto.
        let l: SendLimits = serde_json::from_str(r#"{"max_recipients": 20}"#).unwrap();
        assert_eq!(l, SendLimits { max_recipients: 20, ..Default::default() });
    }
}
