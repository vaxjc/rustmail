//! RustMail: self-hosted suite for mail, calendar, meetings, tasks and documents.
//! Licensed AGPL-3.0-or-later (see `LICENSE`).
//!
//! Flow: `smtp` accepts and decides quickly → `blob` stores the raw MIME → `queue` enqueues →
//! `ingest` parses, authenticates, threads and classifies.

pub mod ai;
pub mod ai_triage;
pub mod api;
pub mod apikeys;
pub mod audit;
pub mod auth;
pub mod avatars;
pub mod blob;
pub mod booking;
pub mod bounces;
pub mod cal_sync;
pub mod calendar;
pub mod calendars;
pub mod category;
pub mod cleanup;
pub mod cloudflare;
pub mod compose;
pub mod config;
pub mod connect;
pub mod contacts;
pub mod crypto;
pub mod db;
pub mod direct_send;
pub mod directory;
pub mod dns;
pub mod drive;
pub mod envvar;
pub mod events;
pub mod hidden_alias;
pub mod ics;
pub mod ingest;
pub mod invites;
pub mod mail_tls;
pub mod mbox;
pub mod meet;
pub mod meet_ai;
pub mod meet_record;
pub mod metrics;
pub mod office;
pub mod oidc;
pub mod outbound;
pub mod password_reset;
pub mod privacy;
pub mod protected;
pub mod providers;
pub mod push;
pub mod queue;
pub mod quota;
pub mod recur;
pub mod reminders;
pub mod rules;
pub mod sanitize;
pub mod search;
pub mod security;
pub mod send;
pub mod send_limits;
pub mod settings;
pub mod sheets;
pub mod signature_images;
pub mod slides;
pub mod smtp;
pub mod sniff;
pub mod srs;
pub mod tasks;
pub mod threading;
pub mod trust;
pub mod tz;
pub mod update_install;
pub mod updates;
pub mod users;
pub mod util;
pub mod vault;

/// Source code repository (AGPL §13: the web app links here). Override with `RUSTMAIL_SOURCE_URL`
/// if a modified version is offered.
pub const DEFAULT_SOURCE_URL: &str = "https://github.com/vaxjc/rustmail";
/// Project license (SPDX identifier).
pub const LICENSE: &str = "AGPL-3.0-or-later";

/// Source code URL of this installation: `RUSTMAIL_SOURCE_URL` or the official repository.
pub fn source_url() -> String {
    envvar::non_empty("RUSTMAIL_SOURCE_URL").unwrap_or_else(|| DEFAULT_SOURCE_URL.to_string())
}
