//! Copias de seguridad cifradas (`rustmail-cli backup create|restore` y copias programadas a S3/R2).
//!
//! Archivo `.obk`:
//! ```text
//! "ORBBAK01" · u32 BE longitud · cabecera JSON pública (formato, fecha, huella de la clave maestra,
//!   clave del archivo envuelta por la clave maestra, prefijo de nonce)
//! cuerpo cifrado con STREAM (XChaCha20-Poly1305, segmentos de 64 KiB, detecta truncado):
//!   entradas  'E' · u16 BE longitud del nombre · nombre · u64 BE tamaño · bytes
//!   fin       'Z'
//! ```
//! Entradas: `manifest.json` (fecha, versión, recuento de blobs, claves S3/R2 de Drive que siguen en el
//! bucket), `db/rustmail.db` (instantánea coherente con `VACUUM INTO`, sin bloquear el servidor) y, si
//! se piden, `blobs/<clave>` con cada blob del disco **tal cual está guardado** (ya cifrado).
//!
//! Para restaurar hace falta la clave maestra con la que se hizo la copia (o una posterior si se rotó
//! después: entonces `--key-file` con la anterior). La clave maestra nunca va dentro de la copia.

use super::{
    kek::KekProvider,
    keys::{meta_get, meta_set},
    stream::{SegCipher, SegReader, SegWriter},
    MasterKey,
};
use crate::{
    blob::{s3::S3BlobStore, valid_key, BlobStore, ByteStream, REPLACE_SUFFIX},
    db::Db,
    util,
};
use axum::body::Bytes;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    io::{BufReader, BufWriter, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::Duration,
};
use tokio::sync::{watch, Notify};
use zeroize::Zeroizing;

pub const MAGIC: &[u8; 8] = b"ORBBAK01";
const DB_ENTRY: &str = "db/rustmail.db";
/// Nombre de la BD en las copias hechas antes de llamarse RustMail (se siguen pudiendo restaurar).
const LEGACY_DB_ENTRY: &str = "db/mailcore.db";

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
        return Err(std::io::Error::other(format!("{name} cambió de tamaño mientras se copiaba")));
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

