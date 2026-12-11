//! RustMail encryption at rest.
//!
//! - [`kek`]: master key (outside the DB: variable, 0600 file or, in the future, a KMS).
//! - [`keys`]: per-instance data keys, wrapped by the master key in `enc_keys`; rotations.
//! - [`secret`]: secrets in columns (`enc:v1:<id>:<base64>`).
//! - [`stream`] and [`store`]: blobs encrypted in STREAM segments (range reads) for disk and S3/R2.
//! - [`migrate`]: in-place encryption of what was stored before (secrets at startup; blobs in the background).
//! - [`backup`]: encrypted backups (`rustmail-cli backup create|restore` and scheduled to S3/R2).
//!
//! Details and limits: docs/security.md, "Encryption at rest".

pub mod backup;
pub mod cli;
pub mod kek;
pub mod keys;
pub mod migrate;
pub mod secret;
pub mod store;
pub mod stream;

pub use keys::{Keyring, MasterKey};
pub use store::EncryptedBlobStore;

use crate::{blob::BlobStore, db::Db};
use kek::{KeySource, LocalKek, Resolved};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
};

/// Algorithm for all encryption at rest (secrets, keys and blobs).
pub const ALGORITHM: &str = "XChaCha20-Poly1305";
pub const BLOB_FORMAT: &str = "STREAM (64 KiB segments), random per-blob key wrapped with the data key";

static MASTER: RwLock<Option<Arc<MasterKey>>> = RwLock::new(None);
static RUNTIME: RwLock<Option<Runtime>> = RwLock::new(None);

/// Installs the process master key (used by settings and secrets, which only have the DB).
pub fn install(m: Arc<MasterKey>) {
    *MASTER.write().expect("healthy key") = Some(m);
}

pub fn master() -> Option<Arc<MasterKey>> {
    MASTER.read().expect("healthy key").clone()
}

/// What was decided at startup (for Admin → Encryption and scheduled backups).
#[derive(Debug, Clone, Default)]
pub struct Runtime {
    pub blob_dir: PathBuf,
    /// The master key was generated on this startup (new installation): it must be saved.
    pub generated_key: Option<PathBuf>,
}

pub fn set_runtime(r: Runtime) {
    *RUNTIME.write().expect("healthy state") = Some(r);
}

pub fn runtime() -> Option<Runtime> {
    RUNTIME.read().expect("healthy state").clone()
}

/// Wraps `inner` with encryption if `like` encrypts (e.g. Drive's S3 store with the local store's keys).
pub fn wrap_like(like: &Arc<dyn BlobStore>, inner: Arc<dyn BlobStore>) -> Arc<dyn BlobStore> {
    match like.keyring() {
        Some(kr) => EncryptedBlobStore::wrap(inner, kr),
        None => inner,
    }
}

/// DB open and keys checked.
pub struct Started {
    pub db: Db,
    pub keyring: Keyring,
    pub runtime: Runtime,
}

/// Is there encrypted data that requires the master key? (data keys stored in the database).
async fn encrypted_data_exists(database_url: &str) -> anyhow::Result<bool> {
    let db = crate::db::connect(database_url).await?;
    let has = keys::has_keys(&db).await?;
    db.close().await;
    Ok(has)
}

/// Safe startup:
/// 1. Looks for the master key (variable, file or KMS).
/// 2. If there is none and encrypted data exists → clear error (another key is never created).
/// 3. If there is none and the installation is new (or comes from a version without encryption) → generates a key
///    file next to the data directory and warns loudly that it must be saved.
/// 4. Opens the database, checks that the key is the right one and installs it.
pub async fn startup(database_url: &str, blob_dir: &Path) -> anyhow::Result<Started> {
    let mut generated = None;
    let provider: Arc<dyn kek::KekProvider> = match kek::resolve(blob_dir)? {
        Resolved::Found(p) => p,
        Resolved::Missing { path } => {
            if encrypted_data_exists(database_url).await? {
                anyhow::bail!(
                    "There is encrypted data but the master key can't be found: neither the {} variable nor the file {}. \
                     RustMail won't start and won't create a new key (the data would become unreadable). Configure the key \
                     it was encrypted with (RUSTMAIL_MASTER_KEY or RUSTMAIL_MASTER_KEY_FILE) and start again.",
                    kek::ENV_KEY,
                    path.display()
                );
            }
            let k = LocalKek::generate(KeySource::Generated(path.clone()));
            kek::write_key_file(&path, &k).map_err(|e| {
                anyhow::anyhow!(
                    "New installation without a master key and the key file could not be generated: {e}. Generate one with \
                     `rustmail-cli keys init --out <file>` and configure it with RUSTMAIL_MASTER_KEY_FILE."
                )
            })?;
            generated = Some(path);
            Arc::new(k)
        }
    };
    if let KeySource::Kms(_) = provider.source() {
        anyhow::bail!("{}", kek::KMS_PENDING);
    }
    let master = MasterKey::new(provider);
    let db = crate::db::connect(database_url).await?;
    let keyring = Keyring::open(&db, master.clone()).await.map_err(|e| anyhow::anyhow!("{e}"))?;
    install(master);
    let runtime = Runtime { blob_dir: blob_dir.to_path_buf(), generated_key: generated };
    set_runtime(runtime.clone());
    Ok(Started { db, keyring, runtime })
}

/// Big console warning when the master key has just been generated.
pub fn generated_key_banner(path: &Path) -> String {
    let line = "=".repeat(78);
    format!(
        "\n{line}\n  WARNING: RustMail's master encryption key has been generated at\n    {}\n\n  \
         All mail, files and secrets are encrypted with it. IF IT'S LOST, THE DATA CANNOT BE\n  \
         RECOVERED. Copy that file now to a safe place OUTSIDE this server (password manager\n  \
         or safe) and don't keep it alongside the data backups.\n{line}\n",
        path.display()
    )
}
