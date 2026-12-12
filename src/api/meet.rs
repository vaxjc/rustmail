//! Meetings over HTTP: rooms and their settings (roles, chat retention), co-hosts, bans, stored chat,
//! recordings and the call's WebSocket. The live state of each call is in `crate::meet`.

use super::{ApiError, ApiResult, AppState, CurrentUser, MaybeUser, bad, not_found, ok, security::Client};
use crate::{
    meet::{self, BanTarget, Breakout, ClientMsg, JoinRequest, Recording, Resume, Role},
    meet_record::{self, ChunkError},
    push,
    users::User,
    util,
};
use axum::{
    Json,
    body::Bytes,
    extract::{
        Path, Query, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::StatusCode,
    response::Response,
};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;

const MAX_WS_MESSAGE: usize = 256 * 1024;
/// Messages of the chat history sent at once.
const CHAT_PAGE: i64 = 200;
const MAX_RETENTION_DAYS: i32 = 3650;

/// A room as stored.
#[derive(sqlx::FromRow)]
struct RoomRow {
    code: String,
    name: String,
    lobby_enabled: bool,
    owner_user_id: String,
    owner_name: String,
    owner_email: String,
    members_are_hosts: bool,
    chat_retention_days: i32,
}

const ROOM_SELECT: &str = "SELECT r.code, r.name, r.lobby_enabled, r.owner_user_id, u.name AS owner_name, u.email AS owner_email,
    r.members_are_hosts, r.chat_retention_days FROM meet_rooms r JOIN users u ON u.id = r.owner_user_id";

async fn room_row(st: &AppState, code: &str) -> ApiResult<Option<RoomRow>> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("{ROOM_SELECT} WHERE r.code = $1"))).bind(code).fetch_optional(&st.db).await?)
}

async fn cohosts(st: &AppState, code: &str) -> ApiResult<HashSet<String>> {
    let ids: Vec<String> = sqlx::query_scalar("SELECT user_id FROM meet_cohosts WHERE room_code = $1").bind(code).fetch_all(&st.db).await?;
    Ok(ids.into_iter().collect())
}

/// Role of an account in a room: the owner and co-hosts are hosts, and so is every member if the room
/// keeps the old behaviour (`members_are_hosts`).
fn role_of(r: &RoomRow, cohosts: &HashSet<String>, user_id: &str) -> Role {
    if user_id == r.owner_user_id || cohosts.contains(user_id) || r.members_are_hosts { Role::Host } else { Role::Member }
}

fn room_json(st: &AppState, r: &RoomRow, me: Option<&str>, cohosts: &HashSet<String>) -> Value {
    let (live, waiting) = st.meet.counts(&r.code);
    let mut v = json!({
        "code": r.code, "name": r.name, "lobby_enabled": r.lobby_enabled,
        "owner": {"name": r.owner_name, "email": r.owner_email},
        "live_count": live, "waiting_count": waiting,
    });
    if let Some(u) = me {
        v["members_are_hosts"] = json!(r.members_are_hosts);
        v["chat_retention_days"] = json!(r.chat_retention_days);
        v["is_owner"] = json!(u == r.owner_user_id);
        v["my_role"] = json!(role_of(r, cohosts, u).as_str());
    }
    v
}

pub async fn list_rooms(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let rows: Vec<RoomRow> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!("{ROOM_SELECT} ORDER BY r.created_at DESC LIMIT 500"))).fetch_all(&st.db).await?;
    let mine: HashSet<String> = sqlx::query_scalar("SELECT room_code FROM meet_cohosts WHERE user_id = $1")
        .bind(&u.id)
        .fetch_all(&st.db)
        .await?
        .into_iter()
        .collect();
    let rooms: Vec<Value> = rows
        .iter()
        .map(|r| {
            let c: HashSet<String> = if mine.contains(&r.code) { HashSet::from([u.id.clone()]) } else { HashSet::new() };
            room_json(&st, r, Some(&u.id), &c)
        })
        .collect();
    Ok(Json(json!({"rooms": rooms})))
}

#[derive(Deserialize)]
pub struct NewRoom {
    name: Option<String>,
    lobby_enabled: Option<bool>,
}

