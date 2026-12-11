//! Gestión del buzón: preferencias del correo, etiquetas (anidadas, color, visibilidad), filtros,
//! remitentes bloqueados, reenvío con confirmación, respuesta automática y estado de conversación
//! (posponer, silenciar, «Importante», mover a etiqueta). La lógica de entrega está en `crate::rules`.

use super::{bad, conflict, not_found, ok, ApiError, ApiResult, AppState, CurrentUser};
use crate::{
    rules::{self, Actions, Criteria},
    users::User,
    util,
};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::{QueryBuilder, Row, Sqlite};

// ---------- Preferencias ----------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MailPrefs {
    /// 25, 50 o 100 conversaciones por página.
    pub page_size: i64,
    pub conversation_view: bool,
    /// default | comfortable | compact
    pub density: String,
    /// none | right | below
    pub reading_pane: String,
    /// default | important_first | unread_first | starred_first
    pub inbox_type: String,
    /// Pestañas Principal / Promociones en Recibidos.
    pub inbox_tabs: bool,
    pub importance_markers: bool,
    pub keyboard_shortcuts: bool,
    pub show_snippets: bool,
    pub desktop_notifications: bool,
    /// 24h | 12h
    pub time_format: String,
}

impl Default for MailPrefs {
    fn default() -> Self {
        Self {
            page_size: 50,
            conversation_view: true,
            density: "default".into(),
            reading_pane: "none".into(),
            inbox_type: "default".into(),
            inbox_tabs: true,
            importance_markers: true,
            keyboard_shortcuts: true,
            show_snippets: true,
            desktop_notifications: false,
            time_format: "24h".into(),
        }
    }
}

impl MailPrefs {
    /// Valores fuera de lo permitido → error con el campo.
    fn validate(&self) -> Result<(), String> {
        let one_of = |v: &str, ok: &[&str], field: &str| if ok.contains(&v) { Ok(()) } else { Err(format!("Valor no válido para {field}")) };
        if ![25, 50, 100].contains(&self.page_size) {
            return Err("El tamaño de página debe ser 25, 50 o 100".into());
        }
        one_of(&self.density, &["default", "comfortable", "compact"], "density")?;
        one_of(&self.reading_pane, &["none", "right", "below"], "reading_pane")?;
        one_of(&self.inbox_type, &["default", "important_first", "unread_first", "starred_first"], "inbox_type")?;
        one_of(&self.time_format, &["24h", "12h"], "time_format")
    }
}

pub async fn load_prefs(st: &AppState, user_id: &str) -> ApiResult<MailPrefs> {
    let raw: Option<String> = sqlx::query_scalar("SELECT prefs FROM mail_prefs WHERE user_id = ?").bind(user_id).fetch_optional(&st.db).await?;
    Ok(raw.and_then(|r| serde_json::from_str::<MailPrefs>(&r).ok()).filter(|p| p.validate().is_ok()).unwrap_or_default())
}

pub async fn get_prefs(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"prefs": load_prefs(&st, &u.id).await?})))
}

/// Cambio parcial: solo los campos enviados.
pub async fn put_prefs(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(patch): Json<Value>) -> ApiResult<Json<Value>> {
    let Value::Object(patch) = patch else { return Err(bad("Se esperaba un objeto JSON")) };
    let mut cur = serde_json::to_value(load_prefs(&st, &u.id).await?).map_err(anyhow::Error::from)?;
    for (k, v) in patch {
        if cur.get(&k).is_none() {
            return Err(bad(format!("Preferencia desconocida: {k}")));
        }
        cur[k] = v;
    }
    let prefs: MailPrefs = serde_json::from_value(cur).map_err(|e| bad(format!("Preferencias no válidas: {e}")))?;
    prefs.validate().map_err(bad)?;
    sqlx::query("INSERT INTO mail_prefs (user_id, prefs, updated_at) VALUES (?1, ?2, ?3) ON CONFLICT(user_id) DO UPDATE SET prefs = ?2, updated_at = ?3")
        .bind(&u.id)
        .bind(serde_json::to_string(&prefs).map_err(anyhow::Error::from)?)
        .bind(util::now())
        .execute(&st.db)
        .await?;
    Ok(Json(json!({"prefs": prefs})))
}

// ---------- Etiquetas ----------

const LABEL_VISIBILITY: [&str; 3] = ["show", "hide", "unread"];

