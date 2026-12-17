//! Sending. The MIME is built, the copy is saved in "Sent" and it's delivered:
//! - organization recipients → inbound queue (local, trusted delivery);
//! - external recipients → outbound queue, which delivers through an SMTP relay with retries.

use crate::{
    auth::AuthVerdict,
    directory::{Directory, RcptCheck},
    ingest::{Ingestor, StoreOpts, parse_mail},
    queue::Queue,
    settings::{self, Security},
    smtp::{INBOUND_JOB, InboundJob, InboundRecipient},
    threading,
    users::User,
    util,
};
use lettre::{
    AsyncSmtpTransport, AsyncTransport, Tokio1Executor,
    address::Envelope,
    message::{Attachment, Mailbox, MultiPart, SinglePart, header::ContentType},
    transport::smtp::authentication::Credentials,
};
use serde::{Deserialize, Serialize};
use std::time::Duration;

pub const OUTBOUND_JOB: &str = "outbound";

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SendRequest {
    pub to: Vec<String>,
    #[serde(default)]
    pub cc: Vec<String>,
    #[serde(default)]
    pub bcc: Vec<String>,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub text: String,
    pub html: Option<String>,
    pub reply_to_message_id: Option<String>,
    /// Sender: the primary address (default) or an alias that delivers to my mailbox.
    #[serde(default)]
    pub from: Option<String>,
    /// Ids of uploaded files (`POST /api/mail/uploads`) to attach, in order.
    #[serde(default)]
    pub attachments: Vec<String>,
    /// Maximum size of the resulting MIME (set by the API with `max_message_bytes`).
    #[serde(skip)]
    pub max_bytes: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SendResult {
    pub message_id: String,
    pub thread_id: String,
    /// External recipients in the outbound queue.
    pub external: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutboundJob {
    pub blob_key: String,
    pub from: String,
    pub recipients: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum SendError {
    #[error("{0}")]
    Invalid(String),
    /// Organization rate limit (time between sends or daily quota): HTTP 429. `retry_after`:
    /// seconds until sending is possible again (`None` if waiting isn't enough, e.g. a message with more
    /// recipients than the whole daily quota).
    #[error("{msg}")]
    RateLimited { msg: String, retry_after: Option<i64> },
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

fn invalid(msg: impl Into<String>) -> SendError {
    SendError::Invalid(msg.into())
}

/// Addresses the user can send with: their own and the aliases that deliver mail to them.
pub async fn sender_addresses(db: &crate::db::Db, user: &User) -> anyhow::Result<Vec<String>> {
    let mut out = vec![util::normalize_address(&user.email)];
    let aliases: Vec<String> = sqlx::query_scalar(
        "SELECT a.address FROM aliases a JOIN alias_targets t ON t.alias_id = a.id WHERE t.user_id = $1 ORDER BY a.address",
    )
    .bind(&user.id)
    .fetch_all(db)
    .await?;
    // Active random aliases ("Hide my email").
    let hidden = crate::hidden_alias::sender_aliases(db, &user.id).await?;
    for a in aliases.into_iter().chain(hidden) {
        let a = util::normalize_address(&a);
        if !out.contains(&a) {
            out.push(a);
        }
    }
    Ok(out)
}

/// Requested sender → validated address (or error if it's neither theirs nor one of their aliases).
pub async fn resolve_from(db: &crate::db::Db, user: &User, wanted: Option<&str>) -> Result<String, SendError> {
    let own = util::normalize_address(&user.email);
    let Some(w) = wanted.map(util::normalize_address).filter(|w| !w.is_empty()) else { return Ok(own) };
    if w == own || sender_addresses(db, user).await?.contains(&w) {
        Ok(w)
    } else {
        Err(invalid(format!("You can't send as {w}: only with your address or an alias that delivers mail to you")))
    }
}

/// Attachment already read from the store.
struct OutAttachment {
    filename: String,
    content_type: String,
    data: Vec<u8>,
}

async fn load_attachments(ing: &Ingestor, user: &User, ids: &[String]) -> Result<Vec<OutAttachment>, SendError> {
    if ids.len() > 50 {
        return Err(invalid("Too many attachments (at most 50)"));
    }
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let row: Option<(String, String, String)> =
            sqlx::query_as("SELECT filename, content_type, blob_key FROM compose_uploads WHERE id = $1 AND user_id = $2")
                .bind(id)
                .bind(&user.id)
                .fetch_optional(&ing.db)
                .await
                .map_err(anyhow::Error::from)?;
        let (filename, content_type, key) = row.ok_or_else(|| invalid("An attached file no longer exists. Attach it again."))?;
        out.push(OutAttachment { filename, content_type, data: ing.blobs.get(&key).await? });
    }
    Ok(out)
}

/// Message ready to store and deliver: MIME built and recipients classified.
struct Prepared {
    raw: Vec<u8>,
    from_addr: String,
    domain: String,
    parent_thread: Option<String>,
    local: Vec<InboundRecipient>,
    external: Vec<String>,
}

/// Checks that sending is possible (recipients, sender, attachments, size) without storing anything.
/// For delayed sending: errors show up when pressing "Send", not when the delay expires.
pub async fn validate(ing: &Ingestor, user: &User, req: &SendRequest) -> Result<(), SendError> {
    prepare(ing, user, req).await.map(|_| ())
}

pub async fn send_message(ing: &Ingestor, queue: &Queue, user: &User, req: SendRequest) -> Result<SendResult, SendError> {
    Ok(send_message_ext(ing, queue, user, req, false).await?.result)
}

/// What [`send_message_ext`] leaves done (for protected mail and expiry, see `crate::protected`).
#[derive(Debug, Clone)]
pub struct SentInfo {
    pub result: SendResult,
    /// MIME shared by the Sent copy and the organization recipients' copies.
    pub blob_key: String,
    pub from_addr: String,
    /// External recipients NOT put in the outbound queue (`hold_external`).
    pub held_external: Vec<String>,
}

/// Like [`send_message`]; with `hold_external` external recipients don't get the MIME: they're returned
/// so the caller can send them something else (the notice of a protected message).
pub async fn send_message_ext(
    ing: &Ingestor,
    queue: &Queue,
    user: &User,
    req: SendRequest,
    hold_external: bool,
) -> Result<SentInfo, SendError> {
    let Prepared { raw, from_addr, domain, parent_thread, local, external } = prepare(ing, user, &req).await?;
    // Organization rate and daily quota (web, API, MCP and CLI all go through here).
    crate::send_limits::check_rate(&ing.db, user, rcpt_count(&req)).await?;
    let blob_key = ing.blobs.put(&raw).await?;
    let job = InboundJob {
        blob_key: blob_key.clone(),
        size: raw.len(),
        remote_ip: "127.0.0.1".into(),
        helo: domain.clone(),
        envelope_from: from_addr.clone(),
        recipients: local.clone(),
        received_at: util::now(),
        trusted: true,
    };
    let parsed = parse_mail(&raw).ok_or_else(|| anyhow::anyhow!("the generated MIME can't be read"))?;
    let verdict = AuthVerdict { spf: "pass".into(), dkim: "pass".into(), dmarc: "pass".into() };
    let opts = StoreOpts { folder: "sent", is_read: true, thread_hint: parent_thread };
    let (message_id, thread_id) = ing.store(&job, &user.mailbox_id, &parsed, &verdict, &opts).await.map_err(|e| anyhow::anyhow!("{e}"))?;

    // Own copy already stored: the sender's mailbox is skipped in local delivery.
    let others: Vec<InboundRecipient> = local.into_iter().filter(|r| r.mailbox_id != user.mailbox_id).collect();
    if !others.is_empty() {
        queue.enqueue(INBOUND_JOB, &InboundJob { recipients: others, ..job }).await?;
    }
    if !external.is_empty() && !hold_external {
        queue
            .enqueue(OUTBOUND_JOB, &OutboundJob { blob_key: blob_key.clone(), from: from_addr.clone(), recipients: external.clone() })
            .await?;
    }
    crate::hidden_alias::touch_sent(&ing.db, &from_addr).await?;
    crate::send_limits::record(&ing.db, user, rcpt_count(&req)).await?;
    let held_external = if hold_external { external.clone() } else { Vec::new() };
    Ok(SentInfo { result: SendResult { message_id, thread_id, external: external.len() }, blob_key, from_addr, held_external })
}

async fn prepare(ing: &Ingestor, user: &User, req: &SendRequest) -> Result<Prepared, SendError> {
    let clean = |v: &[String]| -> Vec<String> { v.iter().map(|a| util::normalize_address(a)).filter(|a| !a.is_empty()).collect() };
    let (to, cc, bcc) = (clean(&req.to), clean(&req.cc), clean(&req.bcc));
    if to.is_empty() && cc.is_empty() && bcc.is_empty() {
        return Err(invalid("Add at least one recipient"));
    }
    // Organization limit on recipients per message (see crate::send_limits).
    crate::send_limits::check_recipients(&ing.db, to.len() + cc.len() + bcc.len()).await?;

    // Reply: inherits thread and headers from the original message (which must belong to this mailbox).
    let parent: Option<(String, Option<String>, Option<String>)> = match &req.reply_to_message_id {
        Some(id) => Some(
            sqlx::query_as("SELECT thread_id, message_id, references_ids FROM messages WHERE id = $1 AND mailbox_id = $2")
                .bind(id)
                .bind(&user.mailbox_id)
                .fetch_optional(&ing.db)
                .await
                .map_err(anyhow::Error::from)?
                .ok_or_else(|| invalid("The message you're replying to doesn't exist"))?,
        ),
        None => None,
    };

    let from_addr = resolve_from(&ing.db, user, req.from.as_deref()).await?;
    let attachments = load_attachments(ing, user, &req.attachments).await?;
    let domain = util::domain_of(&from_addr).unwrap_or_else(|| "localhost".into());
    // From a random alias, without the real name: that's exactly what should be hidden.
    // Display name and subject without line breaks or control characters: they can't add headers (see util::header_safe).
    let display = if crate::hidden_alias::is_hidden(&ing.db, &from_addr).await? {
        None
    } else {
        Some(util::header_safe(&user.name)).filter(|n| !n.trim().is_empty())
    };
    let from = Mailbox::new(display, from_addr.parse().map_err(|_| invalid("Invalid sender"))?);
    let mut b = lettre::Message::builder().from(from).subject(util::header_safe(&req.subject)).message_id(Some(format!(
        "<{}@{}>",
        util::new_id("m"),
        domain
    )));
    for a in &to {
        b = b.to(a.parse().map_err(|_| invalid(format!("Invalid address: {a}")))?);
    }
    for a in &cc {
        b = b.cc(a.parse().map_err(|_| invalid(format!("Invalid address: {a}")))?);
    }
    for a in &bcc {
        // Validated, but Bcc never goes in the headers: only in the envelope.
        a.parse::<lettre::Address>().map_err(|_| invalid(format!("Invalid address: {a}")))?;
    }
    // Stored ids come from received mail (written by the sender): only valid ones pass.
    if let Some((_, Some(pid), refs)) = &parent {
        let refs: Vec<String> = refs.as_deref().unwrap_or("").split_whitespace().map(str::to_string).collect();
        let chain = threading::reply_references(&refs, Some(pid));
        if let Some(irt) = util::msg_id_header(pid) {
            b = b.in_reply_to(irt);
        }
        let refs = threading_header(&chain);
        if !refs.is_empty() {
            b = b.references(refs);
        }
    }
    // The HTML the user composes is sanitized too: a <script> never goes out from here.
    let html = req.html.as_deref().filter(|h| !h.trim().is_empty()).map(crate::sanitize::clean_email_html);
    // Signature images: embedded (multipart/related with Content-ID) and the HTML switches to `cid:`.
    let (html, inline) = match html {
        Some(h) => {
            let (h, inline) = crate::signature_images::embed(&ing.db, &ing.blobs, &user.id, &h, &domain).await?;
            (Some(h), inline)
        }
        None => (None, Vec::new()),
    };
    let text_html = |text: String, html: String| -> MultiPart {
        if inline.is_empty() {
            return MultiPart::alternative_plain_html(text, html);
        }
        let mut related = MultiPart::related().singlepart(SinglePart::html(html));
        for img in &inline {
            let ct = ContentType::parse(&img.content_type)
                .unwrap_or_else(|_| ContentType::parse("application/octet-stream").expect("valid type"));
            related = related.singlepart(Attachment::new_inline(img.content_id.clone()).body(img.data.clone(), ct));
        }
        MultiPart::alternative().singlepart(SinglePart::plain(text)).multipart(related)
    };
    let msg = if attachments.is_empty() {
        match html {
            Some(html) => b.multipart(text_html(req.text.clone(), html)),
            None => b.header(ContentType::TEXT_PLAIN).body(req.text.clone()),
        }
    } else {
        let mut mixed = match html {
            Some(html) => MultiPart::mixed().multipart(text_html(req.text.clone(), html)),
            None => MultiPart::mixed().singlepart(SinglePart::plain(req.text.clone())),
        };
        for a in attachments {
            let ct =
                ContentType::parse(&a.content_type).unwrap_or_else(|_| ContentType::parse("application/octet-stream").expect("valid type"));
            mixed = mixed.singlepart(Attachment::new(a.filename).body(a.data, ct));
        }
        b.multipart(mixed)
    }
    .map_err(|e| invalid(format!("Couldn't build the message: {e}")))?;
    let raw = msg.formatted();
    // Public key in the Autocrypt header if the user turned it on (see crate::vault).
    let raw = crate::vault::with_autocrypt(&ing.db, user, &from_addr, raw).await;
    if let Some(max) = req.max_bytes {
        if raw.len() > max {
            return Err(invalid(format!(
                "The message is {} MB and the maximum is {} MB. Remove an attachment.",
                raw.len().div_ceil(1024 * 1024),
                max / (1024 * 1024)
            )));
        }
    }

    // Classify recipients before storing anything.
    let directory = Directory::new(ing.db.clone());
    let mut local = Vec::new();
    let mut external = Vec::new();
    for a in to.iter().chain(&cc).chain(&bcc) {
        match directory.check_recipient(a).await? {
            RcptCheck::Accept(mailboxes) => {
                for mailbox_id in mailboxes {
                    if !local.iter().any(|r: &InboundRecipient| r.mailbox_id == mailbox_id) {
                        local.push(InboundRecipient { address: a.clone(), mailbox_id });
                    }
                }
            }
            RcptCheck::UnknownUser => return Err(invalid(format!("The address {a} doesn't exist in the organization"))),
            RcptCheck::RelayDenied => {
                if !external.contains(a) {
                    external.push(a.clone());
                }
            }
        }
    }

    // Addresses that hard-bounced or complained before (see crate::bounces): refused with the reason.
    if let Some((a, reason)) = crate::bounces::suppressed(&ing.db, &external).await?.into_iter().next() {
        return Err(invalid(crate::bounces::refusal(&a, &reason)));
    }

    Ok(Prepared { raw, from_addr, domain, parent_thread: parent.map(|p| p.0), local, external })
}

/// Distinct recipients of a request (To, Cc and Bcc).
fn rcpt_count(req: &SendRequest) -> usize {
    let mut all: Vec<String> =
        req.to.iter().chain(&req.cc).chain(&req.bcc).map(|a| util::normalize_address(a)).filter(|a| !a.is_empty()).collect();
    all.sort();
    all.dedup();
    all.len()
}

/// Outgoing `References`: only ids with valid syntax (the rest are discarded).
pub fn threading_header(ids: &[String]) -> String {
    ids.iter().filter_map(|i| util::msg_id_header(i)).collect::<Vec<_>>().join(" ")
}

/// Outbound relay: the one configured in the admin console and, if there's none, `RUSTMAIL_RELAY_URL`.
pub async fn relay_transport(ing: &Ingestor) -> anyhow::Result<Option<AsyncSmtpTransport<Tokio1Executor>>> {
    if let Some(r) = settings::relay(&ing.db).await? {
        return Ok(Some(build_transport(&r)?));
    }
    match ing.relay_url.as_deref() {
        Some(url) => Ok(Some(AsyncSmtpTransport::<Tokio1Executor>::from_url(url)?.timeout(Some(Duration::from_secs(30))).build())),
        None => Ok(None),
    }
}

pub fn build_transport(r: &settings::Relay) -> anyhow::Result<AsyncSmtpTransport<Tokio1Executor>> {
    let builder = match r.security {
        Security::Tls => AsyncSmtpTransport::<Tokio1Executor>::relay(&r.host)?,
        Security::Starttls => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&r.host)?,
        Security::None => AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&r.host),
    };
    let mut builder = builder.port(r.port).timeout(Some(Duration::from_secs(30)));
    if !r.username.is_empty() {
        builder = builder.credentials(Credentials::new(r.username.clone(), r.password.clone()));
    }
    Ok(builder.build())
}

/// Why a hand-off to the relay failed.
#[derive(Debug)]
pub enum RelayError {
    /// The relay rejected the message for good (5xx): retrying won't help. Code and response text.
    Permanent { code: Option<u16>, message: String },
    /// The message went out, but not to these recipients (each one with no further attempts).
    Partial { failed: Vec<String>, message: String },
    /// Relay down, network, 4xx, no relay configured…: retried with backoff for up to 5 days.
    Temporary(anyhow::Error),
}

impl std::fmt::Display for RelayError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RelayError::Partial { message, .. } | RelayError::Permanent { message, .. } => {
                write!(f, "rejected by the sending server: {message}")
            }
            RelayError::Temporary(e) => write!(f, "{e}"),
        }
    }
}

