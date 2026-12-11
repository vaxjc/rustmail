//! Compose: server-side drafts, sending with "Undo" and scheduled sending.
//!
//! A delayed send is a draft in `scheduled` state with a `scheduled_send` job in the queue,
//! due at `send_at`. Undo = cancel that job (if no worker has claimed it yet)
//! and return the draft to `draft`. When it's due, the worker sends the draft and deletes it.

use crate::{
    db::Db,
    ingest::Ingestor,
    queue::Queue,
    send::{self, SendError, SendRequest},
    users::User,
};
use serde::{Deserialize, Serialize};

pub const SCHEDULED_JOB: &str = "scheduled_send";
/// Delays allowed for "Undo send".
pub const UNDO_CHOICES: [i64; 5] = [0, 5, 10, 20, 30];
pub const DEFAULT_UNDO_SECONDS: i64 = 5;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduledJob {
    pub draft_id: String,
}

/// `drafts` row as is.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct DraftRow {
    pub id: String,
    pub user_id: String,
    pub from_addr: Option<String>,
    pub to_addrs: String,
    pub cc_addrs: String,
    pub bcc_addrs: String,
    pub subject: String,
    pub text_body: String,
    pub html_body: Option<String>,
    pub reply_to_message_id: Option<String>,
    pub thread_id: Option<String>,
    pub attachments: String,
    pub status: String,
    pub schedule_kind: Option<String>,
    pub send_at: Option<i64>,
    pub job_id: Option<String>,
    pub last_error: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

pub const DRAFT_COLUMNS: &str = "id, user_id, from_addr, to_addrs, cc_addrs, bcc_addrs, subject, text_body, html_body, reply_to_message_id, \
     thread_id, attachments, status, schedule_kind, send_at, job_id, last_error, created_at, updated_at";

pub fn json_list(s: &str) -> Vec<String> {
    serde_json::from_str(s).unwrap_or_default()
}

impl DraftRow {
    pub fn to_request(&self) -> SendRequest {
        SendRequest {
            to: json_list(&self.to_addrs),
            cc: json_list(&self.cc_addrs),
            bcc: json_list(&self.bcc_addrs),
            subject: self.subject.clone(),
            text: self.text_body.clone(),
            html: self.html_body.clone(),
            reply_to_message_id: self.reply_to_message_id.clone(),
            from: self.from_addr.clone(),
            attachments: json_list(&self.attachments),
            max_bytes: None,
        }
    }
}

pub async fn load_draft(db: &Db, user_id: &str, id: &str) -> anyhow::Result<Option<DraftRow>> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {DRAFT_COLUMNS} FROM drafts WHERE id = $1 AND user_id = $2")))
        .bind(id)
        .bind(user_id)
        .fetch_optional(db)
        .await?)
}

/// User's undo delay (5 s by default).
pub async fn undo_seconds(db: &Db, user_id: &str) -> anyhow::Result<i64> {
    let v: Option<i64> =
        sqlx::query_scalar("SELECT undo_seconds FROM compose_prefs WHERE user_id = $1").bind(user_id).fetch_optional(db).await?;
    Ok(v.unwrap_or(DEFAULT_UNDO_SECONDS))
}

/// Deletes the draft and its attachments' metadata (they're already inside the sent MIME).
pub async fn delete_draft(db: &Db, d: &DraftRow) -> anyhow::Result<()> {
    let mut tx = db.begin().await?;
    for up in json_list(&d.attachments) {
        sqlx::query("DELETE FROM compose_uploads WHERE id = $1 AND user_id = $2").bind(&up).bind(&d.user_id).execute(&mut *tx).await?;
    }
    sqlx::query("DELETE FROM drafts WHERE id = $1").bind(&d.id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn user_by_id(db: &Db, id: &str) -> anyhow::Result<Option<User>> {
    Ok(sqlx::query_as("SELECT id, email, name, is_admin, mailbox_id FROM users WHERE id = $1 AND disabled = FALSE")
        .bind(id)
        .fetch_optional(db)
        .await?)
}

/// Sends a draft right away (no delay) and deletes it. Used by the API (delay 0) and the worker.
pub async fn send_draft_now(
    ing: &Ingestor,
    queue: &Queue,
    user: &User,
    d: &DraftRow,
    max_bytes: Option<usize>,
) -> Result<send::SendResult, SendError> {
    let mut req = d.to_request();
    req.max_bytes = max_bytes;
    // With security options (expiry, password-protected copy) `crate::protected` sends it.
    let r = crate::protected::send_draft(ing, queue, user, &d.id, req).await?;
    delete_draft(&ing.db, d).await?;
    Ok(r)
}

/// `scheduled_send` job: if the draft is still scheduled with this job, it's sent.
/// A validation error (e.g. a recipient that no longer exists) returns the message to Drafts
/// with the reason; a temporary error is retried with the queue's backoff.
pub async fn run_scheduled(ing: &Ingestor, queue: &Queue, job_id: &str, p: &ScheduledJob) -> anyhow::Result<()> {
    let row: Option<DraftRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {DRAFT_COLUMNS} FROM drafts WHERE id = $1 AND status = 'scheduled' AND job_id = $2"
    )))
    .bind(&p.draft_id)
    .bind(job_id)
    .fetch_optional(&ing.db)
    .await?;
    // Cancelled, edited or already sent: nothing to do.
    let Some(d) = row else { return Ok(()) };
    let Some(user) = user_by_id(&ing.db, &d.user_id).await? else {
        return back_to_drafts(ing, &d, None, "The account is disabled").await;
    };
    match send_draft_now(ing, queue, &user, &d, None).await {
        Ok(r) => {
            tracing::info!(draft = d.id, message = r.message_id, "scheduled send completed");
            Ok(())
        }
        Err(SendError::Invalid(msg) | SendError::RateLimited { msg, .. }) => back_to_drafts(ing, &d, Some(&user.mailbox_id), &msg).await,
        Err(SendError::Internal(e)) => Err(e),
    }
}

