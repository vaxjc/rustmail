//! Calendar: my events, those of calendars shared with me and those I'm invited to, with an optional
//! meeting. Events may repeat (see `recur`): a series is one row with its rule, the removed occurrences
//! (`exdates`) and changed occurrences as rows of their own (`parent_id` + `recurrence_id`); listing
//! expands it on the server, in the event's time zone.

use crate::{
    calendars::{self, Access, Perm},
    db::Db,
    meet,
    recur::{self, Rule, Series},
    reminders::{self, Reminder},
    users::User,
    util,
};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Deserialize, Default, Clone)]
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
    /// Calendar to put it in (default: my default calendar).
    pub calendar_id: Option<String>,
    /// IANA zone the event is written in (default `UTC`).
    pub timezone: Option<String>,
    /// iCalendar `RRULE` (`FREQ=WEEKLY;BYDAY=MO`); an empty text stops repeating.
    pub rrule: Option<String>,
    /// My reminders for it (default: my default reminders).
    pub reminders: Option<Vec<Reminder>>,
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

/// Which occurrences of a series a change or a deletion touches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// Only the occurrence given.
    This,
    /// That occurrence and the ones after it (the series is split in two).
    Following,
    /// The whole series.
    #[default]
    All,
}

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
    /// I organize it (it's in one of my calendars).
    pub is_owner: bool,
    /// I can change it: mine, or in a calendar shared with me to edit (never a subscription).
    pub can_edit: bool,
    /// From a calendar shared with me as free/busy only: no title, place or guests.
    pub busy_only: bool,
    /// My answer, if I'm a guest.
    pub my_status: Option<String>,
    /// Grows with each change the guests are told about (iCalendar `SEQUENCE`).
    pub sequence: i32,
    /// The booking that created it, if it came from a booking page.
    pub booking_id: Option<String>,
    pub calendar_id: Option<String>,
    pub timezone: String,
    /// The series' rule, also on each of its occurrences.
    pub rrule: Option<String>,
    /// Occurrences removed from the series (their original start).
    pub exdates: Vec<i64>,
    /// For an occurrence: its series and the start it has in the series (the key to change only it).
    pub series_id: Option<String>,
    pub recurrence_id: Option<i64>,
    /// My reminders for it.
    pub reminders: Vec<Reminder>,
    #[serde(skip)]
    pub owner_id: String,
    #[serde(skip)]
    pub owner_email: String,
    #[serde(skip)]
    pub owner_name: String,
    #[serde(skip)]
    pub uid: Option<String>,
}

impl Event {
    /// The row that holds guests, reminders and answers: the series for a changed occurrence.
    pub fn key(&self) -> &str {
        self.series_id.as_deref().unwrap_or(&self.id)
    }

    pub fn tz(&self) -> Tz {
        self.timezone.parse().unwrap_or(chrono_tz::UTC)
    }
}

#[derive(sqlx::FromRow, Clone, Debug)]
pub(crate) struct Row {
    id: String,
    title: String,
    description: Option<String>,
    location: Option<String>,
    start_at: i64,
    end_at: i64,
    all_day: bool,
    color: Option<String>,
    meet_code: Option<String>,
    owner_id: String,
    owner_name: String,
    owner_email: String,
    sequence: i32,
    booking_id: Option<String>,
    calendar_id: Option<String>,
    timezone: String,
    rrule: Option<String>,
    parent_rrule: Option<String>,
    exdates: Vec<i64>,
    parent_id: Option<String>,
    recurrence_id: Option<i64>,
    cal_kind: String,
    uid: Option<String>,
    /// Set on expanded occurrences.
    #[sqlx(skip)]
    occurrence: Option<i64>,
}

impl Row {
    fn key(&self) -> &str {
        self.parent_id.as_deref().unwrap_or(&self.id)
    }
    fn tz(&self) -> Tz {
        self.timezone.parse().unwrap_or(chrono_tz::UTC)
    }
    fn is_series(&self) -> bool {
        self.rrule.is_some() && self.parent_id.is_none()
    }
}

const SELECT: &str = "SELECT e.id, e.title, e.description, e.location, e.start_at, e.end_at, e.all_day, e.color, e.meet_code,
       u.id AS owner_id, u.name AS owner_name, u.email AS owner_email, e.sequence, e.booking_id, e.calendar_id, e.timezone,
       e.rrule, p.rrule AS parent_rrule, e.exdates, e.parent_id, e.recurrence_id, COALESCE(c.kind, 'personal') AS cal_kind, e.uid
  FROM events e JOIN users u ON u.id = e.owner_user_id LEFT JOIN calendars c ON c.id = e.calendar_id
  LEFT JOIN events p ON p.id = e.parent_id";

/// Overlaps `[$1, $2)`: single events and changed occurrences by their times, series by their span.
const IN_RANGE: &str =
    "e.start_at < $2 AND ((e.rrule IS NULL OR e.parent_id IS NOT NULL) AND (e.end_at > $1 OR (e.end_at = e.start_at AND e.start_at >= $1))
       OR (e.rrule IS NOT NULL AND e.parent_id IS NULL AND (e.until_at IS NULL OR e.until_at > $1)))";

/// Who the query is about (bound as `$3`–`$6` whether used or not).
#[derive(Default)]
pub(crate) struct Who<'a> {
    pub user_id: &'a str,
    pub email: &'a str,
    pub shared: &'a [String],
    pub key: &'a str,
}

