//! Address book: per-user contacts, validation, and import/export as vCard (3.0 and 4.0) and CSV.
//!
//! Parsing is lenient (what other address books export varies a lot) and never fails as a whole:
//! cards or rows without a name or a valid address are skipped and counted.

use crate::util;
use serde::{Deserialize, Serialize};

/// At most this many contacts per user.
pub const MAX_CONTACTS: i64 = 10_000;
pub const MAX_EMAILS: usize = 10;
pub const MAX_PHONES: usize = 10;
/// Largest import file accepted (bytes).
pub const MAX_IMPORT_BYTES: usize = 5 * 1024 * 1024;

/// A contact as the API receives and returns it (without id or dates).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ContactData {
    pub name: String,
    pub emails: Vec<String>,
    pub phones: Vec<String>,
    pub company: String,
    pub notes: String,
    pub favorite: bool,
}

impl ContactData {
    /// Trims, normalises addresses, drops empty and repeated values and checks the limits.
    /// Error if there's neither a name nor an address.
    pub fn normalized(mut self) -> Result<Self, String> {
        self.name = util::truncate_chars(clean_line(&self.name).trim(), 200);
        self.company = util::truncate_chars(clean_line(&self.company).trim(), 200);
        self.notes = util::truncate_chars(self.notes.trim(), 5000);
        let mut emails: Vec<String> = Vec::new();
        for e in &self.emails {
            let e = util::normalize_address(e.trim().trim_start_matches("mailto:"));
            if e.is_empty() {
                continue;
            }
            if !util::valid_address(&e) {
                return Err(format!("Invalid address: {}", util::truncate_chars(&e, 100)));
            }
            if !emails.contains(&e) {
                emails.push(e);
            }
        }
        if emails.len() > MAX_EMAILS {
            return Err(format!("A contact can have at most {MAX_EMAILS} addresses"));
        }
        let mut phones: Vec<String> = Vec::new();
        for p in &self.phones {
            let p = util::truncate_chars(clean_line(p).trim().trim_start_matches("tel:"), 50);
            if !p.is_empty() && !phones.contains(&p) {
                phones.push(p);
            }
        }
        if phones.len() > MAX_PHONES {
            return Err(format!("A contact can have at most {MAX_PHONES} phone numbers"));
        }
        self.emails = emails;
        self.phones = phones;
        if self.name.is_empty() && self.emails.is_empty() {
            return Err("Enter a name or an email address".into());
        }
        Ok(self)
    }
}

/// Without control characters (line breaks included).
fn clean_line(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

// ---------- vCard ----------

/// Lines of a vCard file with folding undone (RFC 6350 §3.2: a line starting with a space or
/// tab continues the previous one). Also joins quoted-printable soft line breaks (vCard 2.1).
fn unfold(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if let Some(rest) = line.strip_prefix([' ', '\t'])
            && let Some(last) = out.last_mut()
        {
            last.push_str(rest);
            continue;
        }
        if let Some(last) = out.last_mut()
            && last.ends_with('=')
            && last.to_ascii_uppercase().contains("QUOTED-PRINTABLE")
        {
            last.pop();
            last.push_str(line);
            continue;
        }
        out.push(line.to_string());
    }
    out
}

/// Undoes vCard text escaping: `\n`, `\,`, `\;`, `\\`.
fn unescape(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut it = v.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') | Some('N') => out.push('\n'),
                Some(o) => out.push(o),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn escape(v: &str) -> String {
    v.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "").replace(',', "\\,").replace(';', "\\;")
}

/// Splits on `sep` when it isn't escaped with `\`.
fn split_unescaped(v: &str, sep: char) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut escaped = false;
    for c in v.chars() {
        if escaped {
            out.last_mut().expect("never empty").push('\\');
            out.last_mut().expect("never empty").push(c);
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == sep {
            out.push(String::new());
        } else {
            out.last_mut().expect("never empty").push(c);
        }
    }
    out.into_iter().map(|s| unescape(&s)).collect()
}

