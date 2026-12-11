//! Vault and PGP API (`/api/vault/...` and `/api/admin/vault...`).
//!
//! The server stores and serves material already encrypted by the browser; it never receives the private key or the
//! recovery phrase. Routes that touch the key only accept a web session (not API keys).

use super::{Policy, Sealed, pgp, wkd};
use crate::{
    api::{AdminUser, ApiError, ApiResult, AppState, CurrentUser, bad, conflict, not_found, ok},
    apikeys::KeyAuth,
    auth::AuthVerdict,
    db::Db,
    directory::{Directory, RcptCheck},
    ingest::{self, StoreOpts},
    send::{OUTBOUND_JOB, OutboundJob},
    smtp::{INBOUND_JOB, InboundJob, InboundRecipient},
    users::{self, User},
    util,
};
use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Extension, Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::Response,
    routing::{get, post, put},
};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;

/// Maximum size of each K wrapper (small JSON: parameters, salt, nonce and ciphertext).
pub const MAX_WRAP_BYTES: usize = 4 * 1024;
/// The encrypted private key (with subkeys and signatures; RSA 4096 fits comfortably).
pub const MAX_SECRET_BYTES: usize = 64 * 1024;
/// A message's encrypted envelope (subject, snippet and attachment list).
const MAX_META_BYTES: usize = 64 * 1024;

