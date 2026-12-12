//! Admin → Audit log (see `crate::audit`): list with filters and pages, CSV export, retention and
//! the middleware that records every change made as an admin.

use super::{AdminUser, ApiError, ApiResult, AppState, bad};
use crate::{apikeys::KeyAuth, audit, users::User};
use axum::{
    Json,
    body::Body,
    extract::{MatchedPath, Query, Request, State},
    http::{HeaderValue, Method, StatusCode, header, request::Parts},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// Largest JSON body summarised for the log; larger bodies are recorded without details.
const MAX_SUMMARY_BODY: usize = 64 * 1024;

/// Filled in by the `AdminUser` extractor when a request that changes something is authorised as
/// an admin: the middleware records it after the handler answers.
#[derive(Clone, Default)]
pub(crate) struct AuditSlot(Arc<Mutex<Option<User>>>);

pub(crate) fn mark_admin(parts: &Parts, u: &User) {
    if let Some(slot) = parts.extensions.get::<AuditSlot>() {
        *slot.0.lock().expect("mutex not poisoned") = Some(u.clone());
    }
}

/// Values of the route's parameters: `/admin/users/{id}` + `/admin/users/usr_1` → `["usr_1"]`.
fn params(template: &str, path: &str) -> Vec<String> {
    template
        .split('/')
        .zip(path.split('/'))
        .filter(|(t, _)| t.starts_with('{'))
        .map(|(_, v)| v.to_string())
        .filter(|v| !v.is_empty())
        .collect()
}

/// Readable target: the user's email or the domain's name when the parameter is one of their ids.
async fn target(st: &AppState, values: &[String]) -> Option<String> {
    if values.is_empty() {
        return None;
    }
    let mut out = Vec::new();
    for v in values {
        let name: Option<String> =
            sqlx::query_scalar("SELECT email FROM users WHERE id = $1 UNION ALL SELECT name FROM domains WHERE id = $1 LIMIT 1")
                .bind(v)
                .fetch_optional(&st.db)
                .await
                .ok()
                .flatten();
        out.push(name.unwrap_or_else(|| v.clone()));
    }
    Some(out.join(" / "))
}

/// Records the changes made as an admin (any method other than GET/HEAD/OPTIONS that the handler
/// accepted with a 2xx). Applied as a route layer, so the route's template is known.
pub(crate) async fn record_admin_changes(State(st): State<AppState>, req: Request, next: Next) -> Response {
    if matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS) {
        return next.run(req).await;
    }
    let slot = AuditSlot::default();
    let (mut parts, body) = req.into_parts();
    parts.extensions.insert(slot.clone());
    let path = parts.uri.path().to_string();
    let path = path.strip_prefix("/api").unwrap_or(&path).to_string();
    let template = parts.extensions.get::<MatchedPath>().map(|m| m.as_str().to_string()).unwrap_or_else(|| path.clone());
    let template = template.strip_prefix("/api").unwrap_or(&template).to_string();
    let json_body =
        parts.headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|c| c.starts_with("application/json"));
    let small = parts
        .headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok())
        .is_some_and(|n| n <= MAX_SUMMARY_BODY);
    let (body, details) = if json_body && small {
        match axum::body::to_bytes(body, MAX_SUMMARY_BODY).await {
            Ok(bytes) => {
                let details = serde_json::from_slice::<Value>(&bytes).ok().and_then(|v| audit::summarize_body(&v));
                (Body::from(bytes), details)
            }
            Err(_) => return ApiError(StatusCode::BAD_REQUEST, "The request body is too large".into()).into_response(),
        }
    } else {
        (body, None)
    };
    let admin_route = path.starts_with("/admin");
    let target = if admin_route { target(&st, &params(&template, &path)).await } else { None };
    let client = super::security::client_info(&parts);
    let via = match parts.extensions.get::<KeyAuth>() {
        Some(k) if k.key_id == "asistente" => "assistant",
        Some(_) => "api_key",
        None => "web",
    };
    let method = parts.method.clone();
    let res = next.run(Request::from_parts(parts, body)).await;
    let who = slot.0.lock().expect("mutex not poisoned").take();
    if let Some(u) = who.filter(|_| res.status().is_success()) {
        // Without a parameter naming it, the target of a non-admin route is unknown.
        let target = if admin_route { target } else { None };
        let entry = audit::NewEntry {
            actor_id: Some(u.id.clone()),
            actor_email: u.email.clone(),
            via: via.into(),
            action: format!("{method} {template}"),
            target,
            details,
            ip: client.ip,
            status: Some(i32::from(res.status().as_u16())),
        };
        if let Err(e) = audit::record(&st.db, &entry).await {
            tracing::warn!(error = %e, action = %entry.action, "couldn't record an audit log entry");
        }
    }
    res
}

// ---------- Admin → Audit log ----------

pub async fn audit_list(State(st): State<AppState>, _a: AdminUser, Query(f): Query<audit::Filter>) -> ApiResult<Json<Value>> {
    let (entries, next) = audit::list(&st.db, &f).await?;
    Ok(Json(json!({
        "entries": entries,
        "next_before": next,
        "retention_days": audit::retention_days(&st.db).await?,
    })))
}

/// The filtered entries as CSV (at most 50,000).
pub async fn audit_export(State(st): State<AppState>, _a: AdminUser, Query(f): Query<audit::Filter>) -> ApiResult<Response> {
    let csv = audit::export_csv(&st.db, &f).await?;
    let name = format!("rustmail-audit-{}.csv", chrono::Utc::now().format("%Y%m%d-%H%M%S"));
    let mut res = csv.into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/csv; charset=utf-8"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{name}\"")) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    Ok(res)
}

#[derive(Deserialize)]
pub struct AuditSettings {
    retention_days: i64,
}

pub async fn put_audit_settings(State(st): State<AppState>, _a: AdminUser, Json(b): Json<AuditSettings>) -> ApiResult<Json<Value>> {
    if !(audit::MIN_RETENTION_DAYS..=audit::MAX_RETENTION_DAYS).contains(&b.retention_days) {
        return Err(bad(format!(
            "The retention period must be between {} and {} days",
            audit::MIN_RETENTION_DAYS,
            audit::MAX_RETENTION_DAYS
        )));
    }
    audit::set_retention_days(&st.db, b.retention_days).await?;
    let purged = audit::purge(&st.db).await?;
    Ok(Json(json!({"retention_days": b.retention_days, "purged": purged})))
}

#[cfg(test)]
mod tests {
    use super::params;

    #[test]
    fn route_params() {
        assert_eq!(params("/admin/users/{id}", "/admin/users/usr_1"), vec!["usr_1"]);
        assert_eq!(params("/admin/domains/{id}/cloudflare/send", "/admin/domains/dom_2/cloudflare/send"), vec!["dom_2"]);
        assert!(params("/admin/settings", "/admin/settings").is_empty());
    }
}
