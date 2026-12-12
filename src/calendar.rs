//! Calendar: my own events and those I'm invited to, with an optional meeting.

use crate::{db::Db, meet, users::User, util};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Deserialize, Default)]
pub struct EventInput {
    pub title: Option<String>,
    pub description: Option<String>,
    pub location: Option<String>,
    pub start_at: Option<i64>,
    pub end_at: Option<i64>,
    pub all_day: Option<bool>,
    pub color: Option<String>,
    pub attendees: Option<Vec<String>>,
    pub with_meet: Option<bool>,
}

#[derive(Debug, Serialize, Clone)]
pub struct Attendee {
    pub email: String,
    pub name: Option<String>,
    /// `needs_action`, `accepted`, `tentative` or `declined`.
    pub status: String,
}

/// Answers a guest can give.
pub const STATUSES: [&str; 3] = ["accepted", "tentative", "declined"];

#[derive(Debug, Serialize, Clone)]
pub struct Event {
    pub id: String,
    pub title: String,
    pub description: Option<String>,
    pub location: Option<String>,
    pub start_at: i64,
    pub end_at: i64,
    pub all_day: bool,
    pub color: Option<String>,
    pub meet_code: Option<String>,
    pub attendees: Vec<Attendee>,
    pub owner: Value,
    pub is_owner: bool,
    /// My answer, if I'm a guest.
    pub my_status: Option<String>,
    /// Grows with each change the guests are told about (iCalendar `SEQUENCE`).
    pub sequence: i32,
    /// The booking that created it, if it came from a booking page.
    pub booking_id: Option<String>,
    #[serde(skip)]
    pub owner_id: String,
}

type Row = (
    String,
    String,
    Option<String>,
    Option<String>,
    i64,
    i64,
    bool,
    Option<String>,
    Option<String>,
    String,
    String,
    String,
    i32,
    Option<String>,
);

const SELECT: &str = "SELECT e.id, e.title, e.description, e.location, e.start_at, e.end_at, e.all_day, e.color, e.meet_code,
       u.id, u.name, u.email, e.sequence, e.booking_id FROM events e JOIN users u ON u.id = e.owner_user_id";

async fn hydrate(db: &Db, me: &User, rows: Vec<Row>) -> anyhow::Result<Vec<Event>> {
    let mut out = Vec::with_capacity(rows.len());
    for (
        id,
        title,
        description,
        location,
        start_at,
        end_at,
        all_day,
        color,
        meet_code,
        owner_id,
        owner_name,
        owner_email,
        sequence,
        booking_id,
    ) in rows
    {
        let attendees: Vec<(String, Option<String>, String)> =
            sqlx::query_as("SELECT email, name, status FROM event_attendees WHERE event_id = $1 ORDER BY email")
                .bind(&id)
                .fetch_all(db)
                .await?;
        let my_status = attendees.iter().find(|(e, _, _)| e.eq_ignore_ascii_case(&me.email)).map(|(_, _, s)| s.clone());
        out.push(Event {
            id,
            title,
            description,
            location,
            start_at,
            end_at,
            all_day,
            color,
            meet_code,
            attendees: attendees.into_iter().map(|(email, name, status)| Attendee { email, name, status }).collect(),
            owner: json!({"name": owner_name, "email": owner_email}),
            is_owner: owner_id == me.id,
            my_status,
            sequence,
            booking_id,
            owner_id,
        });
    }
    Ok(out)
}

pub async fn list(db: &Db, me: &User, from: i64, to: i64) -> anyhow::Result<Vec<Event>> {
    let sql = format!(
        "{SELECT} WHERE e.start_at < $2 AND e.end_at > $1
           AND (e.owner_user_id = $3 OR e.id IN (SELECT event_id FROM event_attendees WHERE email = $4))
         ORDER BY e.start_at LIMIT 2000"
    );
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(from).bind(to).bind(&me.id).bind(&me.email).fetch_all(db).await?;
    hydrate(db, me, rows).await
}

pub async fn get(db: &Db, me: &User, id: &str) -> anyhow::Result<Option<Event>> {
    let sql =
        format!("{SELECT} WHERE e.id = $1 AND (e.owner_user_id = $2 OR e.id IN (SELECT event_id FROM event_attendees WHERE email = $3))");
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(id).bind(&me.id).bind(&me.email).fetch_all(db).await?;
    Ok(hydrate(db, me, rows).await?.pop())
}

