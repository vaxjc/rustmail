//! Freeing space: a periodic background task that deletes what nothing uses anymore.
//!
//! Each run, in this order:
//! 1. **Finished jobs**: `done`, `cancelled` and `dead` jobs older than `RUSTMAIL_JOB_RETENTION_DAYS`
//!    (30), and direct delivery rows already delivered, bounced or expired for that long.
//! 2. **Expired sessions**.
//! 3. **Unused attachment uploads**: files uploaded in Compose more than `RUSTMAIL_UPLOAD_RETENTION_DAYS`
//!    (7) ago that no draft and no pending job (scheduled send) refers to: never sent, or discarded
//!    together with their draft.
//! 4. **Orphaned blobs**: files under `raw/` (mail, attachments, notices), `avatars/` and `sigimg/` of
//!    the blob directory that no row refers to. Drive (`drive/`) has its own sweeper.
//!
//! Safety: a blob is only deleted if its file is older than `RUSTMAIL_BLOB_GRACE_HOURS` (24; new blobs
//! are written before the row that refers to them) and, at that moment, no column of any table whose
//! name contains `blob` or ends in `_key` holds its key, and no pending or failed job mentions it. The
//! columns are discovered from the schema, so tables added later are covered as long as they follow
//! that naming. Only one run at a time, across processes too (a PostgreSQL advisory lock).

use crate::{blob::BlobStore, db::Db, util};
use serde::Serialize;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::{Duration, SystemTime},
};
use tokio::sync::{Notify, watch};

/// Namespaces of the blob directory this task sweeps.
pub const NAMESPACES: [&str; 3] = ["raw", "avatars", "sigimg"];
/// Advisory lock key ("rmclean").
const LOCK_ID: i64 = 0x0072_6d63_6c65_616e;
const BATCH: usize = 500;
/// Runs kept in `cleanup_runs`.
const KEEP_RUNS: i64 = 100;

#[derive(Debug, Clone, Serialize)]
pub struct CleanupConfig {
    pub enabled: bool,
    pub interval_hours: u64,
    pub job_retention_days: i64,
    pub upload_retention_days: i64,
    pub blob_grace_hours: i64,
}

impl Default for CleanupConfig {
    fn default() -> Self {
        Self { enabled: true, interval_hours: 6, job_retention_days: 30, upload_retention_days: 7, blob_grace_hours: 24 }
    }
}

impl CleanupConfig {
    /// From `RUSTMAIL_CLEANUP*` and the retention variables (see docs/configuration.md).
    pub fn from_env() -> Self {
        let d = Self::default();
        let num = |k: &str, def: i64, min: i64| -> i64 {
            crate::envvar::non_empty(k).and_then(|v| v.trim().parse::<i64>().ok()).map(|v| v.max(min)).unwrap_or(def)
        };
        Self {
            enabled: crate::envvar::non_empty("RUSTMAIL_CLEANUP").is_none_or(|v| !matches!(v.trim(), "false" | "0" | "off" | "no")),
            interval_hours: num("RUSTMAIL_CLEANUP_INTERVAL_HOURS", d.interval_hours as i64, 1) as u64,
            job_retention_days: num("RUSTMAIL_JOB_RETENTION_DAYS", d.job_retention_days, 1),
            upload_retention_days: num("RUSTMAIL_UPLOAD_RETENTION_DAYS", d.upload_retention_days, 1),
            blob_grace_hours: num("RUSTMAIL_BLOB_GRACE_HOURS", d.blob_grace_hours, 1),
        }
    }
}

/// What a run did.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct Summary {
    pub blobs_deleted: i64,
    pub bytes_freed: i64,
    pub uploads_deleted: i64,
    pub jobs_deleted: i64,
    pub deliveries_deleted: i64,
    pub sessions_deleted: i64,
}

