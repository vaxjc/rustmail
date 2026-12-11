//! `rustmail-cli mail …`

use crate::{
    Ctx,
    cli::MailCmd,
    error::{Result, other, usage},
    input, out, when,
};
use serde_json::{Value, json};

pub async fn run(ctx: &Ctx, cmd: MailCmd) -> Result<()> {
    match cmd {
        MailCmd::List { folder, query, limit } => {
            let api = ctx.api()?;
            let mut q = vec![("folder", folder.clone())];
            if let Some(s) = query.filter(|s| !s.trim().is_empty()) {
                q.push(("q", s));
            }
            if let Some(n) = limit {
                q.push(("limit", n.to_string()));
            }
            let v = api.get("/mail/threads", &q).await?;
            ctx.show(&v, |v| list(v, &folder));
        }
        MailCmd::Read { thread_id } => {
            let api = ctx.api()?;
            let v = api.get(&format!("/mail/threads/{}", seg(&thread_id)?), &[]).await?;
            ctx.show(&v, read);
        }
        MailCmd::Send { to, cc, bcc, subject, text, file, html, from, attach, reply_to, no_signature, at, draft } => {
            let clean = |v: Vec<String>| -> Vec<String> { v.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect() };
            let (to, cc, bcc) = (clean(to), clean(cc), clean(bcc));
            if to.is_empty() {
                return Err(usage("Specify at least one recipient with --to"));
            }
            let html = match html {
                Some(p) => Some(std::fs::read_to_string(&p).map_err(|e| other(format!("Could not read {}: {e}", p.display())))?),
                None => None,
            };
            let body = match (text, file) {
                (Some(t), _) => t,
                (None, Some(p)) if p.as_os_str() == "-" => input::read_all_stdin()?,
                (None, Some(p)) => std::fs::read_to_string(&p).map_err(|e| other(format!("Could not read {}: {e}", p.display())))?,
                (None, None) if html.is_some() => out::html_to_text(html.as_deref().unwrap_or_default()),
                (None, None) if !input::stdin_is_tty() => input::read_all_stdin()?,
                (None, None) => {
                    return Err(usage("The message body is missing: use --text, --file, --html or pipe it through standard input"));
                }
            };
            let send_at = match at.as_deref() {
                Some(w) => Some(when(w)?),
                None => None,
            };
            let api = ctx.api()?;
            let mut b = json!({"to": to, "cc": cc, "bcc": bcc, "subject": subject, "text": body});
            if let Some(f) = from.filter(|f| !f.trim().is_empty()) {
                b["from"] = json!(f.trim());
            }
            if let Some(h) = html {
                b["html"] = json!(h);
            }
            if let Some(r) = reply_to {
                b["reply_to_message_id"] = json!(seg(&r)?);
            }
            if !no_signature {
                add_signature(&api, &mut b).await?;
            }
            let mut ids = Vec::new();
            for p in &attach {
                ids.push(upload(&api, p).await?);
            }
            b["attachments"] = json!(ids);
            if draft || send_at.is_some() {
                let d = api.post("/mail/drafts", b).await?;
                let id = d["draft"]["id"].as_str().unwrap_or_default().to_string();
                if let Some(t) = send_at {
                    let v = match api.post(&format!("/mail/drafts/{}/send", seg(&id)?), json!({"send_at": t})).await {
                        Ok(v) => v,
                        Err(e) => {
                            // Don't leave an orphan draft if it couldn't be scheduled.
                            let _ = api.delete(&format!("/mail/drafts/{}", seg(&id)?)).await;
                            return Err(e);
                        }
                    };
                    ctx.show(&v, |v| {
                        println!(
                            "Scheduled for {}. Id: {} (cancel it with `rustmail-cli mail cancel {}`)",
                            out::long_date(out::i(v, "send_at")),
                            id,
                            id
                        )
                    });
                } else {
                    ctx.show(&d, |_| println!("Saved to Drafts. Id: {id}"));
                }
            } else {
                let v = api.post("/mail/send", b).await?;
                ctx.show(&v, |v| {
                    println!("Sent. Conversation: {}", out::s(v, "thread_id"));
                    let ext = out::i(v, "external");
                    if ext > 0 {
                        println!("{ext} external recipient(s) in the send queue.");
                    }
                });
            }
        }
        MailCmd::Drafts { limit } => {
            let api = ctx.api()?;
            let mut q = vec![("status", "draft".to_string())];
            if let Some(n) = limit {
                q.push(("limit", n.to_string()));
            }
            let v = api.get("/mail/drafts", &q).await?;
            ctx.show(&v, |v| drafts(v, false));
        }
        MailCmd::Scheduled { limit } => {
            let api = ctx.api()?;
            let mut q = vec![("status", "scheduled".to_string())];
            if let Some(n) = limit {
                q.push(("limit", n.to_string()));
            }
            let v = api.get("/mail/drafts", &q).await?;
            ctx.show(&v, |v| drafts(v, true));
        }
        MailCmd::SendDraft { id, at } => {
            let body = match at.as_deref() {
                Some(w) => json!({"send_at": when(w)?}),
                None => json!({"delay_seconds": 0}),
            };
            let api = ctx.api()?;
            let v = api.post(&format!("/mail/drafts/{}/send", seg(&id)?), body).await?;
            ctx.show(&v, |v| {
                if out::s(v, "status") == "scheduled" {
                    println!("Scheduled for {}.", out::long_date(out::i(v, "send_at")));
                } else {
                    println!("Sent. Conversation: {}", out::s(v, "thread_id"));
                }
            });
        }
        MailCmd::Cancel { id } => {
            let api = ctx.api()?;
            let v = api.post(&format!("/mail/drafts/{}/cancel", seg(&id)?), json!({})).await?;
            ctx.show(&v, |_| println!("Send canceled; the message is in Drafts."));
        }
        MailCmd::DeleteDraft { id } => {
            let api = ctx.api()?;
            let v = api.delete(&format!("/mail/drafts/{}", seg(&id)?)).await?;
            ctx.show(&v, |_| println!("Draft deleted."));
        }
        MailCmd::Identities => {
            let api = ctx.api()?;
            let v = api.get("/mail/identities", &[]).await?;
            ctx.show(&v, |v| {
                let rows: Vec<Vec<String>> = out::arr(v, "identities")
                    .iter()
                    .map(|i| {
                        vec![
                            out::s(i, "email").to_string(),
                            out::s(i, "name").to_string(),
                            if out::b(i, "primary") { "primary".into() } else { "alias".into() },
                        ]
                    })
                    .collect();
                out::table(&["ADDRESS", "NAME", "TYPE"], &rows, Some(1));
            });
        }
        MailCmd::Counts => {
            let api = ctx.api()?;
            let v = api.get("/mail/counts", &[]).await?;
            ctx.show(&v, |v| {
                out::table(
                    &["FOLDER", "UNREAD"],
                    &[
                        vec!["Inbox".into(), out::i(v, "inbox_unread").to_string()],
                        vec!["  Primary".into(), out::i(v, "primary_unread").to_string()],
                        vec!["  Promotions".into(), out::i(v, "promotions_unread").to_string()],
                        vec!["  Notifications".into(), out::i(v, "notifications_unread").to_string()],
                        vec!["Spam".into(), out::i(v, "spam_unread").to_string()],
                    ],
                    None,
                );
            });
        }
    }
    Ok(())
}

