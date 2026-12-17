//! Live check of the DNS records a domain needs, for the
//! Admin → Domains page. Works out what should be there according to the receiving mode and the
//! sending provider, looks it up and says whether it's fine, missing or doesn't match.

use crate::settings::InboundMode;
use mail_auth::MessageAuthenticator;
use serde::Serialize;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(5);
const CLOUDFLARE_MX: &str = "mx.cloudflare.net";

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ok,
    Missing,
    Mismatch,
    /// Can't be checked from here (e.g. the DKIM keys the provider gives).
    Manual,
    /// Recommended but not essential (e.g. DANE when the domain has DNSSEC).
    Optional,
}

#[derive(Debug, Clone, Serialize)]
pub struct DnsRecord {
    pub purpose: &'static str,
    pub kind: &'static str,
    pub host: String,
    pub value: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<u16>,
    pub status: Status,
    pub found: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// What's published right now for a domain.
#[derive(Debug, Default)]
pub struct Published {
    pub mx: Vec<(u16, String)>,
    pub txt: Vec<String>,
    pub dmarc: Vec<String>,
    pub host_ips: Vec<String>,
}

/// `include:` the sending provider needs in the domain's SPF, if known.
pub fn spf_include_for(relay_host: &str) -> Option<&'static str> {
    let h = relay_host.to_ascii_lowercase();
    [
        ("amazonaws.com", "include:amazonses.com"),
        ("mx.cloudflare.net", "include:_spf.mx.cloudflare.net"),
        ("postmarkapp.com", "include:spf.mtasv.net"),
        ("mailgun.org", "include:mailgun.org"),
        ("brevo.com", "include:spf.brevo.com"),
        ("sendinblue.com", "include:spf.brevo.com"),
        ("sendgrid.net", "include:sendgrid.net"),
        // Resend sends through Amazon SES: the same include (its dashboard also asks for it on the
        // `send.` bounce subdomain, together with an MX record).
        ("resend.com", "include:amazonses.com"),
        // Zoho Mail (US data center; for other regions the Zoho dashboard shows yours).
        ("smtp.zoho.com", "include:zohomail.com"),
    ]
    .into_iter()
    .find(|(k, _)| h.ends_with(k))
    .map(|(_, v)| v)
}

fn status_of(found_any: bool, matches: bool) -> Status {
    match (found_any, matches) {
        (_, true) => Status::Ok,
        (true, false) => Status::Mismatch,
        (false, false) => Status::Missing,
    }
}

