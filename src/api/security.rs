//! Sign-in security (see `crate::security`): second step, passkeys,
//! “Security” in the account, open sessions and the admin part.
//!
//! All of this is web session only (see `apikeys::check`): an API key can't touch it.

use super::{AdminUser, ApiError, ApiResult, AppState, CurrentUser, SESSION_COOKIE, auth::session_cookie, bad, not_found, ok};
use crate::{
    security::{self as sec, ClientInfo, SessionLookup},
    users::{self, User},
    util,
};
use axum::{
    Json,
    extract::{ConnectInfo, FromRequestParts, Path, State},
    http::{StatusCode, header, request::Parts},
};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use serde::Deserialize;
use serde_json::{Value, json};
use std::net::SocketAddr;
use webauthn_rs::prelude::{
    DiscoverableAuthentication, PasskeyAuthentication, PasskeyRegistration, PublicKeyCredential, RegisterPublicKeyCredential,
};

/// Sign-in pending the second step (it isn't a session).
pub const PENDING_COOKIE: &str = "opl";
/// “Don't ask again on this device”.
pub const TRUST_COOKIE: &str = "otd";
/// Browser identifier, to warn about sign-ins from a new one.
pub const DEVICE_COOKIE: &str = "odid";
const AUTH_PATH: &str = "/api/auth";

const GENERIC_CODE_ERROR: &str = "The code isn't valid. Try again.";
const EXPIRED: &str = "The verification has expired. Enter your password again.";
const TOO_MANY: &str = "Too many attempts. Try again in a few minutes.";

// ---------- Client (IP and browser) ----------

/// IP and User-Agent of the request. The IP is the TCP peer's; if the peer is a trusted proxy
/// (`RUSTMAIL_TRUSTED_PROXIES`, by default only this machine), the first one in `X-Forwarded-For`
/// starting from the right that isn't another trusted proxy (see `crate::trust`).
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

/// User from the session cookie, applying the organization's policy (used by the session
/// extractor in `api/mod.rs`). `path` may or may not carry the `/api` prefix.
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

/// What the web app needs to know about the user's security on sign-in (and in `/auth/me`).
pub(super) async fn security_summary(st: &AppState, user_id: &str) -> ApiResult<Value> {
    let s = sec::status(&st.db, user_id).await?;
    Ok(json!({"mfa_enabled": s.enabled(), "enrolment": sec::enrolment(&st.db, user_id).await?}))
}

fn keys(email: &str, client: &ClientInfo) -> Vec<String> {
    let mut k = vec![sec::account_key(email)];
    k.extend(sec::ip_key(client.ip.as_deref()));
    k
}

/// Response of the sign-in steps. The session cookie (`sid`) goes in the first
/// `Set-Cookie` header, before the rest of the jar (whose order isn't defined): some simple
/// clients only look at the first one.
pub struct LoginReply {
    session: Option<Cookie<'static>>,
    jar: CookieJar,
    pub body: Value,
}

