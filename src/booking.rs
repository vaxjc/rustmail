//! Booking pages: a public link where anyone books a meeting with a user, choosing among the free
//! slots of their weekly availability. The booking becomes an event in the user's calendar (with a
//! video call if the page has one) and both get the invitation.

use crate::{
    calendar::{self, merge},
    db::Db,
    util,
};
use chrono::{Datelike, Duration, NaiveDate, NaiveTime, TimeZone, Utc, Weekday};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Days of the week as they're written in `availability`.
pub const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// Ranges of each day, minutes from midnight in the page's time zone: `{"mon": [[540, 1020]]}`.
pub type Availability = BTreeMap<String, Vec<[u32; 2]>>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Page {
    pub id: String,
    #[serde(skip_deserializing)]
    pub user_id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub duration_min: i32,
    pub buffer_before_min: i32,
    pub buffer_after_min: i32,
    pub min_notice_min: i32,
    pub max_days_ahead: i32,
    pub max_per_day: i32,
    pub timezone: String,
    pub availability: Availability,
    pub location: Option<String>,
    pub with_meet: bool,
    pub color: Option<String>,
    pub active: bool,
}

/// What can be changed (all optional when editing).
#[derive(Debug, Default, Deserialize)]
pub struct PageInput {
    pub slug: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub duration_min: Option<i32>,
    pub buffer_before_min: Option<i32>,
    pub buffer_after_min: Option<i32>,
    pub min_notice_min: Option<i32>,
    pub max_days_ahead: Option<i32>,
    pub max_per_day: Option<i32>,
    pub timezone: Option<String>,
    pub availability: Option<Availability>,
    pub location: Option<String>,
    pub with_meet: Option<bool>,
    pub color: Option<String>,
    pub active: Option<bool>,
}

#[derive(sqlx::FromRow)]
struct PageRow {
    id: String,
    user_id: String,
    slug: String,
    title: String,
    description: String,
    duration_min: i32,
    buffer_before_min: i32,
    buffer_after_min: i32,
    min_notice_min: i32,
    max_days_ahead: i32,
    max_per_day: i32,
    timezone: String,
    availability: String,
    location: Option<String>,
    with_meet: bool,
    color: Option<String>,
    active: bool,
}

const PAGE_COLS: &str = "id, user_id, slug, title, description, duration_min, buffer_before_min, buffer_after_min, min_notice_min,
    max_days_ahead, max_per_day, timezone, availability, location, with_meet, color, active";

fn page_of(r: PageRow) -> Page {
    Page {
        id: r.id,
        user_id: r.user_id,
        slug: r.slug,
        title: r.title,
        description: r.description,
        duration_min: r.duration_min,
        buffer_before_min: r.buffer_before_min,
        buffer_after_min: r.buffer_after_min,
        min_notice_min: r.min_notice_min,
        max_days_ahead: r.max_days_ahead,
        max_per_day: r.max_per_day,
        timezone: r.timezone,
        availability: serde_json::from_str(&r.availability).unwrap_or_default(),
        location: r.location,
        with_meet: r.with_meet,
        color: r.color,
        active: r.active,
    }
}

/// Weekdays 9:00–17:00.
pub fn default_availability() -> Availability {
    DAYS[..5].iter().map(|d| (d.to_string(), vec![[540, 1020]])).collect()
}

fn clean_slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.trim().to_lowercase().chars() {
        let c = match c {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c => c,
        };
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_matches('-').chars().take(60).collect::<String>().trim_matches('-').to_string()
}