/// "+2h", "+30m" (from now) or a date (see `when::parse_datetime`).
fn when(raw: &str) -> Result<i64> {
    match raw.trim().strip_prefix('+') {
        Some(d) => Ok(chrono::Utc::now().timestamp() + when::parse_duration(d)?),
        None => when::parse_datetime(raw),
    }
}

/// Uploads a file as an attachment and returns its id.
async fn upload(api: &crate::client::Api, p: &std::path::Path) -> Result<String> {
    use base64::Engine;
    let data = std::fs::read(p).map_err(|e| other(format!("Could not read {}: {e}", p.display())))?;
    let filename = p.file_name().and_then(|n| n.to_str()).unwrap_or("attachment").to_string();
    let v =
        api.post("/mail/uploads", json!({"filename": filename, "data": base64::engine::general_purpose::STANDARD.encode(data)})).await?;
    v["uploads"][0]["id"].as_str().map(str::to_string).ok_or_else(|| other(format!("The server didn't accept {filename}")))
}

/// Adds the default signature (the reply one if it's a reply), as the web app does.
async fn add_signature(api: &crate::client::Api, b: &mut Value) -> Result<()> {
    let sigs = api.get("/mail/signatures", &[]).await?;
    let key = if b.get("reply_to_message_id").is_some() { "default_signature_reply" } else { "default_signature_new" };
    let Some(id) = sigs[key].as_str() else { return Ok(()) };
    let Some(sig) = out::arr(&sigs, "signatures").iter().find(|x| x["id"] == id) else { return Ok(()) };
    let text = b["text"].as_str().unwrap_or("").to_string();
    let sig_text = out::s(sig, "text");
    if !sig_text.is_empty() {
        b["text"] = json!(format!("{text}\n\n-- \n{sig_text}"));
    }
    let sig_html = out::s(sig, "html");
    if !sig_html.is_empty() {
        let body = match b["html"].as_str() {
            Some(h) => h.to_string(),
            None => format!("<div>{}</div>", text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('\n', "<br>")),
        };
        b["html"] = json!(format!("{body}<br><div data-rustmail-signature=\"1\">-- <br>{sig_html}</div>"));
    }
    Ok(())
}

