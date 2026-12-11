//! Local encryption commands (run on the server, against the DB and blobs, without the API):
//! `rustmail-cli keys init|status|rotate`, `rustmail-cli backup create|restore`.
//! They're also in the server binary (`rustmail keys …`), which is the only one available in Docker.
//! They read the same variables as the server (`RUSTMAIL_DATABASE_URL`, `RUSTMAIL_BLOB_DIR`,
//! `RUSTMAIL_MASTER_KEY`, `RUSTMAIL_MASTER_KEY_FILE`).

use super::{
    backup,
    kek::{self, KekProvider, KeySource, LocalKek, Resolved},
    keys::{Keyring, META_DEK_ROTATED, META_KEK_ROTATED, MasterKey, meta_get},
    migrate,
};
use crate::{config::Config, db::Db};
use std::{path::PathBuf, sync::Arc};

fn current_provider(cfg: &Config) -> anyhow::Result<Arc<dyn KekProvider>> {
    match kek::resolve(&cfg.blob_dir)? {
        Resolved::Found(p) => {
            if let KeySource::Kms(_) = p.source() {
                anyhow::bail!("{}", kek::KMS_PENDING);
            }
            Ok(p)
        }
        Resolved::Missing { path } => anyhow::bail!(
            "Master key not found: neither {} nor the file {}. Configure the key the data was encrypted with.",
            kek::ENV_KEY,
            path.display()
        ),
    }
}

/// Opens the existing DB with the configured key (never generates a key).
async fn open_existing(cfg: &Config) -> anyhow::Result<(Db, Keyring)> {
    let master = MasterKey::new(current_provider(cfg)?);
    let db = crate::db::connect(&cfg.database_url).await?;
    let kr = Keyring::open(&db, master.clone()).await.map_err(|e| anyhow::anyhow!("{e}"))?;
    super::install(master);
    Ok((db, kr))
}

/// `keys init [--out FILE]`: generates a new master key.
pub fn keys_init(out: Option<PathBuf>) -> anyhow::Result<()> {
    let k = LocalKek::generate(KeySource::Env);
    match out {
        Some(p) => {
            kek::write_key_file(&p, &k)?;
            println!("New master key saved to {} (permissions 0600).", p.display());
            println!("Configure it on the server with RUSTMAIL_MASTER_KEY_FILE={}", p.display());
        }
        None => {
            println!("{}", k.encoded().as_str());
            eprintln!("That's the new master key (32 bytes in base64). Configure it with RUSTMAIL_MASTER_KEY=<key>");
            eprintln!("or save it in a file with permissions 0600 and use RUSTMAIL_MASTER_KEY_FILE=<file>.");
        }
    }
    eprintln!("Keep a copy OUTSIDE this server (password manager or safe), separate from the");
    eprintln!("data backups. If it's lost, encrypted mail, files and secrets can't be recovered.");
    Ok(())
}

/// `keys status`: where the key comes from, data keys and progress (never shows keys).
pub async fn keys_status() -> anyhow::Result<()> {
    let cfg = Config::from_env()?;
    let (db, kr) = open_existing(&cfg).await?;
    let src = kr.master.provider.source();
    let (active, retired): (i64, i64) = sqlx::query_as(
        "SELECT COUNT(*) FILTER (WHERE status = 'active'), COUNT(*) FILTER (WHERE status = 'retired') FROM enc_keys WHERE purpose = 'data'",
    )
    .fetch_one(&db)
    .await?;
    let job = migrate::load_job(&db).await?;
    let when = |v: Option<String>| {
        v.and_then(|s| s.parse::<i64>().ok())
            .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
            .map(|d| d.format("%Y-%m-%d %H:%M UTC").to_string())
            .unwrap_or_else(|| "never".into())
    };
    println!("Master key:         {} (fingerprint {})", src.describe(), kr.master.provider.fingerprint());
    println!("Algorithm:          {} · blobs: {}", super::ALGORITHM, super::BLOB_FORMAT);
    println!("Data keys:          {active} active, {retired} retired");
    println!(
        "Last rotation:      master key {} · data key {}",
        when(meta_get(&db, META_KEK_ROTATED).await?),
        when(meta_get(&db, META_DEK_ROTATED).await?)
    );
    println!("Plaintext secrets:  {}", migrate::plaintext_secrets(&db).await?);
    println!("Blobs:              {} — {} of {} processed, {} errors", job.state, job.processed, job.total, job.errors);
    db.close().await;
    Ok(())
}

