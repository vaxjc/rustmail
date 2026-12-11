//! "Hide my email": random aliases (e.g. `cloud.park.42@domain`) that deliver to their owner's
//! mailbox. Each alias can be disabled (550 rejection or silent drop), has counters
//! (received, blocked), a last-used date and a note ("store X") to know who leaked or sold
//! the address. You can reply and write from the alias (Compose identities): in that case the
//! sender doesn't carry the user's real name.
//!
//! Where it hooks in:
//! - `directory::check_recipient`: an active alias (or one disabled in "drop" mode) is accepted and goes to the
//!   owner's mailbox; one disabled in "reject" mode answers "doesn't exist" and counts as blocked.
//! - `rules::deliver`: [`on_deliver`] drops (and counts) what arrives at a disabled alias and
//!   [`record_delivery`] records which alias received each message and increments "received".
//! - `send`: [`sender_aliases`] (send as) and [`is_hidden`] (no real name in the sender).

use crate::{db::Db, settings, users::User, util};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const SETTINGS_KEY: &str = "hidden_aliases";
pub const DEFAULT_MAX_PER_USER: i64 = 20;
const MAX_NOTE: usize = 200;

/// Organization settings (Admin → Aliases and lists).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    /// Users can create aliases.
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default = "default_max")]
    pub max_per_user: i64,
    /// Alias domain; `None` = the domain of each user's address.
    #[serde(default)]
    pub domain: Option<String>,
}

fn yes() -> bool {
    true
}
fn default_max() -> i64 {
    DEFAULT_MAX_PER_USER
}

impl Default for Settings {
    fn default() -> Self {
        Self { enabled: true, max_per_user: DEFAULT_MAX_PER_USER, domain: None }
    }
}

pub async fn settings(db: &Db) -> anyhow::Result<Settings> {
    Ok(settings::get(db, SETTINGS_KEY).await?.unwrap_or_default())
}

pub async fn save_settings(db: &Db, s: &Settings) -> anyhow::Result<()> {
    settings::set(db, SETTINGS_KEY, s).await
}

/// Partial settings change (`PUT /admin/hidden-aliases`): whatever isn't sent is kept;
/// `domain: null` (or empty) goes back to each user's domain.
#[derive(Debug, Default, Deserialize)]
pub struct SettingsPatch {
    pub enabled: Option<bool>,
    pub max_per_user: Option<i64>,
    #[serde(default, deserialize_with = "util::double_option")]
    pub domain: Option<Option<String>>,
}

impl SettingsPatch {
    pub fn apply(self, s: &mut Settings) {
        if let Some(e) = self.enabled {
            s.enabled = e;
        }
        if let Some(m) = self.max_per_user {
            s.max_per_user = m;
        }
        if let Some(d) = self.domain {
            s.domain = d.map(|d| d.trim().to_lowercase()).filter(|d| !d.is_empty());
        }
    }
}

/// Domain where this user's aliases are created.
pub fn alias_domain(s: &Settings, user: &User) -> Option<String> {
    s.domain.clone().filter(|d| !d.is_empty()).or_else(|| util::domain_of(&user.email))
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Alias {
    pub id: String,
    pub user_id: String,
    pub address: String,
    pub note: String,
    pub enabled: bool,
    pub on_disabled: String,
    pub received: i64,
    pub blocked: i64,
    pub last_used_at: Option<i64>,
    pub created_at: i64,
}

pub const COLUMNS: &str = "id, user_id, address, note, enabled, on_disabled, received, blocked, last_used_at, created_at";

impl Alias {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "address": self.address,
            "note": self.note,
            "enabled": self.enabled,
            "on_disabled": self.on_disabled,
            "received": self.received,
            "blocked": self.blocked,
            "last_used_at": self.last_used_at,
            "created_at": self.created_at,
        })
    }
}

pub async fn list(db: &Db, user_id: &str) -> anyhow::Result<Vec<Alias>> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM hidden_aliases WHERE user_id = $1 ORDER BY created_at DESC, id DESC"
    )))
    .bind(user_id)
    .fetch_all(db)
    .await?)
}

