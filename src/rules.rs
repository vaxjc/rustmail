//! Reglas del buzón al recibir: remitentes bloqueados, filtros, conversaciones silenciadas y pospuestas,
//! reenvío automático y respuesta automática (RFC 3834). También el barrido que devuelve a Recibidos
//! lo pospuesto y la aplicación de un filtro al correo que ya existe.
//!
//! Orden al recibir un mensaje en un buzón con usuario:
//! 1. Filtros (en orden de creación; las acciones se suman).
//! 2. Carpeta: Recibidos → Archivo (saltar Recibidos) → Papelera (eliminar) → Spam (bloqueado, salvo «nunca spam»).
//! 3. Tras guardar: silenciada → Archivo; pospuesta → vuelve a Recibidos; estrella, etiquetas, «Importante».
//! 4. Reenvíos (filtros + reenvío automático) y respuesta automática, salvo Spam y Papelera. Si fallan,
//!    el mensaje ya está guardado: se registra el error y no se reintenta (evita duplicados).

use crate::{
    auth::AuthVerdict,
    db::Db,
    directory::{Directory, RcptCheck},
    events::Events,
    ingest::{IngestError, Ingestor, ParsedMail, StoreOpts},
    queue::Queue,
    send::{OutboundJob, OUTBOUND_JOB},
    smtp::{InboundJob, InboundRecipient, INBOUND_JOB},
    users::User,
    util,
};
use mail_parser::MessageParser;
use serde::{Deserialize, Serialize};
use sqlx::Row;
use std::{collections::BTreeSet, time::Duration};
use tokio::sync::watch;
use tracing::{info, warn};

/// Una respuesta automática por remitente cada 4 días.
pub const VACATION_INTERVAL: i64 = 4 * 86400;
/// Máximo de saltos de reenvío de un mismo mensaje (evita bucles entre cuentas).
const MAX_FORWARD_HOPS: usize = 3;
pub const FORWARD_HEADER: &str = "X-RustMail-Forwarded-For";
/// La misma cabecera con el nombre anterior («Órbita»): se sigue contando para cortar bucles con
/// mensajes que ya pasaron por una versión anterior.
pub const LEGACY_FORWARD_HEADER: &str = "X-Orbita-Forwarded-For";
/// Al aplicar un filtro a lo que ya existe se miran, como mucho, estos mensajes (los más recientes).
const EXISTING_SCAN_LIMIT: i64 = 5000;

// ---------- Criterios y acciones ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SizeOp {
    Larger,
    Smaller,
}

/// Criterios de un filtro. Texto libre: términos separados por espacios (todos deben aparecer), `"frase"`,
/// y `OR` entre términos para alternativas. En `from` y `to` la coma también significa `OR`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Criteria {
    pub from: String,
    pub to: String,
    pub subject: String,
    pub has_words: String,
    pub not_words: String,
    pub has_attachment: bool,
    pub size_op: Option<SizeOp>,
    /// Bytes.
    pub size_bytes: Option<i64>,
}

impl Criteria {
    /// Recorta y valida. Error en español si no queda ningún criterio.
    pub fn normalized(mut self) -> Result<Self, String> {
        for f in [&mut self.from, &mut self.to, &mut self.subject, &mut self.has_words, &mut self.not_words] {
            *f = util::truncate_chars(f.trim(), 500);
        }
        match (self.size_op, self.size_bytes) {
            (Some(_), Some(b)) if b > 0 => {}
            (Some(_), _) => return Err("Indica un tamaño mayor que cero".into()),
            (None, _) => self.size_bytes = None,
        }
        let empty = self.from.is_empty()
            && self.to.is_empty()
            && self.subject.is_empty()
            && self.has_words.is_empty()
            && self.not_words.is_empty()
            && !self.has_attachment
            && self.size_op.is_none();
        if empty {
            return Err("El filtro necesita al menos un criterio".into());
        }
        Ok(self)
    }

    pub fn matches(&self, f: &Facts) -> bool {
        let from = fold(&format!("{} {}", f.from_addr, f.from_name));
        let to = fold(&f.to.join(" "));
        let subject = fold(&f.subject);
        let all = || fold(&format!("{} {} {} {} {}", f.subject, f.body, f.from_addr, f.from_name, f.to.join(" ")));
        (self.from.is_empty() || expr_matches(&self.from, true, &from))
            && (self.to.is_empty() || expr_matches(&self.to, true, &to))
            && (self.subject.is_empty() || expr_matches(&self.subject, false, &subject))
            && (!self.has_attachment || f.has_attachment)
            && match (self.size_op, self.size_bytes) {
                (Some(SizeOp::Larger), Some(b)) => f.size > b,
                (Some(SizeOp::Smaller), Some(b)) => f.size < b,
                _ => true,
            }
            && (self.has_words.is_empty() && self.not_words.is_empty() || {
                let hay = all();
                (self.has_words.is_empty() || expr_matches(&self.has_words, false, &hay))
                    && (self.not_words.is_empty() || !groups(&self.not_words, false).iter().flatten().any(|t| hay.contains(t.as_str())))
            })
    }
}

/// Acciones de un filtro.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Actions {
    /// Saltar Recibidos (archivar).
    pub archive: bool,
    pub mark_read: bool,
    pub star: bool,
    pub label_id: Option<String>,
    /// Solo direcciones de la organización o de reenvío confirmadas.
    pub forward_to: Option<String>,
    /// A la Papelera.
    pub delete: bool,
    pub never_spam: bool,
    pub important: bool,
}