/// Expected records and their status. Pure (no network) so it can be tested.
pub fn evaluate(domain: &str, hostname: &str, mode: InboundMode, relay_host: Option<&str>, p: &Published) -> Vec<DnsRecord> {
    let mut out = Vec::new();
    let mx_found: Vec<String> = p.mx.iter().map(|(pr, h)| format!("{pr} {h}")).collect();
    let mx_hosts: Vec<String> = p.mx.iter().map(|(_, h)| h.trim_end_matches('.').to_ascii_lowercase()).collect();

    match mode {
        InboundMode::Smtp => {
            let want = hostname.to_ascii_lowercase();
            out.push(DnsRecord {
                purpose: "receive",
                kind: "MX",
                host: domain.into(),
                value: want.clone(),
                priority: Some(10),
                status: status_of(!mx_hosts.is_empty(), mx_hosts.contains(&want)),
                found: mx_found,
                note: Some("Tells the Internet that mail for this domain is delivered to your server.".into()),
            });
            out.push(DnsRecord {
                purpose: "host",
                kind: "A",
                host: want,
                value: "Your server's public IP".into(),
                priority: None,
                status: if p.host_ips.is_empty() { Status::Missing } else { Status::Ok },
                found: p.host_ips.clone(),
                note: Some(
                    "The mail server's name must point to its IP. Also ask your provider for the reverse record (PTR) with this same name."
                        .into(),
                ),
            });
        }
        InboundMode::Cloudflare => {
            out.push(DnsRecord {
                purpose: "receive",
                kind: "MX",
                host: domain.into(),
                value: format!("route1.{CLOUDFLARE_MX}"),
                priority: None,
                status: status_of(!mx_hosts.is_empty(), mx_hosts.iter().any(|h| h.ends_with(CLOUDFLARE_MX))),
                found: mx_found,
                note: Some("Cloudflare adds route1, route2 and route3 when you enable Email Routing on the domain.".into()),
            });
        }
    }

    // SPF: a single v=spf1 record with the includes of whoever sends on behalf of the domain.
    let mut includes: Vec<&str> = Vec::new();
    if mode == InboundMode::Cloudflare {
        includes.push("include:_spf.mx.cloudflare.net");
    }
    // Receiving and sending through Cloudflare need the same include: it isn't repeated.
    if let Some(inc) = relay_host.and_then(spf_include_for).filter(|i| !includes.contains(i)) {
        includes.push(inc);
    }
    let spf: Vec<String> = p.txt.iter().filter(|t| t.to_ascii_lowercase().starts_with("v=spf1")).cloned().collect();
    let spf_ok = spf.len() == 1 && includes.iter().all(|i| spf[0].to_ascii_lowercase().split_whitespace().any(|w| w == *i));
    let spf_note = if spf.len() > 1 {
        "There's more than one SPF record: there must be only one. Merge them into a single record.".to_string()
    } else if relay_host.is_some() && relay_host.and_then(spf_include_for).is_none() {
        "Also add the include your sending provider tells you.".to_string()
    } else if relay_host.is_some_and(|h| h.to_ascii_lowercase().ends_with("resend.com")) {
        format!(
            "Authorize your sending provider to send mail with this domain. Resend also needs \"v=spf1 include:amazonses.com ~all\" \
             and the MX record from its dashboard on send.{domain}."
        )
    } else {
        "Authorize your sending provider to send mail with this domain.".to_string()
    };
    let mut value = String::from("v=spf1");
    for i in &includes {
        value.push(' ');
        value.push_str(i);
    }
    value.push_str(" ~all");
    out.push(DnsRecord {
        purpose: "spf",
        kind: "TXT",
        host: domain.into(),
        value,
        priority: None,
        status: status_of(!spf.is_empty(), spf_ok),
        found: spf,
        note: Some(spf_note),
    });

    out.push(DnsRecord {
        purpose: "dkim",
        kind: "CNAME",
        host: format!("<selector>._domainkey.{domain}"),
        value: "The ones your sending provider gives you".into(),
        priority: None,
        status: Status::Manual,
        found: vec![],
        note: Some("DKIM signing is done by the sending provider (in Amazon SES, \"Easy DKIM\" gives 3 CNAME records). Copy them exactly as shown in its dashboard.".into()),
    });

    let dmarc_ok = p.dmarc.iter().any(|t| t.to_ascii_lowercase().starts_with("v=dmarc1"));
    out.push(DnsRecord {
        purpose: "dmarc",
        kind: "TXT",
        host: format!("_dmarc.{domain}"),
        value: "v=DMARC1; p=none; adkim=r; aspf=r".into(),
        priority: None,
        status: status_of(!p.dmarc.is_empty(), dmarc_ok),
        found: p.dmarc.clone(),
        note: Some("Start with p=none; when SPF and DKIM pass, raise it to p=quarantine.".into()),
    });
    out
}

/// Name servers of the zone `domain` is in (its own or those of the closest parent that has them).
pub async fn nameservers(domain: &str) -> Vec<String> {
    let Ok(auth) = MessageAuthenticator::new_system_conf() else { return vec![] };
    let mut name = domain.trim_end_matches('.');
    while name.contains('.') {
        if let Ok(Ok(l)) = tokio::time::timeout(TIMEOUT, auth.resolver().ns_lookup(format!("{name}."))).await {
            let mut v: Vec<String> = l.iter().map(|n| n.to_string().trim_end_matches('.').to_ascii_lowercase()).collect();
            if !v.is_empty() {
                v.sort();
                return v;
            }
        }
        name = name.split_once('.').map(|(_, rest)| rest).unwrap_or("");
    }
    vec![]
}

/// Is the zone's DNS at Cloudflare?
pub fn at_cloudflare(nameservers: &[String]) -> bool {
    !nameservers.is_empty() && nameservers.iter().all(|n| n.ends_with(".ns.cloudflare.com"))
}

