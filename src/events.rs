//! In-process event bus: the worker and the API notify, each user's WebSockets listen.

use tokio::sync::broadcast;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Something changed in this mailbox (new message, read, moved...).
    MailChanged { mailbox_id: String },
    /// The calendar of these addresses changed (owner or guests).
    CalendarChanged { emails: Vec<String> },
    /// This user's tasks changed.
    TasksChanged { user_id: String },
    /// A reminder in the app for this user: an event (or occurrence) starts soon.
    Reminder { user_id: String, event_id: String, title: String, start_at: i64, occurrence: i64, minutes: i32 },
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
        let _ = self.tx.send(e); // no listeners is fine
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.tx.subscribe()
    }

    pub fn mail(&self, mailbox_id: &str) {
        self.publish(Event::MailChanged { mailbox_id: mailbox_id.to_string() });
    }
}
