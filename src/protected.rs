//! Correo protegido con contraseña para destinatarios externos y caducidad de mensajes.
//!
//! ## Esquema criptográfico (todo en el navegador)
//!
//! El cifrado y el descifrado ocurren en el navegador con WebCrypto (`web/src/mail/protected/crypto.ts`);
//! el servidor nunca ve la contraseña, ni la clave, ni el texto de la copia protegida:
//!
//! 1. `ikm = PBKDF2-HMAC-SHA256(contraseña, sal aleatoria de 16 bytes, ≥ 600 000 iteraciones, 32 bytes)`.
//! 2. `clave_cifrado = HKDF-SHA256(ikm, info = "orbita-protegido-cifrado-v1")` → AES-256-GCM.
//! 3. `clave_acceso = HKDF-SHA256(ikm, info = "orbita-protegido-acceso-v1")` (32 bytes).
//! 4. El contenido (asunto, cuerpo y adjuntos en JSON) se cifra con AES-256-GCM y un IV aleatorio de 12 bytes.
//! 5. Se guarda `verificador = hex(SHA-256(clave_acceso))`. Para abrir el mensaje, la página pública manda
//!    `clave_acceso`; si su SHA-256 coincide, el servidor entrega el cifrado. Así cada intento pasa por el
//!    servidor, que limita los fallos por enlace y por IP; sin el cifrado no hay ataque sin conexión, y con una
//!    copia de la BD cada prueba sigue costando 600 000 iteraciones de PBKDF2.
//!
//! Se eligió AES-GCM + PBKDF2 (y no XChaCha20-Poly1305 + Argon2id) porque WebCrypto no ofrece XChaCha ni
//! Argon2 y así cifrado y descifrado ocurren los dos en el navegador con el mismo esquema.
//!
//! La copia de Enviados y las copias para destinatarios de la organización son correo normal de RustMail:
//! la protección solo cambia lo que reciben los destinatarios externos (un aviso con el enlace `/p/{token}`).

use crate::{
    db::Db,
    directory::{Directory, RcptCheck},
    ingest::Ingestor,
    queue::Queue,
    send::{self, SendError, SendRequest, SendResult, SentInfo, OUTBOUND_JOB},
    smtp::{InboundJob, InboundRecipient, INBOUND_JOB},
    users::User,
    util,
};
use base64::{engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD}, Engine};
use lettre::message::{Mailbox, MultiPart};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::time::Duration;
use tokio::sync::watch;

pub const MIN_ITERATIONS: i64 = 600_000;
const MAX_ITERATIONS: i64 = 10_000_000;
pub const LINK_MIN: i64 = 3600;
pub const LINK_MAX: i64 = 28 * 86400;
pub const LINK_DEFAULT: i64 = 7 * 86400;
/// «Caduca en…»: de 5 minutos a un año.
pub const EXPIRY_MIN: i64 = 300;
pub const EXPIRY_MAX: i64 = 366 * 86400;
/// Cada 5 fallos seguidos en un enlace, 15 minutos de bloqueo; a los 20 fallos, bloqueo definitivo.
pub const LOCK_EVERY: i64 = 5;
pub const LOCK_SECONDS: i64 = 15 * 60;
pub const HARD_LIMIT: i64 = 20;
/// Por IP: 30 fallos en una hora (sumando todos los enlaces).
pub const IP_LIMIT: i64 = 30;
pub const IP_WINDOW: i64 = 3600;
pub const MAX_REPLIES_PER_LINK: i64 = 20;
pub const MAX_REPLY_BYTES: usize = 1024 * 1024;
const MAX_HINT: usize = 200;
pub const TOMBSTONE: &str = "Este mensaje ha caducado.";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    NotFound(String),
    /// Caducado o revocado (`expired` | `revoked`).
    #[error("El mensaje ya no está disponible")]
    Gone(String),
    #[error("Demasiados intentos fallidos")]
    Locked { until: Option<i64> },
    #[error("Demasiados intentos desde tu conexión")]
    IpLimited,
    #[error("Contraseña incorrecta")]
    WrongPassword { remaining: i64 },
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

impl From<sqlx::Error> for Error {
    fn from(e: sqlx::Error) -> Self {
        Error::Internal(e.into())
    }
}

fn invalid(m: impl Into<String>) -> Error {
    Error::Invalid(m.into())
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

/// Comparación en tiempo constante (misma longitud).
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn b64(s: &str, what: &str) -> Result<Vec<u8>, Error> {
    STANDARD.decode(s.trim()).map_err(|_| invalid(format!("«{what}» no es base64 válido")))
}

// ---------- Opciones del borrador ----------

#[derive(Debug, Deserialize)]
pub struct ProtectionInput {
    pub salt: String,
    pub iterations: i64,
    pub iv: String,
    /// `hex(SHA-256(clave_acceso))`.
    pub verifier: String,
    #[serde(default)]
    pub hint: Option<String>,
    /// Segundos de vida del enlace (1 h – 28 días; por defecto 7 días).
    #[serde(default)]
    pub expires_in: Option<i64>,
    /// Contenido cifrado en base64.
    pub ciphertext: String,
}

#[derive(Debug, Deserialize, Default)]
pub struct DraftSecurityInput {
    /// Caducidad de todas las copias dentro de RustMail (segundos) o `null`.
    #[serde(default)]
    pub expires_in: Option<i64>,
    /// Copia protegida para los destinatarios externos o `null`.
    #[serde(default)]
    pub protection: Option<ProtectionInput>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct DraftSecurity {
    pub draft_id: String,
    pub user_id: String,
    pub expires_in: Option<i64>,
    pub protected: bool,
    pub salt: Option<String>,
    pub iterations: Option<i64>,
    pub iv: Option<String>,
    pub verifier: Option<String>,
    pub hint: Option<String>,
    pub link_expires_in: Option<i64>,
    pub blob_key: Option<String>,
    pub size: Option<i64>,
    pub link_base: String,
}

const DS_COLUMNS: &str = "draft_id, user_id, expires_in, protected, salt, iterations, iv, verifier, hint, link_expires_in, blob_key, size, link_base";

pub async fn load_draft_security(db: &Db, user_id: &str, draft_id: &str) -> anyhow::Result<Option<DraftSecurity>> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {DS_COLUMNS} FROM draft_security WHERE draft_id = ? AND user_id = ?")))
        .bind(draft_id)
        .bind(user_id)
        .fetch_optional(db)
        .await?)
}

