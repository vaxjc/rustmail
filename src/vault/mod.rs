//! Vault: mail the server can't read, and OpenPGP with the rest of the world.
//!
//! - Each user can have an OpenPGP key generated in their browser. The server stores the public one
//!   (in plaintext: it's published via WKD) and the private one only encrypted by the browser (see `0022_vault.sql`).
//! - With the Vault on, when delivering a message to their mailbox the server encrypts it with the public key
//!   (`store_encrypted`), stores only the ciphertext and the routing metadata, and discards the
//!   rest: no subject, snippet, bodies or plaintext search index. The plaintext MIME it arrived with
//!   is deleted as soon as nothing needs it (`collect_plain`).
//! - The browser decrypts, searches a local index and re-encrypts old mail (migration).
//!
//! What the server sees and doesn't: docs/security.md, "Vault and PGP".

pub mod http;
pub mod pgp;
pub mod wkd;

use crate::{
    auth::AuthVerdict,
    blob::BlobStore,
    db::Db,
    ingest::{IngestError, Ingestor, ParsedMail, StoreOpts},
    smtp::InboundJob,
    threading::{self, ThreadInput},
    users::User,
    util,
};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use mail_parser::{MessageParser, MimeHeaders};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{sync::Arc, time::Duration};
use tokio::sync::watch;
use tracing::{info, warn};

/// RustMail Assistant tools that read mail content: off with the Vault.
pub const MAIL_CONTENT_TOOLS: &[&str] =
    &["list_threads", "search_mail", "get_thread", "list_priority_mail", "get_digest", "list_followups"];

// ---------- Organization policy ----------

/// Admin → Vault and PGP.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Policy {
    /// Users can turn on the Vault.
    pub allow_vault: bool,
    /// Users can have an OpenPGP key (encrypt with other people, WKD, Autocrypt).
    pub allow_pgp: bool,
}

impl Default for Policy {
    fn default() -> Self {
        Self { allow_vault: true, allow_pgp: true }
    }
}

pub const POLICY_KEY: &str = "vault_policy";

pub async fn policy(db: &Db) -> Policy {
    crate::settings::get::<Policy>(db, POLICY_KEY).await.ok().flatten().unwrap_or_default()
}

// ---------- Queries ----------

/// Does the user have the Vault on?
pub async fn is_vault_user(db: &Db, user_id: &str) -> bool {
    sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM user_pgp_keys WHERE user_id = $1 AND vault_enabled = TRUE)")
        .bind(user_id)
        .fetch_one(db)
        .await
        .unwrap_or(false)
}

/// AI can't read this user's mail (Vault on). Never fails: on an error, it blocks.
pub async fn mail_ai_blocked(db: &Db, user_id: &str) -> bool {
    sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM user_pgp_keys WHERE user_id = $1 AND vault_enabled = TRUE)")
        .bind(user_id)
        .fetch_one(db)
        .await
        .unwrap_or(true)
}

/// Public key (armored) of this mailbox's user if they have the Vault on.
pub async fn vault_key_for_mailbox(db: &Db, mailbox_id: &str) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT k.public_key FROM user_pgp_keys k JOIN users u ON u.id = k.user_id
         WHERE u.mailbox_id = $1 AND u.disabled = FALSE AND k.vault_enabled = TRUE",
    )
    .bind(mailbox_id)
    .fetch_optional(db)
    .await
}

pub async fn is_vault_mailbox(db: &Db, mailbox_id: &str) -> bool {
    vault_key_for_mailbox(db, mailbox_id).await.ok().flatten().is_some()
}

// ---------- Encrypted delivery ----------

/// What's encrypted along with the message to render the list without downloading the whole MIME.
#[derive(Debug, Serialize)]
struct Envelope<'a> {
    v: u8,
    subject: Option<&'a str>,
    snippet: &'a str,
    /// Start of the text (encrypted like the whole envelope): feeds the browser's local search index.
    text: String,
    attachments: Vec<serde_json::Value>,
}

/// Text that goes into the envelope for local search (the first characters, without repeated line breaks).
const ENVELOPE_TEXT_CHARS: usize = 4000;

fn attachment_list(raw: &[u8]) -> Vec<serde_json::Value> {
    let Some(msg) = MessageParser::default().parse(raw) else { return Vec::new() };
    msg.attachments()
        .map(|part| {
            let ct = part
                .content_type()
                .map(|c| format!("{}/{}", c.ctype(), c.subtype().unwrap_or("octet-stream")))
                .unwrap_or_else(|| "application/octet-stream".into());
            json!({"filename": part.attachment_name(), "content_type": ct, "size": part.contents().len()})
        })
        .collect()
}

