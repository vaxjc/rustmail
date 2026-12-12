//! Web Push (see `crate::push`): the server's public key and each browser's subscription.

use super::{ApiResult, AppState, CurrentUser, bad, ok};
use crate::push;
use axum::{
    Json,
    extract::{Path, State},
};
use serde::Deserialize;
use serde_json::{Value, json};

/// `GET /push/key`: the server's public VAPID key (browsers subscribe with it).
pub async fn push_key(State(st): State<AppState>, CurrentUser(_u): CurrentUser) -> ApiResult<Json<Value>> {
    let v = push::vapid(&st.db, Some(&st.cfg.base_url)).await?;
    Ok(Json(json!({"public_key": v.public})))
}

/// `GET /push/subscriptions`: the user's devices.
pub async fn push_list(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"subscriptions": push::list(&st.db, &u.id).await?})))
}

#[derive(Deserialize)]
pub struct SubscribeBody {
    endpoint: String,
    keys: SubscribeKeys,
    #[serde(default)]
    label: String,
    #[serde(default)]
    lang: String,
}

#[derive(Deserialize)]
pub struct SubscribeKeys {
    p256dh: String,
    auth: String,
}

/// `POST /push/subscriptions`: the browser's `PushSubscription` (as `toJSON()` gives it).
pub async fn push_subscribe(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Json(b): Json<SubscribeBody>,
) -> ApiResult<Json<Value>> {
    push::subscribe(&st.db, &u.id, &b.endpoint, &b.keys.p256dh, &b.keys.auth, &b.label, &b.lang)
        .await
        .map(|v| Json(json!({"subscription": v})))
        .map_err(bad)
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct UnsubscribeBody {
    endpoint: Option<String>,
}

/// `DELETE /push/subscriptions/{id}` (`-` with `{"endpoint"}` in the body: this browser's).
pub async fn push_unsubscribe(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    body: Option<Json<UnsubscribeBody>>,
) -> ApiResult<Json<Value>> {
    let endpoint = body.and_then(|Json(b)| b.endpoint);
    push::unsubscribe(&st.db, &u.id, (id != "-").then_some(id.as_str()), endpoint.as_deref()).await?;
    Ok(ok())
}

/// `POST /push/test`: sends a test notification to the user's devices.
pub async fn push_test(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let notice = push::Notice { msg: push::Msg::Test, url: "/".into(), tag: "test".into() };
    let sent = push::notify_now(&st.db, &u.id, &notice).await?;
    Ok(Json(json!({"sent": sent})))
}
