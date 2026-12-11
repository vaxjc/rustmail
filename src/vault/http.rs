//! API de la Bóveda y PGP (`/api/vault/...` y `/api/admin/vault...`).
//!
//! El servidor guarda y sirve material ya cifrado por el navegador; nunca recibe la clave privada ni la
//! frase de recuperación. Las rutas que tocan la clave solo admiten sesión web (no claves de API).

use super::{pgp, wkd, Policy, Sealed};
use crate::{
    api::{bad, conflict, not_found, ok, AdminUser, ApiError, ApiResult, AppState, CurrentUser},
    apikeys::KeyAuth,
    auth::AuthVerdict,
    db::Db,
    directory::{Directory, RcptCheck},
    ingest::{self, StoreOpts},
    send::{OutboundJob, OUTBOUND_JOB},
    smtp::{InboundJob, InboundRecipient, INBOUND_JOB},
    users::{self, User},
    util,
};
use axum::{
    body::Body,
    extract::{DefaultBodyLimit, Extension, Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::Response,
    routing::{get, post, put},
    Json, Router,
};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;

/// Tamaño máximo de cada envoltorio de K (JSON pequeño: parámetros, sal, nonce y texto cifrado).
pub const MAX_WRAP_BYTES: usize = 4 * 1024;
/// La clave privada cifrada (con subclaves y firmas; RSA 4096 cabe holgado).
pub const MAX_SECRET_BYTES: usize = 64 * 1024;
/// El sobre cifrado de un mensaje (asunto, fragmento y lista de adjuntos).
const MAX_META_BYTES: usize = 64 * 1024;

pub fn routes(state: &AppState) -> Router<AppState> {
    // Base64 de un mensaje de tamaño máximo, dos veces (MIME y copia cifrada), con margen.
    let big = DefaultBodyLimit::max(state.cfg.max_message_bytes / 3 * 4 * 2 + 2 * 1024 * 1024);
    Router::new()
        .route("/vault/status", get(status))
        .route("/vault/key", put(put_key).delete(delete_key))
        .route("/vault/key/secret", get(get_secret))
        .route("/vault/key/public", put(renew_key))
        .route("/vault/key/recovery", put(put_recovery))
        .route("/vault/key/password-wrap", put(put_password_wrap))
        .route("/vault/key/options", axum::routing::patch(put_options))
        .route("/vault/enable", post(enable))
        .route("/vault/disable", post(disable))
        .route("/vault/messages/{id}/raw", get(raw))
        .route("/vault/migration", get(migration))
        .route("/vault/migration/finish", post(migration_finish))
        .route("/vault/messages/{id}/encrypt", post(encrypt_message).layer(big.clone()))
        .route("/vault/messages/{id}/decrypt", post(decrypt_message).layer(big.clone()))
        .route("/vault/send", post(send_raw).layer(big))
        .route("/vault/contacts", get(list_contacts).put(put_contact))
        .route("/vault/contacts/{email}", axum::routing::patch(patch_contact).delete(delete_contact))
        .route("/vault/lookup", post(lookup))
        .route("/admin/vault", get(admin_overview))
        .route("/admin/vault/policy", put(admin_policy))
}

// ---------- Utilidades ----------

/// Host de la petición (sin puerto), como lo ve el navegador. `X-Forwarded-Host` solo cuenta si `peer`
/// es un proxy de confianza (ver `crate::trust::request_host`); un nombre no válido da cadena vacía.
pub fn host_of(peer: Option<std::net::IpAddr>, headers: &HeaderMap) -> String {
    crate::trust::request_host(peer, headers, crate::trust::Proxies::from_env()).unwrap_or_default()
}

fn forbidden(msg: &str) -> ApiError {
    ApiError(StatusCode::FORBIDDEN, msg.into())
}

/// Las rutas que tocan la clave solo con sesión web: una clave de API robada no debe poder cambiarla.
fn web_only(k: &Option<Extension<KeyAuth>>) -> ApiResult<()> {
    match k {
        Some(_) => Err(forbidden("Esto solo se puede hacer desde la web, no con una clave de API")),
        None => Ok(()),
    }
}

/// Un blob opaco del navegador: objeto JSON de tamaño acotado. Devuelve su texto.
pub fn check_blob(v: &Value, max: usize) -> Result<String, String> {
    if !v.is_object() {
        return Err("Formato de clave cifrada no válido".into());
    }
    let s = v.to_string();
    if s.len() > max {
        return Err("La clave cifrada es demasiado grande".into());
    }
    Ok(s)
}

fn b64(s: &str, what: &str) -> ApiResult<Vec<u8>> {
    B64.decode(s.trim()).map_err(|_| bad(format!("{what}: base64 no válido")))
}

async fn require_password(db: &Db, user: &User, password: &str) -> ApiResult<()> {
    if !users::password_matches(db, &user.id, password).await? {
        return Err(bad("La contraseña no es correcta"));
    }
    Ok(())
}

struct KeyRow {
    fingerprint: String,
    vault_enabled: bool,
}

async fn key_row(db: &Db, user_id: &str) -> Result<Option<KeyRow>, sqlx::Error> {
    Ok(sqlx::query("SELECT fingerprint, vault_enabled FROM user_pgp_keys WHERE user_id = ?")
        .bind(user_id)
        .fetch_optional(db)
        .await?
        .map(|r| KeyRow { fingerprint: r.get("fingerprint"), vault_enabled: r.get("vault_enabled") }))
}

async fn vault_count(db: &Db, mailbox_id: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE mailbox_id = ? AND vault = 1").bind(mailbox_id).fetch_one(db).await
}

// ---------- Estado ----------

async fn status(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let policy = super::policy(&st.db).await;
    let row = sqlx::query(
        "SELECT fingerprint, public_key, key_created_at, expires_at, recovery_wrap IS NOT NULL AS has_recovery, password_stale,
                publish_wkd, attach_key, vault_enabled, vault_since
         FROM user_pgp_keys WHERE user_id = ?",
    )
    .bind(&u.id)
    .fetch_optional(&st.db)
    .await?;
    let counts: (i64, i64) = sqlx::query_as("SELECT COALESCE(SUM(vault = 0), 0), COALESCE(SUM(vault = 1), 0) FROM messages WHERE mailbox_id = ?")
        .bind(&u.mailbox_id)
        .fetch_one(&st.db)
        .await?;
    let key = row.map(|r| {
        json!({
            "fingerprint": r.get::<String, _>("fingerprint"),
            "public_key": r.get::<String, _>("public_key"),
            "created_at": r.get::<i64, _>("key_created_at"),
            "expires_at": r.get::<Option<i64>, _>("expires_at"),
            "has_recovery": r.get::<bool, _>("has_recovery"),
            "password_stale": r.get::<bool, _>("password_stale"),
            "publish_wkd": r.get::<bool, _>("publish_wkd"),
            "attach_key": r.get::<bool, _>("attach_key"),
        })
    });
    let vault = sqlx::query_as::<_, (bool, Option<i64>)>("SELECT vault_enabled, vault_since FROM user_pgp_keys WHERE user_id = ?")
        .bind(&u.id)
        .fetch_optional(&st.db)
        .await?
        .unwrap_or((false, None));
    let (local, domain) = u.email.rsplit_once('@').unwrap_or(("", ""));
    Ok(Json(json!({
        "policy": policy,
        "key": key,
        "vault": {"enabled": vault.0, "since": vault.1},
        "counts": {"plain": counts.0, "vault": counts.1},
        "wkd": {"hash": wkd::local_hash(local), "domain": domain.to_ascii_lowercase()},
    })))
}

// ---------- Clave ----------

#[derive(Deserialize)]
struct KeyBody {
    public_key: String,
    secret_blob: Value,
    password_wrap: Value,
    recovery_wrap: Option<Value>,
    current_password: String,
}

/// Alta de la clave (generada en el navegador). La pública se valida y debe llevar la dirección del usuario.
async fn put_key(State(st): State<AppState>, CurrentUser(u): CurrentUser, k: Option<Extension<KeyAuth>>, Json(b): Json<KeyBody>) -> ApiResult<Json<Value>> {
    web_only(&k)?;
    if !super::policy(&st.db).await.allow_pgp {
        return Err(forbidden("La organización no permite claves OpenPGP"));
    }
    require_password(&st.db, &u, &b.current_password).await?;
    let parsed = pgp::parse_public_key(b.public_key.as_bytes()).map_err(bad)?;
    if !parsed.has_email(&u.email) {
        return Err(bad(format!("La clave debe incluir tu dirección {}", u.email)));
    }
    let secret = check_blob(&b.secret_blob, MAX_SECRET_BYTES).map_err(bad)?;
    let pw = check_blob(&b.password_wrap, MAX_WRAP_BYTES).map_err(bad)?;
    let rc = b.recovery_wrap.as_ref().map(|v| check_blob(v, MAX_WRAP_BYTES)).transpose().map_err(bad)?;
    if let Some(old) = key_row(&st.db, &u.id).await? {
        if old.fingerprint != parsed.fingerprint && vault_count(&st.db, &u.mailbox_id).await? > 0 {
            return Err(conflict("Ya tienes correo cifrado con tu clave actual. Sal de la Bóveda antes de cambiar de clave."));
        }
    }
    let now = util::now();
    sqlx::query(
        "INSERT INTO user_pgp_keys (user_id, fingerprint, public_key, public_key_bin, key_created_at, expires_at, secret_blob, password_wrap, recovery_wrap, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)
         ON CONFLICT(user_id) DO UPDATE SET fingerprint = ?2, public_key = ?3, public_key_bin = ?4, key_created_at = ?5, expires_at = ?6,
            secret_blob = ?7, password_wrap = ?8, recovery_wrap = ?9, password_stale = 0, updated_at = ?10",
    )
    .bind(&u.id)
    .bind(&parsed.fingerprint)
    .bind(&parsed.armored)
    .bind(&parsed.binary)
    .bind(parsed.created_at)
    .bind(parsed.expires_at)
    .bind(&secret)
    .bind(&pw)
    .bind(&rc)
    .bind(now)
    .execute(&st.db)
    .await?;
    tracing::info!(user = %u.email, fingerprint = %parsed.fingerprint, "clave OpenPGP dada de alta");
    Ok(Json(json!({"fingerprint": parsed.fingerprint, "expires_at": parsed.expires_at})))
}

#[derive(Deserialize)]
struct PasswordOnly {
    current_password: String,
}

async fn delete_key(State(st): State<AppState>, CurrentUser(u): CurrentUser, k: Option<Extension<KeyAuth>>, Json(b): Json<PasswordOnly>) -> ApiResult<Json<Value>> {
    web_only(&k)?;
    require_password(&st.db, &u, &b.current_password).await?;
    if let Some(r) = key_row(&st.db, &u.id).await? {
        if r.vault_enabled || vault_count(&st.db, &u.mailbox_id).await? > 0 {
            return Err(conflict("Antes de borrar la clave, sal de la Bóveda y descifra tu correo: sin ella no se podría leer."));
        }
    }
    sqlx::query("DELETE FROM user_pgp_keys WHERE user_id = ?").bind(&u.id).execute(&st.db).await?;
    Ok(ok())
}

/// La clave privada cifrada y sus dos envoltorios (opacos). Solo sesión web.
async fn get_secret(State(st): State<AppState>, CurrentUser(u): CurrentUser, k: Option<Extension<KeyAuth>>) -> ApiResult<Json<Value>> {
    web_only(&k)?;
    let r = sqlx::query("SELECT secret_blob, password_wrap, recovery_wrap, password_stale FROM user_pgp_keys WHERE user_id = ?")
        .bind(&u.id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| not_found("No tienes clave de cifrado"))?;
    let parse = |s: Option<String>| s.and_then(|s| serde_json::from_str::<Value>(&s).ok());
    Ok(Json(json!({
        "secret_blob": parse(r.get("secret_blob")),
        "password_wrap": parse(r.get("password_wrap")),
        "recovery_wrap": parse(r.get("recovery_wrap")),
        "password_stale": r.get::<bool, _>("password_stale"),
    })))
}

#[derive(Deserialize)]
struct RenewBody {
    public_key: String,
    secret_blob: Value,
}

/// Renovar la caducidad (misma huella): nueva pública y privada cifrada con la misma K.
async fn renew_key(State(st): State<AppState>, CurrentUser(u): CurrentUser, k: Option<Extension<KeyAuth>>, Json(b): Json<RenewBody>) -> ApiResult<Json<Value>> {
    web_only(&k)?;
    let old = key_row(&st.db, &u.id).await?.ok_or_else(|| not_found("No tienes clave de cifrado"))?;
    let parsed = pgp::parse_public_key(b.public_key.as_bytes()).map_err(bad)?;
    if parsed.fingerprint != old.fingerprint {
        return Err(bad("La clave renovada debe ser la misma (misma huella)"));
    }
    if !parsed.has_email(&u.email) {
        return Err(bad(format!("La clave debe incluir tu dirección {}", u.email)));
    }
    let secret = check_blob(&b.secret_blob, MAX_SECRET_BYTES).map_err(bad)?;
    sqlx::query("UPDATE user_pgp_keys SET public_key = ?, public_key_bin = ?, expires_at = ?, secret_blob = ?, updated_at = ? WHERE user_id = ?")
        .bind(&parsed.armored)
        .bind(&parsed.binary)
        .bind(parsed.expires_at)
        .bind(&secret)
        .bind(util::now())
        .bind(&u.id)
        .execute(&st.db)
        .await?;
    Ok(Json(json!({"fingerprint": parsed.fingerprint, "expires_at": parsed.expires_at})))
}

#[derive(Deserialize)]
struct RecoveryBody {
    recovery_wrap: Value,
}

/// Nueva frase de recuperación (el navegador vuelve a envolver K con ella).
async fn put_recovery(State(st): State<AppState>, CurrentUser(u): CurrentUser, k: Option<Extension<KeyAuth>>, Json(b): Json<RecoveryBody>) -> ApiResult<Json<Value>> {
    web_only(&k)?;
    let rc = check_blob(&b.recovery_wrap, MAX_WRAP_BYTES).map_err(bad)?;
    let n = sqlx::query("UPDATE user_pgp_keys SET recovery_wrap = ?, updated_at = ? WHERE user_id = ?").bind(&rc).bind(util::now()).bind(&u.id).execute(&st.db).await?.rows_affected();
    if n == 0 {
        return Err(not_found("No tienes clave de cifrado"));
    }
    Ok(ok())
}

#[derive(Deserialize)]
struct PasswordWrapBody {
    password_wrap: Value,
    current_password: String,
}

/// Tras recuperar con la frase (p. ej. después de que un administrador restableciera la contraseña):
/// K vuelve a quedar envuelta con la contraseña actual.
async fn put_password_wrap(State(st): State<AppState>, CurrentUser(u): CurrentUser, k: Option<Extension<KeyAuth>>, Json(b): Json<PasswordWrapBody>) -> ApiResult<Json<Value>> {
    web_only(&k)?;
    require_password(&st.db, &u, &b.current_password).await?;
    let pw = check_blob(&b.password_wrap, MAX_WRAP_BYTES).map_err(bad)?;
    let n = sqlx::query("UPDATE user_pgp_keys SET password_wrap = ?, password_stale = 0, updated_at = ? WHERE user_id = ?")
        .bind(&pw)
        .bind(util::now())
        .bind(&u.id)
        .execute(&st.db)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(not_found("No tienes clave de cifrado"));
    }
    Ok(ok())
}

