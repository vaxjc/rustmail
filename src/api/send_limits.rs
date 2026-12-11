//! Límites de envío (ver `crate::send_limits`): los fija un administrador en Usuarios → Seguridad y
//! cualquiera puede consultar los suyos (la web avisa antes de pasarse).

use super::{bad, security::Client, AdminUser, ApiResult, AppState, CurrentUser};
use crate::send_limits::{self, SendLimits};
use axum::{extract::State, Json};
use serde_json::{json, Value};

/// `GET /admin/security/send-limits`: también con clave de API (dueño administrador), ver `apikeys::check`.
pub async fn admin_get(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    Ok(Json(json!({
        "limits": send_limits::get(&st.db).await?,
        "defaults": SendLimits::default(),
        "caps": {"max_recipients": send_limits::MAX_RECIPIENTS_CAP, "min_interval_secs": send_limits::MAX_INTERVAL_CAP, "daily_recipients": send_limits::MAX_DAILY_CAP},
    })))
}

/// Cambio parcial: lo que no se envía se conserva.
#[derive(serde::Deserialize)]
pub struct LimitsPatch {
    max_recipients: Option<u32>,
    min_interval_secs: Option<u32>,
    daily_recipients: Option<u32>,
}

/// `PUT /admin/security/send-limits` (solo sesión web, como el resto de `/admin/security`).
pub async fn admin_put(State(st): State<AppState>, AdminUser(me): AdminUser, Client(client): Client, Json(p): Json<LimitsPatch>) -> ApiResult<Json<Value>> {
    let mut b = send_limits::get(&st.db).await?;
    if let Some(v) = p.max_recipients {
        b.max_recipients = v;
    }
    if let Some(v) = p.min_interval_secs {
        b.min_interval_secs = v;
    }
    if let Some(v) = p.daily_recipients {
        b.daily_recipients = v;
    }
    b.validate().map_err(bad)?;
    send_limits::set(&st.db, &b).await?;
    crate::security::record_event(&st.db, &me.id, Some(&me.id), "policy_send_limits", &client).await?;
    tracing::info!(admin = %me.email, max = b.max_recipients, interval = b.min_interval_secs, daily = b.daily_recipients, "límites de envío cambiados");
    Ok(Json(json!({"limits": b})))
}

pub async fn user_get(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"limits": send_limits::get(&st.db).await?, "used_24h": send_limits::used_today(&st.db, &u.id).await?})))
}
