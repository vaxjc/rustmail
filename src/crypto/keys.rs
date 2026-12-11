//! Data keys (DEK): stored in `enc_keys` wrapped by the master key and unwrapped
//! on demand (with an in-memory cache). Rotation of the master key (rewrap, fast) and of the data
//! key (new one for new data; the previous data is rewrapped in the background).

use super::kek::KekProvider;
use crate::{db::Db, util};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use zeroize::Zeroizing;

/// Key scope. RustMail is one organization per installation: a single active data key.
pub const SCOPE: &str = "instance";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// `enc:v1:` secrets and per-blob keys.
    Data,
    /// Content HMAC for deduplicating in Drive without exposing a SHA-256 of the plaintext.
    Hash,
}

impl Purpose {
    pub fn as_str(self) -> &'static str {
        match self {
            Purpose::Data => "data",
            Purpose::Hash => "hash",
        }
    }
}

/// Startup errors, with the message the server administrator sees.
#[derive(Debug, thiserror::Error)]
pub enum KeyError {
    #[error(
        "The configured master key ({origin}) is not the one that encrypted this data. RustMail won't start so as not to \
         write anything with another key. Configure the right key (RUSTMAIL_MASTER_KEY or RUSTMAIL_MASTER_KEY_FILE); \
         if you lost it, the encrypted data can't be recovered: restore a backup together with its key."
    )]
    WrongKey { origin: String },
    #[error("{0}")]
    Other(#[from] anyhow::Error),
}

/// Master key active in the process and cache of already unwrapped data keys (by id).
pub struct MasterKey {
    pub provider: Arc<dyn KekProvider>,
    cache: Mutex<HashMap<String, Zeroizing<[u8; 32]>>>,
}

impl MasterKey {
    pub fn new(provider: Arc<dyn KekProvider>) -> Arc<Self> {
        Arc::new(Self { provider, cache: Mutex::default() })
    }
}

/// Keys of a database with a master key. Cheap to clone.
#[derive(Clone)]
pub struct Keyring {
    pub db: Db,
    pub master: Arc<MasterKey>,
}

fn dek_aad(purpose: &str, scope: &str, id: &str) -> Vec<u8> {
    format!("orbita-dek-v1|{purpose}|{scope}|{id}").into_bytes()
}

pub async fn meta_get(db: &Db, key: &str) -> anyhow::Result<Option<String>> {
    Ok(sqlx::query_scalar("SELECT value FROM enc_meta WHERE key = $1").bind(key).fetch_optional(db).await?)
}

pub async fn meta_set(db: &Db, key: &str, value: &str) -> anyhow::Result<()> {
    sqlx::query("INSERT INTO enc_meta (key, value) VALUES ($1, $2) ON CONFLICT(key) DO UPDATE SET value = excluded.value")
        .bind(key)
        .bind(value)
        .execute(db)
        .await?;
    Ok(())
}

pub const META_FINGERPRINT: &str = "kek_fingerprint";
pub const META_KEK_ROTATED: &str = "kek_rotated_at";
pub const META_DEK_ROTATED: &str = "dek_rotated_at";
pub const META_CREATED: &str = "created_at";

