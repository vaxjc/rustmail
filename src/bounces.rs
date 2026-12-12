//! Asynchronous bounces and complaints, and the organization's suppression list.
//!
//! A destination server can accept a message and bounce it later (a DSN, `multipart/report;
//! report-type=delivery-status`, RFC 3464), and a mailbox provider can send a complaint when a
//! recipient marks it as spam (an ARF feedback report, `report-type=feedback-report`, RFC 5965). Both
//! arrive as mail: at the sender's address (normal sending, delivered to their mailbox as usual) or at
//! the bounce address of auto-replies (`rustmail-bounces@<domain>`, never delivered to a mailbox).
//!
//! Each report is recorded in `mail_reports`. A report is **verified** when it refers to a message that
//! was really sent from here to that address (its Message-ID is in the sender's Sent folder and the
//! address was among its recipients): anyone can write a fake bounce, so only verified hard bounces
//! (`5.1.x`: the address or domain doesn't exist) and complaints add the address to `suppressions`.
//! Sending refuses suppressed addresses with a clear message until an administrator removes them.

use crate::{db::Db, threading, util};
use mail_parser::{MessageParser, MimeHeaders, PartType};
use serde::Serialize;

/// Pseudo-mailbox of the bounce address (see `crate::srs::BOUNCE_LOCAL`): reports only, no mailbox.
pub const MAILBOX: &str = "__bounces__";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Bounce,
    Complaint,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Bounce => "bounce",
            Kind::Complaint => "complaint",
        }
    }
}

/// One affected recipient of a report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub address: String,
    /// Enhanced status code (`5.1.1`) or, for complaints, the feedback type (`abuse`).
    pub status: Option<String>,
    pub diagnostic: Option<String>,
    /// Permanent: the address should be suppressed (if the report is verified).
    pub hard: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub kind: Kind,
    pub entries: Vec<Entry>,
    /// Message-ID of the original message (from the attached message or its headers).
    pub original_message_id: Option<String>,
    /// `From` of the original message.
    pub original_from: Option<String>,
    /// Message-ID of the report itself: the same report delivered twice is recorded once.
    pub report_id: Option<String>,
}

/// Status codes that mean "this address will never work": bad mailbox, bad domain, bad syntax,
/// moved, null MX. Others (mailbox full, policy or spam blocks, `5.1.7`/`5.1.8` about *our* sender)
/// aren't the address's fault and don't suppress it.
pub fn is_hard(status: &str) -> bool {
    matches!(status.trim(), "5.1.0" | "5.1.1" | "5.1.2" | "5.1.3" | "5.1.6" | "5.1.10")
}

/// Header fields of a `message/delivery-status` or `message/feedback-report` body, in blocks
/// (separated by blank lines), with folded lines joined. Names in lowercase.
fn field_blocks(body: &str) -> Vec<Vec<(String, String)>> {
    let mut blocks: Vec<Vec<(String, String)>> = vec![Vec::new()];
    for line in body.replace("\r\n", "\n").lines() {
        if line.trim().is_empty() {
            if !blocks.last().is_some_and(Vec::is_empty) {
                blocks.push(Vec::new());
            }
            continue;
        }
        let cur = blocks.last_mut().expect("there is always a block");
        if line.starts_with([' ', '\t']) {
            if let Some(last) = cur.last_mut() {
                last.1.push(' ');
                last.1.push_str(line.trim());
            }
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            cur.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
        }
    }
    blocks.retain(|b| !b.is_empty());
    blocks
}

fn field<'a>(block: &'a [(String, String)], name: &str) -> Option<&'a str> {
    block.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

/// `rfc822; ana@example.com` → `ana@example.com`.
fn typed_address(v: &str) -> Option<String> {
    let a = v.split_once(';').map_or(v, |(_, a)| a);
    let a = util::normalize_address(a);
    (a.contains('@') && !a.contains(char::is_whitespace)).then_some(a)
}