pub async fn create_room(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<NewRoom>) -> ApiResult<Json<Value>> {
    let name = util::truncate_chars(b.name.as_deref().unwrap_or("").trim(), 120);
    let name = if name.is_empty() { format!("{}'s meeting", u.name) } else { name };
    let code = meet::new_room_code();
    sqlx::query("INSERT INTO meet_rooms (code, name, owner_user_id, lobby_enabled, created_at) VALUES ($1, $2, $3, $4, $5)")
        .bind(&code)
        .bind(&name)
        .bind(&u.id)
        .bind(b.lobby_enabled.unwrap_or(true))
        .bind(util::now())
        .execute(&st.db)
        .await?;
    let row = room_row(&st, &code).await?.ok_or_else(|| not_found("Room not found"))?;
    Ok(Json(json!({"room": room_json(&st, &row, Some(&u.id), &HashSet::new())})))
}

pub async fn get_room(State(st): State<AppState>, MaybeUser(u): MaybeUser, Path(code): Path<String>) -> ApiResult<Json<Value>> {
    let row = room_row(&st, &code).await?.ok_or_else(|| not_found("This meeting doesn't exist"))?;
    let c = cohosts(&st, &code).await?;
    Ok(Json(json!({"room": room_json(&st, &row, u.as_ref().map(|u| u.id.as_str()), &c)})))
}

pub async fn delete_room(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(code): Path<String>) -> ApiResult<Json<Value>> {
    let res = sqlx::query("DELETE FROM meet_rooms WHERE code = $1 AND owner_user_id = $2").bind(&code).bind(&u.id).execute(&st.db).await?;
    if res.rows_affected() == 0 {
        return Err(ApiError(StatusCode::FORBIDDEN, "Only the owner can delete the room".into()));
    }
    Ok(ok())
}

/// The room, if `u` owns it (403 otherwise).
async fn owned_room(st: &AppState, u: &User, code: &str) -> ApiResult<RoomRow> {
    let r = room_row(st, code).await?.ok_or_else(|| not_found("This meeting doesn't exist"))?;
    if r.owner_user_id != u.id {
        return Err(ApiError(StatusCode::FORBIDDEN, "Only the room's owner can change this".into()));
    }
    Ok(r)
}

/// The room, if `u` is one of its hosts (403 otherwise).
async fn hosted_room(st: &AppState, u: &User, code: &str) -> ApiResult<(RoomRow, HashSet<String>)> {
    let r = room_row(st, code).await?.ok_or_else(|| not_found("This meeting doesn't exist"))?;
    let c = cohosts(st, code).await?;
    if role_of(&r, &c, &u.id) != Role::Host {
        return Err(ApiError(StatusCode::FORBIDDEN, "Only the room's hosts can see this".into()));
    }
    Ok((r, c))
}

