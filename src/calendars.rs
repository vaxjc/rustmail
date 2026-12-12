//! Calendars: each person has a default calendar and can create more (name and color), share them
//! with colleagues (see free/busy only, see the details, or edit), subscribe to calendars published
//! elsewhere (read-only, see `cal_sync`) and book rooms and equipment that administrators create.
//!
//! Rooms and equipment are calendars without an owner, invited by their address: they accept by
//! themselves when they're free and decline when they're busy.

use crate::{db::Db, users::User, util};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

pub const DEFAULT_COLOR: &str = "#c2410c";

/// What a colleague can do with a calendar shared with them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Perm {
    /// Only when its owner is busy.
    Freebusy,
    /// Every detail of the events.
    Read,
    /// Create, change and delete events (invitations go out in the owner's name).
    Edit,
}

impl Perm {
    pub fn parse(s: &str) -> Option<Perm> {
        match s {
            "freebusy" => Some(Perm::Freebusy),
            "read" => Some(Perm::Read),
            "edit" => Some(Perm::Edit),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Perm::Freebusy => "freebusy",
            Perm::Read => "read",
            Perm::Edit => "edit",
        }
    }
}

/// The calendars a person reaches: their own (with their kind) and those shared with them.
#[derive(Debug, Default, Clone)]
pub struct Access {
    pub own: HashMap<String, String>,
    pub shared: HashMap<String, Perm>,
}

impl Access {
    pub async fn load(db: &Db, me: &User) -> anyhow::Result<Access> {
        let own: Vec<(String, String)> =
            sqlx::query_as("SELECT id, kind FROM calendars WHERE owner_user_id = $1").bind(&me.id).fetch_all(db).await?;
        let shared: Vec<(String, String)> =
            sqlx::query_as("SELECT calendar_id, permission FROM calendar_shares WHERE user_id = $1").bind(&me.id).fetch_all(db).await?;
        Ok(Access {
            own: own.into_iter().collect(),
            shared: shared.into_iter().filter_map(|(id, p)| Perm::parse(&p).map(|p| (id, p))).collect(),
        })
    }

    pub fn shared_ids(&self) -> Vec<String> {
        self.shared.keys().cloned().collect()
    }

    pub fn is_subscription(&self, calendar_id: Option<&str>) -> bool {
        calendar_id.and_then(|c| self.own.get(c)).is_some_and(|k| k == "subscription")
    }
}

/// The person's default calendar (created the first time it's needed).
pub async fn default_calendar(db: &Db, user_id: &str) -> anyhow::Result<String> {
    if let Some(id) = sqlx::query_scalar::<_, String>("SELECT id FROM calendars WHERE owner_user_id = $1 AND is_default")
        .bind(user_id)
        .fetch_optional(db)
        .await?
    {
        return Ok(id);
    }
    let now = util::now();
    sqlx::query(
        "INSERT INTO calendars (id, owner_user_id, kind, name, is_default, created_at, updated_at)
         VALUES ($1, $2, 'personal', 'Calendar', TRUE, $3, $3) ON CONFLICT (owner_user_id) WHERE is_default DO NOTHING",
    )
    .bind(util::new_id("cal"))
    .bind(user_id)
    .bind(now)
    .execute(db)
    .await?;
    Ok(sqlx::query_scalar("SELECT id FROM calendars WHERE owner_user_id = $1 AND is_default").bind(user_id).fetch_one(db).await?)
}

