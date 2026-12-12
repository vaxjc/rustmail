//! Sender Rewriting Scheme (SRS) for forwarding, and the bounce address of automatic mail.
//!
//! When a user's filter or auto-forwarding sends a message on to another server, the envelope sender
//! (`MAIL FROM`) can't stay the original one: that server would check the original sender's SPF
//! against our IP and fail. It's rewritten to an address of the forwarding user's domain that
//! encodes the original one:
//!
//! ```text
//! SRS0=HHHH=TT=example.org=ana@forwarder.test      (first hop)
//! SRS1=HHHH=first.test==HHHH=TT=example.org=ana@forwarder.test   (forwarding an already forwarded message)
//! ```
//!
//! `TT` is the day (base32, modulo 1024) and `HHHH` the first four base64 characters of an HMAC-SHA1
//! over the rest, case-insensitive, as in the original SRS specification. The HMAC key is derived from
//! an installation secret (`srs_secret`, created on first use and encrypted at rest like every other
//! secret setting). A bounce that comes back to an `SRS0=` address of one of our domains, with a valid
//! hash and less than [`MAX_AGE_DAYS`] old, is sent on to the original sender with a null sender
//! (`<>`); an `SRS1=` one goes back to the previous forwarder. Anything else is refused at `RCPT TO`.
//!
//! Auto-replies use [`bounce_address`] (`rustmail-bounces@<domain>`) as their envelope sender: what
//! bounces there is recorded as a report (see `crate::bounces`) and never lands in a mailbox.

use crate::{db::Db, settings, util};
use base64::{Engine, engine::general_purpose::STANDARD};
use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;
use sha2::Sha256;

/// Pseudo-mailbox for `SRS0=`/`SRS1=` recipients: the inbound worker reverses them (no mailbox).
pub const MAILBOX: &str = "__srs__";
/// Local part of the bounce address of auto-replies.
pub const BOUNCE_LOCAL: &str = "rustmail-bounces";
/// Setting with the installation secret the SRS key is derived from.
pub const SECRET: &str = "srs_secret";
/// An SRS address is accepted for this many days after it was created.
pub const MAX_AGE_DAYS: i64 = 21;
const B32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// HMAC key for SRS (derived from the installation secret).
#[derive(Clone)]
pub struct Key([u8; 32]);

impl Key {
    pub fn from_secret(secret: &str) -> Self {
        let mut m = <Hmac<Sha256> as KeyInit>::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key");
        m.update(b"rustmail srs v1");
        Self(m.finalize().into_bytes().into())
    }

    fn hash(&self, parts: &[&str]) -> String {
        let mut m = <Hmac<Sha1> as KeyInit>::new_from_slice(&self.0).expect("HMAC accepts any key");
        for p in parts {
            m.update(p.to_ascii_lowercase().as_bytes());
        }
        STANDARD.encode(m.finalize().into_bytes())[..4].to_string()
    }

    fn hash_ok(&self, given: &str, parts: &[&str]) -> bool {
        // Case-insensitive, like the addresses themselves (they are lowercased on the way in).
        given.len() == 4 && self.hash(parts).eq_ignore_ascii_case(given)
    }
}

/// The installation's SRS key, creating the secret the first time.
pub async fn key(db: &Db) -> anyhow::Result<Key> {
    if let Some(s) = settings::get::<String>(db, SECRET).await? {
        return Ok(Key::from_secret(&s));
    }
    let s = settings::new_secret();
    // If two processes race, the first to write wins and both read the same one.
    sqlx::query("INSERT INTO settings (key, value) VALUES ($1, $2) ON CONFLICT(key) DO NOTHING")
        .bind(SECRET)
        .bind(settings::encode_value(db, SECRET, serde_json::to_string(&s)?).await?)
        .execute(db)
        .await?;
    Ok(Key::from_secret(&settings::get::<String>(db, SECRET).await?.unwrap_or(s)))
}

fn day(now: i64) -> i64 {
    now.div_euclid(86_400)
}

fn timestamp(now: i64) -> String {
    let d = day(now);
    [B32[((d >> 5) & 31) as usize] as char, B32[(d & 31) as usize] as char].iter().collect()
}

