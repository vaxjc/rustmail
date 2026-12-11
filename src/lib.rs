//! RustMail: suite autoalojada de correo, calendario, reuniones, tareas y documentos.
//! Licencia AGPL-3.0-or-later (ver `LICENSE`).
//!
//! Flujo: `smtp` acepta y decide rápido → `blob` guarda el MIME crudo → `queue` encola →
//! `ingest` parsea, autentica, agrupa en hilos y clasifica.

pub mod api;
pub mod ai;
pub mod ai_triage;
pub mod apikeys;
pub mod auth;
pub mod avatars;
pub mod blob;
pub mod calendar;
pub mod category;
pub mod compose;
pub mod config;
pub mod crypto;
pub mod db;
pub mod direct_send;
pub mod directory;
pub mod drive;
pub mod events;
pub mod hidden_alias;
pub mod ingest;
pub mod mail_tls;
pub mod meet;
pub mod office;
pub mod privacy;
pub mod protected;
pub mod queue;
pub mod rules;
pub mod sanitize;
pub mod tasks;
pub mod search;
pub mod security;
pub mod send;
pub mod send_limits;
pub mod sniff;
pub mod settings;
pub mod slides;
pub mod sheets;
pub mod signature_images;
pub mod cloudflare;
pub mod dns;
pub mod envvar;
pub mod smtp;
pub mod threading;
pub mod trust;
pub mod users;
pub mod util;
pub mod vault;

/// Repositorio del código fuente (AGPL §13: la web enlaza aquí). Se cambia con `RUSTMAIL_SOURCE_URL`
/// si se ofrece una versión modificada.
pub const DEFAULT_SOURCE_URL: &str = "https://github.com/vaxjc/rustmail";
/// Licencia del proyecto (identificador SPDX).
pub const LICENSE: &str = "AGPL-3.0-or-later";

/// URL del código fuente de esta instalación: `RUSTMAIL_SOURCE_URL` o el repositorio oficial.
pub fn source_url() -> String {
    envvar::non_empty("RUSTMAIL_SOURCE_URL").unwrap_or_else(|| DEFAULT_SOURCE_URL.to_string())
}