/// Checks and normalizes a page; errors are for the user.
fn validate(p: &mut Page) -> Result<(), String> {
    p.title = util::truncate_chars(p.title.trim(), 120);
    if p.title.is_empty() {
        return Err("The page needs a title".into());
    }
    p.description = util::truncate_chars(p.description.trim(), 2000);
    p.slug = clean_slug(&p.slug);
    if p.slug.len() < 3 {
        return Err("The link needs at least 3 letters or numbers".into());
    }
    if !(5..=480).contains(&p.duration_min) {
        return Err("The duration must be between 5 minutes and 8 hours".into());
    }
    if !(0..=240).contains(&p.buffer_before_min) || !(0..=240).contains(&p.buffer_after_min) {
        return Err("The margins must be between 0 and 240 minutes".into());
    }
    if !(0..=60 * 24 * 30).contains(&p.min_notice_min) {
        return Err("The notice must be between 0 minutes and 30 days".into());
    }
    if !(1..=365).contains(&p.max_days_ahead) {
        return Err("Bookings can be made between 1 and 365 days ahead".into());
    }
    if !(0..=50).contains(&p.max_per_day) {
        return Err("The daily limit must be between 0 (none) and 50".into());
    }
    if p.timezone.parse::<Tz>().is_err() {
        return Err("Unknown time zone".into());
    }
    let mut clean = Availability::new();
    for (day, ranges) in &p.availability {
        if !DAYS.contains(&day.as_str()) {
            return Err(format!("Unknown day: {day}"));
        }
        let mut v: Vec<[u32; 2]> = Vec::new();
        for r in ranges.iter().take(8) {
            if r[0] >= r[1] || r[1] > 1440 {
                return Err("Each available range must end after it starts, within the day".into());
            }
            v.push(*r);
        }
        v.sort();
        if v.windows(2).any(|w| w[1][0] < w[0][1]) {
            return Err("The ranges of a day can't overlap".into());
        }
        if !v.is_empty() {
            clean.insert(day.clone(), v);
        }
    }
    if clean.is_empty() {
        return Err("Mark at least one available range".into());
    }
    p.availability = clean;
    p.location = p.location.as_deref().map(|l| util::truncate_chars(l.trim(), 300)).filter(|l| !l.is_empty());
    Ok(())
}

pub async fn list(db: &Db, user_id: &str) -> anyhow::Result<Vec<Page>> {
    let rows: Vec<PageRow> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {PAGE_COLS} FROM booking_pages WHERE user_id = $1 ORDER BY created_at")))
            .bind(user_id)
            .fetch_all(db)
            .await?;
    Ok(rows.into_iter().map(page_of).collect())
}

pub async fn by_slug(db: &Db, slug: &str) -> anyhow::Result<Option<Page>> {
    let r: Option<PageRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {PAGE_COLS} FROM booking_pages WHERE slug = $1")))
        .bind(slug.to_lowercase())
        .fetch_optional(db)
        .await?;
    Ok(r.map(page_of))
}

pub async fn get(db: &Db, user_id: &str, id: &str) -> anyhow::Result<Option<Page>> {
    let r: Option<PageRow> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {PAGE_COLS} FROM booking_pages WHERE id = $1 AND user_id = $2")))
            .bind(id)
            .bind(user_id)
            .fetch_optional(db)
            .await?;
    Ok(r.map(page_of))
}

async fn slug_taken(db: &Db, slug: &str, except: &str) -> anyhow::Result<bool> {
    Ok(sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM booking_pages WHERE slug = $1 AND id <> $2)")
        .bind(slug)
        .bind(except)
        .fetch_one(db)
        .await?)
}

/// Fills the fields given in `input` into `p`.
fn apply(p: &mut Page, i: PageInput) {
    macro_rules! set {
        ($($f:ident),*) => { $( if let Some(v) = i.$f { p.$f = v; } )* };
    }
    set!(
        slug,
        title,
        description,
        duration_min,
        buffer_before_min,
        buffer_after_min,
        min_notice_min,
        max_days_ahead,
        max_per_day,
        timezone,
        availability,
        with_meet,
        active
    );
    if i.location.is_some() {
        p.location = i.location;
    }
    if i.color.is_some() {
        p.color = i.color;
    }
}

