use super::{ApiError, ApiResult, AppState, CurrentUser, bad, not_found, ok};
use crate::{
    search,
    send::{self, SendRequest},
    util,
};
use axum::{
    Json,
    body::Body,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::Response,
};
use mail_parser::{MessageParser, MimeHeaders};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{Postgres, QueryBuilder, Row};
use std::collections::HashMap;

const FOLDERS: &[&str] = &["inbox", "starred", "sent", "archive", "spam", "trash", "all", "snoozed", "important"];

#[derive(Deserialize)]
pub struct ListParams {
    folder: Option<String>,
    category: Option<String>,
    label: Option<String>,
    q: Option<String>,
    cursor: Option<i64>,
    limit: Option<i64>,
    /// Inbox only: important_first | unread_first | starred_first.
    sort: Option<String>,
    /// `messages`: one item per message (conversation view turned off).
    view: Option<String>,
}

fn push_folder(qb: &mut QueryBuilder<Postgres>, folder: &str) {
    qb.push(match folder {
        "inbox" => " AND m.folder = 'inbox'",
        "starred" => " AND m.is_starred = TRUE AND m.folder NOT IN ('trash', 'spam')",
        "sent" => " AND m.folder = 'sent'",
        "archive" => " AND m.folder = 'archive'",
        "spam" => " AND m.folder = 'spam'",
        "trash" => " AND m.folder = 'trash'",
        "snoozed" => " AND m.folder = 'snoozed'",
        "important" => " AND t.important = TRUE AND m.folder NOT IN ('trash', 'spam')",
        _ => " AND m.folder NOT IN ('trash', 'spam')",
    });
}