/// Rows matching `cond` (which may use `$3` user id, `$4` email, `$5` calendar ids and `$6` event id)
/// in the range, series expanded into the occurrences that overlap it.
pub(crate) async fn instances(db: &Db, cond: &str, w: &Who<'_>, from: i64, to: i64, cap: usize) -> anyhow::Result<Vec<Row>> {
    let sql = format!("{SELECT} WHERE {IN_RANGE} AND ({cond}) ORDER BY e.start_at LIMIT 5000");
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(from)
        .bind(to)
        .bind(w.user_id)
        .bind(w.email)
        .bind(w.shared)
        .bind(w.key)
        .fetch_all(db)
        .await?;
    let series: Vec<String> = rows.iter().filter(|r| r.is_series()).map(|r| r.id.clone()).collect();
    // Occurrences changed elsewhere (even moved out of the range) aren't generated again.
    let changed: Vec<(String, i64)> = if series.is_empty() {
        vec![]
    } else {
        sqlx::query_as("SELECT parent_id, recurrence_id FROM events WHERE parent_id = ANY($1) AND recurrence_id IS NOT NULL")
            .bind(&series)
            .fetch_all(db)
            .await?
    };
    let changed: HashSet<(String, i64)> = changed.into_iter().collect();
    let mut out = Vec::new();
    for r in rows {
        if !r.is_series() {
            out.push(r);
            continue;
        }
        let Ok(rule) = Rule::parse(r.rrule.as_deref().unwrap_or_default()) else {
            // A rule we can't read: the first occurrence alone.
            if r.end_at > from && r.start_at < to {
                out.push(r);
            }
            continue;
        };
        let s = Series { rule: &rule, tz: r.tz(), start: r.start_at, end: r.end_at, all_day: r.all_day };
        for (a, b) in s.between(from, to, cap) {
            if r.exdates.contains(&a) || changed.contains(&(r.id.clone(), a)) {
                continue;
            }
            let mut o = r.clone();
            o.start_at = a;
            o.end_at = b;
            o.occurrence = Some(a);
            out.push(o);
        }
    }
    out.sort_by_key(|r| r.start_at);
    out.truncate(cap);
    Ok(out)
}

/// Turns rows into events as `me` sees them.
async fn hydrate(db: &Db, me: &User, access: &Access, rows: Vec<Row>) -> anyhow::Result<Vec<Event>> {
    let keys: Vec<String> = rows.iter().map(|r| r.key().to_string()).collect::<HashSet<_>>().into_iter().collect();
    let att: Vec<(String, String, Option<String>, String)> =
        sqlx::query_as("SELECT event_id, email, name, status FROM event_attendees WHERE event_id = ANY($1) ORDER BY email")
            .bind(&keys)
            .fetch_all(db)
            .await?;
    let mut by_event: HashMap<String, Vec<Attendee>> = HashMap::new();
    for (ev, email, name, status) in att {
        by_event.entry(ev).or_default().push(Attendee { email, name, status });
    }
    let rem: Vec<(String, i32, String)> =
        sqlx::query_as("SELECT event_id, minutes, method FROM event_reminders WHERE user_id = $1 AND event_id = ANY($2) ORDER BY minutes")
            .bind(&me.id)
            .bind(&keys)
            .fetch_all(db)
            .await?;
    let mut reminders_of: HashMap<String, Vec<Reminder>> = HashMap::new();
    for (ev, minutes, method) in rem {
        reminders_of.entry(ev).or_default().push(Reminder { minutes, method });
    }
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let key = r.key().to_string();
        let attendees = by_event.get(&key).cloned().unwrap_or_default();
        let my_status = attendees.iter().find(|a| a.email.eq_ignore_ascii_case(&me.email)).map(|a| a.status.clone());
        let owned = r.owner_id == me.id;
        let perm = r.calendar_id.as_ref().and_then(|c| access.shared.get(c)).copied();
        let subscription = r.cal_kind == "subscription";
        let busy_only = !owned && my_status.is_none() && perm == Some(Perm::Freebusy);
        let can_edit = !subscription && (owned || perm == Some(Perm::Edit));
        let (series_id, recurrence_id) = match (&r.parent_id, r.occurrence) {
            (Some(p), _) => (Some(p.clone()), r.recurrence_id),
            (None, Some(o)) => (Some(r.id.clone()), Some(o)),
            (None, None) if r.rrule.is_some() => (Some(r.id.clone()), None),
            _ => (None, None),
        };
        let mut ev = Event {
            id: r.id,
            title: r.title,
            description: r.description,
            location: r.location,
            start_at: r.start_at,
            end_at: r.end_at,
            all_day: r.all_day,
            color: r.color,
            meet_code: r.meet_code,
            attendees,
            owner: json!({"name": r.owner_name, "email": r.owner_email}),
            is_owner: owned && !subscription,
            can_edit,
            busy_only,
            my_status,
            sequence: r.sequence,
            booking_id: r.booking_id,
            calendar_id: r.calendar_id,
            timezone: r.timezone,
            rrule: r.rrule.or(r.parent_rrule),
            exdates: r.exdates,
            series_id,
            recurrence_id,
            reminders: reminders_of.remove(&key).unwrap_or_default(),
            owner_id: r.owner_id,
            owner_email: r.owner_email,
            owner_name: r.owner_name,
            uid: r.uid,
        };
        if busy_only {
            ev.title = "Busy".into();
            ev.description = None;
            ev.location = None;
            ev.meet_code = None;
            ev.attendees.clear();
            ev.exdates.clear();
        }
        out.push(ev);
    }
    Ok(out)
}

/// What `me` sees: own calendars, calendars shared with me and events I'm invited to.
const VISIBLE: &str = "e.owner_user_id = $3 OR e.calendar_id = ANY($5) OR COALESCE(e.parent_id, e.id) IN (SELECT event_id FROM event_attendees WHERE email = $4)";

pub async fn list(db: &Db, me: &User, from: i64, to: i64) -> anyhow::Result<Vec<Event>> {
    let access = Access::load(db, me).await?;
    let shared = access.shared_ids();
    let rows = instances(db, VISIBLE, &Who { user_id: &me.id, email: &me.email, shared: &shared, key: "" }, from, to, 3000).await?;
    hydrate(db, me, &access, rows).await
}

/// One event (a series as its first occurrence, a changed occurrence as itself).
pub async fn get(db: &Db, me: &User, id: &str) -> anyhow::Result<Option<Event>> {
    let access = Access::load(db, me).await?;
    let shared = access.shared_ids();
    let sql = format!("{SELECT} WHERE e.id = $1 AND ($2 = $2) AND ({VISIBLE})");
    let rows: Vec<Row> =
        sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(id).bind(0i64).bind(&me.id).bind(&me.email).bind(&shared).fetch_all(db).await?;
    Ok(hydrate(db, me, &access, rows).await?.pop())
}

