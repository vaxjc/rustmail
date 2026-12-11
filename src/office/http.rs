//! API HTTP de la capa común de los editores (`/api/office/...`) y el WebSocket de colaboración
//! (`/api/office/{item_id}/ws`). Ver `docs/office-internals.md`.

use super::{comments, docmd, path_for, sync, Hub};
use crate::{
    api::{bad, ApiError, ApiResult, AppState, CurrentUser},
    apikeys::KeyAuth,
    drive::{Drive, Kind, Role},
    send::{self, SendRequest},
    users::{self, User},
    util,
};
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        DefaultBodyLimit, Extension, Path, Query, State,
    },
    http::StatusCode,
    response::Response,
    routing::{get, patch, post},
    Json, Router,
};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};
use tokio::sync::broadcast::error::RecvError;

fn drive(st: &AppState) -> Drive {
    Drive::new(st.db.clone(), st.ing.blobs.clone())
}

/// Rutas de `/api/office` (se montan con `.merge(crate::office::http::routes(&state))`).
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
        _ => Err(bad("«kind» debe ser doc, sheet o slides")),
    }
}

// ---------- Crear y metadatos ----------

#[derive(Deserialize)]
pub struct CreateBody {
    kind: String,
    #[serde(default)]
    name: String,
    parent_id: Option<String>,
    /// Estado Yjs inicial (actualización v1 en base64), p. ej. una plantilla o un .docx importado.
    ydoc: Option<String>,
    /// Solo documentos: contenido inicial en Markdown (o `text` en texto plano).
    markdown: Option<String>,
    text: Option<String>,
    /// Texto de vista previa (hojas y presentaciones).
    preview: Option<String>,
}

