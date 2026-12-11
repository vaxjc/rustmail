//! HTTP API of the editors' shared layer (`/api/office/...`) and the collaboration WebSocket
//! (`/api/office/{item_id}/ws`). See `docs/office-internals.md`.

use super::{Hub, comments, docmd, path_for, sync};
use crate::{
    api::{ApiError, ApiResult, AppState, CurrentUser, bad},
    apikeys::KeyAuth,
    drive::{Drive, Kind, Role},
    send::{self, SendRequest},
    users::{self, User},
    util,
};
use axum::{
    Json, Router,
    extract::{
        DefaultBodyLimit, Extension, Path, Query, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::StatusCode,
    response::Response,
    routing::{get, patch, post},
};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tokio::sync::broadcast::error::RecvError;

fn drive(st: &AppState) -> Drive {
    Drive::new(st.db.clone(), st.ing.blobs.clone())
}

/// `/api/office` routes (mounted with `.merge(crate::office::http::routes(&state))`).
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/office/items", post(create).layer(DefaultBodyLimit::max(30 * 1024 * 1024)))
        .route("/office/previews", get(previews))
        .route("/office/items/{id}/info", get(info))
        .route("/office/items/{id}/flush", post(flush))
        .route("/office/items/{id}/restore", post(restore))
        .route("/office/items/{id}/versions", get(versions))
        .route("/office/items/{id}/versions/name", post(name_version))
        .route("/office/items/{id}/comments", get(list_comments).post(create_comment))
        .route("/office/items/{id}/comments/{cid}", patch(update_comment).delete(delete_comment))
        .route("/office/items/{id}/doc", get(doc_export))
        .route("/office/items/{id}/doc/append", post(doc_append))
        .route("/office/items/{id}/doc/replace", post(doc_replace))
        .route("/office/{id}/ws", get(socket))
}

fn parse_kind(s: &str) -> ApiResult<Kind> {
    match Kind::parse(s) {
        Some(k) if k.is_native() => Ok(k),
        _ => Err(bad("\"kind\" must be doc, sheet or slides")),
    }
}

// ---------- Create and metadata ----------

#[derive(Deserialize)]
pub struct CreateBody {
    kind: String,
    #[serde(default)]
    name: String,
    parent_id: Option<String>,
    /// Initial Yjs state (v1 update in base64), e.g. a template or an imported .docx.
    ydoc: Option<String>,
    /// Documents only: initial content in Markdown (or `text` in plain text).
    markdown: Option<String>,
    text: Option<String>,
    /// Preview text (spreadsheets and presentations).
    preview: Option<String>,
}

/// `POST /office/items`: creates a document, spreadsheet or presentation (at the root or in a folder where you're an editor).
pub async fn create(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<CreateBody>) -> ApiResult<Json<Value>> {
    let kind = parse_kind(&b.kind)?;
    let name = if b.name.trim().is_empty() {
        match kind {
            Kind::Doc => "Untitled document",
            Kind::Sheet => "Untitled spreadsheet",
            _ => "Untitled presentation",
        }
        .to_string()
    } else {
        b.name.trim().to_string()
    };
    let d = drive(&st);
    let initial = match &b.ydoc {
        Some(s) => Some(super::unb64(s).ok_or_else(|| bad("\"ydoc\" isn't valid base64"))?),
        None => None,
    };
    if kind != Kind::Doc && (b.markdown.is_some() || b.text.is_some()) {
        return Err(bad("\"markdown\" and \"text\" only apply to documents"));
    }
    let blocks = match (&b.markdown, &b.text) {
        (Some(md), _) => Some(docmd::parse_markdown(md)),
        (None, Some(t)) => Some(docmd::parse_text(t)),
        _ => None,
    };
    let item = Hub::create_with(
        &d,
        &u,
        b.parent_id.as_deref().filter(|p| !p.is_empty() && *p != "root"),
        kind,
        &name,
        |doc| {
            if let Some(i) = &initial {
                super::apply_update(doc, i)?;
            }
            if let Some(bl) = &blocks {
                docmd::append_blocks(doc, bl);
            }
            Ok(())
        },
        b.preview.as_deref(),
    )
    .await?;
    let url = format!("/{}/{}", path_for(kind), item.id);
    Ok(Json(json!({"item": item, "url": url})))
}