/// Are there data keys in this DB? (= there is or may be encrypted data).
pub async fn has_keys(db: &Db) -> anyhow::Result<bool> {
    Ok(sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM enc_keys").fetch_one(db).await? > 0)
}

impl Keyring {
    /// Keyring with the master key installed in the process (see [`super::install`]). `None` without encryption.
    pub fn global(db: &Db) -> Option<Keyring> {
        super::master().map(|master| Keyring { db: db.clone(), master })
    }

    /// Opens (or creates on a new installation) the data keys and checks that the master key is the
    /// right one. Never creates new keys if there were already some: with another master key it fails with [`KeyError::WrongKey`].
    pub async fn open(db: &Db, master: Arc<MasterKey>) -> Result<Keyring, KeyError> {
        let kr = Keyring { db: db.clone(), master };
        let fp = kr.master.provider.fingerprint();
        let wrong = || KeyError::WrongKey { origin: kr.master.provider.source().describe() };
        if has_keys(db).await? {
            if let Some(stored) = meta_get(db, META_FINGERPRINT).await? {
                if stored != fp {
                    return Err(wrong());
                }
            }
            for p in [Purpose::Data, Purpose::Hash] {
                if kr.active_id(p).await?.is_none() {
                    kr.create(p).await?;
                } else if kr.active(p).await.is_err() {
                    return Err(wrong());
                }
            }
            meta_set(db, META_FINGERPRINT, &fp).await?;
        } else {
            kr.create(Purpose::Data).await?;
            kr.create(Purpose::Hash).await?;
            meta_set(db, META_FINGERPRINT, &fp).await?;
            if meta_get(db, META_CREATED).await?.is_none() {
                meta_set(db, META_CREATED, &util::now().to_string()).await?;
            }
        }
        Ok(kr)
    }

    async fn create(&self, purpose: Purpose) -> anyhow::Result<String> {
        let id = hex::encode(rand::random::<[u8; 16]>());
        let key = Zeroizing::new(rand::random::<[u8; 32]>());
        let wrapped = self.master.provider.wrap(key.as_slice(), &dek_aad(purpose.as_str(), SCOPE, &id)).await?;
        sqlx::query(
            "INSERT INTO enc_keys (id, purpose, scope, wrapped, kek_id, status, created_at) VALUES ($1, $2, $3, $4, $5, 'active', $6)",
        )
        .bind(&id)
        .bind(purpose.as_str())
        .bind(SCOPE)
        .bind(&wrapped)
        .bind(self.master.provider.fingerprint())
        .bind(util::now())
        .execute(&self.db)
        .await?;
        self.master.cache.lock().expect("healthy cache").insert(id.clone(), key);
        Ok(id)
    }

    async fn active_id(&self, purpose: Purpose) -> anyhow::Result<Option<String>> {
        Ok(sqlx::query_scalar(
            "SELECT id FROM enc_keys WHERE purpose = $1 AND scope = $2 AND status = 'active' ORDER BY created_at DESC LIMIT 1",
        )
        .bind(purpose.as_str())
        .bind(SCOPE)
        .fetch_optional(&self.db)
        .await?)
    }

    /// Active key for encrypting new data: (id, key).
    pub async fn active(&self, purpose: Purpose) -> anyhow::Result<(String, Zeroizing<[u8; 32]>)> {
        let id =
            self.active_id(purpose).await?.ok_or_else(|| anyhow::anyhow!("no active data key (has encryption not been initialized?)"))?;
        let k = self.dek(&id).await?;
        Ok((id, k))
    }

    /// Data key by id (active or retired).
    pub async fn dek(&self, id: &str) -> anyhow::Result<Zeroizing<[u8; 32]>> {
        if let Some(k) = self.master.cache.lock().expect("healthy cache").get(id) {
            return Ok(k.clone());
        }
        let row: Option<(String, String, Vec<u8>)> =
            sqlx::query_as("SELECT purpose, scope, wrapped FROM enc_keys WHERE id = $1").bind(id).fetch_optional(&self.db).await?;
        let (purpose, scope, wrapped) = row.ok_or_else(|| anyhow::anyhow!("unknown data key: {id}"))?;
        let raw = self.master.provider.unwrap(&wrapped, &dek_aad(&purpose, &scope, id)).await?;
        anyhow::ensure!(raw.len() == 32, "data key with invalid size");
        let mut k = Zeroizing::new([0u8; 32]);
        k.copy_from_slice(&raw);
        self.master.cache.lock().expect("healthy cache").insert(id.to_string(), k.clone());
        Ok(k)
    }

    /// Master key rotation: rewraps all data keys with `new` in one transaction.
    /// Doesn't touch a single byte of blobs or secrets. Returns how many keys were rewrapped.
    pub async fn rotate_kek(&self, new: Arc<MasterKey>) -> anyhow::Result<usize> {
        let rows: Vec<(String, String, String)> = sqlx::query_as("SELECT id, purpose, scope FROM enc_keys").fetch_all(&self.db).await?;
        let mut rewrapped = Vec::with_capacity(rows.len());
        for (id, purpose, scope) in &rows {
            let k = self.dek(id).await?;
            let w = new.provider.wrap(k.as_slice(), &dek_aad(purpose, scope, id)).await?;
            // Check before writing: the new key can unwrap what it just wrapped.
            anyhow::ensure!(
                new.provider.unwrap(&w, &dek_aad(purpose, scope, id)).await?.as_slice() == k.as_slice(),
                "the new key fails the check"
            );
            rewrapped.push((id.clone(), w));
        }
        let fp = new.provider.fingerprint();
        let mut tx = self.db.begin().await?;
        for (id, w) in &rewrapped {
            sqlx::query("UPDATE enc_keys SET wrapped = $1, kek_id = $2 WHERE id = $3").bind(w).bind(&fp).bind(id).execute(&mut *tx).await?;
        }
        sqlx::query("INSERT INTO enc_meta (key, value) VALUES ($1, $2) ON CONFLICT(key) DO UPDATE SET value = excluded.value")
            .bind(META_FINGERPRINT)
            .bind(&fp)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO enc_meta (key, value) VALUES ($1, $2) ON CONFLICT(key) DO UPDATE SET value = excluded.value")
            .bind(META_KEK_ROTATED)
            .bind(util::now().to_string())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(rewrapped.len())
    }

    /// Data key rotation: creates a new one (for everything written from now on) and
    /// retires the previous one, which can still be used for reading. Secrets are re-encrypted
    /// right away and blob keys in the background (see `migrate`). Returns the new id.
    pub async fn rotate_dek(&self) -> anyhow::Result<String> {
        let old = self.active_id(Purpose::Data).await?;
        let id = self.create(Purpose::Data).await?;
        if let Some(old) = old {
            sqlx::query("UPDATE enc_keys SET status = 'retired', retired_at = $1 WHERE id = $2")
                .bind(util::now())
                .bind(&old)
                .execute(&self.db)
                .await?;
        }
        meta_set(&self.db, META_DEK_ROTATED, &util::now().to_string()).await?;
        Ok(id)
    }

    /// Data key id (not secret).
    pub async fn active_data_id(&self) -> anyhow::Result<Option<String>> {
        self.active_id(Purpose::Data).await
    }
}