/// The event with that id whoever can see it (for the organizer's emails).
pub async fn get_as_owner(db: &Db, id: &str) -> anyhow::Result<Option<(Event, User)>> {
    let owner: Option<String> = sqlx::query_scalar("SELECT owner_user_id FROM events WHERE id = $1").bind(id).fetch_optional(db).await?;
    let Some(owner) = owner else { return Ok(None) };
    let Some(user) = calendars::user_by_id(db, &owner).await? else { return Ok(None) };
    Ok(get(db, &user, id).await?.map(|e| (e, user)))
}

/// Several events by id, as `me` sees them (those `me` can't see are left out).
pub async fn get_many(db: &Db, me: &User, ids: &[String]) -> anyhow::Result<Vec<Event>> {
    if ids.is_empty() {
        return Ok(vec![]);
    }
    let access = Access::load(db, me).await?;
    let shared = access.shared_ids();
    let sql = format!("{SELECT} WHERE e.id = ANY($1) AND ($2 = $2) AND ({VISIBLE}) ORDER BY e.start_at");
    let rows: Vec<Row> =
        sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(ids).bind(0i64).bind(&me.id).bind(&me.email).bind(&shared).fetch_all(db).await?;
    hydrate(db, me, &access, rows).await
}

/// The changed occurrences of a series, as their organizer sees them.
pub async fn overrides(db: &Db, owner: &User, series_id: &str) -> anyhow::Result<Vec<Event>> {
    let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM events WHERE parent_id = $1 ORDER BY recurrence_id LIMIT 500")
        .bind(series_id)
        .fetch_all(db)
        .await?;
    get_many(db, owner, &ids).await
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

fn clean_attendees(list: &[String], organizer: &User) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for a in list {
        let a = util::normalize_address(a);
        if a.contains('@') && !a.eq_ignore_ascii_case(&organizer.email) && !out.contains(&a) {
            out.push(a);
        }
    }
    out.truncate(200);
    out
}

fn clean_timezone(tz: Option<&str>) -> Result<Option<String>, String> {
    match tz.map(str::trim).filter(|t| !t.is_empty()) {
        None => Ok(None),
        Some(t) => t.parse::<Tz>().map(|z| Some(z.name().to_string())).map_err(|_| format!("Unknown time zone: {t}")),
    }
}

/// Checks a rule for a series that starts at `start` and returns its text and when it ends.
fn prepare_rule(raw: &str, tz: Tz, all_day: bool, start: i64, end: i64) -> Result<(String, Option<i64>), String> {
    let mut rule = Rule::parse(raw)?;
    rule.normalize(tz, all_day);
    let s = Series { rule: &rule, tz, start, end, all_day };
    if s.first_from(start).is_none() {
        return Err("The repeat ends before it starts".into());
    }
    Ok((rule.to_rrule(), s.last_end()))
}

/// Creates the event. Returns the event and the guests to send the invitation to (rooms and
/// equipment answer by themselves and get no email).
pub async fn create(db: &Db, me: &User, input: EventInput) -> Result<(Event, Vec<String>), String> {
    let (calendar_id, owner) = calendars::writable(db, me, input.calendar_id.as_deref()).await?;
    let title = input.title.as_deref().map(str::trim).filter(|t| !t.is_empty()).unwrap_or("(No title)").to_string();
    let (start, end) = match (input.start_at, input.end_at) {
        (Some(s), Some(e)) => (s, e),
        _ => return Err("Start or end date is missing".into()),
    };
    validate_times(start, end)?;
    let all_day = input.all_day.unwrap_or(false);
    let tzname = clean_timezone(input.timezone.as_deref())?.unwrap_or_else(|| "UTC".into());
    let tz: Tz = tzname.parse().unwrap_or(chrono_tz::UTC);
    let (rrule, until_at) = match input.rrule.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
        Some(r) => {
            let (r, u) = prepare_rule(r, tz, all_day, start, end)?;
            (Some(r), u)
        }
        None => (None, None),
    };
    let reminders = match &input.reminders {
        Some(r) => Some(reminders::clean(r)?),
        None => None,
    };
    let meet_code = if input.with_meet.unwrap_or(false) {
        Some(create_room_for_event(db, &owner, &title).await.map_err(|e| e.to_string())?)
    } else {
        None
    };
    let id = util::new_id("evt");
    let now = util::now();
    let attendees = clean_attendees(input.attendees.as_deref().unwrap_or(&[]), &owner);
    let mut tx = db.begin().await.map_err(|e| e.to_string())?;
    sqlx::query(
        "INSERT INTO events (id, owner_user_id, title, description, location, start_at, end_at, all_day, color, meet_code, created_at, updated_at,
                             calendar_id, timezone, rrule, until_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $11, $12, $13, $14, $15)",
    )
    .bind(&id)
    .bind(&owner.id)
    .bind(&title)
    .bind(&input.description)
    .bind(&input.location)
    .bind(start)
    .bind(end)
    .bind(all_day)
    .bind(&input.color)
    .bind(&meet_code)
    .bind(now)
    .bind(&calendar_id)
    .bind(&tzname)
    .bind(&rrule)
    .bind(until_at)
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
    // Reminders: mine as asked (or my defaults), and the defaults of the organizer and the guests with an account.
    let me_list = match reminders {
        Some(r) => r,
        None => calendars::prefs(db, &me.id).await.map_err(|e| e.to_string())?.default_reminders,
    };
    reminders::set(db, &id, &me.id, &me_list).await.map_err(|e| e.to_string())?;
    let mut others: Vec<String> = attendees.clone();
    if owner.id != me.id {
        others.push(owner.email.clone());
    }
    reminders::add_defaults(db, &id, &others).await.map_err(|e| e.to_string())?;
    let resources = calendars::resource_emails(db, &attendees).await.map_err(|e| e.to_string())?;
    answer_resources(db, &id).await.map_err(|e| e.to_string())?;
    let ev = get(db, me, &id).await.map_err(|e| e.to_string())?.ok_or("event lost")?;
    let invitees = attendees.into_iter().filter(|a| !resources.iter().any(|r| r.eq_ignore_ascii_case(a))).collect();
    Ok((ev, invitees))
}

