//! RustMail Drive API (`/api/drive/...`), public links (`/api/drive/public/{token}`) and
//! storage admin (`/api/admin/drive/...`). The logic lives in `crate::drive`.
//!
//! Security when serving user content: `X-Content-Type-Options: nosniff`, download
//! (`Content-Disposition: attachment`) for every non-previewable type, and a restrictive CSP with
//! `sandbox` for previews (HTML and SVG are shown without scripts or forms, in an opaque origin).

use super::{AdminUser, ApiError, ApiResult, AppState, CurrentUser, MaybeUser};
use crate::{
    blob::{
        ByteStream,
        s3::{S3BlobStore, S3Config},
    },
    drive::{
        Drive, DriveError, Item, Kind, Role, SearchQuery,
        content::ContentMeta,
        sharing::{LinkInput, PublicAccess},
        storage::{self, Backend, DriveSettings},
    },
    util,
};
use axum::{
    Json,
    body::{Body, Bytes},
    extract::{FromRequest, Multipart, Path, Query, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use axum_extra::extract::{
    CookieJar,
    cookie::{Cookie, SameSite},
};
use base64::Engine;
use futures_util::TryStreamExt;
use mail_parser::{MessageParser, MimeHeaders};
use serde::Deserialize;
use serde_json::{Value, json};

/// Maximum for `POST /drive/files/base64` (MCP and automations).
pub const MAX_BASE64_BYTES: usize = 10 * 1024 * 1024;
/// Text returned with `?text=1` (small text files).
const MAX_TEXT_BYTES: usize = 256 * 1024;

fn drive(st: &AppState) -> Drive {
    Drive::new(st.db.clone(), st.ing.blobs.clone())
}

impl From<DriveError> for ApiError {
    fn from(e: DriveError) -> Self {
        match e {
            DriveError::NotFound => ApiError(StatusCode::NOT_FOUND, e.to_string()),
            DriveError::Forbidden(m) => ApiError(StatusCode::FORBIDDEN, m),
            DriveError::Invalid(m) => ApiError(StatusCode::BAD_REQUEST, m),
            DriveError::Conflict(m) => ApiError(StatusCode::CONFLICT, m),
            DriveError::Quota(m) => ApiError(StatusCode::PAYLOAD_TOO_LARGE, m),
            DriveError::NeedLogin | DriveError::NeedPassword => ApiError(StatusCode::UNAUTHORIZED, e.to_string()),
            DriveError::Internal(e) => e.into(),
        }
    }
}

fn items_json(items: &[Item]) -> Value {
    json!({ "items": items })
}

// ---------- Listados ----------

#[derive(Deserialize)]
pub struct ListQ {
    parent: Option<String>,
}

/// `GET /drive/items?parent=<id>` (without parent: root of “My Drive”).
pub async fn list(State(st): State<AppState>, CurrentUser(u): CurrentUser, Query(q): Query<ListQ>) -> ApiResult<Json<Value>> {
    let d = drive(&st);
    let (folder, items) = d.list_children(&u, q.parent.as_deref()).await?;
    let path = match &folder {
        Some(f) => d.path(&u, f).await?,
        None => vec![],
    };
    Ok(Json(json!({"folder": folder, "path": path, "items": items})))
}

pub async fn shared(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    Ok(Json(items_json(&drive(&st).shared_with_me(&u).await?)))
}

pub async fn recent(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    Ok(Json(items_json(&drive(&st).recent(&u).await?)))
}

pub async fn starred(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    Ok(Json(items_json(&drive(&st).starred(&u).await?)))
}

pub async fn trash(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    Ok(Json(items_json(&drive(&st).trash(&u).await?)))
}

pub async fn empty_trash(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let n = drive(&st).empty_trash(&u).await?;
    Ok(Json(json!({"ok": true, "deleted": n})))
}

pub async fn search(State(st): State<AppState>, CurrentUser(u): CurrentUser, Query(q): Query<SearchQuery>) -> ApiResult<Json<Value>> {
    Ok(Json(items_json(&drive(&st).search(&u, &q).await?)))
}

pub async fn usage(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"usage": drive(&st).usage(&u).await?})))
}

#[derive(Deserialize)]
pub struct PeopleQ {
    #[serde(default)]
    q: String,
}

pub async fn people(State(st): State<AppState>, CurrentUser(_u): CurrentUser, Query(q): Query<PeopleQ>) -> ApiResult<Json<Value>> {
    if q.q.trim().is_empty() {
        return Ok(Json(json!({"people": []})));
    }
    let mut people = json!(drive(&st).people(&q.q).await?);
    super::avatars::decorate(&crate::avatars::Lookup::load(&st.db).await?, &mut people, "email", false);
    Ok(Json(json!({"people": people})))
}

// ---------- A single item ----------

#[derive(Deserialize)]
pub struct GetQ {
    #[serde(default)]
    text: Option<String>,
}

fn is_text(mime: &str) -> bool {
    mime.starts_with("text/") || matches!(mime, "application/json" | "application/xml")
}

