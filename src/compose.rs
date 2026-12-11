//! Redactar: borradores en el servidor, envío con «Deshacer» y envío programado.
//!
//! Un envío diferido es un borrador en estado `scheduled` con un trabajo `scheduled_send` en la cola,
//! que vence en `send_at`. Deshacer = cancelar ese trabajo (si ningún worker lo ha reclamado aún)
//! y devolver el borrador a `draft`. Al vencer, el worker envía el borrador y lo borra.

use crate::{
    db::Db,
    ingest::Ingestor,
    queue::Queue,
    send::{self, SendError, SendRequest},
    users::User,
};
use serde::{Deserialize, Serialize};

pub const SCHEDULED_JOB: &str = "scheduled_send";
/// Retrasos permitidos para «Deshacer envío».
pub const UNDO_CHOICES: [i64; 5] = [0, 5, 10, 20, 30];
pub const DEFAULT_UNDO_SECONDS: i64 = 5;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduledJob {
    pub draft_id: String,
}

/// Fila de `drafts` tal cual.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct DraftRow {
    pub id: String,
    pub user_id: String,
    pub from_addr: Option<String>,
    pub to_addrs: String,
    pub cc_addrs: String,
    pub bcc_addrs: String,
    pub subject: String,
    pub text_body: String,
    pub html_body: Option<String>,
    pub reply_to_message_id: Option<String>,
    pub thread_id: Option<String>,
    pub attachments: String,
    pub status: String,
    pub schedule_kind: Option<String>,
    pub send_at: Option<i64>,
    pub job_id: Option<String>,
    pub last_error: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

pub const DRAFT_COLUMNS: &str = "id, user_id, from_addr, to_addrs, cc_addrs, bcc_addrs, subject, text_body, html_body, reply_to_message_id, \
     thread_id, attachments, status, schedule_kind, send_at, job_id, last_error, created_at, updated_at";

pub fn json_list(s: &str) -> Vec<String> {
    serde_json::from_str(s).unwrap_or_default()
}

impl DraftRow {
    pub fn to_request(&self) -> SendRequest {
        SendRequest {
            to: json_list(&self.to_addrs),
            cc: json_list(&self.cc_addrs),
            bcc: json_list(&self.bcc_addrs),
            subject: self.subject.clone(),
            text: self.text_body.clone(),
            html: self.html_body.clone(),
            reply_to_message_id: self.reply_to_message_id.clone(),
            from: self.from_addr.clone(),
            attachments: json_list(&self.attachments),
            max_bytes: None,
        }
    }
}

pub async fn load_draft(db: &Db, user_id: &str, id: &str) -> anyhow::Result<Option<DraftRow>> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {DRAFT_COLUMNS} FROM drafts WHERE id = ? AND user_id = ?")))
        .bind(id)
        .bind(user_id)
        .fetch_optional(db)
        .await?)
}

/// Undo delay del usuario (por defecto, 5 s).
pub async fn undo_seconds(db: &Db, user_id: &str) -> anyhow::Result<i64> {
    let v: Option<i64> = sqlx::query_scalar("SELECT undo_seconds FROM compose_prefs WHERE user_id = ?").bind(user_id).fetch_optional(db).await?;
    Ok(v.unwrap_or(DEFAULT_UNDO_SECONDS))
}