/// Puts the session cookie first among the `Set-Cookie` headers.
fn session_first(mut resp: axum::response::Response, session: Option<Cookie<'static>>) -> axum::response::Response {
    if let Some(c) = session {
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

impl LoginReply {
    /// The same cookies with a redirect instead of JSON (single sign-on comes back through the browser).
    pub fn redirect(self, to: &str) -> axum::response::Response {
        use axum::response::IntoResponse;
        session_first((self.jar, axum::response::Redirect::to(to)).into_response(), self.session)
    }
}

impl axum::response::IntoResponse for LoginReply {
    fn into_response(self) -> axum::response::Response {
        session_first((self.jar, Json(self.body)).into_response(), self.session)
    }
}

/// Correct password (and second step if there is one): opens the session and sets the cookies.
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
            "Hi {},\n\nSomeone signed in to your RustMail account from a new device.\n\nDevice: {browser} on {os}\nIP address: {}\nDate: {}\n\nIf it was you, you don't need to do anything.\nIf you don't recognize this sign-in, change your password and sign out of your other sessions in Account settings → Security.",
            user.name,
            // With “Don't record IPs” it isn't written in the notice either (it stays stored in the mailbox).
            crate::privacy::retention::storable_ip(&st.db, client.ip.as_deref()).await.unwrap_or_else(|| "not recorded".into()),
            sec::when_text(util::now())
        );
        if let Err(e) = sec::notify(&st.ing, user, "New sign-in to your account", &text).await {
            tracing::warn!(error = %e, "couldn't deliver the new sign-in notice");
        }
    }
    let summary = security_summary(st, &user.id).await?;
    let mut user_json = serde_json::to_value(user).map_err(anyhow::Error::from)?;
    user_json["avatar_url"] = json!(crate::avatars::url_for(&st.db, &user.id).await?);
    Ok(LoginReply { session: Some(session), jar, body: json!({"user": user_json, "security": summary}) })
}

/// Step 1 (password) already passed. Without a second factor or from a trusted device → session;
/// otherwise, a pending sign-in and the list of available methods.
pub(super) async fn after_password(st: &AppState, jar: CookieJar, client: &ClientInfo, user: User) -> ApiResult<LoginReply> {
    after_first_factor(st, jar, client, user, "password").await
}

/// Second-step methods the account has.
fn mfa_methods(s: &sec::MfaStatus) -> Vec<&'static str> {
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
    methods
}

/// The first step (`first`: "password" or "sso") already passed: the account's two-step
/// verification applies the same whichever it was.
pub(super) async fn after_first_factor(
    st: &AppState,
    jar: CookieJar,
    client: &ClientInfo,
    user: User,
    first: &str,
) -> ApiResult<LoginReply> {
    let s = sec::status(&st.db, &user.id).await?;
    if !s.enabled() {
        return complete_login(st, jar, client, &user, first, false).await;
    }
    if let Some(t) = jar.get(TRUST_COOKIE)
        && sec::is_trusted(&st.db, &user.id, t.value()).await?
    {
        return complete_login(st, jar, client, &user, &format!("{first}+trusted"), false).await;
    }
    let token = sec::pending_create(&st.db, &user.id).await?;
    let methods = mfa_methods(&s);
    let jar = jar.add(auth_cookie(st, PENDING_COOKIE, token, time::Duration::seconds(sec::PENDING_SECS), true));
    Ok(LoginReply { session: None, jar, body: json!({"mfa_required": true, "methods": methods, "expires_in": sec::PENDING_SECS}) })
}

/// The pending sign-in of this browser (after single sign-on, the web app learns the methods here).
pub async fn pending_info(State(st): State<AppState>, jar: CookieJar) -> ApiResult<Json<Value>> {
    let (_, user, _) = pending(&st, &jar).await?;
    let s = sec::status(&st.db, &user.id).await?;
    Ok(Json(json!({"mfa_required": true, "methods": mfa_methods(&s), "email": user.email})))
}

/// Pending sign-in from the cookie → (token, user, WebAuthn state).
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

/// Step 2 with the authenticator app.
pub async fn mfa_totp(
    State(st): State<AppState>,
    Client(client): Client,
    jar: CookieJar,
    Json(b): Json<CodeBody>,
) -> ApiResult<LoginReply> {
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

/// Step 2 with a recovery code (it gets used up).
pub async fn mfa_recovery(
    State(st): State<AppState>,
    Client(client): Client,
    jar: CookieJar,
    Json(b): Json<CodeBody>,
) -> ApiResult<LoginReply> {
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
        tracing::warn!(error = %e, "passkeys not available with this public URL");
        bad("Passkeys aren't available on this server (the public URL needs a domain name).")
    })
}

