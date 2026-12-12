//! Event reminders: each person chooses theirs (minutes before, in the app or by email), with
//! defaults for new events. A worker delivers them; what it delivered is written down
//! (`reminders_sent`) before delivering, so a restart or a second process never repeats one, and
//! one missed while the server was down still goes out if the event hasn't started yet.

use crate::{
    calendar, calendars,
    db::Db,
    events::{Event as BusEvent, Events},
    ingest::Ingestor,
    invites,
    queue::Queue,
    util,
};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::sync::watch;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reminder {
    /// Minutes before the start (0: when it starts).
    pub minutes: i32,
    /// `notify` (in the app) or `email`.
    #[serde(default = "notify")]
    pub method: String,
}

fn notify() -> String {
    "notify".into()
}

/// Longest notice: four weeks.
pub const MAX_MINUTES: i32 = 40_320;
/// Most reminders per person and event.
pub const MAX_PER_EVENT: usize = 5;
/// A reminder still goes out up to this long after its event started (the server was down).
const GRACE: i64 = 10 * 60;

/// Ten minutes before, in the app.
pub fn fallback_defaults() -> Vec<Reminder> {
    vec![Reminder { minutes: 10, method: "notify".into() }]
}

/// Checks and sorts a list; errors are for the user.
pub fn clean(list: &[Reminder]) -> Result<Vec<Reminder>, String> {
    if list.len() > MAX_PER_EVENT {
        return Err(format!("At most {MAX_PER_EVENT} reminders per event"));
    }
    let mut out: Vec<Reminder> = Vec::new();
    for r in list {
        if !(0..=MAX_MINUTES).contains(&r.minutes) {
            return Err("A reminder must be between 0 minutes and 4 weeks before".into());
        }
        if !matches!(r.method.as_str(), "notify" | "email") {
            return Err("A reminder is either a notification or an email".into());
        }
        if !out.contains(r) {
            out.push(r.clone());
        }
    }
    out.sort_by_key(|r| (r.minutes, r.method.clone()));
    Ok(out)
}

/// Replaces someone's reminders for an event (the series, for a repeating one).
pub async fn set(db: &Db, event_id: &str, user_id: &str, list: &[Reminder]) -> anyhow::Result<()> {
    let mut tx = db.begin().await?;
    sqlx::query("DELETE FROM event_reminders WHERE event_id = $1 AND user_id = $2").bind(event_id).bind(user_id).execute(&mut *tx).await?;
    for r in list {
        sqlx::query("INSERT INTO event_reminders (event_id, user_id, minutes, method) VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING")
            .bind(event_id)
            .bind(user_id)
            .bind(r.minutes)
            .bind(&r.method)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Gives the people of the organization among `emails` their default reminders for the event, if
/// they have none for it yet.
pub async fn add_defaults(db: &Db, event_id: &str, emails: &[String]) -> anyhow::Result<()> {
    if emails.is_empty() {
        return Ok(());
    }
    let users: Vec<String> = sqlx::query_scalar(
        "SELECT u.id FROM users u WHERE u.email = ANY($1)
           AND NOT EXISTS (SELECT 1 FROM event_reminders r WHERE r.event_id = $2 AND r.user_id = u.id)",
    )
    .bind(emails)
    .bind(event_id)
    .fetch_all(db)
    .await?;
    for u in users {
        let d = calendars::prefs(db, &u).await?.default_reminders;
        set(db, event_id, &u, &d).await?;
    }
    Ok(())
}

/// A reminder that's due.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Due {
    pub event_id: String,
    pub user_id: String,
    pub minutes: i32,
    pub method: String,
    /// Start of the occurrence (the key, with the series' id) and when it starts now.
    pub occurrence: i64,
    pub start: i64,
}

/// Reminders whose time has come at `now` and haven't been delivered.
pub async fn due(db: &Db, now: i64) -> anyhow::Result<Vec<Due>> {
    type R = (String, String, i32, String, i64, bool);
    let rows: Vec<R> = sqlx::query_as(
        "SELECT r.event_id, r.user_id, r.minutes, r.method, e.start_at, e.rrule IS NOT NULL
           FROM event_reminders r JOIN events e ON e.id = r.event_id JOIN users u ON u.id = r.user_id
          WHERE e.parent_id IS NULL
            AND ((e.rrule IS NULL AND e.start_at - r.minutes * 60 <= $1 AND e.start_at > $1 - $2)
              OR (e.rrule IS NOT NULL AND e.start_at - r.minutes * 60 <= $1 AND (e.until_at IS NULL OR e.until_at > $1 - $2)))
            AND NOT EXISTS (SELECT 1 FROM event_attendees a WHERE a.event_id = e.id AND a.email = u.email AND a.status = 'declined')
          LIMIT 5000",
    )
    .bind(now)
    .bind(GRACE)
    .fetch_all(db)
    .await?;
    let mut out = Vec::new();
    for (event_id, user_id, minutes, method, start, series) in rows {
        // Single events have no changed occurrences: their start is the key. Series: each
        // occurrence whose reminder time has come, changed ones at their new time.
        let occ: Vec<(i64, i64)> = if series {
            calendar::occurrences_of(db, &event_id, now - GRACE, now + i64::from(minutes) * 60 + 1)
                .await?
                .into_iter()
                .filter(|(s, _, _)| s - i64::from(minutes) * 60 <= now && *s > now - GRACE)
                .map(|(s, _, k)| (k.unwrap_or(s), s))
                .collect()
        } else {
            vec![(start, start)]
        };
        for (occurrence, start) in occ {
            let sent: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM reminders_sent WHERE event_id = $1 AND user_id = $2 AND occurrence = $3 AND minutes = $4 AND method = $5)",
            )
            .bind(&event_id)
            .bind(&user_id)
            .bind(occurrence)
            .bind(minutes)
            .bind(&method)
            .fetch_one(db)
            .await?;
            if !sent {
                out.push(Due { event_id: event_id.clone(), user_id: user_id.clone(), minutes, method: method.clone(), occurrence, start });
            }
        }
    }
    Ok(out)
}