/// Recomputes the role of everyone signed in to the call after a change of settings or co-hosts.
async fn refresh_roles(st: &AppState, code: &str) -> ApiResult<()> {
    if let Some(r) = room_row(st, code).await? {
        let c = cohosts(st, code).await?;
        st.meet.apply_roles(code, |u| role_of(&r, &c, u));
    }
    Ok(())
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct RoomPatch {
    name: Option<String>,
    lobby_enabled: Option<bool>,
    members_are_hosts: Option<bool>,
    chat_retention_days: Option<i32>,
}

/// `PATCH /meet/rooms/{code}` (owner): name, waiting room, who hosts and how long the chat is kept.
pub async fn update_room(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(code): Path<String>,
    Json(b): Json<RoomPatch>,
) -> ApiResult<Json<Value>> {
    let mut r = owned_room(&st, &u, &code).await?;
    if let Some(n) = b.name {
        let n = util::truncate_chars(n.trim(), 120);
        if n.is_empty() {
            return Err(bad("The room needs a name"));
        }
        r.name = n;
    }
    if let Some(l) = b.lobby_enabled {
        r.lobby_enabled = l;
    }
    if let Some(m) = b.members_are_hosts {
        r.members_are_hosts = m;
    }
    if let Some(d) = b.chat_retention_days {
        if !(0..=MAX_RETENTION_DAYS).contains(&d) {
            return Err(bad(format!("The chat is kept from 0 to {MAX_RETENTION_DAYS} days")));
        }
        r.chat_retention_days = d;
    }
    sqlx::query("UPDATE meet_rooms SET name = $1, lobby_enabled = $2, members_are_hosts = $3, chat_retention_days = $4 WHERE code = $5")
        .bind(&r.name)
        .bind(r.lobby_enabled)
        .bind(r.members_are_hosts)
        .bind(r.chat_retention_days)
        .bind(&code)
        .execute(&st.db)
        .await?;
    if r.chat_retention_days == 0 {
        sqlx::query("DELETE FROM meet_chat WHERE room_code = $1").bind(&code).execute(&st.db).await?;
    }
    refresh_roles(&st, &code).await?;
    let c = cohosts(&st, &code).await?;
    Ok(Json(json!({"room": room_json(&st, &r, Some(&u.id), &c)})))
}

/// `GET /meet/rooms/{code}/people` (hosts): co-hosts and bans.
pub async fn people(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(code): Path<String>) -> ApiResult<Json<Value>> {
    hosted_room(&st, &u, &code).await?;
    let co: Vec<(String, String, String, i64)> = sqlx::query_as(
        "SELECT u.id, u.name, u.email, c.added_at FROM meet_cohosts c JOIN users u ON u.id = c.user_id WHERE c.room_code = $1 ORDER BY u.name",
    )
    .bind(&code)
    .fetch_all(&st.db)
    .await?;
    let bans: Vec<(String, String, Option<String>, bool, i64)> = sqlx::query_as(
        "SELECT b.id, b.name, u.email, b.user_id IS NULL, b.created_at FROM meet_bans b LEFT JOIN users u ON u.id = b.user_id
         WHERE b.room_code = $1 ORDER BY b.created_at DESC",
    )
    .bind(&code)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(json!({
        "cohosts": co.into_iter().map(|(id, name, email, at)| json!({"user_id": id, "name": name, "email": email, "added_at": at})).collect::<Vec<_>>(),
        "bans": bans.into_iter().map(|(id, name, email, guest, at)| json!({"id": id, "name": name, "email": email, "guest": guest, "created_at": at})).collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
pub struct CohostBody {
    email: String,
}

async fn add_cohost_id(st: &AppState, code: &str, user_id: &str) -> ApiResult<()> {
    sqlx::query("INSERT INTO meet_cohosts (room_code, user_id, added_at) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING")
        .bind(code)
        .bind(user_id)
        .bind(util::now())
        .execute(&st.db)
        .await?;
    Ok(())
}

/// `POST /meet/rooms/{code}/cohosts` (owner): makes an account of the organization a co-host.
pub async fn add_cohost(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(code): Path<String>,
    Json(b): Json<CohostBody>,
) -> ApiResult<Json<Value>> {
    let r = owned_room(&st, &u, &code).await?;
    let who: Option<(String, String)> = sqlx::query_as("SELECT id, name FROM users WHERE lower(email) = lower($1) AND disabled = FALSE")
        .bind(b.email.trim())
        .fetch_optional(&st.db)
        .await?;
    let Some((id, name)) = who else { return Err(not_found("There's no account with that address")) };
    if id == r.owner_user_id {
        return Err(bad("The owner is already a host"));
    }
    add_cohost_id(&st, &code, &id).await?;
    refresh_roles(&st, &code).await?;
    Ok(Json(json!({"user_id": id, "name": name})))
}

/// `DELETE /meet/rooms/{code}/cohosts/{user_id}` (owner).
pub async fn remove_cohost(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((code, user_id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    owned_room(&st, &u, &code).await?;
    sqlx::query("DELETE FROM meet_cohosts WHERE room_code = $1 AND user_id = $2").bind(&code).bind(&user_id).execute(&st.db).await?;
    refresh_roles(&st, &code).await?;
    Ok(ok())
}

/// `DELETE /meet/rooms/{code}/bans/{id}` (hosts): lets someone come back.
pub async fn remove_ban(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path((code, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    hosted_room(&st, &u, &code).await?;
    let n =
        sqlx::query("DELETE FROM meet_bans WHERE room_code = $1 AND id = $2").bind(&code).bind(&id).execute(&st.db).await?.rows_affected();
    if n == 0 {
        return Err(not_found("That ban doesn't exist"));
    }
    Ok(ok())
}

async fn store_ban(st: &AppState, code: &str, t: &BanTarget, by: Option<&str>) -> anyhow::Result<()> {
    sqlx::query("INSERT INTO meet_bans (id, room_code, user_id, guest_hash, name, ip, banned_by, created_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)")
        .bind(util::new_id("ban"))
        .bind(code)
        .bind(&t.user_id)
        .bind(&t.guest_hash)
        .bind(&t.name)
        .bind(&t.ip)
        .bind(by)
        .bind(util::now())
        .execute(&st.db)
        .await?;
    Ok(())
}

/// Whether someone is banned from the room: by account; a guest by their browser's token or, without
/// one, by the same IP and name.
async fn is_banned(
    st: &AppState,
    code: &str,
    user_id: Option<&str>,
    guest_hash: Option<&str>,
    ip: Option<&str>,
    name: &str,
) -> ApiResult<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM meet_bans WHERE room_code = $1 AND (
            (user_id IS NOT NULL AND user_id = $2)
            OR ($2::text IS NULL AND guest_hash IS NOT NULL AND guest_hash = $3)
            OR ($2::text IS NULL AND ip IS NOT NULL AND ip = $4 AND lower(name) = lower($5))))",
    )
    .bind(code)
    .bind(user_id)
    .bind(guest_hash)
    .bind(ip)
    .bind(name)
    .fetch_one(&st.db)
    .await?)
}

// ---------- Chat ----------

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct ChatQuery {
    /// Messages before this id (older pages).
    before: Option<i64>,
}

type ChatRow = (i64, String, String, String, String, i64);

fn chat_json((id, call_id, kind, name, text, at): ChatRow) -> Value {
    json!({"id": id, "call_id": call_id, "kind": kind, "name": name, "text": text, "at": at})
}

/// Stored messages, oldest first. `call_id` limits them to one call (guests).
async fn chat_page(st: &AppState, code: &str, call_id: Option<&str>, before: Option<i64>) -> anyhow::Result<Vec<Value>> {
    let mut rows: Vec<ChatRow> = sqlx::query_as(
        "SELECT id, call_id, kind, sender_name, text, created_at FROM meet_chat
         WHERE room_code = $1 AND ($2::text IS NULL OR call_id = $2) AND ($3::bigint IS NULL OR id < $3)
         ORDER BY id DESC LIMIT $4",
    )
    .bind(code)
    .bind(call_id)
    .bind(before)
    .bind(CHAT_PAGE)
    .fetch_all(&st.db)
    .await?;
    rows.reverse();
    Ok(rows.into_iter().map(chat_json).collect())
}

/// `GET /meet/rooms/{code}/chat`: the room's stored chat (accounts of the organization).
pub async fn chat(
    State(st): State<AppState>,
    CurrentUser(_u): CurrentUser,
    Path(code): Path<String>,
    Query(q): Query<ChatQuery>,
) -> ApiResult<Json<Value>> {
    room_row(&st, &code).await?.ok_or_else(|| not_found("This meeting doesn't exist"))?;
    Ok(Json(json!({"messages": chat_page(&st, &code, None, q.before).await?})))
}

/// `DELETE /meet/rooms/{code}/chat` (owner): empties the stored chat.
pub async fn clear_chat(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(code): Path<String>) -> ApiResult<Json<Value>> {
    owned_room(&st, &u, &code).await?;
    sqlx::query("DELETE FROM meet_chat WHERE room_code = $1").bind(&code).execute(&st.db).await?;
    Ok(ok())
}

// ---------- Recordings ----------

/// `GET /meet/recordings`: the user's recordings.
pub async fn recordings(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"recordings": meet_record::list(&st.db, &u.id).await?})))
}

#[derive(Deserialize)]
pub struct ChunkQuery {
    seq: i64,
}

/// `POST /meet/recordings/{id}/chunks?seq=N`: a piece of the recording (raw WebM bytes).
pub async fn recording_chunk(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Query(q): Query<ChunkQuery>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    match meet_record::accept_chunk(&st.ing, &u.id, &id, q.seq, &body).await {
        Ok(()) => Ok(ok()),
        Err(ChunkError::NotFound) => Err(not_found("That recording doesn't exist")),
        Err(ChunkError::Closed) => Err(ApiError(StatusCode::CONFLICT, "The recording has already ended".into())),
        Err(ChunkError::TooLarge) => Err(ApiError(StatusCode::PAYLOAD_TOO_LARGE, "The recording is too large".into())),
        Err(ChunkError::Invalid(m)) => Err(bad(m)),
    }
}

async fn own_recording(st: &AppState, u: &User, id: &str) -> ApiResult<()> {
    let found: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM meet_recordings WHERE id = $1 AND user_id = $2)")
        .bind(id)
        .bind(&u.id)
        .fetch_one(&st.db)
        .await?;
    if found { Ok(()) } else { Err(not_found("That recording doesn't exist")) }
}

