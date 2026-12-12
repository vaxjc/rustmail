//! Audit log of administrative changes (Admin → Audit log).
//!
//! Every request that changes something and is authorised as an admin (the `AdminUser` extractor,
//! with a web session, an admin API key or the assistant) is recorded by a middleware in `api`:
//! who, when, from which IP, the route (`PUT /admin/settings`), the target (the user's email or the
//! domain name when the route names one) and the names of the fields sent, with their values only
//! when they are flags, numbers or harmless identifiers (never passwords, keys or secrets). The
//! server commands (`rustmail promote`/`demote`) are recorded too.
//!
//! Entries are kept for a configurable period (365 days by default) and deleted by the hourly
//! privacy task; their IP follows the organization's IP retention (see `crate::privacy::retention`).

use crate::{db::Db, settings, util};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const RETENTION_KEY: &str = "audit_retention_days";
pub const DEFAULT_RETENTION_DAYS: i64 = 365;
pub const MIN_RETENTION_DAYS: i64 = 7;
pub const MAX_RETENTION_DAYS: i64 = 3650;
/// Largest page of the list and largest CSV export.
pub const MAX_PAGE: i64 = 200;
pub const MAX_EXPORT: i64 = 50_000;

/// String values recorded as they are (identifiers and choices); any other string is replaced by
/// `"…"` so that the field name is recorded but not its content.
const SAFE_STRING_FIELDS: &[&str] = &[
    "email",
    "name",
    "domain",
    "address",
    "mode",
    "role",
    "scope",
    "provider",
    "provider_name",
    "model",
    "issuer",
    "client_id",
    "kind",
    "value",
    "action",
    "security",
    "host",
    "language",
    "allowed_domains",
];

/// Field names that are never recorded, not even as `"…"` (defence in depth: secrets don't reach
/// the safe list above, but this makes it explicit).
fn is_secret_field(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["password", "secret", "token", "key", "credential", "private", "passphrase"].iter().any(|w| n.contains(w))
}

/// Summary of a JSON request body for the log: field names, values only when harmless.
pub fn summarize_body(body: &Value) -> Option<Value> {
    let Value::Object(map) = body else { return None };
    let mut out = Map::new();
    for (k, v) in map.iter().take(40) {
        let value = if is_secret_field(k) {
            Value::String("[hidden]".into())
        } else {
            match v {
                Value::Bool(_) | Value::Number(_) | Value::Null => v.clone(),
                Value::String(s) if SAFE_STRING_FIELDS.contains(&k.as_str()) => Value::String(util::truncate_chars(s, 200)),
                Value::String(_) => Value::String("…".into()),
                Value::Array(a) if a.iter().all(|x| x.is_string()) && SAFE_STRING_FIELDS.contains(&k.as_str()) => {
                    Value::Array(a.iter().take(20).cloned().collect())
                }
                Value::Array(a) => Value::String(format!("[{} items]", a.len())),
                Value::Object(_) => Value::String("{…}".into()),
            }
        };
        out.insert(util::truncate_chars(k, 60), value);
    }
    (!out.is_empty()).then_some(Value::Object(out))
}

/// One entry to record.
#[derive(Debug, Clone, Default)]
pub struct NewEntry {
    pub actor_id: Option<String>,
    pub actor_email: String,
    pub via: String,
    pub action: String,
    pub target: Option<String>,
    pub details: Option<Value>,
    pub ip: Option<String>,
    pub status: Option<i32>,
}

pub async fn record(db: &Db, e: &NewEntry) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO audit_log (created_at, actor_id, actor_email, via, action, target, details, ip, status)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(util::now())
    .bind(&e.actor_id)
    .bind(util::truncate_chars(&e.actor_email, 320))
    .bind(&e.via)
    .bind(util::truncate_chars(&e.action, 300))
    .bind(e.target.as_deref().map(|t| util::truncate_chars(t, 320)))
    .bind(e.details.as_ref().map(Value::to_string))
    .bind(crate::privacy::retention::storable_ip(db, e.ip.as_deref()).await)
    .bind(e.status)
    .execute(db)
    .await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Entry {
    pub id: i64,
    pub created_at: i64,
    pub actor_id: Option<String>,
    pub actor_email: String,
    pub via: String,
    pub action: String,
    pub target: Option<String>,
    #[serde(serialize_with = "details_json")]
    pub details: Option<String>,
    pub ip: Option<String>,
    pub status: Option<i32>,
}

