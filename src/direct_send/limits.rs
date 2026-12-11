//! Límites de envío: por remitente y por dominio remitente (hora y día), tope diario del plan de
//! calentamiento de una IP nueva y freno de emergencia ante picos (pausa + aviso a los administradores).
//! Se cuentan destinatarios entregados, como hacen los grandes buzones al medir reputación.

use super::{DirectSettings, PAUSE, PauseState};
use crate::{db::Db, settings, util};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    /// Se espera hasta `until` sin contar como intento fallido.
    Defer { reason: String, until: i64 },
}

/// Tope diario del calentamiento para hoy (`None` = terminado o desactivado).
pub fn warmup_cap(s: &DirectSettings, now: i64) -> Option<u32> {
    if !s.warmup || s.warmup_schedule.is_empty() {
        return None;
    }
    let day = ((now - s.warmup_started_at.unwrap_or(now)).max(0) / 86_400) as usize;
    s.warmup_schedule.get(day).copied()
}

async fn sum(db: &Db, sql: &'static str, key: &str, since: i64) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(sql).bind(key).bind(since).fetch_one(db).await?)
}

/// ¿Pueden salir ya `n` destinatarios más de `sender`?
pub async fn check(db: &Db, s: &DirectSettings, sender: &str, sender_domain: &str, n: i64) -> anyhow::Result<Verdict> {
    let now = util::now();
    let (hour, day) = (now - 3600, now - 86_400);
    let defer = |reason: String, until: i64| Ok(Verdict::Defer { reason, until });
    if !sender.is_empty() {
        let q = "SELECT COALESCE(SUM(rcpts), 0) FROM direct_send_log WHERE sender = ? AND at >= ?";
        if s.sender_hour > 0 && sum(db, q, sender, hour).await? + n > s.sender_hour as i64 {
            return defer(format!("Límite por remitente alcanzado ({} destinatarios por hora). Se reintentará solo.", s.sender_hour), now + 900);
        }
        if s.sender_day > 0 && sum(db, q, sender, day).await? + n > s.sender_day as i64 {
            return defer(format!("Límite por remitente alcanzado ({} destinatarios al día). Se reintentará solo.", s.sender_day), now + 3600);
        }
        let q = "SELECT COALESCE(SUM(rcpts), 0) FROM direct_send_log WHERE sender_domain = ? AND at >= ?";
        if s.domain_hour > 0 && sum(db, q, sender_domain, hour).await? + n > s.domain_hour as i64 {
            return defer(format!("Límite del dominio {sender_domain} alcanzado ({} por hora). Se reintentará solo.", s.domain_hour), now + 900);
        }
        if s.domain_day > 0 && sum(db, q, sender_domain, day).await? + n > s.domain_day as i64 {
            return defer(format!("Límite del dominio {sender_domain} alcanzado ({} al día). Se reintentará solo.", s.domain_day), now + 3600);
        }
    }
    if let Some(cap) = warmup_cap(s, now) {
        let total: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(rcpts), 0) FROM direct_send_log WHERE at >= ?").bind(day).fetch_one(db).await?;
        if total + n > cap as i64 {
            return defer(
                format!("Calentamiento de la IP: hoy el tope es {cap} destinatarios. El resto sale cuando se libere cupo (las 24 h siguientes)."),
                now + 1800,
            );
        }
    }
    Ok(Verdict::Allow)
}

/// Apunta lo entregado (para los límites).
pub async fn record(db: &Db, sender: &str, sender_domain: &str, rcpt_domain: &str, n: i64) -> anyhow::Result<()> {
    sqlx::query("INSERT INTO direct_send_log (at, sender, sender_domain, rcpt_domain, rcpts) VALUES (?, ?, ?, ?, ?)")
        .bind(util::now())
        .bind(sender)
        .bind(sender_domain)
        .bind(rcpt_domain)
        .bind(n)
        .execute(db)
        .await?;
    // Más de 8 días no se necesitan.
    sqlx::query("DELETE FROM direct_send_log WHERE at < ?").bind(util::now() - 8 * 86_400).execute(db).await?;
    Ok(())
}

pub async fn pause(db: &Db, reason: &str) -> anyhow::Result<()> {
    settings::set(db, PAUSE, &PauseState { paused: true, reason: reason.to_string(), at: util::now(), notified: false }).await
}

pub async fn resume(db: &Db) -> anyhow::Result<()> {
    settings::set(db, PAUSE, &PauseState::default()).await
}

/// Freno ante picos: si en 10 minutos se han encolado más destinatarios que `spike_10min`, se pausa
/// todo el envío directo y se avisa por correo a los administradores. Lo reanuda un administrador.
pub async fn spike_check(db: &Db, s: &DirectSettings) -> anyhow::Result<()> {
    if s.spike_10min == 0 {
        return Ok(());
    }
    let n: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(rcpt_count), 0) FROM direct_queue WHERE created_at >= ? AND is_dsn = 0")
        .bind(util::now() - 600)
        .fetch_one(db)
        .await?;
    if n <= s.spike_10min as i64 || super::pause_state(db).await?.paused {
        return Ok(());
    }
    let top: Option<(String, i64)> = sqlx::query_as(
        "SELECT env_from, SUM(rcpt_count) AS n FROM direct_queue WHERE created_at >= ? AND is_dsn = 0 GROUP BY env_from ORDER BY n DESC LIMIT 1",
    )
    .bind(util::now() - 600)
    .fetch_optional(db)
    .await?;
    let who = top.map(|(f, n)| format!(" El remitente con más envíos es {f} ({n} destinatarios).")).unwrap_or_default();
    let reason = format!(
        "Pico de envío: {n} destinatarios en 10 minutos (el umbral es {}).{who} Puede ser una cuenta comprometida. \
         Revisa la cola y reanuda el envío desde Administración → Envío y recepción.",
        s.spike_10min
    );
    pause(db, &reason).await?;
    // El aviso por correo a los administradores lo manda el motor de entrega (ve `notified = false`).
    tracing::error!(n, "envío directo pausado por un pico de envío");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warmup_days() {
        let s = DirectSettings { warmup_started_at: Some(0), warmup_schedule: vec![10, 20], ..Default::default() };
        assert_eq!(warmup_cap(&s, 100), Some(10));
        assert_eq!(warmup_cap(&s, 86_400 + 5), Some(20));
        assert_eq!(warmup_cap(&s, 3 * 86_400), None, "terminado");
        assert_eq!(warmup_cap(&DirectSettings { warmup: false, ..s }, 0), None);
    }
}
