//! AI for organizing and notifying (`/ai/organize/...`): preferences, triage info for the
//! list, smart notifications, AI rules, daily digest, follow-ups, AI search and suggested
//! cleanup. The background logic (triage, digest, scheduler) is in `crate::ai_triage`.

use super::{
    ApiResult, AppState, CurrentUser,
    ai::{Feature, run},
    bad, not_found, ok,
};
use crate::{
    ai,
    ai_triage::{self as tri, RuleActions, TRIAGE_JOB, TriageJob},
    util,
};
use axum::{
    Json,
    extract::{Path, Query, State},
};
use chrono::{Local, TimeZone};
use serde::Deserialize;
use serde_json::{Value, json};

pub const MAX_RULES: i64 = 50;

fn today() -> String {
    Local.timestamp_opt(util::now(), 0).single().map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default()
}

// ---------- Preferencias ----------

async fn settings_view(st: &AppState, user_id: &str) -> ApiResult<Value> {
    let mine = ai::load_user(&st.db, user_id).await?;
    let prefs = tri::load_prefs(&st.db, user_id).await?;
    Ok(json!({
        "auto_label": mine.auto_label.unwrap_or(false),
        "notify_only_important": mine.notify_only_important.unwrap_or(false),
        "followup_days": tri::followup_days(&mine),
        "triage_bulk": prefs.triage_bulk,
    }))
}

/// `GET /ai/organize/settings`
pub async fn get_settings(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    Ok(Json(settings_view(&st, &u.id).await?))
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct SettingsPut {
    auto_label: Option<bool>,
    notify_only_important: Option<bool>,
    followup_days: Option<u8>,
    triage_bulk: Option<bool>,
}

/// `PUT /ai/organize/settings`: partial update.
pub async fn put_settings(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<SettingsPut>) -> ApiResult<Json<Value>> {
    if let Some(d) = b.followup_days {
        if !(1..=30).contains(&d) {
            return Err(bad("Follow-up days go from 1 to 30"));
        }
    }
    if b.auto_label.is_some() || b.notify_only_important.is_some() || b.followup_days.is_some() {
        let mut mine = ai::load_user(&st.db, &u.id).await?;
        if let Some(v) = b.auto_label {
            mine.auto_label = Some(v);
        }
        if let Some(v) = b.notify_only_important {
            mine.notify_only_important = Some(v);
        }
        if let Some(v) = b.followup_days {
            mine.followup_days = Some(v);
        }
        ai::save_user(&st.db, &u.id, &mine).await?;
    }
    if let Some(v) = b.triage_bulk {
        let mut p = tri::load_prefs(&st.db, &u.id).await?;
        p.triage_bulk = v;
        tri::save_prefs(&st.db, &u.id, &p).await?;
    }
    Ok(Json(settings_view(&st, &u.id).await?))
}

// ---------- Info for the list ----------

#[derive(Deserialize)]
pub struct IdsQuery {
    ids: Option<String>,
}

/// `GET /ai/organize/threads?ids=a,b,c`: most recent triage of each conversation (max. 100).
pub async fn threads_info(State(st): State<AppState>, CurrentUser(u): CurrentUser, Query(q): Query<IdsQuery>) -> ApiResult<Json<Value>> {
    let ids: Vec<&str> = q.ids.as_deref().unwrap_or("").split(',').map(str::trim).filter(|s| !s.is_empty()).take(100).collect();
    let mut out = serde_json::Map::new();
    if ids.is_empty() {
        return Ok(Json(json!({"threads": out})));
    }
    type Row = (String, Option<String>, Option<String>, Option<String>, bool, Option<String>, bool);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT a.thread_id, a.priority, a.category, a.summary, a.needs_reply, a.deadline,
                EXISTS (SELECT 1 FROM messages s WHERE s.thread_id = a.thread_id AND s.mailbox_id = m.mailbox_id AND s.folder = 'sent' AND s.received_at > m.received_at)
         FROM ai_triage a JOIN messages m ON m.id = a.message_id
         WHERE a.user_id = $1 AND m.mailbox_id = $2 AND a.status = 'done' AND a.thread_id = ANY($3)
         ORDER BY m.received_at",
    )
    .bind(&u.id)
    .bind(&u.mailbox_id)
    .bind(&ids)
    .fetch_all(&st.db)
    .await?;
    for (thread, priority, category, summary, needs_reply, deadline, answered) in rows {
        // The last one triaged wins (rows in arrival order).
        out.insert(thread, json!({"priority": priority, "category": category, "summary": summary, "needs_reply": needs_reply && !answered, "deadline": deadline}));
    }
    Ok(Json(json!({"threads": out})))
}