/// Step 2 with a passkey: options for `navigator.credentials.get`.
pub async fn mfa_passkey_start(State(st): State<AppState>, jar: CookieJar) -> ApiResult<Json<Value>> {
    let (token, user, _) = pending(&st, &jar).await?;
    let creds = sec::passkey_creds(&st.db, &user.id).await?;
    if creds.is_empty() {
        return Err(bad("You don't have any passkeys. Use another method."));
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
    const FAILED: &str = "Couldn't verify the passkey. Try again.";
    let Some(state) = state.and_then(|s| serde_json::from_str::<PasskeyAuthentication>(&s).ok()) else {
        return Err(second_step_failed(&st, &token, &user, &client, FAILED).await);
    };
    let wa = webauthn(&st)?;
    let res = match wa.finish_passkey_authentication(&b.credential, &state) {
        Ok(r) => r,
        Err(e) => {
            tracing::info!(error = ?e, "passkey rejected (second step)");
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

/// Sign in with a passkey alone (button or autofill): options for
/// `navigator.credentials.get` without a list of credentials (the browser discovers them).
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
    const FAILED: &str = "Couldn't sign in with that passkey.";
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
        return Err(ApiError(StatusCode::UNAUTHORIZED, "The request has expired. Try again.".into()));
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
            tracing::info!(error = ?e, "passkey rejected (sign-in)");
            let _ = sec::record_event(&st.db, &user.id, None, "passkey_failed", &client).await;
            return Err(fail(st.clone(), ip_keys).await);
        }
    };
    pk.update_credential(&res);
    sec::passkey_used(&st.db, &pk_id, &pk).await?;
    sqlx::query("UPDATE users SET last_login_at = $1 WHERE id = $2").bind(util::now()).bind(&user.id).execute(&st.db).await?;
    // A passkey is already a strong factor (possession + user verification): no second step.
    complete_login(&st, jar, &client, &user, "passkey", false).await
}

// ---------- My account → Security ----------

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
        "recovery_email": crate::password_reset::recovery_email(&st.db, &u.id).await?,
    })))
}

pub async fn totp_start(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    if sec::status(&st.db, &u.id).await?.totp {
        return Err(super::conflict("The authenticator app is already turned on. Turn it off first to switch phones."));
    }
    let secret = sec::totp_start(&st.db, &u.id).await?;
    let uri = sec::otpauth_uri(&secret, &u.email);
    Ok(Json(json!({"secret": secret, "uri": uri, "qr_svg": sec::qr_svg(&uri)?})))
}

#[derive(Deserialize)]
pub struct ConfirmBody {
    code: String,
}

/// Turns on the authenticator app. If it's the first second factor, returns the recovery codes.
pub async fn totp_confirm(
    State(st): State<AppState>,
    Client(client): Client,
    CurrentUser(u): CurrentUser,
    Json(b): Json<ConfirmBody>,
) -> ApiResult<Json<Value>> {
    let had = sec::status(&st.db, &u.id).await?;
    if !sec::totp_confirm(&st.db, &u.id, &b.code).await? {
        return Err(bad("The code doesn't match. Check your phone's time and enter the code that's showing now."));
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
        return Err(bad("The password is incorrect"));
    }
    Ok(())
}

/// No second factor left: cleans up and notifies by email.
async fn turned_off(st: &AppState, u: &User, client: &ClientInfo, actor: Option<&str>) -> ApiResult<()> {
    if sec::clear_if_no_factor(&st.db, &u.id).await? {
        sec::record_event(&st.db, &u.id, actor, "mfa_disabled", client).await?;
        let by = if actor.is_some_and(|a| a != u.id) { "was reset by an admin in your organization" } else { "has been turned off" };
        let text = format!(
            "Hi {},\n\nTwo-step verification for your RustMail account {by} ({}).\n\nNow your password alone is enough to sign in. If it wasn't you, change your password and turn it back on in Account settings → Security.",
            u.name,
            sec::when_text(util::now())
        );
        if let Err(e) = sec::notify(&st.ing, u, "Two-step verification is turned off", &text).await {
            tracing::warn!(error = %e, "couldn't deliver the security notice");
        }
    }
    Ok(())
}