/// Destinatarios externos de una lista (los que recibirían el aviso del mensaje protegido).
pub async fn external_recipients(db: &Db, addrs: &[String]) -> anyhow::Result<Vec<String>> {
    let dir = Directory::new(db.clone());
    let mut out = Vec::new();
    for a in addrs {
        let a = util::normalize_address(a);
        if a.is_empty() || !util::valid_address(&a) || out.contains(&a) {
            continue;
        }
        if dir.check_recipient(&a).await? == RcptCheck::RelayDenied {
            out.push(a);
        }
    }
    Ok(out)
}

fn draft_security_json(s: Option<&DraftSecurity>, external: &[String]) -> Value {
    json!({
        "expires_in": s.and_then(|s| s.expires_in),
        "protected": s.is_some_and(|s| s.protected),
        "hint": s.and_then(|s| s.hint.clone()),
        "link_expires_in": s.and_then(|s| s.link_expires_in),
        "external": external,
    })
}

async fn draft_recipients(db: &Db, user_id: &str, draft_id: &str) -> Result<Vec<String>, Error> {
    let row: Option<(String, String, String, String)> = sqlx::query_as("SELECT to_addrs, cc_addrs, bcc_addrs, status FROM drafts WHERE id = ? AND user_id = ?")
        .bind(draft_id)
        .bind(user_id)
        .fetch_optional(db)
        .await?;
    let (to, cc, bcc, status) = row.ok_or_else(|| Error::NotFound("Borrador no encontrado".into()))?;
    if status != "draft" {
        return Err(invalid("Este mensaje ya está en camino. Cancela el envío para cambiar sus opciones."));
    }
    let mut all = crate::compose::json_list(&to);
    all.extend(crate::compose::json_list(&cc));
    all.extend(crate::compose::json_list(&bcc));
    Ok(all)
}

/// Estado de las opciones de un borrador (y quién recibiría el aviso protegido).
pub async fn get_draft_security(db: &Db, user: &User, draft_id: &str) -> Result<Value, Error> {
    let rcpts = match draft_recipients(db, &user.id, draft_id).await {
        Ok(r) => r,
        Err(Error::Invalid(_)) => Vec::new(),
        Err(e) => return Err(e),
    };
    let s = load_draft_security(db, &user.id, draft_id).await?;
    Ok(draft_security_json(s.as_ref(), &external_recipients(db, &rcpts).await?))
}

/// Guarda (o quita) las opciones de seguridad de un borrador. La copia cifrada llega ya cifrada del navegador.
pub async fn save_draft_security(ing: &Ingestor, user: &User, draft_id: &str, input: DraftSecurityInput, link_base: &str, max_bytes: usize) -> Result<Value, Error> {
    let db = &ing.db;
    let rcpts = draft_recipients(db, &user.id, draft_id).await?;
    if let Some(e) = input.expires_in {
        if !(EXPIRY_MIN..=EXPIRY_MAX).contains(&e) {
            return Err(invalid("La caducidad debe estar entre 5 minutos y un año"));
        }
    }
    let old = load_draft_security(db, &user.id, draft_id).await?;
    let mut new_blob: Option<(String, i64)> = None;
    let mut fields: Option<(String, i64, String, String, Option<String>, i64)> = None;
    if let Some(p) = &input.protection {
        let salt = b64(&p.salt, "salt")?;
        if !(16..=64).contains(&salt.len()) {
            return Err(invalid("La sal debe tener entre 16 y 64 bytes"));
        }
        if !(MIN_ITERATIONS..=MAX_ITERATIONS).contains(&p.iterations) {
            return Err(invalid(format!("Las iteraciones de PBKDF2 deben estar entre {MIN_ITERATIONS} y {MAX_ITERATIONS}")));
        }
        if b64(&p.iv, "iv")?.len() != 12 {
            return Err(invalid("El IV de AES-GCM debe tener 12 bytes"));
        }
        let verifier = p.verifier.trim().to_ascii_lowercase();
        if verifier.len() != 64 || !verifier.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(invalid("Verificador inválido"));
        }
        let link = p.expires_in.unwrap_or(LINK_DEFAULT);
        if !(LINK_MIN..=LINK_MAX).contains(&link) {
            return Err(invalid("El enlace protegido debe caducar entre 1 hora y 28 días"));
        }
        let hint = p.hint.as_deref().map(|h| util::truncate_chars(h.trim(), MAX_HINT)).filter(|h| !h.is_empty());
        let ct = b64(&p.ciphertext, "ciphertext")?;
        // Cuerpo + adjuntos en base64 dentro del JSON cifrado: hasta ~4/3 del tamaño máximo de un mensaje.
        if ct.len() > max_bytes / 3 * 4 + 1024 * 1024 {
            return Err(invalid("La copia protegida es demasiado grande. Quita algún adjunto."));
        }
        if ct.len() < 17 {
            return Err(invalid("Contenido cifrado inválido"));
        }
        let key = ing.blobs.put(&ct).await?;
        new_blob = Some((key, ct.len() as i64));
        fields = Some((p.salt.trim().to_string(), p.iterations, p.iv.trim().to_string(), verifier, hint, link));
    }
    if input.expires_in.is_none() && fields.is_none() {
        sqlx::query("DELETE FROM draft_security WHERE draft_id = ? AND user_id = ?").bind(draft_id).bind(&user.id).execute(db).await?;
    } else {
        let (salt, iterations, iv, verifier, hint, link) = match fields {
            Some((a, b, c, d, e, f)) => (Some(a), Some(b), Some(c), Some(d), e, Some(f)),
            None => (None, None, None, None, None, None),
        };
        sqlx::query(
            "INSERT INTO draft_security (draft_id, user_id, expires_in, protected, salt, iterations, iv, verifier, hint, link_expires_in, blob_key, size, link_base, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(draft_id) DO UPDATE SET expires_in = excluded.expires_in, protected = excluded.protected, salt = excluded.salt,
                iterations = excluded.iterations, iv = excluded.iv, verifier = excluded.verifier, hint = excluded.hint,
                link_expires_in = excluded.link_expires_in, blob_key = excluded.blob_key, size = excluded.size,
                link_base = excluded.link_base, updated_at = excluded.updated_at",
        )
        .bind(draft_id)
        .bind(&user.id)
        .bind(input.expires_in)
        .bind(new_blob.is_some())
        .bind(salt)
        .bind(iterations)
        .bind(iv)
        .bind(verifier)
        .bind(hint)
        .bind(link)
        .bind(new_blob.as_ref().map(|b| b.0.clone()))
        .bind(new_blob.as_ref().map(|b| b.1))
        .bind(link_base.trim_end_matches('/'))
        .bind(util::now())
        .execute(db)
        .await?;
    }
    if let Some(k) = old.and_then(|o| o.blob_key) {
        let _ = ing.blobs.delete(&k).await;
    }
    let s = load_draft_security(db, &user.id, draft_id).await?;
    Ok(draft_security_json(s.as_ref(), &external_recipients(db, &rcpts).await?))
}