pub async fn create(db: &Db, user_id: &str, user_name: &str, input: PageInput) -> Result<Page, String> {
    let base = clean_slug(input.slug.as_deref().unwrap_or(user_name));
    let mut p = Page {
        id: util::new_id("bkp"),
        user_id: user_id.to_string(),
        slug: String::new(),
        title: "30-minute meeting".into(),
        description: String::new(),
        duration_min: 30,
        buffer_before_min: 0,
        buffer_after_min: 0,
        min_notice_min: 240,
        max_days_ahead: 60,
        max_per_day: 0,
        timezone: "UTC".into(),
        availability: default_availability(),
        location: None,
        with_meet: true,
        color: None,
        active: true,
    };
    let explicit_slug = input.slug.is_some();
    apply(&mut p, input);
    if !explicit_slug {
        p.slug = format!("{}-{}", if base.len() >= 3 { base } else { "meet".into() }, p.duration_min);
    }
    validate(&mut p)?;
    if slug_taken(db, &p.slug, &p.id).await.map_err(|e| e.to_string())? {
        if explicit_slug {
            return Err("That link is already taken".into());
        }
        // A free variant of the automatic one.
        let n: u32 = rand::random_range(100..1000);
        p.slug = format!("{}-{n}", p.slug);
    }
    let now = util::now();
    sqlx::query(
        "INSERT INTO booking_pages (id, user_id, slug, title, description, duration_min, buffer_before_min, buffer_after_min, min_notice_min,
             max_days_ahead, max_per_day, timezone, availability, location, with_meet, color, active, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $18)",
    )
    .bind(&p.id)
    .bind(&p.user_id)
    .bind(&p.slug)
    .bind(&p.title)
    .bind(&p.description)
    .bind(p.duration_min)
    .bind(p.buffer_before_min)
    .bind(p.buffer_after_min)
    .bind(p.min_notice_min)
    .bind(p.max_days_ahead)
    .bind(p.max_per_day)
    .bind(&p.timezone)
    .bind(serde_json::to_string(&p.availability).unwrap_or_default())
    .bind(&p.location)
    .bind(p.with_meet)
    .bind(&p.color)
    .bind(p.active)
    .bind(now)
    .execute(db)
    .await
    .map_err(|e| e.to_string())?;
    Ok(p)
}

pub async fn update(db: &Db, user_id: &str, id: &str, input: PageInput) -> Result<Option<Page>, String> {
    let Some(mut p) = get(db, user_id, id).await.map_err(|e| e.to_string())? else { return Ok(None) };
    apply(&mut p, input);
    validate(&mut p)?;
    if slug_taken(db, &p.slug, &p.id).await.map_err(|e| e.to_string())? {
        return Err("That link is already taken".into());
    }
    sqlx::query(
        "UPDATE booking_pages SET slug = $3, title = $4, description = $5, duration_min = $6, buffer_before_min = $7, buffer_after_min = $8,
             min_notice_min = $9, max_days_ahead = $10, max_per_day = $11, timezone = $12, availability = $13, location = $14, with_meet = $15,
             color = $16, active = $17, updated_at = $18
         WHERE id = $1 AND user_id = $2",
    )
    .bind(&p.id)
    .bind(user_id)
    .bind(&p.slug)
    .bind(&p.title)
    .bind(&p.description)
    .bind(p.duration_min)
    .bind(p.buffer_before_min)
    .bind(p.buffer_after_min)
    .bind(p.min_notice_min)
    .bind(p.max_days_ahead)
    .bind(p.max_per_day)
    .bind(&p.timezone)
    .bind(serde_json::to_string(&p.availability).unwrap_or_default())
    .bind(&p.location)
    .bind(p.with_meet)
    .bind(&p.color)
    .bind(p.active)
    .bind(util::now())
    .execute(db)
    .await
    .map_err(|e| e.to_string())?;
    Ok(Some(p))
}

