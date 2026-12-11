//! Conversation threads.
//!
//! 1. By headers: `In-Reply-To` / `References` against messages in the same mailbox.
//! 2. If there are no useful headers (clients that drop them): same normalized subject, within a
//!    time window, and the sender already takes part in the thread.
//!
//! Security: headers are written by the sender. A message only joins a thread if its sender
//! already takes part in it; otherwise it starts a new one. That way nobody can sneak into someone else's conversation.

use sqlx::Postgres;

/// Window for grouping by subject when headers are missing.
pub const SUBJECT_WINDOW_SECS: i64 = 7 * 24 * 3600;
/// Maximum ids in a reply's `References`: root + the most recent ones.
pub const MAX_REFERENCES: usize = 30;

/// `<abc@x>` → `abc@x`. Empty or with spaces inside → `None`.
pub fn normalize_message_id(raw: &str) -> Option<String> {
    let id = raw.trim().trim_start_matches('<').trim_end_matches('>').trim();
    (!id.is_empty() && !id.contains(char::is_whitespace)).then(|| id.to_string())
}

/// Candidate "parent" ids, nearest to farthest, without duplicates.
pub fn lookup_ids(in_reply_to: &[String], references: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in in_reply_to.iter().chain(references.iter().rev()) {
        if let Some(id) = normalize_message_id(id) {
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }
    out.truncate(MAX_REFERENCES);
    out
}

/// `References` for a reply: the parent's chain + the parent; if long, root + latest.
pub fn reply_references(parent_refs: &[String], parent_id: Option<&str>) -> Vec<String> {
    let mut ids: Vec<String> = parent_refs.iter().filter_map(|r| normalize_message_id(r)).collect();
    if let Some(p) = parent_id.and_then(normalize_message_id) {
        if !ids.contains(&p) {
            ids.push(p);
        }
    }
    if ids.len() > MAX_REFERENCES {
        let tail = ids.split_off(ids.len() - (MAX_REFERENCES - 1));
        ids.truncate(1);
        ids.extend(tail);
    }
    ids
}

const REPLY_PREFIXES: &[&str] = &["re", "fw", "fwd", "rv", "res", "enc", "aw", "wg", "tr", "sv", "vs", "antw"];

/// Subject without reply/forward prefixes (in several languages), without repeated leading `[list tags]`
/// or extra spaces, lowercased. "RE: Fwd: [ventas] Hola " → "[ventas] hola".
pub fn subject_key(subject: &str) -> String {
    let mut s = subject.trim();
    loop {
        let before = s;
        if let Some((head, rest)) = s.split_once(':') {
            // "Re[2]:" and "Re(2):" count too.
            let word = head.trim().split(['[', '(']).next().unwrap_or("").to_ascii_lowercase();
            if REPLY_PREFIXES.contains(&word.as_str()) && head.len() <= 8 {
                s = rest.trim_start();
            }
        }
        if s == before {
            break;
        }
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

pub struct ThreadInput<'a> {
    pub mailbox_id: &'a str,
    pub in_reply_to: &'a [String],
    pub references: &'a [String],
    pub subject_key: &'a str,
    pub sender: &'a str,
    pub received_at: i64,
}

/// Returns the id of the existing thread the message belongs to, or `None` if it should start a new one.
pub async fn find_thread(tx: &mut sqlx::Transaction<'_, Postgres>, input: &ThreadInput<'_>) -> anyhow::Result<Option<String>> {
    let candidates = lookup_ids(input.in_reply_to, input.references);
    for id in &candidates {
        let thread: Option<String> =
            sqlx::query_scalar("SELECT thread_id FROM messages WHERE mailbox_id = $1 AND message_id = $2 ORDER BY received_at LIMIT 1")
                .bind(input.mailbox_id)
                .bind(id)
                .fetch_optional(&mut **tx)
                .await?;
        if let Some(thread) = thread {
            return Ok(is_participant(tx, &thread, input.sender).await?.then_some(thread));
        }
    }

    // No matching headers: try by subject, only if there is a non-empty subject.
    if input.subject_key.chars().filter(|c| c.is_alphanumeric()).count() < 3 {
        return Ok(None);
    }
    let thread: Option<String> = sqlx::query_scalar(
        "SELECT t.id FROM threads t
         JOIN thread_participants p ON p.thread_id = t.id AND p.address = $1
         WHERE t.mailbox_id = $2 AND t.subject_key = $3 AND t.last_message_at >= $4
         ORDER BY t.last_message_at DESC LIMIT 1",
    )
    .bind(input.sender)
    .bind(input.mailbox_id)
    .bind(input.subject_key)
    .bind(input.received_at - SUBJECT_WINDOW_SECS)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(thread)
}

async fn is_participant(tx: &mut sqlx::Transaction<'_, Postgres>, thread_id: &str, address: &str) -> anyhow::Result<bool> {
    if address.is_empty() {
        return Ok(false);
    }
    let found: Option<i64> = sqlx::query_scalar("SELECT 1::bigint FROM thread_participants WHERE thread_id = $1 AND address = $2")
        .bind(thread_id)
        .bind(address)
        .fetch_optional(&mut **tx)
        .await?;
    Ok(found.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_ids() {
        assert_eq!(normalize_message_id(" <a@b> ").as_deref(), Some("a@b"));
        assert_eq!(normalize_message_id("<>"), None);
        assert_eq!(normalize_message_id("<a b@c>"), None);
    }

    #[test]
    fn lookup_prefers_in_reply_to_then_latest_reference() {
        let ids = lookup_ids(&["p@x".into()], &["root@x".into(), "mid@x".into(), "p@x".into()]);
        assert_eq!(ids, vec!["p@x", "mid@x", "root@x"]);
    }

    #[test]
    fn reply_references_keep_root_and_tail() {
        let refs: Vec<String> = (0..40).map(|i| format!("m{i}@x")).collect();
        let out = reply_references(&refs, Some("<parent@x>"));
        assert_eq!(out.len(), MAX_REFERENCES);
        assert_eq!(out[0], "m0@x");
        assert_eq!(out.last().unwrap(), "parent@x");
    }

    #[test]
    fn subject_keys() {
        assert_eq!(subject_key("RE: Fwd:  Hola   mundo "), "hola mundo");
        assert_eq!(subject_key("RV: Re[2]: Presupuesto"), "presupuesto");
        assert_eq!(subject_key("AW: Angebot"), "angebot");
        assert_eq!(subject_key("Reunión: martes"), "reunión: martes");
        assert_eq!(subject_key("Re: Re: "), "");
    }
}
