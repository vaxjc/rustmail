//! Avisos de entrega (DSN, RFC 3464) en español: «No se pudo entregar» (fallo definitivo o
//! caducado tras ~5 días) y «Entrega retrasada». También los avisos internos a los administradores.
//!
//! Si el remitente es de esta organización el aviso va directo a su buzón; si no (rol `relay`),
//! sale por la cola directa con remitente nulo `<>`, para que nunca se genere un aviso de un aviso.

use super::Recipient;
use crate::{
    blob::BlobStore,
    db::Db,
    directory::{Directory, RcptCheck},
    queue::Queue,
    smtp::{INBOUND_JOB, InboundJob, InboundRecipient},
    util,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Failed,
    Delayed,
}

/// Lo que hace falta para construir el aviso.
pub struct Notice<'a> {
    pub kind: Kind,
    pub hostname: &'a str,
    pub to: &'a str,
    pub recipients: &'a [Recipient],
    pub original: &'a [u8],
    pub queued_at: i64,
    pub last_mx: Option<&'a str>,
}

/// Código de estado ampliado (`5.1.1`) de la respuesta del servidor, o uno genérico.
pub fn status_code(code: Option<u16>, message: Option<&str>, kind: Kind) -> String {
    let found = message.and_then(|m| {
        m.split_whitespace().find(|w| {
            let p: Vec<&str> = w.trim_matches(|c: char| !c.is_ascii_digit() && c != '.').split('.').collect();
            p.len() == 3 && matches!(p[0], "2" | "4" | "5") && p.iter().all(|x| !x.is_empty() && x.len() <= 3 && x.chars().all(|c| c.is_ascii_digit()))
        })
    });
    if let Some(f) = found {
        return f.trim_matches(|c: char| !c.is_ascii_digit() && c != '.').to_string();
    }
    match (kind, code) {
        (Kind::Delayed, _) => "4.0.0".into(),
        (_, Some(c)) if (400..500).contains(&c) => "4.4.7".into(),
        _ => "5.0.0".into(),
    }
}

fn header_block(raw: &[u8]) -> &[u8] {
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 2).or_else(|| raw.windows(2).position(|w| w == b"\n\n").map(|p| p + 1));
    &raw[..end.unwrap_or(raw.len()).min(64 * 1024)]
}

fn original_subject(raw: &[u8]) -> String {
    mail_parser::MessageParser::default().parse_headers(raw).and_then(|m| m.subject().map(str::to_string)).unwrap_or_default()
}

/// Construye el MIME `multipart/report` del aviso.
pub fn build(n: &Notice<'_>) -> Vec<u8> {
    let date = chrono::Utc::now().to_rfc2822();
    let boundary = format!("dsn_{}", util::new_id("b"));
    let subject = original_subject(n.original);
    let (title, intro) = match n.kind {
        Kind::Failed => (
            "No se pudo entregar",
            "Lo sentimos: tu mensaje no ha podido entregarse a los siguientes destinatarios. No se volverá a intentar.",
        ),
        Kind::Delayed => (
            "Entrega retrasada",
            "Tu mensaje aún no ha podido entregarse a los siguientes destinatarios. Seguimos intentándolo automáticamente; \
             no tienes que hacer nada. Si no lo conseguimos en unos días, recibirás otro aviso.",
        ),
    };
    let affected: Vec<&Recipient> = n
        .recipients
        .iter()
        .filter(|r| match n.kind {
            Kind::Failed => r.status == "failed",
            Kind::Delayed => r.status == "pending",
        })
        .collect();
    let mut human = format!("{intro}\n\n");
    for r in &affected {
        human.push_str(&format!("  • {}\n", r.address));
        if let Some(m) = &r.message {
            let code = r.code.map(|c| format!("{c} ")).unwrap_or_default();
            human.push_str(&format!("    Respuesta: {code}{m}\n"));
        }
    }
    if n.kind == Kind::Failed {
        human.push_str(
            "\nQué puedes hacer:\n  - Comprueba que la dirección está bien escrita.\n  - Si el servidor de destino habla de spam o de \
             reputación, contacta con el destinatario por otra vía o con el administrador de tu correo.\n",
        );
    }
    human.push_str(&format!("\nAsunto original: {subject}\nEste aviso lo ha generado automáticamente {}.\n", n.hostname));

    let mut status = format!("Reporting-MTA: dns; {}\r\nArrival-Date: {}\r\n", n.hostname, chrono::DateTime::from_timestamp(n.queued_at, 0).unwrap_or_default().to_rfc2822());
    for r in &affected {
        let action = if n.kind == Kind::Failed { "failed" } else { "delayed" };
        status.push_str(&format!("\r\nFinal-Recipient: rfc822; {}\r\nAction: {action}\r\nStatus: {}\r\n", r.address, status_code(r.code, r.message.as_deref(), n.kind)));
        if let Some(mx) = n.last_mx {
            status.push_str(&format!("Remote-MTA: dns; {mx}\r\n"));
        }
        if let Some(m) = &r.message {
            let m: String = m.chars().filter(|c| !c.is_control()).collect();
            status.push_str(&format!("Diagnostic-Code: smtp; {}{m}\r\n", r.code.map(|c| format!("{c} ")).unwrap_or_default()));
        }
    }

    let subj = crate::util::truncate_chars(&format!("{title}: {subject}"), 200);
    let mut out = String::new();
    out.push_str(&format!("From: Sistema de correo <MAILER-DAEMON@{}>\r\n", n.hostname));
    out.push_str(&format!("To: <{}>\r\n", n.to));
    out.push_str(&format!("Subject: =?utf-8?B?{}?=\r\n", base64_encode(subj.as_bytes())));
    out.push_str(&format!("Date: {date}\r\nMessage-ID: <{}@{}>\r\n", util::new_id("dsn"), n.hostname));
    out.push_str("Auto-Submitted: auto-replied\r\nMIME-Version: 1.0\r\n");
    out.push_str(&format!("Content-Type: multipart/report; report-type=delivery-status; boundary=\"{boundary}\"\r\n\r\n"));
    out.push_str(&format!("--{boundary}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n"));
    out.push_str(&human.replace('\n', "\r\n"));
    out.push_str(&format!("\r\n--{boundary}\r\nContent-Type: message/delivery-status\r\n\r\n{status}"));
    out.push_str(&format!("\r\n--{boundary}\r\nContent-Type: text/rfc822-headers\r\n\r\n"));
    let mut bytes = out.into_bytes();
    bytes.extend_from_slice(header_block(n.original));
    bytes.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    bytes
}

