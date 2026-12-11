//! Redactar: borradores, adjuntos, firmas, plantillas, remitentes (alias), contactos,
//! envío con «Deshacer» y envío programado. La lógica de envío diferido vive en `crate::compose`.

use super::{bad, conflict, not_found, ok, ApiError, ApiResult, AppState, CurrentUser};
use crate::{
    signature_images as sigimg,
    compose::{self, DraftRow, ScheduledJob, DRAFT_COLUMNS, SCHEDULED_JOB, UNDO_CHOICES},
    send::{self, SendError},
    users::User,
    util,
};
use axum::{
    body::Body,
    extract::{FromRequest, Multipart, Path, Query, Request, State},
    http::{header, StatusCode},
    response::Response,
    Json,
};
use base64::Engine;
use mail_parser::{MessageParser, MimeHeaders};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;

const MAX_SIGNATURES: i64 = 20;
const MAX_TEMPLATES: i64 = 100;
const MAX_SNIPPET_HTML: usize = 20_000;
/// HTML de una firma ya saneado (las de los generadores, con tablas y estilos en línea, ocupan más).
const MAX_SIGNATURE_HTML: usize = 100_000;
/// HTML de una firma tal como llega (puede traer imágenes `data:` que se convierten en imágenes de firma).
const MAX_SIGNATURE_RAW: usize = 6 * 1024 * 1024;
const MAX_TEMPLATE_HTML: usize = 200_000;
const MAX_BODY: usize = 2 * 1024 * 1024;
/// Hasta cuándo se puede programar un envío.
const MAX_SCHEDULE_AHEAD: i64 = 366 * 86400;

fn send_err(e: SendError) -> ApiError {
    super::send_error(e).err
}

fn clean_name(name: &str, what: &str) -> ApiResult<String> {
    let n = util::truncate_chars(name.trim(), 80);
    if n.is_empty() {
        return Err(bad(format!("{what} necesita un nombre")));
    }
    Ok(n)
}

/// HTML de firma o plantilla: saneado y con su versión en texto plano.
fn rich(html: &str, text: Option<&str>, max: usize) -> ApiResult<(String, String)> {
    if html.len() > max {
        return Err(bad("El contenido es demasiado largo"));
    }
    let html = compose::clean_compose_html(html);
    let text = match text.map(str::trim) {
        Some(t) if !t.is_empty() => util::truncate_chars(t, max),
        _ => compose::html_to_text(&html),
    };
    Ok((html, text))
}

// ---------- Preferencias ----------

async fn prefs(st: &AppState, u: &User) -> ApiResult<(i64, Option<String>, Option<String>)> {
    let row: Option<(i64, Option<String>, Option<String>)> =
        sqlx::query_as("SELECT undo_seconds, default_signature_new, default_signature_reply FROM compose_prefs WHERE user_id = ?")
            .bind(&u.id)
            .fetch_optional(&st.db)
            .await?;
    Ok(row.unwrap_or((compose::DEFAULT_UNDO_SECONDS, None, None)))
}

fn prefs_json(p: (i64, Option<String>, Option<String>)) -> Value {
    json!({"undo_seconds": p.0, "default_signature_new": p.1, "default_signature_reply": p.2, "undo_choices": UNDO_CHOICES})
}

pub async fn get_settings(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    Ok(Json(prefs_json(prefs(&st, &u).await?)))
}

/// Campo opcional y anulable: ausente = no cambia; `null` = quitar.
fn sig_field(b: &Value, k: &str) -> ApiResult<Option<Option<String>>> {
    match b.get(k) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(s)) if s.is_empty() => Ok(Some(None)),
        Some(Value::String(s)) => Ok(Some(Some(s.clone()))),
        Some(_) => Err(bad(format!("«{k}» debe ser el id de una firma o null"))),
    }
}

pub async fn put_settings(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<Value>) -> ApiResult<Json<Value>> {
    let (mut undo, mut new_sig, mut reply_sig) = prefs(&st, &u).await?;
    if let Some(v) = b.get("undo_seconds") {
        let n = v.as_i64().ok_or_else(|| bad("«undo_seconds» debe ser un número"))?;
        if !UNDO_CHOICES.contains(&n) {
            return Err(bad("El tiempo para deshacer debe ser 0, 5, 10, 20 o 30 segundos"));
        }
        undo = n;
    }
    for (k, slot) in [("default_signature_new", &mut new_sig), ("default_signature_reply", &mut reply_sig)] {
        if let Some(v) = sig_field(&b, k)? {
            if let Some(id) = &v {
                let mine: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM signatures WHERE id = ? AND user_id = ?)").bind(id).bind(&u.id).fetch_one(&st.db).await?;
                if !mine {
                    return Err(not_found("Firma no encontrada"));
                }
            }
            *slot = v;
        }
    }
    sqlx::query(
        "INSERT INTO compose_prefs (user_id, undo_seconds, default_signature_new, default_signature_reply) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(user_id) DO UPDATE SET undo_seconds = ?2, default_signature_new = ?3, default_signature_reply = ?4",
    )
    .bind(&u.id)
    .bind(undo)
    .bind(&new_sig)
    .bind(&reply_sig)
    .execute(&st.db)
    .await?;
    Ok(Json(prefs_json((undo, new_sig, reply_sig))))
}

// ---------- Firmas ----------

type SigRow = (String, String, String, String, i64, i64);

fn sig_json(r: SigRow) -> Value {
    json!({"id": r.0, "name": r.1, "html": r.2, "text": r.3, "created_at": r.4, "updated_at": r.5})
}

async fn get_sig(st: &AppState, u: &User, id: &str) -> ApiResult<SigRow> {
    sqlx::query_as("SELECT id, name, html, text, created_at, updated_at FROM signatures WHERE id = ? AND user_id = ?")
        .bind(id)
        .bind(&u.id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| not_found("Firma no encontrada"))
}

pub async fn list_signatures(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let rows: Vec<SigRow> = sqlx::query_as("SELECT id, name, html, text, created_at, updated_at FROM signatures WHERE user_id = ? ORDER BY name COLLATE NOCASE, created_at")
        .bind(&u.id)
        .fetch_all(&st.db)
        .await?;
    let p = prefs(&st, &u).await?;
    Ok(Json(json!({
        "signatures": rows.into_iter().map(sig_json).collect::<Vec<_>>(),
        "default_signature_new": p.1,
        "default_signature_reply": p.2,
    })))
}