pub async fn list_threads(State(st): State<AppState>, CurrentUser(u): CurrentUser, Query(p): Query<ListParams>) -> ApiResult<Json<Value>> {
    let q = p.q.unwrap_or_default();
    let s = search::parse(&q);
    // As in typical webmail: search looks at all mail except spam and trash, unless `in:`.
    let folder = s.folder.clone().or_else(|| (!s.is_empty()).then(|| "all".into())).or(p.folder).unwrap_or_else(|| "inbox".into());
    if !FOLDERS.contains(&folder.as_str()) {
        return Err(bad("Unknown folder"));
    }
    let limit = p.limit.unwrap_or(50).clamp(1, 100);
    let offset = p.cursor.unwrap_or(0).max(0);

    // Conversation view turned off: one item per message.
    let per_message = p.view.as_deref() == Some("messages");
    let head = if per_message {
        "SELECT t.id, m.subject AS subject, m.snippet AS snippet, 1::bigint AS message_count, m.id AS message_id,
                MAX(m.received_at) AS last_at, m.vault_meta AS vault_meta,"
    } else {
        // A conversation coming back from “Snoozed” goes to the top.
        "SELECT t.id, t.subject, t.snippet, t.message_count, NULL AS message_id,
                GREATEST(MAX(m.received_at), COALESCE(t.resurfaced_at, 0)) AS last_at,
                (SELECT v.vault_meta FROM messages v WHERE v.thread_id = t.id AND v.vault = TRUE ORDER BY v.received_at DESC LIMIT 1) AS vault_meta,"
    };
    let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(format!(
        "{head}
                t.important, t.muted, t.snoozed_until,
                SUM(CASE WHEN m.is_read = FALSE THEN 1 ELSE 0 END)::bigint AS unread,
                bool_or(m.is_starred) AS starred,
                bool_or(m.has_attachments) AS att,
                MAX(m.category) AS cat,
                string_agg(DISTINCT REPLACE(COALESCE(m.from_name, ''), ',', ' ') || chr(31) || m.from_addr, ',') AS senders
         FROM messages m JOIN threads t ON t.id = m.thread_id
         WHERE m.mailbox_id = "
    ));
    qb.push_bind(u.mailbox_id.clone());
    push_folder(&mut qb, &folder);
    if folder == "inbox" {
        match p.category.as_deref() {
            None | Some("") => {}
            Some("promotions") => {
                qb.push(" AND m.category = 'promotions'");
            }
            Some("notifications") => {
                qb.push(" AND m.category = 'notifications'");
            }
            Some("primary") => {
                // Primary excludes the other tabs; notifications stay here if the user turned that tab off.
                let notifications_tab = super::mailbox::load_prefs(&st, &u.id).await?.notifications_tab;
                qb.push(if notifications_tab {
                    " AND m.category NOT IN ('promotions', 'notifications')"
                } else {
                    " AND m.category <> 'promotions'"
                });
            }
            Some(_) => return Err(bad("Unknown category")),
        }
    }
    if let Some(label) = &p.label {
        qb.push(" AND m.thread_id IN (SELECT tl.thread_id FROM thread_labels tl JOIN labels l ON l.id = tl.label_id WHERE l.id = ")
            .push_bind(label.clone())
            .push(" AND l.user_id = ")
            .push_bind(u.id.clone())
            .push(")");
    }
    search::push_filters(&mut qb, &s, &u.id);
    qb.push(if per_message { " GROUP BY m.id, t.id" } else { " GROUP BY t.id" });
    // Inbox type (Inbox only, without search) and “Snoozed” order.
    let order = match (folder.as_str(), s.is_empty(), p.sort.as_deref()) {
        ("inbox", true, Some("important_first")) => " ORDER BY t.important DESC, last_at DESC",
        ("inbox", true, Some("unread_first")) => " ORDER BY (unread > 0) DESC, last_at DESC",
        ("inbox", true, Some("starred_first")) => " ORDER BY starred DESC, last_at DESC",
        ("snoozed", _, _) => " ORDER BY t.snoozed_until ASC, last_at DESC",
        _ => " ORDER BY last_at DESC",
    };
    qb.push(order).push(" LIMIT ").push_bind(limit + 1).push(" OFFSET ").push_bind(offset);

    let rows = qb.build().fetch_all(&st.db).await?;
    let has_more = rows.len() as i64 > limit;
    let rows = &rows[..rows.len().min(limit as usize)];
    let ids: Vec<String> = rows.iter().map(|r| r.get::<String, _>("id")).collect();
    let labels = thread_labels(&st, &ids).await?;

    let threads: Vec<Value> = rows
        .iter()
        .map(|r| {
            let id: String = r.get("id");
            let participants: Vec<Value> = r
                .get::<Option<String>, _>("senders")
                .unwrap_or_default()
                .split(',')
                .filter_map(|s| s.split_once('\u{1f}'))
                .map(|(n, e)| json!({"name": if n.is_empty() { None } else { Some(n) }, "email": e}))
                .collect();
            json!({
                "id": id,
                "subject": r.get::<Option<String>, _>("subject"),
                "snippet": r.get::<Option<String>, _>("snippet"),
                "participants": participants,
                "message_count": r.get::<i64, _>("message_count"),
                "unread": r.get::<i64, _>("unread") > 0,
                "starred": r.get::<bool, _>("starred"),
                "has_attachments": r.get::<bool, _>("att"),
                "last_message_at": r.get::<i64, _>("last_at"),
                "labels": labels.get(&id).cloned().unwrap_or_default(),
                "category": r.get::<String, _>("cat"),
                "important": r.get::<bool, _>("important"),
                "muted": r.get::<bool, _>("muted"),
                "snoozed_until": r.get::<Option<i64>, _>("snoozed_until"),
                "message_id": r.get::<Option<String>, _>("message_id"),
                // Vault: encrypted subject and snippet (the browser decrypts them).
                "vault_meta": r.get::<Option<String>, _>("vault_meta"),
            })
        })
        .collect();
    Ok(Json(json!({"threads": threads, "next_cursor": has_more.then_some(offset + limit)})))
}

async fn thread_labels(st: &AppState, ids: &[String]) -> ApiResult<HashMap<String, Vec<String>>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    if ids.is_empty() {
        return Ok(out);
    }
    let mut qb: QueryBuilder<Postgres> = QueryBuilder::new("SELECT thread_id, label_id FROM thread_labels WHERE thread_id IN (");
    let mut sep = qb.separated(", ");
    for id in ids {
        sep.push_bind(id.clone());
    }
    qb.push(")");
    for r in qb.build().fetch_all(&st.db).await? {
        out.entry(r.get("thread_id")).or_default().push(r.get("label_id"));
    }
    Ok(out)
}