/// `GET /drive/items/{id}`: metadata, path and, with `?text=1`, the text of a small text file.
pub async fn get_item(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Query(q): Query<GetQ>,
) -> ApiResult<Json<Value>> {
    let d = drive(&st);
    let item = d.access(&u, &id, Role::Viewer).await?;
    let path = d.path(&u, &item).await?;
    let mut out = json!({"item": item, "path": path});
    if q.text.as_deref().is_some_and(|t| t == "1" || t == "true") && item.kind == "file" && is_text(&item.mime) {
        if item.size as usize <= MAX_TEXT_BYTES {
            let meta = d.content_meta(&u, &id, None).await?;
            let data = d.read_all(&meta, MAX_TEXT_BYTES).await?;
            out["text"] = json!(String::from_utf8_lossy(&data));
        } else {
            out["text_truncated"] = json!(true);
        }
    }
    if item.role.is_some_and(|r| r >= Role::Editor) {
        out["link"] = json!(d.link(&id).await?);
    }
    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct PatchItem {
    name: Option<String>,
    /// Move: folder id or `"root"`.
    parent_id: Option<String>,
    starred: Option<bool>,
    description: Option<String>,
}

pub async fn patch_item(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Json(b): Json<PatchItem>,
) -> ApiResult<Json<Value>> {
    let d = drive(&st);
    if let Some(n) = &b.name {
        d.rename(&u, &id, n).await?;
    }
    if let Some(p) = &b.parent_id {
        d.move_item(&u, &id, Some(p)).await?;
    }
    if let Some(s) = b.starred {
        d.set_star(&u, &id, s).await?;
    }
    if let Some(desc) = &b.description {
        d.set_description(&u, &id, desc).await?;
    }
    Ok(Json(json!({"item": d.access(&u, &id, Role::Viewer).await?})))
}

pub async fn delete_item(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    drive(&st).delete_forever(&u, &id).await?;
    Ok(super::ok())
}

pub async fn trash_item(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    drive(&st).trash_item(&u, &id).await?;
    Ok(super::ok())
}

pub async fn restore_item(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"item": drive(&st).restore(&u, &id).await?})))
}

#[derive(Deserialize, Default)]
pub struct CopyBody {
    parent_id: Option<String>,
    name: Option<String>,
}

/// The body is optional: without it (or with `{}`) the default options are used (same folder if the
/// item is yours; otherwise, the root of your drive; automatic name).
pub async fn copy_item(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    super::OptionalJson(body): super::OptionalJson<CopyBody>,
) -> ApiResult<Json<Value>> {
    let b = body.unwrap_or_default();
    Ok(Json(json!({"item": drive(&st).copy_item(&u, &id, b.parent_id.as_deref(), b.name.as_deref()).await?})))
}

#[derive(Deserialize)]
pub struct Actions {
    ids: Vec<String>,
    /// star | unstar | trash | restore | delete_forever | move | copy
    action: String,
    parent_id: Option<String>,
}

/// Action on several items at once (multiple selection). Returns the ones that failed.
pub async fn actions(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<Actions>) -> ApiResult<Json<Value>> {
    if b.ids.is_empty() || b.ids.len() > 500 {
        return Err(super::bad("Provide between 1 and 500 items"));
    }
    let d = drive(&st);
    let mut done = 0;
    let mut errors = Vec::new();
    for id in &b.ids {
        let r: Result<(), DriveError> = match b.action.as_str() {
            "star" => d.set_star(&u, id, true).await,
            "unstar" => d.set_star(&u, id, false).await,
            "trash" => d.trash_item(&u, id).await,
            "restore" => d.restore(&u, id).await.map(|_| ()),
            "delete_forever" => d.delete_forever(&u, id).await,
            "move" => d.move_item(&u, id, Some(b.parent_id.as_deref().unwrap_or("root"))).await.map(|_| ()),
            "copy" => d.copy_item(&u, id, b.parent_id.as_deref(), None).await.map(|_| ()),
            other => return Err(super::bad(format!("Unknown action “{other}”"))),
        };
        match r {
            Ok(()) => done += 1,
            Err(e) => errors.push(json!({"id": id, "error": ApiError::from(e).1})),
        }
    }
    Ok(Json(json!({"ok": errors.is_empty(), "done": done, "errors": errors})))
}

#[derive(Deserialize)]
pub struct NewFolder {
    parent_id: Option<String>,
    name: String,
}

pub async fn create_folder(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<NewFolder>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"item": drive(&st).create_folder(&u, b.parent_id.as_deref(), &b.name).await?})))
}

pub async fn versions(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"versions": drive(&st).versions(&u, &id).await?})))
}

pub async fn activity(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"activity": drive(&st).activity(&u, &id).await?})))
}

// ---------- Subidas ----------

fn body_stream(body: Body) -> ByteStream {
    Box::pin(body.into_data_stream().map_err(std::io::Error::other))
}