#[derive(Deserialize)]
pub struct SignatureBody {
    name: Option<String>,
    html: Option<String>,
    text: Option<String>,
}

/// HTML de firma tal como llega → saneado con el perfil de firmas, con las imágenes `data:` guardadas
/// como imágenes de firma y comprobado (imágenes propias, límites). Devuelve (html, texto, avisos, ids
/// de imágenes creadas). Si algo falla, las imágenes recién creadas se borran.
async fn signature_html(st: &AppState, u: &User, raw: &str, text: Option<&str>) -> ApiResult<(String, String, Vec<String>)> {
    if raw.len() > MAX_SIGNATURE_RAW {
        return Err(ApiError(StatusCode::PAYLOAD_TOO_LARGE, "La firma es demasiado grande".into()));
    }
    let (html, created) = match sigimg::import_data_uris(&st.db, &st.ing.blobs, &u.id, raw).await? {
        Ok(v) => v,
        Err(e) => return Err(sig_image_error(e)),
    };
    let html = crate::sanitize::clean_signature_html(&html);
    let problem = if html.len() > MAX_SIGNATURE_HTML {
        Some("La firma es demasiado larga".to_string())
    } else {
        sigimg::check_signature(&st.db, &u.id, &html).await?.err()
    };
    if let Some(msg) = problem {
        for id in &created {
            let _ = sigimg::delete(&st.db, &st.ing.blobs, &u.id, id).await;
        }
        return Err(bad(msg));
    }
    let text = match text.map(str::trim) {
        Some(t) if !t.is_empty() => util::truncate_chars(t, MAX_SNIPPET_HTML),
        _ => compose::html_to_text(&html),
    };
    let mut warnings = Vec::new();
    if crate::sanitize::external_images(&html) > 0 {
        warnings.push(EXTERNAL_IMAGES_WARNING.to_string());
    }
    Ok((html, text, warnings))
}

pub(crate) const EXTERNAL_IMAGES_WARNING: &str =
    "Las imágenes externas pueden no mostrarse y avisan al remitente cuando se abren; súbela mejor";

fn sig_image_error(e: sigimg::Invalid) -> ApiError {
    let code = if e.unsupported {
        StatusCode::UNSUPPORTED_MEDIA_TYPE
    } else if e.too_large {
        StatusCode::PAYLOAD_TOO_LARGE
    } else {
        StatusCode::BAD_REQUEST
    };
    ApiError(code, e.msg)
}

pub async fn create_signature(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<SignatureBody>) -> ApiResult<Json<Value>> {
    let name = clean_name(b.name.as_deref().unwrap_or(""), "La firma")?;
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM signatures WHERE user_id = ?").bind(&u.id).fetch_one(&st.db).await?;
    if n >= MAX_SIGNATURES {
        return Err(bad(format!("Puedes tener como máximo {MAX_SIGNATURES} firmas")));
    }
    let (html, text, warnings) = signature_html(&st, &u, b.html.as_deref().unwrap_or(""), b.text.as_deref()).await?;
    let id = util::new_id("sig");
    let now = util::now();
    sqlx::query("INSERT INTO signatures (id, user_id, name, html, text, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?)")
        .bind(&id)
        .bind(&u.id)
        .bind(&name)
        .bind(&html)
        .bind(&text)
        .bind(now)
        .bind(now)
        .execute(&st.db)
        .await?;
    // La primera firma pasa a ser la predeterminada para mensajes nuevos y respuestas.
    if n == 0 {
        sqlx::query(
            "INSERT INTO compose_prefs (user_id, default_signature_new, default_signature_reply) VALUES (?1, ?2, ?2)
             ON CONFLICT(user_id) DO UPDATE SET default_signature_new = COALESCE(default_signature_new, ?2), default_signature_reply = COALESCE(default_signature_reply, ?2)",
        )
        .bind(&u.id)
        .bind(&id)
        .execute(&st.db)
        .await?;
    }
    sig_gc(&st, &u, &[]).await;
    Ok(Json(json!({"signature": sig_json((id, name, html, text, now, now)), "warnings": warnings})))
}

/// Limpieza de imágenes de firma que ya nadie usa (un fallo aquí no estropea el guardado).
async fn sig_gc(st: &AppState, u: &User, removed: &[String]) {
    if let Err(e) = sigimg::gc(&st.db, &st.ing.blobs, &u.id, removed).await {
        tracing::warn!(error = %e, "no se pudieron limpiar las imágenes de firma");
    }
}

pub async fn update_signature(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>, Json(b): Json<SignatureBody>) -> ApiResult<Json<Value>> {
    let cur = get_sig(&st, &u, &id).await?;
    let name = match &b.name {
        Some(n) => clean_name(n, "La firma")?,
        None => cur.1.clone(),
    };
    let mut warnings = Vec::new();
    let (html, text) = match &b.html {
        Some(h) => {
            let (h, t, w) = signature_html(&st, &u, h, b.text.as_deref()).await?;
            warnings = w;
            (h, t)
        }
        None => (cur.2.clone(), b.text.map(|t| util::truncate_chars(t.trim(), MAX_SNIPPET_HTML)).unwrap_or(cur.3.clone())),
    };
    let now = util::now();
    sqlx::query("UPDATE signatures SET name = ?, html = ?, text = ?, updated_at = ? WHERE id = ? AND user_id = ?")
        .bind(&name)
        .bind(&html)
        .bind(&text)
        .bind(now)
        .bind(&id)
        .bind(&u.id)
        .execute(&st.db)
        .await?;
    // Las imágenes que la firma ha dejado de usar se borran (si nada más las usa).
    sig_gc(&st, &u, &sigimg::referenced_ids(&cur.2)).await;
    Ok(Json(json!({"signature": sig_json((id, name, html, text, cur.4, now)), "warnings": warnings})))
}

pub async fn delete_signature(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let cur = get_sig(&st, &u, &id).await?;
    sqlx::query("DELETE FROM signatures WHERE id = ? AND user_id = ?").bind(&id).bind(&u.id).execute(&st.db).await?;
    sig_gc(&st, &u, &sigimg::referenced_ids(&cur.2)).await;
    Ok(ok())
}