async fn create_room_for_event(db: &Db, owner: &User, title: &str) -> anyhow::Result<String> {
    let code = meet::new_room_code();
    sqlx::query("INSERT INTO meet_rooms (code, name, owner_user_id, lobby_enabled, created_at) VALUES ($1, $2, $3, TRUE, $4)")
        .bind(&code)
        .bind(title)
        .bind(&owner.id)
        .bind(util::now())
        .execute(db)
        .await?;
    Ok(code)
}

/// What an edit changed, to tell each guest what concerns them.
pub struct Updated {
    /// The event (the series, when an occurrence changed).
    pub event: Event,
    /// New guests: they get the invitation.
    pub added: Vec<String>,
    /// Guests taken off: they get a cancellation.
    pub removed: Vec<String>,
    /// Whether something the guests see changed (time, title, place, call): the rest get an update.
    pub changed: bool,
    /// "This and following": the new series that takes over from the occurrence (its guests get
    /// the invitation; `event` ends before it).
    pub split: Option<Event>,
}

/// The series and the occurrence a change to `cur` is about, following a changed occurrence to its series.
async fn resolve_target(db: &Db, me: &User, cur: Event, occurrence: Option<i64>, scope: Scope) -> Result<(Event, Option<i64>), String> {
    let Some(series) = cur.series_id.clone().filter(|s| *s != cur.id) else { return Ok((cur, occurrence)) };
    if scope == Scope::This {
        return Ok((cur, None));
    }
    let master = get(db, me, &series).await.map_err(|e| e.to_string())?.ok_or("Event not found")?;
    Ok((master, cur.recurrence_id))
}

fn rule_of(ev: &Event) -> Option<Rule> {
    ev.rrule.as_deref().and_then(|r| Rule::parse(r).ok())
}

/// Whether `t` is a real occurrence of the series (not removed).
fn is_occurrence(ev: &Event, t: i64) -> bool {
    let Some(rule) = rule_of(ev) else { return false };
    let s = Series { rule: &rule, tz: ev.tz(), start: ev.start_at, end: ev.end_at, all_day: ev.all_day };
    s.has(t) && !ev.exdates.contains(&t)
}

/// Changes an event. For a series, `scope` and `occurrence` (the start the occurrence has in the
/// series) say which occurrences; the times in `input` are those of that occurrence.
pub async fn update(
    db: &Db,
    me: &User,
    id: &str,
    input: EventInput,
    scope: Scope,
    occurrence: Option<i64>,
) -> Result<Option<Updated>, String> {
    let Some(cur) = get(db, me, id).await.map_err(|e| e.to_string())? else { return Ok(None) };
    if !cur.can_edit {
        return Err(if cur.busy_only || cur.my_status.is_some() || cur.is_owner {
            "Only the organizer can edit the event".into()
        } else {
            "This calendar is read-only".into()
        });
    }
    let (target, occ) = resolve_target(db, me, cur, occurrence, scope).await?;
    if target.rrule.is_some() && target.series_id.as_deref() == Some(target.id.as_str()) && scope != Scope::All && occ.is_none() {
        return Err("Say which occurrence to change".into());
    }
    // A changed occurrence itself.
    if target.series_id.as_deref().is_some_and(|s| s != target.id) {
        return update_override(db, me, &target, input).await.map(Some);
    }
    if target.rrule.is_some()
        && let Some(o) = occ.filter(|o| *o != target.start_at || scope == Scope::This)
    {
        if !is_occurrence(&target, o) && scope != Scope::This {
            return Err("That occurrence isn't in the series".into());
        }
        match scope {
            Scope::This => return occurrence_change(db, me, &target, o, input).await.map(Some),
            Scope::Following => return split_series(db, me, &target, o, input).await.map(Some),
            Scope::All => {
                // The times given are those of the occurrence: move the whole series by as much.
                let mut input = input;
                if let Some(s) = input.start_at {
                    let delta = s - o;
                    let dur = input.end_at.unwrap_or(s + (target.end_at - target.start_at)) - s;
                    input.start_at = Some(target.start_at + delta);
                    input.end_at = Some(target.start_at + delta + dur);
                } else if let Some(e) = input.end_at {
                    input.end_at = Some(target.start_at + (e - o));
                }
                return update_whole(db, me, &target, input).await.map(Some);
            }
        }
    }
    update_whole(db, me, &target, input).await.map(Some)
}