pub async fn totp_disable(
    State(st): State<AppState>,
    Client(client): Client,
    CurrentUser(u): CurrentUser,
    Json(b): Json<PasswordBody>,
) -> ApiResult<Json<Value>> {
    require_password(&st, &u, &b.password).await?;
    sec::totp_disable(&st.db, &u.id).await?;
    sec::record_event(&st.db, &u.id, None, "totp_disabled", &client).await?;
    turned_off(&st, &u, &client, None).await?;
    Ok(ok())
}

pub async fn recovery_regenerate(
    State(st): State<AppState>,
    Client(client): Client,
    CurrentUser(u): CurrentUser,
    Json(b): Json<PasswordBody>,
) -> ApiResult<Json<Value>> {
    require_password(&st, &u, &b.password).await?;
    if !sec::status(&st.db, &u.id).await?.enabled() {
        return Err(bad("Turn on two-step verification first"));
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
        return Err(bad("You've reached the maximum of 20 passkeys. Delete one."));
    }
    let (ccr, state) =
        wa.start_passkey_registration(uuid, &u.email, &u.name, Some(existing)).map_err(|e| anyhow::anyhow!("webauthn: {e:?}"))?;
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
        return Err(bad("The name must be between 1 and 60 characters"));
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
        return Err(bad("The request has expired. Try again."));
    };
    let state: PasskeyRegistration = serde_json::from_str(&state).map_err(anyhow::Error::from)?;
    let wa = webauthn(&st)?;
    let pk = wa.finish_passkey_registration(&b.credential, &state).map_err(|e| {
        tracing::info!(error = ?e, "passkey registration rejected");
        bad("Couldn't register the passkey. Try again.")
    })?;
    let had = sec::status(&st.db, &u.id).await?;
    let Some(info) = sec::passkey_add(&st.db, &u.id, &name, &pk).await? else {
        return Err(super::conflict("That passkey is already registered"));
    };
    sec::record_event(&st.db, &u.id, None, "passkey_added", &client).await?;
    let codes = if had.recovery_remaining == 0 { Some(sec::recovery_generate(&st.db, &u.id).await?) } else { None };
    Ok(Json(json!({"passkey": info, "recovery_codes": codes})))
}

#[derive(Deserialize)]
pub struct RenameBody {
    name: String,
}

pub async fn passkey_rename(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Json(b): Json<RenameBody>,
) -> ApiResult<Json<Value>> {
    let name = passkey_name(&b.name)?;
    if !sec::passkey_rename(&st.db, &u.id, &id, &name).await? {
        return Err(not_found("That passkey doesn't exist"));
    }
    Ok(ok())
}

pub async fn passkey_delete(
    State(st): State<AppState>,
    Client(client): Client,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    if !sec::passkey_delete(&st.db, &u.id, &id).await? {
        return Err(not_found("That passkey doesn't exist"));
    }
    sec::record_event(&st.db, &u.id, None, "passkey_removed", &client).await?;
    turned_off(&st, &u, &client, None).await?;
    Ok(ok())
}

pub async fn trusted_revoke(
    State(st): State<AppState>,
    Client(client): Client,
    CurrentUser(u): CurrentUser,
    jar: CookieJar,
) -> ApiResult<(CookieJar, Json<Value>)> {
    let n = sec::revoke_trusted(&st.db, &u.id).await?;
    sec::record_event(&st.db, &u.id, None, "trusted_devices_revoked", &client).await?;
    Ok((jar.remove(Cookie::build(TRUST_COOKIE).path(AUTH_PATH).build()), Json(json!({"ok": true, "revoked": n}))))
}

// ---------- Open sessions ----------