/// Where `me` may create or move an event: their own calendar (or default), or one shared with them
/// to edit. Returns the calendar and its owner (who will be the event's organizer).
pub async fn writable(db: &Db, me: &User, id: Option<&str>) -> Result<(String, User), String> {
    let Some(id) = id.filter(|i| !i.is_empty()) else {
        return Ok((default_calendar(db, &me.id).await.map_err(|e| e.to_string())?, me.clone()));
    };
    let row: Option<(Option<String>, String)> = sqlx::query_as("SELECT owner_user_id, kind FROM calendars WHERE id = $1")
        .bind(id)
        .fetch_optional(db)
        .await
        .map_err(|e| e.to_string())?;
    let Some((Some(owner), kind)) = row else { return Err("Calendar not found".into()) };
    if kind != "personal" {
        return Err("Events can't be added to this calendar".into());
    }
    if owner == me.id {
        return Ok((id.to_string(), me.clone()));
    }
    let perm: Option<String> = sqlx::query_scalar("SELECT permission FROM calendar_shares WHERE calendar_id = $1 AND user_id = $2")
        .bind(id)
        .bind(&me.id)
        .fetch_optional(db)
        .await
        .map_err(|e| e.to_string())?;
    if perm.as_deref() != Some("edit") {
        return Err("You can't add events to this calendar".into());
    }
    let user = user_by_id(db, &owner).await.map_err(|e| e.to_string())?.ok_or("Calendar not found")?;
    Ok((id.to_string(), user))
}

pub async fn user_by_id(db: &Db, id: &str) -> anyhow::Result<Option<User>> {
    let email: Option<String> = sqlx::query_scalar("SELECT email FROM users WHERE id = $1").bind(id).fetch_optional(db).await?;
    match email {
        Some(e) => crate::users::user_by_email(db, &e).await,
        None => Ok(None),
    }
}

// ---------- Listing and managing ----------

#[derive(Debug, Serialize, Clone)]
pub struct Share {
    pub email: String,
    pub name: String,
    pub permission: String,
}

#[derive(Debug, Serialize, Clone)]
pub struct Calendar {
    pub id: String,
    pub name: String,
    pub color: String,
    /// `personal`, `subscription` or `resource`.
    pub kind: String,
    pub is_default: bool,
    /// For calendars shared with me: whose it is and what I can do.
    pub owner: Option<Value>,
    pub permission: Option<String>,
    /// For my own calendars: who I share them with.
    pub shares: Vec<Share>,
    pub source_url: Option<String>,
    pub fetched_at: Option<i64>,
    pub fetch_error: Option<String>,
    pub resource_email: Option<String>,
    pub resource_type: Option<String>,
    pub capacity: Option<i32>,
    pub description: String,
}

#[derive(sqlx::FromRow)]
struct CalRow {
    id: String,
    name: String,
    color: String,
    kind: String,
    is_default: bool,
    source_url: Option<String>,
    fetched_at: Option<i64>,
    fetch_error: Option<String>,
    resource_email: Option<String>,
    resource_type: Option<String>,
    capacity: Option<i32>,
    description: String,
}

const COLS: &str = "id, name, color, kind, is_default, source_url, fetched_at, fetch_error, resource_email, resource_type,
    capacity, description";

fn of(r: CalRow) -> Calendar {
    Calendar {
        id: r.id,
        name: r.name,
        color: r.color,
        kind: r.kind,
        is_default: r.is_default,
        owner: None,
        permission: None,
        shares: vec![],
        source_url: r.source_url,
        fetched_at: r.fetched_at,
        fetch_error: r.fetch_error,
        resource_email: r.resource_email,
        resource_type: r.resource_type,
        capacity: r.capacity,
        description: r.description,
    }
}

