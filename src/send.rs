//! Envío. Se construye el MIME, se guarda la copia en "Enviados" y se entrega:
//! - destinatarios de la organización → cola de entrada (entrega local, confiable);
//! - destinatarios externos → cola de salida, que entrega vía relay SMTP con reintentos.

use crate::{
    auth::AuthVerdict,
    directory::{Directory, RcptCheck},
    ingest::{parse_mail, Ingestor, StoreOpts},
    queue::Queue,
    settings::{self, Security},
    smtp::{InboundJob, InboundRecipient, INBOUND_JOB},
    threading,
    users::User,
    util,
};
use lettre::{
    address::Envelope,
    message::{header::ContentType, Attachment, Mailbox, MultiPart, SinglePart},
    transport::smtp::authentication::Credentials,
    AsyncSmtpTransport, AsyncTransport, Tokio1Executor,
};
use std::time::Duration;
use serde::{Deserialize, Serialize};

pub const OUTBOUND_JOB: &str = "outbound";

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SendRequest {
    pub to: Vec<String>,
    #[serde(default)]
    pub cc: Vec<String>,
    #[serde(default)]
    pub bcc: Vec<String>,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub text: String,
    pub html: Option<String>,
    pub reply_to_message_id: Option<String>,
    /// Remitente: la dirección principal (por defecto) o un alias que entrega en mi buzón.
    #[serde(default)]
    pub from: Option<String>,
    /// Ids de archivos subidos (`POST /api/mail/uploads`) que se adjuntan, en orden.
    #[serde(default)]
    pub attachments: Vec<String>,
    /// Tamaño máximo del MIME resultante (lo pone la API con `max_message_bytes`).
    #[serde(skip)]
    pub max_bytes: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SendResult {
    pub message_id: String,
    pub thread_id: String,
    /// Destinatarios externos en cola de salida.
    pub external: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutboundJob {
    pub blob_key: String,
    pub from: String,
    pub recipients: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum SendError {
    #[error("{0}")]
    Invalid(String),
    /// Límite de ritmo de la organización (tiempo entre envíos o cupo diario): HTTP 429. `retry_after`:
    /// segundos hasta que se pueda volver a enviar (`None` si esperar no basta, p. ej. un mensaje con más
    /// destinatarios que todo el cupo diario).
    #[error("{msg}")]
    RateLimited { msg: String, retry_after: Option<i64> },
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

fn invalid(msg: impl Into<String>) -> SendError {
    SendError::Invalid(msg.into())
}

/// Direcciones con las que el usuario puede enviar: la suya y los alias que le entregan correo.
pub async fn sender_addresses(db: &crate::db::Db, user: &User) -> anyhow::Result<Vec<String>> {
    let mut out = vec![util::normalize_address(&user.email)];
    let aliases: Vec<String> = sqlx::query_scalar(
        "SELECT a.address FROM aliases a JOIN alias_targets t ON t.alias_id = a.id WHERE t.user_id = ? ORDER BY a.address",
    )
    .bind(&user.id)
    .fetch_all(db)
    .await?;
    // Alias aleatorios activos («Ocultar mi correo»).
    let hidden = crate::hidden_alias::sender_aliases(db, &user.id).await?;
    for a in aliases.into_iter().chain(hidden) {
        let a = util::normalize_address(&a);
        if !out.contains(&a) {
            out.push(a);
        }
    }
    Ok(out)
}

/// Remitente pedido → dirección validada (o error si no es suya ni un alias suyo).
pub async fn resolve_from(db: &crate::db::Db, user: &User, wanted: Option<&str>) -> Result<String, SendError> {
    let own = util::normalize_address(&user.email);
    let Some(w) = wanted.map(util::normalize_address).filter(|w| !w.is_empty()) else { return Ok(own) };
    if w == own || sender_addresses(db, user).await?.contains(&w) {
        Ok(w)
    } else {
        Err(invalid(format!("No puedes enviar como {w}: solo con tu dirección o con un alias que te entregue correo")))
    }
}

/// Adjunto ya leído del almacén.
struct OutAttachment {
    filename: String,
    content_type: String,
    data: Vec<u8>,
}

async fn load_attachments(ing: &Ingestor, user: &User, ids: &[String]) -> Result<Vec<OutAttachment>, SendError> {
    if ids.len() > 50 {
        return Err(invalid("Demasiados adjuntos (máximo 50)"));
    }
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let row: Option<(String, String, String)> = sqlx::query_as("SELECT filename, content_type, blob_key FROM compose_uploads WHERE id = ? AND user_id = ?")
            .bind(id)
            .bind(&user.id)
            .fetch_optional(&ing.db)
            .await
            .map_err(anyhow::Error::from)?;
        let (filename, content_type, key) = row.ok_or_else(|| invalid("Un archivo adjunto ya no existe. Vuelve a adjuntarlo."))?;
        out.push(OutAttachment { filename, content_type, data: ing.blobs.get(&key).await? });
    }
    Ok(out)
}

/// Mensaje listo para guardar y entregar: MIME construido y destinatarios clasificados.
struct Prepared {
    raw: Vec<u8>,
    from_addr: String,
    domain: String,
    parent_thread: Option<String>,
    local: Vec<InboundRecipient>,
    external: Vec<String>,
}

/// Comprueba que el envío es posible (destinatarios, remitente, adjuntos, tamaño) sin guardar nada.
/// Para el envío diferido: los errores salen al pulsar «Enviar», no cuando vence el plazo.
pub async fn validate(ing: &Ingestor, user: &User, req: &SendRequest) -> Result<(), SendError> {
    prepare(ing, user, req).await.map(|_| ())
}

pub async fn send_message(ing: &Ingestor, queue: &Queue, user: &User, req: SendRequest) -> Result<SendResult, SendError> {
    Ok(send_message_ext(ing, queue, user, req, false).await?.result)
}

/// Lo que [`send_message_ext`] deja hecho (para el correo protegido y la caducidad, ver `crate::protected`).
#[derive(Debug, Clone)]
pub struct SentInfo {
    pub result: SendResult,
    /// MIME compartido por la copia de Enviados y las de los destinatarios de la organización.
    pub blob_key: String,
    pub from_addr: String,
    /// Destinatarios externos que NO se han puesto en la cola de salida (`hold_external`).
    pub held_external: Vec<String>,
}

/// Como [`send_message`]; con `hold_external` los destinatarios externos no reciben el MIME: se devuelven
/// para que quien llama les mande otra cosa (el aviso de un mensaje protegido).
pub async fn send_message_ext(ing: &Ingestor, queue: &Queue, user: &User, req: SendRequest, hold_external: bool) -> Result<SentInfo, SendError> {
    let Prepared { raw, from_addr, domain, parent_thread, local, external } = prepare(ing, user, &req).await?;
    // Ritmo y cupo diario de la organización (web, API, MCP y CLI pasan todos por aquí).
    crate::send_limits::check_rate(&ing.db, user, rcpt_count(&req)).await?;
    let blob_key = ing.blobs.put(&raw).await?;
    let job = InboundJob {
        blob_key: blob_key.clone(),
        size: raw.len(),
        remote_ip: "127.0.0.1".into(),
        helo: domain.clone(),
        envelope_from: from_addr.clone(),
        recipients: local.clone(),
        received_at: util::now(),
        trusted: true,
    };
    let parsed = parse_mail(&raw).ok_or_else(|| anyhow::anyhow!("el MIME generado no se puede leer"))?;
    let verdict = AuthVerdict { spf: "pass".into(), dkim: "pass".into(), dmarc: "pass".into() };
    let opts = StoreOpts { folder: "sent", is_read: true, thread_hint: parent_thread };
    let (message_id, thread_id) = ing.store(&job, &user.mailbox_id, &parsed, &verdict, &opts).await.map_err(|e| anyhow::anyhow!("{e}"))?;

    // Copia propia ya guardada: el buzón del remitente se salta en la entrega local.
    let others: Vec<InboundRecipient> = local.into_iter().filter(|r| r.mailbox_id != user.mailbox_id).collect();
    if !others.is_empty() {
        queue.enqueue(INBOUND_JOB, &InboundJob { recipients: others, ..job }).await?;
    }
    if !external.is_empty() && !hold_external {
        queue.enqueue(OUTBOUND_JOB, &OutboundJob { blob_key: blob_key.clone(), from: from_addr.clone(), recipients: external.clone() }).await?;
    }
    crate::hidden_alias::touch_sent(&ing.db, &from_addr).await?;
    crate::send_limits::record(&ing.db, user, rcpt_count(&req)).await?;
    let held_external = if hold_external { external.clone() } else { Vec::new() };
    Ok(SentInfo { result: SendResult { message_id, thread_id, external: external.len() }, blob_key, from_addr, held_external })
}

async fn prepare(ing: &Ingestor, user: &User, req: &SendRequest) -> Result<Prepared, SendError> {
    let clean = |v: &[String]| -> Vec<String> { v.iter().map(|a| util::normalize_address(a)).filter(|a| !a.is_empty()).collect() };
    let (to, cc, bcc) = (clean(&req.to), clean(&req.cc), clean(&req.bcc));
    if to.is_empty() && cc.is_empty() && bcc.is_empty() {
        return Err(invalid("Añade al menos un destinatario"));
    }
    // Límite de destinatarios por mensaje de la organización (ver crate::send_limits).
    crate::send_limits::check_recipients(&ing.db, to.len() + cc.len() + bcc.len()).await?;

    // Respuesta: hereda hilo y cabeceras del mensaje original (que debe ser de este buzón).
    let parent: Option<(String, Option<String>, Option<String>)> = match &req.reply_to_message_id {
        Some(id) => Some(
            sqlx::query_as("SELECT thread_id, message_id, references_ids FROM messages WHERE id = ? AND mailbox_id = ?")
                .bind(id)
                .bind(&user.mailbox_id)
                .fetch_optional(&ing.db)
                .await
                .map_err(anyhow::Error::from)?
                .ok_or_else(|| invalid("El mensaje al que respondes no existe"))?,
        ),
        None => None,
    };

    let from_addr = resolve_from(&ing.db, user, req.from.as_deref()).await?;
    let attachments = load_attachments(ing, user, &req.attachments).await?;
    let domain = util::domain_of(&from_addr).unwrap_or_else(|| "localhost".into());
    // Desde un alias aleatorio, sin el nombre real: es justo lo que se quiere ocultar.
    // Nombre visible y asunto sin saltos de línea ni controles: no pueden añadir cabeceras (ver util::header_safe).
    let display = if crate::hidden_alias::is_hidden(&ing.db, &from_addr).await? { None } else { Some(util::header_safe(&user.name)).filter(|n| !n.trim().is_empty()) };
    let from = Mailbox::new(display, from_addr.parse().map_err(|_| invalid("Remitente inválido"))?);
    let mut b = lettre::Message::builder()
        .from(from)
        .subject(util::header_safe(&req.subject))
        .message_id(Some(format!("<{}@{}>", util::new_id("m"), domain)));
    for a in &to {
        b = b.to(a.parse().map_err(|_| invalid(format!("Dirección inválida: {a}")))?);
    }
    for a in &cc {
        b = b.cc(a.parse().map_err(|_| invalid(format!("Dirección inválida: {a}")))?);
    }
    for a in &bcc {
        // Validamos, pero CCO nunca va en las cabeceras: solo en el sobre.
        a.parse::<lettre::Address>().map_err(|_| invalid(format!("Dirección inválida: {a}")))?;
    }
    // Los ids guardados vienen del correo recibido (los escribe el remitente): solo pasan los válidos.
    if let Some((_, Some(pid), refs)) = &parent {
        let refs: Vec<String> = refs.as_deref().unwrap_or("").split_whitespace().map(str::to_string).collect();
        let chain = threading::reply_references(&refs, Some(pid));
        if let Some(irt) = util::msg_id_header(pid) {
            b = b.in_reply_to(irt);
        }
        let refs = threading_header(&chain);
        if !refs.is_empty() {
            b = b.references(refs);
        }
    }
    // El HTML que redacta el usuario también se sanea: nunca sale un <script> desde aquí.
    let html = req.html.as_deref().filter(|h| !h.trim().is_empty()).map(crate::sanitize::clean_email_html);
    // Imágenes de la firma: se incrustan (multipart/related con Content-ID) y el HTML pasa a `cid:`.
    let (html, inline) = match html {
        Some(h) => {
            let (h, inline) = crate::signature_images::embed(&ing.db, &ing.blobs, &user.id, &h, &domain).await?;
            (Some(h), inline)
        }
        None => (None, Vec::new()),
    };
    let text_html = |text: String, html: String| -> MultiPart {
        if inline.is_empty() {
            return MultiPart::alternative_plain_html(text, html);
        }
        let mut related = MultiPart::related().singlepart(SinglePart::html(html));
        for img in &inline {
            let ct = ContentType::parse(&img.content_type).unwrap_or_else(|_| ContentType::parse("application/octet-stream").expect("tipo válido"));
            related = related.singlepart(Attachment::new_inline(img.content_id.clone()).body(img.data.clone(), ct));
        }
        MultiPart::alternative().singlepart(SinglePart::plain(text)).multipart(related)
    };
    let msg = if attachments.is_empty() {
        match html {
            Some(html) => b.multipart(text_html(req.text.clone(), html)),
            None => b.header(ContentType::TEXT_PLAIN).body(req.text.clone()),
        }
    } else {
        let mut mixed = match html {
            Some(html) => MultiPart::mixed().multipart(text_html(req.text.clone(), html)),
            None => MultiPart::mixed().singlepart(SinglePart::plain(req.text.clone())),
        };
        for a in attachments {
            let ct = ContentType::parse(&a.content_type).unwrap_or_else(|_| ContentType::parse("application/octet-stream").expect("tipo válido"));
            mixed = mixed.singlepart(Attachment::new(a.filename).body(a.data, ct));
        }
        b.multipart(mixed)
    }
    .map_err(|e| invalid(format!("No se pudo construir el mensaje: {e}")))?;
    let raw = msg.formatted();
    // Clave pública en la cabecera Autocrypt si el usuario lo activó (ver crate::vault).
    let raw = crate::vault::with_autocrypt(&ing.db, user, &from_addr, raw).await;
    if let Some(max) = req.max_bytes {
        if raw.len() > max {
            return Err(invalid(format!(
                "El mensaje ocupa {} MB y el máximo es {} MB. Quita algún adjunto.",
                raw.len().div_ceil(1024 * 1024),
                max / (1024 * 1024)
            )));
        }
    }

    // Clasificar destinatarios antes de guardar nada.
    let directory = Directory::new(ing.db.clone());
    let mut local = Vec::new();
    let mut external = Vec::new();
    for a in to.iter().chain(&cc).chain(&bcc) {
        match directory.check_recipient(a).await? {
            RcptCheck::Accept(mailboxes) => {
                for mailbox_id in mailboxes {
                    if !local.iter().any(|r: &InboundRecipient| r.mailbox_id == mailbox_id) {
                        local.push(InboundRecipient { address: a.clone(), mailbox_id });
                    }
                }
            }
            RcptCheck::UnknownUser => return Err(invalid(format!("La dirección {a} no existe en la organización"))),
            RcptCheck::RelayDenied => {
                if !external.contains(a) {
                    external.push(a.clone());
                }
            }
        }
    }

    Ok(Prepared { raw, from_addr, domain, parent_thread: parent.map(|p| p.0), local, external })
}

/// Destinatarios distintos de una petición (Para, CC y CCO).
fn rcpt_count(req: &SendRequest) -> usize {
    let mut all: Vec<String> = req.to.iter().chain(&req.cc).chain(&req.bcc).map(|a| util::normalize_address(a)).filter(|a| !a.is_empty()).collect();
    all.sort();
    all.dedup();
    all.len()
}

/// `References` saliente: solo los ids con sintaxis válida (los demás se descartan).
pub fn threading_header(ids: &[String]) -> String {
    ids.iter().filter_map(|i| util::msg_id_header(i)).collect::<Vec<_>>().join(" ")
}

/// Relay de salida: el configurado en la administración y, si no hay, `RUSTMAIL_RELAY_URL`.
pub async fn relay_transport(ing: &Ingestor) -> anyhow::Result<Option<AsyncSmtpTransport<Tokio1Executor>>> {
    if let Some(r) = settings::relay(&ing.db).await? {
        return Ok(Some(build_transport(&r)?));
    }
    match ing.relay_url.as_deref() {
        Some(url) => Ok(Some(AsyncSmtpTransport::<Tokio1Executor>::from_url(url)?.timeout(Some(Duration::from_secs(30))).build())),
        None => Ok(None),
    }
}

pub fn build_transport(r: &settings::Relay) -> anyhow::Result<AsyncSmtpTransport<Tokio1Executor>> {
    let builder = match r.security {
        Security::Tls => AsyncSmtpTransport::<Tokio1Executor>::relay(&r.host)?,
        Security::Starttls => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&r.host)?,
        Security::None => AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&r.host),
    };
    let mut builder = builder.port(r.port).timeout(Some(Duration::from_secs(30)));
    if !r.username.is_empty() {
        builder = builder.credentials(Credentials::new(r.username.clone(), r.password.clone()));
    }
    Ok(builder.build())
}

/// Entrega externa vía relay SMTP. Los errores se reintentan con el backoff de la cola.
pub async fn deliver_remote(ing: &Ingestor, job: &OutboundJob) -> anyhow::Result<()> {
    // Entrega directa (sin relay): a la cola por dominio de destino (ver crate::direct_send).
    if crate::direct_send::send_mode(&ing.db).await? == crate::direct_send::SendMode::Direct {
        return crate::direct_send::enqueue_outbound(&ing.db, ing.blobs.as_ref(), &job.blob_key, &job.from, &job.recipients).await;
    }
    let transport = relay_transport(ing)
        .await?
        .ok_or_else(|| anyhow::anyhow!("no hay servidor de envío configurado (Administración → Envío y recepción)"))?;
    let raw = ing.blobs.get(&job.blob_key).await?;
    // Si el dominio tiene clave DKIM de RustMail, se firma también al usar un relay que no firma.
    let raw = crate::direct_send::dkim::sign(&ing.db, &raw).await.unwrap_or(None).unwrap_or(raw);
    let envelope = Envelope::new(
        Some(job.from.parse()?),
        job.recipients.iter().map(|r| r.parse()).collect::<Result<Vec<_>, _>>()?,
    )?;
    transport.send_raw(&envelope, &raw).await?;
    tracing::info!(rcpts = job.recipients.len(), "correo externo entregado al relay");
    Ok(())
}