#[derive(Deserialize)]
struct OptionsBody {
    publish_wkd: Option<bool>,
    attach_key: Option<bool>,
}

/// Publicar en WKD / adjuntar la clave (Autocrypt): solo con sesión web (también en `apikeys::check`).
async fn put_options(State(st): State<AppState>, CurrentUser(u): CurrentUser, k: Option<Extension<KeyAuth>>, Json(b): Json<OptionsBody>) -> ApiResult<Json<Value>> {
    web_only(&k)?;
    let n = sqlx::query("UPDATE user_pgp_keys SET publish_wkd = COALESCE(?, publish_wkd), attach_key = COALESCE(?, attach_key), updated_at = ? WHERE user_id = ?")
        .bind(b.publish_wkd)
        .bind(b.attach_key)
        .bind(util::now())
        .bind(&u.id)
        .execute(&st.db)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(not_found("No tienes clave de cifrado"));
    }
    Ok(ok())
}

// ---------- Activar / desactivar ----------

async fn enable(State(st): State<AppState>, CurrentUser(u): CurrentUser, k: Option<Extension<KeyAuth>>) -> ApiResult<Json<Value>> {
    web_only(&k)?;
    if !super::policy(&st.db).await.allow_vault {
        return Err(forbidden("La organización no permite activar la Bóveda"));
    }
    let has_recovery: Option<bool> = sqlx::query_scalar("SELECT recovery_wrap IS NOT NULL FROM user_pgp_keys WHERE user_id = ?").bind(&u.id).fetch_optional(&st.db).await?;
    match has_recovery {
        None => return Err(bad("Primero crea tu clave de cifrado")),
        Some(false) => return Err(bad("Primero guarda tu frase de recuperación: sin ella podrías perder el acceso a tu correo")),
        Some(true) => {}
    }
    let mut tx = st.db.begin().await?;
    sqlx::query("UPDATE user_pgp_keys SET vault_enabled = 1, vault_since = COALESCE(vault_since, ?), updated_at = ? WHERE user_id = ?")
        .bind(util::now())
        .bind(util::now())
        .bind(&u.id)
        .execute(&mut *tx)
        .await?;
    // Lo que la IA ya dedujo del correo (resúmenes, prioridades, seguimientos) también es contenido.
    for sql in [
        "DELETE FROM ai_triage WHERE user_id = ?",
        "DELETE FROM ai_followups WHERE user_id = ?",
        "DELETE FROM ai_digests WHERE user_id = ?",
        "DELETE FROM ai_write_cache WHERE user_id = ?",
    ] {
        sqlx::query(sql).bind(&u.id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    tracing::info!(user = %u.email, "Bóveda activada");
    Ok(ok())
}

async fn disable(State(st): State<AppState>, CurrentUser(u): CurrentUser, k: Option<Extension<KeyAuth>>) -> ApiResult<Json<Value>> {
    web_only(&k)?;
    sqlx::query("UPDATE user_pgp_keys SET vault_enabled = 0, vault_since = NULL, updated_at = ? WHERE user_id = ?").bind(util::now()).bind(&u.id).execute(&st.db).await?;
    tracing::info!(user = %u.email, "Bóveda desactivada: el correo nuevo llegará sin cifrar");
    Ok(ok())
}

// ---------- Mensajes ----------

/// MIME del mensaje tal y como está guardado: cifrado (Bóveda) o en claro (para descifrar PGP/MIME en el
/// navegador o para migrarlo a la Bóveda).
async fn raw(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Response> {
    let row: Option<(String, bool)> = sqlx::query_as("SELECT blob_key, vault FROM messages WHERE id = ? AND mailbox_id = ?").bind(&id).bind(&u.mailbox_id).fetch_optional(&st.db).await?;
    let (key, vault) = row.ok_or_else(|| not_found("Mensaje no encontrado"))?;
    let data = st.ing.blobs.get(&key).await?;
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, if vault { "application/pgp-encrypted" } else { "message/rfc822" })
        .header(header::CONTENT_DISPOSITION, "attachment")
        .header(header::CACHE_CONTROL, "private, no-store")
        .header("content-security-policy", "sandbox")
        .header("x-rustmail-vault", if vault { "1" } else { "0" })
        .body(Body::from(data))
        .map_err(|e| ApiError::from(anyhow::Error::from(e)))
}

#[derive(Deserialize)]
struct MigrationParams {
    direction: String,
    limit: Option<i64>,
}

/// Siguiente tanda de mensajes por migrar (a la Bóveda o fuera de ella) y cuántos quedan.
async fn migration(State(st): State<AppState>, CurrentUser(u): CurrentUser, Query(p): Query<MigrationParams>) -> ApiResult<Json<Value>> {
    let vault = match p.direction.as_str() {
        "to" => 0,
        "from" => 1,
        _ => return Err(bad("direction debe ser to o from")),
    };
    let limit = p.limit.unwrap_or(20).clamp(1, 100);
    let ids: Vec<(String, i64, String, String)> = sqlx::query_as("SELECT id, size, thread_id, folder FROM messages WHERE mailbox_id = ? AND vault = ? ORDER BY received_at DESC, rowid DESC LIMIT ?")
        .bind(&u.mailbox_id)
        .bind(vault)
        .bind(limit)
        .fetch_all(&st.db)
        .await?;
    let remaining: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE mailbox_id = ? AND vault = ?").bind(&u.mailbox_id).bind(vault).fetch_one(&st.db).await?;
    Ok(Json(json!({"messages": ids.iter().map(|(id, size, thread, folder)| json!({"id": id, "size": size, "thread_id": thread, "folder": folder})).collect::<Vec<_>>(), "remaining": remaining})))
}

/// Al terminar de cifrar el correo antiguo: FTS5 de contenido externo solo marca lo borrado; «optimize»
/// reescribe los segmentos sin esos términos y, con secure_delete, las páginas liberadas quedan a cero.
async fn migration_finish(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let remaining: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE mailbox_id = ? AND vault = 0").bind(&u.mailbox_id).fetch_one(&st.db).await?;
    if remaining > 0 {
        return Err(conflict("Aún queda correo sin cifrar"));
    }
    if let Err(e) = sqlx::query("INSERT INTO messages_fts(messages_fts) VALUES ('optimize')").execute(&st.db).await {
        tracing::warn!(error = %e, "no se pudo compactar el índice tras migrar a la Bóveda");
    }
    let _ = sqlx::query("PRAGMA wal_checkpoint(PASSIVE)").execute(&st.db).await;
    Ok(ok())
}

#[derive(Deserialize)]
struct EncryptBody {
    /// Base64 del mensaje OpenPGP con el MIME completo.
    data: String,
    /// Base64 del sobre cifrado.
    meta: String,
}

/// Quita del índice de búsqueda los valores actuales de un mensaje (FTS5 de contenido externo).
async fn fts_delete(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>, id: &str) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO messages_fts(messages_fts, rowid, subject, from_addr, from_name, to_addrs, text_body)
         SELECT 'delete', rowid, subject, from_addr, from_name, to_addrs, text_body FROM messages WHERE id = ?",
    )
    .bind(id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn fts_insert(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>, id: &str) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO messages_fts(rowid, subject, from_addr, from_name, to_addrs, text_body) SELECT rowid, subject, from_addr, from_name, to_addrs, text_body FROM messages WHERE id = ?")
        .bind(id)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// Migración a la Bóveda: el navegador descargó el MIME en claro, lo cifró con la clave del usuario y
/// sube el resultado. El servidor sustituye el contenido y borra el texto en claro, el índice y lo deducido.
async fn encrypt_message(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>, Json(b): Json<EncryptBody>) -> ApiResult<Json<Value>> {
    if !super::is_vault_user(&st.db, &u.id).await {
        return Err(bad("Activa la Bóveda antes de mover tu correo"));
    }
    let row: Option<(String, String, bool)> = sqlx::query_as("SELECT blob_key, thread_id, vault FROM messages WHERE id = ? AND mailbox_id = ?").bind(&id).bind(&u.mailbox_id).fetch_optional(&st.db).await?;
    let (old_key, thread_id, vault) = row.ok_or_else(|| not_found("Mensaje no encontrado"))?;
    if vault {
        return Ok(Json(json!({"ok": true, "already": true})));
    }
    let data = b64(&b.data, "data")?;
    let meta = b64(&b.meta, "meta")?;
    if !pgp::looks_encrypted(&data) || !pgp::looks_encrypted(&meta) {
        return Err(bad("El contenido no es un mensaje OpenPGP cifrado"));
    }
    if meta.len() > MAX_META_BYTES || data.len() > st.cfg.max_message_bytes * 2 + 64 * 1024 {
        return Err(bad("El mensaje cifrado es demasiado grande"));
    }
    let new_key = st.ing.blobs.put(&data).await?;
    let now = util::now();
    let mut tx = st.db.begin().await?;
    fts_delete(&mut tx, &id).await?;
    sqlx::query(
        "UPDATE messages SET vault = 1, vault_meta = ?, blob_key = ?, src_blob = COALESCE(src_blob, ?), subject = NULL, snippet = NULL,
            text_body = NULL, html_body = NULL WHERE id = ?",
    )
    .bind(B64.encode(&meta))
    .bind(&new_key)
    .bind(&old_key)
    .bind(&id)
    .execute(&mut *tx)
    .await?;
    fts_insert(&mut tx, &id).await?;
    // El hilo deja de tener asunto y fragmento en claro cuando ya no queda ningún mensaje sin cifrar.
    sqlx::query("UPDATE threads SET subject = NULL, snippet = NULL, subject_key = '' WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM messages WHERE thread_id = ?1 AND vault = 0)")
        .bind(&thread_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE threads SET snippet = NULL WHERE id = ?").bind(&thread_id).execute(&mut *tx).await?;
    for sql in ["DELETE FROM ai_triage WHERE message_id = ?", "DELETE FROM ai_followups WHERE message_id = ?", "DELETE FROM ai_write_cache WHERE ref_id = ?"] {
        sqlx::query(sql).bind(&id).execute(&mut *tx).await?;
    }
    sqlx::query("DELETE FROM ai_write_cache WHERE ref_id = ?").bind(&thread_id).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO changes (mailbox_id, entity, entity_id, op, at) VALUES (?, 'message', ?, 'updated', ?)").bind(&u.mailbox_id).bind(&id).bind(now).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO vault_plain_blobs (blob_key, created_at) VALUES (?, ?) ON CONFLICT DO NOTHING").bind(&old_key).bind(now).execute(&mut *tx).await?;
    tx.commit().await?;
    super::collect_plain(&st.db, st.ing.blobs.as_ref(), &old_key).await?;
    st.events.mail(&u.mailbox_id);
    Ok(ok())
}

#[derive(Deserialize)]
struct DecryptBody {
    /// Base64 del MIME en claro.
    raw: String,
}

/// Salir de la Bóveda: el navegador descifró el mensaje y lo sube en claro. Vuelve a ser correo normal
/// (asunto, fragmento, cuerpos e índice de búsqueda en el servidor).
async fn decrypt_message(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>, Json(b): Json<DecryptBody>) -> ApiResult<Json<Value>> {
    if super::is_vault_user(&st.db, &u.id).await {
        return Err(bad("Desactiva primero la Bóveda: si no, el correo nuevo seguiría llegando cifrado"));
    }
    let row: Option<(String, String, bool, i64)> = sqlx::query_as("SELECT blob_key, thread_id, vault, received_at FROM messages WHERE id = ? AND mailbox_id = ?")
        .bind(&id)
        .bind(&u.mailbox_id)
        .fetch_optional(&st.db)
        .await?;
    let (old_key, thread_id, vault, received_at) = row.ok_or_else(|| not_found("Mensaje no encontrado"))?;
    if !vault {
        return Ok(Json(json!({"ok": true, "already": true})));
    }
    let raw = b64(&b.raw, "raw")?;
    if raw.len() > st.cfg.max_message_bytes + 64 * 1024 {
        return Err(bad("El mensaje es demasiado grande"));
    }
    let p = ingest::parse_mail(&raw).ok_or_else(|| bad("El mensaje descifrado no es un MIME válido"))?;
    let new_key = st.ing.blobs.put(&raw).await?;
    let now = util::now();
    let mut tx = st.db.begin().await?;
    fts_delete(&mut tx, &id).await?;
    sqlx::query("UPDATE messages SET vault = 0, vault_meta = NULL, blob_key = ?, subject = ?, snippet = ?, text_body = ?, html_body = ?, has_attachments = ? WHERE id = ?")
        .bind(&new_key)
        .bind(&p.subject)
        .bind(&p.snippet)
        .bind(&p.text_body)
        .bind(&p.html_body)
        .bind(p.has_attachments)
        .bind(&id)
        .execute(&mut *tx)
        .await?;
    fts_insert(&mut tx, &id).await?;
    sqlx::query(
        "UPDATE threads SET subject = COALESCE(subject, ?2), subject_key = CASE WHEN subject_key = '' THEN ?3 ELSE subject_key END,
            snippet = CASE WHEN ?4 >= last_message_at THEN ?5 ELSE snippet END
         WHERE id = ?1",
    )
    .bind(&thread_id)
    .bind(&p.subject)
    .bind(&p.subject_key)
    .bind(received_at)
    .bind(&p.snippet)
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO changes (mailbox_id, entity, entity_id, op, at) VALUES (?, 'message', ?, 'updated', ?)").bind(&u.mailbox_id).bind(&id).bind(now).execute(&mut *tx).await?;
    tx.commit().await?;
    // El cifrado ya no lo usa nadie.
    let used: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM messages WHERE blob_key = ?)").bind(&old_key).fetch_one(&st.db).await?;
    if !used {
        st.ing.blobs.delete(&old_key).await?;
    }
    st.events.mail(&u.mailbox_id);
    Ok(ok())
}

// ---------- Envío cifrado de extremo a extremo ----------

#[derive(Deserialize)]
struct SendBody {
    /// Base64 del MIME que sale (PGP/MIME: el contenido ya va cifrado para los destinatarios).
    raw: String,
    #[serde(default)]
    bcc: Vec<String>,
    /// Base64 de la copia para Enviados: el MIME en claro cifrado con la clave del propio usuario.
    sent_copy: String,
    /// Base64 del sobre cifrado de la copia.
    sent_meta: String,
    reply_to_message_id: Option<String>,
}

/// Envía un MIME construido y cifrado en el navegador. El servidor solo ve las cabeceras de
/// encaminamiento; la copia de Enviados llega ya cifrada con la clave del remitente.
async fn send_raw(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<SendBody>) -> ApiResult<Json<Value>> {
    if !super::policy(&st.db).await.allow_pgp {
        return Err(forbidden("La organización no permite el cifrado OpenPGP"));
    }
    let raw = b64(&b.raw, "raw")?;
    let sent = b64(&b.sent_copy, "sent_copy")?;
    let meta = b64(&b.sent_meta, "sent_meta")?;
    if raw.len() > st.cfg.max_message_bytes {
        return Err(bad("El mensaje es demasiado grande"));
    }
    if !pgp::looks_encrypted(&sent) || !pgp::looks_encrypted(&meta) || meta.len() > MAX_META_BYTES {
        return Err(bad("La copia de Enviados debe ir cifrada"));
    }
    let head = mail_parser::MessageParser::default().parse_headers(&raw).ok_or_else(|| bad("MIME no válido"))?;
    if head.header_raw("Bcc").is_some() {
        return Err(bad("La copia oculta va solo en el sobre, nunca en las cabeceras"));
    }
    if head.message_id().is_none() {
        return Err(bad("Falta la cabecera Message-ID"));
    }
    let p = ingest::parse_mail(&raw).ok_or_else(|| bad("MIME no válido"))?;
    let from = crate::send::resolve_from(&st.db, &u, Some(&p.from_addr)).await.map_err(|e| bad(e.to_string()))?;
    let raw = super::with_autocrypt(&st.db, &u, &from, raw).await;
    let rcpts: Vec<String> = p.to.iter().chain(&p.cc).cloned().chain(b.bcc.iter().map(|a| util::normalize_address(a))).filter(|a| !a.is_empty()).collect();
    if rcpts.is_empty() {
        return Err(bad("Añade al menos un destinatario"));
    }
    if rcpts.len() > 100 {
        return Err(bad("Demasiados destinatarios (máximo 100)"));
    }
    let parent: Option<String> = match &b.reply_to_message_id {
        Some(id) => Some(
            sqlx::query_scalar("SELECT thread_id FROM messages WHERE id = ? AND mailbox_id = ?")
                .bind(id)
                .bind(&u.mailbox_id)
                .fetch_optional(&st.db)
                .await?
                .ok_or_else(|| bad("El mensaje al que respondes no existe"))?,
        ),
        None => None,
    };
    let dir = Directory::new(st.db.clone());
    let mut local: Vec<InboundRecipient> = Vec::new();
    let mut external: Vec<String> = Vec::new();
    for a in &rcpts {
        if !util::valid_address(a) {
            return Err(bad(format!("Dirección inválida: {a}")));
        }
        match dir.check_recipient(a).await? {
            RcptCheck::Accept(mbs) => {
                for mailbox_id in mbs {
                    if !local.iter().any(|r| r.mailbox_id == mailbox_id) {
                        local.push(InboundRecipient { address: a.clone(), mailbox_id });
                    }
                }
            }
            RcptCheck::UnknownUser => return Err(bad(format!("La dirección {a} no existe en la organización"))),
            RcptCheck::RelayDenied => {
                if !external.contains(a) {
                    external.push(a.clone());
                }
            }
        }
    }
    let blob_key = st.ing.blobs.put(&raw).await?;
    let job = InboundJob {
        blob_key: blob_key.clone(),
        size: raw.len(),
        remote_ip: "127.0.0.1".into(),
        helo: util::domain_of(&from).unwrap_or_else(|| "localhost".into()),
        envelope_from: from.clone(),
        recipients: local.clone(),
        received_at: util::now(),
        trusted: true,
    };
    let verdict = AuthVerdict { spf: "pass".into(), dkim: "pass".into(), dmarc: "pass".into() };
    let opts = StoreOpts { folder: "sent", is_read: true, thread_hint: parent };
    let (message_id, thread_id) = super::store_sealed(&st.ing, &job, &u.mailbox_id, &p, &verdict, &opts, Sealed { data: sent, meta: B64.encode(&meta) })
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    let others: Vec<InboundRecipient> = local.into_iter().filter(|r| r.mailbox_id != u.mailbox_id).collect();
    if !others.is_empty() {
        st.queue.enqueue(INBOUND_JOB, &InboundJob { recipients: others, ..job }).await?;
    }
    if !external.is_empty() {
        st.queue.enqueue(OUTBOUND_JOB, &OutboundJob { blob_key: blob_key.clone(), from: from.clone(), recipients: external.clone() }).await?;
    }
    // Si no queda nada pendiente (solo la copia propia), el MIME se borra ya.
    super::collect_plain(&st.db, st.ing.blobs.as_ref(), &blob_key).await?;
    tracing::info!(user = %u.email, external = external.len(), "correo cifrado de extremo a extremo enviado");
    Ok(Json(json!({"message_id": message_id, "thread_id": thread_id, "external": external.len()})))
}

// ---------- Claves de contactos ----------

pub async fn upsert_contact(db: &Db, user_id: &str, email: &str, k: &pgp::ParsedKey, source: &str, verified: bool) -> Result<(), sqlx::Error> {
    let now = util::now();
    // Una clave puesta a mano o verificada no la cambia algo descubierto solo (WKD, Autocrypt).
    let sql = if source == "manual" {
        "INSERT INTO pgp_contact_keys (user_id, email, fingerprint, public_key, source, verified, expires_at, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)
         ON CONFLICT(user_id, email) DO UPDATE SET fingerprint = ?3, public_key = ?4, source = ?5,
            verified = CASE WHEN pgp_contact_keys.fingerprint = ?3 THEN MAX(pgp_contact_keys.verified, ?6) ELSE ?6 END, expires_at = ?7, updated_at = ?8"
    } else {
        "INSERT INTO pgp_contact_keys (user_id, email, fingerprint, public_key, source, verified, expires_at, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)
         ON CONFLICT(user_id, email) DO UPDATE SET fingerprint = ?3, public_key = ?4, source = ?5, verified = 0, expires_at = ?7, updated_at = ?8
         WHERE pgp_contact_keys.source NOT IN ('manual') AND (pgp_contact_keys.verified = 0 OR pgp_contact_keys.fingerprint = ?3)"
    };
    sqlx::query(sql)
        .bind(user_id)
        .bind(util::normalize_address(email))
        .bind(&k.fingerprint)
        .bind(&k.armored)
        .bind(source)
        .bind(verified)
        .bind(k.expires_at)
        .bind(now)
        .execute(db)
        .await?;
    Ok(())
}

async fn list_contacts(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let rows = sqlx::query("SELECT email, fingerprint, public_key, source, verified, expires_at, updated_at FROM pgp_contact_keys WHERE user_id = ? ORDER BY email")
        .bind(&u.id)
        .fetch_all(&st.db)
        .await?;
    let list: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "email": r.get::<String, _>("email"),
                "fingerprint": r.get::<String, _>("fingerprint"),
                "public_key": r.get::<String, _>("public_key"),
                "source": r.get::<String, _>("source"),
                "verified": r.get::<bool, _>("verified"),
                "expires_at": r.get::<Option<i64>, _>("expires_at"),
                "updated_at": r.get::<i64, _>("updated_at"),
            })
        })
        .collect();
    Ok(Json(json!({"contacts": list})))
}

