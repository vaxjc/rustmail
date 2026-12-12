//! Inbound worker: the expensive work, outside the SMTP session.
//!
//! Raw MIME → parsing → SPF/DKIM/DMARC → for each recipient: thread, category, insert and change log.
//! Idempotent: retrying a job never duplicates messages (unique index on mailbox + blob).

use crate::{
    auth::{AuthInput, AuthVerdict, Authenticator},
    blob::BlobStore,
    category,
    db::Db,
    events::Events,
    queue::{Job, Queue},
    send,
    smtp::{INBOUND_JOB, InboundJob},
    threading::{self, ThreadInput},
    util,
};
use mail_parser::{Address, HeaderValue, MessageParser};
use std::{net::IpAddr, sync::Arc, time::Duration};
use tokio::sync::watch;
use tracing::{info, warn};

const MAX_STORED_BODY: usize = 2 * 1024 * 1024;
const SNIPPET_CHARS: usize = 200;

#[derive(Debug, thiserror::Error)]
pub enum IngestError {
    /// Retrying won't change anything (broken MIME, invalid payload).
    #[error("permanente: {0}")]
    Permanent(anyhow::Error),
    /// Disk, DB, network: retried with backoff.
    #[error("temporal: {0}")]
    Temporary(#[from] anyhow::Error),
}

impl From<sqlx::Error> for IngestError {
    fn from(e: sqlx::Error) -> Self {
        IngestError::Temporary(e.into())
    }
}

#[derive(Clone)]
pub struct Ingestor {
    pub db: Db,
    pub blobs: Arc<dyn BlobStore>,
    auth: Arc<dyn Authenticator>,
    pub events: Events,
    /// `smtp://user:password@host:587` for outbound mail. Without it, external mail doesn't go out.
    pub relay_url: Option<String>,
    /// Mail server name (`RUSTMAIL_HOSTNAME`): reporting MTA of the non-delivery notices.
    pub hostname: String,
}

/// Where and how a copy is stored in a mailbox.
#[derive(Debug, Clone)]
pub struct StoreOpts {
    pub folder: &'static str,
    pub is_read: bool,
    /// Already known thread (e.g. a reply we sent).
    pub thread_hint: Option<String>,
}

impl StoreOpts {
    pub fn inbound() -> Self {
        Self { folder: "inbox", is_read: false, thread_hint: None }
    }
}

/// What's extracted from the MIME only once and reused for each recipient.
#[derive(Debug, Clone)]
pub struct ParsedMail {
    pub message_id: Option<String>,
    pub in_reply_to: Vec<String>,
    pub references: Vec<String>,
    pub from_addr: String,
    pub from_name: Option<String>,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub reply_to: Vec<String>,
    pub subject: Option<String>,
    pub subject_key: String,
    pub snippet: String,
    pub text_body: Option<String>,
    pub html_body: Option<String>,
    pub has_attachments: bool,
    pub category: category::Category,
    pub has_unsubscribe: bool,
    pub sent_at: Option<i64>,
}

pub fn parse_mail(raw: &[u8]) -> Option<ParsedMail> {
    let msg = MessageParser::default().parse(raw)?;
    let from = msg.from().and_then(|a| a.first());
    let text = msg.body_text(0).map(|t| t.into_owned());
    let html = msg.body_html(0).map(|t| t.into_owned());
    // Inline images the HTML uses (`cid:`, e.g. a signature's) don't count as attachments.
    let has_attachments = {
        let cids = html.as_deref().map(html_cids).unwrap_or_default();
        msg.attachments().any(|p| !is_shown_inline(p, &cids))
    };
    let snippet_src = text.as_deref().unwrap_or("");
    let snippet = util::truncate_chars(&snippet_src.split_whitespace().collect::<Vec<_>>().join(" "), SNIPPET_CHARS);
    let signals = category::signals(&msg);
    let subject = msg.subject().map(str::to_string);
    Some(ParsedMail {
        message_id: msg.message_id().and_then(threading::normalize_message_id),
        in_reply_to: header_ids(msg.in_reply_to()),
        references: header_ids(msg.references()),
        from_addr: from.and_then(|a| a.address()).map(util::normalize_address).unwrap_or_default(),
        from_name: from.and_then(|a| a.name()).map(str::to_string),
        to: addresses(msg.to()),
        cc: addresses(msg.cc()),
        reply_to: addresses(msg.reply_to()),
        subject_key: threading::subject_key(subject.as_deref().unwrap_or("")),
        subject,
        snippet,
        text_body: text.map(|t| util::truncate_chars(&t, MAX_STORED_BODY)),
        html_body: html.map(|h| util::truncate_chars(&h, MAX_STORED_BODY)),
        has_attachments,
        category: category::classify(signals),
        has_unsubscribe: signals.list_unsubscribe,
        sent_at: msg.date().map(|d| d.to_timestamp()),
    })
}

/// `Content-ID` of a part, without `<>`.
pub fn part_cid<'a>(part: &'a mail_parser::MessagePart<'a>) -> Option<&'a str> {
    mail_parser::MimeHeaders::content_id(part)
        .map(|c: &str| c.trim().trim_start_matches('<').trim_end_matches('>'))
        .filter(|c| !c.is_empty())
}

/// `cid:` values a message's HTML uses (without the prefix).
pub fn html_cids(html: &str) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    let lower = html.to_ascii_lowercase();
    for (i, _) in lower.match_indices("cid:") {
        let v: String = html[i + 4..].chars().take_while(|c| !matches!(c, '"' | '\'' | ' ' | '>' | ')' | '<')).collect();
        if !v.is_empty() {
            out.insert(percent_decode(&v));
        }
    }
    out
}

pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Inline image (bitmap with a `Content-ID` the HTML uses via `cid:`): shown in the body and
/// not listed as an attachment.
pub fn is_shown_inline(part: &mail_parser::MessagePart<'_>, cids: &std::collections::HashSet<String>) -> bool {
    part_cid(part).is_some_and(|c| cids.contains(c)) && crate::sniff::sniff(part.contents()).is_safe_image()
}

fn header_ids(v: &HeaderValue<'_>) -> Vec<String> {
    match v {
        HeaderValue::Text(t) => t.split_whitespace().filter_map(threading::normalize_message_id).collect(),
        HeaderValue::TextList(l) => l.iter().flat_map(|t| t.split_whitespace()).filter_map(threading::normalize_message_id).collect(),
        _ => Vec::new(),
    }
}

fn addresses(a: Option<&Address<'_>>) -> Vec<String> {
    a.map(|a| a.iter().filter_map(|x| x.address()).map(util::normalize_address).collect()).unwrap_or_default()
}

impl Ingestor {
    pub fn new(db: Db, blobs: Arc<dyn BlobStore>, auth: Arc<dyn Authenticator>, events: Events) -> Self {
        Self { db, blobs, auth, events, relay_url: None, hostname: "localhost".into() }
    }

    pub async fn process(&self, job: &InboundJob) -> Result<(), IngestError> {
        self.process_with_tls(job, None).await
    }