/// Claims a reminder: `true` for the one process that gets to deliver it.
async fn claim(db: &Db, d: &Due, now: i64) -> anyhow::Result<bool> {
    Ok(sqlx::query(
        "INSERT INTO reminders_sent (event_id, user_id, occurrence, minutes, method, sent_at) VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING",
    )
    .bind(&d.event_id)
    .bind(&d.user_id)
    .bind(d.occurrence)
    .bind(d.minutes)
    .bind(&d.method)
    .bind(now)
    .execute(db)
    .await?
    .rows_affected()
        == 1)
}

/// Delivers what's due. Returns how many went out.
pub async fn deliver_due(ing: &Ingestor, queue: &Queue, events: &Events, now: i64) -> anyhow::Result<usize> {
    let mut n = 0;
    for d in due(&ing.db, now).await? {
        if !claim(&ing.db, &d, now).await? {
            continue;
        }
        let Some(user) = calendars::user_by_id(&ing.db, &d.user_id).await? else { continue };
        let Some(ev) = calendar::get(&ing.db, &user, &d.event_id).await? else { continue };
        let title = if ev.busy_only { "Busy".to_string() } else { ev.title.clone() };
        if d.method == "email" {
            if let Err(e) = email(ing, queue, &user, &ev, &title, d.start).await {
                tracing::warn!(error = %e, event = d.event_id, "couldn't send a reminder email");
            }
        } else {
            events.publish(BusEvent::Reminder {
                user_id: user.id.clone(),
                event_id: ev.id.clone(),
                title,
                start_at: d.start,
                occurrence: d.occurrence,
                minutes: d.minutes,
            });
        }
        n += 1;
    }
    // What was delivered a month ago is no longer needed to avoid repeats.
    sqlx::query("DELETE FROM reminders_sent WHERE sent_at < $1").bind(now - 30 * 86_400).execute(&ing.db).await?;
    Ok(n)
}

async fn email(
    ing: &Ingestor,
    queue: &Queue,
    user: &crate::users::User,
    ev: &calendar::Event,
    title: &str,
    start: i64,
) -> anyhow::Result<()> {
    let mut occ = ev.clone();
    occ.end_at = start + (ev.end_at - ev.start_at);
    occ.start_at = start;
    let when = invites::when(&occ);
    let domain = util::domain_of(&user.email).unwrap_or_else(|| "localhost".into());
    let from = format!("noreply-calendar@{domain}");
    let mut text = format!("Reminder: {title}\nWhen: {when}\n");
    if let Some(l) = ev.location.as_deref().filter(|l| !l.trim().is_empty() && !ev.busy_only) {
        text.push_str(&format!("Where: {l}\n"));
    }
    text.push_str("\nYou get this email because you asked for a reminder of this event in RustMail Calendar.\n");
    let msg = lettre::Message::builder()
        .from(lettre::message::Mailbox::new(Some("RustMail Calendar".into()), from.parse()?))
        .to(user.email.parse()?)
        .subject(util::header_safe(&format!("Reminder: {title} — {when}")))
        .message_id(Some(format!("<{}@{domain}>", util::new_id("m"))))
        .header(lettre::message::header::ContentType::TEXT_PLAIN)
        .body(text)?;
    invites::deliver(ing, queue, &from, &user.email, msg.formatted()).await
}

/// In-app reminders delivered to a person in the last hour for occurrences that haven't ended (the
/// app shows them when it opens, if it was closed when they went out).
pub async fn recent(db: &Db, user_id: &str, now: i64) -> anyhow::Result<Vec<serde_json::Value>> {
    type R = (String, i64, i32, i64, i64, String);
    let rows: Vec<R> = sqlx::query_as(
        "SELECT s.event_id, s.occurrence, s.minutes, s.sent_at, e.end_at - e.start_at, e.title FROM reminders_sent s
           JOIN events e ON e.id = s.event_id WHERE s.user_id = $1 AND s.method = 'notify' AND s.sent_at > $2 ORDER BY s.sent_at DESC LIMIT 50",
    )
    .bind(user_id)
    .bind(now - 3600)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .filter(|(_, occ, _, _, dur, _)| occ + dur > now)
        .map(|(event_id, occurrence, minutes, sent_at, _, title)| {
            serde_json::json!({"event_id": event_id, "start_at": occurrence, "occurrence": occurrence, "minutes": minutes, "sent_at": sent_at, "title": title})
        })
        .collect())
}

/// Worker: every 30 seconds, until the server stops.
pub async fn run_worker(ing: Ingestor, queue: Queue, mut shutdown: watch::Receiver<bool>) {
    loop {
        if *shutdown.borrow() {
            return;
        }
        if let Err(e) = deliver_due(&ing, &queue, &ing.events, util::now()).await {
            tracing::warn!(error = %e, "error delivering calendar reminders");
        }
        tokio::select! {
            _ = shutdown.changed() => return,
            _ = tokio::time::sleep(Duration::from_secs(30)) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleaning() {
        let r = |m: i32, k: &str| Reminder { minutes: m, method: k.into() };
        assert_eq!(clean(&[r(30, "email"), r(10, "notify"), r(10, "notify")]).unwrap(), vec![r(10, "notify"), r(30, "email")]);
        assert!(clean(&[r(-1, "notify")]).is_err());
        assert!(clean(&[r(10, "sms")]).is_err());
        assert!(clean(&vec![r(1, "notify"); 6]).is_err());
    }
}
