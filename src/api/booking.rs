//! Public pages without an account: answering an invitation from its email link, booking a time on a
//! booking page, and seeing or cancelling that booking.

use super::{ApiResult, AppState, bad, not_found};
use crate::{
    booking::{self, BookInput},
    calendar,
    events::Event as BusEvent,
    invites::{self, Kind, Organizer},
    util,
};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use serde::Deserialize;
use serde_json::{Value, json};

// ---------- Answering an invitation ----------

/// `GET /public/invitations/{token}`
pub async fn invitation(State(st): State<AppState>, Path(token): Path<String>) -> ApiResult<Json<Value>> {
    let inv = calendar::invitation(&st.db, &token).await?.ok_or_else(|| not_found("This invitation doesn't exist or was cancelled"))?;
    let meet_url = inv.meet_code.as_ref().map(|c| format!("{}/meet/{c}", st.cfg.base_url));
    Ok(Json(json!({"invitation": inv, "meet_url": meet_url})))
}

#[derive(Deserialize)]
pub struct Answer {
    status: String,
}

/// `POST /public/invitations/{token}`: the guest answers from the link in their email.
pub async fn answer(State(st): State<AppState>, Path(token): Path<String>, Json(b): Json<Answer>) -> ApiResult<Json<Value>> {
    let inv = calendar::rsvp_token(&st.db, &token, &b.status)
        .await
        .map_err(bad)?
        .ok_or_else(|| not_found("This invitation doesn't exist or was cancelled"))?;
    let owner: Option<String> =
        sqlx::query_scalar("SELECT email FROM users WHERE id = $1").bind(&inv.owner_id).fetch_optional(&st.db).await?;
    st.events.publish(BusEvent::CalendarChanged { emails: owner.into_iter().chain([inv.email.clone()]).collect() });
    Ok(Json(json!({"invitation": inv})))
}

// ---------- Booking pages ----------

async fn active_page(st: &AppState, slug: &str) -> ApiResult<booking::Page> {
    match booking::by_slug(&st.db, slug).await? {
        Some(p) if p.active => Ok(p),
        _ => Err(not_found("This booking page doesn't exist or isn't taking bookings")),
    }
}

/// `GET /public/book/{slug}`: what the page offers (never the owner's calendar).
pub async fn page(State(st): State<AppState>, Path(slug): Path<String>) -> ApiResult<Json<Value>> {
    let p = active_page(&st, &slug).await?;
    let (name, avatar): (String, Option<String>) = {
        let name: String = sqlx::query_scalar("SELECT name FROM users WHERE id = $1").bind(&p.user_id).fetch_one(&st.db).await?;
        (name, crate::avatars::url_for(&st.db, &p.user_id).await.ok().flatten())
    };
    // A team page shows who's in the team (names only).
    let team: Vec<&str> =
        if p.mode == "single" { vec![] } else { p.hosts.iter().map(|h| h.name.as_str()).filter(|n| !n.trim().is_empty()).collect() };
    Ok(Json(json!({
        "page": {
            "slug": p.slug, "title": p.title, "description": p.description, "duration_min": p.duration_min,
            "timezone": p.timezone, "location": p.location, "with_meet": p.with_meet, "max_days_ahead": p.max_days_ahead,
            "owner": {"name": name, "avatar_url": avatar},
            "mode": p.mode, "team": team,
        }
    })))
}

#[derive(Deserialize)]
pub struct SlotsQ {
    from: i64,
    to: i64,
}

/// `GET /public/book/{slug}/slots?from&to`: free start times (epoch seconds), at most 42 days at a time.
pub async fn slots(State(st): State<AppState>, Path(slug): Path<String>, Query(q): Query<SlotsQ>) -> ApiResult<Json<Value>> {
    if q.to <= q.from || q.to - q.from > 42 * 86400 {
        return Err(bad("Invalid date range (maximum 42 days)"));
    }
    let p = active_page(&st, &slug).await?;
    let slots = booking::free_slots(&st.db, &p, q.from, q.to).await?;
    Ok(Json(json!({"slots": slots, "duration_min": p.duration_min})))
}

/// Bookings a page accepts per hour (so a link can't be used to flood a calendar or send mail en masse).
const BOOKINGS_PER_HOUR: i64 = 20;

