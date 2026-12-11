//! Privacidad (ver `crate::privacy`): proxy de imágenes, cuerpo de un mensaje con o sin imágenes,
//! preferencias del usuario, ajustes de la organización (retención de IP, `security.txt`) y las
//! cabeceras de seguridad de todo el servidor.

use super::{bad, not_found, AdminUser, ApiError, ApiResult, AppState, CurrentUser, HttpConfig};
use crate::{
    db::Db,
    privacy::{
        content, headers, prefs,
        prefs::RemoteImages,
        proxy::{self, ProxyError},
        retention,
        senders::{self, MsgAuth, SenderReport},
    },
    sanitize, settings,
    users::User,
    util,
};
use axum::{
    body::Body,
    extract::{Path, Query, State},
    http::{header, StatusCode},
    middleware,
    response::{IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::HashSet, sync::Arc};

pub const CONTACT_KEY: &str = "privacy_security_contact";
pub const CONTACT_ENV: &str = "RUSTMAIL_SECURITY_CONTACT";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/mail/proxy", get(image_proxy))
        .route("/mail/messages/{id}/body", get(message_body))
        .route("/mail/privacy", get(get_prefs).put(put_prefs))
        .route("/mail/privacy/senders", post(add_sender))
        .route("/mail/privacy/senders/{address}", delete(remove_sender))
        .route("/admin/privacy", get(admin_get).put(admin_put))
        .route("/admin/privacy/cleanup", post(admin_cleanup))
}

#[derive(Clone)]
struct TxtState {
    db: Db,
    base_url: String,
}

/// Envuelve el router completo: `/.well-known/security.txt` y las cabeceras de seguridad.
pub fn wrap(app: Router, cfg: &HttpConfig, db: Db) -> Router {
    let txt = Router::new()
        .route("/.well-known/security.txt", get(security_txt))
        .with_state(TxtState { db, base_url: cfg.base_url.clone() });
    let policy = Arc::new(headers::HeaderPolicy::from_env(cfg.secure_cookies));
    app.merge(txt).layer(middleware::from_fn_with_state(policy, headers::security_headers))
}

// ---------- Renderizado de mensajes ----------

/// Lo necesario para mostrar los mensajes de un usuario: se prepara una vez por conversación.
pub(crate) struct Renderer {
    secret: String,
    mailbox_id: String,
    prefs: prefs::Prefs,
    allowed: HashSet<String>,
    senders: senders::Context,
}

impl Renderer {
    pub(crate) async fn new(db: &Db, u: &User) -> ApiResult<Self> {
        Ok(Self {
            secret: proxy::secret(db).await?,
            mailbox_id: u.mailbox_id.clone(),
            prefs: prefs::get(db, &u.id).await?,
            allowed: prefs::allowed_senders(db, &u.id).await?.into_iter().collect(),
            senders: senders::context(db, &u.mailbox_id, &u.email).await?,
        })
    }

    /// HTML listo para el visor y el informe de privacidad. `show`: el usuario pulsó «Mostrar imágenes».
    pub(crate) fn html(&self, raw_html: &str, from: &str, show: bool) -> (String, Value) {
        let mode = self.prefs.remote_images;
        let sender_allowed = self.allowed.contains(&util::normalize_address(from));
        let load = match mode {
            RemoteImages::Proxy => true,
            RemoteImages::Ask => show || sender_allowed,
            RemoteImages::Never => sender_allowed,
        };
        let proxy = |u: &str| proxy::proxy_url(&self.secret, &self.mailbox_id, u);
        let (html, r) = content::process(&sanitize::clean_email_html(raw_html), &content::Options { load_images: load, proxy: &proxy });
        let mut v = serde_json::to_value(&r).unwrap_or_default();
        v["mode"] = json!(mode.as_str());
        v["sender_allowed"] = json!(sender_allowed);
        v["can_show"] = json!(mode == RemoteImages::Ask);
        (html, v)
    }

    pub(crate) async fn sender(&self, db: &Db, message_id: &str, m: &MsgAuth<'_>, received_at: i64) -> ApiResult<Option<SenderReport>> {
        let seen = senders::seen_before(db, &self.mailbox_id, message_id, m.from, received_at).await?;
        Ok(senders::assess(&self.senders, m, seen))
    }
}

#[derive(Deserialize)]
pub struct BodyParams {
    images: Option<String>,
}

