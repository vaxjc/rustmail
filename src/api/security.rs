//! Seguridad del inicio de sesión (ver `crate::security`): segundo paso, llaves de acceso,
//! «Seguridad» en la cuenta, sesiones abiertas y la parte de administración.
//!
//! Todo esto es solo con sesión web (ver `apikeys::check`): una clave de API no puede tocarlo.

use super::{auth::session_cookie, bad, not_found, ok, AdminUser, ApiError, ApiResult, AppState, CurrentUser, SESSION_COOKIE};
use crate::{
    security::{self as sec, ClientInfo, SessionLookup},
    users::{self, User},
    util,
};
use axum::{
    extract::{ConnectInfo, FromRequestParts, Path, State},
    http::{header, request::Parts, StatusCode},
    Json,
};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use serde::Deserialize;
use serde_json::{json, Value};
use std::net::SocketAddr;
use webauthn_rs::prelude::{DiscoverableAuthentication, PasskeyAuthentication, PasskeyRegistration, PublicKeyCredential, RegisterPublicKeyCredential};

/// Inicio de sesión pendiente del segundo paso (no es una sesión).
pub const PENDING_COOKIE: &str = "opl";
/// «No volver a preguntar en este dispositivo».
pub const TRUST_COOKIE: &str = "otd";
/// Identificador del navegador, para avisar de inicios de sesión desde uno nuevo.
pub const DEVICE_COOKIE: &str = "odid";
const AUTH_PATH: &str = "/api/auth";

const GENERIC_CODE_ERROR: &str = "El código no es válido. Inténtalo de nuevo.";
const EXPIRED: &str = "La verificación ha caducado. Vuelve a introducir tu contraseña.";
const TOO_MANY: &str = "Demasiados intentos. Prueba de nuevo en unos minutos.";

// ---------- Cliente (IP y navegador) ----------

/// IP y User-Agent de la petición. La IP es la del par TCP; si el par es un proxy de confianza
/// (`RUSTMAIL_TRUSTED_PROXIES`, por defecto solo el propio equipo), la primera de `X-Forwarded-For`
/// empezando por la derecha que no sea otro proxy de confianza (ver `crate::trust`).
pub struct Client(pub ClientInfo);

pub(crate) fn client_info(parts: &Parts) -> ClientInfo {
    let xff = parts.headers.get("x-forwarded-for").and_then(|v| v.to_str().ok());
    let peer = parts.extensions.get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip());
    let ip = crate::trust::client_ip(peer, xff, crate::trust::Proxies::from_env());
    let user_agent = parts.headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).map(|s| util::truncate_chars(s, 400));
    ClientInfo { ip: ip.map(|i| i.to_string()), user_agent }
}

impl FromRequestParts<AppState> for Client {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, _: &AppState) -> Result<Self, Self::Rejection> {
        Ok(Client(client_info(parts)))
    }
}

/// Usuario de la cookie de sesión, aplicando la política de la organización (lo usa el extractor
/// de sesión de `api/mod.rs`). `path` puede llevar o no el prefijo `/api`.
pub(super) async fn cookie_user(st: &AppState, token: &str, path: &str) -> ApiResult<Option<User>> {
    let path = path.strip_prefix("/api").unwrap_or(path);
    match sec::session_user(&st.db, token, path).await? {
        SessionLookup::None => Ok(None),
        SessionLookup::User(u) => Ok(Some(u)),
        SessionLookup::Blocked => Err(ApiError(StatusCode::FORBIDDEN, sec::ENROL_REQUIRED_MSG.into())),
    }
}

// ---------- Cookies ----------