/// Channel to pass a multipart field (which lives borrowed) as a `'static` stream.
fn channel() -> (tokio::sync::mpsc::Sender<std::io::Result<Bytes>>, ByteStream) {
    let (tx, rx) = tokio::sync::mpsc::channel::<std::io::Result<Bytes>>(4);
    let s = futures_util::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|c| (c, rx)) });
    (tx, Box::pin(s))
}

#[derive(Deserialize)]
pub struct UploadQ {
    parent_id: Option<String>,
}

/// `POST /drive/files` (multipart/form-data): one or more files. The folder goes in `?parent_id=` or in a
/// `parent_id` field before the files. The content is stored as a stream, without loading it into memory.
pub async fn upload(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Query(q): Query<UploadQ>,
    req: Request,
) -> ApiResult<Json<Value>> {
    let d = drive(&st);
    let mut parent = q.parent_id.filter(|p| !p.is_empty());
    let mut mp = Multipart::from_request(req, &st).await.map_err(|e| super::bad(format!("Invalid form: {}", e.body_text())))?;
    let mut out = Vec::new();
    while let Some(mut field) = mp.next_field().await.map_err(|e| super::bad(format!("Couldn't read the form: {}", e.body_text())))? {
        let Some(name) = field.file_name().map(str::to_string) else {
            if field.name() == Some("parent_id") {
                let v = field.text().await.map_err(|e| super::bad(e.body_text()))?;
                parent = Some(v).filter(|p| !p.is_empty());
            }
            continue;
        };
        let ct = field.content_type().map(str::to_string);
        let (tx, stream) = channel();
        let pump = async move {
            loop {
                match field.chunk().await {
                    Ok(Some(c)) => {
                        if tx.send(Ok(c)).await.is_err() {
                            break;
                        }
                    }
                    Ok(None) => break,
                    Err(e) => {
                        let _ = tx.send(Err(std::io::Error::other(e.body_text()))).await;
                        break;
                    }
                }
            }
        };
        let (item, ()) = tokio::join!(d.create_file(&u, parent.as_deref(), &name, ct.as_deref(), Kind::File, stream, None), pump);
        out.push(item?);
    }
    if out.is_empty() {
        return Err(super::bad("No file arrived"));
    }
    Ok(Json(json!({"items": out})))
}

#[derive(Deserialize)]
pub struct Base64Upload {
    parent_id: Option<String>,
    name: String,
    mime: Option<String>,
    /// Content in base64.
    data: String,
}

/// `POST /drive/files/base64` {parent_id?, name, mime?, data}: for MCP and scripts (max. 10 MB).
pub async fn upload_base64(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<Base64Upload>) -> ApiResult<Json<Value>> {
    if b.data.len() > MAX_BASE64_BYTES / 3 * 4 + 8 {
        return Err(ApiError(
            StatusCode::PAYLOAD_TOO_LARGE,
            format!("At most {} MB this way; use the regular upload", MAX_BASE64_BYTES / (1024 * 1024)),
        ));
    }
    let data = base64::engine::general_purpose::STANDARD.decode(b.data.trim()).map_err(|_| super::bad("“data” isn't valid base64"))?;
    let len = data.len() as u64;
    let item = drive(&st)
        .create_file(&u, b.parent_id.as_deref(), &b.name, b.mime.as_deref(), Kind::File, crate::blob::once(data), Some(len))
        .await?;
    Ok(Json(json!({"item": item})))
}

#[derive(Deserialize)]
pub struct PutContentQ {
    expected_version: Option<i64>,
}

/// `PUT /drive/items/{id}/content`: new version with the raw body (`Content-Type` = the file's type).
pub async fn put_content(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Query(q): Query<PutContentQ>,
    req: Request,
) -> ApiResult<Json<Value>> {
    let ct = req.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).map(str::to_string);
    let len = req.headers().get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok());
    let item = drive(&st).write_stream(&u, &id, body_stream(req.into_body()), len, ct.as_deref(), q.expected_version).await?;
    Ok(Json(json!({"item": item})))
}

#[derive(Deserialize)]
pub struct StartUpload {
    parent_id: Option<String>,
    name: String,
    size: i64,
    mime: Option<String>,
}

/// `POST /drive/uploads`: starts a resumable upload. Then `PUT /drive/uploads/{id}?offset=N` with each
/// chunk (≤ 64 MB) and `POST /drive/uploads/{id}/complete`. `GET /drive/uploads/{id}` tells how far it's got.
pub async fn upload_start(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<StartUpload>) -> ApiResult<Json<Value>> {
    let up = drive(&st).upload_start(&u, b.parent_id.as_deref(), &b.name, b.size, b.mime.as_deref()).await?;
    Ok(Json(json!({"upload": up, "chunk_size": 8 * 1024 * 1024})))
}

pub async fn upload_status(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"upload": drive(&st).upload_status(&u, &id).await?})))
}

#[derive(Deserialize)]
pub struct ChunkQ {
    offset: i64,
}