/// One run. `Ok(None)` if another one is already in progress.
pub async fn run_once(db: &Db, blobs: &dyn BlobStore, blob_root: &Path, cfg: &CleanupConfig) -> anyhow::Result<Option<Summary>> {
    let mut lock = db.acquire().await?;
    let got: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock($1)").bind(LOCK_ID).fetch_one(&mut *lock).await?;
    if !got {
        return Ok(None);
    }
    let id = util::new_id("cln");
    let started = util::now();
    let res = async {
        sqlx::query("INSERT INTO cleanup_runs (id, started_at) VALUES ($1, $2)").bind(&id).bind(started).execute(db).await?;
        let mut s = Summary::default();
        purge_rows(db, cfg, &mut s).await?;
        sweep_blobs(db, blobs, blob_root, cfg, &mut s).await?;
        anyhow::Ok(s)
    }
    .await;
    let _ = sqlx::query("SELECT pg_advisory_unlock($1)").bind(LOCK_ID).execute(&mut *lock).await;
    drop(lock);
    let (s, error) = match &res {
        Ok(s) => (s.clone(), None),
        Err(e) => (Summary::default(), Some(e.to_string())),
    };
    sqlx::query(
        "UPDATE cleanup_runs SET finished_at = $2, blobs_deleted = $3, bytes_freed = $4, uploads_deleted = $5, jobs_deleted = $6,
             deliveries_deleted = $7, sessions_deleted = $8, error = $9 WHERE id = $1",
    )
    .bind(&id)
    .bind(util::now())
    .bind(s.blobs_deleted)
    .bind(s.bytes_freed)
    .bind(s.uploads_deleted)
    .bind(s.jobs_deleted)
    .bind(s.deliveries_deleted)
    .bind(s.sessions_deleted)
    .bind(&error)
    .execute(db)
    .await?;
    sqlx::query("DELETE FROM cleanup_runs WHERE id NOT IN (SELECT id FROM cleanup_runs ORDER BY started_at DESC, id DESC LIMIT $1)")
        .bind(KEEP_RUNS)
        .execute(db)
        .await?;
    res.map(Some)
}

async fn purge_rows(db: &Db, cfg: &CleanupConfig, s: &mut Summary) -> anyhow::Result<()> {
    let now = util::now();
    let job_cutoff = now - cfg.job_retention_days * 86_400;
    s.jobs_deleted = sqlx::query("DELETE FROM jobs WHERE status IN ('done', 'cancelled', 'dead') AND created_at < $1")
        .bind(job_cutoff)
        .execute(db)
        .await?
        .rows_affected() as i64;
    s.deliveries_deleted = sqlx::query("DELETE FROM direct_queue WHERE status IN ('sent', 'bounced', 'expired') AND updated_at < $1")
        .bind(job_cutoff)
        .execute(db)
        .await?
        .rows_affected() as i64;
    s.sessions_deleted = sqlx::query("DELETE FROM sessions WHERE expires_at < $1").bind(now).execute(db).await?.rows_affected() as i64;
    // Uploads no draft (any state, including scheduled sends) and no pending job refers to.
    s.uploads_deleted = sqlx::query(
        "DELETE FROM compose_uploads u WHERE u.created_at < $1
           AND NOT EXISTS (SELECT 1 FROM drafts d WHERE d.user_id = u.user_id AND strpos(d.attachments, u.id) > 0)
           AND NOT EXISTS (SELECT 1 FROM jobs j WHERE j.status = 'queued' AND strpos(j.payload, u.id) > 0)",
    )
    .bind(now - cfg.upload_retention_days * 86_400)
    .execute(db)
    .await?
    .rows_affected() as i64;
    Ok(())
}

/// Columns that may hold blob keys: text columns whose name contains `blob` or ends in `_key`.
pub async fn blob_columns(db: &Db) -> anyhow::Result<Vec<(String, String)>> {
    Ok(sqlx::query_as(
        "SELECT c.table_name::text, c.column_name::text FROM information_schema.columns c
         JOIN information_schema.tables t ON t.table_schema = c.table_schema AND t.table_name = c.table_name AND t.table_type = 'BASE TABLE'
         WHERE c.table_schema = current_schema() AND c.data_type = 'text'
           AND (c.column_name LIKE '%blob%' OR c.column_name LIKE '%\\_key' ESCAPE '\\')
         ORDER BY 1, 2",
    )
    .fetch_all(db)
    .await?)
}