/// `POST /meet/recordings/{id}/finish`: the browser uploaded everything; it's saved to Drive.
pub async fn recording_finish(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    own_recording(&st, &u, &id).await?;
    // If it's still marked in the call (the host ended it from the page), the room is told.
    if let Some(code) =
        sqlx::query_scalar::<_, String>("SELECT room_code FROM meet_recordings WHERE id = $1").bind(&id).fetch_optional(&st.db).await?
        && st.meet.recording(&code).is_some_and(|r| r.id == id)
    {
        st.meet.clear_recording(&code, &id);
    }
    Ok(Json(json!({"recording": meet_record::finish(&st.ing, &id).await?})))
}

/// `POST /meet/recordings/{id}/discard`: deletes what was uploaded without saving it.
pub async fn recording_discard(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    own_recording(&st, &u, &id).await?;
    if let Some(code) =
        sqlx::query_scalar::<_, String>("SELECT room_code FROM meet_recordings WHERE id = $1").bind(&id).fetch_optional(&st.db).await?
    {
        st.meet.clear_recording(&code, &id);
    }
    if !meet_record::discard(&st.ing, &u.id, &id).await? {
        return Err(ApiError(StatusCode::CONFLICT, "That recording can no longer be discarded".into()));
    }
    Ok(ok())
}