/// This user's aliases (never someone else's).
pub async fn get(db: &Db, user_id: &str, id: &str) -> anyhow::Result<Option<Alias>> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {COLUMNS} FROM hidden_aliases WHERE id = $1 AND user_id = $2")))
        .bind(id)
        .bind(user_id)
        .fetch_optional(db)
        .await?)
}

/// Looks up by id or by address (the CLI and MCP accept both).
pub async fn find(db: &Db, user_id: &str, id_or_address: &str) -> anyhow::Result<Option<Alias>> {
    if let Some(a) = get(db, user_id, id_or_address).await? {
        return Ok(Some(a));
    }
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {COLUMNS} FROM hidden_aliases WHERE address = $1 AND user_id = $2")))
        .bind(util::normalize_address(id_or_address))
        .bind(user_id)
        .fetch_optional(db)
        .await?)
}

#[derive(Debug, thiserror::Error)]
pub enum CreateError {
    /// Invalid data (400).
    #[error("{0}")]
    Invalid(String),
    /// The organization's policy doesn't allow it or the maximum has been reached (403).
    #[error("{0}")]
    Forbidden(String),
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

/// Words for the addresses: short, no accents and with no awkward meaning.
const WORDS: &[&str] = &[
    "cloud",
    "park",
    "river",
    "sun",
    "moon",
    "sea",
    "forest",
    "lighthouse",
    "harbor",
    "rock",
    "valley",
    "sky",
    "lake",
    "mount",
    "island",
    "field",
    "sand",
    "breeze",
    "comet",
    "star",
    "wheat",
    "pine",
    "olive",
    "cedar",
    "willow",
    "snow",
    "rain",
    "thunder",
    "mist",
    "aurora",
    "sunset",
    "dawn",
    "dune",
    "coast",
    "bay",
    "cape",
    "hill",
    "meadow",
    "trail",
    "bridge",
    "tower",
    "garden",
    "orchard",
    "mill",
    "fountain",
    "stone",
    "coral",
    "pearl",
    "amber",
    "jade",
    "copper",
    "silver",
    "iron",
    "sail",
    "anchor",
    "oar",
    "boat",
    "train",
    "balloon",
    "kiwi",
    "mango",
    "lemon",
    "walnut",
    "mint",
    "cinnamon",
    "clover",
    "sunflower",
    "lily",
    "tulip",
    "fir",
    "oak",
    "fox",
    "lynx",
    "owl",
    "heron",
    "otter",
    "deer",
    "dolphin",
    "gull",
    "hummingbird",
    "turtle",
    "panda",
    "koala",
    "puma",
];

/// Random local part: `word.word.NN`.
pub fn random_local() -> String {
    let pick = || WORDS[rand::random_range(0..WORDS.len())];
    let a = pick();
    let mut b = pick();
    while b == a {
        b = pick();
    }
    format!("{a}.{b}.{}", rand::random_range(10..100))
}

/// Is it already in use as a mailbox, organization alias or random alias?
pub async fn address_taken(db: &Db, address: &str) -> anyhow::Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM mailboxes WHERE address = $1) OR EXISTS (SELECT 1 FROM aliases WHERE address = $1)
             OR EXISTS (SELECT 1 FROM hidden_aliases WHERE address = $1)",
    )
    .bind(util::normalize_address(address))
    .fetch_one(db)
    .await?)
}

/// Creates a random alias for the user (respecting the organization's settings).
pub async fn create(db: &Db, user: &User, note: &str) -> Result<Alias, CreateError> {
    let s = settings(db).await?;
    if !s.enabled {
        return Err(CreateError::Forbidden("Your organization doesn't allow creating aliases to hide your email".into()));
    }
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM hidden_aliases WHERE user_id = $1")
        .bind(&user.id)
        .fetch_one(db)
        .await
        .map_err(anyhow::Error::from)?;
    if count >= s.max_per_user {
        return Err(CreateError::Forbidden(format!(
            "You've reached the maximum of {} aliases. Delete one you no longer use.",
            s.max_per_user
        )));
    }
    let domain = alias_domain(&s, user).ok_or_else(|| CreateError::Invalid("There's no domain for the aliases".into()))?;
    let note = util::truncate_chars(note.trim(), MAX_NOTE);
    for _ in 0..20 {
        let address = format!("{}@{domain}", random_local());
        if address_taken(db, &address).await? {
            continue;
        }
        let id = util::new_id("hal");
        let now = util::now();
        let res = sqlx::query("INSERT INTO hidden_aliases (id, user_id, address, note, created_at) VALUES ($1, $2, $3, $4, $5) ON CONFLICT(address) DO NOTHING")
            .bind(&id)
            .bind(&user.id)
            .bind(&address)
            .bind(&note)
            .bind(now)
            .execute(db)
            .await
            .map_err(anyhow::Error::from)?;
        if res.rows_affected() == 1 {
            return Ok(get(db, &user.id, &id).await?.ok_or_else(|| anyhow::anyhow!("newly created alias not found"))?);
        }
    }
    Err(CreateError::Internal(anyhow::anyhow!("no free address found for the alias")))
}