/// Real DNS lookup (system resolver). A lookup failure counts as "not published".
pub async fn lookup(domain: &str, hostname: &str, mode: InboundMode) -> anyhow::Result<Published> {
    let auth = MessageAuthenticator::new_system_conf()?;
    let r = auth.resolver();
    let fqdn = |n: &str| format!("{}.", n.trim_end_matches('.'));
    let txt_of = |name: String| async move {
        match tokio::time::timeout(TIMEOUT, r.txt_lookup(name)).await {
            Ok(Ok(l)) => {
                l.iter().map(|t| t.txt_data().iter().map(|part| String::from_utf8_lossy(part).into_owned()).collect::<String>()).collect()
            }
            _ => Vec::new(),
        }
    };
    let mx = async {
        match tokio::time::timeout(TIMEOUT, r.mx_lookup(fqdn(domain))).await {
            Ok(Ok(l)) => l
                .iter()
                .map(|m| {
                    let h = m.exchange().to_string();
                    // "MX 0 ." (null MX) means "this domain doesn't receive mail".
                    let h = h.trim_end_matches('.');
                    (m.preference(), if h.is_empty() { ".".to_string() } else { h.to_string() })
                })
                .collect(),
            _ => Vec::new(),
        }
    };
    let host_ips = async {
        if mode != InboundMode::Smtp {
            return Vec::new();
        }
        match tokio::time::timeout(TIMEOUT, r.lookup_ip(fqdn(hostname))).await {
            Ok(Ok(l)) => l.iter().map(|ip| ip.to_string()).collect(),
            _ => Vec::new(),
        }
    };
    let (mx, txt, dmarc, host_ips) = tokio::join!(mx, txt_of(fqdn(domain)), txt_of(fqdn(&format!("_dmarc.{domain}"))), host_ips);
    Ok(Published { mx, txt, dmarc, host_ips })
}

// ---------- Inbound mail encryption: MTA-STS, TLS-RPT and DANE ----------

/// What's expected to be published for inbound encryption (comes from `mail_tls`).
#[derive(Debug, Default, Clone)]
pub struct TlsExpect {
    /// MTA-STS policy served now: (text, id). `None` if MTA-STS is off.
    pub mta_sts: Option<(String, String)>,
    /// Where `mta-sts.<domain>` must point (RustMail's public name).
    pub web_host: String,
    /// Value of the `_smtp._tls` TXT (requested with MTA-STS on or if there's already TLSA).
    pub tlsrpt: String,
    /// Own MX (SMTP mode) and TLSA 3 1 1 for its current key and the next one.
    pub mx_host: Option<String>,
    pub tlsa: Vec<String>,
}

/// What's published right now for inbound encryption.
#[derive(Debug, Default, Clone)]
pub struct PublishedTls {
    pub mta_sts_txt: Vec<String>,
    /// Result of downloading `https://mta-sts.<domain>/.well-known/mta-sts.txt`.
    pub policy: Option<Result<String, String>>,
    pub tlsrpt: Vec<String>,
    pub tlsa: Vec<String>,
    /// The domain has a DS record in its parent zone (DNSSEC enabled).
    pub dnssec: bool,
}

fn norm_txt(s: &str) -> String {
    s.split(';').map(|p| p.trim().to_ascii_lowercase()).filter(|p| !p.is_empty()).collect::<Vec<_>>().join("; ")
}