pub async fn upload_chunk(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Query(q): Query<ChunkQ>,
    req: Request,
) -> ApiResult<Json<Value>> {
    let up = drive(&st).upload_chunk(&u, &id, q.offset, body_stream(req.into_body())).await?;
    Ok(Json(json!({"upload": up})))
}

pub async fn upload_complete(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"item": drive(&st).upload_complete(&u, &id).await?})))
}

pub async fn upload_cancel(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    drive(&st).upload_cancel(&u, &id).await?;
    Ok(super::ok())
}

// ---------- Downloads and previews ----------

#[derive(Deserialize)]
pub struct ContentQ {
    version: Option<i64>,
    /// `1` = download (attachment); otherwise, preview when the type allows it.
    download: Option<String>,
    /// Inside a folder link: the item to serve.
    item: Option<String>,
}

/// How a type can be shown in the browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Inline {
    /// Image, audio, video: served with its type and CSP `sandbox`.
    Media,
    /// PDF: the browser's viewer doesn't work with `sandbox`; CSP without its own scripts.
    Pdf,
    /// Text and code: always as `text/plain`.
    Text,
    /// HTML/SVG: with its type for the preview, but in `sandbox` without scripts or forms.
    Sandboxed,
    /// Everything else: download only.
    No,
}

fn inline_kind(mime: &str) -> Inline {
    match mime {
        "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/avif" | "image/bmp" | "image/x-icon" => Inline::Media,
        "image/svg+xml" | "text/html" => Inline::Sandboxed,
        "application/pdf" => Inline::Pdf,
        m if m.starts_with("video/") || m.starts_with("audio/") => Inline::Media,
        m if is_text(m) => Inline::Text,
        _ => Inline::No,
    }
}

/// `Range: bytes=a-b` → `Ok(Some((a, b)))`; `Err(())` = not satisfiable. Only one range; if it isn't understood, it's ignored.
fn parse_range(h: Option<&HeaderValue>, size: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some(spec) = h.and_then(|v| v.to_str().ok()).and_then(|v| v.trim().strip_prefix("bytes=")) else { return Ok(None) };
    if spec.contains(',') {
        return Ok(None);
    }
    let Some((a, b)) = spec.split_once('-') else { return Ok(None) };
    let (a, b) = (a.trim(), b.trim());
    let r = if a.is_empty() {
        let n: u64 = b.parse().map_err(|_| ())?;
        if n == 0 || size == 0 {
            return Err(());
        }
        (size.saturating_sub(n), size - 1)
    } else {
        let start: u64 = a.parse().map_err(|_| ())?;
        let end: u64 = if b.is_empty() { size.saturating_sub(1) } else { b.parse::<u64>().map_err(|_| ())?.min(size.saturating_sub(1)) };
        if start >= size || end < start {
            return Err(());
        }
        (start, end)
    };
    Ok(Some(r))
}

fn disposition(kind: &str, name: &str) -> String {
    let encoded: String = name
        .bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect();
    let ascii: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || "-_. ".contains(c) { c } else { '_' }).collect();
    format!("{kind}; filename=\"{ascii}\"; filename*=UTF-8''{encoded}")
}

const CSP_SANDBOX: &str = "sandbox; default-src 'none'; img-src 'self' data:; media-src 'self'; style-src 'unsafe-inline'; form-action 'none'; frame-ancestors 'self'";
const CSP_PDF: &str = "default-src 'none'; object-src 'self'; img-src 'self' data: blob:; style-src 'unsafe-inline'; form-action 'none'; frame-ancestors 'self'";

/// Serves the content with ranges and the security headers. `allow_download = false` (view-only
/// link) only allows previewing viewable types.
async fn serve(d: &Drive, meta: &ContentMeta, headers: &HeaderMap, want_download: bool, allow_download: bool) -> ApiResult<Response> {
    let size = meta.size.max(0) as u64;
    let kind = inline_kind(&meta.mime);
    let inline = !want_download && kind != Inline::No;
    if !allow_download && !inline {
        return Err(ApiError(StatusCode::FORBIDDEN, "The owner has turned off downloads for this file".into()));
    }
    let range = match parse_range(headers.get(header::RANGE), size) {
        Ok(r) => r,
        Err(()) => {
            return Ok(Response::builder()
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(header::CONTENT_RANGE, format!("bytes */{size}"))
                .body(Body::empty())
                .map_err(anyhow::Error::from)?);
        }
    };
    let etag = format!("\"{}\"", meta.sha256);
    if range.is_none() && headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()) == Some(etag.as_str()) {
        return Ok(Response::builder()
            .status(StatusCode::NOT_MODIFIED)
            .header(header::ETAG, &etag)
            .body(Body::empty())
            .map_err(anyhow::Error::from)?);
    }
    let stream = d.open(meta, range).await?;
    let content_type = if inline {
        match kind {
            Inline::Text => "text/plain; charset=utf-8".to_string(),
            _ => meta.mime.clone(),
        }
    } else if inline_kind(&meta.mime) == Inline::No && !meta.mime.is_empty() {
        meta.mime.clone()
    } else {
        "application/octet-stream".to_string()
    };
    let mut b = Response::builder()
        .header(header::CONTENT_TYPE, content_type)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::ETAG, etag)
        .header(header::CACHE_CONTROL, "private, no-cache")
        .header("x-content-type-options", "nosniff")
        .header(header::CONTENT_DISPOSITION, disposition(if inline { "inline" } else { "attachment" }, &meta.item.name))
        .header("content-security-policy", if inline && kind == Inline::Pdf { CSP_PDF } else { CSP_SANDBOX })
        .header("cross-origin-resource-policy", "same-origin");
    b = match range {
        Some((a, z)) => b
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_RANGE, format!("bytes {a}-{z}/{size}"))
            .header(header::CONTENT_LENGTH, z - a + 1),
        None => b.status(StatusCode::OK).header(header::CONTENT_LENGTH, size),
    };
    Ok(b.body(Body::from_stream(stream)).map_err(anyhow::Error::from)?)
}