fn validate_times(start: i64, end: i64) -> Result<(), String> {
    if end <= start {
        return Err("End time must be after start time".into());
    }
    if end - start > 366 * 86400 {
        return Err("An event can't last more than a year".into());
    }
    Ok(())
}

fn clean_attendees(list: &[String], me: &User) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for a in list {
        let a = util::normalize_address(a);
        if a.contains('@') && a != me.email && !out.contains(&a) {
            out.push(a);
        }
    }
    out.truncate(200);
    out
}

/// Creates the event. Returns the event and the list of new guests (to send them the invitation).
pub async fn create(db: &Db, me: &User, input: EventInput) -> Result<(Event, Vec<String>), String> {
    let title = input.title.as_deref().map(str::trim).filter(|t| !t.is_empty()).unwrap_or("(No title)").to_string();
    let (start, end) = match (input.start_at, input.end_at) {
        (Some(s), Some(e)) => (s, e),
        _ => return Err("Start or end date is missing".into()),
    };
    validate_times(start, end)?;
    let meet_code =
        if input.with_meet.unwrap_or(false) { Some(create_room_for_event(db, me, &title).await.map_err(|e| e.to_string())?) } else { None };
    let id = util::new_id("evt");
    let now = util::now();
    let attendees = clean_attendees(input.attendees.as_deref().unwrap_or(&[]), me);
    let mut tx = db.begin().await.map_err(|e| e.to_string())?;
    sqlx::query(
        "INSERT INTO events (id, owner_user_id, title, description, location, start_at, end_at, all_day, color, meet_code, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
    )
    .bind(&id)
    .bind(&me.id)
    .bind(&title)
    .bind(&input.description)
    .bind(&input.location)
    .bind(start)
    .bind(end)
    .bind(input.all_day.unwrap_or(false))
    .bind(&input.color)
    .bind(&meet_code)
    .bind(now)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;
    for a in &attendees {
        sqlx::query("INSERT INTO event_attendees (event_id, email, token) VALUES ($1, $2, $3)")
            .bind(&id)
            .bind(a)
            .bind(new_token())
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
    }
    tx.commit().await.map_err(|e| e.to_string())?;
    let ev = get(db, me, &id).await.map_err(|e| e.to_string())?.ok_or("event lost")?;
    Ok((ev, attendees))
}

async fn create_room_for_event(db: &Db, me: &User, title: &str) -> anyhow::Result<String> {
    let code = meet::new_room_code();
    sqlx::query("INSERT INTO meet_rooms (code, name, owner_user_id, lobby_enabled, created_at) VALUES ($1, $2, $3, TRUE, $4)")
        .bind(&code)
        .bind(title)
        .bind(&me.id)
        .bind(util::now())
        .execute(db)
        .await?;
    Ok(code)
}

/// What an edit changed, to tell each guest what concerns them.
pub struct Updated {
    pub event: Event,
    /// New guests: they get the invitation.
    pub added: Vec<String>,
    /// Guests taken off: they get a cancellation.
    pub removed: Vec<String>,
    /// Whether something the guests see changed (time, title, place, call): the rest get an update.
    pub changed: bool,
}