/// Changes an event or a whole series.
async fn update_whole(db: &Db, me: &User, cur: &Event, input: EventInput) -> Result<Updated, String> {
    let owner = calendars::user_by_id(db, &cur.owner_id).await.map_err(|e| e.to_string())?.ok_or("Event not found")?;
    let start = input.start_at.unwrap_or(cur.start_at);
    let end = input.end_at.unwrap_or(cur.end_at);
    validate_times(start, end)?;
    let all_day = input.all_day.unwrap_or(cur.all_day);
    let tzname = clean_timezone(input.timezone.as_deref())?.unwrap_or(cur.timezone.clone());
    let tz: Tz = tzname.parse().unwrap_or(chrono_tz::UTC);
    let raw_rule = match input.rrule.as_deref() {
        Some(r) => Some(r.trim()).filter(|r| !r.is_empty()).map(str::to_string),
        None => cur.rrule.clone(),
    };
    let (rrule, until_at) = match raw_rule {
        Some(r) => {
            let (r, u) = prepare_rule(&r, tz, all_day, start, end)?;
            (Some(r), u)
        }
        None => (None, None),
    };
    // Moving it to another of the organizer's calendars (or one shared with me by them).
    let calendar_id = match input.calendar_id.as_deref().filter(|c| Some(*c) != cur.calendar_id.as_deref()) {
        Some(c) => {
            let (c, new_owner) = calendars::writable(db, me, Some(c)).await?;
            if new_owner.id != owner.id {
                return Err("An event can only move between calendars of its organizer".into());
            }
            Some(c)
        }
        None => cur.calendar_id.clone(),
    };
    let meet_code = match (input.with_meet, &cur.meet_code) {
        (Some(true), None) => {
            Some(create_room_for_event(db, &owner, input.title.as_deref().unwrap_or(&cur.title)).await.map_err(|e| e.to_string())?)
        }
        (Some(false), _) => None,
        (_, existing) => existing.clone(),
    };
    let title = input.title.map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).unwrap_or(cur.title.clone());
    let description = input.description.or(cur.description.clone());
    let location = input.location.or(cur.location.clone());
    // The occurrences keep their identity only if the series still starts and repeats the same way.
    let pattern_changed = start != cur.start_at || rrule != cur.rrule || tzname != cur.timezone || all_day != cur.all_day;
    let changed = title != cur.title
        || description != cur.description
        || location != cur.location
        || start != cur.start_at
        || end != cur.end_at
        || all_day != cur.all_day
        || meet_code != cur.meet_code
        || rrule != cur.rrule
        || tzname != cur.timezone;
    if let Some(r) = &input.reminders {
        reminders::set(db, &cur.id, &me.id, &reminders::clean(r)?).await.map_err(|e| e.to_string())?;
    }
    sqlx::query(
        "UPDATE events SET title = $1, description = $2, location = $3, start_at = $4, end_at = $5, all_day = $6, color = $7, meet_code = $8,
                updated_at = $9, sequence = sequence + $11, timezone = $12, rrule = $13, until_at = $14, calendar_id = $15,
                exdates = CASE WHEN $16 THEN '{}' ELSE exdates END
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
    .bind(&cur.id)
    .bind(i32::from(changed))
    .bind(&tzname)
    .bind(&rrule)
    .bind(until_at)
    .bind(&calendar_id)
    .bind(pattern_changed)
    .execute(db)
    .await
    .map_err(|e| e.to_string())?;
    if pattern_changed {
        sqlx::query("DELETE FROM events WHERE parent_id = $1").bind(&cur.id).execute(db).await.map_err(|e| e.to_string())?;
    } else if calendar_id != cur.calendar_id {
        sqlx::query("UPDATE events SET calendar_id = $2 WHERE parent_id = $1")
            .bind(&cur.id)
            .bind(&calendar_id)
            .execute(db)
            .await
            .map_err(|e| e.to_string())?;
    }
    let mut added = Vec::new();
    let mut removed = Vec::new();
    if let Some(list) = input.attendees {
        let wanted = clean_attendees(&list, &owner);
        let before: Vec<String> = cur.attendees.iter().map(|a| a.email.clone()).collect();
        // Guests who stay keep their answer, name and link.
        for a in before.iter().filter(|a| !wanted.iter().any(|w| w.eq_ignore_ascii_case(a))) {
            sqlx::query("DELETE FROM event_attendees WHERE event_id = $1 AND email = $2")
                .bind(&cur.id)
                .bind(a)
                .execute(db)
                .await
                .map_err(|e| e.to_string())?;
            removed.push(a.clone());
        }
        for a in wanted.iter().filter(|w| !before.iter().any(|b| b.eq_ignore_ascii_case(w))) {
            sqlx::query("INSERT INTO event_attendees (event_id, email, token) VALUES ($1, $2, $3)")
                .bind(&cur.id)
                .bind(a)
                .bind(new_token())
                .execute(db)
                .await
                .map_err(|e| e.to_string())?;
            added.push(a.clone());
        }
        reminders::add_defaults(db, &cur.id, &added).await.map_err(|e| e.to_string())?;
    }
    // A change of time asks everyone again.
    if start != cur.start_at || end != cur.end_at || rrule != cur.rrule {
        sqlx::query("UPDATE event_attendees SET status = 'needs_action', responded_at = NULL WHERE event_id = $1")
            .bind(&cur.id)
            .execute(db)
            .await
            .map_err(|e| e.to_string())?;
    }
    answer_resources(db, &cur.id).await.map_err(|e| e.to_string())?;
    let resources = calendars::resource_emails(db, &[added.clone(), removed.clone()].concat()).await.map_err(|e| e.to_string())?;
    let not_resource = |v: Vec<String>| v.into_iter().filter(|a| !resources.iter().any(|r| r.eq_ignore_ascii_case(a))).collect::<Vec<_>>();
    let ev = get(db, me, &cur.id).await.map_err(|e| e.to_string())?.ok_or("event lost")?;
    Ok(Updated { event: ev, added: not_resource(added), removed: not_resource(removed), changed, split: None })
}

/// Bumps the series' `SEQUENCE` (its guests get the new version).
async fn touch(db: &Db, id: &str) -> anyhow::Result<()> {
    sqlx::query("UPDATE events SET sequence = sequence + 1, updated_at = $2 WHERE id = $1").bind(id).bind(util::now()).execute(db).await?;
    Ok(())
}

/// "Only this occurrence": creates (or changes) the changed occurrence.
async fn occurrence_change(db: &Db, me: &User, series: &Event, occ: i64, input: EventInput) -> Result<Updated, String> {
    let existing: Option<String> = sqlx::query_scalar("SELECT id FROM events WHERE parent_id = $1 AND recurrence_id = $2")
        .bind(&series.id)
        .bind(occ)
        .fetch_optional(db)
        .await
        .map_err(|e| e.to_string())?;
    if let Some(oid) = existing {
        let o = get(db, me, &oid).await.map_err(|e| e.to_string())?.ok_or("Event not found")?;
        return update_override(db, me, &o, input).await;
    }
    if !is_occurrence(series, occ) {
        return Err("That occurrence isn't in the series".into());
    }
    let dur = series.end_at - series.start_at;
    let start = input.start_at.unwrap_or(occ);
    let end = input.end_at.unwrap_or(start + dur);
    validate_times(start, end)?;
    let id = util::new_id("evt");
    let now = util::now();
    sqlx::query(
        "INSERT INTO events (id, owner_user_id, title, description, location, start_at, end_at, all_day, color, meet_code, created_at, updated_at,
                             calendar_id, timezone, parent_id, recurrence_id, sequence)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $11, $12, $13, $14, $15, $16)",
    )
    .bind(&id)
    .bind(&series.owner_id)
    .bind(input.title.map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).unwrap_or(series.title.clone()))
    .bind(input.description.or(series.description.clone()))
    .bind(input.location.or(series.location.clone()))
    .bind(start)
    .bind(end)
    .bind(input.all_day.unwrap_or(series.all_day))
    .bind(input.color.or(series.color.clone()))
    .bind(&series.meet_code)
    .bind(now)
    .bind(&series.calendar_id)
    .bind(&series.timezone)
    .bind(&series.id)
    .bind(occ)
    .bind(series.sequence + 1)
    .execute(db)
    .await
    .map_err(|e| e.to_string())?;
    touch(db, &series.id).await.map_err(|e| e.to_string())?;
    answer_resources(db, &series.id).await.map_err(|e| e.to_string())?;
    let ev = get(db, me, &series.id).await.map_err(|e| e.to_string())?.ok_or("event lost")?;
    Ok(Updated { event: ev, added: vec![], removed: vec![], changed: true, split: None })
}

