//! Fotos de perfil (ver `crate::avatars`).
//!
//! - `PUT/DELETE /api/account/avatar`: la propia (sesión web o clave de API con alcance `write`).
//! - `PUT/DELETE /api/admin/users/{id}/avatar`: la de otro usuario (administrador; clave `admin`).
//! - `GET /api/users/{id}/avatar`: la imagen, para cualquier usuario con sesión de la instalación.
//! - `GET /api/users/avatars`: quién tiene foto (`user_id`, `email`, `avatar_url`), para que la web la
//!   ponga junto a remitentes, destinatarios y personas de la organización.
//!
//! El cuerpo de la subida puede ser la imagen tal cual (`Content-Type: image/png|jpeg|webp` u
//! `application/octet-stream`) o `multipart/form-data` con el campo `file`.

use super::{bad, not_found, ok, AdminUser, ApiError, ApiResult, AppState, CurrentUser};
use crate::avatars;
use axum::{
    body::Body,
    extract::{FromRequest, Multipart, Path, Request, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde_json::{json, Value};

/// Límite del cuerpo de las subidas: la imagen más el sobre de un formulario multipart.
pub const BODY_LIMIT: usize = avatars::MAX_UPLOAD + 64 * 1024;

fn too_large() -> ApiError {
    ApiError(StatusCode::PAYLOAD_TOO_LARGE, "La imagen no puede pasar de 2 MB".into())
}

/// Bytes de la imagen: cuerpo tal cual o el campo `file` de un formulario multipart.
async fn read_upload(st: &AppState, req: Request) -> ApiResult<Vec<u8>> {
    let ct = req.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
    if ct.starts_with("multipart/form-data") {
        let mut mp = Multipart::from_request(req, st).await.map_err(|e| ApiError(e.status(), "Formulario no válido".into()))?;
        while let Some(field) = mp.next_field().await.map_err(|e| if e.status() == StatusCode::PAYLOAD_TOO_LARGE { too_large() } else { bad("Formulario no válido") })? {
            if field.name() == Some("file") {
                let data = field.bytes().await.map_err(|e| if e.status() == StatusCode::PAYLOAD_TOO_LARGE { too_large() } else { bad("Formulario no válido") })?;
                return Ok(data.to_vec());
            }
        }
        return Err(bad("Falta el campo «file» con la imagen"));
    }
    let data = axum::body::Bytes::from_request(req, st).await.map_err(|e| {
        if e.status() == StatusCode::PAYLOAD_TOO_LARGE || e.body_text().contains("length limit") { too_large() } else { bad("No se pudo leer la imagen") }
    })?;
    Ok(data.to_vec())
}

async fn store(st: &AppState, user_id: &str, data: Vec<u8>) -> ApiResult<Json<Value>> {
    if data.len() > avatars::MAX_UPLOAD {
        return Err(too_large());
    }
    let processed = tokio::task::spawn_blocking(move || avatars::process(&data)).await.map_err(anyhow::Error::from)?;
    let img = processed.map_err(|e| ApiError(if e.unsupported { StatusCode::UNSUPPORTED_MEDIA_TYPE } else { StatusCode::BAD_REQUEST }, e.msg))?;
    let url = avatars::set(&st.db, &st.ing.blobs, user_id, img).await?;
    Ok(Json(json!({"avatar_url": url})))
}

async fn user_exists(st: &AppState, id: &str) -> ApiResult<()> {
    let found: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE id = ?)").bind(id).fetch_one(&st.db).await?;
    if found { Ok(()) } else { Err(not_found("Ese usuario no existe")) }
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

/// La imagen. Solo con sesión (o clave de API) de esta instalación; 404 si no tiene foto.
pub async fn image(State(st): State<AppState>, _u: CurrentUser, Path(id): Path<String>, headers: HeaderMap) -> ApiResult<Response> {
    let Some(a) = avatars::get(&st.db, &id).await? else {
        return Err(not_found("Este usuario no tiene foto"));
    };
    // Solo servimos lo que hemos generado nosotros; por si acaso, nada que no sea un mapa de bits.
    let (ct, ext) = match a.content_type.as_str() {
        "image/png" => ("image/png", "png"),
        "image/jpeg" => ("image/jpeg", "jpg"),
        "image/webp" => ("image/webp", "webp"),
        _ => return Err(not_found("Este usuario no tiene foto")),
    };
    let etag = format!("\"{}\"", a.version);
    let mut res = if headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()).is_some_and(|v| v.split(',').any(|t| t.trim() == etag || t.trim() == "*")) {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        let data = st.ing.blobs.get(&a.blob_key).await?;
        let mut r = Response::new(Body::from(data));
        let h = r.headers_mut();
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static(ct));
        h.insert(header::CONTENT_DISPOSITION, HeaderValue::from_str(&format!("inline; filename=\"avatar.{ext}\"")).expect("cabecera válida"));
        h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; sandbox"));
        r
    };
    let h = res.headers_mut();
    h.insert(header::ETAG, HeaderValue::from_str(&etag).expect("cabecera válida"));
    // `?v=` cambia con cada foto nueva: se puede cachear un día. `private`: nunca en cachés compartidas.
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=86400"));
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    h.insert(header::VARY, HeaderValue::from_static("Cookie, Authorization"));
    Ok(res)
}

/// Añade `avatar_url` (o `null`) a cada objeto de `list` (o al objeto, si no es lista) según su campo
/// `email`, o `user_id`/`id` si se indica `by_id`. Para las respuestas que muestran personas de la
/// organización (compartir de Drive, contactos, comentarios…). Solo en rutas con sesión.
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