// ---------- Imágenes de las firmas ----------

/// Límite del cuerpo de la subida: la imagen más el sobre de un formulario multipart.
pub const SIG_IMAGE_BODY_LIMIT: usize = sigimg::MAX_UPLOAD + 64 * 1024;
/// Límite del cuerpo al guardar una firma (HTML pegado con imágenes `data:` dentro).
pub const SIGNATURE_BODY_LIMIT: usize = MAX_SIGNATURE_RAW + 64 * 1024;

fn sig_too_large() -> ApiError {
    ApiError(StatusCode::PAYLOAD_TOO_LARGE, "La imagen no puede pasar de 1 MB".into())
}

/// Bytes de la imagen: cuerpo tal cual o el campo `file` de un formulario multipart.
async fn read_image_upload(st: &AppState, req: Request) -> ApiResult<Vec<u8>> {
    let ct = req.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
    let too_big = |status: StatusCode, text: &str| status == StatusCode::PAYLOAD_TOO_LARGE || text.contains("length limit");
    if ct.starts_with("multipart/form-data") {
        let mut mp = Multipart::from_request(req, st).await.map_err(|e| ApiError(e.status(), "Formulario no válido".into()))?;
        while let Some(field) = mp.next_field().await.map_err(|e| if too_big(e.status(), &e.body_text()) { sig_too_large() } else { bad("Formulario no válido") })? {
            if field.name() == Some("file") {
                let data = field.bytes().await.map_err(|e| if too_big(e.status(), &e.body_text()) { sig_too_large() } else { bad("Formulario no válido") })?;
                return Ok(data.to_vec());
            }
        }
        return Err(bad("Falta el campo «file» con la imagen"));
    }
    let data = axum::body::Bytes::from_request(req, st).await.map_err(|e| if too_big(e.status(), &e.body_text()) { sig_too_large() } else { bad("No se pudo leer la imagen") })?;
    Ok(data.to_vec())
}

/// `POST /api/mail/signature-images`: sube una imagen para usarla en una firma.
pub async fn upload_signature_image(State(st): State<AppState>, CurrentUser(u): CurrentUser, req: Request) -> ApiResult<Json<Value>> {
    let data = read_image_upload(&st, req).await?;
    if data.len() > sigimg::MAX_UPLOAD {
        return Err(sig_too_large());
    }
    let processed = tokio::task::spawn_blocking(move || sigimg::process(&data)).await.map_err(anyhow::Error::from)?;
    let img = processed.map_err(sig_image_error)?;
    // Primero se limpian las subidas abandonadas; luego, el cupo.
    sig_gc(&st, &u, &[]).await;
    if sigimg::count(&st.db, &u.id).await? >= sigimg::MAX_PER_USER {
        return Err(bad(format!("Tienes demasiadas imágenes de firma (máximo {})", sigimg::MAX_PER_USER)));
    }
    let saved = sigimg::insert(&st.db, &st.ing.blobs, &u.id, img).await?;
    Ok(Json(json!({"image": saved.json()})))
}

/// `GET /api/mail/signature-images`: las imágenes de firma del usuario.
pub async fn list_signature_images(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let imgs = sigimg::list(&st.db, &u.id).await?;
    Ok(Json(json!({"images": imgs.iter().map(sigimg::Image::json).collect::<Vec<_>>()})))
}

/// `DELETE /api/mail/signature-images/{id}`: 409 si alguna firma la usa.
pub async fn delete_signature_image(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    if sigimg::get(&st.db, &u.id, &id).await?.is_none() {
        return Err(not_found("Imagen no encontrada"));
    }
    let names: Vec<(String, String)> = sqlx::query_as("SELECT name, html FROM signatures WHERE user_id = ?").bind(&u.id).fetch_all(&st.db).await?;
    if let Some((name, _)) = names.iter().find(|(_, h)| sigimg::referenced_ids(h).contains(&id)) {
        return Err(conflict(format!("La firma «{name}» usa esta imagen: quítala de la firma primero")));
    }
    sigimg::delete(&st.db, &st.ing.blobs, &u.id, &id).await?;
    Ok(ok())
}

/// `GET /api/mail/signature-images/{id}`: la imagen, solo para su dueño (para los demás no existe).
pub async fn get_signature_image(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>, headers: axum::http::HeaderMap) -> ApiResult<Response> {
    let img = sigimg::get(&st.db, &u.id, &id).await?.ok_or_else(|| not_found("Imagen no encontrada"))?;
    // Solo mapas de bits que hemos validado; por si acaso, nada más.
    let (ct, ext) = match img.content_type.as_str() {
        "image/png" => ("image/png", "png"),
        "image/jpeg" => ("image/jpeg", "jpg"),
        "image/gif" => ("image/gif", "gif"),
        "image/webp" => ("image/webp", "webp"),
        _ => return Err(not_found("Imagen no encontrada")),
    };
    // El contenido de un id no cambia nunca: el id sirve de ETag.
    let etag = format!("\"{}\"", img.id);
    let not_modified = headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()).is_some_and(|v| v.split(',').any(|t| t.trim() == etag || t.trim() == "*"));
    let mut b = Response::builder()
        .header(header::ETAG, &etag)
        .header(header::CACHE_CONTROL, "private, max-age=86400")
        .header("x-content-type-options", "nosniff")
        .header(header::VARY, "Cookie, Authorization");
    let body = if not_modified {
        b = b.status(StatusCode::NOT_MODIFIED);
        Body::empty()
    } else {
        b = b
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, ct)
            .header(header::CONTENT_DISPOSITION, format!("inline; filename=\"firma.{ext}\""))
            .header(header::CONTENT_SECURITY_POLICY, "default-src 'none'; sandbox");
        Body::from(st.ing.blobs.get(&img.blob_key).await?)
    };
    b.body(body).map_err(|e| ApiError::from(anyhow::Error::from(e)))
}

// ---------- Plantillas ----------

type TplRow = (String, String, String, String, String, i64, i64);

fn tpl_json(r: TplRow) -> Value {
    json!({"id": r.0, "name": r.1, "subject": r.2, "html": r.3, "text": r.4, "created_at": r.5, "updated_at": r.6})
}

