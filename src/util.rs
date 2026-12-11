use chrono::Utc;

/// Seconds since the epoch. All dates in the DB are integers: fast to index and no time zone ambiguity.
pub fn now() -> i64 {
    Utc::now().timestamp()
}

/// For partial updates (`PUT`/`PATCH`): with `#[serde(default, deserialize_with = "util::double_option")]`
/// an `Option<Option<T>>` field distinguishes "not sent" (`None`: kept), `null` (`Some(None)`) and a
/// value (`Some(Some(v))`).
pub fn double_option<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    <Option<T> as serde::Deserialize>::deserialize(d).map(Some)
}

pub fn new_id(prefix: &str) -> String {
    format!("{prefix}_{}", ulid::Ulid::generate().to_string().to_lowercase())
}

/// Bare lowercase address, without `<>` or spaces.
pub fn normalize_address(addr: &str) -> String {
    addr.trim().trim_start_matches('<').trim_end_matches('>').trim().to_lowercase()
}

/// Domain of an address (`a@B.com` → `b.com`).
pub fn domain_of(addr: &str) -> Option<String> {
    let addr = normalize_address(addr);
    let (_, domain) = addr.rsplit_once('@')?;
    (!domain.is_empty()).then(|| domain.to_string())
}

/// Truncates to `max` characters respecting UTF-8.
pub fn truncate_chars(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

/// Reasonable domain name: `[a-z0-9-]` labels, no hyphen at the edges, with a TLD.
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

/// Address that can be created here (already normalized): simple local part and valid domain.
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

/// Text that goes inside an outgoing mail header (subject, display name, values of our own
/// headers): no CR, LF, NUL or any other control character (tab becomes a space). That way no
/// data from the user or from a received message can cut the header and add another one (`Bcc:`…).
pub fn header_safe(s: &str) -> String {
    s.chars().map(|c| if c == '\t' { ' ' } else { c }).filter(|c| !c.is_control()).collect()
}

/// RFC 5322 `atext` (§3.2.3) plus the dot: what can go on each side of the `@` of a Message-ID.
fn msg_id_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-/=?^_`{|}~.".contains(&b)
}

/// Is it a valid message identifier (without `<>`)? `part@domain` (RFC 5322 §3.6.4): printable ASCII,
/// no spaces, a single `@` and the domain as dot-atom or `[…]` literal. At most 250 characters.
pub fn valid_msg_id(id: &str) -> bool {
    let Some((left, right)) = id.split_once('@') else { return false };
    let right_ok = if let Some(lit) = right.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
        !lit.is_empty() && lit.bytes().all(|b| (33..=126).contains(&b) && !b"[]\\".contains(&b))
    } else {
        !right.is_empty() && right.bytes().all(msg_id_char)
    };
    id.len() <= 250 && !left.is_empty() && left.bytes().all(msg_id_char) && right_ok
}

/// `abc@x`, `<abc@x>` or ` <abc@x> ` → `Some("<abc@x>")`; anything else (line breaks, spaces,
/// several `@`, `>` inside…) → `None`. For outgoing `Message-ID`, `In-Reply-To` and `References`: stored
/// ids come from other people's mail and aren't copied into a header without validating them.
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
        for bad in
            ["<a@b>\r\nBcc: evil@x", "a@b>\r\nBcc: evil@x", "a b@c", "a@b@c", "@b", "a@", "<a@b", "a@b>x", "a\0@b", "<a@b><c@d>", "\"a\"@b"]
        {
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
