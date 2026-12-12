//! Encrypted backups (`rustmail-cli backup create|restore` and scheduled backups to S3/R2 or to a
//! local directory, `RUSTMAIL_BACKUP_DIR`).
//!
//! `.obk` file:
//! ```text
//! "ORBBAK01" · u32 BE length · public JSON header (format, date, master key fingerprint,
//!   file key wrapped by the master key, nonce prefix)
//! body encrypted with STREAM (XChaCha20-Poly1305, 64 KiB segments, detects truncation):
//!   entries   'E' · u16 BE name length · name · u64 BE size · bytes
//!   end       'Z'
//! ```
//! Entries: `manifest.json` (date, version, blob count, Drive S3/R2 keys still in the
//! bucket), `db/rustmail.pgdump` (consistent PostgreSQL snapshot made with `pg_dump --format=custom`,
//! without blocking the server) and, if requested, `blobs/<key>` with each on-disk blob **exactly as
//! stored** (already encrypted).
//!
//! `pg_dump`/`pg_restore` must be installed with a major version at least as new as the server's: they are
//! looked up in `RUSTMAIL_PG_BIN_DIR`, then `PATH`, then the usual install directories (see [`pg`]).
//!
//! Restoring needs the master key the backup was made with (or a later one if it was rotated
//! afterwards: then `--key-file` with the earlier one). The master key never goes inside the backup.

use super::{
    MasterKey,
    kek::KekProvider,
    keys::{meta_get, meta_set},
    stream::{SegCipher, SegReader, SegWriter},
};
use crate::{
    blob::{BlobStore, ByteStream, REPLACE_SUFFIX, s3::S3BlobStore, valid_key},
    db::Db,
    util,
};
use axum::body::Bytes;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::{BufReader, BufWriter, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::Duration,
};
use tokio::sync::{Notify, watch};
use zeroize::Zeroizing;

pub const MAGIC: &[u8; 8] = b"ORBBAK01";
/// PostgreSQL dump (`pg_dump --format=custom`) inside the backup.
const DB_ENTRY: &str = "db/rustmail.pgdump";
/// SQLite database files in backups made by versions before PostgreSQL: they cannot be restored.
const SQLITE_DB_ENTRIES: [&str; 2] = ["db/rustmail.db", "db/mailcore.db"];

#[derive(Serialize, Deserialize)]
struct PublicHeader {
    format: u32,
    created_at: i64,
    kek: String,
    wrapped: String,
    prefix: String,
    note: String,
}

fn aad(created_at: i64) -> Vec<u8> {
    format!("orbita-backup-v1|{created_at}").into_bytes()
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub path: PathBuf,
    pub size: u64,
    pub db_bytes: u64,
    pub blobs: u64,
    pub s3_objects: u64,
    pub created_at: i64,
}

fn write_entry_header(w: &mut impl Write, name: &str, size: u64) -> std::io::Result<()> {
    w.write_all(b"E")?;
    w.write_all(&(name.len() as u16).to_be_bytes())?;
    w.write_all(name.as_bytes())?;
    w.write_all(&size.to_be_bytes())
}

fn write_file_entry(w: &mut impl Write, name: &str, path: &Path) -> std::io::Result<u64> {
    let mut f = std::fs::File::open(path)?;
    let size = f.metadata()?.len();
    write_entry_header(w, name, size)?;
    let copied = std::io::copy(&mut (&mut f).take(size), w)?;
    if copied != size {
        return Err(std::io::Error::other(format!("{name} changed size while being copied")));
    }
    Ok(size)
}