fn flag(v: &Option<String>) -> bool {
    v.as_deref().is_some_and(|v| v == "1" || v == "true")
}

/// `GET /drive/items/{id}/content?download=1&version=N` (supports `Range`).
pub async fn content(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Query(q): Query<ContentQ>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let d = drive(&st);
    let meta = d.content_meta(&u, &id, q.version).await?;
    let first = parse_range(headers.get(header::RANGE), meta.size.max(0) as u64).ok().flatten().is_none_or(|(a, _)| a == 0);
    if first {
        d.touch_viewed(&u.id, &id).await?;
    }
    serve(&d, &meta, &headers, flag(&q.download), true).await
}

// ---------- Compartir ----------

pub async fn get_shares(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let d = drive(&st);
    let (item, shares, link) = d.shares(&u, &id).await?;
    let can_manage = item.role.is_some_and(|r| r >= Role::Editor);
    let url = link.as_ref().map(|l| format!("{}/d/{}", st.cfg.base_url.trim_end_matches('/'), l.token));
    let avatars = crate::avatars::Lookup::load(&st.db).await?;
    let mut owner = json!({"name": item.owner_name, "email": item.owner_email});
    super::avatars::decorate(&avatars, &mut owner, "email", false);
    let mut shares = if can_manage { json!(shares) } else { json!([]) };
    super::avatars::decorate(&avatars, &mut shares, "email", false);
    Ok(Json(json!({
        "item": item,
        "owner": owner,
        "shares": shares,
        "link": if can_manage { json!(link) } else { Value::Null },
        "link_url": if can_manage { json!(url) } else { Value::Null },
        "can_manage": can_manage,
    })))
}

#[derive(Deserialize)]
pub struct ShareBody {
    email: String,
    role: String,
}

pub async fn add_share(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Json(b): Json<ShareBody>,
) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"share": drive(&st).share(&u, &id, &b.email, &b.role).await?})))
}

#[derive(Deserialize)]
pub struct ShareRole {
    role: String,
}

pub async fn update_share(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((id, sid)): Path<(String, String)>,
    Json(b): Json<ShareRole>,
) -> ApiResult<Json<Value>> {
    drive(&st).update_share(&u, &id, &sid, &b.role).await?;
    Ok(super::ok())
}