pub fn routes(state: &AppState) -> Router<AppState> {
    // Base64 of a maximum-size message, twice (MIME and encrypted copy), with margin.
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

// ---------- Helpers ----------

/// Request host (without port), as the browser sees it. `X-Forwarded-Host` only counts if `peer`
/// is a trusted proxy (see `crate::trust::request_host`); an invalid name gives an empty string.
pub fn host_of(peer: Option<std::net::IpAddr>, headers: &HeaderMap) -> String {
    crate::trust::request_host(peer, headers, crate::trust::Proxies::from_env()).unwrap_or_default()
}

fn forbidden(msg: &str) -> ApiError {
    ApiError(StatusCode::FORBIDDEN, msg.into())
}

/// Routes that touch the key only with a web session: a stolen API key must not be able to change it.
fn web_only(k: &Option<Extension<KeyAuth>>) -> ApiResult<()> {
    match k {
        Some(_) => Err(forbidden("This can only be done from the web app, not with an API key")),
        None => Ok(()),
    }
}

/// An opaque blob from the browser: a JSON object of bounded size. Returns its text.
pub fn check_blob(v: &Value, max: usize) -> Result<String, String> {
    if !v.is_object() {
        return Err("Invalid encrypted key format".into());
    }
    let s = v.to_string();
    if s.len() > max {
        return Err("The encrypted key is too large".into());
    }
    Ok(s)
}

fn b64(s: &str, what: &str) -> ApiResult<Vec<u8>> {
    B64.decode(s.trim()).map_err(|_| bad(format!("{what}: invalid base64")))
}

async fn require_password(db: &Db, user: &User, password: &str) -> ApiResult<()> {
    if !users::password_matches(db, &user.id, password).await? {
        return Err(bad("The password isn't correct"));
    }
    Ok(())
}

struct KeyRow {
    fingerprint: String,
    vault_enabled: bool,
}

async fn key_row(db: &Db, user_id: &str) -> Result<Option<KeyRow>, sqlx::Error> {
    Ok(sqlx::query("SELECT fingerprint, vault_enabled FROM user_pgp_keys WHERE user_id = $1")
        .bind(user_id)
        .fetch_optional(db)
        .await?
        .map(|r| KeyRow { fingerprint: r.get("fingerprint"), vault_enabled: r.get("vault_enabled") }))
}

async fn vault_count(db: &Db, mailbox_id: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE mailbox_id = $1 AND vault = TRUE").bind(mailbox_id).fetch_one(db).await
}

// ---------- Status ----------

async fn status(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let policy = super::policy(&st.db).await;
    let row = sqlx::query(
        "SELECT fingerprint, public_key, key_created_at, expires_at, recovery_wrap IS NOT NULL AS has_recovery, password_stale,
                publish_wkd, attach_key, vault_enabled, vault_since
         FROM user_pgp_keys WHERE user_id = $1",
    )
    .bind(&u.id)
    .fetch_optional(&st.db)
    .await?;
    let counts: (i64, i64) = sqlx::query_as(
        "SELECT COUNT(*) FILTER (WHERE vault = FALSE), COUNT(*) FILTER (WHERE vault = TRUE) FROM messages WHERE mailbox_id = $1",
    )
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
    let vault = sqlx::query_as::<_, (bool, Option<i64>)>("SELECT vault_enabled, vault_since FROM user_pgp_keys WHERE user_id = $1")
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

// ---------- Key ----------

#[derive(Deserialize)]
struct KeyBody {
    public_key: String,
    secret_blob: Value,
    password_wrap: Value,
    recovery_wrap: Option<Value>,
    current_password: String,
}

/// Key enrollment (generated in the browser). The public key is validated and must include the user's address.
async fn put_key(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    k: Option<Extension<KeyAuth>>,
    Json(b): Json<KeyBody>,
) -> ApiResult<Json<Value>> {
    web_only(&k)?;
    if !super::policy(&st.db).await.allow_pgp {
        return Err(forbidden("Your organization doesn't allow OpenPGP keys"));
    }
    require_password(&st.db, &u, &b.current_password).await?;
    let parsed = pgp::parse_public_key(b.public_key.as_bytes()).map_err(bad)?;
    if !parsed.has_email(&u.email) {
        return Err(bad(format!("The key must include your address {}", u.email)));
    }
    let secret = check_blob(&b.secret_blob, MAX_SECRET_BYTES).map_err(bad)?;
    let pw = check_blob(&b.password_wrap, MAX_WRAP_BYTES).map_err(bad)?;
    let rc = b.recovery_wrap.as_ref().map(|v| check_blob(v, MAX_WRAP_BYTES)).transpose().map_err(bad)?;
    if let Some(old) = key_row(&st.db, &u.id).await? {
        if old.fingerprint != parsed.fingerprint && vault_count(&st.db, &u.mailbox_id).await? > 0 {
            return Err(conflict("You already have mail encrypted with your current key. Leave the Vault before changing keys."));
        }
    }
    let now = util::now();
    sqlx::query(
        "INSERT INTO user_pgp_keys (user_id, fingerprint, public_key, public_key_bin, key_created_at, expires_at, secret_blob, password_wrap, recovery_wrap, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $10)
         ON CONFLICT(user_id) DO UPDATE SET fingerprint = $2, public_key = $3, public_key_bin = $4, key_created_at = $5, expires_at = $6,
            secret_blob = $7, password_wrap = $8, recovery_wrap = $9, password_stale = FALSE, updated_at = $10",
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
    tracing::info!(user = %u.email, fingerprint = %parsed.fingerprint, "OpenPGP key enrolled");
    Ok(Json(json!({"fingerprint": parsed.fingerprint, "expires_at": parsed.expires_at})))
}

#[derive(Deserialize)]
struct PasswordOnly {
    current_password: String,
}

async fn delete_key(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    k: Option<Extension<KeyAuth>>,
    Json(b): Json<PasswordOnly>,
) -> ApiResult<Json<Value>> {
    web_only(&k)?;
    require_password(&st.db, &u, &b.current_password).await?;
    if let Some(r) = key_row(&st.db, &u.id).await? {
        if r.vault_enabled || vault_count(&st.db, &u.mailbox_id).await? > 0 {
            return Err(conflict("Before deleting the key, leave the Vault and decrypt your mail: without it, it couldn't be read."));
        }
    }
    sqlx::query("DELETE FROM user_pgp_keys WHERE user_id = $1").bind(&u.id).execute(&st.db).await?;
    Ok(ok())
}

/// The encrypted private key and its two wrappers (opaque). Web session only.
async fn get_secret(State(st): State<AppState>, CurrentUser(u): CurrentUser, k: Option<Extension<KeyAuth>>) -> ApiResult<Json<Value>> {
    web_only(&k)?;
    let r = sqlx::query("SELECT secret_blob, password_wrap, recovery_wrap, password_stale FROM user_pgp_keys WHERE user_id = $1")
        .bind(&u.id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| not_found("You don't have an encryption key"))?;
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

/// Renew the expiration (same fingerprint): new public key and private key encrypted with the same K.
async fn renew_key(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    k: Option<Extension<KeyAuth>>,
    Json(b): Json<RenewBody>,
) -> ApiResult<Json<Value>> {
    web_only(&k)?;
    let old = key_row(&st.db, &u.id).await?.ok_or_else(|| not_found("You don't have an encryption key"))?;
    let parsed = pgp::parse_public_key(b.public_key.as_bytes()).map_err(bad)?;
    if parsed.fingerprint != old.fingerprint {
        return Err(bad("The renewed key must be the same one (same fingerprint)"));
    }
    if !parsed.has_email(&u.email) {
        return Err(bad(format!("The key must include your address {}", u.email)));
    }
    let secret = check_blob(&b.secret_blob, MAX_SECRET_BYTES).map_err(bad)?;
    sqlx::query("UPDATE user_pgp_keys SET public_key = $1, public_key_bin = $2, expires_at = $3, secret_blob = $4, updated_at = $5 WHERE user_id = $6")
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

/// New recovery phrase (the browser rewraps K with it).
async fn put_recovery(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    k: Option<Extension<KeyAuth>>,
    Json(b): Json<RecoveryBody>,
) -> ApiResult<Json<Value>> {
    web_only(&k)?;
    let rc = check_blob(&b.recovery_wrap, MAX_WRAP_BYTES).map_err(bad)?;
    let n = sqlx::query("UPDATE user_pgp_keys SET recovery_wrap = $1, updated_at = $2 WHERE user_id = $3")
        .bind(&rc)
        .bind(util::now())
        .bind(&u.id)
        .execute(&st.db)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(not_found("You don't have an encryption key"));
    }
    Ok(ok())
}

#[derive(Deserialize)]
struct PasswordWrapBody {
    password_wrap: Value,
    current_password: String,
}

/// After recovering with the phrase (e.g. after an administrator reset the password):
/// K is wrapped again with the current password.
async fn put_password_wrap(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    k: Option<Extension<KeyAuth>>,
    Json(b): Json<PasswordWrapBody>,
) -> ApiResult<Json<Value>> {
    web_only(&k)?;
    require_password(&st.db, &u, &b.current_password).await?;
    let pw = check_blob(&b.password_wrap, MAX_WRAP_BYTES).map_err(bad)?;
    let n = sqlx::query("UPDATE user_pgp_keys SET password_wrap = $1, password_stale = FALSE, updated_at = $2 WHERE user_id = $3")
        .bind(&pw)
        .bind(util::now())
        .bind(&u.id)
        .execute(&st.db)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(not_found("You don't have an encryption key"));
    }
    Ok(ok())
}

#[derive(Deserialize)]
struct OptionsBody {
    publish_wkd: Option<bool>,
    attach_key: Option<bool>,
}

/// Publish to WKD / attach the key (Autocrypt): web session only (also in `apikeys::check`).
async fn put_options(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    k: Option<Extension<KeyAuth>>,
    Json(b): Json<OptionsBody>,
) -> ApiResult<Json<Value>> {
    web_only(&k)?;
    let n = sqlx::query("UPDATE user_pgp_keys SET publish_wkd = COALESCE($1, publish_wkd), attach_key = COALESCE($2, attach_key), updated_at = $3 WHERE user_id = $4")
        .bind(b.publish_wkd)
        .bind(b.attach_key)
        .bind(util::now())
        .bind(&u.id)
        .execute(&st.db)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(not_found("You don't have an encryption key"));
    }
    Ok(ok())
}

// ---------- Turn on / off ----------

async fn enable(State(st): State<AppState>, CurrentUser(u): CurrentUser, k: Option<Extension<KeyAuth>>) -> ApiResult<Json<Value>> {
    web_only(&k)?;
    if !super::policy(&st.db).await.allow_vault {
        return Err(forbidden("Your organization doesn't allow turning on the Vault"));
    }
    let has_recovery: Option<bool> = sqlx::query_scalar("SELECT recovery_wrap IS NOT NULL FROM user_pgp_keys WHERE user_id = $1")
        .bind(&u.id)
        .fetch_optional(&st.db)
        .await?;
    match has_recovery {
        None => return Err(bad("Create your encryption key first")),
        Some(false) => return Err(bad("Save your recovery phrase first: without it you could lose access to your mail")),
        Some(true) => {}
    }
    let mut tx = st.db.begin().await?;
    sqlx::query(
        "UPDATE user_pgp_keys SET vault_enabled = TRUE, vault_since = COALESCE(vault_since, $1), updated_at = $2 WHERE user_id = $3",
    )
    .bind(util::now())
    .bind(util::now())
    .bind(&u.id)
    .execute(&mut *tx)
    .await?;
    // What the AI already inferred from the mail (summaries, priorities, follow-ups) is content too.
    for sql in [
        "DELETE FROM ai_triage WHERE user_id = $1",
        "DELETE FROM ai_followups WHERE user_id = $1",
        "DELETE FROM ai_digests WHERE user_id = $1",
        "DELETE FROM ai_write_cache WHERE user_id = $1",
    ] {
        sqlx::query(sql).bind(&u.id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    tracing::info!(user = %u.email, "Vault turned on");
    Ok(ok())
}

async fn disable(State(st): State<AppState>, CurrentUser(u): CurrentUser, k: Option<Extension<KeyAuth>>) -> ApiResult<Json<Value>> {
    web_only(&k)?;
    sqlx::query("UPDATE user_pgp_keys SET vault_enabled = FALSE, vault_since = NULL, updated_at = $1 WHERE user_id = $2")
        .bind(util::now())
        .bind(&u.id)
        .execute(&st.db)
        .await?;
    tracing::info!(user = %u.email, "Vault turned off: new mail will arrive unencrypted");
    Ok(ok())
}

// ---------- Messages ----------

/// The message MIME as stored: encrypted (Vault) or in clear (to decrypt PGP/MIME in the
/// browser or to migrate it to the Vault).
async fn raw(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(id): Path<String>) -> ApiResult<Response> {
    let row: Option<(String, bool)> = sqlx::query_as("SELECT blob_key, vault FROM messages WHERE id = $1 AND mailbox_id = $2")
        .bind(&id)
        .bind(&u.mailbox_id)
        .fetch_optional(&st.db)
        .await?;
    let (key, vault) = row.ok_or_else(|| not_found("Message not found"))?;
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

/// Next batch of messages to migrate (into or out of the Vault) and how many are left.
async fn migration(State(st): State<AppState>, CurrentUser(u): CurrentUser, Query(p): Query<MigrationParams>) -> ApiResult<Json<Value>> {
    let vault = match p.direction.as_str() {
        "to" => false,
        "from" => true,
        _ => return Err(bad("direction must be to or from")),
    };
    let limit = p.limit.unwrap_or(20).clamp(1, 100);
    let ids: Vec<(String, i64, String, String)> = sqlx::query_as("SELECT id, size, thread_id, folder FROM messages WHERE mailbox_id = $1 AND vault = $2 ORDER BY received_at DESC, seq DESC LIMIT $3")
        .bind(&u.mailbox_id)
        .bind(vault)
        .bind(limit)
        .fetch_all(&st.db)
        .await?;
    let remaining: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE mailbox_id = $1 AND vault = $2")
        .bind(&u.mailbox_id)
        .bind(vault)
        .fetch_one(&st.db)
        .await?;
    Ok(Json(
        json!({"messages": ids.iter().map(|(id, size, thread, folder)| json!({"id": id, "size": size, "thread_id": thread, "folder": folder})).collect::<Vec<_>>(), "remaining": remaining}),
    ))
}

/// After the old mail has been encrypted: checks nothing is left in clear and vacuums `messages` so the
/// dead row versions that still hold the old plaintext are reclaimed sooner.
async fn migration_finish(State(st): State<AppState>, CurrentUser(u): CurrentUser) -> ApiResult<Json<Value>> {
    let remaining: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE mailbox_id = $1 AND vault = FALSE")
        .bind(&u.mailbox_id)
        .fetch_one(&st.db)
        .await?;
    if remaining > 0 {
        return Err(conflict("There's still unencrypted mail"));
    }
    // The search index is a generated column (messages.search_vector): it already follows text_body.
    // Autovacuum would reclaim the old row versions eventually; ask for it now, in the background.
    let db = st.db.clone();
    tokio::spawn(async move {
        if let Err(e) = sqlx::query("VACUUM messages").execute(&db).await {
            tracing::warn!(error = %e, "could not compact the table after migrating to the Vault");
        }
    });
    Ok(ok())
}

#[derive(Deserialize)]
struct EncryptBody {
    /// Base64 of the OpenPGP message with the full MIME.
    data: String,
    /// Base64 of the encrypted envelope.
    meta: String,
}

/// Migration to the Vault: the browser downloaded the MIME in clear, encrypted it with the user's key and
/// uploads the result. The server replaces the content and deletes the plaintext, the index and inferred data.
async fn encrypt_message(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Json(b): Json<EncryptBody>,
) -> ApiResult<Json<Value>> {
    if !super::is_vault_user(&st.db, &u.id).await {
        return Err(bad("Turn on the Vault before moving your mail"));
    }
    let row: Option<(String, String, bool)> =
        sqlx::query_as("SELECT blob_key, thread_id, vault FROM messages WHERE id = $1 AND mailbox_id = $2")
            .bind(&id)
            .bind(&u.mailbox_id)
            .fetch_optional(&st.db)
            .await?;
    let (old_key, thread_id, vault) = row.ok_or_else(|| not_found("Message not found"))?;
    if vault {
        return Ok(Json(json!({"ok": true, "already": true})));
    }
    let data = b64(&b.data, "data")?;
    let meta = b64(&b.meta, "meta")?;
    if !pgp::looks_encrypted(&data) || !pgp::looks_encrypted(&meta) {
        return Err(bad("The content isn't an encrypted OpenPGP message"));
    }
    if meta.len() > MAX_META_BYTES || data.len() > st.cfg.max_message_bytes * 2 + 64 * 1024 {
        return Err(bad("The encrypted message is too large"));
    }
    let new_key = st.ing.blobs.put(&data).await?;
    let now = util::now();
    let mut tx = st.db.begin().await?;
    sqlx::query(
        "UPDATE messages SET vault = TRUE, vault_meta = $1, blob_key = $2, src_blob = COALESCE(src_blob, $3), subject = NULL, snippet = NULL,
            text_body = NULL, html_body = NULL WHERE id = $4",
    )
    .bind(B64.encode(&meta))
    .bind(&new_key)
    .bind(&old_key)
    .bind(&id)
    .execute(&mut *tx)
    .await?;
    // The thread stops having a cleartext subject and snippet once no unencrypted message is left.
    sqlx::query("UPDATE threads SET subject = NULL, snippet = NULL, subject_key = '' WHERE id = $1 AND NOT EXISTS (SELECT 1 FROM messages WHERE thread_id = $1 AND vault = FALSE)")
        .bind(&thread_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE threads SET snippet = NULL WHERE id = $1").bind(&thread_id).execute(&mut *tx).await?;
    for sql in [
        "DELETE FROM ai_triage WHERE message_id = $1",
        "DELETE FROM ai_followups WHERE message_id = $1",
        "DELETE FROM ai_write_cache WHERE ref_id = $1",
    ] {
        sqlx::query(sql).bind(&id).execute(&mut *tx).await?;
    }
    sqlx::query("DELETE FROM ai_write_cache WHERE ref_id = $1").bind(&thread_id).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO changes (mailbox_id, entity, entity_id, op, at) VALUES ($1, 'message', $2, 'updated', $3)")
        .bind(&u.mailbox_id)
        .bind(&id)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO vault_plain_blobs (blob_key, created_at) VALUES ($1, $2) ON CONFLICT DO NOTHING")
        .bind(&old_key)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    super::collect_plain(&st.db, st.ing.blobs.as_ref(), &old_key).await?;
    st.events.mail(&u.mailbox_id);
    Ok(ok())
}

#[derive(Deserialize)]
struct DecryptBody {
    /// Base64 of the cleartext MIME.
    raw: String,
}

/// Leaving the Vault: the browser decrypted the message and uploads it in clear. It becomes normal mail again
/// (subject, snippet, bodies and search index on the server).
async fn decrypt_message(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<String>,
    Json(b): Json<DecryptBody>,
) -> ApiResult<Json<Value>> {
    if super::is_vault_user(&st.db, &u.id).await {
        return Err(bad("Turn off the Vault first: otherwise new mail would keep arriving encrypted"));
    }
    let row: Option<(String, String, bool, i64)> =
        sqlx::query_as("SELECT blob_key, thread_id, vault, received_at FROM messages WHERE id = $1 AND mailbox_id = $2")
            .bind(&id)
            .bind(&u.mailbox_id)
            .fetch_optional(&st.db)
            .await?;
    let (old_key, thread_id, vault, received_at) = row.ok_or_else(|| not_found("Message not found"))?;
    if !vault {
        return Ok(Json(json!({"ok": true, "already": true})));
    }
    let raw = b64(&b.raw, "raw")?;
    if raw.len() > st.cfg.max_message_bytes + 64 * 1024 {
        return Err(bad("The message is too large"));
    }
    let p = ingest::parse_mail(&raw).ok_or_else(|| bad("The decrypted message isn't valid MIME"))?;
    let new_key = st.ing.blobs.put(&raw).await?;
    let now = util::now();
    let mut tx = st.db.begin().await?;
    sqlx::query("UPDATE messages SET vault = FALSE, vault_meta = NULL, blob_key = $1, subject = $2, snippet = $3, text_body = $4, html_body = $5, has_attachments = $6 WHERE id = $7")
        .bind(&new_key)
        .bind(&p.subject)
        .bind(&p.snippet)
        .bind(&p.text_body)
        .bind(&p.html_body)
        .bind(p.has_attachments)
        .bind(&id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE threads SET subject = COALESCE(subject, $2), subject_key = CASE WHEN subject_key = '' THEN $3 ELSE subject_key END,
            snippet = CASE WHEN $4 >= last_message_at THEN $5 ELSE snippet END
         WHERE id = $1",
    )
    .bind(&thread_id)
    .bind(&p.subject)
    .bind(&p.subject_key)
    .bind(received_at)
    .bind(&p.snippet)
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO changes (mailbox_id, entity, entity_id, op, at) VALUES ($1, 'message', $2, 'updated', $3)")
        .bind(&u.mailbox_id)
        .bind(&id)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    // Nobody uses the ciphertext anymore.
    let used: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM messages WHERE blob_key = $1)").bind(&old_key).fetch_one(&st.db).await?;
    if !used {
        st.ing.blobs.delete(&old_key).await?;
    }
    st.events.mail(&u.mailbox_id);
    Ok(ok())
}

// ---------- End-to-end encrypted sending ----------

#[derive(Deserialize)]
struct SendBody {
    /// Base64 of the outgoing MIME (PGP/MIME: the content is already encrypted for the recipients).
    raw: String,
    #[serde(default)]
    bcc: Vec<String>,
    /// Base64 of the Sent copy: the cleartext MIME encrypted with the user's own key.
    sent_copy: String,
    /// Base64 of the copy's encrypted envelope.
    sent_meta: String,
    reply_to_message_id: Option<String>,
}

/// Sends a MIME built and encrypted in the browser. The server only sees the routing
/// headers; the Sent copy arrives already encrypted with the sender's key.
async fn send_raw(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<SendBody>) -> ApiResult<Json<Value>> {
    if !super::policy(&st.db).await.allow_pgp {
        return Err(forbidden("Your organization doesn't allow OpenPGP encryption"));
    }
    let raw = b64(&b.raw, "raw")?;
    let sent = b64(&b.sent_copy, "sent_copy")?;
    let meta = b64(&b.sent_meta, "sent_meta")?;
    if raw.len() > st.cfg.max_message_bytes {
        return Err(bad("The message is too large"));
    }
    if !pgp::looks_encrypted(&sent) || !pgp::looks_encrypted(&meta) || meta.len() > MAX_META_BYTES {
        return Err(bad("The Sent copy must be encrypted"));
    }
    let head = mail_parser::MessageParser::default().parse_headers(&raw).ok_or_else(|| bad("Invalid MIME"))?;
    if head.header_raw("Bcc").is_some() {
        return Err(bad("Bcc goes only in the envelope, never in the headers"));
    }
    if head.message_id().is_none() {
        return Err(bad("The Message-ID header is missing"));
    }
    let p = ingest::parse_mail(&raw).ok_or_else(|| bad("Invalid MIME"))?;
    let from = crate::send::resolve_from(&st.db, &u, Some(&p.from_addr)).await.map_err(|e| bad(e.to_string()))?;
    let raw = super::with_autocrypt(&st.db, &u, &from, raw).await;
    let rcpts: Vec<String> =
        p.to.iter().chain(&p.cc).cloned().chain(b.bcc.iter().map(|a| util::normalize_address(a))).filter(|a| !a.is_empty()).collect();
    if rcpts.is_empty() {
        return Err(bad("Add at least one recipient"));
    }
    if rcpts.len() > 100 {
        return Err(bad("Too many recipients (at most 100)"));
    }
    let parent: Option<String> = match &b.reply_to_message_id {
        Some(id) => Some(
            sqlx::query_scalar("SELECT thread_id FROM messages WHERE id = $1 AND mailbox_id = $2")
                .bind(id)
                .bind(&u.mailbox_id)
                .fetch_optional(&st.db)
                .await?
                .ok_or_else(|| bad("The message you're replying to doesn't exist"))?,
        ),
        None => None,
    };
    let dir = Directory::new(st.db.clone());
    let mut local: Vec<InboundRecipient> = Vec::new();
    let mut external: Vec<String> = Vec::new();
    for a in &rcpts {
        if !util::valid_address(a) {
            return Err(bad(format!("Invalid address: {a}")));
        }
        match dir.check_recipient(a).await? {
            RcptCheck::Accept(mbs) => {
                for mailbox_id in mbs {
                    if !local.iter().any(|r| r.mailbox_id == mailbox_id) {
                        local.push(InboundRecipient { address: a.clone(), mailbox_id });
                    }
                }
            }
            RcptCheck::UnknownUser => return Err(bad(format!("The address {a} doesn't exist in the organization"))),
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
    let (message_id, thread_id) =
        super::store_sealed(&st.ing, &job, &u.mailbox_id, &p, &verdict, &opts, Sealed { data: sent, meta: B64.encode(&meta) })
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
    let others: Vec<InboundRecipient> = local.into_iter().filter(|r| r.mailbox_id != u.mailbox_id).collect();
    if !others.is_empty() {
        st.queue.enqueue(INBOUND_JOB, &InboundJob { recipients: others, ..job }).await?;
    }
    if !external.is_empty() {
        st.queue
            .enqueue(OUTBOUND_JOB, &OutboundJob { blob_key: blob_key.clone(), from: from.clone(), recipients: external.clone() })
            .await?;
    }
    // If nothing is pending (only the own copy), the MIME is deleted right away.
    super::collect_plain(&st.db, st.ing.blobs.as_ref(), &blob_key).await?;
    tracing::info!(user = %u.email, external = external.len(), "end-to-end encrypted mail sent");
    Ok(Json(json!({"message_id": message_id, "thread_id": thread_id, "external": external.len()})))
}

// ---------- Contact keys ----------

pub async fn upsert_contact(
    db: &Db,
    user_id: &str,
    email: &str,
    k: &pgp::ParsedKey,
    source: &str,
    verified: bool,
) -> Result<(), sqlx::Error> {
    let now = util::now();
    // A key set by hand or verified isn't changed by something discovered automatically (WKD, Autocrypt).
    let sql = if source == "manual" {
        "INSERT INTO pgp_contact_keys (user_id, email, fingerprint, public_key, source, verified, expires_at, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $8)
         ON CONFLICT(user_id, email) DO UPDATE SET fingerprint = $3, public_key = $4, source = $5,
            verified = CASE WHEN pgp_contact_keys.fingerprint = $3 THEN GREATEST(pgp_contact_keys.verified, $6) ELSE $6 END, expires_at = $7, updated_at = $8"
    } else {
        "INSERT INTO pgp_contact_keys (user_id, email, fingerprint, public_key, source, verified, expires_at, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $8)
         ON CONFLICT(user_id, email) DO UPDATE SET fingerprint = $3, public_key = $4, source = $5, verified = FALSE, expires_at = $7, updated_at = $8
         WHERE pgp_contact_keys.source NOT IN ('manual') AND (pgp_contact_keys.verified = FALSE OR pgp_contact_keys.fingerprint = $3)"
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
    let rows = sqlx::query("SELECT email, fingerprint, public_key, source, verified, expires_at, updated_at FROM pgp_contact_keys WHERE user_id = $1 ORDER BY email")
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

/// Manually import a contact's key (armored; not binary in base64).
async fn put_contact(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<ContactBody>) -> ApiResult<Json<Value>> {
    if !super::policy(&st.db).await.allow_pgp {
        return Err(forbidden("Your organization doesn't allow OpenPGP encryption"));
    }
    let email = util::normalize_address(&b.email);
    if !util::valid_address(&email) {
        return Err(bad("Invalid address"));
    }
    let k = pgp::parse_public_key(b.public_key.as_bytes()).map_err(bad)?;
    if !k.has_email(&email) {
        return Err(bad(format!("The key doesn't include the address {email} (it includes: {})", k.emails.join(", "))));
    }
    upsert_contact(&st.db, &u.id, &email, &k, "manual", b.verified).await?;
    Ok(Json(json!({"email": email, "fingerprint": k.fingerprint, "expires_at": k.expires_at})))
}

#[derive(Deserialize)]
struct ContactPatch {
    verified: bool,
    /// The fingerprint the user checked: it must match the stored one.
    fingerprint: Option<String>,
}

async fn patch_contact(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(email): Path<String>,
    Json(b): Json<ContactPatch>,
) -> ApiResult<Json<Value>> {
    let email = util::normalize_address(&email);
    let fpr: Option<String> = sqlx::query_scalar("SELECT fingerprint FROM pgp_contact_keys WHERE user_id = $1 AND email = $2")
        .bind(&u.id)
        .bind(&email)
        .fetch_optional(&st.db)
        .await?;
    let fpr = fpr.ok_or_else(|| not_found("There's no stored key for that address"))?;
    if let Some(f) = &b.fingerprint {
        let clean: String = f.chars().filter(|c| c.is_ascii_hexdigit()).collect::<String>().to_ascii_uppercase();
        if clean != fpr {
            return Err(bad("The fingerprint doesn't match the stored key's"));
        }
    }
    sqlx::query("UPDATE pgp_contact_keys SET verified = $1, updated_at = $2 WHERE user_id = $3 AND email = $4")
        .bind(b.verified)
        .bind(util::now())
        .bind(&u.id)
        .bind(&email)
        .execute(&st.db)
        .await?;
    Ok(ok())
}

async fn delete_contact(State(st): State<AppState>, CurrentUser(u): CurrentUser, Path(email): Path<String>) -> ApiResult<Json<Value>> {
    sqlx::query("DELETE FROM pgp_contact_keys WHERE user_id = $1 AND email = $2")
        .bind(&u.id)
        .bind(util::normalize_address(&email))
        .execute(&st.db)
        .await?;
    Ok(ok())
}

#[derive(Deserialize)]
struct LookupBody {
    emails: Vec<String>,
    /// Also look up WKD on outside domains (the server does the query).
    #[serde(default)]
    wkd: bool,
}

/// Known keys for each address: organization users, saved contacts and, if requested,
/// WKD of external domains (what's found is saved as a "wkd" contact, unverified).
async fn lookup(State(st): State<AppState>, CurrentUser(u): CurrentUser, Json(b): Json<LookupBody>) -> ApiResult<Json<Value>> {
    if b.emails.len() > 100 {
        return Err(bad("Too many addresses"));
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
        // 1. Saved contact (respects verification and keys set by hand).
        let saved = sqlx::query(
            "SELECT fingerprint, public_key, source, verified, expires_at FROM pgp_contact_keys WHERE user_id = $1 AND email = $2",
        )
        .bind(&u.id)
        .bind(&email)
        .fetch_optional(&st.db)
        .await?;
        if let Some(r) = saved {
            out.insert(email, json!({"fingerprint": r.get::<String, _>("fingerprint"), "public_key": r.get::<String, _>("public_key"), "source": r.get::<String, _>("source"), "verified": r.get::<bool, _>("verified"), "expires_at": r.get::<Option<i64>, _>("expires_at")}));
            continue;
        }
        // 2. Organization user with a key.
        let org = sqlx::query("SELECT k.fingerprint, k.public_key, k.expires_at FROM user_pgp_keys k JOIN users us ON us.id = k.user_id WHERE lower(us.email) = $1 AND us.disabled = FALSE")
            .bind(&email)
            .fetch_optional(&st.db)
            .await?;
        if let Some(r) = org {
            out.insert(email, json!({"fingerprint": r.get::<String, _>("fingerprint"), "public_key": r.get::<String, _>("public_key"), "source": "org", "verified": false, "expires_at": r.get::<Option<i64>, _>("expires_at")}));
            continue;
        }
        // 3. WKD outside the organization.
        if b.wkd && matches!(dir.check_recipient(&email).await?, RcptCheck::RelayDenied) {
            if let Some(k) = wkd::fetch_external(&st.db, &email).await {
                upsert_contact(&st.db, &u.id, &email, &k, "wkd", false).await?;
                out.insert(email, json!({"fingerprint": k.fingerprint, "public_key": k.armored, "source": "wkd", "verified": false, "expires_at": k.expires_at}));
            }
        }
    }
    Ok(Json(json!({"keys": out})))
}

// ---------- Admin ----------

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
    // WKD DNS records per domain: `openpgpkey.<domain>` pointing to the RustMail web app.
    let web_host = reqwest::Url::parse(&st.cfg.base_url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_else(|| host_of(None, &headers));
    let domains: Vec<String> = sqlx::query_scalar("SELECT name FROM domains ORDER BY name").fetch_all(&st.db).await?;
    let dns: Vec<Value> = domains
        .iter()
        .map(|d| {
            json!({
                "domain": d,
                "records": [{"type": "CNAME", "name": format!("openpgpkey.{d}"), "value": format!("{web_host}."), "note": "Advanced WKD method. The web app's TLS certificate must also cover this name."}],
                "check_url": format!("https://openpgpkey.{d}/.well-known/openpgpkey/{d}/policy"),
            })
        })
        .collect();
    Ok(Json(json!({"policy": policy, "users": users, "dns": dns})))
}

/// Partial policy change: whatever isn't sent is kept.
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
    tracing::info!(admin = %me.email, allow_vault = p.allow_vault, allow_pgp = p.allow_pgp, "Vault and PGP policy changed");
    Ok(Json(json!({"policy": p})))
}