/// Crea una copia cifrada en `out` (que no debe existir). `blob_root` = incluir los blobs del disco.
pub async fn create(db: &Db, provider: &dyn KekProvider, blob_root: Option<&Path>, out: &Path) -> anyhow::Result<Report> {
    anyhow::ensure!(!out.exists(), "ya existe {}: no se sobrescribe", out.display());
    let created_at = util::now();
    // 1. Instantánea coherente de la BD.
    let snap = PathBuf::from(format!("{}.bd-temporal", out.display()));
    let _ = std::fs::remove_file(&snap);
    sqlx::query("VACUUM INTO ?").bind(snap.to_string_lossy().to_string()).execute(db).await?;
    // 2. Manifiesto.
    let s3_keys: Vec<String> = sqlx::query_scalar("SELECT key FROM drive_blobs WHERE backend = 's3' ORDER BY key").fetch_all(db).await?;
    let blobs = blob_root.map(local_files).unwrap_or_default();
    let manifest = json!({
        "format": 1,
        "created_at": created_at,
        "version": env!("CARGO_PKG_VERSION"),
        "blobs": blobs.len(),
        "blobs_included": blob_root.is_some(),
        "s3_objects": s3_keys,
        "note": "Los blobs van tal cual están guardados (ya cifrados). Los objetos S3/R2 de Drive siguen en su bucket.",
    });
    // 3. Clave del archivo, envuelta por la clave maestra.
    let key = Zeroizing::new(rand::random::<[u8; 32]>());
    let prefix: [u8; 19] = rand::random();
    let header = PublicHeader {
        format: 1,
        created_at,
        kek: provider.fingerprint(),
        wrapped: STANDARD.encode(provider.wrap(key.as_slice(), &aad(created_at)).await?),
        prefix: STANDARD.encode(prefix),
        note: "Copia cifrada de RustMail: se restaura con `rustmail-cli backup restore` y la clave maestra".into(),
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
                // Borrado mientras se hacía la copia: no estaba en la instantánea de la BD o ya no importa.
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

/// Lee la cabecera pública de una copia (sin descifrar nada).
pub fn inspect(input: &Path) -> anyhow::Result<Value> {
    let mut f = BufReader::new(std::fs::File::open(input)?);
    let h = read_header(&mut f)?;
    Ok(json!({"format": h.format, "created_at": h.created_at, "kek": h.kek}))
}

fn read_header(r: &mut impl Read) -> anyhow::Result<PublicHeader> {
    let mut magic = [0u8; 8];
    r.read_exact(&mut magic).map_err(|_| anyhow::anyhow!("no es una copia de RustMail"))?;
    anyhow::ensure!(&magic == MAGIC, "no es una copia de RustMail (formato desconocido)");
    let mut len = [0u8; 4];
    r.read_exact(&mut len)?;
    let len = u32::from_be_bytes(len) as usize;
    anyhow::ensure!(len < 64 * 1024, "cabecera de copia no válida");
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

/// Restaura una copia: la BD en `dest_db` y los blobs en `dest_blobs`. Con el servidor parado.
/// `providers` = claves maestras que probar (la actual y, si se rotó, las anteriores).
pub async fn restore(input: &Path, providers: &[Arc<dyn KekProvider>], dest_db: &Path, dest_blobs: &Path, force: bool) -> anyhow::Result<Restored> {
    anyhow::ensure!(force || !dest_db.exists(), "ya existe {}: para sustituirla usa --force (con el servidor parado)", dest_db.display());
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
            "Ninguna de las claves maestras indicadas abre esta copia (se hizo con la clave de huella {}). \
             Si rotaste la clave después, usa --key-file con la clave anterior.",
            h.kek
        )
    })?;
    anyhow::ensure!(key.len() == 32, "clave de la copia no válida");
    let mut k = [0u8; 32];
    k.copy_from_slice(&key);
    let mut prefix = [0u8; 19];
    let pb = STANDARD.decode(&h.prefix)?;
    anyhow::ensure!(pb.len() == 19, "cabecera de copia no válida");
    prefix.copy_from_slice(&pb);
    let cipher = SegCipher::new(&k, &prefix);
    let (dest_db, dest_blobs) = (dest_db.to_path_buf(), dest_blobs.to_path_buf());
    let created_at = h.created_at;
    tokio::task::spawn_blocking(move || -> anyhow::Result<Restored> {
        let mut r = BufReader::new(SegReader::new(f, cipher));
        let mut manifest = Value::Null;
        let (mut db_bytes, mut blobs) = (0u64, 0u64);
        let db_tmp = PathBuf::from(format!("{}.restaurando", dest_db.display()));
        loop {
            let mut t = [0u8; 1];
            r.read_exact(&mut t).map_err(|_| anyhow::anyhow!("la copia está incompleta (truncada)"))?;
            match t[0] {
                b'Z' => break,
                b'E' => {}
                _ => anyhow::bail!("la copia está dañada"),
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
            } else if name == DB_ENTRY || name == LEGACY_DB_ENTRY {
                if let Some(d) = db_tmp.parent().filter(|d| !d.as_os_str().is_empty()) {
                    std::fs::create_dir_all(d)?;
                }
                let mut out = std::fs::File::create(&db_tmp)?;
                db_bytes = std::io::copy(&mut body, &mut out)?;
                out.sync_all()?;
            } else if let Some(k) = name.strip_prefix("blobs/") {
                anyhow::ensure!(valid_key(k), "clave de blob no válida en la copia: {k}");
                let p = dest_blobs.join(k);
                std::fs::create_dir_all(p.parent().expect("la clave tiene directorio"))?;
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
        anyhow::ensure!(db_bytes > 0, "la copia no contiene la base de datos");
        for ext in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", dest_db.display()));
        }
        std::fs::rename(&db_tmp, &dest_db)?;
        Ok(Restored { created_at, db_bytes, blobs, manifest })
    })
    .await?
}

// ---------- Copias programadas a S3/R2 ----------

pub const META_SCHEDULE: &str = "backup_schedule";
pub const META_LAST: &str = "backup_last";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Schedule {
    pub enabled: bool,
    /// Cada cuántas horas (1–168).
    pub interval_hours: u32,
    /// Copias que se conservan en el bucket (1–365).
    pub retention: u32,
    /// Incluir los blobs del disco (correo y archivos). Sin ellos solo va la BD.
    pub include_blobs: bool,
}

impl Default for Schedule {
    fn default() -> Self {
        Self { enabled: false, interval_hours: 24, retention: 7, include_blobs: true }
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

/// Hace una copia y la sube al bucket S3/R2 configurado en Drive (prefijo `backups/`); aplica la retención.
pub async fn run_scheduled_once(db: &Db, master: &MasterKey, blob_root: &Path, work_dir: &Path) -> anyhow::Result<Value> {
    let sched = load_schedule(db).await?;
    let cfg = crate::drive::storage::load(db)
        .await?
        .s3
        .ok_or_else(|| anyhow::anyhow!("Configura un almacenamiento S3/R2 en Administración → Almacenamiento para las copias programadas"))?;
    std::fs::create_dir_all(work_dir)?;
    let tmp = work_dir.join(format!(".rustmail-copia-{}.obk", ulid::Ulid::generate().to_string().to_lowercase()));
    let rep = create(db, master.provider.as_ref(), sched.include_blobs.then_some(blob_root), &tmp).await;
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
    sqlx::query("INSERT INTO enc_backups (id, location, key, size, created_at) VALUES (?, 's3', ?, ?, ?)")
        .bind(format!("bak_{}", ulid::Ulid::generate().to_string().to_lowercase()))
        .bind(&stored.key)
        .bind(rep.size as i64)
        .bind(rep.created_at)
        .execute(db)
        .await?;
    // Retención: se borran las más antiguas.
    let old: Vec<(String, String)> = sqlx::query_as("SELECT id, key FROM enc_backups WHERE location = 's3' ORDER BY created_at DESC, id DESC LIMIT -1 OFFSET ?")
        .bind(sched.retention.max(1) as i64)
        .fetch_all(db)
        .await?;
    for (id, key) in old {
        store.delete(&key).await?;
        sqlx::query("DELETE FROM enc_backups WHERE id = ?").bind(&id).execute(db).await?;
    }
    Ok(json!({"key": stored.key, "size": rep.size, "blobs": rep.blobs}))
}

fn trigger_notify() -> &'static Notify {
    static N: OnceLock<Notify> = OnceLock::new();
    N.get_or_init(Notify::new)
}

/// Pide una copia ahora (Administración → Cifrado → «Hacer copia ahora»).
pub fn trigger() {
    trigger_notify().notify_one();
}

async fn record(db: &Db, res: &anyhow::Result<Value>) {
    let v = match res {
        Ok(v) => json!({"at": util::now(), "ok": true, "detail": v}),
        Err(e) => json!({"at": util::now(), "ok": false, "error": e.to_string()}),
    };
    if let Err(e) = meta_set(db, META_LAST, &v.to_string()).await {
        tracing::warn!(error = %e, "copias: no se pudo guardar el resultado");
    }
}

/// Programador: cada 10 minutos mira si toca una copia (o al pedirla desde la administración).
pub async fn run_scheduler(db: Db, master: Arc<MasterKey>, blob_root: PathBuf, work_dir: PathBuf, mut stop: watch::Receiver<bool>) {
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
                let res = run_scheduled_once(&db, &master, &blob_root, &work_dir).await;
                match &res {
                    Ok(_) => tracing::info!("copia de seguridad cifrada subida al almacenamiento S3/R2"),
                    Err(e) => tracing::warn!(error = %e, "la copia de seguridad programada falló"),
                }
                record(&db, &res).await;
            }
            Ok(false) => {}
            Err(e) => tracing::warn!(error = %e, "copias: no se pudo leer la programación"),
        }
    }
}
