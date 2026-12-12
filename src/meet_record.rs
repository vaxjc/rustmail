//! Call recordings: a host records the call in their own browser (a canvas with everyone's video and
//! the mix of everyone's audio, see `web/src/meet/callRecorder.ts`) and uploads it in numbered chunks
//! while recording. When it ends, the chunks are joined, in order, into a WebM file in the host's
//! Drive and deleted.
//!
//! The server never sees the call itself: it only receives what the host's browser records. Everyone
//! in the call is told that it's being recorded and by whom (see `meet::MeetHub::start_recording`).
//! If the host's browser disappears without finishing, a job saves what arrived ([`FINISH_JOB`]).

use crate::{
    db::Db,
    drive::{Drive, DriveError, Kind},
    ingest::Ingestor,
    queue::{Job, Queue},
    users::User,
    util,
};
use futures_util::{StreamExt, TryStreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Largest chunk the browser may upload (it sends one every few seconds).
pub const MAX_CHUNK_BYTES: usize = 16 * 1024 * 1024;
/// Largest recording (the rest isn't accepted).
pub const MAX_RECORDING_BYTES: i64 = 8 * 1024 * 1024 * 1024;
/// Most chunks per recording.
const MAX_CHUNKS: i64 = 20_000;
pub const FINISH_JOB: &str = "meet_recording_finish";
/// A recording with no new chunk for this long is considered abandoned and saved as it is.
pub const IDLE_SECS: i64 = 120;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FinishJob {
    pub id: String,
}

pub fn handles(kind: &str) -> bool {
    kind == FINISH_JOB
}

/// Creates the recording of a call for `user_id` (the host recording it).
pub async fn create(db: &Db, user_id: &str, code: &str, room_name: &str) -> anyhow::Result<String> {
    let id = util::new_id("rec");
    let now = util::now();
    sqlx::query(
        "INSERT INTO meet_recordings (id, room_code, user_id, title, status, started_at, updated_at) VALUES ($1, $2, $3, $4, 'recording', $5, $5)",
    )
    .bind(&id)
    .bind(code)
    .bind(user_id)
    .bind(util::truncate_chars(room_name, 120))
    .bind(now)
    .execute(db)
    .await?;
    Ok(id)
}

/// Error for the uploader, with the HTTP status to answer.
#[derive(Debug, PartialEq)]
pub enum ChunkError {
    NotFound,
    Closed,
    Invalid(String),
    TooLarge,
}

/// Stores chunk number `seq` (from 0) of a recording of `user_id`. Retrying the same chunk is harmless.
pub async fn accept_chunk(ing: &Ingestor, user_id: &str, id: &str, seq: i64, data: &[u8]) -> Result<(), ChunkError> {
    let db = &ing.db;
    let row: Option<(String, i64)> = sqlx::query_as("SELECT status, size FROM meet_recordings WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(user_id)
        .fetch_optional(db)
        .await
        .map_err(|e| ChunkError::Invalid(e.to_string()))?;
    let Some((status, size)) = row else { return Err(ChunkError::NotFound) };
    if status != "recording" {
        return Err(ChunkError::Closed);
    }
    if !(0..MAX_CHUNKS).contains(&seq) {
        return Err(ChunkError::Invalid("Invalid chunk number".into()));
    }
    if data.is_empty() {
        return Err(ChunkError::Invalid("Empty chunk".into()));
    }
    if data.len() > MAX_CHUNK_BYTES || size + data.len() as i64 > MAX_RECORDING_BYTES {
        return Err(ChunkError::TooLarge);
    }
    let key = ing.blobs.put(data).await.map_err(|e| ChunkError::Invalid(e.to_string()))?;
    let inserted = async {
        let mut tx = db.begin().await?;
        let n = sqlx::query(
            "INSERT INTO meet_recording_parts (recording_id, seq, size, blob_key) VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING",
        )
        .bind(id)
        .bind(seq as i32)
        .bind(data.len() as i64)
        .bind(&key)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if n > 0 {
            sqlx::query("UPDATE meet_recordings SET size = size + $1, updated_at = $2 WHERE id = $3")
                .bind(data.len() as i64)
                .bind(util::now())
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok::<bool, sqlx::Error>(n > 0)
    }
    .await;
    match inserted {
        Ok(true) => Ok(()),
        // Already had it (a retry): the new copy isn't needed.
        Ok(false) => {
            let _ = ing.blobs.delete(&key).await;
            Ok(())
        }
        Err(e) => {
            let _ = ing.blobs.delete(&key).await;
            Err(ChunkError::Invalid(e.to_string()))
        }
    }
}

async fn owner(db: &Db, user_id: &str) -> anyhow::Result<Option<User>> {
    Ok(sqlx::query_as::<_, User>("SELECT id, email, name, is_admin, mailbox_id FROM users WHERE id = $1 AND disabled = FALSE")
        .bind(user_id)
        .fetch_optional(db)
        .await?)
}

fn file_name(title: &str, started_at: i64, tz: Option<&str>) -> String {
    let when = crate::tz::format_local(started_at, tz, "%Y-%m-%d %H.%M");
    let title: String = title.chars().filter(|c| !"/\\:*?\"<>|".contains(*c) && !c.is_control()).collect();
    format!("Recording – {} – {when}.webm", util::truncate_chars(title.trim(), 80))
}

/// Joins the chunks into a file in the owner's Drive and deletes them. Idempotent: a recording that
/// is already saved returns its file. Without chunks it's discarded.
pub async fn finish(ing: &Ingestor, id: &str) -> anyhow::Result<Value> {
    let db = &ing.db;
    // Atomic step to `saving`: only one finisher (the browser or the fallback job) does the work.
    let claimed: Option<(String, String, i64, String)> = sqlx::query_as(
        "UPDATE meet_recordings SET status = 'saving', ended_at = COALESCE(ended_at, $1), updated_at = $1
         WHERE id = $2 AND status = 'recording' RETURNING user_id, title, started_at, mime",
    )
    .bind(util::now())
    .bind(id)
    .fetch_optional(db)
    .await?;
    let Some((user_id, title, started_at, mime)) = claimed else { return view(db, id).await };
    let parts: Vec<(String, i64)> = sqlx::query_as("SELECT blob_key, size FROM meet_recording_parts WHERE recording_id = $1 ORDER BY seq")
        .bind(id)
        .fetch_all(db)
        .await?;
    if parts.is_empty() {
        set_status(db, id, "discarded", None, None).await?;
        return view(db, id).await;
    }
    let Some(user) = owner(db, &user_id).await? else {
        drop_parts(ing, id).await?;
        set_status(db, id, "failed", Some("The account no longer exists"), None).await?;
        return view(db, id).await;
    };
    let total: i64 = parts.iter().map(|(_, s)| s).sum();
    let keys: Vec<String> = parts.into_iter().map(|(k, _)| k).collect();
    let blobs = ing.blobs.clone();
    let stream: crate::blob::ByteStream = Box::pin(
        futures_util::stream::iter(keys)
            .then(move |k| {
                let blobs = blobs.clone();
                async move { blobs.open(&k, None).await.map_err(std::io::Error::other) }
            })
            .try_flatten(),
    );
    let tz = crate::ai::load_user(db, &user.id).await.ok().and_then(|u| u.timezone);
    let drive = Drive::new(db.clone(), ing.blobs.clone());
    let res = drive
        .create_file(&user, None, &file_name(&title, started_at, tz.as_deref()), Some(&mime), Kind::File, stream, Some(total as u64))
        .await;
    match res {
        Ok(item) => {
            drop_parts(ing, id).await?;
            set_status(db, id, "saved", None, Some(&item.id)).await?;
        }
        Err(e) => {
            // Without space in Drive (or another problem) the chunks are kept a while so it can be retried.
            let msg = match &e {
                DriveError::Quota(m) | DriveError::Invalid(m) | DriveError::Forbidden(m) | DriveError::Conflict(m) => m.clone(),
                other => other.to_string(),
            };
            tracing::warn!(error = %msg, recording = id, "could not save the recording to Drive");
            set_status(db, id, "failed", Some(&msg), None).await?;
        }
    }
    view(db, id).await
}

/// Discards a recording (its owner): the chunks are deleted and nothing is saved.
pub async fn discard(ing: &Ingestor, user_id: &str, id: &str) -> anyhow::Result<bool> {
    let n = sqlx::query("UPDATE meet_recordings SET status = 'discarded', updated_at = $1 WHERE id = $2 AND user_id = $3 AND status IN ('recording', 'failed')")
        .bind(util::now())
        .bind(id)
        .bind(user_id)
        .execute(&ing.db)
        .await?
        .rows_affected();
    if n > 0 {
        drop_parts(ing, id).await?;
    }
    Ok(n > 0)
}

/// Tries again to save a recording that failed (for example after freeing space in Drive).
pub async fn retry(ing: &Ingestor, user_id: &str, id: &str) -> anyhow::Result<Option<Value>> {
    let n = sqlx::query("UPDATE meet_recordings SET status = 'recording', error = NULL, updated_at = $1 WHERE id = $2 AND user_id = $3 AND status = 'failed'")
        .bind(util::now())
        .bind(id)
        .bind(user_id)
        .execute(&ing.db)
        .await?
        .rows_affected();
    if n == 0 {
        return Ok(None);
    }
    Ok(Some(finish(ing, id).await?))
}

async fn drop_parts(ing: &Ingestor, id: &str) -> anyhow::Result<()> {
    let keys: Vec<String> = sqlx::query_scalar("DELETE FROM meet_recording_parts WHERE recording_id = $1 RETURNING blob_key")
        .bind(id)
        .fetch_all(&ing.db)
        .await?;
    for k in keys {
        let _ = ing.blobs.delete(&k).await;
    }
    Ok(())
}

async fn set_status(db: &Db, id: &str, status: &str, error: Option<&str>, item: Option<&str>) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE meet_recordings SET status = $1, error = $2, drive_item_id = COALESCE($3, drive_item_id), updated_at = $4 WHERE id = $5",
    )
    .bind(status)
    .bind(error)
    .bind(item)
    .bind(util::now())
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}

type Row = (String, String, String, String, i64, i64, Option<i64>, Option<String>, Option<String>);
const SELECT: &str = "SELECT id, room_code, title, status, size, started_at, ended_at, drive_item_id, error FROM meet_recordings";

fn row_json(r: Row) -> Value {
    let (id, room_code, title, status, size, started_at, ended_at, drive_item_id, error) = r;
    json!({"id": id, "room_code": room_code, "title": title, "status": status, "size": size, "started_at": started_at, "ended_at": ended_at, "drive_item_id": drive_item_id, "error": error})
}

pub async fn view(db: &Db, id: &str) -> anyhow::Result<Value> {
    let r: Row = sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT} WHERE id = $1"))).bind(id).fetch_one(db).await?;
    Ok(row_json(r))
}

