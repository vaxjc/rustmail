use chrono::Utc;

/// Segundos desde epoch. Todas las fechas de la BD son enteros: rápidos de indexar y sin ambigüedad de zona.
pub fn now() -> i64 {
    Utc::now().timestamp()
}

/// Para cambios parciales (`PUT`/`PATCH`): con `#[serde(default, deserialize_with = "util::double_option")]`
/// un campo `Option<Option<T>>` distingue «no enviado» (`None`: se conserva), `null` (`Some(None)`) y un
/// valor (`Some(Some(v))`).
pub fn double_option<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    <Option<T> as serde::Deserialize>::deserialize(d).map(Some)
}

pub fn new_id(prefix: &str) -> String {
    format!(
        "{prefix}_{}",
        ulid::Ulid::generate().to_string().to_lowercase()
    )
}

/// Dirección desnuda en minúsculas, sin `<>` ni espacios.
pub fn normalize_address(addr: &str) -> String {
    addr.trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim()
        .to_lowercase()
}

/// Dominio de una dirección (`a@B.com` → `b.com`).
pub fn domain_of(addr: &str) -> Option<String> {
    let addr = normalize_address(addr);
    let (_, domain) = addr.rsplit_once('@')?;
    (!domain.is_empty()).then(|| domain.to_string())
}

/// Recorta a `max` caracteres respetando UTF-8.
pub fn truncate_chars(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

/// Nombre de dominio razonable: etiquetas `[a-z0-9-]`, sin guion al borde, con TLD.
pub fn valid_domain(name: &str) -> bool {
    let labels: Vec<&str> = name.split('.').collect();
    name.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
        && labels.last().is_some_and(|t| t.len() >= 2 && (t.starts_with("xn--") || t.bytes().all(|b| b.is_ascii_lowercase())))
}

/// Dirección que se puede dar de alta aquí (ya normalizada): parte local simple y dominio válido.
pub fn valid_address(addr: &str) -> bool {
    let Some((local, domain)) = addr.split_once('@') else { return false };
    !local.is_empty()
        && local.len() <= 64
        && !local.starts_with('.')
        && !local.ends_with('.')
        && !local.contains("..")
        && local.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._+-".contains(&b))
        && valid_domain(domain)
}

/// Texto que va dentro de una cabecera de correo saliente (asunto, nombre visible, valores de cabeceras
/// propias): sin CR, LF, NUL ni ningún otro carácter de control (el tabulador pasa a espacio). Así ningún
/// dato del usuario o de un correo recibido puede cortar la cabecera y añadir otra (`Bcc:`…).
pub fn header_safe(s: &str) -> String {
    s.chars().map(|c| if c == '\t' { ' ' } else { c }).filter(|c| !c.is_control()).collect()
}

/// `atext` de RFC 5322 (§3.2.3) más el punto: lo que puede ir a cada lado de la `@` de un Message-ID.
fn msg_id_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-/=?^_`{|}~.".contains(&b)
}

/// ¿Es un identificador de mensaje válido (sin `<>`)? `parte@dominio` (RFC 5322 §3.6.4): ASCII imprimible,
/// sin espacios, una sola `@` y el dominio como dot-atom o literal `[…]`. Máximo 250 caracteres.
pub fn valid_msg_id(id: &str) -> bool {
    let Some((left, right)) = id.split_once('@') else { return false };
    let right_ok = if let Some(lit) = right.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
        !lit.is_empty() && lit.bytes().all(|b| (33..=126).contains(&b) && !b"[]\\".contains(&b))
    } else {
        !right.is_empty() && right.bytes().all(msg_id_char)
    };
    id.len() <= 250 && !left.is_empty() && left.bytes().all(msg_id_char) && right_ok
}

/// `abc@x`, `<abc@x>` o ` <abc@x> ` → `Some("<abc@x>")`; cualquier otra cosa (saltos de línea, espacios,
/// varias `@`, `>` dentro…) → `None`. Para `Message-ID`, `In-Reply-To` y `References` salientes: los ids
/// guardados vienen de correos ajenos y no se copian a una cabecera sin validarlos.
pub fn msg_id_header(raw: &str) -> Option<String> {
    let t = raw.trim();
    let id = match t.strip_prefix('<') {
        Some(rest) => rest.strip_suffix('>')?,
        None => t,
    };
    valid_msg_id(id).then(|| format!("<{id}>"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_values() {
        assert_eq!(header_safe("Hola\r\nBcc: evil@x\0"), "HolaBcc: evil@x");
        assert_eq!(header_safe("a\tb\u{85}c"), "a bc");
        assert_eq!(msg_id_header("abc@x.com").as_deref(), Some("<abc@x.com>"));
        assert_eq!(msg_id_header(" <abc.1$2@[10.0.0.1]> ").as_deref(), Some("<abc.1$2@[10.0.0.1]>"));
        for bad in ["<a@b>\r\nBcc: evil@x", "a@b>\r\nBcc: evil@x", "a b@c", "a@b@c", "@b", "a@", "<a@b", "a@b>x", "a\0@b", "<a@b><c@d>", "\"a\"@b"] {
            assert_eq!(msg_id_header(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn validation() {
        assert!(valid_domain("empresa.com"));
        assert!(valid_domain("correo.mi-empresa.com.mx"));
        assert!(valid_domain("rustmail.local"));
        assert!(!valid_domain("empresa"));
        assert!(!valid_domain("-mal.com"));
        assert!(!valid_domain("a..com"));
        assert!(!valid_domain("Mayus.com"));
        assert!(valid_address("ana.perez+ventas@empresa.com"));
        assert!(!valid_address("ana perez@empresa.com"));
        assert!(!valid_address("@empresa.com"));
        assert!(!valid_address("ana@empresa"));
    }

    #[test]
    fn addresses() {
        assert_eq!(normalize_address(" <Ana@Ejemplo.COM> "), "ana@ejemplo.com");
        assert_eq!(domain_of("ana@Ejemplo.com").as_deref(), Some("ejemplo.com"));
        assert_eq!(domain_of("sin-arroba"), None);
        assert_eq!(truncate_chars("ñandú", 3), "ñan");
    }
}