/// `GET /office/items/{id}/info`: the item, the role, who's in it and the in-memory version.
pub async fn info(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let d = drive(&st);
    let item = d.access(&u, &id, Role::Viewer).await?;
    if !item.kind().is_native() {
        return Err(bad("Not a RustMail document"));
    }
    let path = d.path(&u, &item).await?;
    let room = st.office.get(&id).await;
    let mut present = json!(room.as_ref().map(|r| r.present()).unwrap_or_default());
    crate::api::avatars::decorate(&crate::avatars::Lookup::load(&st.db).await?, &mut present, "id", true);
    d.touch_viewed(&u.id, &id).await?;
    Ok(Json(json!({"item": item, "path": path, "present": present, "url": format!("/{}/{}", path_for(item.kind()), item.id)})))
}

#[derive(Deserialize)]
pub struct IdsQ {
    #[serde(default)]
    ids: String,
}

/// `GET /office/previews?ids=a,b`: preview text of several documents (Drive thumbnails).
pub async fn previews(State(st): State<AppState>, CurrentUser(u): CurrentUser, Query(q): Query<IdsQ>) -> ApiResult<Json<Value>> {
    let d = drive(&st);
    let mut out = serde_json::Map::new();
    for id in q.ids.split(',').map(str::trim).filter(|s| !s.is_empty()).take(60) {
        let Ok(item) = d.access(&u, id, Role::Viewer).await else { continue };
        if !item.kind().is_native() || item.size > 4 * 1024 * 1024 {
            continue;
        }
        if let Ok(doc) = d.read_document(&u, id).await {
            let text = doc.content["text"].as_str().unwrap_or_default();
            out.insert(id.to_string(), json!(super::clip(text, 400)));
        }
    }
    Ok(Json(json!({"previews": out})))
}

// ---------- Versions ----------

/// `POST /office/items/{id}/flush`: saves what's pending now (editor). Returns the current version.
pub async fn flush(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let d = drive(&st);
    d.access(&u, &id, Role::Editor).await?;
    st.office.flush(&id).await?;
    let item = d.access(&u, &id, Role::Viewer).await?;
    Ok(Json(json!({"version": item.version, "item": item})))
}

pub async fn versions(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let d = drive(&st);
    let item = d.access(&u, &id, Role::Viewer).await?;
    let list = d.versions(&u, &id).await?;
    let names: Vec<(i64, String)> =
        sqlx::query_as("SELECT version, name FROM office_version_names WHERE item_id = $1").bind(&id).fetch_all(&st.db).await?;
    let pending = st.office.get(&id).await.is_some_and(|r| r.dirty());
    let versions: Vec<Value> = list
        .iter()
        .map(|v| {
            let mut j = serde_json::to_value(v).unwrap_or_default();
            j["name"] = json!(names.iter().find(|(n, _)| *n == v.version).map(|(_, s)| s.clone()));
            j["current"] = json!(v.version == item.version);
            j
        })
        .collect();
    Ok(Json(json!({"versions": versions, "current": item.version, "pending": pending})))
}

#[derive(Deserialize)]
pub struct NameBody {
    version: Option<i64>,
    #[serde(default)]
    name: String,
}

/// `POST /office/items/{id}/versions/name`: names a version (without `version`: saves and names the current one).
pub async fn name_version(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Json(b): Json<NameBody>,
) -> ApiResult<Json<Value>> {
    let d = drive(&st);
    d.access(&u, &id, Role::Editor).await?;
    let version = match b.version {
        Some(v) => v,
        None => {
            st.office.flush(&id).await?;
            d.access(&u, &id, Role::Viewer).await?.version
        }
    };
    if !d.versions(&u, &id).await?.iter().any(|v| v.version == version) {
        return Err(ApiError(StatusCode::NOT_FOUND, "That version no longer exists".into()));
    }
    let name = b.name.trim();
    if name.chars().count() > 120 {
        return Err(bad("The name is too long"));
    }
    if name.is_empty() {
        sqlx::query("DELETE FROM office_version_names WHERE item_id = $1 AND version = $2").bind(&id).bind(version).execute(&st.db).await?;
    } else {
        sqlx::query("INSERT INTO office_version_names (item_id, version, name, user_id, created_at) VALUES ($1, $2, $3, $4, $5) ON CONFLICT(item_id, version) DO UPDATE SET name = excluded.name, user_id = excluded.user_id")
            .bind(&id)
            .bind(version)
            .bind(name)
            .bind(&u.id)
            .bind(util::now())
            .execute(&st.db)
            .await?;
    }
    Ok(Json(json!({"ok": true, "version": version})))
}

