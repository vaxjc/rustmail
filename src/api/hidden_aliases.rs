//! «Ocultar mi correo»: alias aleatorios del usuario (la lógica vive en `crate::hidden_alias`).
//!
//! - `GET|POST /mail/hidden-aliases`, `PATCH|DELETE /mail/hidden-aliases/{id}` (id o dirección).
//! - `GET /mail/hidden-aliases/for-message/{id}`: alias por el que llegó un mensaje (para responder desde él).
//! - `GET|PUT /admin/hidden-aliases`: permitir o no, máximo por usuario y dominio de los alias (cambio
//!   parcial: lo que no se envía se conserva).
//!
//! Códigos al crear: 400 datos no válidos, 403 la organización no lo permite o se ha llegado al máximo.

use super::{bad, not_found, ok, AdminUser, ApiError, ApiResult, AppState, CurrentUser};
use crate::hidden_alias::{self as ha, CreateError, Patch, SettingsPatch};
use axum::http::StatusCode;
use axum::{
    extract::{Path, State},
    routing::get,
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/mail/hidden-aliases", get(list).post(create))
        .route("/mail/hidden-aliases/for-message/{id}", get(for_message))
        .route("/mail/hidden-aliases/{id}", axum::routing::patch(update).delete(remove))
        .route("/admin/hidden-aliases", get(admin_get).put(admin_put))
}

fn create_err(e: CreateError) -> ApiError {
    match e {
        CreateError::Invalid(m) => bad(m),
        CreateError::Forbidden(m) => ApiError(StatusCode::FORBIDDEN, m),
        CreateError::Internal(e) => e.into(),
    }
}

async fn settings_json(st: &AppState, u: &crate::users::User) -> ApiResult<Value> {
    let s = ha::settings(&st.db).await?;
    Ok(json!({"enabled": s.enabled, "max_per_user": s.max_per_user, "domain": ha::alias_domain(&s, u)}))
}

pub async fn list(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let aliases: Vec<Value> = ha::list(&st.db, &u.id).await?.iter().map(ha::Alias::to_json).collect();
    Ok(Json(json!({"aliases": aliases, "settings": settings_json(&st, &u).await?})))
}

#[derive(Deserialize, Default)]
pub struct CreateBody {
    #[serde(default)]
    note: String,
}

pub async fn create(State(st): State<AppState>, CurrentUser(u): CurrentUser, super::OptionalJson(body): super::OptionalJson<CreateBody>) -> ApiResult<Json<Value>> {
    let b = body.unwrap_or_default();
    let a = ha::create(&st.db, &u, &b.note).await.map_err(create_err)?;
    Ok(Json(json!({"alias": a.to_json()})))
}

async fn find(st: &AppState, u: &crate::users::User, id: &str) -> ApiResult<ha::Alias> {
    ha::find(&st.db, &u.id, id).await?.ok_or_else(|| not_found("Alias no encontrado"))
}

pub async fn update(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>, Json(p): Json<Patch>) -> ApiResult<Json<Value>> {
    let a = find(&st, &u, &id).await?;
    let a = ha::update(&st.db, &u.id, &a.id, &p)
        .await
        .map_err(create_err)?
        .ok_or_else(|| not_found("Alias no encontrado"))?;
    Ok(Json(json!({"alias": a.to_json()})))
}

pub async fn remove(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let a = find(&st, &u, &id).await?;
    ha::delete(&st.db, &u.id, &a.id).await?;
    Ok(ok())
}

pub async fn for_message(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"alias": ha::for_message(&st.db, &u, &id).await?})))
}

// ---------- Administración ----------

async fn domains(st: &AppState) -> ApiResult<Vec<String>> {
    Ok(sqlx::query_scalar("SELECT name FROM domains ORDER BY name").fetch_all(&st.db).await?)
}

pub async fn admin_get(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    let s = ha::settings(&st.db).await?;
    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM hidden_aliases").fetch_one(&st.db).await?;
    Ok(Json(json!({"settings": s, "domains": domains(&st).await?, "total": total})))
}

/// Cambio parcial: `{"max_per_user": 5}` no toca `enabled` ni `domain`; `domain: null` quita el dominio fijo.
pub async fn admin_put(State(st): State<AppState>, _a: AdminUser, Json(p): Json<SettingsPatch>) -> ApiResult<Json<Value>> {
    let mut s = ha::settings(&st.db).await?;
    let domain_changed = p.domain.is_some();
    p.apply(&mut s);
    if !(0..=1000).contains(&s.max_per_user) {
        return Err(bad("El máximo por usuario debe estar entre 0 y 1000"));
    }
    if let Some(d) = s.domain.as_ref().filter(|_| domain_changed) {
        if !domains(&st).await?.contains(d) {
            return Err(bad(format!("El dominio {d} no es de la organización. Añádelo primero en Dominios.")));
        }
    }
    ha::save_settings(&st.db, &s).await?;
    admin_get(State(st), _a).await
}
