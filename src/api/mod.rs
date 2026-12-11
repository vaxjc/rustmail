//! API HTTP (axum): sesión por cookie, JSON, WebSocket y el SPA estático.

mod account;
pub(crate) mod ai;
mod ai_organize;
mod ai_agent;
mod ai_write;
mod admin;
mod auth;
pub(crate) mod avatars;
mod calendar;
mod cloudflare;
mod compose;
mod direct_send;
mod drive;
mod encryption;
mod hidden_aliases;
mod inbound;
mod mcp;
mod mail;
mod mailbox;
mod mail_tls;
mod meet;
mod protected;
mod privacy;
pub(crate) mod security;
mod send_limits;
mod slides;
mod tasks;
mod ws;

use crate::{apikeys::{self, KeyAuth}, db::Db, events::Events, ingest::Ingestor, meet::MeetHub, queue::Queue, users::User};
use axum::{
    extract::{DefaultBodyLimit, FromRequestParts, Request},
    http::{header, request::Parts, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, patch, post, put},
    Json, Router,
};
use axum_extra::extract::CookieJar;
use serde_json::json;
use std::{collections::HashMap, path::PathBuf, sync::{Arc, Mutex}};
use tower_http::services::{ServeDir, ServeFile};

pub const SESSION_COOKIE: &str = "sid";

pub struct HttpConfig {
    /// URL pública (para enlaces en invitaciones), p. ej. `https://rustmail.midominio.com`.
    pub base_url: String,
    pub ice_servers: serde_json::Value,
    pub secure_cookies: bool,
    pub web_dir: PathBuf,
    /// Nombre del servidor de correo (HELO, MX esperado).
    pub hostname: String,
    pub smtp_addr: String,
    pub max_message_bytes: usize,
    /// Base de la API de Cloudflare (se cambia solo en pruebas).
    pub cloudflare_api: String,
}

#[derive(Clone)]
pub struct AppState {
    pub db: Db,
    pub ing: Ingestor,
    pub queue: Queue,
    pub events: Events,
    pub meet: Arc<MeetHub>,
    pub cfg: Arc<HttpConfig>,
    /// Serializa el asistente de instalación: solo una petición puede crear el primer usuario.
    setup_lock: Arc<tokio::sync::Mutex<()>>,
    /// Peticiones por clave de API en la ventana actual: (n, inicio).
    key_hits: Arc<Mutex<HashMap<String, (u32, i64)>>>,
    /// El router de `/api` ya montado: el servidor MCP lo llama por dentro.
    pub(crate) internal: Arc<std::sync::OnceLock<Router>>,
    /// Certificado del MX, desafíos ACME y estado de STARTTLS (ver `crate::mail_tls`).
    pub mail_tls: crate::mail_tls::TlsHub,
    /// Documentos abiertos en tiempo real (Documentos, Hojas de cálculo, Presentaciones; ver `crate::office`).
    pub office: Arc<crate::office::Hub>,
}

impl AppState {
    pub fn new(db: Db, ing: Ingestor, queue: Queue, events: Events, cfg: HttpConfig) -> Self {
        let mail_tls = crate::mail_tls::TlsHub::new(crate::mail_tls::TlsOptions::disabled(&cfg.hostname));
        Self { db, ing, queue, events, meet: Arc::default(), cfg: Arc::new(cfg), setup_lock: Arc::default(), key_hits: Arc::default(), internal: Arc::default(), mail_tls, office: Arc::default() }
    }
}

/// Error de la API: siempre `{"error": "..."}`.
pub struct ApiError(pub StatusCode, pub String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error": self.1}))).into_response()
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        tracing::error!(error = %e, "error interno");
        ApiError(StatusCode::INTERNAL_SERVER_ERROR, "Error interno del servidor".into())
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(e: sqlx::Error) -> Self {
        anyhow::Error::from(e).into()
    }
}

pub type ApiResult<T> = Result<T, ApiError>;

/// Error de la API que además puede llevar `Retry-After` (los 429 de los límites de envío). Se usa en
/// las rutas que envían correo; el resto de errores se convierte sin más (`?`).
pub struct RetryError {
    pub err: ApiError,
    /// Segundos hasta poder reintentar.
    pub retry_after: Option<i64>,
}

impl IntoResponse for RetryError {
    fn into_response(self) -> Response {
        let mut res = self.err.into_response();
        if let Some(secs) = self.retry_after {
            if let Ok(v) = HeaderValue::from_str(&secs.max(1).to_string()) {
                res.headers_mut().insert(header::RETRY_AFTER, v);
            }
        }
        res
    }
}

