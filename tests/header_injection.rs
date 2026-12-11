//! Inyección de cabeceras en el correo saliente: un Message-ID recibido como `<a@b>\r\nBcc: evil@x`,
//! un nombre visible o un asunto con CRLF no pueden añadir cabeceras (ni destinatarios ocultos) al
//! responder, reenviar, contestar automáticamente o avisar de un mensaje protegido.

use rustmail::{
    auth::NoAuth,
    blob::{BlobStore, FsBlobStore},
    db::{self, Db},
    events::Events,
    ingest::{self, Ingestor},
    queue::Queue,
    rules,
    send::{self, SendRequest},
    smtp::{InboundJob, InboundRecipient, INBOUND_JOB},
    users, util,
};
use std::sync::Arc;

/// Cabeceras de nivel superior de un MIME: (nombre en minúsculas, valor ya desplegado).
fn headers(raw: &[u8]) -> Vec<(String, String)> {
    let text = String::from_utf8_lossy(raw);
    let head = text.split("\r\n\r\n").next().unwrap_or("");
    let mut out: Vec<(String, String)> = Vec::new();
    for line in head.split("\r\n") {
        if line.starts_with(' ') || line.starts_with('\t') {
            if let Some(last) = out.last_mut() {
                last.1.push_str(line);
            }
            continue;
        }
        let (k, v) = line.split_once(':').unwrap_or((line, ""));
        out.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
    }
    out
}

fn assert_no_injected(raw: &[u8]) {
    let h = headers(raw);
    let names: Vec<&str> = h.iter().map(|(k, _)| k.as_str()).collect();
    assert!(!names.contains(&"bcc"), "cabecera Bcc inyectada: {names:?}\n{}", String::from_utf8_lossy(raw));
    assert!(!names.contains(&"x-evil"), "cabecera inyectada: {names:?}");
    // Ningún CR o LF suelto en la cabecera (solo CRLF de fin de línea).
    let text = String::from_utf8_lossy(raw);
    let head = text.split("\r\n\r\n").next().unwrap();
    assert!(!head.replace("\r\n", "").contains(['\r', '\n', '\0']), "salto suelto en la cabecera");
    // mail-parser tampoco ve un Bcc.
    let parsed = mail_parser::MessageParser::default().parse(raw).unwrap();
    assert!(parsed.bcc().is_none(), "mail-parser encuentra Bcc");
}

#[test]
fn helpers_strip_crlf_and_validate_msg_ids() {
    assert_eq!(util::header_safe("Asunto\r\nBcc: evil@x"), "AsuntoBcc: evil@x");
    assert_eq!(util::msg_id_header("<a@b>\r\nBcc: evil@x"), None);
    assert_eq!(util::msg_id_header("a@b\nBcc: evil@x"), None);
    assert_eq!(util::msg_id_header("<a@b>").as_deref(), Some("<a@b>"));
    assert_eq!(send::threading_header(&["ok@x.test".into(), "a@b>\r\nBcc: evil@x".into(), "sin-arroba".into()]), "<ok@x.test>");
}

/// Qué hace lettre por su cuenta: codifica (RFC 2047) los valores con CR/LF en vez de copiarlos, así
/// que ya no se puede partir una cabecera; pero el valor sigue siendo basura (un In-Reply-To roto) y
/// las cabeceras escritas a mano no pasan por lettre: por eso RustMail valida antes.
#[test]
fn lettre_encodes_crlf_in_header_values() {
    let msg = lettre::Message::builder()
        .from("Ana <ana@rustmail.test>".parse().unwrap())
        .to("bruno@fuera.example".parse().unwrap())
        .subject("Hola\r\nBcc: evil@x")
        .in_reply_to("<a@b>\r\nBcc: evil@x".to_string())
        .body(String::from("x"))
        .unwrap();
    let raw = msg.formatted();
    assert_no_injected(&raw);
    let irt = headers(&raw).into_iter().find(|(k, _)| k == "in-reply-to").unwrap().1;
    assert!(irt.contains("=?utf-8?"), "lettre lo codifica: {irt}");
}