/// Changes a changed occurrence again (its guests are those of the series).
async fn update_override(db: &Db, me: &User, o: &Event, input: EventInput) -> Result<Updated, String> {
    let start = input.start_at.unwrap_or(o.start_at);
    let end = input.end_at.unwrap_or(o.end_at);
    validate_times(start, end)?;
    sqlx::query(
        "UPDATE events SET title = $2, description = $3, location = $4, start_at = $5, end_at = $6, all_day = $7, color = $8,
                sequence = sequence + 1, updated_at = $9 WHERE id = $1",
    )
    .bind(&o.id)
    .bind(input.title.map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).unwrap_or(o.title.clone()))
    .bind(input.description.or(o.description.clone()))
    .bind(input.location.or(o.location.clone()))
    .bind(start)
    .bind(end)
    .bind(input.all_day.unwrap_or(o.all_day))
    .bind(input.color.or(o.color.clone()))
    .bind(util::now())
    .execute(db)
    .await
    .map_err(|e| e.to_string())?;
    let series = o.key().to_string();
    touch(db, &series).await.map_err(|e| e.to_string())?;
    answer_resources(db, &series).await.map_err(|e| e.to_string())?;
    let ev = get(db, me, &series).await.map_err(|e| e.to_string())?.ok_or("event lost")?;
    Ok(Updated { event: ev, added: vec![], removed: vec![], changed: true, split: None })
}

/// "This and following": the series ends before `occ` and a new one (with the changes) starts there.
async fn split_series(db: &Db, me: &User, series: &Event, occ: i64, input: EventInput) -> Result<Updated, String> {
    let rule = rule_of(series).ok_or("Invalid repeat rule")?;
    let tz = series.tz();
    let s = Series { rule: &rule, tz, start: series.start_at, end: series.end_at, all_day: series.all_day };
    let before = s.count_before(occ);
    // The old series: up to just before the occurrence.
    let mut old = rule.clone();
    old.end_before(tz, series.all_day, occ);
    let old_until = Series { rule: &old, tz, start: series.start_at, end: series.end_at, all_day: series.all_day }.last_end();
    // The new one: the same rule (or the new one), with the occurrences that were left.
    let mut new_rule = match input.rrule.as_deref().map(str::trim) {
        Some("") => None,
        Some(r) => Some(Rule::parse(r)?),
        None => Some(rule.clone()),
    };
    if let (Some(n), Some(c), None) = (&mut new_rule, rule.count, input.rrule.as_ref()) {
        n.count = Some(c.saturating_sub(before).max(1));
    }
    let dur = series.end_at - series.start_at;
    let start = input.start_at.unwrap_or(occ);
    let end = input.end_at.unwrap_or(start + dur);
    let moved = start != occ;
    let attendees: Vec<String> = match &input.attendees {
        Some(a) => a.clone(),
        None => series.attendees.iter().map(|a| a.email.clone()).collect(),
    };
    let new_input = EventInput {
        title: Some(input.title.clone().unwrap_or(series.title.clone())),
        description: input.description.clone().or(series.description.clone()),
        location: input.location.clone().or(series.location.clone()),
        start_at: Some(start),
        end_at: Some(end),
        all_day: Some(input.all_day.unwrap_or(series.all_day)),
        color: input.color.clone().or(series.color.clone()),
        attendees: Some(attendees),
        with_meet: Some(input.with_meet.unwrap_or(series.meet_code.is_some())),
        calendar_id: series.calendar_id.clone(),
        timezone: Some(input.timezone.clone().unwrap_or(series.timezone.clone())),
        rrule: Some(new_rule.map(|r| r.to_rrule()).unwrap_or_default()),
        reminders: Some(input.reminders.clone().unwrap_or(series.reminders.clone())),
    };
    let owner = calendars::user_by_id(db, &series.owner_id).await.map_err(|e| e.to_string())?.ok_or("Event not found")?;
    // Created as the organizer would (the calendar is theirs); then the reminders of whoever edits.
    let (new_ev, _) = create(db, &owner, new_input).await?;
    if owner.id != me.id {
        let r = input.reminders.clone().unwrap_or(series.reminders.clone());
        reminders::set(db, &new_ev.id, &me.id, &reminders::clean(&r)?).await.map_err(|e| e.to_string())?;
    }
    // Guests keep their answers if nothing but the details changed.
    if !moved && input.rrule.is_none() {
        sqlx::query(
            "UPDATE event_attendees n SET status = o.status, name = o.name, responded_at = o.responded_at
               FROM event_attendees o WHERE n.event_id = $1 AND o.event_id = $2 AND o.email = n.email",
        )
        .bind(&new_ev.id)
        .bind(&series.id)
        .execute(db)
        .await
        .map_err(|e| e.to_string())?;
        // Removed and changed occurrences after the split go with the new series.
        sqlx::query("UPDATE events SET exdates = ARRAY(SELECT x FROM unnest($2::BIGINT[]) x WHERE x >= $3) WHERE id = $1")
            .bind(&new_ev.id)
            .bind(&series.exdates)
            .bind(occ)
            .execute(db)
            .await
            .map_err(|e| e.to_string())?;
        sqlx::query("UPDATE events SET parent_id = $2 WHERE parent_id = $1 AND recurrence_id >= $3")
            .bind(&series.id)
            .bind(&new_ev.id)
            .bind(occ)
            .execute(db)
            .await
            .map_err(|e| e.to_string())?;
    }
    sqlx::query("DELETE FROM events WHERE parent_id = $1 AND recurrence_id >= $2")
        .bind(&series.id)
        .bind(occ)
        .execute(db)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query(
        "UPDATE events SET rrule = $2, until_at = $3, exdates = ARRAY(SELECT x FROM unnest(exdates) x WHERE x < $4),
                sequence = sequence + 1, updated_at = $5 WHERE id = $1",
    )
    .bind(&series.id)
    .bind(old.to_rrule())
    .bind(old_until)
    .bind(occ)
    .bind(util::now())
    .execute(db)
    .await
    .map_err(|e| e.to_string())?;
    answer_resources(db, &new_ev.id).await.map_err(|e| e.to_string())?;
    let ev = get(db, me, &series.id).await.map_err(|e| e.to_string())?.ok_or("event lost")?;
    let split = get(db, me, &new_ev.id).await.map_err(|e| e.to_string())?;
    Ok(Updated { event: ev, added: vec![], removed: vec![], changed: true, split })
}