    /// Like [`Ingestor::process`], recording on each copy the TLS version and cipher it arrived with.
    pub async fn process_with_tls(&self, job: &InboundJob, tls: Option<&crate::mail_tls::TlsInfo>) -> Result<(), IngestError> {
        let raw = self.blobs.get(&job.blob_key).await?;
        let parsed = parse_mail(&raw).ok_or_else(|| IngestError::Permanent(anyhow::anyhow!("unparseable MIME")))?;
        let ip: IpAddr = job.remote_ip.parse().map_err(|e| IngestError::Permanent(anyhow::anyhow!("invalid IP: {e}")))?;
        let verdict = if job.trusted {
            // Local delivery from an authenticated user: there's nothing to verify via DNS.
            AuthVerdict { spf: "pass".into(), dkim: "pass".into(), dmarc: "pass".into() }
        } else {
            self.auth.verify(AuthInput { raw: &raw, remote_ip: ip, helo: &job.helo, envelope_from: &job.envelope_from }).await
        };

        for rcpt in &job.recipients {
            if rcpt.mailbox_id == crate::mail_tls::tlsrpt::MAILBOX {
                // TLS-RPT report: summarized in Admin; doesn't go to any mailbox.
                match crate::mail_tls::tlsrpt::ingest(&self.db, &raw).await {
                    Ok(n) => info!(saved = n, from = job.envelope_from, "TLS-RPT report received"),
                    Err(e) => warn!(error = %e, "could not store the TLS-RPT report"),
                }
                continue;
            }
            if rcpt.mailbox_id == crate::srs::MAILBOX {
                // Bounce of a forwarded message: back to the original sender (see crate::srs).
                crate::srs::deliver_reversed(self, &rcpt.address, &raw).await.map_err(IngestError::Temporary)?;
                continue;
            }
            if rcpt.mailbox_id == crate::bounces::MAILBOX {
                // The bounce address of auto-replies: the report is recorded, nothing is delivered.
                crate::bounces::observe(&self.db, None, &job.blob_key, &raw).await;
                continue;
            }
            // The mailbox user's filters, blocks, forwarding and auto-reply.
            crate::rules::deliver(self, job, rcpt, &parsed, &verdict, &raw).await?;
            // A guest's calendar answering one of the mailbox owner's invitations.
            if verdict.dmarc == "pass" {
                self.calendar_reply(&rcpt.mailbox_id, &parsed.from_addr, &raw).await;
            }
            // Bounces and complaints about what this mailbox sent (they're also delivered, as usual).
            crate::bounces::observe(&self.db, Some(&rcpt.mailbox_id), &job.blob_key, &raw).await;
        }
        if let Some(t) = tls {
            sqlx::query("UPDATE messages SET tls_version = $1, tls_cipher = $2 WHERE blob_key = $3")
                .bind(&t.version)
                .bind(&t.cipher)
                .bind(&job.blob_key)
                .execute(&self.db)
                .await?;
        }
        Ok(())
    }

    /// Applies an iCalendar `METHOD:REPLY` (Accept/Decline from Outlook, Apple, Thunderbird…) to the
    /// event. Only with DMARC pass, from the guest themselves (see [`crate::calendar::apply_reply`]).
    async fn calendar_reply(&self, mailbox_id: &str, from_addr: &str, raw: &[u8]) {
        if !raw.windows(12).any(|w| w.eq_ignore_ascii_case(b"METHOD:REPLY")) {
            return;
        }
        let Some(msg) = MessageParser::default().parse(raw) else { return };
        let reply = msg.parts.iter().find_map(|p| {
            let ct = mail_parser::MimeHeaders::content_type(p)?;
            if !ct.ctype().eq_ignore_ascii_case("text") || !ct.subtype().is_some_and(|s| s.eq_ignore_ascii_case("calendar")) {
                return None;
            }
            crate::ics::parse_reply(p.text_contents()?)
        });
        let Some(reply) = reply else { return };
        match crate::calendar::apply_reply(&self.db, mailbox_id, from_addr, &reply).await {
            Ok(Some((_, _owner))) => {
                let owner: Option<String> = sqlx::query_scalar("SELECT email FROM users WHERE mailbox_id = $1")
                    .bind(mailbox_id)
                    .fetch_optional(&self.db)
                    .await
                    .ok()
                    .flatten();
                self.events
                    .publish(crate::events::Event::CalendarChanged { emails: owner.into_iter().chain([reply.attendee.clone()]).collect() });
                info!(attendee = reply.attendee, status = reply.status, "calendar answer applied");
            }
            Ok(None) => {}
            Err(e) => warn!(error = %e, "couldn't apply a calendar answer"),
        }
    }

