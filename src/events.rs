//! Bus de eventos en proceso: el worker y la API avisan, los WebSocket de cada usuario escuchan.

use tokio::sync::broadcast;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Cambió algo en este buzón (mensaje nuevo, leído, movido...).
    MailChanged { mailbox_id: String },
    /// Cambió el calendario de estas direcciones (propietario o invitados).
    CalendarChanged { emails: Vec<String> },
    /// Cambiaron las tareas de este usuario.
    TasksChanged { user_id: String },
}

#[derive(Clone)]
pub struct Events {
    tx: broadcast::Sender<Event>,
}

impl Default for Events {
    fn default() -> Self {
        Self { tx: broadcast::channel(1024).0 }
    }
}

impl Events {
    pub fn publish(&self, e: Event) {
        let _ = self.tx.send(e); // sin oyentes no pasa nada
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.tx.subscribe()
    }

    pub fn mail(&self, mailbox_id: &str) {
        self.publish(Event::MailChanged { mailbox_id: mailbox_id.to_string() });
    }
}
