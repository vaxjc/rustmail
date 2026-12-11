//! Privacy when reading mail, and minimal logging.
//!
//! - [`content`]: rewrites the already sanitized HTML: remote images go through the RustMail proxy
//!   ([`proxy`]), trackers ([`trackers`]) are removed and links lose their tracking
//!   parameters ([`links`]).
//! - [`senders`] and [`lookalike`]: warnings about the sender (authentication, spoofing of our own
//!   domain, first contact, lookalike domains, different Reply-To).
//! - [`prefs`]: per-user preferences (Settings → Privacy).
//! - [`retention`]: how long IPs are kept (or whether they're kept at all) and the periodic cleanup.
//! - [`headers`]: security headers on every response and `/.well-known/security.txt`.

pub mod content;
pub mod headers;
pub mod links;
pub mod lookalike;
pub mod prefs;
pub mod proxy;
pub mod retention;
pub mod senders;
pub mod trackers;