pub async fn delete(db: &Db, user_id: &str, id: &str) -> anyhow::Result<bool> {
    Ok(sqlx::query("DELETE FROM booking_pages WHERE id = $1 AND user_id = $2").bind(id).bind(user_id).execute(db).await?.rows_affected()
        > 0)
}

// ---------- Free slots ----------

fn weekday_key(w: Weekday) -> &'static str {
    DAYS[w.num_days_from_monday() as usize]
}

/// A local time to UTC; in a daylight-saving gap, the first valid instant after it.
fn to_utc(tz: Tz, d: NaiveDate, minutes: u32) -> Option<i64> {
    let t = if minutes >= 1440 { d.succ_opt()?.and_time(NaiveTime::MIN) } else { d.and_hms_opt(minutes / 60, minutes % 60, 0)? };
    match tz.from_local_datetime(&t) {
        chrono::LocalResult::Single(x) => Some(x.timestamp()),
        chrono::LocalResult::Ambiguous(a, _) => Some(a.timestamp()),
        chrono::LocalResult::None => tz.from_local_datetime(&(t + Duration::hours(1))).earliest().map(|x| x.timestamp()),
    }
}

/// The page's free start times (epoch seconds) between `from` and `to`, given the owner's `busy` times
/// (sorted) and the number of bookings per local day (`per_day`).
pub fn slots(p: &Page, busy: &[(i64, i64)], per_day: &BTreeMap<NaiveDate, i64>, from: i64, to: i64, now: i64) -> Vec<i64> {
    let Ok(tz) = p.timezone.parse::<Tz>() else { return Vec::new() };
    let dur = i64::from(p.duration_min) * 60;
    let step = dur.clamp(15 * 60, 60 * 60);
    let earliest = from.max(now + i64::from(p.min_notice_min) * 60);
    let latest = to.min(now + i64::from(p.max_days_ahead) * 86_400);
    if latest <= earliest {
        return Vec::new();
    }
    let (before, after) = (i64::from(p.buffer_before_min) * 60, i64::from(p.buffer_after_min) * 60);
    let local = |t: i64| Utc.timestamp_opt(t, 0).single().map(|d| d.with_timezone(&tz).date_naive());
    let (Some(mut day), Some(last)) = (local(earliest), local(latest)) else { return Vec::new() };
    let mut out = Vec::new();
    while day <= last && out.len() < 2000 {
        let full = p.max_per_day > 0 && per_day.get(&day).copied().unwrap_or(0) >= i64::from(p.max_per_day);
        if let (false, Some(ranges)) = (full, p.availability.get(weekday_key(day.weekday()))) {
            for r in ranges {
                let (Some(a), Some(b)) = (to_utc(tz, day, r[0]), to_utc(tz, day, r[1])) else { continue };
                let mut s = a;
                while s + dur <= b {
                    let clash = busy.iter().any(|&(x, y)| x < s + dur + after && y > s - before);
                    if s >= earliest && s <= latest && !clash {
                        out.push(s);
                    }
                    s += step;
                }
            }
        }
        day = match day.succ_opt() {
            Some(d) => d,
            None => break,
        };
    }
    out
}

/// The owner's busy times plus the confirmed bookings of the day (already events) between `from` and `to`.
pub async fn free_slots(db: &Db, p: &Page, from: i64, to: i64) -> anyhow::Result<Vec<i64>> {
    let owner_email: String = sqlx::query_scalar("SELECT email FROM users WHERE id = $1").bind(&p.user_id).fetch_one(db).await?;
    let pad = 2 * 86_400;
    let busy = calendar::busy(db, &[owner_email], from - pad, to + pad).await?.pop().map(|(_, b)| b).unwrap_or_default();
    let tz: Tz = p.timezone.parse().unwrap_or(chrono_tz::UTC);
    let starts: Vec<(i64,)> =
        sqlx::query_as("SELECT start_at FROM bookings WHERE page_id = $1 AND status = 'confirmed' AND start_at >= $2 AND start_at < $3")
            .bind(&p.id)
            .bind(from - pad)
            .bind(to + pad)
            .fetch_all(db)
            .await?;
    let mut per_day: BTreeMap<NaiveDate, i64> = BTreeMap::new();
    for (s,) in starts {
        if let Some(d) = Utc.timestamp_opt(s, 0).single() {
            *per_day.entry(d.with_timezone(&tz).date_naive()).or_default() += 1;
        }
    }
    Ok(slots(p, &merge(busy), &per_day, from, to, util::now()))
}