impl Actions {
    pub fn is_empty(&self) -> bool {
        !(self.archive || self.mark_read || self.star || self.label_id.is_some() || self.forward_to.is_some() || self.delete || self.never_spam || self.important)
    }
}

/// Lo que miran los filtros de un mensaje.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    pub from_addr: String,
    pub from_name: String,
    /// Para y CC.
    pub to: Vec<String>,
    pub subject: String,
    pub body: String,
    pub has_attachment: bool,
    pub size: i64,
}

impl Facts {
    pub fn from_parsed(p: &ParsedMail, size: usize) -> Self {
        Facts {
            from_addr: p.from_addr.clone(),
            from_name: p.from_name.clone().unwrap_or_default(),
            to: p.to.iter().chain(&p.cc).cloned().collect(),
            subject: p.subject.clone().unwrap_or_default(),
            body: p.text_body.clone().unwrap_or_else(|| p.snippet.clone()),
            has_attachment: p.has_attachments,
            size: size as i64,
        }
    }
}

/// Minúsculas y sin tildes (como el índice de búsqueda).
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

/// Grupos de alternativas: `a OR b c` → [[a, b], [c]]. Todos los grupos deben cumplirse.
fn groups(expr: &str, commas_are_or: bool) -> Vec<Vec<String>> {
    let mut toks: Vec<(String, bool)> = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut was_quoted = false;
    let flush = |cur: &mut String, was_quoted: &mut bool, toks: &mut Vec<(String, bool)>| {
        if !cur.is_empty() {
            toks.push((std::mem::take(cur), *was_quoted));
        }
        *was_quoted = false;
    };
    for c in expr.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                was_quoted = true;
            }
            ',' if commas_are_or && !quoted => {
                flush(&mut cur, &mut was_quoted, &mut toks);
                toks.push(("OR".into(), false));
            }
            c if c.is_whitespace() && !quoted => flush(&mut cur, &mut was_quoted, &mut toks),
            c => cur.push(c),
        }
    }
    flush(&mut cur, &mut was_quoted, &mut toks);
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut join = false;
    for (t, q) in toks {
        if !q && t == "OR" {
            join = !out.is_empty();
            continue;
        }
        let t = fold(t.trim());
        if t.is_empty() {
            continue;
        }
        match out.last_mut() {
            Some(g) if join => g.push(t),
            _ => out.push(vec![t]),
        }
        join = false;
    }
    out
}

fn expr_matches(expr: &str, commas_are_or: bool, hay: &str) -> bool {
    let g = groups(expr, commas_are_or);
    !g.is_empty() && g.iter().all(|alts| alts.iter().any(|t| hay.contains(t.as_str())))
}

// ---------- Utilidades de BD ----------

pub async fn user_for_mailbox(db: &Db, mailbox_id: &str) -> Result<Option<User>, sqlx::Error> {
    sqlx::query_as::<_, User>("SELECT id, email, name, is_admin, mailbox_id FROM users WHERE mailbox_id = ? AND disabled = 0")
        .bind(mailbox_id)
        .fetch_optional(db)
        .await
}

#[derive(Debug, Clone)]
pub struct StoredFilter {
    pub id: String,
    pub criteria: Criteria,
    pub actions: Actions,
}

pub async fn load_filters(db: &Db, user_id: &str) -> Result<Vec<StoredFilter>, sqlx::Error> {
    let rows: Vec<(String, String, String)> = sqlx::query_as("SELECT id, criteria, actions FROM mail_filters WHERE user_id = ? ORDER BY created_at, id")
        .bind(user_id)
        .fetch_all(db)
        .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, c, a)| Some(StoredFilter { id, criteria: serde_json::from_str(&c).ok()?, actions: serde_json::from_str(&a).ok()? }))
        .collect())
}

pub async fn is_blocked(db: &Db, user_id: &str, sender: &str) -> Result<bool, sqlx::Error> {
    let sender = util::normalize_address(sender);
    if sender.is_empty() {
        return Ok(false);
    }
    let domain = util::domain_of(&sender).map(|d| format!("@{d}")).unwrap_or_default();
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM blocked_senders WHERE user_id = ? AND (address = ? OR address = ?))")
        .bind(user_id)
        .bind(&sender)
        .bind(&domain)
        .fetch_one(db)
        .await
}

/// ¿Puede este usuario reenviar a `addr`? Sí si es una dirección de la organización (no la suya)
/// o una dirección de reenvío confirmada.
pub async fn forward_allowed(db: &Db, user: &User, addr: &str) -> anyhow::Result<bool> {
    let addr = util::normalize_address(addr);
    if addr.is_empty() || addr == user.email.to_lowercase() || !util::valid_address(&addr) {
        return Ok(false);
    }
    let verified: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM forwarding_addresses WHERE user_id = ? AND address = ? AND status = 'verified')")
        .bind(&user.id)
        .bind(&addr)
        .fetch_one(db)
        .await?;
    if verified {
        return Ok(true);
    }
    Ok(match Directory::new(db.clone()).check_recipient(&addr).await? {
        RcptCheck::Accept(mbs) => !mbs.iter().all(|m| *m == user.mailbox_id),
        _ => false,
    })
}

// ---------- Cabeceras de correo automático / masivo ----------

#[derive(Debug, Default, Clone)]
pub struct HeadInfo {
    /// `Auto-Submitted` distinto de `no`.
    pub auto_submitted: bool,
    /// `Precedence: bulk | list | junk`.
    pub bulk: bool,
    /// Alguna cabecera `List-*`.
    pub list: bool,
    /// `X-Auto-Response-Suppress: All | OOF | AutoReply`.
    pub suppress: bool,
    /// Valores de `X-RustMail-Forwarded-For` (y de la antigua `X-Orbita-Forwarded-For`): saltos de reenvío.
    pub forwarded_for: Vec<String>,
    pub message_id: Option<String>,
}

