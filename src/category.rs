//! Clasificación Principal / Promociones a partir de cabeceras de correo masivo.

use mail_parser::Message;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Primary,
    Promotions,
}

impl Category {
    pub fn as_str(self) -> &'static str {
        match self {
            Category::Primary => "primary",
            Category::Promotions => "promotions",
        }
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct BulkSignals {
    pub list_unsubscribe: bool,
    pub list_id: bool,
    pub bulk_precedence: bool,
    /// Cabeceras típicas de plataformas de envío masivo.
    pub esp_header: bool,
}

const ESP_HEADERS: &[&str] = &[
    "X-Campaign",
    "X-Mailchimp-Campaign",
    "X-SG-EID",
    "X-Mailgun-Tag",
    "Feedback-ID",
    "X-CSA-Complaints",
];

pub fn bulk_signals(msg: &Message<'_>) -> BulkSignals {
    let has = |name: &str| msg.header_raw(name).is_some_and(|v| !v.trim().is_empty());
    let precedence = msg
        .header_raw("Precedence")
        .map(|v| v.trim().to_ascii_lowercase())
        .unwrap_or_default();
    BulkSignals {
        list_unsubscribe: has("List-Unsubscribe"),
        list_id: has("List-Id"),
        bulk_precedence: matches!(precedence.as_str(), "bulk" | "list" | "junk"),
        esp_header: ESP_HEADERS.iter().any(|h| has(h)),
    }
}

/// Promociones = baja de lista (exigida por los grandes proveedores de correo a los remitentes masivos) o `Precedence: bulk`,
/// o dos señales débiles juntas. Una sola `List-Id` sin más (listas de discusión) se queda en Principal.
pub fn classify(s: BulkSignals) -> Category {
    let strong = s.list_unsubscribe || s.bulk_precedence;
    let weak = [s.list_id, s.esp_header].iter().filter(|b| **b).count();
    if strong || weak >= 2 {
        Category::Promotions
    } else {
        Category::Primary
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mail_parser::MessageParser;

    fn cat(raw: &str) -> Category {
        let msg = MessageParser::default().parse(raw.as_bytes()).unwrap();
        classify(bulk_signals(&msg))
    }

    #[test]
    fn newsletter_is_promotions() {
        assert_eq!(
            cat(
                "From: a@b.com\r\nList-Unsubscribe: <https://b.com/u>\r\nSubject: Oferta\r\n\r\nhola"
            ),
            Category::Promotions
        );
        assert_eq!(
            cat("From: a@b.com\r\nPrecedence: bulk\r\n\r\nhola"),
            Category::Promotions
        );
    }

    #[test]
    fn discussion_list_and_personal_stay_primary() {
        assert_eq!(
            cat("From: a@b.com\r\nList-Id: <dev.lists.b.com>\r\n\r\nhola"),
            Category::Primary
        );
        assert_eq!(
            cat("From: a@b.com\r\nSubject: Hola\r\n\r\nqué tal"),
            Category::Primary
        );
    }
}