/// Only the owner edits.
pub async fn update(db: &Db, me: &User, id: &str, input: EventInput) -> Result<Option<Updated>, String> {
    let Some(cur) = get(db, me, id).await.map_err(|e| e.to_string())? else { return Ok(None) };
    if !cur.is_owner {
        return Err("Only the organizer can edit the event".into());
    }
    let start = input.start_at.unwrap_or(cur.start_at);
    let end = input.end_at.unwrap_or(cur.end_at);
    validate_times(start, end)?;
    let meet_code = match (input.with_meet, &cur.meet_code) {
        (Some(true), None) => {
            Some(create_room_for_event(db, me, input.title.as_deref().unwrap_or(&cur.title)).await.map_err(|e| e.to_string())?)
        }
        (Some(false), _) => None,
        (_, existing) => existing.clone(),
    };
    let title = input.title.map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).unwrap_or(cur.title.clone());
    let description = input.description.or(cur.description.clone());
    let location = input.location.or(cur.location.clone());
    let all_day = input.all_day.unwrap_or(cur.all_day);
    let changed = title != cur.title
        || description != cur.description
        || location != cur.location
        || start != cur.start_at
        || end != cur.end_at
        || all_day != cur.all_day
        || meet_code != cur.meet_code;
    sqlx::query(
        "UPDATE events SET title = $1, description = $2, location = $3, start_at = $4, end_at = $5, all_day = $6, color = $7, meet_code = $8, updated_at = $9,
                sequence = sequence + $11
         WHERE id = $10",
    )
    .bind(&title)
    .bind(&description)
    .bind(&location)
    .bind(start)
    .bind(end)
    .bind(all_day)
    .bind(input.color.or(cur.color.clone()))
    .bind(&meet_code)
    .bind(util::now())
    .bind(id)
    .bind(i32::from(changed))
    .execute(db)
    .await
    .map_err(|e| e.to_string())?;
    let mut added = Vec::new();
    let mut removed = Vec::new();
    if let Some(list) = input.attendees {
        let wanted = clean_attendees(&list, me);
        let before: Vec<String> = cur.attendees.iter().map(|a| a.email.clone()).collect();
        // Guests who stay keep their answer, name and link.
        for a in before.iter().filter(|a| !wanted.iter().any(|w| w.eq_ignore_ascii_case(a))) {
            sqlx::query("DELETE FROM event_attendees WHERE event_id = $1 AND email = $2")
                .bind(id)
                .bind(a)
                .execute(db)
                .await
                .map_err(|e| e.to_string())?;
            removed.push(a.clone());
        }
        for a in wanted.iter().filter(|w| !before.iter().any(|b| b.eq_ignore_ascii_case(w))) {
            sqlx::query("INSERT INTO event_attendees (event_id, email, token) VALUES ($1, $2, $3)")
                .bind(id)
                .bind(a)
                .bind(new_token())
                .execute(db)
                .await
                .map_err(|e| e.to_string())?;
            added.push(a.clone());
        }
    }
    // A change of time asks everyone again.
    if start != cur.start_at || end != cur.end_at {
        sqlx::query("UPDATE event_attendees SET status = 'needs_action', responded_at = NULL WHERE event_id = $1")
            .bind(id)
            .execute(db)
            .await
            .map_err(|e| e.to_string())?;
    }
    let ev = get(db, me, id).await.map_err(|e| e.to_string())?.ok_or("event lost")?;
    Ok(Some(Updated { event: ev, added, removed, changed }))
}