pub async fn list_templates(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let rows: Vec<TplRow> = sqlx::query_as("SELECT id, name, subject, html, text, created_at, updated_at FROM templates WHERE user_id = ? ORDER BY name COLLATE NOCASE")
        .bind(&u.id)
        .fetch_all(&st.db)
        .await?;
    Ok(Json(json!({"templates": rows.into_iter().map(tpl_json).collect::<Vec<_>>()})))
}

#[derive(Deserialize)]
pub struct TemplateBody {
    name: Option<String>,
    subject: Option<String>,
    html: Option<String>,
    text: Option<String>,
}

fn name_taken(e: sqlx::Error) -> ApiError {
    match &e {
        sqlx::Error::Database(d) if d.is_unique_violation() => conflict("Ya tienes una plantilla con ese nombre"),
        _ => e.into(),
    }
}

pub async fn create_template(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<TemplateBody>) -> ApiResult<Json<Value>> {
    let name = clean_name(b.name.as_deref().unwrap_or(""), "La plantilla")?;
    let subject = util::truncate_chars(b.subject.as_deref().unwrap_or("").trim(), 998);
    let (html, text) = rich(b.html.as_deref().unwrap_or(""), b.text.as_deref(), MAX_TEMPLATE_HTML)?;
    if html.trim().is_empty() && text.is_empty() && subject.is_empty() {
        return Err(bad("La plantilla está vacía"));
    }
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM templates WHERE user_id = ?").bind(&u.id).fetch_one(&st.db).await?;
    if n >= MAX_TEMPLATES {
        return Err(bad(format!("Puedes tener como máximo {MAX_TEMPLATES} plantillas")));
    }
    let id = util::new_id("tpl");
    let now = util::now();
    sqlx::query("INSERT INTO templates (id, user_id, name, subject, html, text, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)")
        .bind(&id)
        .bind(&u.id)
        .bind(&name)
        .bind(&subject)
        .bind(&html)
        .bind(&text)
        .bind(now)
        .bind(now)
        .execute(&st.db)
        .await
        .map_err(name_taken)?;
    Ok(Json(json!({"template": tpl_json((id, name, subject, html, text, now, now))})))
}

pub async fn update_template(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>, Json(b): Json<TemplateBody>) -> ApiResult<Json<Value>> {
    let cur: TplRow = sqlx::query_as("SELECT id, name, subject, html, text, created_at, updated_at FROM templates WHERE id = ? AND user_id = ?")
        .bind(&id)
        .bind(&u.id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| not_found("Plantilla no encontrada"))?;
    let name = match &b.name {
        Some(n) => clean_name(n, "La plantilla")?,
        None => cur.1,
    };
    let subject = b.subject.map(|s| util::truncate_chars(s.trim(), 998)).unwrap_or(cur.2);
    let (html, text) = match &b.html {
        Some(h) => rich(h, b.text.as_deref(), MAX_TEMPLATE_HTML)?,
        None => (cur.3, cur.4),
    };
    let now = util::now();
    sqlx::query("UPDATE templates SET name = ?, subject = ?, html = ?, text = ?, updated_at = ? WHERE id = ? AND user_id = ?")
        .bind(&name)
        .bind(&subject)
        .bind(&html)
        .bind(&text)
        .bind(now)
        .bind(&id)
        .bind(&u.id)
        .execute(&st.db)
        .await
        .map_err(name_taken)?;
    Ok(Json(json!({"template": tpl_json((id, name, subject, html, text, cur.5, now))})))
}

pub async fn delete_template(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let res = sqlx::query("DELETE FROM templates WHERE id = ? AND user_id = ?").bind(&id).bind(&u.id).execute(&st.db).await?;
    if res.rows_affected() == 0 {
        return Err(not_found("Plantilla no encontrada"));
    }
    Ok(ok())
}

// ---------- Remitentes y contactos ----------

pub async fn identities(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let own = util::normalize_address(&u.email);
    // Los alias aleatorios salen sin el nombre real: `hidden` lo indica a Redactar.
    let hidden: Vec<String> = crate::hidden_alias::sender_aliases(&st.db, &u.id).await?.iter().map(|a| util::normalize_address(a)).collect();
    let list: Vec<Value> = send::sender_addresses(&st.db, &u)
        .await?
        .into_iter()
        .map(|a| {
            let h = hidden.contains(&a);
            json!({"email": a, "name": u.name, "primary": a == own, "hidden": h})
        })
        .collect();
    Ok(Json(json!({"identities": list})))
}

#[derive(Deserialize)]
pub struct ContactParams {
    q: Option<String>,
    limit: Option<usize>,
}

fn like_pattern(q: &str) -> String {
    let mut p = String::from("%");
    for c in q.chars() {
        if matches!(c, '%' | '_' | '\\') {
            p.push('\\');
        }
        p.push(c);
    }
    p.push('%');
    p
}

