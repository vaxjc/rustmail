//! Comandos locales del cifrado (se ejecutan en el servidor, contra la BD y los blobs, sin la API):
//! `rustmail-cli keys init|status|rotate`, `rustmail-cli db encrypt`, `rustmail-cli backup create|restore`.
//! También están en el binario del servidor (`rustmail keys …`), que es el único que hay en Docker.
//! Leen las mismas variables que el servidor (`RUSTMAIL_DATABASE_URL`, `RUSTMAIL_BLOB_DIR`,
//! `RUSTMAIL_MASTER_KEY`, `RUSTMAIL_MASTER_KEY_FILE`).

use super::{
    backup,
    kek::{self, KekProvider, KeySource, LocalKek, Resolved},
    keys::{meta_get, Keyring, MasterKey, META_DEK_ROTATED, META_KEK_ROTATED},
    migrate, sqlcipher,
};
use crate::{config::Config, db::Db};
use std::{path::PathBuf, sync::Arc};

fn current_provider(cfg: &Config) -> anyhow::Result<Arc<dyn KekProvider>> {
    match kek::resolve(&cfg.database_url)? {
        Resolved::Found(p) => {
            if let KeySource::Kms(_) = p.source() {
                anyhow::bail!("{}", kek::KMS_PENDING);
            }
            Ok(p)
        }
        Resolved::Missing { path } => anyhow::bail!(
            "No se encuentra la clave maestra: ni {} ni el archivo {}. Configura la clave con la que se cifraron los datos.",
            kek::ENV_KEY,
            path.display()
        ),
    }
}

/// Abre la BD existente con la clave configurada (nunca genera una clave).
async fn open_existing(cfg: &Config) -> anyhow::Result<(Db, Keyring, bool)> {
    let master = MasterKey::new(current_provider(cfg)?);
    if let Some(p) = kek::db_file(&cfg.database_url) {
        anyhow::ensure!(p.exists(), "no existe la base de datos {}", p.display());
    }
    let (db, encrypted) = sqlcipher::open(&cfg.database_url, &master).await?;
    let kr = Keyring::open(&db, master.clone()).await.map_err(|e| anyhow::anyhow!("{e}"))?;
    super::install(master);
    Ok((db, kr, encrypted))
}

/// `keys init [--out ARCHIVO]`: genera una clave maestra nueva.
pub fn keys_init(out: Option<PathBuf>) -> anyhow::Result<()> {
    let k = LocalKek::generate(KeySource::Env);
    match out {
        Some(p) => {
            kek::write_key_file(&p, &k)?;
            println!("Clave maestra nueva guardada en {} (permisos 0600).", p.display());
            println!("Configúrala en el servidor con RUSTMAIL_MASTER_KEY_FILE={}", p.display());
        }
        None => {
            println!("{}", k.encoded().as_str());
            eprintln!("Esa es la clave maestra nueva (32 bytes en base64). Configúrala con RUSTMAIL_MASTER_KEY=<clave>");
            eprintln!("o guárdala en un archivo con permisos 0600 y usa RUSTMAIL_MASTER_KEY_FILE=<archivo>.");
        }
    }
    eprintln!("Guarda una copia FUERA de este servidor (gestor de contraseñas o caja fuerte), separada de las");
    eprintln!("copias de los datos. Si se pierde, el correo, los archivos y los secretos cifrados no se pueden recuperar.");
    Ok(())
}