// ---------- Envío ----------

/// Envía un borrador aplicando sus opciones de seguridad (si las tiene). Lo llama `compose::send_draft_now`.
pub async fn send_draft(ing: &Ingestor, queue: &Queue, user: &User, draft_id: &str, req: SendRequest) -> Result<SendResult, SendError> {
    let Some(sec) = load_draft_security(&ing.db, &user.id, draft_id).await? else {
        return send::send_message(ing, queue, user, req).await;
    };
    let hold = sec.protected && sec.blob_key.is_some();
    let info = send::send_message_ext(ing, queue, user, req, hold).await?;
    // El mensaje ya ha salido: un fallo aquí no debe provocar un segundo envío al reintentar.
    if let Err(e) = after_send(ing, queue, user, &sec, &info).await {
        tracing::error!(error = %e, draft = draft_id, "no se pudieron aplicar las opciones de seguridad del envío");
    }
    Ok(info.result)
}

async fn after_send(ing: &Ingestor, queue: &Queue, user: &User, sec: &DraftSecurity, info: &SentInfo) -> anyhow::Result<()> {
    let db = &ing.db;
    let now = util::now();
    if let Some(secs) = sec.expires_in {
        sqlx::query("INSERT INTO message_expiry (blob_key, user_id, expires_at) VALUES (?, ?, ?) ON CONFLICT(blob_key) DO NOTHING")
            .bind(&info.blob_key)
            .bind(&user.id)
            .bind(now + secs)
            .execute(db)
            .await?;
        // Los adjuntos subidos ya van dentro del MIME: sus copias sueltas se borran para que no sobrevivan
        // a la caducidad (salvo que otro borrador los use).
        let ids: Option<String> = sqlx::query_scalar("SELECT attachments FROM drafts WHERE id = ? AND user_id = ?").bind(&sec.draft_id).bind(&user.id).fetch_optional(db).await?;
        for up in crate::compose::json_list(ids.as_deref().unwrap_or("[]")) {
            let shared: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM drafts WHERE id != ? AND user_id = ? AND attachments LIKE ?)")
                .bind(&sec.draft_id)
                .bind(&user.id)
                .bind(format!("%\"{up}\"%"))
                .fetch_one(db)
                .await?;
            let key: Option<String> = sqlx::query_scalar("SELECT blob_key FROM compose_uploads WHERE id = ? AND user_id = ?").bind(&up).bind(&user.id).fetch_optional(db).await?;
            if let (false, Some(k)) = (shared, key) {
                ing.blobs.delete(&k).await?;
            }
        }
    }
    let mut keep_blob = false;
    if sec.protected && !info.held_external.is_empty() {
        create_protected(ing, queue, user, sec, info).await?;
        keep_blob = true;
    }
    sqlx::query("DELETE FROM draft_security WHERE draft_id = ?").bind(&sec.draft_id).execute(db).await?;
    if !keep_blob {
        if let Some(k) = &sec.blob_key {
            ing.blobs.delete(k).await?;
        }
    }
    Ok(())
}

fn new_token() -> String {
    let bytes: [u8; 32] = rand::random();
    URL_SAFE_NO_PAD.encode(bytes)
}