pub async fn sessions(State(st): State<AppState>, CurrentUser(u): CurrentUser, jar: CookieJar) -> ApiResult<Json<Value>> {
    let current = jar.get(SESSION_COOKIE).map(|c| c.value().to_string());
    Ok(Json(json!({"sessions": sec::list_sessions(&st.db, &u.id, current.as_deref()).await?})))
}

pub async fn session_revoke(
    State(st): State<AppState>,
    Client(client): Client,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    if !sec::revoke_session(&st.db, &u.id, &id).await? {
        return Err(not_found("That session no longer exists"));
    }
    sec::record_event(&st.db, &u.id, None, "session_revoked", &client).await?;
    Ok(ok())
}

// ---------- Admin ----------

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

/// Partial update: whatever isn't sent is kept.
#[derive(Deserialize)]
pub struct PolicyBody {
    require_mfa: Option<bool>,
    grace_days: Option<i64>,
}

pub async fn admin_set_policy(
    State(st): State<AppState>,
    AdminUser(me): AdminUser,
    Client(client): Client,
    Json(b): Json<PolicyBody>,
) -> ApiResult<Json<Value>> {
    let cur = sec::policy(&st.db).await?;
    let require_mfa = b.require_mfa.unwrap_or(cur.require_mfa);
    let grace_days = b.grace_days.unwrap_or(cur.grace_days);
    if !(0..=90).contains(&grace_days) {
        return Err(bad("The grace period must be between 0 and 90 days"));
    }
    let p = sec::set_policy(&st.db, require_mfa, grace_days).await?;
    sec::record_event(&st.db, &me.id, Some(&me.id), if require_mfa { "policy_require_mfa_on" } else { "policy_require_mfa_off" }, &client)
        .await?;
    tracing::info!(admin = %me.email, require = require_mfa, grace = grace_days, "two-step verification policy changed");
    Ok(Json(json!({"policy": p})))
}

/// Removes all of a user's factors (e.g. they lost their phone). They'll sign in with just their
/// password and, if the organization requires it, will have to turn on verification again.
pub async fn admin_reset(
    State(st): State<AppState>,
    AdminUser(me): AdminUser,
    Client(client): Client,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let Some(user) = sec::user_by_id(&st.db, &id).await? else {
        return Err(not_found("That user doesn't exist or is deactivated"));
    };
    let had = sec::status(&st.db, &id).await?.enabled();
    sec::reset_all(&st.db, &id).await?;
    if had {
        turned_off(&st, &user, &client, Some(&me.id)).await?;
    }
    sec::record_event(&st.db, &id, Some(&me.id), "mfa_reset_by_admin", &client).await?;
    tracing::info!(admin = %me.email, user = %user.email, "two-step verification reset");
    Ok(ok())
}

// ---------- Admin → Sign-in: attempt limits ----------

/// IPs and accounts with recent failed sign-ins (blocked or not) and the limits.
pub async fn admin_failures(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    Ok(Json(json!({
        "entries": sec::failure_entries(&st.db).await?,
        "window_secs": sec::THROTTLE_WINDOW,
        "max_ip_failures": sec::MAX_IP_FAILURES,
        "max_account_failures": sec::MAX_ACCOUNT_FAILURES,
    })))
}

#[derive(Deserialize)]
pub struct UnblockBody {
    kind: String,
    value: String,
}

/// Clears the failures of an IP or an account so it can sign in again right away.
pub async fn admin_unblock(State(st): State<AppState>, AdminUser(me): AdminUser, Json(b): Json<UnblockBody>) -> ApiResult<Json<Value>> {
    if !matches!(b.kind.as_str(), "ip" | "account") || b.value.trim().is_empty() || b.value.len() > 320 {
        return Err(bad("Choose an IP or an account to unblock"));
    }
    let cleared = sec::unblock(&st.db, &b.kind, &b.value).await?;
    tracing::info!(admin = %me.email, kind = %b.kind, value = %b.value, "sign-in unblocked");
    Ok(Json(json!({"ok": true, "cleared": cleared})))
}
