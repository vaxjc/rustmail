//! General WebSocket: tells the client to fetch mail or calendar again.

use super::{ApiResult, AppState, CurrentUser};
use crate::events::Event;
use axum::{
    extract::{
        State,
        ws::{Message, WebSocketUpgrade},
    },
    response::Response,
};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::broadcast::error::RecvError;

pub async fn socket(State(st): State<AppState>, CurrentUser(u): CurrentUser, ws: WebSocketUpgrade) -> ApiResult<Response> {
    Ok(ws.on_upgrade(move |socket| async move {
        let (mut sink, mut stream) = socket.split();
        let mut rx = st.events.subscribe();
        // While this tab is open, Web Push alerts are left to the page (see crate::push).
        let _presence = crate::push::present(&u.id);
        loop {
            tokio::select! {
                incoming = stream.next() => match incoming {
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    _ => {}
                },
                ev = rx.recv() => {
                    let msg = match ev {
                        Ok(Event::MailChanged { mailbox_id }) if mailbox_id == u.mailbox_id => r#"{"type":"mail_changed"}"#.to_string(),
                        Ok(Event::CalendarChanged { emails }) if emails.iter().any(|e| e.eq_ignore_ascii_case(&u.email)) => r#"{"type":"calendar_changed"}"#.to_string(),
                        Ok(Event::TasksChanged { user_id }) if user_id == u.id => r#"{"type":"tasks_changed"}"#.to_string(),
                        Ok(Event::Reminder { user_id, event_id, title, start_at, occurrence, minutes }) if user_id == u.id => {
                            serde_json::json!({"type": "calendar_reminder", "event_id": event_id, "title": title, "start_at": start_at, "occurrence": occurrence, "minutes": minutes})
                                .to_string()
                        }
                        // We fell behind: better to fetch everything again.
                        Err(RecvError::Lagged(_)) => r#"{"type":"mail_changed"}"#.to_string(),
                        Err(RecvError::Closed) => break,
                        _ => continue,
                    };
                    if sink.send(Message::Text(msg.into())).await.is_err() {
                        break;
                    }
                }
            }
        }
    }))
}
