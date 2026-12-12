//! Calendars in and out of RustMail as iCalendar files:
//!
//! - **Import** an `.ics` into one of my calendars. Events are matched by `UID`: importing the same
//!   file again updates them instead of duplicating them. Nobody gets an invitation (guests aren't
//!   imported).
//! - **Subscriptions** to a calendar published elsewhere (`https://…` or `webcal://…`): read-only,
//!   refreshed every hour, and what disappears from the source disappears here. The address is
//!   fetched with the protections of the image proxy (see `privacy::proxy`): only public addresses
//!   (checked after resolving DNS and again when connecting), redirects checked hop by hop, size
//!   and time limits.
//! - **Private feed** `/ical/<token>.ics` of my calendars, for other calendar apps. Whoever has the
//!   address sees the events, so it can be revoked or changed at any time.

use crate::{
    calendar::{self, Event},
    calendars,
    db::Db,
    ics::{self, Parsed},
    invites::{self, Organizer},
    privacy::proxy,
    recur::{Rule, Series},
    users::User,
    util,
};
use chrono_tz::Tz;
use serde::Serialize;
use std::{collections::HashMap, time::Duration};
use tokio::sync::watch;

/// Largest calendar file read (import or subscription).
pub const MAX_ICS_BYTES: usize = 5 * 1024 * 1024;
/// Most events read from one file.
const MAX_EVENTS: usize = 5000;
/// Subscriptions are refreshed when their copy is older than this.
pub const REFRESH_EVERY: i64 = 3600;
/// Most subscriptions per person.
const MAX_SUBSCRIPTIONS: i64 = 30;

#[derive(Debug, Default, Serialize, PartialEq, Eq)]
pub struct Summary {
    pub created: usize,
    pub updated: usize,
    pub removed: usize,
    /// Events left out (no start, too long…) or repeat rules that couldn't be read.
    pub skipped: usize,
}

/// The repeat of a master event, ready to store.
struct Master {
    rrule: Option<String>,
    until_at: Option<i64>,
}

fn prepare(p: &Parsed) -> Result<Master, ()> {
    if p.end < p.start || p.end - p.start > 366 * 86_400 {
        return Err(());
    }
    let tz: Tz = p.timezone.parse().unwrap_or(chrono_tz::UTC);
    let (rrule, until_at) = match p.rrule.as_deref().map(Rule::parse) {
        None => (None, None),
        Some(Ok(mut r)) => {
            r.normalize(tz, p.all_day);
            let until = Series { rule: &r, tz, start: p.start, end: p.end.max(p.start + 1), all_day: p.all_day }.last_end();
            (Some(r.to_rrule()), until)
        }
        Some(Err(_)) => return Err(()),
    };
    Ok(Master { rrule, until_at })
}

