use super::{
    ApiError, ApiResult, AppState, CurrentUser, SESSION_COOKIE, ok,
    security::{self, Client},
};
use crate::{security as sec, users};
use axum::{Json, extract::State, http::StatusCode};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
pub struct LoginBody {
    email: String,
    password: String,
}

/// Password step. Attempt limit per account and per IP (generic 429 response); errors
/// don't reveal whether the account exists. With two-step verification no session is opened here:
/// `{mfa_required, methods}` is returned along with a pending sign-in cookie (see security.rs).
pub async fn login(
    State(st): State<AppState>,
    Client(client): Client,
    jar: CookieJar,
    Json(b): Json<LoginBody>,
) -> ApiResult<security::LoginReply> {
    let mut keys = vec![sec::account_key(&b.email)];
    keys.extend(sec::ip_key(client.ip.as_deref()));
    if sec::throttled(&st.db, &keys).await? {
        return Err(ApiError(StatusCode::TOO_MANY_REQUESTS, "Too many attempts. Try again in a few minutes.".into()));
    }
    let Some(user) = users::authenticate(&st.db, &b.email, &b.password).await? else {
        sec::record_failure(&st.db, &keys).await?;
        if let Some(u) = users::user_by_email(&st.db, &b.email).await? {
            sec::record_event(&st.db, &u.id, None, "login_failed", &client).await?;
        }
        return Err(ApiError(StatusCode::UNAUTHORIZED, "Incorrect email or password".into()));
    };
    security::after_password(&st, jar, &client, user).await
}

pub(super) fn session_cookie(st: &AppState, token: String) -> Cookie<'static> {
    Cookie::build((SESSION_COOKIE, token))
        .http_only(true)
        .same_site(SameSite::Lax)
        .secure(st.cfg.secure_cookies)
        .path("/")
        .max_age(time::Duration::days(users::SESSION_DAYS))
        .build()
}

pub async fn logout(State(st): State<AppState>, jar: CookieJar) -> ApiResult<(CookieJar, Json<Value>)> {
    if let Some(c) = jar.get(SESSION_COOKIE) {
        users::delete_session(&st.db, c.value()).await?;
    }
    Ok((jar.remove(Cookie::build(SESSION_COOKIE).path("/").build()), ok()))
}

pub async fn me(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let summary = security::security_summary(&st, &u.id).await?;
    let mut user = serde_json::to_value(&u).map_err(anyhow::Error::from)?;
    user["avatar_url"] = json!(crate::avatars::url_for(&st.db, &u.id).await?);
    Ok(Json(json!({"user": user, "security": summary})))
}