pub async fn delete_share(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((id, sid)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    drive(&st).unshare(&u, &id, &sid).await?;
    Ok(super::ok())
}

/// `PUT /drive/items/{id}/link` {audience: off|org|anyone, role?, password? ("" removes it), expires_at? (null removes it), allow_download?}
pub async fn put_link(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Json(b): Json<LinkInput>,
) -> ApiResult<Json<Value>> {
    let link = drive(&st).set_link(&u, &id, &b).await?;
    let url = format!("{}/d/{}", st.cfg.base_url.trim_end_matches('/'), link.token);
    Ok(Json(json!({"link": link, "link_url": url})))
}

// ---------- Mail integration ----------

/// `POST /drive/items/{id}/mail-upload`: copies the file as an attachment for Compose (`compose_uploads`).
pub async fn to_mail_upload(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let d = drive(&st);
    let meta = d.content_meta(&u, &id, None).await?;
    let max = st.cfg.max_message_bytes;
    if meta.size as usize > max {
        return Err(ApiError(
            StatusCode::PAYLOAD_TOO_LARGE,
            format!("Exceeds the maximum of {} MB per message: insert a link instead", max / (1024 * 1024)),
        ));
    }
    let data = d.read_all(&meta, max).await?;
    let key = st.ing.blobs.put(&data).await?;
    let upl = util::new_id("upl");
    let now = util::now();
    let filename: String = util::truncate_chars(meta.item.name.trim_start_matches('.'), 200);
    let ct = if meta.item.kind().is_native() { "application/json".to_string() } else { meta.mime.clone() };
    sqlx::query(
        "INSERT INTO compose_uploads (id, user_id, filename, content_type, size, blob_key, created_at) VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(&upl)
    .bind(&u.id)
    .bind(&filename)
    .bind(&ct)
    .bind(data.len() as i64)
    .bind(&key)
    .bind(now)
    .execute(&st.db)
    .await?;
    Ok(Json(json!({"upload": {"id": upl, "filename": filename, "content_type": ct, "size": data.len(), "created_at": now}})))
}

#[derive(Deserialize)]
pub struct FromMail {
    message_id: String,
    index: usize,
    parent_id: Option<String>,
}

/// `POST /drive/from-mail` {message_id, index, parent_id?}: saves an attachment from a received email to Drive.
pub async fn from_mail(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<FromMail>) -> ApiResult<Json<Value>> {
    let key: Option<String> = sqlx::query_scalar("SELECT blob_key FROM messages WHERE id = $1 AND mailbox_id = $2")
        .bind(&b.message_id)
        .bind(&u.mailbox_id)
        .fetch_optional(&st.db)
        .await?;
    let key = key.ok_or_else(|| super::not_found("Message not found"))?;
    let raw = st.ing.blobs.get(&key).await?;
    let msg = MessageParser::default().parse(&raw).ok_or_else(|| super::not_found("Attachment not found"))?;
    let part = msg.attachments().nth(b.index).ok_or_else(|| super::not_found("Attachment not found"))?;
    let ct = part.content_type().map(|c| format!("{}/{}", c.ctype(), c.subtype().unwrap_or("octet-stream")));
    let name = part.attachment_name().map(str::to_string).unwrap_or_else(|| format!("adjunto-{}", b.index + 1));
    let data = part.contents().to_vec();
    let len = data.len() as u64;
    let item =
        drive(&st).create_file(&u, b.parent_id.as_deref(), &name, ct.as_deref(), Kind::File, crate::blob::once(data), Some(len)).await?;
    Ok(Json(json!({"item": item})))
}

// ---------- Public links ----------

fn proof_cookie(token: &str) -> String {
    format!("odl_{}", &token[..token.len().min(16)])
}

/// Error response for a link, with `code` so the page knows what to ask for.
fn public_error(e: DriveError) -> Response {
    let (status, code) = match &e {
        DriveError::NeedLogin => (StatusCode::UNAUTHORIZED, "need_login"),
        DriveError::NeedPassword => (StatusCode::UNAUTHORIZED, "need_password"),
        DriveError::NotFound => (StatusCode::NOT_FOUND, "not_found"),
        DriveError::Forbidden(_) => (StatusCode::FORBIDDEN, "forbidden"),
        _ => return ApiError::from(e).into_response(),
    };
    let msg = match &e {
        DriveError::NotFound => "This link doesn't exist, has expired or has been turned off".to_string(),
        other => other.to_string(),
    };
    (status, Json(json!({"error": msg, "code": code}))).into_response()
}

async fn resolve_public(
    st: &AppState,
    token: &str,
    user: Option<&crate::users::User>,
    jar: &CookieJar,
) -> Result<(Drive, PublicAccess), Response> {
    let d = drive(st);
    let proof = jar.get(&proof_cookie(token)).map(|c| c.value().to_string());
    match d.public_access(token, user, proof.as_deref()).await {
        Ok(a) => Ok((d, a)),
        Err(e) => Err(public_error(e)),
    }
}

#[derive(Deserialize)]
pub struct PublicQ {
    item: Option<String>,
}

/// `GET /drive/public/{token}?item=<id>`: metadata of what's linked (and its contents if it's a folder).
pub async fn public_get(
    State(st): State<AppState>,
    MaybeUser(user): MaybeUser,
    jar: CookieJar,
    Path(token): Path<String>,
    Query(q): Query<PublicQ>,
) -> Response {
    let (d, access) = match resolve_public(&st, &token, user.as_ref(), &jar).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let res: Result<Value, DriveError> = async {
        let item = d.public_item(&access, q.item.as_deref()).await?;
        let children = d.public_children(&access, &item).await?;
        let path = d.public_path(&access, &item).await?;
        let pub_item =
            |i: &Item| json!({"id": i.id, "kind": i.kind, "name": i.name, "mime": i.mime, "size": i.size, "updated_at": i.updated_at});
        Ok(json!({
            "item": pub_item(&item),
            "root": pub_item(&access.item),
            "owner": {"name": access.item.owner_name},
            "children": children.iter().map(pub_item).collect::<Vec<_>>(),
            "path": path,
            "allow_download": access.link.allow_download,
            "role": access.link.role,
            "audience": access.link.audience,
            "signed_in": user.is_some(),
        }))
    }
    .await;
    match res {
        Ok(v) => Json(v).into_response(),
        Err(e) => public_error(e),
    }
}

pub async fn public_content(
    State(st): State<AppState>,
    MaybeUser(user): MaybeUser,
    jar: CookieJar,
    Path(token): Path<String>,
    Query(q): Query<ContentQ>,
    headers: HeaderMap,
) -> Response {
    let (d, access) = match resolve_public(&st, &token, user.as_ref(), &jar).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let res: ApiResult<Response> = async {
        let item = d.public_item(&access, q.item.as_deref()).await?;
        let meta = d.content_of(item, None).await?;
        serve(&d, &meta, &headers, flag(&q.download), access.link.allow_download).await
    }
    .await;
    res.unwrap_or_else(|e| e.into_response())
}

#[derive(Deserialize)]
pub struct Unlock {
    password: String,
}

/// `POST /drive/public/{token}/unlock` {password}: sets a cookie (only for this link) that proves the password.
pub async fn public_unlock(State(st): State<AppState>, jar: CookieJar, Path(token): Path<String>, Json(b): Json<Unlock>) -> Response {
    // Brake on password guessing: half a second per attempt on top of the Argon2 cost.
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    match drive(&st).public_unlock(&token, &b.password).await {
        Ok(proof) => {
            let c = Cookie::build((proof_cookie(&token), proof))
                .path("/api/drive/public/")
                .http_only(true)
                .same_site(SameSite::Lax)
                .secure(st.cfg.secure_cookies)
                .max_age(time::Duration::days(1))
                .build();
            (jar.add(c), super::ok()).into_response()
        }
        Err(e) => public_error(e),
    }
}

// ---------- Admin ----------

fn settings_json(s: &DriveSettings) -> Value {
    json!({
        "backend": s.backend,
        "s3": s.s3.as_ref().map(|c| json!({
            "endpoint": c.endpoint, "region": c.region, "bucket": c.bucket, "access_key": c.access_key,
            "prefix": c.prefix, "path_style": c.path_style, "has_secret": !c.secret_key.is_empty(),
        })),
        "default_quota_bytes": s.default_quota_bytes,
        "max_versions": s.max_versions,
        "dedupe": s.dedupe,
    })
}

pub async fn admin_get_storage(State(st): State<AppState>, AdminUser(_a): AdminUser) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"settings": settings_json(&storage::load(&st.db).await?)})))
}

