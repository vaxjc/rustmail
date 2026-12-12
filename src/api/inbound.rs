//! Mail intake over HTTP: used by the Cloudflare Email Routing Worker (see `deploy/cloudflare/`).
//! Same path as SMTP: check recipients → store the MIME → queue the ingestion.

use super::{ApiError, ApiResult, AppState};
use crate::{
    directory::{Directory, RcptCheck},
    settings,
    smtp::{INBOUND_JOB, InboundJob, InboundRecipient},
    util,
};
use axum::{
    Json,
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode, header},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::net::IpAddr;

const MAX_RECIPIENTS: usize = 100;

/// Constant-time comparison (over the hashes, so the length doesn't leak either).
fn same_secret(a: &str, b: &str) -> bool {
    let (x, y) = (Sha256::digest(a.as_bytes()), Sha256::digest(b.as_bytes()));
    x.iter().zip(y.iter()).fold(0u8, |acc, (p, q)| acc | (p ^ q)) == 0
}

fn header_str<'a>(h: &'a HeaderMap, name: &str) -> &'a str {
    h.get(name).and_then(|v| v.to_str().ok()).unwrap_or("").trim()
}

pub async fn receive(State(st): State<AppState>, headers: HeaderMap, body: Bytes) -> ApiResult<(StatusCode, Json<Value>)> {
    let given = header_str(&headers, header::AUTHORIZATION.as_str()).strip_prefix("Bearer ").unwrap_or("").trim();
    let secret = settings::inbound_secret(&st.db).await?;
    if given.is_empty() || !same_secret(given, &secret) {
        return Err(ApiError(StatusCode::UNAUTHORIZED, "Incorrect inbound secret".into()));
    }
    if body.is_empty() {
        return Err(ApiError(StatusCode::BAD_REQUEST, "Empty message".into()));
    }
    if body.len() > st.cfg.max_message_bytes {
        return Err(ApiError(StatusCode::PAYLOAD_TOO_LARGE, "The message exceeds the maximum size".into()));
    }

    let directory = Directory::new(st.db.clone());
    let mut recipients: Vec<InboundRecipient> = Vec::new();
    let mut rejected = Vec::new();
    let mut full = Vec::new();
    for to in header_str(&headers, "x-envelope-to").split(',').map(str::trim).filter(|s| !s.is_empty()).take(MAX_RECIPIENTS) {
        match directory.check_recipient(to).await? {
            RcptCheck::Accept(mailboxes) => {
                // Storage quotas (see crate::quota): a full mailbox doesn't receive.
                let (room, refusal) = directory.with_room(mailboxes, Some(body.len() as u64)).await?;
                if refusal.is_some() {
                    full.push(to.to_string());
                }
                for mailbox_id in room {
                    if !recipients.iter().any(|r| r.mailbox_id == mailbox_id) {
                        recipients.push(InboundRecipient { address: util::normalize_address(to), mailbox_id });
                    }
                }
            }
            _ => rejected.push(to.to_string()),
        }
    }
    if recipients.is_empty() {
        if !full.is_empty() {
            return Err(ApiError(StatusCode::INSUFFICIENT_STORAGE, format!("Mailbox full: {}", full.join(", "))));
        }
        return Err(ApiError(StatusCode::NOT_FOUND, format!("Mailbox doesn't exist: {}", rejected.join(", "))));
    }
    rejected.extend(full);

    let envelope_from = util::normalize_address(header_str(&headers, "x-envelope-from"));
    let remote_ip = header_str(&headers, "x-remote-ip").parse::<IpAddr>().map(|ip| ip.to_string()).unwrap_or_else(|_| "0.0.0.0".into());
    let helo = util::domain_of(&envelope_from).unwrap_or_else(|| "cloudflare-email-routing".into());
    let blob_key = st.ing.blobs.put(&body).await?;
    let job =
        InboundJob { blob_key, size: body.len(), remote_ip, helo, envelope_from, recipients, received_at: util::now(), trusted: false };
    st.queue.enqueue(INBOUND_JOB, &job).await?;
    crate::metrics::count_received("http");
    tracing::info!(size = job.size, rcpts = job.recipients.len(), "message received over HTTP (Cloudflare)");
    Ok((StatusCode::ACCEPTED, Json(json!({"ok": true, "rejected": rejected}))))
}

#[cfg(test)]
mod tests {
    #[test]
    fn secret_compare() {
        assert!(super::same_secret("abc", "abc"));
        assert!(!super::same_secret("abc", "abd"));
        assert!(!super::same_secret("abc", "abcd"));
    }
}