fn details_json<S: serde::Serializer>(d: &Option<String>, s: S) -> Result<S::Ok, S::Error> {
    let v: Option<Value> = d.as_deref().and_then(|d| serde_json::from_str(d).ok());
    v.serialize(s)
}

/// Filters of the list and the export. All optional; text matches are case-insensitive substrings.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Filter {
    /// Who made the change (email).
    pub actor: Option<String>,
    /// Route or command.
    pub action: Option<String>,
    /// Target (email, domain…).
    pub target: Option<String>,
    pub ip: Option<String>,
    /// Unix seconds, inclusive.
    pub from: Option<i64>,
    /// Unix seconds, exclusive.
    pub to: Option<i64>,
    /// Pagination: entries with an id lower than this one (the `next_before` of the previous page).
    pub before: Option<i64>,
    pub limit: Option<i64>,
}

fn like(s: &Option<String>) -> Option<String> {
    s.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(|s| {
        let escaped = s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
        format!("%{escaped}%")
    })
}

async fn query(db: &Db, f: &Filter, limit: i64) -> anyhow::Result<Vec<Entry>> {
    Ok(sqlx::query_as(
        "SELECT id, created_at, actor_id, actor_email, via, action, target, details, ip, status FROM audit_log
         WHERE ($1::text IS NULL OR actor_email ILIKE $1)
           AND ($2::text IS NULL OR action ILIKE $2)
           AND ($3::text IS NULL OR target ILIKE $3)
           AND ($4::text IS NULL OR ip ILIKE $4)
           AND ($5::bigint IS NULL OR created_at >= $5)
           AND ($6::bigint IS NULL OR created_at < $6)
           AND ($7::bigint IS NULL OR id < $7)
         ORDER BY id DESC LIMIT $8",
    )
    .bind(like(&f.actor))
    .bind(like(&f.action))
    .bind(like(&f.target))
    .bind(like(&f.ip))
    .bind(f.from)
    .bind(f.to)
    .bind(f.before)
    .bind(limit)
    .fetch_all(db)
    .await?)
}

/// A page of entries (newest first) and the cursor of the next one, if there is more.
pub async fn list(db: &Db, f: &Filter) -> anyhow::Result<(Vec<Entry>, Option<i64>)> {
    let limit = f.limit.unwrap_or(50).clamp(1, MAX_PAGE);
    let mut rows = query(db, f, limit + 1).await?;
    let more = rows.len() as i64 > limit;
    rows.truncate(limit as usize);
    let next = if more { rows.last().map(|e| e.id) } else { None };
    Ok((rows, next))
}

/// A CSV field (RFC 4180), neutralising spreadsheet formulas (`=`, `+`, `-`, `@` at the start).
fn csv_field(s: &str) -> String {
    let s = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{s}") } else { s.to_string() };
    if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s }
}

fn iso(ts: i64) -> String {
    chrono::DateTime::from_timestamp(ts, 0).map(|d| d.format("%Y-%m-%dT%H:%M:%SZ").to_string()).unwrap_or_default()
}

/// The filtered entries as CSV (newest first, at most [`MAX_EXPORT`]).
pub async fn export_csv(db: &Db, f: &Filter) -> anyhow::Result<String> {
    let rows = query(db, &Filter { before: None, limit: None, ..f.clone() }, MAX_EXPORT).await?;
    let mut out = String::from("id,time,actor,via,action,target,details,ip,status\r\n");
    for e in rows {
        let fields = [
            e.id.to_string(),
            iso(e.created_at),
            e.actor_email,
            e.via,
            e.action,
            e.target.unwrap_or_default(),
            e.details.unwrap_or_default(),
            e.ip.unwrap_or_default(),
            e.status.map(|s| s.to_string()).unwrap_or_default(),
        ];
        out.push_str(&fields.iter().map(|f| csv_field(f)).collect::<Vec<_>>().join(","));
        out.push_str("\r\n");
    }
    Ok(out)
}

pub async fn retention_days(db: &Db) -> anyhow::Result<i64> {
    Ok(settings::get::<i64>(db, RETENTION_KEY)
        .await?
        .filter(|d| (MIN_RETENTION_DAYS..=MAX_RETENTION_DAYS).contains(d))
        .unwrap_or(DEFAULT_RETENTION_DAYS))
}