#[derive(Deserialize)]
pub struct S3Input {
    #[serde(default)]
    endpoint: String,
    #[serde(default)]
    region: String,
    bucket: String,
    access_key: String,
    /// Empty or absent = keep the saved one.
    #[serde(default)]
    secret_key: Option<String>,
    #[serde(default)]
    prefix: String,
    #[serde(default = "yes")]
    path_style: bool,
}

fn yes() -> bool {
    true
}

impl S3Input {
    fn into_config(self, current: Option<&S3Config>) -> S3Config {
        let secret = self.secret_key.filter(|s| !s.is_empty()).or_else(|| current.map(|c| c.secret_key.clone())).unwrap_or_default();
        S3Config {
            endpoint: self.endpoint.trim().to_string(),
            region: self.region.trim().to_string(),
            bucket: self.bucket.trim().to_string(),
            access_key: self.access_key.trim().to_string(),
            secret_key: secret,
            prefix: self.prefix.trim().to_string(),
            path_style: self.path_style,
        }
    }
}

/// Partial update: whatever isn't sent is kept. `default_quota_bytes: null` = no limit.
#[derive(Deserialize)]
pub struct StorageInput {
    backend: Option<Backend>,
    s3: Option<S3Input>,
    #[serde(default, deserialize_with = "util::double_option")]
    default_quota_bytes: Option<Option<i64>>,
    max_versions: Option<i64>,
    dedupe: Option<bool>,
}

pub async fn admin_put_storage(
    State(st): State<AppState>,
    AdminUser(_a): AdminUser,
    Json(b): Json<StorageInput>,
) -> ApiResult<Json<Value>> {
    let mut s = storage::load(&st.db).await?;
    if let Some(i) = b.s3 {
        let cfg = i.into_config(s.s3.as_ref());
        cfg.validate().map_err(super::bad)?;
        s.s3 = Some(cfg);
    }
    let backend = b.backend.unwrap_or(s.backend);
    if backend == Backend::S3 && s.s3.is_none() {
        return Err(super::bad("Set up the S3 connection before using it"));
    }
    s.backend = backend;
    if let Some(q) = b.default_quota_bytes {
        if q.is_some_and(|q| q < 0) {
            return Err(super::bad("The quota can't be negative"));
        }
        s.default_quota_bytes = q;
    }
    if let Some(v) = b.max_versions {
        if !(1..=100).contains(&v) {
            return Err(super::bad("Versions to keep: between 1 and 100"));
        }
        s.max_versions = v;
    }
    if let Some(d) = b.dedupe {
        s.dedupe = d;
    }
    storage::save(&st.db, &s).await?;
    Ok(Json(json!({"settings": settings_json(&s)})))
}