/// Encrypted envelope (base64 of an OpenPGP message) for the list: subject, snippet and attachments.
pub fn sealed_envelope(public_key: &str, p: &ParsedMail, raw: &[u8]) -> anyhow::Result<String> {
    let text = p.text_body.as_deref().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
    let env = Envelope {
        v: 1,
        subject: p.subject.as_deref(),
        snippet: &p.snippet,
        text: crate::util::truncate_chars(&text, ENVELOPE_TEXT_CHARS),
        attachments: attachment_list(raw),
    };
    let ct = pgp::encrypt_to(public_key.as_bytes(), &serde_json::to_vec(&env)?)?;
    Ok(B64.encode(ct))
}

async fn record_change(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    mailbox_id: &str,
    entity: &str,
    id: &str,
    op: &str,
    at: i64,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("INSERT INTO changes (mailbox_id, entity, entity_id, op, at) VALUES ($1, $2, $3, $4, $5) RETURNING modseq")
        .bind(mailbox_id)
        .bind(entity)
        .bind(id)
        .bind(op)
        .bind(at)
        .fetch_one(&mut **tx)
        .await
}

/// Ready-made ciphertext (by the server on arrival or by the browser in Sent and migrations).
pub struct Sealed {
    /// Binary OpenPGP message with the complete MIME.
    pub data: Vec<u8>,
    /// Base64 of the encrypted envelope.
    pub meta: String,
}

/// Stores a message in the Vault: only ciphertext and routing metadata.
/// It's the encrypted version of [`Ingestor::store`] (which calls it if the mailbox has the Vault on).
pub async fn store_encrypted(
    ing: &Ingestor,
    job: &InboundJob,
    mailbox_id: &str,
    p: &ParsedMail,
    v: &AuthVerdict,
    opts: &StoreOpts,
    public_key: &str,
) -> Result<(String, String), IngestError> {
    if let Some(done) = existing(&ing.db, mailbox_id, &job.blob_key).await? {
        return Ok(done);
    }
    let raw = ing.blobs.get(&job.blob_key).await?;
    let key = public_key.to_string();
    let parsed = p.clone();
    let sealed = tokio::task::spawn_blocking(move || -> anyhow::Result<Sealed> {
        Ok(Sealed { data: pgp::encrypt_to(key.as_bytes(), &raw)?, meta: sealed_envelope(&key, &parsed, &raw)? })
    })
    .await
    .map_err(|e| IngestError::Temporary(e.into()))??;
    store_sealed(ing, job, mailbox_id, p, v, opts, sealed).await
}

async fn existing(db: &Db, mailbox_id: &str, src: &str) -> Result<Option<(String, String)>, sqlx::Error> {
    sqlx::query_as("SELECT id, thread_id FROM messages WHERE mailbox_id = $1 AND (src_blob = $2 OR blob_key = $3)")
        .bind(mailbox_id)
        .bind(src)
        .bind(src)
        .fetch_optional(db)
        .await
}