#[derive(Deserialize)]
struct ContactBody {
    email: String,
    public_key: String,
    #[serde(default)]
    verified: bool,
}

/// Importar a mano la clave de un contacto (armadura o binario en base64 no; armadura).
async fn put_contact(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<ContactBody>) -> ApiResult<Json<Value>> {
    if !super::policy(&st.db).await.allow_pgp {
        return Err(forbidden("La organización no permite el cifrado OpenPGP"));
    }
    let email = util::normalize_address(&b.email);
    if !util::valid_address(&email) {
        return Err(bad("Dirección no válida"));
    }
    let k = pgp::parse_public_key(b.public_key.as_bytes()).map_err(bad)?;
    if !k.has_email(&email) {
        return Err(bad(format!("La clave no incluye la dirección {email} (incluye: {})", k.emails.join(", "))));
    }
    upsert_contact(&st.db, &u.id, &email, &k, "manual", b.verified).await?;
    Ok(Json(json!({"email": email, "fingerprint": k.fingerprint, "expires_at": k.expires_at})))
}

#[derive(Deserialize)]
struct ContactPatch {
    verified: bool,
    /// La huella que el usuario comprobó: debe coincidir con la guardada.
    fingerprint: Option<String>,
}

async fn patch_contact(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(email): Path<String>, Json(b): Json<ContactPatch>) -> ApiResult<Json<Value>> {
    let email = util::normalize_address(&email);
    let fpr: Option<String> = sqlx::query_scalar("SELECT fingerprint FROM pgp_contact_keys WHERE user_id = ? AND email = ?").bind(&u.id).bind(&email).fetch_optional(&st.db).await?;
    let fpr = fpr.ok_or_else(|| not_found("No hay clave guardada para esa dirección"))?;
    if let Some(f) = &b.fingerprint {
        let clean: String = f.chars().filter(|c| c.is_ascii_hexdigit()).collect::<String>().to_ascii_uppercase();
        if clean != fpr {
            return Err(bad("La huella no coincide con la de la clave guardada"));
        }
    }
    sqlx::query("UPDATE pgp_contact_keys SET verified = ?, updated_at = ? WHERE user_id = ? AND email = ?").bind(b.verified).bind(util::now()).bind(&u.id).bind(&email).execute(&st.db).await?;
    Ok(ok())
}

