//! Meeting transcripts: availability, audio upload from the call, reading, analysis and templates.
//! The logic lives in `crate::meet_ai`.

use super::{ApiError, ApiResult, AppState, CurrentUser, bad, not_found, ok};
use crate::{
    meet_ai::{self, Section, Uploader},
    util,
};
use axum::{
    Json,
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
};
use serde::Deserialize;
use serde_json::{Value, json};

/// Custom templates per user.
const MAX_TEMPLATES: i64 = 50;

/// `GET /meet/transcription/status`: whether the user can transcribe calls, and with which templates.
pub async fn status(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let (available, reason, limit) = match meet_ai::availability(&st.db, &u.id).await {
        Ok(t) => (true, None, t.monthly_minutes_per_user),
        Err(r) => (false, Some(r), 0),
    };
    Ok(Json(json!({
        "available": available,
        "reason": reason,
        "minutes_used": meet_ai::month_minutes(&st.db, &u.id).await?,
        "minutes_limit": limit,
        "templates": meet_ai::templates(&st.db, &u.id).await?,
    })))
}

#[derive(Deserialize)]
pub struct ChunkQuery {
    token: String,
    /// Milliseconds since the transcription started.
    start: i64,
    duration: i64,
    /// Moments with speech, relative to the chunk: `"0-1200,3400-5100"`.
    #[serde(default)]
    talk: String,
}

/// `POST /meet/transcription/chunk`: a chunk of a participant's own microphone (raw audio body).
/// No session needed (guests too): the token is the grant the call gave them when they agreed.
pub async fn upload_chunk(
    State(st): State<AppState>,
    Query(q): Query<ChunkQuery>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let Some(g) = st.meet.grant(&q.token) else {
        return Err(ApiError(StatusCode::FORBIDDEN, "This call is no longer being transcribed".into()));
    };
    if body.len() > meet_ai::MAX_CHUNK_BYTES {
        return Err(ApiError(StatusCode::PAYLOAD_TOO_LARGE, "The audio chunk is too large".into()));
    }
    let mime = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("");
    let talk = meet_ai::parse_talk(&q.talk, q.duration.max(0)).ok_or_else(|| bad("The speech times aren't valid"))?;
    let up =
        Uploader { transcript_id: g.transcript_id, speaker_key: g.speaker_key, name: g.name, user_id: g.user_id, started_at: g.started_at };
    let id = meet_ai::accept_chunk(&st.ing, &st.queue, &up, q.start, q.duration, &talk, mime, body.to_vec()).await.map_err(bad)?;
    Ok(Json(json!({"ok": true, "id": id})))
}

async fn can_read(st: &AppState, id: &str, user_id: &str) -> ApiResult<()> {
    let ok: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM meet_transcript_access WHERE transcript_id = $1 AND user_id = $2)")
        .bind(id)
        .bind(user_id)
        .fetch_one(&st.db)
        .await?;
    if ok { Ok(()) } else { Err(not_found("Transcript not found")) }
}

type Row = (
    String,
    String,
    String,
    String,
    String,
    i64,
    Option<i64>,
    String,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
);

const SELECT: &str =
    "SELECT t.id, t.room_code, t.title, t.started_by, u.name, t.started_at, t.ended_at, t.status, t.language, t.template_id,
        t.analysis_status, t.analysis, t.analysis_model, t.analysis_error
    FROM meet_transcripts t JOIN users u ON u.id = t.started_by";

fn summary_json(r: &Row, me: &str) -> Value {
    let (id, room, title, by, by_name, started, ended, status, language, template, a_status, analysis, _, _) = r;
    let summary =
        analysis.as_deref().and_then(|a| serde_json::from_str::<Value>(a).ok()).map(|v| v["summary"].clone()).unwrap_or(Value::Null);
    json!({
        "id": id, "room_code": room, "title": title,
        "started_by": {"id": by, "name": by_name}, "mine": by == me,
        "started_at": started, "ended_at": ended, "duration_ms": meet_ai::duration_of(*started, *ended),
        "status": status, "language": language, "template_id": template,
        "analysis_status": a_status, "summary": summary,
    })
}