/// «Padre / Hijo » → «Padre/Hijo». Error si queda vacío o con niveles vacíos.
fn clean_label_name(name: &str) -> Result<String, ApiError> {
    let parts: Vec<String> = name.split('/').map(|p| p.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
    if parts.iter().any(String::is_empty) {
        return Err(bad("El nombre de la etiqueta no puede estar vacío ni tener niveles vacíos (Padre/Hijo)"));
    }
    if parts.len() > 5 {
        return Err(bad("Como mucho 5 niveles de etiquetas anidadas"));
    }
    let n = parts.join("/");
    if n.chars().count() > 80 {
        return Err(bad("El nombre de la etiqueta es demasiado largo (máximo 80 caracteres)"));
    }
    Ok(n)
}

fn clean_color(c: Option<String>) -> Result<Option<String>, ApiError> {
    match c.map(|c| c.trim().to_string()).filter(|c| !c.is_empty()) {
        None => Ok(None),
        Some(c) if c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|ch| ch.is_ascii_hexdigit()) => Ok(Some(c.to_lowercase())),
        // Forma corta #rgb (aceptada por la API anterior): se expande.
        Some(c) if c.len() == 4 && c.starts_with('#') && c[1..].chars().all(|ch| ch.is_ascii_hexdigit()) => {
            Ok(Some(c[1..].chars().fold(String::from("#"), |mut s, ch| {
                s.push(ch);
                s.push(ch);
                s
            }).to_lowercase()))
        }
        Some(_) => Err(bad("El color debe tener el formato #rrggbb")),
    }
}

async fn label_json(st: &AppState, user_id: &str, only: Option<&str>) -> ApiResult<Vec<Value>> {
    let mut qb: QueryBuilder<Sqlite> = QueryBuilder::new(
        "SELECT l.id, l.name, l.color, l.visibility,
            (SELECT COUNT(DISTINCT m.thread_id) FROM thread_labels tl JOIN messages m ON m.thread_id = tl.thread_id
              WHERE tl.label_id = l.id AND m.is_read = 0 AND m.folder NOT IN ('trash', 'spam')) AS unread,
            (SELECT COUNT(*) FROM thread_labels tl WHERE tl.label_id = l.id) AS total
         FROM labels l WHERE l.user_id = ",
    );
    qb.push_bind(user_id.to_string());
    if let Some(id) = only {
        qb.push(" AND l.id = ").push_bind(id.to_string());
    }
    qb.push(" ORDER BY l.name COLLATE NOCASE");
    Ok(qb
        .build()
        .fetch_all(&st.db)
        .await?
        .iter()
        .map(|r| {
            json!({
                "id": r.get::<String, _>("id"),
                "name": r.get::<String, _>("name"),
                "color": r.get::<Option<String>, _>("color"),
                "visibility": r.get::<String, _>("visibility"),
                "unread": r.get::<i64, _>("unread"),
                "total": r.get::<i64, _>("total"),
            })
        })
        .collect())
}

pub async fn list_labels(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"labels": label_json(&st, &u.id, None).await?})))
}

