//! Tareas: listas por usuario («Mis tareas» por defecto), tareas con notas, fecha (y hora opcional),
//! destacadas, orden manual, subtareas de un nivel, repetición y enlaces a una conversación o a un evento.
//!
//! Las fechas son «flotantes» (`AAAA-MM-DD` y `HH:MM` en la hora local del usuario): una tarea para el
//! día 11 es del día 11 en cualquier zona horaria, como en una agenda de papel.
//! Todo se filtra por `user_id`: una tarea ajena es, a todos los efectos, inexistente (404).

use crate::{calendar, db::Db, users::User, util};
use chrono::{Duration, Months, NaiveDate, NaiveTime};
use serde::{Deserialize, Deserializer, Serialize};

pub const DEFAULT_LIST_NAME: &str = "Mis tareas";
pub const MAX_LISTS: i64 = 100;
pub const MAX_TASKS: i64 = 10_000;
const MAX_TITLE: usize = 1_000;
const MAX_NOTES: usize = 20_000;
const MAX_LIST_NAME: usize = 100;
pub const FREQS: [&str; 4] = ["daily", "weekly", "monthly", "yearly"];

/// Error de una operación de tareas.
#[derive(Debug)]
pub enum TaskError {
    NotFound(&'static str),
    Bad(String),
    Internal(anyhow::Error),
}

impl From<sqlx::Error> for TaskError {
    fn from(e: sqlx::Error) -> Self {
        TaskError::Internal(e.into())
    }
}

impl From<anyhow::Error> for TaskError {
    fn from(e: anyhow::Error) -> Self {
        TaskError::Internal(e)
    }
}

fn bad(m: impl Into<String>) -> TaskError {
    TaskError::Bad(m.into())
}

pub type TaskResult<T> = Result<T, TaskError>;

// ---------- Tipos ----------

#[derive(Debug, Serialize, Clone, sqlx::FromRow)]
pub struct TaskList {
    pub id: String,
    pub name: String,
    pub position: i64,
    pub is_default: bool,
    /// Tareas pendientes (sin contar subtareas).
    pub count: i64,
    pub completed_count: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct Repeat {
    /// daily | weekly | monthly | yearly
    pub freq: String,
    /// Cada cuántos días, semanas, meses o años (1–999).
    #[serde(default = "one")]
    pub interval: i64,
}

fn one() -> i64 {
    1
}

#[derive(Debug, Serialize, Clone)]
pub struct Task {
    pub id: String,
    pub list_id: String,
    pub parent_id: Option<String>,
    pub title: String,
    pub notes: String,
    pub due_date: Option<String>,
    pub due_time: Option<String>,
    pub starred: bool,
    pub completed: bool,
    pub completed_at: Option<i64>,
    pub position: i64,
    pub repeat: Option<Repeat>,
    pub thread_id: Option<String>,
    /// Asunto de la conversación enlazada (si sigue existiendo en el buzón del usuario).
    pub thread_subject: Option<String>,
    pub event_id: Option<String>,
    /// Título e inicio del evento enlazado (si el usuario lo sigue viendo).
    pub event_title: Option<String>,
    pub event_start_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: String,
    list_id: String,
    parent_id: Option<String>,
    title: String,
    notes: String,
    due_date: Option<String>,
    due_time: Option<String>,
    starred: bool,
    completed: bool,
    completed_at: Option<i64>,
    position: i64,
    repeat_freq: Option<String>,
    repeat_interval: i64,
    thread_id: Option<String>,
    thread_subject: Option<String>,
    event_id: Option<String>,
    event_title: Option<String>,
    event_start_at: Option<i64>,
    created_at: i64,
    updated_at: i64,
}

impl From<Row> for Task {
    fn from(r: Row) -> Self {
        Task {
            repeat: r.repeat_freq.map(|freq| Repeat { freq, interval: r.repeat_interval }),
            id: r.id,
            list_id: r.list_id,
            parent_id: r.parent_id,
            title: r.title,
            notes: r.notes,
            due_date: r.due_date,
            due_time: r.due_time,
            starred: r.starred,
            completed: r.completed,
            completed_at: r.completed_at,
            position: r.position,
            thread_id: r.thread_id,
            thread_subject: r.thread_subject,
            event_id: r.event_id,
            event_title: r.event_title,
            event_start_at: r.event_start_at,
            created_at: r.created_at,
            updated_at: r.updated_at,
        }
    }
}

/// `SELECT` común: ?1 = user_id, ?2 = mailbox_id, ?3 = email. El asunto y el evento solo se unen si
/// el usuario sigue teniendo acceso a ellos.
macro_rules! select_tasks {
    ($rest:literal) => {
        concat!(
            "SELECT t.id, t.list_id, t.parent_id, t.title, t.notes, t.due_date, t.due_time, t.starred, t.completed,
                    t.completed_at, t.position, t.repeat_freq, t.repeat_interval, t.thread_id, th.subject AS thread_subject,
                    t.event_id, ev.title AS event_title, ev.start_at AS event_start_at, t.created_at, t.updated_at
             FROM tasks t
             LEFT JOIN threads th ON th.id = t.thread_id AND th.mailbox_id = ?2
             LEFT JOIN events ev ON ev.id = t.event_id
                  AND (ev.owner_user_id = t.user_id OR EXISTS (SELECT 1 FROM event_attendees a WHERE a.event_id = ev.id AND a.email = ?3))
             WHERE t.user_id = ?1 ",
            $rest
        )
    };
}

/// Campo que distingue «no enviado» (`None`), `null` (`Some(None)`) y un valor (`Some(Some(v))`).
fn double_option<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}

#[derive(Debug, Deserialize, Default)]
pub struct TaskInput {
    pub title: Option<String>,
    pub notes: Option<String>,
    pub list_id: Option<String>,
    pub parent_id: Option<String>,
    pub due_date: Option<String>,
    pub due_time: Option<String>,
    pub starred: Option<bool>,
    pub repeat: Option<Repeat>,
    pub thread_id: Option<String>,
    pub event_id: Option<String>,
    /// Colocar justo después de esta hermana (por defecto: arriba del todo; las subtareas, al final).
    pub after_id: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub struct TaskPatch {
    pub title: Option<String>,
    pub notes: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    pub due_date: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub due_time: Option<Option<String>>,
    pub starred: Option<bool>,
    #[serde(default, deserialize_with = "double_option")]
    pub repeat: Option<Option<Repeat>>,
    #[serde(default, deserialize_with = "double_option")]
    pub thread_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub event_id: Option<Option<String>>,
    /// Atajo: completar o reabrir (mismo efecto que `/complete` y `/uncomplete`).
    pub completed: Option<bool>,
    /// Atajo: mover a otra lista (arriba del todo, como tarea principal).
    pub list_id: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub struct MoveInput {
    pub list_id: Option<String>,
    /// `null` = tarea principal; un id = subtarea de esa tarea.
    #[serde(default, deserialize_with = "double_option")]
    pub parent_id: Option<Option<String>>,
    /// `null` = la primera; un id = justo después de esa hermana. Sin el campo: se queda donde está
    /// (o arriba del todo si cambia de lista o de tarea madre).
    #[serde(default, deserialize_with = "double_option")]
    pub after_id: Option<Option<String>>,
}

#[derive(Debug, Default)]
pub struct Filter {
    pub list_id: Option<String>,
    pub starred: Option<bool>,
    pub completed: Option<bool>,
    pub due_from: Option<String>,
    pub due_to: Option<String>,
    pub thread_id: Option<String>,
    pub limit: i64,
}

// ---------- Validación ----------

pub fn valid_date(s: &str) -> bool {
    s.len() == 10 && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok()
}

pub fn valid_time(s: &str) -> bool {
    s.len() == 5 && NaiveTime::parse_from_str(s, "%H:%M").is_ok()
}

fn clean_title(t: &str) -> TaskResult<String> {
    let t = t.trim().replace(['\r', '\n'], " ");
    if t.is_empty() {
        return Err(bad("El título no puede estar vacío"));
    }
    Ok(util::truncate_chars(&t, MAX_TITLE))
}

fn clean_notes(n: &str) -> String {
    util::truncate_chars(n.trim_end(), MAX_NOTES)
}

fn check_due(date: Option<&str>, time: Option<&str>) -> TaskResult<()> {
    if let Some(d) = date {
        if !valid_date(d) {
            return Err(bad(format!("Fecha no válida «{d}» (formato AAAA-MM-DD)")));
        }
    }
    if let Some(t) = time {
        if !valid_time(t) {
            return Err(bad(format!("Hora no válida «{t}» (formato HH:MM)")));
        }
        if date.is_none() {
            return Err(bad("Para poner hora, la tarea necesita una fecha"));
        }
    }
    Ok(())
}

fn check_repeat(r: &Repeat) -> TaskResult<()> {
    if !FREQS.contains(&r.freq.as_str()) {
        return Err(bad("La repetición debe ser daily, weekly, monthly o yearly"));
    }
    if !(1..=999).contains(&r.interval) {
        return Err(bad("El intervalo de repetición debe estar entre 1 y 999"));
    }
    Ok(())
}

/// Siguiente fecha de una tarea periódica (los meses cortos se ajustan al último día).
pub fn next_due(date: NaiveDate, r: &Repeat) -> Option<NaiveDate> {
    let n = r.interval.clamp(1, 999);
    match r.freq.as_str() {
        "daily" => date.checked_add_signed(Duration::days(n)),
        "weekly" => date.checked_add_signed(Duration::weeks(n)),
        "monthly" => date.checked_add_months(Months::new(n as u32)),
        "yearly" => date.checked_add_months(Months::new(12 * n as u32)),
        _ => None,
    }
}

async fn check_thread(db: &Db, me: &User, id: &str) -> TaskResult<()> {
    let found: Option<i64> = sqlx::query_scalar("SELECT 1 FROM threads WHERE id = ? AND mailbox_id = ?").bind(id).bind(&me.mailbox_id).fetch_optional(db).await?;
    found.map(|_| ()).ok_or(TaskError::NotFound("Conversación no encontrada"))
}

async fn check_event(db: &Db, me: &User, id: &str) -> TaskResult<()> {
    calendar::get(db, me, id).await?.map(|_| ()).ok_or(TaskError::NotFound("Evento no encontrado"))
}

// ---------- Listas ----------

/// Id de la lista «Mis tareas» del usuario; la crea si aún no existe.
pub async fn ensure_default(db: &Db, me: &User) -> TaskResult<String> {
    let q = "SELECT id FROM task_lists WHERE user_id = ? AND is_default = 1";
    if let Some(id) = sqlx::query_scalar::<_, String>(q).bind(&me.id).fetch_optional(db).await? {
        return Ok(id);
    }
    let now = util::now();
    sqlx::query("INSERT OR IGNORE INTO task_lists (id, user_id, name, position, is_default, created_at, updated_at) VALUES (?, ?, ?, 0, 1, ?, ?)")
        .bind(util::new_id("tl"))
        .bind(&me.id)
        .bind(DEFAULT_LIST_NAME)
        .bind(now)
        .bind(now)
        .execute(db)
        .await?;
    Ok(sqlx::query_scalar::<_, String>(q).bind(&me.id).fetch_one(db).await?)
}

pub async fn lists(db: &Db, me: &User) -> TaskResult<Vec<TaskList>> {
    ensure_default(db, me).await?;
    Ok(sqlx::query_as(
        "SELECT l.id, l.name, l.position, l.is_default,
                (SELECT COUNT(*) FROM tasks t WHERE t.list_id = l.id AND t.parent_id IS NULL AND t.completed = 0) AS count,
                (SELECT COUNT(*) FROM tasks t WHERE t.list_id = l.id AND t.completed = 1) AS completed_count,
                l.created_at, l.updated_at
         FROM task_lists l WHERE l.user_id = ? ORDER BY l.is_default DESC, l.position, l.created_at",
    )
    .bind(&me.id)
    .fetch_all(db)
    .await?)
}

pub async fn get_list(db: &Db, me: &User, id: &str) -> TaskResult<TaskList> {
    lists(db, me).await?.into_iter().find(|l| l.id == id).ok_or(TaskError::NotFound("Lista no encontrada"))
}

fn clean_list_name(n: &str) -> TaskResult<String> {
    let n = n.trim();
    if n.is_empty() {
        return Err(bad("El nombre de la lista no puede estar vacío"));
    }
    Ok(util::truncate_chars(n, MAX_LIST_NAME))
}

pub async fn create_list(db: &Db, me: &User, name: &str) -> TaskResult<TaskList> {
    ensure_default(db, me).await?;
    let name = clean_list_name(name)?;
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM task_lists WHERE user_id = ?").bind(&me.id).fetch_one(db).await?;
    if n >= MAX_LISTS {
        return Err(bad(format!("No puedes tener más de {MAX_LISTS} listas")));
    }
    let id = util::new_id("tl");
    let now = util::now();
    sqlx::query(
        "INSERT INTO task_lists (id, user_id, name, position, is_default, created_at, updated_at)
         VALUES (?, ?, ?, (SELECT COALESCE(MAX(position), 0) + 1 FROM task_lists WHERE user_id = ?), 0, ?, ?)",
    )
    .bind(&id)
    .bind(&me.id)
    .bind(&name)
    .bind(&me.id)
    .bind(now)
    .bind(now)
    .execute(db)
    .await?;
    get_list(db, me, &id).await
}

pub async fn rename_list(db: &Db, me: &User, id: &str, name: &str) -> TaskResult<TaskList> {
    let name = clean_list_name(name)?;
    let n = sqlx::query("UPDATE task_lists SET name = ?, updated_at = ? WHERE id = ? AND user_id = ?")
        .bind(&name)
        .bind(util::now())
        .bind(id)
        .bind(&me.id)
        .execute(db)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(TaskError::NotFound("Lista no encontrada"));
    }
    get_list(db, me, id).await
}

/// Borra la lista y sus tareas. «Mis tareas» no se puede borrar.
pub async fn delete_list(db: &Db, me: &User, id: &str) -> TaskResult<()> {
    let l = get_list(db, me, id).await?;
    if l.is_default {
        return Err(bad("La lista predeterminada no se puede eliminar"));
    }
    sqlx::query("DELETE FROM task_lists WHERE id = ? AND user_id = ?").bind(id).bind(&me.id).execute(db).await?;
    Ok(())
}

/// Borra las tareas completadas de la lista (y sus subtareas). Devuelve cuántas tareas se borraron.
pub async fn clear_completed(db: &Db, me: &User, list_id: &str) -> TaskResult<u64> {
    get_list(db, me, list_id).await?;
    let n: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM tasks WHERE user_id = ?1 AND list_id = ?2
           AND (completed = 1 OR parent_id IN (SELECT id FROM tasks WHERE user_id = ?1 AND list_id = ?2 AND completed = 1))",
    )
    .bind(&me.id)
    .bind(list_id)
    .fetch_one(db)
    .await?;
    sqlx::query("DELETE FROM tasks WHERE user_id = ? AND list_id = ? AND completed = 1").bind(&me.id).bind(list_id).execute(db).await?;
    Ok(n as u64)
}

// ---------- Tareas ----------

pub async fn get(db: &Db, me: &User, id: &str) -> TaskResult<Task> {
    let row: Option<Row> = sqlx::query_as(select_tasks!("AND t.id = ?4"))
        .bind(&me.id)
        .bind(&me.mailbox_id)
        .bind(&me.email)
        .bind(id)
        .fetch_optional(db)
        .await?;
    row.map(Task::from).ok_or(TaskError::NotFound("Tarea no encontrada"))
}

pub async fn list(db: &Db, me: &User, f: &Filter) -> TaskResult<Vec<Task>> {
    let rows: Vec<Row> = sqlx::query_as(select_tasks!(
        "AND (?4 IS NULL OR t.list_id = ?4)
           AND (?5 IS NULL OR t.starred = ?5)
           AND (?6 IS NULL OR t.completed = ?6)
           AND (?7 IS NULL OR t.due_date >= ?7)
           AND (?8 IS NULL OR t.due_date <= ?8)
           AND (?9 IS NULL OR t.thread_id = ?9)
         ORDER BY t.list_id, t.parent_id IS NOT NULL, t.position, t.created_at
         LIMIT ?10"
    ))
    .bind(&me.id)
    .bind(&me.mailbox_id)
    .bind(&me.email)
    .bind(&f.list_id)
    .bind(f.starred)
    .bind(f.completed)
    .bind(&f.due_from)
    .bind(&f.due_to)
    .bind(&f.thread_id)
    .bind(f.limit)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(Task::from).collect())
}