/// `POST /public/book/{slug}`: books a time. The person gets the invitation with the link to cancel;
/// the owner, the event in their calendar and a notice.
pub async fn book(State(st): State<AppState>, Path(slug): Path<String>, Json(b): Json<BookInput>) -> ApiResult<Json<Value>> {
    let p = active_page(&st, &slug).await?;
    let recent: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM bookings WHERE page_id = $1 AND created_at > $2")
        .bind(&p.id)
        .bind(util::now() - 3600)
        .fetch_one(&st.db)
        .await?;
    if recent >= BOOKINGS_PER_HOUR {
        return Err(super::ApiError(StatusCode::TOO_MANY_REQUESTS, "This page has received many bookings. Try again later.".into()));
    }
    let (bk, ev, owner) = booking::book(&st.db, &p, b).await.map_err(|m| {
        let code = if m.contains("no longer free") { StatusCode::CONFLICT } else { StatusCode::BAD_REQUEST };
        super::ApiError(code, m)
    })?;
    let manage = format!("{}/book/manage/{}", st.cfg.base_url, bk.token);
    let org = Organizer { name: &owner.name, email: &owner.email };
    let note = format!("Need to change it? Cancel here and book another time: {manage}");
    if let Err(e) = invites::send_one(&st.ing, &st.queue, &ev, &org, &bk.email, Kind::Invite, Some(&note), &st.cfg.base_url).await {
        tracing::warn!(error = %e, "couldn't send the booking confirmation");
    }
    // The other hosts of a collective page get the invitation too.
    let hosts: Vec<String> = ev.attendees.iter().map(|a| a.email.clone()).filter(|e| !e.eq_ignore_ascii_case(&bk.email)).collect();
    invites::send(&st.ing, &st.queue, &ev, &org, &hosts, Kind::Invite, &st.cfg.base_url).await;
    notice_owner(&st, &owner, &ev, &format!("{} ({}) booked “{}”.", bk.name, bk.email, p.title)).await;
    super::calendar::notify(&st, &owner.email, &ev, &[]).await;
    let meet_url = ev.meet_code.as_ref().map(|c| format!("{}/meet/{c}", st.cfg.base_url));
    Ok(Json(json!({"booking": bk, "manage_url": manage, "token": bk.token, "meet_url": meet_url})))
}

/// A short email to the owner of a page when someone books or cancels.
async fn notice_owner(st: &AppState, owner: &crate::users::User, ev: &calendar::Event, what: &str) {
    let when = invites::when(ev);
    let text = format!("{what}\n\n{}\nWhen: {when}\n\nIt's in your calendar: {}/calendar\n", ev.title, st.cfg.base_url);
    let domain = util::domain_of(&owner.email).unwrap_or_else(|| "localhost".into());
    let from = format!("noreply-calendar@{domain}");
    let build = || -> anyhow::Result<Vec<u8>> {
        let msg = lettre::Message::builder()
            .from(lettre::message::Mailbox::new(Some("RustMail Calendar".into()), from.parse()?))
            .to(owner.email.parse()?)
            .subject(util::header_safe(&format!("{what} {when}")))
            .message_id(Some(format!("<{}@{domain}>", util::new_id("m"))))
            .header(lettre::message::header::ContentType::TEXT_PLAIN)
            .body(text.clone())?;
        Ok(msg.formatted())
    };
    let res = match build() {
        Ok(raw) => invites::deliver(&st.ing, &st.queue, &from, &owner.email, raw).await,
        Err(e) => Err(e),
    };
    if let Err(e) = res {
        tracing::warn!(error = %e, "couldn't notify the owner of a booking page");
    }
}

// ---------- A booking, from its link ----------

/// `GET /public/bookings/{token}`
pub async fn booking(State(st): State<AppState>, Path(token): Path<String>) -> ApiResult<Json<Value>> {
    let bk = booking::by_token(&st.db, &token).await?.ok_or_else(|| not_found("This booking doesn't exist"))?;
    let p = booking::page_by_id(&st.db, &bk.page_id).await?;
    let owner: Option<String> = match &p {
        Some(p) => sqlx::query_scalar("SELECT name FROM users WHERE id = $1").bind(&p.user_id).fetch_optional(&st.db).await?,
        None => None,
    };
    let meet: Option<String> = match &bk.event_id {
        Some(id) => sqlx::query_scalar("SELECT meet_code FROM events WHERE id = $1").bind(id).fetch_optional(&st.db).await?.flatten(),
        None => None,
    };
    Ok(Json(json!({
        "booking": bk,
        "page": p.as_ref().map(|p| json!({"slug": p.slug, "title": p.title, "active": p.active, "timezone": p.timezone, "location": p.location})),
        "owner": owner,
        "meet_url": meet.map(|c| format!("{}/meet/{c}", st.cfg.base_url)),
    })))
}

/// `POST /public/bookings/{token}/cancel`
pub async fn cancel(State(st): State<AppState>, Path(token): Path<String>) -> ApiResult<Json<Value>> {
    let bk = booking::by_token(&st.db, &token).await?.ok_or_else(|| not_found("This booking doesn't exist"))?;
    if bk.status != "confirmed" {
        return Err(bad("This booking was already cancelled"));
    }
    if let Some((mut ev, owner)) = booking::cancel(&st.db, &bk).await? {
        ev.sequence += 1;
        let org = Organizer { name: &owner.name, email: &owner.email };
        if let Err(e) = invites::send_one(&st.ing, &st.queue, &ev, &org, &bk.email, Kind::Cancel, None, &st.cfg.base_url).await {
            tracing::warn!(error = %e, "couldn't send the cancellation");
        }
        notice_owner(&st, &owner, &ev, &format!("{} ({}) cancelled their booking.", bk.name, bk.email)).await;
        super::calendar::notify(&st, &owner.email, &ev, &[]).await;
    }
    Ok(Json(json!({"ok": true})))
}
