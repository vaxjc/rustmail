//! Profile photos (see `crate::avatars`).
//!
//! - `PUT/DELETE /api/account/avatar`: your own (web session or API key with `write` scope).
//! - `PUT/DELETE /api/admin/users/{id}/avatar`: another user's (admin; `admin` key).
//! - `GET /api/users/{id}/avatar`: the image, for any user with a session on this installation.
//! - `GET /api/users/avatars`: who has a photo (`user_id`, `email`, `avatar_url`), so the web app can
//!   show it next to senders, recipients and people in the organization.
//!
//! The upload body can be the raw image (`Content-Type: image/png|jpeg|webp` or
//! `application/octet-stream`) or `multipart/form-data` with the `file` field.

use super::{AdminUser, ApiError, ApiResult, AppState, CurrentUser, bad, not_found, ok};
use crate::avatars;
use axum::{
    Json,
    body::Body,
    extract::{FromRequest, Multipart, Path, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};

/// Upload body limit: the image plus the envelope of a multipart form.
pub const BODY_LIMIT: usize = avatars::MAX_UPLOAD + 64 * 1024;

fn too_large() -> ApiError {
    ApiError(StatusCode::PAYLOAD_TOO_LARGE, "The image can't be larger than 2 MB".into())
}

/// Image bytes: the raw body or the `file` field of a multipart form.
async fn read_upload(st: &AppState, req: Request) -> ApiResult<Vec<u8>> {
    let ct = req.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
    if ct.starts_with("multipart/form-data") {
        let mut mp = Multipart::from_request(req, st).await.map_err(|e| ApiError(e.status(), "Invalid form".into()))?;
        while let Some(field) = mp
            .next_field()
            .await
            .map_err(|e| if e.status() == StatusCode::PAYLOAD_TOO_LARGE { too_large() } else { bad("Invalid form") })?
        {
            if field.name() == Some("file") {
                let data = field
                    .bytes()
                    .await
                    .map_err(|e| if e.status() == StatusCode::PAYLOAD_TOO_LARGE { too_large() } else { bad("Invalid form") })?;
                return Ok(data.to_vec());
            }
        }
        return Err(bad("Missing the “file” field with the image"));
    }
    let data = axum::body::Bytes::from_request(req, st).await.map_err(|e| {
        if e.status() == StatusCode::PAYLOAD_TOO_LARGE || e.body_text().contains("length limit") {
            too_large()
        } else {
            bad("Couldn't read the image")
        }
    })?;
    Ok(data.to_vec())
}

async fn store(st: &AppState, user_id: &str, data: Vec<u8>) -> ApiResult<Json<Value>> {
    if data.len() > avatars::MAX_UPLOAD {
        return Err(too_large());
    }
    let processed = tokio::task::spawn_blocking(move || avatars::process(&data)).await.map_err(anyhow::Error::from)?;
    let img =
        processed.map_err(|e| ApiError(if e.unsupported { StatusCode::UNSUPPORTED_MEDIA_TYPE } else { StatusCode::BAD_REQUEST }, e.msg))?;
    let url = avatars::set(&st.db, &st.ing.blobs, user_id, img).await?;
    Ok(Json(json!({"avatar_url": url})))
}

async fn user_exists(st: &AppState, id: &str) -> ApiResult<()> {
    let found: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE id = $1)").bind(id).fetch_one(&st.db).await?;
    if found { Ok(()) } else { Err(not_found("That user doesn't exist")) }
}

pub async fn put_own(State(st): State<AppState>, CurrentUser(u): CurrentUser, req: Request) -> ApiResult<Json<Value>> {
    let data = read_upload(&st, req).await?;
    store(&st, &u.id, data).await
}

pub async fn delete_own(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    avatars::remove(&st.db, &st.ing.blobs, &u.id).await?;
    Ok(ok())
}

pub async fn admin_put(State(st): State<AppState>, _a: AdminUser, Path(id): Path<String>, req: Request) -> ApiResult<Json<Value>> {
    user_exists(&st, &id).await?;
    let data = read_upload(&st, req).await?;
    store(&st, &id, data).await
}

pub async fn admin_delete(State(st): State<AppState>, _a: AdminUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    user_exists(&st, &id).await?;
    avatars::remove(&st.db, &st.ing.blobs, &id).await?;
    Ok(ok())
}

pub async fn list(State(st): State<AppState>, _u: CurrentUser) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"avatars": avatars::all(&st.db).await?})))
}

/// The image. Only with a session (or API key) on this installation; 404 if there's no photo.
pub async fn image(State(st): State<AppState>, _u: CurrentUser, Path(id): Path<String>, headers: HeaderMap) -> ApiResult<Response> {
    let Some(a) = avatars::get(&st.db, &id).await? else {
        return Err(not_found("This user has no photo"));
    };
    // We only serve what we generated ourselves; just in case, nothing that isn't a bitmap.
    let (ct, ext) = match a.content_type.as_str() {
        "image/png" => ("image/png", "png"),
        "image/jpeg" => ("image/jpeg", "jpg"),
        "image/webp" => ("image/webp", "webp"),
        _ => return Err(not_found("This user has no photo")),
    };
    let etag = format!("\"{}\"", a.version);
    let mut res = if headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|t| t.trim() == etag || t.trim() == "*"))
    {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        let data = st.ing.blobs.get(&a.blob_key).await?;
        let mut r = Response::new(Body::from(data));
        let h = r.headers_mut();
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static(ct));
        h.insert(header::CONTENT_DISPOSITION, HeaderValue::from_str(&format!("inline; filename=\"avatar.{ext}\"")).expect("valid header"));
        h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; sandbox"));
        r
    };
    let h = res.headers_mut();
    h.insert(header::ETAG, HeaderValue::from_str(&etag).expect("valid header"));
    // `?v=` changes with each new photo: it can be cached for a day. `private`: never in shared caches.
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=86400"));
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    h.insert(header::VARY, HeaderValue::from_static("Cookie, Authorization"));
    Ok(res)
}

/// Adds `avatar_url` (or `null`) to each object in `list` (or to the object, if it isn't a list) based on its
/// `email` field, or `user_id`/`id` if `by_id` is set. For responses that show people in the
/// organization (Drive sharing, contacts, comments…). Only on routes with a session.
pub(crate) fn decorate(lookup: &avatars::Lookup, v: &mut Value, field: &str, by_id: bool) {
    let mut one = |o: &mut Value| {
        if let Some(obj) = o.as_object_mut() {
            let key = obj.get(field).and_then(Value::as_str).unwrap_or("").to_string();
            let url = if by_id { lookup.by_id(&key) } else { lookup.by_email(&key) };
            obj.insert("avatar_url".into(), json!(url));
        }
    };
    match v {
        Value::Array(items) => items.iter_mut().for_each(&mut one),
        other => one(other),
    }
}
