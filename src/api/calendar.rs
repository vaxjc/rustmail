use super::{ApiError, ApiResult, AppState, CurrentUser, bad, not_found, ok};
use crate::{
    booking::{self, PageInput},
    calendar::{self, EventInput},
    events::Event as BusEvent,
    invites::{self, Kind, Organizer},
    users::User,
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

/// Everyone who sees the event refreshes their calendar.
pub(crate) fn notify(st: &AppState, owner_email: &str, ev: &calendar::Event, extra: &[String]) {
    let mut emails: Vec<String> = ev.attendees.iter().map(|a| a.email.clone()).collect();
    emails.push(owner_email.to_string());
    emails.extend_from_slice(extra);
    st.events.publish(BusEvent::CalendarChanged { emails });
}

/// Invitations, updates or cancellations from `me` to `to`.
async fn mail(st: &AppState, me: &User, ev: &calendar::Event, to: &[String], kind: Kind) {
    if to.is_empty() {
        return;
    }
    let org = Organizer { name: &me.name, email: &me.email };
    invites::send(&st.ing, &st.queue, ev, &org, to, kind, &st.cfg.base_url).await;
}

pub async fn create(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<EventInput>) -> ApiResult<Json<Value>> {
    let (ev, invitees) = calendar::create(&st.db, &u, b).await.map_err(bad)?;
    mail(&st, &u, &ev, &invitees, Kind::Invite).await;
    notify(&st, &u.email, &ev, &[]);
    Ok(Json(json!({"event": ev})))
}

pub async fn update(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Json(b): Json<EventInput>,
) -> ApiResult<Json<Value>> {
    match calendar::update(&st.db, &u, &id, b).await {
        Ok(Some(up)) => {
            let ev = &up.event;
            mail(&st, &u, ev, &up.added, Kind::Invite).await;
            if up.changed {
                let kept: Vec<String> = ev.attendees.iter().map(|a| a.email.clone()).filter(|e| !up.added.contains(e)).collect();
                mail(&st, &u, ev, &kept, Kind::Update).await;
            }
            mail(&st, &u, ev, &up.removed, Kind::Cancel).await;
            notify(&st, &u.email, ev, &up.removed);
            Ok(Json(json!({"event": ev})))
        }
        Ok(None) => Err(not_found("Event not found")),
        Err(m) => Err(ApiError(StatusCode::FORBIDDEN, m)),
    }
}

#[derive(Deserialize, Default)]
pub struct RemoveQ {
    /// `false` deletes without telling the guests.
    notify: Option<bool>,
}

pub async fn remove(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Query(q): Query<RemoveQ>,
) -> ApiResult<Json<Value>> {
    match calendar::delete(&st.db, &u, &id).await {
        Ok(Some(mut ev)) => {
            if q.notify.unwrap_or(true) {
                ev.sequence += 1;
                let to: Vec<String> = ev.attendees.iter().filter(|a| a.status != "declined").map(|a| a.email.clone()).collect();
                mail(&st, &u, &ev, &to, Kind::Cancel).await;
            }
            notify(&st, &u.email, &ev, &[]);
            Ok(ok())
        }
        Ok(None) => Err(not_found("Event not found")),
        Err(m) => Err(ApiError(StatusCode::FORBIDDEN, m)),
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
    let owner = ev.owner["email"].as_str().unwrap_or_default().to_string();
    notify(&st, &owner, &ev, &[]);
    Ok(Json(json!({"event": ev})))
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
