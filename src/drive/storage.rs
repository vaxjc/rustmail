//! Drive settings (`drive` key in `settings`) and storage backend selection.
//!
//! - `local`: the server's disk, the same `BlobStore` that stores mail (`RUSTMAIL_BLOB_DIR`).
//! - `s3`: S3-compatible object storage (AWS S3, Cloudflare R2, MinIO).
//!
//! Each piece of content remembers which backend it was stored in (`drive_blobs.backend`): changing
//! the backend doesn't move what's already uploaded, it only decides where new content goes.

use super::Drive;
use crate::{
    blob::{
        BlobStore,
        s3::{S3BlobStore, S3Config},
    },
    db::Db,
    settings,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const KEY: &str = "drive";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    #[default]
    Local,
    S3,
}

impl Backend {
    pub fn as_str(self) -> &'static str {
        match self {
            Backend::Local => "local",
            Backend::S3 => "s3",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriveSettings {
    #[serde(default)]
    pub backend: Backend,
    #[serde(default)]
    pub s3: Option<S3Config>,
    /// Default per-user quota in bytes (`None` = unlimited).
    #[serde(default)]
    pub default_quota_bytes: Option<i64>,
    /// Versions kept for each file (the current one included).
    #[serde(default = "default_versions")]
    pub max_versions: i64,
    /// Store identical content only once (same SHA-256 and size).
    #[serde(default)]
    pub dedupe: bool,
}

fn default_versions() -> i64 {
    10
}

impl Default for DriveSettings {
    fn default() -> Self {
        Self { backend: Backend::Local, s3: None, default_quota_bytes: None, max_versions: default_versions(), dedupe: false }
    }
}

pub async fn load(db: &Db) -> anyhow::Result<DriveSettings> {
    Ok(settings::get(db, KEY).await?.unwrap_or_default())
}

pub async fn save(db: &Db, s: &DriveSettings) -> anyhow::Result<()> {
    settings::set(db, KEY, s).await
}

impl Drive {
    /// Backend where already stored content lives.
    pub async fn store_for(&self, backend: &str) -> anyhow::Result<Arc<dyn BlobStore>> {
        match backend {
            "local" => Ok(self.local.clone()),
            "s3" => {
                let s = load(&self.db).await?;
                let cfg = s.s3.ok_or_else(|| anyhow::anyhow!("the S3 storage for this file is no longer configured"))?;
                // Encryption at rest: S3 is encrypted the same as the disk (see crate::crypto).
                Ok(crate::crypto::wrap_like(&self.local, Arc::new(S3BlobStore::new(cfg))))
            }
            other => anyhow::bail!("unknown storage backend: {other}"),
        }
    }

    /// Backend for new content, according to the settings.
    pub async fn write_store(&self, s: &DriveSettings) -> anyhow::Result<(Backend, Arc<dyn BlobStore>)> {
        match (s.backend, &s.s3) {
            (Backend::S3, Some(cfg)) => Ok((Backend::S3, crate::crypto::wrap_like(&self.local, Arc::new(S3BlobStore::new(cfg.clone()))))),
            (Backend::S3, None) => anyhow::bail!("Drive is configured with S3 but the connection is missing"),
            (Backend::Local, _) => Ok((Backend::Local, self.local.clone())),
        }
    }
}