/// `keys status`: de dónde sale la clave, claves de datos y progreso (nunca muestra claves).
pub async fn keys_status() -> anyhow::Result<()> {
    let cfg = Config::from_env()?;
    let (db, kr, encrypted) = open_existing(&cfg).await?;
    let src = kr.master.provider.source();
    let (active, retired): (i64, i64) = sqlx::query_as("SELECT COALESCE(SUM(status = 'active'), 0), COALESCE(SUM(status = 'retired'), 0) FROM enc_keys WHERE purpose = 'data'").fetch_one(&db).await?;
    let job = migrate::load_job(&db).await?;
    let when = |v: Option<String>| v.and_then(|s| s.parse::<i64>().ok()).and_then(|t| chrono::DateTime::from_timestamp(t, 0)).map(|d| d.format("%Y-%m-%d %H:%M UTC").to_string()).unwrap_or_else(|| "nunca".into());
    println!("Clave maestra:      {} (huella {})", src.describe(), kr.master.provider.fingerprint());
    println!("Algoritmo:          {} · blobs: {}", super::ALGORITHM, super::BLOB_FORMAT);
    println!("Claves de datos:    {active} activa, {retired} retiradas");
    println!("Última rotación:    clave maestra {} · clave de datos {}", when(meta_get(&db, META_KEK_ROTATED).await?), when(meta_get(&db, META_DEK_ROTATED).await?));
    println!("Base de datos:      {}", if encrypted { "cifrada entera (SQLCipher)" } else if sqlcipher::AVAILABLE { "en claro (convierte con `rustmail-cli db encrypt`)" } else { "en claro (binario sin SQLCipher)" });
    println!("Secretos en claro:  {}", migrate::plaintext_secrets(&db).await?);
    println!("Blobs:              {} — {} de {} procesados, {} errores", job.state, job.processed, job.total, job.errors);
    db.close().await;
    Ok(())
}

/// `keys rotate --new-key-file ARCHIVO`: reenvuelve las claves de datos con una clave maestra nueva
/// (se genera si el archivo no existe). Rápido: no toca los blobs. Con el servidor parado.
pub async fn keys_rotate(new_key_file: PathBuf) -> anyhow::Result<()> {
    let cfg = Config::from_env()?;
    let (db, kr, encrypted) = open_existing(&cfg).await?;
    let new: Arc<dyn KekProvider> = if new_key_file.exists() {
        Arc::new(LocalKek::new(kek::read_key_file(&new_key_file)?, KeySource::File(new_key_file.clone())))
    } else {
        let k = LocalKek::generate(KeySource::File(new_key_file.clone()));
        kek::write_key_file(&new_key_file, &k)?;
        println!("Clave maestra nueva generada en {} (permisos 0600).", new_key_file.display());
        Arc::new(k)
    };
    anyhow::ensure!(new.fingerprint() != kr.master.provider.fingerprint(), "la clave nueva es la misma que la actual");
    let new_master = MasterKey::new(new);
    let n = kr.rotate_kek(new_master.clone()).await?;
    db.close().await;
    println!("Claves de datos reenvueltas con la clave maestra nueva: {n}.");
    if encrypted {
        let path = kek::db_file(&cfg.database_url).ok_or_else(|| anyhow::anyhow!("BD sin archivo"))?;
        let old_key = sqlcipher::key_for(&kr.master).ok_or_else(|| anyhow::anyhow!("clave de BD no disponible"))?;
        let new_key = sqlcipher::key_for(&new_master).ok_or_else(|| anyhow::anyhow!("clave de BD no disponible"))?;
        sqlcipher::reencrypt_file(&path, Some(&old_key), &new_key, false).await?;
        println!("Base de datos (SQLCipher) cifrada de nuevo con la clave derivada de la nueva clave maestra.");
    }
    println!("Ahora configura el servidor con RUSTMAIL_MASTER_KEY_FILE={} (o RUSTMAIL_MASTER_KEY) y arráncalo.", new_key_file.display());
    println!("Conserva la clave anterior mientras guardes copias de seguridad hechas con ella (`backup restore --key-file`).");
    Ok(())
}

/// `keys rotate --data`: clave de datos nueva para lo nuevo; los secretos se recifran ya y las claves
/// de los blobs se reenvuelven en segundo plano cuando el servidor arranque.
pub async fn keys_rotate_data() -> anyhow::Result<()> {
    let cfg = Config::from_env()?;
    let (db, kr, _) = open_existing(&cfg).await?;
    let id = kr.rotate_dek().await?;
    let n = migrate::migrate_secrets(&kr).await?;
    migrate::request_pass(&db, "rotation").await?;
    db.close().await;
    println!("Clave de datos nueva activa ({}…). Secretos cifrados de nuevo: {n}.", &id[..8]);
    println!("El servidor reenvolverá las claves de los blobs en segundo plano (progreso en Administración → Cifrado).");
    Ok(())
}