/// What a deletion did.
pub enum Deleted {
    /// The whole event (or series) is gone: its guests get the cancellation.
    Whole(Event),
    /// Some occurrences are gone: the guests get the series as it's left.
    Part(Event),
}

/// Deletes an event, an occurrence (`This`), an occurrence and the ones after it (`Following`) or
/// the whole series.
pub async fn delete(db: &Db, me: &User, id: &str, scope: Scope, occurrence: Option<i64>) -> Result<Option<Deleted>, String> {
    let Some(cur) = get(db, me, id).await.map_err(|e| e.to_string())? else { return Ok(None) };
    if !cur.can_edit {
        return Err("Only the organizer can delete the event".into());
    }
    let override_of = cur.series_id.clone().filter(|s| *s != cur.id);
    // A changed occurrence alone: it's removed from the series.
    if let (Some(series), Scope::This) = (&override_of, scope) {
        let rid = cur.recurrence_id.unwrap_or(cur.start_at);
        sqlx::query("DELETE FROM events WHERE id = $1").bind(&cur.id).execute(db).await.map_err(|e| e.to_string())?;
        exclude(db, series, rid).await.map_err(|e| e.to_string())?;
        let ev = get(db, me, series).await.map_err(|e| e.to_string())?.ok_or("event lost")?;
        return Ok(Some(Deleted::Part(ev)));
    }
    let (target, occ) = resolve_target(db, me, cur, occurrence, scope).await?;
    if target.rrule.is_some() && scope != Scope::All && occ.is_none() {
        return Err("Say which occurrence to delete".into());
    }
    if target.rrule.is_some()
        && let Some(o) = occ
    {
        match scope {
            Scope::This => {
                sqlx::query("DELETE FROM events WHERE parent_id = $1 AND recurrence_id = $2")
                    .bind(&target.id)
                    .bind(o)
                    .execute(db)
                    .await
                    .map_err(|e| e.to_string())?;
                exclude(db, &target.id, o).await.map_err(|e| e.to_string())?;
                let ev = get(db, me, &target.id).await.map_err(|e| e.to_string())?.ok_or("event lost")?;
                return Ok(Some(Deleted::Part(ev)));
            }
            Scope::Following if o > target.start_at => {
                let rule = rule_of(&target).ok_or("Invalid repeat rule")?;
                let tz = target.tz();
                let mut old = rule;
                old.end_before(tz, target.all_day, o);
                let until = Series { rule: &old, tz, start: target.start_at, end: target.end_at, all_day: target.all_day }.last_end();
                sqlx::query("DELETE FROM events WHERE parent_id = $1 AND recurrence_id >= $2")
                    .bind(&target.id)
                    .bind(o)
                    .execute(db)
                    .await
                    .map_err(|e| e.to_string())?;
                sqlx::query(
                    "UPDATE events SET rrule = $2, until_at = $3, exdates = ARRAY(SELECT x FROM unnest(exdates) x WHERE x < $4),
                                sequence = sequence + 1, updated_at = $5 WHERE id = $1",
                )
                .bind(&target.id)
                .bind(old.to_rrule())
                .bind(until)
                .bind(o)
                .bind(util::now())
                .execute(db)
                .await
                .map_err(|e| e.to_string())?;
                let ev = get(db, me, &target.id).await.map_err(|e| e.to_string())?.ok_or("event lost")?;
                return Ok(Some(Deleted::Part(ev)));
            }
            _ => {}
        }
    }
    sqlx::query("DELETE FROM events WHERE id = $1").bind(&target.id).execute(db).await.map_err(|e| e.to_string())?;
    // A booking whose event is deleted is cancelled too.
    if let Some(b) = &target.booking_id {
        sqlx::query("UPDATE bookings SET status = 'cancelled', cancelled_at = $2 WHERE id = $1 AND status = 'confirmed'")
            .bind(b)
            .bind(util::now())
            .execute(db)
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(Some(Deleted::Whole(target)))
}

/// Removes one occurrence from a series.
async fn exclude(db: &Db, series: &str, t: i64) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE events SET exdates = CASE WHEN $2 = ANY(exdates) THEN exdates ELSE array_append(exdates, $2) END,
                sequence = sequence + 1, updated_at = $3 WHERE id = $1",
    )
    .bind(series)
    .bind(t)
    .bind(util::now())
    .execute(db)
    .await?;
    Ok(())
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

/// A guest with an account answers from RustMail (for a whole series). Returns the event, or `None`
/// if they aren't invited.
pub async fn rsvp(db: &Db, me: &User, id: &str, status: &str) -> Result<Option<Event>, String> {
    if !STATUSES.contains(&status) {
        return Err("The answer must be accepted, tentative or declined".into());
    }
    let key: Option<String> = sqlx::query_scalar("SELECT COALESCE(parent_id, id) FROM events WHERE id = $1")
        .bind(id)
        .fetch_optional(db)
        .await
        .map_err(|e| e.to_string())?;
    let Some(key) = key else { return Ok(None) };
    let n = sqlx::query("UPDATE event_attendees SET status = $3, responded_at = $4 WHERE event_id = $1 AND email = $2")
        .bind(&key)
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
    pub timezone: String,
    pub rrule: Option<String>,
    #[serde(skip)]
    pub owner_id: String,
}

