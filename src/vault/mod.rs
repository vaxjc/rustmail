//! Bóveda: correo que el servidor no puede leer, y OpenPGP con el resto del mundo.
//!
//! - Cada usuario puede tener una clave OpenPGP generada en su navegador. El servidor guarda la pública
//!   (en claro: se publica por WKD) y la privada solo cifrada por el navegador (ver `0022_vault.sql`).
//! - Con la Bóveda activada, al entregar un mensaje en su buzón el servidor lo cifra con la clave pública
//!   (`store_encrypted`), guarda solo el texto cifrado y los metadatos de encaminamiento, y descarta lo
//!   demás: sin asunto, fragmento, cuerpos ni índice de búsqueda en claro. El MIME en claro con que llegó
//!   se borra en cuanto nada lo necesita (`collect_plain`).
//! - El navegador descifra, busca en un índice local y vuelve a cifrar el correo antiguo (migración).
//!
//! Qué ve el servidor y qué no: docs/seguridad.md, «Bóveda y PGP».

pub mod http;
pub mod pgp;
pub mod wkd;

use crate::{
    auth::AuthVerdict,
    blob::BlobStore,
    db::Db,
    ingest::{IngestError, Ingestor, ParsedMail, StoreOpts},
    smtp::InboundJob,
    threading::{self, ThreadInput},
    users::User,
    util,
};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use mail_parser::{MessageParser, MimeHeaders};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{sync::Arc, time::Duration};
use tokio::sync::watch;
use tracing::{info, warn};

/// Herramientas del Asistente RustMail que leen el contenido del correo: fuera con la Bóveda.
pub const MAIL_CONTENT_TOOLS: &[&str] = &["list_threads", "search_mail", "get_thread", "list_priority_mail", "get_digest", "list_followups"];

// ---------- Política de la organización ----------

/// Administración → Bóveda y PGP.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Policy {
    /// Los usuarios pueden activar la Bóveda.
    pub allow_vault: bool,
    /// Los usuarios pueden tener clave OpenPGP (cifrar con otras personas, WKD, Autocrypt).
    pub allow_pgp: bool,
}

impl Default for Policy {
    fn default() -> Self {
        Self { allow_vault: true, allow_pgp: true }
    }
}

pub const POLICY_KEY: &str = "vault_policy";

pub async fn policy(db: &Db) -> Policy {
    crate::settings::get::<Policy>(db, POLICY_KEY).await.ok().flatten().unwrap_or_default()
}

// ---------- Consultas ----------

/// ¿Tiene el usuario la Bóveda activada?
pub async fn is_vault_user(db: &Db, user_id: &str) -> bool {
    sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM user_pgp_keys WHERE user_id = ? AND vault_enabled = 1)")
        .bind(user_id)
        .fetch_one(db)
        .await
        .unwrap_or(false)
}

/// La IA no puede leer el correo de este usuario (Bóveda activada). Nunca falla: ante un error, se bloquea.
pub async fn mail_ai_blocked(db: &Db, user_id: &str) -> bool {
    sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM user_pgp_keys WHERE user_id = ? AND vault_enabled = 1)")
        .bind(user_id)
        .fetch_one(db)
        .await
        .unwrap_or(true)
}

/// Clave pública (armadura) del usuario de este buzón si tiene la Bóveda activada.
pub async fn vault_key_for_mailbox(db: &Db, mailbox_id: &str) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT k.public_key FROM user_pgp_keys k JOIN users u ON u.id = k.user_id
         WHERE u.mailbox_id = ? AND u.disabled = 0 AND k.vault_enabled = 1",
    )
    .bind(mailbox_id)
    .fetch_optional(db)
    .await
}

pub async fn is_vault_mailbox(db: &Db, mailbox_id: &str) -> bool {
    vault_key_for_mailbox(db, mailbox_id).await.ok().flatten().is_some()
}

// ---------- Entrega cifrada ----------

/// Lo que va cifrado junto al mensaje para pintar la lista sin descargar el MIME entero.
#[derive(Debug, Serialize)]
struct Envelope<'a> {
    v: u8,
    subject: Option<&'a str>,
    snippet: &'a str,
    /// Comienzo del texto (cifrado como todo el sobre): alimenta el índice de búsqueda local del navegador.
    text: String,
    attachments: Vec<serde_json::Value>,
}

/// Texto que va al sobre para la búsqueda local (los primeros caracteres, sin saltos repetidos).
const ENVELOPE_TEXT_CHARS: usize = 4000;