/// Changes to an alias. `None` = no changes.
#[derive(Debug, Default, Deserialize)]
pub struct Patch {
    pub note: Option<String>,
    pub enabled: Option<bool>,
    pub on_disabled: Option<String>,
}

pub async fn update(db: &Db, user_id: &str, id: &str, p: &Patch) -> Result<Option<Alias>, CreateError> {
    let Some(cur) = get(db, user_id, id).await? else { return Ok(None) };
    let note = p.note.as_deref().map(|n| util::truncate_chars(n.trim(), MAX_NOTE)).unwrap_or(cur.note);
    let enabled = p.enabled.unwrap_or(cur.enabled);
    let on_disabled = match p.on_disabled.as_deref() {
        None => cur.on_disabled,
        Some(v @ ("reject" | "drop")) => v.to_string(),
        Some(_) => return Err(CreateError::Invalid("on_disabled must be \"reject\" or \"drop\"".into())),
    };
    sqlx::query("UPDATE hidden_aliases SET note = $1, enabled = $2, on_disabled = $3 WHERE id = $4 AND user_id = $5")
        .bind(&note)
        .bind(enabled)
        .bind(&on_disabled)
        .bind(id)
        .bind(user_id)
        .execute(db)
        .await
        .map_err(anyhow::Error::from)?;
    Ok(get(db, user_id, id).await?)
}

pub async fn delete(db: &Db, user_id: &str, id: &str) -> anyhow::Result<bool> {
    Ok(sqlx::query("DELETE FROM hidden_aliases WHERE id = $1 AND user_id = $2").bind(id).bind(user_id).execute(db).await?.rows_affected()
        > 0)
}

// ---------- Delivery ----------

/// What to do with an address at RCPT TO (used by `Directory::check_recipient`).
pub enum RcptDecision {
    /// Deliver to this mailbox (also if it's disabled in "drop" mode: it's dropped at delivery).
    Accept(String),
    /// Disabled in "reject" mode: already counted as blocked.
    Reject,
}

pub async fn check_rcpt(db: &Db, address: &str) -> anyhow::Result<Option<RcptDecision>> {
    let row: Option<(String, bool, String, String)> = sqlx::query_as(
        "SELECT h.id, h.enabled, h.on_disabled, u.mailbox_id FROM hidden_aliases h JOIN users u ON u.id = h.user_id WHERE h.address = $1",
    )
    .bind(util::normalize_address(address))
    .fetch_optional(db)
    .await?;
    let Some((id, enabled, on_disabled, mailbox)) = row else { return Ok(None) };
    if enabled || on_disabled == "drop" {
        return Ok(Some(RcptDecision::Accept(mailbox)));
    }
    sqlx::query("UPDATE hidden_aliases SET blocked = blocked + 1 WHERE id = $1").bind(&id).execute(db).await?;
    Ok(Some(RcptDecision::Reject))
}

/// Result of [`on_deliver`].
pub enum Delivery {
    /// Not a random alias of this mailbox.
    NotAlias,
    /// Active alias: deliver and then [`record_delivery`].
    Deliver(String),
    /// Disabled alias: not delivered (already counted as blocked).
    Drop,
}