#[derive(Deserialize)]
pub struct PriorityQuery {
    limit: Option<i64>,
    days: Option<i64>,
}

/// `GET /ai/organize/priority`: what's important and what's awaiting a reply from the last few days.
pub async fn priority(State(st): State<AppState>, CurrentUser(u): CurrentUser, Query(q): Query<PriorityQuery>) -> ApiResult<Json<Value>> {
    let limit = q.limit.unwrap_or(25).clamp(1, 100);
    let since = util::now() - q.days.unwrap_or(7).clamp(1, 60) * 86400;
    type Row = (String, String, Option<String>, String, Option<String>, Option<String>, Option<String>, bool, Option<String>, i64, bool);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT a.message_id, a.thread_id, m.subject, m.from_addr, m.from_name, a.summary, a.priority, a.needs_reply, a.deadline, m.received_at,
                EXISTS (SELECT 1 FROM messages s WHERE s.thread_id = a.thread_id AND s.mailbox_id = m.mailbox_id AND s.folder = 'sent' AND s.received_at > m.received_at)
         FROM ai_triage a JOIN messages m ON m.id = a.message_id
         WHERE a.user_id = $1 AND m.mailbox_id = $2 AND a.status = 'done' AND m.received_at >= $3 AND m.folder NOT IN ('spam', 'trash')
           AND (a.priority = 'alta' OR a.needs_reply = TRUE)
         ORDER BY (a.priority = 'alta') DESC, m.received_at DESC LIMIT $4",
    )
    .bind(&u.id)
    .bind(&u.mailbox_id)
    .bind(since)
    .bind(limit)
    .fetch_all(&st.db)
    .await?;
    let items: Vec<Value> = rows
        .into_iter()
        .map(|(mid, tid, subject, addr, name, summary, priority, needs_reply, deadline, at, answered)| {
            json!({
                "message_id": mid, "thread_id": tid, "subject": subject, "from": {"name": name, "email": addr},
                "summary": summary, "priority": priority, "needs_reply": needs_reply && !answered, "deadline": deadline, "received_at": at,
            })
        })
        .collect();
    Ok(Json(json!({"items": items})))
}

#[derive(Deserialize)]
pub struct SinceQuery {
    since: Option<i64>,
}

/// `GET /ai/organize/notify?since=…`: triaged mail worth a notification (high priority or a
/// “notify” rule) since `since`. Without `since` it only returns `now` to start counting.
pub async fn notify(State(st): State<AppState>, CurrentUser(u): CurrentUser, Query(q): Query<SinceQuery>) -> ApiResult<Json<Value>> {
    let now = util::now();
    let Some(since) = q.since else { return Ok(Json(json!({"now": now, "items": []}))) };
    type Row = (String, Option<String>, String, Option<String>, Option<String>, Option<String>, i64);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT a.thread_id, m.subject, m.from_addr, m.from_name, a.summary, a.priority, a.created_at FROM ai_triage a JOIN messages m ON m.id = a.message_id
         WHERE a.user_id = $1 AND m.mailbox_id = $2 AND a.notify = TRUE AND a.created_at > $3 AND m.folder = 'inbox'
         ORDER BY a.created_at LIMIT 10",
    )
    .bind(&u.id)
    .bind(&u.mailbox_id)
    .bind(since)
    .fetch_all(&st.db)
    .await?;
    let last = rows.iter().map(|r| r.6).max().unwrap_or(since);
    let items: Vec<Value> = rows
        .into_iter()
        .map(|(t, s, addr, name, sum, p, _)| json!({"thread_id": t, "subject": s, "from": name.filter(|n| !n.trim().is_empty()).unwrap_or(addr), "summary": sum, "priority": p}))
        .collect();
    Ok(Json(json!({"now": last.max(since), "items": items})))
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct BackfillBody {
    limit: Option<i64>,
}