fn valid_token(t: &str) -> bool {
    t.len() == 43 && t.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

fn date_utc(t: i64) -> String {
    chrono::DateTime::from_timestamp(t, 0).map(|d| d.format("%d/%m/%Y %H:%M UTC").to_string()).unwrap_or_default()
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

async fn create_protected(ing: &Ingestor, queue: &Queue, user: &User, sec: &DraftSecurity, info: &SentInfo) -> anyhow::Result<()> {
    let db = &ing.db;
    let now = util::now();
    let id = util::new_id("pm");
    let rfc_id: Option<String> = sqlx::query_scalar("SELECT message_id FROM messages WHERE id = ?").bind(&info.result.message_id).fetch_optional(db).await?.flatten();
    let from_name = if crate::hidden_alias::is_hidden(db, &info.from_addr).await? { None } else { Some(user.name.clone()) };
    // Si el mensaje caduca antes que el enlace, el enlace caduca con él (también para los externos).
    let link = sec.link_expires_in.unwrap_or(LINK_DEFAULT);
    let expires_at = now + sec.expires_in.map_or(link, |e| e.min(link));
    let (Some(salt), Some(iterations), Some(iv), Some(verifier), Some(blob)) = (&sec.salt, sec.iterations, &sec.iv, &sec.verifier, &sec.blob_key) else {
        anyhow::bail!("opciones de protección incompletas");
    };
    sqlx::query(
        "INSERT INTO protected_messages (id, user_id, sent_message_id, rfc_message_id, from_addr, from_name, salt, iterations, iv, verifier, hint, blob_key, size, expires_at, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(&user.id)
    .bind(&info.result.message_id)
    .bind(&rfc_id)
    .bind(&info.from_addr)
    .bind(&from_name)
    .bind(salt)
    .bind(iterations)
    .bind(iv)
    .bind(verifier)
    .bind(&sec.hint)
    .bind(blob)
    .bind(sec.size.unwrap_or(0))
    .bind(expires_at)
    .bind(now)
    .execute(db)
    .await?;
    let display = from_name.clone().unwrap_or_else(|| info.from_addr.clone());
    let base = if sec.link_base.is_empty() { "http://localhost".to_string() } else { sec.link_base.clone() };
    for rcpt in &info.held_external {
        let token = new_token();
        sqlx::query("INSERT INTO protected_recipients (id, protected_id, token_hash, address, created_at) VALUES (?, ?, ?, ?, ?)")
            .bind(util::new_id("pr"))
            .bind(&id)
            .bind(sha256_hex(token.as_bytes()))
            .bind(rcpt)
            .bind(now)
            .execute(db)
            .await?;
        let link = format!("{base}/p/{token}");
        let raw = notice_mime(&display, from_name.as_deref(), &info.from_addr, rcpt, &link, sec.hint.as_deref(), expires_at)?;
        let key = ing.blobs.put(&raw).await?;
        queue.enqueue(OUTBOUND_JOB, &send::OutboundJob { blob_key: key, from: info.from_addr.clone(), recipients: vec![rcpt.clone()] }).await?;
    }
    tracing::info!(protected = id, rcpts = info.held_external.len(), "mensaje protegido enviado");
    Ok(())
}

/// Aviso para un destinatario externo: quién, el enlace, la pista y la caducidad. Nunca el contenido ni el asunto.
fn notice_mime(display: &str, from_name: Option<&str>, from_addr: &str, rcpt: &str, link: &str, hint: Option<&str>, expires_at: i64) -> anyhow::Result<Vec<u8>> {
    let domain = util::domain_of(from_addr).unwrap_or_else(|| "localhost".into());
    let who = if from_name.is_some() { format!("{display} <{from_addr}>") } else { from_addr.to_string() };
    let mut text = format!("{who} te ha enviado un mensaje protegido con contraseña a través de RustMail.\n\nÁbrelo aquí: {link}\n");
    let mut html = format!(
        "<p><strong>{}</strong> te ha enviado un mensaje protegido con contraseña a través de RustMail.</p>\
         <p><a href=\"{}\">Abrir el mensaje protegido</a></p>",
        esc(&who),
        esc(link)
    );
    if let Some(h) = hint {
        text.push_str(&format!("Pista para la contraseña: {h}\n"));
        html.push_str(&format!("<p>Pista para la contraseña: {}</p>", esc(h)));
    }
    let until = date_utc(expires_at);
    text.push_str(&format!(
        "El enlace caduca el {until}.\n\nSi no conoces la contraseña, pídesela a {display} por otro medio. Este aviso no contiene el mensaje.\n"
    ));
    html.push_str(&format!(
        "<p>El enlace caduca el {}.</p><p style=\"color:#555\">Si no conoces la contraseña, pídesela a {} por otro medio. Este aviso no contiene el mensaje.</p>",
        esc(&until),
        esc(display)
    ));
    let msg = lettre::Message::builder()
        .from(Mailbox::new(from_name.map(util::header_safe).filter(|n| !n.trim().is_empty()), from_addr.parse()?))
        .to(rcpt.parse()?)
        .subject(util::header_safe(&format!("{display} te ha enviado un mensaje protegido")))
        .message_id(Some(format!("<{}@{}>", util::new_id("m"), domain)))
        .multipart(MultiPart::alternative_plain_html(text, html))?;
    Ok(msg.formatted())
}

// ---------- Página pública /p/{token} ----------

struct Link {
    recipient_id: String,
    address: String,
    failures: i64,
    total_failures: i64,
    locked_until: Option<i64>,
    protected_id: String,
    user_id: String,
    from_addr: String,
    from_name: Option<String>,
    salt: String,
    iterations: i64,
    iv: String,
    verifier: String,
    hint: Option<String>,
    blob_key: Option<String>,
    status: String,
    expires_at: i64,
    rfc_message_id: Option<String>,
}

async fn load_link(db: &Db, token: &str) -> Result<Link, Error> {
    if !valid_token(token) {
        return Err(Error::NotFound("Este enlace no existe".into()));
    }
    let r = sqlx::query(
        "SELECT r.id AS rid, r.address, r.failures, r.total_failures, r.locked_until, p.id AS pid, p.user_id, p.from_addr, p.from_name,
                p.salt, p.iterations, p.iv, p.verifier, p.hint, p.blob_key, p.status, p.expires_at, p.rfc_message_id
         FROM protected_recipients r JOIN protected_messages p ON p.id = r.protected_id WHERE r.token_hash = ?",
    )
    .bind(sha256_hex(token.as_bytes()))
    .fetch_optional(db)
    .await?
    .ok_or_else(|| Error::NotFound("Este enlace no existe".into()))?;
    use sqlx::Row;
    Ok(Link {
        recipient_id: r.get("rid"),
        address: r.get("address"),
        failures: r.get("failures"),
        total_failures: r.get("total_failures"),
        locked_until: r.get("locked_until"),
        protected_id: r.get("pid"),
        user_id: r.get("user_id"),
        from_addr: r.get("from_addr"),
        from_name: r.get("from_name"),
        salt: r.get("salt"),
        iterations: r.get("iterations"),
        iv: r.get("iv"),
        verifier: r.get("verifier"),
        hint: r.get("hint"),
        blob_key: r.get("blob_key"),
        status: r.get("status"),
        expires_at: r.get("expires_at"),
        rfc_message_id: r.get("rfc_message_id"),
    })
}

/// Estado efectivo: un mensaje vencido que el barrido aún no ha tocado se borra aquí mismo.
async fn effective_status(ing: &Ingestor, l: &Link) -> anyhow::Result<String> {
    if l.status == "active" && l.expires_at <= util::now() {
        purge(ing, &l.protected_id, "expired").await?;
        return Ok("expired".into());
    }
    Ok(l.status.clone())
}

fn lock_state(l: &Link, now: i64) -> Option<Option<i64>> {
    if l.total_failures >= HARD_LIMIT {
        return Some(None);
    }
    match l.locked_until {
        Some(t) if t > now => Some(Some(t)),
        _ => None,
    }
}

/// `GET /api/protected/{token}`: lo necesario para pedir la contraseña (nunca el contenido).
pub async fn public_meta(ing: &Ingestor, token: &str) -> Result<Value, Error> {
    let l = load_link(&ing.db, token).await?;
    let status = effective_status(ing, &l).await?;
    let sender = json!({"name": l.from_name, "email": l.from_addr});
    if status != "active" {
        return Ok(json!({"status": status, "sender": sender}));
    }
    let locked = lock_state(&l, util::now());
    Ok(json!({
        "status": if locked.is_some() { "locked" } else { "active" },
        "locked_until": locked.flatten(),
        "sender": sender,
        "recipient": l.address,
        "hint": l.hint,
        "expires_at": l.expires_at,
        "salt": l.salt,
        "iterations": l.iterations,
    }))
}

async fn ip_limited(db: &Db, ip_key: &str, now: i64) -> anyhow::Result<bool> {
    let row: Option<(i64, i64)> = sqlx::query_as("SELECT failures, window_start FROM protected_throttle WHERE key = ?").bind(ip_key).fetch_optional(db).await?;
    Ok(matches!(row, Some((n, start)) if now - start < IP_WINDOW && n >= IP_LIMIT))
}

async fn ip_fail(db: &Db, ip_key: &str, now: i64) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO protected_throttle (key, failures, window_start) VALUES (?1, 1, ?2)
         ON CONFLICT(key) DO UPDATE SET
            failures = CASE WHEN ?2 - window_start >= ?3 THEN 1 ELSE failures + 1 END,
            window_start = CASE WHEN ?2 - window_start >= ?3 THEN ?2 ELSE window_start END",
    )
    .bind(ip_key)
    .bind(now)
    .bind(IP_WINDOW)
    .execute(db)
    .await?;
    Ok(())
}

/// Comprueba la clave de acceso con los límites de intentos. Devuelve el enlace si es correcta.
async fn authorize(ing: &Ingestor, token: &str, auth_b64: &str, ip: Option<&str>) -> Result<Link, Error> {
    let db = &ing.db;
    let now = util::now();
    let l = load_link(db, token).await?;
    let status = effective_status(ing, &l).await?;
    if status != "active" {
        return Err(Error::Gone(status));
    }
    let ip_key = format!("ip:{}", ip.unwrap_or("desconocida"));
    if ip_limited(db, &ip_key, now).await? {
        return Err(Error::IpLimited);
    }
    if let Some(until) = lock_state(&l, now) {
        return Err(Error::Locked { until });
    }
    let auth = STANDARD.decode(auth_b64.trim()).unwrap_or_default();
    let expected = hex::decode(&l.verifier).unwrap_or_default();
    if auth.len() == 32 && ct_eq(&Sha256::digest(&auth), &expected) {
        if l.failures > 0 || l.locked_until.is_some() {
            sqlx::query("UPDATE protected_recipients SET failures = 0, locked_until = NULL WHERE id = ?").bind(&l.recipient_id).execute(db).await?;
        }
        return Ok(l);
    }
    ip_fail(db, &ip_key, now).await?;
    let failures = l.failures + 1;
    let total = l.total_failures + 1;
    let locked_until = (failures % LOCK_EVERY == 0).then_some(now + LOCK_SECONDS);
    sqlx::query("UPDATE protected_recipients SET failures = ?, total_failures = ?, locked_until = COALESCE(?, locked_until) WHERE id = ?")
        .bind(failures)
        .bind(total)
        .bind(locked_until)
        .bind(&l.recipient_id)
        .execute(db)
        .await?;
    tracing::warn!(protected = l.protected_id, failures = total, "contraseña incorrecta en un mensaje protegido");
    if total >= HARD_LIMIT {
        return Err(Error::Locked { until: None });
    }
    if let Some(t) = locked_until {
        return Err(Error::Locked { until: Some(t) });
    }
    Err(Error::WrongPassword { remaining: LOCK_EVERY - failures % LOCK_EVERY })
}

async fn replies_json(ing: &Ingestor, protected_id: &str, recipient_id: Option<&str>) -> anyhow::Result<Vec<Value>> {
    let rows: Vec<(String, String, String, Option<String>, i64)> = sqlx::query_as(
        "SELECT r.id, rc.address, r.iv, r.blob_key, r.created_at FROM protected_replies r JOIN protected_recipients rc ON rc.id = r.recipient_id
         WHERE r.protected_id = ?1 AND (?2 IS NULL OR r.recipient_id = ?2) ORDER BY r.created_at, r.id",
    )
    .bind(protected_id)
    .bind(recipient_id)
    .fetch_all(&ing.db)
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for (id, from, iv, key, at) in rows {
        let Some(key) = key else { continue };
        let ct = ing.blobs.get(&key).await?;
        out.push(json!({"id": id, "from": from, "iv": iv, "ciphertext": STANDARD.encode(ct), "created_at": at}));
    }
    Ok(out)
}

/// `POST /api/protected/{token}/unlock`: con la clave de acceso correcta, el contenido cifrado.
/// `owner` = el remitente con sesión iniciada: no cuenta como «abierto».
pub async fn unlock(ing: &Ingestor, token: &str, auth: &str, ip: Option<&str>, viewer: Option<&User>) -> Result<Value, Error> {
    let l = authorize(ing, token, auth, ip).await?;
    let key = l.blob_key.as_deref().ok_or_else(|| Error::Gone("expired".into()))?;
    let ct = ing.blobs.get(key).await?;
    let owner = viewer.is_some_and(|u| u.id == l.user_id);
    if !owner {
        sqlx::query("UPDATE protected_recipients SET opened_at = COALESCE(opened_at, ?), open_count = open_count + 1 WHERE id = ?")
            .bind(util::now())
            .bind(&l.recipient_id)
            .execute(&ing.db)
            .await?;
    }
    Ok(json!({
        "iv": l.iv,
        "ciphertext": STANDARD.encode(ct),
        "expires_at": l.expires_at,
        "sender": {"name": l.from_name, "email": l.from_addr},
        "recipient": l.address,
        "owner": owner,
        "replies": replies_json(ing, &l.protected_id, Some(&l.recipient_id)).await?,
    }))
}

/// `POST /api/protected/{token}/reply`: respuesta cifrada (con la misma contraseña) para el remitente.
pub async fn reply(ing: &Ingestor, queue: &Queue, token: &str, auth: &str, iv: &str, ciphertext: &str, ip: Option<&str>) -> Result<Value, Error> {
    let l = authorize(ing, token, auth, ip).await?;
    if b64(iv, "iv")?.len() != 12 {
        return Err(invalid("El IV de AES-GCM debe tener 12 bytes"));
    }
    let ct = b64(ciphertext, "ciphertext")?;
    if ct.len() < 17 {
        return Err(invalid("La respuesta está vacía"));
    }
    if ct.len() > MAX_REPLY_BYTES {
        return Err(invalid("La respuesta es demasiado larga"));
    }
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM protected_replies WHERE recipient_id = ?").bind(&l.recipient_id).fetch_one(&ing.db).await?;
    if n >= MAX_REPLIES_PER_LINK {
        return Err(invalid(format!("Solo se pueden enviar {MAX_REPLIES_PER_LINK} respuestas por mensaje")));
    }
    let owner: Option<(String, String)> = sqlx::query_as("SELECT email, mailbox_id FROM users WHERE id = ? AND disabled = 0").bind(&l.user_id).fetch_optional(&ing.db).await?;
    let (_, mailbox_id) = owner.ok_or_else(|| Error::Gone("revoked".into()))?;
    let key = ing.blobs.put(&ct).await?;
    let id = util::new_id("prr");
    let now = util::now();
    let raw = reply_notice_mime(&l, now)?;
    let notice_key = ing.blobs.put(&raw).await?;
    sqlx::query("INSERT INTO protected_replies (id, protected_id, recipient_id, iv, blob_key, size, notice_blob_key, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)")
        .bind(&id)
        .bind(&l.protected_id)
        .bind(&l.recipient_id)
        .bind(iv.trim())
        .bind(&key)
        .bind(ct.len() as i64)
        .bind(&notice_key)
        .bind(now)
        .execute(&ing.db)
        .await?;
    // El aviso entra en el buzón del remitente como correo local (se enhebra con el mensaje enviado).
    let job = InboundJob {
        blob_key: notice_key,
        size: raw.len(),
        remote_ip: "127.0.0.1".into(),
        helo: util::domain_of(&l.from_addr).unwrap_or_else(|| "localhost".into()),
        envelope_from: l.address.clone(),
        recipients: vec![InboundRecipient { address: l.from_addr.clone(), mailbox_id }],
        received_at: now,
        trusted: true,
    };
    queue.enqueue(INBOUND_JOB, &job).await?;
    Ok(json!({"id": id, "created_at": now}))
}

fn reply_notice_mime(l: &Link, now: i64) -> anyhow::Result<Vec<u8>> {
    let domain = util::domain_of(&l.from_addr).unwrap_or_else(|| "localhost".into());
    let text = format!(
        "{who} ha respondido a tu mensaje protegido.\n\nLa respuesta está cifrada con la contraseña del mensaje: para leerla, abre esta conversación en RustMail y pulsa «Leer respuesta».\n\nLa respuesta se borrará cuando el mensaje protegido caduque ({until}) o lo revoques.\n",
        who = l.address,
        until = date_utc(l.expires_at)
    );
    let mut b = lettre::Message::builder()
        .from(Mailbox::new(Some(util::header_safe(&format!("{} (respuesta protegida)", l.address))), l.address.parse()?))
        .to(l.from_addr.parse()?)
        .subject(util::header_safe(&format!("Respuesta protegida de {}", l.address)))
        .date(std::time::UNIX_EPOCH + Duration::from_secs(now.max(0) as u64))
        .message_id(Some(format!("<{}@{}>", util::new_id("m"), domain)));
    if let Some(pid) = l.rfc_message_id.as_deref().and_then(util::msg_id_header) {
        b = b.in_reply_to(pid.clone()).references(pid);
    }
    Ok(b.header(lettre::message::header::ContentType::TEXT_PLAIN).body(text)?.formatted())
}

// ---------- Remitente: estado, revocar y leer respuestas ----------

async fn owned(db: &Db, user: &User, id: &str) -> Result<(String, Option<String>), Error> {
    sqlx::query_as("SELECT status, blob_key FROM protected_messages WHERE id = ? AND user_id = ?")
        .bind(id)
        .bind(&user.id)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| Error::NotFound("Mensaje protegido no encontrado".into()))
}

