//! Búsqueda con operadores: `from:` `to:` `subject:` `is:unread|read|starred` `has:attachment`
//! `in:<carpeta>` `label:<nombre>` `after:` `before:` `"frase"` `-excluir` y texto libre.
//!
//! El texto libre va al índice FTS5; los operadores son predicados SQL con parámetros enlazados.
//! La entrada del usuario nunca se concatena en el SQL.

use chrono::{NaiveDate, TimeZone, Utc};
use sqlx::{QueryBuilder, Sqlite};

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

/// Parte la consulta respetando comillas: `from:"ana ruiz" hola` → [`from:ana ruiz`, `hola`].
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

/// Literal FTS5: comillas dobladas, así ninguna entrada altera la gramática. Prefijo `*` para buscar mientras se escribe.
fn fts_literal(term: &str) -> String {
    format!("\"{}\"*", term.replace('"', "\"\""))
}

fn like_pattern(v: &str) -> String {
    let esc = v.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
    format!("%{esc}%")
}

/// Añade al `WHERE` (que ya existe) los predicados de la búsqueda sobre la tabla `m` (messages).
pub fn push_filters(qb: &mut QueryBuilder<Sqlite>, s: &SearchQuery, user_id: &str) {
    if !s.terms.is_empty() {
        let mut expr = s.terms.iter().map(|t| fts_literal(t)).collect::<Vec<_>>().join(" ");
        for e in &s.excluded {
            expr.push_str(" NOT ");
            expr.push_str(&fts_literal(e));
        }
        qb.push(" AND m.rowid IN (SELECT rowid FROM messages_fts WHERE messages_fts MATCH ").push_bind(expr).push(")");
    } else if !s.excluded.is_empty() {
        let expr = s.excluded.iter().map(|t| fts_literal(t)).collect::<Vec<_>>().join(" OR ");
        qb.push(" AND m.rowid NOT IN (SELECT rowid FROM messages_fts WHERE messages_fts MATCH ").push_bind(expr).push(")");
    }
    for v in &s.from {
        qb.push(" AND (m.from_addr LIKE ").push_bind(like_pattern(v)).push(" ESCAPE '\\' OR lower(m.from_name) LIKE ").push_bind(like_pattern(v)).push(" ESCAPE '\\')");
    }
    for v in &s.to {
        qb.push(" AND (m.to_addrs LIKE ").push_bind(like_pattern(v)).push(" ESCAPE '\\' OR m.cc_addrs LIKE ").push_bind(like_pattern(v)).push(" ESCAPE '\\')");
    }
    for v in &s.subject {
        qb.push(" AND m.subject LIKE ").push_bind(like_pattern(v)).push(" ESCAPE '\\'");
    }
    match s.unread {
        Some(true) => {
            qb.push(" AND m.is_read = 0");
        }
        Some(false) => {
            qb.push(" AND m.is_read = 1");
        }
        None => {}
    }
    if s.starred {
        qb.push(" AND m.is_starred = 1");
    }
    if s.has_attachment {
        qb.push(" AND m.has_attachments = 1");
    }
    if let Some(label) = &s.label {
        qb.push(" AND m.thread_id IN (SELECT tl.thread_id FROM thread_labels tl JOIN labels l ON l.id = tl.label_id WHERE l.user_id = ")
            .push_bind(user_id.to_string())
            .push(" AND l.name = ")
            .push_bind(label.clone())
            .push(" COLLATE NOCASE)");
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
        let s = parse(r#"from:ana to:"sam okoro" subject:factura has:attachment is:unread label:ventas after:2026-09-01 "frase exacta" -spam hola"#);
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
        assert_eq!(fts_literal(r#"a" OR x"#), r#""a"" OR x"*"#);
        assert_eq!(like_pattern("50%_off"), r"%50\%\_off%");
        // "http://x" no es un operador: se busca como texto.
        assert_eq!(parse("http://x").terms, vec!["http://x"]);
    }
}