fn auth_cookie(st: &AppState, name: &'static str, value: String, max_age: time::Duration, strict: bool) -> Cookie<'static> {
    Cookie::build((name, value))
        .http_only(true)
        .same_site(if strict { SameSite::Strict } else { SameSite::Lax })
        .secure(st.cfg.secure_cookies)
        .path(AUTH_PATH)
        .max_age(max_age)
        .build()
}

fn remove_pending(jar: CookieJar) -> CookieJar {
    jar.remove(Cookie::build(PENDING_COOKIE).path(AUTH_PATH).build())
}

/// Lo que la web necesita saber de la seguridad del usuario al entrar (y en `/auth/me`).
pub(super) async fn security_summary(st: &AppState, user_id: &str) -> ApiResult<Value> {
    let s = sec::status(&st.db, user_id).await?;
    Ok(json!({"mfa_enabled": s.enabled(), "enrolment": sec::enrolment(&st.db, user_id).await?}))
}

fn keys(email: &str, client: &ClientInfo) -> Vec<String> {
    let mut k = vec![sec::account_key(email)];
    k.extend(sec::ip_key(client.ip.as_deref()));
    k
}

/// Respuesta de los pasos del inicio de sesión. La cookie de sesión (`sid`) va en la primera
/// cabecera `Set-Cookie`, antes que las demás del jar (cuyo orden no está definido): hay clientes
/// sencillos que solo miran la primera.
pub struct LoginReply {
    session: Option<Cookie<'static>>,
    jar: CookieJar,
    pub body: Value,
}

impl axum::response::IntoResponse for LoginReply {
    fn into_response(self) -> axum::response::Response {
        let mut resp = (self.jar, Json(self.body)).into_response();
        if let Some(c) = self.session {
            let headers = resp.headers_mut();
            let rest: Vec<_> = headers.get_all(header::SET_COOKIE).iter().cloned().collect();
            headers.remove(header::SET_COOKIE);
            if let Ok(v) = header::HeaderValue::from_str(&c.encoded().to_string()) {
                headers.append(header::SET_COOKIE, v);
            }
            for v in rest {
                headers.append(header::SET_COOKIE, v);
            }
        }
        resp
    }
}

/// Contraseña correcta (y segundo paso si lo hay): abre la sesión y deja las cookies.
pub(super) async fn complete_login(
    st: &AppState,
    jar: CookieJar,
    client: &ClientInfo,
    user: &User,
    method: &str,
    remember: bool,
) -> ApiResult<LoginReply> {
    let same_browser = sec::seen_browser(&st.db, &user.id, client).await?;
    let token = sec::open_session(&st.db, &user.id, client, method).await?;
    let session = session_cookie(st, token);
    let mut jar = remove_pending(jar);
    sec::clear_failures(&st.db, &sec::account_key(&user.email)).await?;
    if remember {
        let t = sec::trust_device(&st.db, &user.id, client.user_agent.as_deref()).await?;
        jar = jar.add(auth_cookie(st, TRUST_COOKIE, t, time::Duration::days(sec::TRUST_DAYS), true));
        sec::record_event(&st.db, &user.id, None, "device_trusted", client).await?;
    }
    let (device, new_device) = sec::note_device(&st.db, &user.id, jar.get(DEVICE_COOKIE).map(|c| c.value())).await?;
    jar = jar.add(auth_cookie(st, DEVICE_COOKIE, device, time::Duration::days(400), false));
    sec::record_event(&st.db, &user.id, None, &format!("login:{method}"), client).await?;
    if new_device && !same_browser {
        let (browser, os) = sec::describe_agent(client.user_agent.as_deref().unwrap_or(""));
        let text = format!(
            "Hola, {}:\n\nSe ha iniciado sesión en tu cuenta de RustMail desde un dispositivo nuevo.\n\nDispositivo: {browser} en {os}\nDirección IP: {}\nFecha: {}\n\nSi has sido tú, no tienes que hacer nada.\nSi no reconoces este acceso, cambia tu contraseña y cierra las demás sesiones en Configuración de la cuenta → Seguridad.",
            user.name,
            // Con «No registrar IPs» tampoco se escribe en el aviso (queda guardado en el buzón).
            crate::privacy::retention::storable_ip(&st.db, client.ip.as_deref()).await.unwrap_or_else(|| "no registrada".into()),
            sec::when_text(util::now())
        );
        if let Err(e) = sec::notify(&st.ing, user, "Nuevo inicio de sesión en tu cuenta", &text).await {
            tracing::warn!(error = %e, "no se pudo entregar el aviso de nuevo inicio de sesión");
        }
    }
    let summary = security_summary(st, &user.id).await?;
    let mut user_json = serde_json::to_value(user).map_err(anyhow::Error::from)?;
    user_json["avatar_url"] = json!(crate::avatars::url_for(&st.db, &user.id).await?);
    Ok(LoginReply { session: Some(session), jar, body: json!({"user": user_json, "security": summary}) })
}

/// Paso 1 (contraseña) ya superado. Sin segundo factor o desde un dispositivo de confianza → sesión;
/// si no, inicio de sesión pendiente y la lista de métodos disponibles.
pub(super) async fn after_password(st: &AppState, jar: CookieJar, client: &ClientInfo, user: User) -> ApiResult<LoginReply> {
    let s = sec::status(&st.db, &user.id).await?;
    if !s.enabled() {
        return complete_login(st, jar, client, &user, "password", false).await;
    }
    if let Some(t) = jar.get(TRUST_COOKIE) {
        if sec::is_trusted(&st.db, &user.id, t.value()).await? {
            return complete_login(st, jar, client, &user, "password+trusted", false).await;
        }
    }
    let token = sec::pending_create(&st.db, &user.id).await?;
    let mut methods = vec![];
    if s.totp {
        methods.push("totp");
    }
    if s.passkeys > 0 {
        methods.push("passkey");
    }
    if s.recovery_remaining > 0 {
        methods.push("recovery");
    }
    let jar = jar.add(auth_cookie(st, PENDING_COOKIE, token, time::Duration::seconds(sec::PENDING_SECS), true));
    Ok(LoginReply { session: None, jar, body: json!({"mfa_required": true, "methods": methods, "expires_in": sec::PENDING_SECS}) })
}

/// Inicio de sesión pendiente de la cookie → (token, usuario, estado WebAuthn).
async fn pending(st: &AppState, jar: &CookieJar) -> ApiResult<(String, User, Option<String>)> {
    let Some(token) = jar.get(PENDING_COOKIE).map(|c| c.value().to_string()) else {
        return Err(ApiError(StatusCode::UNAUTHORIZED, EXPIRED.into()));
    };
    let Some((user_id, state)) = sec::pending_get(&st.db, &token).await? else {
        return Err(ApiError(StatusCode::UNAUTHORIZED, EXPIRED.into()));
    };
    let Some(user) = sec::user_by_id(&st.db, &user_id).await? else {
        return Err(ApiError(StatusCode::UNAUTHORIZED, EXPIRED.into()));
    };
    Ok((token, user, state))
}

async fn second_step_failed(st: &AppState, token: &str, user: &User, client: &ClientInfo, msg: &str) -> ApiError {
    let res = async {
        sec::pending_fail(&st.db, token).await?;
        sec::record_failure(&st.db, &keys(&user.email, client)).await?;
        sec::record_event(&st.db, &user.id, None, "mfa_failed", client).await
    }
    .await;
    match res {
        Ok(()) => ApiError(StatusCode::UNAUTHORIZED, msg.into()),
        Err(e) => e.into(),
    }
}

#[derive(Deserialize)]
pub struct CodeBody {
    code: String,
    #[serde(default)]
    remember: bool,
}

/// Paso 2 con la app de autenticación.
pub async fn mfa_totp(State(st): State<AppState>, Client(client): Client, jar: CookieJar, Json(b): Json<CodeBody>) -> ApiResult<LoginReply> {
    let (token, user, _) = pending(&st, &jar).await?;
    if sec::throttled(&st.db, &keys(&user.email, &client)).await? {
        return Err(ApiError(StatusCode::TOO_MANY_REQUESTS, TOO_MANY.into()));
    }
    if !sec::totp_verify(&st.db, &user.id, &b.code).await? {
        return Err(second_step_failed(&st, &token, &user, &client, GENERIC_CODE_ERROR).await);
    }
    if !sec::pending_take(&st.db, &token).await? {
        return Err(ApiError(StatusCode::UNAUTHORIZED, EXPIRED.into()));
    }
    complete_login(&st, jar, &client, &user, "totp", b.remember).await
}

/// Paso 2 con un código de recuperación (se gasta).
pub async fn mfa_recovery(State(st): State<AppState>, Client(client): Client, jar: CookieJar, Json(b): Json<CodeBody>) -> ApiResult<LoginReply> {
    let (token, user, _) = pending(&st, &jar).await?;
    if sec::throttled(&st.db, &keys(&user.email, &client)).await? {
        return Err(ApiError(StatusCode::TOO_MANY_REQUESTS, TOO_MANY.into()));
    }
    if !sec::recovery_consume(&st.db, &user.id, &b.code).await? {
        return Err(second_step_failed(&st, &token, &user, &client, GENERIC_CODE_ERROR).await);
    }
    if !sec::pending_take(&st.db, &token).await? {
        return Err(ApiError(StatusCode::UNAUTHORIZED, EXPIRED.into()));
    }
    sec::record_event(&st.db, &user.id, None, "recovery_code_used", &client).await?;
    let remaining = sec::status(&st.db, &user.id).await?.recovery_remaining;
    let mut reply = complete_login(&st, jar, &client, &user, "recovery", b.remember).await?;
    reply.body["recovery_remaining"] = json!(remaining);
    Ok(reply)
}

fn webauthn(st: &AppState) -> ApiResult<webauthn_rs::Webauthn> {
    sec::webauthn(&st.cfg.base_url).map_err(|e| {
        tracing::warn!(error = %e, "llaves de acceso no disponibles con esta URL pública");
        bad("Las llaves de acceso no están disponibles en este servidor (la URL pública necesita un nombre de dominio).")
    })
}

/// Paso 2 con una llave de acceso: opciones para `navigator.credentials.get`.
pub async fn mfa_passkey_start(State(st): State<AppState>, jar: CookieJar) -> ApiResult<Json<Value>> {
    let (token, user, _) = pending(&st, &jar).await?;
    let creds = sec::passkey_creds(&st.db, &user.id).await?;
    if creds.is_empty() {
        return Err(bad("No tienes llaves de acceso. Usa otro método."));
    }
    let wa = webauthn(&st)?;
    let (rcr, state) = wa.start_passkey_authentication(&creds).map_err(|e| anyhow::anyhow!("webauthn: {e:?}"))?;
    sec::pending_set_webauthn(&st.db, &token, &serde_json::to_string(&state).map_err(anyhow::Error::from)?).await?;
    Ok(Json(json!({"options": rcr})))
}

#[derive(Deserialize)]
pub struct PasskeyMfaBody {
    credential: PublicKeyCredential,
    #[serde(default)]
    remember: bool,
}

pub async fn mfa_passkey_finish(
    State(st): State<AppState>,
    Client(client): Client,
    jar: CookieJar,
    Json(b): Json<PasskeyMfaBody>,
) -> ApiResult<LoginReply> {
    let (token, user, state) = pending(&st, &jar).await?;
    if sec::throttled(&st.db, &keys(&user.email, &client)).await? {
        return Err(ApiError(StatusCode::TOO_MANY_REQUESTS, TOO_MANY.into()));
    }
    const FAILED: &str = "No se pudo verificar la llave de acceso. Inténtalo de nuevo.";
    let Some(state) = state.and_then(|s| serde_json::from_str::<PasskeyAuthentication>(&s).ok()) else {
        return Err(second_step_failed(&st, &token, &user, &client, FAILED).await);
    };
    let wa = webauthn(&st)?;
    let res = match wa.finish_passkey_authentication(&b.credential, &state) {
        Ok(r) => r,
        Err(e) => {
            tracing::info!(error = ?e, "llave de acceso rechazada (segundo paso)");
            return Err(second_step_failed(&st, &token, &user, &client, FAILED).await);
        }
    };
    let Some((pk_id, owner, mut pk)) = sec::passkey_by_credential(&st.db, res.cred_id()).await? else {
        return Err(second_step_failed(&st, &token, &user, &client, FAILED).await);
    };
    if owner != user.id {
        return Err(second_step_failed(&st, &token, &user, &client, FAILED).await);
    }
    pk.update_credential(&res);
    sec::passkey_used(&st.db, &pk_id, &pk).await?;
    if !sec::pending_take(&st.db, &token).await? {
        return Err(ApiError(StatusCode::UNAUTHORIZED, EXPIRED.into()));
    }
    complete_login(&st, jar, &client, &user, "password+passkey", b.remember).await
}

/// Iniciar sesión solo con una llave de acceso (botón o autocompletado): opciones para
/// `navigator.credentials.get` sin lista de credenciales (las descubre el navegador).
pub async fn passkey_login_start(State(st): State<AppState>) -> ApiResult<Json<Value>> {
    let wa = webauthn(&st)?;
    let (rcr, state) = wa.start_discoverable_authentication().map_err(|e| anyhow::anyhow!("webauthn: {e:?}"))?;
    let token = sec::ceremony_put(&st.db, "login", None, &serde_json::to_string(&state).map_err(anyhow::Error::from)?).await?;
    Ok(Json(json!({"token": token, "options": rcr})))
}

#[derive(Deserialize)]
pub struct PasskeyLoginBody {
    token: String,
    credential: PublicKeyCredential,
}

pub async fn passkey_login_finish(
    State(st): State<AppState>,
    Client(client): Client,
    jar: CookieJar,
    Json(b): Json<PasskeyLoginBody>,
) -> ApiResult<LoginReply> {
    const FAILED: &str = "No se pudo iniciar sesión con esa llave de acceso.";
    let ip_keys: Vec<String> = sec::ip_key(client.ip.as_deref()).into_iter().collect();
    if sec::throttled(&st.db, &ip_keys).await? {
        return Err(ApiError(StatusCode::TOO_MANY_REQUESTS, TOO_MANY.into()));
    }
    let fail = |st: AppState, keys: Vec<String>| async move {
        match sec::record_failure(&st.db, &keys).await {
            Ok(()) => ApiError(StatusCode::UNAUTHORIZED, FAILED.into()),
            Err(e) => e.into(),
        }
    };
    let Some(state) = sec::ceremony_take(&st.db, "login", &b.token, None).await? else {
        return Err(ApiError(StatusCode::UNAUTHORIZED, "La solicitud ha caducado. Vuelve a intentarlo.".into()));
    };
    let Ok(state) = serde_json::from_str::<DiscoverableAuthentication>(&state) else {
        return Err(fail(st.clone(), ip_keys).await);
    };
    let wa = webauthn(&st)?;
    let Ok((uuid, cred_id)) = wa.identify_discoverable_authentication(&b.credential) else {
        return Err(fail(st.clone(), ip_keys).await);
    };
    let Some(user) = sec::user_by_webauthn_id(&st.db, &uuid).await? else {
        return Err(fail(st.clone(), ip_keys).await);
    };
    let Some((pk_id, owner, mut pk)) = sec::passkey_by_credential(&st.db, cred_id).await? else {
        return Err(fail(st.clone(), ip_keys).await);
    };
    if owner != user.id {
        return Err(fail(st.clone(), ip_keys).await);
    }
    let res = match wa.finish_discoverable_authentication_v2(&b.credential, state, &pk) {
        Ok(r) => r,
        Err(e) => {
            tracing::info!(error = ?e, "llave de acceso rechazada (inicio de sesión)");
            let _ = sec::record_event(&st.db, &user.id, None, "passkey_failed", &client).await;
            return Err(fail(st.clone(), ip_keys).await);
        }
    };
    pk.update_credential(&res);
    sec::passkey_used(&st.db, &pk_id, &pk).await?;
    sqlx::query("UPDATE users SET last_login_at = ? WHERE id = ?").bind(util::now()).bind(&user.id).execute(&st.db).await?;
    // Una llave de acceso ya es un factor fuerte (posesión + verificación del usuario): sin segundo paso.
    complete_login(&st, jar, &client, &user, "passkey", false).await
}

// ---------- Mi cuenta → Seguridad ----------

pub async fn overview(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let s = sec::status(&st.db, &u.id).await?;
    Ok(Json(json!({
        "mfa_enabled": s.enabled(),
        "totp": {"enabled": s.totp, "enabled_at": s.totp_enabled_at},
        "recovery": {"remaining": s.recovery_remaining, "generated_at": s.recovery_generated_at},
        "passkeys": sec::passkeys(&st.db, &u.id).await?,
        "trusted_devices": sec::trusted_count(&st.db, &u.id).await?,
        "enrolment": sec::enrolment(&st.db, &u.id).await?,
        "passkeys_supported": sec::webauthn(&st.cfg.base_url).is_ok(),
        "events": sec::events(&st.db, &u.id, 15).await?,
    })))
}

pub async fn totp_start(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    if sec::status(&st.db, &u.id).await?.totp {
        return Err(super::conflict("La app de autenticación ya está activada. Desactívala primero para cambiar de móvil."));
    }
    let secret = sec::totp_start(&st.db, &u.id).await?;
    let uri = sec::otpauth_uri(&secret, &u.email);
    Ok(Json(json!({"secret": secret, "uri": uri, "qr_svg": sec::qr_svg(&uri)?})))
}

#[derive(Deserialize)]
pub struct ConfirmBody {
    code: String,
}

/// Activa la app de autenticación. Si es el primer segundo factor, devuelve los códigos de recuperación.
pub async fn totp_confirm(State(st): State<AppState>, Client(client): Client, CurrentUser(u): CurrentUser, Json(b): Json<ConfirmBody>) -> ApiResult<Json<Value>> {
    let had = sec::status(&st.db, &u.id).await?;
    if !sec::totp_confirm(&st.db, &u.id, &b.code).await? {
        return Err(bad("El código no coincide. Comprueba la hora del móvil y escribe el código que aparece ahora."));
    }
    sec::record_event(&st.db, &u.id, None, "totp_enabled", &client).await?;
    let codes = if had.recovery_remaining == 0 { Some(sec::recovery_generate(&st.db, &u.id).await?) } else { None };
    Ok(Json(json!({"ok": true, "recovery_codes": codes})))
}

#[derive(Deserialize)]
pub struct PasswordBody {
    password: String,
}

async fn require_password(st: &AppState, u: &User, password: &str) -> ApiResult<()> {
    if !users::password_matches(&st.db, &u.id, password).await? {
        return Err(bad("La contraseña no es correcta"));
    }
    Ok(())
}

/// Ya no queda ningún segundo factor: limpia y avisa por correo.
async fn turned_off(st: &AppState, u: &User, client: &ClientInfo, actor: Option<&str>) -> ApiResult<()> {
    if sec::clear_if_no_factor(&st.db, &u.id).await? {
        sec::record_event(&st.db, &u.id, actor, "mfa_disabled", client).await?;
        let by = if actor.is_some_and(|a| a != u.id) { "Un administrador de tu organización ha restablecido" } else { "Se ha desactivado" };
        let text = format!(
            "Hola, {}:\n\n{by} la verificación en dos pasos de tu cuenta de RustMail ({}).\n\nAhora basta con la contraseña para entrar. Si no has sido tú, cambia tu contraseña y vuelve a activarla en Configuración de la cuenta → Seguridad.",
            u.name,
            sec::when_text(util::now())
        );
        if let Err(e) = sec::notify(&st.ing, u, "La verificación en dos pasos está desactivada", &text).await {
            tracing::warn!(error = %e, "no se pudo entregar el aviso de seguridad");
        }
    }
    Ok(())
}

pub async fn totp_disable(State(st): State<AppState>, Client(client): Client, CurrentUser(u): CurrentUser, Json(b): Json<PasswordBody>) -> ApiResult<Json<Value>> {
    require_password(&st, &u, &b.password).await?;
    sec::totp_disable(&st.db, &u.id).await?;
    sec::record_event(&st.db, &u.id, None, "totp_disabled", &client).await?;
    turned_off(&st, &u, &client, None).await?;
    Ok(ok())
}

pub async fn recovery_regenerate(State(st): State<AppState>, Client(client): Client, CurrentUser(u): CurrentUser, Json(b): Json<PasswordBody>) -> ApiResult<Json<Value>> {
    require_password(&st, &u, &b.password).await?;
    if !sec::status(&st.db, &u.id).await?.enabled() {
        return Err(bad("Activa primero la verificación en dos pasos"));
    }
    let codes = sec::recovery_generate(&st.db, &u.id).await?;
    sec::record_event(&st.db, &u.id, None, "recovery_regenerated", &client).await?;
    Ok(Json(json!({"recovery_codes": codes})))
}

pub async fn passkey_register_start(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let wa = webauthn(&st)?;
    let uuid = sec::webauthn_id(&st.db, &u.id).await?;
    let existing: Vec<_> = sec::passkey_creds(&st.db, &u.id).await?.iter().map(|p| p.cred_id().clone()).collect();
    if existing.len() >= 20 {
        return Err(bad("Has llegado al máximo de 20 llaves de acceso. Elimina alguna."));
    }
    let (ccr, state) = wa
        .start_passkey_registration(uuid, &u.email, &u.name, Some(existing))
        .map_err(|e| anyhow::anyhow!("webauthn: {e:?}"))?;
    let token = sec::ceremony_put(&st.db, "register", Some(&u.id), &serde_json::to_string(&state).map_err(anyhow::Error::from)?).await?;
    let mut options = serde_json::to_value(&ccr).map_err(anyhow::Error::from)?;
    sec::prefer_resident_key(&mut options);
    Ok(Json(json!({"token": token, "options": options})))
}

#[derive(Deserialize)]
pub struct RegisterBody {
    token: String,
    name: String,
    credential: RegisterPublicKeyCredential,
}

fn passkey_name(name: &str) -> ApiResult<String> {
    let n = name.trim();
    if n.is_empty() || n.chars().count() > 60 {
        return Err(bad("El nombre debe tener entre 1 y 60 caracteres"));
    }
    Ok(n.to_string())
}

pub async fn passkey_register_finish(
    State(st): State<AppState>,
    Client(client): Client,
    CurrentUser(u): CurrentUser,
    Json(b): Json<RegisterBody>,
) -> ApiResult<Json<Value>> {
    let name = passkey_name(&b.name)?;
    let Some(state) = sec::ceremony_take(&st.db, "register", &b.token, Some(&u.id)).await? else {
        return Err(bad("La solicitud ha caducado. Vuelve a intentarlo."));
    };
    let state: PasskeyRegistration = serde_json::from_str(&state).map_err(anyhow::Error::from)?;
    let wa = webauthn(&st)?;
    let pk = wa.finish_passkey_registration(&b.credential, &state).map_err(|e| {
        tracing::info!(error = ?e, "alta de llave de acceso rechazada");
        bad("No se pudo registrar la llave de acceso. Inténtalo de nuevo.")
    })?;
    let had = sec::status(&st.db, &u.id).await?;
    let Some(info) = sec::passkey_add(&st.db, &u.id, &name, &pk).await? else {
        return Err(super::conflict("Esa llave de acceso ya está registrada"));
    };
    sec::record_event(&st.db, &u.id, None, "passkey_added", &client).await?;
    let codes = if had.recovery_remaining == 0 { Some(sec::recovery_generate(&st.db, &u.id).await?) } else { None };
    Ok(Json(json!({"passkey": info, "recovery_codes": codes})))
}

#[derive(Deserialize)]
pub struct RenameBody {
    name: String,
}

pub async fn passkey_rename(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>, Json(b): Json<RenameBody>) -> ApiResult<Json<Value>> {
    let name = passkey_name(&b.name)?;
    if !sec::passkey_rename(&st.db, &u.id, &id, &name).await? {
        return Err(not_found("Esa llave de acceso no existe"));
    }
    Ok(ok())
}

pub async fn passkey_delete(State(st): State<AppState>, Client(client): Client, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    if !sec::passkey_delete(&st.db, &u.id, &id).await? {
        return Err(not_found("Esa llave de acceso no existe"));
    }
    sec::record_event(&st.db, &u.id, None, "passkey_removed", &client).await?;
    turned_off(&st, &u, &client, None).await?;
    Ok(ok())
}

pub async fn trusted_revoke(State(st): State<AppState>, Client(client): Client, CurrentUser(u): CurrentUser, jar: CookieJar) -> ApiResult<(CookieJar, Json<Value>)> {
    let n = sec::revoke_trusted(&st.db, &u.id).await?;
    sec::record_event(&st.db, &u.id, None, "trusted_devices_revoked", &client).await?;
    Ok((jar.remove(Cookie::build(TRUST_COOKIE).path(AUTH_PATH).build()), Json(json!({"ok": true, "revoked": n}))))
}

// ---------- Sesiones abiertas ----------

pub async fn sessions(State(st): State<AppState>, CurrentUser(u): CurrentUser, jar: CookieJar) -> ApiResult<Json<Value>> {
    let current = jar.get(SESSION_COOKIE).map(|c| c.value().to_string());
    Ok(Json(json!({"sessions": sec::list_sessions(&st.db, &u.id, current.as_deref()).await?})))
}

pub async fn session_revoke(State(st): State<AppState>, Client(client): Client, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    if !sec::revoke_session(&st.db, &u.id, &id).await? {
        return Err(not_found("Esa sesión ya no existe"));
    }
    sec::record_event(&st.db, &u.id, None, "session_revoked", &client).await?;
    Ok(ok())
}

// ---------- Administración ----------

pub async fn admin_overview(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    let rows: Vec<(String, bool, i64, i64)> = sqlx::query_as(
        "SELECT u.id,
            EXISTS (SELECT 1 FROM user_security s WHERE s.user_id = u.id AND s.totp_secret IS NOT NULL),
            (SELECT COUNT(*) FROM passkeys p WHERE p.user_id = u.id),
            (SELECT COUNT(*) FROM recovery_codes r WHERE r.user_id = u.id AND r.used_at IS NULL)
         FROM users u ORDER BY u.email",
    )
    .fetch_all(&st.db)
    .await?;
    let users: Vec<Value> = rows
        .into_iter()
        .map(|(id, totp, passkeys, recovery)| json!({"id": id, "mfa_enabled": totp || passkeys > 0, "totp": totp, "passkeys": passkeys, "recovery_remaining": recovery}))
        .collect();
    Ok(Json(json!({"policy": sec::policy(&st.db).await?, "users": users})))
}

/// Cambio parcial: lo que no se envía se conserva.
#[derive(Deserialize)]
pub struct PolicyBody {
    require_mfa: Option<bool>,
    grace_days: Option<i64>,
}

pub async fn admin_set_policy(State(st): State<AppState>, AdminUser(me): AdminUser, Client(client): Client, Json(b): Json<PolicyBody>) -> ApiResult<Json<Value>> {
    let cur = sec::policy(&st.db).await?;
    let require_mfa = b.require_mfa.unwrap_or(cur.require_mfa);
    let grace_days = b.grace_days.unwrap_or(cur.grace_days);
    if !(0..=90).contains(&grace_days) {
        return Err(bad("El periodo de gracia debe estar entre 0 y 90 días"));
    }
    let p = sec::set_policy(&st.db, require_mfa, grace_days).await?;
    sec::record_event(&st.db, &me.id, Some(&me.id), if require_mfa { "policy_require_mfa_on" } else { "policy_require_mfa_off" }, &client).await?;
    tracing::info!(admin = %me.email, require = require_mfa, grace = grace_days, "política de verificación en dos pasos cambiada");
    Ok(Json(json!({"policy": p})))
}

/// Quita todos los factores de un usuario (p. ej. ha perdido el móvil). Entrará solo con la
/// contraseña y, si la organización lo exige, tendrá que activar la verificación de nuevo.
pub async fn admin_reset(State(st): State<AppState>, AdminUser(me): AdminUser, Client(client): Client, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let Some(user) = sec::user_by_id(&st.db, &id).await? else {
        return Err(not_found("Ese usuario no existe o está desactivado"));
    };
    let had = sec::status(&st.db, &id).await?.enabled();
    sec::reset_all(&st.db, &id).await?;
    if had {
        turned_off(&st, &user, &client, Some(&me.id)).await?;
    }
    sec::record_event(&st.db, &id, Some(&me.id), "mfa_reset_by_admin", &client).await?;
    tracing::info!(admin = %me.email, user = %user.email, "verificación en dos pasos restablecida");
    Ok(ok())
}
