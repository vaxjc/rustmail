//! Domains posing as others: lookalike characters (homographs, `ernpresa.com`,
//! `empresа.com` with a Cyrillic "а"), punycode (`xn--…`), one or two letters changed (`empressa.com`),
//! the same brand with another ending (`empresa.co`) or the name stuffed into a subdomain
//! (`empresa.com.cuentas-seguras.example`).

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// Looks the same: letters from another alphabet, `0` for `o`, `rn` for `m`…
    Homoglyph,
    /// Same name, another ending (`.co` instead of `.com`). Only against the organization's domains.
    OtherSuffix,
    /// One or two letters of difference.
    Typo,
    /// The domain name appears as a subdomain of another.
    Embedded,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Lookalike {
    /// Sender's domain (in Unicode, as a person would see it).
    pub domain: String,
    /// Legitimate domain it imitates.
    pub target: String,
    pub reason: Reason,
    /// The imitated domain belongs to the organization (otherwise, to a usual contact).
    pub org: bool,
}

// ---------- Punycode (RFC 3492, decoding only) ----------

const BASE: u32 = 36;
const TMIN: u32 = 1;
const TMAX: u32 = 26;
const SKEW: u32 = 38;
const DAMP: u32 = 700;

fn adapt(mut delta: u32, points: u32, first: bool) -> u32 {
    delta = if first { delta / DAMP } else { delta / 2 };
    delta += delta / points;
    let mut k = 0;
    while delta > ((BASE - TMIN) * TMAX) / 2 {
        delta /= BASE - TMIN;
        k += BASE;
    }
    k + (BASE - TMIN + 1) * delta / (delta + SKEW)
}

/// Decodes a punycode label without the `xn--` prefix.
pub fn punycode_decode(input: &str) -> Option<String> {
    let (basic, rest) = match input.rfind('-') {
        Some(i) => (&input[..i], &input[i + 1..]),
        None => ("", input),
    };
    if !basic.is_ascii() {
        return None;
    }
    let mut out: Vec<char> = basic.chars().collect();
    let (mut n, mut i, mut bias) = (128u32, 0u32, 72u32);
    let bytes = rest.as_bytes();
    let mut pos = 0;
    while pos < bytes.len() {
        let old_i = i;
        let mut w = 1u32;
        let mut k = BASE;
        loop {
            let c = *bytes.get(pos)?;
            pos += 1;
            let digit = match c {
                b'a'..=b'z' => (c - b'a') as u32,
                b'A'..=b'Z' => (c - b'A') as u32,
                b'0'..=b'9' => (c - b'0') as u32 + 26,
                _ => return None,
            };
            i = i.checked_add(digit.checked_mul(w)?)?;
            let t = if k <= bias {
                TMIN
            } else if k >= bias + TMAX {
                TMAX
            } else {
                k - bias
            };
            if digit < t {
                break;
            }
            w = w.checked_mul(BASE - t)?;
            k += BASE;
        }
        let len = out.len() as u32 + 1;
        bias = adapt(i - old_i, len, old_i == 0);
        n = n.checked_add(i / len)?;
        i %= len;
        out.insert(i as usize, char::from_u32(n)?);
        i += 1;
    }
    Some(out.into_iter().collect())
}

/// Domain in Unicode (`xn--` labels decoded; if one can't be, it's left as is).
pub fn to_unicode(domain: &str) -> String {
    domain
        .trim_end_matches('.')
        .split('.')
        .map(|l| {
            let lower = l.to_lowercase();
            match lower.strip_prefix("xn--") {
                Some(p) => punycode_decode(p).unwrap_or(lower),
                None => lower,
            }
        })
        .collect::<Vec<_>>()
        .join(".")
}

pub fn has_punycode(domain: &str) -> bool {
    domain.split('.').any(|l| l.to_ascii_lowercase().starts_with("xn--"))
}

// ---------- Visual skeleton ----------