impl From<ApiError> for RetryError {
    fn from(err: ApiError) -> Self {
        Self { err, retry_after: None }
    }
}

impl From<anyhow::Error> for RetryError {
    fn from(e: anyhow::Error) -> Self {
        ApiError::from(e).into()
    }
}

impl From<sqlx::Error> for RetryError {
    fn from(e: sqlx::Error) -> Self {
        ApiError::from(e).into()
    }
}

/// Error al enviar → respuesta: 400 datos no válidos (incluido el máximo de destinatarios por mensaje),
/// 429 con `Retry-After` para el ritmo y el cupo diario de la organización.
pub fn send_error(e: crate::send::SendError) -> RetryError {
    use crate::send::SendError;
    match e {
        SendError::Invalid(m) => bad(m).into(),
        SendError::RateLimited { msg, retry_after } => RetryError { err: ApiError(StatusCode::TOO_MANY_REQUESTS, msg), retry_after },
        SendError::Internal(e) => e.into(),
    }
}

pub fn bad(msg: impl Into<String>) -> ApiError {
    ApiError(StatusCode::BAD_REQUEST, msg.into())
}

pub fn not_found(msg: impl Into<String>) -> ApiError {
    ApiError(StatusCode::NOT_FOUND, msg.into())
}

pub fn conflict(msg: impl Into<String>) -> ApiError {
    ApiError(StatusCode::CONFLICT, msg.into())
}

/// Usuario con sesión válida; si no la hay, 401.
pub struct CurrentUser(pub User);
/// Usuario si hay sesión (las reuniones admiten invitados sin cuenta).
pub struct MaybeUser(pub Option<User>);

async fn session_user(parts: &Parts, state: &AppState) -> ApiResult<Option<User>> {
    if let Some(k) = parts.extensions.get::<KeyAuth>() {
        return Ok(Some(k.user.clone()));
    }
    let jar = CookieJar::from_headers(&parts.headers);
    match jar.get(SESSION_COOKIE) {
        // Aplica también la política «Exigir verificación en dos pasos» (ver security.rs).
        Some(c) => security::cookie_user(state, c.value(), parts.uri.path()).await,
        None => Ok(None),
    }
}

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        session_user(parts, state)
            .await?
            .map(CurrentUser)
            .ok_or_else(|| ApiError(StatusCode::UNAUTHORIZED, "Inicia sesión para continuar".into()))
    }
}

/// Usuario administrador; si no lo es, 403.
pub struct AdminUser(pub User);

impl FromRequestParts<AppState> for AdminUser {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        let CurrentUser(u) = CurrentUser::from_request_parts(parts, state).await?;
        if !u.is_admin {
            return Err(ApiError(StatusCode::FORBIDDEN, "Solo los administradores pueden hacer esto".into()));
        }
        Ok(AdminUser(u))
    }
}

impl FromRequestParts<AppState> for MaybeUser {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        Ok(MaybeUser(session_user(parts, state).await?))
    }
}

pub const KEY_RATE_PER_MIN: u32 = 120;

