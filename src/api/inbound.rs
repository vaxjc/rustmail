//! Entrada de correo por HTTP: la usa el Worker de Cloudflare Email Routing (ver `deploy/cloudflare/`).
//! Mismo camino que el SMTP: comprobar destinatarios → guardar el MIME → encolar la ingesta.

use super::{ApiError, ApiResult, AppState};
use crate::{
    directory::{Directory, RcptCheck},
    settings,
    smtp::{InboundJob, InboundRecipient, INBOUND_JOB},
    util,
};
use axum::{
    body::Bytes,
    extract::State,
    http::{header, HeaderMap, StatusCode},
    Json,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::net::IpAddr;

const MAX_RECIPIENTS: usize = 100;

/// Comparación en tiempo constante (sobre los hashes, así la longitud tampoco se filtra).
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
        return Err(ApiError(StatusCode::UNAUTHORIZED, "Secreto de entrada incorrecto".into()));
    }
    if body.is_empty() {
        return Err(ApiError(StatusCode::BAD_REQUEST, "Mensaje vacío".into()));
    }
    if body.len() > st.cfg.max_message_bytes {
        return Err(ApiError(StatusCode::PAYLOAD_TOO_LARGE, "El mensaje supera el tamaño máximo".into()));
    }

    let directory = Directory::new(st.db.clone());
    let mut recipients: Vec<InboundRecipient> = Vec::new();
    let mut rejected = Vec::new();
    for to in header_str(&headers, "x-envelope-to").split(',').map(str::trim).filter(|s| !s.is_empty()).take(MAX_RECIPIENTS) {
        match directory.check_recipient(to).await? {
            RcptCheck::Accept(mailboxes) => {
                for mailbox_id in mailboxes {
                    if !recipients.iter().any(|r| r.mailbox_id == mailbox_id) {
                        recipients.push(InboundRecipient { address: util::normalize_address(to), mailbox_id });
                    }
                }
            }
            _ => rejected.push(to.to_string()),
        }
    }
    if recipients.is_empty() {
        return Err(ApiError(StatusCode::NOT_FOUND, format!("Buzón inexistente: {}", rejected.join(", "))));
    }

    let envelope_from = util::normalize_address(header_str(&headers, "x-envelope-from"));
    let remote_ip = header_str(&headers, "x-remote-ip").parse::<IpAddr>().map(|ip| ip.to_string()).unwrap_or_else(|_| "0.0.0.0".into());
    let helo = util::domain_of(&envelope_from).unwrap_or_else(|| "cloudflare-email-routing".into());
    let blob_key = st.ing.blobs.put(&body).await?;
    let job = InboundJob {
        blob_key,
        size: body.len(),
        remote_ip,
        helo,
        envelope_from,
        recipients,
        received_at: util::now(),
        trusted: false,
    };
    st.queue.enqueue(INBOUND_JOB, &job).await?;
    tracing::info!(size = job.size, rcpts = job.recipients.len(), "mensaje recibido por HTTP (Cloudflare)");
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