// ---------- Bookings ----------

#[derive(Debug, Clone, Serialize)]
pub struct Booking {
    pub id: String,
    pub page_id: String,
    pub event_id: Option<String>,
    pub name: String,
    pub email: String,
    pub notes: String,
    pub start_at: i64,
    pub end_at: i64,
    pub status: String,
    #[serde(skip)]
    pub token: String,
}

#[derive(Debug, Deserialize)]
pub struct BookInput {
    pub start: i64,
    pub name: String,
    pub email: String,
    #[serde(default)]
    pub notes: String,
}

/// Books `start` on page `p` for whoever fills the form. Creates the event in the owner's calendar
/// (with the person as a guest and a video call if the page has one) and the booking.
pub async fn book(db: &Db, p: &Page, input: BookInput) -> Result<(Booking, calendar::Event, crate::users::User), String> {
    if !p.active {
        return Err("This booking page isn't taking bookings".into());
    }
    let name = util::truncate_chars(input.name.trim(), 120);
    let email = util::normalize_address(&input.email);
    if name.is_empty() {
        return Err("Write your name".into());
    }
    if !email.contains('@') || email.parse::<lettre::Address>().is_err() {
        return Err("Write a valid email".into());
    }
    let dur = i64::from(p.duration_min) * 60;
    let free = free_slots(db, p, input.start - 60, input.start + dur).await.map_err(|e| e.to_string())?;
    if !free.contains(&input.start) {
        return Err("That time is no longer free. Choose another one.".into());
    }
    let owner_email: String =
        sqlx::query_scalar("SELECT email FROM users WHERE id = $1").bind(&p.user_id).fetch_one(db).await.map_err(|e| e.to_string())?;
    let owner =
        crate::users::user_by_email(db, &owner_email).await.map_err(|e| e.to_string())?.ok_or("The owner of the page no longer exists")?;
    if email.eq_ignore_ascii_case(&owner.email) {
        return Err("You can't book a meeting with yourself".into());
    }
    let notes = util::truncate_chars(input.notes.trim(), 2000);
    let mut description = format!("Booked by {name} ({email}) through “{}”.", p.title);
    if !notes.is_empty() {
        description.push_str(&format!("\n\n{notes}"));
    }
    let (ev, _) = calendar::create(
        db,
        &owner,
        calendar::EventInput {
            title: Some(format!("{} — {name}", p.title)),
            description: Some(description),
            location: p.location.clone(),
            start_at: Some(input.start),
            end_at: Some(input.start + dur),
            all_day: Some(false),
            color: p.color.clone(),
            attendees: Some(vec![email.clone()]),
            with_meet: Some(p.with_meet),
        },
    )
    .await?;
    let b = Booking {
        id: util::new_id("bkg"),
        page_id: p.id.clone(),
        event_id: Some(ev.id.clone()),
        name: name.clone(),
        email: email.clone(),
        notes,
        start_at: input.start,
        end_at: input.start + dur,
        status: "confirmed".into(),
        token: calendar::new_token(),
    };
    let res = async {
        sqlx::query(
            "INSERT INTO bookings (id, page_id, event_id, name, email, notes, start_at, end_at, token, status, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, 'confirmed', $10)",
        )
        .bind(&b.id)
        .bind(&b.page_id)
        .bind(&b.event_id)
        .bind(&b.name)
        .bind(&b.email)
        .bind(&b.notes)
        .bind(b.start_at)
        .bind(b.end_at)
        .bind(&b.token)
        .bind(util::now())
        .execute(db)
        .await?;
        sqlx::query("UPDATE events SET booking_id = $2 WHERE id = $1").bind(&ev.id).bind(&b.id).execute(db).await?;
        // The guest booked it: they're coming.
        sqlx::query("UPDATE event_attendees SET status = 'accepted', name = $3, responded_at = $4 WHERE event_id = $1 AND email = $2")
            .bind(&ev.id)
            .bind(&email)
            .bind(&name)
            .bind(util::now())
            .execute(db)
            .await?;
        anyhow::Ok(())
    };
    if let Err(e) = res.await {
        let _ = sqlx::query("DELETE FROM events WHERE id = $1").bind(&ev.id).execute(db).await;
        return Err(e.to_string());
    }
    let ev = calendar::get(db, &owner, &ev.id).await.map_err(|e| e.to_string())?.ok_or("event lost")?;
    Ok((b, ev, owner))
}

