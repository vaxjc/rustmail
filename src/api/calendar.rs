use super::{AdminUser, ApiError, ApiResult, AppState, CurrentUser, bad, not_found, ok};
use crate::{
    booking::{self, PageInput},
    cal_sync,
    calendar::{self, Deleted, EventInput, Scope},
    calendars::{self, CalendarInput},
    events::Event as BusEvent,
    invites::{self, Kind, Organizer},
    reminders::{self, Reminder},
};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
pub struct Range {
    from: i64,
    to: i64,
}

pub async fn list(State(st): State<AppState>, CurrentUser(u): CurrentUser, Query(r): Query<Range>) -> ApiResult<Json<Value>> {
    if r.to <= r.from || r.to - r.from > 400 * 86400 {
        return Err(bad("Invalid date range"));
    }
    let events = calendar::list(&st.db, &u, r.from, r.to).await?;
    Ok(Json(json!({"events": events})))
}

/// Everyone who sees the event refreshes their calendar: organizer, guests and whoever the
/// calendar is shared with.
pub(crate) async fn notify(st: &AppState, owner_email: &str, ev: &calendar::Event, extra: &[String]) {
    let mut emails: Vec<String> = ev.attendees.iter().map(|a| a.email.clone()).collect();
    emails.push(owner_email.to_string());
    emails.extend_from_slice(extra);
    if let Some(c) = &ev.calendar_id {
        let shared: Vec<String> =
            sqlx::query_scalar("SELECT u.email FROM calendar_shares s JOIN users u ON u.id = s.user_id WHERE s.calendar_id = $1")
                .bind(c)
                .fetch_all(&st.db)
                .await
                .unwrap_or_default();
        emails.extend(shared);
    }
    st.events.publish(BusEvent::CalendarChanged { emails });
}

/// Invitations, updates or cancellations from the event's organizer to `to`.
async fn mail(st: &AppState, ev: &calendar::Event, to: &[String], kind: Kind) {
    if to.is_empty() {
        return;
    }
    let org = Organizer { name: &ev.owner_name, email: &ev.owner_email };
    invites::send(&st.ing, &st.queue, ev, &org, to, kind, &st.cfg.base_url).await;
}

fn guests(ev: &calendar::Event) -> Vec<String> {
    ev.attendees.iter().map(|a| a.email.clone()).collect()
}

/// Guests that get emails: rooms and equipment don't.
async fn people(st: &AppState, list: Vec<String>) -> Vec<String> {
    let rooms = calendars::resource_emails(&st.db, &list).await.unwrap_or_default();
    list.into_iter().filter(|a| !rooms.iter().any(|r| r.eq_ignore_ascii_case(a))).collect()
}

pub async fn create(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<EventInput>) -> ApiResult<Json<Value>> {
    let (ev, invitees) = calendar::create(&st.db, &u, b).await.map_err(bad)?;
    mail(&st, &ev, &invitees, Kind::Invite).await;
    notify(&st, &ev.owner_email, &ev, &[]).await;
    Ok(Json(json!({"event": ev})))
}

#[derive(Deserialize, Default)]
pub struct ScopeQ {
    /// `this`, `following` or `all` (default) for a repeating event.
    #[serde(default)]
    scope: Scope,
    /// Start the occurrence has in the series (its `recurrence_id`).
    occurrence: Option<i64>,
    /// `false` changes or deletes without telling the guests.
    notify: Option<bool>,
}

fn forbidden_or_bad(m: String) -> ApiError {
    let code = if m.starts_with("Only the organizer") || m.contains("read-only") { StatusCode::FORBIDDEN } else { StatusCode::BAD_REQUEST };
    ApiError(code, m)
}

pub async fn update(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Query(q): Query<ScopeQ>,
    Json(b): Json<EventInput>,
) -> ApiResult<Json<Value>> {
    match calendar::update(&st.db, &u, &id, b, q.scope, q.occurrence).await {
        Ok(Some(up)) => {
            let ev = &up.event;
            let tell = q.notify.unwrap_or(true);
            if tell {
                mail(&st, ev, &up.added, Kind::Invite).await;
                if up.changed {
                    let kept: Vec<String> = guests(ev).into_iter().filter(|e| !up.added.contains(e)).collect();
                    mail(&st, ev, &people(&st, kept).await, Kind::Update).await;
                }
                mail(&st, ev, &up.removed, Kind::Cancel).await;
                if let Some(n) = &up.split {
                    mail(&st, n, &people(&st, guests(n)).await, Kind::Invite).await;
                }
            }
            notify(&st, &ev.owner_email, ev, &up.removed).await;
            Ok(Json(json!({"event": ev, "split": up.split})))
        }
        Ok(None) => Err(not_found("Event not found")),
        Err(m) => Err(forbidden_or_bad(m)),
    }
}

