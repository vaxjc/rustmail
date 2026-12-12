//! Mailbox management: mail preferences, labels (nested, color, visibility), filters,
//! blocked senders, forwarding with confirmation, auto-reply and conversation state
//! (snooze, mute, “Important”, move to label). The delivery logic is in `crate::rules`.

use super::{ApiError, ApiResult, AppState, CurrentUser, bad, conflict, not_found, ok};
use crate::{
    rules::{self, Actions, Criteria},
    users::User,
    util,
};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{Postgres, QueryBuilder, Row};

// ---------- Preferencias ----------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MailPrefs {
    /// 25, 50 or 100 conversations per page.
    pub page_size: i64,
    pub conversation_view: bool,
    /// default | comfortable | compact
    pub density: String,
    /// none | right | below
    pub reading_pane: String,
    /// default | important_first | unread_first | starred_first
    pub inbox_type: String,
    /// Primary / Promotions tabs in the Inbox.
    pub inbox_tabs: bool,
    /// Separate "Notifications" tab (automated / transactional mail). When off, that mail is shown
    /// (and counted) in Primary. Only meaningful with `inbox_tabs`.
    pub notifications_tab: bool,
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
            notifications_tab: true,
            importance_markers: true,
            keyboard_shortcuts: true,
            show_snippets: true,
            desktop_notifications: false,
            time_format: "auto".into(),
        }
    }
}

impl MailPrefs {
    /// Values outside what's allowed → error with the field.
    fn validate(&self) -> Result<(), String> {
        let one_of = |v: &str, ok: &[&str], field: &str| if ok.contains(&v) { Ok(()) } else { Err(format!("Invalid value for {field}")) };
        if ![25, 50, 100].contains(&self.page_size) {
            return Err("The page size must be 25, 50 or 100".into());
        }
        one_of(&self.density, &["default", "comfortable", "compact"], "density")?;
        one_of(&self.reading_pane, &["none", "right", "below"], "reading_pane")?;
        one_of(&self.inbox_type, &["default", "important_first", "unread_first", "starred_first"], "inbox_type")?;
        one_of(&self.time_format, &["auto", "24h", "12h"], "time_format")
    }
}

pub async fn load_prefs(st: &AppState, user_id: &str) -> ApiResult<MailPrefs> {
    let raw: Option<String> =
        sqlx::query_scalar("SELECT prefs FROM mail_prefs WHERE user_id = $1").bind(user_id).fetch_optional(&st.db).await?;
    Ok(raw.and_then(|r| serde_json::from_str::<MailPrefs>(&r).ok()).filter(|p| p.validate().is_ok()).unwrap_or_default())
}

pub async fn get_prefs(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"prefs": load_prefs(&st, &u.id).await?})))
}

/// Partial update: only the fields sent.
pub async fn put_prefs(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(patch): Json<Value>) -> ApiResult<Json<Value>> {
    let Value::Object(patch) = patch else { return Err(bad("A JSON object was expected")) };
    let mut cur = serde_json::to_value(load_prefs(&st, &u.id).await?).map_err(anyhow::Error::from)?;
    for (k, v) in patch {
        if cur.get(&k).is_none() {
            return Err(bad(format!("Unknown preference: {k}")));
        }
        cur[k] = v;
    }
    let prefs: MailPrefs = serde_json::from_value(cur).map_err(|e| bad(format!("Invalid preferences: {e}")))?;
    prefs.validate().map_err(bad)?;
    sqlx::query("INSERT INTO mail_prefs (user_id, prefs, updated_at) VALUES ($1, $2, $3) ON CONFLICT(user_id) DO UPDATE SET prefs = $2, updated_at = $3")
        .bind(&u.id)
        .bind(serde_json::to_string(&prefs).map_err(anyhow::Error::from)?)
        .bind(util::now())
        .execute(&st.db)
        .await?;
    Ok(Json(json!({"prefs": prefs})))
}

// ---------- Etiquetas ----------

const LABEL_VISIBILITY: [&str; 3] = ["show", "hide", "unread"];