/// Cuerpo HTML de un mensaje (p. ej. tras pulsar «Mostrar imágenes»).
pub async fn message_body(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>, Query(p): Query<BodyParams>) -> ApiResult<Json<Value>> {
    let row: Option<(Option<String>, String)> = sqlx::query_as("SELECT html_body, from_addr FROM messages WHERE id = ? AND mailbox_id = ?")
        .bind(&id)
        .bind(&u.mailbox_id)
        .fetch_optional(&st.db)
        .await?;
    let (html, from) = row.ok_or_else(|| not_found("Mensaje no encontrado"))?;
    let r = Renderer::new(&st.db, &u).await?;
    let (html, privacy) = match html {
        Some(h) => {
            let (h, p) = r.html(&h, &from, p.images.as_deref() == Some("show"));
            (Some(h), p)
        }
        None => (None, Value::Null),
    };
    Ok(Json(json!({"html_body": html, "privacy": privacy})))
}

// ---------- Proxy de imágenes ----------

#[derive(Deserialize)]
pub struct ProxyParams {
    u: Option<String>,
    sig: Option<String>,
}

pub async fn image_proxy(State(st): State<AppState>, CurrentUser(u): CurrentUser, Query(p): Query<ProxyParams>) -> ApiResult<Response> {
    // Faltan parámetros: petición mal formada (400). Una firma presente pero falsa es 403 (más abajo).
    let (Some(enc), Some(sig)) = (p.u.filter(|v| !v.is_empty()), p.sig.filter(|v| !v.is_empty())) else {
        return Err(bad("Faltan los parámetros «u» (URL) y «sig» (firma)"));
    };
    let url = proxy::decode_param(&enc).ok_or_else(|| bad("URL no válida"))?;
    let secret = proxy::secret(&st.db).await?;
    if !proxy::verify(&secret, &u.mailbox_id, &url, &sig) {
        return Err(ApiError(StatusCode::FORBIDDEN, "Firma no válida".into()));
    }
    let allow = proxy::allow_list(&st.db).await;
    match proxy::fetch(&url, &allow).await {
        Ok(f) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, f.content_type)
            .header(header::CACHE_CONTROL, "private, max-age=86400")
            .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
            .header(header::CONTENT_SECURITY_POLICY, "default-src 'none'; sandbox; frame-ancestors 'none'")
            .header(header::CONTENT_DISPOSITION, "inline; filename=\"imagen\"")
            .header(header::REFERRER_POLICY, "no-referrer")
            .header("cross-origin-resource-policy", "same-origin")
            .body(Body::from(f.body))
            .map_err(|e| ApiError::from(anyhow::Error::from(e))),
        Err(e) => {
            let code = match e {
                ProxyError::BadUrl => StatusCode::BAD_REQUEST,
                ProxyError::Forbidden => StatusCode::FORBIDDEN,
                ProxyError::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
                ProxyError::NotImage => StatusCode::UNSUPPORTED_MEDIA_TYPE,
                ProxyError::Upstream(_) => StatusCode::BAD_GATEWAY,
            };
            Err(ApiError(code, e.to_string()))
        }
    }
}

// ---------- Preferencias del usuario ----------

async fn prefs_json(db: &Db, u: &User) -> ApiResult<Value> {
    let p = prefs::get(db, &u.id).await?;
    Ok(json!({
        "remote_images": p.remote_images,
        "confirm_links": p.confirm_links,
        "allowed_senders": prefs::allowed_senders(db, &u.id).await?,
    }))
}

pub async fn get_prefs(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    Ok(Json(prefs_json(&st.db, &u).await?))
}

#[derive(Deserialize)]
pub struct PrefsBody {
    remote_images: Option<String>,
    confirm_links: Option<bool>,
}

pub async fn put_prefs(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<PrefsBody>) -> ApiResult<Json<Value>> {
    let mut p = prefs::get(&st.db, &u.id).await?;
    if let Some(r) = b.remote_images {
        if !matches!(r.as_str(), "proxy" | "ask" | "never") {
            return Err(bad("Opción de imágenes remotas no válida"));
        }
        p.remote_images = RemoteImages::parse(&r);
    }
    if let Some(c) = b.confirm_links {
        p.confirm_links = c;
    }
    prefs::set(&st.db, &u.id, &p).await?;
    Ok(Json(prefs_json(&st.db, &u).await?))
}

#[derive(Deserialize)]
pub struct SenderBody {
    address: String,
}