fn attachment_list(raw: &[u8]) -> Vec<serde_json::Value> {
    let Some(msg) = MessageParser::default().parse(raw) else { return Vec::new() };
    msg.attachments()
        .map(|part| {
            let ct = part.content_type().map(|c| format!("{}/{}", c.ctype(), c.subtype().unwrap_or("octet-stream"))).unwrap_or_else(|| "application/octet-stream".into());
            json!({"filename": part.attachment_name(), "content_type": ct, "size": part.contents().len()})
        })
        .collect()
}

/// Sobre cifrado (base64 de un mensaje OpenPGP) para la lista: asunto, fragmento y adjuntos.
pub fn sealed_envelope(public_key: &str, p: &ParsedMail, raw: &[u8]) -> anyhow::Result<String> {
    let text = p.text_body.as_deref().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
    let env = Envelope { v: 1, subject: p.subject.as_deref(), snippet: &p.snippet, text: crate::util::truncate_chars(&text, ENVELOPE_TEXT_CHARS), attachments: attachment_list(raw) };
    let ct = pgp::encrypt_to(public_key.as_bytes(), &serde_json::to_vec(&env)?)?;
    Ok(B64.encode(ct))
}

async fn record_change(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>, mailbox_id: &str, entity: &str, id: &str, op: &str, at: i64) -> Result<i64, sqlx::Error> {
    Ok(sqlx::query("INSERT INTO changes (mailbox_id, entity, entity_id, op, at) VALUES (?, ?, ?, ?, ?)")
        .bind(mailbox_id)
        .bind(entity)
        .bind(id)
        .bind(op)
        .bind(at)
        .execute(&mut **tx)
        .await?
        .last_insert_rowid())
}

/// Ciphertext ya preparado (por el servidor al llegar o por el navegador en Enviados y migraciones).
pub struct Sealed {
    /// Mensaje OpenPGP binario con el MIME completo.
    pub data: Vec<u8>,
    /// Base64 del sobre cifrado.
    pub meta: String,
}

/// Guarda un mensaje en la Bóveda: solo texto cifrado y metadatos de encaminamiento.
/// Es la versión cifrada de [`Ingestor::store`] (que la llama si el buzón tiene la Bóveda activada).
pub async fn store_encrypted(ing: &Ingestor, job: &InboundJob, mailbox_id: &str, p: &ParsedMail, v: &AuthVerdict, opts: &StoreOpts, public_key: &str) -> Result<(String, String), IngestError> {
    if let Some(done) = existing(&ing.db, mailbox_id, &job.blob_key).await? {
        return Ok(done);
    }
    let raw = ing.blobs.get(&job.blob_key).await?;
    let key = public_key.to_string();
    let parsed = p.clone();
    let sealed = tokio::task::spawn_blocking(move || -> anyhow::Result<Sealed> {
        Ok(Sealed { data: pgp::encrypt_to(key.as_bytes(), &raw)?, meta: sealed_envelope(&key, &parsed, &raw)? })
    })
    .await
    .map_err(|e| IngestError::Temporary(e.into()))??;
    store_sealed(ing, job, mailbox_id, p, v, opts, sealed).await
}

async fn existing(db: &Db, mailbox_id: &str, src: &str) -> Result<Option<(String, String)>, sqlx::Error> {
    sqlx::query_as("SELECT id, thread_id FROM messages WHERE mailbox_id = ? AND (src_blob = ? OR blob_key = ?)")
        .bind(mailbox_id)
        .bind(src)
        .bind(src)
        .fetch_optional(db)
        .await
}

