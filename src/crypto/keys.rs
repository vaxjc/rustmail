//! Claves de datos (DEK): se guardan en `enc_keys` envueltas por la clave maestra y se desenvuelven
//! bajo demanda (con caché en memoria). Rotación de la clave maestra (reenvolver, rápido) y de la clave
//! de datos (nueva para lo nuevo; lo anterior se reenvuelve en segundo plano).

use super::kek::KekProvider;
use crate::{db::Db, util};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use zeroize::Zeroizing;

/// Ámbito de las claves. RustMail es una organización por instalación: una sola clave de datos activa.
pub const SCOPE: &str = "instance";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// Secretos `enc:v1:` y claves de cada blob.
    Data,
    /// HMAC del contenido para deduplicar en Drive sin exponer un SHA-256 del texto en claro.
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

/// Errores del arranque, con el mensaje que ve quien administra el servidor.
#[derive(Debug, thiserror::Error)]
pub enum KeyError {
    #[error(
        "La clave maestra configurada ({origin}) no es la que cifró estos datos. RustMail no arranca para no \
         escribir nada con otra clave. Configura la clave correcta (RUSTMAIL_MASTER_KEY o RUSTMAIL_MASTER_KEY_FILE); \
         si la perdiste, los datos cifrados no se pueden recuperar: restaura una copia junto con su clave."
    )]
    WrongKey { origin: String },
    #[error("{0}")]
    Other(#[from] anyhow::Error),
}

/// Clave maestra activa en el proceso y caché de claves de datos ya desenvueltas (por id).
pub struct MasterKey {
    pub provider: Arc<dyn KekProvider>,
    cache: Mutex<HashMap<String, Zeroizing<[u8; 32]>>>,
}

impl MasterKey {
    pub fn new(provider: Arc<dyn KekProvider>) -> Arc<Self> {
        Arc::new(Self { provider, cache: Mutex::default() })
    }
}

/// Claves de una base de datos con una clave maestra. Barato de clonar.
#[derive(Clone)]
pub struct Keyring {
    pub db: Db,
    pub master: Arc<MasterKey>,
}

fn dek_aad(purpose: &str, scope: &str, id: &str) -> Vec<u8> {
    format!("orbita-dek-v1|{purpose}|{scope}|{id}").into_bytes()
}

pub async fn meta_get(db: &Db, key: &str) -> anyhow::Result<Option<String>> {
    Ok(sqlx::query_scalar("SELECT value FROM enc_meta WHERE key = ?").bind(key).fetch_optional(db).await?)
}

