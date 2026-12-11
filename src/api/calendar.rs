use super::{ApiError, ApiResult, AppState, CurrentUser, bad, not_found, ok};
use crate::{
    calendar::{self, EventInput},
    events::Event as BusEvent,
    send::{self, SendRequest},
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

fn notify(st: &AppState, me: &User, ev: &calendar::Event, extra: &[String]) {
    let mut emails: Vec<String> = ev.attendees.iter().map(|a| a.email.clone()).collect();
    emails.push(me.email.clone());
    emails.extend_from_slice(extra);
    st.events.publish(BusEvent::CalendarChanged { emails });
}

/// Email invitation to each new guest. A failure to invite doesn't undo the event.
async fn invite(st: &AppState, me: &User, ev: &calendar::Event, to: Vec<String>) {
    if to.is_empty() {
        return;
    }
    let (subject, text) = calendar::invite_text(ev, me, &st.cfg.base_url);
    let req = SendRequest { to, cc: vec![], bcc: vec![], subject, text, html: None, reply_to_message_id: None, ..Default::default() };
    if let Err(e) = send::send_message(&st.ing, &st.queue, me, req).await {
        tracing::warn!(error = %e, "couldn't send the invitation");
    }
}

pub async fn create(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<EventInput>) -> ApiResult<Json<Value>> {
    let (ev, invitees) = calendar::create(&st.db, &u, b).await.map_err(bad)?;
    invite(&st, &u, &ev, invitees).await;
    notify(&st, &u, &ev, &[]);
    Ok(Json(json!({"event": ev})))
}

pub async fn update(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Json(b): Json<EventInput>,
) -> ApiResult<Json<Value>> {
    let before: Vec<String> =
        calendar::get(&st.db, &u, &id).await?.map(|e| e.attendees.into_iter().map(|a| a.email).collect()).unwrap_or_default();
    match calendar::update(&st.db, &u, &id, b).await {
        Ok(Some((ev, added))) => {
            invite(&st, &u, &ev, added).await;
            notify(&st, &u, &ev, &before);
            Ok(Json(json!({"event": ev})))
        }
        Ok(None) => Err(not_found("Event not found")),
        Err(m) => Err(ApiError(StatusCode::FORBIDDEN, m)),
    }
}

pub async fn remove(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    match calendar::delete(&st.db, &u, &id).await {
        Ok(Some(mut emails)) => {
            emails.push(u.email.clone());
            st.events.publish(BusEvent::CalendarChanged { emails });
            Ok(ok())
        }
        Ok(None) => Err(not_found("Event not found")),
        Err(m) => Err(ApiError(StatusCode::FORBIDDEN, m)),
    }
}