fn decode_qp(v: &str) -> String {
    let b = v.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'='
            && i + 2 < b.len()
            && let Some(n) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(n);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Parses every card in a vCard file (versions 2.1, 3.0 and 4.0). Returns the contacts and how
/// many cards were skipped (no name and no valid address, or over the limits).
pub fn parse_vcards(text: &str) -> (Vec<ContactData>, usize) {
    let mut out = Vec::new();
    let mut skipped = 0;
    let mut cur: Option<(ContactData, String)> = None; // (contact, structured N as a fallback name)
    for line in unfold(text) {
        let Some((head, value)) = line.split_once(':') else { continue };
        // Property name without its group (`item1.EMAIL`) and its parameters.
        let mut parts = head.split(';');
        let prop = parts.next().unwrap_or("").rsplit('.').next().unwrap_or("").trim().to_ascii_uppercase();
        let params: Vec<String> = parts.map(|p| p.trim().to_ascii_uppercase()).collect();
        let qp = params.iter().any(|p| p == "ENCODING=QUOTED-PRINTABLE" || p == "QUOTED-PRINTABLE");
        let value = if qp { decode_qp(value) } else { value.to_string() };
        match prop.as_str() {
            "BEGIN" if value.trim().eq_ignore_ascii_case("VCARD") => cur = Some((ContactData::default(), String::new())),
            "END" if value.trim().eq_ignore_ascii_case("VCARD") => {
                if let Some((mut c, n)) = cur.take() {
                    if c.name.trim().is_empty() {
                        c.name = n;
                    }
                    match c.normalized() {
                        Ok(c) => out.push(c),
                        Err(_) => skipped += 1,
                    }
                }
            }
            _ => {
                let Some((c, n)) = cur.as_mut() else { continue };
                match prop.as_str() {
                    "FN" => c.name = unescape(value.trim()),
                    "N" => {
                        // Family;Given;Additional;Prefix;Suffix → "Prefix Given Additional Family Suffix".
                        let f = split_unescaped(value.trim(), ';');
                        let get = |i: usize| f.get(i).map(|s| s.trim().to_string()).unwrap_or_default();
                        *n = [get(3), get(1), get(2), get(0), get(4)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
                    }
                    "EMAIL" => {
                        let e = unescape(value.trim());
                        // Preferred first (vCard 3 `TYPE=PREF`, vCard 4 `PREF=1`).
                        if params.iter().any(|p| p == "PREF=1" || p.split([',', '=']).any(|t| t == "PREF")) {
                            c.emails.insert(0, e);
                        } else {
                            c.emails.push(e);
                        }
                    }
                    "TEL" => c.phones.push(unescape(value.trim())),
                    "ORG" => {
                        c.company =
                            split_unescaped(value.trim(), ';').into_iter().filter(|s| !s.trim().is_empty()).collect::<Vec<_>>().join(", ")
                    }
                    "NOTE" => c.notes = unescape(value.trim()),
                    "X-RUSTMAIL-FAVORITE" => c.favorite = value.trim().eq_ignore_ascii_case("true"),
                    _ => {}
                }
            }
        }
    }
    (out, skipped)
}

/// Folds a vCard line at 75 octets (RFC 6350 §3.2) without splitting UTF-8 characters.
fn fold_line(line: &str) -> String {
    let mut out = String::new();
    let mut len = 0;
    for ch in line.chars() {
        let n = ch.len_utf8();
        if len + n > 75 {
            out.push_str("\r\n ");
            len = 1;
        }
        out.push(ch);
        len += n;
    }
    out.push_str("\r\n");
    out
}

/// vCard file (version `3` or `4`) with every contact.
pub fn to_vcards(contacts: &[ContactData], version: u8) -> String {
    let v4 = version >= 4;
    let mut out = String::new();
    for c in contacts {
        out.push_str("BEGIN:VCARD\r\n");
        out.push_str(if v4 { "VERSION:4.0\r\n" } else { "VERSION:3.0\r\n" });
        let name = if c.name.is_empty() { c.emails.first().cloned().unwrap_or_default() } else { c.name.clone() };
        out.push_str(&fold_line(&format!("FN:{}", escape(&name))));
        // N is required in 3.0: the whole name as the family name is a common, harmless fallback.
        if !v4 {
            out.push_str(&fold_line(&format!("N:{};;;;", escape(&c.name))));
        }
        for (i, e) in c.emails.iter().enumerate() {
            let pref = match (i, v4) {
                (0, true) => ";PREF=1",
                (0, false) => ";TYPE=INTERNET,PREF",
                (_, false) => ";TYPE=INTERNET",
                _ => "",
            };
            out.push_str(&fold_line(&format!("EMAIL{pref}:{}", escape(e))));
        }
        for p in &c.phones {
            out.push_str(&fold_line(&format!("TEL{}:{}", if v4 { ";VALUE=text" } else { "" }, escape(p))));
        }
        if !c.company.is_empty() {
            out.push_str(&fold_line(&format!("ORG:{}", escape(&c.company))));
        }
        if !c.notes.is_empty() {
            out.push_str(&fold_line(&format!("NOTE:{}", escape(&c.notes))));
        }
        if c.favorite {
            out.push_str("X-RUSTMAIL-FAVORITE:true\r\n");
        }
        out.push_str("END:VCARD\r\n");
    }
    out
}

// ---------- CSV ----------

/// RFC 4180 records: quotes, `""` inside quotes, line breaks inside quoted fields. Accepts `,` or
/// `;` as separator (the one in the header line) and a UTF-8 BOM.
pub fn parse_csv_records(text: &str) -> Vec<Vec<String>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let first = text.lines().next().unwrap_or("");
    let sep = if first.matches(';').count() > first.matches(',').count() { ';' } else { ',' };
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        if quoted {
            match c {
                '"' if it.peek() == Some(&'"') => {
                    field.push('"');
                    it.next();
                }
                '"' => quoted = false,
                c => field.push(c),
            }
            continue;
        }
        match c {
            '"' if field.is_empty() => quoted = true,
            c if c == sep => row.push(std::mem::take(&mut field)),
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut field));
                if row.iter().any(|f| !f.trim().is_empty()) {
                    rows.push(std::mem::take(&mut row));
                } else {
                    row.clear();
                }
            }
            c => field.push(c),
        }
    }
    row.push(field);
    if row.iter().any(|f| !f.trim().is_empty()) {
        rows.push(row);
    }
    rows
}

