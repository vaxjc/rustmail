//! Migración al cifrado en reposo (idempotente y reanudable).
//!
//! - **Secretos** (al arrancar y en cada pasada): ajustes sensibles, `user_security.totp_secret` y
//!   `totp_pending`, `ai_user_settings.config`. Lo que está en claro se cifra; lo cifrado con una clave
//!   de datos retirada se vuelve a cifrar con la activa. Comparar-y-sustituir: nunca pisa un cambio
//!   hecho a la vez.
//! - **Blobs** (en segundo plano): primero los objetos S3/R2 de Drive (`drive_blobs`), después todo el
//!   directorio local de blobs (correo, adjuntos, Drive, subidas en curso, correo protegido). Cada blob
//!   en claro se cifra en su sitio (misma clave, escritura atómica); cada blob cifrado con una clave de
//!   datos retirada se reenvuelve (solo cambia la cabecera). El progreso y el cursor se guardan en
//!   `enc_meta` tras cada lote: si el servidor se para, sigue donde lo dejó.

use super::{
    keys::{meta_get, meta_set, Keyring},
    secret::{self, is_sealed},
    store::{EncryptedBlobStore, Upgrade},
};
use crate::{
    blob::{s3::S3BlobStore, valid_key, FsBlobStore, REPLACE_SUFFIX},
    db::Db,
    util,
};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::Duration,
};
use tokio::sync::{watch, Notify};

// ---------- Secretos ----------

/// Cifra (o recifra con la clave activa) todos los secretos. Devuelve cuántos cambió.
pub async fn migrate_secrets(kr: &Keyring) -> anyhow::Result<usize> {
    let active = kr.active_data_id().await?.unwrap_or_default();
    let stale = |v: &str| !is_sealed(v) || secret::key_id(v) != Some(active.as_str());
    let mut changed = 0;

    let rows: Vec<(String, String)> = sqlx::query_as("SELECT key, value FROM settings").fetch_all(&kr.db).await?;
    for (key, raw) in rows {
        if !crate::settings::is_sensitive(&key) {
            continue;
        }
        let purpose = crate::settings::secret_purpose(&key);
        let current: Option<String> = if raw.starts_with("\"enc:v1:") { serde_json::from_str(&raw).ok() } else { None };
        if current.as_deref().is_some_and(|c| !stale(c)) {
            continue;
        }
        let plain = match &current {
            Some(c) => secret::open_with(kr, &purpose, c).await?,
            None => raw.clone(),
        };
        let sealed = serde_json::to_string(&secret::seal_with(kr, &purpose, &plain).await?)?;
        let n = sqlx::query("UPDATE settings SET value = ? WHERE key = ? AND value = ?").bind(&sealed).bind(&key).bind(&raw).execute(&kr.db).await?.rows_affected();
        changed += n as usize;
    }

    let rows: Vec<(String, Option<String>, Option<String>)> = sqlx::query_as("SELECT user_id, totp_secret, totp_pending FROM user_security WHERE totp_secret IS NOT NULL OR totp_pending IS NOT NULL").fetch_all(&kr.db).await?;
    for (user, sec, pending) in rows {
        let purpose = crate::security::totp_purpose(&user);
        if let Some(v) = sec.filter(|v| stale(v)) {
            let sealed = secret::seal_with(kr, &purpose, &secret::open_with(kr, &purpose, &v).await?).await?;
            changed += sqlx::query("UPDATE user_security SET totp_secret = ? WHERE user_id = ? AND totp_secret = ?").bind(&sealed).bind(&user).bind(&v).execute(&kr.db).await?.rows_affected() as usize;
        }
        if let Some(v) = pending.filter(|v| stale(v)) {
            let sealed = secret::seal_with(kr, &purpose, &secret::open_with(kr, &purpose, &v).await?).await?;
            changed += sqlx::query("UPDATE user_security SET totp_pending = ? WHERE user_id = ? AND totp_pending = ?").bind(&sealed).bind(&user).bind(&v).execute(&kr.db).await?.rows_affected() as usize;
        }
    }

    let rows: Vec<(String, String)> = sqlx::query_as("SELECT user_id, config FROM ai_user_settings").fetch_all(&kr.db).await?;
    for (user, v) in rows {
        if !stale(&v) {
            continue;
        }
        let purpose = crate::ai::user_secret_purpose(&user);
        let sealed = secret::seal_with(kr, &purpose, &secret::open_with(kr, &purpose, &v).await?).await?;
        changed += sqlx::query("UPDATE ai_user_settings SET config = ? WHERE user_id = ? AND config = ?").bind(&sealed).bind(&user).bind(&v).execute(&kr.db).await?.rows_affected() as usize;
    }

    // Claves privadas DKIM de la entrega directa (crate::direct_send::dkim).
    let rows: Vec<(String, String, String, String)> = sqlx::query_as("SELECT id, domain, selector, private_key FROM dkim_keys").fetch_all(&kr.db).await?;
    for (id, domain, selector, v) in rows {
        if !stale(&v) {
            continue;
        }
        let purpose = crate::direct_send::dkim::secret_purpose(&domain, &selector);
        let sealed = secret::seal_with(kr, &purpose, &secret::open_with(kr, &purpose, &v).await?).await?;
        changed += sqlx::query("UPDATE dkim_keys SET private_key = ? WHERE id = ? AND private_key = ?").bind(&sealed).bind(&id).bind(&v).execute(&kr.db).await?.rows_affected() as usize;
    }

    if changed > 0 {
        // Que el texto en claro anterior no quede en el WAL (secure_delete ya pone a cero las páginas).
        sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)").execute(&kr.db).await?;
    }
    Ok(changed)
}

