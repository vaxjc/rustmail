//! Admin → Overview: is there a new version? (see `crate::updates`).

use super::{AdminUser, ApiResult, AppState, bad};
use crate::{update_install, updates};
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

/// Backs up the database and asks for the latest version to be installed. Web session only.
pub(crate) async fn install(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<updates::Status>> {
    update_install::start(&st.db).await?.map_err(bad)?;
    Ok(Json(updates::status(&st.db).await?))
}

#[derive(Deserialize)]
pub(crate) struct Webhook {
    url: Option<String>,
}

/// Deploy URL of the panel that runs the container (`null` removes it). It's never returned. Web session only.
pub(crate) async fn put_webhook(State(st): State<AppState>, _a: AdminUser, Json(b): Json<Webhook>) -> ApiResult<Json<updates::Status>> {
    let url = match b.url.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
        Some(u) => Some(
            update_install::valid_webhook(u)
                .ok_or_else(|| bad("Enter an https:// address (http:// only inside the server's own network)"))?,
        ),
        None => None,
    };
    update_install::set_webhook(&st.db, url).await?;
    Ok(Json(updates::status(&st.db).await?))
}
