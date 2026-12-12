//! Operations: health checks and metrics (outside `/api`), the suppression list with the bounce and
//! complaint reports, and the storage cleanup (Admin).

use super::{AdminUser, ApiError, ApiResult, AppState, MaybeUser, bearer, not_found, ok};
use crate::{bounces, cleanup};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{delete, get},
};
use serde::Deserialize;
use serde_json::{Value, json};

/// Admin routes (under `/api`).
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/suppressions", get(list_suppressions))
        .route("/admin/suppressions/{id}", delete(delete_suppression))
        .route("/admin/mail-reports", get(list_reports))
        .route("/admin/storage/cleanup", get(cleanup_status).post(run_cleanup))
}

/// Health and metrics, at the root (for container health checks and Prometheus).
pub fn root_routes() -> Router<AppState> {
    Router::new().route("/healthz", get(healthz)).route("/readyz", get(readyz)).route("/metrics", get(metrics))
}

// ---------- Health ----------

/// Liveness: the process answers HTTP. Never touches the database.
pub async fn healthz() -> Response {
    ([(header::CONTENT_TYPE, "text/plain; charset=utf-8"), (header::CACHE_CONTROL, "no-store")], "ok\n").into_response()
}

/// Readiness: the database answers. 503 otherwise.
pub async fn readyz(State(st): State<AppState>) -> Response {
    let ready = tokio::time::timeout(std::time::Duration::from_secs(3), sqlx::query_scalar::<_, i32>("SELECT 1").fetch_one(&st.db)).await;
    let (status, body) = match ready {
        Ok(Ok(_)) => (StatusCode::OK, "ready\n"),
        _ => (StatusCode::SERVICE_UNAVAILABLE, "database unavailable\n"),
    };
    (status, [(header::CONTENT_TYPE, "text/plain; charset=utf-8"), (header::CACHE_CONTROL, "no-store")], body).into_response()
}

/// Constant-time comparison of the metrics token.
fn same_token(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Prometheus metrics: with `Authorization: Bearer <RUSTMAIL_METRICS_TOKEN>` or an administrator's session.
pub async fn metrics(State(st): State<AppState>, headers: axum::http::HeaderMap, MaybeUser(u): MaybeUser) -> Response {
    let token = crate::envvar::non_empty("RUSTMAIL_METRICS_TOKEN");
    let by_token = match (token.as_deref(), bearer(&headers)) {
        (Some(t), Some(given)) => same_token(t.trim(), given),
        _ => false,
    };
    if !by_token && !u.is_some_and(|u| u.is_admin) {
        let mut res =
            ApiError(StatusCode::UNAUTHORIZED, "Metrics need the metrics token or an administrator's session".into()).into_response();
        res.headers_mut().insert(header::WWW_AUTHENTICATE, header::HeaderValue::from_static("Bearer"));
        return res;
    }
    match crate::metrics::render(&st.db).await {
        Ok(body) => ([(header::CONTENT_TYPE, "text/plain; version=0.0.4; charset=utf-8"), (header::CACHE_CONTROL, "no-store")], body)
            .into_response(),
        Err(e) => ApiError::from(e).into_response(),
    }
}

// ---------- Suppressions and reports ----------

#[derive(Deserialize)]
pub struct ListQuery {
    q: Option<String>,
    limit: Option<i64>,
}

/// `GET /api/admin/suppressions?q=`: suppressed addresses, most recent first.
pub async fn list_suppressions(State(st): State<AppState>, _a: AdminUser, Query(q): Query<ListQuery>) -> ApiResult<Json<Value>> {
    let (items, total) = bounces::list(&st.db, q.q.as_deref(), q.limit.unwrap_or(200).clamp(1, 1000)).await?;
    Ok(Json(json!({"items": items, "total": total})))
}

/// `DELETE /api/admin/suppressions/{id}`: mail to that address is allowed again.
pub async fn delete_suppression(State(st): State<AppState>, AdminUser(a): AdminUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    if !bounces::remove(&st.db, &id).await? {
        return Err(not_found("That address isn't on the suppression list"));
    }
    tracing::info!(admin = %a.email, id, "address removed from the suppression list");
    Ok(ok())
}

/// `GET /api/admin/mail-reports`: latest bounces and complaints received.
pub async fn list_reports(State(st): State<AppState>, _a: AdminUser, Query(q): Query<ListQuery>) -> ApiResult<Json<Value>> {
    let items = bounces::recent_reports(&st.db, q.limit.unwrap_or(50).clamp(1, 500)).await?;
    Ok(Json(json!({"items": items})))
}

// ---------- Storage cleanup ----------

/// `GET /api/admin/storage/cleanup`: settings, latest runs and the space freed in total.
pub async fn cleanup_status(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    let (runs, bytes, blobs) = cleanup::status(&st.db, 10).await?;
    Ok(Json(json!({
        "config": cleanup::CleanupConfig::from_env(),
        "runs": runs,
        "total": {"bytes_freed": bytes, "blobs_deleted": blobs},
    })))
}

/// `POST /api/admin/storage/cleanup`: asks the background task to run now (202; it runs on its own).
pub async fn run_cleanup(_a: AdminUser) -> Response {
    cleanup::trigger();
    (StatusCode::ACCEPTED, Json(json!({"ok": true}))).into_response()
}
