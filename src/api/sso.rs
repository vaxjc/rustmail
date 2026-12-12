//! Single sign-on with OpenID Connect (see `crate::oidc`): the sign-in page's button, the redirect to
//! the provider and back, and Admin → Sign-in.
//!
//! The callback is a `GET` by protocol (the provider redirects the browser to it). It's safe because
//! it only does something with a sign-in this same browser started: the `state` in the URL must
//! match the `HttpOnly` cookie set by `POST /api/auth/oidc/start` (a same-origin request, protected
//! against CSRF like every other one), and the server-side record is single-use and lasts 10 minutes.
//! The cookie is `SameSite=Lax` because the provider's redirect is a cross-site top-level navigation.

use super::{
    AdminUser, ApiError, ApiResult, AppState, bad,
    security::{self, Client},
};
use crate::{
    oidc::{self, Failure, OidcConfig},
    security as sec,
};
use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Redirect, Response},
};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use serde::Deserialize;
use serde_json::{Value, json};

pub const STATE_COOKIE: &str = "oidc_state";
const STATE_PATH: &str = "/api/auth/oidc";
/// Sign-ins in progress at the same time (all browsers); beyond that, new ones are refused.
const MAX_PENDING: i64 = 10_000;

/// For the sign-in page: is there a provider, and what's its name?
pub async fn sso_info(State(st): State<AppState>) -> ApiResult<Json<Value>> {
    let cfg = oidc::config(&st.db).await?;
    Ok(Json(json!({"enabled": cfg.ready(), "provider_name": if cfg.ready() { cfg.provider_name } else { String::new() }})))
}

#[derive(Deserialize, Default)]
pub struct StartBody {
    #[serde(default)]
    next: Option<String>,
}

/// Starts a sign-in with the provider: sets the `state` cookie and returns the URL to go to.
pub async fn oidc_start(State(st): State<AppState>, jar: CookieJar, Json(b): Json<StartBody>) -> ApiResult<(CookieJar, Json<Value>)> {
    let cfg = oidc::config(&st.db).await?;
    if !cfg.ready() {
        return Err(ApiError(StatusCode::NOT_FOUND, "Single sign-on isn't turned on".into()));
    }
    let pending: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM oidc_requests WHERE expires_at > $1").bind(crate::util::now()).fetch_one(&st.db).await?;
    if pending >= MAX_PENDING {
        return Err(ApiError(StatusCode::TOO_MANY_REQUESTS, "Too many sign-ins in progress. Try again in a few minutes.".into()));
    }
    let (state, url) = oidc::start(&st.db, &cfg, &st.cfg.base_url, b.next.as_deref()).await.map_err(|e| {
        tracing::warn!(error = %e, "single sign-on: couldn't reach the provider");
        ApiError(StatusCode::BAD_GATEWAY, "Couldn't reach the sign-in provider. Try again later.".into())
    })?;
    let cookie = Cookie::build((STATE_COOKIE, state))
        .http_only(true)
        .same_site(SameSite::Lax)
        .secure(st.cfg.secure_cookies)
        .path(STATE_PATH)
        .max_age(time::Duration::seconds(oidc::REQUEST_SECS))
        .build();
    Ok((jar.add(cookie), Json(json!({"url": url}))))
}

#[derive(Deserialize, Default)]
pub struct CallbackQuery {
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    error: Option<String>,
}

fn failed(jar: CookieJar, f: Failure) -> Response {
    (jar, Redirect::to(&format!("/login?sso_error={}", f.code()))).into_response()
}

/// The provider sends the browser back here with `code` and `state` (or `error`).
pub async fn oidc_callback(State(st): State<AppState>, Client(client): Client, jar: CookieJar, Query(q): Query<CallbackQuery>) -> Response {
    let cookie_state = jar.get(STATE_COOKIE).map(|c| c.value().to_string());
    let jar = jar.remove(Cookie::build(STATE_COOKIE).path(STATE_PATH).build());
    match finish(&st, &client, jar.clone(), cookie_state, q).await {
        Ok(r) => r,
        Err(Ok(f)) => failed(jar, f),
        Err(Err(e)) => {
            tracing::error!(error = %e, "single sign-on: internal error");
            failed(jar, Failure::Failed)
        }
    }
}

type FinishResult = Result<Response, Result<Failure, anyhow::Error>>;