fn local_files(root: &Path) -> Vec<(String, PathBuf)> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name.ends_with(".tmp") || name.ends_with(".part") || name.ends_with(REPLACE_SUFFIX) {
                continue;
            }
            let p = e.path();
            if p.is_dir() {
                walk(root, &p, out);
            } else if let Ok(rel) = p.strip_prefix(root) {
                let key = rel.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect::<Vec<_>>().join("/");
                if valid_key(&key) {
                    out.push((key, p));
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out
}

/// Creates an encrypted backup at `out` (which must not exist). `blob_root` = include the on-disk blobs.
/// `database_url` is the database `db` is connected to (pg_dump opens its own connection).
pub async fn create(
    db: &Db,
    database_url: &str,
    provider: &dyn KekProvider,
    blob_root: Option<&Path>,
    out: &Path,
) -> anyhow::Result<Report> {
    anyhow::ensure!(!out.exists(), "{} already exists: not overwriting it", out.display());
    let created_at = util::now();
    // 1. Consistent snapshot of the database (pg_dump runs in a single repeatable-read transaction).
    let snap = PathBuf::from(format!("{}.bd-temporal", out.display()));
    let _ = std::fs::remove_file(&snap);
    if let Err(e) = pg::dump(db, database_url, &snap).await {
        let _ = std::fs::remove_file(&snap);
        return Err(e);
    }
    // 2. Manifest.
    let s3_keys: Vec<String> = sqlx::query_scalar("SELECT key FROM drive_blobs WHERE backend = 's3' ORDER BY key").fetch_all(db).await?;
    let blobs = blob_root.map(local_files).unwrap_or_default();
    let manifest = json!({
        "format": 1,
        "created_at": created_at,
        "version": env!("CARGO_PKG_VERSION"),
        "blobs": blobs.len(),
        "blobs_included": blob_root.is_some(),
        "database": "postgresql",
        "s3_objects": s3_keys,
        "note": "Blobs are included exactly as stored (already encrypted). Drive's S3/R2 objects stay in their bucket.",
    });
    // 3. File key, wrapped by the master key.
    let key = Zeroizing::new(rand::random::<[u8; 32]>());
    let prefix: [u8; 19] = rand::random();
    let header = PublicHeader {
        format: 1,
        created_at,
        kek: provider.fingerprint(),
        wrapped: STANDARD.encode(provider.wrap(key.as_slice(), &aad(created_at)).await?),
        prefix: STANDARD.encode(prefix),
        note: "RustMail encrypted backup: restore it with `rustmail-cli backup restore` and the master key".into(),
    };
    let out_p = out.to_path_buf();
    let snap2 = snap.clone();
    let s3_count = s3_keys.len() as u64;
    let res = tokio::task::spawn_blocking(move || -> anyhow::Result<Report> {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let f = opts.open(&out_p)?;
        let mut bw = BufWriter::new(f);
        let hj = serde_json::to_vec(&header)?;
        bw.write_all(MAGIC)?;
        bw.write_all(&(hj.len() as u32).to_be_bytes())?;
        bw.write_all(&hj)?;
        let mut w = SegWriter::new(bw, SegCipher::new(&key, &prefix));
        let mj = serde_json::to_vec_pretty(&manifest)?;
        write_entry_header(&mut w, "manifest.json", mj.len() as u64)?;
        w.write_all(&mj)?;
        let db_bytes = write_file_entry(&mut w, DB_ENTRY, &snap2)?;
        let mut n = 0u64;
        for (k, p) in &blobs {
            match write_file_entry(&mut w, &format!("blobs/{k}"), p) {
                Ok(_) => n += 1,
                // Deleted while the backup was being made: it wasn't in the DB snapshot or no longer matters.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        w.write_all(b"Z")?;
        let bw = w.finish()?;
        let f = bw.into_inner().map_err(|e| e.into_error())?;
        f.sync_all()?;
        let size = f.metadata()?.len();
        Ok(Report { path: out_p, size, db_bytes, blobs: n, s3_objects: s3_count, created_at })
    })
    .await?;
    let _ = std::fs::remove_file(&snap);
    if res.is_err() {
        let _ = std::fs::remove_file(out);
    }
    res
}

/// Reads a backup's public header (without decrypting anything).
pub fn inspect(input: &Path) -> anyhow::Result<Value> {
    let mut f = BufReader::new(std::fs::File::open(input)?);
    let h = read_header(&mut f)?;
    Ok(json!({"format": h.format, "created_at": h.created_at, "kek": h.kek}))
}

fn read_header(r: &mut impl Read) -> anyhow::Result<PublicHeader> {
    let mut magic = [0u8; 8];
    r.read_exact(&mut magic).map_err(|_| anyhow::anyhow!("not a RustMail backup"))?;
    anyhow::ensure!(&magic == MAGIC, "not a RustMail backup (unknown format)");
    let mut len = [0u8; 4];
    r.read_exact(&mut len)?;
    let len = u32::from_be_bytes(len) as usize;
    anyhow::ensure!(len < 64 * 1024, "invalid backup header");
    let mut hj = vec![0u8; len];
    r.read_exact(&mut hj)?;
    Ok(serde_json::from_slice(&hj)?)
}

#[derive(Debug, Clone, Serialize)]
pub struct Restored {
    pub created_at: i64,
    pub db_bytes: u64,
    pub blobs: u64,
    pub manifest: Value,
}

/// Restores a backup: the DB into the PostgreSQL database `database_url` (with `pg_restore`) and the
/// blobs into `dest_blobs`. With the server stopped. Without `force` the target database must be empty.
/// `providers` = master keys to try (the current one and, if it was rotated, the earlier ones).
pub async fn restore(
    input: &Path,
    providers: &[Arc<dyn KekProvider>],
    database_url: &str,
    dest_blobs: &Path,
    force: bool,
) -> anyhow::Result<Restored> {
    anyhow::ensure!(
        force || !pg::has_schema(database_url).await?,
        "the target database already has RustMail data: to replace it use --force (with the server stopped)"
    );
    let mut f = BufReader::new(std::fs::File::open(input)?);
    let h = read_header(&mut f)?;
    let wrapped = STANDARD.decode(&h.wrapped)?;
    let mut key = None;
    for p in providers {
        if let Ok(k) = p.unwrap(&wrapped, &aad(h.created_at)).await {
            key = Some(k);
            break;
        }
    }
    let key = key.ok_or_else(|| {
        anyhow::anyhow!(
            "None of the given master keys opens this backup (it was made with the key with fingerprint {}). \
             If you rotated the key afterwards, use --key-file with the earlier key.",
            h.kek
        )
    })?;
    anyhow::ensure!(key.len() == 32, "invalid backup key");
    let mut k = [0u8; 32];
    k.copy_from_slice(&key);
    let mut prefix = [0u8; 19];
    let pb = STANDARD.decode(&h.prefix)?;
    anyhow::ensure!(pb.len() == 19, "invalid backup header");
    prefix.copy_from_slice(&pb);
    let cipher = SegCipher::new(&k, &prefix);
    let dest_blobs = dest_blobs.to_path_buf();
    let created_at = h.created_at;
    let work = dest_blobs.parent().filter(|d| !d.as_os_str().is_empty()).map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
    std::fs::create_dir_all(&work)?;
    let db_tmp = work.join(format!(".rustmail-restoring-{}.pgdump", ulid::Ulid::generate().to_string().to_lowercase()));
    let dump = db_tmp.clone();
    let res = tokio::task::spawn_blocking(move || -> anyhow::Result<Restored> {
        let mut r = BufReader::new(SegReader::new(f, cipher));
        let mut manifest = Value::Null;
        let (mut db_bytes, mut blobs) = (0u64, 0u64);
        let db_tmp = dump;
        loop {
            let mut t = [0u8; 1];
            r.read_exact(&mut t).map_err(|_| anyhow::anyhow!("the backup is incomplete (truncated)"))?;
            match t[0] {
                b'Z' => break,
                b'E' => {}
                _ => anyhow::bail!("the backup is damaged"),
            }
            let mut l = [0u8; 2];
            r.read_exact(&mut l)?;
            let mut name = vec![0u8; u16::from_be_bytes(l) as usize];
            r.read_exact(&mut name)?;
            let name = String::from_utf8(name)?;
            let mut sz = [0u8; 8];
            r.read_exact(&mut sz)?;
            let size = u64::from_be_bytes(sz);
            let mut body = (&mut r).take(size);
            if name == "manifest.json" {
                let mut buf = Vec::new();
                body.read_to_end(&mut buf)?;
                manifest = serde_json::from_slice(&buf)?;
            } else if SQLITE_DB_ENTRIES.contains(&name.as_str()) {
                anyhow::bail!(
                    "this backup is from a RustMail version before PostgreSQL (it contains a SQLite database) \
                     and can't be restored in this version"
                );
            } else if name == DB_ENTRY {
                let mut out = std::fs::File::create(&db_tmp)?;
                db_bytes = std::io::copy(&mut body, &mut out)?;
                out.sync_all()?;
            } else if let Some(k) = name.strip_prefix("blobs/") {
                anyhow::ensure!(valid_key(k), "invalid blob key in the backup: {k}");
                let p = dest_blobs.join(k);
                std::fs::create_dir_all(p.parent().expect("the key has a directory"))?;
                let tmp = PathBuf::from(format!("{}.{REPLACE_SUFFIX}", p.display()));
                let mut out = std::fs::File::create(&tmp)?;
                std::io::copy(&mut body, &mut out)?;
                out.sync_all()?;
                std::fs::rename(&tmp, &p)?;
                blobs += 1;
            } else {
                std::io::copy(&mut body, &mut std::io::sink())?;
            }
        }
        anyhow::ensure!(db_bytes > 0, "the backup doesn't contain the database");
        Ok(Restored { created_at, db_bytes, blobs, manifest })
    })
    .await
    .map_err(anyhow::Error::from)
    .and_then(|r| r);
    let res = match res {
        Ok(r) => pg::restore(database_url, &db_tmp).await.map(|_| r),
        Err(e) => Err(e),
    };
    let _ = std::fs::remove_file(&db_tmp);
    res
}

// ---------- Scheduled backups to S3/R2 ----------

pub const META_SCHEDULE: &str = "backup_schedule";
pub const META_LAST: &str = "backup_last";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Schedule {
    pub enabled: bool,
    /// Every how many hours (1–168).
    pub interval_hours: u32,
    /// Backups kept in the bucket (1–365).
    pub retention: u32,
    /// Include the on-disk blobs (mail and files). Without them only the DB goes.
    pub include_blobs: bool,
    /// Where they go: `s3` (the S3/R2 bucket configured for Drive) or `local` (`RUSTMAIL_BACKUP_DIR`).
    pub destination: String,
}

impl Default for Schedule {
    fn default() -> Self {
        Self { enabled: false, interval_hours: 24, retention: 7, include_blobs: true, destination: DEST_S3.into() }
    }
}

pub const DEST_S3: &str = "s3";
pub const DEST_LOCAL: &str = "local";

/// Directory for scheduled backups on this machine (`RUSTMAIL_BACKUP_DIR`), if configured. It's set by
/// whoever runs the server, never from the web app: an administrator can't write files anywhere else.
pub fn local_dir() -> Option<PathBuf> {
    crate::envvar::non_empty("RUSTMAIL_BACKUP_DIR").map(|v| PathBuf::from(v.trim()))
}

/// Is the schedule's destination usable? `Err` with the reason to show.
pub async fn destination_ready(db: &Db, destination: &str) -> Result<(), String> {
    match destination {
        DEST_LOCAL if local_dir().is_some() => Ok(()),
        DEST_LOCAL => Err("Set RUSTMAIL_BACKUP_DIR on the server to back up to a local directory".into()),
        DEST_S3 => match crate::drive::storage::load(db).await {
            Ok(c) if c.s3.is_some() => Ok(()),
            Ok(_) => Err("Set up S3/R2 storage first in Admin → Storage".into()),
            Err(e) => Err(e.to_string()),
        },
        _ => Err("Destination: \"s3\" or \"local\"".into()),
    }
}

pub async fn load_schedule(db: &Db) -> anyhow::Result<Schedule> {
    Ok(meta_get(db, META_SCHEDULE).await?.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default())
}

pub async fn save_schedule(db: &Db, s: &Schedule) -> anyhow::Result<()> {
    meta_set(db, META_SCHEDULE, &serde_json::to_string(s)?).await
}

pub async fn last_run(db: &Db) -> anyhow::Result<Value> {
    Ok(meta_get(db, META_LAST).await?.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or(Value::Null))
}

fn file_stream(path: PathBuf) -> ByteStream {
    use tokio::io::AsyncReadExt;
    Box::pin(futures_util::stream::unfold(None::<tokio::fs::File>, move |f| {
        let path = path.clone();
        async move {
            let mut f = match f {
                Some(f) => f,
                None => match tokio::fs::File::open(&path).await {
                    Ok(f) => f,
                    Err(e) => return Some((Err(e), None)),
                },
            };
            let mut buf = vec![0u8; 1024 * 1024];
            match f.read(&mut buf).await {
                Ok(0) => None,
                Ok(n) => {
                    buf.truncate(n);
                    Some((Ok(Bytes::from(buf)), Some(f)))
                }
                Err(e) => Some((Err(e), None)),
            }
        }
    }))
}

/// Makes a backup and stores it at the schedule's destination: the S3/R2 bucket configured in Drive
/// (`backups/` prefix) or `RUSTMAIL_BACKUP_DIR`; then applies retention there.
pub async fn run_scheduled_once(
    db: &Db,
    database_url: &str,
    master: &MasterKey,
    blob_root: &Path,
    work_dir: &Path,
) -> anyhow::Result<Value> {
    let sched = load_schedule(db).await?;
    if sched.destination == DEST_LOCAL {
        let dir = local_dir().ok_or_else(|| anyhow::anyhow!("Set RUSTMAIL_BACKUP_DIR on the server to back up to a local directory"))?;
        return run_local(db, database_url, master, blob_root, &dir, &sched).await;
    }
    let cfg = crate::drive::storage::load(db)
        .await?
        .s3
        .ok_or_else(|| anyhow::anyhow!("Set up S3/R2 storage in Admin → Storage for scheduled backups"))?;
    std::fs::create_dir_all(work_dir)?;
    let tmp = work_dir.join(format!(".rustmail-backup-{}.obk", ulid::Ulid::generate().to_string().to_lowercase()));
    let rep = create(db, database_url, master.provider.as_ref(), sched.include_blobs.then_some(blob_root), &tmp).await;
    let rep = match rep {
        Ok(r) => r,
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
    };
    let store = S3BlobStore::new(cfg);
    let up = store.put_stream("backups", file_stream(tmp.clone()), u64::MAX).await;
    let _ = std::fs::remove_file(&tmp);
    let stored = up?;
    sqlx::query("INSERT INTO enc_backups (id, location, key, size, created_at) VALUES ($1, 's3', $2, $3, $4)")
        .bind(format!("bak_{}", ulid::Ulid::generate().to_string().to_lowercase()))
        .bind(&stored.key)
        .bind(rep.size as i64)
        .bind(rep.created_at)
        .execute(db)
        .await?;
    // Retention: the oldest ones are deleted.
    let old: Vec<(String, String)> =
        sqlx::query_as("SELECT id, key FROM enc_backups WHERE location = 's3' ORDER BY created_at DESC, id DESC OFFSET $1")
            .bind(sched.retention.max(1) as i64)
            .fetch_all(db)
            .await?;
    for (id, key) in old {
        store.delete(&key).await?;
        sqlx::query("DELETE FROM enc_backups WHERE id = $1").bind(&id).execute(db).await?;
    }
    Ok(json!({"destination": DEST_S3, "key": stored.key, "size": rep.size, "blobs": rep.blobs}))
}

/// File name of a scheduled backup in the local directory (also what `enc_backups.key` holds).
fn local_name(created_at: i64) -> String {
    let date = chrono::DateTime::from_timestamp(created_at, 0).unwrap_or_default().format("%Y%m%d-%H%M%S");
    format!("rustmail-backup-{date}-{}.obk", &ulid::Ulid::generate().to_string().to_lowercase()[20..])
}

/// A local name we created (never a path: retention only deletes inside the directory).
fn is_local_name(name: &str) -> bool {
    name.starts_with("rustmail-backup-") && name.ends_with(".obk") && !name.contains(['/', '\\']) && !name.contains("..")
}

/// Scheduled backup into `dir`: written to a hidden temp file and renamed when complete, readable only by
/// the server's user. Same format and encryption as `backup create`.
pub async fn run_local(
    db: &Db,
    database_url: &str,
    master: &MasterKey,
    blob_root: &Path,
    dir: &Path,
    sched: &Schedule,
) -> anyhow::Result<Value> {
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".rustmail-backup-{}.obk.part", ulid::Ulid::generate().to_string().to_lowercase()));
    let rep = match create(db, database_url, master.provider.as_ref(), sched.include_blobs.then_some(blob_root), &tmp).await {
        Ok(r) => r,
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    let name = local_name(rep.created_at);
    std::fs::rename(&tmp, dir.join(&name))?;
    sqlx::query("INSERT INTO enc_backups (id, location, key, size, created_at) VALUES ($1, 'local', $2, $3, $4)")
        .bind(format!("bak_{}", ulid::Ulid::generate().to_string().to_lowercase()))
        .bind(&name)
        .bind(rep.size as i64)
        .bind(rep.created_at)
        .execute(db)
        .await?;
    let old: Vec<(String, String)> =
        sqlx::query_as("SELECT id, key FROM enc_backups WHERE location = 'local' ORDER BY created_at DESC, id DESC OFFSET $1")
            .bind(sched.retention.max(1) as i64)
            .fetch_all(db)
            .await?;
    for (id, key) in old {
        if is_local_name(&key) {
            match std::fs::remove_file(dir.join(&key)) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        sqlx::query("DELETE FROM enc_backups WHERE id = $1").bind(&id).execute(db).await?;
    }
    Ok(json!({"destination": DEST_LOCAL, "key": name, "size": rep.size, "blobs": rep.blobs}))
}

fn trigger_notify() -> &'static Notify {
    static N: OnceLock<Notify> = OnceLock::new();
    N.get_or_init(Notify::new)
}

/// Requests a backup now (Admin → Encryption → "Back up now").
pub fn trigger() {
    trigger_notify().notify_one();
}

async fn record(db: &Db, res: &anyhow::Result<Value>) {
    let v = match res {
        Ok(v) => json!({"at": util::now(), "ok": true, "detail": v}),
        Err(e) => json!({"at": util::now(), "ok": false, "error": e.to_string()}),
    };
    if let Err(e) = meta_set(db, META_LAST, &v.to_string()).await {
        tracing::warn!(error = %e, "backups: could not save the result");
    }
}

/// Scheduler: every 10 minutes checks whether a backup is due (or when requested from the admin console).
pub async fn run_scheduler(
    db: Db,
    database_url: String,
    master: Arc<MasterKey>,
    blob_root: PathBuf,
    work_dir: PathBuf,
    mut stop: watch::Receiver<bool>,
) {
    loop {
        let manual = tokio::select! {
            _ = stop.changed() => return,
            _ = trigger_notify().notified() => true,
            _ = tokio::time::sleep(Duration::from_secs(600)) => false,
        };
        let due = async {
            let s = load_schedule(&db).await?;
            if manual {
                return anyhow::Ok(true);
            }
            if !s.enabled {
                return Ok(false);
            }
            let last = last_run(&db).await?;
            let at = last["at"].as_i64().unwrap_or(0);
            Ok(util::now() - at >= s.interval_hours.clamp(1, 168) as i64 * 3600)
        }
        .await;
        match due {
            Ok(true) => {
                let res = run_scheduled_once(&db, &database_url, &master, &blob_root, &work_dir).await;
                match &res {
                    Ok(v) => tracing::info!(destination = v["destination"].as_str().unwrap_or(""), "encrypted backup made"),
                    Err(e) => tracing::warn!(error = %e, "the scheduled backup failed"),
                }
                record(&db, &res).await;
            }
            Ok(false) => {}
            Err(e) => tracing::warn!(error = %e, "backups: could not read the schedule"),
        }
    }
}

/// `pg_dump` / `pg_restore` helpers.
///
/// The password is never put on the command line (other local users could read it from the process
/// list): it is removed from the URL and passed in `PGPASSWORD`.
pub mod pg {
    use crate::db::Db;
    use std::path::{Path, PathBuf};
    use tokio::process::Command;

    pub const ENV_BIN_DIR: &str = "RUSTMAIL_PG_BIN_DIR";

    fn percent_decode(s: &str) -> String {
        let b = s.as_bytes();
        let mut out = Vec::with_capacity(b.len());
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'%' && i + 2 < b.len() {
                if let Some(v) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                    out.push(v);
                    i += 3;
                    continue;
                }
            }
            out.push(b[i]);
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    /// Splits `postgres://user:password@host/db?x` into (`postgres://user@host/db?x`, Some(password)).
    pub fn split_password(url: &str) -> (String, Option<String>) {
        let Some(scheme_end) = url.find("://").map(|i| i + 3) else { return (url.to_string(), None) };
        let rest = &url[scheme_end..];
        let auth_end = rest.find(['/', '?']).unwrap_or(rest.len());
        let authority = &rest[..auth_end];
        let Some(at) = authority.rfind('@') else { return (url.to_string(), None) };
        let userinfo = &authority[..at];
        let Some((user, pass)) = userinfo.split_once(':') else { return (url.to_string(), None) };
        let clean = format!("{}{}@{}{}", &url[..scheme_end], user, &authority[at + 1..], &rest[auth_end..]);
        (clean, Some(percent_decode(pass)))
    }

    fn major_of(version_output: &str) -> Option<u32> {
        // "pg_dump (PostgreSQL) 18.1" -> 18, "pg_dump (PostgreSQL) 14.22 (Homebrew)" -> 14
        version_output.split_whitespace().find(|w| w.starts_with(|c: char| c.is_ascii_digit()))?.split('.').next()?.parse().ok()
    }

    fn candidate_dirs() -> Vec<PathBuf> {
        let mut dirs = Vec::new();
        if let Some(d) = crate::envvar::non_empty(ENV_BIN_DIR) {
            dirs.push(PathBuf::from(d));
        }
        if let Some(path) = std::env::var_os("PATH") {
            dirs.extend(std::env::split_paths(&path));
        }
        // Versioned install directories (Debian/Ubuntu packages, Homebrew).
        for root in ["/usr/lib/postgresql", "/opt/homebrew/opt", "/usr/local/opt"] {
            let Ok(rd) = std::fs::read_dir(root) else { continue };
            let mut found: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.chars().next().is_some_and(|c| c.is_ascii_digit()) || n.starts_with("postgresql"))
                })
                .map(|p| p.join("bin"))
                .collect();
            found.sort();
            found.reverse();
            dirs.extend(found);
        }
        dirs
    }

    /// Finds `tool` (pg_dump or pg_restore) with a major version >= `server_major`.
    async fn find_tool(tool: &str, server_major: u32) -> anyhow::Result<PathBuf> {
        let mut seen = Vec::new();
        for dir in candidate_dirs() {
            let p = dir.join(tool);
            if !p.is_file() || seen.contains(&p) {
                continue;
            }
            seen.push(p.clone());
            let Ok(out) = Command::new(&p).arg("--version").output().await else { continue };
            if major_of(&String::from_utf8_lossy(&out.stdout)).is_some_and(|m| m >= server_major) {
                return Ok(p);
            }
        }
        anyhow::bail!(
            "can't find {tool} from PostgreSQL {server_major} or later (install the PostgreSQL {server_major} client or set its directory with {ENV_BIN_DIR})"
        )
    }

    async fn server_major_of(db: &Db) -> anyhow::Result<u32> {
        let v: String = sqlx::query_scalar("SHOW server_version_num").fetch_one(db).await?;
        Ok(v.trim().parse::<u32>().unwrap_or(0) / 10000)
    }

    fn command(bin: &Path, database_url: &str) -> (Command, String) {
        let (url, password) = split_password(database_url);
        let mut cmd = Command::new(bin);
        if let Some(p) = password {
            cmd.env("PGPASSWORD", p);
        }
        cmd.kill_on_drop(true);
        (cmd, url)
    }

    async fn run(mut cmd: Command, what: &str) -> anyhow::Result<()> {
        let out = cmd.output().await.map_err(|e| anyhow::anyhow!("could not run {what}: {e}"))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            anyhow::bail!("{what} failed: {}", err.trim());
        }
        Ok(())
    }

    /// `pg_dump --format=custom` of the whole database into `out`.
    pub async fn dump(db: &Db, database_url: &str, out: &Path) -> anyhow::Result<()> {
        let bin = find_tool("pg_dump", server_major_of(db).await?).await?;
        let (mut cmd, url) = command(&bin, database_url);
        cmd.arg("--format=custom").arg("--no-owner").arg("--no-privileges").arg("--file").arg(out).arg("--dbname").arg(url);
        run(cmd, "pg_dump").await
    }

    /// Does the database already contain RustMail's schema (the migrations table)?
    pub async fn has_schema(database_url: &str) -> anyhow::Result<bool> {
        use sqlx::Connection;
        let mut c = sqlx::PgConnection::connect(database_url).await?;
        let has: bool = sqlx::query_scalar("SELECT to_regclass('public._sqlx_migrations') IS NOT NULL").fetch_one(&mut c).await?;
        let _ = c.close().await;
        Ok(has)
    }

    /// `pg_restore` of a custom-format dump into `database_url` (objects in the dump are replaced).
    pub async fn restore(database_url: &str, dump: &Path) -> anyhow::Result<()> {
        use sqlx::Connection;
        let major = {
            let mut c = sqlx::PgConnection::connect(database_url).await?;
            let v: String = sqlx::query_scalar("SHOW server_version_num").fetch_one(&mut c).await?;
            let _ = c.close().await;
            v.trim().parse::<u32>().unwrap_or(0) / 10000
        };
        let bin = find_tool("pg_restore", major).await?;
        let (mut cmd, url) = command(&bin, database_url);
        cmd.args(["--clean", "--if-exists", "--no-owner", "--no-privileges", "--single-transaction", "--exit-on-error"])
            .arg("--dbname")
            .arg(url)
            .arg(dump);
        run(cmd, "pg_restore").await
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn password_is_taken_out_of_the_url() {
            assert_eq!(
                split_password("postgres://u:p%40ss@h:5432/db?sslmode=require"),
                ("postgres://u@h:5432/db?sslmode=require".to_string(), Some("p@ss".to_string()))
            );
            assert_eq!(split_password("postgres://u@h/db"), ("postgres://u@h/db".to_string(), None));
            assert_eq!(split_password("postgres://h/db"), ("postgres://h/db".to_string(), None));
            assert_eq!(major_of("pg_dump (PostgreSQL) 18.1"), Some(18));
            assert_eq!(major_of("pg_restore (PostgreSQL) 14.22 (Homebrew)"), Some(14));
        }
    }
}