#[test]
fn build_mime_rejects_injection() {
    let raw = rules::build_mime(
        "Ana\r\nBcc: evil@x",
        "ana@rustmail.test",
        "cliente@fuera.example",
        "Re: hola\r\nX-Evil: 1",
        "texto",
        None,
        Some("<a@b>\r\nBcc: evil@x"),
        &[("Auto-Submitted", "auto-replied\r\nBcc: evil@x"), ("X-Evil\r\nBcc", "x")],
    )
    .unwrap();
    assert_no_injected(&raw);
    let h = headers(&raw);
    assert!(!h.iter().any(|(k, _)| k == "in-reply-to" || k == "references"), "id inválido descartado");
    assert!(h.iter().any(|(k, v)| k == "auto-submitted" && v == "auto-repliedBcc: evil@x"));
    // Con un id válido sí se enlaza.
    let raw = rules::build_mime("Ana", "ana@rustmail.test", "c@fuera.example", "Re: x", "t", None, Some("orig@fuera.example"), &[]).unwrap();
    assert!(headers(&raw).contains(&("in-reply-to".into(), "<orig@fuera.example>".into())));
}

struct Env {
    db: Db,
    ing: Ingestor,
    queue: Queue,
    _dir: tempfile::TempDir,
}

async fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let db = db::connect(&format!("sqlite://{}/t.db?mode=rwc", dir.path().display())).await.unwrap();
    users::create_user(&db, "ana@rustmail.test", "Ana", "clave-segura-1").await.unwrap();
    let blobs: Arc<dyn BlobStore> = Arc::new(FsBlobStore::new(dir.path().join("blobs")));
    let ing = Ingestor::new(db.clone(), blobs, Arc::new(NoAuth), Events::default());
    Env { queue: Queue::new(db.clone()), db, ing, _dir: dir }
}

impl Env {
    async fn receive(&self, raw: &str) -> String {
        let u = users::user_by_email(&self.db, "ana@rustmail.test").await.unwrap().unwrap();
        let key = self.ing.blobs.put(raw.as_bytes()).await.unwrap();
        let job = InboundJob {
            blob_key: key.clone(),
            size: raw.len(),
            remote_ip: "198.51.100.7".into(),
            helo: "mail.fuera.example".into(),
            envelope_from: "cliente@fuera.example".into(),
            recipients: vec![InboundRecipient { address: "ana@rustmail.test".into(), mailbox_id: u.mailbox_id.clone() }],
            received_at: util::now(),
            trusted: false,
        };
        self.queue.enqueue(INBOUND_JOB, &job).await.unwrap();
        while ingest::run_once(&self.queue, &self.ing).await.unwrap() {}
        sqlx::query_scalar("SELECT id FROM messages WHERE blob_key = ? AND mailbox_id = ?").bind(key).bind(u.mailbox_id).fetch_one(&self.db).await.unwrap()
    }

    async fn sent_raw(&self, message_id: &str) -> Vec<u8> {
        let key: String = sqlx::query_scalar("SELECT blob_key FROM messages WHERE id = ?").bind(message_id).fetch_one(&self.db).await.unwrap();
        self.ing.blobs.get(&key).await.unwrap()
    }
}