/// Parses a report. `None` if the message isn't a delivery or feedback report (or has nothing useful).
pub fn parse(raw: &[u8]) -> Option<Report> {
    let msg = MessageParser::default().parse(raw)?;
    let report_id = msg.message_id().and_then(threading::normalize_message_id);
    let ct = msg.content_type()?;
    if !ct.ctype().eq_ignore_ascii_case("multipart") || !ct.subtype().is_some_and(|s| s.eq_ignore_ascii_case("report")) {
        return None;
    }
    let mut status_body: Option<String> = None;
    let mut feedback_body: Option<String> = None;
    let mut original_id: Option<String> = None;
    let mut original_from: Option<String> = None;
    let mut original_to: Vec<String> = Vec::new();
    for part in msg.parts.iter() {
        let Some(pct) = part.content_type() else { continue };
        let (t, s) = (pct.ctype().to_ascii_lowercase(), pct.subtype().unwrap_or("").to_ascii_lowercase());
        match (t.as_str(), s.as_str()) {
            ("message", "delivery-status" | "global-delivery-status") => {
                status_body = Some(String::from_utf8_lossy(part.contents()).into_owned());
            }
            ("message", "feedback-report") => {
                feedback_body = Some(String::from_utf8_lossy(part.contents()).into_owned());
            }
            ("message", "rfc822" | "global") | ("text", "rfc822-headers") => {
                let headers = match &part.body {
                    PartType::Message(m) => Some(m.clone()),
                    _ => MessageParser::default().parse_headers(part.contents()),
                };
                if let Some(h) = headers {
                    original_id = original_id.or_else(|| h.message_id().and_then(threading::normalize_message_id));
                    original_from =
                        original_from.or_else(|| h.from().and_then(|a| a.first()).and_then(|a| a.address()).map(util::normalize_address));
                    if original_to.is_empty() {
                        original_to =
                            h.to().map(|a| a.iter().filter_map(|x| x.address()).map(util::normalize_address).collect()).unwrap_or_default();
                    }
                }
            }
            _ => {}
        }
    }

    if let Some(body) = status_body {
        let mut entries = Vec::new();
        // The first block holds per-message fields; the rest, one per recipient.
        for block in field_blocks(&body) {
            let Some(addr) = field(&block, "final-recipient").or_else(|| field(&block, "original-recipient")).and_then(typed_address)
            else {
                continue;
            };
            let action = field(&block, "action").unwrap_or("").to_ascii_lowercase();
            if action != "failed" {
                // delayed / delivered / relayed / expanded: nothing to act on.
                continue;
            }
            let status = field(&block, "status").map(|s| s.split_whitespace().next().unwrap_or("").to_string()).filter(|s| !s.is_empty());
            let diagnostic =
                field(&block, "diagnostic-code").map(|d| util::truncate_chars(d.split_once(';').map_or(d, |(_, x)| x).trim(), 500));
            let hard = status.as_deref().is_some_and(is_hard);
            entries.push(Entry { address: addr, status, diagnostic, hard });
        }
        if entries.is_empty() {
            return None;
        }
        return Some(Report { kind: Kind::Bounce, entries, original_message_id: original_id, original_from, report_id });
    }

    if let Some(body) = feedback_body {
        let fields: Vec<(String, String)> = field_blocks(&body).into_iter().flatten().collect();
        let ftype =
            fields.iter().find(|(k, _)| k == "feedback-type").map(|(_, v)| v.to_ascii_lowercase()).unwrap_or_else(|| "abuse".into());
        let mut rcpts: Vec<String> = fields.iter().filter(|(k, _)| k == "original-rcpt-to").filter_map(|(_, v)| typed_address(v)).collect();
        if rcpts.is_empty() {
            rcpts = original_to;
        }
        rcpts.dedup();
        // Only spam complaints (and the unspecified "other"): fraud, virus or not-spam reports aren't about wanting no mail.
        let hard = matches!(ftype.as_str(), "abuse" | "other");
        let entries: Vec<Entry> =
            rcpts.into_iter().map(|address| Entry { address, status: Some(ftype.clone()), diagnostic: None, hard }).collect();
        if entries.is_empty() {
            return None;
        }
        return Some(Report { kind: Kind::Complaint, entries, original_message_id: original_id, original_from, report_id });
    }
    None
}