pub fn head_info(raw: &[u8]) -> HeadInfo {
    let mut h = HeadInfo::default();
    let Some(msg) = MessageParser::default().parse_headers(raw) else { return h };
    for (name, value) in msg.headers_raw() {
        let n = name.to_ascii_lowercase();
        let v = value.trim().to_ascii_lowercase();
        match n.as_str() {
            "auto-submitted" => h.auto_submitted |= !v.is_empty() && v != "no",
            "precedence" => h.bulk |= matches!(v.as_str(), "bulk" | "list" | "junk"),
            "x-auto-response-suppress" => h.suppress |= ["all", "oof", "autoreply"].iter().any(|k| v.split(',').any(|p| p.trim() == *k)),
            "x-rustmail-forwarded-for" | "x-orbita-forwarded-for" => h.forwarded_for.push(v),
            n if n.starts_with("list-") => h.list = true,
            _ => {}
        }
    }
    h.message_id = msg.message_id().map(str::to_string);
    h
}

/// ¿Parece una dirección que no admite respuestas (no-reply, rebotes, robots del sistema)?
pub fn is_robot_address(addr: &str) -> bool {
    let local = addr.split('@').next().unwrap_or("").to_ascii_lowercase();
    let squashed: String = local.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    squashed.starts_with("noreply")
        || squashed.starts_with("donotreply")
        || squashed.starts_with("bounce")
        || squashed.starts_with("mailerdaemon")
        || matches!(squashed.as_str(), "postmaster" | "listserv" | "majordomo")
        || local.starts_with("owner-")
        || local.ends_with("-request")
}

// ---------- Entrega con reglas (enganche de `ingest`) ----------

/// Guarda el mensaje en el buzón del destinatario aplicando las reglas de su usuario.
pub async fn deliver(ing: &Ingestor, job: &InboundJob, rcpt: &InboundRecipient, p: &ParsedMail, v: &AuthVerdict, raw: &[u8]) -> Result<(), IngestError> {
    // Reintento de un trabajo ya hecho: las reglas ya se aplicaron (y no hay que reenviar dos veces).
    let done: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM messages WHERE mailbox_id = ?1 AND (blob_key = ?2 OR src_blob = ?2))")
        .bind(&rcpt.mailbox_id)
        .bind(&job.blob_key)
        .fetch_one(&ing.db)
        .await?;
    if done {
        return Ok(());
    }
    // Alias aleatorio («Ocultar mi correo»): si está desactivado, se descarta sin avisar (y cuenta como bloqueado).
    let hidden_alias = match crate::hidden_alias::on_deliver(&ing.db, &rcpt.address, &rcpt.mailbox_id).await? {
        crate::hidden_alias::Delivery::Drop => return Ok(()),
        crate::hidden_alias::Delivery::Deliver(id) => Some(id),
        crate::hidden_alias::Delivery::NotAlias => None,
    };
    let Some(user) = user_for_mailbox(&ing.db, &rcpt.mailbox_id).await? else {
        ing.store(job, &rcpt.mailbox_id, p, v, &StoreOpts::inbound()).await?;
        return Ok(());
    };

    let facts = Facts::from_parsed(p, job.size);
    // Bóveda: solo filtros de cabeceras de encaminamiento (remitente, destinatario, adjuntos, tamaño).
    let vault = crate::vault::is_vault_mailbox(&ing.db, &rcpt.mailbox_id).await;
    crate::vault::observe_autocrypt(&ing.db, &user, &p.from_addr, &v.dmarc, raw).await;
    let mut acts = Actions::default();
    let mut labels: Vec<String> = Vec::new();
    let mut forwards: Vec<String> = Vec::new();
    for f in load_filters(&ing.db, &user.id).await? {
        if (vault && crate::vault::filter_uses_content(&f.criteria)) || !f.criteria.matches(&facts) {
            continue;
        }
        let a = f.actions;
        acts.archive |= a.archive;
        acts.mark_read |= a.mark_read;
        acts.star |= a.star;
        acts.delete |= a.delete;
        acts.never_spam |= a.never_spam;
        acts.important |= a.important;
        labels.extend(a.label_id);
        forwards.extend(a.forward_to);
    }
    let blocked = is_blocked(&ing.db, &user.id, &p.from_addr).await?;

    let mut folder = "inbox";
    if acts.archive {
        folder = "archive";
    }
    if acts.delete {
        folder = "trash";
    }
    if blocked && !acts.never_spam {
        folder = "spam";
    }
    let (message_id, thread_id) = ing.store(job, &rcpt.mailbox_id, p, v, &StoreOpts { folder, is_read: acts.mark_read, thread_hint: None }).await?;
    if let Some(alias_id) = &hidden_alias {
        crate::hidden_alias::record_delivery(&ing.db, alias_id, &message_id).await?;
    }

    let (muted, snoozed): (bool, Option<i64>) = sqlx::query_as("SELECT muted, snoozed_until FROM threads WHERE id = ?").bind(&thread_id).fetch_one(&ing.db).await?;
    if folder == "inbox" && muted {
        folder = "archive";
        set_folder(&ing.db, &message_id, folder).await?;
    }
    if folder == "inbox" && snoozed.is_some() {
        // Una respuesta nueva despierta la conversación, como en el correo web habitual.
        unsnooze(&ing.db, &rcpt.mailbox_id, &thread_id, Some(util::now())).await?;
    }
    if acts.star {
        sqlx::query("UPDATE messages SET is_starred = 1 WHERE id = ?").bind(&message_id).execute(&ing.db).await?;
    }
    for label in &labels {
        sqlx::query("INSERT INTO thread_labels (thread_id, label_id) SELECT ?, id FROM labels WHERE id = ? AND user_id = ? ON CONFLICT DO NOTHING")
            .bind(&thread_id)
            .bind(label)
            .bind(&user.id)
            .execute(&ing.db)
            .await?;
    }
    if acts.important {
        sqlx::query("UPDATE threads SET important = 1 WHERE id = ?").bind(&thread_id).execute(&ing.db).await?;
    }

    if folder != "spam" && folder != "trash" {
        let head = head_info(raw);
        // Reenvío automático de toda la cuenta.
        let auto: Option<(String, String)> = sqlx::query_as(
            "SELECT f.address, f.disposition FROM mail_forwarding f JOIN forwarding_addresses a ON a.user_id = f.user_id AND a.address = f.address
             WHERE f.user_id = ? AND f.enabled = 1 AND a.status = 'verified'",
        )
        .bind(&user.id)
        .fetch_optional(&ing.db)
        .await?;
        if let Some((addr, _)) = &auto {
            forwards.push(addr.clone());
        }
        let targets: BTreeSet<String> = forwards.iter().map(|a| util::normalize_address(a)).filter(|a| !a.is_empty()).collect();
        for target in targets {
            match forward_allowed(&ing.db, &user, &target).await {
                Ok(true) => {
                    if let Err(e) = forward_copy(ing, &user, raw, &head, &target).await {
                        warn!(error = %e, user = user.email, "no se pudo reenviar");
                    }
                }
                Ok(false) => warn!(user = user.email, target, "reenvío a una dirección no permitida: se omite"),
                Err(e) => warn!(error = %e, "no se pudo comprobar el reenvío"),
            }
        }
        if let Some((_, disposition)) = auto {
            match disposition.as_str() {
                "read" => mark_read(&ing.db, &message_id, &thread_id).await?,
                "archive" if folder == "inbox" => set_folder(&ing.db, &message_id, "archive").await?,
                "trash" => set_folder(&ing.db, &message_id, "trash").await?,
                _ => {}
            }
        }
        if let Err(e) = vacation_reply(ing, &user, p, &head, job, &thread_id).await {
            warn!(error = %e, user = user.email, "no se pudo enviar la respuesta automática");
        }
    }
    if folder == "inbox" && !vault {
        // Clasificación con IA: solo se encola; la recepción nunca espera al modelo.
        crate::ai_triage::after_deliver(&ing.db, &user, &message_id, &p.from_addr).await;
    }
    ing.events.mail(&rcpt.mailbox_id);
    Ok(())
}