/// The user's recordings, newest first.
pub async fn list(db: &Db, user_id: &str) -> anyhow::Result<Vec<Value>> {
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT} WHERE user_id = $1 ORDER BY started_at DESC LIMIT 200")))
        .bind(user_id)
        .fetch_all(db)
        .await?;
    Ok(rows.into_iter().map(row_json).collect())
}

/// The recording stopped in the call (or its host left): if the browser doesn't finish it, this job
/// saves it once it has been idle for [`IDLE_SECS`].
pub async fn schedule_finish(queue: &Queue, id: &str) {
    if let Err(e) = queue.enqueue_at(FINISH_JOB, &FinishJob { id: id.to_string() }, util::now() + IDLE_SECS + 5).await {
        tracing::warn!(error = %e, "could not schedule saving the recording");
    }
}

pub async fn handle_job(ing: &Ingestor, queue: &Queue, job: &Job) -> anyhow::Result<()> {
    match job.decode::<FinishJob>() {
        Ok(p) => {
            let idle: Option<i64> = sqlx::query_scalar("SELECT updated_at FROM meet_recordings WHERE id = $1 AND status = 'recording'")
                .bind(&p.id)
                .fetch_optional(&ing.db)
                .await?;
            match idle {
                // Still receiving chunks: try again later.
                Some(at) if util::now() - at < IDLE_SECS => {
                    queue.enqueue_at(FINISH_JOB, &p, at + IDLE_SECS + 5).await?;
                }
                Some(_) => {
                    finish(ing, &p.id).await?;
                }
                None => {}
            }
            queue.complete(job).await
        }
        Err(e) => queue.fail(job, &e.to_string(), true).await,
    }
}