    pub async fn store(
        &self,
        job: &InboundJob,
        mailbox_id: &str,
        p: &ParsedMail,
        v: &AuthVerdict,
        opts: &StoreOpts,
    ) -> Result<(String, String), IngestError> {
        // Vault: the mailbox only stores the message encrypted with the user's public key (see crate::vault).
        if let Some(key) = crate::vault::vault_key_for_mailbox(&self.db, mailbox_id).await? {
            return crate::vault::store_encrypted(self, job, mailbox_id, p, v, opts, &key).await;
        }
        // With "Don't log IPs" (Admin → Privacy) the sending server's IP isn't stored.
        let stored_ip = crate::privacy::retention::storable_ip(&self.db, Some(&job.remote_ip)).await;
        let mut tx = self.db.begin().await?;

        let exists: Option<String> = sqlx::query_scalar("SELECT id FROM messages WHERE mailbox_id = $1 AND blob_key = $2")
            .bind(mailbox_id)
            .bind(&job.blob_key)
            .fetch_optional(&mut *tx)
            .await?;
        if let Some(id) = exists {
            // Retry of a job already done.
            let thread: String = sqlx::query_scalar("SELECT thread_id FROM messages WHERE id = $1").bind(&id).fetch_one(&mut *tx).await?;
            return Ok((id, thread));
        }

        let thread = match &opts.thread_hint {
            Some(t) => Some(t.clone()),
            None => {
                threading::find_thread(
                    &mut tx,
                    &ThreadInput {
                        mailbox_id,
                        in_reply_to: &p.in_reply_to,
                        references: &p.references,
                        subject_key: &p.subject_key,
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
                sqlx::query(
                    "INSERT INTO threads (id, mailbox_id, subject_key, subject, snippet, last_message_at, created_at)
                     VALUES ($1, $2, $3, $4, $5, $6, $7)",
                )
                .bind(&id)
                .bind(mailbox_id)
                .bind(&p.subject_key)
                .bind(&p.subject)
                .bind(&p.snippet)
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
                sent_at, received_at, modseq, folder, is_read
             ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19, $20, $21, $22, $23, $24, $25, $26, $27, $28, $29, $30)",
        )
        .bind(&message_id)
        .bind(mailbox_id)
        .bind(&thread_id)
        .bind(&job.blob_key)
        .bind(job.size as i64)
        .bind(&p.message_id)
        .bind(p.in_reply_to.first())
        .bind(p.references.join(" "))
        .bind(&p.from_addr)
        .bind(&p.from_name)
        .bind(p.to.join(","))
        .bind((!p.cc.is_empty()).then(|| p.cc.join(",")))
        .bind((!p.reply_to.is_empty()).then(|| p.reply_to.join(",")))
        .bind(&p.subject)
        .bind(&p.snippet)
        .bind(&p.text_body)
        .bind(&p.html_body)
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
        .execute(&mut *tx)
        .await?;

        // Participants: who writes and who it's addressed to. The basis of the anti-thread-hijacking check.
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
            "UPDATE threads SET
                message_count = message_count + 1,
                unread_count = unread_count + $4,
                snippet = CASE WHEN $2 >= last_message_at THEN $3 ELSE snippet END,
                last_message_at = GREATEST(last_message_at, $2)
             WHERE id = $1",
        )
        .bind(&thread_id)
        .bind(job.received_at)
        .bind(&p.snippet)
        .bind(if opts.is_read { 0 } else { 1 })
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        self.events.mail(mailbox_id);
        info!(mailbox_id, thread_id, message_id, category = p.category.as_str(), dmarc = v.dmarc, "message stored");
        Ok((message_id, thread_id))
    }
}

async fn record_change(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    mailbox_id: &str,
    entity: &str,
    entity_id: &str,
    op: &str,
    at: i64,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("INSERT INTO changes (mailbox_id, entity, entity_id, op, at) VALUES ($1, $2, $3, $4, $5) RETURNING modseq")
        .bind(mailbox_id)
        .bind(entity)
        .bind(entity_id)
        .bind(op)
        .bind(at)
        .fetch_one(&mut **tx)
        .await
}

/// Processes a queue job. Returns `false` if there was nothing to do.
pub async fn run_once(queue: &Queue, ingestor: &Ingestor) -> anyhow::Result<bool> {
    let Some(job) = queue.claim().await? else {
        return Ok(false);
    };
    handle_job(queue, ingestor, &job).await?;
    Ok(true)
}

async fn handle_job(queue: &Queue, ingestor: &Ingestor, job: &Job) -> anyhow::Result<()> {
    if job.kind == send::OUTBOUND_JOB {
        // Relay delivery has its own retry policy (5 days) and non-delivery notices: see crate::outbound.
        crate::outbound::run_job(queue, ingestor, job).await?;
        let key = job.decode::<send::OutboundJob>().ok().map(|p| p.blob_key);
        if let Some(k) = key {
            crate::vault::after_inbound_job(ingestor, &k).await;
        }
        return Ok(());
    }
    if job.kind == crate::compose::SCHEDULED_JOB {
        let result = match job.decode::<crate::compose::ScheduledJob>() {
            Ok(p) => crate::compose::run_scheduled(ingestor, queue, &job.id, &p).await.map_err(IngestError::Temporary),
            Err(e) => Err(IngestError::Permanent(e)),
        };
        return settle(queue, job, result).await;
    }
    if job.kind == crate::mbox::IMPORT_JOB {
        return crate::mbox::handle_job(ingestor, queue, job).await;
    }
    if crate::meet_record::handles(&job.kind) {
        return crate::meet_record::handle_job(ingestor, queue, job).await;
    }
    if crate::meet_ai::handles(&job.kind) {
        return crate::meet_ai::handle_job(ingestor, queue, job).await;
    }
    if job.kind == crate::ai_triage::TRIAGE_JOB || job.kind == crate::ai_triage::DIGEST_JOB {
        // AI: never retried (a provider error is recorded and we move on).
        crate::ai_triage::handle_job(ingestor, job).await;
        queue.complete(job).await?;
        return Ok(());
    }
    if job.kind != INBOUND_JOB {
        queue.fail(job, &format!("unknown job kind: {}", job.kind), true).await?;
        return Ok(());
    }
    let result = match job.decode::<InboundJob>() {
        Ok(payload) => {
            let tls = job.decode::<crate::smtp::InboundTls>().ok().and_then(|t| t.tls);
            ingestor.process_with_tls(&payload, tls.as_ref()).await
        }
        Err(e) => Err(IngestError::Permanent(e)),
    };
    let key = job.decode::<InboundJob>().ok().map(|p| p.blob_key);
    settle(queue, job, result).await?;
    // Vault: the plaintext MIME is deleted as soon as no copy or job needs it.
    if let Some(k) = key {
        crate::vault::after_inbound_job(ingestor, &k).await;
    }
    Ok(())
}

async fn settle(queue: &Queue, job: &Job, result: Result<(), IngestError>) -> anyhow::Result<()> {
    match result {
        Ok(()) => queue.complete(job).await?,
        Err(IngestError::Permanent(e)) => {
            warn!(job = job.id, error = %e, "job discarded (permanent error)");
            queue.fail(job, &e.to_string(), true).await?;
        }
        Err(IngestError::Temporary(e)) => {
            warn!(job = job.id, attempt = job.attempts, error = %e, "job failed, will be retried");
            queue.fail(job, &e.to_string(), false).await?;
        }
    }
    Ok(())
}

/// Worker loop: drains the queue and, when there's no work, waits a bit before looking again.
pub async fn run_worker(queue: Queue, ingestor: Ingestor, mut shutdown: watch::Receiver<bool>) {
    loop {
        if *shutdown.borrow() {
            return;
        }
        match run_once(&queue, &ingestor).await {
            Ok(true) => continue,
            Ok(false) => {}
            Err(e) => warn!(error = %e, "error in the worker loop"),
        }
        tokio::select! {
            _ = shutdown.changed() => return,
            _ = tokio::time::sleep(Duration::from_millis(250)) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_core_fields() {
        let raw = b"From: Ana Ruiz <Ana@Ejemplo.com>\r\nTo: bob@b.com, Carla <carla@b.com>\r\nSubject: RE: Presupuesto\r\nMessage-ID: <m2@ejemplo.com>\r\nIn-Reply-To: <m1@b.com>\r\nReferences: <m0@b.com> <m1@b.com>\r\nDate: Thu, 10 Dec 2026 10:00:00 +0000\r\n\r\nHola   Bob,\r\n\r\naqui va.\r\n";
        let p = parse_mail(raw).unwrap();
        assert_eq!(p.from_addr, "ana@ejemplo.com");
        assert_eq!(p.from_name.as_deref(), Some("Ana Ruiz"));
        assert_eq!(p.to, vec!["bob@b.com", "carla@b.com"]);
        assert_eq!(p.message_id.as_deref(), Some("m2@ejemplo.com"));
        assert_eq!(p.in_reply_to, vec!["m1@b.com"]);
        assert_eq!(p.references, vec!["m0@b.com", "m1@b.com"]);
        assert_eq!(p.subject_key, "presupuesto");
        assert_eq!(p.snippet, "Hola Bob, aqui va.");
        assert!(p.sent_at.is_some());
    }
}