fn ident(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

/// Which of `keys` something still refers to.
async fn referenced(db: &Db, columns: &[(String, String)], keys: &[String]) -> anyhow::Result<HashSet<String>> {
    let mut found: HashSet<String> = HashSet::new();
    for (table, column) in columns {
        let sql = format!("SELECT DISTINCT {c}::text FROM {t} WHERE {c} = ANY($1)", c = ident(column), t = ident(table));
        // Identifiers come from information_schema and are quoted; the keys go as a parameter.
        let rows: Vec<Option<String>> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql)).bind(keys).fetch_all(db).await?;
        found.extend(rows.into_iter().flatten());
    }
    // Pending, scheduled or failed (retryable) jobs carry blob keys in their JSON payload.
    let in_jobs: Vec<String> = sqlx::query_scalar(
        "SELECT k FROM unnest($1::text[]) AS k
         WHERE EXISTS (SELECT 1 FROM jobs j WHERE j.status NOT IN ('done', 'cancelled') AND strpos(j.payload, k) > 0)",
    )
    .bind(keys)
    .fetch_all(db)
    .await?;
    found.extend(in_jobs);
    Ok(found)
}

/// Leftovers of interrupted writes (see `crate::blob`).
fn is_temp(name: &str) -> bool {
    name.ends_with(".tmp") || name.ends_with(".part") || name.ends_with(&format!(".{}", crate::blob::REPLACE_SUFFIX))
}

/// Day directories (`ns/YYYY/MM/DD`) of a namespace, oldest first.
fn day_dirs(root: &Path, ns: &str) -> Vec<PathBuf> {
    let sorted = |p: &Path| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> =
            std::fs::read_dir(p).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()).unwrap_or_default();
        v.sort();
        v
    };
    let mut out = Vec::new();
    for y in sorted(&root.join(ns)) {
        for m in sorted(&y) {
            out.extend(sorted(&m));
        }
    }
    out
}

/// Files of a directory older than `cutoff`: (key relative to the root, size, temp file?).
fn old_files(root: &Path, dir: &Path, cutoff: SystemTime) -> Vec<(String, u64, bool)> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let Ok(meta) = e.metadata() else { continue };
        if !meta.is_file() || meta.modified().map_or(true, |m| m > cutoff) {
            continue;
        }
        let path = e.path();
        let Ok(rel) = path.strip_prefix(root) else { continue };
        let key = rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
        let name = e.file_name().to_string_lossy().into_owned();
        out.push((key, meta.len(), is_temp(&name)));
    }
    out.sort();
    out
}

/// Is `…/YYYY/MM/DD` at least two days old?
fn is_past_day(dir: &Path) -> bool {
    let parts: Vec<String> = dir.components().rev().take(3).map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    let [d, m, y] = parts.as_slice() else { return false };
    let Ok(date) = chrono::NaiveDate::parse_from_str(&format!("{y}-{m}-{d}"), "%Y-%m-%d") else { return false };
    date < chrono::Utc::now().date_naive() - chrono::Days::new(2)
}

async fn sweep_blobs(db: &Db, blobs: &dyn BlobStore, root: &Path, cfg: &CleanupConfig, s: &mut Summary) -> anyhow::Result<()> {
    let columns = blob_columns(db).await?;
    let cutoff = SystemTime::now() - Duration::from_secs(cfg.blob_grace_hours.max(1) as u64 * 3600);
    for ns in NAMESPACES {
        let (r, n) = (root.to_path_buf(), ns.to_string());
        let days = tokio::task::spawn_blocking(move || day_dirs(&r, &n)).await?;
        for dir in days {
            let (r, d) = (root.to_path_buf(), dir.clone());
            let files = tokio::task::spawn_blocking(move || old_files(&r, &d, cutoff)).await?;
            let (temps, candidates): (Vec<_>, Vec<_>) = files.into_iter().partition(|f| f.2);
            for (key, size, _) in temps {
                if tokio::fs::remove_file(root.join(&key)).await.is_ok() {
                    s.blobs_deleted += 1;
                    s.bytes_freed += size as i64;
                }
            }
            for chunk in candidates.chunks(BATCH) {
                let keys: Vec<String> = chunk.iter().map(|c| c.0.clone()).filter(|k| crate::blob::valid_key(k)).collect();
                let used = referenced(db, &columns, &keys).await?;
                for (key, size, _) in chunk {
                    if used.contains(key) || !crate::blob::valid_key(key) {
                        continue;
                    }
                    match blobs.delete(key).await {
                        Ok(()) => {
                            s.blobs_deleted += 1;
                            s.bytes_freed += *size as i64;
                        }
                        Err(e) => tracing::warn!(key, error = %e, "cleanup: could not delete the blob"),
                    }
                }
            }
            // Empty directories of past days (never recent ones: new blobs are written there).
            if is_past_day(&dir) {
                let _ = tokio::fs::remove_dir(&dir).await;
            }
        }
    }
    Ok(())
}

