//! Setup wizard (first admin) and “My account”.

use super::not_found;
use super::security::Client;
use super::{ApiError, ApiResult, AppState, CurrentUser, SESSION_COOKIE, auth::session_cookie, bad, conflict, ok};
use crate::{
    apikeys::{self, Scope},
    users, util,
};
use axum::{Json, extract::State, http::StatusCode};
use axum_extra::extract::CookieJar;
use serde::Deserialize;
use serde_json::{Value, json};

async fn installed(st: &AppState) -> ApiResult<bool> {
    Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users)").fetch_one(&st.db).await?)
}

pub async fn setup_status(State(st): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({
        "needed": !installed(&st).await?,
        "hostname": st.cfg.hostname,
        "version": env!("CARGO_PKG_VERSION"),
        "license": crate::LICENSE,
        // AGPL §13: where to get the source code of what is running.
        "source_url": crate::source_url(),
    })))
}

#[derive(Deserialize)]
pub struct SetupBody {
    domain: String,
    name: String,
    email: String,
    password: String,
}

pub async fn setup(
    State(st): State<AppState>,
    Client(client): Client,
    jar: CookieJar,
    Json(b): Json<SetupBody>,
) -> ApiResult<(CookieJar, Json<Value>)> {
    let _guard = st.setup_lock.lock().await;
    if installed(&st).await? {
        return Err(conflict("RustMail is already installed. Sign in."));
    }
    let domain = b.domain.trim().trim_end_matches('.').to_lowercase();
    if !util::valid_domain(&domain) {
        return Err(bad("Enter a valid domain, for example company.com"));
    }
    let email = util::normalize_address(&b.email);
    if !util::valid_address(&email) {
        return Err(bad("The email address isn't valid"));
    }
    if util::domain_of(&email).as_deref() != Some(domain.as_str()) {
        return Err(bad(format!("The admin's email address must be @{domain}")));
    }
    if b.name.trim().is_empty() {
        return Err(bad("Enter your name"));
    }
    users::check_password(&b.password).map_err(|e| bad(e.to_string()))?;
    let user = users::create_user(&st.db, &email, &b.name, &b.password).await?;
    tracing::info!(email = %user.email, "setup completed: first admin created");
    let token = crate::security::open_session(&st.db, &user.id, &client, "setup").await?;
    Ok((jar.add(session_cookie(&st, token)), Json(json!({"user": user}))))
}

#[derive(Deserialize)]
pub struct AccountBody {
    name: String,
}

pub async fn update(State(st): State<AppState>, CurrentUser(mut u): CurrentUser, Json(b): Json<AccountBody>) -> ApiResult<Json<Value>> {
    let name = b.name.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return Err(bad("The name must be between 1 and 100 characters"));
    }
    sqlx::query("UPDATE users SET name = $1 WHERE id = $2").bind(name).bind(&u.id).execute(&st.db).await?;
    u.name = name.to_string();
    let mut user = serde_json::to_value(&u).map_err(anyhow::Error::from)?;
    user["avatar_url"] = json!(crate::avatars::url_for(&st.db, &u.id).await?);
    Ok(Json(json!({"user": user})))
}

#[derive(Deserialize)]
pub struct PasswordBody {
    current_password: String,
    new_password: String,
    /// Vault/PGP: the private key's key K, wrapped in the browser with the new password.
    #[serde(default)]
    vault_password_wrap: Option<Value>,
}

pub async fn change_password(
    State(st): State<AppState>,
    Client(client): Client,
    CurrentUser(u): CurrentUser,
    jar: CookieJar,
    Json(b): Json<PasswordBody>,
) -> ApiResult<Json<Value>> {
    if !users::password_matches(&st.db, &u.id, &b.current_password).await? {
        return Err(ApiError(StatusCode::BAD_REQUEST, "The current password is incorrect".into()));
    }
    users::check_password(&b.new_password).map_err(|e| bad(e.to_string()))?;
    crate::vault::check_password_wrap(&st.db, &u.id, b.vault_password_wrap.as_ref()).await.map_err(bad)?;
    users::set_password(&st.db, &u.id, &b.new_password).await?;
    crate::vault::store_password_wrap(&st.db, &u.id, b.vault_password_wrap.as_ref()).await?;
    let current = jar.get(SESSION_COOKIE).map(|c| c.value().to_string());
    users::revoke_sessions(&st.db, &u.id, current.as_deref()).await?;
    crate::security::record_event(&st.db, &u.id, None, "password_changed", &client).await?;
    Ok(ok())
}

pub async fn revoke_others(State(st): State<AppState>, CurrentUser(u): CurrentUser, jar: CookieJar) -> ApiResult<Json<Value>> {
    let current = jar.get(SESSION_COOKIE).map(|c| c.value().to_string());
    let revoked = users::revoke_sessions(&st.db, &u.id, current.as_deref()).await?;
    Ok(Json(json!({"ok": true, "revoked": revoked})))
}

// ---------- API keys (web session only: the middleware rejects keys here) ----------

pub async fn list_keys(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"keys": apikeys::list(&st.db, &u.id).await?})))
}

#[derive(Deserialize)]
pub struct NewKey {
    name: String,
    scope: Scope,
    /// Absent = 90 days; `null` = no expiry.
    #[serde(default = "default_expiry")]
    expires_in_days: Option<i64>,
}

fn default_expiry() -> Option<i64> {
    Some(90)
}

pub async fn create_key(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<NewKey>) -> ApiResult<Json<Value>> {
    let name = b.name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(bad("The name must be between 1 and 80 characters"));
    }
    if b.scope == Scope::Admin && !u.is_admin {
        return Err(ApiError(StatusCode::FORBIDDEN, "Only an admin can create admin keys".into()));
    }
    if let Some(d) = b.expires_in_days {
        if !(1..=365).contains(&d) {
            return Err(bad("The expiry must be between 1 and 365 days"));
        }
    }
    if apikeys::count(&st.db, &u.id).await? >= apikeys::MAX_PER_USER {
        return Err(bad(format!("You've reached the maximum of {} keys. Revoke one.", apikeys::MAX_PER_USER)));
    }
    let (key, token) = apikeys::create(&st.db, &u.id, name, b.scope, b.expires_in_days).await?;
    Ok(Json(json!({"key": key, "token": token})))
}

pub async fn revoke_key(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> ApiResult<Json<Value>> {
    if !apikeys::revoke(&st.db, &u.id, &id).await? {
        return Err(not_found("That key doesn't exist"));
    }
    Ok(ok())
}
