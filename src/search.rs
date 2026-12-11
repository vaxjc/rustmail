//! Search with operators: `from:` `to:` `subject:` `is:unread|read|starred` `has:attachment`
//! `in:<folder>` `label:<name>` `after:` `before:` `"phrase"` `-exclude` and free text.
//!
//! Free text goes to the full-text index (`messages.search_vector`, a PostgreSQL tsvector with the
//! `rustmail_search` configuration: `simple` plus unaccent); operators are SQL predicates with bound
//! parameters. User input is never concatenated into the SQL.
//!
//! Chinese and Japanese don't put spaces between words, so the index stores each Han or kana
//! character as a word of its own and a search for 会议 becomes the phrase 会 <-> 议 (the characters
//! next to each other, in that order). See migrations/0007_cjk_search.sql.

use chrono::{NaiveDate, TimeZone, Utc};
use sqlx::{Postgres, QueryBuilder};

#[derive(Debug, Default, PartialEq)]
pub struct SearchQuery {
    pub terms: Vec<String>,
    pub excluded: Vec<String>,
    pub from: Vec<String>,
    pub to: Vec<String>,
    pub subject: Vec<String>,
    pub unread: Option<bool>,
    pub starred: bool,
    pub has_attachment: bool,
    pub folder: Option<String>,
    pub label: Option<String>,
    pub after: Option<i64>,
    pub before: Option<i64>,
}

impl SearchQuery {
    pub fn is_empty(&self) -> bool {
        *self == SearchQuery::default()
    }
}

/// Splits the query respecting quotes: `from:"ana ruiz" hola` → [`from:ana ruiz`, `hola`].
fn tokens(q: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in q.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                if !quoted && cur.is_empty() {
                    continue;
                }
            }
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn parse_date(s: &str) -> Option<i64> {
    let d = NaiveDate::parse_from_str(s, "%Y-%m-%d").or_else(|_| NaiveDate::parse_from_str(s, "%Y/%m/%d")).ok()?;
    Some(Utc.from_utc_datetime(&d.and_hms_opt(0, 0, 0)?).timestamp())
}

pub fn parse(q: &str) -> SearchQuery {
    let mut s = SearchQuery::default();
    for tok in tokens(q) {
        if let Some(neg) = tok.strip_prefix('-').filter(|t| !t.is_empty()) {
            s.excluded.push(neg.to_string());
            continue;
        }
        let Some((op, val)) = tok.split_once(':').filter(|(op, v)| !v.is_empty() && op.chars().all(|c| c.is_ascii_alphabetic())) else {
            s.terms.push(tok);
            continue;
        };
        let val = val.to_string();
        match op.to_ascii_lowercase().as_str() {
            "from" => s.from.push(val.to_lowercase()),
            "to" => s.to.push(val.to_lowercase()),
            "subject" => s.subject.push(val),
            "is" => match val.to_ascii_lowercase().as_str() {
                "unread" => s.unread = Some(true),
                "read" => s.unread = Some(false),
                "starred" => s.starred = true,
                _ => s.terms.push(tok),
            },
            "has" if val.eq_ignore_ascii_case("attachment") => s.has_attachment = true,
            "in" => s.folder = Some(val.to_ascii_lowercase()),
            "label" => s.label = Some(val),
            "after" => match parse_date(&val) {
                Some(t) => s.after = Some(t),
                None => s.terms.push(tok),
            },
            "before" => match parse_date(&val) {
                Some(t) => s.before = Some(t),
                None => s.terms.push(tok),
            },
            _ => s.terms.push(tok),
        }
    }
    s
}

/// ASCII punctuation and CJK punctuation, as stripped by the `search_vector` expression in the
/// migrations: both sides must split text the same way.
fn is_separator(c: char) -> bool {
    c.is_ascii_punctuation()
        || matches!(c, '\u{3000}'..='\u{303F}' | '\u{FF01}'..='\u{FF0F}' | '\u{FF1A}'..='\u{FF20}' | '\u{FF3B}'..='\u{FF40}' | '\u{FF5B}'..='\u{FF65}')
}

/// Han ideographs and Japanese kana: indexed one character per word (same ranges as the migration).
fn is_cjk(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30FF}' | '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}')
}