async fn delete_contact(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(email): Path<String>) -> ApiResult<Json<Value>> {
    sqlx::query("DELETE FROM pgp_contact_keys WHERE user_id = ? AND email = ?").bind(&u.id).bind(util::normalize_address(&email)).execute(&st.db).await?;
    Ok(ok())
}

#[derive(Deserialize)]
struct LookupBody {
    emails: Vec<String>,
    /// Buscar también por WKD en dominios de fuera (el servidor hace la consulta).
    #[serde(default)]
    wkd: bool,
}

/// Claves conocidas para cada dirección: usuarios de la organización, contactos guardados y, si se pide,
/// WKD de dominios externos (lo encontrado se guarda como contacto «wkd», sin verificar).
async fn lookup(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<LookupBody>) -> ApiResult<Json<Value>> {
    if b.emails.len() > 100 {
        return Err(bad("Demasiadas direcciones"));
    }
    let mut out = serde_json::Map::new();
    if !super::policy(&st.db).await.allow_pgp {
        return Ok(Json(json!({"keys": out})));
    }
    let dir = Directory::new(st.db.clone());
    for raw in &b.emails {
        let email = util::normalize_address(raw);
        if !util::valid_address(&email) || out.contains_key(&email) {
            continue;
        }
        // 1. Contacto guardado (respeta la verificación y las claves puestas a mano).
        let saved = sqlx::query("SELECT fingerprint, public_key, source, verified, expires_at FROM pgp_contact_keys WHERE user_id = ? AND email = ?")
            .bind(&u.id)
            .bind(&email)
            .fetch_optional(&st.db)
            .await?;
        if let Some(r) = saved {
            out.insert(email, json!({"fingerprint": r.get::<String, _>("fingerprint"), "public_key": r.get::<String, _>("public_key"), "source": r.get::<String, _>("source"), "verified": r.get::<bool, _>("verified"), "expires_at": r.get::<Option<i64>, _>("expires_at")}));
            continue;
        }
        // 2. Usuario de la organización con clave.
        let org = sqlx::query("SELECT k.fingerprint, k.public_key, k.expires_at FROM user_pgp_keys k JOIN users us ON us.id = k.user_id WHERE lower(us.email) = ? AND us.disabled = 0")
            .bind(&email)
            .fetch_optional(&st.db)
            .await?;
        if let Some(r) = org {
            out.insert(email, json!({"fingerprint": r.get::<String, _>("fingerprint"), "public_key": r.get::<String, _>("public_key"), "source": "org", "verified": false, "expires_at": r.get::<Option<i64>, _>("expires_at")}));
            continue;
        }
        // 3. WKD fuera de la organización.
        if b.wkd && matches!(dir.check_recipient(&email).await?, RcptCheck::RelayDenied) {
            if let Some(k) = wkd::fetch_external(&st.db, &email).await {
                upsert_contact(&st.db, &u.id, &email, &k, "wkd", false).await?;
                out.insert(email, json!({"fingerprint": k.fingerprint, "public_key": k.armored, "source": "wkd", "verified": false, "expires_at": k.expires_at}));
            }
        }
    }
    Ok(Json(json!({"keys": out})))
}