/// Replaces each `src="cid:…"` in the already sanitized HTML with the URL that serves that part of the message.
fn rewrite_cid_srcs(html: &str, message_id: &str) -> String {
    if !html.contains("src=\"cid:") {
        return html.to_string();
    }
    let mut out = String::with_capacity(html.len() + 64);
    let mut rest = html;
    while let Some(p) = rest.find("src=\"cid:") {
        out.push_str(&rest[..p]);
        let v = &rest[p + 9..];
        let end = v.find('"').unwrap_or(v.len());
        let cid = crate::ingest::percent_decode(&v[..end]);
        let enc: String = cid
            .bytes()
            .map(|b| if b.is_ascii_alphanumeric() || b"-_.@".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
            .collect();
        out.push_str(&format!("src=\"/api/mail/messages/{message_id}/inline/{enc}"));
        rest = &v[end..];
    }
    out.push_str(rest);
    out
}

/// `GET /api/mail/messages/{id}/inline/{cid}`: embedded image (`Content-ID`) of a message in my mailbox.
/// Only PNG, JPEG, GIF or WebP verified by their content; anything else, 404.
pub async fn inline_image(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((id, cid)): Path<(String, String)>,
) -> ApiResult<Response> {
    let row: Option<(String, bool)> = sqlx::query_as("SELECT blob_key, vault FROM messages WHERE id = $1 AND mailbox_id = $2")
        .bind(&id)
        .bind(&u.mailbox_id)
        .fetch_optional(&st.db)
        .await?;
    let (key, vault) = row.ok_or_else(|| not_found("Message not found"))?;
    if vault {
        return Err(not_found("Image not found"));
    }
    let raw = st.ing.blobs.get(&key).await?;
    let msg = MessageParser::default().parse(&raw).ok_or_else(|| not_found("Image not found"))?;
    let part = msg.parts.iter().find(|p| crate::ingest::part_cid(p) == Some(cid.as_str())).ok_or_else(|| not_found("Image not found"))?;
    let ct = match crate::sniff::sniff(part.contents()) {
        crate::sniff::Kind::Png => "image/png",
        crate::sniff::Kind::Jpeg => "image/jpeg",
        crate::sniff::Kind::Gif => "image/gif",
        crate::sniff::Kind::Webp => "image/webp",
        _ => return Err(not_found("Image not found")),
    };
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, ct)
        .header(header::CONTENT_DISPOSITION, "inline")
        .header(header::CACHE_CONTROL, "private, max-age=86400")
        .header("x-content-type-options", "nosniff")
        .header("content-security-policy", "default-src 'none'; sandbox")
        .body(Body::from(part.contents().to_vec()))
        .map_err(|e| ApiError::from(anyhow::Error::from(e)))
}

fn attachments_of(raw: &[u8]) -> Vec<Value> {
    let Some(msg) = MessageParser::default().parse(raw) else { return Vec::new() };
    let cids = msg.body_html(0).map(|h| crate::ingest::html_cids(&h)).unwrap_or_default();
    msg.attachments()
        .enumerate()
        .filter(|(_, part)| !crate::ingest::is_shown_inline(part, &cids))
        .map(|(i, part)| {
            let ct = part
                .content_type()
                .map(|c| format!("{}/{}", c.ctype(), c.subtype().unwrap_or("octet-stream")))
                .unwrap_or_else(|| "application/octet-stream".into());
            // Real type from the content vs. the declared one (see crate::sniff): the web app warns and asks for confirmation.
            let check = crate::sniff::check(part.contents(), &ct, part.attachment_name());
            json!({
                "index": i, "filename": part.attachment_name(), "content_type": ct, "size": part.contents().len(),
                "actual_type": check.actual, "type_mismatch": check.type_mismatch, "danger": check.danger, "warning": check.warning,
            })
        })
        .collect()
}

