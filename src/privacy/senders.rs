//! Warnings about each message's sender (message header in the web app).
//!
//! - authentication: DMARC fails, or SPF and DKIM both fail → red warning;
//! - spoofing: claims to come from an organization domain and isn't authenticated → strong warning;
//! - first contact: no earlier mail from that address and you've never written to it;
//! - domain resembling one of the organization's or your usual contacts' (see `lookalike`);
//! - punycode domain (`xn--…`);
//! - Reply-To on a domain different from the sender's;
//! - misleading display name: "PayPal <x@other.example>" or "boss@company.com <x@other.example>".

use super::lookalike::{self, Lookalike};
use crate::db::Db;
use serde::Serialize;
use std::collections::{HashMap, HashSet};

/// What's known about the mailbox to judge senders (computed once per conversation).
#[derive(Debug, Clone, Default)]
pub struct Context {
    pub me: String,
    /// The organization's registrable domains (`domains` table).
    pub org: Vec<String>,
    /// Domains the user has written to or often receives authenticated mail from.
    pub trusted: Vec<String>,
    /// Known addresses: RustMail users and people you've written to.
    pub known: HashSet<String>,
}

fn domain_of(addr: &str) -> &str {
    addr.rsplit_once('@').map(|(_, d)| d).unwrap_or("")
}

pub async fn context(db: &Db, mailbox_id: &str, me: &str) -> anyhow::Result<Context> {
    let me = me.to_lowercase();
    let org: Vec<String> = sqlx::query_scalar::<_, String>("SELECT name FROM domains")
        .fetch_all(db)
        .await?
        .into_iter()
        .map(|d| lookalike::registrable(&d))
        .collect();
    let mut known: HashSet<String> =
        sqlx::query_scalar::<_, String>("SELECT lower(email) FROM users").fetch_all(db).await?.into_iter().collect();
    let sent: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT to_addrs, cc_addrs FROM messages WHERE mailbox_id = $1 AND folder = 'sent' ORDER BY received_at DESC LIMIT 1000",
    )
    .bind(mailbox_id)
    .fetch_all(db)
    .await?;
    let mut trusted: HashMap<String, usize> = HashMap::new();
    for (to, cc) in sent {
        for a in to.split(',').chain(cc.as_deref().unwrap_or("").split(',')) {
            let a = a.trim().to_lowercase();
            if a.contains('@') {
                *trusted.entry(lookalike::registrable(domain_of(&a))).or_default() += 1;
                known.insert(a);
            }
        }
    }
    // Authenticated senders with several messages: also regular correspondence.
    let regular: Vec<String> = sqlx::query_scalar(
        "SELECT from_addr FROM messages WHERE mailbox_id = $1 AND dmarc = 'pass' AND folder NOT IN ('spam', 'trash')
         GROUP BY from_addr HAVING COUNT(*) >= 3 LIMIT 300",
    )
    .bind(mailbox_id)
    .fetch_all(db)
    .await?;
    for a in regular {
        *trusted.entry(lookalike::registrable(domain_of(&a))).or_default() += 1;
    }
    let mut trusted: Vec<String> = trusted.into_keys().filter(|d| !d.is_empty() && !org.contains(d)).collect();
    trusted.sort();
    Ok(Context { me, org, trusted, known })
}

/// Is there any other earlier message (or from the same second) from this address in the mailbox?
pub async fn seen_before(db: &Db, mailbox_id: &str, message_id: &str, from: &str, received_at: i64) -> anyhow::Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM messages WHERE mailbox_id = $1 AND from_addr = $2 AND received_at <= $3 AND id <> $4)",
    )
    .bind(mailbox_id)
    .bind(from)
    .bind(received_at)
    .bind(message_id)
    .fetch_one(db)
    .await?)
}

#[derive(Debug, Clone, Default)]
pub struct MsgAuth<'a> {
    pub from: &'a str,
    /// Sender's display name (`From: Name <address>`).
    pub name: Option<&'a str>,
    pub reply_to: Option<&'a str>,
    pub spf: Option<&'a str>,
    pub dkim: Option<&'a str>,
    pub dmarc: Option<&'a str>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Punycode {
    pub ascii: String,
    pub unicode: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ReplyTo {
    pub address: String,
    pub domain: String,
}

/// The display name claims to be something other than the real address.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct DisplayName {
    /// `address`: the name contains another address; `brand`: the name of a well-known brand;
    /// `org`: the organization's name without coming from it.
    pub kind: &'static str,
    /// What the name claims (the address or the brand).
    pub claims: String,
    /// Display name as is.
    pub name: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq, Default)]
