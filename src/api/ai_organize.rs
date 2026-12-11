//! IA para organizar y avisar (`/ai/organize/...`): preferencias, información de clasificación para la
//! lista, avisos inteligentes, reglas con IA, resumen diario, seguimientos, búsqueda con IA y limpieza
//! sugerida. La lógica de fondo (clasificación, resumen, planificador) está en `crate::ai_triage`.

use super::{
    ai::{run, Feature},
    bad, not_found, ok, ApiResult, AppState, CurrentUser,
};
use crate::{
    ai,
    ai_triage::{self as tri, RuleActions, TriageJob, TRIAGE_JOB},
    util,
};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use chrono::{Local, TimeZone};
use serde::Deserialize;
use serde_json::{json, Value};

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

/// `PUT /ai/organize/settings`: cambios parciales.
pub async fn put_settings(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<SettingsPut>) -> ApiResult<Json<Value>> {
    if let Some(d) = b.followup_days {
        if !(1..=30).contains(&d) {
            return Err(bad("Los días para el seguimiento van de 1 a 30"));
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

// ---------- Información para la lista ----------

#[derive(Deserialize)]
pub struct IdsQuery {
    ids: Option<String>,
}

/// `GET /ai/organize/threads?ids=a,b,c`: clasificación más reciente de cada conversación (máx. 100).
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
         WHERE a.user_id = ?1 AND m.mailbox_id = ?2 AND a.status = 'done' AND a.thread_id IN (SELECT value FROM json_each(?3))
         ORDER BY m.received_at",
    )
    .bind(&u.id)
    .bind(&u.mailbox_id)
    .bind(serde_json::to_string(&ids).map_err(anyhow::Error::from)?)
    .fetch_all(&st.db)
    .await?;
    for (thread, priority, category, summary, needs_reply, deadline, answered) in rows {
        // La última clasificada manda (filas en orden de llegada).
        out.insert(thread, json!({"priority": priority, "category": category, "summary": summary, "needs_reply": needs_reply && !answered, "deadline": deadline}));
    }
    Ok(Json(json!({"threads": out})))
}

#[derive(Deserialize)]
pub struct PriorityQuery {
    limit: Option<i64>,
    days: Option<i64>,
}

/// `GET /ai/organize/priority`: lo importante y lo pendiente de responder de los últimos días.
pub async fn priority(State(st): State<AppState>, CurrentUser(u): CurrentUser, Query(q): Query<PriorityQuery>) -> ApiResult<Json<Value>> {
    let limit = q.limit.unwrap_or(25).clamp(1, 100);
    let since = util::now() - q.days.unwrap_or(7).clamp(1, 60) * 86400;
    type Row = (String, String, Option<String>, String, Option<String>, Option<String>, Option<String>, bool, Option<String>, i64, bool);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT a.message_id, a.thread_id, m.subject, m.from_addr, m.from_name, a.summary, a.priority, a.needs_reply, a.deadline, m.received_at,
                EXISTS (SELECT 1 FROM messages s WHERE s.thread_id = a.thread_id AND s.mailbox_id = m.mailbox_id AND s.folder = 'sent' AND s.received_at > m.received_at)
         FROM ai_triage a JOIN messages m ON m.id = a.message_id
         WHERE a.user_id = ?1 AND m.mailbox_id = ?2 AND a.status = 'done' AND m.received_at >= ?3 AND m.folder NOT IN ('spam', 'trash')
           AND (a.priority = 'alta' OR a.needs_reply = 1)
         ORDER BY (a.priority = 'alta') DESC, m.received_at DESC LIMIT ?4",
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

/// `GET /ai/organize/notify?since=…`: correo clasificado que merece aviso (prioridad alta o regla
/// «notificar») desde `since`. Sin `since` solo devuelve `now` para empezar a contar.
pub async fn notify(State(st): State<AppState>, CurrentUser(u): CurrentUser, Query(q): Query<SinceQuery>) -> ApiResult<Json<Value>> {
    let now = util::now();
    let Some(since) = q.since else { return Ok(Json(json!({"now": now, "items": []}))) };
    type Row = (String, Option<String>, String, Option<String>, Option<String>, Option<String>, i64);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT a.thread_id, m.subject, m.from_addr, m.from_name, a.summary, a.priority, a.created_at FROM ai_triage a JOIN messages m ON m.id = a.message_id
         WHERE a.user_id = ? AND m.mailbox_id = ? AND a.notify = 1 AND a.created_at > ? AND m.folder = 'inbox'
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

/// `POST /ai/organize/triage/backfill`: encola la clasificación del correo reciente de Recibidos sin clasificar.
pub async fn backfill(State(st): State<AppState>, CurrentUser(u): CurrentUser, body: Option<Json<BackfillBody>>) -> ApiResult<Json<Value>> {
    tri::prepare(&st.db, &u.id, tri::Feat::Triage).await?;
    let limit = body.and_then(|b| b.0.limit).unwrap_or(25).clamp(1, 50);
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT m.id FROM messages m WHERE m.mailbox_id = ? AND m.folder = 'inbox' AND m.received_at >= ? AND m.from_addr <> ?
           AND NOT EXISTS (SELECT 1 FROM ai_triage a WHERE a.message_id = m.id AND a.status = 'done')
         ORDER BY m.received_at DESC LIMIT ?",
    )
    .bind(&u.mailbox_id)
    .bind(util::now() - 7 * 86400)
    .bind(u.email.to_lowercase())
    .bind(limit)
    .fetch_all(&st.db)
    .await?;
    for id in &ids {
        // Un reintento manual vuelve a intentarlo aunque antes fallara.
        sqlx::query("DELETE FROM ai_triage WHERE message_id = ? AND user_id = ? AND status <> 'done'").bind(id).bind(&u.id).execute(&st.db).await?;
        st.queue.enqueue(TRIAGE_JOB, &TriageJob { message_id: id.clone(), user_id: u.id.clone() }).await?;
    }
    Ok(Json(json!({"queued": ids.len()})))
}

// ---------- Reglas con IA ----------

fn rule_json(r: &tri::AiRule) -> Value {
    json!({"id": r.id, "condition": r.condition, "actions": r.actions, "enabled": r.enabled, "created_at": r.created_at})
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleBody {
    condition: Option<String>,
    /// Solo acciones seguras: un campo desconocido (reenviar, borrar…) hace fallar la petición.
    actions: Option<Value>,
    enabled: Option<bool>,
}

async fn validate_rule(st: &AppState, user_id: &str, condition: &str, actions: Value) -> ApiResult<(String, RuleActions)> {
    let condition = condition.split_whitespace().collect::<Vec<_>>().join(" ");
    if condition.chars().count() < 3 {
        return Err(bad("Describe la condición de la regla"));
    }
    if condition.chars().count() > 300 {
        return Err(bad("La condición no puede pasar de 300 caracteres"));
    }
    let mut a: RuleActions = serde_json::from_value(actions)
        .map_err(|_| bad("Acción no permitida. Las reglas con IA solo pueden etiquetar, archivar, marcar como leído, destacar, marcar como importante o notificar"))?;
    a.label_id = a.label_id.filter(|l| !l.trim().is_empty());
    if let Some(l) = &a.label_id {
        let mine: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM labels WHERE id = ? AND user_id = ?)").bind(l).bind(user_id).fetch_one(&st.db).await?;
        if !mine {
            return Err(bad("La etiqueta elegida no existe"));
        }
    }
    if a.is_empty() {
        return Err(bad("Elige al menos una acción"));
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
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ai_rules WHERE user_id = ?").bind(&u.id).fetch_one(&st.db).await?;
    if n >= MAX_RULES {
        return Err(bad(format!("Has llegado al máximo de {MAX_RULES} reglas con IA")));
    }
    let (condition, actions) = validate_rule(&st, &u.id, b.condition.as_deref().unwrap_or(""), b.actions.unwrap_or(json!({}))).await?;
    let id = util::new_id("air");
    let now = util::now();
    sqlx::query("INSERT INTO ai_rules (id, user_id, condition, actions, enabled, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?)")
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
pub async fn update_rule(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>, Json(b): Json<RuleBody>) -> ApiResult<Json<Value>> {
    let cur = tri::load_rules(&st.db, &u.id).await?.into_iter().find(|r| r.id == id).ok_or_else(|| not_found("Regla no encontrada"))?;
    let (condition, actions) = validate_rule(
        &st,
        &u.id,
        b.condition.as_deref().unwrap_or(&cur.condition),
        b.actions.unwrap_or_else(|| serde_json::to_value(&cur.actions).unwrap_or(json!({}))),
    )
    .await?;
    let enabled = b.enabled.unwrap_or(cur.enabled);
    sqlx::query("UPDATE ai_rules SET condition = ?, actions = ?, enabled = ?, updated_at = ? WHERE id = ? AND user_id = ?")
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
    let n = sqlx::query("DELETE FROM ai_rules WHERE id = ? AND user_id = ?").bind(&id).bind(&u.id).execute(&st.db).await?.rows_affected();
    if n == 0 {
        return Err(not_found("Regla no encontrada"));
    }
    Ok(ok())
}

#[derive(Deserialize)]
pub struct PreviewBody {
    condition: String,
}

/// `POST /ai/organize/rules/preview`: qué correos recientes de Recibidos cumplirían la condición (no aplica nada).
pub async fn preview_rule(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<PreviewBody>) -> ApiResult<Json<Value>> {
    let condition = b.condition.trim();
    if condition.chars().count() < 3 {
        return Err(bad("Describe la condición de la regla"));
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

// ---------- Resumen diario ----------

/// `GET /ai/organize/digest`: el último resumen diario guardado.
pub async fn get_digest(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let row: Option<(String, String, Option<String>, Option<String>, i64)> =
        sqlx::query_as("SELECT day, status, reason, content, created_at FROM ai_digests WHERE user_id = ? ORDER BY day DESC LIMIT 1")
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
    /// Además de mostrarlo, entregarlo como correo en Recibidos.
    deliver: bool,
}

/// `POST /ai/organize/digest/now`: prepara el resumen de las últimas 24 h ahora mismo.
pub async fn digest_now(State(st): State<AppState>, CurrentUser(u): CurrentUser, body: Option<Json<DigestNow>>) -> ApiResult<Json<Value>> {
    let deliver = body.map(|b| b.0.deliver).unwrap_or(false);
    let data = tri::digest_data(&st.db, &u, util::now()).await?;
    if data.is_empty() {
        return Ok(Json(json!({"content": "No hay novedades en las últimas 24 horas.", "data": data, "delivered": false})));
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

/// `POST /ai/organize/followups/scan`: revisa ahora lo enviado sin respuesta.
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
    let n = sqlx::query("UPDATE ai_followups SET dismissed = 1 WHERE message_id = ? AND user_id = ?").bind(&id).bind(&u.id).execute(&st.db).await?.rows_affected();
    if n == 0 {
        return Err(not_found("Seguimiento no encontrado"));
    }
    Ok(ok())
}

// ---------- Búsqueda con IA ----------

#[derive(Deserialize)]
pub struct SearchBody {
    q: String,
}

/// `POST /ai/organize/search`: traduce una petición en lenguaje natural a operadores de búsqueda.
pub async fn search(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<SearchBody>) -> ApiResult<Json<Value>> {
    let q = b.q.trim();
    if q.is_empty() {
        return Err(bad("Escribe qué quieres buscar"));
    }
    if q.chars().count() > 500 {
        return Err(bad("La búsqueda no puede pasar de 500 caracteres"));
    }
    let labels: Vec<(String, String)> = sqlx::query_as("SELECT id, name FROM labels WHERE user_id = ? ORDER BY name LIMIT 200").bind(&u.id).fetch_all(&st.db).await?;
    let res = run(&st, &u.id, Feature::Triage, tri::search_request(q, &labels, &today())).await?;
    let v = res.json()?;
    let query = tri::clean_query(v["query"].as_str().unwrap_or(""));
    if query.is_empty() {
        return Err(bad("No supe convertir esa búsqueda. Prueba con otras palabras."));
    }
    Ok(Json(json!({"query": query, "explanation": util::truncate_chars(v["explanation"].as_str().unwrap_or("").trim(), 300)})))
}

// ---------- Limpieza sugerida ----------

/// `GET /ai/organize/cleanup`: remitentes de boletines y correo masivo con más mensajes en Recibidos.
/// Heurística sin modelo: cabeceras `List-Unsubscribe`, `List-Id`, `Precedence: bulk` (ver `category`).
pub async fn cleanup(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    type Row = (String, Option<String>, i64, i64, i64);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT from_addr, MAX(from_name), COUNT(*), SUM(CASE WHEN is_read = 0 THEN 1 ELSE 0 END), MAX(received_at) FROM messages
         WHERE mailbox_id = ? AND folder = 'inbox' AND (category = 'promotions' OR has_unsubscribe = 1) AND from_addr <> ''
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

/// `POST /ai/organize/cleanup/archive`: archiva todo lo de Recibidos de ese remitente.
pub async fn cleanup_archive(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<ArchiveSender>) -> ApiResult<Json<Value>> {
    let addr = util::normalize_address(&b.address);
    if addr.is_empty() {
        return Err(bad("Falta el remitente"));
    }
    let threads: Vec<String> = sqlx::query_scalar("SELECT DISTINCT thread_id FROM messages WHERE mailbox_id = ? AND folder = 'inbox' AND from_addr = ?")
        .bind(&u.mailbox_id)
        .bind(&addr)
        .fetch_all(&st.db)
        .await?;
    let mut tx = st.db.begin().await?;
    let n = sqlx::query("UPDATE messages SET folder = 'archive' WHERE mailbox_id = ? AND folder = 'inbox' AND from_addr = ?")
        .bind(&u.mailbox_id)
        .bind(&addr)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    for t in &threads {
        sqlx::query("INSERT INTO changes (mailbox_id, entity, entity_id, op, at) VALUES (?, 'thread', ?, 'updated', ?)")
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
