//! Persistent queue in the DB. Guarantee: at least once. Jobs must be idempotent.
//!
//! A worker claims a job by setting `locked_until`; if it dies, the lease expires and another picks it up.
//! Failures are retried with exponential backoff; after `max_attempts` the job is left as `dead`.

use crate::{db::Db, util};
use serde::{Serialize, de::DeserializeOwned};

const LEASE_SECS: i64 = 300;

#[derive(Clone)]
pub struct Queue {
    db: Db,
}

#[derive(Debug, Clone)]
pub struct Job {
    pub id: String,
    pub kind: String,
    pub payload: String,
    pub attempts: i64,
    pub created_at: i64,
}

impl Job {
    pub fn decode<T: DeserializeOwned>(&self) -> anyhow::Result<T> {
        Ok(serde_json::from_str(&self.payload)?)
    }
}

impl Queue {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    pub async fn enqueue<T: Serialize>(&self, kind: &str, payload: &T) -> anyhow::Result<String> {
        self.enqueue_at(kind, payload, util::now()).await
    }

    /// Enqueues a job that won't run before `run_at` (Unix seconds): delayed or scheduled send.
    pub async fn enqueue_at<T: Serialize>(&self, kind: &str, payload: &T, run_at: i64) -> anyhow::Result<String> {
        let id = util::new_id("job");
        sqlx::query("INSERT INTO jobs (id, kind, payload, run_at, created_at) VALUES ($1, $2, $3, $4, $5)")
            .bind(&id)
            .bind(kind)
            .bind(serde_json::to_string(payload)?)
            .bind(run_at)
            .bind(util::now())
            .execute(&self.db)
            .await?;
        Ok(id)
    }

    /// Cancels a job that hasn't started yet. `false` if a worker already claimed it or it's finished:
    /// then it's too late to cancel.
    pub async fn cancel(&self, id: &str) -> anyhow::Result<bool> {
        let res = sqlx::query(
            "UPDATE jobs SET status = 'cancelled', locked_until = NULL
             WHERE id = $1 AND status = 'queued' AND (locked_until IS NULL OR locked_until < $2)",
        )
        .bind(id)
        .bind(util::now())
        .execute(&self.db)
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Atomically claims the next ready job (a single UPDATE ... RETURNING).
    pub async fn claim(&self) -> anyhow::Result<Option<Job>> {
        let now = util::now();
        let row: Option<(String, String, String, i64, i64)> = sqlx::query_as(
            "UPDATE jobs SET locked_until = $1 + $2, attempts = attempts + 1
             WHERE id = (
                 SELECT id FROM jobs
                 WHERE status = 'queued' AND run_at <= $1 AND (locked_until IS NULL OR locked_until < $1)
                 ORDER BY run_at LIMIT 1
                 FOR UPDATE SKIP LOCKED
             )
             RETURNING id, kind, payload, attempts, created_at",
        )
        .bind(now)
        .bind(LEASE_SECS)
        .fetch_optional(&self.db)
        .await?;
        Ok(row.map(|(id, kind, payload, attempts, created_at)| Job { id, kind, payload, attempts, created_at }))
    }

    /// Renews the lease of a long job that is still working (e.g. an mbox import), so another worker
    /// doesn't pick it up while it runs.
    pub async fn extend_lease(&self, job: &Job) -> anyhow::Result<()> {
        sqlx::query("UPDATE jobs SET locked_until = $2 + $3 WHERE id = $1 AND status = 'queued'")
            .bind(&job.id)
            .bind(util::now())
            .bind(LEASE_SECS)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    pub async fn complete(&self, job: &Job) -> anyhow::Result<()> {
        sqlx::query("UPDATE jobs SET status = 'done', locked_until = NULL, last_error = NULL WHERE id = $1")
            .bind(&job.id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Puts the job back in the queue to run at `run_at`, whatever its attempts (for kinds with their own
    /// retry policy, such as relay delivery: see `crate::outbound`).
    pub async fn retry_at(&self, job: &Job, error: &str, run_at: i64) -> anyhow::Result<()> {
        sqlx::query("UPDATE jobs SET status = 'queued', run_at = $2, locked_until = NULL, last_error = $3 WHERE id = $1")
            .bind(&job.id)
            .bind(run_at)
            .bind(util::truncate_chars(error, 2000))
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Gives up on the job: `dead`, visible in Admin → Queue and retryable by hand.
    pub async fn bury(&self, job: &Job, error: &str) -> anyhow::Result<()> {
        sqlx::query("UPDATE jobs SET status = 'dead', locked_until = NULL, last_error = $2 WHERE id = $1")
            .bind(&job.id)
            .bind(util::truncate_chars(error, 2000))
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// The job's deadline (`expires_at`), setting it to `default` if it doesn't have one yet.
    pub async fn deadline(&self, job: &Job, default: i64) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar("UPDATE jobs SET expires_at = COALESCE(expires_at, $2) WHERE id = $1 RETURNING expires_at")
            .bind(&job.id)
            .bind(default)
            .fetch_one(&self.db)
            .await?)
    }

    /// Failure: retry with backoff (2^n seconds, max 1 h) or `dead` if attempts are exhausted.
    /// `permanent` = the error is deterministic (e.g. unparseable MIME): retrying won't help.
    pub async fn fail(&self, job: &Job, error: &str, permanent: bool) -> anyhow::Result<()> {
        let delay = 2i64.saturating_pow(job.attempts.clamp(0, 12) as u32).min(3600);
        sqlx::query(
            "UPDATE jobs SET
                status = CASE WHEN $3 OR attempts >= max_attempts THEN 'dead' ELSE 'queued' END,
                run_at = $2, locked_until = NULL, last_error = $4
             WHERE id = $1",
        )
        .bind(&job.id)
        .bind(util::now() + delay)
        .bind(permanent)
        .bind(util::truncate_chars(error, 2000))
        .execute(&self.db)
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn claim_complete_and_retry() {
        let tdb = crate::db::testing::new().await;
        let db = tdb.pool.clone();
        let q = Queue::new(db.clone());
        q.enqueue("demo", &serde_json::json!({"n": 1})).await.unwrap();

        let job = q.claim().await.unwrap().expect("there is a job");
        assert_eq!(job.attempts, 1);
        // Claimed: nobody else sees it while the lease lasts.
        assert!(q.claim().await.unwrap().is_none());

        q.fail(&job, "boom", false).await.unwrap();
        // Scheduled in the future by the backoff: not ready yet.
        assert!(q.claim().await.unwrap().is_none());
        let status: String = sqlx::query_scalar("SELECT status FROM jobs").fetch_one(&db).await.unwrap();
        assert_eq!(status, "queued");

        q.fail(&job, "imparseable", true).await.unwrap();
        let status: String = sqlx::query_scalar("SELECT status FROM jobs").fetch_one(&db).await.unwrap();
        assert_eq!(status, "dead");
    }

    #[tokio::test]
    async fn delayed_and_cancel() {
        let tdb = crate::db::testing::new().await;
        let db = tdb.pool.clone();
        let q = Queue::new(db.clone());
        let later = q.enqueue_at("demo", &1, util::now() + 60).await.unwrap();
        // Not time yet.
        assert!(q.claim().await.unwrap().is_none());
        assert!(q.cancel(&later).await.unwrap());
        assert!(!q.cancel(&later).await.unwrap(), "not cancelled twice");

        let now = q.enqueue_at("demo", &2, util::now()).await.unwrap();
        let job = q.claim().await.unwrap().expect("listo");
        assert_eq!(job.id, now);
        // Already claimed: too late to cancel.
        assert!(!q.cancel(&now).await.unwrap());
    }
}