/// Deletes it; returns it as it was, to send the guests the cancellation.
pub async fn delete(db: &Db, me: &User, id: &str) -> Result<Option<Event>, String> {
    let Some(cur) = get(db, me, id).await.map_err(|e| e.to_string())? else { return Ok(None) };
    if !cur.is_owner {
        return Err("Only the organizer can delete the event".into());
    }
    sqlx::query("DELETE FROM events WHERE id = $1").bind(id).execute(db).await.map_err(|e| e.to_string())?;
    // A booking whose event is deleted is cancelled too.
    if let Some(b) = &cur.booking_id {
        sqlx::query("UPDATE bookings SET status = 'cancelled', cancelled_at = $2 WHERE id = $1 AND status = 'confirmed'")
            .bind(b)
            .bind(util::now())
            .execute(db)
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(Some(cur))
}

/// A private token for links (answer to an invitation, manage a booking).
pub fn new_token() -> String {
    use base64::Engine;
    let bytes: [u8; 24] = rand::random();
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

pub fn valid_token(t: &str) -> bool {
    t.len() == 32 && t.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

/// A guest with an account answers from RustMail. Returns the event, or `None` if they aren't invited.
pub async fn rsvp(db: &Db, me: &User, id: &str, status: &str) -> Result<Option<Event>, String> {
    if !STATUSES.contains(&status) {
        return Err("The answer must be accepted, tentative or declined".into());
    }
    let n = sqlx::query("UPDATE event_attendees SET status = $3, responded_at = $4 WHERE event_id = $1 AND email = $2")
        .bind(id)
        .bind(&me.email)
        .bind(status)
        .bind(util::now())
        .execute(db)
        .await
        .map_err(|e| e.to_string())?
        .rows_affected();
    if n == 0 {
        return Ok(None);
    }
    get(db, me, id).await.map_err(|e| e.to_string())
}

/// What a guest sees from the link in their invitation.
#[derive(Debug, Serialize)]
pub struct Invitation {
    pub event_id: String,
    pub title: String,
    pub description: Option<String>,
    pub location: Option<String>,
    pub start_at: i64,
    pub end_at: i64,
    pub all_day: bool,
    pub meet_code: Option<String>,
    pub organizer: String,
    pub email: String,
    pub status: String,
    #[serde(skip)]
    pub owner_id: String,
}

pub async fn invitation(db: &Db, token: &str) -> anyhow::Result<Option<Invitation>> {
    if !valid_token(token) {
        return Ok(None);
    }
    type InvitationRow = (String, String, Option<String>, Option<String>, i64, i64, bool, Option<String>, String, String, String, String);
    let r: Option<InvitationRow> = sqlx::query_as(
        "SELECT e.id, e.title, e.description, e.location, e.start_at, e.end_at, e.all_day, e.meet_code, u.name, a.email, a.status, u.id
             FROM event_attendees a JOIN events e ON e.id = a.event_id JOIN users u ON u.id = e.owner_user_id WHERE a.token = $1",
    )
    .bind(token)
    .fetch_optional(db)
    .await?;
    Ok(r.map(|(event_id, title, description, location, start_at, end_at, all_day, meet_code, organizer, email, status, owner_id)| {
        Invitation { event_id, title, description, location, start_at, end_at, all_day, meet_code, organizer, email, status, owner_id }
    }))
}

/// Answer from the link in the invitation.
pub async fn rsvp_token(db: &Db, token: &str, status: &str) -> Result<Option<Invitation>, String> {
    if !STATUSES.contains(&status) {
        return Err("The answer must be accepted, tentative or declined".into());
    }
    if !valid_token(token) {
        return Ok(None);
    }
    sqlx::query("UPDATE event_attendees SET status = $2, responded_at = $3 WHERE token = $1")
        .bind(token)
        .bind(status)
        .bind(util::now())
        .execute(db)
        .await
        .map_err(|e| e.to_string())?;
    invitation(db, token).await.map_err(|e| e.to_string())
}

/// An iCalendar reply (`METHOD:REPLY`) that a guest's calendar sent to the organizer. Only applied if
/// it reaches the organizer's mailbox, is for one of their events and comes from that guest.
/// Returns the event id and the guests' emails when it changes something.
pub async fn apply_reply(
    db: &Db,
    mailbox_id: &str,
    from_addr: &str,
    reply: &crate::ics::Reply,
) -> anyhow::Result<Option<(String, String)>> {
    let Some(id) = reply.uid.split('@').next().filter(|i| i.starts_with("evt_")) else { return Ok(None) };
    if !reply.attendee.eq_ignore_ascii_case(from_addr) {
        return Ok(None);
    }
    let owner: Option<String> = sqlx::query_scalar(
        "SELECT e.owner_user_id FROM events e JOIN users u ON u.id = e.owner_user_id WHERE e.id = $1 AND u.mailbox_id = $2",
    )
    .bind(id)
    .bind(mailbox_id)
    .fetch_optional(db)
    .await?;
    let Some(owner) = owner else { return Ok(None) };
    let n = sqlx::query("UPDATE event_attendees SET status = $3, responded_at = $4 WHERE event_id = $1 AND email = $2")
        .bind(id)
        .bind(&reply.attendee)
        .bind(&reply.status)
        .bind(util::now())
        .execute(db)
        .await?
        .rows_affected();
    Ok((n > 0).then(|| (id.to_string(), owner)))
}

/// Times when each person of the organization is busy (their events and those they haven't declined;
/// not all-day ones). Only start and end: never titles. Unknown addresses are left out.
pub async fn busy(db: &Db, emails: &[String], from: i64, to: i64) -> anyhow::Result<Vec<(String, Vec<(i64, i64)>)>> {
    let mut out = Vec::new();
    for email in emails.iter().take(20) {
        let user: Option<(String, String)> =
            sqlx::query_as("SELECT id, email FROM users WHERE email = $1").bind(email).fetch_optional(db).await?;
        let Some((uid, email)) = user else { continue };
        let rows: Vec<(i64, i64)> = sqlx::query_as(
            "SELECT e.start_at, e.end_at FROM events e
             WHERE e.start_at < $2 AND e.end_at > $1 AND NOT e.all_day
               AND (e.owner_user_id = $3
                    OR EXISTS (SELECT 1 FROM event_attendees a WHERE a.event_id = e.id AND a.email = $4 AND a.status <> 'declined'))
             ORDER BY e.start_at LIMIT 2000",
        )
        .bind(from)
        .bind(to)
        .bind(&uid)
        .bind(&email)
        .fetch_all(db)
        .await?;
        out.push((email, merge(rows)));
    }
    Ok(out)
}

/// Joins overlapping intervals (the input sorted by start).
pub fn merge(mut v: Vec<(i64, i64)>) -> Vec<(i64, i64)> {
    v.sort();
    let mut out: Vec<(i64, i64)> = Vec::with_capacity(v.len());
    for (a, b) in v {
        match out.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}