#[derive(Clone, Copy, PartialEq)]
enum Col {
    Name,
    First,
    Middle,
    Last,
    Email,
    Phone,
    Company,
    Notes,
    Favorite,
    Other,
}

/// What a CSV column holds, from its header (the names other address books commonly export).
fn column(h: &str) -> Col {
    let h: String = h.trim().to_lowercase().chars().filter(|c| c.is_alphanumeric() || *c == ' ').collect();
    let h = h.split_whitespace().collect::<Vec<_>>().join(" ");
    let has = |w: &str| h.split(' ').any(|t| t == w);
    if h.contains("email") || h.contains("e mail") || h.starts_with("mail") || h == "correo" || h.contains("correo electronico") {
        // "E-mail 1 - Type" columns hold a label, not an address.
        return if has("type") || has("label") { Col::Other } else { Col::Email };
    }
    if h.contains("phone") || h.contains("mobile") || h.contains("telephone") || h.starts_with("tel") || h.contains("telefono") {
        return if has("type") || has("label") { Col::Other } else { Col::Phone };
    }
    match h.as_str() {
        "name" | "full name" | "display name" | "nombre completo" | "nombre" | "contact" => Col::Name,
        "first name" | "given name" | "firstname" => Col::First,
        "middle name" | "additional name" => Col::Middle,
        "last name" | "family name" | "surname" | "lastname" | "apellidos" | "apellido" => Col::Last,
        "company" | "organization" | "organisation" | "organization name" | "organization 1 name" | "empresa" => Col::Company,
        "notes" | "note" | "notas" => Col::Notes,
        "favorite" | "favourite" | "starred" | "favorito" => Col::Favorite,
        _ => Col::Other,
    }
}

