//! Base de datos cifrada entera con SQLCipher (opcional: `cargo build --features sqlcipher`).
//!
//! La clave de la BD se deriva de la clave maestra (HMAC con una etiqueta fija), así que no se guarda en
//! ningún sitio. Una instalación nueva compilada con la característica crea la BD ya cifrada; una BD en
//! claro se convierte con `rustmail-cli db encrypt` (con el servidor parado). Rotar la clave maestra
//! (`rustmail-cli keys rotate`) vuelve a cifrar la BD con la clave derivada nueva.
//!
//! Sin la característica, una BD cifrada se rechaza con un mensaje claro.

use super::MasterKey;
use crate::db::{self, Db};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// ¿Este binario lleva SQLCipher?
pub const AVAILABLE: bool = cfg!(feature = "sqlcipher");

const SQLITE_MAGIC: &[u8; 16] = b"SQLite format 3\0";

/// Clave de SQLCipher en formato de clave en bruto (`x'…'`, sin PBKDF2). `None` con un KMS.
pub fn key_for(master: &MasterKey) -> Option<Zeroizing<String>> {
    let k = master.provider.derive("sqlcipher-v1")?;
    Some(Zeroizing::new(format!("x'{}'", hex::encode_upper(k.as_slice()))))
}

/// `Some(true)` = BD SQLite en claro (o archivo vacío), `Some(false)` = otra cosa (cifrada), `None` = no existe.
pub fn is_plain_sqlite(path: &Path) -> std::io::Result<Option<bool>> {
    use std::io::Read;
    let mut f = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut head = [0u8; 16];
    let mut n = 0;
    while n < 16 {
        let m = f.read(&mut head[n..])?;
        if m == 0 {
            break;
        }
        n += m;
    }
    Ok(Some(n == 0 || (n == 16 && head == *SQLITE_MAGIC)))
}

fn not_a_db(e: &anyhow::Error) -> bool {
    let s = e.to_string();
    s.contains("not a database") || s.contains("file is encrypted")
}

/// Abre la BD según lo que haya en disco y lo que lleve el binario. Devuelve (pool, ¿cifrada?).
pub async fn open(database_url: &str, master: &MasterKey) -> anyhow::Result<(Db, bool)> {
    let path = super::kek::db_file(database_url);
    let state = match &path {
        Some(p) => is_plain_sqlite(p)?,
        None => None,
    };
    match (AVAILABLE, state) {
        (false, Some(false)) => anyhow::bail!(
            "La base de datos {} está cifrada con SQLCipher, pero este binario de RustMail se compiló sin la \
             característica `sqlcipher`. Usa un binario compilado con `cargo build --release --features sqlcipher`.",
            path.as_deref().unwrap_or(Path::new("?")).display()
        ),
        (false, _) => Ok((db::connect(database_url).await?, false)),
        (true, Some(true)) => {
            let empty = path.as_deref().and_then(|p| std::fs::metadata(p).ok()).is_some_and(|m| m.len() == 0);
            if empty {
                return open_encrypted(database_url, master, path.as_deref()).await;
            }
            tracing::warn!("la base de datos no está cifrada con SQLCipher: conviértela con `rustmail-cli db encrypt` (con el servidor parado)");
            Ok((db::connect(database_url).await?, false))
        }
        (true, Some(false)) | (true, None) if path.is_some() => open_encrypted(database_url, master, path.as_deref()).await,
        (true, _) => Ok((db::connect(database_url).await?, false)),
    }
}

async fn open_encrypted(database_url: &str, master: &MasterKey, path: Option<&Path>) -> anyhow::Result<(Db, bool)> {
    let Some(key) = key_for(master) else {
        // Un KMS no expone material para derivar: la BD queda en claro (documentado).
        return Ok((db::connect(database_url).await?, false));
    };
    match db::connect_with_key(database_url, Some(&key)).await {
        Ok(pool) => Ok((pool, true)),
        Err(e) if not_a_db(&e) => anyhow::bail!(
            "No se pudo abrir la base de datos cifrada {} con la clave maestra configurada: la clave no es la \
             correcta. RustMail no arranca. Configura la clave con la que se cifró (RUSTMAIL_MASTER_KEY o RUSTMAIL_MASTER_KEY_FILE).",
            path.unwrap_or(Path::new("?")).display()
        ),
        Err(e) => Err(e),
    }
}

/// Copia `src` (abierta con `src_key` o en claro) en un archivo nuevo cifrado con `dst_key` y sustituye
/// el original. Devuelve la ruta donde queda el original (para borrarlo tras comprobar que todo va bien)
/// o `None` si se borró.
#[cfg(feature = "sqlcipher")]
pub async fn reencrypt_file(src: &Path, src_key: Option<&str>, dst_key: &str, keep_original: bool) -> anyhow::Result<Option<PathBuf>> {
    use sqlx::{sqlite::SqliteConnectOptions, ConnectOptions, Connection};
    let tmp = PathBuf::from(format!("{}.cifrando", src.display()));
    let _ = std::fs::remove_file(&tmp);
    let mut opts = SqliteConnectOptions::new().filename(src);
    if let Some(k) = src_key {
        opts = opts.pragma("key", format!("\"{k}\""));
    }
    let mut conn = opts.connect().await?;
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)").execute(&mut conn).await?;
    sqlx::query("ATTACH DATABASE ?1 AS cifrada KEY ?2").bind(tmp.to_string_lossy().to_string()).bind(dst_key).execute(&mut conn).await?;
    sqlx::query("SELECT sqlcipher_export('cifrada')").execute(&mut conn).await?;
    sqlx::query("DETACH DATABASE cifrada").execute(&mut conn).await?;
    conn.close().await?;
    for ext in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{ext}", src.display()));
    }
    let kept = if keep_original {
        let bak = PathBuf::from(format!("{}.sin-cifrar.bak", src.display()));
        std::fs::rename(src, &bak)?;
        Some(bak)
    } else {
        std::fs::remove_file(src)?;
        None
    };
    std::fs::rename(&tmp, src)?;
    Ok(kept)
}

#[cfg(not(feature = "sqlcipher"))]
pub async fn reencrypt_file(_src: &Path, _src_key: Option<&str>, _dst_key: &str, _keep_original: bool) -> anyhow::Result<Option<PathBuf>> {
    anyhow::bail!("Este binario de RustMail se compiló sin la característica `sqlcipher` (cargo build --release --features sqlcipher)")
}