/// My calendars (default first), those shared with me and the organization's rooms and equipment.
pub async fn list(db: &Db, me: &User) -> anyhow::Result<(Vec<Calendar>, Vec<Calendar>, Vec<Calendar>)> {
    let rows: Vec<CalRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLS} FROM calendars WHERE owner_user_id = $1 ORDER BY is_default DESC, kind, created_at"
    )))
    .bind(&me.id)
    .fetch_all(db)
    .await?;
    let mut mine: Vec<Calendar> = rows.into_iter().map(of).collect();
    let shares: Vec<(String, String, String, String)> = sqlx::query_as(
        "SELECT s.calendar_id, u.email, u.name, s.permission FROM calendar_shares s JOIN users u ON u.id = s.user_id
         JOIN calendars c ON c.id = s.calendar_id WHERE c.owner_user_id = $1 ORDER BY u.email",
    )
    .bind(&me.id)
    .fetch_all(db)
    .await?;
    for c in &mut mine {
        c.shares = shares
            .iter()
            .filter(|(id, ..)| *id == c.id)
            .map(|(_, email, name, permission)| Share { email: email.clone(), name: name.clone(), permission: permission.clone() })
            .collect();
    }
    let rows: Vec<(String, String, String, String, String, String, bool)> = sqlx::query_as(
        "SELECT c.id, c.name, c.color, s.permission, u.name, u.email, c.is_default FROM calendar_shares s
         JOIN calendars c ON c.id = s.calendar_id JOIN users u ON u.id = c.owner_user_id
         WHERE s.user_id = $1 ORDER BY u.name, c.created_at",
    )
    .bind(&me.id)
    .fetch_all(db)
    .await?;
    let shared = rows
        .into_iter()
        .map(|(id, name, color, permission, owner_name, owner_email, is_default)| Calendar {
            id,
            // The default calendar is named after its owner for whoever it's shared with.
            name: if is_default { owner_name.clone() } else { name },
            color,
            kind: "personal".into(),
            is_default: false,
            owner: Some(json!({"name": owner_name, "email": owner_email})),
            permission: Some(permission),
            shares: vec![],
            source_url: None,
            fetched_at: None,
            fetch_error: None,
            resource_email: None,
            resource_type: None,
            capacity: None,
            description: String::new(),
        })
        .collect();
    Ok((mine, shared, resources(db).await?))
}

pub async fn resources(db: &Db) -> anyhow::Result<Vec<Calendar>> {
    let rows: Vec<CalRow> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {COLS} FROM calendars WHERE kind = 'resource' ORDER BY resource_type, name")))
            .fetch_all(db)
            .await?;
    Ok(rows.into_iter().map(of).collect())
}

pub async fn get_own(db: &Db, me: &User, id: &str) -> anyhow::Result<Option<Calendar>> {
    let r: Option<CalRow> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {COLS} FROM calendars WHERE id = $1 AND owner_user_id = $2")))
            .bind(id)
            .bind(&me.id)
            .fetch_optional(db)
            .await?;
    Ok(r.map(of))
}

#[derive(Debug, Default, Deserialize)]
pub struct CalendarInput {
    pub name: Option<String>,
    pub color: Option<String>,
    pub description: Option<String>,
    /// Rooms and equipment only.
    pub resource_type: Option<String>,
    pub capacity: Option<i32>,
    pub email: Option<String>,
}

fn clean_name(s: Option<&str>) -> Result<Option<String>, String> {
    match s.map(str::trim) {
        Some("") => Err("The calendar needs a name".into()),
        Some(n) => Ok(Some(util::truncate_chars(n, 80))),
        None => Ok(None),
    }
}

pub fn clean_color(s: Option<&str>) -> Result<Option<String>, String> {
    match s {
        None => Ok(None),
        Some(c) if c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|x| x.is_ascii_hexdigit()) => Ok(Some(c.to_lowercase())),
        Some(_) => Err("The color must look like #1a73e8".into()),
    }
}