/// Quick check before parsing: is the top-level type `multipart/report`?
pub fn looks_like_report(raw: &[u8]) -> bool {
    let head = &raw[..raw.len().min(16 * 1024)];
    let text = String::from_utf8_lossy(head).to_ascii_lowercase();
    text.contains("multipart/report")
}

/// Did `mailbox` (or, without a mailbox, any mailbox) send the original message to `address`?
async fn verify(db: &Db, mailbox_id: Option<&str>, message_id: Option<&str>, address: &str) -> anyhow::Result<Option<String>> {
    let Some(mid) = message_id else { return Ok(None) };
    let row: Option<(String,)> = sqlx::query_as(
        "SELECT m.from_addr FROM messages m
         WHERE m.message_id = $1 AND m.folder = 'sent' AND ($2::text IS NULL OR m.mailbox_id = $2)
           AND strpos(',' || lower(m.to_addrs) || ',' || lower(COALESCE(m.cc_addrs, '')) || ',', ',' || $3 || ',') > 0
         LIMIT 1",
    )
    .bind(mid)
    .bind(mailbox_id)
    .bind(address)
    .fetch_optional(db)
    .await?;
    Ok(row.map(|r| r.0))
}

/// Records a report received at `mailbox_id` (or at the bounce address, `None`). Idempotent per report:
/// its own Message-ID or, without one, `source_ref` (the blob key of the report). Returns how many
/// addresses were added to the suppression list.
pub async fn record(db: &Db, mailbox_id: Option<&str>, source_ref: &str, report: &Report) -> anyhow::Result<usize> {
    let now = util::now();
    let source_ref = report.report_id.as_deref().map(|m| format!("mid:{m}")).unwrap_or_else(|| source_ref.to_string());
    let source_ref = source_ref.as_str();
    let mut suppressed = 0;
    for e in &report.entries {
        let sender = verify(db, mailbox_id, report.original_message_id.as_deref(), &e.address).await?;
        let verified = sender.is_some();
        let sender = sender.or_else(|| report.original_from.clone());
        let inserted = sqlx::query(
            "INSERT INTO mail_reports (id, kind, address, sender, status, diagnostic, hard, verified, original_message_id, source_ref, received_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11) ON CONFLICT (source_ref, address, kind) DO NOTHING",
        )
        .bind(util::new_id("rpt"))
        .bind(report.kind.as_str())
        .bind(&e.address)
        .bind(&sender)
        .bind(&e.status)
        .bind(&e.diagnostic)
        .bind(e.hard)
        .bind(verified)
        .bind(&report.original_message_id)
        .bind(source_ref)
        .bind(now)
        .execute(db)
        .await?
        .rows_affected()
            > 0;
        if !inserted || !verified || !e.hard {
            continue;
        }
        // Never one of our own addresses: internal mail doesn't bounce through the Internet.
        let domain = util::domain_of(&e.address).unwrap_or_default();
        let ours: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM domains WHERE name = $1)").bind(&domain).fetch_one(db).await?;
        if ours {
            continue;
        }
        let detail = match (&e.status, &e.diagnostic) {
            (Some(s), Some(d)) => format!("{s} {d}"),
            (Some(s), None) => s.clone(),
            (None, Some(d)) => d.clone(),
            (None, None) => String::new(),
        };
        sqlx::query(
            "INSERT INTO suppressions (id, address, reason, detail, sender, hits, created_at, updated_at)
             VALUES ($1, $2, $3, $4, $5, 1, $6, $6)
             ON CONFLICT (address) DO UPDATE SET reason = excluded.reason, detail = excluded.detail, sender = excluded.sender,
                 hits = suppressions.hits + 1, updated_at = excluded.updated_at",
        )
        .bind(util::new_id("sup"))
        .bind(&e.address)
        .bind(report.kind.as_str())
        .bind(util::truncate_chars(&detail, 500))
        .bind(&sender)
        .bind(now)
        .execute(db)
        .await?;
        suppressed += 1;
        tracing::info!(address = e.address, kind = report.kind.as_str(), "address added to the suppression list");
    }
    Ok(suppressed)
}