pub async fn remove(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Query(q): Query<ScopeQ>,
) -> ApiResult<Json<Value>> {
    let tell = q.notify.unwrap_or(true);
    match calendar::delete(&st.db, &u, &id, q.scope, q.occurrence).await {
        Ok(Some(Deleted::Whole(mut ev))) => {
            if tell {
                ev.sequence += 1;
                let to: Vec<String> = ev.attendees.iter().filter(|a| a.status != "declined").map(|a| a.email.clone()).collect();
                mail(&st, &ev, &people(&st, to).await, Kind::Cancel).await;
            }
            notify(&st, &ev.owner_email, &ev, &[]).await;
            Ok(ok())
        }
        Ok(Some(Deleted::Part(ev))) => {
            if tell {
                mail(&st, &ev, &people(&st, guests(&ev)).await, Kind::Update).await;
            }
            notify(&st, &ev.owner_email, &ev, &[]).await;
            Ok(ok())
        }
        Ok(None) => Err(not_found("Event not found")),
        Err(m) => Err(forbidden_or_bad(m)),
    }
}

#[derive(Deserialize)]
pub struct Rsvp {
    status: String,
}

/// `POST /calendar/events/{id}/rsvp`: a guest with an account answers.
pub async fn rsvp(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Json(b): Json<Rsvp>,
) -> ApiResult<Json<Value>> {
    let ev = calendar::rsvp(&st.db, &u, &id, &b.status).await.map_err(bad)?.ok_or_else(|| not_found("You aren't invited to this event"))?;
    notify(&st, &ev.owner_email, &ev, &[]).await;
    Ok(Json(json!({"event": ev})))
}

#[derive(Deserialize)]
pub struct RemindersBody {
    reminders: Vec<Reminder>,
}

/// `PUT /calendar/events/{id}/reminders`: my reminders for an event I see (a whole series).
pub async fn put_reminders(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Json(b): Json<RemindersBody>,
) -> ApiResult<Json<Value>> {
    let ev = calendar::get(&st.db, &u, &id).await?.ok_or_else(|| not_found("Event not found"))?;
    let list = reminders::clean(&b.reminders).map_err(bad)?;
    reminders::set(&st.db, ev.key(), &u.id, &list).await?;
    Ok(Json(json!({"reminders": list})))
}

/// `GET /calendar/reminders/recent`: in-app reminders delivered in the last hour for what hasn't ended.
pub async fn recent_reminders(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"reminders": reminders::recent(&st.db, &u.id, crate::util::now()).await?})))
}

// ---------- Calendars ----------

/// `GET /calendar/calendars`: mine, shared with me, and the organization's rooms and equipment.
pub async fn calendars(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let (mine, shared, resources) = calendars::list(&st.db, &u).await?;
    Ok(Json(json!({"calendars": mine, "shared": shared, "resources": resources})))
}

pub async fn create_calendar(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Json(b): Json<CalendarInput>,
) -> ApiResult<Json<Value>> {
    let c = calendars::create(&st.db, &u, b).await.map_err(bad)?;
    Ok(Json(json!({"calendar": c})))
}

pub async fn update_calendar(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Json(b): Json<CalendarInput>,
) -> ApiResult<Json<Value>> {
    let c = calendars::update(&st.db, &u, &id, b).await.map_err(bad)?.ok_or_else(|| not_found("Calendar not found"))?;
    st.events.publish(BusEvent::CalendarChanged { emails: share_emails(&c) });
    Ok(Json(json!({"calendar": c})))
}

fn share_emails(c: &calendars::Calendar) -> Vec<String> {
    c.shares.iter().map(|s| s.email.clone()).collect()
}

pub async fn delete_calendar(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    if calendars::get_own(&st.db, &u, &id).await?.is_none() {
        return Err(not_found("Calendar not found"));
    }
    let emails: Vec<String> =
        sqlx::query_scalar("SELECT u.email FROM calendar_shares s JOIN users u ON u.id = s.user_id WHERE s.calendar_id = $1")
            .bind(&id)
            .fetch_all(&st.db)
            .await?;
    calendars::delete(&st.db, &u, &id).await.map_err(bad)?;
    st.events.publish(BusEvent::CalendarChanged { emails: [emails, vec![u.email.clone()]].concat() });
    Ok(ok())
}

#[derive(Deserialize)]
pub struct ShareIn {
    email: String,
    permission: String,
}

#[derive(Deserialize)]
pub struct SharesBody {
    shares: Vec<ShareIn>,
}