/// Reads an iCalendar into a calendar of `owner`. With `replace` (subscriptions), events whose
/// `UID` isn't in the file any more are removed.
pub async fn import(db: &Db, calendar_id: &str, owner_id: &str, text: &str, replace: bool) -> Result<Summary, String> {
    if text.len() > MAX_ICS_BYTES {
        return Err("The calendar file is too large (maximum 5 MB)".into());
    }
    if !text.contains("BEGIN:VCALENDAR") && !text.contains("BEGIN:VEVENT") {
        return Err("That isn't an iCalendar (.ics) file".into());
    }
    let parsed = ics::parse_events(text, chrono_tz::UTC);
    let mut sum = Summary::default();
    if parsed.len() > MAX_EVENTS {
        sum.skipped += parsed.len() - MAX_EVENTS;
    }
    let parsed = &parsed[..parsed.len().min(MAX_EVENTS)];
    let now = util::now();
    let mut tx = db.begin().await.map_err(|e| e.to_string())?;
    let mut ids: HashMap<&str, String> = HashMap::new();
    for p in parsed.iter().filter(|p| p.recurrence_id.is_none()) {
        let existing: Option<String> =
            sqlx::query_scalar("SELECT id FROM events WHERE calendar_id = $1 AND uid = $2 AND parent_id IS NULL")
                .bind(calendar_id)
                .bind(&p.uid)
                .fetch_optional(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
        if p.cancelled {
            if let Some(id) = existing {
                sqlx::query("DELETE FROM events WHERE id = $1").bind(&id).execute(&mut *tx).await.map_err(|e| e.to_string())?;
                sum.removed += 1;
            }
            continue;
        }
        let Ok(m) = prepare(p) else {
            sum.skipped += 1;
            continue;
        };
        let title = if p.title.trim().is_empty() { "(No title)".to_string() } else { util::truncate_chars(&p.title, 500) };
        let description = p.description.as_deref().map(|d| util::truncate_chars(d, 20_000));
        let location = p.location.as_deref().map(|l| util::truncate_chars(l, 500));
        let id = match existing {
            Some(id) => {
                sqlx::query(
                    "UPDATE events SET title = $2, description = $3, location = $4, start_at = $5, end_at = $6, all_day = $7, timezone = $8,
                            rrule = $9, until_at = $10, exdates = $11, sequence = sequence + 1, updated_at = $12 WHERE id = $1",
                )
                .bind(&id)
                .bind(&title)
                .bind(&description)
                .bind(&location)
                .bind(p.start)
                .bind(p.end)
                .bind(p.all_day)
                .bind(&p.timezone)
                .bind(&m.rrule)
                .bind(m.until_at)
                .bind(&p.exdates)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
                // Its changed occurrences come again from the file.
                sqlx::query("DELETE FROM events WHERE parent_id = $1").bind(&id).execute(&mut *tx).await.map_err(|e| e.to_string())?;
                sum.updated += 1;
                id
            }
            None => {
                let id = util::new_id("evt");
                sqlx::query(
                    "INSERT INTO events (id, owner_user_id, calendar_id, uid, title, description, location, start_at, end_at, all_day, timezone,
                                         rrule, until_at, exdates, created_at, updated_at)
                     VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $15)",
                )
                .bind(&id)
                .bind(owner_id)
                .bind(calendar_id)
                .bind(&p.uid)
                .bind(&title)
                .bind(&description)
                .bind(&location)
                .bind(p.start)
                .bind(p.end)
                .bind(p.all_day)
                .bind(&p.timezone)
                .bind(&m.rrule)
                .bind(m.until_at)
                .bind(&p.exdates)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
                sum.created += 1;
                id
            }
        };
        ids.insert(p.uid.as_str(), id);
    }
    // Changed (or cancelled) occurrences of the series just read.
    for p in parsed.iter().filter(|p| p.recurrence_id.is_some()) {
        let (Some(parent), Some(rid)) = (ids.get(p.uid.as_str()), p.recurrence_id) else {
            sum.skipped += 1;
            continue;
        };
        if p.cancelled {
            sqlx::query("UPDATE events SET exdates = array_append(exdates, $2) WHERE id = $1 AND NOT ($2 = ANY(exdates))")
                .bind(parent)
                .bind(rid)
                .execute(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
            continue;
        }
        if p.end < p.start || p.end - p.start > 366 * 86_400 {
            sum.skipped += 1;
            continue;
        }
        sqlx::query(
            "INSERT INTO events (id, owner_user_id, calendar_id, title, description, location, start_at, end_at, all_day, timezone,
                                 parent_id, recurrence_id, created_at, updated_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $13)
             ON CONFLICT (parent_id, recurrence_id) WHERE parent_id IS NOT NULL DO NOTHING",
        )
        .bind(util::new_id("evt"))
        .bind(owner_id)
        .bind(calendar_id)
        .bind(if p.title.trim().is_empty() { "(No title)".to_string() } else { util::truncate_chars(&p.title, 500) })
        .bind(p.description.as_deref().map(|d| util::truncate_chars(d, 20_000)))
        .bind(p.location.as_deref().map(|l| util::truncate_chars(l, 500)))
        .bind(p.start)
        .bind(p.end)
        .bind(p.all_day)
        .bind(&p.timezone)
        .bind(parent)
        .bind(rid)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    }
    if replace {
        let keep: Vec<String> = ids.keys().map(|u| u.to_string()).collect();
        let n = sqlx::query("DELETE FROM events WHERE calendar_id = $1 AND parent_id IS NULL AND (uid IS NULL OR NOT (uid = ANY($2)))")
            .bind(calendar_id)
            .bind(&keep)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?
            .rows_affected();
        sum.removed += n as usize;
    }
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(sum)
}