#[derive(Deserialize)]
pub struct RestoreBody {
    version: i64,
}

/// `POST /office/items/{id}/restore`: restores a version (editor) as a new version; anyone who has it open reloads.
pub async fn restore(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Json(b): Json<RestoreBody>,
) -> ApiResult<Json<Value>> {
    let item = st.office.restore(&drive(&st), &u, &id, b.version).await?;
    Ok(Json(json!({"item": item, "version": item.version})))
}

// ---------- Comments ----------

pub async fn list_comments(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let list = comments::list(&drive(&st), &u, &id).await?;
    Ok(Json(json!({"comments": list})))
}

#[derive(Deserialize)]
pub struct NewComment {
    body: String,
    #[serde(default)]
    anchor: String,
    #[serde(default)]
    quote: String,
    parent_id: Option<String>,
}

/// Emails anyone mentioned with `@address` who has access to the document. With `send = false`
/// it only works out who doesn't have access (comments made with an API key: no email is sent).
async fn notify_mentions(
    st: &AppState,
    d: &Drive,
    author: &User,
    item_id: &str,
    c: &comments::Comment,
    send: bool,
) -> anyhow::Result<(Vec<String>, Vec<String>)> {
    let mut notified = Vec::new();
    let mut without = Vec::new();
    let item = d.access(author, item_id, Role::Viewer).await?;
    for email in comments::mentions(&c.body) {
        let Some(target) = users::user_by_email(&st.db, &email).await? else {
            without.push(email);
            continue;
        };
        if target.id == author.id {
            continue;
        }
        if d.role_of(&target.id, item_id).await?.is_none() {
            without.push(email);
            continue;
        }
        if !send {
            continue;
        }
        let link = format!("{}/{}/{}?comment={}", st.cfg.base_url.trim_end_matches('/'), path_for(item.kind()), item_id, c.id);
        let who = if author.name.is_empty() { author.email.clone() } else { author.name.clone() };
        let quote = if c.quote.is_empty() { String::new() } else { format!("\"{}\"\n\n", c.quote) };
        let req = SendRequest {
            to: vec![target.email.clone()],
            subject: format!("{who} mentioned you in \"{}\"", item.name),
            text: format!("{who} mentioned you in a comment on \"{}\":\n\n{quote}{}\n\nOpen: {link}\n", item.name, c.body),
            ..Default::default()
        };
        match send::send_message(&st.ing, &st.queue, author, req).await {
            Ok(_) => notified.push(email),
            Err(e) => tracing::warn!(error = %e, "could not send a mention notice"),
        }
    }
    Ok((notified, without))
}

/// Creates a comment. `@address` mentions send an email notice on the author's behalf only with a
/// web session: with an API key the comment is saved anyway, but no email is sent
/// (`mention_emails: "skipped"`), so an automation or a stolen key can't send mail
/// on the user's behalf through comments.
pub async fn create_comment(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    key: Option<Extension<KeyAuth>>,
    Path(id): Path<String>,
    Json(b): Json<NewComment>,
) -> ApiResult<Json<Value>> {
    let d = drive(&st);
    let c = comments::create(&d, &u, &id, &b.body, &b.anchor, &b.quote, b.parent_id.as_deref()).await?;
    let send = key.is_none();
    let (notified, without) = notify_mentions(&st, &d, &u, &id, &c, send).await.unwrap_or_else(|e| {
        tracing::warn!(error = %e, "menciones");
        (vec![], vec![])
    });
    st.office.notify(&id, &json!({"t": "comments"})).await;
    Ok(Json(json!({
        "comment": c,
        "notified": notified,
        "mentioned_without_access": without,
        "mention_emails": if send { "sent" } else { "skipped" },
    })))
}

#[derive(Deserialize)]
pub struct PatchComment {
    body: Option<String>,
    resolved: Option<bool>,
    anchor: Option<String>,
}

pub async fn update_comment(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((id, cid)): Path<(String, String)>,
    Json(b): Json<PatchComment>,
) -> ApiResult<Json<Value>> {
    let c = comments::update(&drive(&st), &u, &id, &cid, b.body.as_deref(), b.resolved, b.anchor.as_deref()).await?;
    st.office.notify(&id, &json!({"t": "comments"})).await;
    Ok(Json(json!({"comment": c})))
}