/// Hermanas ordenadas (misma lista y misma madre), sin `except`.
async fn siblings(db: &Db, me: &User, list_id: &str, parent_id: Option<&str>, except: &str) -> TaskResult<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM tasks WHERE user_id = ? AND list_id = ? AND parent_id IS ? AND id != ? ORDER BY position, created_at",
    )
    .bind(&me.id)
    .bind(list_id)
    .bind(parent_id)
    .bind(except)
    .fetch_all(db)
    .await?)
}

/// Reescribe las posiciones 0..n de las hermanas en el orden dado.
async fn renumber(db: &Db, me: &User, ids: &[String]) -> TaskResult<()> {
    let mut tx = db.begin().await?;
    for (i, id) in ids.iter().enumerate() {
        sqlx::query("UPDATE tasks SET position = ? WHERE id = ? AND user_id = ?").bind(i as i64).bind(id).bind(&me.id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// La tarea madre de una subtarea: propia, principal (un solo nivel) y en la lista indicada.
async fn check_parent(db: &Db, me: &User, parent_id: &str) -> TaskResult<Task> {
    let p = get(db, me, parent_id).await.map_err(|e| match e {
        TaskError::NotFound(_) => TaskError::NotFound("Tarea madre no encontrada"),
        e => e,
    })?;
    if p.parent_id.is_some() {
        return Err(bad("Las subtareas no pueden tener subtareas"));
    }
    Ok(p)
}

pub async fn create(db: &Db, me: &User, input: TaskInput) -> TaskResult<Task> {
    let title = clean_title(input.title.as_deref().unwrap_or(""))?;
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tasks WHERE user_id = ?").bind(&me.id).fetch_one(db).await?;
    if n >= MAX_TASKS {
        return Err(bad(format!("No puedes tener más de {MAX_TASKS} tareas; borra las completadas")));
    }
    let due_date = input.due_date.filter(|d| !d.trim().is_empty()).map(|d| d.trim().to_string());
    let due_time = input.due_time.filter(|d| !d.trim().is_empty()).map(|d| d.trim().to_string());
    check_due(due_date.as_deref(), due_time.as_deref())?;
    if let Some(r) = &input.repeat {
        check_repeat(r)?;
    }
    let parent = match input.parent_id.as_deref().filter(|p| !p.is_empty()) {
        Some(p) => Some(check_parent(db, me, p).await?),
        None => None,
    };
    let list_id = match (&parent, input.list_id.as_deref().filter(|l| !l.is_empty())) {
        (Some(p), _) => p.list_id.clone(),
        (None, Some(l)) => get_list(db, me, l).await?.id,
        (None, None) => ensure_default(db, me).await?,
    };
    if let Some(t) = input.thread_id.as_deref().filter(|t| !t.is_empty()) {
        check_thread(db, me, t).await?;
    }
    if let Some(e) = input.event_id.as_deref().filter(|e| !e.is_empty()) {
        check_event(db, me, e).await?;
    }
    let parent_id = parent.as_ref().map(|p| p.id.clone());
    // Las principales nuevas van arriba; las subtareas, al final de las de su madre.
    let sql = if parent_id.is_some() {
        "SELECT COALESCE(MAX(position), -1) + 1 FROM tasks WHERE user_id = ? AND list_id = ? AND parent_id IS ?"
    } else {
        "SELECT COALESCE(MIN(position), 1) - 1 FROM tasks WHERE user_id = ? AND list_id = ? AND parent_id IS ?"
    };
    let position: i64 = sqlx::query_scalar(sql)
    .bind(&me.id)
    .bind(&list_id)
    .bind(&parent_id)
    .fetch_one(db)
    .await?;
    let id = util::new_id("tsk");
    let now = util::now();
    sqlx::query(
        "INSERT INTO tasks (id, user_id, list_id, parent_id, title, notes, due_date, due_time, starred, completed, position,
                            repeat_freq, repeat_interval, thread_id, event_id, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 0, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(&me.id)
    .bind(&list_id)
    .bind(&parent_id)
    .bind(&title)
    .bind(clean_notes(input.notes.as_deref().unwrap_or("")))
    .bind(&due_date)
    .bind(&due_time)
    .bind(input.starred.unwrap_or(false))
    .bind(position)
    .bind(input.repeat.as_ref().map(|r| r.freq.clone()))
    .bind(input.repeat.as_ref().map(|r| r.interval).unwrap_or(1))
    .bind(input.thread_id.filter(|t| !t.is_empty()))
    .bind(input.event_id.filter(|e| !e.is_empty()))
    .bind(now)
    .bind(now)
    .execute(db)
    .await?;
    if let Some(after) = input.after_id.filter(|a| !a.is_empty()) {
        move_task(db, me, &id, MoveInput { list_id: None, parent_id: None, after_id: Some(Some(after)) }).await?;
    }
    get(db, me, &id).await
}

pub async fn update(db: &Db, me: &User, id: &str, p: TaskPatch) -> TaskResult<Task> {
    let cur = get(db, me, id).await?;
    let title = match &p.title {
        Some(t) => clean_title(t)?,
        None => cur.title.clone(),
    };
    let notes = p.notes.as_deref().map(clean_notes).unwrap_or(cur.notes.clone());
    let norm = |v: Option<String>| v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let due_date = match p.due_date {
        Some(v) => norm(v),
        None => cur.due_date.clone(),
    };
    let due_time = match p.due_time {
        Some(v) => norm(v),
        // Sin fecha no hay hora.
        None if due_date.is_none() => None,
        None => cur.due_time.clone(),
    };
    check_due(due_date.as_deref(), due_time.as_deref())?;
    let repeat = match p.repeat {
        Some(Some(r)) => {
            check_repeat(&r)?;
            Some(r)
        }
        Some(None) => None,
        None => cur.repeat.clone(),
    };
    let thread_id = match p.thread_id {
        Some(v) => norm(v),
        None => cur.thread_id.clone(),
    };
    if thread_id.is_some() && thread_id != cur.thread_id {
        check_thread(db, me, thread_id.as_deref().unwrap_or_default()).await?;
    }
    let event_id = match p.event_id {
        Some(v) => norm(v),
        None => cur.event_id.clone(),
    };
    if event_id.is_some() && event_id != cur.event_id {
        check_event(db, me, event_id.as_deref().unwrap_or_default()).await?;
    }
    sqlx::query(
        "UPDATE tasks SET title = ?, notes = ?, due_date = ?, due_time = ?, starred = ?, repeat_freq = ?, repeat_interval = ?,
                          thread_id = ?, event_id = ?, updated_at = ?
         WHERE id = ? AND user_id = ?",
    )
    .bind(&title)
    .bind(&notes)
    .bind(&due_date)
    .bind(&due_time)
    .bind(p.starred.unwrap_or(cur.starred))
    .bind(repeat.as_ref().map(|r| r.freq.clone()))
    .bind(repeat.as_ref().map(|r| r.interval).unwrap_or(1))
    .bind(&thread_id)
    .bind(&event_id)
    .bind(util::now())
    .bind(id)
    .bind(&me.id)
    .execute(db)
    .await?;
    if let Some(l) = p.list_id.filter(|l| *l != cur.list_id) {
        move_task(db, me, id, MoveInput { list_id: Some(l), parent_id: Some(None), after_id: None }).await?;
    }
    match p.completed {
        Some(true) if !cur.completed => {
            complete(db, me, id).await?;
        }
        Some(false) if cur.completed => {
            uncomplete(db, me, id).await?;
        }
        _ => {}
    }
    get(db, me, id).await
}

pub async fn delete(db: &Db, me: &User, id: &str) -> TaskResult<()> {
    get(db, me, id).await?;
    // Las subtareas caen con su madre (ON DELETE CASCADE).
    sqlx::query("DELETE FROM tasks WHERE id = ? AND user_id = ?").bind(id).bind(&me.id).execute(db).await?;
    Ok(())
}

/// Mueve o reordena: cambia de lista, de madre (o la saca a principal) y la coloca tras `after_id`.
pub async fn move_task(db: &Db, me: &User, id: &str, m: MoveInput) -> TaskResult<Task> {
    let cur = get(db, me, id).await?;
    let target_parent: Option<Task> = match &m.parent_id {
        Some(Some(p)) => {
            if p == id {
                return Err(bad("Una tarea no puede ser subtarea de sí misma"));
            }
            Some(check_parent(db, me, p).await?)
        }
        Some(None) => None,
        // Sin indicar madre: se conserva si sigue en la misma lista.
        None => match (&cur.parent_id, &m.list_id) {
            (Some(p), None) => Some(get(db, me, p).await?),
            (Some(p), Some(l)) if *l == cur.list_id => Some(get(db, me, p).await?),
            _ => None,
        },
    };
    let list_id = match (&target_parent, &m.list_id) {
        (Some(p), Some(l)) if *l != p.list_id => return Err(bad("La tarea madre está en otra lista")),
        (Some(p), _) => p.list_id.clone(),
        (None, Some(l)) => get_list(db, me, l).await?.id,
        (None, None) => cur.list_id.clone(),
    };
    let parent_id = target_parent.as_ref().map(|p| p.id.clone());
    if parent_id.is_some() {
        let kids: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tasks WHERE parent_id = ? AND user_id = ?").bind(id).bind(&me.id).fetch_one(db).await?;
        if kids > 0 {
            return Err(bad("Una tarea con subtareas no puede ser subtarea de otra"));
        }
    }
    let changed_place = list_id != cur.list_id || parent_id != cur.parent_id;
    let mut order = siblings(db, me, &list_id, parent_id.as_deref(), id).await?;
    let index = match &m.after_id {
        Some(Some(a)) => order.iter().position(|x| x == a).map(|i| i + 1).ok_or_else(|| bad("La tarea de referencia («after_id») no está junto a esta"))?,
        Some(None) => 0,
        None if changed_place => {
            if parent_id.is_some() {
                order.len()
            } else {
                0
            }
        }
        None => return Ok(cur),
    };
    order.insert(index, id.to_string());
    let now = util::now();
    sqlx::query("UPDATE tasks SET list_id = ?, parent_id = ?, updated_at = ? WHERE id = ? AND user_id = ?")
        .bind(&list_id)
        .bind(&parent_id)
        .bind(now)
        .bind(id)
        .bind(&me.id)
        .execute(db)
        .await?;
    if list_id != cur.list_id {
        // Sus subtareas la acompañan.
        sqlx::query("UPDATE tasks SET list_id = ?, updated_at = ? WHERE parent_id = ? AND user_id = ?").bind(&list_id).bind(now).bind(id).bind(&me.id).execute(db).await?;
    }
    renumber(db, me, &order).await?;
    get(db, me, id).await
}

/// Completa la tarea (y sus subtareas). Si se repite, crea la siguiente y le pasa la repetición.
/// Devuelve la tarea y, si la hay, la siguiente.
pub async fn complete(db: &Db, me: &User, id: &str) -> TaskResult<(Task, Option<Task>)> {
    let cur = get(db, me, id).await?;
    if cur.completed {
        return Ok((cur, None));
    }
    let now = util::now();
    let mut tx = db.begin().await?;
    // Condición `completed = 0`: si llegan dos peticiones a la vez, solo una crea la siguiente.
    let done = sqlx::query("UPDATE tasks SET completed = 1, completed_at = ?, repeat_freq = NULL, updated_at = ? WHERE id = ? AND user_id = ? AND completed = 0")
        .bind(now)
        .bind(now)
        .bind(id)
        .bind(&me.id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if done == 0 {
        tx.rollback().await?;
        return Ok((get(db, me, id).await?, None));
    }
    sqlx::query("UPDATE tasks SET completed = 1, completed_at = ?, updated_at = ? WHERE parent_id = ? AND user_id = ? AND completed = 0")
        .bind(now)
        .bind(now)
        .bind(id)
        .bind(&me.id)
        .execute(&mut *tx)
        .await?;
    let mut next_id = None;
    if let Some(r) = &cur.repeat {
        let base = cur.due_date.as_deref().and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()).unwrap_or_else(|| chrono::Utc::now().date_naive());
        let next = next_due(base, r).map(|d| d.format("%Y-%m-%d").to_string());
        let nid = util::new_id("tsk");
        sqlx::query(
            "INSERT INTO tasks (id, user_id, list_id, parent_id, title, notes, due_date, due_time, starred, completed, position,
                                repeat_freq, repeat_interval, thread_id, event_id, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 0, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&nid)
        .bind(&me.id)
        .bind(&cur.list_id)
        .bind(&cur.parent_id)
        .bind(&cur.title)
        .bind(&cur.notes)
        .bind(&next)
        .bind(&cur.due_time)
        .bind(cur.starred)
        .bind(cur.position)
        .bind(&r.freq)
        .bind(r.interval)
        .bind(&cur.thread_id)
        .bind(&cur.event_id)
        .bind(now)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        // Las subtareas se copian, pendientes, en la nueva.
        sqlx::query(
            "INSERT INTO tasks (id, user_id, list_id, parent_id, title, notes, starred, completed, position, repeat_interval, created_at, updated_at)
             SELECT 'tsk_' || lower(hex(randomblob(10))), user_id, list_id, ?, title, notes, starred, 0, position, 1, ?, ?
             FROM tasks WHERE parent_id = ? AND user_id = ?",
        )
        .bind(&nid)
        .bind(now)
        .bind(now)
        .bind(id)
        .bind(&me.id)
        .execute(&mut *tx)
        .await?;
        next_id = Some(nid);
    }
    tx.commit().await?;
    let next = match next_id {
        Some(n) => Some(get(db, me, &n).await?),
        None => None,
    };
    Ok((get(db, me, id).await?, next))
}

/// Reabre la tarea. Si es una subtarea de una madre completada, reabre también la madre.
pub async fn uncomplete(db: &Db, me: &User, id: &str) -> TaskResult<Task> {
    let cur = get(db, me, id).await?;
    let now = util::now();
    sqlx::query("UPDATE tasks SET completed = 0, completed_at = NULL, updated_at = ? WHERE id = ? AND user_id = ?").bind(now).bind(id).bind(&me.id).execute(db).await?;
    if let Some(p) = &cur.parent_id {
        sqlx::query("UPDATE tasks SET completed = 0, completed_at = NULL, updated_at = ? WHERE id = ? AND user_id = ? AND completed = 1").bind(now).bind(p).bind(&me.id).execute(db).await?;
    }
    get(db, me, id).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    fn r(freq: &str, interval: i64) -> Repeat {
        Repeat { freq: freq.into(), interval }
    }

    #[test]
    fn next_dates() {
        assert_eq!(next_due(d("2026-12-30"), &r("daily", 3)), Some(d("2027-01-02")));
        assert_eq!(next_due(d("2026-12-10"), &r("weekly", 2)), Some(d("2026-12-24")));
        assert_eq!(next_due(d("2026-01-31"), &r("monthly", 1)), Some(d("2026-02-28")));
        assert_eq!(next_due(d("2028-02-29"), &r("yearly", 1)), Some(d("2029-02-28")));
        assert_eq!(next_due(d("2026-01-01"), &r("hourly", 1)), None);
    }

    #[test]
    fn validation() {
        assert!(valid_date("2026-12-11") && !valid_date("2026-13-01") && !valid_date("11/12/2026"));
        assert!(valid_time("09:30") && !valid_time("9:30") && !valid_time("25:00"));
        assert!(check_due(None, Some("10:00")).is_err());
        assert!(check_due(Some("2026-12-11"), Some("10:00")).is_ok());
        assert!(check_repeat(&r("weekly", 0)).is_err());
        assert!(check_repeat(&r("weekly", 2)).is_ok());
    }
}