/// `POST /meet/recordings/{id}/retry`: tries again to save a recording that failed.
pub async fn recording_retry(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    own_recording(&st, &u, &id).await?;
    match meet_record::retry(&st.ing, &u.id, &id).await? {
        Some(v) => Ok(Json(json!({"recording": v}))),
        None => Err(ApiError(StatusCode::CONFLICT, "Only a recording that failed can be retried".into())),
    }
}

pub async fn ice(State(st): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"ice_servers": super::admin::ice_servers(&st).await?})))
}

// ---------- The call ----------

#[derive(Deserialize)]
pub struct WsParams {
    name: Option<String>,
    transfer: Option<String>,
    /// Resume token from an earlier connection (reconnection without the waiting room).
    resume: Option<String>,
    /// Random token the guest's browser keeps per room (to recognise it if banned).
    guest: Option<String>,
}

/// Who connects, decided before the upgrade.
struct Joiner {
    room: RoomRow,
    role: Role,
    owner: bool,
    name: String,
    user_id: Option<String>,
    guest_hash: Option<String>,
    ip: Option<String>,
    resume: Option<(Resume, String)>,
}

type SeatRow = (String, String, Option<String>, String, Option<String>, i64);
type LiveRow = (String, i64, String, Option<String>, Option<String>);

/// A seat that can be resumed with `token` by this person: (resume data, name).
async fn find_seat(st: &AppState, code: &str, token: &str, user_id: Option<&str>) -> ApiResult<Option<(Resume, String)>> {
    let row: Option<SeatRow> = sqlx::query_as(
        "SELECT participant_id, name, user_id, state, space, since FROM meet_seats
         WHERE token_hash = $1 AND room_code = $2 AND (expires_at IS NULL OR expires_at > $3)",
    )
    .bind(meet::token_hash(token))
    .bind(code)
    .bind(util::now())
    .fetch_optional(&st.db)
    .await?;
    Ok(row
        .filter(|r| r.2.as_deref() == user_id)
        .map(|(participant_id, name, _, state, space, since)| (Resume { participant_id, joined: state == "joined", space, since }, name)))
}

