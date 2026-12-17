//! Delivery through the relay (`outbound` jobs): retries for up to 5 days and non-delivery notices.
//!
//! - **Temporary failure** (relay down, network, 4xx, no relay configured): retried with the same waits
//!   as direct delivery (5, 10, 20, 40 min, 1 h, 2 h, 3 h and then every 4 h) until [`MAX_AGE_SECS`]
//!   after the first failure. Then the job is given up (`dead`) and the sender gets a notice.
//! - **Permanent failure** (the relay answers 5xx): with several recipients the job is split into one
//!   job per recipient (the SMTP client stops at the first rejected recipient, so this finds out which
//!   ones fail and delivers the rest); with one, the job is given up and the sender gets a notice.
//!
//! The notice is the same standard DSN direct delivery sends (`crate::direct_send::dsn`), delivered
//! to the envelope sender: the user's mailbox, the bounce address (recorded, see `crate::bounces`) or
//! an SRS address (sent on to the original sender of a forwarded message, see `crate::srs`). Jobs with
//! a null sender never produce a notice.

use crate::{
    direct_send::{Recipient, dsn, engine::backoff},
    ingest::Ingestor,
    queue::{Job, Queue},
    send::{OUTBOUND_JOB, OutboundJob, RelayError, deliver_remote},
    util,
};
use tracing::{info, warn};

/// How long a message is retried through the relay before giving up.
pub const MAX_AGE_SECS: i64 = 5 * 86_400;

/// Runs a claimed `outbound` job and leaves it done, rescheduled or dead.
pub async fn run_job(queue: &Queue, ing: &Ingestor, job: &Job) -> anyhow::Result<()> {
    let p: OutboundJob = match job.decode() {
        Ok(p) => p,
        Err(e) => return queue.fail(job, &e.to_string(), true).await,
    };
    // Cloudflare's API takes a limited number of recipients: one job per group, so that a retry of one
    // group doesn't send the message again to the others.
    if p.recipients.len() > crate::cloudflare::MAX_RECIPIENTS
        && crate::settings::relay(&ing.db).await?.is_some_and(|r| r.username == crate::cloudflare::OAUTH_RELAY_USER)
    {
        for group in p.recipients.chunks(crate::cloudflare::MAX_RECIPIENTS) {
            queue
                .enqueue(OUTBOUND_JOB, &OutboundJob { blob_key: p.blob_key.clone(), from: p.from.clone(), recipients: group.to_vec() })
                .await?;
        }
        return queue.complete(job).await;
    }
    match deliver_remote(ing, &p).await {
        Ok(()) => queue.complete(job).await,
        Err(RelayError::Partial { failed, message }) => {
            crate::metrics::count_failure("relay", true);
            warn!(job = job.id, rcpts = failed.len(), error = message, "the sending server rejected some recipients");
            queue.complete(job).await?;
            notify_failure(ing, queue, job, &OutboundJob { recipients: failed, ..p }, Some(550), &message).await;
            Ok(())
        }
        Err(RelayError::Permanent { code, message }) if p.recipients.len() > 1 => {
            // Find out which recipients are rejected: one job each, right away.
            for r in &p.recipients {
                queue
                    .enqueue(OUTBOUND_JOB, &OutboundJob { blob_key: p.blob_key.clone(), from: p.from.clone(), recipients: vec![r.clone()] })
                    .await?;
            }
            info!(
                job = job.id,
                rcpts = p.recipients.len(),
                code,
                error = message,
                "the relay rejected the message: retrying per recipient"
            );
            queue.complete(job).await
        }
        Err(RelayError::Permanent { code, message }) => {
            crate::metrics::count_failure("relay", true);
            warn!(job = job.id, code, error = message, "the relay rejected the message for good");
            queue.bury(job, &format!("Rejected by the sending server: {message}")).await?;
            notify_failure(ing, queue, job, &p, code, &message).await;
            Ok(())
        }
        Err(RelayError::Temporary(e)) => {
            crate::metrics::count_failure("relay", false);
            let now = util::now();
            let deadline = queue.deadline(job, now + MAX_AGE_SECS).await?;
            if now >= deadline {
                let msg = format!("Could not deliver within {} days. Last error: {e}", MAX_AGE_SECS / 86_400);
                warn!(job = job.id, error = %e, "giving up on the relay delivery");
                queue.bury(job, &msg).await?;
                notify_failure(ing, queue, job, &p, Some(451), &msg).await;
            } else {
                let next = (now + backoff(job.attempts)).min(deadline);
                warn!(job = job.id, attempt = job.attempts, error = %e, "relay delivery failed, will be retried");
                queue.retry_at(job, &e.to_string(), next).await?;
            }
            Ok(())
        }
    }
}

/// Sends the envelope sender a non-delivery notice. Errors are only logged: the job is already settled.
async fn notify_failure(ing: &Ingestor, queue: &Queue, job: &Job, p: &OutboundJob, code: Option<u16>, message: &str) {
    if p.from.is_empty() {
        return;
    }
    let res = async {
        let original = ing.blobs.get(&p.blob_key).await.unwrap_or_default();
        let rcpts: Vec<Recipient> = p
            .recipients
            .iter()
            .map(|a| Recipient { address: a.clone(), status: "failed".into(), code, message: Some(message.to_string()) })
            .collect();
        let raw = dsn::build(&dsn::Notice {
            kind: dsn::Kind::Failed,
            hostname: &ing.hostname,
            to: &p.from,
            recipients: &rcpts,
            original: &original,
            queued_at: job.created_at,
            last_mx: None,
        });
        dsn::deliver_notice(&ing.db, ing.blobs.as_ref(), queue, &ing.hostname, &p.from, &raw).await
    }
    .await;
    if let Err(e) = res {
        warn!(error = %e, job = job.id, "could not send the non-delivery notice");
    }
}