/// Maintenance: recordings nobody finished (the server restarted while recording and the host never
/// came back) are saved; failed ones older than a week are discarded.
pub async fn sweep(ing: &Ingestor) -> anyhow::Result<()> {
    let now = util::now();
    let idle: Vec<String> = sqlx::query_scalar("SELECT id FROM meet_recordings WHERE status = 'recording' AND updated_at < $1")
        .bind(now - IDLE_SECS * 5)
        .fetch_all(&ing.db)
        .await?;
    for id in idle {
        if let Err(e) = finish(ing, &id).await {
            tracing::warn!(error = %e, recording = id, "could not save an abandoned recording");
        }
    }
    let old: Vec<String> = sqlx::query_scalar("SELECT id FROM meet_recordings WHERE status = 'failed' AND updated_at < $1")
        .bind(now - 7 * 86400)
        .fetch_all(&ing.db)
        .await?;
    for id in old {
        drop_parts(ing, &id).await?;
        set_status(&ing.db, &id, "discarded", None, None).await?;
    }
    Ok(())
}

/// Meet maintenance loop (every 5 minutes): chat retention, expired seats and abandoned recordings.
pub async fn run_maintenance(ing: Ingestor, mut shutdown: tokio::sync::watch::Receiver<bool>) {
    loop {
        if *shutdown.borrow() {
            return;
        }
        if let Err(e) = crate::meet::sweep(&ing.db).await {
            tracing::warn!(error = %e, "meetings maintenance");
        }
        if let Err(e) = sweep(&ing).await {
            tracing::warn!(error = %e, "recordings maintenance");
        }
        tokio::select! {
            _ = shutdown.changed() => return,
            _ = tokio::time::sleep(std::time::Duration::from_secs(300)) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_are_safe() {
        let n = file_name("Demo / cliente: \"X\"", 1_765_000_000, Some("Europe/Madrid"));
        assert!(n.starts_with("Recording – Demo  cliente X – 2025-12-06"), "{n}");
        assert!(n.ends_with(".webm"));
    }
}