/// Inserta el mensaje cifrado. `p` aporta solo metadatos (direcciones, ids, fechas, marcas): asunto,
/// fragmento y cuerpos se ignoran. El blob de `job` (en claro) queda pendiente de borrar.
pub async fn store_sealed(ing: &Ingestor, job: &InboundJob, mailbox_id: &str, p: &ParsedMail, v: &AuthVerdict, opts: &StoreOpts, sealed: Sealed) -> Result<(String, String), IngestError> {
    let stored_ip = crate::privacy::retention::storable_ip(&ing.db, Some(&job.remote_ip)).await;
    let vault_blob = ing.blobs.put(&sealed.data).await?;
    let mut tx = ing.db.begin().await?;
    if let Some(done) = sqlx::query_as::<_, (String, String)>("SELECT id, thread_id FROM messages WHERE mailbox_id = ? AND (src_blob = ? OR blob_key = ?)")
        .bind(mailbox_id)
        .bind(&job.blob_key)
        .bind(&job.blob_key)
        .fetch_optional(&mut *tx)
        .await?
    {
        drop(tx);
        let _ = ing.blobs.delete(&vault_blob).await;
        return Ok(done);
    }
    // Sin asunto en claro no hay agrupación por asunto: solo por In-Reply-To / References.
    let thread = match &opts.thread_hint {
        Some(t) => Some(t.clone()),
        None => threading::find_thread(
            &mut tx,
            &ThreadInput { mailbox_id, in_reply_to: &p.in_reply_to, references: &p.references, subject_key: "", sender: &p.from_addr, received_at: job.received_at },
        )
        .await?,
    };
    let now = util::now();
    let (thread_id, thread_op) = match thread {
        Some(id) => (id, "updated"),
        None => {
            let id = util::new_id("thr");
            sqlx::query("INSERT INTO threads (id, mailbox_id, subject_key, subject, snippet, last_message_at, created_at) VALUES (?, ?, '', NULL, NULL, ?, ?)")
                .bind(&id)
                .bind(mailbox_id)
                .bind(job.received_at)
                .bind(now)
                .execute(&mut *tx)
                .await?;
            (id, "created")
        }
    };
    let message_id = util::new_id("msg");
    let modseq = record_change(&mut tx, mailbox_id, "message", &message_id, "created", now).await?;
    record_change(&mut tx, mailbox_id, "thread", &thread_id, thread_op, now).await?;
    sqlx::query(
        "INSERT INTO messages (
            id, mailbox_id, thread_id, blob_key, size, message_id, in_reply_to, references_ids,
            from_addr, from_name, to_addrs, cc_addrs, reply_to, subject, snippet, text_body, html_body,
            has_attachments, category, has_unsubscribe, spf, dkim, dmarc, envelope_from, remote_ip,
            sent_at, received_at, modseq, folder, is_read, vault, vault_meta, src_blob
         ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, NULL, NULL, NULL, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 1, ?, ?)",
    )
    .bind(&message_id)
    .bind(mailbox_id)
    .bind(&thread_id)
    .bind(&vault_blob)
    .bind(job.size as i64)
    .bind(&p.message_id)
    .bind(p.in_reply_to.first())
    .bind(p.references.join(" "))
    .bind(&p.from_addr)
    .bind(&p.from_name)
    .bind(p.to.join(","))
    .bind((!p.cc.is_empty()).then(|| p.cc.join(",")))
    .bind((!p.reply_to.is_empty()).then(|| p.reply_to.join(",")))
    .bind(p.has_attachments)
    .bind(p.category.as_str())
    .bind(p.has_unsubscribe)
    .bind(&v.spf)
    .bind(&v.dkim)
    .bind(&v.dmarc)
    .bind(&job.envelope_from)
    .bind(&stored_ip)
    .bind(p.sent_at)
    .bind(job.received_at)
    .bind(modseq)
    .bind(opts.folder)
    .bind(opts.is_read)
    .bind(&sealed.meta)
    .bind(&job.blob_key)
    .execute(&mut *tx)
    .await?;
    for addr in std::iter::once(&p.from_addr).chain(&p.to).chain(&p.cc).chain(&p.reply_to) {
        if addr.is_empty() {
            continue;
        }
        sqlx::query("INSERT INTO thread_participants (thread_id, address) VALUES (?, ?) ON CONFLICT DO NOTHING").bind(&thread_id).bind(addr).execute(&mut *tx).await?;
    }
    sqlx::query(
        "UPDATE threads SET message_count = message_count + 1, unread_count = unread_count + ?3,
            snippet = CASE WHEN ?2 >= last_message_at THEN NULL ELSE snippet END,
            last_message_at = MAX(last_message_at, ?2)
         WHERE id = ?1",
    )
    .bind(&thread_id)
    .bind(job.received_at)
    .bind(if opts.is_read { 0 } else { 1 })
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO vault_plain_blobs (blob_key, created_at) VALUES (?, ?) ON CONFLICT DO NOTHING").bind(&job.blob_key).bind(now).execute(&mut *tx).await?;
    tx.commit().await?;
    ing.events.mail(mailbox_id);
    info!(mailbox_id, thread_id, message_id, "mensaje guardado en la Bóveda (cifrado)");
    Ok((message_id, thread_id))
}

// ---------- Borrado del MIME en claro ----------