/// `webcal://` and `webcals://` are `https://`.
pub fn normalize_url(raw: &str) -> Result<reqwest::Url, String> {
    let raw = raw.trim();
    let lower = raw.to_ascii_lowercase();
    let fixed = if lower.starts_with("webcal://") {
        format!("https://{}", &raw[9..])
    } else if lower.starts_with("webcals://") {
        format!("https://{}", &raw[10..])
    } else {
        raw.to_string()
    };
    let url = reqwest::Url::parse(&fixed).map_err(|_| "Write the address of the calendar (https://…)".to_string())?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() || !url.username().is_empty() || url.password().is_some() {
        return Err("Write the address of the calendar (https://…)".into());
    }
    if fixed.len() > 2000 {
        return Err("The address is too long".into());
    }
    Ok(url)
}

fn fetch_error(e: proxy::ProxyError) -> String {
    match e {
        proxy::ProxyError::Forbidden => "That address points to a private network, which isn't allowed".into(),
        proxy::ProxyError::BadUrl => "Write the address of the calendar (https://…)".into(),
        proxy::ProxyError::TooLarge => "The calendar is too large (maximum 5 MB)".into(),
        proxy::ProxyError::NotImage => "That address isn't an iCalendar".into(),
        proxy::ProxyError::Upstream(m) => format!("Couldn't read the calendar: {m}"),
    }
}

/// Downloads a calendar from a public address.
pub async fn fetch(db: &Db, url: &reqwest::Url) -> Result<String, String> {
    let allow = proxy::allow_list(db).await;
    let http = proxy::guarded_client(&allow, "RustMail-Calendar/1.0");
    let mut url = url.clone();
    let mut hops = 0;
    let resp = loop {
        proxy::check_url(&url, &allow).await.map_err(fetch_error)?;
        let r = http.get(url.clone()).header(reqwest::header::ACCEPT, "text/calendar, text/plain;q=0.5, */*;q=0.1").send().await.map_err(
            |e| {
                if proxy::forbidden_destination(&e) {
                    fetch_error(proxy::ProxyError::Forbidden)
                } else if e.is_timeout() {
                    "Couldn't read the calendar: timed out".into()
                } else {
                    "Couldn't read the calendar: couldn't connect".into()
                }
            },
        )?;
        if r.status().is_redirection() {
            hops += 1;
            if hops > 4 {
                return Err("Couldn't read the calendar: too many redirects".into());
            }
            let loc = r.headers().get(reqwest::header::LOCATION).and_then(|v| v.to_str().ok()).ok_or("Couldn't read the calendar")?;
            url = url.join(loc).map_err(|_| "Couldn't read the calendar")?;
            continue;
        }
        break r;
    };
    if !resp.status().is_success() {
        return Err(format!("Couldn't read the calendar: the server answered {}", resp.status().as_u16()));
    }
    if resp.content_length().is_some_and(|n| n as usize > MAX_ICS_BYTES) {
        return Err(fetch_error(proxy::ProxyError::TooLarge));
    }
    let mut resp = resp;
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|_| "Couldn't read the calendar: network error".to_string())? {
        if body.len() + chunk.len() > MAX_ICS_BYTES {
            return Err(fetch_error(proxy::ProxyError::TooLarge));
        }
        body.extend_from_slice(&chunk);
    }
    let text = String::from_utf8_lossy(&body).into_owned();
    if !text.contains("BEGIN:VCALENDAR") {
        return Err(fetch_error(proxy::ProxyError::NotImage));
    }
    Ok(text)
}