pub(crate) fn bearer(headers: &axum::http::HeaderMap) -> Option<&str> {
    headers.get(header::AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ").map(str::trim)
}

/// `Authorization: Bearer obk_…`: autentica la clave, aplica su alcance y el límite de peticiones,
/// y deja `KeyAuth` en la petición para los extractores. Otros Bearer (p. ej. el secreto de
/// `/api/inbound`) se dejan pasar sin tocar.
async fn api_key_auth(axum::extract::State(st): axum::extract::State<AppState>, mut req: Request, next: Next) -> Response {
    let Some(token) = bearer(req.headers()).filter(|t| apikeys::looks_like_key(t)).map(str::to_string) else {
        return next.run(req).await;
    };
    let key = match apikeys::authenticate(&st.db, &token).await {
        Ok(Some(k)) => k,
        Ok(None) => return ApiError(StatusCode::UNAUTHORIZED, "Clave de API no válida o caducada".into()).into_response(),
        Err(e) => return ApiError::from(e).into_response(),
    };
    let path = req.uri().path();
    let path = path.strip_prefix("/api").unwrap_or(path);
    match apikeys::check(req.method().as_str(), path, key.scope) {
        Ok(()) => {}
        Err(apikeys::Denied::WebOnly) => {
            return ApiError(StatusCode::FORBIDDEN, "Esto solo se puede hacer desde la web, no con una clave de API".into()).into_response();
        }
        Err(apikeys::Denied::Scope) => {
            return ApiError(
                StatusCode::FORBIDDEN,
                format!("La clave de API no tiene permiso para esto (alcance: {})", key.scope.as_str()),
            )
            .into_response();
        }
    }
    {
        let mut hits = st.key_hits.lock().expect("mutex sano");
        let now = crate::util::now();
        let e = hits.entry(key.key_id.clone()).or_insert((0, now));
        if now - e.1 >= 60 {
            *e = (0, now);
        }
        e.0 += 1;
        if e.0 > KEY_RATE_PER_MIN {
            return ApiError(StatusCode::TOO_MANY_REQUESTS, "Demasiadas peticiones con esta clave. Espera un minuto.".into()).into_response();
        }
    }
    req.extensions_mut().insert(key);
    next.run(req).await
}

// ---------- Errores de axum con la forma de la API ----------

/// Detalle de serde (`campo: missing field `x` at line 1 column 2`) → texto en español.
fn serde_detail(detail: &str) -> String {
    let d = detail.trim();
    // Quitar «at line N column M».
    let d = d.rsplit_once(" at line ").map_or(d, |(a, _)| a).trim();
    // Ruta del campo que añade axum delante (`ajustes.max: invalid type…`).
    let (path, rest) = match d.split_once(": ") {
        Some((p, r)) if !p.is_empty() && !p.contains(' ') => (Some(p), r),
        _ => (None, d),
    };
    let tick = |s: &str| s.split('`').nth(1).map(str::to_string);
    let what = if let Some(f) = rest.strip_prefix("missing field ").and_then(tick) {
        return format!("falta el campo «{f}»");
    } else if rest.starts_with("unknown variant") {
        match tick(rest) {
            Some(v) => format!("valor no permitido «{v}»"),
            None => "valor no permitido".into(),
        }
    } else if rest.starts_with("invalid type") {
        "tipo de dato no válido".into()
    } else if rest.starts_with("invalid value") || rest.starts_with("invalid length") {
        "valor no válido".into()
    } else if rest.starts_with("unknown field") {
        match tick(rest) {
            Some(v) => format!("campo desconocido «{v}»"),
            None => "campo desconocido".into(),
        }
    } else if rest.starts_with("EOF while parsing") {
        "el JSON está incompleto".into()
    } else {
        "formato no válido".into()
    };
    match path {
        Some(p) => format!("{what} en «{p}»"),
        None => what,
    }
}

/// Error de serde (en inglés) → texto en español para el usuario.
pub fn serde_message(detail: &str) -> String {
    serde_detail(detail)
}

/// Mensaje en español para un rechazo de axum (cuerpo en texto plano) según el código y su detalle.
pub fn rejection_message(status: StatusCode, detail: &str) -> String {
    let d = detail.trim();
    match status {
        StatusCode::UNSUPPORTED_MEDIA_TYPE => "Envía el cuerpo en JSON, con la cabecera «Content-Type: application/json»".into(),
        StatusCode::PAYLOAD_TOO_LARGE => "La petición es demasiado grande".into(),
        StatusCode::METHOD_NOT_ALLOWED => "Método no permitido en esta ruta".into(),
        StatusCode::UNPROCESSABLE_ENTITY => match d.split_once("target type: ") {
            Some((_, r)) => format!("Datos no válidos: {}", serde_detail(r)),
            None => "Datos no válidos".into(),
        },
        StatusCode::BAD_REQUEST if d.contains("length limit exceeded") => "La petición es demasiado grande".into(),
        StatusCode::BAD_REQUEST if d.contains("parse the request body as JSON") => match d.split_once("JSON: ") {
            Some((_, r)) => format!("El cuerpo no es JSON válido: {}", serde_detail(r)),
            None => "El cuerpo no es JSON válido".into(),
        },
        StatusCode::BAD_REQUEST if d.starts_with("Failed to deserialize query string") => match d.split_once("query string: ") {
            Some((_, r)) => format!("Parámetros de la URL no válidos: {}", serde_detail(r)),
            None => "Parámetros de la URL no válidos".into(),
        },
        StatusCode::BAD_REQUEST if d.contains("WebSocket") || d.contains("Connection header") || d.contains("Upgrade") => {
            "Esta ruta solo acepta conexiones WebSocket".into()
        }
        StatusCode::BAD_REQUEST if d.contains("path") || d.contains("URL") => "Ruta no válida".into(),
        _ => "Petición no válida".into(),
    }
}

/// Convierte las respuestas de error 4xx que no son JSON (rechazos de los extractores de axum: 400, 405,
/// 413, 415, 422…, que vienen en texto plano o vacías) a la forma de la API: `{"error": "..."}` en español.
/// Conserva el código y las cabeceras útiles (`Allow`, `Retry-After`, `Content-Range`).
async fn json_errors(req: Request, next: Next) -> Response {
    let res = next.run(req).await;
    let status = res.status();
    if !status.is_client_error() {
        return res;
    }
    let ct = res.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
    if !(ct.is_empty() || ct.starts_with("text/plain")) {
        return res;
    }
    let (parts, body) = res.into_parts();
    let bytes = axum::body::to_bytes(body, 64 * 1024).await.unwrap_or_default();
    let msg = rejection_message(status, &String::from_utf8_lossy(&bytes));
    let mut out = ApiError(status, msg).into_response();
    for h in [header::ALLOW, header::RETRY_AFTER, header::WWW_AUTHENTICATE, header::CONTENT_RANGE] {
        if let Some(v) = parts.headers.get(&h) {
            out.headers_mut().insert(h, v.clone());
        }
    }
    out
}

/// Cuerpo JSON opcional: sin cuerpo (vacío, con o sin `Content-Type`) → `None`. Con cuerpo, debe ser JSON
/// (415 si el `Content-Type` dice otra cosa; 400/422 si no se entiende), con errores en la forma de la API.
pub struct OptionalJson<T>(pub Option<T>);

impl<T: serde::de::DeserializeOwned, S: Send + Sync> axum::extract::FromRequest<S> for OptionalJson<T> {
    type Rejection = ApiError;
    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        let ct = req.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).map(|v| v.to_ascii_lowercase());
        let bytes = axum::body::Bytes::from_request(req, state)
            .await
            .map_err(|e| ApiError(e.status(), rejection_message(e.status(), &e.body_text())))?;
        if bytes.iter().all(u8::is_ascii_whitespace) {
            return Ok(Self(None));
        }
        if ct.is_some_and(|c| !(c.starts_with("application/json") || (c.starts_with("application/") && c.contains("+json")))) {
            return Err(ApiError(StatusCode::UNSUPPORTED_MEDIA_TYPE, rejection_message(StatusCode::UNSUPPORTED_MEDIA_TYPE, "")));
        }
        let mut de = serde_json::Deserializer::from_slice(&bytes);
        match serde_path_to_error_lite(&mut de) {
            Ok(v) => Ok(Self(Some(v))),
            Err(e) if e.is_syntax() || e.is_eof() => Err(bad(format!("El cuerpo no es JSON válido: {}", serde_detail(&e.to_string())))),
            Err(e) => Err(ApiError(StatusCode::UNPROCESSABLE_ENTITY, format!("Datos no válidos: {}", serde_detail(&e.to_string())))),
        }
    }
}