// ---------- Administración ----------

async fn admin_overview(State(st): State<AppState>, AdminUser(_): AdminUser, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let policy = super::policy(&st.db).await;
    let rows = sqlx::query(
        "SELECT u.id, u.email, u.name, u.disabled, k.fingerprint, k.expires_at, k.vault_enabled, k.vault_since, k.password_stale,
                k.recovery_wrap IS NOT NULL AS has_recovery, k.publish_wkd
         FROM users u LEFT JOIN user_pgp_keys k ON k.user_id = u.id ORDER BY u.email",
    )
    .fetch_all(&st.db)
    .await?;
    let users: Vec<Value> = rows
        .iter()
        .map(|r| {
            let fpr: Option<String> = r.get("fingerprint");
            json!({
                "id": r.get::<String, _>("id"),
                "email": r.get::<String, _>("email"),
                "name": r.get::<String, _>("name"),
                "disabled": r.get::<bool, _>("disabled"),
                "has_key": fpr.is_some(),
                "fingerprint": fpr,
                "expires_at": r.get::<Option<i64>, _>("expires_at"),
                "vault_enabled": r.get::<Option<bool>, _>("vault_enabled").unwrap_or(false),
                "vault_since": r.get::<Option<i64>, _>("vault_since"),
                "password_stale": r.get::<Option<bool>, _>("password_stale").unwrap_or(false),
                "has_recovery": r.get::<Option<bool>, _>("has_recovery").unwrap_or(false),
                "publish_wkd": r.get::<Option<bool>, _>("publish_wkd").unwrap_or(false),
            })
        })
        .collect();
    // Registros DNS de WKD por dominio: `openpgpkey.<dominio>` apuntando a la web de RustMail.
    let web_host = reqwest::Url::parse(&st.cfg.base_url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_else(|| host_of(None, &headers));
    let domains: Vec<String> = sqlx::query_scalar("SELECT name FROM domains ORDER BY name").fetch_all(&st.db).await?;
    let dns: Vec<Value> = domains
        .iter()
        .map(|d| {
            json!({
                "domain": d,
                "records": [{"type": "CNAME", "name": format!("openpgpkey.{d}"), "value": format!("{web_host}."), "note": "Método avanzado de WKD. El certificado TLS de la web debe cubrir también este nombre."}],
                "check_url": format!("https://openpgpkey.{d}/.well-known/openpgpkey/{d}/policy"),
            })
        })
        .collect();
    Ok(Json(json!({"policy": policy, "users": users, "dns": dns})))
}

/// Cambio parcial de la política: lo que no se envía se conserva.
#[derive(Deserialize)]
struct PolicyPatch {
    allow_vault: Option<bool>,
    allow_pgp: Option<bool>,
}

async fn admin_policy(State(st): State<AppState>, AdminUser(me): AdminUser, Json(b): Json<PolicyPatch>) -> ApiResult<Json<Value>> {
    let mut p: Policy = super::policy(&st.db).await;
    if let Some(v) = b.allow_vault {
        p.allow_vault = v;
    }
    if let Some(v) = b.allow_pgp {
        p.allow_pgp = v;
    }
    crate::settings::set(&st.db, super::POLICY_KEY, &p).await?;
    tracing::info!(admin = %me.email, allow_vault = p.allow_vault, allow_pgp = p.allow_pgp, "política de Bóveda y PGP cambiada");
    Ok(Json(json!({"policy": p})))
}
