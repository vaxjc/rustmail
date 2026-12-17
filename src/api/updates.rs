//! Admin → Overview: is there a new version? (see `crate::updates`).

use super::{AdminUser, ApiResult, AppState, bad};
use crate::updates;
use axum::{Json, extract::State};
use serde::Deserialize;

pub(crate) async fn get(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<updates::Status>> {
    Ok(Json(updates::status(&st.db).await?))
}

#[derive(Deserialize)]
pub(crate) struct Update {
    enabled: bool,
}

pub(crate) async fn put(State(st): State<AppState>, _a: AdminUser, Json(b): Json<Update>) -> ApiResult<Json<updates::Status>> {
    if !updates::set_enabled(&st.db, b.enabled).await? {
        return Err(bad("The server has the update check turned off (RUSTMAIL_UPDATE_CHECK)"));
    }
    Ok(Json(updates::status(&st.db).await?))
}

/// Asks GitHub now (at most once a minute).
pub(crate) async fn check(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<updates::Status>> {
    if !updates::enabled(&st.db).await? {
        return Err(bad("The update check is turned off"));
    }
    updates::check(&st.db, &updates::feed_url()).await?;
    Ok(Json(updates::status(&st.db).await?))
}
