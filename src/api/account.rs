//! Asistente de instalación (primer administrador) y «Mi cuenta».

use super::{auth::session_cookie, bad, conflict, ok, ApiError, ApiResult, AppState, CurrentUser, SESSION_COOKIE};
use crate::{apikeys::{self, Scope}, users, util};
use super::not_found;
use super::security::Client;
use axum::{extract::State, http::StatusCode, Json};
use axum_extra::extract::CookieJar;
use serde::Deserialize;
use serde_json::{json, Value};

async fn installed(st: &AppState) -> ApiResult<bool> {
    Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users)").fetch_one(&st.db).await?)
}

pub async fn setup_status(State(st): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({
        "needed": !installed(&st).await?,
        "hostname": st.cfg.hostname,
        "version": env!("CARGO_PKG_VERSION"),
        "license": crate::LICENSE,
        // AGPL §13: dónde obtener el código fuente de lo que se está ejecutando.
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

pub async fn setup(State(st): State<AppState>, Client(client): Client, jar: CookieJar, Json(b): Json<SetupBody>) -> ApiResult<(CookieJar, Json<Value>)> {
    let _guard = st.setup_lock.lock().await;
    if installed(&st).await? {
        return Err(conflict("RustMail ya está instalado. Inicia sesión."));
    }
    let domain = b.domain.trim().trim_end_matches('.').to_lowercase();
    if !util::valid_domain(&domain) {
        return Err(bad("Escribe un dominio válido, por ejemplo empresa.com"));
    }
    let email = util::normalize_address(&b.email);
    if !util::valid_address(&email) {
        return Err(bad("El correo no es válido"));
    }
    if util::domain_of(&email).as_deref() != Some(domain.as_str()) {
        return Err(bad(format!("El correo del administrador debe ser de @{domain}")));
    }
    if b.name.trim().is_empty() {
        return Err(bad("Escribe tu nombre"));
    }
    users::check_password(&b.password).map_err(|e| bad(e.to_string()))?;
    let user = users::create_user(&st.db, &email, &b.name, &b.password).await?;
    tracing::info!(email = %user.email, "instalación completada: primer administrador creado");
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
        return Err(bad("El nombre debe tener entre 1 y 100 caracteres"));
    }
    sqlx::query("UPDATE users SET name = ? WHERE id = ?").bind(name).bind(&u.id).execute(&st.db).await?;
    u.name = name.to_string();
    let mut user = serde_json::to_value(&u).map_err(anyhow::Error::from)?;
    user["avatar_url"] = json!(crate::avatars::url_for(&st.db, &u.id).await?);
    Ok(Json(json!({"user": user})))
}

#[derive(Deserialize)]
pub struct PasswordBody {
    current_password: String,
    new_password: String,
    /// Bóveda/PGP: la clave K de la clave privada, envuelta en el navegador con la contraseña nueva.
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
        return Err(ApiError(StatusCode::BAD_REQUEST, "La contraseña actual no es correcta".into()));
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

// ---------- Claves de API (solo con sesión web: el middleware rechaza las claves aquí) ----------

pub async fn list_keys(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"keys": apikeys::list(&st.db, &u.id).await?})))
}

#[derive(Deserialize)]
pub struct NewKey {
    name: String,
    scope: Scope,
    /// Ausente = 90 días; `null` = sin caducidad.
    #[serde(default = "default_expiry")]
    expires_in_days: Option<i64>,
}

fn default_expiry() -> Option<i64> {
    Some(90)
}

pub async fn create_key(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<NewKey>) -> ApiResult<Json<Value>> {
    let name = b.name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(bad("El nombre debe tener entre 1 y 80 caracteres"));
    }
    if b.scope == Scope::Admin && !u.is_admin {
        return Err(ApiError(StatusCode::FORBIDDEN, "Solo un administrador puede crear claves de administración".into()));
    }
    if let Some(d) = b.expires_in_days {
        if !(1..=365).contains(&d) {
            return Err(bad("La caducidad debe estar entre 1 y 365 días"));
        }
    }
    if apikeys::count(&st.db, &u.id).await? >= apikeys::MAX_PER_USER {
        return Err(bad(format!("Has llegado al máximo de {} claves. Revoca alguna.", apikeys::MAX_PER_USER)));
    }
    let (key, token) = apikeys::create(&st.db, &u.id, name, b.scope, b.expires_in_days).await?;
    Ok(Json(json!({"key": key, "token": token})))
}

pub async fn revoke_key(State(st): State<AppState>, CurrentUser(u): CurrentUser, axum::extract::Path(id): axum::extract::Path<String>) -> ApiResult<Json<Value>> {
    if !apikeys::revoke(&st.db, &u.id, &id).await? {
        return Err(not_found("Esa clave no existe"));
    }
    Ok(ok())
}
