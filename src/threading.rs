//! Hilos de conversación.
//!
//! 1. Por cabeceras: `In-Reply-To` / `References` contra mensajes del mismo buzón.
//! 2. Si no hay cabeceras útiles (clientes que las pierden): mismo asunto normalizado, dentro de una
//!    ventana de tiempo, y el remitente ya participa en el hilo.
//!
//! Seguridad: las cabeceras las escribe el remitente. Un mensaje solo se une a un hilo si su remitente
//! ya participa en él; si no, abre uno nuevo. Así nadie puede colarse en una conversación ajena.

use sqlx::Sqlite;

/// Ventana para agrupar por asunto cuando faltan cabeceras.
pub const SUBJECT_WINDOW_SECS: i64 = 7 * 24 * 3600;
/// Máximo de ids en `References` de una respuesta: raíz + los más recientes.
pub const MAX_REFERENCES: usize = 30;

/// `<abc@x>` → `abc@x`. Vacío o con espacios dentro → `None`.
pub fn normalize_message_id(raw: &str) -> Option<String> {
    let id = raw
        .trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim();
    (!id.is_empty() && !id.contains(char::is_whitespace)).then(|| id.to_string())
}

/// Ids candidatos a "padre", del más cercano al más lejano, sin duplicados.
pub fn lookup_ids(in_reply_to: &[String], references: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in in_reply_to.iter().chain(references.iter().rev()) {
        if let Some(id) = normalize_message_id(id) {
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }
    out.truncate(MAX_REFERENCES);
    out
}

/// `References` para una respuesta: la cadena del padre + el padre; si es larga, raíz + últimos.
pub fn reply_references(parent_refs: &[String], parent_id: Option<&str>) -> Vec<String> {
    let mut ids: Vec<String> = parent_refs
        .iter()
        .filter_map(|r| normalize_message_id(r))
        .collect();
    if let Some(p) = parent_id.and_then(normalize_message_id) {
        if !ids.contains(&p) {
            ids.push(p);
        }
    }
    if ids.len() > MAX_REFERENCES {
        let tail = ids.split_off(ids.len() - (MAX_REFERENCES - 1));
        ids.truncate(1);
        ids.extend(tail);
    }
    ids
}

const REPLY_PREFIXES: &[&str] = &[
    "re", "fw", "fwd", "rv", "res", "enc", "aw", "wg", "tr", "sv", "vs", "antw",
];

/// Asunto sin prefijos de respuesta/reenvío (en varios idiomas), sin `[etiquetas de lista]` repetidas
/// al inicio ni espacios sobrantes, en minúsculas. "RE: Fwd: [ventas] Hola " → "[ventas] hola".
pub fn subject_key(subject: &str) -> String {
    let mut s = subject.trim();
    loop {
        let before = s;
        if let Some((head, rest)) = s.split_once(':') {
            // "Re[2]:" y "Re(2):" también cuentan.
            let word = head
                .trim()
                .split(['[', '('])
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            if REPLY_PREFIXES.contains(&word.as_str()) && head.len() <= 8 {
                s = rest.trim_start();
            }
        }
        if s == before {
            break;
        }
    }
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub struct ThreadInput<'a> {
    pub mailbox_id: &'a str,
    pub in_reply_to: &'a [String],
    pub references: &'a [String],
    pub subject_key: &'a str,
    pub sender: &'a str,
    pub received_at: i64,
}

/// Devuelve el id del hilo existente al que pertenece el mensaje, o `None` si debe abrir uno nuevo.
pub async fn find_thread(
    tx: &mut sqlx::Transaction<'_, Sqlite>,
    input: &ThreadInput<'_>,
) -> anyhow::Result<Option<String>> {
    let candidates = lookup_ids(input.in_reply_to, input.references);
    for id in &candidates {
        let thread: Option<String> = sqlx::query_scalar(
            "SELECT thread_id FROM messages WHERE mailbox_id = ? AND message_id = ? ORDER BY received_at LIMIT 1",
        )
        .bind(input.mailbox_id)
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?;
        if let Some(thread) = thread {
            return Ok(is_participant(tx, &thread, input.sender)
                .await?
                .then_some(thread));
        }
    }

    // Sin cabeceras que encajen: probar por asunto, solo si hay asunto con contenido.
    if input
        .subject_key
        .chars()
        .filter(|c| c.is_alphanumeric())
        .count()
        < 3
    {
        return Ok(None);
    }
    let thread: Option<String> = sqlx::query_scalar(
        "SELECT t.id FROM threads t
         JOIN thread_participants p ON p.thread_id = t.id AND p.address = ?
         WHERE t.mailbox_id = ? AND t.subject_key = ? AND t.last_message_at >= ?
         ORDER BY t.last_message_at DESC LIMIT 1",
    )
    .bind(input.sender)
    .bind(input.mailbox_id)
    .bind(input.subject_key)
    .bind(input.received_at - SUBJECT_WINDOW_SECS)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(thread)
}

async fn is_participant(
    tx: &mut sqlx::Transaction<'_, Sqlite>,
    thread_id: &str,
    address: &str,
) -> anyhow::Result<bool> {
    if address.is_empty() {
        return Ok(false);
    }
    let found: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM thread_participants WHERE thread_id = ? AND address = ?")
            .bind(thread_id)
            .bind(address)
            .fetch_optional(&mut **tx)
            .await?;
    Ok(found.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_ids() {
        assert_eq!(normalize_message_id(" <a@b> ").as_deref(), Some("a@b"));
        assert_eq!(normalize_message_id("<>"), None);
        assert_eq!(normalize_message_id("<a b@c>"), None);
    }

    #[test]
    fn lookup_prefers_in_reply_to_then_latest_reference() {
        let ids = lookup_ids(
            &["p@x".into()],
            &["root@x".into(), "mid@x".into(), "p@x".into()],
        );
        assert_eq!(ids, vec!["p@x", "mid@x", "root@x"]);
    }

    #[test]
    fn reply_references_keep_root_and_tail() {
        let refs: Vec<String> = (0..40).map(|i| format!("m{i}@x")).collect();
        let out = reply_references(&refs, Some("<parent@x>"));
        assert_eq!(out.len(), MAX_REFERENCES);
        assert_eq!(out[0], "m0@x");
        assert_eq!(out.last().unwrap(), "parent@x");
    }

    #[test]
    fn subject_keys() {
        assert_eq!(subject_key("RE: Fwd:  Hola   mundo "), "hola mundo");
        assert_eq!(subject_key("RV: Re[2]: Presupuesto"), "presupuesto");
        assert_eq!(subject_key("AW: Angebot"), "angebot");
        assert_eq!(subject_key("Reunión: martes"), "reunión: martes");
        assert_eq!(subject_key("Re: Re: "), "");
    }
}