/// Autocompletar destinatarios: personas de la organización, listas y con quién me escribo
/// (más peso a quien escribo yo). Ordenado por relevancia.
pub async fn contacts(State(st): State<AppState>, CurrentUser(u): CurrentUser, Query(p): Query<ContactParams>) -> ApiResult<Json<Value>> {
    let q = p.q.unwrap_or_default().trim().to_lowercase();
    let limit = p.limit.unwrap_or(8).clamp(1, 20);
    let pat = like_pattern(&q);
    let me = util::normalize_address(&u.email);
    // email → (nombre, puntuación)
    let mut found: HashMap<String, (Option<String>, f64)> = HashMap::new();
    let mut add = |email: String, name: Option<String>, score: f64| {
        let email = util::normalize_address(&email);
        if email.is_empty() || email == me || !email.contains('@') {
            return;
        }
        let e = found.entry(email).or_insert((None, 0.0));
        if e.0.is_none() {
            e.0 = name.filter(|n| !n.trim().is_empty());
        }
        e.1 += score;
    };

    let people: Vec<(String, String)> =
        sqlx::query_as("SELECT email, name FROM users WHERE disabled = 0 AND (email LIKE ?1 ESCAPE '\\' OR name LIKE ?1 ESCAPE '\\') ORDER BY name LIMIT 200")
            .bind(&pat)
            .fetch_all(&st.db)
            .await?;
    for (email, name) in people {
        add(email, Some(name), 2.0);
    }
    let lists: Vec<String> = sqlx::query_scalar("SELECT address FROM aliases WHERE address LIKE ?1 ESCAPE '\\' LIMIT 50").bind(&pat).fetch_all(&st.db).await?;
    for a in lists {
        add(a, None, 1.0);
    }
    let senders: Vec<(String, Option<String>, i64)> = sqlx::query_as(
        "SELECT from_addr, MAX(from_name), COUNT(*) FROM messages
         WHERE mailbox_id = ?1 AND folder NOT IN ('spam', 'trash', 'sent') AND category <> 'promotions'
           AND (from_addr LIKE ?2 ESCAPE '\\' OR from_name LIKE ?2 ESCAPE '\\')
         GROUP BY from_addr ORDER BY COUNT(*) DESC LIMIT 100",
    )
    .bind(&u.mailbox_id)
    .bind(&pat)
    .fetch_all(&st.db)
    .await?;
    for (email, name, n) in senders {
        add(email, name, 1.0 + (n as f64).ln_1p());
    }
    let sent: Vec<(String, Option<String>)> =
        sqlx::query_as("SELECT to_addrs, cc_addrs FROM messages WHERE mailbox_id = ? AND folder = 'sent' ORDER BY received_at DESC LIMIT 500")
            .bind(&u.mailbox_id)
            .fetch_all(&st.db)
            .await?;
    for (to, cc) in sent {
        for a in to.split(',').chain(cc.as_deref().unwrap_or("").split(',')) {
            let a = a.trim();
            if !a.is_empty() && (q.is_empty() || a.contains(&q)) {
                add(a.to_string(), None, 1.5);
            }
        }
    }

    let mut list: Vec<(String, Option<String>, f64)> = found.into_iter().map(|(e, (n, s))| (e, n, s)).collect();
    // Coincidencia al principio (de la dirección o del nombre) primero.
    let starts = |e: &str, n: &Option<String>| -> bool {
        !q.is_empty() && (e.starts_with(&q) || n.as_deref().is_some_and(|n| n.to_lowercase().split_whitespace().any(|w| w.starts_with(&q))))
    };
    list.sort_by(|a, b| {
        starts(&b.0, &b.1).cmp(&starts(&a.0, &a.1)).then(b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal)).then(a.0.cmp(&b.0))
    });
    let mut contacts = json!(list.into_iter().take(limit).map(|(e, n, _)| json!({"email": e, "name": n})).collect::<Vec<Value>>());
    // Foto de perfil de las personas de la organización (null para el resto).
    super::avatars::decorate(&crate::avatars::Lookup::load(&st.db).await?, &mut contacts, "email", false);
    Ok(Json(json!({"contacts": contacts})))
}

// ---------- Adjuntos subidos ----------

type UploadRow = (String, String, String, i64, String, i64);

fn upload_json(r: &UploadRow) -> Value {
    json!({"id": r.0, "filename": r.1, "content_type": r.2, "size": r.3, "created_at": r.5})
}

fn clean_filename(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = base.chars().filter(|c| !c.is_control() && !matches!(c, '"' | '<' | '>' | ':' | '|' | '?' | '*')).collect();
    let cleaned = util::truncate_chars(cleaned.trim().trim_start_matches('.'), 200);
    if cleaned.is_empty() { "adjunto".into() } else { cleaned }
}

fn clean_content_type(ct: Option<&str>) -> String {
    let ct = ct.unwrap_or("").split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let valid = ct.split_once('/').is_some_and(|(a, b)| {
        let ok = |s: &str| !s.is_empty() && s.len() <= 100 && s.bytes().all(|c| c.is_ascii_alphanumeric() || b"!#$&-^_.+".contains(&c));
        ok(a) && ok(b)
    });
    if valid { ct } else { "application/octet-stream".into() }
}

async fn store_upload(st: &AppState, u: &User, filename: &str, content_type: Option<&str>, data: &[u8]) -> ApiResult<Value> {
    let max = st.cfg.max_message_bytes;
    if data.len() > max {
        return Err(ApiError(
            StatusCode::PAYLOAD_TOO_LARGE,
            format!("El archivo supera el máximo de {} MB por mensaje", max / (1024 * 1024)),
        ));
    }
    let key = st.ing.blobs.put(data).await?;
    let row: UploadRow = (util::new_id("upl"), clean_filename(filename), clean_content_type(content_type), data.len() as i64, key, util::now());
    sqlx::query("INSERT INTO compose_uploads (id, user_id, filename, content_type, size, blob_key, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)")
        .bind(&row.0)
        .bind(&u.id)
        .bind(&row.1)
        .bind(&row.2)
        .bind(row.3)
        .bind(&row.4)
        .bind(row.5)
        .execute(&st.db)
        .await?;
    Ok(upload_json(&row))
}

#[derive(Deserialize)]
struct UploadJson {
    filename: String,
    content_type: Option<String>,
    /// Contenido en base64.
    data: String,
}

/// `POST /mail/uploads`: `multipart/form-data` (uno o varios campos de archivo) o JSON
/// `{filename, content_type?, data}` con el contenido en base64. Devuelve `{uploads: [...]}`.
pub async fn upload(State(st): State<AppState>, CurrentUser(u): CurrentUser, req: Request) -> ApiResult<Json<Value>> {
    let ct = req.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
    let mut out = Vec::new();
    if ct.starts_with("multipart/form-data") {
        let mut mp = Multipart::from_request(req, &st).await.map_err(|e| bad(format!("Formulario inválido: {}", e.body_text())))?;
        while let Some(field) = mp.next_field().await.map_err(|e| bad(format!("No se pudo leer el archivo: {}", e.body_text())))? {
            let Some(name) = field.file_name().map(str::to_string) else { continue };
            let fct = field.content_type().map(str::to_string);
            let data = field.bytes().await.map_err(|e| {
                if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
                    ApiError(StatusCode::PAYLOAD_TOO_LARGE, "El archivo es demasiado grande".into())
                } else {
                    bad(format!("No se pudo leer el archivo: {}", e.body_text()))
                }
            })?;
            out.push(store_upload(&st, &u, &name, fct.as_deref(), &data).await?);
        }
    } else {
        let Json(b) = Json::<UploadJson>::from_request(req, &st).await.map_err(|e| bad(format!("Cuerpo inválido: {}", e.body_text())))?;
        let data = base64::engine::general_purpose::STANDARD
            .decode(b.data.trim())
            .map_err(|_| bad("«data» no es base64 válido"))?;
        out.push(store_upload(&st, &u, &b.filename, b.content_type.as_deref(), &data).await?);
    }
    if out.is_empty() {
        return Err(bad("No llegó ningún archivo"));
    }
    Ok(Json(json!({"uploads": out})))
}