pub async fn set_retention_days(db: &Db, days: i64) -> anyhow::Result<()> {
    anyhow::ensure!((MIN_RETENTION_DAYS..=MAX_RETENTION_DAYS).contains(&days), "retention period not allowed");
    settings::set(db, RETENTION_KEY, &days).await
}

/// Deletes entries older than the retention period. Returns how many.
pub async fn purge(db: &Db) -> anyhow::Result<u64> {
    let days = retention_days(db).await?;
    purge_older_than(db, util::now() - days * 86400).await
}

pub async fn purge_older_than(db: &Db, cutoff: i64) -> anyhow::Result<u64> {
    Ok(sqlx::query("DELETE FROM audit_log WHERE created_at < $1").bind(cutoff).execute(db).await?.rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn body_summary_hides_secrets_and_free_text() {
        let s = summarize_body(&json!({
            "is_admin": true,
            "email": "ana@empresa.com",
            "password": "secreto123",
            "client_secret": "abc",
            "api_key": "k",
            "signature": "hola",
            "allowed_domains": ["empresa.com"],
            "grace_days": 7,
            "relay": {"password": "x"},
            "ids": [1, 2, 3],
        }))
        .unwrap();
        assert_eq!(s["is_admin"], true);
        assert_eq!(s["email"], "ana@empresa.com");
        assert_eq!(s["password"], "[hidden]");
        assert_eq!(s["client_secret"], "[hidden]");
        assert_eq!(s["api_key"], "[hidden]");
        assert_eq!(s["signature"], "…");
        assert_eq!(s["grace_days"], 7);
        assert_eq!(s["allowed_domains"], json!(["empresa.com"]));
        assert_eq!(s["relay"], "{…}");
        assert_eq!(s["ids"], "[3 items]");
        assert!(!s.to_string().contains("secreto123"));
        assert!(summarize_body(&json!([1])).is_none());
        assert!(summarize_body(&json!({})).is_none());
    }

    #[test]
    fn csv_escapes_and_neutralises_formulas() {
        assert_eq!(csv_field("plain"), "plain");
        assert_eq!(csv_field("a,b"), "\"a,b\"");
        assert_eq!(csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_field("=HYPERLINK(1)"), "'=HYPERLINK(1)");
        assert_eq!(csv_field("-1"), "'-1");
    }

    #[tokio::test]
    async fn record_list_filter_export_and_purge() {
        let tdb = crate::db::testing::new().await;
        let db = tdb.pool.clone();
        for i in 0..5 {
            record(
                &db,
                &NewEntry {
                    actor_email: if i % 2 == 0 { "ana@empresa.com" } else { "bruno@empresa.com" }.into(),
                    via: "web".into(),
                    action: format!("PATCH /admin/users/{{id}} {i}"),
                    target: Some("carla@empresa.com".into()),
                    details: Some(json!({"is_admin": true})),
                    ip: Some("203.0.113.7".into()),
                    status: Some(200),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        }
        let (page, next) = list(&db, &Filter { limit: Some(2), ..Default::default() }).await.unwrap();
        assert_eq!(page.len(), 2);
        assert!(page[0].id > page[1].id, "newest first");
        let (rest, _) = list(&db, &Filter { before: next, limit: Some(10), ..Default::default() }).await.unwrap();
        assert_eq!(rest.len(), 3);
        let (ana, _) = list(&db, &Filter { actor: Some("ANA@".into()), ..Default::default() }).await.unwrap();
        assert_eq!(ana.len(), 3);
        // `_` and `%` are literal in the filters.
        let (none, _) = list(&db, &Filter { action: Some("%".into()), ..Default::default() }).await.unwrap();
        assert!(none.is_empty());
        let csv = export_csv(&db, &Filter { actor: Some("bruno".into()), ..Default::default() }).await.unwrap();
        assert_eq!(csv.lines().count(), 3, "{csv}");
        assert!(csv.starts_with("id,time,actor,via,action,target,details,ip,status"));
        assert!(csv.contains("\"{\"\"is_admin\"\":true}\""), "{csv}");

        assert_eq!(retention_days(&db).await.unwrap(), DEFAULT_RETENTION_DAYS);
        assert!(set_retention_days(&db, 1).await.is_err());
        set_retention_days(&db, 30).await.unwrap();
        assert_eq!(retention_days(&db).await.unwrap(), 30);
        assert_eq!(purge(&db).await.unwrap(), 0);
        assert_eq!(purge_older_than(&db, util::now() + 1).await.unwrap(), 5);
    }
}