pub async fn invitation(db: &Db, token: &str) -> anyhow::Result<Option<Invitation>> {
    if !valid_token(token) {
        return Ok(None);
    }
    #[derive(sqlx::FromRow)]
    struct InvRow {
        id: String,
        title: String,
        description: Option<String>,
        location: Option<String>,
        start_at: i64,
        end_at: i64,
        all_day: bool,
        meet_code: Option<String>,
        name: String,
        email: String,
        status: String,
        owner_id: String,
        timezone: String,
        rrule: Option<String>,
    }
    let r: Option<InvRow> = sqlx::query_as(
        "SELECT e.id, e.title, e.description, e.location, e.start_at, e.end_at, e.all_day, e.meet_code, u.name, a.email, a.status,
                u.id AS owner_id, e.timezone, e.rrule
             FROM event_attendees a JOIN events e ON e.id = a.event_id JOIN users u ON u.id = e.owner_user_id WHERE a.token = $1",
    )
    .bind(token)
    .fetch_optional(db)
    .await?;
    Ok(r.map(|r| Invitation {
        event_id: r.id,
        title: r.title,
        description: r.description,
        location: r.location,
        start_at: r.start_at,
        end_at: r.end_at,
        all_day: r.all_day,
        meet_code: r.meet_code,
        organizer: r.name,
        email: r.email,
        status: r.status,
        timezone: r.timezone,
        rrule: r.rrule,
        owner_id: r.owner_id,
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

/// Busy times `(start, end)` of one person or room, occurrences of series included (not all-day
/// events). `exclude` leaves an event (and its occurrences) out.
pub async fn busy_of(db: &Db, email: &str, from: i64, to: i64, exclude: Option<&str>) -> anyhow::Result<Option<Vec<(i64, i64)>>> {
    let user: Option<String> = sqlx::query_scalar("SELECT id FROM users WHERE email = $1").bind(email).fetch_optional(db).await?;
    let cond = match &user {
        // Their calendars and what they're invited to and haven't declined.
        Some(_) => {
            "(e.owner_user_id = $3 OR COALESCE(e.parent_id, e.id) IN
                  (SELECT event_id FROM event_attendees WHERE email = $4 AND status <> 'declined'))
             AND COALESCE(e.parent_id, e.id) <> $6"
        }
        // A room or equipment: what it accepted.
        None => {
            let is_resource: bool =
                sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM calendars WHERE kind = 'resource' AND resource_email = $1)")
                    .bind(email)
                    .fetch_one(db)
                    .await?;
            if !is_resource {
                return Ok(None);
            }
            "COALESCE(e.parent_id, e.id) IN (SELECT event_id FROM event_attendees WHERE email = $4 AND status = 'accepted')
             AND COALESCE(e.parent_id, e.id) <> $6"
        }
    };
    let uid = user.unwrap_or_default();
    let rows = instances(db, cond, &Who { user_id: &uid, email, shared: &[], key: exclude.unwrap_or("") }, from, to, 4000).await?;
    Ok(Some(merge(rows.into_iter().filter(|r| !r.all_day).map(|r| (r.start_at, r.end_at)).collect())))
}

/// Times when each person (or room) of the organization is busy. Only start and end: never titles.
/// Unknown addresses are left out.
pub async fn busy(db: &Db, emails: &[String], from: i64, to: i64) -> anyhow::Result<Vec<(String, Vec<(i64, i64)>)>> {
    let mut out = Vec::new();
    for email in emails.iter().take(20) {
        let canonical: Option<String> = sqlx::query_scalar(
            "SELECT email FROM users WHERE email = $1 UNION ALL SELECT resource_email FROM calendars WHERE resource_email = $1 LIMIT 1",
        )
        .bind(email)
        .fetch_optional(db)
        .await?;
        let Some(canonical) = canonical else { continue };
        if let Some(b) = busy_of(db, &canonical, from, to, None).await? {
            out.push((canonical, b));
        }
    }
    Ok(out)
}

/// Rooms and equipment invited to an event answer by themselves: they accept when they're free for
/// every occurrence of the next year and decline when something they accepted earlier overlaps.
pub async fn answer_resources(db: &Db, id: &str) -> anyhow::Result<()> {
    let emails: Vec<String> = sqlx::query_scalar(
        "SELECT a.email FROM event_attendees a JOIN calendars c ON c.resource_email = a.email AND c.kind = 'resource' WHERE a.event_id = $1",
    )
    .bind(id)
    .fetch_all(db)
    .await?;
    if emails.is_empty() {
        return Ok(());
    }
    let start: Option<i64> = sqlx::query_scalar("SELECT start_at FROM events WHERE id = $1").bind(id).fetch_optional(db).await?;
    let Some(start) = start else { return Ok(()) };
    let (from, to) = (start.min(util::now()), start.max(util::now()) + 366 * 86_400);
    let mine = instances(db, "COALESCE(e.parent_id, e.id) = $6", &Who { key: id, ..Default::default() }, from, to, 500).await?;
    let mine: Vec<(i64, i64)> = mine.into_iter().filter(|r| !r.all_day).map(|r| (r.start_at, r.end_at)).collect();
    for email in emails {
        let busy = busy_of(db, &email, from, to, Some(id)).await?.unwrap_or_default();
        let clash = mine.iter().any(|&(a, b)| busy.iter().any(|&(x, y)| x < b && y > a));
        sqlx::query("UPDATE event_attendees SET status = $3, responded_at = $4 WHERE event_id = $1 AND email = $2")
            .bind(id)
            .bind(&email)
            .bind(if clash { "declined" } else { "accepted" })
            .bind(util::now())
            .execute(db)
            .await?;
    }
    Ok(())
}

/// Joins overlapping intervals.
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

/// Occurrences of the event `id` (with its changes) whose start falls in `[from, to)`, as `(start, end, occurrence key)`.
pub async fn occurrences_of(db: &Db, id: &str, from: i64, to: i64) -> anyhow::Result<Vec<(i64, i64, Option<i64>)>> {
    let rows = instances(db, "COALESCE(e.parent_id, e.id) = $6", &Who { key: id, ..Default::default() }, from, to, 500).await?;
    Ok(rows.into_iter().filter(|r| r.start_at >= from).map(|r| (r.start_at, r.end_at, r.occurrence.or(r.recurrence_id))).collect())
}

/// Text for the series' rule in emails ("Every week on Monday and Friday, 10 times").
pub fn describe_rule(rrule: &str) -> String {
    recur::Rule::parse(rrule).map(|r| r.describe()).unwrap_or_default()
}