/// “Parent / Child ” → “Parent/Child”. Error if it ends up empty or with empty levels.
fn clean_label_name(name: &str) -> Result<String, ApiError> {
    let parts: Vec<String> = name.split('/').map(|p| p.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
    if parts.iter().any(String::is_empty) {
        return Err(bad("The label name can't be empty or have empty levels (Parent/Child)"));
    }
    if parts.len() > 5 {
        return Err(bad("At most 5 levels of nested labels"));
    }
    let n = parts.join("/");
    if n.chars().count() > 80 {
        return Err(bad("The label name is too long (maximum 80 characters)"));
    }
    Ok(n)
}

fn clean_color(c: Option<String>) -> Result<Option<String>, ApiError> {
    match c.map(|c| c.trim().to_string()).filter(|c| !c.is_empty()) {
        None => Ok(None),
        Some(c) if c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|ch| ch.is_ascii_hexdigit()) => Ok(Some(c.to_lowercase())),
        // Short #rgb form (accepted by the previous API): it's expanded.
        Some(c) if c.len() == 4 && c.starts_with('#') && c[1..].chars().all(|ch| ch.is_ascii_hexdigit()) => Ok(Some(
            c[1..]
                .chars()
                .fold(String::from("#"), |mut s, ch| {
                    s.push(ch);
                    s.push(ch);
                    s
                })
                .to_lowercase(),
        )),
        Some(_) => Err(bad("The color must have the #rrggbb format")),
    }
}

async fn label_json(st: &AppState, user_id: &str, only: Option<&str>) -> ApiResult<Vec<Value>> {
    let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(
        "SELECT l.id, l.name, l.color, l.visibility,
            (SELECT COUNT(DISTINCT m.thread_id) FROM thread_labels tl JOIN messages m ON m.thread_id = tl.thread_id
              WHERE tl.label_id = l.id AND m.is_read = FALSE AND m.folder NOT IN ('trash', 'spam')) AS unread,
            (SELECT COUNT(*) FROM thread_labels tl WHERE tl.label_id = l.id) AS total
         FROM labels l WHERE l.user_id = ",
    );
    qb.push_bind(user_id.to_string());
    if let Some(id) = only {
        qb.push(" AND l.id = ").push_bind(id.to_string());
    }
    qb.push(" ORDER BY lower(l.name)");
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

/// Creates the missing ancestor labels (“A/B/C” needs “A” and “A/B”).
async fn ensure_ancestors(tx: &mut sqlx::Transaction<'_, Postgres>, user_id: &str, name: &str) -> Result<(), sqlx::Error> {
    let parts: Vec<&str> = name.split('/').collect();
    for i in 1..parts.len() {
        let anc = parts[..i].join("/");
        sqlx::query(
            "INSERT INTO labels (id, user_id, name, color, created_at) VALUES ($1, $2, $3, NULL, $4) ON CONFLICT(user_id, name) DO NOTHING",
        )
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
        return Err(bad("Invalid visibility (show, hide or unread)"));
    }
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM labels WHERE user_id = $1").bind(&u.id).fetch_one(&st.db).await?;
    if count >= 500 {
        return Err(bad("You've reached the maximum of 500 labels"));
    }
    let id = util::new_id("lbl");
    let mut tx = st.db.begin().await?;
    ensure_ancestors(&mut tx, &u.id, &name).await?;
    let res = sqlx::query("INSERT INTO labels (id, user_id, name, color, visibility, created_at) VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT(user_id, name) DO NOTHING")
        .bind(&id)
        .bind(&u.id)
        .bind(&name)
        .bind(&color)
        .bind(&visibility)
        .bind(util::now())
        .execute(&mut *tx)
        .await?;
    if res.rows_affected() == 0 {
        return Err(conflict("A label with that name already exists"));
    }
    tx.commit().await?;
    st.events.mail(&u.mailbox_id);
    let label = label_json(&st, &u.id, Some(&id)).await?.pop().unwrap_or(Value::Null);
    Ok(Json(json!({"label": label})))
}

#[derive(Deserialize)]
pub struct UpdateLabel {
    name: Option<String>,
    /// `null` removes the color; absent, doesn't change it.
    #[serde(default, deserialize_with = "double_option")]
    color: Option<Option<String>>,
    visibility: Option<String>,
}

fn double_option<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Ok(Some(Option::deserialize(d)?))
}