/// Revoca: borra la copia cifrada y las respuestas. Los enlaces dejan de funcionar al momento.
pub async fn revoke(ing: &Ingestor, user: &User, id: &str) -> Result<(), Error> {
    let (status, _) = owned(&ing.db, user, id).await?;
    if status == "active" {
        purge(ing, id, "revoked").await?;
    }
    Ok(())
}

/// Respuestas cifradas para que el remitente las lea en RustMail (con su contraseña).
pub async fn owner_replies(ing: &Ingestor, user: &User, id: &str) -> Result<Value, Error> {
    owned(&ing.db, user, id).await?;
    let (salt, iterations): (String, i64) = sqlx::query_as("SELECT salt, iterations FROM protected_messages WHERE id = ?").bind(id).fetch_one(&ing.db).await?;
    Ok(json!({"salt": salt, "iterations": iterations, "replies": replies_json(ing, id, None).await?}))
}

/// Borra el contenido cifrado (mensaje y respuestas) y deja el estado.
pub async fn purge(ing: &Ingestor, id: &str, status: &str) -> anyhow::Result<()> {
    let db = &ing.db;
    let mut keys: Vec<String> = sqlx::query_scalar("SELECT blob_key FROM protected_replies WHERE protected_id = ? AND blob_key IS NOT NULL").bind(id).fetch_all(db).await?;
    let main: Option<String> = sqlx::query_scalar("SELECT blob_key FROM protected_messages WHERE id = ?").bind(id).fetch_optional(db).await?.flatten();
    keys.extend(main);
    let mut tx = db.begin().await?;
    sqlx::query("UPDATE protected_messages SET status = ?, blob_key = NULL, purged_at = ? WHERE id = ? AND status = 'active'")
        .bind(status)
        .bind(util::now())
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE protected_replies SET blob_key = NULL WHERE protected_id = ?").bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    for k in keys {
        ing.blobs.delete(&k).await?;
    }
    tracing::info!(protected = id, status, "copia protegida borrada");
    Ok(())
}