fn timestamp_ok(ts: &str, now: i64) -> bool {
    let val = |c: char| B32.iter().position(|b| *b as char == c.to_ascii_uppercase()).map(|p| p as i64);
    let mut chars = ts.chars();
    let (Some(a), Some(b), None) = (chars.next().and_then(val), chars.next().and_then(val), chars.next()) else { return false };
    let then = (a << 5) | b;
    let age = (day(now) - then).rem_euclid(1024);
    age <= MAX_AGE_DAYS
}

fn has_prefix(local: &str, prefix: &str) -> bool {
    local.len() > prefix.len() && local[..prefix.len()].eq_ignore_ascii_case(prefix)
}

/// Is this local part an SRS address (`SRS0=…` or `SRS1=…`)?
pub fn is_srs(local: &str) -> bool {
    has_prefix(local, "SRS0=") || has_prefix(local, "SRS1=")
}

/// Rewrites `sender` for forwarding from `our_domain`. `None` (no rewriting) for the null sender.
pub fn forward(key: &Key, sender: &str, our_domain: &str, now: i64) -> Option<String> {
    let sender = util::normalize_address(sender);
    let (local, domain) = sender.rsplit_once('@')?;
    if local.is_empty() || domain.is_empty() {
        return None;
    }
    if has_prefix(local, "SRS0=") {
        // Already rewritten by another forwarder: SRS1 keeps that forwarder's domain and the SRS0 tail.
        let rest = &local[4..];
        return Some(format!("SRS1={}={domain}={rest}@{our_domain}", key.hash(&[domain, rest])));
    }
    if has_prefix(local, "SRS1=") {
        // SRS1=HHHH=first==tail: only the first forwarder and the tail are kept; the hash is ours.
        let mut it = local[5..].splitn(3, '=');
        let (_, first, rest) = (it.next()?, it.next()?, it.next()?);
        return Some(format!("SRS1={}={first}={rest}@{our_domain}", key.hash(&[first, rest])));
    }
    let ts = timestamp(now);
    Some(format!("SRS0={}={ts}={domain}={local}@{our_domain}", key.hash(&[&ts, domain, local])))
}

/// Reverses an SRS address of ours: the address the bounce must go to, or `None` if it isn't valid
/// (bad hash, too old, wrong shape).
pub fn reverse(key: &Key, address: &str, now: i64) -> Option<String> {
    let address = util::normalize_address(address);
    let (local, _) = address.rsplit_once('@')?;
    if has_prefix(local, "SRS0=") {
        let mut it = local[5..].splitn(4, '=');
        let (hash, ts, domain, user) = (it.next()?, it.next()?, it.next()?, it.next()?);
        if domain.is_empty() || user.is_empty() || !timestamp_ok(ts, now) || !key.hash_ok(hash, &[ts, domain, user]) {
            return None;
        }
        return Some(format!("{user}@{domain}"));
    }
    if has_prefix(local, "SRS1=") {
        let mut it = local[5..].splitn(3, '=');
        let (hash, first, rest) = (it.next()?, it.next()?, it.next()?);
        if first.is_empty() || !rest.starts_with('=') || !key.hash_ok(hash, &[first, rest]) {
            return None;
        }
        return Some(format!("SRS0{rest}@{first}"));
    }
    None
}

/// Envelope sender for forwarding `sender`'s message from `our_domain`: SRS, except for the null
/// sender (kept empty) and senders of our own domains (they don't need rewriting).
pub async fn forward_sender(db: &Db, sender: &str, our_domain: &str) -> anyhow::Result<String> {
    let sender = util::normalize_address(sender);
    let Some(domain) = util::domain_of(&sender) else { return Ok(String::new()) };
    let ours: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM domains WHERE name = $1)").bind(&domain).fetch_one(db).await?;
    if ours && !sender.split('@').next().is_some_and(is_srs) {
        return Ok(sender);
    }
    let key = key(db).await?;
    Ok(forward(&key, &sender, our_domain, util::now()).unwrap_or_default())
}

/// Bounce address of the domain: envelope sender of auto-replies.
pub fn bounce_address(domain: &str) -> String {
    format!("{BOUNCE_LOCAL}@{domain}")
}