fn serde_path_to_error_lite<T: serde::de::DeserializeOwned>(de: &mut serde_json::Deserializer<serde_json::de::SliceRead<'_>>) -> Result<T, serde_json::Error> {
    let v = T::deserialize(&mut *de)?;
    de.end()?;
    Ok(v)
}

/// Defensa CSRF: una petición que modifica algo desde otro sitio (por `Origin` o `Sec-Fetch-Site`) se
/// rechaza; las claves de API (`Bearer`) no llevan cookie y pasan (ver `crate::trust::csrf_ok`).
/// (Además la cookie es SameSite=Lax y los cuerpos son JSON.)
async fn same_origin(axum::extract::State(hosts): axum::extract::State<Arc<crate::trust::Hosts>>, req: Request, next: Next) -> Response {
    if !crate::trust::csrf_ok(req.method(), req.headers(), &hosts) {
        return ApiError(StatusCode::FORBIDDEN, "Origen no permitido".into()).into_response();
    }
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    h.insert("referrer-policy", HeaderValue::from_static("same-origin"));
    res
}

pub fn router(state: AppState) -> Router {
    // Nombres de host aceptados (RUSTMAIL_TRUSTED_HOSTS o el de base_url; ver crate::trust).
    let trusted_hosts = Arc::new(crate::trust::Hosts::from_env(&state.cfg.base_url));
    let api = Router::new()
        .route("/auth/login", post(auth::login))
        .route("/auth/logout", post(auth::logout))
        .route("/auth/me", get(auth::me))
        .route("/setup", get(account::setup_status).post(account::setup))
        .route("/account", patch(account::update))
        .route("/account/password", post(account::change_password))
        .route("/account/sessions/revoke-others", post(account::revoke_others))
        // Seguridad del inicio de sesión (ver security.rs): segundo paso, llaves de acceso, sesiones y política.
        .route("/auth/mfa/totp", post(security::mfa_totp))
        .route("/auth/mfa/recovery", post(security::mfa_recovery))
        .route("/auth/mfa/passkey/start", post(security::mfa_passkey_start))
        .route("/auth/mfa/passkey/finish", post(security::mfa_passkey_finish))
        .route("/auth/passkey/start", post(security::passkey_login_start))
        .route("/auth/passkey/finish", post(security::passkey_login_finish))
        .route("/account/security", get(security::overview))
        .route("/account/security/totp/start", post(security::totp_start))
        .route("/account/security/totp/confirm", post(security::totp_confirm))
        .route("/account/security/totp/disable", post(security::totp_disable))
        .route("/account/security/recovery-codes", post(security::recovery_regenerate))
        .route("/account/security/passkeys/register/start", post(security::passkey_register_start))
        .route("/account/security/passkeys/register/finish", post(security::passkey_register_finish))
        .route("/account/security/passkeys/{id}", patch(security::passkey_rename).delete(security::passkey_delete))
        .route("/account/security/trusted-devices", delete(security::trusted_revoke))
        .route("/account/sessions", get(security::sessions))
        .route("/account/sessions/{id}", delete(security::session_revoke))
        .route("/admin/security", get(security::admin_overview))
        .route("/admin/security/policy", axum::routing::put(security::admin_set_policy))
        .route("/admin/security/users/{id}/reset", post(security::admin_reset))
        // Límites de envío de la organización (ver crate::send_limits).
        .route("/admin/security/send-limits", get(send_limits::admin_get).put(send_limits::admin_put))
        .route("/mail/send-limits", get(send_limits::user_get))
        .route("/account/api-keys", get(account::list_keys).post(account::create_key))
        .route("/account/api-keys/{id}", delete(account::revoke_key))
        .route("/openapi.json", get(openapi))
        .route("/admin/overview", get(admin::overview))
        .route("/admin/domains", get(admin::list_domains).post(admin::create_domain))
        .route("/admin/domains/{id}", patch(admin::update_domain).delete(admin::delete_domain))
        .route("/admin/domains/{id}/dns", get(admin::domain_dns))
        .route("/admin/domains/{id}/cloudflare", get(cloudflare::domain_status))
        .route("/admin/domains/{id}/cloudflare/receive", post(cloudflare::setup_receive))
        .route("/admin/domains/{id}/cloudflare/send", post(cloudflare::setup_send))
        .route("/admin/cloudflare", get(cloudflare::get_connection).put(cloudflare::connect).delete(cloudflare::disconnect))
        .route("/admin/ai", get(ai::admin_get).put(ai::admin_put))
        .route("/admin/ai/test", post(ai::admin_test))
        .route("/admin/ai/models", post(ai::admin_models))
        .route("/ai/status", get(ai::status))
        .route("/ai/settings", get(ai::user_get).put(ai::user_put))
        .route("/ai/settings/test", post(ai::user_test))
        .route("/ai/settings/models", post(ai::user_models))
        // IA para organizar y avisar (ver ai_organize.rs).
        .route("/ai/organize/settings", get(ai_organize::get_settings).put(ai_organize::put_settings))
        .route("/ai/organize/threads", get(ai_organize::threads_info))
        .route("/ai/organize/priority", get(ai_organize::priority))
        .route("/ai/organize/notify", get(ai_organize::notify))
        .route("/ai/organize/triage/backfill", post(ai_organize::backfill))
        .route("/ai/organize/rules", get(ai_organize::list_rules).post(ai_organize::create_rule))
        .route("/ai/organize/rules/preview", post(ai_organize::preview_rule))
        .route("/ai/organize/rules/{id}", patch(ai_organize::update_rule).delete(ai_organize::delete_rule))
        .route("/ai/organize/digest", get(ai_organize::get_digest))
        .route("/ai/organize/digest/now", post(ai_organize::digest_now))
        .route("/ai/organize/followups", get(ai_organize::list_followups))
        .route("/ai/organize/followups/scan", post(ai_organize::scan_followups))
        .route("/ai/organize/followups/{id}/dismiss", post(ai_organize::dismiss_followup))
        .route("/ai/organize/search", post(ai_organize::search))
        .route("/ai/organize/cleanup", get(ai_organize::cleanup))
        .route("/ai/organize/cleanup/archive", post(ai_organize::cleanup_archive))
        // Asistente RustMail (ver ai_agent.rs): conversaciones, respuesta en SSE y acciones por confirmar.
        .route("/ai/assistant/conversations", get(ai_agent::list).post(ai_agent::create))
        .route("/ai/assistant/conversations/{id}", get(ai_agent::get).patch(ai_agent::rename).delete(ai_agent::remove))
        .route("/ai/assistant/conversations/{id}/messages", post(ai_agent::post_message))
        .route("/ai/assistant/actions/{id}", post(ai_agent::decide))
        // IA para escribir (ver ai_write.rs): solo devuelve texto; nada se envía ni se crea solo.
        .route("/ai/write/compose", post(ai_write::compose))
        .route("/ai/write/rewrite", post(ai_write::rewrite))
        .route("/ai/write/threads/{id}/quick-replies", post(ai_write::quick_replies))
        .route("/ai/write/threads/{id}/summary", get(ai_write::summary_get).post(ai_write::summary))
        .route("/ai/write/messages/{id}/translate", post(ai_write::translate))
        .route("/ai/write/messages/{id}/actions", post(ai_write::actions))
        .route("/admin/users", get(admin::list_users).post(admin::create_user))
        .route("/admin/users/{id}", patch(admin::update_user).delete(admin::delete_user))
        .route("/admin/aliases", get(admin::list_aliases).post(admin::create_alias))
        .route("/admin/aliases/{id}", patch(admin::update_alias).delete(admin::delete_alias))
        .route("/admin/settings", get(admin::get_settings).put(admin::put_settings))
        .route("/admin/settings/relay-test", post(admin::relay_test))
        .route("/admin/settings/inbound-secret", post(admin::rotate_inbound_secret))
        .route("/admin/queue", get(admin::queue))
        .route("/admin/queue/{id}/retry", post(admin::retry_job))
        .route(
            "/inbound",
            post(inbound::receive).layer(DefaultBodyLimit::max(state.cfg.max_message_bytes + 64 * 1024)),
        )
        .route("/mail/threads", get(mail::list_threads))
        .route("/mail/threads/actions", post(mail::thread_actions))
        .route("/mail/threads/{id}", get(mail::get_thread))
        .route("/mail/messages/{id}", patch(mail::patch_message))
        .route("/mail/messages/{id}/attachments/{index}", get(mail::attachment))
        .route("/mail/send", post(mail::send))
        // Redactar: borradores, adjuntos, firmas, plantillas, alias, contactos y envío diferido.
        .route("/mail/compose/settings", get(compose::get_settings).put(compose::put_settings))
        .route("/mail/signatures", get(compose::list_signatures).post(compose::create_signature).layer(DefaultBodyLimit::max(compose::SIGNATURE_BODY_LIMIT)))
        .route(
            "/mail/signatures/{id}",
            patch(compose::update_signature).delete(compose::delete_signature).layer(DefaultBodyLimit::max(compose::SIGNATURE_BODY_LIMIT)),
        )
        // Imágenes de las firmas (ver crate::signature_images): subir, listar, ver (solo su dueño) y borrar.
        .route(
            "/mail/signature-images",
            get(compose::list_signature_images).post(compose::upload_signature_image).layer(DefaultBodyLimit::max(compose::SIG_IMAGE_BODY_LIMIT)),
        )
        .route("/mail/signature-images/{id}", get(compose::get_signature_image).delete(compose::delete_signature_image))
        .route("/mail/messages/{id}/inline/{cid}", get(mail::inline_image))
        .route("/mail/templates", get(compose::list_templates).post(compose::create_template))
        .route("/mail/templates/{id}", patch(compose::update_template).delete(compose::delete_template))
        .route("/mail/identities", get(compose::identities))
        .route("/mail/contacts", get(compose::contacts))
        .route(
            "/mail/uploads",
            post(compose::upload).layer(DefaultBodyLimit::max(state.cfg.max_message_bytes / 3 * 4 + 64 * 1024)),
        )
        .route("/mail/uploads/from-message", post(compose::upload_from_message))
        .route("/mail/uploads/{id}", get(compose::get_upload).delete(compose::delete_upload))
        .route("/mail/drafts", get(compose::list_drafts).post(compose::create_draft))
        .route("/mail/drafts/counts", get(compose::draft_counts))
        .route("/mail/drafts/{id}", get(compose::get_draft).put(compose::update_draft).delete(compose::delete_draft))
        .route("/mail/drafts/{id}/send", post(compose::send_draft))
        .route("/mail/drafts/{id}/cancel", post(compose::cancel_draft))
        // Correo protegido con contraseña, caducidad (ver protected.rs) y alias aleatorios (hidden_aliases.rs).
        .merge(protected::routes(&state))
        .merge(hidden_aliases::routes())
        .route("/mail/counts", get(mail::counts))
        .route("/mail/labels", get(mailbox::list_labels).post(mailbox::create_label))
        .route("/mail/labels/{id}", patch(mailbox::update_label).delete(mailbox::delete_label))
        // Gestión del buzón (ver mailbox.rs): preferencias, filtros, bloqueos, reenvío, respuesta automática.
        .route("/mail/prefs", get(mailbox::get_prefs).put(mailbox::put_prefs))
        .route("/mail/threads/state", post(mailbox::thread_state_action))
        .route("/mail/filters", get(mailbox::list_filters).post(mailbox::create_filter))
        .route("/mail/filters/preview", post(mailbox::preview_filter))
        .route("/mail/filters/{id}", patch(mailbox::update_filter).delete(mailbox::delete_filter))
        .route("/mail/blocked", get(mailbox::list_blocked).post(mailbox::block_sender))
        .route("/mail/blocked/{id}", delete(mailbox::unblock_sender))
        .route("/mail/forwarding", get(mailbox::get_forwarding).put(mailbox::put_forwarding))
        .route("/mail/forwarding/addresses", post(mailbox::add_forwarding_address))
        .route("/mail/forwarding/addresses/{id}", delete(mailbox::delete_forwarding_address))
        .route("/mail/forwarding/addresses/{id}/verify", post(mailbox::verify_forwarding_address))
        .route("/mail/forwarding/addresses/{id}/resend", post(mailbox::resend_forwarding_code))
        .route("/mail/vacation", get(mailbox::get_vacation).put(mailbox::put_vacation))
        .route("/calendar/events", get(calendar::list).post(calendar::create))
        .route("/calendar/events/{id}", patch(calendar::update).delete(calendar::remove))
        // Tareas (ver tasks.rs): listas, tareas, mover/reordenar, completar y borrar completadas.
        .route("/tasks/lists", get(tasks::lists).post(tasks::create_list))
        .route("/tasks/lists/{id}", patch(tasks::update_list).delete(tasks::delete_list))
        .route("/tasks/lists/{id}/clear-completed", post(tasks::clear_completed))
        .route("/tasks", get(tasks::list).post(tasks::create))
        .route("/tasks/{id}", get(tasks::get).patch(tasks::update).delete(tasks::remove))
        .route("/tasks/{id}/move", post(tasks::move_task))
        .route("/tasks/{id}/complete", post(tasks::complete))
        .route("/tasks/{id}/uncomplete", post(tasks::uncomplete))
        // RustMail Drive (ver drive.rs y crate::drive): archivos, carpetas, compartir, enlaces y almacenamiento.
        .route("/drive/items", get(drive::list))
        .route("/drive/items/actions", post(drive::actions))
        .route("/drive/items/{id}", get(drive::get_item).patch(drive::patch_item).delete(drive::delete_item))
        .route("/drive/items/{id}/content", get(drive::content).put(drive::put_content).layer(DefaultBodyLimit::disable()))
        .route("/drive/items/{id}/trash", post(drive::trash_item))
        .route("/drive/items/{id}/restore", post(drive::restore_item))
        .route("/drive/items/{id}/copy", post(drive::copy_item))
        .route("/drive/items/{id}/versions", get(drive::versions))
        .route("/drive/items/{id}/activity", get(drive::activity))
        .route("/drive/items/{id}/shares", get(drive::get_shares).post(drive::add_share))
        .route("/drive/items/{id}/shares/{share_id}", patch(drive::update_share).delete(drive::delete_share))
        .route("/drive/items/{id}/link", put(drive::put_link))
        .route("/drive/items/{id}/mail-upload", post(drive::to_mail_upload))
        .route("/drive/folders", post(drive::create_folder))
        .route("/drive/files", post(drive::upload).layer(DefaultBodyLimit::disable()))
        .route("/drive/files/base64", post(drive::upload_base64).layer(DefaultBodyLimit::max(drive::MAX_BASE64_BYTES / 3 * 4 + 64 * 1024)))
        .route("/drive/uploads", post(drive::upload_start))
        .route("/drive/uploads/{id}", get(drive::upload_status).put(drive::upload_chunk).delete(drive::upload_cancel).layer(DefaultBodyLimit::disable()))
        .route("/drive/uploads/{id}/complete", post(drive::upload_complete))
        .route("/drive/from-mail", post(drive::from_mail))
        .route("/drive/shared", get(drive::shared))
        .route("/drive/recent", get(drive::recent))
        .route("/drive/starred", get(drive::starred))
        .route("/drive/trash", get(drive::trash))
        .route("/drive/trash/empty", post(drive::empty_trash))
        .route("/drive/search", get(drive::search))
        .route("/drive/usage", get(drive::usage))
        .route("/drive/people", get(drive::people))
        .route("/drive/public/{token}", get(drive::public_get))
        .route("/drive/public/{token}/content", get(drive::public_content))
        .route("/drive/public/{token}/unlock", post(drive::public_unlock))
        .route("/admin/drive/storage", get(drive::admin_get_storage).put(drive::admin_put_storage))
        .route("/admin/drive/storage/test", post(drive::admin_test_storage))
        .route("/admin/drive/usage", get(drive::admin_usage))
        .route("/admin/drive/quotas/{user_id}", put(drive::admin_put_quota))
        .route("/meet/rooms", get(meet::list_rooms).post(meet::create_room))
        .route("/meet/rooms/{code}", get(meet::get_room).delete(meet::delete_room))
        .route("/meet/ice", get(meet::ice))
        .route("/meet/ws/{code}", get(meet::socket))
        .route("/ws", get(ws::socket))
        // Cifrado del correo entrante: certificado, ACME, MTA-STS, TLS-RPT y DANE (ver mail_tls.rs).
        .merge(mail_tls::routes())
        // Envío desde el propio servidor: modo, límites, comprobaciones, cola directa, DKIM y credenciales.
        .merge(direct_send::routes())
        // Privacidad (ver privacy.rs): proxy de imágenes, preferencias y retención de IP.
        .merge(privacy::routes())
        // Cifrado en reposo (ver encryption.rs): estado, rotación de la clave de datos y copias.
        .merge(encryption::routes())
        // Editores de RustMail: colaboración, comentarios y versiones (ver crate::office).
        .merge(crate::office::http::routes())
        // Bóveda y PGP (ver crate::vault): claves cifradas en el navegador, migración, envío cifrado y contactos.
        .merge(crate::vault::http::routes(&state))
        // Presentaciones: esbozos (MCP), imágenes e IA (ver slides.rs).
        .merge(slides::routes())
        .merge(crate::sheets::http::routes())
        // Fotos de perfil (ver avatars.rs y crate::avatars): la propia, la de otro (administración) y verlas.
        .route("/account/avatar", put(avatars::put_own).delete(avatars::delete_own).layer(DefaultBodyLimit::max(avatars::BODY_LIMIT)))
        .route("/admin/users/{id}/avatar", put(avatars::admin_put).delete(avatars::admin_delete).layer(DefaultBodyLimit::max(avatars::BODY_LIMIT)))
        .route("/users/avatars", get(avatars::list))
        .route("/users/{id}/avatar", get(avatars::image))
        .fallback(|| async { not_found("Ruta no encontrada") })
        // Rechazos de axum (JSON mal formado, Content-Type, 405…) con la forma `{"error": …}`.
        .layer(middleware::from_fn(json_errors))
        .layer(middleware::from_fn_with_state(state.clone(), api_key_auth))
        .layer(middleware::from_fn_with_state(trusted_hosts.clone(), same_origin))
        .with_state(state.clone());
    let _ = state.internal.set(api.clone());

    let web = state.cfg.web_dir.clone();
    let spa = ServeDir::new(&web).fallback(ServeFile::new(web.join("index.html")));
    let well_known = mail_tls::well_known().with_state(state.clone());
    let wkd_state = state.clone();
    // Cabeceras de seguridad y security.txt para todo el servidor (ver privacy.rs).
    let (privacy_cfg, privacy_db) = (state.cfg.clone(), state.db.clone());
    let mcp = Router::new()
        .route("/mcp", post(mcp::handle).get(mcp::not_allowed).delete(mcp::not_allowed))
        .with_state(state);
    privacy::wrap(Router::new().nest("/api", api).merge(mcp).merge(well_known).merge(crate::vault::wkd::routes().with_state(wkd_state)).fallback_service(spa), &privacy_cfg, privacy_db)
        // `Host` desconocido → 400 (salvo /.well-known/): ver crate::trust.
        .layer(middleware::from_fn_with_state(trusted_hosts, crate::trust::host_guard))
}

/// Especificación OpenAPI 3.1 de toda la API (fuente: `docs/openapi.json`). La versión de RustMail solo
/// la ven los administradores: a los demás no les sirve y a un atacante le dice qué fallos probar.
async fn openapi(MaybeUser(u): MaybeUser) -> Response {
    let spec = include_str!("../../docs/openapi.json");
    let admin = u.is_some_and(|u| u.is_admin);
    let body = if admin { spec.to_string() } else { hide_version(spec) };
    ([(header::CONTENT_TYPE, "application/json"), (header::CACHE_CONTROL, "private, max-age=300")], body).into_response()
}

/// Cambia `info.version` de la especificación por «-».
fn hide_version(spec: &str) -> String {
    match serde_json::from_str::<serde_json::Value>(spec) {
        Ok(mut v) => {
            v["info"]["version"] = json!("-");
            v.to_string()
        }
        Err(_) => spec.to_string(),
    }
}

/// Para el estado de las rutas que solo devuelven `{ok: true}`.
pub fn ok() -> Json<serde_json::Value> {
    Json(json!({"ok": true}))
}