/// After a restart, the call is rebuilt from the database before the first person comes back.
async fn restore_call(st: &AppState, code: &str) -> ApiResult<()> {
    if st.meet.counts(code) != (0, 0) {
        return Ok(());
    }
    let live: Option<LiveRow> =
        sqlx::query_as("SELECT call_id, started_at, breakouts, recording_id, recording_by FROM meet_live WHERE room_code = $1")
            .bind(code)
            .fetch_optional(&st.db)
            .await?;
    let Some((call_id, started_at, breakouts, rec_id, rec_by)) = live else { return Ok(()) };
    let breakouts: Vec<Breakout> = serde_json::from_str(&breakouts).unwrap_or_default();
    let mut recording = None;
    if let (Some(id), Some(by)) = (rec_id, rec_by) {
        let owner: Option<String> = sqlx::query_scalar("SELECT user_id FROM meet_recordings WHERE id = $1 AND status = 'recording'")
            .bind(&id)
            .fetch_optional(&st.db)
            .await?;
        recording = owner.map(|user_id| Recording { id, by, by_id: None, user_id });
    }
    st.meet.restore(code, &call_id, started_at, breakouts, recording);
    Ok(())
}

pub async fn socket(
    State(st): State<AppState>,
    MaybeUser(user): MaybeUser,
    Client(client): Client,
    Path(code): Path<String>,
    Query(p): Query<WsParams>,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    let room = room_row(&st, &code).await?.ok_or_else(|| not_found("This meeting doesn't exist"))?;
    let user_id = user.as_ref().map(|u| u.id.clone());
    let resume = match p.resume.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => find_seat(&st, &code, t, user_id.as_deref()).await?.map(|(r, name)| (r, name, t.to_string())),
        None => None,
    };
    let name = match (&user, &resume) {
        (Some(u), _) => u.name.clone(),
        (None, Some((_, n, _))) => n.clone(),
        (None, None) => p.name.clone().unwrap_or_default(),
    };
    if user.is_none() && name.trim().is_empty() {
        return Err(bad("Enter your name to join"));
    }
    let guest_hash = if user.is_none() { p.guest.as_deref().and_then(|g| meet::guest_hash(&code, g)) } else { None };
    let owner = user_id.as_deref() == Some(room.owner_user_id.as_str());
    if !owner && is_banned(&st, &code, user_id.as_deref(), guest_hash.as_deref(), client.ip.as_deref(), &meet::clean_name(&name)).await? {
        return Err(ApiError(StatusCode::FORBIDDEN, "You can't join this call".into()));
    }
    let role = match &user_id {
        Some(u) => role_of(&room, &cohosts(&st, &code).await?, u),
        None => Role::Guest,
    };
    restore_call(&st, &code).await?;
    let joiner = Joiner { room, role, owner, name, user_id, guest_hash, ip: client.ip, resume: resume.map(|(r, _, t)| (r, t)) };
    Ok(ws.max_message_size(MAX_WS_MESSAGE).on_upgrade(move |socket| async move {
        let transferred = p.transfer.as_deref().is_some_and(|t| st.meet.take_transfer(t, &code));
        let avatar_url = match &joiner.user_id {
            Some(u) => crate::avatars::url_for(&st.db, u).await.unwrap_or_default(),
            None => None,
        };
        run_socket(st, socket, joiner, transferred, avatar_url).await;
    }))
}

/// Tells the owner and co-hosts who aren't in the call that someone is waiting (Web Push).
async fn notify_lobby(st: &AppState, room: &RoomRow, name: &str) {
    let mut to: Vec<String> = cohosts(st, &room.code).await.map(|c| c.into_iter().collect()).unwrap_or_default();
    to.push(room.owner_user_id.clone());
    for u in to {
        if !st.meet.user_present(&room.code, &u) {
            let notice = push::Notice {
                msg: push::Msg::Lobby { name: meet::clean_name(name), room: room.name.clone() },
                url: format!("/meet/{}", room.code),
                tag: format!("lobby-{}", room.code),
            };
            push::notify(&st.db, &u, notice, false);
        }
    }
}