/// `GET /meet/transcripts`: transcripts the user can read, newest first.
pub async fn list(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} JOIN meet_transcript_access a ON a.transcript_id = t.id AND a.user_id = $1 ORDER BY t.started_at DESC LIMIT 500"
    )))
    .bind(&u.id)
    .fetch_all(&st.db)
    .await?;
    let ids: Vec<String> = rows.iter().map(|r| r.0.clone()).collect();
    let names: Vec<(String, String)> =
        sqlx::query_as("SELECT transcript_id, name FROM meet_speakers WHERE transcript_id = ANY($1) ORDER BY name")
            .bind(&ids)
            .fetch_all(&st.db)
            .await?;
    let items: Vec<Value> = rows
        .iter()
        .map(|r| {
            let mut v = summary_json(r, &u.id);
            v["speakers"] = json!(names.iter().filter(|(t, _)| *t == r.0).map(|(_, n)| n).collect::<Vec<_>>());
            v
        })
        .collect();
    Ok(Json(json!({"transcripts": items})))
}

/// `GET /meet/transcripts/{id}`: everything: text, speakers, statistics and analysis.
pub async fn get(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    can_read(&st, &id, &u.id).await?;
    let r: Row = sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT} WHERE t.id = $1")))
        .bind(&id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| not_found("Transcript not found"))?;
    let speakers = meet_ai::speakers(&st.db, &id).await?;
    let segments = meet_ai::segments(&st.db, &id).await?;
    let talk = meet_ai::talk(&st.db, &id).await?;
    let stats = meet_ai::stats(&speakers, &talk, &segments, meet_ai::duration_of(r.5, r.6));
    let chunks: Vec<(String, i64)> = sqlx::query_as("SELECT status, COUNT(*) FROM meet_chunks WHERE transcript_id = $1 GROUP BY status")
        .bind(&id)
        .fetch_all(&st.db)
        .await?;
    let count = |s: &str| chunks.iter().find(|(k, _)| k == s).map(|(_, n)| *n).unwrap_or(0);
    let owner: Option<String> =
        sqlx::query_scalar("SELECT owner_user_id FROM meet_rooms WHERE code = $1").bind(&r.1).fetch_optional(&st.db).await?;
    let mut v = summary_json(&r, &u.id);
    v["speakers"] = json!(speakers);
    v["segments"] = json!(segments);
    v["stats"] = json!(stats);
    // When each person was speaking (for the timeline): `[speaker, start_ms, end_ms]`.
    v["talk"] = json!(talk);
    v["analysis"] = r.11.as_deref().and_then(|a| serde_json::from_str(a).ok()).unwrap_or(Value::Null);
    v["analysis_model"] = json!(r.12);
    v["analysis_error"] = json!(r.13);
    v["chunks"] = json!({"pending": count("pending"), "failed": count("failed"), "skipped": count("skipped"), "done": count("done")});
    v["can_delete"] = json!(r.3 == u.id || owner.as_deref() == Some(u.id.as_str()));
    v["template"] = json!(meet_ai::template(&st.db, &u.id, &r.9).await?);
    // Every analysis made so far, one per template, oldest first.
    let rows: Vec<(String, String, String, String, i64, Option<String>)> = sqlx::query_as(
        "SELECT a.template_id, a.template_name, a.analysis, a.model, a.created_at, u.name FROM meet_analyses a
         LEFT JOIN users u ON u.id = a.created_by WHERE a.transcript_id = $1 ORDER BY a.created_at",
    )
    .bind(&id)
    .fetch_all(&st.db)
    .await?;
    let mut analyses = Vec::new();
    for (tid, name, analysis, model, at, by) in rows {
        let builtin = meet_ai::builtin_templates().iter().any(|t| t.id == tid);
        analyses.push(json!({
            "template_id": tid, "template_name": name, "builtin": builtin, "model": model, "created_at": at, "by": by,
            "analysis": serde_json::from_str::<Value>(&analysis).unwrap_or(Value::Null),
        }));
    }
    v["analyses"] = json!(analyses);
    Ok(Json(v))
}