#[derive(Deserialize)]
pub struct FromMessage {
    message_id: String,
    index: usize,
}

/// Copia un adjunto de un mensaje recibido como archivo subido (para reenviarlo).
pub async fn upload_from_message(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<FromMessage>) -> ApiResult<Json<Value>> {
    let key: Option<String> = sqlx::query_scalar("SELECT blob_key FROM messages WHERE id = ? AND mailbox_id = ?")
        .bind(&b.message_id)
        .bind(&u.mailbox_id)
        .fetch_optional(&st.db)
        .await?;
    let key = key.ok_or_else(|| not_found("Mensaje no encontrado"))?;
    let raw = st.ing.blobs.get(&key).await?;
    let msg = MessageParser::default().parse(&raw).ok_or_else(|| not_found("Adjunto no encontrado"))?;
    let part = msg.attachments().nth(b.index).ok_or_else(|| not_found("Adjunto no encontrado"))?;
    let ct = part.content_type().map(|c| format!("{}/{}", c.ctype(), c.subtype().unwrap_or("octet-stream")));
    let name = part.attachment_name().map(str::to_string).unwrap_or_else(|| format!("adjunto-{}", b.index + 1));
    let up = store_upload(&st, &u, &name, ct.as_deref(), part.contents()).await?;
    Ok(Json(json!({"upload": up})))
}

async fn get_upload_row(st: &AppState, u: &User, id: &str) -> ApiResult<UploadRow> {
    sqlx::query_as("SELECT id, filename, content_type, size, blob_key, created_at FROM compose_uploads WHERE id = ? AND user_id = ?")
        .bind(id)
        .bind(&u.id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| not_found("Archivo no encontrado"))
}

pub async fn get_upload(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Response> {
    let r = get_upload_row(&st, &u, &id).await?;
    let data = st.ing.blobs.get(&r.4).await?;
    let ct = r.2.to_ascii_lowercase();
    // En línea solo imágenes cuyo contenido coincide con el tipo declarado (ver crate::sniff); SVG nunca.
    let image = crate::sniff::inline_ok(&ct, &data);
    let check = crate::sniff::check(&data, &ct, Some(&r.1));
    let safe_ct = crate::sniff::safe_content_type(&ct, &check);
    let encoded: String = r.1.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, safe_ct)
        .header(header::CONTENT_DISPOSITION, format!("{}; filename*=UTF-8''{encoded}", if image { "inline" } else { "attachment" }))
        .header("content-security-policy", "sandbox")
        .header(header::CACHE_CONTROL, "private, max-age=3600")
        .body(Body::from(data))
        .map_err(|e| ApiError::from(anyhow::Error::from(e)))
}

pub async fn delete_upload(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let scheduled: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM drafts d, json_each(d.attachments) j WHERE d.user_id = ? AND d.status = 'scheduled' AND j.value = ?)")
        .bind(&u.id)
        .bind(&id)
        .fetch_one(&st.db)
        .await?;
    if scheduled {
        return Err(conflict("El archivo está en un envío programado. Cancela el envío para quitarlo."));
    }
    let res = sqlx::query("DELETE FROM compose_uploads WHERE id = ? AND user_id = ?").bind(&id).bind(&u.id).execute(&st.db).await?;
    if res.rows_affected() == 0 {
        return Err(not_found("Archivo no encontrado"));
    }
    Ok(ok())
}

// ---------- Borradores ----------

#[derive(Deserialize, Default)]
pub struct DraftInput {
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    to: Vec<String>,
    #[serde(default)]
    cc: Vec<String>,
    #[serde(default)]
    bcc: Vec<String>,
    #[serde(default)]
    subject: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    html: Option<String>,
    #[serde(default)]
    reply_to_message_id: Option<String>,
    #[serde(default)]
    attachments: Vec<String>,
}

/// Borrador validado y listo para guardar (los JSON de listas ya serializados).
struct CleanDraft {
    from: Option<String>,
    to: String,
    cc: String,
    bcc: String,
    subject: String,
    text: String,
    html: Option<String>,
    reply_to: Option<String>,
    thread_id: Option<String>,
    attachments: String,
}

async fn clean_draft(st: &AppState, u: &User, b: DraftInput) -> ApiResult<CleanDraft> {
    let list = |v: &[String]| -> ApiResult<String> {
        let v: Vec<String> = v.iter().map(|a| util::truncate_chars(a.trim(), 320)).filter(|a| !a.is_empty()).collect();
        if v.len() > 300 {
            return Err(bad("Demasiados destinatarios"));
        }
        Ok(serde_json::to_string(&v).map_err(anyhow::Error::from)?)
    };
    if b.text.len() > MAX_BODY || b.html.as_ref().is_some_and(|h| h.len() > MAX_BODY) {
        return Err(bad("El mensaje es demasiado largo"));
    }
    let from = match b.from.as_deref().map(str::trim).filter(|f| !f.is_empty()) {
        Some(f) => Some(send::resolve_from(&st.db, u, Some(f)).await.map_err(send_err)?),
        None => None,
    };
    let mut attachments: Vec<String> = Vec::new();
    for id in &b.attachments {
        if !attachments.contains(id) {
            attachments.push(id.clone());
        }
    }
    if attachments.len() > 50 {
        return Err(bad("Demasiados adjuntos (máximo 50)"));
    }
    for id in &attachments {
        let mine: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM compose_uploads WHERE id = ? AND user_id = ?)").bind(id).bind(&u.id).fetch_one(&st.db).await?;
        if !mine {
            return Err(bad("Un archivo adjunto ya no existe. Vuelve a adjuntarlo."));
        }
    }
    let (reply_to, thread_id) = match b.reply_to_message_id.as_deref().filter(|s| !s.is_empty()) {
        Some(mid) => {
            let t: Option<String> = sqlx::query_scalar("SELECT thread_id FROM messages WHERE id = ? AND mailbox_id = ?").bind(mid).bind(&u.mailbox_id).fetch_optional(&st.db).await?;
            (Some(mid.to_string()), Some(t.ok_or_else(|| bad("El mensaje al que respondes no existe"))?))
        }
        None => (None, None),
    };
    Ok(CleanDraft {
        from,
        to: list(&b.to)?,
        cc: list(&b.cc)?,
        bcc: list(&b.bcc)?,
        subject: util::truncate_chars(&b.subject, 998),
        text: b.text,
        html: b.html.filter(|h| !h.trim().is_empty()).map(|h| compose::clean_compose_html(&h)),
        reply_to,
        thread_id,
        attachments: serde_json::to_string(&attachments).map_err(anyhow::Error::from)?,
    })
}

