//! Per-mailbox storage quotas for mail.
//!
//! Usage is the sum of the sizes of a mailbox's messages (original MIME, every folder, Trash and
//! Spam included). The limit comes from the user's own quota (`mail_quotas`) or, without one,
//! from the organisation's default (`mail_default_quota_bytes` setting); no value means no limit.
//!
//! Inbound SMTP checks it at `RCPT TO`: a full mailbox answers `452 4.2.2` (temporary: the sending
//! server retries for days while the user frees space) and a message that could never fit (its
//! declared `SIZE` is larger than the whole quota) `552 5.2.2` (permanent). A message accepted while
//! under the limit is always delivered, so a mailbox can go over by at most a few messages.

use crate::{db::Db, settings};
use serde::Serialize;

pub const DEFAULT_KEY: &str = "mail_default_quota_bytes";
/// From this share of the quota on, the web app warns.
pub const WARN_PERCENT: f64 = 90.0;

/// The organisation's default quota (`None` = no limit).
pub async fn default_quota(db: &Db) -> anyhow::Result<Option<i64>> {
    Ok(settings::get::<Option<i64>>(db, DEFAULT_KEY).await?.flatten().filter(|q| *q > 0))
}

pub async fn set_default_quota(db: &Db, q: Option<i64>) -> anyhow::Result<()> {
    match q {
        Some(q) if q > 0 => settings::set(db, DEFAULT_KEY, &Some(q)).await,
        _ => settings::remove(db, DEFAULT_KEY).await,
    }
}

/// Effective limit of a mailbox: its user's own quota or the default (`None` = no limit).
pub async fn mailbox_quota(db: &Db, mailbox_id: &str) -> anyhow::Result<Option<i64>> {
    let own: Option<Option<i64>> =
        sqlx::query_scalar("SELECT q.quota_bytes FROM users u JOIN mail_quotas q ON q.user_id = u.id WHERE u.mailbox_id = $1 LIMIT 1")
            .bind(mailbox_id)
            .fetch_optional(db)
            .await?;
    match own {
        Some(q) => Ok(q.filter(|q| *q > 0)),
        None => default_quota(db).await,
    }
}

/// Bytes used by a mailbox.
pub async fn usage(db: &Db, mailbox_id: &str) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar("SELECT COALESCE(SUM(size), 0)::bigint FROM messages WHERE mailbox_id = $1")
        .bind(mailbox_id)
        .fetch_one(db)
        .await?)
}

/// Can a mailbox receive a message?
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Ok,
    /// Full now: retry later (`452 4.2.2`).
    Full,
    /// The message is larger than the whole quota: it will never fit (`552 5.2.2`).
    TooBig,
}

impl Verdict {
    pub fn smtp_reply(self) -> Option<&'static str> {
        match self {
            Verdict::Ok => None,
            Verdict::Full => Some("452 4.2.2 Mailbox full, try again later"),
            Verdict::TooBig => Some("552 5.2.2 Message exceeds the mailbox storage limit"),
        }
    }
}

/// Pure decision: `incoming` is the declared size of the message, if known.
pub fn decide(used: i64, quota: Option<i64>, incoming: Option<u64>) -> Verdict {
    let Some(q) = quota else { return Verdict::Ok };
    if incoming.is_some_and(|n| n as i64 > q) {
        return Verdict::TooBig;
    }
    if used >= q || incoming.is_some_and(|n| used.saturating_add(n as i64) > q) {
        return Verdict::Full;
    }
    Verdict::Ok
}

pub async fn check(db: &Db, mailbox_id: &str, incoming: Option<u64>) -> anyhow::Result<Verdict> {
    let Some(q) = mailbox_quota(db, mailbox_id).await? else { return Ok(Verdict::Ok) };
    Ok(decide(usage(db, mailbox_id).await?, Some(q), incoming))
}

/// Usage and limit as shown to the user.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Status {
    pub used: i64,
    pub quota: Option<i64>,
    /// 0–100 (it can pass 100 by a few messages); `None` without a limit.
    pub percent: Option<f64>,
    /// ok | warning (≥ 90 %) | full
    pub level: &'static str,
}

pub fn status_of(used: i64, quota: Option<i64>) -> Status {
    let percent = quota.map(|q| ((used as f64 / q as f64) * 1000.0).round() / 10.0);
    let level = match (quota, percent) {
        (Some(q), _) if used >= q => "full",
        (_, Some(p)) if p >= WARN_PERCENT => "warning",
        _ => "ok",
    };
    Status { used, quota, percent, level }
}

pub async fn status(db: &Db, mailbox_id: &str) -> anyhow::Result<Status> {
    Ok(status_of(usage(db, mailbox_id).await?, mailbox_quota(db, mailbox_id).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decisions() {
        assert_eq!(decide(10_000, None, Some(1 << 30)), Verdict::Ok);
        assert_eq!(decide(500, Some(1000), None), Verdict::Ok);
        assert_eq!(decide(500, Some(1000), Some(400)), Verdict::Ok);
        assert_eq!(decide(1000, Some(1000), None), Verdict::Full);
        assert_eq!(decide(900, Some(1000), Some(200)), Verdict::Full);
        assert_eq!(decide(0, Some(1000), Some(2000)), Verdict::TooBig);
        assert!(Verdict::Full.smtp_reply().unwrap().starts_with("452 4.2.2"));
        assert!(Verdict::TooBig.smtp_reply().unwrap().starts_with("552 5.2.2"));
        assert_eq!(Verdict::Ok.smtp_reply(), None);
    }

    #[test]
    fn levels() {
        assert_eq!(status_of(10, None).level, "ok");
        assert_eq!(status_of(10, None).percent, None);
        assert_eq!(status_of(899, Some(1000)).level, "ok");
        assert_eq!(status_of(900, Some(1000)).level, "warning");
        assert_eq!(status_of(1000, Some(1000)).level, "full");
        assert_eq!(status_of(1234, Some(1000)).percent, Some(123.4));
    }
}