fn base64_encode(b: &[u8]) -> String {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    STANDARD.encode(b)
}

/// Entrega un aviso: al buzón si `to` es de la organización, si no por la cola directa con `<>`.
pub async fn deliver_notice(db: &Db, blobs: &dyn BlobStore, queue: &Queue, hostname: &str, to: &str, raw: &[u8]) -> anyhow::Result<()> {
    let key = blobs.put(raw).await?;
    if let RcptCheck::Accept(mailboxes) = Directory::new(db.clone()).check_recipient(to).await? {
        let recipients = mailboxes.into_iter().map(|mailbox_id| InboundRecipient { address: to.to_string(), mailbox_id }).collect();
        let job = InboundJob {
            blob_key: key,
            size: raw.len(),
            remote_ip: "127.0.0.1".into(),
            helo: hostname.to_string(),
            envelope_from: String::new(),
            recipients,
            received_at: util::now(),
            trusted: true,
        };
        queue.enqueue(INBOUND_JOB, &job).await?;
    } else {
        super::enqueue_ext(db, &key, raw.len(), "", &[to.to_string()], "dsn", true).await?;
    }
    Ok(())
}

/// Aviso interno a todos los administradores (p. ej. envío pausado por un pico).
pub async fn notify_admins(db: &Db, blobs: &dyn BlobStore, queue: &Queue, hostname: &str, subject: &str, body: &str) -> anyhow::Result<usize> {
    let admins: Vec<String> = sqlx::query_scalar("SELECT email FROM users WHERE is_admin = 1 AND disabled = 0").fetch_all(db).await?;
    for to in &admins {
        let raw = format!(
            "From: RustMail <postmaster@{hostname}>\r\nTo: <{to}>\r\nSubject: =?utf-8?B?{}?=\r\nDate: {}\r\nMessage-ID: <{}@{hostname}>\r\n\
             Auto-Submitted: auto-generated\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n{}\r\n",
            base64_encode(subject.as_bytes()),
            chrono::Utc::now().to_rfc2822(),
            util::new_id("alert"),
            body.replace('\n', "\r\n")
        );
        if let RcptCheck::Accept(_) = Directory::new(db.clone()).check_recipient(to).await? {
            deliver_notice(db, blobs, queue, hostname, to, raw.as_bytes()).await?;
        }
    }
    Ok(admins.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_shape() {
        let rcpts = vec![
            Recipient { address: "no@existe.test".into(), status: "failed".into(), code: Some(550), message: Some("5.1.1 User unknown".into()) },
            Recipient { address: "ok@existe.test".into(), status: "sent".into(), code: Some(250), message: None },
        ];
        let raw = build(&Notice {
            kind: Kind::Failed,
            hostname: "mail.nuestro.test",
            to: "ana@nuestro.test",
            recipients: &rcpts,
            original: b"From: ana@nuestro.test\r\nSubject: Presupuesto\r\n\r\ncuerpo secreto\r\n",
            queued_at: 0,
            last_mx: Some("mx.existe.test"),
        });
        let text = String::from_utf8(raw.clone()).unwrap();
        assert!(text.contains("report-type=delivery-status"));
        assert!(text.contains("Final-Recipient: rfc822; no@existe.test\r\nAction: failed\r\nStatus: 5.1.1"));
        assert!(!text.contains("ok@existe.test\r\nAction"), "solo los fallidos");
        assert!(text.contains("no ha podido entregarse"));
        assert!(!text.contains("cuerpo secreto"), "solo cabeceras del original");
        let parsed = mail_parser::MessageParser::default().parse(&raw).unwrap();
        assert!(parsed.subject().unwrap().starts_with("No se pudo entregar: Presupuesto"));
        assert_eq!(status_code(Some(421), Some("try later"), Kind::Failed), "4.4.7");
        assert_eq!(status_code(Some(554), None, Kind::Failed), "5.0.0");
    }
}