async fn set_folder(db: &Db, message_id: &str, folder: &str) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE messages SET folder = ? WHERE id = ?").bind(folder).bind(message_id).execute(db).await?;
    Ok(())
}

async fn mark_read(db: &Db, message_id: &str, thread_id: &str) -> Result<(), sqlx::Error> {
    let res = sqlx::query("UPDATE messages SET is_read = 1 WHERE id = ? AND is_read = 0").bind(message_id).execute(db).await?;
    if res.rows_affected() > 0 {
        sqlx::query("UPDATE threads SET unread_count = MAX(unread_count - 1, 0) WHERE id = ?").bind(thread_id).execute(db).await?;
    }
    Ok(())
}

// ---------- Envío interno de MIME ya construido ----------

/// Entrega `raw` a estos destinatarios: los de la organización por la cola de entrada, el resto por el relay.
pub async fn dispatch_raw(ing: &Ingestor, envelope_from: &str, raw: &[u8], rcpts: &[String]) -> anyhow::Result<()> {
    let queue = Queue::new(ing.db.clone());
    let dir = Directory::new(ing.db.clone());
    let mut local: Vec<InboundRecipient> = Vec::new();
    let mut external: Vec<String> = Vec::new();
    for a in rcpts {
        let a = util::normalize_address(a);
        match dir.check_recipient(&a).await? {
            RcptCheck::Accept(mbs) => {
                for mailbox_id in mbs {
                    if !local.iter().any(|r| r.mailbox_id == mailbox_id) {
                        local.push(InboundRecipient { address: a.clone(), mailbox_id });
                    }
                }
            }
            RcptCheck::UnknownUser => warn!(rcpt = a, "destinatario inexistente en la organización: se omite"),
            RcptCheck::RelayDenied => {
                if !external.contains(&a) {
                    external.push(a);
                }
            }
        }
    }
    if local.is_empty() && external.is_empty() {
        return Ok(());
    }
    let blob_key = ing.blobs.put(raw).await?;
    if !local.is_empty() {
        let job = InboundJob {
            blob_key: blob_key.clone(),
            size: raw.len(),
            remote_ip: "127.0.0.1".into(),
            helo: util::domain_of(envelope_from).unwrap_or_else(|| "localhost".into()),
            envelope_from: envelope_from.to_string(),
            recipients: local,
            received_at: util::now(),
            trusted: true,
        };
        queue.enqueue(INBOUND_JOB, &job).await?;
    }
    if !external.is_empty() {
        queue.enqueue(OUTBOUND_JOB, &OutboundJob { blob_key, from: envelope_from.to_string(), recipients: external }).await?;
    }
    Ok(())
}