pub async fn create(db: &Db, me: &User, input: CalendarInput) -> Result<Calendar, String> {
    let name = clean_name(input.name.as_deref().or(Some("")))?.unwrap_or_default();
    let color = clean_color(input.color.as_deref())?.unwrap_or_else(|| DEFAULT_COLOR.into());
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM calendars WHERE owner_user_id = $1")
        .bind(&me.id)
        .fetch_one(db)
        .await
        .map_err(|e| e.to_string())?;
    if n >= 50 {
        return Err("You have too many calendars".into());
    }
    default_calendar(db, &me.id).await.map_err(|e| e.to_string())?;
    let id = util::new_id("cal");
    let now = util::now();
    sqlx::query(
        "INSERT INTO calendars (id, owner_user_id, kind, name, color, created_at, updated_at) VALUES ($1, $2, 'personal', $3, $4, $5, $5)",
    )
    .bind(&id)
    .bind(&me.id)
    .bind(&name)
    .bind(&color)
    .bind(now)
    .execute(db)
    .await
    .map_err(|e| e.to_string())?;
    get_own(db, me, &id).await.map_err(|e| e.to_string())?.ok_or_else(|| "calendar lost".into())
}

/// Renames or recolors one of my calendars.
pub async fn update(db: &Db, me: &User, id: &str, input: CalendarInput) -> Result<Option<Calendar>, String> {
    let Some(cur) = get_own(db, me, id).await.map_err(|e| e.to_string())? else { return Ok(None) };
    let name = clean_name(input.name.as_deref())?.unwrap_or(cur.name);
    let color = clean_color(input.color.as_deref())?.unwrap_or(cur.color);
    sqlx::query("UPDATE calendars SET name = $2, color = $3, updated_at = $4 WHERE id = $1")
        .bind(id)
        .bind(&name)
        .bind(&color)
        .bind(util::now())
        .execute(db)
        .await
        .map_err(|e| e.to_string())?;
    get_own(db, me, id).await.map_err(|e| e.to_string())
}

/// Deletes one of my calendars with its events (never the default one). Returns whether it existed.
pub async fn delete(db: &Db, me: &User, id: &str) -> Result<bool, String> {
    let Some(cur) = get_own(db, me, id).await.map_err(|e| e.to_string())? else { return Ok(false) };
    if cur.is_default {
        return Err("The default calendar can't be deleted".into());
    }
    sqlx::query("DELETE FROM calendars WHERE id = $1").bind(id).execute(db).await.map_err(|e| e.to_string())?;
    Ok(true)
}

/// Replaces who one of my calendars is shared with: `(email, permission)` of people in the organization.
/// Returns the emails that gained or lost access (to refresh their calendars).
pub async fn set_shares(db: &Db, me: &User, id: &str, shares: &[(String, String)]) -> Result<Option<Vec<String>>, String> {
    let Some(cal) = get_own(db, me, id).await.map_err(|e| e.to_string())? else { return Ok(None) };
    if cal.kind != "personal" {
        return Err("Only your own calendars can be shared".into());
    }
    if shares.len() > 100 {
        return Err("A calendar can be shared with at most 100 people".into());
    }
    let mut rows: Vec<(String, String, Perm)> = Vec::new();
    for (email, perm) in shares {
        let email = util::normalize_address(email);
        let perm = Perm::parse(perm).ok_or("The permission must be freebusy, read or edit")?;
        let uid: Option<String> =
            sqlx::query_scalar("SELECT id FROM users WHERE email = $1").bind(&email).fetch_optional(db).await.map_err(|e| e.to_string())?;
        let uid = uid.ok_or_else(|| format!("{email} isn't in your organization"))?;
        if uid == me.id {
            continue;
        }
        if !rows.iter().any(|(u, ..)| *u == uid) {
            rows.push((uid, email, perm));
        }
    }
    let before: Vec<String> =
        sqlx::query_scalar("SELECT u.email FROM calendar_shares s JOIN users u ON u.id = s.user_id WHERE s.calendar_id = $1")
            .bind(id)
            .fetch_all(db)
            .await
            .map_err(|e| e.to_string())?;
    let mut tx = db.begin().await.map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM calendar_shares WHERE calendar_id = $1").bind(id).execute(&mut *tx).await.map_err(|e| e.to_string())?;
    for (uid, _, perm) in &rows {
        sqlx::query("INSERT INTO calendar_shares (calendar_id, user_id, permission, created_at) VALUES ($1, $2, $3, $4)")
            .bind(id)
            .bind(uid)
            .bind(perm.as_str())
            .bind(util::now())
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
    }
    tx.commit().await.map_err(|e| e.to_string())?;
    let mut touched = before;
    touched.extend(rows.into_iter().map(|(_, e, _)| e));
    touched.sort();
    touched.dedup();
    Ok(Some(touched))
}

