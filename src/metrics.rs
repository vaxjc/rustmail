//! Metrics in the Prometheus text format (`GET /metrics`).
//!
//! Counters live in memory and start at zero when the process starts (Prometheus handles the reset);
//! the rest (queues, sessions, suppressions) is read from the database on each scrape.

use crate::db::Db;
use std::{
    fmt::Write as _,
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

static START: OnceLock<Instant> = OnceLock::new();

static RECEIVED_SMTP: AtomicU64 = AtomicU64::new(0);
static RECEIVED_HTTP: AtomicU64 = AtomicU64::new(0);
static SENT_RELAY: AtomicU64 = AtomicU64::new(0);
static SENT_DIRECT: AtomicU64 = AtomicU64::new(0);
static FAIL_RELAY_TEMP: AtomicU64 = AtomicU64::new(0);
static FAIL_RELAY_PERM: AtomicU64 = AtomicU64::new(0);
static FAIL_DIRECT_TEMP: AtomicU64 = AtomicU64::new(0);
static FAIL_DIRECT_PERM: AtomicU64 = AtomicU64::new(0);

/// Marks the process start (uptime). Idempotent.
pub fn mark_start() {
    START.get_or_init(Instant::now);
}

/// A message accepted from the Internet: `via` = `smtp` or `http` (the Cloudflare Worker).
pub fn count_received(via: &str) {
    match via {
        "http" => &RECEIVED_HTTP,
        _ => &RECEIVED_SMTP,
    }
    .fetch_add(1, Ordering::Relaxed);
}

/// Recipients handed over for delivery: `via` = `relay` or `direct` (accepted by the destination MX).
pub fn count_sent(via: &str, n: u64) {
    match via {
        "direct" => &SENT_DIRECT,
        _ => &SENT_RELAY,
    }
    .fetch_add(n, Ordering::Relaxed);
}

/// A failed delivery attempt (`permanent` = it won't be retried).
pub fn count_failure(via: &str, permanent: bool) {
    match (via, permanent) {
        ("direct", true) => &FAIL_DIRECT_PERM,
        ("direct", false) => &FAIL_DIRECT_TEMP,
        (_, true) => &FAIL_RELAY_PERM,
        (_, false) => &FAIL_RELAY_TEMP,
    }
    .fetch_add(1, Ordering::Relaxed);
}

fn label(v: &str) -> String {
    v.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n")
}

fn head(out: &mut String, name: &str, kind: &str, help: &str) {
    let _ = writeln!(out, "# HELP {name} {help}");
    let _ = writeln!(out, "# TYPE {name} {kind}");
}

/// The whole exposition, ready to serve as `text/plain; version=0.0.4`.
pub async fn render(db: &Db) -> anyhow::Result<String> {
    let mut out = String::new();
    let now = crate::util::now();

    head(&mut out, "rustmail_uptime_seconds", "gauge", "Seconds since the process started.");
    let _ = writeln!(out, "rustmail_uptime_seconds {}", START.get_or_init(Instant::now).elapsed().as_secs());

    head(&mut out, "rustmail_jobs", "gauge", "Jobs in the work queue by kind and status.");
    let jobs: Vec<(String, String, i64)> =
        sqlx::query_as("SELECT kind, status, COUNT(*) FROM jobs GROUP BY kind, status ORDER BY kind, status").fetch_all(db).await?;
    for (kind, status, n) in &jobs {
        let _ = writeln!(out, "rustmail_jobs{{kind=\"{}\",status=\"{}\"}} {n}", label(kind), label(status));
    }

    head(&mut out, "rustmail_direct_queue", "gauge", "Rows of the direct delivery queue by status.");
    let direct: Vec<(String, i64)> =
        sqlx::query_as("SELECT status, COUNT(*) FROM direct_queue GROUP BY status ORDER BY status").fetch_all(db).await?;
    for (status, n) in &direct {
        let _ = writeln!(out, "rustmail_direct_queue{{status=\"{}\"}} {n}", label(status));
    }

    head(&mut out, "rustmail_messages_received_total", "counter", "Messages accepted from the Internet since the process started.");
    let _ = writeln!(out, "rustmail_messages_received_total{{via=\"smtp\"}} {}", RECEIVED_SMTP.load(Ordering::Relaxed));
    let _ = writeln!(out, "rustmail_messages_received_total{{via=\"http\"}} {}", RECEIVED_HTTP.load(Ordering::Relaxed));

    head(&mut out, "rustmail_messages_sent_total", "counter", "Recipients delivered to the relay or to the destination server.");
    let _ = writeln!(out, "rustmail_messages_sent_total{{via=\"relay\"}} {}", SENT_RELAY.load(Ordering::Relaxed));
    let _ = writeln!(out, "rustmail_messages_sent_total{{via=\"direct\"}} {}", SENT_DIRECT.load(Ordering::Relaxed));

    head(&mut out, "rustmail_delivery_failures_total", "counter", "Failed delivery attempts (temporary ones are retried).");
    for (via, kind, c) in [
        ("relay", "temporary", &FAIL_RELAY_TEMP),
        ("relay", "permanent", &FAIL_RELAY_PERM),
        ("direct", "temporary", &FAIL_DIRECT_TEMP),
        ("direct", "permanent", &FAIL_DIRECT_PERM),
    ] {
        let _ = writeln!(out, "rustmail_delivery_failures_total{{via=\"{via}\",kind=\"{kind}\"}} {}", c.load(Ordering::Relaxed));
    }

    let (sessions, suppressions, freed): (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM sessions WHERE expires_at > $1), (SELECT COUNT(*) FROM suppressions),
                (SELECT COALESCE(SUM(bytes_freed), 0)::BIGINT FROM cleanup_runs)",
    )
    .bind(now)
    .fetch_one(db)
    .await?;
    head(&mut out, "rustmail_sessions_active", "gauge", "Web sessions that haven't expired.");
    let _ = writeln!(out, "rustmail_sessions_active {sessions}");
    head(&mut out, "rustmail_suppressions", "gauge", "Addresses on the suppression list.");
    let _ = writeln!(out, "rustmail_suppressions {suppressions}");
    head(&mut out, "rustmail_storage_freed_bytes", "gauge", "Bytes freed by the storage cleanup, all runs together.");
    let _ = writeln!(out, "rustmail_storage_freed_bytes {freed}");

    let size = db.size() as usize;
    let idle = db.num_idle().min(size);
    head(&mut out, "rustmail_db_pool_connections", "gauge", "Database pool connections by state.");
    let _ = writeln!(out, "rustmail_db_pool_connections{{state=\"idle\"}} {idle}");
    let _ = writeln!(out, "rustmail_db_pool_connections{{state=\"in_use\"}} {}", size - idle);
    head(&mut out, "rustmail_db_pool_max_connections", "gauge", "Maximum size of the database pool.");
    let _ = writeln!(out, "rustmail_db_pool_max_connections {}", db.options().get_max_connections());
    Ok(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn labels_are_escaped() {
        assert_eq!(super::label("a\"b\\c\nd"), "a\\\"b\\\\c\\nd");
    }
}
