//! WebSocket general: avisa al cliente de que vuelva a pedir correo o calendario.

use super::{ApiResult, AppState, CurrentUser};
use crate::events::Event;
use axum::{
    extract::{ws::{Message, WebSocketUpgrade}, State},
    response::Response,
};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::broadcast::error::RecvError;

pub async fn socket(State(st): State<AppState>, CurrentUser(u): CurrentUser, ws: WebSocketUpgrade) -> ApiResult<Response> {
    Ok(ws.on_upgrade(move |socket| async move {
        let (mut sink, mut stream) = socket.split();
        let mut rx = st.events.subscribe();
        loop {
            tokio::select! {
                incoming = stream.next() => match incoming {
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    _ => {}
                },
                ev = rx.recv() => {
                    let msg = match ev {
                        Ok(Event::MailChanged { mailbox_id }) if mailbox_id == u.mailbox_id => r#"{"type":"mail_changed"}"#,
                        Ok(Event::CalendarChanged { emails }) if emails.iter().any(|e| e.eq_ignore_ascii_case(&u.email)) => r#"{"type":"calendar_changed"}"#,
                        Ok(Event::TasksChanged { user_id }) if user_id == u.id => r#"{"type":"tasks_changed"}"#,
                        // Nos quedamos atrás: más vale pedir todo de nuevo.
                        Err(RecvError::Lagged(_)) => r#"{"type":"mail_changed"}"#,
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