// ---------- Rooms and equipment ----------

/// A room or a piece of equipment (administrators only).
pub async fn create_resource(db: &Db, admin: &User, input: CalendarInput) -> Result<Calendar, String> {
    let name = clean_name(input.name.as_deref().or(Some("")))?.unwrap_or_default();
    let color = clean_color(input.color.as_deref())?.unwrap_or_else(|| "#0f766e".into());
    let kind = input.resource_type.as_deref().unwrap_or("room");
    if !matches!(kind, "room" | "equipment") {
        return Err("The type must be room or equipment".into());
    }
    let email = match input.email.as_deref().map(util::normalize_address).filter(|e| !e.is_empty()) {
        Some(e) => e,
        None => {
            let slug: String = name
                .to_lowercase()
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                .collect::<String>()
                .split('-')
                .filter(|p| !p.is_empty())
                .collect::<Vec<_>>()
                .join("-");
            let domain = util::domain_of(&admin.email).unwrap_or_else(|| "localhost".into());
            format!("{}-{}@{domain}", if slug.is_empty() { "resource" } else { &slug }, kind)
        }
    };
    if email.parse::<lettre::Address>().is_err() {
        return Err("Write a valid address for it".into());
    }
    let taken: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM users WHERE email = $1) OR EXISTS (SELECT 1 FROM calendars WHERE resource_email = $1)",
    )
    .bind(&email)
    .fetch_one(db)
    .await
    .map_err(|e| e.to_string())?;
    if taken {
        return Err("That address is already in use".into());
    }
    let capacity = input.capacity.filter(|c| *c > 0).map(|c| c.min(100_000));
    let id = util::new_id("cal");
    let now = util::now();
    sqlx::query(
        "INSERT INTO calendars (id, kind, name, color, resource_email, resource_type, capacity, description, created_at, updated_at)
         VALUES ($1, 'resource', $2, $3, $4, $5, $6, $7, $8, $8)",
    )
    .bind(&id)
    .bind(&name)
    .bind(&color)
    .bind(&email)
    .bind(kind)
    .bind(capacity)
    .bind(util::truncate_chars(input.description.as_deref().unwrap_or("").trim(), 500))
    .bind(now)
    .execute(db)
    .await
    .map_err(|e| e.to_string())?;
    resource(db, &id).await.map_err(|e| e.to_string())?.ok_or_else(|| "resource lost".into())
}

pub async fn resource(db: &Db, id: &str) -> anyhow::Result<Option<Calendar>> {
    let r: Option<CalRow> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {COLS} FROM calendars WHERE id = $1 AND kind = 'resource'")))
            .bind(id)
            .fetch_optional(db)
            .await?;
    Ok(r.map(of))
}

pub async fn update_resource(db: &Db, id: &str, input: CalendarInput) -> Result<Option<Calendar>, String> {
    let Some(cur) = resource(db, id).await.map_err(|e| e.to_string())? else { return Ok(None) };
    let name = clean_name(input.name.as_deref())?.unwrap_or(cur.name);
    let color = clean_color(input.color.as_deref())?.unwrap_or(cur.color);
    let kind = input.resource_type.unwrap_or(cur.resource_type.unwrap_or_else(|| "room".into()));
    if !matches!(kind.as_str(), "room" | "equipment") {
        return Err("The type must be room or equipment".into());
    }
    let capacity = match input.capacity {
        Some(c) if c > 0 => Some(c.min(100_000)),
        Some(_) => None,
        None => cur.capacity,
    };
    let description = input.description.map(|d| util::truncate_chars(d.trim(), 500)).unwrap_or(cur.description);
    sqlx::query(
        "UPDATE calendars SET name = $2, color = $3, resource_type = $4, capacity = $5, description = $6, updated_at = $7 WHERE id = $1",
    )
    .bind(id)
    .bind(&name)
    .bind(&color)
    .bind(&kind)
    .bind(capacity)
    .bind(&description)
    .bind(util::now())
    .execute(db)
    .await
    .map_err(|e| e.to_string())?;
    resource(db, id).await.map_err(|e| e.to_string())
}