/// `POST /ai/organize/triage/backfill`: queues triage of recent untriaged Inbox mail.
pub async fn backfill(State(st): State<AppState>, CurrentUser(u): CurrentUser, body: Option<Json<BackfillBody>>) -> ApiResult<Json<Value>> {
    tri::prepare(&st.db, &u.id, tri::Feat::Triage).await?;
    let limit = body.and_then(|b| b.0.limit).unwrap_or(25).clamp(1, 50);
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT m.id FROM messages m WHERE m.mailbox_id = $1 AND m.folder = 'inbox' AND m.received_at >= $2 AND m.from_addr <> $3
           AND NOT EXISTS (SELECT 1 FROM ai_triage a WHERE a.message_id = m.id AND a.status = 'done')
         ORDER BY m.received_at DESC LIMIT $4",
    )
    .bind(&u.mailbox_id)
    .bind(util::now() - 7 * 86400)
    .bind(u.email.to_lowercase())
    .bind(limit)
    .fetch_all(&st.db)
    .await?;
    for id in &ids {
        // A manual retry tries again even if it failed before.
        sqlx::query("DELETE FROM ai_triage WHERE message_id = $1 AND user_id = $2 AND status <> 'done'")
            .bind(id)
            .bind(&u.id)
            .execute(&st.db)
            .await?;
        st.queue.enqueue(TRIAGE_JOB, &TriageJob { message_id: id.clone(), user_id: u.id.clone() }).await?;
    }
    Ok(Json(json!({"queued": ids.len()})))
}

// ---------- AI rules ----------

fn rule_json(r: &tri::AiRule) -> Value {
    json!({"id": r.id, "condition": r.condition, "actions": r.actions, "enabled": r.enabled, "created_at": r.created_at})
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleBody {
    condition: Option<String>,
    /// Safe actions only: an unknown field (forward, delete…) makes the request fail.
    actions: Option<Value>,
    enabled: Option<bool>,
}

async fn validate_rule(st: &AppState, user_id: &str, condition: &str, actions: Value) -> ApiResult<(String, RuleActions)> {
    let condition = condition.split_whitespace().collect::<Vec<_>>().join(" ");
    if condition.chars().count() < 3 {
        return Err(bad("Describe the rule's condition"));
    }
    if condition.chars().count() > 300 {
        return Err(bad("The condition can't be longer than 300 characters"));
    }
    let mut a: RuleActions = serde_json::from_value(actions)
        .map_err(|_| bad("Action not allowed. AI rules can only label, archive, mark as read, star, mark as important or notify"))?;
    a.label_id = a.label_id.filter(|l| !l.trim().is_empty());
    if let Some(l) = &a.label_id {
        let mine: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM labels WHERE id = $1 AND user_id = $2)")
            .bind(l)
            .bind(user_id)
            .fetch_one(&st.db)
            .await?;
        if !mine {
            return Err(bad("The chosen label doesn't exist"));
        }
    }
    if a.is_empty() {
        return Err(bad("Choose at least one action"));
    }
    Ok((condition, a))
}

/// `GET /ai/organize/rules`
pub async fn list_rules(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let rules = tri::load_rules(&st.db, &u.id).await?;
    Ok(Json(json!({"rules": rules.iter().map(rule_json).collect::<Vec<_>>()})))
}

