//! Calendario: eventos propios y aquellos a los que estoy invitado, con reunión opcional.

use crate::{db::Db, meet, users::User, util};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Deserialize, Default)]
pub struct EventInput {
    pub title: Option<String>,
    pub description: Option<String>,
    pub location: Option<String>,
    pub start_at: Option<i64>,
    pub end_at: Option<i64>,
    pub all_day: Option<bool>,
    pub color: Option<String>,
    pub attendees: Option<Vec<String>>,
    pub with_meet: Option<bool>,
}

#[derive(Debug, Serialize, Clone)]
pub struct Attendee {
    pub email: String,
    pub status: String,
}

#[derive(Debug, Serialize, Clone)]
pub struct Event {
    pub id: String,
    pub title: String,
    pub description: Option<String>,
    pub location: Option<String>,
    pub start_at: i64,
    pub end_at: i64,
    pub all_day: bool,
    pub color: Option<String>,
    pub meet_code: Option<String>,
    pub attendees: Vec<Attendee>,
    pub owner: Value,
    pub is_owner: bool,
}

type Row = (String, String, Option<String>, Option<String>, i64, i64, bool, Option<String>, Option<String>, String, String, String);

const SELECT: &str = "SELECT e.id, e.title, e.description, e.location, e.start_at, e.end_at, e.all_day, e.color, e.meet_code,
       u.id, u.name, u.email FROM events e JOIN users u ON u.id = e.owner_user_id";

async fn hydrate(db: &Db, me: &User, rows: Vec<Row>) -> anyhow::Result<Vec<Event>> {
    let mut out = Vec::with_capacity(rows.len());
    for (id, title, description, location, start_at, end_at, all_day, color, meet_code, owner_id, owner_name, owner_email) in rows {
        let attendees: Vec<(String, String)> = sqlx::query_as("SELECT email, status FROM event_attendees WHERE event_id = ? ORDER BY email")
            .bind(&id)
            .fetch_all(db)
            .await?;
        out.push(Event {
            id,
            title,
            description,
            location,
            start_at,
            end_at,
            all_day,
            color,
            meet_code,
            attendees: attendees.into_iter().map(|(email, status)| Attendee { email, status }).collect(),
            owner: json!({"name": owner_name, "email": owner_email}),
            is_owner: owner_id == me.id,
        });
    }
    Ok(out)
}

pub async fn list(db: &Db, me: &User, from: i64, to: i64) -> anyhow::Result<Vec<Event>> {
    let sql = format!(
        "{SELECT} WHERE e.start_at < ?2 AND e.end_at > ?1
           AND (e.owner_user_id = ?3 OR e.id IN (SELECT event_id FROM event_attendees WHERE email = ?4))
         ORDER BY e.start_at LIMIT 2000"
    );
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(from).bind(to).bind(&me.id).bind(&me.email).fetch_all(db).await?;
    hydrate(db, me, rows).await
}

pub async fn get(db: &Db, me: &User, id: &str) -> anyhow::Result<Option<Event>> {
    let sql = format!("{SELECT} WHERE e.id = ?1 AND (e.owner_user_id = ?2 OR e.id IN (SELECT event_id FROM event_attendees WHERE email = ?3))");
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(id).bind(&me.id).bind(&me.email).fetch_all(db).await?;
    Ok(hydrate(db, me, rows).await?.pop())
}

fn validate_times(start: i64, end: i64) -> Result<(), String> {
    if end <= start {
        return Err("La hora de fin debe ser posterior a la de inicio".into());
    }
    if end - start > 366 * 86400 {
        return Err("Un evento no puede durar más de un año".into());
    }
    Ok(())
}

fn clean_attendees(list: &[String], me: &User) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for a in list {
        let a = util::normalize_address(a);
        if a.contains('@') && a != me.email && !out.contains(&a) {
            out.push(a);
        }
    }
    out.truncate(200);
    out
}

