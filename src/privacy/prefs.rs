//! Per-user privacy preferences (Settings → Privacy).

use crate::{db::Db, util};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RemoteImages {
    /// Always through the RustMail proxy: the sender doesn't see your IP, but learns that the
    /// message was opened (the proxy fetches the image when it's shown).
    Proxy,
    /// Blocked until you press "Show images" (or the sender is on your list). The default: nothing
    /// remote, not even through the proxy, is requested before the user agrees.
    #[default]
    Ask,
    /// Never loaded.
    Never,
}

impl RemoteImages {
    pub fn as_str(self) -> &'static str {
        match self {
            RemoteImages::Proxy => "proxy",
            RemoteImages::Ask => "ask",
            RemoteImages::Never => "never",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "proxy" => RemoteImages::Proxy,
            "never" => RemoteImages::Never,
            _ => RemoteImages::Ask,
        }
    }
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Prefs {
    pub remote_images: RemoteImages,
    pub confirm_links: bool,
}

pub async fn get(db: &Db, user_id: &str) -> anyhow::Result<Prefs> {
    let row: Option<(String, bool)> = sqlx::query_as("SELECT remote_images, confirm_links FROM privacy_prefs WHERE user_id = $1")
        .bind(user_id)
        .fetch_optional(db)
        .await?;
    Ok(row.map(|(r, c)| Prefs { remote_images: RemoteImages::parse(&r), confirm_links: c }).unwrap_or_default())
}

pub async fn set(db: &Db, user_id: &str, p: &Prefs) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO privacy_prefs (user_id, remote_images, confirm_links, updated_at) VALUES ($1, $2, $3, $4)
         ON CONFLICT(user_id) DO UPDATE SET remote_images = excluded.remote_images, confirm_links = excluded.confirm_links, updated_at = excluded.updated_at",
    )
    .bind(user_id)
    .bind(p.remote_images.as_str())
    .bind(p.confirm_links)
    .bind(util::now())
    .execute(db)
    .await?;
    Ok(())
}

pub async fn allowed_senders(db: &Db, user_id: &str) -> anyhow::Result<Vec<String>> {
    Ok(sqlx::query_scalar("SELECT address FROM image_allowed_senders WHERE user_id = $1 ORDER BY address")
        .bind(user_id)
        .fetch_all(db)
        .await?)
}

pub async fn sender_allowed(db: &Db, user_id: &str, address: &str) -> anyhow::Result<bool> {
    Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM image_allowed_senders WHERE user_id = $1 AND address = $2)")
        .bind(user_id)
        .bind(util::normalize_address(address))
        .fetch_one(db)
        .await?)
}

pub async fn allow_sender(db: &Db, user_id: &str, address: &str) -> anyhow::Result<()> {
    sqlx::query("INSERT INTO image_allowed_senders (user_id, address, created_at) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING")
        .bind(user_id)
        .bind(util::normalize_address(address))
        .bind(util::now())
        .execute(db)
        .await?;
    Ok(())
}

pub async fn remove_sender(db: &Db, user_id: &str, address: &str) -> anyhow::Result<bool> {
    let r = sqlx::query("DELETE FROM image_allowed_senders WHERE user_id = $1 AND address = $2")
        .bind(user_id)
        .bind(util::normalize_address(address))
        .execute(db)
        .await?;
    Ok(r.rows_affected() > 0)
}