/// Crea las etiquetas antecesoras que falten («A/B/C» necesita «A» y «A/B»).
async fn ensure_ancestors(tx: &mut sqlx::Transaction<'_, Sqlite>, user_id: &str, name: &str) -> Result<(), sqlx::Error> {
    let parts: Vec<&str> = name.split('/').collect();
    for i in 1..parts.len() {
        let anc = parts[..i].join("/");
        sqlx::query("INSERT INTO labels (id, user_id, name, color, created_at) VALUES (?, ?, ?, NULL, ?) ON CONFLICT(user_id, name) DO NOTHING")
            .bind(util::new_id("lbl"))
            .bind(user_id)
            .bind(&anc)
            .bind(util::now())
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

#[derive(Deserialize)]
pub struct CreateLabel {
    name: String,
    color: Option<String>,
    visibility: Option<String>,
}

pub async fn create_label(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<CreateLabel>) -> ApiResult<Json<Value>> {
    let name = clean_label_name(&b.name)?;
    let color = clean_color(b.color)?;
    let visibility = b.visibility.unwrap_or_else(|| "show".into());
    if !LABEL_VISIBILITY.contains(&visibility.as_str()) {
        return Err(bad("Visibilidad no válida (show, hide o unread)"));
    }
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM labels WHERE user_id = ?").bind(&u.id).fetch_one(&st.db).await?;
    if count >= 500 {
        return Err(bad("Has llegado al máximo de 500 etiquetas"));
    }
    let id = util::new_id("lbl");
    let mut tx = st.db.begin().await?;
    ensure_ancestors(&mut tx, &u.id, &name).await?;
    let res = sqlx::query("INSERT INTO labels (id, user_id, name, color, visibility, created_at) VALUES (?, ?, ?, ?, ?, ?) ON CONFLICT(user_id, name) DO NOTHING")
        .bind(&id)
        .bind(&u.id)
        .bind(&name)
        .bind(&color)
        .bind(&visibility)
        .bind(util::now())
        .execute(&mut *tx)
        .await?;
    if res.rows_affected() == 0 {
        return Err(conflict("Ya existe una etiqueta con ese nombre"));
    }
    tx.commit().await?;
    st.events.mail(&u.mailbox_id);
    let label = label_json(&st, &u.id, Some(&id)).await?.pop().unwrap_or(Value::Null);
    Ok(Json(json!({"label": label})))
}

#[derive(Deserialize)]
pub struct UpdateLabel {
    name: Option<String>,
    /// `null` quita el color; ausente, no lo cambia.
    #[serde(default, deserialize_with = "double_option")]
    color: Option<Option<String>>,
    visibility: Option<String>,
}

fn double_option<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Ok(Some(Option::deserialize(d)?))
}

/// Cambia nombre (y el de sus subetiquetas), color o visibilidad.
pub async fn update_label(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>, Json(b): Json<UpdateLabel>) -> ApiResult<Json<Value>> {
    let old: String = sqlx::query_scalar("SELECT name FROM labels WHERE id = ? AND user_id = ?")
        .bind(&id)
        .bind(&u.id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| not_found("Etiqueta no encontrada"))?;
    let mut tx = st.db.begin().await?;
    if let Some(name) = &b.name {
        let new = clean_label_name(name)?;
        if new != old {
            if new.starts_with(&format!("{old}/")) {
                return Err(bad("Una etiqueta no puede anidarse dentro de sí misma"));
            }
            let all: Vec<(String, String)> = sqlx::query_as("SELECT id, name FROM labels WHERE user_id = ?").bind(&u.id).fetch_all(&mut *tx).await?;
            let prefix = format!("{old}/");
            let moving: Vec<(String, String)> = all
                .iter()
                .filter(|(_, n)| *n == old || n.starts_with(&prefix))
                .map(|(lid, n)| (lid.clone(), format!("{new}{}", &n[old.len()..])))
                .collect();
            for (lid, n) in &moving {
                if all.iter().any(|(other, on)| on.eq_ignore_ascii_case(n) && other != lid && !moving.iter().any(|(m, _)| m == other)) {
                    return Err(conflict(format!("Ya existe una etiqueta llamada «{n}»")));
                }
            }
            // Dos pasos para no chocar con el índice único durante el cambio.
            for (lid, _) in &moving {
                sqlx::query("UPDATE labels SET name = '\u{1}' || id WHERE id = ?").bind(lid).execute(&mut *tx).await?;
            }
            for (lid, n) in &moving {
                sqlx::query("UPDATE labels SET name = ? WHERE id = ?").bind(n).bind(lid).execute(&mut *tx).await?;
            }
            ensure_ancestors(&mut tx, &u.id, &new).await?;
        }
    }
    if let Some(color) = b.color {
        sqlx::query("UPDATE labels SET color = ? WHERE id = ?").bind(clean_color(color)?).bind(&id).execute(&mut *tx).await?;
    }
    if let Some(v) = &b.visibility {
        if !LABEL_VISIBILITY.contains(&v.as_str()) {
            return Err(bad("Visibilidad no válida (show, hide o unread)"));
        }
        sqlx::query("UPDATE labels SET visibility = ? WHERE id = ?").bind(v).bind(&id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    st.events.mail(&u.mailbox_id);
    let label = label_json(&st, &u.id, Some(&id)).await?.pop().unwrap_or(Value::Null);
    Ok(Json(json!({"label": label})))
}

/// Borra la etiqueta y sus subetiquetas. Las conversaciones no se tocan.
pub async fn delete_label(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let Some(name): Option<String> = sqlx::query_scalar("SELECT name FROM labels WHERE id = ? AND user_id = ?").bind(&id).bind(&u.id).fetch_optional(&st.db).await? else {
        return Ok(ok());
    };
    let all: Vec<(String, String)> = sqlx::query_as("SELECT id, name FROM labels WHERE user_id = ?").bind(&u.id).fetch_all(&st.db).await?;
    let prefix = format!("{name}/");
    let mut tx = st.db.begin().await?;
    for (lid, _) in all.iter().filter(|(lid, n)| *lid == id || n.starts_with(&prefix)) {
        sqlx::query("DELETE FROM labels WHERE id = ? AND user_id = ?").bind(lid).bind(&u.id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    st.events.mail(&u.mailbox_id);
    Ok(ok())
}

// ---------- Estado de conversación: posponer, silenciar, importante, mover a ----------

/// Estado de una conversación para `GET /mail/threads/{id}`.
pub async fn thread_state(st: &AppState, thread_id: &str) -> ApiResult<Value> {
    let r: Option<(bool, bool, Option<i64>)> = sqlx::query_as("SELECT important, muted, snoozed_until FROM threads WHERE id = ?").bind(thread_id).fetch_optional(&st.db).await?;
    let (important, muted, snoozed_until) = r.unwrap_or_default();
    Ok(json!({"important": important, "muted": muted, "snoozed_until": snoozed_until}))
}

#[derive(Deserialize)]
pub struct StateBody {
    thread_ids: Vec<String>,
    action: String,
    until: Option<i64>,
    label_id: Option<String>,
}

/// Hilos de la lista que tienen mensajes en mi buzón.
async fn my_threads(st: &AppState, u: &User, ids: &[String]) -> ApiResult<Vec<String>> {
    if ids.is_empty() {
        return Ok(vec![]);
    }
    if ids.len() > 500 {
        return Err(bad("Demasiadas conversaciones a la vez"));
    }
    let mut qb: QueryBuilder<Sqlite> = QueryBuilder::new("SELECT id FROM threads WHERE mailbox_id = ");
    qb.push_bind(u.mailbox_id.clone()).push(" AND id IN (");
    let mut sep = qb.separated(", ");
    for id in ids {
        sep.push_bind(id.clone());
    }
    qb.push(")");
    Ok(qb.build().fetch_all(&st.db).await?.iter().map(|r| r.get("id")).collect())
}

pub async fn thread_state_action(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<StateBody>) -> ApiResult<Json<Value>> {
    let ids = my_threads(&st, &u, &b.thread_ids).await?;
    let now = util::now();
    let mb = &u.mailbox_id;
    match b.action.as_str() {
        "snooze" => {
            let until = b.until.ok_or_else(|| bad("Falta la hora («until», segundos Unix)"))?;
            if until <= now + 30 {
                return Err(bad("Elige una hora futura para posponer"));
            }
            if until > now + 366 * 86400 {
                return Err(bad("No se puede posponer más de un año"));
            }
            rules::snooze(&st.db, mb, &ids, until).await?;
        }
        "unsnooze" => {
            for id in &ids {
                rules::unsnooze(&st.db, mb, id, None).await?;
            }
        }
        "mute" | "unmute" | "important" | "unimportant" => {
            let (col, val) = match b.action.as_str() {
                "mute" => ("muted", 1),
                "unmute" => ("muted", 0),
                "important" => ("important", 1),
                _ => ("important", 0),
            };
            let mut tx = st.db.begin().await?;
            for id in &ids {
                sqlx::query(sqlx::AssertSqlSafe(format!("UPDATE threads SET {col} = ? WHERE id = ? AND mailbox_id = ?")))
                    .bind(val)
                    .bind(id)
                    .bind(mb)
                    .execute(&mut *tx)
                    .await?;
                if b.action == "mute" {
                    // Silenciar también archiva, como en el correo web habitual.
                    sqlx::query("UPDATE messages SET folder = 'archive' WHERE thread_id = ? AND mailbox_id = ? AND folder = 'inbox'")
                        .bind(id)
                        .bind(mb)
                        .execute(&mut *tx)
                        .await?;
                }
            }
            tx.commit().await?;
        }
        "move_to" => {
            let label = b.label_id.as_deref().ok_or_else(|| bad("Falta label_id"))?;
            let mine: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM labels WHERE id = ? AND user_id = ?)").bind(label).bind(&u.id).fetch_one(&st.db).await?;
            if !mine {
                return Err(not_found("Etiqueta no encontrada"));
            }
            let mut tx = st.db.begin().await?;
            for id in &ids {
                sqlx::query("INSERT INTO thread_labels (thread_id, label_id) VALUES (?, ?) ON CONFLICT DO NOTHING").bind(id).bind(label).execute(&mut *tx).await?;
                sqlx::query("UPDATE messages SET folder = 'archive' WHERE thread_id = ? AND mailbox_id = ? AND folder = 'inbox'")
                    .bind(id)
                    .bind(mb)
                    .execute(&mut *tx)
                    .await?;
            }
            tx.commit().await?;
        }
        _ => return Err(bad("Acción desconocida")),
    }
    for id in &ids {
        sqlx::query("INSERT INTO changes (mailbox_id, entity, entity_id, op, at) VALUES (?, 'thread', ?, 'updated', ?)").bind(mb).bind(id).bind(now).execute(&st.db).await?;
    }
    st.events.mail(mb);
    Ok(Json(json!({"ok": true, "updated": ids.len()})))
}

// ---------- Filtros ----------

const MAX_FILTERS: i64 = 200;

#[derive(Deserialize)]
pub struct FilterBody {
    criteria: Criteria,
    actions: Actions,
    #[serde(default)]
    apply_existing: bool,
}

fn filter_json(id: &str, c: &Criteria, a: &Actions, created_at: i64) -> Value {
    json!({"id": id, "criteria": c, "actions": a, "created_at": created_at})
}

async fn validate_filter(st: &AppState, u: &User, b: FilterBody) -> ApiResult<(Criteria, Actions, bool)> {
    let c = b.criteria.normalized().map_err(bad)?;
    let mut a = b.actions;
    a.label_id = a.label_id.filter(|l| !l.trim().is_empty());
    a.forward_to = a.forward_to.map(|f| util::normalize_address(&f)).filter(|f| !f.is_empty());
    if a.is_empty() {
        return Err(bad("Elige al menos una acción para el filtro"));
    }
    if let Some(l) = &a.label_id {
        let mine: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM labels WHERE id = ? AND user_id = ?)").bind(l).bind(&u.id).fetch_one(&st.db).await?;
        if !mine {
            return Err(bad("La etiqueta elegida no existe"));
        }
    }
    if let Some(f) = &a.forward_to {
        if !rules::forward_allowed(&st.db, u, f).await? {
            return Err(bad("Solo puedes reenviar a direcciones de la organización o a direcciones de reenvío confirmadas (Configuración → Reenvío)"));
        }
    }
    Ok((c, a, b.apply_existing))
}

pub async fn list_filters(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let rows: Vec<(String, String, String, i64)> = sqlx::query_as("SELECT id, criteria, actions, created_at FROM mail_filters WHERE user_id = ? ORDER BY created_at, id")
        .bind(&u.id)
        .fetch_all(&st.db)
        .await?;
    let filters: Vec<Value> = rows
        .into_iter()
        .filter_map(|(id, c, a, at)| Some(filter_json(&id, &serde_json::from_str(&c).ok()?, &serde_json::from_str(&a).ok()?, at)))
        .collect();
    Ok(Json(json!({"filters": filters})))
}

pub async fn create_filter(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<FilterBody>) -> ApiResult<Json<Value>> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mail_filters WHERE user_id = ?").bind(&u.id).fetch_one(&st.db).await?;
    if count >= MAX_FILTERS {
        return Err(bad(format!("Has llegado al máximo de {MAX_FILTERS} filtros")));
    }
    let (c, a, apply) = validate_filter(&st, &u, b).await?;
    let id = util::new_id("flt");
    let now = util::now();
    sqlx::query("INSERT INTO mail_filters (id, user_id, criteria, actions, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?)")
        .bind(&id)
        .bind(&u.id)
        .bind(serde_json::to_string(&c).map_err(anyhow::Error::from)?)
        .bind(serde_json::to_string(&a).map_err(anyhow::Error::from)?)
        .bind(now)
        .bind(now)
        .execute(&st.db)
        .await?;
    let applied = if apply { rules::apply_existing(&st.db, &u, &c, &a).await? } else { 0 };
    if applied > 0 {
        st.events.mail(&u.mailbox_id);
    }
    Ok(Json(json!({"filter": filter_json(&id, &c, &a, now), "applied": applied})))
}

pub async fn update_filter(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>, Json(b): Json<FilterBody>) -> ApiResult<Json<Value>> {
    let created: i64 = sqlx::query_scalar("SELECT created_at FROM mail_filters WHERE id = ? AND user_id = ?")
        .bind(&id)
        .bind(&u.id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| not_found("Filtro no encontrado"))?;
    let (c, a, apply) = validate_filter(&st, &u, b).await?;
    sqlx::query("UPDATE mail_filters SET criteria = ?, actions = ?, updated_at = ? WHERE id = ? AND user_id = ?")
        .bind(serde_json::to_string(&c).map_err(anyhow::Error::from)?)
        .bind(serde_json::to_string(&a).map_err(anyhow::Error::from)?)
        .bind(util::now())
        .bind(&id)
        .bind(&u.id)
        .execute(&st.db)
        .await?;
    let applied = if apply { rules::apply_existing(&st.db, &u, &c, &a).await? } else { 0 };
    if applied > 0 {
        st.events.mail(&u.mailbox_id);
    }
    Ok(Json(json!({"filter": filter_json(&id, &c, &a, created), "applied": applied})))
}

pub async fn delete_filter(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let n = sqlx::query("DELETE FROM mail_filters WHERE id = ? AND user_id = ?").bind(&id).bind(&u.id).execute(&st.db).await?.rows_affected();
    if n == 0 {
        return Err(not_found("Filtro no encontrado"));
    }
    Ok(ok())
}

#[derive(Deserialize)]
pub struct PreviewBody {
    criteria: Criteria,
}

/// Cuántas conversaciones existentes cumplen los criterios (y las 20 primeras).
pub async fn preview_filter(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<PreviewBody>) -> ApiResult<Json<Value>> {
    let c = b.criteria.normalized().map_err(bad)?;
    let found = rules::matching_threads(&st.db, &u.mailbox_id, &c, false).await?;
    let threads: Vec<Value> = found.iter().take(20).map(|(id, s)| json!({"id": id, "subject": s})).collect();
    Ok(Json(json!({"count": found.len(), "threads": threads})))
}

// ---------- Remitentes bloqueados ----------

fn clean_block_address(a: &str) -> Option<String> {
    let a = util::normalize_address(a);
    match a.strip_prefix('@') {
        Some(d) => util::valid_domain(d).then_some(a.clone()),
        None => (a.contains('@') && util::domain_of(&a).is_some_and(|d| util::valid_domain(&d)) && !a.starts_with('@') && a.len() <= 254).then_some(a.clone()),
    }
}

pub async fn list_blocked(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let rows: Vec<(String, String, i64)> = sqlx::query_as("SELECT id, address, created_at FROM blocked_senders WHERE user_id = ? ORDER BY address")
        .bind(&u.id)
        .fetch_all(&st.db)
        .await?;
    let blocked: Vec<Value> = rows.into_iter().map(|(id, address, at)| json!({"id": id, "address": address, "created_at": at})).collect();
    Ok(Json(json!({"blocked": blocked})))
}

#[derive(Deserialize)]
pub struct BlockBody {
    address: String,
    /// Mover a Spam lo que ya está en Recibidos de ese remitente.
    #[serde(default)]
    move_existing: bool,
}

pub async fn block_sender(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<BlockBody>) -> ApiResult<Json<Value>> {
    let address = clean_block_address(&b.address).ok_or_else(|| bad("Escribe una dirección (ana@ejemplo.com) o un dominio (@ejemplo.com)"))?;
    if address == u.email.to_lowercase() {
        return Err(bad("No puedes bloquearte a ti mismo"));
    }
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM blocked_senders WHERE user_id = ?").bind(&u.id).fetch_one(&st.db).await?;
    if count >= 1000 {
        return Err(bad("Has llegado al máximo de 1000 direcciones bloqueadas"));
    }
    let id = util::new_id("blk");
    let now = util::now();
    sqlx::query("INSERT INTO blocked_senders (id, user_id, address, created_at) VALUES (?, ?, ?, ?) ON CONFLICT(user_id, address) DO NOTHING")
        .bind(&id)
        .bind(&u.id)
        .bind(&address)
        .bind(now)
        .execute(&st.db)
        .await?;
    let (id, created_at): (String, i64) = sqlx::query_as("SELECT id, created_at FROM blocked_senders WHERE user_id = ? AND address = ?").bind(&u.id).bind(&address).fetch_one(&st.db).await?;
    let mut moved = 0;
    if b.move_existing {
        let pattern = if address.starts_with('@') { format!("%{address}") } else { address.clone() };
        moved = sqlx::query("UPDATE messages SET folder = 'spam' WHERE mailbox_id = ? AND folder IN ('inbox', 'archive', 'snoozed') AND from_addr LIKE ?")
            .bind(&u.mailbox_id)
            .bind(&pattern)
            .execute(&st.db)
            .await?
            .rows_affected();
        if moved > 0 {
            st.events.mail(&u.mailbox_id);
        }
    }
    Ok(Json(json!({"blocked": {"id": id, "address": address, "created_at": created_at}, "moved": moved})))
}

pub async fn unblock_sender(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let n = sqlx::query("DELETE FROM blocked_senders WHERE id = ? AND user_id = ?").bind(&id).bind(&u.id).execute(&st.db).await?.rows_affected();
    if n == 0 {
        return Err(not_found("No está bloqueado"));
    }
    Ok(ok())
}

// ---------- Reenvío ----------

const CODE_TTL: i64 = 7 * 86400;
const MAX_CODE_ATTEMPTS: i64 = 5;
const RESEND_EVERY: i64 = 60;

fn code_hash(id: &str, code: &str) -> String {
    hex::encode(Sha256::digest(format!("{id}:{}", code.trim()).as_bytes()))
}

async fn forwarding_json(st: &AppState, u: &User) -> ApiResult<Value> {
    let rows: Vec<(String, String, String, i64, Option<i64>, Option<i64>)> = sqlx::query_as(
        "SELECT id, address, status, created_at, verified_at, last_sent_at FROM forwarding_addresses WHERE user_id = ? ORDER BY created_at",
    )
    .bind(&u.id)
    .fetch_all(&st.db)
    .await?;
    let addresses: Vec<Value> = rows
        .into_iter()
        .map(|(id, address, status, created_at, verified_at, last_sent_at)| {
            json!({"id": id, "address": address, "status": status, "created_at": created_at, "verified_at": verified_at, "last_sent_at": last_sent_at})
        })
        .collect();
    let cfg: Option<(bool, Option<String>, String)> = sqlx::query_as("SELECT enabled, address, disposition FROM mail_forwarding WHERE user_id = ?").bind(&u.id).fetch_optional(&st.db).await?;
    let (enabled, address, disposition) = cfg.unwrap_or((false, None, "keep".into()));
    Ok(json!({"enabled": enabled, "address": address, "disposition": disposition, "addresses": addresses}))
}

pub async fn get_forwarding(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    Ok(Json(forwarding_json(&st, &u).await?))
}

#[derive(Deserialize)]
pub struct ForwardingBody {
    enabled: bool,
    address: Option<String>,
    disposition: Option<String>,
}

pub async fn put_forwarding(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<ForwardingBody>) -> ApiResult<Json<Value>> {
    let disposition = b.disposition.unwrap_or_else(|| "keep".into());
    if !["keep", "read", "archive", "trash"].contains(&disposition.as_str()) {
        return Err(bad("Qué hacer con la copia: keep, read, archive o trash"));
    }
    let address = b.address.map(|a| util::normalize_address(&a)).filter(|a| !a.is_empty());
    if b.enabled {
        let Some(a) = &address else { return Err(bad("Elige a qué dirección reenviar")) };
        let verified: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM forwarding_addresses WHERE user_id = ? AND address = ? AND status = 'verified')")
            .bind(&u.id)
            .bind(a)
            .fetch_one(&st.db)
            .await?;
        if !verified {
            return Err(bad("Esa dirección aún no está confirmada. Escribe el código que le enviamos."));
        }
    }
    sqlx::query(
        "INSERT INTO mail_forwarding (user_id, enabled, address, disposition, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(user_id) DO UPDATE SET enabled = ?2, address = ?3, disposition = ?4, updated_at = ?5",
    )
    .bind(&u.id)
    .bind(b.enabled)
    .bind(&address)
    .bind(&disposition)
    .bind(util::now())
    .execute(&st.db)
    .await?;
    Ok(Json(forwarding_json(&st, &u).await?))
}

/// Genera un código nuevo, lo guarda (solo su hash) y lo envía a la dirección.
async fn send_code(st: &AppState, u: &User, id: &str, address: &str) -> ApiResult<()> {
    let code = format!("{:06}", rand::random::<u32>() % 1_000_000);
    let now = util::now();
    sqlx::query("UPDATE forwarding_addresses SET code_hash = ?, code_expires_at = ?, attempts = 0, last_sent_at = ? WHERE id = ?")
        .bind(code_hash(id, &code))
        .bind(now + CODE_TTL)
        .bind(now)
        .bind(id)
        .execute(&st.db)
        .await?;
    let text = format!(
        "{name} ({email}) ha pedido reenviar automáticamente su correo de RustMail a esta dirección ({address}).\n\n\
         Código de confirmación: {code}\n\n\
         Para aceptarlo, {name} debe escribir este código en RustMail → Correo → Configuración → Reenvío. \
         El código caduca en 7 días.\n\n\
         Si no esperabas este mensaje, ignóralo: no se reenviará nada sin el código.",
        name = u.name,
        email = u.email,
    );
    let raw = rules::build_mime(
        "RustMail",
        &u.email,
        address,
        &format!("RustMail: confirma el reenvío del correo de {}", u.email),
        &text,
        None,
        None,
        &[("Auto-Submitted", "auto-generated")],
    )?;
    rules::dispatch_raw(&st.ing, &u.email, &raw, &[address.to_string()]).await?;
    Ok(())
}

#[derive(Deserialize)]
pub struct AddressBody {
    address: String,
}

pub async fn add_forwarding_address(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<AddressBody>) -> ApiResult<Json<Value>> {
    let address = util::normalize_address(&b.address);
    if !util::valid_address(&address) {
        return Err(bad("La dirección no es válida"));
    }
    if address == u.email.to_lowercase() {
        return Err(bad("No puedes reenviar el correo a tu propia dirección"));
    }
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM forwarding_addresses WHERE user_id = ?").bind(&u.id).fetch_one(&st.db).await?;
    if count >= 20 {
        return Err(bad("Has llegado al máximo de 20 direcciones de reenvío"));
    }
    let id = util::new_id("fwd");
    let res = sqlx::query("INSERT INTO forwarding_addresses (id, user_id, address, created_at) VALUES (?, ?, ?, ?) ON CONFLICT(user_id, address) DO NOTHING")
        .bind(&id)
        .bind(&u.id)
        .bind(&address)
        .bind(util::now())
        .execute(&st.db)
        .await?;
    if res.rows_affected() == 0 {
        return Err(conflict("Esa dirección ya está en la lista"));
    }
    send_code(&st, &u, &id, &address).await?;
    Ok(Json(forwarding_json(&st, &u).await?))
}

async fn my_forwarding_address(st: &AppState, u: &User, id: &str) -> ApiResult<(String, String, Option<String>, Option<i64>, i64, Option<i64>)> {
    sqlx::query_as("SELECT address, status, code_hash, code_expires_at, attempts, last_sent_at FROM forwarding_addresses WHERE id = ? AND user_id = ?")
        .bind(id)
        .bind(&u.id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| not_found("Dirección de reenvío no encontrada"))
}

#[derive(Deserialize)]
pub struct CodeBody {
    code: String,
}

pub async fn verify_forwarding_address(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>, Json(b): Json<CodeBody>) -> ApiResult<Json<Value>> {
    let (_, status, hash, expires, attempts, _) = my_forwarding_address(&st, &u, &id).await?;
    if status == "verified" {
        return Ok(Json(forwarding_json(&st, &u).await?));
    }
    if attempts >= MAX_CODE_ATTEMPTS {
        return Err(ApiError(StatusCode::TOO_MANY_REQUESTS, "Demasiados intentos. Pide un código nuevo.".into()));
    }
    if expires.is_none_or(|e| e < util::now()) {
        return Err(bad("El código ha caducado. Pide uno nuevo."));
    }
    sqlx::query("UPDATE forwarding_addresses SET attempts = attempts + 1 WHERE id = ?").bind(&id).execute(&st.db).await?;
    if hash.as_deref() != Some(code_hash(&id, &b.code).as_str()) {
        return Err(bad("El código no es correcto"));
    }
    sqlx::query("UPDATE forwarding_addresses SET status = 'verified', verified_at = ?, code_hash = NULL, code_expires_at = NULL WHERE id = ?")
        .bind(util::now())
        .bind(&id)
        .execute(&st.db)
        .await?;
    Ok(Json(forwarding_json(&st, &u).await?))
}

pub async fn resend_forwarding_code(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let (address, status, _, _, _, last) = my_forwarding_address(&st, &u, &id).await?;
    if status == "verified" {
        return Err(bad("Esa dirección ya está confirmada"));
    }
    if last.is_some_and(|l| util::now() - l < RESEND_EVERY) {
        return Err(ApiError(StatusCode::TOO_MANY_REQUESTS, "Espera un minuto antes de pedir otro código".into()));
    }
    send_code(&st, &u, &id, &address).await?;
    Ok(Json(forwarding_json(&st, &u).await?))
}

pub async fn delete_forwarding_address(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let (address, ..) = my_forwarding_address(&st, &u, &id).await?;
    sqlx::query("DELETE FROM forwarding_addresses WHERE id = ?").bind(&id).execute(&st.db).await?;
    sqlx::query("UPDATE mail_forwarding SET enabled = 0, address = NULL, updated_at = ? WHERE user_id = ? AND address = ?")
        .bind(util::now())
        .bind(&u.id)
        .bind(&address)
        .execute(&st.db)
        .await?;
    Ok(Json(forwarding_json(&st, &u).await?))
}

// ---------- Respuesta automática ----------

fn vacation_json(v: &rules::Vacation) -> Value {
    json!({"vacation": v, "active": v.active_at(util::now())})
}

pub async fn get_vacation(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    Ok(Json(vacation_json(&rules::load_vacation(&st.db, &u.id).await?)))
}

#[derive(Deserialize)]
pub struct VacationBody {
    enabled: bool,
    starts_at: Option<i64>,
    /// Exclusivo: 0:00 del día siguiente al último día.
    ends_at: Option<i64>,
    #[serde(default)]
    subject: String,
    /// HTML con formato básico; se sanea. Si no hay, se usa `text`.
    #[serde(default)]
    html: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    contacts_only: bool,
    #[serde(default)]
    internal_only: bool,
}

pub async fn put_vacation(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<VacationBody>) -> ApiResult<Json<Value>> {
    if b.html.len() > 100_000 || b.text.len() > 50_000 {
        return Err(bad("El mensaje es demasiado largo"));
    }
    let (html, text) = if b.html.trim().is_empty() {
        let t = b.text.trim().to_string();
        let html = t.split('\n').map(|l| l.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")).collect::<Vec<_>>().join("<br>");
        (if t.is_empty() { String::new() } else { html }, t)
    } else {
        let h = rules::clean_rich_html(&b.html);
        let t = rules::html_to_text(&h);
        (h, t)
    };
    if let (Some(s), Some(e)) = (b.starts_at, b.ends_at) {
        if e <= s {
            return Err(bad("El último día debe ser igual o posterior al primero"));
        }
    }
    if b.enabled && text.is_empty() {
        return Err(bad("Escribe el mensaje de la respuesta automática"));
    }
    let v = rules::Vacation {
        enabled: b.enabled,
        starts_at: b.starts_at,
        ends_at: b.ends_at,
        subject: util::truncate_chars(b.subject.trim(), 200),
        html,
        text,
        contacts_only: b.contacts_only,
        internal_only: b.internal_only,
    };
    let mut tx = st.db.begin().await?;
    sqlx::query(
        "INSERT INTO mail_vacation (user_id, enabled, starts_at, ends_at, subject, html, text, contacts_only, internal_only, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT(user_id) DO UPDATE SET enabled = ?2, starts_at = ?3, ends_at = ?4, subject = ?5, html = ?6, text = ?7,
            contacts_only = ?8, internal_only = ?9, updated_at = ?10",
    )
    .bind(&u.id)
    .bind(v.enabled)
    .bind(v.starts_at)
    .bind(v.ends_at)
    .bind(&v.subject)
    .bind(&v.html)
    .bind(&v.text)
    .bind(v.contacts_only)
    .bind(v.internal_only)
    .bind(util::now())
    .execute(&mut *tx)
    .await?;
    // Configuración nueva: quien ya recibió la anterior recibirá la nueva.
    sqlx::query("DELETE FROM vacation_replies WHERE user_id = ?").bind(&u.id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(vacation_json(&v)))
}