/// Inserts the encrypted message. `p` only provides metadata (addresses, ids, dates, flags): subject,
/// snippet and bodies are ignored. The `job` blob (plaintext) is left pending deletion.
pub async fn store_sealed(
    ing: &Ingestor,
    job: &InboundJob,
    mailbox_id: &str,
    p: &ParsedMail,
    v: &AuthVerdict,
    opts: &StoreOpts,
    sealed: Sealed,
) -> Result<(String, String), IngestError> {
    let stored_ip = crate::privacy::retention::storable_ip(&ing.db, Some(&job.remote_ip)).await;
    let vault_blob = ing.blobs.put(&sealed.data).await?;
    let mut tx = ing.db.begin().await?;
    if let Some(done) = sqlx::query_as::<_, (String, String)>(
        "SELECT id, thread_id FROM messages WHERE mailbox_id = $1 AND (src_blob = $2 OR blob_key = $3)",
    )
    .bind(mailbox_id)
    .bind(&job.blob_key)
    .bind(&job.blob_key)
    .fetch_optional(&mut *tx)
    .await?
    {
        drop(tx);
        let _ = ing.blobs.delete(&vault_blob).await;
        return Ok(done);
    }
    // Without a plaintext subject there's no grouping by subject: only by In-Reply-To / References.
    let thread = match &opts.thread_hint {
        Some(t) => Some(t.clone()),
        None => {
            threading::find_thread(
                &mut tx,
                &ThreadInput {
                    mailbox_id,
                    in_reply_to: &p.in_reply_to,
                    references: &p.references,
                    subject_key: "",
                    sender: &p.from_addr,
                    received_at: job.received_at,
                },
            )
            .await?
        }
    };
    let now = util::now();
    let (thread_id, thread_op) = match thread {
        Some(id) => (id, "updated"),
        None => {
            let id = util::new_id("thr");
            sqlx::query("INSERT INTO threads (id, mailbox_id, subject_key, subject, snippet, last_message_at, created_at) VALUES ($1, $2, '', NULL, NULL, $3, $4)")
                .bind(&id)
                .bind(mailbox_id)
                .bind(job.received_at)
                .bind(now)
                .execute(&mut *tx)
                .await?;
            (id, "created")
        }
    };
    let message_id = util::new_id("msg");
    let modseq = record_change(&mut tx, mailbox_id, "message", &message_id, "created", now).await?;
    record_change(&mut tx, mailbox_id, "thread", &thread_id, thread_op, now).await?;
    sqlx::query(
        "INSERT INTO messages (
            id, mailbox_id, thread_id, blob_key, size, message_id, in_reply_to, references_ids,
            from_addr, from_name, to_addrs, cc_addrs, reply_to, subject, snippet, text_body, html_body,
            has_attachments, category, has_unsubscribe, spf, dkim, dmarc, envelope_from, remote_ip,
            sent_at, received_at, modseq, folder, is_read, vault, vault_meta, src_blob
         ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, NULL, NULL, NULL, NULL, $14, $15, $16, $17, $18, $19, $20, $21, $22, $23, $24, $25, $26, TRUE, $27, $28)",
    )
    .bind(&message_id)
    .bind(mailbox_id)
    .bind(&thread_id)
    .bind(&vault_blob)
    .bind(job.size as i64)
    .bind(&p.message_id)
    .bind(p.in_reply_to.first())
    .bind(p.references.join(" "))
    .bind(&p.from_addr)
    .bind(&p.from_name)
    .bind(p.to.join(","))
    .bind((!p.cc.is_empty()).then(|| p.cc.join(",")))
    .bind((!p.reply_to.is_empty()).then(|| p.reply_to.join(",")))
    .bind(p.has_attachments)
    .bind(p.category.as_str())
    .bind(p.has_unsubscribe)
    .bind(&v.spf)
    .bind(&v.dkim)
    .bind(&v.dmarc)
    .bind(&job.envelope_from)
    .bind(&stored_ip)
    .bind(p.sent_at)
    .bind(job.received_at)
    .bind(modseq)
    .bind(opts.folder)
    .bind(opts.is_read)
    .bind(&sealed.meta)
    .bind(&job.blob_key)
    .execute(&mut *tx)
    .await?;
    for addr in std::iter::once(&p.from_addr).chain(&p.to).chain(&p.cc).chain(&p.reply_to) {
        if addr.is_empty() {
            continue;
        }
        sqlx::query("INSERT INTO thread_participants (thread_id, address) VALUES ($1, $2) ON CONFLICT DO NOTHING")
            .bind(&thread_id)
            .bind(addr)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query(
        "UPDATE threads SET message_count = message_count + 1, unread_count = unread_count + $3,
            snippet = CASE WHEN $2 >= last_message_at THEN NULL ELSE snippet END,
            last_message_at = GREATEST(last_message_at, $2)
         WHERE id = $1",
    )
    .bind(&thread_id)
    .bind(job.received_at)
    .bind(if opts.is_read { 0 } else { 1 })
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO vault_plain_blobs (blob_key, created_at) VALUES ($1, $2) ON CONFLICT DO NOTHING")
        .bind(&job.blob_key)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    ing.events.mail(mailbox_id);
    info!(mailbox_id, thread_id, message_id, "message stored in the Vault (encrypted)");
    Ok((message_id, thread_id))
}

// ---------- Deleting the plaintext MIME ----------