/// Crea el evento. Devuelve el evento y la lista de invitados nuevos (para enviarles la invitación).
pub async fn create(db: &Db, me: &User, input: EventInput) -> Result<(Event, Vec<String>), String> {
    let title = input.title.as_deref().map(str::trim).filter(|t| !t.is_empty()).unwrap_or("(Sin título)").to_string();
    let (start, end) = match (input.start_at, input.end_at) {
        (Some(s), Some(e)) => (s, e),
        _ => return Err("Faltan la fecha de inicio o de fin".into()),
    };
    validate_times(start, end)?;
    let meet_code = if input.with_meet.unwrap_or(false) { Some(create_room_for_event(db, me, &title).await.map_err(|e| e.to_string())?) } else { None };
    let id = util::new_id("evt");
    let now = util::now();
    let attendees = clean_attendees(input.attendees.as_deref().unwrap_or(&[]), me);
    let mut tx = db.begin().await.map_err(|e| e.to_string())?;
    sqlx::query(
        "INSERT INTO events (id, owner_user_id, title, description, location, start_at, end_at, all_day, color, meet_code, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(&me.id)
    .bind(&title)
    .bind(&input.description)
    .bind(&input.location)
    .bind(start)
    .bind(end)
    .bind(input.all_day.unwrap_or(false))
    .bind(&input.color)
    .bind(&meet_code)
    .bind(now)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;
    for a in &attendees {
        sqlx::query("INSERT INTO event_attendees (event_id, email) VALUES (?, ?)").bind(&id).bind(a).execute(&mut *tx).await.map_err(|e| e.to_string())?;
    }
    tx.commit().await.map_err(|e| e.to_string())?;
    let ev = get(db, me, &id).await.map_err(|e| e.to_string())?.ok_or("evento perdido")?;
    Ok((ev, attendees))
}

async fn create_room_for_event(db: &Db, me: &User, title: &str) -> anyhow::Result<String> {
    let code = meet::new_room_code();
    sqlx::query("INSERT INTO meet_rooms (code, name, owner_user_id, lobby_enabled, created_at) VALUES (?, ?, ?, 1, ?)")
        .bind(&code)
        .bind(title)
        .bind(&me.id)
        .bind(util::now())
        .execute(db)
        .await?;
    Ok(code)
}

/// Solo el propietario edita. Devuelve el evento y los invitados añadidos.
pub async fn update(db: &Db, me: &User, id: &str, input: EventInput) -> Result<Option<(Event, Vec<String>)>, String> {
    let Some(cur) = get(db, me, id).await.map_err(|e| e.to_string())? else { return Ok(None) };
    if !cur.is_owner {
        return Err("Solo el organizador puede editar el evento".into());
    }
    let start = input.start_at.unwrap_or(cur.start_at);
    let end = input.end_at.unwrap_or(cur.end_at);
    validate_times(start, end)?;
    let meet_code = match (input.with_meet, &cur.meet_code) {
        (Some(true), None) => Some(create_room_for_event(db, me, input.title.as_deref().unwrap_or(&cur.title)).await.map_err(|e| e.to_string())?),
        (Some(false), _) => None,
        (_, existing) => existing.clone(),
    };
    let title = input.title.map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).unwrap_or(cur.title);
    sqlx::query(
        "UPDATE events SET title = ?, description = ?, location = ?, start_at = ?, end_at = ?, all_day = ?, color = ?, meet_code = ?, updated_at = ?
         WHERE id = ?",
    )
    .bind(&title)
    .bind(input.description.or(cur.description))
    .bind(input.location.or(cur.location))
    .bind(start)
    .bind(end)
    .bind(input.all_day.unwrap_or(cur.all_day))
    .bind(input.color.or(cur.color))
    .bind(&meet_code)
    .bind(util::now())
    .bind(id)
    .execute(db)
    .await
    .map_err(|e| e.to_string())?;
    let mut added = Vec::new();
    if let Some(list) = input.attendees {
        let wanted = clean_attendees(&list, me);
        let before: Vec<String> = cur.attendees.iter().map(|a| a.email.clone()).collect();
        sqlx::query("DELETE FROM event_attendees WHERE event_id = ?").bind(id).execute(db).await.map_err(|e| e.to_string())?;
        for a in &wanted {
            // Se conserva la respuesta de quien ya estaba invitado.
            let status = cur.attendees.iter().find(|x| &x.email == a).map(|x| x.status.clone()).unwrap_or_else(|| "needs_action".into());
            sqlx::query("INSERT INTO event_attendees (event_id, email, status) VALUES (?, ?, ?)").bind(id).bind(a).bind(status).execute(db).await.map_err(|e| e.to_string())?;
            if !before.contains(a) {
                added.push(a.clone());
            }
        }
    }
    let ev = get(db, me, id).await.map_err(|e| e.to_string())?.ok_or("evento perdido")?;
    Ok(Some((ev, added)))
}

pub async fn delete(db: &Db, me: &User, id: &str) -> Result<Option<Vec<String>>, String> {
    let Some(cur) = get(db, me, id).await.map_err(|e| e.to_string())? else { return Ok(None) };
    if !cur.is_owner {
        return Err("Solo el organizador puede eliminar el evento".into());
    }
    sqlx::query("DELETE FROM events WHERE id = ?").bind(id).execute(db).await.map_err(|e| e.to_string())?;
    Ok(Some(cur.attendees.into_iter().map(|a| a.email).collect()))
}

/// Texto de la invitación por correo.
pub fn invite_text(ev: &Event, organizer: &User, base_url: &str) -> (String, String) {
    let when = chrono::DateTime::from_timestamp(ev.start_at, 0).map(|d| d.format("%d/%m/%Y %H:%M UTC").to_string()).unwrap_or_default();
    let mut body = format!("{} te ha invitado a un evento.\n\n{}\nCuándo: {when}\n", organizer.name, ev.title);
    if let Some(l) = &ev.location {
        body.push_str(&format!("Dónde: {l}\n"));
    }
    if let Some(code) = &ev.meet_code {
        body.push_str(&format!("Unirse a la videollamada: {base_url}/meet/{code}\n"));
    }
    if let Some(d) = &ev.description {
        body.push_str(&format!("\n{d}\n"));
    }
    (format!("Invitación: {} — {when}", ev.title), body)
}