/// `keys rotate --new-key-file FILE`: rewraps the data keys with a new master key
/// (generated if the file doesn't exist). Fast: doesn't touch the blobs. With the server stopped.
pub async fn keys_rotate(new_key_file: PathBuf) -> anyhow::Result<()> {
    let cfg = Config::from_env()?;
    let (db, kr) = open_existing(&cfg).await?;
    let new: Arc<dyn KekProvider> = if new_key_file.exists() {
        Arc::new(LocalKek::new(kek::read_key_file(&new_key_file)?, KeySource::File(new_key_file.clone())))
    } else {
        let k = LocalKek::generate(KeySource::File(new_key_file.clone()));
        kek::write_key_file(&new_key_file, &k)?;
        println!("New master key generated at {} (permissions 0600).", new_key_file.display());
        Arc::new(k)
    };
    anyhow::ensure!(new.fingerprint() != kr.master.provider.fingerprint(), "the new key is the same as the current one");
    let new_master = MasterKey::new(new);
    let n = kr.rotate_kek(new_master.clone()).await?;
    db.close().await;
    println!("Data keys rewrapped with the new master key: {n}.");
    println!("Now configure the server with RUSTMAIL_MASTER_KEY_FILE={} (or RUSTMAIL_MASTER_KEY) and start it.", new_key_file.display());
    println!("Keep the previous key as long as you keep backups made with it (`backup restore --key-file`).");
    Ok(())
}

/// `keys rotate --data`: new data key for new data; secrets are re-encrypted now and blob
/// keys are rewrapped in the background when the server starts.
pub async fn keys_rotate_data() -> anyhow::Result<()> {
    let cfg = Config::from_env()?;
    let (db, kr) = open_existing(&cfg).await?;
    let id = kr.rotate_dek().await?;
    let n = migrate::migrate_secrets(&kr).await?;
    migrate::request_pass(&db, "rotation").await?;
    db.close().await;
    println!("New data key active ({}…). Secrets re-encrypted: {n}.", &id[..8]);
    println!("The server will rewrap the blob keys in the background (progress in Admin → Encryption).");
    Ok(())
}

/// `backup create --out FILE [--no-blobs]`.
pub async fn backup_create(out: PathBuf, include_blobs: bool) -> anyhow::Result<()> {
    let cfg = Config::from_env()?;
    let (db, kr) = open_existing(&cfg).await?;
    let rep =
        backup::create(&db, &cfg.database_url, kr.master.provider.as_ref(), include_blobs.then_some(cfg.blob_dir.as_path()), &out).await?;
    db.close().await;
    println!(
        "Encrypted backup created: {} ({} bytes; DB {} bytes, {} blobs from disk, {} S3/R2 objects in the manifest).",
        rep.path.display(),
        rep.size,
        rep.db_bytes,
        rep.blobs,
        rep.s3_objects
    );
    println!("Restoring it requires the current master key (fingerprint {}).", kr.master.provider.fingerprint());
    Ok(())
}

/// `backup restore --in FILE [--key-file PREVIOUS] [--force]` (with the server stopped).
pub async fn backup_restore(input: PathBuf, key_file: Option<PathBuf>, force: bool) -> anyhow::Result<()> {
    let cfg = Config::from_env()?;
    let mut providers: Vec<Arc<dyn KekProvider>> = Vec::new();
    if let Some(p) = key_file {
        providers.push(Arc::new(LocalKek::new(kek::read_key_file(&p)?, KeySource::File(p))));
    }
    if let Ok(Resolved::Found(p)) = kek::resolve(&cfg.blob_dir) {
        providers.push(p);
    }
    anyhow::ensure!(!providers.is_empty(), "master key missing: configure RUSTMAIL_MASTER_KEY(_FILE) or use --key-file");
    let r = backup::restore(&input, &providers, &cfg.database_url, &cfg.blob_dir, force).await?;
    println!("Backup restored: PostgreSQL database ({} bytes of pg_dump) and {} blobs in {}.", r.db_bytes, r.blobs, cfg.blob_dir.display());
    let s3 = r.manifest["s3_objects"].as_array().map(Vec::len).unwrap_or(0);
    if s3 > 0 {
        println!("The {s3} Drive files in S3/R2 aren't included in the backup: they must stay in their bucket.");
    }
    println!(
        "Start the server with the master key the backup was made with (you can rotate it afterwards with `rustmail-cli keys rotate`)."
    );
    Ok(())
}