/// MTA-STS, TLS-RPT and DANE records with their status. Pure (no network) so it can be tested.
pub fn evaluate_tls(domain: &str, e: &TlsExpect, p: &PublishedTls) -> Vec<DnsRecord> {
    let mut out = Vec::new();
    if let Some((text, id)) = &e.mta_sts {
        let want = crate::mail_tls::mta_sts::txt_record(id);
        let sts: Vec<String> = p.mta_sts_txt.iter().filter(|t| t.to_ascii_lowercase().starts_with("v=stsv1")).cloned().collect();
        let ok = sts.len() == 1 && norm_txt(&sts[0]) == norm_txt(&want);
        out.push(DnsRecord {
            purpose: "mta-sts",
            kind: "TXT",
            host: format!("_mta-sts.{domain}"),
            value: want,
            priority: None,
            status: status_of(!sts.is_empty(), ok),
            found: sts,
            note: Some(
                "Announces the MTA-STS policy. The id changes every time the policy changes: update it when RustMail tells you to.".into(),
            ),
        });
        let (status, found, note) = match &p.policy {
            Some(Ok(body)) if body.replace('\r', "") == text.replace('\r', "") => (Status::Ok, vec![], None),
            Some(Ok(body)) => (
                Status::Mismatch,
                vec![body.replace("\r\n", " · ").replace('\n', " · ")],
                Some("A policy different from the one RustMail serves was downloaded (cache or proxy?).".to_string()),
            ),
            Some(Err(err)) => {
                (Status::Missing, vec![], Some(format!("Couldn't download https://mta-sts.{domain}/.well-known/mta-sts.txt: {err}")))
            }
            None => (Status::Manual, vec![], None),
        };
        out.push(DnsRecord {
            purpose: "mta-sts-host",
            kind: "CNAME",
            host: format!("mta-sts.{domain}"),
            value: e.web_host.clone(),
            priority: None,
            status,
            found,
            note: Some(note.unwrap_or_else(|| {
                "Serves the policy over HTTPS. Your proxy (Caddy) or Cloudflare must have a valid certificate for this name and forward it to RustMail.".into()
            })),
        });
    }
    if e.mta_sts.is_some() || !p.tlsa.is_empty() {
        let rpt: Vec<String> = p.tlsrpt.iter().filter(|t| t.to_ascii_lowercase().starts_with("v=tlsrptv1")).cloned().collect();
        let ok = rpt.len() == 1 && norm_txt(&rpt[0]) == norm_txt(&e.tlsrpt);
        out.push(DnsRecord {
            purpose: "tlsrpt",
            kind: "TXT",
            host: format!("_smtp._tls.{domain}"),
            value: e.tlsrpt.clone(),
            priority: None,
            status: status_of(!rpt.is_empty(), ok),
            found: rpt,
            note: Some("Senders will send you daily encryption reports (TLS-RPT); RustMail summarizes them in Admin → Encryption.".into()),
        });
    }
    if let (Some(mx), Some(current)) = (&e.mx_host, e.tlsa.first()) {
        // DANE only makes sense with DNSSEC; it's shown if there is DNSSEC or if TLSA is already published.
        if p.dnssec || !p.tlsa.is_empty() {
            let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase();
            let has_current = p.tlsa.iter().any(|t| norm(t) == norm(current));
            let status = if has_current {
                Status::Ok
            } else if p.tlsa.is_empty() {
                Status::Optional
            } else {
                Status::Mismatch
            };
            let mut note = if p.dnssec {
                "DANE: with DNSSEC, senders check the key of the MX certificate. Also publish the next key's record so you can renew or rotate without interruptions.".to_string()
            } else {
                "TLSA is published but the domain doesn't have DNSSEC: senders ignore it.".to_string()
            };
            if status == Status::Mismatch {
                note = format!("No published TLSA matches the current key: senders using DANE won't deliver to you. {note}");
            }
            out.push(DnsRecord {
                purpose: "dane",
                kind: "TLSA",
                host: format!("_25._tcp.{mx}"),
                value: current.clone(),
                priority: None,
                status,
                found: p.tlsa.clone(),
                note: Some(note),
            });
            if let Some(next) = e.tlsa.get(1) {
                let has_next = p.tlsa.iter().any(|t| norm(t) == norm(next));
                out.push(DnsRecord {
                    purpose: "dane",
                    kind: "TLSA",
                    host: format!("_25._tcp.{mx}"),
                    value: next.clone(),
                    priority: None,
                    status: if has_next { Status::Ok } else { Status::Optional },
                    found: vec![],
                    note: Some("Next key: publish it now alongside the current one, so a key rotation doesn't stop validating.".into()),
                });
            }
        }
    }
    out
}