/// `PUT /calendar/calendars/{id}/shares`: who one of my calendars is shared with, and how.
pub async fn put_shares(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Json(b): Json<SharesBody>,
) -> ApiResult<Json<Value>> {
    let list: Vec<(String, String)> = b.shares.into_iter().map(|s| (s.email, s.permission)).collect();
    let touched = calendars::set_shares(&st.db, &u, &id, &list).await.map_err(bad)?.ok_or_else(|| not_found("Calendar not found"))?;
    st.events.publish(BusEvent::CalendarChanged { emails: touched });
    let c = calendars::get_own(&st.db, &u, &id).await?;
    let (mine, _, _) = calendars::list(&st.db, &u).await?;
    Ok(Json(json!({"calendar": mine.into_iter().find(|m| Some(&m.id) == c.as_ref().map(|c| &c.id))})))
}

#[derive(Deserialize)]
pub struct SubscribeBody {
    url: String,
    name: Option<String>,
    color: Option<String>,
}

/// `POST /calendar/subscriptions`: a read-only calendar published elsewhere.
pub async fn subscribe(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<SubscribeBody>) -> ApiResult<Json<Value>> {
    let c = cal_sync::subscribe(&st.db, &u, &b.url, b.name.as_deref(), b.color.as_deref()).await.map_err(bad)?;
    st.events.publish(BusEvent::CalendarChanged { emails: vec![u.email.clone()] });
    Ok(Json(json!({"calendar": c})))
}

/// `POST /calendar/calendars/{id}/refresh`: reads a subscription again now.
pub async fn refresh_calendar(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let c =
        calendars::get_own(&st.db, &u, &id).await?.filter(|c| c.kind == "subscription").ok_or_else(|| not_found("Calendar not found"))?;
    let res = cal_sync::refresh(&st.db, &c.id).await;
    st.events.publish(BusEvent::CalendarChanged { emails: vec![u.email.clone()] });
    match res {
        Ok(sum) => Ok(Json(json!({"summary": sum, "calendar": calendars::get_own(&st.db, &u, &id).await?}))),
        Err(m) => Err(ApiError(StatusCode::BAD_GATEWAY, m)),
    }
}

#[derive(Deserialize)]
pub struct ImportBody {
    /// One of my calendars, or one shared with me to edit (default: my default calendar).
    calendar_id: Option<String>,
    /// The iCalendar text.
    ics: String,
}

/// `POST /calendar/import`: reads an `.ics` file into a calendar; events already imported (same
/// `UID`) are updated. Nobody is invited.
pub async fn import(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<ImportBody>) -> ApiResult<Json<Value>> {
    let (cal, owner) = calendars::writable(&st.db, &u, b.calendar_id.as_deref()).await.map_err(bad)?;
    let sum = cal_sync::import(&st.db, &cal, &owner.id, &b.ics, false).await.map_err(bad)?;
    st.events.publish(BusEvent::CalendarChanged { emails: vec![u.email.clone(), owner.email.clone()] });
    Ok(Json(json!({"summary": sum, "calendar_id": cal})))
}

// ---------- Settings and the private feed ----------

fn feed_url(st: &AppState, token: Option<&str>) -> Option<String> {
    token.map(|t| format!("{}/ical/{t}.ics", st.cfg.base_url))
}

/// `GET /calendar/settings`: default reminders and the private feed address (if on).
pub async fn settings(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let p = calendars::prefs(&st.db, &u.id).await?;
    Ok(Json(json!({"default_reminders": p.default_reminders, "feed_url": feed_url(&st, p.feed_token.as_deref())})))
}

#[derive(Deserialize)]
pub struct SettingsBody {
    default_reminders: Vec<Reminder>,
}

pub async fn put_settings(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<SettingsBody>) -> ApiResult<Json<Value>> {
    let list = reminders::clean(&b.default_reminders).map_err(bad)?;
    calendars::set_default_reminders(&st.db, &u.id, &list).await?;
    let p = calendars::prefs(&st.db, &u.id).await?;
    Ok(Json(json!({"default_reminders": p.default_reminders, "feed_url": feed_url(&st, p.feed_token.as_deref())})))
}

/// `POST /calendar/feed`: a new private feed address (the old one stops working).
pub async fn rotate_feed(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let t = calendars::set_feed_token(&st.db, &u.id, true).await?;
    Ok(Json(json!({"feed_url": feed_url(&st, t.as_deref())})))
}

/// `DELETE /calendar/feed`: turns the private feed off.
pub async fn delete_feed(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    calendars::set_feed_token(&st.db, &u.id, false).await?;
    Ok(Json(json!({"feed_url": null})))
}