#[tokio::test]
async fn reply_with_hostile_stored_ids_and_names() {
    let e = env().await;
    // El parser de entrada ya descarta ids con espacios; aquí se simula lo peor: ids y nombre en la BD
    // tal como los querría un atacante (o una importación antigua sin validar).
    let id = e
        .receive("From: Cliente <cliente@fuera.example>\r\nTo: ana@rustmail.test\r\nSubject: Pedido\r\nMessage-ID: <pedido@fuera.example>\r\n\r\nhola\r\n")
        .await;
    sqlx::query("UPDATE messages SET message_id = ?, references_ids = ? WHERE id = ?")
        .bind("a@b>\r\nBcc: evil@x")
        .bind("raiz@fuera.example <x@y>\r\nBcc: evil2@x medio@fuera.example")
        .bind(&id)
        .execute(&e.db)
        .await
        .unwrap();
    sqlx::query("UPDATE users SET name = ? WHERE email = 'ana@rustmail.test'").bind("Ana\r\nBcc: evil3@x").execute(&e.db).await.unwrap();
    let ana = users::user_by_email(&e.db, "ana@rustmail.test").await.unwrap().unwrap();

    let req = SendRequest {
        to: vec!["cliente@fuera.example".into()],
        subject: "Re: Pedido\r\nBcc: evil4@x".into(),
        text: "Recibido".into(),
        reply_to_message_id: Some(id.clone()),
        ..Default::default()
    };
    let r = send::send_message(&e.ing, &e.queue, &ana, req).await.unwrap();
    let raw = e.sent_raw(&r.message_id).await;
    assert_no_injected(&raw);
    let h = headers(&raw);
    assert!(!h.iter().any(|(k, _)| k == "in-reply-to"), "In-Reply-To inválido descartado");
    let refs = h.iter().find(|(k, _)| k == "references").map(|(_, v)| v.clone()).unwrap_or_default();
    // Cada id es un `<…@…>` válido: los trozos de la línea partida quedan como ids inertes, nunca como cabecera.
    assert!(refs.split(' ').all(|i| util::msg_id_header(i).as_deref() == Some(i)), "{refs}");
    assert!(!refs.contains("a@b>") && !refs.to_ascii_lowercase().contains("bcc"), "{refs}");
    assert!(refs.contains("<raiz@fuera.example>") && refs.contains("<medio@fuera.example>"), "{refs}");
    let from = h.iter().find(|(k, _)| k == "from").unwrap().1.clone();
    assert!(from.contains("<ana@rustmail.test>"), "{from}");

    // La entrega externa va solo al destinatario pedido: nada de evil@x en el sobre.
    let payloads: Vec<String> = sqlx::query_scalar("SELECT payload FROM jobs WHERE kind = ?").bind(send::OUTBOUND_JOB).fetch_all(&e.db).await.unwrap();
    assert_eq!(payloads.len(), 1);
    let job: send::OutboundJob = serde_json::from_str(&payloads[0]).unwrap();
    assert_eq!(job.recipients, vec!["cliente@fuera.example".to_string()]);
}

#[tokio::test]
async fn reply_with_valid_ids_keeps_threading() {
    let e = env().await;
    let id = e
        .receive("From: Cliente <cliente@fuera.example>\r\nTo: ana@rustmail.test\r\nSubject: Pedido\r\nMessage-ID: <pedido@fuera.example>\r\nReferences: <raiz@fuera.example>\r\n\r\nhola\r\n")
        .await;
    let ana = users::user_by_email(&e.db, "ana@rustmail.test").await.unwrap().unwrap();
    let req = SendRequest { to: vec!["cliente@fuera.example".into()], subject: "Re: Pedido".into(), text: "ok".into(), reply_to_message_id: Some(id), ..Default::default() };
    let r = send::send_message(&e.ing, &e.queue, &ana, req).await.unwrap();
    let h = headers(&e.sent_raw(&r.message_id).await);
    assert!(h.contains(&("in-reply-to".into(), "<pedido@fuera.example>".into())), "{h:?}");
    assert!(h.contains(&("references".into(), "<raiz@fuera.example> <pedido@fuera.example>".into())), "{h:?}");
}

/// Un correo entrante con el Message-ID malicioso «de verdad» (por SMTP): el parser no guarda el id
/// roto y la respuesta automática (vacaciones) sale limpia.
#[tokio::test]
async fn hostile_incoming_message_id_is_not_stored() {
    let e = env().await;
    let id = e
        .receive("From: x@fuera.example\r\nTo: ana@rustmail.test\r\nSubject: hola\r\nMessage-ID: <a@b>\r\n Bcc: evil@x\r\nIn-Reply-To: <c@d>\r\n\tX-Evil: 1\r\n\r\nhola\r\n")
        .await;
    let (mid, refs): (Option<String>, Option<String>) = sqlx::query_as("SELECT message_id, references_ids FROM messages WHERE id = ?").bind(&id).fetch_one(&e.db).await.unwrap();
    for v in [mid, refs].into_iter().flatten() {
        assert!(v.split_whitespace().all(|i| util::valid_msg_id(i) || !i.contains(['\r', '\n'])), "{v:?}");
        assert!(!v.contains(['\r', '\n']), "{v:?}");
    }
}