/// Borra el blob en claro si ya nada lo usa: ninguna copia sin cifrar, ningún trabajo pendiente de la
/// cola (entrada o salida) ni de la cola de envío directo. Devuelve si se borró.
pub async fn collect_plain(db: &Db, blobs: &dyn BlobStore, key: &str) -> anyhow::Result<bool> {
    let pending: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM vault_plain_blobs WHERE blob_key = ?)").bind(key).fetch_one(db).await?;
    if !pending {
        return Ok(false);
    }
    let used: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM messages WHERE blob_key = ?1)
             OR EXISTS (SELECT 1 FROM jobs WHERE status = 'queued' AND instr(payload, ?1) > 0)",
    )
    .bind(key)
    .fetch_one(db)
    .await?;
    // La cola de envío directo puede no existir en instalaciones sin esa función: ante la duda, se conserva.
    let direct: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM direct_queue WHERE blob_key = ? AND status IN ('queued', 'deferred', 'sending'))")
        .bind(key)
        .fetch_one(db)
        .await
        .unwrap_or(true);
    if used || direct {
        return Ok(false);
    }
    blobs.delete(key).await?;
    sqlx::query("DELETE FROM vault_plain_blobs WHERE blob_key = ?").bind(key).execute(db).await?;
    Ok(true)
}

/// Repasa los blobs en claro pendientes. Devuelve cuántos se borraron.
pub async fn sweep(db: &Db, blobs: &dyn BlobStore) -> anyhow::Result<usize> {
    let keys: Vec<String> = sqlx::query_scalar("SELECT blob_key FROM vault_plain_blobs ORDER BY created_at LIMIT 500").fetch_all(db).await?;
    let mut n = 0;
    for k in keys {
        match collect_plain(db, blobs, &k).await {
            Ok(true) => n += 1,
            Ok(false) => {}
            Err(e) => warn!(error = %e, "no se pudo borrar un MIME en claro de la Bóveda"),
        }
    }
    Ok(n)
}

/// Barrido periódico (cada minuto) de los MIME en claro que ya no hacen falta.
pub async fn run_sweeper(db: Db, blobs: Arc<dyn BlobStore>, mut shutdown: watch::Receiver<bool>) {
    loop {
        if *shutdown.borrow() {
            return;
        }
        match sweep(&db, blobs.as_ref()).await {
            Ok(n) if n > 0 => info!(n, "Bóveda: MIME en claro borrados"),
            Ok(_) => {}
            Err(e) => warn!(error = %e, "error en el barrido de la Bóveda"),
        }
        tokio::select! {
            _ = shutdown.changed() => return,
            _ = tokio::time::sleep(Duration::from_secs(60)) => {}
        }
    }
}

/// Tras completar un trabajo de entrada: borra enseguida el MIME en claro si ya no hace falta.
pub async fn after_inbound_job(ing: &Ingestor, blob_key: &str) {
    if let Err(e) = collect_plain(&ing.db, ing.blobs.as_ref(), blob_key).await {
        warn!(error = %e, "no se pudo borrar el MIME en claro tras la entrega");
    }
}

// ---------- Filtros ----------

/// ¿Mira el filtro el contenido (asunto, palabras)? En la Bóveda solo se aplican filtros de cabeceras de
/// encaminamiento (remitente, destinatario, adjuntos, tamaño).
pub fn filter_uses_content(c: &crate::rules::Criteria) -> bool {
    !c.subject.is_empty() || !c.has_words.is_empty() || !c.not_words.is_empty()
}

// ---------- Contraseña ----------

/// Al cambiar la contraseña, el navegador debe mandar la clave K envuelta con la nueva.
pub async fn check_password_wrap(db: &Db, user_id: &str, wrap: Option<&serde_json::Value>) -> Result<(), String> {
    let has_key: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM user_pgp_keys WHERE user_id = ?)").bind(user_id).fetch_one(db).await.map_err(|e| e.to_string())?;
    if !has_key {
        return Ok(());
    }
    match wrap {
        Some(w) => http::check_blob(w, http::MAX_WRAP_BYTES).map(|_| ()),
        None => Err("Tienes una clave de cifrado: desbloquéala para cambiar la contraseña (se vuelve a cifrar en tu navegador)".into()),
    }
}

pub async fn store_password_wrap(db: &Db, user_id: &str, wrap: Option<&serde_json::Value>) -> anyhow::Result<()> {
    if let Some(w) = wrap {
        sqlx::query("UPDATE user_pgp_keys SET password_wrap = ?, password_stale = 0, updated_at = ? WHERE user_id = ?")
            .bind(w.to_string())
            .bind(util::now())
            .bind(user_id)
            .execute(db)
            .await?;
    }
    Ok(())
}

/// Un administrador restableció la contraseña: la clave envuelta con la anterior ya no se abre con la nueva.
pub async fn on_admin_password_reset(db: &Db, user_id: &str) -> anyhow::Result<bool> {
    Ok(sqlx::query("UPDATE user_pgp_keys SET password_stale = 1, updated_at = ? WHERE user_id = ?").bind(util::now()).bind(user_id).execute(db).await?.rows_affected() > 0)
}