type BookingRow = (String, String, Option<String>, String, String, String, i64, i64, String, String);

fn booking_of(r: BookingRow) -> Booking {
    let (id, page_id, event_id, name, email, notes, start_at, end_at, status, token) = r;
    Booking { id, page_id, event_id, name, email, notes, start_at, end_at, status, token }
}

const BOOKING_COLS: &str = "id, page_id, event_id, name, email, notes, start_at, end_at, status, token";

pub async fn by_token(db: &Db, token: &str) -> anyhow::Result<Option<Booking>> {
    if !calendar::valid_token(token) {
        return Ok(None);
    }
    let r: Option<BookingRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {BOOKING_COLS} FROM bookings WHERE token = $1")))
        .bind(token)
        .fetch_optional(db)
        .await?;
    Ok(r.map(booking_of))
}

pub async fn page_by_id(db: &Db, id: &str) -> anyhow::Result<Option<Page>> {
    let r: Option<PageRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {PAGE_COLS} FROM booking_pages WHERE id = $1")))
        .bind(id)
        .fetch_optional(db)
        .await?;
    Ok(r.map(page_of))
}

/// Upcoming bookings of a user's pages.
pub async fn upcoming(db: &Db, user_id: &str) -> anyhow::Result<Vec<Booking>> {
    let rows: Vec<BookingRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM bookings b JOIN booking_pages p ON p.id = b.page_id
         WHERE p.user_id = $1 AND b.status = 'confirmed' AND b.end_at > $2 ORDER BY b.start_at LIMIT 200",
        BOOKING_COLS.split(", ").map(|c| format!("b.{c}")).collect::<Vec<_>>().join(", ")
    )))
    .bind(user_id)
    .bind(util::now())
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(booking_of).collect())
}