pub async fn get_thread(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let rows = sqlx::query(
        "SELECT id, thread_id, from_addr, from_name, to_addrs, cc_addrs, subject, sent_at, received_at, snippet, text_body, html_body,
                is_read, is_starred, folder, spf, dkim, dmarc, has_attachments, blob_key, reply_to, vault, vault_meta
         FROM messages WHERE thread_id = $1 AND mailbox_id = $2 ORDER BY received_at, seq",
    )
    .bind(&id)
    .bind(&u.mailbox_id)
    .fetch_all(&st.db)
    .await?;
    if rows.is_empty() {
        return Err(not_found("Conversation not found"));
    }
    let subject: Option<String> = sqlx::query_scalar("SELECT subject FROM threads WHERE id = $1").bind(&id).fetch_one(&st.db).await?;
    let labels = thread_labels(&st, std::slice::from_ref(&id)).await?.remove(&id).unwrap_or_default();

    // Privacy: images through the proxy, trackers removed and warnings about the sender.
    let render = super::privacy::Renderer::new(&st.db, &u).await?;
    let avatars = crate::avatars::Lookup::load(&st.db).await?;
    let mut messages = Vec::with_capacity(rows.len());
    for r in rows {
        let from_addr: String = r.get("from_addr");
        let (html_body, privacy) = match r.get::<Option<String>, _>("html_body") {
            Some(h) => {
                let (h, p) = render.html(&h, &from_addr, false);
                // Embedded images (`cid:`), e.g. those in a signature: RustMail serves them from the MIME.
                (Some(rewrite_cid_srcs(&h, r.get::<&str, _>("id"))), p)
            }
            None => (None, Value::Null),
        };
        let auth = crate::privacy::senders::MsgAuth {
            from: &from_addr,
            name: r.get::<Option<&str>, _>("from_name"),
            reply_to: r.get::<Option<&str>, _>("reply_to"),
            spf: r.get::<Option<&str>, _>("spf"),
            dkim: r.get::<Option<&str>, _>("dkim"),
            dmarc: r.get::<Option<&str>, _>("dmarc"),
        };
        let sender = render.sender(&st.db, r.get("id"), &auth, r.get("received_at")).await?;
        let split =
            |v: Option<String>| -> Vec<String> { v.unwrap_or_default().split(',').filter(|s| !s.is_empty()).map(str::to_string).collect() };
        let vault: bool = r.get("vault");
        // Sender photo only if they're a user in the organization and the message proves it (DMARC pass;
        // what's sent from here always passes): outside mail impersonating them doesn't show it.
        let from_avatar = if r.get::<Option<&str>, _>("dmarc") == Some("pass") || r.get::<&str, _>("folder") == "sent" {
            avatars.by_email(&from_addr)
        } else {
            None
        };
        let attachments = if r.get::<bool, _>("has_attachments") && !vault {
            match st.ing.blobs.get(&r.get::<String, _>("blob_key")).await {
                Ok(raw) => attachments_of(&raw),
                Err(e) => {
                    tracing::warn!(error = %e, "couldn't read the MIME for the attachments");
                    Vec::new()
                }
            }
        } else {
            Vec::new()
        };
        messages.push(json!({
            "id": r.get::<String, _>("id"),
            "thread_id": r.get::<String, _>("thread_id"),
            "from": {"name": r.get::<Option<String>, _>("from_name"), "email": r.get::<String, _>("from_addr"), "avatar_url": from_avatar},
            "to": split(r.get("to_addrs")),
            "cc": split(r.get("cc_addrs")),
            "subject": r.get::<Option<String>, _>("subject"),
            "sent_at": r.get::<Option<i64>, _>("sent_at"),
            "received_at": r.get::<i64, _>("received_at"),
            "snippet": r.get::<Option<String>, _>("snippet"),
            "text_body": r.get::<Option<String>, _>("text_body"),
            "html_body": html_body,
            "privacy": privacy,
            "sender": sender,
            "is_read": r.get::<bool, _>("is_read"),
            "is_starred": r.get::<bool, _>("is_starred"),
            "folder": r.get::<String, _>("folder"),
            "spf": r.get::<Option<String>, _>("spf"),
            "dkim": r.get::<Option<String>, _>("dkim"),
            "dmarc": r.get::<Option<String>, _>("dmarc"),
            "attachments": attachments,
            "vault": vault,
            "vault_meta": r.get::<Option<String>, _>("vault_meta"),
        }));
    }
    let state = super::mailbox::thread_state(&st, &id).await?;
    Ok(Json(json!({
        "thread": {"id": id, "subject": subject, "labels": labels, "important": state["important"], "muted": state["muted"], "snoozed_until": state["snoozed_until"]},
        "messages": messages
    })))
}

#[derive(Deserialize)]
pub struct ActionBody {
    thread_ids: Vec<String>,
    action: String,
    label_id: Option<String>,
}