// ---------- Información para la conversación ----------

/// Alias, caducidad y protección de cada mensaje de una conversación (solo lo que tenga algo).
pub async fn thread_security(db: &Db, user: &User, thread_id: &str) -> Result<Value, Error> {
    let msgs: Vec<(String, String)> = sqlx::query_as("SELECT id, blob_key FROM messages WHERE thread_id = ? AND mailbox_id = ? ORDER BY received_at, rowid")
        .bind(thread_id)
        .bind(&user.mailbox_id)
        .fetch_all(db)
        .await?;
    if msgs.is_empty() {
        return Err(Error::NotFound("Conversación no encontrada".into()));
    }
    let mut out = serde_json::Map::new();
    for (id, blob) in msgs {
        let mut e = serde_json::Map::new();
        let alias: Option<(String, String, Option<String>, Option<bool>)> = sqlx::query_as(
            "SELECT x.alias_id, x.address, h.note, h.enabled FROM hidden_alias_messages x LEFT JOIN hidden_aliases h ON h.id = x.alias_id AND h.user_id = ?
             WHERE x.message_id = ?",
        )
        .bind(&user.id)
        .bind(&id)
        .fetch_optional(db)
        .await?;
        if let Some((aid, address, note, enabled)) = alias {
            e.insert("alias".into(), json!({"id": aid, "address": address, "note": note.unwrap_or_default(), "enabled": enabled.unwrap_or(false), "deleted": enabled.is_none()}));
        }
        let exp: Option<(i64, Option<i64>)> = sqlx::query_as("SELECT expires_at, expired_at FROM message_expiry WHERE blob_key = ?1 OR tombstone_key = ?1 LIMIT 1")
            .bind(&blob)
            .fetch_optional(db)
            .await?;
        if let Some((at, done)) = exp {
            e.insert("expires_at".into(), json!(at));
            e.insert("expired".into(), json!(done.is_some()));
        }
        let pm: Option<(String, String, i64, Option<String>, i64)> =
            sqlx::query_as("SELECT id, status, expires_at, hint, created_at FROM protected_messages WHERE sent_message_id = ? AND user_id = ?")
                .bind(&id)
                .bind(&user.id)
                .fetch_optional(db)
                .await?;
        if let Some((pid, status, expires_at, hint, created_at)) = pm {
            let rcpts: Vec<(String, Option<i64>, i64, i64, Option<i64>)> = sqlx::query_as(
                "SELECT address, opened_at, open_count, total_failures, locked_until FROM protected_recipients WHERE protected_id = ? ORDER BY address",
            )
            .bind(&pid)
            .fetch_all(db)
            .await?;
            let now = util::now();
            let rcpts: Vec<Value> = rcpts
                .into_iter()
                .map(|(a, o, n, f, l)| json!({"address": a, "opened_at": o, "open_count": n, "failures": f, "locked": f >= HARD_LIMIT || l.is_some_and(|t| t > now)}))
                .collect();
            let replies: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM protected_replies WHERE protected_id = ? AND blob_key IS NOT NULL").bind(&pid).fetch_one(db).await?;
            e.insert(
                "protected".into(),
                json!({"id": pid, "status": status, "expires_at": expires_at, "hint": hint, "created_at": created_at, "recipients": rcpts, "replies": replies}),
            );
        }
        let rep: Option<(String, String, String, Option<String>, i64)> = sqlx::query_as(
            "SELECT r.id, r.protected_id, rc.address, r.blob_key, r.created_at FROM protected_replies r
             JOIN protected_messages p ON p.id = r.protected_id JOIN protected_recipients rc ON rc.id = r.recipient_id
             WHERE r.notice_blob_key = ? AND p.user_id = ?",
        )
        .bind(&blob)
        .bind(&user.id)
        .fetch_optional(db)
        .await?;
        if let Some((rid, pid, from, key, at)) = rep {
            e.insert("protected_reply".into(), json!({"id": rid, "protected_id": pid, "from": from, "available": key.is_some(), "created_at": at}));
        }
        if !e.is_empty() {
            out.insert(id, Value::Object(e));
        }
    }
    Ok(json!({"messages": out}))
}

