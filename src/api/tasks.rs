//! `/api/tasks/...`: lists and tasks (see src/tasks.rs). With an API key, GET needs the `read` scope and the
//! rest `write` (general rule of `apikeys::check`).

use super::{ApiError, ApiResult, AppState, CurrentUser, bad, ok};
use crate::{
    events::Event as BusEvent,
    tasks::{self, Filter, MoveInput, TaskError, TaskInput, TaskPatch},
    users::User,
};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use serde::Deserialize;
use serde_json::{Value, json};

impl From<TaskError> for ApiError {
    fn from(e: TaskError) -> Self {
        match e {
            TaskError::NotFound(m) => ApiError(StatusCode::NOT_FOUND, m.into()),
            TaskError::Bad(m) => ApiError(StatusCode::BAD_REQUEST, m),
            TaskError::Internal(e) => e.into(),
        }
    }
}

fn changed(st: &AppState, u: &User) {
    st.events.publish(BusEvent::TasksChanged { user_id: u.id.clone() });
}

// ---------- Listas ----------

pub async fn lists(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"lists": tasks::lists(&st.db, &u).await?})))
}

#[derive(Deserialize)]
pub struct ListBody {
    name: Option<String>,
}

pub async fn create_list(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<ListBody>) -> ApiResult<Json<Value>> {
    let l = tasks::create_list(&st.db, &u, b.name.as_deref().unwrap_or("")).await?;
    changed(&st, &u);
    Ok(Json(json!({"list": l})))
}

pub async fn update_list(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Json(b): Json<ListBody>,
) -> ApiResult<Json<Value>> {
    let l = match b.name {
        Some(n) => tasks::rename_list(&st.db, &u, &id, &n).await?,
        None => tasks::get_list(&st.db, &u, &id).await?,
    };
    changed(&st, &u);
    Ok(Json(json!({"list": l})))
}

pub async fn delete_list(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    tasks::delete_list(&st.db, &u, &id).await?;
    changed(&st, &u);
    Ok(ok())
}

pub async fn clear_completed(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let n = tasks::clear_completed(&st.db, &u, &id).await?;
    changed(&st, &u);
    Ok(Json(json!({"ok": true, "deleted": n})))
}

// ---------- Tareas ----------

#[derive(Deserialize)]
pub struct ListQuery {
    list_id: Option<String>,
    starred: Option<bool>,
    completed: Option<bool>,
    /// From / to (YYYY-MM-DD, inclusive): only tasks with a date in that range.
    due_from: Option<String>,
    due_to: Option<String>,
    thread_id: Option<String>,
    limit: Option<i64>,
}

pub async fn list(State(st): State<AppState>, CurrentUser(u): CurrentUser, Query(q): Query<ListQuery>) -> ApiResult<Json<Value>> {
    for d in [&q.due_from, &q.due_to].into_iter().flatten() {
        if !tasks::valid_date(d) {
            return Err(bad(format!("Invalid date “{d}” (format YYYY-MM-DD)")));
        }
    }
    let f = Filter {
        list_id: q.list_id.filter(|s| !s.is_empty()),
        starred: q.starred,
        completed: q.completed,
        due_from: q.due_from,
        due_to: q.due_to,
        thread_id: q.thread_id.filter(|s| !s.is_empty()),
        limit: q.limit.unwrap_or(tasks::MAX_TASKS).clamp(1, tasks::MAX_TASKS),
    };
    Ok(Json(json!({"tasks": tasks::list(&st.db, &u, &f).await?})))
}

pub async fn get(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"task": tasks::get(&st.db, &u, &id).await?})))
}

pub async fn create(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<TaskInput>) -> ApiResult<Json<Value>> {
    let t = tasks::create(&st.db, &u, b).await?;
    changed(&st, &u);
    Ok(Json(json!({"task": t})))
}

pub async fn update(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Json(b): Json<TaskPatch>,
) -> ApiResult<Json<Value>> {
    let t = tasks::update(&st.db, &u, &id, b).await?;
    changed(&st, &u);
    Ok(Json(json!({"task": t})))
}

pub async fn remove(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    tasks::delete(&st.db, &u, &id).await?;
    changed(&st, &u);
    Ok(ok())
}

pub async fn move_task(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Json(b): Json<MoveInput>,
) -> ApiResult<Json<Value>> {
    let t = tasks::move_task(&st.db, &u, &id, b).await?;
    changed(&st, &u);
    Ok(Json(json!({"task": t})))
}

pub async fn complete(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let (t, next) = tasks::complete(&st.db, &u, &id).await?;
    changed(&st, &u);
    Ok(Json(json!({"task": t, "next": next})))
}

pub async fn uncomplete(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let t = tasks::uncomplete(&st.db, &u, &id).await?;
    changed(&st, &u);
    Ok(Json(json!({"task": t})))
}