impl From<anyhow::Error> for RelayError {
    fn from(e: anyhow::Error) -> Self {
        RelayError::Temporary(e)
    }
}

/// External delivery via SMTP relay (or, in direct mode, into the direct delivery queue). An empty
/// `from` is the null sender (`<>`): bounces sent back to the original sender of a forwarded message.
pub async fn deliver_remote(ing: &Ingestor, job: &OutboundJob) -> Result<(), RelayError> {
    // Direct delivery (no relay): to the queue per destination domain (see crate::direct_send).
    if crate::direct_send::send_mode(&ing.db).await? == crate::direct_send::SendMode::Direct {
        if job.from.is_empty() {
            let size = ing.blobs.get(&job.blob_key).await.map(|b| b.len()).unwrap_or(0);
            crate::direct_send::enqueue_ext(&ing.db, &job.blob_key, size, "", &job.recipients, "local", true).await?;
            return Ok(());
        }
        return Ok(crate::direct_send::enqueue_outbound(&ing.db, ing.blobs.as_ref(), &job.blob_key, &job.from, &job.recipients).await?);
    }
    if let Some(r) = settings::relay(&ing.db).await?
        && r.username == crate::cloudflare::OAUTH_RELAY_USER
    {
        let raw = ing.blobs.get(&job.blob_key).await?;
        let raw = crate::direct_send::dkim::sign(&ing.db, &raw).await.unwrap_or(None).unwrap_or(raw);
        crate::cloudflare::deliver(&ing.db, &crate::cloudflare::api_base(), &job.from, &job.recipients, raw).await?;
        crate::metrics::count_sent("relay", job.recipients.len() as u64);
        return Ok(());
    }
    let transport =
        relay_transport(ing).await?.ok_or_else(|| anyhow::anyhow!("no sending server configured (Admin → Sending and receiving)"))?;
    let raw = ing.blobs.get(&job.blob_key).await?;
    // If the domain has a RustMail DKIM key, it's also signed when using a relay that doesn't sign.
    let raw = crate::direct_send::dkim::sign(&ing.db, &raw).await.unwrap_or(None).unwrap_or(raw);
    let from = if job.from.is_empty() { None } else { Some(job.from.parse().map_err(anyhow::Error::from)?) };
    let rcpts = job.recipients.iter().map(|r| r.parse()).collect::<Result<Vec<_>, _>>().map_err(anyhow::Error::from)?;
    let envelope = Envelope::new(from, rcpts).map_err(anyhow::Error::from)?;
    match transport.send_raw(&envelope, &raw).await {
        Ok(_) => {}
        Err(e) if e.is_permanent() => {
            let code = e.status().map(u16::from);
            return Err(RelayError::Permanent { code, message: e.to_string() });
        }
        Err(e) => return Err(RelayError::Temporary(e.into())),
    }
    crate::metrics::count_sent("relay", job.recipients.len() as u64);
    tracing::info!(rcpts = job.recipients.len(), "external mail handed to the relay");
    Ok(())
}