/// Reenvía el MIME original (intacto) con una cabecera de traza que corta los bucles.
async fn forward_copy(ing: &Ingestor, user: &User, raw: &[u8], head: &HeadInfo, target: &str) -> anyhow::Result<()> {
    if head.forwarded_for.len() >= MAX_FORWARD_HOPS || head.forwarded_for.iter().any(|h| h.contains(target)) {
        warn!(user = user.email, target, "reenvío omitido: el mensaje ya pasó por aquí (posible bucle)");
        return Ok(());
    }
    // Cabecera escrita a mano: los dos valores pasan por util::header_safe (sin CR/LF).
    let mut out = format!("{FORWARD_HEADER}: {} {}\r\n", util::header_safe(&user.email.to_lowercase()), util::header_safe(target)).into_bytes();
    out.extend_from_slice(raw);
    dispatch_raw(ing, &user.email, &out, &[target.to_string()]).await?;
    info!(user = user.email, target, "mensaje reenviado");
    Ok(())
}

/// Construye un mensaje sencillo (texto y, si hay, HTML) con cabeceras extra al principio.
pub fn build_mime(
    from_name: &str,
    from: &str,
    to: &str,
    subject: &str,
    text: &str,
    html: Option<&str>,
    in_reply_to: Option<&str>,
    extra_headers: &[(&str, &str)],
) -> anyhow::Result<Vec<u8>> {
    use lettre::message::{header::ContentType, Mailbox, MultiPart};
    let domain = util::domain_of(from).unwrap_or_else(|| "localhost".into());
    // Nombre, asunto e ids pueden venir de un correo recibido: sin saltos de línea y con ids válidos.
    let from_mb = Mailbox::new(Some(util::header_safe(from_name)).filter(|n| !n.trim().is_empty()), from.parse()?);
    let mut b = lettre::Message::builder()
        .from(from_mb)
        .to(to.parse::<Mailbox>()?)
        .subject(util::header_safe(subject))
        .message_id(Some(format!("<{}@{}>", util::new_id("m"), domain)));
    if let Some(id) = in_reply_to.and_then(util::msg_id_header) {
        b = b.in_reply_to(id.clone()).references(id);
    }
    let msg = match html {
        Some(h) if !h.trim().is_empty() => b.multipart(MultiPart::alternative_plain_html(text.to_string(), h.to_string()))?,
        _ => b.header(ContentType::TEXT_PLAIN).body(text.to_string())?,
    };
    let mut out = Vec::new();
    for (k, v) in extra_headers {
        // Nombre: solo caracteres de campo (RFC 5322 §3.6.8); valor: sin CR/LF ni controles.
        let k: String = k.chars().filter(|c| c.is_ascii_graphic() && *c != ':').collect();
        if !k.is_empty() {
            out.extend_from_slice(format!("{k}: {}\r\n", util::header_safe(v)).as_bytes());
        }
    }
    out.extend_from_slice(&msg.formatted());
    Ok(out)
}

// ---------- Respuesta automática ----------

#[derive(Debug, Clone, Default, Serialize, Deserialize, sqlx::FromRow)]
pub struct Vacation {
    pub enabled: bool,
    pub starts_at: Option<i64>,
    pub ends_at: Option<i64>,
    pub subject: String,
    pub html: String,
    pub text: String,
    pub contacts_only: bool,
    pub internal_only: bool,
}

impl Vacation {
    pub fn active_at(&self, now: i64) -> bool {
        self.enabled && self.starts_at.is_none_or(|s| now >= s) && self.ends_at.is_none_or(|e| now < e)
    }
}

pub async fn load_vacation(db: &Db, user_id: &str) -> Result<Vacation, sqlx::Error> {
    Ok(sqlx::query_as::<_, Vacation>(
        "SELECT enabled, starts_at, ends_at, subject, html, text, contacts_only, internal_only FROM mail_vacation WHERE user_id = ?",
    )
    .bind(user_id)
    .fetch_optional(db)
    .await?
    .unwrap_or_default())
}

