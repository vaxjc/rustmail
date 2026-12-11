//! Password-protected mail with expiry (the logic lives in `crate::protected`).
//!
//! - `GET|PUT /mail/drafts/{id}/security`: a draft's security options (expiry and encrypted copy).
//! - `GET /mail/threads/{id}/security`: alias, expiry and protection status of each message.
//! - `POST /mail/protected/{id}/revoke`, `GET /mail/protected/{id}/replies`: for the sender.
//! - `GET /protected/{token}`, `POST /protected/{token}/unlock`, `POST /protected/{token}/reply`: public
//!   page `/p/{token}` (no session; with attempt limits per link and per IP).

use super::{ApiError, AppState, CurrentUser, MaybeUser, security::Client};
use crate::protected::{self as prot, DraftSecurityInput, Error};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};

pub fn routes(state: &AppState) -> Router<AppState> {
    let max = state.cfg.max_message_bytes;
    Router::new()
        .route("/mail/drafts/{id}/security", get(get_draft).put(put_draft).layer(DefaultBodyLimit::max(max / 3 * 4 * 2 + 2 * 1024 * 1024)))
        .route("/mail/threads/{id}/security", get(thread))
        .route("/mail/protected/{id}/revoke", post(revoke))
        .route("/mail/protected/{id}/replies", get(replies))
        .route("/protected/{token}", get(meta))
        .route("/protected/{token}/unlock", post(unlock))
        .route("/protected/{token}/reply", post(reply).layer(DefaultBodyLimit::max(prot::MAX_REPLY_BYTES / 3 * 4 + 64 * 1024)))
}

/// Errors with extra data (`remaining`, `locked_until`, `status`) for the public page.
struct ProtErr(Error);

impl From<Error> for ProtErr {
    fn from(e: Error) -> Self {
        ProtErr(e)
    }
}

impl From<anyhow::Error> for ProtErr {
    fn from(e: anyhow::Error) -> Self {
        ProtErr(Error::Internal(e))
    }
}

impl IntoResponse for ProtErr {
    fn into_response(self) -> Response {
        let (code, body) = match self.0 {
            Error::Invalid(m) => (StatusCode::BAD_REQUEST, json!({"error": m})),
            Error::NotFound(m) => (StatusCode::NOT_FOUND, json!({"error": m})),
            Error::Gone(status) => {
                let msg = if status == "revoked" { "The sender has revoked this message" } else { "This message has expired" };
                (StatusCode::GONE, json!({"error": msg, "status": status}))
            }
            Error::Locked { until } => {
                let msg = if until.is_some() {
                    "Too many failed attempts. The link is locked for a few minutes."
                } else {
                    "Too many failed attempts. The link has been locked: ask the sender to send it to you again."
                };
                (StatusCode::TOO_MANY_REQUESTS, json!({"error": msg, "locked_until": until}))
            }
            Error::IpLimited => {
                (StatusCode::TOO_MANY_REQUESTS, json!({"error": "Too many attempts from your connection. Try again later."}))
            }
            // 403 and not 401: it isn't an expired session.
            Error::WrongPassword { remaining } => (StatusCode::FORBIDDEN, json!({"error": "Incorrect password", "remaining": remaining})),
            Error::Internal(e) => return ApiError::from(e).into_response(),
        };
        (code, Json(body)).into_response()
    }
}

type PResult<T> = Result<T, ProtErr>;

fn no_store(v: Value) -> Response {
    let mut r = Json(v).into_response();
    r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

// ---------- Remitente ----------

async fn get_draft(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> PResult<Json<Value>> {
    Ok(Json(prot::get_draft_security(&st.db, &u, &id).await?))
}

async fn put_draft(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Json(b): Json<DraftSecurityInput>,
) -> PResult<Json<Value>> {
    let v = prot::save_draft_security(&st.ing, &u, &id, b, &st.cfg.base_url, st.cfg.max_message_bytes).await?;
    Ok(Json(v))
}

async fn thread(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> PResult<Json<Value>> {
    Ok(Json(prot::thread_security(&st.db, &u, &id).await?))
}

async fn revoke(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> PResult<Json<Value>> {
    prot::revoke(&st.ing, &u, &id).await?;
    st.events.mail(&u.mailbox_id);
    Ok(Json(json!({"ok": true, "status": "revoked"})))
}

async fn replies(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> PResult<Response> {
    Ok(no_store(prot::owner_replies(&st.ing, &u, &id).await?))
}

// ---------- Public page ----------

async fn meta(State(st): State<AppState>, Path(token): Path<String>) -> PResult<Response> {
    Ok(no_store(prot::public_meta(&st.ing, &token).await?))
}

#[derive(Deserialize)]
struct UnlockBody {
    /// Access key derived from the password (base64, 32 bytes).
    auth: String,
}

async fn unlock(
    State(st): State<AppState>,
    MaybeUser(viewer): MaybeUser,
    Client(client): Client,
    Path(token): Path<String>,
    Json(b): Json<UnlockBody>,
) -> PResult<Response> {
    Ok(no_store(prot::unlock(&st.ing, &token, &b.auth, client.ip.as_deref(), viewer.as_ref()).await?))
}

#[derive(Deserialize)]
struct ReplyBody {
    auth: String,
    iv: String,
    ciphertext: String,
}

async fn reply(
    State(st): State<AppState>,
    Client(client): Client,
    Path(token): Path<String>,
    Json(b): Json<ReplyBody>,
) -> PResult<Json<Value>> {
    let v = prot::reply(&st.ing, &st.queue, &token, &b.auth, &b.iv, &b.ciphertext, client.ip.as_deref()).await?;
    Ok(Json(v))
}