/// Deletes the plaintext blob if nothing uses it anymore: no unencrypted copy, no pending job in the
/// queue (inbound or outbound) or in the direct sending queue. Returns whether it was deleted.
pub async fn collect_plain(db: &Db, blobs: &dyn BlobStore, key: &str) -> anyhow::Result<bool> {
    let pending: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM vault_plain_blobs WHERE blob_key = $1)").bind(key).fetch_one(db).await?;
    if !pending {
        return Ok(false);
    }
    let used: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM messages WHERE blob_key = $1)
             OR EXISTS (SELECT 1 FROM jobs WHERE status = 'queued' AND strpos(payload, $1) > 0)",
    )
    .bind(key)
    .fetch_one(db)
    .await?;
    // The direct sending queue may not exist on installations without that feature: when in doubt, it's kept.
    let direct: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM direct_queue WHERE blob_key = $1 AND status IN ('queued', 'deferred', 'sending'))",
    )
    .bind(key)
    .fetch_one(db)
    .await
    .unwrap_or(true);
    if used || direct {
        return Ok(false);
    }
    blobs.delete(key).await?;
    sqlx::query("DELETE FROM vault_plain_blobs WHERE blob_key = $1").bind(key).execute(db).await?;
    Ok(true)
}

/// Goes over the pending plaintext blobs. Returns how many were deleted.
pub async fn sweep(db: &Db, blobs: &dyn BlobStore) -> anyhow::Result<usize> {
    let keys: Vec<String> =
        sqlx::query_scalar("SELECT blob_key FROM vault_plain_blobs ORDER BY created_at LIMIT 500").fetch_all(db).await?;
    let mut n = 0;
    for k in keys {
        match collect_plain(db, blobs, &k).await {
            Ok(true) => n += 1,
            Ok(false) => {}
            Err(e) => warn!(error = %e, "could not delete a plaintext MIME from the Vault"),
        }
    }
    Ok(n)
}

/// Periodic sweep (every minute) of plaintext MIME no longer needed.
pub async fn run_sweeper(db: Db, blobs: Arc<dyn BlobStore>, mut shutdown: watch::Receiver<bool>) {
    loop {
        if *shutdown.borrow() {
            return;
        }
        match sweep(&db, blobs.as_ref()).await {
            Ok(n) if n > 0 => info!(n, "Vault: plaintext MIME deleted"),
            Ok(_) => {}
            Err(e) => warn!(error = %e, "error in the Vault sweep"),
        }
        tokio::select! {
            _ = shutdown.changed() => return,
            _ = tokio::time::sleep(Duration::from_secs(60)) => {}
        }
    }
}

/// After completing an inbound job: deletes the plaintext MIME right away if it's no longer needed.
pub async fn after_inbound_job(ing: &Ingestor, blob_key: &str) {
    if let Err(e) = collect_plain(&ing.db, ing.blobs.as_ref(), blob_key).await {
        warn!(error = %e, "could not delete the plaintext MIME after delivery");
    }
}

// ---------- Filters ----------

/// Does the filter look at content (subject, words)? In the Vault only filters on routing
/// headers apply (sender, recipient, attachments, size).
pub fn filter_uses_content(c: &crate::rules::Criteria) -> bool {
    use crate::rules::CondField;
    !c.subject.is_empty()
        || !c.has_words.is_empty()
        || !c.not_words.is_empty()
        || c.conditions.iter().any(|x| !matches!(x.field, CondField::From | CondField::To))
}

// ---------- Password ----------

/// When changing the password, the browser must send key K wrapped with the new one.
pub async fn check_password_wrap(db: &Db, user_id: &str, wrap: Option<&serde_json::Value>) -> Result<(), String> {
    let has_key: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM user_pgp_keys WHERE user_id = $1)")
        .bind(user_id)
        .fetch_one(db)
        .await
        .map_err(|e| e.to_string())?;
    if !has_key {
        return Ok(());
    }
    match wrap {
        Some(w) => http::check_blob(w, http::MAX_WRAP_BYTES).map(|_| ()),
        None => Err("You have an encryption key: unlock it to change your password (it's re-encrypted in your browser)".into()),
    }
}

pub async fn store_password_wrap(db: &Db, user_id: &str, wrap: Option<&serde_json::Value>) -> anyhow::Result<()> {
    if let Some(w) = wrap {
        sqlx::query("UPDATE user_pgp_keys SET password_wrap = $1, password_stale = FALSE, updated_at = $2 WHERE user_id = $3")
            .bind(w.to_string())
            .bind(util::now())
            .bind(user_id)
            .execute(db)
            .await?;
    }
    Ok(())
}

/// An administrator reset the password: the key wrapped with the previous one no longer opens with the new one.
pub async fn on_admin_password_reset(db: &Db, user_id: &str) -> anyhow::Result<bool> {
    Ok(sqlx::query("UPDATE user_pgp_keys SET password_stale = TRUE, updated_at = $1 WHERE user_id = $2")
        .bind(util::now())
        .bind(user_id)
        .execute(db)
        .await?
        .rows_affected()
        > 0)
}