// ---------- Caducidad y barrido ----------

#[derive(Debug, Default, PartialEq, Eq)]
pub struct SweepStats {
    pub messages_expired: usize,
    pub protected_expired: usize,
    pub orphans: usize,
}

/// Una pasada: caduca mensajes y copias protegidas vencidas y borra cifrados huérfanos. `now` se puede
/// adelantar en las pruebas.
pub async fn sweep(ing: &Ingestor, now: i64) -> anyhow::Result<SweepStats> {
    let db = &ing.db;
    let mut stats = SweepStats::default();

    let due: Vec<String> = sqlx::query_scalar("SELECT id FROM protected_messages WHERE status = 'active' AND expires_at <= ? LIMIT 200").bind(now).fetch_all(db).await?;
    for id in due {
        purge(ing, &id, "expired").await?;
        stats.protected_expired += 1;
    }

    let due: Vec<String> = sqlx::query_scalar("SELECT blob_key FROM message_expiry WHERE expired_at IS NULL AND expires_at <= ? LIMIT 200").bind(now).fetch_all(db).await?;
    for key in due {
        expire_message(ing, &key, now).await?;
        stats.messages_expired += 1;
    }

    let orphans: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT s.draft_id, s.blob_key FROM draft_security s LEFT JOIN drafts d ON d.id = s.draft_id WHERE d.id IS NULL AND s.updated_at <= ?",
    )
    .bind(now - 60)
    .fetch_all(db)
    .await?;
    for (draft, key) in orphans {
        if let Some(k) = key {
            ing.blobs.delete(&k).await?;
        }
        sqlx::query("DELETE FROM draft_security WHERE draft_id = ?").bind(&draft).execute(db).await?;
        stats.orphans += 1;
    }
    sqlx::query("DELETE FROM protected_throttle WHERE window_start <= ?").bind(now - IP_WINDOW).execute(db).await?;
    Ok(stats)
}

fn header_safe(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect()
}

/// MIME mínimo de la lápida: mismos remitente, destinatarios y asunto; sin contenido ni adjuntos.
fn tombstone_mime(from: &str, to: &str, subject: Option<&str>, now: i64) -> Vec<u8> {
    let date = chrono::DateTime::from_timestamp(now, 0).map(|d| d.to_rfc2822()).unwrap_or_default();
    let subject = STANDARD.encode(subject.unwrap_or("").as_bytes());
    format!(
        "From: {}\r\nTo: {}\r\nSubject: =?UTF-8?B?{subject}?=\r\nDate: {date}\r\nMIME-Version: 1.0\r\nX-RustMail-Expired: 1\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n{TOMBSTONE}\r\n",
        header_safe(from),
        header_safe(to),
    )
    .into_bytes()
}