async fn draft_json(st: &AppState, d: &DraftRow) -> ApiResult<Value> {
    let ids = compose::json_list(&d.attachments);
    let mut atts = Vec::with_capacity(ids.len());
    for id in &ids {
        let r: Option<UploadRow> = sqlx::query_as("SELECT id, filename, content_type, size, blob_key, created_at FROM compose_uploads WHERE id = ? AND user_id = ?")
            .bind(id)
            .bind(&d.user_id)
            .fetch_optional(&st.db)
            .await?;
        if let Some(r) = r {
            atts.push(upload_json(&r));
        }
    }
    let snippet = util::truncate_chars(&d.text_body.split_whitespace().collect::<Vec<_>>().join(" "), 200);
    Ok(json!({
        "id": d.id,
        "from": d.from_addr,
        "to": compose::json_list(&d.to_addrs),
        "cc": compose::json_list(&d.cc_addrs),
        "bcc": compose::json_list(&d.bcc_addrs),
        "subject": d.subject,
        "text": d.text_body,
        "html": d.html_body,
        "snippet": snippet,
        "reply_to_message_id": d.reply_to_message_id,
        "thread_id": d.thread_id,
        "attachments": atts,
        "status": d.status,
        "schedule_kind": d.schedule_kind,
        "send_at": d.send_at,
        "last_error": d.last_error,
        "created_at": d.created_at,
        "updated_at": d.updated_at,
    }))
}

async fn find_draft(st: &AppState, u: &User, id: &str) -> ApiResult<DraftRow> {
    compose::load_draft(&st.db, &u.id, id).await?.ok_or_else(|| not_found("Borrador no encontrado"))
}

#[derive(Deserialize)]
pub struct DraftListParams {
    /// draft (por defecto) | scheduled
    status: Option<String>,
    thread_id: Option<String>,
    limit: Option<i64>,
}

pub async fn list_drafts(State(st): State<AppState>, CurrentUser(u): CurrentUser, Query(p): Query<DraftListParams>) -> ApiResult<Json<Value>> {
    let limit = p.limit.unwrap_or(100).clamp(1, 500);
    let (cond, order) = match p.status.as_deref().unwrap_or("draft") {
        "draft" => ("status = 'draft'", "updated_at DESC"),
        "scheduled" => ("status = 'scheduled' AND schedule_kind = 'later'", "send_at ASC"),
        _ => return Err(bad("Estado desconocido: usa draft o scheduled")),
    };
    let mut sql = format!("SELECT {DRAFT_COLUMNS} FROM drafts WHERE user_id = ? AND {cond}");
    if p.thread_id.is_some() {
        sql.push_str(" AND thread_id = ?");
    }
    sql.push_str(&format!(" ORDER BY {order} LIMIT {limit}"));
    let mut q = sqlx::query_as::<_, DraftRow>(sqlx::AssertSqlSafe(sql)).bind(&u.id);
    if let Some(t) = &p.thread_id {
        q = q.bind(t);
    }
    let rows = q.fetch_all(&st.db).await?;
    let mut drafts = Vec::with_capacity(rows.len());
    for d in &rows {
        drafts.push(draft_json(&st, d).await?);
    }
    Ok(Json(json!({"drafts": drafts})))
}

pub async fn draft_counts(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let (drafts, scheduled): (i64, i64) = sqlx::query_as(
        "SELECT COALESCE(SUM(status = 'draft'), 0), COALESCE(SUM(status = 'scheduled' AND schedule_kind = 'later'), 0) FROM drafts WHERE user_id = ?",
    )
    .bind(&u.id)
    .fetch_one(&st.db)
    .await?;
    Ok(Json(json!({"drafts": drafts, "scheduled": scheduled})))
}

