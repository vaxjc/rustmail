//! Ajustes de Drive (clave `drive` en `settings`) y elección del almacén.
//!
//! - `local`: el disco del servidor, el mismo `BlobStore` que guarda el correo (`RUSTMAIL_BLOB_DIR`).
//! - `s3`: almacenamiento de objetos compatible con S3 (AWS S3, Cloudflare R2, MinIO).
//!
//! Cada contenido recuerda en qué almacén se guardó (`drive_blobs.backend`): cambiar de almacén no
//! mueve lo ya subido, solo decide dónde va lo nuevo.

use super::Drive;
use crate::{
    blob::{
        s3::{S3BlobStore, S3Config},
        BlobStore,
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
    /// Cuota por defecto de cada usuario en bytes (`None` = sin límite).
    #[serde(default)]
    pub default_quota_bytes: Option<i64>,
    /// Versiones que se conservan de cada archivo (la actual incluida).
    #[serde(default = "default_versions")]
    pub max_versions: i64,
    /// Guardar una sola vez el contenido idéntico (mismo SHA-256 y tamaño).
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
    /// Almacén donde vive un contenido ya guardado.
    pub async fn store_for(&self, backend: &str) -> anyhow::Result<Arc<dyn BlobStore>> {
        match backend {
            "local" => Ok(self.local.clone()),
            "s3" => {
                let s = load(&self.db).await?;
                let cfg = s.s3.ok_or_else(|| anyhow::anyhow!("el almacenamiento S3 de este archivo ya no está configurado"))?;
                // Cifrado en reposo: el S3 se cifra igual que el disco (ver crate::crypto).
                Ok(crate::crypto::wrap_like(&self.local, Arc::new(S3BlobStore::new(cfg))))
            }
            other => anyhow::bail!("almacén desconocido: {other}"),
        }
    }

    /// Almacén para el contenido nuevo, según los ajustes.
    pub async fn write_store(&self, s: &DriveSettings) -> anyhow::Result<(Backend, Arc<dyn BlobStore>)> {
        match (s.backend, &s.s3) {
            (Backend::S3, Some(cfg)) => Ok((Backend::S3, crate::crypto::wrap_like(&self.local, Arc::new(S3BlobStore::new(cfg.clone()))))),
            (Backend::S3, None) => anyhow::bail!("Drive está configurado con S3 pero falta la conexión"),
            (Backend::Local, _) => Ok((Backend::Local, self.local.clone())),
        }
    }
}