// ---------- Autocrypt ----------

/// Valor de la cabecera `Autocrypt` (si el usuario la activó y la dirección es la de su clave).
pub async fn autocrypt_header(db: &Db, user: &User, from_addr: &str) -> Option<String> {
    if !policy(db).await.allow_pgp {
        return None;
    }
    let row: Option<(Vec<u8>, bool)> = sqlx::query_as("SELECT public_key_bin, attach_key FROM user_pgp_keys WHERE user_id = ?").bind(&user.id).fetch_optional(db).await.ok().flatten();
    let (bin, attach) = row?;
    let from = util::normalize_address(from_addr);
    if !attach || from != util::normalize_address(&user.email) {
        return None;
    }
    let data = B64.encode(bin);
    // Cada trozo pasa por util::header_safe (sin CR, LF ni controles); el único salto es el del plegado.
    let mut v = format!("addr={}; keydata=", util::header_safe(&from));
    // Plegado RFC 5322: líneas cortas, continuación con espacio.
    for (i, chunk) in data.as_bytes().chunks(72).enumerate() {
        if i > 0 {
            v.push_str("\r\n ");
        }
        v.push_str(&util::header_safe(std::str::from_utf8(chunk).unwrap_or("")));
    }
    Some(v)
}

/// Antepone `Autocrypt:` al MIME saliente si corresponde.
pub async fn with_autocrypt(db: &Db, user: &User, from_addr: &str, raw: Vec<u8>) -> Vec<u8> {
    match autocrypt_header(db, user, from_addr).await {
        Some(h) => {
            let mut out = format!("Autocrypt: {h}\r\n").into_bytes();
            out.extend_from_slice(&raw);
            out
        }
        None => raw,
    }
}

/// `addr=…; prefer-encrypt=…; keydata=…` → (addr, keydata binaria).
pub fn parse_autocrypt(v: &str) -> Option<(String, Vec<u8>)> {
    let mut addr = None;
    let mut keydata = None;
    for attr in v.split(';') {
        let (k, val) = attr.split_once('=')?;
        match k.trim().to_ascii_lowercase().as_str() {
            "addr" => addr = Some(util::normalize_address(val.trim())),
            "keydata" => keydata = B64.decode(val.chars().filter(|c| !c.is_whitespace()).collect::<String>()).ok(),
            "type" if val.trim() != "1" => return None,
            _ => {}
        }
    }
    Some((addr?, keydata?))
}

/// Correo entrante con `Autocrypt:` de un remitente autenticado (DMARC): guarda su clave como contacto si el
/// usuario tiene clave OpenPGP y no tiene ya una puesta a mano o verificada para esa dirección.
pub async fn observe_autocrypt(db: &Db, user: &User, from_addr: &str, dmarc: &str, raw: &[u8]) {
    if dmarc != "pass" || from_addr.is_empty() {
        return;
    }
    let Some(msg) = MessageParser::default().parse_headers(raw) else { return };
    let Some(value) = msg.header_raw("Autocrypt") else { return };
    let Some((addr, keydata)) = parse_autocrypt(value) else { return };
    if addr != util::normalize_address(from_addr) {
        return;
    }
    let has_key: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM user_pgp_keys WHERE user_id = ?)").bind(&user.id).fetch_one(db).await.unwrap_or(false);
    if !has_key || !policy(db).await.allow_pgp {
        return;
    }
    let Ok(k) = pgp::parse_public_key(&keydata) else { return };
    if !k.has_email(&addr) {
        return;
    }
    if let Err(e) = http::upsert_contact(db, &user.id, &addr, &k, "autocrypt", false).await {
        warn!(error = %e, "no se pudo guardar la clave Autocrypt");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autocrypt_parsing() {
        let (a, k) = parse_autocrypt("addr=Ana@Ejemplo.com; prefer-encrypt=mutual; keydata=aGVs\r\n bG8=").unwrap();
        assert_eq!(a, "ana@ejemplo.com");
        assert_eq!(k, b"hello");
        assert!(parse_autocrypt("addr=a@b.c; type=2; keydata=aGVsbG8=").is_none());
        assert!(parse_autocrypt("keydata=aGVsbG8=").is_none());
    }

    #[test]
    fn content_filters() {
        let c = crate::rules::Criteria { from: "ana@x.com".into(), ..Default::default() };
        assert!(!filter_uses_content(&c));
        let c = crate::rules::Criteria { subject: "factura".into(), ..Default::default() };
        assert!(filter_uses_content(&c));
    }
}