/// Responde (como mucho una vez cada 4 días por remitente) si la respuesta automática está activa y
/// el mensaje no es automático, masivo ni de una lista. Devuelve si se respondió.
async fn vacation_reply(ing: &Ingestor, user: &User, p: &ParsedMail, head: &HeadInfo, job: &InboundJob, thread_id: &str) -> anyhow::Result<bool> {
    let vac = load_vacation(&ing.db, &user.id).await?;
    let now = util::now();
    if !vac.active_at(now) {
        return Ok(false);
    }
    let sender = util::normalize_address(&p.from_addr);
    let envelope = util::normalize_address(&job.envelope_from);
    // RFC 3834: nunca a rebotes (remitente de sobre vacío), a correo automático, masivo o de listas.
    if sender.is_empty()
        || envelope.is_empty()
        || sender == user.email.to_lowercase()
        || head.auto_submitted
        || head.bulk
        || head.list
        || head.suppress
        || p.has_unsubscribe
        || p.category == crate::category::Category::Promotions
        || is_robot_address(&sender)
        || is_robot_address(&envelope)
    {
        return Ok(false);
    }
    if vac.internal_only {
        let domain = util::domain_of(&sender).unwrap_or_default();
        let ours: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM domains WHERE name = ?)").bind(&domain).fetch_one(&ing.db).await?;
        if !ours {
            return Ok(false);
        }
    }
    if vac.contacts_only {
        // Contactos = personas a las que este usuario ha escrito alguna vez.
        let known: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM messages WHERE mailbox_id = ?1 AND folder = 'sent'
               AND (',' || to_addrs || ',' LIKE '%,' || ?2 || ',%' OR ',' || COALESCE(cc_addrs, '') || ',' LIKE '%,' || ?2 || ',%'))",
        )
        .bind(&user.mailbox_id)
        .bind(&sender)
        .fetch_one(&ing.db)
        .await?;
        if !known {
            return Ok(false);
        }
    }
    // Reserva atómica del hueco de 4 días: dos entregas simultáneas no responden dos veces.
    let claimed = sqlx::query(
        "INSERT INTO vacation_replies (user_id, sender, replied_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(user_id, sender) DO UPDATE SET replied_at = excluded.replied_at WHERE vacation_replies.replied_at <= ?3 - ?4",
    )
    .bind(&user.id)
    .bind(&sender)
    .bind(now)
    .bind(VACATION_INTERVAL)
    .execute(&ing.db)
    .await?
    .rows_affected()
        > 0;
    if !claimed {
        return Ok(false);
    }

    let reply_to = p.reply_to.first().cloned().unwrap_or_else(|| sender.clone());
    let subject = if vac.subject.trim().is_empty() {
        let orig = p.subject.clone().unwrap_or_default();
        if orig.to_lowercase().starts_with("re:") { orig } else { format!("Re: {orig}") }
    } else {
        vac.subject.clone()
    };
    let raw = build_mime(
        &user.name,
        &user.email,
        &reply_to,
        &subject,
        &vac.text,
        Some(vac.html.as_str()).filter(|h| !h.trim().is_empty()),
        p.message_id.as_deref(),
        &[("Auto-Submitted", "auto-replied"), ("X-Auto-Response-Suppress", "All")],
    )?;
    dispatch_raw(ing, &user.email, &raw, std::slice::from_ref(&reply_to)).await?;

    // Copia en Enviados, dentro de la misma conversación.
    if let Some(parsed) = crate::ingest::parse_mail(&raw) {
        let key = ing.blobs.put(&raw).await?;
        let copy = InboundJob {
            blob_key: key,
            size: raw.len(),
            remote_ip: "127.0.0.1".into(),
            helo: "localhost".into(),
            envelope_from: user.email.clone(),
            recipients: vec![],
            received_at: util::now(),
            trusted: true,
        };
        let verdict = AuthVerdict { spf: "pass".into(), dkim: "pass".into(), dmarc: "pass".into() };
        let opts = StoreOpts { folder: "sent", is_read: true, thread_hint: Some(thread_id.to_string()) };
        ing.store(&copy, &user.mailbox_id, &parsed, &verdict, &opts).await.map_err(|e| anyhow::anyhow!("{e}"))?;
    }
    info!(user = user.email, to = reply_to, "respuesta automática enviada");
    Ok(true)
}

// ---------- Posponer ----------

/// Pospone conversaciones hasta `until`: sus mensajes de Recibidos pasan a `snoozed`. Si la conversación
/// no estaba en Recibidos (p. ej. archivada), se pospone su último mensaje recibido. Devuelve cuántas.
pub async fn snooze(db: &Db, mailbox_id: &str, thread_ids: &[String], until: i64) -> Result<usize, sqlx::Error> {
    let mut tx = db.begin().await?;
    let mut n = 0;
    for id in thread_ids {
        let moved = sqlx::query("UPDATE messages SET folder = 'snoozed' WHERE thread_id = ? AND mailbox_id = ? AND folder = 'inbox'")
            .bind(id)
            .bind(mailbox_id)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        if moved == 0 {
            sqlx::query(
                "UPDATE messages SET folder = 'snoozed' WHERE id = (SELECT id FROM messages WHERE thread_id = ?1 AND mailbox_id = ?2
                   AND folder IN ('archive', 'snoozed') ORDER BY received_at DESC LIMIT 1)",
            )
            .bind(id)
            .bind(mailbox_id)
            .execute(&mut *tx)
            .await?;
        }
        n += sqlx::query("UPDATE threads SET snoozed_until = ?, resurfaced_at = NULL WHERE id = ? AND mailbox_id = ?")
            .bind(until)
            .bind(id)
            .bind(mailbox_id)
            .execute(&mut *tx)
            .await?
            .rows_affected() as usize;
    }
    tx.commit().await?;
    Ok(n)
}