async fn back_to_drafts(ing: &Ingestor, d: &DraftRow, mailbox_id: Option<&str>, msg: &str) -> anyhow::Result<()> {
    tracing::warn!(draft = d.id, error = msg, "scheduled send failed: back to Drafts");
    sqlx::query(
        "UPDATE drafts SET status = 'draft', schedule_kind = NULL, send_at = NULL, job_id = NULL, last_error = $1, updated_at = $2 WHERE id = $3",
    )
    .bind(format!("Couldn't send: {msg}"))
    .bind(crate::util::now())
    .bind(&d.id)
    .execute(&ing.db)
    .await?;
    if let Some(m) = mailbox_id {
        ing.events.mail(m);
    }
    Ok(())
}

/// HTML edited in Compose (drafts, signatures, templates): the same sanitization as mail,
/// but it keeps the `data-rustmail-*` markers the editor uses to locate the signature and the quote.
/// On send it's sanitized again with `sanitize::clean_email_html`, which removes them. Old
/// `data-orbita-*` markers (drafts saved before it was called RustMail) are converted to the new ones.
pub fn clean_compose_html(html: &str) -> String {
    let html = html.replace("data-orbita-signature", "data-rustmail-signature").replace("data-orbita-quote", "data-rustmail-quote");
    use std::sync::OnceLock;
    static B: OnceLock<ammonia::Builder<'static>> = OnceLock::new();
    B.get_or_init(|| {
        let mut b = ammonia::Builder::default();
        b.add_generic_attributes([
            "style",
            "align",
            "valign",
            "bgcolor",
            "width",
            "height",
            "border",
            "cellpadding",
            "cellspacing",
            "color",
            "dir",
        ]);
        b.add_generic_attribute_prefixes(["data-rustmail-"]);
        b.add_tags(["font", "center"]);
        b.add_tag_attributes("font", ["face", "size", "color"]);
        b.set_tag_attribute_value("a", "target", "_blank");
        b.url_schemes(["http", "https", "mailto", "tel", "cid"].into_iter().collect());
        b
    })
    .clean(&html)
    .to_string()
}

/// Plain-text from HTML: for signatures and templates when the text version doesn't arrive.
pub fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    let mut tag = String::new();
    for ch in html.chars() {
        match (in_tag, ch) {
            (false, '<') => {
                in_tag = true;
                tag.clear();
            }
            (true, '>') => {
                in_tag = false;
                let name =
                    tag.trim_start_matches('/').split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("").to_ascii_lowercase();
                if matches!(name.as_str(), "br" | "p" | "div" | "li" | "tr" | "h1" | "h2" | "h3" | "blockquote") && !out.ends_with('\n') {
                    out.push('\n');
                }
            }
            (true, c) => tag.push(c),
            (false, c) => out.push(c),
        }
    }
    let out = out
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compose_html_keeps_markers_only() {
        let out = clean_compose_html(r#"<div data-rustmail-signature="1" onclick="x()" data-evil="1">Ana<script>alert(1)</script></div>"#);
        assert_eq!(out, r#"<div data-rustmail-signature="1">Ana</div>"#);
        let old = clean_compose_html(r#"<div data-orbita-quote="1">cita</div>"#);
        assert_eq!(old, r#"<div data-rustmail-quote="1">cita</div>"#);
    }

    #[test]
    fn html_text() {
        assert_eq!(
            html_to_text("<div><b>Ana</b> Ruiz</div><div>Ventas &amp; soporte<br>Tel. 555</div>"),
            "Ana Ruiz\nVentas & soporte\nTel. 555"
        );
    }
}
