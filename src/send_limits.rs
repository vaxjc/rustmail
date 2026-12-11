//! Organization sending limits: recipients per message, minimum time between sends and daily
//! quota per user. Applied in `send::send_message_ext`, which the web app, the API, MCP,
//! the CLI (which uses the API), calendar invitations and scheduled sends all go through.
//!
//! A stolen account or a badly written script can't turn RustMail into a spam source: the quota
//! counts recipients (each one is a delivery) in the last 24 hours, sliding window.

use crate::{db::Db, send::SendError, settings, users::User, util};
use serde::{Deserialize, Serialize};

pub const KEY: &str = "send_limits";
pub const DEFAULT_MAX_RECIPIENTS: u32 = 100;
pub const DEFAULT_MIN_INTERVAL_SECS: u32 = 0;
pub const DEFAULT_DAILY_RECIPIENTS: u32 = 1000;
/// Caps on what the administrator can configure.
pub const MAX_RECIPIENTS_CAP: u32 = 1000;
pub const MAX_INTERVAL_CAP: u32 = 3600;
pub const MAX_DAILY_CAP: u32 = 100_000;
const DAY: i64 = 24 * 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendLimits {
    /// Recipients (To + Cc + Bcc) per message.
    #[serde(default = "d_max")]
    pub max_recipients: u32,
    /// Minimum seconds between two sends by the same user. 0 = no limit.
    #[serde(default)]
    pub min_interval_secs: u32,
    /// Recipients per user in 24 hours. 0 = no limit.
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
        Self {
            max_recipients: DEFAULT_MAX_RECIPIENTS,
            min_interval_secs: DEFAULT_MIN_INTERVAL_SECS,
            daily_recipients: DEFAULT_DAILY_RECIPIENTS,
        }
    }
}

impl SendLimits {
    /// Checks the values coming from the panel. `Err` carries the message for the administrator.
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=MAX_RECIPIENTS_CAP).contains(&self.max_recipients) {
            return Err(format!("Recipients per message must be between 1 and {MAX_RECIPIENTS_CAP}"));
        }
        if self.min_interval_secs > MAX_INTERVAL_CAP {
            return Err(format!("Time between sends can't exceed {MAX_INTERVAL_CAP} seconds"));
        }
        if self.daily_recipients > MAX_DAILY_CAP {
            return Err(format!("Daily quota can't exceed {MAX_DAILY_CAP} recipients (0 = no limit)"));
        }
        if self.daily_recipients != 0 && self.daily_recipients < self.max_recipients {
            return Err("Daily quota can't be lower than recipients per message".into());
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

/// "in 3 h 5 min" / "in 40 s".
fn wait_text(secs: i64) -> String {
    let secs = secs.max(1);
    if secs < 60 {
        return format!("in {}", plural(secs, "second", "seconds"));
    }
    let mins = (secs + 59) / 60;
    let (h, m) = (mins / 60, mins % 60);
    match (h, m) {
        (0, m) => format!("in {m} min"),
        (h, 0) => format!("in {h} h"),
        (h, m) => format!("in {h} h {m} min"),
    }
}

/// Recipients of a message against the organization's maximum.
pub async fn check_recipients(db: &Db, n: usize) -> Result<(), SendError> {
    let l = get(db).await?;
    if n > l.max_recipients as usize {
        return Err(limit(format!(
            "Too many recipients: you added {n} and the maximum per message is {}. Split the send into several messages or use a distribution list.",
            l.max_recipients
        )));
    }
    Ok(())
}

/// User's rate and daily quota before sending `n` more recipients.
pub async fn check_rate(db: &Db, user: &User, n: usize) -> Result<(), SendError> {
    let l = get(db).await?;
    let now = util::now();
    if l.min_interval_secs > 0 {
        let last: Option<i64> = sqlx::query_scalar("SELECT MAX(sent_at) FROM send_log WHERE user_id = $1")
            .bind(&user.id)
            .fetch_one(db)
            .await
            .map_err(anyhow::Error::from)?;
        if let Some(last) = last {
            let wait = last + l.min_interval_secs as i64 - now;
            if wait > 0 {
                return Err(rate_limited(
                    format!(
                        "Wait {} before sending another message: your organization limits sending to one every {}.",
                        plural(wait, "second", "seconds"),
                        plural(l.min_interval_secs as i64, "second", "seconds")
                    ),
                    Some(wait),
                ));
            }
        }
    }
    if l.daily_recipients > 0 {
        let used: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(recipients)::bigint, 0) FROM send_log WHERE user_id = $1 AND sent_at > $2")
            .bind(&user.id)
            .bind(now - DAY)
            .fetch_one(db)
            .await
            .map_err(anyhow::Error::from)?;
        let cap = l.daily_recipients as i64;
        if used + n as i64 > cap {
            // When there will be room: when the oldest sends leave the window.
            let rows: Vec<(i64, i64)> =
                sqlx::query_as("SELECT sent_at, recipients FROM send_log WHERE user_id = $1 AND sent_at > $2 ORDER BY sent_at")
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
            // A message with more recipients than the whole quota never fits: no `Retry-After`.
            let retry = (n as i64 <= cap).then_some(free_at - now);
            let when = match retry {
                None => "when an administrator raises it".to_string(),
                Some(secs) => wait_text(secs),
            };
            return Err(rate_limited(
                format!(
                    "You've reached your organization's daily sending limit ({} in 24 hours; you've used {used}). You can send again {when}.",
                    plural(cap, "recipient", "recipients")
                ),
                retry,
            ));
        }
    }
    Ok(())
}

/// Records a completed send (and deletes what no longer counts for any window).
pub async fn record(db: &Db, user: &User, n: usize) -> anyhow::Result<()> {
    let now = util::now();
    sqlx::query("INSERT INTO send_log (user_id, sent_at, recipients) VALUES ($1, $2, $3)")
        .bind(&user.id)
        .bind(now)
        .bind(n as i64)
        .execute(db)
        .await?;
    sqlx::query("DELETE FROM send_log WHERE user_id = $1 AND sent_at <= $2").bind(&user.id).bind(now - 2 * DAY).execute(db).await?;
    Ok(())
}

/// User's usage in the last 24 hours (recipients).
pub async fn used_today(db: &Db, user_id: &str) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar("SELECT COALESCE(SUM(recipients)::bigint, 0) FROM send_log WHERE user_id = $1 AND sent_at > $2")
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
        assert_eq!(wait_text(30), "in 30 seconds");
        assert_eq!(wait_text(3600 + 5 * 60), "in 1 h 5 min");
        assert_eq!(wait_text(7200), "in 2 h");
        // Values stored before a new field existed: the missing one takes its default value.
        let l: SendLimits = serde_json::from_str(r#"{"max_recipients": 20}"#).unwrap();
        assert_eq!(l, SendLimits { max_recipients: 20, ..Default::default() });
    }
}