/// Splits a cell that may hold several values (`a@x.com ::: b@x.com`, `a; b`).
fn multi(v: &str) -> Vec<String> {
    v.split(":::")
        .flat_map(|p| p.split(['\n']))
        .flat_map(|p| p.split(" ; "))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Contacts from a CSV with a header line. Returns the contacts and how many rows were skipped.
pub fn parse_csv(text: &str) -> (Vec<ContactData>, usize) {
    let rows = parse_csv_records(text);
    let Some((header, body)) = rows.split_first() else { return (Vec::new(), 0) };
    let cols: Vec<Col> = header.iter().map(|h| column(h)).collect();
    let mut out = Vec::new();
    let mut skipped = 0;
    for row in body {
        let mut c = ContactData::default();
        let (mut first, mut middle, mut last) = (String::new(), String::new(), String::new());
        for (i, v) in row.iter().enumerate() {
            let v = v.trim();
            if v.is_empty() {
                continue;
            }
            match cols.get(i).copied().unwrap_or(Col::Other) {
                Col::Name => c.name = v.to_string(),
                Col::First => first = v.to_string(),
                Col::Middle => middle = v.to_string(),
                Col::Last => last = v.to_string(),
                Col::Email => c.emails.extend(multi(v)),
                Col::Phone => c.phones.extend(multi(v)),
                Col::Company => c.company = v.to_string(),
                Col::Notes => c.notes = v.to_string(),
                Col::Favorite => c.favorite = matches!(v.to_lowercase().as_str(), "true" | "yes" | "1" | "x" | "sí" | "si"),
                Col::Other => {}
            }
        }
        if c.name.is_empty() {
            c.name = [first, middle, last].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
        }
        match c.normalized() {
            Ok(c) => out.push(c),
            Err(_) => skipped += 1,
        }
    }
    (out, skipped)
}

fn csv_field(v: &str) -> String {
    // Cells that a spreadsheet would run as a formula start with a quote mark instead (phone
    // numbers such as `+34 600` are left alone).
    let phone_like = v.chars().all(|c| c.is_ascii_digit() || " +-().".contains(c));
    let v = if v.starts_with(['=', '@']) || (v.starts_with(['+', '-']) && !phone_like) { format!("'{v}") } else { v.to_string() };
    if v.contains([',', '"', '\n', '\r', ';']) { format!("\"{}\"", v.replace('"', "\"\"")) } else { v }
}

/// CSV with a header line: Name, E-mail 1…n, Phone 1…n, Company, Notes, Favorite.
pub fn to_csv(contacts: &[ContactData]) -> String {
    let ne = contacts.iter().map(|c| c.emails.len()).max().unwrap_or(0).max(1);
    let np = contacts.iter().map(|c| c.phones.len()).max().unwrap_or(0).max(1);
    let mut header = vec!["Name".to_string()];
    header.extend((1..=ne).map(|i| format!("E-mail {i}")));
    header.extend((1..=np).map(|i| format!("Phone {i}")));
    header.extend(["Company".into(), "Notes".into(), "Favorite".into()]);
    let mut out = header.join(",") + "\r\n";
    for c in contacts {
        let mut row = vec![csv_field(&c.name)];
        row.extend((0..ne).map(|i| csv_field(c.emails.get(i).map(String::as_str).unwrap_or(""))));
        row.extend((0..np).map(|i| csv_field(c.phones.get(i).map(String::as_str).unwrap_or(""))));
        row.extend([csv_field(&c.company), csv_field(&c.notes), if c.favorite { "true".into() } else { String::new() }]);
        out.push_str(&row.join(","));
        out.push_str("\r\n");
    }
    out
}

/// vCard or CSV, by content.
pub fn parse_any(text: &str) -> (Vec<ContactData>, usize) {
    if text.to_ascii_uppercase().contains("BEGIN:VCARD") { parse_vcards(text) } else { parse_csv(text) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes() {
        let c = ContactData {
            name: "  Ana\nRuiz ".into(),
            emails: vec![" Ana@Example.COM".into(), "ana@example.com".into(), "".into()],
            phones: vec![" +34 600 ".into(), "+34 600".into()],
            ..Default::default()
        }
        .normalized()
        .unwrap();
        assert_eq!(c.name, "Ana Ruiz");
        assert_eq!(c.emails, vec!["ana@example.com"]);
        assert_eq!(c.phones, vec!["+34 600"]);
        assert!(ContactData::default().normalized().is_err());
        assert!(ContactData { emails: vec!["not an address".into()], ..Default::default() }.normalized().is_err());
        assert!(ContactData { emails: vec!["only@mail.example".into()], ..Default::default() }.normalized().is_ok());
    }

    #[test]
    fn vcard_3_and_4() {
        let text = "BEGIN:VCARD\r\nVERSION:3.0\r\nN:Ruiz;Ana;;Dr.;\r\nEMAIL;TYPE=INTERNET:otra@example.com\r\nitem1.EMAIL;TYPE=INTERNET,PREF:ana@example.com\r\nTEL;TYPE=CELL:+34 600 000 000\r\nORG:Ejemplo\\, S.L.;Ventas\r\nNOTE:Primera línea\\nsegunda\r\nEND:VCARD\r\n\
BEGIN:VCARD\r\nVERSION:4.0\r\nFN:Bo Li\r\nEMAIL;PREF=1:bo@example.org\r\nTEL;VALUE=uri:tel:+1-555-0100\r\nNOTE:una nota muy larga que se pliega en vari\r\n as líneas\r\nEND:VCARD\r\n\
BEGIN:VCARD\r\nVERSION:3.0\r\nTEL:123\r\nEND:VCARD\r\n";
        let (cs, skipped) = parse_vcards(text);
        assert_eq!(skipped, 1, "a card without name or address");
        assert_eq!(cs.len(), 2);
        assert_eq!(cs[0].name, "Dr. Ana Ruiz");
        assert_eq!(cs[0].emails, vec!["ana@example.com", "otra@example.com"]);
        assert_eq!(cs[0].phones, vec!["+34 600 000 000"]);
        assert_eq!(cs[0].company, "Ejemplo, S.L., Ventas");
        assert_eq!(cs[0].notes, "Primera línea\nsegunda");
        assert_eq!(cs[1].name, "Bo Li");
        assert_eq!(cs[1].phones, vec!["+1-555-0100"]);
        assert_eq!(cs[1].notes, "una nota muy larga que se pliega en varias líneas");
    }

    #[test]
    fn vcard_quoted_printable() {
        let text = "BEGIN:VCARD\nVERSION:2.1\nFN;ENCODING=QUOTED-PRINTABLE;CHARSET=UTF-8:Jos=C3=A9 P=\n=C3=A9rez\nEMAIL:jose@example.com\nEND:VCARD\n";
        let (cs, _) = parse_vcards(text);
        assert_eq!(cs[0].name, "José Pérez");
    }

    #[test]
    fn vcard_roundtrip() {
        let cs = vec![
            ContactData {
                name: "Ana; Ruiz, \"la jefa\"".into(),
                emails: vec!["ana@example.com".into(), "ana2@example.com".into()],
                phones: vec!["+34 600".into()],
                company: "Ejemplo".into(),
                notes: "línea 1\nlínea 2 ".repeat(10).trim().into(),
                favorite: true,
            },
            ContactData { name: String::new(), emails: vec!["solo@example.com".into()], ..Default::default() },
        ];
        for v in [3, 4] {
            let text = to_vcards(&cs, v);
            assert!(text.lines().all(|l| l.len() <= 76), "folded at 75 octets");
            let (back, skipped) = parse_vcards(&text);
            assert_eq!(skipped, 0);
            assert_eq!(back[0], cs[0], "version {v}");
            assert_eq!(back[1].emails, cs[1].emails);
            assert_eq!(back[1].name, "solo@example.com");
        }
    }

    #[test]
    fn csv_import_and_export() {
        let text = "\u{feff}First Name,Last Name,E-mail 1 - Type,E-mail 1 - Value,E-mail 2 - Value,Phone 1 - Value,Organization 1 - Name,Notes\r\n\
Ana,Ruiz,Work,ana@example.com,ana2@example.com ::: ana3@example.com,+34 600,\"Ejemplo, S.L.\",\"Dos\nlíneas\"\r\n\
,,,,,,,\r\n\
Sin,Correo,,,,,,\r\n\
,,,bo@example.org,,,,\r\n";
        let (cs, skipped) = parse_csv(text);
        assert_eq!(cs.len(), 3);
        assert_eq!(skipped, 0);
        assert_eq!(cs[0].name, "Ana Ruiz");
        assert_eq!(cs[0].emails, vec!["ana@example.com", "ana2@example.com", "ana3@example.com"]);
        assert_eq!(cs[0].company, "Ejemplo, S.L.");
        assert_eq!(cs[0].notes, "Dos\nlíneas");
        assert_eq!(cs[1].name, "Sin Correo");
        assert_eq!(cs[2].emails, vec!["bo@example.org"]);

        let semi = parse_csv("Nombre;Correo\nAna;ana@example.com\n").0;
        assert_eq!(semi[0].emails, vec!["ana@example.com"]);

        let exported = to_csv(&cs);
        assert!(exported.starts_with("Name,E-mail 1,E-mail 2,E-mail 3,Phone 1,Company,Notes,Favorite\r\n"));
        let (back, _) = parse_csv(&exported);
        assert_eq!(back, cs);
        // Formula injection is neutralised.
        assert!(to_csv(&[ContactData { name: "=HYPERLINK(\"x\")".into(), ..Default::default() }]).contains("\"'=HYPERLINK(\"\"x\"\")\""));
        assert_eq!(parse_any("BEGIN:VCARD\nFN:A\nEND:VCARD").0.len(), 1);
    }
}