/// Borra el borrador y los metadatos de sus adjuntos (ya van dentro del MIME enviado).
pub async fn delete_draft(db: &Db, d: &DraftRow) -> anyhow::Result<()> {
    let mut tx = db.begin().await?;
    for up in json_list(&d.attachments) {
        sqlx::query("DELETE FROM compose_uploads WHERE id = ? AND user_id = ?").bind(&up).bind(&d.user_id).execute(&mut *tx).await?;
    }
    sqlx::query("DELETE FROM drafts WHERE id = ?").bind(&d.id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn user_by_id(db: &Db, id: &str) -> anyhow::Result<Option<User>> {
    Ok(sqlx::query_as("SELECT id, email, name, is_admin, mailbox_id FROM users WHERE id = ? AND disabled = 0").bind(id).fetch_optional(db).await?)
}

/// Envía ya un borrador (sin retraso) y lo borra. Lo usan la API (retraso 0) y el worker.
pub async fn send_draft_now(ing: &Ingestor, queue: &Queue, user: &User, d: &DraftRow, max_bytes: Option<usize>) -> Result<send::SendResult, SendError> {
    let mut req = d.to_request();
    req.max_bytes = max_bytes;
    // Con opciones de seguridad (caducidad, copia protegida con contraseña) envía `crate::protected`.
    let r = crate::protected::send_draft(ing, queue, user, &d.id, req).await?;
    delete_draft(&ing.db, d).await?;
    Ok(r)
}

/// Trabajo `scheduled_send`: si el borrador sigue programado con este trabajo, se envía.
/// Un error de validación (p. ej. un destinatario que ya no existe) devuelve el mensaje a Borradores
/// con el motivo; un error temporal se reintenta con el backoff de la cola.
pub async fn run_scheduled(ing: &Ingestor, queue: &Queue, job_id: &str, p: &ScheduledJob) -> anyhow::Result<()> {
    let row: Option<DraftRow> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {DRAFT_COLUMNS} FROM drafts WHERE id = ? AND status = 'scheduled' AND job_id = ?")))
            .bind(&p.draft_id)
            .bind(job_id)
            .fetch_optional(&ing.db)
            .await?;
    // Cancelado, editado o ya enviado: nada que hacer.
    let Some(d) = row else { return Ok(()) };
    let Some(user) = user_by_id(&ing.db, &d.user_id).await? else {
        return back_to_drafts(ing, &d, None, "La cuenta está desactivada").await;
    };
    match send_draft_now(ing, queue, &user, &d, None).await {
        Ok(r) => {
            tracing::info!(draft = d.id, message = r.message_id, "envío programado completado");
            Ok(())
        }
        Err(SendError::Invalid(msg) | SendError::RateLimited { msg, .. }) => back_to_drafts(ing, &d, Some(&user.mailbox_id), &msg).await,
        Err(SendError::Internal(e)) => Err(e),
    }
}

async fn back_to_drafts(ing: &Ingestor, d: &DraftRow, mailbox_id: Option<&str>, msg: &str) -> anyhow::Result<()> {
    tracing::warn!(draft = d.id, error = msg, "envío programado fallido: vuelve a Borradores");
    sqlx::query(
        "UPDATE drafts SET status = 'draft', schedule_kind = NULL, send_at = NULL, job_id = NULL, last_error = ?, updated_at = ? WHERE id = ?",
    )
    .bind(format!("No se pudo enviar: {msg}"))
    .bind(crate::util::now())
    .bind(&d.id)
    .execute(&ing.db)
    .await?;
    if let Some(m) = mailbox_id {
        ing.events.mail(m);
    }
    Ok(())
}

/// HTML que se edita en Redactar (borradores, firmas, plantillas): el mismo saneado que el correo,
/// pero conserva las marcas `data-rustmail-*` con las que el editor localiza la firma y la cita.
/// Al enviar se vuelve a sanear con `sanitize::clean_email_html`, que las quita. Las marcas antiguas
/// `data-orbita-*` (borradores guardados antes de llamarse RustMail) se convierten a las nuevas.
pub fn clean_compose_html(html: &str) -> String {
    let html = html.replace("data-orbita-signature", "data-rustmail-signature").replace("data-orbita-quote", "data-rustmail-quote");
    use std::sync::OnceLock;
    static B: OnceLock<ammonia::Builder<'static>> = OnceLock::new();
    B.get_or_init(|| {
        let mut b = ammonia::Builder::default();
        b.add_generic_attributes(["style", "align", "valign", "bgcolor", "width", "height", "border", "cellpadding", "cellspacing", "color", "dir"]);
        b.add_generic_attribute_prefixes(["data-rustmail-"]);
        b.add_tags(["font", "center"]);
        b.add_tag_attributes("font", ["face", "size", "color"]);
        b.set_tag_attribute_value("a", "target", "_blank");
        b.url_schemes(["http", "https", "mailto", "tel", "cid"].into_iter().collect());
        b
    })
    .clean(&html)
    .to_string()
}

/// Texto plano a partir de HTML: para firmas y plantillas cuando no llega la versión en texto.
pub fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    let mut tag = String::new();
    for ch in html.chars() {
        match (in_tag, ch) {
            (false, '<') => {
                in_tag = true;
                tag.clear();
            }
            (true, '>') => {
                in_tag = false;
                let name = tag.trim_start_matches('/').split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("").to_ascii_lowercase();
                if matches!(name.as_str(), "br" | "p" | "div" | "li" | "tr" | "h1" | "h2" | "h3" | "blockquote") && !out.ends_with('\n') {
                    out.push('\n');
                }
            }
            (true, c) => tag.push(c),
            (false, c) => out.push(c),
        }
    }
    let out = out.replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&");
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compose_html_keeps_markers_only() {
        let out = clean_compose_html(r#"<div data-rustmail-signature="1" onclick="x()" data-evil="1">Ana<script>alert(1)</script></div>"#);
        assert_eq!(out, r#"<div data-rustmail-signature="1">Ana</div>"#);
        let old = clean_compose_html(r#"<div data-orbita-quote="1">cita</div>"#);
        assert_eq!(old, r#"<div data-rustmail-quote="1">cita</div>"#);
    }

    #[test]
    fn html_text() {
        assert_eq!(html_to_text("<div><b>Ana</b> Ruiz</div><div>Ventas &amp; soporte<br>Tel. 555</div>"), "Ana Ruiz\nVentas & soporte\nTel. 555");
    }
}