fn confusable(c: char) -> Option<&'static str> {
    Some(match c {
        // Cyrillic
        'а' => "a",
        'в' => "b",
        'ь' => "b",
        'с' => "c",
        'ԁ' => "d",
        'е' => "e",
        'ё' => "e",
        'һ' => "h",
        'і' => "l",
        'ї' => "l",
        'ј' => "j",
        'к' => "k",
        'ӏ' => "l",
        'м' => "m",
        'н' => "h",
        'о' => "o",
        'р' => "p",
        'ԛ' => "q",
        'г' => "r",
        'ѕ' => "s",
        'т' => "t",
        'п' => "n",
        'ц' => "u",
        'ԝ' => "w",
        'х' => "x",
        'у' => "y",
        'ү' => "y",
        // Greek
        'α' => "a",
        'β' => "b",
        'ε' => "e",
        'η' => "n",
        'ι' => "l",
        'κ' => "k",
        'ν' => "v",
        'ο' => "o",
        'ρ' => "p",
        'τ' => "t",
        'υ' => "u",
        'χ' => "x",
        'ω' => "w",
        // Latin with diacritics and variants
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ā' | 'ą' => "a",
        'ç' | 'ć' | 'č' => "c",
        'ď' | 'đ' => "d",
        'é' | 'è' | 'ê' | 'ë' | 'ē' | 'ę' | 'ė' | 'ě' => "e",
        'ĝ' | 'ğ' | 'ġ' | 'ɡ' => "g",
        'í' | 'ì' | 'î' | 'ï' | 'ī' | 'ı' | 'į' | 'ł' | 'ľ' | 'ĺ' => "l",
        'ñ' | 'ń' | 'ň' => "n",
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'ō' | 'ő' => "o",
        'ŕ' | 'ř' => "r",
        'ś' | 'š' | 'ş' => "s",
        'ť' | 'ţ' => "t",
        'ú' | 'ù' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' => "u",
        'ý' | 'ÿ' => "y",
        'ź' | 'ž' | 'ż' => "z",
        // ASCII that fools the eye
        '0' => "o",
        '1' | 'i' | '|' => "l",
        '5' => "s",
        _ => return None,
    })
}

/// Canonical "how it looks" form: two domains with the same skeleton are indistinguishable at a glance.
pub fn skeleton(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.to_lowercase().chars() {
        match confusable(c) {
            Some(r) => out.push_str(r),
            None => out.push(c),
        }
    }
    // Pairs that look like a single letter.
    out.replace("rn", "m").replace("vv", "w").replace("cl", "d")
}

pub fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// Registrable domain (`correo.empresa.com` → `empresa.com`), lowercased.
pub fn registrable(domain: &str) -> String {
    let d = domain.trim().trim_end_matches('.').to_lowercase();
    psl::domain_str(&d).map(str::to_string).unwrap_or(d)
}

/// (name, ending): `empresa.com.mx` → (`empresa`, `com.mx`).
pub fn split_reg(reg: &str) -> (String, String) {
    match psl::suffix_str(reg) {
        Some(s) if reg.len() > s.len() + 1 => (reg[..reg.len() - s.len() - 1].to_string(), s.to_string()),
        _ => match reg.split_once('.') {
            Some((a, b)) => (a.to_string(), b.to_string()),
            None => (reg.to_string(), String::new()),
        },
    }
}