/// `GET /ical/{token}.ics` (outside `/api`): the private feed, for other calendar apps. The token is
/// the only credential.
pub async fn ical_feed(State(st): State<AppState>, Path(file): Path<String>) -> axum::response::Response {
    use axum::response::IntoResponse;
    let token = file.strip_suffix(".ics").unwrap_or("");
    let user = match calendars::user_by_feed_token(&st.db, token).await {
        Ok(Some(u)) => u,
        Ok(None) => return (StatusCode::NOT_FOUND, "Not found").into_response(),
        Err(e) => return ApiError::from(e).into_response(),
    };
    match cal_sync::feed(&st.db, &user, &st.cfg.base_url).await {
        Ok(body) => (
            [
                (axum::http::header::CONTENT_TYPE, "text/calendar; charset=utf-8"),
                (axum::http::header::CACHE_CONTROL, "private, max-age=300"),
                (axum::http::header::HeaderName::from_static("x-robots-tag"), "noindex"),
            ],
            body,
        )
            .into_response(),
        Err(e) => ApiError::from(e).into_response(),
    }
}

// ---------- Rooms and equipment (administrators) ----------

pub async fn create_resource(State(st): State<AppState>, AdminUser(a): AdminUser, Json(b): Json<CalendarInput>) -> ApiResult<Json<Value>> {
    let c = calendars::create_resource(&st.db, &a, b).await.map_err(bad)?;
    Ok(Json(json!({"resource": c})))
}

pub async fn update_resource(
    State(st): State<AppState>,
    _a: AdminUser,
    Path(id): Path<String>,
    Json(b): Json<CalendarInput>,
) -> ApiResult<Json<Value>> {
    let c = calendars::update_resource(&st.db, &id, b).await.map_err(bad)?.ok_or_else(|| not_found("Resource not found"))?;
    Ok(Json(json!({"resource": c})))
}

pub async fn delete_resource(State(st): State<AppState>, _a: AdminUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    if !calendars::delete_resource(&st.db, &id).await? {
        return Err(not_found("Resource not found"));
    }
    Ok(ok())
}

#[derive(Deserialize)]
pub struct FreeBusyQ {
    /// Comma-separated emails of people in the organization (empty: only me).
    #[serde(default)]
    emails: String,
    from: i64,
    to: i64,
}

/// `GET /calendar/freebusy`: when people of the organization are busy (never what they're doing).
pub async fn freebusy(State(st): State<AppState>, CurrentUser(u): CurrentUser, Query(q): Query<FreeBusyQ>) -> ApiResult<Json<Value>> {
    if q.to <= q.from || q.to - q.from > 62 * 86400 {
        return Err(bad("Invalid date range (maximum 62 days)"));
    }
    let mut emails: Vec<String> = q.emails.split(',').map(crate::util::normalize_address).filter(|e| e.contains('@')).collect();
    if !emails.iter().any(|e| e.eq_ignore_ascii_case(&u.email)) {
        emails.insert(0, u.email.clone());
    }
    emails.dedup();
    let found = calendar::busy(&st.db, &emails, q.from, q.to).await?;
    let unknown: Vec<&String> = emails.iter().filter(|e| !found.iter().any(|(f, _)| f.eq_ignore_ascii_case(e))).collect();
    let people: Vec<Value> = found.iter().map(|(email, busy)| json!({"email": email, "busy": busy})).collect();
    Ok(Json(json!({"people": people, "unknown": unknown})))
}

// ---------- Booking pages (the owner's side) ----------

fn page_json(st: &AppState, p: &booking::Page) -> Value {
    let mut v = json!(p);
    v["url"] = json!(format!("{}/book/{}", st.cfg.base_url, p.slug));
    v
}

pub async fn pages(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let pages: Vec<Value> = booking::list(&st.db, &u.id).await?.iter().map(|p| page_json(&st, p)).collect();
    let bookings = booking::upcoming(&st.db, &u.id).await?;
    Ok(Json(json!({"pages": pages, "bookings": bookings})))
}

pub async fn create_page(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<PageInput>) -> ApiResult<Json<Value>> {
    let p = booking::create(&st.db, &u.id, &u.name, b).await.map_err(bad)?;
    Ok(Json(json!({"page": page_json(&st, &p)})))
}

pub async fn update_page(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Json(b): Json<PageInput>,
) -> ApiResult<Json<Value>> {
    let p = booking::update(&st.db, &u.id, &id, b).await.map_err(bad)?.ok_or_else(|| not_found("Booking page not found"))?;
    Ok(Json(json!({"page": page_json(&st, &p)})))
}

pub async fn delete_page(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    if !booking::delete(&st.db, &u.id, &id).await? {
        return Err(not_found("Booking page not found"));
    }
    Ok(ok())
}
