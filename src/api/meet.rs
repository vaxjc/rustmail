use super::{bad, not_found, ok, ApiError, ApiResult, AppState, CurrentUser, MaybeUser};
use crate::{
    meet::{self, ClientMsg, JoinRequest, Role},
    util,
};
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, Query, State,
    },
    http::StatusCode,
    response::Response,
    Json,
};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};

const MAX_WS_MESSAGE: usize = 256 * 1024;

type RoomRow = (String, String, bool, String, String);

async fn room_row(st: &AppState, code: &str) -> ApiResult<Option<RoomRow>> {
    Ok(sqlx::query_as(
        "SELECT r.code, r.name, r.lobby_enabled, u.name, u.email FROM meet_rooms r JOIN users u ON u.id = r.owner_user_id WHERE r.code = ?",
    )
    .bind(code)
    .fetch_optional(&st.db)
    .await?)
}

fn room_json(st: &AppState, (code, name, lobby, owner_name, owner_email): RoomRow) -> Value {
    let (live, waiting) = st.meet.counts(&code);
    json!({
        "code": code, "name": name, "lobby_enabled": lobby,
        "owner": {"name": owner_name, "email": owner_email},
        "live_count": live, "waiting_count": waiting,
    })
}

pub async fn list_rooms(State(st): State<AppState>, CurrentUser(_u): CurrentUser) -> ApiResult<Json<Value>> {
    let rows: Vec<RoomRow> = sqlx::query_as(
        "SELECT r.code, r.name, r.lobby_enabled, u.name, u.email FROM meet_rooms r JOIN users u ON u.id = r.owner_user_id ORDER BY r.created_at DESC LIMIT 500",
    )
    .fetch_all(&st.db)
    .await?;
    let rooms: Vec<Value> = rows.into_iter().map(|r| room_json(&st, r)).collect();
    Ok(Json(json!({"rooms": rooms})))
}

#[derive(Deserialize)]
pub struct NewRoom {
    name: Option<String>,
    lobby_enabled: Option<bool>,
}

pub async fn create_room(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<NewRoom>) -> ApiResult<Json<Value>> {
    let name = util::truncate_chars(b.name.as_deref().unwrap_or("").trim(), 120);
    let name = if name.is_empty() { format!("Reunión de {}", u.name) } else { name };
    let code = meet::new_room_code();
    sqlx::query("INSERT INTO meet_rooms (code, name, owner_user_id, lobby_enabled, created_at) VALUES (?, ?, ?, ?, ?)")
        .bind(&code)
        .bind(&name)
        .bind(&u.id)
        .bind(b.lobby_enabled.unwrap_or(true))
        .bind(util::now())
        .execute(&st.db)
        .await?;
    let row = room_row(&st, &code).await?.ok_or_else(|| not_found("Sala no encontrada"))?;
    Ok(Json(json!({"room": room_json(&st, row)})))
}

pub async fn get_room(State(st): State<AppState>, Path(code): Path<String>) -> ApiResult<Json<Value>> {
    let row = room_row(&st, &code).await?.ok_or_else(|| not_found("Esta reunión no existe"))?;
    Ok(Json(json!({"room": room_json(&st, row)})))
}

pub async fn delete_room(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(code): Path<String>) -> ApiResult<Json<Value>> {
    let res = sqlx::query("DELETE FROM meet_rooms WHERE code = ? AND owner_user_id = ?").bind(&code).bind(&u.id).execute(&st.db).await?;
    if res.rows_affected() == 0 {
        return Err(ApiError(StatusCode::FORBIDDEN, "Solo el propietario puede eliminar la sala".into()));
    }
    Ok(ok())
}

pub async fn ice(State(st): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"ice_servers": super::admin::ice_servers(&st).await?})))
}

#[derive(Deserialize)]
pub struct WsParams {
    name: Option<String>,
    transfer: Option<String>,
}

pub async fn socket(
    State(st): State<AppState>,
    MaybeUser(user): MaybeUser,
    Path(code): Path<String>,
    Query(p): Query<WsParams>,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    let (code, room_name, lobby, _, _) = room_row(&st, &code).await?.ok_or_else(|| not_found("Esta reunión no existe"))?;
    if user.is_none() && p.name.as_deref().map(str::trim).unwrap_or("").is_empty() {
        return Err(bad("Indica tu nombre para unirte"));
    }
    Ok(ws.max_message_size(MAX_WS_MESSAGE).on_upgrade(move |socket| async move {
        let transferred = p.transfer.as_deref().is_some_and(|t| st.meet.take_transfer(t, &code));
        let (role, name) = match &user {
            Some(u) => (Role::Host, u.name.clone()),
            None => (Role::Guest, p.name.clone().unwrap_or_default()),
        };
        let avatar_url = match &user {
            Some(u) => crate::avatars::url_for(&st.db, &u.id).await.unwrap_or_default(),
            None => None,
        };
        run_socket(st, socket, code, room_name, name, role, lobby, transferred, avatar_url).await;
    }))
}

#[allow(clippy::too_many_arguments)]
async fn run_socket(st: AppState, socket: WebSocket, code: String, room_name: String, name: String, role: Role, lobby: bool, transferred: bool, avatar_url: Option<String>) {
    let (mut sink, mut stream) = socket.split();
    let (id, mut rx) = st.meet.join(JoinRequest { code: &code, room_name: &room_name, name: &name, role, lobby_enabled: lobby, transferred, avatar_url });

    // Escritor: reenvía lo que el hub manda. Si el hub suelta el canal (derivado, rechazado, expulsado), cierra.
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
            msg = stream.next() => {
                let Some(Ok(msg)) = msg else { break };
                let text = match msg {
                    Message::Text(t) => t,
                    Message::Close(_) => break,
                    _ => continue,
                };
                let Ok(cm) = serde_json::from_str::<ClientMsg>(text.as_str()) else { continue };
                let target_exists = match &cm {
                    ClientMsg::Move { code: target, .. } => matches!(room_row(&st, target).await, Ok(Some(_))),
                    _ => false,
                };
                st.meet.handle(&code, &id, cm, target_exists);
            }
        }
    }
    st.meet.leave(&code, &id);
    writer.abort();
}