/// `POST /ai/organize/rules`
pub async fn create_rule(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<RuleBody>) -> ApiResult<Json<Value>> {
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ai_rules WHERE user_id = $1").bind(&u.id).fetch_one(&st.db).await?;
    if n >= MAX_RULES {
        return Err(bad(format!("You've reached the maximum of {MAX_RULES} AI rules")));
    }
    let (condition, actions) = validate_rule(&st, &u.id, b.condition.as_deref().unwrap_or(""), b.actions.unwrap_or(json!({}))).await?;
    let id = util::new_id("air");
    let now = util::now();
    sqlx::query(
        "INSERT INTO ai_rules (id, user_id, condition, actions, enabled, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(&id)
    .bind(&u.id)
    .bind(&condition)
    .bind(serde_json::to_string(&actions).map_err(anyhow::Error::from)?)
    .bind(b.enabled.unwrap_or(true))
    .bind(now)
    .bind(now)
    .execute(&st.db)
    .await?;
    let r = tri::AiRule { id, condition, actions, enabled: b.enabled.unwrap_or(true), created_at: now };
    Ok(Json(json!({"rule": rule_json(&r)})))
}

/// `PATCH /ai/organize/rules/{id}`
pub async fn update_rule(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Json(b): Json<RuleBody>,
) -> ApiResult<Json<Value>> {
    let cur = tri::load_rules(&st.db, &u.id).await?.into_iter().find(|r| r.id == id).ok_or_else(|| not_found("Rule not found"))?;
    let (condition, actions) = validate_rule(
        &st,
        &u.id,
        b.condition.as_deref().unwrap_or(&cur.condition),
        b.actions.unwrap_or_else(|| serde_json::to_value(&cur.actions).unwrap_or(json!({}))),
    )
    .await?;
    let enabled = b.enabled.unwrap_or(cur.enabled);
    sqlx::query("UPDATE ai_rules SET condition = $1, actions = $2, enabled = $3, updated_at = $4 WHERE id = $5 AND user_id = $6")
        .bind(&condition)
        .bind(serde_json::to_string(&actions).map_err(anyhow::Error::from)?)
        .bind(enabled)
        .bind(util::now())
        .bind(&id)
        .bind(&u.id)
        .execute(&st.db)
        .await?;
    let r = tri::AiRule { id, condition, actions, enabled, created_at: cur.created_at };
    Ok(Json(json!({"rule": rule_json(&r)})))
}

/// `DELETE /ai/organize/rules/{id}`
pub async fn delete_rule(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let n = sqlx::query("DELETE FROM ai_rules WHERE id = $1 AND user_id = $2").bind(&id).bind(&u.id).execute(&st.db).await?.rows_affected();
    if n == 0 {
        return Err(not_found("Rule not found"));
    }
    Ok(ok())
}

#[derive(Deserialize)]
pub struct PreviewBody {
    condition: String,
}

/// `POST /ai/organize/rules/preview`: which recent Inbox emails would match the condition (applies nothing).
pub async fn preview_rule(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<PreviewBody>) -> ApiResult<Json<Value>> {
    let condition = b.condition.trim();
    if condition.chars().count() < 3 {
        return Err(bad("Describe the rule's condition"));
    }
    let items = tri::recent_inbox(&st.db, &u.mailbox_id, 15).await?;
    if items.is_empty() {
        return Ok(Json(json!({"results": []})));
    }
    let res = run(&st, &u.id, Feature::Triage, tri::rule_preview_request(condition, &items)).await?;
    let matched = tri::preview_matches(&res.json()?, items.len());
    let results: Vec<Value> = items
        .iter()
        .enumerate()
        .map(|(i, (id, thread, from, subject, _))| json!({"message_id": id, "thread_id": thread, "from": from, "subject": subject, "matches": matched.contains(&i)}))
        .collect();
    Ok(Json(json!({"results": results})))
}

// ---------- Daily digest ----------

/// `GET /ai/organize/digest`: the last saved daily digest.
pub async fn get_digest(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let row: Option<(String, String, Option<String>, Option<String>, i64)> =
        sqlx::query_as("SELECT day, status, reason, content, created_at FROM ai_digests WHERE user_id = $1 ORDER BY day DESC LIMIT 1")
            .bind(&u.id)
            .fetch_optional(&st.db)
            .await?;
    let mine = ai::load_user(&st.db, &u.id).await?;
    Ok(Json(json!({
        "digest": row.map(|(day, status, reason, content, at)| json!({"day": day, "status": status, "reason": reason, "content": content, "created_at": at})),
        "hour": mine.digest_hour.unwrap_or(8),
    })))
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct DigestNow {
    /// Besides showing it, deliver it as an email to the Inbox.
    deliver: bool,
}

/// `POST /ai/organize/digest/now`: prepares the digest of the last 24 h right now.
pub async fn digest_now(State(st): State<AppState>, CurrentUser(u): CurrentUser, body: Option<Json<DigestNow>>) -> ApiResult<Json<Value>> {
    let deliver = body.map(|b| b.0.deliver).unwrap_or(false);
    let data = tri::digest_data(&st.db, &u, util::now()).await?;
    if data.is_empty() {
        return Ok(Json(json!({"content": "Nothing new in the last 24 hours.", "data": data, "delivered": false})));
    }
    let res = run(&st, &u.id, Feature::Digest, tri::digest_request(&u, &data, &today())).await?;
    let text = res.text().trim().to_string();
    let delivered = if deliver {
        let day = today();
        let id = tri::deliver_digest(&st.ing, &u, &text, &day).await?;
        tri::mark_digest_sent(&st.db, &u.id, &day, &text, &id).await?;
        true
    } else {
        false
    };
    Ok(Json(json!({"content": text, "data": data, "delivered": delivered})))
}

// ---------- Seguimientos ----------

/// `GET /ai/organize/followups`
pub async fn list_followups(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let mine = ai::load_user(&st.db, &u.id).await?;
    Ok(Json(json!({"followups": tri::active_followups(&st.db, &u, 100).await?, "days": tri::followup_days(&mine)})))
}

/// `POST /ai/organize/followups/scan`: reviews sent mail without a reply right now.
pub async fn scan_followups(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let mine = ai::load_user(&st.db, &u.id).await?;
    let items = tri::followup_candidates(&st.db, &u, tri::followup_days(&mine), util::now()).await?;
    let items = tri::drop_robot_followups(&st.db, &u, items).await?;
    let mut found = 0;
    if !items.is_empty() {
        let res = run(&st, &u.id, Feature::Triage, tri::followup_request(&items)).await?;
        found = tri::store_followups(&st.db, &u, &items, &res.json()?).await?;
    }
    Ok(Json(json!({"checked": items.len(), "found": found, "followups": tri::active_followups(&st.db, &u, 100).await?})))
}

/// `POST /ai/organize/followups/{message_id}/dismiss`
pub async fn dismiss_followup(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let n = sqlx::query("UPDATE ai_followups SET dismissed = TRUE WHERE message_id = $1 AND user_id = $2")
        .bind(&id)
        .bind(&u.id)
        .execute(&st.db)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(not_found("Follow-up not found"));
    }
    Ok(ok())
}

// ---------- AI search ----------

#[derive(Deserialize)]
pub struct SearchBody {
    q: String,
}

/// `POST /ai/organize/search`: translates a natural-language request into search operators.
pub async fn search(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<SearchBody>) -> ApiResult<Json<Value>> {
    let q = b.q.trim();
    if q.is_empty() {
        return Err(bad("Type what you want to search for"));
    }
    if q.chars().count() > 500 {
        return Err(bad("The search can't be longer than 500 characters"));
    }
    let labels: Vec<(String, String)> =
        sqlx::query_as("SELECT id, name FROM labels WHERE user_id = $1 ORDER BY name LIMIT 200").bind(&u.id).fetch_all(&st.db).await?;
    let res = run(&st, &u.id, Feature::Triage, tri::search_request(q, &labels, &today())).await?;
    let v = res.json()?;
    let query = tri::clean_query(v["query"].as_str().unwrap_or(""));
    if query.is_empty() {
        return Err(bad("I couldn't convert that search. Try other words."));
    }
    Ok(Json(json!({"query": query, "explanation": util::truncate_chars(v["explanation"].as_str().unwrap_or("").trim(), 300)})))
}

// ---------- Suggested cleanup ----------

/// `GET /ai/organize/cleanup`: senders of newsletters and bulk mail with the most messages in the Inbox.
/// Heuristic without a model: `List-Unsubscribe`, `List-Id`, `Precedence: bulk` headers (see `category`).
pub async fn cleanup(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    type Row = (String, Option<String>, i64, i64, i64);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT from_addr, MAX(from_name), COUNT(*), SUM(CASE WHEN is_read = FALSE THEN 1 ELSE 0 END)::bigint, MAX(received_at) FROM messages
         WHERE mailbox_id = $1 AND folder = 'inbox' AND (category = 'promotions' OR has_unsubscribe = TRUE) AND from_addr <> ''
         GROUP BY from_addr ORDER BY COUNT(*) DESC, MAX(received_at) DESC LIMIT 20",
    )
    .bind(&u.mailbox_id)
    .fetch_all(&st.db)
    .await?;
    let senders: Vec<Value> = rows
        .into_iter()
        .map(|(addr, name, n, unread, last)| json!({"address": addr, "name": name, "count": n, "unread": unread, "last_at": last}))
        .collect();
    Ok(Json(json!({"senders": senders})))
}