pub async fn thread_actions(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<ActionBody>) -> ApiResult<Json<Value>> {
    if b.thread_ids.is_empty() {
        return Ok(ok());
    }
    if b.thread_ids.len() > 500 {
        return Err(bad("Too many conversations at once"));
    }
    // Only threads with messages in my mailbox: you can't touch someone else's, not even by guessing ids.
    let mut qb: QueryBuilder<Postgres> = QueryBuilder::new("SELECT DISTINCT thread_id FROM messages WHERE mailbox_id = ");
    qb.push_bind(u.mailbox_id.clone()).push(" AND thread_id IN (");
    let mut sep = qb.separated(", ");
    for id in &b.thread_ids {
        sep.push_bind(id.clone());
    }
    qb.push(")");
    let ids: Vec<String> = qb.build().fetch_all(&st.db).await?.iter().map(|r| r.get("thread_id")).collect();
    if ids.is_empty() {
        return Ok(ok());
    }

    let set_sql: &str = match b.action.as_str() {
        "read" => "UPDATE messages SET is_read = TRUE",
        "unread" => "UPDATE messages SET is_read = FALSE",
        "unstar" => "UPDATE messages SET is_starred = FALSE",
        "archive" => "UPDATE messages SET folder = 'archive'",
        "inbox" | "not_spam" => "UPDATE messages SET folder = CASE WHEN from_addr = $1 THEN 'sent' ELSE 'inbox' END",
        "trash" => "UPDATE messages SET folder = 'trash'",
        "spam" => "UPDATE messages SET folder = 'spam'",
        "star" | "delete_forever" | "add_label" | "remove_label" => "",
        _ => return Err(bad("Unknown action")),
    };

    let mut tx = st.db.begin().await?;
    for id in &ids {
        match b.action.as_str() {
            "star" => {
                // The last message in the conversation gets marked.
                sqlx::query("UPDATE messages SET is_starred = TRUE WHERE id = (SELECT id FROM messages WHERE thread_id = $1 AND mailbox_id = $2 ORDER BY received_at DESC LIMIT 1)")
                    .bind(id)
                    .bind(&u.mailbox_id)
                    .execute(&mut *tx)
                    .await?;
            }
            "delete_forever" => {
                sqlx::query("DELETE FROM messages WHERE thread_id = $1 AND mailbox_id = $2 AND folder IN ('trash', 'spam')")
                    .bind(id)
                    .bind(&u.mailbox_id)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("DELETE FROM threads WHERE id = $1 AND NOT EXISTS (SELECT 1 FROM messages WHERE thread_id = $2)")
                    .bind(id)
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("UPDATE threads SET message_count = (SELECT COUNT(*) FROM messages WHERE thread_id = $1) WHERE id = $1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
            }
            "add_label" | "remove_label" => {
                let label = b.label_id.as_deref().ok_or_else(|| bad("Missing label_id"))?;
                let mine: Option<String> = sqlx::query_scalar("SELECT id FROM labels WHERE id = $1 AND user_id = $2")
                    .bind(label)
                    .bind(&u.id)
                    .fetch_optional(&mut *tx)
                    .await?;
                if mine.is_none() {
                    return Err(not_found("Label not found"));
                }
                let sql = if b.action == "add_label" {
                    "INSERT INTO thread_labels (thread_id, label_id) VALUES ($1, $2) ON CONFLICT DO NOTHING"
                } else {
                    "DELETE FROM thread_labels WHERE thread_id = $1 AND label_id = $2"
                };
                sqlx::query(sql).bind(id).bind(label).execute(&mut *tx).await?;
            }
            "archive" => {
                sqlx::query("UPDATE messages SET folder = 'archive' WHERE thread_id = $1 AND mailbox_id = $2 AND folder = 'inbox'")
                    .bind(id)
                    .bind(&u.mailbox_id)
                    .execute(&mut *tx)
                    .await?;
            }
            "spam" => {
                // What I sent isn't spam.
                sqlx::query("UPDATE messages SET folder = 'spam' WHERE thread_id = $1 AND mailbox_id = $2 AND folder <> 'sent'")
                    .bind(id)
                    .bind(&u.mailbox_id)
                    .execute(&mut *tx)
                    .await?;
            }
            "inbox" | "not_spam" => {
                sqlx::query(sqlx::AssertSqlSafe(format!(
                    "{set_sql} WHERE thread_id = $2 AND mailbox_id = $3 AND folder IN ('archive', 'spam', 'trash')"
                )))
                .bind(&u.email)
                .bind(id)
                .bind(&u.mailbox_id)
                .execute(&mut *tx)
                .await?;
            }
            _ => {
                sqlx::query(sqlx::AssertSqlSafe(format!("{set_sql} WHERE thread_id = $1 AND mailbox_id = $2")))
                    .bind(id)
                    .bind(&u.mailbox_id)
                    .execute(&mut *tx)
                    .await?;
            }
        }
        sqlx::query("INSERT INTO changes (mailbox_id, entity, entity_id, op, at) VALUES ($1, 'thread', $2, 'updated', $3)")
            .bind(&u.mailbox_id)
            .bind(id)
            .bind(util::now())
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    st.events.mail(&u.mailbox_id);
    Ok(ok())
}

#[derive(Deserialize)]
pub struct PatchMessage {
    is_read: Option<bool>,
    is_starred: Option<bool>,
}

pub async fn patch_message(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Json(b): Json<PatchMessage>,
) -> ApiResult<Json<Value>> {
    let res = sqlx::query(
        "UPDATE messages SET is_read = COALESCE($1, is_read), is_starred = COALESCE($2, is_starred) WHERE id = $3 AND mailbox_id = $4",
    )
    .bind(b.is_read)
    .bind(b.is_starred)
    .bind(&id)
    .bind(&u.mailbox_id)
    .execute(&st.db)
    .await?;
    if res.rows_affected() == 0 {
        return Err(not_found("Message not found"));
    }
    st.events.mail(&u.mailbox_id);
    Ok(ok())
}

pub async fn attachment(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((id, index)): Path<(String, usize)>,
) -> ApiResult<Response> {
    let key: Option<String> = sqlx::query_scalar("SELECT blob_key FROM messages WHERE id = $1 AND mailbox_id = $2")
        .bind(&id)
        .bind(&u.mailbox_id)
        .fetch_optional(&st.db)
        .await?;
    let key = key.ok_or_else(|| not_found("Message not found"))?;
    let raw = st.ing.blobs.get(&key).await?;
    let msg = MessageParser::default().parse(&raw).ok_or_else(|| not_found("Attachment not found"))?;
    let part = msg.attachments().nth(index).ok_or_else(|| not_found("Attachment not found"))?;
    let ct = part
        .content_type()
        .map(|c| format!("{}/{}", c.ctype(), c.subtype().unwrap_or("octet-stream")))
        .unwrap_or_default()
        .to_ascii_lowercase();
    // Never serve as HTML/SVG/XML on our domain (it would run the sender's code), nor with the
    // declared type if the real content is something else: then it goes as a generic binary.
    let check = crate::sniff::check(part.contents(), &ct, part.attachment_name());
    let safe_ct = crate::sniff::safe_content_type(&ct, &check);
    let name = part.attachment_name().unwrap_or("attachment");
    let encoded: String = name
        .bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect();
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, safe_ct)
        .header(header::CONTENT_DISPOSITION, format!("attachment; filename*=UTF-8''{encoded}"))
        .header("content-security-policy", "sandbox")
        .body(Body::from(part.contents().to_vec()))
        .map_err(|e| ApiError::from(anyhow::Error::from(e)))
}

/// 400 if the data isn't valid (or exceeds the maximum recipients per message); 429 with `Retry-After` if
/// the organization's rate or daily quota is exceeded.
pub async fn send(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Json(mut b): Json<SendRequest>,
) -> Result<Json<Value>, super::RetryError> {
    b.max_bytes = Some(st.cfg.max_message_bytes);
    let r = send::send_message(&st.ing, &st.queue, &u, b).await.map_err(super::send_error)?;
    Ok(Json(serde_json::to_value(r).map_err(anyhow::Error::from)?))
}

pub async fn counts(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    // `primary_unread` follows the same rule as the Primary tab listing (see `list_threads`).
    let notifications_tab = super::mailbox::load_prefs(&st, &u.id).await?.notifications_tab;
    let r = sqlx::query(
        "SELECT
            COUNT(DISTINCT CASE WHEN folder = 'inbox' AND is_read = FALSE THEN thread_id END) AS inbox,
            COUNT(DISTINCT CASE WHEN folder = 'inbox' AND is_read = FALSE AND category <> 'promotions'
                                 AND ($2 = FALSE OR category <> 'notifications') THEN thread_id END) AS primary_u,
            COUNT(DISTINCT CASE WHEN folder = 'inbox' AND is_read = FALSE AND category = 'promotions' THEN thread_id END) AS promos,
            COUNT(DISTINCT CASE WHEN folder = 'inbox' AND is_read = FALSE AND category = 'notifications' THEN thread_id END) AS notifs,
            COUNT(DISTINCT CASE WHEN folder = 'spam' AND is_read = FALSE THEN thread_id END) AS spam
         FROM messages WHERE mailbox_id = $1",
    )
    .bind(&u.mailbox_id)
    .bind(notifications_tab)
    .fetch_one(&st.db)
    .await?;
    Ok(Json(json!({
        "inbox_unread": r.get::<i64, _>("inbox"),
        "primary_unread": r.get::<i64, _>("primary_u"),
        "promotions_unread": r.get::<i64, _>("promos"),
        "notifications_unread": r.get::<i64, _>("notifs"),
        "spam_unread": r.get::<i64, _>("spam"),
    })))
}
