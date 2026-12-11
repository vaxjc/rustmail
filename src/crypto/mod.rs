//! Cifrado en reposo de RustMail.
//!
//! - [`kek`]: clave maestra (fuera de la BD: variable, archivo 0600 o, en el futuro, un KMS).
//! - [`keys`]: claves de datos por instancia, envueltas por la maestra en `enc_keys`; rotaciones.
//! - [`secret`]: secretos en columnas (`enc:v1:<id>:<base64>`).
//! - [`stream`] y [`store`]: blobs cifrados por segmentos STREAM (lecturas por rango) para disco y S3/R2.
//! - [`migrate`]: cifrado en su sitio de lo guardado antes (secretos al arrancar; blobs en segundo plano).
//! - [`backup`]: copias cifradas (`rustmail-cli backup create|restore` y programadas a S3/R2).
//! - [`sqlcipher`]: BD entera cifrada (opcional, característica `sqlcipher`).
//!
//! Detalles y límites: docs/seguridad.md, «Cifrado en reposo».

pub mod backup;
pub mod cli;
pub mod kek;
pub mod keys;
pub mod migrate;
pub mod secret;
pub mod sqlcipher;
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

/// Algoritmo de todo el cifrado en reposo (secretos, claves y blobs).
pub const ALGORITHM: &str = "XChaCha20-Poly1305";
pub const BLOB_FORMAT: &str = "STREAM (segmentos de 64 KiB), clave aleatoria por blob envuelta con la clave de datos";

static MASTER: RwLock<Option<Arc<MasterKey>>> = RwLock::new(None);
static RUNTIME: RwLock<Option<Runtime>> = RwLock::new(None);

/// Instala la clave maestra del proceso (la usan los ajustes y los secretos, que solo tienen la BD).
pub fn install(m: Arc<MasterKey>) {
    *MASTER.write().expect("clave sana") = Some(m);
}

pub fn master() -> Option<Arc<MasterKey>> {
    MASTER.read().expect("clave sana").clone()
}

/// Lo que se decidió al arrancar (para Administración → Cifrado y las copias programadas).
#[derive(Debug, Clone, Default)]
pub struct Runtime {
    pub db_path: Option<PathBuf>,
    pub blob_dir: PathBuf,
    /// La BD está cifrada entera con SQLCipher.
    pub db_encrypted: bool,
    /// La clave maestra se generó en este arranque (instalación nueva): hay que guardarla.
    pub generated_key: Option<PathBuf>,
}

pub fn set_runtime(r: Runtime) {
    *RUNTIME.write().expect("estado sano") = Some(r);
}

pub fn runtime() -> Option<Runtime> {
    RUNTIME.read().expect("estado sano").clone()
}

/// Envuelve `inner` con cifrado si `like` cifra (p. ej. el almacén S3 de Drive con las claves del local).
pub fn wrap_like(like: &Arc<dyn BlobStore>, inner: Arc<dyn BlobStore>) -> Arc<dyn BlobStore> {
    match like.keyring() {
        Some(kr) => EncryptedBlobStore::wrap(inner, kr),
        None => inner,
    }
}

/// BD abierta y claves comprobadas.
pub struct Started {
    pub db: Db,
    pub keyring: Keyring,
    pub runtime: Runtime,
}

/// ¿Hay datos cifrados que exijan la clave? (BD SQLCipher o claves de datos en la BD).
async fn encrypted_data_exists(database_url: &str) -> anyhow::Result<bool> {
    if let Some(path) = kek::db_file(database_url) {
        if sqlcipher::is_plain_sqlite(&path)? == Some(false) {
            return Ok(true);
        }
        if !path.exists() {
            return Ok(false);
        }
    }
    let db = crate::db::connect(database_url).await?;
    let has = keys::has_keys(&db).await?;
    db.close().await;
    Ok(has)
}

/// Arranque seguro:
/// 1. Busca la clave maestra (variable, archivo o KMS).
/// 2. Si no hay y existen datos cifrados → error claro en español (nunca se crea otra clave).
/// 3. Si no hay y la instalación es nueva (o viene de una versión sin cifrado) → genera un archivo de
///    clave junto al directorio de datos y avisa bien alto de que hay que guardarlo.
/// 4. Abre la BD (con SQLCipher si procede), comprueba que la clave es la buena e instala la clave.
pub async fn startup(database_url: &str, blob_dir: &Path) -> anyhow::Result<Started> {
    let mut generated = None;
    let provider: Arc<dyn kek::KekProvider> = match kek::resolve(database_url)? {
        Resolved::Found(p) => p,
        Resolved::Missing { path } => {
            if encrypted_data_exists(database_url).await? {
                anyhow::bail!(
                    "Hay datos cifrados pero no se encuentra la clave maestra: ni la variable {} ni el archivo {}. \
                     RustMail no arranca y no crea una clave nueva (los datos quedarían ilegibles). Configura la clave \
                     con la que se cifraron (RUSTMAIL_MASTER_KEY o RUSTMAIL_MASTER_KEY_FILE) y vuelve a arrancar.",
                    kek::ENV_KEY,
                    path.display()
                );
            }
            let k = LocalKek::generate(KeySource::Generated(path.clone()));
            kek::write_key_file(&path, &k).map_err(|e| {
                anyhow::anyhow!(
                    "Instalación nueva sin clave maestra y no se pudo generar el archivo de clave: {e}. Genera una con \
                     `rustmail-cli keys init --out <archivo>` y configúrala con RUSTMAIL_MASTER_KEY_FILE."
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
    let (db, db_encrypted) = sqlcipher::open(database_url, &master).await?;
    let keyring = Keyring::open(&db, master.clone()).await.map_err(|e| anyhow::anyhow!("{e}"))?;
    install(master);
    let runtime = Runtime { db_path: kek::db_file(database_url), blob_dir: blob_dir.to_path_buf(), db_encrypted, generated_key: generated };
    set_runtime(runtime.clone());
    Ok(Started { db, keyring, runtime })
}

/// Aviso grande para la consola cuando se acaba de generar la clave maestra.
pub fn generated_key_banner(path: &Path) -> String {
    let line = "=".repeat(78);
    format!(
        "\n{line}\n  ATENCIÓN: se ha generado la clave maestra de cifrado de RustMail en\n    {}\n\n  \
         Todo el correo, los archivos y los secretos se cifran con ella. SI SE PIERDE, LOS DATOS NO SE\n  \
         PUEDEN RECUPERAR. Copia ese archivo ahora a un lugar seguro FUERA de este servidor (gestor de\n  \
         contraseñas o caja fuerte) y no lo guardes junto a las copias de los datos.\n{line}\n",
        path.display()
    )
}