/// `POST /office/items`: crea un documento, hoja o presentación (en la raíz o en una carpeta donde se sea editor).
pub async fn create(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<CreateBody>) -> ApiResult<Json<Value>> {
    let kind = parse_kind(&b.kind)?;
    let name = if b.name.trim().is_empty() {
        match kind {
            Kind::Doc => "Documento sin título",
            Kind::Sheet => "Hoja de cálculo sin título",
            _ => "Presentación sin título",
        }
        .to_string()
    } else {
        b.name.trim().to_string()
    };
    let d = drive(&st);
    let initial = match &b.ydoc {
        Some(s) => Some(super::unb64(s).ok_or_else(|| bad("«ydoc» no es base64 válido"))?),
        None => None,
    };
    if kind != Kind::Doc && (b.markdown.is_some() || b.text.is_some()) {
        return Err(bad("«markdown» y «text» solo valen para documentos"));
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

/// `GET /office/items/{id}/info`: el elemento, el rol, quién está dentro y la versión en memoria.
pub async fn info(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let d = drive(&st);
    let item = d.access(&u, &id, Role::Viewer).await?;
    if !item.kind().is_native() {
        return Err(bad("No es un documento de RustMail"));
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

/// `GET /office/previews?ids=a,b`: texto de vista previa de varios documentos (miniaturas de Drive).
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

// ---------- Versiones ----------

/// `POST /office/items/{id}/flush`: guarda ya lo pendiente (editor). Devuelve la versión actual.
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
    let names: Vec<(i64, String)> = sqlx::query_as("SELECT version, name FROM office_version_names WHERE item_id = ?").bind(&id).fetch_all(&st.db).await?;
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

/// `POST /office/items/{id}/versions/name`: pone nombre a una versión (sin `version`: guarda y nombra la actual).
pub async fn name_version(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>, Json(b): Json<NameBody>) -> ApiResult<Json<Value>> {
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
        return Err(ApiError(StatusCode::NOT_FOUND, "Esa versión ya no existe".into()));
    }
    let name = b.name.trim();
    if name.chars().count() > 120 {
        return Err(bad("El nombre es demasiado largo"));
    }
    if name.is_empty() {
        sqlx::query("DELETE FROM office_version_names WHERE item_id = ? AND version = ?").bind(&id).bind(version).execute(&st.db).await?;
    } else {
        sqlx::query("INSERT INTO office_version_names (item_id, version, name, user_id, created_at) VALUES (?, ?, ?, ?, ?) ON CONFLICT(item_id, version) DO UPDATE SET name = excluded.name, user_id = excluded.user_id")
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

/// `POST /office/items/{id}/restore`: restaura una versión (editor) como versión nueva; quien lo tenga abierto recarga.
pub async fn restore(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>, Json(b): Json<RestoreBody>) -> ApiResult<Json<Value>> {
    let item = st.office.restore(&drive(&st), &u, &id, b.version).await?;
    Ok(Json(json!({"item": item, "version": item.version})))
}

// ---------- Comentarios ----------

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

/// Avisa por correo a quien se menciona con `@correo` y tiene acceso al documento. Con `send = false`
/// solo calcula quién no tiene acceso (comentarios hechos con clave de API: no se manda correo).
async fn notify_mentions(st: &AppState, d: &Drive, author: &User, item_id: &str, c: &comments::Comment, send: bool) -> anyhow::Result<(Vec<String>, Vec<String>)> {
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
        let quote = if c.quote.is_empty() { String::new() } else { format!("«{}»\n\n", c.quote) };
        let req = SendRequest {
            to: vec![target.email.clone()],
            subject: format!("{who} te ha mencionado en «{}»", item.name),
            text: format!("{who} te ha mencionado en un comentario de «{}»:\n\n{quote}{}\n\nAbrir: {link}\n", item.name, c.body),
            ..Default::default()
        };
        match send::send_message(&st.ing, &st.queue, author, req).await {
            Ok(_) => notified.push(email),
            Err(e) => tracing::warn!(error = %e, "no se pudo avisar de una mención"),
        }
    }
    Ok((notified, without))
}

/// Crea un comentario. Las menciones `@correo` mandan un aviso por correo en nombre del autor solo con
/// sesión web: con una clave de API el comentario se guarda igual, pero no se envía ningún correo
/// (`mention_emails: "skipped"`), para que una automatización o una clave robada no pueda mandar correo
/// en nombre del usuario a través de los comentarios.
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

pub async fn update_comment(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path((id, cid)): Path<(String, String)>, Json(b): Json<PatchComment>) -> ApiResult<Json<Value>> {
    let c = comments::update(&drive(&st), &u, &id, &cid, b.body.as_deref(), b.resolved, b.anchor.as_deref()).await?;
    st.office.notify(&id, &json!({"t": "comments"})).await;
    Ok(Json(json!({"comment": c})))
}

pub async fn delete_comment(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path((id, cid)): Path<(String, String)>) -> ApiResult<Json<Value>> {
    comments::delete(&drive(&st), &u, &id, &cid).await?;
    st.office.notify(&id, &json!({"t": "comments"})).await;
    Ok(crate::api::ok())
}

// ---------- Documentos: Markdown y texto (MCP, asistente) ----------

#[derive(Deserialize)]
pub struct ExportQ {
    format: Option<String>,
}

fn only_docs(kind: Kind) -> ApiResult<()> {
    if kind == Kind::Doc { Ok(()) } else { Err(bad("Esto solo vale para documentos")) }
}

/// `GET /office/items/{id}/doc?format=markdown|text`.
pub async fn doc_export(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>, Query(q): Query<ExportQ>) -> ApiResult<Json<Value>> {
    let text = matches!(q.format.as_deref(), Some("text" | "txt"));
    let (item, content) = st.office.read(&drive(&st), &u, &id, |doc| if text { docmd::to_text(doc) } else { docmd::to_markdown(doc) }).await?;
    only_docs(item.kind())?;
    Ok(Json(json!({"item": item, "format": if text { "text" } else { "markdown" }, "content": content})))
}

#[derive(Deserialize)]
pub struct AppendBody {
    markdown: Option<String>,
    text: Option<String>,
}

pub async fn doc_append(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>, Json(b): Json<AppendBody>) -> ApiResult<Json<Value>> {
    let d = drive(&st);
    only_docs(d.access(&u, &id, Role::Viewer).await?.kind())?;
    let blocks = match (&b.markdown, &b.text) {
        (Some(md), _) if !md.trim().is_empty() => docmd::parse_markdown(md),
        (_, Some(t)) if !t.is_empty() => docmd::parse_text(t),
        _ => return Err(bad("Indica «markdown» o «text»")),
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

pub async fn doc_replace(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>, Json(b): Json<ReplaceBody>) -> ApiResult<Json<Value>> {
    if b.find.is_empty() {
        return Err(bad("Indica el texto que buscar («find»)"));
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
    /// Época que tiene el cliente (vacía la primera vez). Si no coincide, debe descartar su copia.
    #[serde(default)]
    epoch: String,
}

/// `GET /office/{id}/ws`: colaboración en tiempo real (y-sync + awareness). Solo con sesión web.
pub async fn socket(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    key: Option<Extension<KeyAuth>>,
    Path(id): Path<String>,
    Query(q): Query<WsQ>,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    if key.is_some() {
        return Err(ApiError(StatusCode::FORBIDDEN, "La edición en tiempo real solo está disponible desde la web".into()));
    }
    let d = drive(&st);
    let item = d.access(&u, &id, Role::Viewer).await?;
    if !item.kind().is_native() {
        return Err(bad("No es un documento de RustMail"));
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
        // Copia de otra época (se restauró una versión mientras estaba fuera): que la descarte.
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
                                    tracing::warn!(error = %e, "cambio Yjs rechazado");
                                    break;
                                }
                            }
                        } else if up.len() > 2 && !warned {
                            // Solo lectura: el cambio se descarta y se avisa una vez.
                            warned = true;
                            ok = sink.send(send(sync::permission_denied("Solo puedes ver este documento"))).await.is_ok();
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
                            // Cambió el nombre, la estrella… del elemento: que los demás lo recarguen.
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
                // Se perdió algo: el cliente reconecta y vuelve a sincronizar.
                Err(RecvError::Lagged(_)) | Err(RecvError::Closed) => break,
            },
            _ = tick.tick() => {
                // El acceso puede cambiar mientras está abierto (dejar de compartir, cambiar el rol).
                match d.role_of(&u.id, &room.item_id).await {
                    Ok(Some(r)) => {
                        if r != role {
                            role = r;
                            room.set_role(w.conn, r);
                            ok = sink.send(send(sync::control(&json!({"t": "role", "role": r.as_str()})))).await.is_ok();
                        }
                    }
                    Ok(None) => {
                        let _ = sink.send(send(sync::permission_denied("Ya no tienes acceso a este documento"))).await;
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