/// Is it the bounce address of one of our domains? (The domain is checked by the caller.)
pub fn is_bounce_local(local: &str) -> bool {
    local.eq_ignore_ascii_case(BOUNCE_LOCAL)
}

/// The inbound worker's part: the message that arrived at an SRS address goes to the original sender
/// (or the previous forwarder) with a null envelope sender, so it can never bounce back here.
pub async fn deliver_reversed(ing: &crate::ingest::Ingestor, rcpt: &str, raw: &[u8]) -> anyhow::Result<()> {
    let key = key(&ing.db).await?;
    let Some(to) = reverse(&key, rcpt, util::now()) else {
        // Accepted at RCPT TO, so it was valid then; it may have just expired: dropped.
        tracing::warn!(rcpt, "SRS address no longer valid: message dropped");
        return Ok(());
    };
    crate::rules::dispatch_raw(ing, "", raw, std::slice::from_ref(&to)).await?;
    tracing::info!(to, "bounce of a forwarded message sent back to the original sender");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_796_000_000;

    #[test]
    fn srs0_roundtrip_and_tamper() {
        let k = Key::from_secret("secret-a");
        let a = forward(&k, "Ana@Example.org", "fwd.test", NOW).unwrap();
        assert!(a.starts_with("SRS0=") && a.ends_with("=example.org=ana@fwd.test"), "{a}");
        assert_eq!(reverse(&k, &a, NOW).as_deref(), Some("ana@example.org"));
        // Addresses are lowercased on the way in: still valid.
        assert_eq!(reverse(&k, &a.to_lowercase(), NOW).as_deref(), Some("ana@example.org"));
        // Another key, another user or an old timestamp: refused.
        assert!(reverse(&Key::from_secret("secret-b"), &a, NOW).is_none());
        assert!(reverse(&k, &a.replace("=ana@", "=bob@"), NOW).is_none());
        assert!(reverse(&k, &a, NOW + (MAX_AGE_DAYS + 1) * 86_400).is_none());
        assert!(reverse(&k, &a, NOW + MAX_AGE_DAYS * 86_400).is_some());
        // Local parts with '=' survive.
        let b = forward(&k, "a=b@example.org", "fwd.test", NOW).unwrap();
        assert_eq!(reverse(&k, &b, NOW).as_deref(), Some("a=b@example.org"));
        assert!(reverse(&k, "ana@fwd.test", NOW).is_none());
        assert!(forward(&k, "", "fwd.test", NOW).is_none());
    }

    #[test]
    fn srs1_chain() {
        let first = Key::from_secret("first");
        let ours = Key::from_secret("ours");
        let a = forward(&first, "ana@example.org", "first.test", NOW).unwrap();
        let b = forward(&ours, &a, "second.test", NOW).unwrap();
        assert!(b.starts_with("SRS1=") && b.contains("=first.test==") && b.ends_with("@second.test"), "{b}");
        // Ours reverses to the first forwarder's SRS0 address, which only it can reverse.
        let back = reverse(&ours, &b, NOW).unwrap();
        assert_eq!(back.to_lowercase(), util::normalize_address(&a));
        assert_eq!(reverse(&first, &back, NOW).as_deref(), Some("ana@example.org"));
        // A third hop keeps the first forwarder.
        let c = forward(&Key::from_secret("third"), &b, "third.test", NOW).unwrap();
        assert!(c.starts_with("SRS1=") && c.contains("=first.test=="), "{c}");
        assert!(reverse(&ours, &b.replace("first.test", "evil.test"), NOW).is_none());
    }

    #[test]
    fn timestamps_wrap() {
        assert!(timestamp_ok(&timestamp(NOW), NOW));
        assert!(!timestamp_ok("A", NOW) && !timestamp_ok("AAA", NOW) && !timestamp_ok("!!", NOW));
        // Day 1023 → day 3 of the next cycle is 4 days.
        let d1023 = 1023 * 86_400;
        assert!(timestamp_ok(&timestamp(d1023), 1027 * 86_400));
        assert!(is_srs("srs0=x") && is_srs("SRS1=x") && !is_srs("srs0") && !is_srs("ana"));
    }
}
