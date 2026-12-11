//! Administración → Cifrado: estado del cifrado en reposo (de dónde sale la clave maestra, algoritmo,
//! % de blobs cifrados, rotaciones, copias). Nunca devuelve ni deja ver ninguna clave. Solo con sesión
//! web de administrador (no con claves de API).

use super::{bad, AdminUser, ApiResult, AppState};
use crate::crypto::{self, backup, keys, migrate, Keyring};
use axum::{
    extract::State,
    routing::{get, post, put},
    Json, Router,
};
use serde_json::{json, Value};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/encryption", get(status))
        .route("/admin/encryption/rotate-data-key", post(rotate_data_key))
        .route("/admin/encryption/blobs/resume", post(resume_blobs))
        .route("/admin/encryption/backups", put(put_backups))
        .route("/admin/encryption/backups/run", post(run_backup))
}

fn ts(v: Option<String>) -> Value {
    v.and_then(|s| s.parse::<i64>().ok()).map(Value::from).unwrap_or(Value::Null)
}

fn keyring(st: &AppState) -> ApiResult<Keyring> {
    Keyring::global(&st.db).ok_or_else(|| bad("El cifrado en reposo no está activo en este servidor"))
}

pub async fn status(State(st): State<AppState>, AdminUser(_a): AdminUser) -> ApiResult<Json<Value>> {
    let rt = crypto::runtime().unwrap_or_default();
    let Some(master) = crypto::master() else {
        return Ok(Json(json!({"enabled": false})));
    };
    let db = &st.db;
    let src = master.provider.source();
    let rows: Vec<(String, String, i64, Option<i64>)> =
        sqlx::query_as("SELECT id, status, created_at, retired_at FROM enc_keys WHERE purpose = 'data' ORDER BY created_at DESC").fetch_all(db).await?;
    let active = rows.iter().find(|r| r.1 == "active");
    let job = migrate::load_job(db).await?;
    let ok = job.encrypted + job.rewrapped + job.current + job.missing;
    let percent = if job.state == "done" && job.errors == 0 {
        100
    } else if job.total == 0 {
        if job.state == "done" { 100 } else { 0 }
    } else {
        (ok * 100 / job.total.max(1)).min(100)
    };
    let backups: Vec<(String, i64, i64)> = sqlx::query_as("SELECT key, size, created_at FROM enc_backups ORDER BY created_at DESC LIMIT 20").fetch_all(db).await?;
    let s3 = crate::drive::storage::load(db).await?.s3.is_some();
    Ok(Json(json!({
        "enabled": true,
        "master_key": {
            "source": src.kind(),
            "description": src.describe(),
            "fingerprint": master.provider.fingerprint(),
            "generated_path": rt.generated_key.as_ref().map(|p| p.display().to_string()),
        },
        "algorithm": crypto::ALGORITHM,
        "blob_format": crypto::BLOB_FORMAT,
        "data_key": active.map(|a| json!({"id": &a.0[..8], "created_at": a.2})),
        "retired_data_keys": rows.iter().filter(|r| r.1 == "retired").count(),
        "created_at": ts(keys::meta_get(db, keys::META_CREATED).await?),
        "last_kek_rotation": ts(keys::meta_get(db, keys::META_KEK_ROTATED).await?),
        "last_dek_rotation": ts(keys::meta_get(db, keys::META_DEK_ROTATED).await?),
        "blobs": {
            "state": job.state, "reason": job.reason, "phase": job.phase, "total": job.total, "processed": job.processed,
            "encrypted": job.encrypted, "rewrapped": job.rewrapped, "current": job.current, "missing": job.missing,
            "errors": job.errors, "last_error": job.last_error, "started_at": job.started_at, "finished_at": job.finished_at,
            "percent": percent,
        },
        "secrets": {"plaintext": migrate::plaintext_secrets(db).await?},
        "database": {"sqlcipher_available": crypto::sqlcipher::AVAILABLE, "encrypted": rt.db_encrypted},
        "backups": {
            "schedule": backup::load_schedule(db).await?,
            "last": backup::last_run(db).await?,
            "s3_configured": s3,
            "items": backups.iter().map(|(k, size, at)| json!({"key": k, "size": size, "created_at": at})).collect::<Vec<_>>(),
        },
    })))
}

/// Clave de datos nueva para todo lo que se escriba desde ahora; los secretos se recifran al momento
/// y las claves de los blobs se reenvuelven en segundo plano.
pub async fn rotate_data_key(State(st): State<AppState>, AdminUser(a): AdminUser) -> ApiResult<Json<Value>> {
    let kr = keyring(&st)?;
    kr.rotate_dek().await?;
    let n = migrate::migrate_secrets(&kr).await?;
    migrate::request_pass(&st.db, "rotation").await?;
    tracing::info!(admin = %a.email, "cifrado: clave de datos rotada");
    Ok(Json(json!({"ok": true, "secrets": n})))
}

/// Vuelve a recorrer los blobs (p. ej. tras arreglar un error de acceso al almacenamiento).
pub async fn resume_blobs(State(st): State<AppState>, AdminUser(_a): AdminUser) -> ApiResult<Json<Value>> {
    keyring(&st)?;
    let job = migrate::load_job(&st.db).await?;
    if job.state == "done" {
        migrate::request_pass(&st.db, &job.reason).await?;
    } else {
        migrate::wake();
    }
    Ok(Json(json!({"ok": true})))
}

/// Cambio parcial de la programación de copias: lo que no se envía se conserva.
#[derive(serde::Deserialize)]
pub struct SchedulePatch {
    enabled: Option<bool>,
    interval_hours: Option<u32>,
    retention: Option<u32>,
    include_blobs: Option<bool>,
}

pub async fn put_backups(State(st): State<AppState>, AdminUser(_a): AdminUser, Json(p): Json<SchedulePatch>) -> ApiResult<Json<Value>> {
    keyring(&st)?;
    let mut b = backup::load_schedule(&st.db).await?;
    if let Some(v) = p.enabled {
        b.enabled = v;
    }
    if let Some(v) = p.interval_hours {
        b.interval_hours = v;
    }
    if let Some(v) = p.retention {
        b.retention = v;
    }
    if let Some(v) = p.include_blobs {
        b.include_blobs = v;
    }
    if !(1..=168).contains(&b.interval_hours) {
        return Err(bad("Frecuencia: entre 1 y 168 horas"));
    }
    if !(1..=365).contains(&b.retention) {
        return Err(bad("Copias a conservar: entre 1 y 365"));
    }
    if b.enabled && crate::drive::storage::load(&st.db).await?.s3.is_none() {
        return Err(bad("Configura primero un almacenamiento S3/R2 en Administración → Almacenamiento"));
    }
    backup::save_schedule(&st.db, &b).await?;
    Ok(Json(json!({"schedule": b})))
}

pub async fn run_backup(State(st): State<AppState>, AdminUser(_a): AdminUser) -> ApiResult<Json<Value>> {
    keyring(&st)?;
    if crate::drive::storage::load(&st.db).await?.s3.is_none() {
        return Err(bad("Configura primero un almacenamiento S3/R2 en Administración → Almacenamiento"));
    }
    backup::trigger();
    Ok(Json(json!({"ok": true})))
}