/// Inbound worker hook: if `raw` is a report, records it. Never fails delivery (errors are logged).
pub async fn observe(db: &Db, mailbox_id: Option<&str>, source_ref: &str, raw: &[u8]) {
    if !looks_like_report(raw) {
        return;
    }
    let Some(report) = parse(raw) else { return };
    match record(db, mailbox_id, source_ref, &report).await {
        Ok(n) => tracing::info!(kind = report.kind.as_str(), entries = report.entries.len(), suppressed = n, "delivery report received"),
        Err(e) => tracing::warn!(error = %e, "could not record the delivery report"),
    }
}

/// Suppressed addresses among `addrs`, with the reason (`bounce` | `complaint`).
pub async fn suppressed(db: &Db, addrs: &[String]) -> anyhow::Result<Vec<(String, String)>> {
    if addrs.is_empty() {
        return Ok(Vec::new());
    }
    let lower: Vec<String> = addrs.iter().map(|a| util::normalize_address(a)).collect();
    Ok(sqlx::query_as("SELECT address, reason FROM suppressions WHERE address = ANY($1) ORDER BY address")
        .bind(&lower)
        .fetch_all(db)
        .await?)
}

/// The user-facing refusal for a suppressed recipient.
pub fn refusal(address: &str, reason: &str) -> String {
    let why = if reason == "complaint" { "its owner reported a previous message as spam" } else { "a previous message to it bounced" };
    format!(
        "{address} is on the organization's suppression list ({why}). If the address works again, \
         an administrator can remove it in Admin → Operations."
    )
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Suppression {
    pub id: String,
    pub address: String,
    pub reason: String,
    pub detail: Option<String>,
    pub sender: Option<String>,
    pub hits: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Suppression list, most recent first; `q` filters by address.
pub async fn list(db: &Db, q: Option<&str>, limit: i64) -> anyhow::Result<(Vec<Suppression>, i64)> {
    let needle = q.map(str::trim).filter(|q| !q.is_empty()).map(str::to_lowercase);
    let rows = sqlx::query_as::<_, Suppression>(
        "SELECT id, address, reason, detail, sender, hits, created_at, updated_at FROM suppressions
         WHERE $1::text IS NULL OR strpos(lower(address COLLATE \"C\"), $1) > 0 ORDER BY updated_at DESC, id LIMIT $2",
    )
    .bind(&needle)
    .bind(limit)
    .fetch_all(db)
    .await?;
    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM suppressions").fetch_one(db).await?;
    Ok((rows, total))
}

pub async fn remove(db: &Db, id: &str) -> anyhow::Result<bool> {
    Ok(sqlx::query("DELETE FROM suppressions WHERE id = $1").bind(id).execute(db).await?.rows_affected() > 0)
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct ReportRow {
    pub id: String,
    pub kind: String,
    pub address: String,
    pub sender: Option<String>,
    pub status: Option<String>,
    pub diagnostic: Option<String>,
    pub hard: bool,
    pub verified: bool,
    pub received_at: i64,
}

/// Most recent reports (bounces and complaints).
pub async fn recent_reports(db: &Db, limit: i64) -> anyhow::Result<Vec<ReportRow>> {
    Ok(sqlx::query_as::<_, ReportRow>(
        "SELECT id, kind, address, sender, status, diagnostic, hard, verified, received_at FROM mail_reports
         ORDER BY received_at DESC, id LIMIT $1",
    )
    .bind(limit)
    .fetch_all(db)
    .await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const DSN: &str = "From: Mail Delivery System <MAILER-DAEMON@mx.remote.test>\r\nTo: ana@ours.test\r\nSubject: Undeliverable\r\n\
MIME-Version: 1.0\r\nContent-Type: multipart/report; report-type=delivery-status; boundary=\"b1\"\r\n\r\n\
--b1\r\nContent-Type: text/plain\r\n\r\nSorry.\r\n\
--b1\r\nContent-Type: message/delivery-status\r\n\r\nReporting-MTA: dns; mx.remote.test\r\n\r\n\
Final-Recipient: rfc822; Nobody@Remote.test\r\nAction: failed\r\nStatus: 5.1.1\r\nDiagnostic-Code: smtp; 550 5.1.1 User\r\n unknown\r\n\r\n\
Final-Recipient: rfc822; full@remote.test\r\nAction: failed\r\nStatus: 5.2.2\r\n\r\n\
Final-Recipient: rfc822; later@remote.test\r\nAction: delayed\r\nStatus: 4.4.7\r\n\
--b1\r\nContent-Type: text/rfc822-headers\r\n\r\nFrom: ana@ours.test\r\nTo: nobody@remote.test\r\nMessage-ID: <m1@ours.test>\r\nSubject: Hi\r\n\r\n\
--b1--\r\n";

    pub const ARF: &str = "From: fbl@isp.test\r\nTo: rustmail-bounces@ours.test\r\nSubject: Complaint\r\nMIME-Version: 1.0\r\n\
Content-Type: multipart/report; report-type=feedback-report; boundary=\"b2\"\r\n\r\n\
--b2\r\nContent-Type: text/plain\r\n\r\nA complaint.\r\n\
--b2\r\nContent-Type: message/feedback-report\r\n\r\nFeedback-Type: abuse\r\nUser-Agent: fbl/1.0\r\nVersion: 1\r\nOriginal-Rcpt-To: <angry@isp.test>\r\n\r\n\
--b2\r\nContent-Type: message/rfc822\r\n\r\nFrom: ana@ours.test\r\nTo: angry@isp.test\r\nMessage-ID: <m2@ours.test>\r\nSubject: Offer\r\n\r\nbody\r\n\
--b2--\r\n";

    #[test]
    fn parses_dsn() {
        assert!(looks_like_report(DSN.as_bytes()));
        let r = parse(DSN.as_bytes()).unwrap();
        assert_eq!(r.kind, Kind::Bounce);
        assert_eq!(r.original_message_id.as_deref(), Some("m1@ours.test"));
        assert_eq!(r.original_from.as_deref(), Some("ana@ours.test"));
        assert_eq!(r.entries.len(), 2, "the delayed one isn't a failure");
        assert_eq!(r.entries[0].address, "nobody@remote.test");
        assert_eq!(r.entries[0].status.as_deref(), Some("5.1.1"));
        assert_eq!(r.entries[0].diagnostic.as_deref(), Some("550 5.1.1 User unknown"));
        assert!(r.entries[0].hard);
        assert!(!r.entries[1].hard, "mailbox full is temporary in practice");
    }

    #[test]
    fn parses_arf() {
        let r = parse(ARF.as_bytes()).unwrap();
        assert_eq!(r.kind, Kind::Complaint);
        assert_eq!(r.entries, vec![Entry { address: "angry@isp.test".into(), status: Some("abuse".into()), diagnostic: None, hard: true }]);
        assert_eq!(r.original_message_id.as_deref(), Some("m2@ours.test"));
        // Without Original-Rcpt-To the original's To is used.
        let no_rcpt = ARF.replace("Original-Rcpt-To: <angry@isp.test>\r\n", "");
        assert_eq!(parse(no_rcpt.as_bytes()).unwrap().entries[0].address, "angry@isp.test");
    }

    #[test]
    fn ignores_other_mail() {
        assert!(parse(b"From: a@b.test\r\nSubject: hi\r\n\r\nhello").is_none());
        let our_own = crate::direct_send::dsn::build(&crate::direct_send::dsn::Notice {
            kind: crate::direct_send::dsn::Kind::Delayed,
            hostname: "mx.ours.test",
            to: "ana@ours.test",
            recipients: &[crate::direct_send::Recipient {
                address: "x@remote.test".into(),
                status: "pending".into(),
                code: Some(451),
                message: Some("later".into()),
            }],
            original: b"From: ana@ours.test\r\nMessage-ID: <m3@ours.test>\r\n\r\n",
            queued_at: 0,
            last_mx: None,
        });
        assert!(parse(&our_own).is_none(), "a delay notice isn't a failure");
        assert!(is_hard("5.1.1") && is_hard("5.1.10") && !is_hard("5.7.1") && !is_hard("5.1.7"));
    }
}