// ---------- Autocrypt ----------

/// Value of the `Autocrypt` header (if the user turned it on and the address is their key's).
pub async fn autocrypt_header(db: &Db, user: &User, from_addr: &str) -> Option<String> {
    if !policy(db).await.allow_pgp {
        return None;
    }
    let row: Option<(Vec<u8>, bool)> = sqlx::query_as("SELECT public_key_bin, attach_key FROM user_pgp_keys WHERE user_id = $1")
        .bind(&user.id)
        .fetch_optional(db)
        .await
        .ok()
        .flatten();
    let (bin, attach) = row?;
    let from = util::normalize_address(from_addr);
    if !attach || from != util::normalize_address(&user.email) {
        return None;
    }
    let data = B64.encode(bin);
    // Each piece goes through util::header_safe (no CR, LF or control characters); the only break is the folding one.
    let mut v = format!("addr={}; keydata=", util::header_safe(&from));
    // RFC 5322 folding: short lines, continuation with a space.
    for (i, chunk) in data.as_bytes().chunks(72).enumerate() {
        if i > 0 {
            v.push_str("\r\n ");
        }
        v.push_str(&util::header_safe(std::str::from_utf8(chunk).unwrap_or("")));
    }
    Some(v)
}

/// Prepends `Autocrypt:` to the outgoing MIME if applicable.
pub async fn with_autocrypt(db: &Db, user: &User, from_addr: &str, raw: Vec<u8>) -> Vec<u8> {
    match autocrypt_header(db, user, from_addr).await {
        Some(h) => {
            let mut out = format!("Autocrypt: {h}\r\n").into_bytes();
            out.extend_from_slice(&raw);
            out
        }
        None => raw,
    }
}

/// `addr=…; prefer-encrypt=…; keydata=…` → (addr, binary keydata).
pub fn parse_autocrypt(v: &str) -> Option<(String, Vec<u8>)> {
    let mut addr = None;
    let mut keydata = None;
    for attr in v.split(';') {
        let (k, val) = attr.split_once('=')?;
        match k.trim().to_ascii_lowercase().as_str() {
            "addr" => addr = Some(util::normalize_address(val.trim())),
            "keydata" => keydata = B64.decode(val.chars().filter(|c| !c.is_whitespace()).collect::<String>()).ok(),
            "type" if val.trim() != "1" => return None,
            _ => {}
        }
    }
    Some((addr?, keydata?))
}

/// Inbound mail with `Autocrypt:` from an authenticated sender (DMARC): stores their key as a contact if the
/// user has an OpenPGP key and doesn't already have one set by hand or verified for that address.
pub async fn observe_autocrypt(db: &Db, user: &User, from_addr: &str, dmarc: &str, raw: &[u8]) {
    if dmarc != "pass" || from_addr.is_empty() {
        return;
    }
    let Some(msg) = MessageParser::default().parse_headers(raw) else { return };
    let Some(value) = msg.header_raw("Autocrypt") else { return };
    let Some((addr, keydata)) = parse_autocrypt(value) else { return };
    if addr != util::normalize_address(from_addr) {
        return;
    }
    let has_key: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM user_pgp_keys WHERE user_id = $1)")
        .bind(&user.id)
        .fetch_one(db)
        .await
        .unwrap_or(false);
    if !has_key || !policy(db).await.allow_pgp {
        return;
    }
    let Ok(k) = pgp::parse_public_key(&keydata) else { return };
    if !k.has_email(&addr) {
        return;
    }
    if let Err(e) = http::upsert_contact(db, &user.id, &addr, &k, "autocrypt", false).await {
        warn!(error = %e, "could not store the Autocrypt key");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autocrypt_parsing() {
        let (a, k) = parse_autocrypt("addr=Ana@Ejemplo.com; prefer-encrypt=mutual; keydata=aGVs\r\n bG8=").unwrap();
        assert_eq!(a, "ana@ejemplo.com");
        assert_eq!(k, b"hello");
        assert!(parse_autocrypt("addr=a@b.c; type=2; keydata=aGVsbG8=").is_none());
        assert!(parse_autocrypt("keydata=aGVsbG8=").is_none());
    }

    #[test]
    fn content_filters() {
        let c = crate::rules::Criteria { from: "ana@x.com".into(), ..Default::default() };
        assert!(!filter_uses_content(&c));
        let c = crate::rules::Criteria { subject: "factura".into(), ..Default::default() };
        assert!(filter_uses_content(&c));
    }
}