/// `POST /admin/drive/storage/test` {s3}: writes, reads and deletes a test object (without saving anything).
pub async fn admin_test_storage(State(st): State<AppState>, AdminUser(_a): AdminUser, Json(b): Json<Value>) -> ApiResult<Json<Value>> {
    let current = storage::load(&st.db).await?;
    let input: S3Input = match b.get("s3") {
        Some(v) if !v.is_null() => serde_json::from_value(v.clone()).map_err(|e| super::bad(format!("Invalid connection details: {e}")))?,
        _ => match current.s3.clone() {
            Some(c) => S3Input {
                endpoint: c.endpoint,
                region: c.region,
                bucket: c.bucket,
                access_key: c.access_key,
                secret_key: None,
                prefix: c.prefix,
                path_style: c.path_style,
            },
            None => return Err(super::bad("There's no S3 connection to test")),
        },
    };
    let cfg = input.into_config(current.s3.as_ref());
    match S3BlobStore::new(cfg).test().await {
        Ok(()) => Ok(Json(json!({"ok": true}))),
        Err(e) => Ok(Json(json!({"ok": false, "error": e}))),
    }
}

pub async fn admin_usage(State(st): State<AppState>, AdminUser(_a): AdminUser) -> ApiResult<Json<Value>> {
    let rows: Vec<(String, String, String, i64, i64, Option<i64>, bool)> = sqlx::query_as(
        "SELECT u.id, u.email, u.name,
            COALESCE((SELECT SUM(v.size)::bigint FROM drive_versions v JOIN drive_items i ON i.id = v.item_id WHERE i.owner_user_id = u.id), 0),
            (SELECT COUNT(*) FROM drive_items i WHERE i.owner_user_id = u.id AND i.kind <> 'folder'),
            q.quota_bytes, q.user_id IS NOT NULL
         FROM users u LEFT JOIN drive_quotas q ON q.user_id = u.id ORDER BY 4 DESC, u.email",
    )
    .fetch_all(&st.db)
    .await?;
    let s = storage::load(&st.db).await?;
    let total: i64 = rows.iter().map(|r| r.3).sum();
    let users: Vec<Value> = rows
        .into_iter()
        .map(|(id, email, name, used, files, quota, custom)| {
            json!({"id": id, "email": email, "name": name, "used": used, "files": files, "custom_quota": custom, "quota": if custom { quota } else { s.default_quota_bytes }})
        })
        .collect();
    let stored: i64 = sqlx::query_scalar("SELECT COALESCE(SUM(size)::bigint, 0) FROM drive_blobs").fetch_one(&st.db).await?;
    Ok(Json(json!({"users": users, "total": total, "stored": stored, "default_quota_bytes": s.default_quota_bytes})))
}

/// A user's quota. Whatever isn't sent is kept: `{}` changes nothing.
#[derive(Deserialize)]
pub struct QuotaBody {
    /// Own quota in bytes; `null` = no limit.
    #[serde(default, deserialize_with = "util::double_option")]
    quota_bytes: Option<Option<i64>>,
    /// `true` = remove the own quota and go back to the default quota.
    #[serde(default)]
    default: bool,
}

pub async fn admin_put_quota(
    State(st): State<AppState>,
    AdminUser(_a): AdminUser,
    Path(user_id): Path<String>,
    Json(b): Json<QuotaBody>,
) -> ApiResult<Json<Value>> {
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE id = $1)").bind(&user_id).fetch_one(&st.db).await?;
    if !exists {
        return Err(super::not_found("User not found"));
    }
    match (b.default, b.quota_bytes) {
        (true, Some(_)) => return Err(super::bad("Send “default: true” or “quota_bytes”, not both")),
        (true, None) => {
            sqlx::query("DELETE FROM drive_quotas WHERE user_id = $1").bind(&user_id).execute(&st.db).await?;
        }
        (false, Some(q)) => {
            if q.is_some_and(|q| q < 0) {
                return Err(super::bad("The quota can't be negative"));
            }
            sqlx::query("INSERT INTO drive_quotas (user_id, quota_bytes) VALUES ($1, $2) ON CONFLICT(user_id) DO UPDATE SET quota_bytes = excluded.quota_bytes")
                .bind(&user_id)
                .bind(q)
                .execute(&st.db)
                .await?;
        }
        (false, None) => {}
    }
    Ok(super::ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        let h = |s: &str| HeaderValue::from_str(s).unwrap();
        assert_eq!(parse_range(None, 10), Ok(None));
        assert_eq!(parse_range(Some(&h("bytes=0-3")), 10), Ok(Some((0, 3))));
        assert_eq!(parse_range(Some(&h("bytes=5-")), 10), Ok(Some((5, 9))));
        assert_eq!(parse_range(Some(&h("bytes=-4")), 10), Ok(Some((6, 9))));
        assert_eq!(parse_range(Some(&h("bytes=8-100")), 10), Ok(Some((8, 9))));
        assert_eq!(parse_range(Some(&h("bytes=10-")), 10), Err(()));
        assert_eq!(parse_range(Some(&h("bytes=0-1,3-4")), 10), Ok(None));
        assert_eq!(inline_kind("text/html"), Inline::Sandboxed);
        assert_eq!(inline_kind("application/zip"), Inline::No);
        assert_eq!(inline_kind("text/x-code"), Inline::Text);
        assert!(disposition("attachment", "a\"b.txt").contains("filename=\"a_b.txt\""));
    }
}