/// Devuelve a Recibidos lo pospuesto de una conversación. Con `resurface_at`, la sube al principio de la
/// lista como si hubiera llegado en ese instante.
pub async fn unsnooze(db: &Db, mailbox_id: &str, thread_id: &str, resurface_at: Option<i64>) -> Result<(), sqlx::Error> {
    let mut tx = db.begin().await?;
    sqlx::query("UPDATE messages SET folder = 'inbox' WHERE thread_id = ? AND mailbox_id = ? AND folder = 'snoozed'")
        .bind(thread_id)
        .bind(mailbox_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE threads SET snoozed_until = NULL, resurfaced_at = COALESCE(?, resurfaced_at) WHERE id = ? AND mailbox_id = ?")
        .bind(resurface_at)
        .bind(thread_id)
        .bind(mailbox_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// Devuelve a Recibidos (y marca como no leído su último mensaje) lo pospuesto cuya hora ya llegó.
pub async fn sweep_snoozed(db: &Db, events: &Events, now: i64) -> anyhow::Result<usize> {
    let due: Vec<(String, String)> = sqlx::query_as("SELECT id, mailbox_id FROM threads WHERE snoozed_until IS NOT NULL AND snoozed_until <= ? LIMIT 500")
        .bind(now)
        .fetch_all(db)
        .await?;
    for (thread_id, mailbox_id) in &due {
        unsnooze(db, mailbox_id, thread_id, Some(now)).await?;
        sqlx::query(
            "UPDATE messages SET is_read = 0 WHERE id = (SELECT id FROM messages WHERE thread_id = ? AND mailbox_id = ? AND folder = 'inbox' ORDER BY received_at DESC LIMIT 1)",
        )
        .bind(thread_id)
        .bind(mailbox_id)
        .execute(db)
        .await?;
        events.mail(mailbox_id);
    }
    if !due.is_empty() {
        info!(n = due.len(), "conversaciones pospuestas devueltas a Recibidos");
    }
    Ok(due.len())
}

/// Barrido periódico de lo pospuesto (cada 20 s).
pub async fn run_sweeper(db: Db, events: Events, mut shutdown: watch::Receiver<bool>) {
    loop {
        if *shutdown.borrow() {
            return;
        }
        if let Err(e) = sweep_snoozed(&db, &events, util::now()).await {
            warn!(error = %e, "error al devolver conversaciones pospuestas");
        }
        tokio::select! {
            _ = shutdown.changed() => return,
            _ = tokio::time::sleep(Duration::from_secs(20)) => {}
        }
    }
}

// ---------- Filtros sobre el correo existente ----------

/// Conversaciones (id, asunto) con algún mensaje que cumple los criterios, más recientes primero.
/// Mira hasta `EXISTING_SCAN_LIMIT` mensajes; nunca Papelera ni Enviados; Spam solo si `include_spam`.
pub async fn matching_threads(db: &Db, mailbox_id: &str, c: &Criteria, include_spam: bool) -> Result<Vec<(String, Option<String>)>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT m.thread_id, t.subject AS tsubject, m.from_addr, m.from_name, m.to_addrs, m.cc_addrs, m.subject, m.text_body, m.snippet,
                m.has_attachments, m.size, m.folder
         FROM messages m JOIN threads t ON t.id = m.thread_id
         WHERE m.mailbox_id = ? AND m.folder NOT IN ('trash', 'sent')
         ORDER BY m.received_at DESC LIMIT ?",
    )
    .bind(mailbox_id)
    .bind(EXISTING_SCAN_LIMIT)
    .fetch_all(db)
    .await?;
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for r in rows {
        if !include_spam && r.get::<String, _>("folder") == "spam" {
            continue;
        }
        let tid: String = r.get("thread_id");
        if seen.contains(&tid) {
            continue;
        }
        let split = |v: Option<String>| -> Vec<String> { v.unwrap_or_default().split(',').filter(|s| !s.is_empty()).map(str::to_string).collect() };
        let mut to = split(r.get("to_addrs"));
        to.extend(split(r.get("cc_addrs")));
        let f = Facts {
            from_addr: r.get("from_addr"),
            from_name: r.get::<Option<String>, _>("from_name").unwrap_or_default(),
            to,
            subject: r.get::<Option<String>, _>("subject").unwrap_or_default(),
            body: r.get::<Option<String>, _>("text_body").or_else(|| r.get("snippet")).unwrap_or_default(),
            has_attachment: r.get::<bool, _>("has_attachments"),
            size: r.get("size"),
        };
        if c.matches(&f) {
            seen.insert(tid.clone());
            out.push((tid, r.get("tsubject")));
        }
    }
    Ok(out)
}

/// Aplica las acciones (salvo reenviar) a las conversaciones existentes que cumplen los criterios.
pub async fn apply_existing(db: &Db, user: &User, c: &Criteria, a: &Actions) -> anyhow::Result<usize> {
    let threads = matching_threads(db, &user.mailbox_id, c, a.never_spam).await?;
    let mut tx = db.begin().await?;
    let mb = &user.mailbox_id;
    for (id, _) in &threads {
        let run = |sql: &'static str| sqlx::query(sql).bind(id.clone()).bind(mb.clone());
        if a.never_spam {
            run("UPDATE messages SET folder = 'inbox' WHERE thread_id = ? AND mailbox_id = ? AND folder = 'spam'").execute(&mut *tx).await?;
        }
        if a.delete {
            run("UPDATE messages SET folder = 'trash' WHERE thread_id = ? AND mailbox_id = ?").execute(&mut *tx).await?;
        } else if a.archive {
            run("UPDATE messages SET folder = 'archive' WHERE thread_id = ? AND mailbox_id = ? AND folder = 'inbox'").execute(&mut *tx).await?;
        }
        if a.mark_read {
            run("UPDATE messages SET is_read = 1 WHERE thread_id = ? AND mailbox_id = ?").execute(&mut *tx).await?;
            sqlx::query("UPDATE threads SET unread_count = 0 WHERE id = ?").bind(id).execute(&mut *tx).await?;
        }
        if a.star {
            run("UPDATE messages SET is_starred = 1 WHERE id = (SELECT id FROM messages WHERE thread_id = ? AND mailbox_id = ? ORDER BY received_at DESC LIMIT 1)")
                .execute(&mut *tx)
                .await?;
        }
        if let Some(label) = &a.label_id {
            sqlx::query("INSERT INTO thread_labels (thread_id, label_id) SELECT ?, id FROM labels WHERE id = ? AND user_id = ? ON CONFLICT DO NOTHING")
                .bind(id)
                .bind(label)
                .bind(&user.id)
                .execute(&mut *tx)
                .await?;
        }
        if a.important {
            sqlx::query("UPDATE threads SET important = 1 WHERE id = ? AND mailbox_id = ?").bind(id).bind(mb).execute(&mut *tx).await?;
        }
        sqlx::query("INSERT INTO changes (mailbox_id, entity, entity_id, op, at) VALUES (?, 'thread', ?, 'updated', ?)")
            .bind(mb)
            .bind(id)
            .bind(util::now())
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(threads.len())
}

// ---------- HTML de la respuesta automática ----------

/// HTML seguro para enviar: solo formato básico (negrita, cursiva, listas, enlaces).
pub fn clean_rich_html(html: &str) -> String {
    let mut b = ammonia::Builder::default();
    b.tags(["b", "strong", "i", "em", "u", "s", "p", "br", "div", "span", "ul", "ol", "li", "a", "blockquote"].into_iter().collect());
    b.url_schemes(["http", "https", "mailto"].into_iter().collect());
    b.clean(html).to_string()
}

/// Texto plano alternativo a partir del HTML (saltos de línea en bloques, sin etiquetas).
pub fn html_to_text(html: &str) -> String {
    let mut out = String::new();
    let mut tag = String::new();
    let mut in_tag = false;
    for c in html.chars() {
        match (in_tag, c) {
            (false, '<') => {
                in_tag = true;
                tag.clear();
            }
            (true, '>') => {
                in_tag = false;
                let name = tag.trim_start_matches('/').split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("").to_ascii_lowercase();
                if matches!(name.as_str(), "br" | "p" | "div" | "li" | "blockquote" | "ul" | "ol") && !out.ends_with('\n') {
                    out.push('\n');
                }
                if name == "li" && !tag.starts_with('/') {
                    out.push_str("• ");
                }
            }
            (true, c) => tag.push(c),
            (false, c) => out.push(c),
        }
    }
    let out = out.replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&");
    out.lines().map(str::trim_end).collect::<Vec<_>>().join("\n").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts {
        Facts {
            from_addr: "ana@cliente.example".into(),
            from_name: "Ana Pérez".into(),
            to: vec!["ventas@rustmail.test".into()],
            subject: "Factura de diciembre".into(),
            body: "Adjunto la factura. Gracias.".into(),
            has_attachment: true,
            size: 2_000_000,
        }
    }

    #[test]
    fn criteria_matching() {
        let f = facts();
        let c = |c: Criteria| c.matches(&f);
        assert!(c(Criteria { from: "ana@cliente.example".into(), ..Default::default() }));
        assert!(c(Criteria { from: "perez".into(), ..Default::default() }), "sin tildes");
        assert!(c(Criteria { from: "bob@x.com, cliente.example".into(), ..Default::default() }), "coma = OR");
        assert!(!c(Criteria { from: "bob@x.com".into(), ..Default::default() }));
        assert!(c(Criteria { subject: "factura".into(), has_attachment: true, ..Default::default() }));
        assert!(c(Criteria { has_words: "\"la factura\" gracias".into(), ..Default::default() }));
        assert!(c(Criteria { has_words: "pedido OR factura".into(), ..Default::default() }));
        assert!(!c(Criteria { has_words: "pedido".into(), ..Default::default() }));
        assert!(!c(Criteria { subject: "factura".into(), not_words: "gracias".into(), ..Default::default() }));
        assert!(c(Criteria { size_op: Some(SizeOp::Larger), size_bytes: Some(1_000_000), ..Default::default() }));
        assert!(!c(Criteria { size_op: Some(SizeOp::Smaller), size_bytes: Some(1_000_000), ..Default::default() }));
        assert!(Criteria::default().normalized().is_err());
        assert!(Criteria { size_op: Some(SizeOp::Larger), ..Default::default() }.normalized().is_err());
    }

    #[test]
    fn robots_and_headers() {
        assert!(is_robot_address("no-reply@x.com"));
        assert!(is_robot_address("NoReply@x.com"));
        assert!(is_robot_address("MAILER-DAEMON@x.com"));
        assert!(is_robot_address("lista-request@x.com"));
        assert!(!is_robot_address("ana@x.com"));
        let h = head_info(b"From: a@b.com\r\nAuto-Submitted: auto-generated\r\nList-Id: <x>\r\nX-RustMail-Forwarded-For: a@b c@d\r\n\r\nhola");
        assert!(h.auto_submitted && h.list && h.forwarded_for.len() == 1);
        // Los saltos con la cabecera antigua cuentan igual (bucles con instalaciones anteriores).
        let h = head_info(b"From: a@b.com\r\nX-Orbita-Forwarded-For: a@b c@d\r\nX-RustMail-Forwarded-For: c@d e@f\r\n\r\nhola");
        assert_eq!(h.forwarded_for, vec!["a@b c@d", "c@d e@f"]);
        assert!(LEGACY_FORWARD_HEADER.eq_ignore_ascii_case("x-orbita-forwarded-for"));
        let h = head_info(b"From: a@b.com\r\nAuto-Submitted: no\r\nPrecedence: bulk\r\n\r\nhola");
        assert!(!h.auto_submitted && h.bulk);
    }

    #[test]
    fn rich_html() {
        let html = clean_rich_html(r#"<p onclick="x()">Hola <b>equipo</b><script>alert(1)</script></p><ul><li>uno</li></ul><a href="javascript:x">y</a>"#);
        assert!(!html.contains("script") && !html.contains("onclick") && !html.contains("javascript"));
        assert_eq!(html_to_text("<p>Hola <b>equipo</b></p><ul><li>uno</li></ul>"), "Hola equipo\n• uno");
    }
}