pub async fn create_draft(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<DraftInput>) -> ApiResult<Json<Value>> {
    let c = clean_draft(&st, &u, b).await?;
    let id = util::new_id("drf");
    let now = util::now();
    sqlx::query(
        "INSERT INTO drafts (id, user_id, from_addr, to_addrs, cc_addrs, bcc_addrs, subject, text_body, html_body, reply_to_message_id, thread_id, attachments, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(&u.id)
    .bind(&c.from)
    .bind(&c.to)
    .bind(&c.cc)
    .bind(&c.bcc)
    .bind(&c.subject)
    .bind(&c.text)
    .bind(&c.html)
    .bind(&c.reply_to)
    .bind(&c.thread_id)
    .bind(&c.attachments)
    .bind(now)
    .bind(now)
    .execute(&st.db)
    .await?;
    st.events.mail(&u.mailbox_id);
    let d = find_draft(&st, &u, &id).await?;
    Ok(Json(json!({"draft": draft_json(&st, &d).await?})))
}

pub async fn get_draft(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let d = find_draft(&st, &u, &id).await?;
    Ok(Json(json!({"draft": draft_json(&st, &d).await?})))
}

pub async fn update_draft(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>, Json(b): Json<DraftInput>) -> ApiResult<Json<Value>> {
    let cur = find_draft(&st, &u, &id).await?;
    if cur.status != "draft" {
        return Err(conflict("Este mensaje ya está en camino. Cancela el envío para editarlo."));
    }
    let c = clean_draft(&st, &u, b).await?;
    let res = sqlx::query(
        "UPDATE drafts SET from_addr = ?, to_addrs = ?, cc_addrs = ?, bcc_addrs = ?, subject = ?, text_body = ?, html_body = ?,
                reply_to_message_id = ?, thread_id = ?, attachments = ?, last_error = NULL, updated_at = ?
         WHERE id = ? AND user_id = ? AND status = 'draft'",
    )
    .bind(&c.from)
    .bind(&c.to)
    .bind(&c.cc)
    .bind(&c.bcc)
    .bind(&c.subject)
    .bind(&c.text)
    .bind(&c.html)
    .bind(&c.reply_to)
    .bind(&c.thread_id)
    .bind(&c.attachments)
    .bind(util::now())
    .bind(&id)
    .bind(&u.id)
    .execute(&st.db)
    .await?;
    if res.rows_affected() == 0 {
        return Err(conflict("Este mensaje ya está en camino. Cancela el envío para editarlo."));
    }
    let d = find_draft(&st, &u, &id).await?;
    Ok(Json(json!({"draft": draft_json(&st, &d).await?})))
}

/// Cancela el envío diferido de un borrador. `Err(conflict)` si ya es tarde.
async fn unschedule(st: &AppState, d: &DraftRow) -> ApiResult<()> {
    if d.status != "scheduled" {
        return Ok(());
    }
    if let Some(job) = &d.job_id {
        if !st.queue.cancel(job).await? {
            // El worker ya lo tiene: o se está enviando o acaba de devolverlo a Borradores.
            let still: Option<String> = sqlx::query_scalar("SELECT status FROM drafts WHERE id = ?").bind(&d.id).fetch_optional(&st.db).await?;
            if still.as_deref() == Some("draft") {
                return Ok(());
            }
            return Err(conflict("Demasiado tarde: el mensaje ya se ha enviado"));
        }
    }
    sqlx::query("UPDATE drafts SET status = 'draft', schedule_kind = NULL, send_at = NULL, job_id = NULL, updated_at = ? WHERE id = ? AND status = 'scheduled'")
        .bind(util::now())
        .bind(&d.id)
        .execute(&st.db)
        .await?;
    Ok(())
}

pub async fn delete_draft(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let d = find_draft(&st, &u, &id).await?;
    unschedule(&st, &d).await?;
    compose::delete_draft(&st.db, &d).await?;
    st.events.mail(&u.mailbox_id);
    Ok(ok())
}

#[derive(Deserialize, Default)]
pub struct SendBody {
    /// Segundos para poder deshacer (0–60). Por defecto, la preferencia del usuario.
    delay_seconds: Option<i64>,
    /// Envío programado (segundos Unix). Tiene prioridad sobre `delay_seconds`.
    send_at: Option<i64>,
}

/// `POST /mail/drafts/{id}/send`: envía ya, con margen para deshacer o a una hora programada.
/// Enviar ya (retraso 0) responde 429 con `Retry-After` si se supera el ritmo o el cupo diario.
pub async fn send_draft(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>, body: Option<Json<SendBody>>) -> Result<Json<Value>, super::RetryError> {
    let b = body.map(|Json(b)| b).unwrap_or_default();
    let d = find_draft(&st, &u, &id).await?;
    if d.status != "draft" {
        return Err(conflict("Este mensaje ya está en camino").into());
    }
    let max = Some(st.cfg.max_message_bytes);
    let mut req = d.to_request();
    req.max_bytes = max;
    send::validate(&st.ing, &u, &req).await.map_err(send_err)?;

    let now = util::now();
    let (kind, at) = match b.send_at {
        Some(t) => {
            if t < now + 60 {
                return Err(bad("Elige una fecha y hora al menos un minuto en el futuro").into());
            }
            if t > now + MAX_SCHEDULE_AHEAD {
                return Err(bad("Solo se puede programar hasta un año vista").into());
            }
            ("later", t)
        }
        None => {
            let delay = match b.delay_seconds {
                Some(n) => n,
                None => compose::undo_seconds(&st.db, &u.id).await?,
            };
            if !(0..=60).contains(&delay) {
                return Err(bad("El retraso para deshacer debe estar entre 0 y 60 segundos").into());
            }
            if delay == 0 {
                let r = compose::send_draft_now(&st.ing, &st.queue, &u, &d, max).await.map_err(super::send_error)?;
                return Ok(Json(json!({"status": "sent", "draft_id": d.id, "message_id": r.message_id, "thread_id": r.thread_id, "external": r.external})));
            }
            // Mínimo 2 s: el borrador debe quedar marcado antes de que el trabajo pueda vencer.
            ("undo", now + delay.max(2))
        }
    };
    let job = st.queue.enqueue_at(SCHEDULED_JOB, &ScheduledJob { draft_id: d.id.clone() }, at).await?;
    let res = sqlx::query(
        "UPDATE drafts SET status = 'scheduled', schedule_kind = ?, send_at = ?, job_id = ?, last_error = NULL, updated_at = ? WHERE id = ? AND status = 'draft'",
    )
    .bind(kind)
    .bind(at)
    .bind(&job)
    .bind(now)
    .bind(&d.id)
    .execute(&st.db)
    .await?;
    if res.rows_affected() == 0 {
        st.queue.cancel(&job).await?;
        return Err(conflict("Este mensaje ya está en camino").into());
    }
    st.events.mail(&u.mailbox_id);
    Ok(Json(json!({"status": "scheduled", "draft_id": d.id, "schedule_kind": kind, "send_at": at})))
}

/// `POST /mail/drafts/{id}/cancel`: «Deshacer» o cancelar un envío programado. Vuelve a Borradores.
pub async fn cancel_draft(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let d = compose::load_draft(&st.db, &u.id, &id).await?.ok_or_else(|| conflict("Demasiado tarde: el mensaje ya se ha enviado"))?;
    unschedule(&st, &d).await?;
    st.events.mail(&u.mailbox_id);
    let d = find_draft(&st, &u, &id).await?;
    Ok(Json(json!({"draft": draft_json(&st, &d).await?})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filenames_and_types() {
        assert_eq!(clean_filename("../../etc/passwd"), "passwd");
        assert_eq!(clean_filename("C:\\Users\\ana\\presupuesto ñ.pdf"), "presupuesto ñ.pdf");
        assert_eq!(clean_filename(".htaccess"), "htaccess");
        assert_eq!(clean_filename("\u{0}"), "adjunto");
        assert_eq!(clean_content_type(Some("application/PDF; name=x")), "application/pdf");
        assert_eq!(clean_content_type(Some("nada")), "application/octet-stream");
        assert_eq!(clean_content_type(None), "application/octet-stream");
        assert_eq!(like_pattern("a_b%"), "%a\\_b\\%%");
    }
}