fn drafts(v: &Value, scheduled: bool) {
    let list = out::arr(v, "drafts");
    if list.is_empty() {
        println!("{}", if scheduled { "No scheduled sends." } else { "No drafts." });
        return;
    }
    let rows: Vec<Vec<String>> = list
        .iter()
        .map(|d| {
            let to = out::arr(d, "to").iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ");
            let when = if scheduled { out::long_date(out::i(d, "send_at")) } else { out::short_date(out::i(d, "updated_at")) };
            let subject = d.get("subject").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("(no subject)").to_string();
            vec![out::s(d, "id").to_string(), when, out::truncate(&to, 28), subject]
        })
        .collect();
    out::table(&["ID", if scheduled { "SENDS AT" } else { "EDITED" }, "TO", "SUBJECT"], &rows, Some(3));
}

/// An id as a path segment: no slashes or odd characters.
pub fn seg(id: &str) -> Result<String> {
    let id = id.trim();
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '@')) || id.contains("..") {
        return Err(usage(format!("Invalid identifier: \"{id}\"")));
    }
    Ok(id.to_string())
}

fn list(v: &Value, folder: &str) {
    let threads = out::arr(v, "threads");
    if threads.is_empty() {
        println!("No conversations in \"{folder}\".");
        return;
    }
    let rows: Vec<Vec<String>> = threads
        .iter()
        .map(|t| {
            let mut flags = String::new();
            flags.push(if out::b(t, "unread") { '●' } else { ' ' });
            flags.push(if out::b(t, "starred") { '★' } else { ' ' });
            flags.push(if out::b(t, "has_attachments") { '+' } else { ' ' });
            let from = out::arr(t, "participants").last().map(out::person_short).unwrap_or_default();
            let mut subject = t.get("subject").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("(no subject)").to_string();
            let n = out::i(t, "message_count");
            if n > 1 {
                subject = format!("{subject} ({n})");
            }
            vec![out::s(t, "id").to_string(), flags, out::short_date(out::i(t, "last_message_at")), out::truncate(&from, 24), subject]
        })
        .collect();
    out::table(&["ID", "   ", "DATE", "FROM", "SUBJECT"], &rows, Some(4));
    if v.get("next_cursor").is_some_and(|c| !c.is_null()) {
        println!("… there are more; use --limit or --query to narrow it down.");
    }
}

fn read(v: &Value) {
    let t = &v["thread"];
    let subject = t.get("subject").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("(no subject)");
    println!("{subject}");
    let labels: Vec<&str> = out::arr(t, "labels").iter().filter_map(Value::as_str).collect();
    if !labels.is_empty() {
        println!("Labels: {}", labels.join(", "));
    }
    for m in out::arr(v, "messages") {
        println!("\n{}", "─".repeat(out::term_width().min(80)));
        println!("From:   {}", out::person(&m["from"]));
        let list = |k: &str| out::arr(m, k).iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ");
        println!("To:     {}", list("to"));
        let cc = list("cc");
        if !cc.is_empty() {
            println!("Cc:     {cc}");
        }
        let when = m.get("sent_at").and_then(Value::as_i64).unwrap_or_else(|| out::i(m, "received_at"));
        println!("Date:   {}", out::long_date(when));
        println!("Id:     {}  ({})", out::s(m, "id"), out::s(m, "folder"));
        for a in out::arr(m, "attachments") {
            println!(
                "Attachment: {} ({}, {})",
                a.get("filename").and_then(Value::as_str).unwrap_or("(no name)"),
                out::s(a, "content_type"),
                out::human_size(out::i(a, "size"))
            );
        }
        println!();
        match (m.get("text_body").and_then(Value::as_str), m.get("html_body").and_then(Value::as_str)) {
            (Some(t), _) if !t.trim().is_empty() => println!("{}", t.trim_end()),
            (_, Some(h)) => println!("{}", out::html_to_text(h)),
            _ => println!("(message without text)"),
        }
    }
}