/// Splits a term into index words: at separators and whitespace, and every CJK character on its own.
fn words(term: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in term.chars() {
        if is_separator(c) || c.is_whitespace() || is_cjk(c) {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            if is_cjk(c) {
                out.push(c.to_string());
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out.retain(|w| w.chars().any(char::is_alphanumeric));
    out
}

/// One search term as a tsquery expression: its words in order (`<->`), the last one as a prefix
/// (`:*`) so results show up while typing. Words only keep non-ASCII-punctuation characters, so no
/// input can alter the tsquery grammar. `None` if the term has nothing searchable.
fn ts_term(term: &str) -> Option<String> {
    let words = words(term);
    if words.is_empty() {
        return None;
    }
    let last = words.len() - 1;
    let parts: Vec<String> = words.iter().enumerate().map(|(i, w)| if i == last { format!("'{w}':*") } else { format!("'{w}'") }).collect();
    Some(format!("({})", parts.join(" <-> ")))
}

fn like_pattern(v: &str) -> String {
    let esc = v.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
    format!("%{esc}%")
}

/// Adds the search predicates on table `m` (messages) to the (already existing) `WHERE`.
pub fn push_filters(qb: &mut QueryBuilder<Postgres>, s: &SearchQuery, user_id: &str) {
    let excluded: Vec<String> = s.excluded.iter().filter_map(|t| ts_term(t)).collect();
    if !s.terms.is_empty() {
        let terms: Vec<String> = s.terms.iter().filter_map(|t| ts_term(t)).collect();
        if terms.is_empty() {
            // Only punctuation: nothing can match it.
            qb.push(" AND FALSE");
        } else {
            let mut expr = terms.join(" & ");
            for e in &excluded {
                expr.push_str(" & !");
                expr.push_str(e);
            }
            qb.push(" AND m.search_vector @@ to_tsquery('rustmail_search', ").push_bind(expr).push(")");
        }
    } else if !excluded.is_empty() {
        qb.push(" AND NOT (m.search_vector @@ to_tsquery('rustmail_search', ").push_bind(excluded.join(" | ")).push("))");
    }
    for v in &s.from {
        qb.push(" AND (m.from_addr ILIKE ")
            .push_bind(like_pattern(v))
            .push(" ESCAPE '\\' OR m.from_name ILIKE ")
            .push_bind(like_pattern(v))
            .push(" ESCAPE '\\')");
    }
    for v in &s.to {
        qb.push(" AND (m.to_addrs ILIKE ")
            .push_bind(like_pattern(v))
            .push(" ESCAPE '\\' OR m.cc_addrs ILIKE ")
            .push_bind(like_pattern(v))
            .push(" ESCAPE '\\')");
    }
    for v in &s.subject {
        qb.push(" AND m.subject ILIKE ").push_bind(like_pattern(v)).push(" ESCAPE '\\'");
    }
    match s.unread {
        Some(true) => {
            qb.push(" AND m.is_read = FALSE");
        }
        Some(false) => {
            qb.push(" AND m.is_read = TRUE");
        }
        None => {}
    }
    if s.starred {
        qb.push(" AND m.is_starred = TRUE");
    }
    if s.has_attachment {
        qb.push(" AND m.has_attachments = TRUE");
    }
    if let Some(label) = &s.label {
        qb.push(" AND m.thread_id IN (SELECT tl.thread_id FROM thread_labels tl JOIN labels l ON l.id = tl.label_id WHERE l.user_id = ")
            .push_bind(user_id.to_string())
            .push(" AND lower(l.name) = lower(")
            .push_bind(label.clone())
            .push("))");
    }
    if let Some(t) = s.after {
        qb.push(" AND m.received_at >= ").push_bind(t);
    }
    if let Some(t) = s.before {
        qb.push(" AND m.received_at < ").push_bind(t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_operators() {
        let s = parse(
            r#"from:ana to:"sam okoro" subject:factura has:attachment is:unread label:ventas after:2026-09-01 "frase exacta" -spam hola"#,
        );
        assert_eq!(s.from, vec!["ana"]);
        assert_eq!(s.to, vec!["sam okoro"]);
        assert_eq!(s.subject, vec!["factura"]);
        assert!(s.has_attachment);
        assert_eq!(s.unread, Some(true));
        assert_eq!(s.label.as_deref(), Some("ventas"));
        assert!(s.after.is_some());
        assert_eq!(s.terms, vec!["frase exacta", "hola"]);
        assert_eq!(s.excluded, vec!["spam"]);
    }

    #[test]
    fn hostile_input_is_literal() {
        assert_eq!(ts_term(r#"a" OR x"#).as_deref(), Some("('a' <-> 'OR' <-> 'x':*)"));
        assert_eq!(ts_term("it's & !x | y:*").as_deref(), Some("('it' <-> 's' <-> 'x' <-> 'y':*)"));
        assert_eq!(ts_term("ana@rustmail.test").as_deref(), Some("('ana' <-> 'rustmail' <-> 'test':*)"));
        assert_eq!(ts_term("«»!!"), None);
        assert_eq!(like_pattern("50%_off"), r"%50\%\_off%");
        // Chinese and Japanese: one word per character, as a phrase.
        assert_eq!(ts_term("会议记录").as_deref(), Some("('会' <-> '议' <-> '记' <-> '录':*)"));
        assert_eq!(ts_term("预算，Q4").as_deref(), Some("('预' <-> '算' <-> 'Q4':*)"));
        assert_eq!(ts_term("。！？"), None);
        // "http://x" is not an operator: it's searched as text.
        assert_eq!(parse("http://x").terms, vec!["http://x"]);
    }
}