/// Secretos que siguen en claro (para Administración → Cifrado).
pub async fn plaintext_secrets(db: &Db) -> anyhow::Result<u64> {
    let mut n = 0u64;
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT key, value FROM settings").fetch_all(db).await?;
    n += rows.iter().filter(|(k, v)| crate::settings::is_sensitive(k) && !v.starts_with("\"enc:v1:")).count() as u64;
    let c: i64 = sqlx::query_scalar(
        "SELECT (SELECT COUNT(*) FROM user_security WHERE totp_secret IS NOT NULL AND totp_secret NOT LIKE 'enc:v1:%')
              + (SELECT COUNT(*) FROM user_security WHERE totp_pending IS NOT NULL AND totp_pending NOT LIKE 'enc:v1:%')
              + (SELECT COUNT(*) FROM ai_user_settings WHERE config NOT LIKE 'enc:v1:%')
              + (SELECT COUNT(*) FROM dkim_keys WHERE private_key NOT LIKE 'enc:v1:%')",
    )
    .fetch_one(db)
    .await?;
    Ok(n + c as u64)
}

// ---------- Blobs ----------

pub const META_JOB: &str = "blob_job";

/// Progreso de la pasada por los blobs (se guarda en `enc_meta`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct BlobJob {
    /// pending | running | done
    pub state: String,
    /// migration (cifrar lo antiguo) | rotation (reenvolver tras rotar la clave de datos)
    pub reason: String,
    /// s3 | local
    pub phase: String,
    pub cursor: Option<String>,
    pub total: u64,
    pub processed: u64,
    pub encrypted: u64,
    pub rewrapped: u64,
    pub current: u64,
    pub missing: u64,
    pub errors: u64,
    pub last_error: Option<String>,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
    pub updated_at: Option<i64>,
}

impl Default for BlobJob {
    fn default() -> Self {
        Self {
            state: "pending".into(),
            reason: "migration".into(),
            phase: "s3".into(),
            cursor: None,
            total: 0,
            processed: 0,
            encrypted: 0,
            rewrapped: 0,
            current: 0,
            missing: 0,
            errors: 0,
            last_error: None,
            started_at: None,
            finished_at: None,
            updated_at: None,
        }
    }
}

pub async fn load_job(db: &Db) -> anyhow::Result<BlobJob> {
    Ok(meta_get(db, META_JOB).await?.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default())
}

async fn save_job(db: &Db, j: &BlobJob) -> anyhow::Result<()> {
    meta_set(db, META_JOB, &serde_json::to_string(j)?).await
}

/// Pide una pasada nueva (tras rotar la clave de datos o al reanudar desde la administración).
pub async fn request_pass(db: &Db, reason: &str) -> anyhow::Result<()> {
    save_job(db, &BlobJob { reason: reason.into(), ..Default::default() }).await?;
    wake();
    Ok(())
}

fn notify() -> &'static Notify {
    static N: OnceLock<Notify> = OnceLock::new();
    N.get_or_init(Notify::new)
}

/// Despierta la tarea de mantenimiento (si está en marcha en este proceso).
pub fn wake() {
    notify().notify_one();
}