#[derive(Deserialize)]
pub struct Rename {
    title: String,
}

/// `PATCH /meet/transcripts/{id}`: renames it.
pub async fn rename(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Json(b): Json<Rename>,
) -> ApiResult<Json<Value>> {
    can_read(&st, &id, &u.id).await?;
    let title = util::truncate_chars(b.title.trim(), 120);
    if title.is_empty() {
        return Err(bad("The title can't be empty"));
    }
    sqlx::query("UPDATE meet_transcripts SET title = $2 WHERE id = $1").bind(&id).bind(&title).execute(&st.db).await?;
    Ok(Json(json!({"ok": true, "title": title})))
}

/// `DELETE /meet/transcripts/{id}`: whoever started it or the room owner. Deletes the text, the
/// statistics, the analysis and any audio not yet transcribed.
pub async fn delete(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    can_read(&st, &id, &u.id).await?;
    let allowed: bool = sqlx::query_scalar(
        "SELECT t.started_by = $2 OR COALESCE(r.owner_user_id = $2, FALSE) FROM meet_transcripts t LEFT JOIN meet_rooms r ON r.code = t.room_code WHERE t.id = $1",
    )
    .bind(&id)
    .bind(&u.id)
    .fetch_one(&st.db)
    .await?;
    if !allowed {
        return Err(ApiError(StatusCode::FORBIDDEN, "Only whoever started the transcription or the room owner can delete it".into()));
    }
    if st.meet.transcript_id(&live_room(&st, &id).await?).as_deref() == Some(id.as_str()) {
        return Err(ApiError(StatusCode::CONFLICT, "Stop the transcription in the call before deleting it".into()));
    }
    let keys: Vec<String> = sqlx::query_scalar("SELECT blob_key FROM meet_chunks WHERE transcript_id = $1 AND blob_key IS NOT NULL")
        .bind(&id)
        .fetch_all(&st.db)
        .await?;
    sqlx::query("DELETE FROM meet_transcripts WHERE id = $1").bind(&id).execute(&st.db).await?;
    for k in keys {
        let _ = st.ing.blobs.delete(&k).await;
    }
    Ok(ok())
}

async fn live_room(st: &AppState, id: &str) -> ApiResult<String> {
    Ok(sqlx::query_scalar("SELECT room_code FROM meet_transcripts WHERE id = $1").bind(id).fetch_one(&st.db).await?)
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Analyze {
    template_id: Option<String>,
}

/// `POST /meet/transcripts/{id}/analyze`: analyses it again (optionally with another template), with
/// the AI of whoever asks.
pub async fn analyze(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    body: Option<Json<Analyze>>,
) -> ApiResult<Json<Value>> {
    can_read(&st, &id, &u.id).await?;
    let (status, a_status): (String, String) =
        sqlx::query_as("SELECT status, analysis_status FROM meet_transcripts WHERE id = $1").bind(&id).fetch_one(&st.db).await?;
    if status != "ready" {
        return Err(ApiError(StatusCode::CONFLICT, "The transcript isn't finished yet".into()));
    }
    if a_status == "pending" {
        return Err(ApiError(StatusCode::CONFLICT, "It's already being analysed".into()));
    }
    crate::api::ai::prepare(&st, &u.id, crate::api::ai::Feature::Meetings).await?;
    let template_id = body.and_then(|Json(b)| b.template_id).map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
    if let Some(t) = &template_id
        && meet_ai::template(&st.db, &u.id, t).await?.is_none()
    {
        return Err(bad("That template doesn't exist"));
    }
    sqlx::query("UPDATE meet_transcripts SET analysis_status = 'pending', analysis_error = NULL, template_id = COALESCE($2, template_id) WHERE id = $1")
        .bind(&id)
        .bind(&template_id)
        .execute(&st.db)
        .await?;
    st.queue.enqueue(meet_ai::FINALIZE_JOB, &meet_ai::FinalizeJob { transcript_id: id.clone(), user_id: u.id.clone() }).await?;
    Ok(Json(json!({"ok": true, "analysis_status": "pending"})))
}

// ---------- Templates ----------

/// `GET /meet/templates`
pub async fn templates(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"templates": meet_ai::templates(&st.db, &u.id).await?})))
}