pub async fn meta_set(db: &Db, key: &str, value: &str) -> anyhow::Result<()> {
    sqlx::query("INSERT INTO enc_meta (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value")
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

/// ¿Hay claves de datos en esta BD? (= hay o puede haber datos cifrados).
pub async fn has_keys(db: &Db) -> anyhow::Result<bool> {
    Ok(sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM enc_keys").fetch_one(db).await? > 0)
}

impl Keyring {
    /// Anillo con la clave maestra instalada en el proceso (ver [`super::install`]). `None` sin cifrado.
    pub fn global(db: &Db) -> Option<Keyring> {
        super::master().map(|master| Keyring { db: db.clone(), master })
    }

    /// Abre (o crea en una instalación nueva) las claves de datos y comprueba que la clave maestra es la
    /// buena. Nunca crea claves nuevas si ya había: con otra clave maestra falla con [`KeyError::WrongKey`].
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
        sqlx::query("INSERT INTO enc_keys (id, purpose, scope, wrapped, kek_id, status, created_at) VALUES (?, ?, ?, ?, ?, 'active', ?)")
            .bind(&id)
            .bind(purpose.as_str())
            .bind(SCOPE)
            .bind(&wrapped)
            .bind(self.master.provider.fingerprint())
            .bind(util::now())
            .execute(&self.db)
            .await?;
        self.master.cache.lock().expect("caché sana").insert(id.clone(), key);
        Ok(id)
    }

    async fn active_id(&self, purpose: Purpose) -> anyhow::Result<Option<String>> {
        Ok(sqlx::query_scalar("SELECT id FROM enc_keys WHERE purpose = ? AND scope = ? AND status = 'active' ORDER BY created_at DESC LIMIT 1")
            .bind(purpose.as_str())
            .bind(SCOPE)
            .fetch_optional(&self.db)
            .await?)
    }

    /// Clave activa para cifrar lo nuevo: (id, clave).
    pub async fn active(&self, purpose: Purpose) -> anyhow::Result<(String, Zeroizing<[u8; 32]>)> {
        let id = self.active_id(purpose).await?.ok_or_else(|| anyhow::anyhow!("no hay clave de datos activa (¿falta iniciar el cifrado?)"))?;
        let k = self.dek(&id).await?;
        Ok((id, k))
    }

    /// Clave de datos por id (activa o retirada).
    pub async fn dek(&self, id: &str) -> anyhow::Result<Zeroizing<[u8; 32]>> {
        if let Some(k) = self.master.cache.lock().expect("caché sana").get(id) {
            return Ok(k.clone());
        }
        let row: Option<(String, String, Vec<u8>)> = sqlx::query_as("SELECT purpose, scope, wrapped FROM enc_keys WHERE id = ?").bind(id).fetch_optional(&self.db).await?;
        let (purpose, scope, wrapped) = row.ok_or_else(|| anyhow::anyhow!("clave de datos desconocida: {id}"))?;
        let raw = self.master.provider.unwrap(&wrapped, &dek_aad(&purpose, &scope, id)).await?;
        anyhow::ensure!(raw.len() == 32, "clave de datos con tamaño inválido");
        let mut k = Zeroizing::new([0u8; 32]);
        k.copy_from_slice(&raw);
        self.master.cache.lock().expect("caché sana").insert(id.to_string(), k.clone());
        Ok(k)
    }

    /// Rotación de la clave maestra: reenvuelve todas las claves de datos con `new` en una transacción.
    /// No toca ni un byte de los blobs ni de los secretos. Devuelve cuántas claves se reenvolvieron.
    pub async fn rotate_kek(&self, new: Arc<MasterKey>) -> anyhow::Result<usize> {
        let rows: Vec<(String, String, String)> = sqlx::query_as("SELECT id, purpose, scope FROM enc_keys").fetch_all(&self.db).await?;
        let mut rewrapped = Vec::with_capacity(rows.len());
        for (id, purpose, scope) in &rows {
            let k = self.dek(id).await?;
            let w = new.provider.wrap(k.as_slice(), &dek_aad(purpose, scope, id)).await?;
            // Comprobación antes de escribir: la clave nueva sabe desenvolver lo que acaba de envolver.
            anyhow::ensure!(new.provider.unwrap(&w, &dek_aad(purpose, scope, id)).await?.as_slice() == k.as_slice(), "la clave nueva no supera la comprobación");
            rewrapped.push((id.clone(), w));
        }
        let fp = new.provider.fingerprint();
        let mut tx = self.db.begin().await?;
        for (id, w) in &rewrapped {
            sqlx::query("UPDATE enc_keys SET wrapped = ?, kek_id = ? WHERE id = ?").bind(w).bind(&fp).bind(id).execute(&mut *tx).await?;
        }
        sqlx::query("INSERT INTO enc_meta (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value").bind(META_FINGERPRINT).bind(&fp).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO enc_meta (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value")
            .bind(META_KEK_ROTATED)
            .bind(util::now().to_string())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(rewrapped.len())
    }

    /// Rotación de la clave de datos: crea una nueva (para todo lo que se escriba a partir de ahora) y
    /// retira la anterior, que se sigue pudiendo usar para leer. Los secretos se vuelven a cifrar al
    /// momento y las claves de los blobs, en segundo plano (ver `migrate`). Devuelve el id nuevo.
    pub async fn rotate_dek(&self) -> anyhow::Result<String> {
        let old = self.active_id(Purpose::Data).await?;
        let id = self.create(Purpose::Data).await?;
        if let Some(old) = old {
            sqlx::query("UPDATE enc_keys SET status = 'retired', retired_at = ? WHERE id = ?").bind(util::now()).bind(&old).execute(&self.db).await?;
        }
        meta_set(&self.db, META_DEK_ROTATED, &util::now().to_string()).await?;
        Ok(id)
    }

    /// Id de la clave de datos activa (no secreto).
    pub async fn active_data_id(&self) -> anyhow::Result<Option<String>> {
        self.active_id(Purpose::Data).await
    }
}
