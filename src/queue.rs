//! Cola persistente en la BD. Garantía: al menos una vez. Los trabajos deben ser idempotentes.
//!
//! Un worker reclama un trabajo poniéndole `locked_until`; si muere, el lease caduca y otro lo retoma.
//! Los fallos se reintentan con backoff exponencial; tras `max_attempts` el trabajo queda como `dead`.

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

    /// Encola un trabajo que no se ejecutará antes de `run_at` (segundos Unix): envío diferido o programado.
    pub async fn enqueue_at<T: Serialize>(&self, kind: &str, payload: &T, run_at: i64) -> anyhow::Result<String> {
        let id = util::new_id("job");
        sqlx::query(
            "INSERT INTO jobs (id, kind, payload, run_at, created_at) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(kind)
        .bind(serde_json::to_string(payload)?)
        .bind(run_at)
        .bind(util::now())
        .execute(&self.db)
        .await?;
        Ok(id)
    }

    /// Cancela un trabajo que aún no ha empezado. `false` si ya lo reclamó un worker o ya terminó:
    /// entonces es tarde para cancelarlo.
    pub async fn cancel(&self, id: &str) -> anyhow::Result<bool> {
        let res = sqlx::query(
            "UPDATE jobs SET status = 'cancelled', locked_until = NULL
             WHERE id = ?1 AND status = 'queued' AND (locked_until IS NULL OR locked_until < ?2)",
        )
        .bind(id)
        .bind(util::now())
        .execute(&self.db)
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Reclama el siguiente trabajo listo, de forma atómica (un solo UPDATE ... RETURNING).
    pub async fn claim(&self) -> anyhow::Result<Option<Job>> {
        let now = util::now();
        let row: Option<(String, String, String, i64)> = sqlx::query_as(
            "UPDATE jobs SET locked_until = ?1 + ?2, attempts = attempts + 1
             WHERE id = (
                 SELECT id FROM jobs
                 WHERE status = 'queued' AND run_at <= ?1 AND (locked_until IS NULL OR locked_until < ?1)
                 ORDER BY run_at LIMIT 1
             )
             RETURNING id, kind, payload, attempts",
        )
        .bind(now)
        .bind(LEASE_SECS)
        .fetch_optional(&self.db)
        .await?;
        Ok(row.map(|(id, kind, payload, attempts)| Job {
            id,
            kind,
            payload,
            attempts,
        }))
    }

    pub async fn complete(&self, job: &Job) -> anyhow::Result<()> {
        sqlx::query(
            "UPDATE jobs SET status = 'done', locked_until = NULL, last_error = NULL WHERE id = ?",
        )
        .bind(&job.id)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Fallo: reintento con backoff (2^n segundos, máx. 1 h) o `dead` si se agotaron los intentos.
    /// `permanent` = el error es determinista (p. ej. MIME imposible de parsear): reintentar no sirve.
    pub async fn fail(&self, job: &Job, error: &str, permanent: bool) -> anyhow::Result<()> {
        let delay = 2i64
            .saturating_pow(job.attempts.clamp(0, 12) as u32)
            .min(3600);
        sqlx::query(
            "UPDATE jobs SET
                status = CASE WHEN ?3 OR attempts >= max_attempts THEN 'dead' ELSE 'queued' END,
                run_at = ?2, locked_until = NULL, last_error = ?4
             WHERE id = ?1",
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
        let db = crate::db::connect("sqlite::memory:").await.unwrap();
        let q = Queue::new(db.clone());
        q.enqueue("demo", &serde_json::json!({"n": 1}))
            .await
            .unwrap();

        let job = q.claim().await.unwrap().expect("hay trabajo");
        assert_eq!(job.attempts, 1);
        // Reclamado: nadie más lo ve mientras dure el lease.
        assert!(q.claim().await.unwrap().is_none());

        q.fail(&job, "boom", false).await.unwrap();
        // Programado en el futuro por el backoff: aún no está listo.
        assert!(q.claim().await.unwrap().is_none());
        let status: String = sqlx::query_scalar("SELECT status FROM jobs")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(status, "queued");

        q.fail(&job, "imparseable", true).await.unwrap();
        let status: String = sqlx::query_scalar("SELECT status FROM jobs")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(status, "dead");
    }

    #[tokio::test]
    async fn delayed_and_cancel() {
        let db = crate::db::connect("sqlite::memory:").await.unwrap();
        let q = Queue::new(db.clone());
        let later = q.enqueue_at("demo", &1, util::now() + 60).await.unwrap();
        // Aún no es la hora.
        assert!(q.claim().await.unwrap().is_none());
        assert!(q.cancel(&later).await.unwrap());
        assert!(!q.cancel(&later).await.unwrap(), "no se cancela dos veces");

        let now = q.enqueue_at("demo", &2, util::now()).await.unwrap();
        let job = q.claim().await.unwrap().expect("listo");
        assert_eq!(job.id, now);
        // Ya reclamado: tarde para cancelar.
        assert!(!q.cancel(&now).await.unwrap());
    }
}