/// Subscribes `me` to a calendar elsewhere. It's read the first time right away: if it can't be
/// read, nothing is created.
pub async fn subscribe(db: &Db, me: &User, raw_url: &str, name: Option<&str>, color: Option<&str>) -> Result<calendars::Calendar, String> {
    let url = normalize_url(raw_url)?;
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM calendars WHERE owner_user_id = $1 AND kind = 'subscription'")
        .bind(&me.id)
        .fetch_one(db)
        .await
        .map_err(|e| e.to_string())?;
    if n >= MAX_SUBSCRIPTIONS {
        return Err("You have too many subscriptions".into());
    }
    let text = fetch(db, &url).await?;
    let name = name
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(|n| util::truncate_chars(n, 80))
        .unwrap_or_else(|| calendar_name(&text).unwrap_or_else(|| url.host_str().unwrap_or("Calendar").to_string()));
    let color = calendars::clean_color(color)?.unwrap_or_else(|| "#0369a1".into());
    let id = util::new_id("cal");
    let now = util::now();
    sqlx::query(
        "INSERT INTO calendars (id, owner_user_id, kind, name, color, source_url, created_at, updated_at)
         VALUES ($1, $2, 'subscription', $3, $4, $5, $6, $6)",
    )
    .bind(&id)
    .bind(&me.id)
    .bind(&name)
    .bind(&color)
    .bind(url.as_str())
    .bind(now)
    .execute(db)
    .await
    .map_err(|e| e.to_string())?;
    let res = import(db, &id, &me.id, &text, true).await;
    let err = res.as_ref().err().cloned();
    sqlx::query("UPDATE calendars SET fetched_at = $2, fetch_error = $3 WHERE id = $1")
        .bind(&id)
        .bind(now)
        .bind(&err)
        .execute(db)
        .await
        .map_err(|e| e.to_string())?;
    if let Some(e) = err {
        sqlx::query("DELETE FROM calendars WHERE id = $1").bind(&id).execute(db).await.map_err(|e| e.to_string())?;
        return Err(e);
    }
    calendars::get_own(db, me, &id).await.map_err(|e| e.to_string())?.ok_or_else(|| "calendar lost".into())
}

/// `X-WR-CALNAME`, the name most calendars publish.
fn calendar_name(text: &str) -> Option<String> {
    text.lines()
        .find_map(|l| l.strip_prefix("X-WR-CALNAME:").or_else(|| l.strip_prefix("X-WR-CALNAME;VALUE=TEXT:")))
        .map(|n| util::truncate_chars(n.trim().replace("\\,", ",").replace("\\;", ";").as_str(), 80))
        .filter(|n| !n.is_empty())
}

/// Reads a subscription again. Errors are kept on the calendar (shown to its owner).
pub async fn refresh(db: &Db, calendar_id: &str) -> Result<Summary, String> {
    let row: Option<(String, Option<String>)> =
        sqlx::query_as("SELECT owner_user_id, source_url FROM calendars WHERE id = $1 AND kind = 'subscription'")
            .bind(calendar_id)
            .fetch_optional(db)
            .await
            .map_err(|e| e.to_string())?;
    let Some((owner, Some(src))) = row else { return Err("Calendar not found".into()) };
    let res = match normalize_url(&src) {
        Ok(url) => match fetch(db, &url).await {
            Ok(text) => import(db, calendar_id, &owner, &text, true).await,
            Err(e) => Err(e),
        },
        Err(e) => Err(e),
    };
    sqlx::query("UPDATE calendars SET fetched_at = $2, fetch_error = $3 WHERE id = $1")
        .bind(calendar_id)
        .bind(util::now())
        .bind(res.as_ref().err())
        .execute(db)
        .await
        .map_err(|e| e.to_string())?;
    res
}

