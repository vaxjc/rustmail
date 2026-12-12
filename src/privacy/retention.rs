//! Minimal logging: how long RustMail keeps IP addresses.
//!
//! Organization setting "IP retention" (Admin → Privacy): 0 (don't log
//! IPs), 7, 30 (default) or 90 days. Applies to:
//! - `messages.remote_ip`: IP of the server that delivered each message to us;
//! - `jobs.payload` of finished inbound jobs (they carry that same IP);
//! - `sessions.ip`: where each session was opened from;
//! - `security_events.ip`: sign-ins and security changes.
//!
//! With 0 days they're not written (NULL is stored). In all cases a periodic task deletes
//! IPs older than the retention period. Failed attempt records (`auth_failures`) use the IP
//! only during their window (15 minutes, one hour for recovery requests) and are deleted when they
//! expire (see `crate::security`). The audit log follows the same IP retention (see `crate::audit`).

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
    anyhow::ensure!(ALLOWED_DAYS.contains(&days), "retention period not allowed");
    settings::set(db, KEY, &days).await
}

/// IP that may be stored now (None if the organization doesn't log IPs).
pub async fn storable_ip(db: &Db, ip: Option<&str>) -> Option<String> {
    let ip = ip?;
    match retention_days(db).await {
        Ok(0) => None,
        Ok(_) => Some(ip.to_string()),
        // When in doubt (DB having problems), don't store.
        Err(_) => None,
    }
}

#[derive(Debug, Default, Clone, Serialize, PartialEq, Eq)]
pub struct Cleaned {
    pub messages: u64,
    pub sessions: u64,
    pub security_events: u64,
    pub jobs: u64,
    pub audit_log: u64,
}

/// Deletes IPs older than the configured period (with 0 days, all of them).
pub async fn cleanup(db: &Db) -> anyhow::Result<Cleaned> {
    let days = retention_days(db).await?;
    cleanup_older_than(db, util::now() - days * 86400).await
}

pub async fn cleanup_older_than(db: &Db, cutoff: i64) -> anyhow::Result<Cleaned> {
    let messages = sqlx::query("UPDATE messages SET remote_ip = NULL WHERE remote_ip IS NOT NULL AND received_at <= $1")
        .bind(cutoff)
        .execute(db)
        .await?
        .rows_affected();
    let sessions = sqlx::query("UPDATE sessions SET ip = NULL WHERE ip IS NOT NULL AND created_at <= $1")
        .bind(cutoff)
        .execute(db)
        .await?
        .rows_affected();
    let security_events = sqlx::query("UPDATE security_events SET ip = NULL WHERE ip IS NOT NULL AND created_at <= $1")
        .bind(cutoff)
        .execute(db)
        .await?
        .rows_affected();
    // Only the value is rewritten (the rest of the JSON keeps its exact text); the WHERE clause checks
    // that the payload is a JSON object whose remote_ip still needs it.
    // Finished inbound jobs: the IP is replaced with 0.0.0.0 (still valid if an
    // administrator retries the job; the SPF check of that retry would fail, as it should).
    let jobs = sqlx::query(
        "UPDATE jobs SET payload = regexp_replace(payload, '\"remote_ip\"\\s*:\\s*\"[^\"]*\"', '\"remote_ip\":\"0.0.0.0\"')
         WHERE kind = 'inbound' AND status IN ('done', 'dead') AND created_at <= $1
           AND CASE WHEN pg_input_is_valid(payload, 'jsonb') AND jsonb_typeof(payload::jsonb) = 'object'
                    THEN payload::jsonb->>'remote_ip' NOT IN ('0.0.0.0', '127.0.0.1') ELSE FALSE END",
    )
    .bind(cutoff)
    .execute(db)
    .await?
    .rows_affected();
    let audit_log = sqlx::query("UPDATE audit_log SET ip = NULL WHERE ip IS NOT NULL AND created_at <= $1")
        .bind(cutoff)
        .execute(db)
        .await?
        .rows_affected();
    Ok(Cleaned { messages, sessions, security_events, jobs, audit_log })
}

/// Periodic task (hourly) started from `main`.
pub async fn run_cleaner(db: Db, mut stop: watch::Receiver<bool>) {
    loop {
        // Audit log entries older than its retention period (Admin → Audit log).
        if let Err(e) = crate::audit::purge(&db).await {
            tracing::warn!(error = %e, "could not purge old audit log entries");
        }
        match cleanup(&db).await {
            Ok(c) if c != Cleaned::default() => {
                tracing::info!(messages = c.messages, sessions = c.sessions, events = c.security_events, jobs = c.jobs, "old IPs deleted");
            }
            Ok(_) => {}
            Err(e) => tracing::warn!(error = %e, "could not clean up old IPs"),
        }
        tokio::select! {
            _ = tokio::time::sleep(EVERY) => {}
            _ = stop.changed() => return,
        }
    }
}