/// Caduca todas las copias de un mensaje: cuerpo, adjuntos (el MIME) y cachés de IA; queda la lápida.
async fn expire_message(ing: &Ingestor, blob_key: &str, now: i64) -> anyhow::Result<()> {
    let db = &ing.db;
    use sqlx::Row;
    let rows = sqlx::query(
        "SELECT rowid AS rid, id, mailbox_id, thread_id, subject, from_addr, from_name, to_addrs, text_body, snippet FROM messages WHERE blob_key = ?",
    )
    .bind(blob_key)
    .fetch_all(db)
    .await?;
    let tomb_key = match rows.first() {
        Some(r) => {
            let raw = tombstone_mime(&r.get::<String, _>("from_addr"), &r.get::<String, _>("to_addrs"), r.get::<Option<String>, _>("subject").as_deref(), now);
            Some((ing.blobs.put(&raw).await?, raw.len() as i64))
        }
        None => None,
    };
    let mut mailboxes = Vec::new();
    if let Some((tomb, size)) = &tomb_key {
        let mut tx = db.begin().await?;
        for r in &rows {
            let rid: i64 = r.get("rid");
            let id: String = r.get("id");
            let mailbox: String = r.get("mailbox_id");
            let thread: String = r.get("thread_id");
            let subject: Option<String> = r.get("subject");
            let from_addr: String = r.get("from_addr");
            let from_name: Option<String> = r.get("from_name");
            let to_addrs: String = r.get("to_addrs");
            let old_text: Option<String> = r.get("text_body");
            let old_snippet: Option<String> = r.get("snippet");
            // Índice de búsqueda de contenido externo: se quita la entrada vieja y se pone la de la lápida.
            sqlx::query("INSERT INTO messages_fts(messages_fts, rowid, subject, from_addr, from_name, to_addrs, text_body) VALUES ('delete', ?, ?, ?, ?, ?, ?)")
                .bind(rid)
                .bind(&subject)
                .bind(&from_addr)
                .bind(&from_name)
                .bind(&to_addrs)
                .bind(&old_text)
                .execute(&mut *tx)
                .await?;
            let modseq = sqlx::query("INSERT INTO changes (mailbox_id, entity, entity_id, op, at) VALUES (?, 'message', ?, 'updated', ?)")
                .bind(&mailbox)
                .bind(&id)
                .bind(now)
                .execute(&mut *tx)
                .await?
                .last_insert_rowid();
            sqlx::query("INSERT INTO changes (mailbox_id, entity, entity_id, op, at) VALUES (?, 'thread', ?, 'updated', ?)")
                .bind(&mailbox)
                .bind(&thread)
                .bind(now)
                .execute(&mut *tx)
                .await?;
            sqlx::query("UPDATE messages SET blob_key = ?, size = ?, text_body = ?, html_body = NULL, snippet = ?, has_attachments = 0, modseq = ? WHERE id = ?")
                .bind(tomb)
                .bind(size)
                .bind(TOMBSTONE)
                .bind(TOMBSTONE)
                .bind(modseq)
                .bind(&id)
                .execute(&mut *tx)
                .await?;
            sqlx::query("INSERT INTO messages_fts(rowid, subject, from_addr, from_name, to_addrs, text_body) VALUES (?, ?, ?, ?, ?, ?)")
                .bind(rid)
                .bind(&subject)
                .bind(&from_addr)
                .bind(&from_name)
                .bind(&to_addrs)
                .bind(TOMBSTONE)
                .execute(&mut *tx)
                .await?;
            sqlx::query("UPDATE threads SET snippet = ? WHERE id = ? AND snippet IS ?").bind(TOMBSTONE).bind(&thread).bind(&old_snippet).execute(&mut *tx).await?;
            // Resúmenes y respuestas de la IA que pudieran repetir el contenido.
            sqlx::query("UPDATE ai_triage SET summary = NULL WHERE message_id = ?").bind(&id).execute(&mut *tx).await?;
            sqlx::query("DELETE FROM ai_write_cache WHERE ref_id = ? OR ref_id = ?").bind(&id).bind(&thread).execute(&mut *tx).await?;
            mailboxes.push(mailbox);
        }
        tx.commit().await?;
    }
    sqlx::query("UPDATE message_expiry SET expired_at = ?, tombstone_key = ? WHERE blob_key = ?")
        .bind(now)
        .bind(tomb_key.as_ref().map(|t| t.0.clone()))
        .bind(blob_key)
        .execute(db)
        .await?;
    ing.blobs.delete(blob_key).await?;
    for m in mailboxes {
        ing.events.mail(&m);
    }
    tracing::info!(copies = rows.len(), "mensaje caducado");
    Ok(())
}

/// Bucle de fondo: una pasada por minuto.
pub async fn run_sweeper(ing: Ingestor, mut shutdown: watch::Receiver<bool>) {
    loop {
        if *shutdown.borrow() {
            return;
        }
        if let Err(e) = sweep(&ing, util::now()).await {
            tracing::warn!(error = %e, "error al caducar mensajes protegidos o con caducidad");
        }
        tokio::select! {
            _ = shutdown.changed() => return,
            _ = tokio::time::sleep(Duration::from_secs(60)) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_and_compare() {
        let t = new_token();
        assert!(valid_token(&t), "{t}");
        assert!(!valid_token("../../etc"));
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"ab"));
    }

    #[test]
    fn tombstone_has_no_content() {
        let raw = String::from_utf8(tombstone_mime("ana@rustmail.test", "bruno@rustmail.test", Some("Plan secreto"), 1_700_000_000)).unwrap();
        assert!(raw.contains(TOMBSTONE));
        assert!(!raw.contains("Plan secreto"), "el asunto va codificado");
        let p = crate::ingest::parse_mail(raw.as_bytes()).unwrap();
        assert_eq!(p.subject.as_deref(), Some("Plan secreto"));
    }
}
