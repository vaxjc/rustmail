//! Direct delivery engine: dispatches the `direct_queue` respecting per-destination concurrency,
//! limits and pause; resolves MX (or A/AAAA if there's no MX, RFC 5321 §5.1), applies MTA-STS,
//! DKIM-signs, delivers with [`client`] and decides: delivered, retry (4xx, with growing waits up to
//! `max_age_hours`) or permanent failure (5xx) with a notice to the sender.

use super::{
    DirectSettings, IpFamily, Recipient,
    client::{self, Attempt, HostFailure, RcptOutcome, Timeouts, TlsMode},
    dkim, dsn, limits, mta_sts,
    net::{DnsError, Net},
};
use crate::{blob::BlobStore, db::Db, queue::Queue, settings, util};
use serde::Serialize;
use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::{Notify, watch};
use tracing::{info, warn};

/// Waits between attempts (s): 5 min, 10, 20, 40, 1 h, 2 h, 3 h and then every 4 h.
const BACKOFF: [i64; 8] = [300, 600, 1200, 2400, 3600, 7200, 10_800, 14_400];
const LEASE_SECS: i64 = 900;

pub fn backoff(attempts: i64) -> i64 {
    BACKOFF[(attempts.max(1) as usize - 1).min(BACKOFF.len() - 1)]
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Row {
    pub id: String,
    pub blob_key: String,
    pub env_from: String,
    pub sender_domain: String,
    pub rcpt_domain: String,
    pub recipients: String,
    pub status: String,
    pub attempts: i64,
    pub created_at: i64,
    pub expires_at: i64,
    pub delay_notified: bool,
    pub is_dsn: bool,
    pub source: String,
}

/// Failure of a whole attempt (all pending recipients).
#[derive(Debug)]
enum Failure {
    Temp(String),
    Perm(String),
}

#[derive(Clone)]
pub struct Engine {
    pub db: Db,
    pub blobs: Arc<dyn BlobStore>,
    pub queue: Queue,
    pub net: Arc<dyn Net>,
    pub hostname: String,
    pub timeouts: Timeouts,
    active: Arc<Mutex<HashMap<String, usize>>>,
    wake: Arc<Notify>,
}

impl Engine {
    pub fn new(db: Db, blobs: Arc<dyn BlobStore>, queue: Queue, net: Arc<dyn Net>, hostname: &str) -> Self {
        Self {
            db,
            blobs,
            queue,
            net,
            hostname: hostname.to_string(),
            timeouts: Timeouts::default(),
            active: Arc::default(),
            wake: Arc::default(),
        }
    }

    pub fn with_timeouts(mut self, t: Timeouts) -> Self {
        self.timeouts = t;
        self
    }

    /// Wakes up the loop (e.g. after "Retry now").
    pub fn wake(&self) {
        self.wake.notify_one();
    }

    /// Background loop: every 2 s (or when woken) starts the deliveries that are due.
    pub async fn run(self, mut stop: watch::Receiver<bool>) {
        loop {
            if *stop.borrow() {
                return;
            }
            if let Err(e) = self.notify_pause().await {
                warn!(error = %e, "could not send the sending pause notice");
            }
            if let Err(e) = self.dispatch(false).await {
                warn!(error = %e, "error dispatching the direct queue");
            }
            tokio::select! {
                _ = stop.changed() => return,
                _ = self.wake.notified() => {}
                _ = tokio::time::sleep(Duration::from_secs(2)) => {}
            }
        }
    }

    /// Processes serially everything that's due now (tests and `rustmail direct-flush`). Returns how many rows.
    pub async fn run_due(&self) -> anyhow::Result<usize> {
        self.notify_pause().await?;
        self.dispatch(true).await
    }

    async fn notify_pause(&self) -> anyhow::Result<()> {
        let mut p = super::pause_state(&self.db).await?;
        if p.paused && !p.notified {
            dsn::notify_admins(&self.db, self.blobs.as_ref(), &self.queue, &self.hostname, "Mail sending paused", &p.reason).await?;
            p.notified = true;
            settings::set(&self.db, super::PAUSE, &p).await?;
        }
        Ok(())
    }

    async fn dispatch(&self, inline: bool) -> anyhow::Result<usize> {
        let s = super::direct_settings(&self.db).await?;
        let now = util::now();
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT id, blob_key, env_from, sender_domain, rcpt_domain, recipients, status, attempts, created_at, expires_at, delay_notified, is_dsn, source
             FROM direct_queue
             WHERE status IN ('queued', 'deferred', 'sending') AND next_attempt_at <= $1 AND (locked_until IS NULL OR locked_until < $1)
             ORDER BY next_attempt_at LIMIT 200",
        )
        .bind(now)
        .fetch_all(&self.db)
        .await?;
        let mut n = 0;
        for row in rows {
            {
                let mut a = self.active.lock().expect("mutex");
                let total: usize = a.values().sum();
                let here = a.get(&row.rcpt_domain).copied().unwrap_or(0);
                if total >= s.concurrency as usize || here >= s.per_destination as usize {
                    continue;
                }
                *a.entry(row.rcpt_domain.clone()).or_default() += 1;
            }
            let leased = sqlx::query(
                "UPDATE direct_queue SET status = 'sending', locked_until = $2 WHERE id = $1 AND (locked_until IS NULL OR locked_until < $3)",
            )
            .bind(&row.id)
            .bind(now + LEASE_SECS)
            .bind(now)
            .execute(&self.db)
            .await?
            .rows_affected()
                == 1;
            if !leased {
                self.release_slot(&row.rcpt_domain);
                continue;
            }
            n += 1;
            if inline {
                let r = self.process(&row, &s).await;
                self.release_slot(&row.rcpt_domain);
                r?;
            } else {
                let me = self.clone();
                let s = s.clone();
                tokio::spawn(async move {
                    if let Err(e) = me.process(&row, &s).await {
                        warn!(id = row.id, error = %e, "error processing a direct delivery");
                        let _ = sqlx::query("UPDATE direct_queue SET status = 'deferred', locked_until = NULL, next_attempt_at = $1, last_error = $2 WHERE id = $3")
                            .bind(util::now() + 300)
                            .bind(format!("Internal error: {e}"))
                            .bind(&row.id)
                            .execute(&me.db)
                            .await;
                    }
                    me.release_slot(&row.rcpt_domain);
                });
            }
        }
        Ok(n)
    }

    fn release_slot(&self, domain: &str) {
        let mut a = self.active.lock().expect("mutex");
        if let Some(v) = a.get_mut(domain) {
            *v = v.saturating_sub(1);
            if *v == 0 {
                a.remove(domain);
            }
        }
    }

    /// Postpones without counting an attempt (limits, pause).
    async fn postpone(&self, row: &Row, until: i64, reason: &str) -> anyhow::Result<()> {
        sqlx::query("UPDATE direct_queue SET status = 'deferred', next_attempt_at = $1, locked_until = NULL, last_error = $2, updated_at = $3 WHERE id = $4")
            .bind(until)
            .bind(reason)
            .bind(util::now())
            .bind(&row.id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// One delivery attempt for the row.
    pub async fn process(&self, row: &Row, s: &DirectSettings) -> anyhow::Result<()> {
        let mut rcpts: Vec<Recipient> = serde_json::from_str(&row.recipients)?;
        let pending: Vec<String> = rcpts.iter().filter(|r| r.status == "pending").map(|r| r.address.clone()).collect();
        let now = util::now();
        if !pending.is_empty() {
            let pause = super::pause_state(&self.db).await?;
            if pause.paused && !row.is_dsn {
                return self.postpone(row, now + 300, &format!("Sending paused: {}", pause.reason)).await;
            }
            if !row.is_dsn {
                if let limits::Verdict::Defer { reason, until } =
                    limits::check(&self.db, s, &row.env_from, &row.sender_domain, pending.len() as i64).await?
                {
                    return self.postpone(row, until.min(row.expires_at.max(now + 60)), &reason).await;
                }
            }
        }

        let mut last_mx = None;
        let mut last_error: Option<String> = None;
        if !pending.is_empty() {
            let result = match self.blobs.get(&row.blob_key).await {
                Ok(raw) => {
                    let data = match dkim::sign(&self.db, &raw).await {
                        Ok(Some(signed)) => signed,
                        Ok(None) => raw,
                        Err(e) => {
                            warn!(error = %e, "could not DKIM-sign; sending unsigned");
                            raw
                        }
                    };
                    self.attempt(&row.rcpt_domain, &row.env_from, &pending, &data, s).await
                }
                Err(e) => Err(Failure::Temp(format!("could not read the message from the store: {e}"))),
            };
            match result {
                Ok((outs, mx)) => {
                    last_mx = Some(mx);
                    for (addr, out) in pending.iter().zip(outs) {
                        let Some(r) = rcpts.iter_mut().find(|r| &r.address == addr) else { continue };
                        match out {
                            RcptOutcome::Delivered(rep) => {
                                r.status = "sent".into();
                                r.code = Some(rep.code);
                                r.message = None;
                            }
                            RcptOutcome::Perm(rep) => {
                                r.status = "failed".into();
                                r.code = Some(rep.code);
                                r.message = Some(rep.text.clone());
                                last_error = Some(rep.line());
                            }
                            RcptOutcome::Temp(rep) => {
                                r.code = Some(rep.code);
                                r.message = Some(rep.text.clone());
                                last_error = Some(rep.line());
                            }
                        }
                    }
                }
                Err(Failure::Perm(msg)) => {
                    for r in rcpts.iter_mut().filter(|r| r.status == "pending") {
                        r.status = "failed".into();
                        r.code = code_in(&msg).or(Some(550));
                        r.message = Some(msg.clone());
                    }
                    last_error = Some(msg);
                }
                Err(Failure::Temp(msg)) => {
                    for r in rcpts.iter_mut().filter(|r| r.status == "pending") {
                        r.code = code_in(&msg);
                        r.message = Some(msg.clone());
                    }
                    last_error = Some(msg);
                }
            }
            let delivered = rcpts.iter().filter(|r| r.status == "sent" && pending.contains(&r.address)).count() as i64;
            crate::metrics::count_sent("direct", delivered as u64);
            let failed_now = rcpts.iter().filter(|r| r.status == "failed" && pending.contains(&r.address)).count();
            if failed_now > 0 {
                crate::metrics::count_failure("direct", true);
            } else if delivered == 0 {
                crate::metrics::count_failure("direct", false);
            }
            if delivered > 0 && !row.is_dsn {
                limits::record(&self.db, &row.env_from, &row.sender_domain, &row.rcpt_domain, delivered).await?;
            }
        }

        let attempts = row.attempts + 1;
        let mut expired = false;
        if rcpts.iter().any(|r| r.status == "pending") && util::now() >= row.expires_at {
            expired = true;
            for r in rcpts.iter_mut().filter(|r| r.status == "pending") {
                r.status = "failed".into();
                let why = r.message.clone().unwrap_or_else(|| "no response from the destination server".into());
                r.message = Some(format!("Could not deliver within {} hours. Last error: {why}", s.max_age_hours));
                r.code = Some(r.code.filter(|c| *c >= 400).unwrap_or(451));
            }
        }
        let any_pending = rcpts.iter().any(|r| r.status == "pending");
        let any_failed = rcpts.iter().any(|r| r.status == "failed");
        let status = if any_pending {
            "deferred"
        } else if expired {
            "expired"
        } else if any_failed {
            "bounced"
        } else {
            "sent"
        };
        let next = (util::now() + backoff(attempts)).min(row.expires_at.max(util::now() + 60));
        sqlx::query(
            "UPDATE direct_queue SET recipients = $1, status = $2, attempts = $3, next_attempt_at = $4, locked_until = NULL,
                 last_error = $5, last_mx = COALESCE($6, last_mx), updated_at = $7 WHERE id = $8",
        )
        .bind(serde_json::to_string(&rcpts)?)
        .bind(status)
        .bind(attempts)
        .bind(next)
        .bind(&last_error)
        .bind(&last_mx)
        .bind(util::now())
        .bind(&row.id)
        .execute(&self.db)
        .await?;
        info!(id = row.id, domain = row.rcpt_domain, status, attempts, "direct delivery");

        let notify = !row.is_dsn && !row.env_from.is_empty();
        if !any_pending && any_failed && notify {
            self.send_notice(dsn::Kind::Failed, row, &rcpts, last_mx.as_deref()).await?;
        }
        if any_pending
            && notify
            && !row.delay_notified
            && s.delay_notice_hours > 0
            && util::now() - row.created_at >= s.delay_notice_hours as i64 * 3600
        {
            self.send_notice(dsn::Kind::Delayed, row, &rcpts, last_mx.as_deref()).await?;
            sqlx::query("UPDATE direct_queue SET delay_notified = TRUE WHERE id = $1").bind(&row.id).execute(&self.db).await?;
        }
        if !any_pending && row.source != "local" {
            self.gc_blob(&row.blob_key).await;
        }
        Ok(())
    }

    async fn send_notice(&self, kind: dsn::Kind, row: &Row, rcpts: &[Recipient], mx: Option<&str>) -> anyhow::Result<()> {
        let original = self.blobs.get(&row.blob_key).await.unwrap_or_default();
        let raw = dsn::build(&dsn::Notice {
            kind,
            hostname: &self.hostname,
            to: &row.env_from,
            recipients: rcpts,
            original: &original,
            queued_at: row.created_at,
            last_mx: mx,
        });
        dsn::deliver_notice(&self.db, self.blobs.as_ref(), &self.queue, &self.hostname, &row.env_from, &raw).await
    }

    /// Deletes the MIME of someone else's send (`relay` role) once nobody needs it anymore.
    async fn gc_blob(&self, key: &str) {
        let refs: Result<i64, _> = sqlx::query_scalar(
            "SELECT (SELECT COUNT(*) FROM direct_queue WHERE blob_key = $1 AND status IN ('queued', 'deferred', 'sending'))
                  + (SELECT COUNT(*) FROM messages WHERE blob_key = $1)",
        )
        .bind(key)
        .fetch_one(&self.db)
        .await;
        if let Ok(0) = refs {
            let _ = self.blobs.delete(key).await;
        }
    }

    /// The domain's MX hosts in order of preference, or the domain itself if it has no MX.
    async fn route(&self, domain: &str) -> Result<Vec<String>, Failure> {
        match self.net.mx(domain).await {
            Err(DnsError::NxDomain) => Err(Failure::Perm(format!("550 5.1.2 The domain {domain} does not exist"))),
            Err(DnsError::Temporary(e)) => Err(Failure::Temp(format!("Could not look up the MX for {domain}: {e}"))),
            Ok(mut mx) => {
                if mx.len() == 1 && matches!(mx[0].1.trim_end_matches('.'), "" | ".") {
                    return Err(Failure::Perm(format!("556 5.1.10 The domain {domain} doesn't accept mail (null MX)")));
                }
                mx.retain(|(_, h)| !h.trim_end_matches('.').is_empty());
                if mx.is_empty() {
                    return Ok(vec![domain.to_string()]);
                }
                mx.sort_by_key(|(p, _)| *p);
                Ok(mx.into_iter().map(|(_, h)| h).collect())
            }
        }
    }

    async fn attempt(
        &self,
        domain: &str,
        from: &str,
        rcpts: &[String],
        data: &[u8],
        s: &DirectSettings,
    ) -> Result<(Vec<RcptOutcome>, String), Failure> {
        let mut hosts = self.route(domain).await?;
        let policy = mta_sts::policy_for(&self.db, self.net.as_ref(), domain).await.unwrap_or(None);
        let enforce = policy.as_ref().is_some_and(|p| p.enforce());
        if let Some(p) = policy.as_ref().filter(|p| p.enforce()) {
            hosts.retain(|h| p.allows(h));
            if hosts.is_empty() {
                return Err(Failure::Temp(format!("No MX for {domain} matches its MTA-STS policy")));
            }
        }
        let bind4 = s.bind_ipv4.parse::<IpAddr>().ok();
        let bind6 = s.bind_ipv6.parse::<IpAddr>().ok();
        let mut last = format!("No reachable mail server for {domain}");
        for host in hosts.iter().take(5) {
            let ips = match self.net.ips(host).await {
                Ok(v) => v,
                Err(e) => {
                    last = format!("Could not resolve {host}: {e}");
                    continue;
                }
            };
            let ips: Vec<IpAddr> = ips
                .into_iter()
                .filter(|ip| match s.ip_family {
                    IpFamily::Ipv4 => ip.is_ipv4(),
                    IpFamily::Ipv6 => ip.is_ipv6(),
                    IpFamily::Both => true,
                })
                .take(2)
                .collect();
            if ips.is_empty() {
                last = format!(
                    "{host} has no {} addresses",
                    match s.ip_family {
                        IpFamily::Ipv6 => "IPv6",
                        IpFamily::Ipv4 => "IPv4",
                        IpFamily::Both => "IP",
                    }
                );
                continue;
            }
            for ip in ips {
                let mut a = Attempt {
                    ehlo: s.ehlo(&self.hostname),
                    from,
                    rcpts,
                    data,
                    tls: if enforce { TlsMode::Required } else { TlsMode::Opportunistic },
                    bind: if ip.is_ipv4() { bind4 } else { bind6 },
                    port: self.net.smtp_port(),
                    timeouts: self.timeouts,
                };
                let mut r = client::deliver(ip, host, &a).await;
                if let Err(HostFailure::TlsFailed(e)) = &r {
                    if !enforce {
                        // Opportunistic encryption: if the TLS handshake fails, deliver in plaintext (like common MTAs).
                        warn!(host, error = e, "TLS failed; retrying in plaintext");
                        a.tls = TlsMode::Disabled;
                        r = client::deliver(ip, host, &a).await;
                    }
                }
                match r {
                    Ok(res) => return Ok((res.rcpts, host.clone())),
                    Err(HostFailure::Perm(m)) => return Err(Failure::Perm(format!("{host}: {m}"))),
                    Err(HostFailure::Temp(m)) | Err(HostFailure::TlsFailed(m)) => last = format!("{host}: {m}"),
                }
            }
        }
        Err(Failure::Temp(last))
    }
}

/// First SMTP code (3 digits 2xx-5xx) inside a text.
fn code_in(msg: &str) -> Option<u16> {
    msg.split(|c: char| !c.is_ascii_digit()).filter(|w| w.len() == 3).filter_map(|w| w.parse::<u16>().ok()).find(|c| (200..600).contains(c))
}

// ---------- For the admin console ----------

#[derive(Debug, Serialize)]
pub struct QueueItem {
    pub id: String,
    pub from: String,
    pub rcpt_domain: String,
    pub recipients: Vec<Recipient>,
    pub status: String,
    pub attempts: i64,
    pub next_attempt_at: i64,
    pub last_error: Option<String>,
    pub last_mx: Option<String>,
    pub source: String,
    pub is_dsn: bool,
    pub size: i64,
    pub created_at: i64,
    pub updated_at: i64,
    pub expires_at: i64,
}

#[derive(Debug, Serialize, Default)]
pub struct QueueCounts {
    pub pending: i64,
    pub deferred: i64,
    pub sent_24h: i64,
    pub bounced_7d: i64,
}

type ItemRow = (String, String, String, String, String, i64, i64, Option<String>, Option<String>, String, bool, i64, i64, i64, i64);

/// Queue rows. `filter`: pending (queued or retrying), deferred, bounced (failed or
/// expired) or sent. Most recent first.
pub async fn list(db: &Db, filter: &str, limit: i64) -> anyhow::Result<Vec<QueueItem>> {
    let statuses: &[&str] = match filter {
        "deferred" => &["deferred"],
        "bounced" => &["bounced", "expired"],
        "sent" => &["sent"],
        _ => &["queued", "deferred", "sending"],
    };
    let mut out = Vec::new();
    for st in statuses {
        let rows: Vec<ItemRow> = sqlx::query_as(
            "SELECT id, env_from, rcpt_domain, recipients, status, attempts, next_attempt_at, last_error, last_mx, source, is_dsn, size,
                    created_at, updated_at, expires_at
             FROM direct_queue WHERE status = $1 ORDER BY updated_at DESC LIMIT $2",
        )
        .bind(st)
        .bind(limit)
        .fetch_all(db)
        .await?;
        for r in rows {
            out.push(QueueItem {
                id: r.0,
                from: r.1,
                rcpt_domain: r.2,
                recipients: serde_json::from_str(&r.3).unwrap_or_default(),
                status: r.4,
                attempts: r.5,
                next_attempt_at: r.6,
                last_error: r.7,
                last_mx: r.8,
                source: r.9,
                is_dsn: r.10,
                size: r.11,
                created_at: r.12,
                updated_at: r.13,
                expires_at: r.14,
            });
        }
    }
    out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    out.truncate(limit as usize);
    Ok(out)
}

pub async fn counts(db: &Db) -> anyhow::Result<QueueCounts> {
    let now = util::now();
    let (pending, deferred, sent_24h, bounced_7d): (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM direct_queue WHERE status IN ('queued', 'sending')),
                (SELECT COUNT(*) FROM direct_queue WHERE status = 'deferred'),
                (SELECT COUNT(*) FROM direct_queue WHERE status = 'sent' AND updated_at >= $1),
                (SELECT COUNT(*) FROM direct_queue WHERE status IN ('bounced', 'expired') AND updated_at >= $2)",
    )
    .bind(now - 86_400)
    .bind(now - 7 * 86_400)
    .fetch_one(db)
    .await?;
    Ok(QueueCounts { pending, deferred, sent_24h, bounced_7d })
}

/// "Retry now": the pending row goes out right away; a failed or expired one is attempted again
/// (its failed recipients become pending and the deadline starts over).
pub async fn retry_now(db: &Db, id: &str) -> anyhow::Result<bool> {
    let row: Option<(String, String)> =
        sqlx::query_as("SELECT status, recipients FROM direct_queue WHERE id = $1").bind(id).fetch_optional(db).await?;
    let Some((status, rcpts)) = row else { return Ok(false) };
    let now = util::now();
    match status.as_str() {
        "queued" | "deferred" | "sending" => {
            sqlx::query("UPDATE direct_queue SET next_attempt_at = $1, status = CASE status WHEN 'sending' THEN status ELSE 'queued' END WHERE id = $2")
                .bind(now)
                .bind(id)
                .execute(db)
                .await?;
        }
        "bounced" | "expired" => {
            let mut r: Vec<Recipient> = serde_json::from_str(&rcpts)?;
            for x in r.iter_mut().filter(|x| x.status == "failed") {
                x.status = "pending".into();
            }
            let s = super::direct_settings(db).await?;
            sqlx::query("UPDATE direct_queue SET recipients = $1, status = 'queued', next_attempt_at = $2, expires_at = $3, delay_notified = FALSE, updated_at = $4 WHERE id = $5")
                .bind(serde_json::to_string(&r)?)
                .bind(now)
                .bind(now + s.max_age_hours as i64 * 3600)
                .bind(now)
                .bind(id)
                .execute(db)
                .await?;
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// Removes a row from the queue (the sender isn't notified).
pub async fn remove(db: &Db, id: &str) -> anyhow::Result<bool> {
    Ok(sqlx::query("DELETE FROM direct_queue WHERE id = $1 AND (status != 'sending' OR locked_until < $2)")
        .bind(id)
        .bind(util::now())
        .execute(db)
        .await?
        .rows_affected()
        > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(backoff(1), 300);
        assert_eq!(backoff(30), 14_400);
        assert_eq!(code_in("mx.x: sender rejected: 550 5.7.1 no"), Some(550));
        assert_eq!(code_in("no code"), None);
    }
}