/// Removes a room or equipment; events that had it as a guest keep the address.
pub async fn delete_resource(db: &Db, id: &str) -> anyhow::Result<bool> {
    Ok(sqlx::query("DELETE FROM calendars WHERE id = $1 AND kind = 'resource'").bind(id).execute(db).await?.rows_affected() > 0)
}

/// Which of `emails` are rooms or equipment.
pub async fn resource_emails(db: &Db, emails: &[String]) -> anyhow::Result<Vec<String>> {
    if emails.is_empty() {
        return Ok(vec![]);
    }
    Ok(sqlx::query_scalar("SELECT resource_email FROM calendars WHERE kind = 'resource' AND resource_email = ANY($1)")
        .bind(emails)
        .fetch_all(db)
        .await?)
}

// ---------- Settings: default reminders and the private feed ----------

#[derive(Debug, Serialize)]
pub struct Prefs {
    pub default_reminders: Vec<crate::reminders::Reminder>,
    #[serde(skip)]
    pub feed_token: Option<String>,
}

pub async fn prefs(db: &Db, user_id: &str) -> anyhow::Result<Prefs> {
    let r: Option<(String, Option<String>)> = sqlx::query_as("SELECT default_reminders, feed_token FROM calendar_prefs WHERE user_id = $1")
        .bind(user_id)
        .fetch_optional(db)
        .await?;
    Ok(match r {
        Some((d, t)) => Prefs { default_reminders: serde_json::from_str(&d).unwrap_or_default(), feed_token: t },
        None => Prefs { default_reminders: crate::reminders::fallback_defaults(), feed_token: None },
    })
}

pub async fn set_default_reminders(db: &Db, user_id: &str, list: &[crate::reminders::Reminder]) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO calendar_prefs (user_id, default_reminders, updated_at) VALUES ($1, $2, $3)
         ON CONFLICT (user_id) DO UPDATE SET default_reminders = EXCLUDED.default_reminders, updated_at = EXCLUDED.updated_at",
    )
    .bind(user_id)
    .bind(serde_json::to_string(list)?)
    .bind(util::now())
    .execute(db)
    .await?;
    Ok(())
}

/// A new private feed address (the old one stops working). `None` turns it off.
pub async fn set_feed_token(db: &Db, user_id: &str, on: bool) -> anyhow::Result<Option<String>> {
    let token = on.then(crate::calendar::new_token);
    sqlx::query(
        "INSERT INTO calendar_prefs (user_id, feed_token, updated_at) VALUES ($1, $2, $3)
         ON CONFLICT (user_id) DO UPDATE SET feed_token = EXCLUDED.feed_token, updated_at = EXCLUDED.updated_at",
    )
    .bind(user_id)
    .bind(&token)
    .bind(util::now())
    .execute(db)
    .await?;
    Ok(token)
}

pub async fn user_by_feed_token(db: &Db, token: &str) -> anyhow::Result<Option<User>> {
    if !crate::calendar::valid_token(token) {
        return Ok(None);
    }
    let uid: Option<String> =
        sqlx::query_scalar("SELECT user_id FROM calendar_prefs WHERE feed_token = $1").bind(token).fetch_optional(db).await?;
    match uid {
        Some(u) => user_by_id(db, &u).await,
        None => Ok(None),
    }
}