pub struct SenderReport {
    /// pass (DMARC passed) | fail | unknown
    pub auth: &'static str,
    pub spoofed_org: bool,
    pub first_time: bool,
    pub lookalike: Option<Lookalike>,
    pub punycode: Option<Punycode>,
    pub reply_to: Option<ReplyTo>,
    pub display_name: Option<DisplayName>,
}

/// Brands often spoofed in the display name (≥ 4 letters, compared by skeleton: "PayPa1"
/// counts too). If the sender's registrable domain has the same name, there's no warning.
const BRANDS: &[&str] = &[
    "paypal",
    "apple",
    "icloud",
    "microsoft",
    "outlook",
    "office365",
    "amazon",
    "netflix",
    "spotify",
    "fedex",
    "correos",
    "seur",
    "santander",
    "bbva",
    "caixabank",
    "sabadell",
    "bankinter",
    "docusign",
    "dropbox",
    "linkedin",
    "facebook",
    "instagram",
    "whatsapp",
    "adobe",
    "wetransfer",
    "binance",
    "coinbase",
    "hacienda",
    "aeat",
    "openbank",
    "revolut",
    "mercadolibre",
    "mercadopago",
];

/// Does the display name claim to be another address, a well-known brand or the organization?
pub fn display_name_spoof(cx: &Context, name: &str, from: &str) -> Option<DisplayName> {
    let name_t = name.trim();
    if name_t.is_empty() {
        return None;
    }
    let reg = lookalike::registrable(domain_of(from));
    let shown = name_t.to_string();
    // 1. An address inside the name that isn't the sender's.
    for tok in name_t.split(|c: char| c.is_whitespace() || "<>()[]\"',;:".contains(c)) {
        let tok = tok.trim_matches('.').to_lowercase();
        if let Some((l, d)) = tok.split_once('@') {
            if !l.is_empty() && d.contains('.') && tok != from && lookalike::registrable(d) != reg {
                return Some(DisplayName { kind: "address", claims: tok, name: shown });
            }
        }
    }
    let words: Vec<String> =
        lookalike::skeleton(name_t).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect();
    let joined = words.concat();
    // The real domain is compared as is (not by skeleton): `rustmаil` with a Cyrillic "а" is not `rustmail`.
    let (from_name, _) = lookalike::split_reg(&lookalike::to_unicode(&reg));
    let from_name = from_name.to_lowercase();
    // 2. The organization by name (`RustMail Support`) from outside it.
    if !cx.org.contains(&reg) {
        for org in &cx.org {
            let (n, _) = lookalike::split_reg(&lookalike::to_unicode(org));
            let sk = lookalike::skeleton(&n);
            if sk.chars().count() >= 4 && words.iter().any(|w| *w == sk) && from_name != n.to_lowercase() {
                return Some(DisplayName { kind: "org", claims: org.clone(), name: shown });
            }
        }
    }
    // 3. Well-known brands (also written with spaces: "Pay Pal").
    for b in BRANDS {
        let sk = lookalike::skeleton(b);
        let hit = words.iter().any(|w| *w == sk) || (joined.contains(&sk) && words.len() <= 4 && sk.chars().count() >= 6);
        if hit && from_name != *b {
            return Some(DisplayName { kind: "brand", claims: (*b).to_string(), name: shown });
        }
    }
    None
}

pub fn auth_failed(m: &MsgAuth) -> bool {
    let spf_bad = matches!(m.spf, Some("fail" | "softfail"));
    let dkim_bad = matches!(m.dkim, Some("fail" | "permerror"));
    m.dmarc == Some("fail") || (spf_bad && dkim_bad)
}