/// `db encrypt`: convierte una BD en claro en una BD SQLCipher (con el servidor parado).
pub async fn db_encrypt(keep_original: bool) -> anyhow::Result<()> {
    anyhow::ensure!(
        sqlcipher::AVAILABLE,
        "Este binario de RustMail se compiló sin la característica `sqlcipher`: compila con `cargo build --release --features sqlcipher`"
    );
    let cfg = Config::from_env()?;
    let path = kek::db_file(&cfg.database_url).ok_or_else(|| anyhow::anyhow!("la BD no es un archivo"))?;
    anyhow::ensure!(sqlcipher::is_plain_sqlite(&path)? == Some(true), "la base de datos {} no existe o ya está cifrada", path.display());
    let (db, kr, _) = open_existing(&cfg).await?;
    db.close().await;
    let key = sqlcipher::key_for(&kr.master).ok_or_else(|| anyhow::anyhow!("la clave maestra (KMS) no permite derivar la clave de la BD"))?;
    let kept = sqlcipher::reencrypt_file(&path, None, &key, keep_original).await?;
    println!("Base de datos cifrada con SQLCipher: {}", path.display());
    if let Some(k) = kept {
        println!("La copia en claro anterior quedó en {}: bórrala en cuanto compruebes que el servidor arranca.", k.display());
    }
    Ok(())
}

/// `backup create --out ARCHIVO [--sin-blobs]`.
pub async fn backup_create(out: PathBuf, include_blobs: bool) -> anyhow::Result<()> {
    let cfg = Config::from_env()?;
    let (db, kr, _) = open_existing(&cfg).await?;
    let rep = backup::create(&db, kr.master.provider.as_ref(), include_blobs.then_some(cfg.blob_dir.as_path()), &out).await?;
    db.close().await;
    println!(
        "Copia cifrada creada: {} ({} bytes; BD {} bytes, {} blobs del disco, {} objetos S3/R2 en el manifiesto).",
        rep.path.display(),
        rep.size,
        rep.db_bytes,
        rep.blobs,
        rep.s3_objects
    );
    println!("Para restaurarla hace falta la clave maestra actual (huella {}).", kr.master.provider.fingerprint());
    Ok(())
}

/// `backup restore --in ARCHIVO [--key-file ANTERIOR] [--force]` (con el servidor parado).
pub async fn backup_restore(input: PathBuf, key_file: Option<PathBuf>, force: bool) -> anyhow::Result<()> {
    let cfg = Config::from_env()?;
    let mut providers: Vec<Arc<dyn KekProvider>> = Vec::new();
    if let Some(p) = key_file {
        providers.push(Arc::new(LocalKek::new(kek::read_key_file(&p)?, KeySource::File(p))));
    }
    if let Ok(Resolved::Found(p)) = kek::resolve(&cfg.database_url) {
        providers.push(p);
    }
    anyhow::ensure!(!providers.is_empty(), "falta la clave maestra: configura RUSTMAIL_MASTER_KEY(_FILE) o usa --key-file");
    let db_path = kek::db_file(&cfg.database_url).ok_or_else(|| anyhow::anyhow!("la BD no es un archivo"))?;
    let r = backup::restore(&input, &providers, &db_path, &cfg.blob_dir, force).await?;
    println!("Copia restaurada: base de datos {} ({} bytes) y {} blobs en {}.", db_path.display(), r.db_bytes, r.blobs, cfg.blob_dir.display());
    let s3 = r.manifest["s3_objects"].as_array().map(Vec::len).unwrap_or(0);
    if s3 > 0 {
        println!("Los {s3} archivos de Drive en S3/R2 no van en la copia: deben seguir en su bucket.");
    }
    println!("Arranca el servidor con la clave maestra con la que se hizo la copia (después puedes rotarla con `rustmail-cli keys rotate`).");
    Ok(())
}
