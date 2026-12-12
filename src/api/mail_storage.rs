//! Mail storage: the user's usage and quota, quotas set by an admin (see `crate::quota`), and
//! importing an mbox file (see `crate::mbox`).

use super::{AdminUser, ApiError, ApiResult, AppState, CurrentUser, bad, conflict, not_found};
use crate::{mbox, quota, util};
use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::StatusCode,
    routing::{get, post, put},
};
use futures_util::TryStreamExt;
use serde::Deserialize;
use serde_json::{Value, json};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/mail/quota", get(my_quota))
        .route("/admin/mail/quotas", get(admin_quotas).put(admin_put_default))
        .route("/admin/mail/quotas/{user_id}", put(admin_put_quota))
        .route("/mail/imports", get(list_imports).post(start_import).layer(DefaultBodyLimit::disable()))
        .route("/mail/imports/{id}", get(get_import))
        .route("/mail/imports/{id}/cancel", post(cancel_import))
}

// ---------- Quotas ----------

/// The signed-in user's mail usage and limit.
pub async fn my_quota(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    Ok(Json(serde_json::to_value(quota::status(&st.db, &u.mailbox_id).await?).map_err(anyhow::Error::from)?))
}

/// id, email, name, bytes used, messages, own quota, has an own quota.
type QuotaRow = (String, String, String, i64, i64, Option<i64>, bool);

/// Usage of every user, their quota and the organisation's default.
pub async fn admin_quotas(State(st): State<AppState>, AdminUser(_a): AdminUser) -> ApiResult<Json<Value>> {
    let rows: Vec<QuotaRow> = sqlx::query_as(
        "SELECT u.id, u.email, u.name,
            COALESCE((SELECT SUM(m.size)::bigint FROM messages m WHERE m.mailbox_id = u.mailbox_id), 0),
            (SELECT COUNT(*) FROM messages m WHERE m.mailbox_id = u.mailbox_id),
            q.quota_bytes, q.user_id IS NOT NULL
         FROM users u LEFT JOIN mail_quotas q ON q.user_id = u.id ORDER BY 4 DESC, u.email",
    )
    .fetch_all(&st.db)
    .await?;
    let default = quota::default_quota(&st.db).await?;
    let total: i64 = rows.iter().map(|r| r.3).sum();
    let users: Vec<Value> = rows
        .into_iter()
        .map(|(id, email, name, used, messages, own, custom)| {
            let limit = if custom { own.filter(|q| *q > 0) } else { default };
            let s = quota::status_of(used, limit);
            json!({"id": id, "email": email, "name": name, "used": used, "messages": messages, "custom_quota": custom,
                   "quota": limit, "percent": s.percent, "level": s.level})
        })
        .collect();
    Ok(Json(json!({"users": users, "total": total, "default_quota_bytes": default})))
}

#[derive(Deserialize)]
pub struct DefaultBody {
    /// Bytes; `null` or 0 = no limit.
    #[serde(default, deserialize_with = "util::double_option")]
    default_quota_bytes: Option<Option<i64>>,
}

/// Changes the organisation's default quota (applies to users without their own).
pub async fn admin_put_default(State(st): State<AppState>, AdminUser(me): AdminUser, Json(b): Json<DefaultBody>) -> ApiResult<Json<Value>> {
    if let Some(q) = b.default_quota_bytes {
        if q.is_some_and(|q| q < 0) {
            return Err(bad("The quota can't be negative"));
        }
        quota::set_default_quota(&st.db, q).await?;
        tracing::info!(admin = %me.email, quota = ?q, "default mail quota changed");
    }
    admin_quotas(State(st), AdminUser(me)).await
}

/// A user's quota. Whatever isn't sent is kept: `{}` changes nothing.
#[derive(Deserialize)]
pub struct QuotaBody {
    /// Own quota in bytes; `null` = no limit.
    #[serde(default, deserialize_with = "util::double_option")]
    quota_bytes: Option<Option<i64>>,
    /// `true` = remove the own quota and go back to the default.
    #[serde(default)]
    default: bool,
}

pub async fn admin_put_quota(
    State(st): State<AppState>,
    AdminUser(me): AdminUser,
    Path(user_id): Path<String>,
    Json(b): Json<QuotaBody>,
) -> ApiResult<Json<Value>> {
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE id = $1)").bind(&user_id).fetch_one(&st.db).await?;
    if !exists {
        return Err(not_found("User not found"));
    }
    match (b.default, b.quota_bytes) {
        (true, Some(_)) => return Err(bad("Send “default: true” or “quota_bytes”, not both")),
        (true, None) => {
            sqlx::query("DELETE FROM mail_quotas WHERE user_id = $1").bind(&user_id).execute(&st.db).await?;
        }
        (false, Some(q)) => {
            if q.is_some_and(|q| q < 0) {
                return Err(bad("The quota can't be negative"));
            }
            sqlx::query(
                "INSERT INTO mail_quotas (user_id, quota_bytes) VALUES ($1, $2) ON CONFLICT(user_id) DO UPDATE SET quota_bytes = excluded.quota_bytes",
            )
            .bind(&user_id)
            .bind(q.filter(|q| *q > 0))
            .execute(&st.db)
            .await?;
        }
        (false, None) => {}
    }
    tracing::info!(admin = %me.email, user = user_id, "mail quota changed");
    admin_quotas(State(st), AdminUser(me)).await
}

// ---------- mbox import ----------