fn trigger_notify() -> &'static Notify {
    static N: OnceLock<Notify> = OnceLock::new();
    N.get_or_init(Notify::new)
}

/// Asks the background task to run now (Admin → Queue → "Free space now").
pub fn trigger() {
    trigger_notify().notify_one();
}

/// Background task: a first run 10 minutes after starting, then every `interval_hours` (or on request).
pub async fn run_scheduler(db: Db, blobs: Arc<dyn BlobStore>, blob_root: PathBuf, cfg: CleanupConfig, mut stop: watch::Receiver<bool>) {
    let mut wait = Duration::from_secs(600);
    loop {
        let manual = tokio::select! {
            _ = stop.changed() => return,
            _ = trigger_notify().notified() => true,
            _ = tokio::time::sleep(wait) => false,
        };
        if !cfg.enabled && !manual {
            wait = Duration::from_secs(cfg.interval_hours * 3600);
            continue;
        }
        match run_once(&db, blobs.as_ref(), &blob_root, &cfg).await {
            Ok(Some(s)) => tracing::info!(
                blobs = s.blobs_deleted,
                bytes = s.bytes_freed,
                uploads = s.uploads_deleted,
                jobs = s.jobs_deleted,
                sessions = s.sessions_deleted,
                "storage cleanup finished"
            ),
            Ok(None) => tracing::info!("storage cleanup already running elsewhere"),
            Err(e) => tracing::warn!(error = %e, "storage cleanup failed"),
        }
        wait = Duration::from_secs(cfg.interval_hours * 3600);
    }
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Run {
    pub id: String,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    pub blobs_deleted: i64,
    pub bytes_freed: i64,
    pub uploads_deleted: i64,
    pub jobs_deleted: i64,
    pub deliveries_deleted: i64,
    pub sessions_deleted: i64,
    pub error: Option<String>,
}

/// Latest runs and the totals of every run kept.
pub async fn status(db: &Db, limit: i64) -> anyhow::Result<(Vec<Run>, i64, i64)> {
    let runs = sqlx::query_as::<_, Run>(
        "SELECT id, started_at, finished_at, blobs_deleted, bytes_freed, uploads_deleted, jobs_deleted, deliveries_deleted,
                sessions_deleted, error FROM cleanup_runs ORDER BY started_at DESC, id DESC LIMIT $1",
    )
    .bind(limit)
    .fetch_all(db)
    .await?;
    let (bytes, blobs): (i64, i64) =
        sqlx::query_as("SELECT COALESCE(SUM(bytes_freed), 0)::BIGINT, COALESCE(SUM(blobs_deleted), 0)::BIGINT FROM cleanup_runs")
            .fetch_one(db)
            .await?;
    Ok((runs, bytes, blobs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temp_files() {
        assert!(is_temp("x.tmp") && is_temp("x.part") && is_temp(&format!("x.eml.{}", crate::blob::REPLACE_SUFFIX)));
        assert!(!is_temp("01abc.eml") && !is_temp("01abc"));
    }

    #[test]
    fn walks_old_files_only() {
        let dir = tempfile::tempdir().unwrap();
        let day = dir.path().join("raw/2026/01/02");
        std::fs::create_dir_all(&day).unwrap();
        std::fs::write(day.join("a.eml"), b"hello").unwrap();
        assert_eq!(day_dirs(dir.path(), "raw"), vec![day.clone()]);
        let future = SystemTime::now() + Duration::from_secs(60);
        assert_eq!(old_files(dir.path(), &day, future), vec![("raw/2026/01/02/a.eml".to_string(), 5, false)]);
        let past = SystemTime::now() - Duration::from_secs(3600);
        assert!(old_files(dir.path(), &day, past).is_empty(), "too new to be a candidate");
        assert!(is_past_day(&day));
        let today = chrono::Utc::now().format("%Y/%m/%d").to_string();
        assert!(!is_past_day(&dir.path().join("raw").join(today)));
    }
}