/// Changes the name (and that of its sublabels), color or visibility.
pub async fn update_label(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Json(b): Json<UpdateLabel>,
) -> ApiResult<Json<Value>> {
    let old: String = sqlx::query_scalar("SELECT name FROM labels WHERE id = $1 AND user_id = $2")
        .bind(&id)
        .bind(&u.id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| not_found("Label not found"))?;
    let mut tx = st.db.begin().await?;
    if let Some(name) = &b.name {
        let new = clean_label_name(name)?;
        if new != old {
            if new.starts_with(&format!("{old}/")) {
                return Err(bad("A label can't be nested inside itself"));
            }
            let all: Vec<(String, String)> =
                sqlx::query_as("SELECT id, name FROM labels WHERE user_id = $1").bind(&u.id).fetch_all(&mut *tx).await?;
            let prefix = format!("{old}/");
            let moving: Vec<(String, String)> = all
                .iter()
                .filter(|(_, n)| *n == old || n.starts_with(&prefix))
                .map(|(lid, n)| (lid.clone(), format!("{new}{}", &n[old.len()..])))
                .collect();
            for (lid, n) in &moving {
                if all.iter().any(|(other, on)| on.eq_ignore_ascii_case(n) && other != lid && !moving.iter().any(|(m, _)| m == other)) {
                    return Err(conflict(format!("A label named “{n}” already exists")));
                }
            }
            // Two steps so as not to collide with the unique index during the change.
            for (lid, _) in &moving {
                sqlx::query("UPDATE labels SET name = '\u{1}' || id WHERE id = $1").bind(lid).execute(&mut *tx).await?;
            }
            for (lid, n) in &moving {
                sqlx::query("UPDATE labels SET name = $1 WHERE id = $2").bind(n).bind(lid).execute(&mut *tx).await?;
            }
            ensure_ancestors(&mut tx, &u.id, &new).await?;
        }
    }
    if let Some(color) = b.color {
        sqlx::query("UPDATE labels SET color = $1 WHERE id = $2").bind(clean_color(color)?).bind(&id).execute(&mut *tx).await?;
    }
    if let Some(v) = &b.visibility {
        if !LABEL_VISIBILITY.contains(&v.as_str()) {
            return Err(bad("Invalid visibility (show, hide or unread)"));
        }
        sqlx::query("UPDATE labels SET visibility = $1 WHERE id = $2").bind(v).bind(&id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    st.events.mail(&u.mailbox_id);
    let label = label_json(&st, &u.id, Some(&id)).await?.pop().unwrap_or(Value::Null);
    Ok(Json(json!({"label": label})))
}

/// Deletes the label and its sublabels. Conversations aren't touched.
pub async fn delete_label(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let Some(name): Option<String> =
        sqlx::query_scalar("SELECT name FROM labels WHERE id = $1 AND user_id = $2").bind(&id).bind(&u.id).fetch_optional(&st.db).await?
    else {
        return Ok(ok());
    };
    let all: Vec<(String, String)> = sqlx::query_as("SELECT id, name FROM labels WHERE user_id = $1").bind(&u.id).fetch_all(&st.db).await?;
    let prefix = format!("{name}/");
    let mut tx = st.db.begin().await?;
    for (lid, _) in all.iter().filter(|(lid, n)| *lid == id || n.starts_with(&prefix)) {
        sqlx::query("DELETE FROM labels WHERE id = $1 AND user_id = $2").bind(lid).bind(&u.id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    st.events.mail(&u.mailbox_id);
    Ok(ok())
}

// ---------- Conversation state: snooze, mute, important, move to ----------

/// A conversation's state for `GET /mail/threads/{id}`.
pub async fn thread_state(st: &AppState, thread_id: &str) -> ApiResult<Value> {
    let r: Option<(bool, bool, Option<i64>)> =
        sqlx::query_as("SELECT important, muted, snoozed_until FROM threads WHERE id = $1").bind(thread_id).fetch_optional(&st.db).await?;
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

/// Threads in the list that have messages in my mailbox.
async fn my_threads(st: &AppState, u: &User, ids: &[String]) -> ApiResult<Vec<String>> {
    if ids.is_empty() {
        return Ok(vec![]);
    }
    if ids.len() > 500 {
        return Err(bad("Too many conversations at once"));
    }
    let mut qb: QueryBuilder<Postgres> = QueryBuilder::new("SELECT id FROM threads WHERE mailbox_id = ");
    qb.push_bind(u.mailbox_id.clone()).push(" AND id IN (");
    let mut sep = qb.separated(", ");
    for id in ids {
        sep.push_bind(id.clone());
    }
    qb.push(")");
    Ok(qb.build().fetch_all(&st.db).await?.iter().map(|r| r.get("id")).collect())
}

pub async fn thread_state_action(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Json(b): Json<StateBody>,
) -> ApiResult<Json<Value>> {
    let ids = my_threads(&st, &u, &b.thread_ids).await?;
    let now = util::now();
    let mb = &u.mailbox_id;
    match b.action.as_str() {
        "snooze" => {
            let until = b.until.ok_or_else(|| bad("Missing the time (“until”, Unix seconds)"))?;
            if until <= now + 30 {
                return Err(bad("Choose a future time to snooze"));
            }
            if until > now + 366 * 86400 {
                return Err(bad("You can't snooze for more than a year"));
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
                "mute" => ("muted", true),
                "unmute" => ("muted", false),
                "important" => ("important", true),
                _ => ("important", false),
            };
            let mut tx = st.db.begin().await?;
            for id in &ids {
                sqlx::query(sqlx::AssertSqlSafe(format!("UPDATE threads SET {col} = $1 WHERE id = $2 AND mailbox_id = $3")))
                    .bind(val)
                    .bind(id)
                    .bind(mb)
                    .execute(&mut *tx)
                    .await?;
                if b.action == "mute" {
                    // Muting also archives, as in typical webmail.
                    sqlx::query("UPDATE messages SET folder = 'archive' WHERE thread_id = $1 AND mailbox_id = $2 AND folder = 'inbox'")
                        .bind(id)
                        .bind(mb)
                        .execute(&mut *tx)
                        .await?;
                }
            }
            tx.commit().await?;
        }
        "move_to" => {
            let label = b.label_id.as_deref().ok_or_else(|| bad("Missing label_id"))?;
            let mine: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM labels WHERE id = $1 AND user_id = $2)")
                .bind(label)
                .bind(&u.id)
                .fetch_one(&st.db)
                .await?;
            if !mine {
                return Err(not_found("Label not found"));
            }
            let mut tx = st.db.begin().await?;
            for id in &ids {
                sqlx::query("INSERT INTO thread_labels (thread_id, label_id) VALUES ($1, $2) ON CONFLICT DO NOTHING")
                    .bind(id)
                    .bind(label)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("UPDATE messages SET folder = 'archive' WHERE thread_id = $1 AND mailbox_id = $2 AND folder = 'inbox'")
                    .bind(id)
                    .bind(mb)
                    .execute(&mut *tx)
                    .await?;
            }
            tx.commit().await?;
        }
        _ => return Err(bad("Unknown action")),
    }
    for id in &ids {
        sqlx::query("INSERT INTO changes (mailbox_id, entity, entity_id, op, at) VALUES ($1, 'thread', $2, 'updated', $3)")
            .bind(mb)
            .bind(id)
            .bind(now)
            .execute(&st.db)
            .await?;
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

fn filter_json(id: &str, c: &Criteria, a: &Actions, created_at: i64, position: i32) -> Value {
    json!({"id": id, "criteria": c, "actions": a, "created_at": created_at, "position": position})
}

async fn validate_filter(st: &AppState, u: &User, b: FilterBody) -> ApiResult<(Criteria, Actions, bool)> {
    let c = b.criteria.normalized().map_err(bad)?;
    let mut a = b.actions;
    a.label_id = a.label_id.filter(|l| !l.trim().is_empty());
    a.forward_to = a.forward_to.map(|f| util::normalize_address(&f)).filter(|f| !f.is_empty());
    if a.is_empty() {
        return Err(bad("Choose at least one action for the filter"));
    }
    if let Some(l) = &a.label_id {
        let mine: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM labels WHERE id = $1 AND user_id = $2)")
            .bind(l)
            .bind(&u.id)
            .fetch_one(&st.db)
            .await?;
        if !mine {
            return Err(bad("The chosen label doesn't exist"));
        }
    }
    if let Some(f) = &a.forward_to {
        if !rules::forward_allowed(&st.db, u, f).await? {
            return Err(bad(
                "You can only forward to addresses in the organization or to confirmed forwarding addresses (Settings → Forwarding)",
            ));
        }
    }
    Ok((c, a, b.apply_existing))
}

/// Filters in the order they apply.
pub async fn list_filters(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let rows: Vec<(String, String, String, i64, i32)> = sqlx::query_as(
        "SELECT id, criteria, actions, created_at, position FROM mail_filters WHERE user_id = $1 ORDER BY position, created_at, id",
    )
    .bind(&u.id)
    .fetch_all(&st.db)
    .await?;
    let filters: Vec<Value> = rows
        .into_iter()
        .filter_map(|(id, c, a, at, pos)| Some(filter_json(&id, &serde_json::from_str(&c).ok()?, &serde_json::from_str(&a).ok()?, at, pos)))
        .collect();
    Ok(Json(json!({"filters": filters})))
}

#[derive(Deserialize)]
pub struct ReorderBody {
    /// Every filter id, in the new order.
    ids: Vec<String>,
}

/// Sets the order filters apply in. `ids` must list each of the user's filters exactly once.
pub async fn reorder_filters(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Json(b): Json<ReorderBody>,
) -> ApiResult<Json<Value>> {
    let mut mine: Vec<String> = sqlx::query_scalar("SELECT id FROM mail_filters WHERE user_id = $1").bind(&u.id).fetch_all(&st.db).await?;
    let mut given = b.ids.clone();
    mine.sort();
    given.sort();
    if mine != given {
        return Err(bad("Send every filter exactly once, in the new order"));
    }
    let mut tx = st.db.begin().await?;
    for (i, id) in b.ids.iter().enumerate() {
        sqlx::query("UPDATE mail_filters SET position = $1 WHERE id = $2 AND user_id = $3")
            .bind(i as i32 + 1)
            .bind(id)
            .bind(&u.id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    list_filters(State(st), CurrentUser(u)).await
}

pub async fn create_filter(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<FilterBody>) -> ApiResult<Json<Value>> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mail_filters WHERE user_id = $1").bind(&u.id).fetch_one(&st.db).await?;
    if count >= MAX_FILTERS {
        return Err(bad(format!("You've reached the maximum of {MAX_FILTERS} filters")));
    }
    let (c, a, apply) = validate_filter(&st, &u, b).await?;
    let id = util::new_id("flt");
    let now = util::now();
    // A new filter goes last.
    let position: i32 = sqlx::query_scalar(
        "INSERT INTO mail_filters (id, user_id, criteria, actions, created_at, updated_at, position)
         VALUES ($1, $2, $3, $4, $5, $6, (SELECT COALESCE(MAX(position), 0) + 1 FROM mail_filters WHERE user_id = $2))
         RETURNING position",
    )
    .bind(&id)
    .bind(&u.id)
    .bind(serde_json::to_string(&c).map_err(anyhow::Error::from)?)
    .bind(serde_json::to_string(&a).map_err(anyhow::Error::from)?)
    .bind(now)
    .bind(now)
    .fetch_one(&st.db)
    .await?;
    let applied = if apply { rules::apply_existing(&st.db, st.ing.blobs.as_ref(), &u, &c, &a).await? } else { 0 };
    if applied > 0 {
        st.events.mail(&u.mailbox_id);
    }
    Ok(Json(json!({"filter": filter_json(&id, &c, &a, now, position), "applied": applied})))
}

pub async fn update_filter(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Json(b): Json<FilterBody>,
) -> ApiResult<Json<Value>> {
    let (created, position): (i64, i32) = sqlx::query_as("SELECT created_at, position FROM mail_filters WHERE id = $1 AND user_id = $2")
        .bind(&id)
        .bind(&u.id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| not_found("Filter not found"))?;
    let (c, a, apply) = validate_filter(&st, &u, b).await?;
    sqlx::query("UPDATE mail_filters SET criteria = $1, actions = $2, updated_at = $3 WHERE id = $4 AND user_id = $5")
        .bind(serde_json::to_string(&c).map_err(anyhow::Error::from)?)
        .bind(serde_json::to_string(&a).map_err(anyhow::Error::from)?)
        .bind(util::now())
        .bind(&id)
        .bind(&u.id)
        .execute(&st.db)
        .await?;
    let applied = if apply { rules::apply_existing(&st.db, st.ing.blobs.as_ref(), &u, &c, &a).await? } else { 0 };
    if applied > 0 {
        st.events.mail(&u.mailbox_id);
    }
    Ok(Json(json!({"filter": filter_json(&id, &c, &a, created, position), "applied": applied})))
}

pub async fn delete_filter(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let n =
        sqlx::query("DELETE FROM mail_filters WHERE id = $1 AND user_id = $2").bind(&id).bind(&u.id).execute(&st.db).await?.rows_affected();
    if n == 0 {
        return Err(not_found("Filter not found"));
    }
    Ok(ok())
}

#[derive(Deserialize)]
pub struct PreviewBody {
    criteria: Criteria,
}

/// How many existing conversations match the criteria (and the first 20).
pub async fn preview_filter(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<PreviewBody>) -> ApiResult<Json<Value>> {
    let c = b.criteria.normalized().map_err(bad)?;
    let found = rules::matching_threads(&st.db, st.ing.blobs.as_ref(), &u.mailbox_id, &c, false).await?;
    let threads: Vec<Value> = found.iter().take(20).map(|(id, s)| json!({"id": id, "subject": s})).collect();
    Ok(Json(json!({"count": found.len(), "threads": threads})))
}

// ---------- Manual categories ----------

#[derive(Deserialize)]
pub struct CategoryBody {
    thread_ids: Vec<String>,
    /// primary | promotions | notifications
    category: String,
    /// Also for future mail from these conversations' senders.
    #[serde(default)]
    remember: bool,
}

/// Moves conversations to another Inbox tab. With `remember`, future mail from their senders
/// (not mine) arrives in that tab too.
pub async fn set_category(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<CategoryBody>) -> ApiResult<Json<Value>> {
    let cat = crate::category::Category::parse(&b.category).ok_or_else(|| bad("Unknown category"))?;
    let ids = my_threads(&st, &u, &b.thread_ids).await?;
    let mb = &u.mailbox_id;
    let now = util::now();
    let mut tx = st.db.begin().await?;
    let mut senders: Vec<String> = Vec::new();
    for id in &ids {
        sqlx::query("UPDATE messages SET category = $1 WHERE thread_id = $2 AND mailbox_id = $3 AND folder <> 'sent'")
            .bind(cat.as_str())
            .bind(id)
            .bind(mb)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO changes (mailbox_id, entity, entity_id, op, at) VALUES ($1, 'thread', $2, 'updated', $3)")
            .bind(mb)
            .bind(id)
            .bind(now)
            .execute(&mut *tx)
            .await?;
        if b.remember {
            let from: Vec<String> = sqlx::query_scalar(
                "SELECT DISTINCT from_addr FROM messages WHERE thread_id = $1 AND mailbox_id = $2 AND folder <> 'sent' AND from_addr <> ''",
            )
            .bind(id)
            .bind(mb)
            .fetch_all(&mut *tx)
            .await?;
            for a in from {
                let a = util::normalize_address(&a);
                if a != u.email.to_lowercase() && !senders.contains(&a) {
                    senders.push(a);
                }
            }
        }
    }
    for a in &senders {
        sqlx::query(
            "INSERT INTO sender_categories (user_id, address, category, created_at) VALUES ($1, $2, $3, $4)
             ON CONFLICT(user_id, address) DO UPDATE SET category = excluded.category, created_at = excluded.created_at",
        )
        .bind(&u.id)
        .bind(a)
        .bind(cat.as_str())
        .bind(now)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    st.events.mail(mb);
    Ok(Json(json!({"ok": true, "updated": ids.len(), "senders": senders})))
}

/// Senders with a chosen tab.
pub async fn list_sender_categories(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let rows: Vec<(String, String, i64)> =
        sqlx::query_as("SELECT address, category, created_at FROM sender_categories WHERE user_id = $1 ORDER BY address")
            .bind(&u.id)
            .fetch_all(&st.db)
            .await?;
    let senders: Vec<Value> = rows.into_iter().map(|(a, c, at)| json!({"address": a, "category": c, "created_at": at})).collect();
    Ok(Json(json!({"senders": senders})))
}

/// Mail from this sender is classified automatically again (what's already in a tab stays there).
pub async fn delete_sender_category(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(address): Path<String>,
) -> ApiResult<Json<Value>> {
    let n = sqlx::query("DELETE FROM sender_categories WHERE user_id = $1 AND address = $2")
        .bind(&u.id)
        .bind(util::normalize_address(&address))
        .execute(&st.db)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(not_found("That sender doesn't have a tab of its own"));
    }
    Ok(ok())
}

// ---------- Blocked senders ----------

fn clean_block_address(a: &str) -> Option<String> {
    let a = util::normalize_address(a);
    match a.strip_prefix('@') {
        Some(d) => util::valid_domain(d).then_some(a.clone()),
        None => (a.contains('@') && util::domain_of(&a).is_some_and(|d| util::valid_domain(&d)) && !a.starts_with('@') && a.len() <= 254)
            .then_some(a.clone()),
    }
}

pub async fn list_blocked(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let rows: Vec<(String, String, i64)> =
        sqlx::query_as("SELECT id, address, created_at FROM blocked_senders WHERE user_id = $1 ORDER BY address")
            .bind(&u.id)
            .fetch_all(&st.db)
            .await?;
    let blocked: Vec<Value> = rows.into_iter().map(|(id, address, at)| json!({"id": id, "address": address, "created_at": at})).collect();
    Ok(Json(json!({"blocked": blocked})))
}

#[derive(Deserialize)]
pub struct BlockBody {
    address: String,
    /// Move to Spam what's already in the Inbox from that sender.
    #[serde(default)]
    move_existing: bool,
}

pub async fn block_sender(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<BlockBody>) -> ApiResult<Json<Value>> {
    let address = clean_block_address(&b.address).ok_or_else(|| bad("Enter an address (ana@example.com) or a domain (@example.com)"))?;
    if address == u.email.to_lowercase() {
        return Err(bad("You can't block yourself"));
    }
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM blocked_senders WHERE user_id = $1").bind(&u.id).fetch_one(&st.db).await?;
    if count >= 1000 {
        return Err(bad("You've reached the maximum of 1000 blocked addresses"));
    }
    let id = util::new_id("blk");
    let now = util::now();
    sqlx::query(
        "INSERT INTO blocked_senders (id, user_id, address, created_at) VALUES ($1, $2, $3, $4) ON CONFLICT(user_id, address) DO NOTHING",
    )
    .bind(&id)
    .bind(&u.id)
    .bind(&address)
    .bind(now)
    .execute(&st.db)
    .await?;
    let (id, created_at): (String, i64) = sqlx::query_as("SELECT id, created_at FROM blocked_senders WHERE user_id = $1 AND address = $2")
        .bind(&u.id)
        .bind(&address)
        .fetch_one(&st.db)
        .await?;
    let mut moved = 0;
    if b.move_existing {
        let pattern = if address.starts_with('@') { format!("%{address}") } else { address.clone() };
        moved = sqlx::query("UPDATE messages SET folder = 'spam' WHERE mailbox_id = $1 AND folder IN ('inbox', 'archive', 'snoozed') AND from_addr ILIKE $2")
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
    let n = sqlx::query("DELETE FROM blocked_senders WHERE id = $1 AND user_id = $2")
        .bind(&id)
        .bind(&u.id)
        .execute(&st.db)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(not_found("It isn't blocked"));
    }
    Ok(ok())
}

// ---------- Forwarding ----------

const CODE_TTL: i64 = 7 * 86400;
const MAX_CODE_ATTEMPTS: i64 = 5;
const RESEND_EVERY: i64 = 60;

fn code_hash(id: &str, code: &str) -> String {
    hex::encode(Sha256::digest(format!("{id}:{}", code.trim()).as_bytes()))
}

async fn forwarding_json(st: &AppState, u: &User) -> ApiResult<Value> {
    let rows: Vec<(String, String, String, i64, Option<i64>, Option<i64>)> = sqlx::query_as(
        "SELECT id, address, status, created_at, verified_at, last_sent_at FROM forwarding_addresses WHERE user_id = $1 ORDER BY created_at",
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
    let cfg: Option<(bool, Option<String>, String)> =
        sqlx::query_as("SELECT enabled, address, disposition FROM mail_forwarding WHERE user_id = $1")
            .bind(&u.id)
            .fetch_optional(&st.db)
            .await?;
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

pub async fn put_forwarding(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Json(b): Json<ForwardingBody>,
) -> ApiResult<Json<Value>> {
    let disposition = b.disposition.unwrap_or_else(|| "keep".into());
    if !["keep", "read", "archive", "trash"].contains(&disposition.as_str()) {
        return Err(bad("What to do with the copy: keep, read, archive or trash"));
    }
    let address = b.address.map(|a| util::normalize_address(&a)).filter(|a| !a.is_empty());
    if b.enabled {
        let Some(a) = &address else { return Err(bad("Choose which address to forward to")) };
        let verified: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM forwarding_addresses WHERE user_id = $1 AND address = $2 AND status = 'verified')",
        )
        .bind(&u.id)
        .bind(a)
        .fetch_one(&st.db)
        .await?;
        if !verified {
            return Err(bad("That address isn't confirmed yet. Enter the code we sent it."));
        }
    }
    sqlx::query(
        "INSERT INTO mail_forwarding (user_id, enabled, address, disposition, updated_at) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT(user_id) DO UPDATE SET enabled = $2, address = $3, disposition = $4, updated_at = $5",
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

/// Generates a new code, stores it (only its hash) and sends it to the address.
async fn send_code(st: &AppState, u: &User, id: &str, address: &str) -> ApiResult<()> {
    let code = format!("{:06}", rand::random::<u32>() % 1_000_000);
    let now = util::now();
    sqlx::query("UPDATE forwarding_addresses SET code_hash = $1, code_expires_at = $2, attempts = 0, last_sent_at = $3 WHERE id = $4")
        .bind(code_hash(id, &code))
        .bind(now + CODE_TTL)
        .bind(now)
        .bind(id)
        .execute(&st.db)
        .await?;
    let text = format!(
        "{name} ({email}) has asked to automatically forward their RustMail mail to this address ({address}).\n\n\
         Confirmation code: {code}\n\n\
         To accept it, {name} must enter this code in RustMail → Mail → Settings → Forwarding. \
         The code expires in 7 days.\n\n\
         If you weren't expecting this message, ignore it: nothing will be forwarded without the code.",
        name = u.name,
        email = u.email,
    );
    let raw = rules::build_mime(
        "RustMail",
        &u.email,
        address,
        &format!("RustMail: confirm mail forwarding for {}", u.email),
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

pub async fn add_forwarding_address(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Json(b): Json<AddressBody>,
) -> ApiResult<Json<Value>> {
    let address = util::normalize_address(&b.address);
    if !util::valid_address(&address) {
        return Err(bad("The address isn't valid"));
    }
    if address == u.email.to_lowercase() {
        return Err(bad("You can't forward mail to your own address"));
    }
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM forwarding_addresses WHERE user_id = $1").bind(&u.id).fetch_one(&st.db).await?;
    if count >= 20 {
        return Err(bad("You've reached the maximum of 20 forwarding addresses"));
    }
    let id = util::new_id("fwd");
    let res = sqlx::query("INSERT INTO forwarding_addresses (id, user_id, address, created_at) VALUES ($1, $2, $3, $4) ON CONFLICT(user_id, address) DO NOTHING")
        .bind(&id)
        .bind(&u.id)
        .bind(&address)
        .bind(util::now())
        .execute(&st.db)
        .await?;
    if res.rows_affected() == 0 {
        return Err(conflict("That address is already on the list"));
    }
    send_code(&st, &u, &id, &address).await?;
    Ok(Json(forwarding_json(&st, &u).await?))
}

async fn my_forwarding_address(
    st: &AppState,
    u: &User,
    id: &str,
) -> ApiResult<(String, String, Option<String>, Option<i64>, i64, Option<i64>)> {
    sqlx::query_as("SELECT address, status, code_hash, code_expires_at, attempts, last_sent_at FROM forwarding_addresses WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(&u.id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| not_found("Forwarding address not found"))
}

#[derive(Deserialize)]
pub struct CodeBody {
    code: String,
}

pub async fn verify_forwarding_address(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Json(b): Json<CodeBody>,
) -> ApiResult<Json<Value>> {
    let (_, status, hash, expires, attempts, _) = my_forwarding_address(&st, &u, &id).await?;
    if status == "verified" {
        return Ok(Json(forwarding_json(&st, &u).await?));
    }
    if attempts >= MAX_CODE_ATTEMPTS {
        return Err(ApiError(StatusCode::TOO_MANY_REQUESTS, "Too many attempts. Request a new code.".into()));
    }
    if expires.is_none_or(|e| e < util::now()) {
        return Err(bad("The code has expired. Request a new one."));
    }
    sqlx::query("UPDATE forwarding_addresses SET attempts = attempts + 1 WHERE id = $1").bind(&id).execute(&st.db).await?;
    if hash.as_deref() != Some(code_hash(&id, &b.code).as_str()) {
        return Err(bad("The code isn't correct"));
    }
    sqlx::query(
        "UPDATE forwarding_addresses SET status = 'verified', verified_at = $1, code_hash = NULL, code_expires_at = NULL WHERE id = $2",
    )
    .bind(util::now())
    .bind(&id)
    .execute(&st.db)
    .await?;
    Ok(Json(forwarding_json(&st, &u).await?))
}

pub async fn resend_forwarding_code(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (address, status, _, _, _, last) = my_forwarding_address(&st, &u, &id).await?;
    if status == "verified" {
        return Err(bad("That address is already confirmed"));
    }
    if last.is_some_and(|l| util::now() - l < RESEND_EVERY) {
        return Err(ApiError(StatusCode::TOO_MANY_REQUESTS, "Wait a minute before requesting another code".into()));
    }
    send_code(&st, &u, &id, &address).await?;
    Ok(Json(forwarding_json(&st, &u).await?))
}

pub async fn delete_forwarding_address(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (address, ..) = my_forwarding_address(&st, &u, &id).await?;
    sqlx::query("DELETE FROM forwarding_addresses WHERE id = $1").bind(&id).execute(&st.db).await?;
    sqlx::query("UPDATE mail_forwarding SET enabled = FALSE, address = NULL, updated_at = $1 WHERE user_id = $2 AND address = $3")
        .bind(util::now())
        .bind(&u.id)
        .bind(&address)
        .execute(&st.db)
        .await?;
    Ok(Json(forwarding_json(&st, &u).await?))
}

// ---------- Auto-reply ----------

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
    /// Exclusive: 0:00 of the day after the last day.
    ends_at: Option<i64>,
    #[serde(default)]
    subject: String,
    /// HTML with basic formatting; it's sanitized. If there isn't any, `text` is used.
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
        return Err(bad("The message is too long"));
    }
    let (html, text) = if b.html.trim().is_empty() {
        let t = b.text.trim().to_string();
        let html =
            t.split('\n').map(|l| l.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")).collect::<Vec<_>>().join("<br>");
        (if t.is_empty() { String::new() } else { html }, t)
    } else {
        let h = rules::clean_rich_html(&b.html);
        let t = rules::html_to_text(&h);
        (h, t)
    };
    if let (Some(s), Some(e)) = (b.starts_at, b.ends_at) {
        if e <= s {
            return Err(bad("The last day must be the same as or after the first"));
        }
    }
    if b.enabled && text.is_empty() {
        return Err(bad("Enter the auto-reply message"));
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
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
         ON CONFLICT(user_id) DO UPDATE SET enabled = $2, starts_at = $3, ends_at = $4, subject = $5, html = $6, text = $7,
            contacts_only = $8, internal_only = $9, updated_at = $10",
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
    // New settings: whoever already received the previous one will receive the new one.
    sqlx::query("DELETE FROM vacation_replies WHERE user_id = $1").bind(&u.id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(vacation_json(&v)))
}