pub async fn add_sender(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<SenderBody>) -> ApiResult<Json<Value>> {
    let a = util::normalize_address(&b.address);
    if a.len() > 320 || !a.contains('@') || a.contains(char::is_whitespace) {
        return Err(bad("Dirección no válida"));
    }
    prefs::allow_sender(&st.db, &u.id, &a).await?;
    Ok(Json(prefs_json(&st.db, &u).await?))
}

pub async fn remove_sender(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(address): Path<String>) -> ApiResult<Json<Value>> {
    if !prefs::remove_sender(&st.db, &u.id, &address).await? {
        return Err(not_found("Ese remitente no estaba en la lista"));
    }
    Ok(Json(prefs_json(&st.db, &u).await?))
}

// ---------- Administración ----------

async fn default_contact(db: &Db, base_url: &str) -> String {
    if let Ok(c) = crate::envvar::var(CONTACT_ENV) {
        if !c.trim().is_empty() {
            return c.trim().to_string();
        }
    }
    let first: Option<String> = sqlx::query_scalar("SELECT name FROM domains ORDER BY created_at LIMIT 1").fetch_optional(db).await.ok().flatten();
    let host = first.unwrap_or_else(|| {
        let rest = base_url.split("://").nth(1).unwrap_or(base_url);
        rest.split(['/', ':']).next().unwrap_or("localhost").to_string()
    });
    format!("mailto:security@{host}")
}

async fn contact(db: &Db, base_url: &str) -> String {
    match settings::get::<String>(db, CONTACT_KEY).await.ok().flatten().filter(|c| !c.is_empty()) {
        Some(c) => c,
        None => default_contact(db, base_url).await,
    }
}

async fn security_txt(State(s): State<TxtState>) -> Response {
    let body = headers::security_txt(&contact(&s.db, &s.base_url).await, &s.base_url, util::now());
    ([(header::CONTENT_TYPE, "text/plain; charset=utf-8"), (header::CACHE_CONTROL, "public, max-age=3600")], body).into_response()
}

async fn admin_json(st: &AppState) -> ApiResult<Value> {
    let saved = settings::get::<String>(&st.db, CONTACT_KEY).await?.filter(|c| !c.is_empty());
    Ok(json!({
        "ip_retention_days": retention::retention_days(&st.db).await?,
        "allowed_days": retention::ALLOWED_DAYS,
        "security_contact": saved,
        "security_contact_default": default_contact(&st.db, &st.cfg.base_url).await,
        "hsts": st.cfg.secure_cookies,
        "proxy_private_allowed": !proxy::allow_list(&st.db).await.is_empty(),
    }))
}

pub async fn admin_get(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    Ok(Json(admin_json(&st).await?))
}

#[derive(Deserialize)]
pub struct AdminBody {
    ip_retention_days: Option<i64>,
    /// Cadena vacía = volver al valor por defecto.
    security_contact: Option<String>,
}

fn valid_contact(c: &str) -> bool {
    let c = c.trim();
    if c.len() > 200 || c.chars().any(|ch| ch.is_control() || ch.is_whitespace()) {
        return false;
    }
    if let Some(a) = c.strip_prefix("mailto:") {
        return a.contains('@');
    }
    c.starts_with("https://") || (c.contains('@') && !c.contains(':'))
}

pub async fn admin_put(State(st): State<AppState>, AdminUser(me): AdminUser, Json(b): Json<AdminBody>) -> ApiResult<Json<Value>> {
    if let Some(d) = b.ip_retention_days {
        if !retention::ALLOWED_DAYS.contains(&d) {
            return Err(bad("La retención de IPs debe ser 0, 7, 30 o 90 días"));
        }
        retention::set_retention_days(&st.db, d).await?;
        // Aplicar el nuevo plazo ya, sin esperar a la tarea periódica.
        retention::cleanup(&st.db).await?;
        tracing::info!(admin = %me.email, dias = d, "retención de IPs cambiada");
    }
    if let Some(c) = b.security_contact {
        let c = c.trim().to_string();
        if c.is_empty() {
            settings::remove(&st.db, CONTACT_KEY).await?;
        } else if !valid_contact(&c) {
            return Err(bad("El contacto debe ser una dirección de correo o una URL https://"));
        } else {
            settings::set(&st.db, CONTACT_KEY, &c).await?;
        }
    }
    Ok(Json(admin_json(&st).await?))
}

pub async fn admin_cleanup(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    let c = retention::cleanup(&st.db).await?;
    Ok(Json(json!({"cleaned": c})))
}