/// Cancels from the link sent to whoever booked. Returns the event as it was (for the cancellation
/// email) and its owner; `None` if there was nothing to cancel.
pub async fn cancel(db: &Db, b: &Booking) -> anyhow::Result<Option<(calendar::Event, crate::users::User)>> {
    if b.status != "confirmed" {
        return Ok(None);
    }
    sqlx::query("UPDATE bookings SET status = 'cancelled', cancelled_at = $2 WHERE id = $1")
        .bind(&b.id)
        .bind(util::now())
        .execute(db)
        .await?;
    let Some(event_id) = &b.event_id else { return Ok(None) };
    let owner_id: Option<String> =
        sqlx::query_scalar("SELECT owner_user_id FROM events WHERE id = $1").bind(event_id).fetch_optional(db).await?;
    let Some(owner_id) = owner_id else { return Ok(None) };
    let email: String = sqlx::query_scalar("SELECT email FROM users WHERE id = $1").bind(&owner_id).fetch_one(db).await?;
    let Some(owner) = crate::users::user_by_email(db, &email).await? else { return Ok(None) };
    let Some(ev) = calendar::get(db, &owner, event_id).await? else { return Ok(None) };
    sqlx::query("DELETE FROM events WHERE id = $1").bind(event_id).execute(db).await?;
    Ok(Some((ev, owner)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page() -> Page {
        Page {
            id: "bkp_1".into(),
            user_id: "u".into(),
            slug: "ana-30".into(),
            title: "Call".into(),
            description: String::new(),
            duration_min: 30,
            buffer_before_min: 0,
            buffer_after_min: 15,
            min_notice_min: 60,
            max_days_ahead: 30,
            max_per_day: 0,
            timezone: "Europe/Madrid".into(),
            availability: [("mon".to_string(), vec![[540, 660]])].into_iter().collect(),
            location: None,
            with_meet: true,
            color: None,
            active: true,
        }
    }

    fn ts(s: &str) -> i64 {
        chrono::DateTime::parse_from_rfc3339(s).unwrap().timestamp()
    }

    #[test]
    fn slots_follow_the_time_zone_buffers_and_notice() {
        let p = page();
        // Monday 14 Dec 2026, Madrid is UTC+1: 9:00–11:00 local = 8:00–10:00 UTC.
        let (from, to) = (ts("2026-12-14T00:00:00Z"), ts("2026-12-15T00:00:00Z"));
        let now = ts("2026-12-10T00:00:00Z");
        let all = slots(&p, &[], &BTreeMap::new(), from, to, now);
        assert_eq!(
            all,
            vec![ts("2026-12-14T08:00:00Z"), ts("2026-12-14T08:30:00Z"), ts("2026-12-14T09:00:00Z"), ts("2026-12-14T09:30:00Z")]
        );
        // A meeting 9:00–9:30 UTC: with 15 minutes after each booking, 8:30 no longer fits.
        let busy = [(ts("2026-12-14T09:00:00Z"), ts("2026-12-14T09:30:00Z"))];
        assert_eq!(slots(&p, &busy, &BTreeMap::new(), from, to, now), vec![ts("2026-12-14T08:00:00Z"), ts("2026-12-14T09:30:00Z")]);
        // Notice: at 8:10 UTC the earliest is 9:10, so the first slot is 9:30.
        assert_eq!(slots(&p, &[], &BTreeMap::new(), from, to, ts("2026-12-14T08:10:00Z")), vec![ts("2026-12-14T09:30:00Z")]);
        // Daily limit reached.
        let mut q = p.clone();
        q.max_per_day = 1;
        let per_day: BTreeMap<NaiveDate, i64> = [(NaiveDate::from_ymd_opt(2026, 12, 14).unwrap(), 1)].into_iter().collect();
        assert!(slots(&q, &[], &per_day, from, to, now).is_empty());
        // Too far ahead.
        assert!(slots(&p, &[], &BTreeMap::new(), from, to, ts("2026-10-01T00:00:00Z")).is_empty());
    }

    #[test]
    fn summer_time_moves_the_slots() {
        let p = page();
        // Monday 15 Jun 2026, Madrid is UTC+2.
        let s = slots(&p, &[], &BTreeMap::new(), ts("2026-06-15T00:00:00Z"), ts("2026-06-16T00:00:00Z"), ts("2026-06-01T00:00:00Z"));
        assert_eq!(s.first(), Some(&ts("2026-06-15T07:00:00Z")));
    }

    #[test]
    fn validation() {
        let mut p = page();
        p.slug = "  Reunión con Ana!! ".into();
        assert!(validate(&mut p).is_ok());
        assert_eq!(p.slug, "reunion-con-ana");
        p.timezone = "Mars/Olympus".into();
        assert!(validate(&mut p).is_err());
        let mut p = page();
        p.availability.insert("mon".into(), vec![[600, 700], [650, 720]]);
        assert!(validate(&mut p).is_err());
        let mut p = page();
        p.availability = Availability::new();
        assert!(validate(&mut p).is_err());
    }
}