async fn finish(st: &AppState, client: &sec::ClientInfo, jar: CookieJar, cookie_state: Option<String>, q: CallbackQuery) -> FinishResult {
    let cfg = oidc::config(&st.db).await.map_err(Err)?;
    if !cfg.ready() {
        return Err(Ok(Failure::Off));
    }
    // Only the sign-in this browser started (and only once).
    let state = match (q.state.as_deref(), cookie_state.as_deref()) {
        (Some(s), Some(c)) if !s.is_empty() && s == c => s.to_string(),
        _ => return Err(Ok(Failure::State)),
    };
    let Some((nonce, verifier, next)) = oidc::take_request(&st.db, &state).await.map_err(Err)? else {
        return Err(Ok(Failure::State));
    };
    if let Some(e) = &q.error {
        tracing::info!(error = %crate::util::truncate_chars(e, 100), "single sign-on: the provider didn't sign the person in");
        return Err(Ok(Failure::Denied));
    }
    let ip_keys: Vec<String> = sec::ip_key(client.ip.as_deref()).into_iter().collect();
    if sec::throttled(&st.db, &ip_keys).await.map_err(Err)? {
        return Err(Ok(Failure::TooMany));
    }
    let Some(code) = q.code.filter(|c| !c.is_empty() && c.len() <= 4096) else { return Err(Ok(Failure::Failed)) };
    let identity = match oidc::exchange(&cfg, &st.cfg.base_url, &code, &nonce, &verifier).await {
        Ok(i) => i,
        Err(e) => {
            tracing::warn!(error = %e, "single sign-on: the provider's answer was rejected");
            sec::record_failure(&st.db, &ip_keys).await.map_err(Err)?;
            return Err(Ok(Failure::Failed));
        }
    };
    let user = match oidc::account_for(&st.db, &cfg, &identity).await.map_err(Err)? {
        Ok(u) => u,
        Err(f) => {
            tracing::info!(issuer = %identity.issuer, reason = f.code(), "single sign-on refused");
            return Err(Ok(f));
        }
    };
    let reply = security::after_first_factor(st, jar, client, user, "sso").await.map_err(|e| Err(anyhow::anyhow!("{}", e.1)))?;
    let to = if reply.body.get("mfa_required").is_some() {
        format!("/login?sso=mfa&next={}", form_urlencoded::byte_serialize(next.as_bytes()).collect::<String>())
    } else {
        next
    };
    Ok(reply.redirect(&to))
}

// ---------- Admin → Sign-in ----------

fn public_config(st: &AppState, cfg: &OidcConfig) -> Value {
    json!({
        "enabled": cfg.enabled,
        "provider_name": cfg.provider_name,
        "issuer": cfg.issuer,
        "client_id": cfg.client_id,
        "has_secret": !cfg.client_secret.is_empty(),
        "allowed_domains": cfg.allowed_domains,
        "auto_create": cfg.auto_create,
        "redirect_uri": oidc::redirect_uri(&st.cfg.base_url),
    })
}

pub async fn admin_sso(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    let cfg = oidc::config(&st.db).await?;
    Ok(Json(json!({"config": public_config(&st, &cfg), "linked_accounts": oidc::linked_count(&st.db).await?})))
}

/// Saves the configuration. The secret isn't returned; leaving it empty keeps the saved one.
#[derive(Deserialize)]
pub struct SsoBody {
    enabled: bool,
    #[serde(default)]
    provider_name: String,
    #[serde(default)]
    issuer: String,
    #[serde(default)]
    client_id: String,
    #[serde(default)]
    client_secret: Option<String>,
    #[serde(default)]
    allowed_domains: Vec<String>,
    #[serde(default)]
    auto_create: bool,
}

impl SsoBody {
    fn merged(self, cur: &OidcConfig) -> OidcConfig {
        let secret = self.client_secret.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        // A different issuer or client ID doesn't keep the old secret.
        let same_client = self.issuer.trim() == cur.issuer && self.client_id.trim() == cur.client_id;
        OidcConfig {
            enabled: self.enabled,
            provider_name: self.provider_name,
            issuer: self.issuer,
            client_id: self.client_id,
            client_secret: secret.unwrap_or_else(|| if same_client { cur.client_secret.clone() } else { String::new() }),
            allowed_domains: self.allowed_domains,
            auto_create: self.auto_create,
        }
    }
}

pub async fn admin_put_sso(State(st): State<AppState>, _a: AdminUser, Json(b): Json<SsoBody>) -> ApiResult<Json<Value>> {
    let cur = oidc::config(&st.db).await?;
    let cfg = b.merged(&cur).validated().map_err(bad)?;
    if cfg.enabled {
        // Turning it on with a provider that can't be reached would only show a broken button.
        oidc::test(&cfg).await.map_err(|e| bad(format!("Couldn't use the provider: {e}")))?;
    }
    oidc::save(&st.db, &cfg).await?;
    Ok(Json(json!({"config": public_config(&st, &cfg)})))
}

/// Tries the provider with the data sent (or the saved data): discovery and signing keys.
pub async fn admin_test_sso(State(st): State<AppState>, _a: AdminUser, Json(b): Json<SsoBody>) -> ApiResult<Json<Value>> {
    let cur = oidc::config(&st.db).await?;
    let cfg = OidcConfig { enabled: false, ..b.merged(&cur) }.validated().map_err(bad)?;
    if cfg.issuer.is_empty() {
        return Err(bad("Enter the issuer"));
    }
    match oidc::test(&cfg).await {
        Ok(v) => Ok(Json(json!({"ok": true, "provider": v}))),
        Err(e) => Ok(Json(json!({"ok": false, "error": e.to_string()}))),
    }
}