type ImportRow = (String, String, String, Option<String>, String, i64, i64, i32, i32, i32, Option<String>, i64, Option<i64>);

const IMPORT_COLUMNS: &str =
    "id, filename, folder, label_id, status, total_bytes, processed_bytes, imported, duplicates, failed, error, created_at, finished_at";

fn import_json(r: &ImportRow) -> Value {
    let percent = if r.5 > 0 { ((r.6 as f64 / r.5 as f64) * 1000.0).round() / 10.0 } else { 100.0 };
    json!({
        "id": r.0, "filename": r.1, "folder": r.2, "label_id": r.3, "status": r.4, "total_bytes": r.5,
        "processed_bytes": r.6, "percent": percent.min(100.0), "imported": r.7, "duplicates": r.8, "failed": r.9,
        "error": r.10, "created_at": r.11, "finished_at": r.12,
    })
}

async fn load_import(st: &AppState, user_id: &str, id: &str) -> ApiResult<ImportRow> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {IMPORT_COLUMNS} FROM mail_imports WHERE id = $1 AND user_id = $2")))
        .bind(id)
        .bind(user_id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| not_found("Import not found"))
}

/// The user's imports, most recent first (the last 20).
pub async fn list_imports(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let rows: Vec<ImportRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {IMPORT_COLUMNS} FROM mail_imports WHERE user_id = $1 ORDER BY created_at DESC, id DESC LIMIT 20"
    )))
    .bind(&u.id)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(json!({"imports": rows.iter().map(import_json).collect::<Vec<_>>()})))
}

pub async fn get_import(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"import": import_json(&load_import(&st, &u.id, &id).await?)})))
}

#[derive(Deserialize)]
pub struct ImportParams {
    /// inbox (default) | archive: where received messages go.
    folder: Option<String>,
    /// Label (by id) for every imported conversation.
    label_id: Option<String>,
    /// Name of the uploaded file (shown in the list).
    filename: Option<String>,
}

/// Uploads an mbox file (request body) and queues its import.
pub async fn start_import(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Query(p): Query<ImportParams>,
    body: Body,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let folder = match p.folder.as_deref().unwrap_or("inbox") {
        "inbox" => "inbox",
        "archive" => "archive",
        _ => return Err(bad("The folder must be inbox or archive")),
    };
    let label = p.label_id.filter(|l| !l.trim().is_empty());
    if let Some(l) = &label {
        let mine: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM labels WHERE id = $1 AND user_id = $2)")
            .bind(l)
            .bind(&u.id)
            .fetch_one(&st.db)
            .await?;
        if !mine {
            return Err(bad("The chosen label doesn't exist"));
        }
    }
    let busy: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM mail_imports WHERE user_id = $1 AND status IN ('queued', 'running'))")
            .bind(&u.id)
            .fetch_one(&st.db)
            .await?;
    if busy {
        return Err(conflict("Another import is in progress: wait for it to finish"));
    }
    if quota::check(&st.db, &u.mailbox_id, None).await? != quota::Verdict::Ok {
        return Err(ApiError(StatusCode::INSUFFICIENT_STORAGE, "Your mailbox is full: free some space before importing".into()));
    }
    let filename = util::truncate_chars(
        p.filename
            .as_deref()
            .unwrap_or("")
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("")
            .chars()
            .filter(|c| !c.is_control())
            .collect::<String>()
            .trim(),
        200,
    );
    let stream = body.into_data_stream().map_err(std::io::Error::other);
    let stored = match st.ing.blobs.put_stream("imports", Box::pin(stream), mbox::MAX_MBOX_BYTES).await {
        Ok(s) => s,
        Err(e) if e.downcast_ref::<crate::blob::TooLarge>().is_some() => {
            return Err(ApiError(StatusCode::PAYLOAD_TOO_LARGE, "The file is too large (4 GB at most)".into()));
        }
        Err(e) => return Err(e.into()),
    };
    if stored.size == 0 {
        return Err(bad("The file is empty"));
    }
    let id = util::new_id("imp");
    sqlx::query(
        "INSERT INTO mail_imports (id, user_id, filename, blob_key, folder, label_id, status, total_bytes, created_at)
         VALUES ($1, $2, $3, $4, $5, $6, 'queued', $7, $8)",
    )
    .bind(&id)
    .bind(&u.id)
    .bind(if filename.is_empty() { "mailbox.mbox".to_string() } else { filename })
    .bind(&stored.key)
    .bind(folder)
    .bind(&label)
    .bind(stored.size as i64)
    .bind(util::now())
    .execute(&st.db)
    .await?;
    st.queue.enqueue(mbox::IMPORT_JOB, &mbox::ImportPayload { import_id: id.clone() }).await?;
    tracing::info!(user = %u.email, import = id, bytes = stored.size, "mbox import queued");
    Ok((StatusCode::ACCEPTED, Json(json!({"import": import_json(&load_import(&st, &u.id, &id).await?)}))))
}

/// Stops an import that hasn't finished (what was already imported stays).
pub async fn cancel_import(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    load_import(&st, &u.id, &id).await?;
    sqlx::query(
        "UPDATE mail_imports SET status = 'cancelled', finished_at = $3 WHERE id = $1 AND user_id = $2 AND status IN ('queued', 'running')",
    )
    .bind(&id)
    .bind(&u.id)
    .bind(util::now())
    .execute(&st.db)
    .await?;
    Ok(Json(json!({"import": import_json(&load_import(&st, &u.id, &id).await?)})))
}