#[derive(Deserialize)]
pub struct TemplateInput {
    name: String,
    #[serde(default)]
    instructions: String,
    sections: Vec<Section>,
    /// For the whole organization (admins only).
    #[serde(default)]
    org: bool,
}

fn clean_template(b: &TemplateInput) -> ApiResult<(String, String, String)> {
    let name = util::truncate_chars(b.name.trim(), 80);
    if name.is_empty() {
        return Err(bad("The template needs a name"));
    }
    if b.instructions.chars().count() > 2000 {
        return Err(bad("The instructions can't be longer than 2000 characters"));
    }
    let sections = meet_ai::clean_sections(&b.sections).map_err(bad)?;
    Ok((name, b.instructions.trim().to_string(), serde_json::to_string(&sections).map_err(anyhow::Error::from)?))
}

/// `POST /meet/templates`
pub async fn create_template(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Json(b): Json<TemplateInput>,
) -> ApiResult<Json<Value>> {
    if b.org && !u.is_admin {
        return Err(ApiError(StatusCode::FORBIDDEN, "Only admins can share templates with the organization".into()));
    }
    let (name, instructions, sections) = clean_template(&b)?;
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM meet_templates WHERE owner_user_id = $1").bind(&u.id).fetch_one(&st.db).await?;
    if n >= MAX_TEMPLATES {
        return Err(bad(format!("You can have up to {MAX_TEMPLATES} templates")));
    }
    let id = util::new_id("tpl");
    let now = util::now();
    sqlx::query("INSERT INTO meet_templates (id, owner_user_id, name, instructions, sections, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $6)")
        .bind(&id)
        .bind(if b.org { None } else { Some(&u.id) })
        .bind(&name)
        .bind(&instructions)
        .bind(&sections)
        .bind(now)
        .execute(&st.db)
        .await?;
    Ok(Json(json!({"template": meet_ai::template(&st.db, &u.id, &id).await?})))
}

/// Who can change a template: its owner, or an admin for the organization's.
async fn editable(st: &AppState, u: &crate::users::User, id: &str) -> ApiResult<()> {
    let owner: Option<Option<String>> =
        sqlx::query_scalar("SELECT owner_user_id FROM meet_templates WHERE id = $1").bind(id).fetch_optional(&st.db).await?;
    match owner {
        Some(Some(o)) if o == u.id => Ok(()),
        Some(None) if u.is_admin => Ok(()),
        Some(None) => Err(ApiError(StatusCode::FORBIDDEN, "Only admins can change the organization's templates".into())),
        _ => Err(not_found("Template not found")),
    }
}

/// `PUT /meet/templates/{id}`
pub async fn update_template(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Json(b): Json<TemplateInput>,
) -> ApiResult<Json<Value>> {
    editable(&st, &u, &id).await?;
    let (name, instructions, sections) = clean_template(&b)?;
    sqlx::query("UPDATE meet_templates SET name = $2, instructions = $3, sections = $4, updated_at = $5 WHERE id = $1")
        .bind(&id)
        .bind(&name)
        .bind(&instructions)
        .bind(&sections)
        .bind(util::now())
        .execute(&st.db)
        .await?;
    Ok(Json(json!({"template": meet_ai::template(&st.db, &u.id, &id).await?})))
}

/// `DELETE /meet/templates/{id}`
pub async fn delete_template(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    editable(&st, &u, &id).await?;
    sqlx::query("DELETE FROM meet_templates WHERE id = $1").bind(&id).execute(&st.db).await?;
    Ok(ok())
}