async fn run_socket(st: AppState, socket: WebSocket, j: Joiner, transferred: bool, avatar_url: Option<String>) {
    let code = j.room.code.clone();
    let room_name = j.room.name.clone();
    let user_id = j.user_id.clone();
    let (resume, token) = match j.resume {
        Some((r, t)) => (Some(r), t),
        None => (None, meet::new_token()),
    };
    let waits = resume.as_ref().is_none_or(|r| !r.joined) && j.role == Role::Guest && j.room.lobby_enabled && !transferred;
    let (mut sink, mut stream) = socket.split();
    let (id, mut rx, conn) = st.meet.join(JoinRequest {
        code: &code,
        room_name: &room_name,
        name: &j.name,
        role: j.role,
        owner: j.owner,
        lobby_enabled: j.room.lobby_enabled,
        transferred,
        avatar_url,
        user_id: user_id.clone(),
        guest_hash: j.guest_hash,
        ip: j.ip,
        store_chat: j.room.chat_retention_days > 0,
        resume: resume.clone(),
        token,
    });
    if waits && resume.is_none() {
        notify_lobby(&st, &j.room, &j.name).await;
    }
    // Replies for this participant only (the hub's channel is owned by the writer).
    let (own_tx, mut own_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let error = |m: &str| json!({"type": "error", "message": m}).to_string();

    // Writer: forwards what the hub sends. If the hub drops the channel (redirected, rejected, kicked), it closes.
    let mut writer = tokio::spawn(async move {
        while let Some(m) = rx.recv().await {
            if sink.send(Message::Text(m.into())).await.is_err() {
                return;
            }
        }
        let _ = sink.send(Message::Close(None)).await;
    });

    loop {
        tokio::select! {
            _ = &mut writer => break,
            Some(e) = own_rx.recv() => st.meet.send_to(&code, &id, &e),
            msg = stream.next() => {
                let Some(Ok(msg)) = msg else { break };
                let text = match msg {
                    Message::Text(t) => t,
                    Message::Close(_) => break,
                    _ => continue,
                };
                let Ok(cm) = serde_json::from_str::<ClientMsg>(text.as_str()) else { continue };
                match &cm {
                    ClientMsg::StartTranscript { template, language } => {
                        if let Err(e) = start_transcript(&st, &code, &room_name, &id, user_id.as_deref(), template, language).await {
                            let _ = own_tx.send(error(&e));
                        }
                        continue;
                    }
                    ClientMsg::StopTranscript {} => {
                        if st.meet.is_host(&code, &id)
                            && let Some(ended) = st.meet.stop_transcript(&code)
                        {
                            crate::meet_ai::finish(&st.db, &st.queue, &ended.id, &ended.attendees).await;
                            st.meet.announce_stopped(&code);
                        }
                        continue;
                    }
                    ClientMsg::StartRecording {} => {
                        if let Err(e) = start_recording(&st, &code, &room_name, &id, user_id.as_deref()).await {
                            let _ = own_tx.send(error(&e));
                        }
                        continue;
                    }
                    ClientMsg::StopRecording {} => {
                        if let Some(rec) = st.meet.stop_recording(&code, &id) {
                            // The recorder's browser uploads what's left and finishes it; if it doesn't, the job does.
                            meet_record::schedule_finish(&st.queue, &rec).await;
                        }
                        continue;
                    }
                    ClientMsg::ChatHistory {} => {
                        let msg = match st.meet.chat_scope(&code, &id) {
                            Some(scope) => {
                                let call = (!scope.earlier_calls).then_some(scope.call_id.as_str());
                                match chat_page(&st, &code, call, None).await {
                                    Ok(m) => json!({"type": "chat_history", "call_id": scope.call_id, "messages": m}),
                                    Err(e) => {
                                        tracing::warn!(error = %e, "could not read the meeting chat");
                                        continue;
                                    }
                                }
                            }
                            None => json!({"type": "chat_history", "messages": []}),
                        };
                        let _ = own_tx.send(msg.to_string());
                        continue;
                    }
                    ClientMsg::SetCohost { id: target, on } => {
                        if let Err(e) = set_cohost(&st, &code, &id, target, *on).await {
                            let _ = own_tx.send(error(&e));
                        }
                        continue;
                    }
                    ClientMsg::Kick { id: target, ban: true } | ClientMsg::Deny { id: target, ban: true } => {
                        if let Some(t) = st.meet.ban_target(&code, &id, target)
                            && let Err(e) = store_ban(&st, &code, &t, user_id.as_deref()).await
                        {
                            tracing::warn!(error = %e, "could not store the ban");
                            let _ = own_tx.send(error("Couldn't ban them. Try again."));
                            continue;
                        }
                    }
                    _ => {}
                }
                let target_exists = match &cm {
                    ClientMsg::Move { code: target, .. } => matches!(room_row(&st, target).await, Ok(Some(_))),
                    _ => false,
                };
                st.meet.handle(&code, &id, cm, target_exists);
            }
        }
    }
    let left = st.meet.leave(&code, &id, conn);
    if let Some(ended) = left.transcript {
        crate::meet_ai::finish(&st.db, &st.queue, &ended.id, &ended.attendees).await;
    }
    if let Some(rec) = left.recording {
        meet_record::schedule_finish(&st.queue, &rec).await;
    }
    writer.abort();
}

/// The owner makes a signed-in participant a co-host (or takes it away), from the call.
async fn set_cohost(st: &AppState, code: &str, from: &str, target: &str, on: bool) -> Result<(), String> {
    if !st.meet.is_owner(code, from) {
        return Err("Only the room's owner can choose co-hosts".into());
    }
    let Some(user) = st.meet.user_of(code, target) else { return Err("Only someone signed in can be a co-host".into()) };
    let res = if on {
        add_cohost_id(st, code, &user).await
    } else {
        sqlx::query("DELETE FROM meet_cohosts WHERE room_code = $1 AND user_id = $2")
            .bind(code)
            .bind(&user)
            .execute(&st.db)
            .await
            .map(|_| ())
            .map_err(Into::into)
    };
    res.map_err(|_| "Couldn't save it. Try again.".to_string())?;
    refresh_roles(st, code).await.map_err(|_| "Couldn't save it. Try again.".to_string())
}

/// A host starts recording in their browser: the recording is created and everyone is told.
async fn start_recording(st: &AppState, code: &str, room_name: &str, id: &str, user_id: Option<&str>) -> Result<(), String> {
    let Some(user_id) = user_id.filter(|_| st.meet.is_host(code, id)) else {
        return Err("Only a host can do that".into());
    };
    if st.meet.recording(code).is_some() {
        return Err("This call is already being recorded".into());
    }
    let rec =
        meet_record::create(&st.db, user_id, code, room_name).await.map_err(|_| "Couldn't start recording. Try again.".to_string())?;
    if !st.meet.start_recording(code, id, &rec) {
        let _ = sqlx::query("DELETE FROM meet_recordings WHERE id = $1").bind(&rec).execute(&st.db).await;
        return Err("This call is already being recorded".into());
    }
    Ok(())
}

/// A host starts transcribing: the transcript is created (checking that transcription is available
/// to them) and the room is told. Errors are for the host.
async fn start_transcript(
    st: &AppState,
    code: &str,
    room_name: &str,
    id: &str,
    user_id: Option<&str>,
    template: &str,
    language: &str,
) -> Result<(), String> {
    let Some(user_id) = user_id.filter(|_| st.meet.is_host(code, id)) else {
        return Err("Only a host can do that".into());
    };
    if st.meet.transcript_id(code).is_some() {
        return Err("This call is already being transcribed".into());
    }
    if !template.trim().is_empty() && crate::meet_ai::template(&st.db, user_id, template.trim()).await.ok().flatten().is_none() {
        return Err("That template doesn't exist".into());
    }
    let (tid, started_at) = crate::meet_ai::create(&st.db, user_id, code, room_name, template, language).await?;
    if !st.meet.start_transcript(code, id, &tid, started_at) {
        let _ = sqlx::query("DELETE FROM meet_transcripts WHERE id = $1").bind(&tid).execute(&st.db).await;
        return Err("This call is already being transcribed".into());
    }
    Ok(())
}