#[derive(Deserialize)]
pub struct ArchiveSender {
    address: String,
}

/// `POST /ai/organize/cleanup/archive`: archives everything in the Inbox from that sender.
pub async fn cleanup_archive(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Json(b): Json<ArchiveSender>,
) -> ApiResult<Json<Value>> {
    let addr = util::normalize_address(&b.address);
    if addr.is_empty() {
        return Err(bad("Missing the sender"));
    }
    let threads: Vec<String> =
        sqlx::query_scalar("SELECT DISTINCT thread_id FROM messages WHERE mailbox_id = $1 AND folder = 'inbox' AND from_addr = $2")
            .bind(&u.mailbox_id)
            .bind(&addr)
            .fetch_all(&st.db)
            .await?;
    let mut tx = st.db.begin().await?;
    let n = sqlx::query("UPDATE messages SET folder = 'archive' WHERE mailbox_id = $1 AND folder = 'inbox' AND from_addr = $2")
        .bind(&u.mailbox_id)
        .bind(&addr)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    for t in &threads {
        sqlx::query("INSERT INTO changes (mailbox_id, entity, entity_id, op, at) VALUES ($1, 'thread', $2, 'updated', $3)")
            .bind(&u.mailbox_id)
            .bind(t)
            .bind(util::now())
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    if n > 0 {
        st.events.mail(&u.mailbox_id);
    }
    Ok(Json(json!({"archived": n, "threads": threads.len()})))
}
