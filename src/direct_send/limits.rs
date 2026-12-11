//! Sending limits: per sender and per sender domain (hour and day), daily cap of the warm-up plan
//! for a new IP and an emergency brake on spikes (pause + notice to administrators).
//! Delivered recipients are counted, as large mailbox providers do when measuring reputation.

use super::{DirectSettings, PAUSE, PauseState};
use crate::{db::Db, settings, util};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    /// Wait until `until` without counting as a failed attempt.
    Defer {
        reason: String,
        until: i64,
    },
}

/// Today's warm-up daily cap (`None` = finished or disabled).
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

/// Can `n` more recipients from `sender` go out now?
pub async fn check(db: &Db, s: &DirectSettings, sender: &str, sender_domain: &str, n: i64) -> anyhow::Result<Verdict> {
    let now = util::now();
    let (hour, day) = (now - 3600, now - 86_400);
    let defer = |reason: String, until: i64| Ok(Verdict::Defer { reason, until });
    if !sender.is_empty() {
        let q = "SELECT COALESCE(SUM(rcpts)::bigint, 0) FROM direct_send_log WHERE sender = $1 AND at >= $2";
        if s.sender_hour > 0 && sum(db, q, sender, hour).await? + n > s.sender_hour as i64 {
            return defer(
                format!("Sender limit reached ({} recipients per hour). It will be retried automatically.", s.sender_hour),
                now + 900,
            );
        }
        if s.sender_day > 0 && sum(db, q, sender, day).await? + n > s.sender_day as i64 {
            return defer(
                format!("Sender limit reached ({} recipients per day). It will be retried automatically.", s.sender_day),
                now + 3600,
            );
        }
        let q = "SELECT COALESCE(SUM(rcpts)::bigint, 0) FROM direct_send_log WHERE sender_domain = $1 AND at >= $2";
        if s.domain_hour > 0 && sum(db, q, sender_domain, hour).await? + n > s.domain_hour as i64 {
            return defer(
                format!("Limit for domain {sender_domain} reached ({} per hour). It will be retried automatically.", s.domain_hour),
                now + 900,
            );
        }
        if s.domain_day > 0 && sum(db, q, sender_domain, day).await? + n > s.domain_day as i64 {
            return defer(
                format!("Limit for domain {sender_domain} reached ({} per day). It will be retried automatically.", s.domain_day),
                now + 3600,
            );
        }
    }
    if let Some(cap) = warmup_cap(s, now) {
        let total: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(rcpts)::bigint, 0) FROM direct_send_log WHERE at >= $1")
            .bind(day)
            .fetch_one(db)
            .await?;
        if total + n > cap as i64 {
            return defer(
                format!("IP warm-up: today's cap is {cap} recipients. The rest goes out when capacity frees up (within the next 24 h)."),
                now + 1800,
            );
        }
    }
    Ok(Verdict::Allow)
}

/// Records what was delivered (for the limits).
pub async fn record(db: &Db, sender: &str, sender_domain: &str, rcpt_domain: &str, n: i64) -> anyhow::Result<()> {
    sqlx::query("INSERT INTO direct_send_log (at, sender, sender_domain, rcpt_domain, rcpts) VALUES ($1, $2, $3, $4, $5)")
        .bind(util::now())
        .bind(sender)
        .bind(sender_domain)
        .bind(rcpt_domain)
        .bind(n)
        .execute(db)
        .await?;
    // More than 8 days aren't needed.
    sqlx::query("DELETE FROM direct_send_log WHERE at < $1").bind(util::now() - 8 * 86_400).execute(db).await?;
    Ok(())
}

pub async fn pause(db: &Db, reason: &str) -> anyhow::Result<()> {
    settings::set(db, PAUSE, &PauseState { paused: true, reason: reason.to_string(), at: util::now(), notified: false }).await
}

pub async fn resume(db: &Db) -> anyhow::Result<()> {
    settings::set(db, PAUSE, &PauseState::default()).await
}

/// Spike brake: if more recipients than `spike_10min` were queued in 10 minutes, all direct sending
/// is paused and administrators are notified by email. An administrator resumes it.
pub async fn spike_check(db: &Db, s: &DirectSettings) -> anyhow::Result<()> {
    if s.spike_10min == 0 {
        return Ok(());
    }
    let n: i64 =
        sqlx::query_scalar("SELECT COALESCE(SUM(rcpt_count)::bigint, 0) FROM direct_queue WHERE created_at >= $1 AND is_dsn = FALSE")
            .bind(util::now() - 600)
            .fetch_one(db)
            .await?;
    if n <= s.spike_10min as i64 || super::pause_state(db).await?.paused {
        return Ok(());
    }
    let top: Option<(String, i64)> = sqlx::query_as(
        "SELECT env_from, SUM(rcpt_count)::bigint AS n FROM direct_queue WHERE created_at >= $1 AND is_dsn = FALSE GROUP BY env_from ORDER BY n DESC LIMIT 1",
    )
    .bind(util::now() - 600)
    .fetch_optional(db)
    .await?;
    let who = top.map(|(f, n)| format!(" The sender with the most sends is {f} ({n} recipients).")).unwrap_or_default();
    let reason = format!(
        "Sending spike: {n} recipients in 10 minutes (the threshold is {}).{who} It may be a compromised account. \
         Check the queue and resume sending from Admin → Sending and receiving.",
        s.spike_10min
    );
    pause(db, &reason).await?;
    // The email notice to administrators is sent by the delivery engine (it sees `notified = false`).
    tracing::error!(n, "direct sending paused due to a sending spike");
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