/// DNS lookup (and HTTPS for the policy) for inbound encryption.
pub async fn lookup_tls(domain: &str, mx_host: Option<&str>, fetch_policy: bool) -> anyhow::Result<PublishedTls> {
    use mail_auth::hickory_resolver::proto::rr::{RData, RecordType};
    let auth = MessageAuthenticator::new_system_conf()?;
    let r = auth.resolver();
    let fqdn = |n: &str| format!("{}.", n.trim_end_matches('.'));
    let txt_of = |name: String| async move {
        match tokio::time::timeout(TIMEOUT, r.txt_lookup(name)).await {
            Ok(Ok(l)) => {
                l.iter().map(|t| t.txt_data().iter().map(|part| String::from_utf8_lossy(part).into_owned()).collect::<String>()).collect()
            }
            _ => Vec::new(),
        }
    };
    let tlsa = async {
        let Some(mx) = mx_host else { return Vec::new() };
        match tokio::time::timeout(TIMEOUT, r.lookup(fqdn(&format!("_25._tcp.{mx}")), RecordType::TLSA)).await {
            Ok(Ok(l)) => l
                .iter()
                .filter_map(|d| match d {
                    RData::TLSA(t) => Some(format!(
                        "{} {} {} {}",
                        u8::from(t.cert_usage()),
                        u8::from(t.selector()),
                        u8::from(t.matching()),
                        hex::encode(t.cert_data())
                    )),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        }
    };
    let dnssec = async {
        matches!(tokio::time::timeout(TIMEOUT, r.lookup(fqdn(domain), RecordType::DS)).await, Ok(Ok(l)) if l.iter().next().is_some())
    };
    let policy = async {
        if !fetch_policy {
            return None;
        }
        Some(fetch_policy_text(domain).await)
    };
    let (mta_sts_txt, tlsrpt, tlsa, dnssec, policy) =
        tokio::join!(txt_of(fqdn(&format!("_mta-sts.{domain}"))), txt_of(fqdn(&format!("_smtp._tls.{domain}"))), tlsa, dnssec, policy);
    Ok(PublishedTls { mta_sts_txt, policy, tlsrpt, tlsa, dnssec })
}

/// Downloads the policy as a sender would: HTTPS with a valid certificate and no redirects.
pub async fn fetch_policy_text(domain: &str) -> Result<String, String> {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let client =
        reqwest::Client::builder().timeout(TIMEOUT).redirect(reqwest::redirect::Policy::none()).build().map_err(|e| e.to_string())?;
    let res = client.get(format!("https://mta-sts.{domain}/.well-known/mta-sts.txt")).send().await.map_err(|e| {
        let mut msg = e.to_string();
        let mut src = std::error::Error::source(&e);
        while let Some(s) = src {
            msg = format!("{msg}: {s}");
            src = s.source();
        }
        msg
    })?;
    if !res.status().is_success() {
        return Err(format!("answered {}", res.status()));
    }
    let body = res.bytes().await.map_err(|e| e.to_string())?;
    if body.len() > 64 * 1024 {
        return Err("response too large".into());
    }
    Ok(String::from_utf8_lossy(&body).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn by<'a>(r: &'a [DnsRecord], purpose: &str) -> &'a DnsRecord {
        r.iter().find(|x| x.purpose == purpose).unwrap()
    }

    #[test]
    fn resend_include() {
        assert_eq!(spf_include_for("smtp.resend.com"), Some("include:amazonses.com"));
        let p = Published { mx: vec![], txt: vec!["v=spf1 include:amazonses.com ~all".into()], dmarc: vec![], host_ips: vec![] };
        let r = evaluate("empresa.com", "mx.empresa.com", InboundMode::Smtp, Some("smtp.resend.com"), &p);
        assert_eq!(by(&r, "spf").status, Status::Ok);
        assert!(by(&r, "spf").note.as_deref().unwrap().contains("send.empresa.com"));
        let missing = Published { txt: vec!["v=spf1 mx ~all".into()], ..p };
        let r = evaluate("empresa.com", "mx.empresa.com", InboundMode::Smtp, Some("smtp.resend.com"), &missing);
        assert_eq!(by(&r, "spf").status, Status::Mismatch);
        assert!(by(&r, "spf").value.contains("include:amazonses.com"));
    }

    #[test]
    fn smtp_mode_with_ses() {
        let p = Published {
            mx: vec![(10, "mx.empresa.com".into())],
            txt: vec!["v=spf1 include:amazonses.com ~all".into(), "google-site-verification=x".into()],
            dmarc: vec![],
            host_ips: vec!["203.0.113.5".into()],
        };
        let r = evaluate("empresa.com", "mx.empresa.com", InboundMode::Smtp, Some("email-smtp.eu-west-1.amazonaws.com"), &p);
        assert_eq!(by(&r, "receive").status, Status::Ok);
        assert_eq!(by(&r, "host").status, Status::Ok);
        assert_eq!(by(&r, "spf").status, Status::Ok);
        assert_eq!(by(&r, "spf").found.len(), 1, "only SPF TXT records count");
        assert_eq!(by(&r, "dmarc").status, Status::Missing);
        assert_eq!(by(&r, "dkim").status, Status::Manual);
    }

    #[test]
    fn cloudflare_mode_detects_wrong_mx_and_double_spf() {
        let p = Published {
            mx: vec![(10, "mail.otro.com".into())],
            txt: vec!["v=spf1 include:_spf.mx.cloudflare.net ~all".into(), "v=spf1 -all".into()],
            dmarc: vec!["v=DMARC1; p=none".into()],
            host_ips: vec![],
        };
        let r = evaluate("empresa.com", "mx.empresa.com", InboundMode::Cloudflare, None, &p);
        assert_eq!(by(&r, "receive").status, Status::Mismatch);
        assert!(r.iter().all(|x| x.purpose != "host"));
        assert_eq!(by(&r, "spf").status, Status::Mismatch);
        assert!(by(&r, "spf").value.contains("include:_spf.mx.cloudflare.net"));
        assert_eq!(by(&r, "dmarc").status, Status::Ok);
    }

    #[test]
    fn mail_tls_records() {
        let text = crate::mail_tls::mta_sts::policy_text("enforce", &["mx.empresa.com".to_string()], 604800);
        let id = crate::mail_tls::mta_sts::policy_id(&text);
        let e = TlsExpect {
            mta_sts: Some((text.clone(), id.clone())),
            web_host: "rustmail.empresa.com".into(),
            tlsrpt: crate::mail_tls::tlsrpt::txt_record("empresa.com"),
            mx_host: Some("mx.empresa.com".into()),
            tlsa: vec!["3 1 1 aa".into(), "3 1 1 bb".into()],
        };
        // Nothing published and no DNSSEC: MTA-STS and TLS-RPT are missing; DANE isn't requested.
        let r = evaluate_tls("empresa.com", &e, &PublishedTls { policy: Some(Err("no response".into())), ..Default::default() });
        assert_eq!(by(&r, "mta-sts").status, Status::Missing);
        assert_eq!(by(&r, "mta-sts-host").status, Status::Missing);
        assert_eq!(by(&r, "tlsrpt").status, Status::Missing);
        assert!(r.iter().all(|x| x.purpose != "dane"));
        // Everything published (TXT with different spacing/case), old id → mismatch.
        let p = PublishedTls {
            mta_sts_txt: vec![format!("v=STSv1;id={id}")],
            policy: Some(Ok(text.replace("\r\n", "\n"))),
            tlsrpt: vec!["v=TLSRPTv1; rua=mailto:tlsrpt@empresa.com".into()],
            tlsa: vec!["3 1 1 AA".into()],
            dnssec: true,
        };
        let r = evaluate_tls("empresa.com", &e, &p);
        assert_eq!(by(&r, "mta-sts").status, Status::Ok);
        assert_eq!(by(&r, "mta-sts-host").status, Status::Ok);
        assert_eq!(by(&r, "tlsrpt").status, Status::Ok);
        let dane: Vec<_> = r.iter().filter(|x| x.purpose == "dane").collect();
        assert_eq!(dane[0].status, Status::Ok);
        assert_eq!(dane[1].status, Status::Optional);
        let old = PublishedTls { mta_sts_txt: vec!["v=STSv1; id=viejo".into()], tlsa: vec!["3 1 1 cc".into()], ..p };
        let r = evaluate_tls("empresa.com", &e, &old);
        assert_eq!(by(&r, "mta-sts").status, Status::Mismatch);
        assert_eq!(by(&r, "dane").status, Status::Mismatch);
        // MTA-STS off: nothing is requested.
        assert!(evaluate_tls("empresa.com", &TlsExpect { mta_sts: None, tlsa: vec![], ..e }, &PublishedTls::default()).is_empty());
    }
}