/// Does `from_domain` imitate any of `org` (the organization's domains) or of `trusted` (usual
/// contacts)? If the domain is one of them, it's never a lookalike.
pub fn find(from_domain: &str, org: &[String], trusted: &[String]) -> Option<Lookalike> {
    let from = from_domain.trim().trim_end_matches('.').to_lowercase();
    if from.is_empty() {
        return None;
    }
    let reg_from = registrable(&from);
    let all = org.iter().map(|d| (d, true)).chain(trusted.iter().map(|d| (d, false)));
    let regs: Vec<(String, bool)> = all.map(|(d, o)| (registrable(d), o)).filter(|(d, _)| !d.is_empty()).collect();
    if regs.iter().any(|(r, _)| *r == reg_from || to_unicode(r) == to_unicode(&reg_from)) {
        return None;
    }
    let u_from = to_unicode(&reg_from);
    let sk_from = skeleton(&u_from);
    let (name_from, _) = split_reg(&u_from);
    let sk_name_from = skeleton(&name_from);
    let shown = to_unicode(&from);
    // The organization's domains first: they're the most common spoofing target.
    for (reg, is_org) in regs.iter().filter(|(_, o)| *o).chain(regs.iter().filter(|(_, o)| !*o)) {
        let u_t = to_unicode(reg);
        let (name_t, _) = split_reg(&u_t);
        let sk_name_t = skeleton(&name_t);
        let hit = |reason| Some(Lookalike { domain: shown.clone(), target: u_t.clone(), reason, org: *is_org });
        if sk_from == skeleton(&u_t) {
            return hit(Reason::Homoglyph);
        }
        if *is_org && sk_name_from == sk_name_t && name_t.chars().count() >= 3 {
            return hit(Reason::OtherSuffix);
        }
        let n = name_t.chars().count();
        let d = levenshtein(&sk_name_from, &sk_name_t);
        if (d == 1 && n >= 4) || (d == 2 && n >= 8) {
            return hit(Reason::Typo);
        }
        if *is_org && n >= 3 {
            // `empresa.com.something.example` or `empresa-com.something.example`: the name as a subdomain.
            let sub = shown.strip_suffix(&u_from).unwrap_or("").trim_end_matches('.');
            if !sub.is_empty() && sub.split(['.', '-']).any(|l| skeleton(l) == sk_name_t) {
                return hit(Reason::Embedded);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn org() -> Vec<String> {
        vec!["rustmail.com".into()]
    }

    #[test]
    fn punycode() {
        assert_eq!(punycode_decode("mnchen-3ya").as_deref(), Some("münchen"));
        assert_eq!(punycode_decode("bcher-kva").as_deref(), Some("bücher"));
        assert_eq!(to_unicode("xn--80ak6aa92e.com"), "аррӏе.com");
        assert!(has_punycode("xn--80ak6aa92e.com") && !has_punycode("rustmail.com"));
        assert_eq!(punycode_decode("!!"), None);
    }

    #[test]
    fn homoglyphs() {
        let l = find("rustrnail.com", &org(), &[]).unwrap();
        assert_eq!((l.reason, l.target.as_str(), l.org), (Reason::Homoglyph, "rustmail.com", true));
        // Cyrillic "а".
        assert_eq!(find("rustm\u{430}il.com", &org(), &[]).unwrap().reason, Reason::Homoglyph);
        assert_eq!(find("rustmáil.com", &org(), &[]).unwrap().reason, Reason::Homoglyph);
        assert_eq!(find("rustmail.com", &org(), &[]), None);
        assert_eq!(find("correo.rustmail.com", &org(), &[]), None);
        assert_eq!(skeleton("rnicrosoft"), skeleton("microsoft"));
        // Punycode of a Cyrillic domain imitating a usual contact.
        let l = find("xn--80ak6aa92e.com", &[], &["apple.com".into()]).unwrap();
        assert_eq!((l.reason, l.domain.as_str(), l.org), (Reason::Homoglyph, "аррӏе.com", false));
    }

    #[test]
    fn typos_suffix_embedded() {
        assert_eq!(find("rustmaill.com", &org(), &[]).unwrap().reason, Reason::Typo);
        assert_eq!(find("rustmal.com", &org(), &[]).unwrap().reason, Reason::Typo);
        assert_eq!(find("rustmail.co", &org(), &[]).unwrap().reason, Reason::OtherSuffix);
        assert_eq!(find("rustmail.com.cuentas-seguras.example", &org(), &[]).unwrap().reason, Reason::Embedded);
        assert_eq!(find("rustmail-com.pagos.example", &org(), &[]).unwrap().reason, Reason::Embedded);
        // Distance 2 only counts with long names.
        assert_eq!(find("proveedres.example", &[], &["proveedores.example".into()]).unwrap().reason, Reason::Typo);
        assert_eq!(find("abc.example", &[], &["xyz.example".into()]), None);
        assert_eq!(find("ibm.com", &[], &["ibx.com".into()]), None);
        // Another ending of a usual contact isn't suspicious (companies with .es and .com).
        assert_eq!(find("tienda.es", &[], &["tienda.com".into()]), None);
        assert_eq!(find("cliente.example", &org(), &["proveedor.example".into()]), None);
    }

    #[test]
    fn distance() {
        assert_eq!(levenshtein("rustmail", "rustmaill"), 1);
        assert_eq!(levenshtein("kitten", "sitting"), 3);
        assert_eq!(levenshtein("", "abc"), 3);
    }
}