/// Before storing a message in a mailbox: did it arrive through a random alias?
pub async fn on_deliver(db: &Db, rcpt_address: &str, mailbox_id: &str) -> anyhow::Result<Delivery> {
    let row: Option<(String, bool)> = sqlx::query_as(
        "SELECT h.id, h.enabled FROM hidden_aliases h JOIN users u ON u.id = h.user_id WHERE h.address = $1 AND u.mailbox_id = $2",
    )
    .bind(util::normalize_address(rcpt_address))
    .bind(mailbox_id)
    .fetch_optional(db)
    .await?;
    Ok(match row {
        None => Delivery::NotAlias,
        Some((id, true)) => Delivery::Deliver(id),
        Some((id, false)) => {
            sqlx::query("UPDATE hidden_aliases SET blocked = blocked + 1 WHERE id = $1").bind(&id).execute(db).await?;
            Delivery::Drop
        }
    })
}

/// After storing: increments "received", updates "last used" and records the message's alias (badge).
pub async fn record_delivery(db: &Db, alias_id: &str, message_id: &str) -> anyhow::Result<()> {
    let now = util::now();
    let mut tx = db.begin().await?;
    let address: Option<String> =
        sqlx::query_scalar("SELECT address FROM hidden_aliases WHERE id = $1").bind(alias_id).fetch_optional(&mut *tx).await?;
    let Some(address) = address else { return Ok(()) };
    let res = sqlx::query(
        "INSERT INTO hidden_alias_messages (message_id, alias_id, address) VALUES ($1, $2, $3) ON CONFLICT(message_id) DO NOTHING",
    )
    .bind(message_id)
    .bind(alias_id)
    .bind(&address)
    .execute(&mut *tx)
    .await?;
    if res.rows_affected() == 1 {
        sqlx::query("UPDATE hidden_aliases SET received = received + 1, last_used_at = $1 WHERE id = $2")
            .bind(now)
            .bind(alias_id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

// ---------- Sending ----------

/// The user's active aliases they can send from (Compose identities).
pub async fn sender_aliases(db: &Db, user_id: &str) -> anyhow::Result<Vec<String>> {
    Ok(sqlx::query_scalar("SELECT address FROM hidden_aliases WHERE user_id = $1 AND enabled = TRUE ORDER BY created_at")
        .bind(user_id)
        .fetch_all(db)
        .await?)
}

/// Is it a random alias? (Then the sender doesn't carry the real name.)
pub async fn is_hidden(db: &Db, address: &str) -> anyhow::Result<bool> {
    Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM hidden_aliases WHERE address = $1)")
        .bind(util::normalize_address(address))
        .fetch_one(db)
        .await?)
}

/// Sending from the alias counts as use.
pub async fn touch_sent(db: &Db, address: &str) -> anyhow::Result<()> {
    sqlx::query("UPDATE hidden_aliases SET last_used_at = $1 WHERE address = $2")
        .bind(util::now())
        .bind(util::normalize_address(address))
        .execute(db)
        .await?;
    Ok(())
}

/// Alias that received a message in this mailbox (to reply from it).
pub async fn for_message(db: &Db, user: &User, message_id: &str) -> anyhow::Result<Option<Value>> {
    let row: Option<(String, String, Option<String>, Option<bool>)> = sqlx::query_as(
        "SELECT x.alias_id, x.address, h.note, h.enabled FROM hidden_alias_messages x JOIN messages m ON m.id = x.message_id
         LEFT JOIN hidden_aliases h ON h.id = x.alias_id AND h.user_id = $1
         WHERE x.message_id = $2 AND m.mailbox_id = $3",
    )
    .bind(&user.id)
    .bind(message_id)
    .bind(&user.mailbox_id)
    .fetch_optional(db)
    .await?;
    Ok(row.map(|(id, address, note, enabled)| {
        json!({"id": id, "address": address, "note": note.unwrap_or_default(), "enabled": enabled.unwrap_or(false), "deleted": enabled.is_none()})
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_locals_look_right() {
        for _ in 0..200 {
            let l = random_local();
            let parts: Vec<&str> = l.split('.').collect();
            assert_eq!(parts.len(), 3, "{l}");
            assert_ne!(parts[0], parts[1]);
            let n: u32 = parts[2].parse().unwrap();
            assert!((10..100).contains(&n));
            assert!(util::valid_address(&format!("{l}@rustmail.test")), "{l}");
        }
    }
}