fn skip_name(name: &str) -> bool {
    name.starts_with('.') || name.ends_with(".tmp") || name.ends_with(".part") || name.ends_with(REPLACE_SUFFIX)
}

/// Siguientes `n` claves del directorio de blobs después de `after` (orden por componentes de la ruta).
fn local_batch(root: &Path, after: &[String], n: usize) -> std::io::Result<Vec<String>> {
    fn visit(dir: &Path, prefix: &mut Vec<String>, after: &[String], n: usize, out: &mut Vec<String>) -> std::io::Result<()> {
        let mut entries: Vec<(String, bool)> = match std::fs::read_dir(dir) {
            Ok(rd) => rd.flatten().filter_map(|e| Some((e.file_name().into_string().ok()?, e.file_type().ok()?.is_dir()))).collect(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        entries.sort();
        for (name, is_dir) in entries {
            if out.len() >= n {
                return Ok(());
            }
            if skip_name(&name) {
                continue;
            }
            prefix.push(name);
            if is_dir {
                // Todo lo de dentro queda antes del cursor si el prefijo ya es menor: se salta entero.
                let k = prefix.len().min(after.len());
                if after.is_empty() || prefix[..k] >= after[..k] {
                    visit(&dir.join(prefix.last().expect("recién añadido")), prefix, after, n, out)?;
                }
            } else if prefix.as_slice() > after {
                let key = prefix.join("/");
                if valid_key(&key) {
                    out.push(key);
                }
            }
            prefix.pop();
        }
        Ok(())
    }
    let mut out = Vec::new();
    visit(root, &mut Vec::new(), after, n, &mut out)?;
    Ok(out)
}

fn count_local(root: &Path) -> u64 {
    fn walk(p: &Path) -> u64 {
        std::fs::read_dir(p)
            .map(|d| {
                d.flatten()
                    .filter(|e| !skip_name(&e.file_name().to_string_lossy()))
                    .map(|e| if e.file_type().map(|t| t.is_dir()).unwrap_or(false) { walk(&e.path()) } else { 1 })
                    .sum()
            })
            .unwrap_or(0)
    }
    walk(root)
}

async fn s3_store(kr: &Keyring) -> anyhow::Result<Option<EncryptedBlobStore>> {
    let s = crate::drive::storage::load(&kr.db).await?;
    Ok(s.s3.map(|cfg| EncryptedBlobStore::new(Arc::new(S3BlobStore::new(cfg)), kr.clone())))
}

async fn process(job: &mut BlobJob, db: &Db, store: Option<&EncryptedBlobStore>, backend: &str, key: &str) {
    let res = match store {
        Some(s) => s.upgrade(key).await,
        None => Err(anyhow::anyhow!("el almacenamiento S3 de Drive ya no está configurado")),
    };
    match res {
        Ok(Upgrade::Encrypted { mac }) => {
            job.encrypted += 1;
            // Deduplicación de Drive: el hash pasa a ser el HMAC con clave (igual que en lo nuevo).
            if key.starts_with("drive/") && !mac.is_empty() {
                if let Err(e) = sqlx::query("UPDATE drive_blobs SET sha256 = ? WHERE backend = ? AND key = ?").bind(&mac).bind(backend).bind(key).execute(db).await {
                    job.errors += 1;
                    job.last_error = Some(format!("{key}: {e}"));
                }
            }
        }
        Ok(Upgrade::Rewrapped) => job.rewrapped += 1,
        Ok(Upgrade::Current) => job.current += 1,
        Ok(Upgrade::Missing) => job.missing += 1,
        Err(e) => {
            job.errors += 1;
            let mut m = format!("{key}: {e}");
            m.truncate(300);
            tracing::warn!(blob = key, error = %e, "cifrado en reposo: no se pudo procesar un blob");
            job.last_error = Some(m);
        }
    }
    job.processed += 1;
}

/// Una pasada (o parte, con `budget` = máximo de blobs en esta llamada). Devuelve el progreso.
pub async fn run_pass(kr: &Keyring, local_root: &Path, budget: Option<u64>, stop: Option<&watch::Receiver<bool>>) -> anyhow::Result<BlobJob> {
    let db = &kr.db;
    let mut job = load_job(db).await?;
    if job.state == "done" {
        return Ok(job);
    }
    let local = EncryptedBlobStore::new(Arc::new(FsBlobStore::new(local_root)), kr.clone());
    let s3 = s3_store(kr).await?;
    if job.state == "pending" {
        let s3_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM drive_blobs WHERE backend = 's3'").fetch_one(db).await?;
        let root = local_root.to_path_buf();
        let local_count = tokio::task::spawn_blocking(move || count_local(&root)).await?;
        job = BlobJob { state: "running".into(), reason: job.reason.clone(), total: s3_count as u64 + local_count, started_at: Some(util::now()), ..Default::default() };
        save_job(db, &job).await?;
    }
    let mut left = budget.unwrap_or(u64::MAX);
    let stopped = || stop.is_some_and(|s| *s.borrow());
    loop {
        if left == 0 || stopped() {
            job.updated_at = Some(util::now());
            save_job(db, &job).await?;
            return Ok(job);
        }
        let batch: Vec<String> = if job.phase == "s3" {
            sqlx::query_scalar("SELECT key FROM drive_blobs WHERE backend = 's3' AND key > ? ORDER BY key LIMIT 100")
                .bind(job.cursor.clone().unwrap_or_default())
                .fetch_all(db)
                .await?
        } else {
            let root = local_root.to_path_buf();
            let after: Vec<String> = job.cursor.as_deref().map(|c| c.split('/').map(str::to_string).collect()).unwrap_or_default();
            tokio::task::spawn_blocking(move || local_batch(&root, &after, 200)).await??
        };
        if batch.is_empty() {
            if job.phase == "s3" {
                job.phase = "local".into();
                job.cursor = None;
                continue;
            }
            job.state = "done".into();
            job.finished_at = Some(util::now());
            job.updated_at = job.finished_at;
            // Los totales pueden cambiar mientras tanto (correo nuevo): al terminar, cuadran.
            job.total = job.total.max(job.processed);
            save_job(db, &job).await?;
            return Ok(job);
        }
        for key in batch {
            if left == 0 || stopped() {
                break;
            }
            let (store, backend) = if job.phase == "s3" { (s3.as_ref(), "s3") } else { (Some(&local), "local") };
            process(&mut job, db, store, backend, &key).await;
            job.cursor = Some(key);
            left -= 1;
        }
        job.updated_at = Some(util::now());
        save_job(db, &job).await?;
    }
}

/// Tarea de mantenimiento del servidor: secretos y pasada de blobs al arrancar; después, cada hora o
/// cuando se pide desde la administración.
pub async fn run_maintenance(kr: Keyring, local_root: PathBuf, mut stop: watch::Receiver<bool>) {
    loop {
        match migrate_secrets(&kr).await {
            Ok(0) => {}
            Ok(n) => tracing::info!(secretos = n, "cifrado en reposo: secretos cifrados"),
            Err(e) => tracing::warn!(error = %e, "cifrado en reposo: no se pudieron cifrar los secretos"),
        }
        match run_pass(&kr, &local_root, None, Some(&stop)).await {
            Ok(j) if j.state == "done" && j.finished_at.is_some_and(|f| util::now() - f < 5) => {
                tracing::info!(cifrados = j.encrypted, reenvueltos = j.rewrapped, errores = j.errors, "cifrado en reposo: pasada por los blobs terminada");
            }
            Ok(_) => {}
            Err(e) => tracing::warn!(error = %e, "cifrado en reposo: la pasada por los blobs se interrumpió"),
        }
        tokio::select! {
            _ = stop.changed() => {}
            _ = notify().notified() => {}
            _ = tokio::time::sleep(Duration::from_secs(3600)) => {}
        }
        if *stop.borrow() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batches_resume_in_order() {
        let dir = tempfile::tempdir().unwrap();
        for k in ["raw/2026/01/a.eml", "raw/2026/01/b.eml", "raw/2026/02/c.eml", "drive/x", "raw-z/q", "raw/2026/01/c.eml.tmp"] {
            let p = dir.path().join(k);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"x").unwrap();
        }
        let all = local_batch(dir.path(), &[], 100).unwrap();
        assert_eq!(all, ["drive/x", "raw/2026/01/a.eml", "raw/2026/01/b.eml", "raw/2026/02/c.eml", "raw-z/q"]);
        let mut got = Vec::new();
        let mut after: Vec<String> = vec![];
        loop {
            let b = local_batch(dir.path(), &after, 2).unwrap();
            if b.is_empty() {
                break;
            }
            after = b.last().unwrap().split('/').map(str::to_string).collect();
            got.extend(b);
        }
        assert_eq!(got, all);
        assert_eq!(count_local(dir.path()), 5);
    }
}