pub async fn delete_comment(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((id, cid)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    comments::delete(&drive(&st), &u, &id, &cid).await?;
    st.office.notify(&id, &json!({"t": "comments"})).await;
    Ok(crate::api::ok())
}

// ---------- Documents: Markdown and text (MCP, assistant) ----------

#[derive(Deserialize)]
pub struct ExportQ {
    format: Option<String>,
}

fn only_docs(kind: Kind) -> ApiResult<()> {
    if kind == Kind::Doc { Ok(()) } else { Err(bad("This only applies to documents")) }
}

/// `GET /office/items/{id}/doc?format=markdown|text`.
pub async fn doc_export(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Query(q): Query<ExportQ>,
) -> ApiResult<Json<Value>> {
    let text = matches!(q.format.as_deref(), Some("text" | "txt"));
    let (item, content) =
        st.office.read(&drive(&st), &u, &id, |doc| if text { docmd::to_text(doc) } else { docmd::to_markdown(doc) }).await?;
    only_docs(item.kind())?;
    Ok(Json(json!({"item": item, "format": if text { "text" } else { "markdown" }, "content": content})))
}

#[derive(Deserialize)]
pub struct AppendBody {
    markdown: Option<String>,
    text: Option<String>,
}

pub async fn doc_append(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Json(b): Json<AppendBody>,
) -> ApiResult<Json<Value>> {
    let d = drive(&st);
    only_docs(d.access(&u, &id, Role::Viewer).await?.kind())?;
    let blocks = match (&b.markdown, &b.text) {
        (Some(md), _) if !md.trim().is_empty() => docmd::parse_markdown(md),
        (_, Some(t)) if !t.is_empty() => docmd::parse_text(t),
        _ => return Err(bad("Specify \"markdown\" or \"text\"")),
    };
    let n = blocks.len();
    st.office.edit(&d, &u, &id, |doc| docmd::append_blocks(doc, &blocks)).await?;
    let item = d.access(&u, &id, Role::Viewer).await?;
    Ok(Json(json!({"ok": true, "blocks": n, "version": item.version})))
}

#[derive(Deserialize)]
pub struct ReplaceBody {
    find: String,
    #[serde(default)]
    replace: String,
    #[serde(default)]
    match_case: bool,
}

pub async fn doc_replace(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Json(b): Json<ReplaceBody>,
) -> ApiResult<Json<Value>> {
    if b.find.is_empty() {
        return Err(bad("Specify the text to find (\"find\")"));
    }
    let d = drive(&st);
    only_docs(d.access(&u, &id, Role::Viewer).await?.kind())?;
    let n = st.office.edit(&d, &u, &id, |doc| docmd::replace_text(doc, &b.find, &b.replace, b.match_case)).await?;
    let item = d.access(&u, &id, Role::Viewer).await?;
    Ok(Json(json!({"ok": true, "replaced": n, "version": item.version})))
}

// ---------- WebSocket ----------

#[derive(Deserialize)]
pub struct WsQ {
    /// Epoch the client has (empty the first time). If it doesn't match, it must discard its copy.
    #[serde(default)]
    epoch: String,
}

/// `GET /office/{id}/ws`: real-time collaboration (y-sync + awareness). Web session only.
pub async fn socket(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    key: Option<Extension<KeyAuth>>,
    Path(id): Path<String>,
    Query(q): Query<WsQ>,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    if key.is_some() {
        return Err(ApiError(StatusCode::FORBIDDEN, "Real-time editing is only available from the web app".into()));
    }
    let d = drive(&st);
    let item = d.access(&u, &id, Role::Viewer).await?;
    if !item.kind().is_native() {
        return Err(bad("Not a RustMail document"));
    }
    let role = item.role.unwrap_or(Role::Viewer);
    let hub = st.office.clone();
    let room = hub.room(&d, &u, &id).await?;
    Ok(ws.max_message_size(super::MAX_MESSAGE_BYTES).on_upgrade(move |socket| async move {
        run(hub, d, room, u, role, q.epoch, socket).await;
    }))
}

async fn run(hub: Arc<Hub>, d: Drive, room: Arc<super::Room>, u: User, role: Role, client_epoch: String, socket: WebSocket) {
    let (mut sink, mut stream) = socket.split();
    let mut rx = room.tx.subscribe();
    let w = hub.join(&room, &u, role);
    let send = |data: Vec<u8>| Message::Binary(data.into());
    let hello = json!({
        "t": "hello",
        "epoch": w.epoch,
        "version": w.version,
        "role": role.as_str(),
        "user": {"id": u.id, "name": u.name, "email": u.email},
    });
    if !client_epoch.is_empty() && client_epoch != w.epoch {
        // Copy from another epoch (a version was restored while it was away): it should discard it.
        let _ = sink.send(send(sync::control(&json!({"t": "reset", "epoch": w.epoch, "version": w.version})))).await;
        let _ = sink.close().await;
        hub.leave(&room, w.conn).await;
        return;
    }
    let mut ok = sink.send(send(sync::control(&hello))).await.is_ok() && sink.send(send(sync::step1(&w.state_vector))).await.is_ok();
    if ok && !w.awareness.is_empty() {
        ok = sink.send(send(sync::awareness(&w.awareness))).await.is_ok();
    }
    let mut role = role;
    let mut warned = false;
    let mut tick = tokio::time::interval(Duration::from_secs(20));
    tick.tick().await;
    while ok {
        tokio::select! {
            incoming = stream.next() => {
                let data = match incoming {
                    Some(Ok(Message::Binary(b))) => b,
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    _ => continue,
                };
                let msg = match sync::decode(&data) {
                    Ok(m) => m,
                    Err(_) => break,
                };
                match msg {
                    sync::Incoming::SyncStep1(sv) => match room.diff_for(&sv) {
                        Ok(diff) => ok = sink.send(send(sync::step2(&diff))).await.is_ok(),
                        Err(_) => break,
                    },
                    sync::Incoming::SyncStep2(up) | sync::Incoming::Update(up) => {
                        if role >= Role::Editor {
                            if up.len() <= 2 {
                                continue;
                            }
                            match room.apply(w.conn, &u, &up).await {
                                Ok(()) => ok = sink.send(send(sync::control(&json!({"t": "saved", "at": util::now()})))).await.is_ok(),
                                Err(e) => {
                                    tracing::warn!(error = %e, "Yjs change rejected");
                                    break;
                                }
                            }
                        } else if up.len() > 2 && !warned {
                            // Read-only: the change is discarded and the user is told once.
                            warned = true;
                            ok = sink.send(send(sync::permission_denied("You can only view this document"))).await.is_ok();
                        }
                    }
                    sync::Incoming::Awareness(a) => {
                        if room.awareness(w.conn, &u, &a).is_err() {
                            break;
                        }
                    }
                    sync::Incoming::QueryAwareness => {
                        if let Some(a) = room.awareness_all() {
                            ok = sink.send(send(sync::awareness(&a))).await.is_ok();
                        }
                    }
                    sync::Incoming::Control(c) => {
                        let v: Value = serde_json::from_str(&c).unwrap_or_default();
                        match v["t"].as_str() {
                            Some("preview") if role >= Role::Editor => room.set_preview(v["text"].as_str().unwrap_or_default()),
                            // The item's name, star… changed: the others should reload it.
                            Some("meta") => room.notify(&json!({"t": "meta"})),
                            Some("ping") => ok = sink.send(send(sync::control(&json!({"t": "pong"})))).await.is_ok(),
                            _ => {}
                        }
                    }
                    sync::Incoming::Other => {}
                }
            }
            b = rx.recv() => match b {
                Ok(b) => {
                    if b.from != w.conn {
                        ok = sink.send(Message::Binary(b.data.as_ref().clone().into())).await.is_ok();
                    }
                    if b.close {
                        break;
                    }
                }
                // Something was lost: the client reconnects and syncs again.
                Err(RecvError::Lagged(_)) | Err(RecvError::Closed) => break,
            },
            _ = tick.tick() => {
                // Access may change while it's open (unsharing, role change).
                match d.role_of(&u.id, &room.item_id).await {
                    Ok(Some(r)) => {
                        if r != role {
                            role = r;
                            room.set_role(w.conn, r);
                            ok = sink.send(send(sync::control(&json!({"t": "role", "role": r.as_str()})))).await.is_ok();
                        }
                    }
                    Ok(None) => {
                        let _ = sink.send(send(sync::permission_denied("You no longer have access to this document"))).await;
                        break;
                    }
                    Err(_) => {}
                }
            }
        }
    }
    let _ = sink.close().await;
    hub.leave(&room, w.conn).await;
}