/// Evaluates a message. `seen_before`: there's earlier mail from that address in the mailbox.
pub fn assess(cx: &Context, m: &MsgAuth, seen_before: bool) -> Option<SenderReport> {
    let from = m.from.trim().to_lowercase();
    if from.is_empty() || from == cx.me {
        return None;
    }
    let dom = domain_of(&from).to_string();
    let reg = lookalike::registrable(&dom);
    let failed = auth_failed(m);
    let is_org = cx.org.contains(&reg);
    let verified = m.dmarc == Some("pass");
    let spoofed_org = is_org && !verified && m.spf != Some("pass") && m.dkim != Some("pass");
    let lookalike = if is_org { None } else { lookalike::find(&dom, &cx.org, &cx.trusted) };
    let punycode = lookalike::has_punycode(&dom).then(|| Punycode { ascii: dom.clone(), unicode: lookalike::to_unicode(&dom) });
    let reply_to = m
        .reply_to
        .unwrap_or("")
        .split(',')
        .map(|a| a.trim().to_lowercase())
        .find(|a| a.contains('@') && lookalike::registrable(domain_of(a)) != reg);
    Some(SenderReport {
        auth: if verified {
            "pass"
        } else if failed {
            "fail"
        } else {
            "unknown"
        },
        spoofed_org,
        first_time: !seen_before && !cx.known.contains(&from) && !is_org,
        lookalike,
        punycode,
        reply_to: reply_to.map(|a| ReplyTo { domain: domain_of(&a).to_string(), address: a }),
        display_name: m.name.and_then(|n| display_name_spoof(cx, n, &from)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cx() -> Context {
        Context {
            me: "ana@rustmail.com".into(),
            org: vec!["rustmail.com".into()],
            trusted: vec!["proveedor.example".into()],
            known: ["luis@proveedor.example".to_string()].into_iter().collect(),
        }
    }

    #[test]
    fn auth_and_spoofing() {
        let m = MsgAuth { from: "jefe@rustmail.com", spf: Some("fail"), dkim: Some("none"), dmarc: Some("fail"), ..Default::default() };
        let r = assess(&cx(), &m, true).unwrap();
        assert_eq!(r.auth, "fail");
        assert!(r.spoofed_org && !r.first_time && r.lookalike.is_none());
        let m = MsgAuth { from: "jefe@rustmail.com", spf: Some("pass"), dkim: Some("pass"), dmarc: Some("pass"), ..Default::default() };
        let r = assess(&cx(), &m, true).unwrap();
        assert_eq!((r.auth, r.spoofed_org), ("pass", false));
        let m = MsgAuth { from: "x@tienda.example", spf: Some("softfail"), dkim: Some("fail"), dmarc: Some("none"), ..Default::default() };
        assert_eq!(assess(&cx(), &m, true).unwrap().auth, "fail");
        let m = MsgAuth { from: "x@tienda.example", spf: Some("none"), dkim: Some("none"), dmarc: Some("none"), ..Default::default() };
        assert_eq!(assess(&cx(), &m, true).unwrap().auth, "unknown");
        assert!(assess(&cx(), &MsgAuth { from: "ana@rustmail.com", ..Default::default() }, false).is_none());
    }

    #[test]
    fn first_time_lookalike_reply_to() {
        let m = MsgAuth { from: "soporte@rustrnail.com", reply_to: Some("cobros@pagos.example"), ..Default::default() };
        let r = assess(&cx(), &m, false).unwrap();
        assert!(r.first_time);
        assert_eq!(r.lookalike.unwrap().target, "rustmail.com");
        assert_eq!(r.reply_to.unwrap().domain, "pagos.example");
        // A contact I've written to isn't a "first contact".
        let r = assess(
            &cx(),
            &MsgAuth { from: "luis@proveedor.example", reply_to: Some("luis@proveedor.example"), ..Default::default() },
            false,
        )
        .unwrap();
        assert!(!r.first_time && r.reply_to.is_none() && r.lookalike.is_none());
        let r = assess(&cx(), &MsgAuth { from: "x@proveedorr.example", ..Default::default() }, false).unwrap();
        assert_eq!(r.lookalike.unwrap().target, "proveedor.example");
        let r = assess(&cx(), &MsgAuth { from: "x@xn--80ak6aa92e.com", ..Default::default() }, false).unwrap();
        assert_eq!(r.punycode.unwrap().unicode, "аррӏе.com");
    }

    #[test]
    fn display_name() {
        let c = cx();
        let d = display_name_spoof(&c, "PayPal", "avisos@pagos-seguros.example").unwrap();
        assert_eq!((d.kind, d.claims.as_str()), ("brand", "paypal"));
        assert_eq!(display_name_spoof(&c, "PayPa1 Servicio", "x@evil.example").unwrap().claims, "paypal");
        assert!(display_name_spoof(&c, "PayPal", "service@paypal.com").is_none());
        let d = display_name_spoof(&c, "jefe@rustmail.com", "x@evil.example").unwrap();
        assert_eq!((d.kind, d.claims.as_str()), ("address", "jefe@rustmail.com"));
        assert!(display_name_spoof(&c, "luis@proveedor.example", "luis@proveedor.example").is_none());
        assert_eq!(display_name_spoof(&c, "RustMail Soporte", "x@evil.example").unwrap().kind, "org");
        assert!(display_name_spoof(&c, "Ana García", "ana@cliente.example").is_none());
        assert!(display_name_spoof(&c, "Ups, perdón", "ana@cliente.example").is_none());
    }
}