/// Worker: every five minutes, refreshes the subscriptions whose copy is older than an hour.
pub async fn run_refresher(db: Db, events: crate::events::Events, mut shutdown: watch::Receiver<bool>) {
    loop {
        if *shutdown.borrow() {
            return;
        }
        let due: Vec<(String, String)> = sqlx::query_as(
            "SELECT c.id, u.email FROM calendars c JOIN users u ON u.id = c.owner_user_id
              WHERE c.kind = 'subscription' AND (c.fetched_at IS NULL OR c.fetched_at < $1) ORDER BY c.fetched_at NULLS FIRST LIMIT 20",
        )
        .bind(util::now() - REFRESH_EVERY)
        .fetch_all(&db)
        .await
        .unwrap_or_default();
        for (id, email) in due {
            if let Err(e) = refresh(&db, &id).await {
                tracing::info!(calendar = id, error = e, "couldn't refresh a calendar subscription");
            }
            events.publish(crate::events::Event::CalendarChanged { emails: vec![email] });
        }
        tokio::select! {
            _ = shutdown.changed() => return,
            _ = tokio::time::sleep(Duration::from_secs(300)) => {}
        }
    }
}

// ---------- The private feed ----------

/// What the feed carries: the events of my own calendars (not subscriptions) and the ones I'm
/// invited to and haven't declined, from a year ago on.
pub async fn feed(db: &Db, me: &User, base_url: &str) -> anyhow::Result<String> {
    let since = util::now() - 365 * 86_400;
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT e.id FROM events e LEFT JOIN calendars c ON c.id = e.calendar_id
          WHERE (e.owner_user_id = $1 AND COALESCE(c.kind, 'personal') = 'personal'
                 OR COALESCE(e.parent_id, e.id) IN (SELECT event_id FROM event_attendees WHERE email = $2 AND status <> 'declined'))
            AND ((e.rrule IS NULL AND e.end_at > $3) OR (e.rrule IS NOT NULL AND (e.until_at IS NULL OR e.until_at > $3))
                 OR e.parent_id IS NOT NULL)
          ORDER BY e.start_at LIMIT 5000",
    )
    .bind(&me.id)
    .bind(&me.email)
    .bind(since)
    .fetch_all(db)
    .await?;
    let events = calendar::get_many(db, me, &ids).await?;
    Ok(feed_ics(&events, &format!("{} (RustMail)", me.name), base_url))
}

fn feed_ics(events: &[Event], name: &str, base_url: &str) -> String {
    let orgs: Vec<(String, String)> = events.iter().map(|e| (e.owner_name.clone(), e.owner_email.clone())).collect();
    let attendees: Vec<Vec<(String, String)>> =
        events.iter().map(|e| e.attendees.iter().map(|a| (a.email.clone(), a.status.clone())).collect()).collect();
    let uids: Vec<String> =
        events.iter().map(|e| format!("{}@{}", e.key(), util::domain_of(&e.owner_email).unwrap_or_else(|| "rustmail".into()))).collect();
    let urls: Vec<Option<String>> = events.iter().map(|e| e.meet_code.as_ref().map(|c| format!("{base_url}/meet/{c}"))).collect();
    let organizers: Vec<Organizer> = orgs.iter().map(|(n, e)| Organizer { name: n, email: e }).collect();
    let all: Vec<ics::IcsEvent> = events
        .iter()
        .enumerate()
        .map(|(i, e)| invites::ics_event(e, &uids[i], e.sequence, urls[i].as_deref(), &organizers[i], &attendees[i]))
        .collect();
    ics::calendar_of(None, &all, Some(name), util::now())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        assert_eq!(normalize_url("webcal://example.com/a.ics").unwrap().as_str(), "https://example.com/a.ics");
        assert_eq!(normalize_url(" WEBCALS://example.com/b ").unwrap().as_str(), "https://example.com/b");
        assert!(normalize_url("ftp://example.com/a.ics").is_err());
        assert!(normalize_url("https://user:pw@example.com/a.ics").is_err());
        assert!(normalize_url("not a url").is_err());
        assert_eq!(calendar_name("BEGIN:VCALENDAR\r\nX-WR-CALNAME:Holidays\\, Spain\r\n").as_deref(), Some("Holidays, Spain"));
    }
}
