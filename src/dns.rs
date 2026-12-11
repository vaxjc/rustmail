//! Comprobación en vivo de los registros DNS que necesita un dominio, para la página
//! Administración → Dominios. Calcula qué debería haber según el modo de recepción y el
//! proveedor de envío, lo consulta y dice si está bien, falta o no coincide.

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
    /// No se puede comprobar desde aquí (p. ej. las claves DKIM que da el proveedor).
    Manual,
    /// Recomendable pero no imprescindible (p. ej. DANE cuando el dominio tiene DNSSEC).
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

/// Lo publicado ahora mismo para un dominio.
#[derive(Debug, Default)]
pub struct Published {
    pub mx: Vec<(u16, String)>,
    pub txt: Vec<String>,
    pub dmarc: Vec<String>,
    pub host_ips: Vec<String>,
}

/// `include:` que el proveedor de envío necesita en el SPF del dominio, si se conoce.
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
        // Zoho Mail (centro de datos de EE. UU.; para otras regiones el panel de Zoho indica el suyo).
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

/// Registros esperados y su estado. Puro (sin red) para poder probarlo.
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
                note: Some("Dice a Internet que el correo de este dominio se entrega en tu servidor.".into()),
            });
            out.push(DnsRecord {
                purpose: "host",
                kind: "A",
                host: want,
                value: "IP pública de tu servidor".into(),
                priority: None,
                status: if p.host_ips.is_empty() { Status::Missing } else { Status::Ok },
                found: p.host_ips.clone(),
                note: Some("El nombre del servidor de correo debe apuntar a su IP. Pide también a tu proveedor el registro inverso (PTR) con este mismo nombre.".into()),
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
                note: Some("Cloudflare añade route1, route2 y route3 al activar Email Routing en el dominio.".into()),
            });
        }
    }

    // SPF: un único registro v=spf1 con los include de quien envía en nombre del dominio.
    let mut includes: Vec<&str> = Vec::new();
    if mode == InboundMode::Cloudflare {
        includes.push("include:_spf.mx.cloudflare.net");
    }
    // Recibir y enviar por Cloudflare piden el mismo include: no se repite.
    if let Some(inc) = relay_host.and_then(spf_include_for).filter(|i| !includes.contains(i)) {
        includes.push(inc);
    }
    let spf: Vec<String> = p.txt.iter().filter(|t| t.to_ascii_lowercase().starts_with("v=spf1")).cloned().collect();
    let spf_ok = spf.len() == 1 && includes.iter().all(|i| spf[0].to_ascii_lowercase().split_whitespace().any(|w| w == *i));
    let spf_note = if spf.len() > 1 {
        "Hay más de un registro SPF: debe haber uno solo. Únelos en un único registro.".to_string()
    } else if relay_host.is_some() && relay_host.and_then(spf_include_for).is_none() {
        "Añade también el include que indique tu proveedor de envío.".to_string()
    } else {
        "Autoriza a tu proveedor de envío a mandar correo con este dominio.".to_string()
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
        value: "Los que te dé tu proveedor de envío".into(),
        priority: None,
        status: Status::Manual,
        found: vec![],
        note: Some("La firma DKIM la pone el proveedor de envío (en Amazon SES, «Easy DKIM» da 3 registros CNAME). Cópialos tal cual desde su panel.".into()),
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
        note: Some("Empieza con p=none; cuando SPF y DKIM pasen, súbelo a p=quarantine.".into()),
    });
    out
}

/// Consulta DNS real (resolver del sistema). Un fallo de consulta cuenta como «no publicado».
pub async fn lookup(domain: &str, hostname: &str, mode: InboundMode) -> anyhow::Result<Published> {
    let auth = MessageAuthenticator::new_system_conf()?;
    let r = auth.resolver();
    let fqdn = |n: &str| format!("{}.", n.trim_end_matches('.'));
    let txt_of = |name: String| async move {
        match tokio::time::timeout(TIMEOUT, r.txt_lookup(name)).await {
            Ok(Ok(l)) => l
                .iter()
                .map(|t| t.txt_data().iter().map(|part| String::from_utf8_lossy(part).into_owned()).collect::<String>())
                .collect(),
            _ => Vec::new(),
        }
    };
    let mx = async {
        match tokio::time::timeout(TIMEOUT, r.mx_lookup(fqdn(domain))).await {
            Ok(Ok(l)) => l
                .iter()
                .map(|m| {
                    let h = m.exchange().to_string();
                    // «MX 0 .» (null MX) significa «este dominio no recibe correo».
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

// ---------- Cifrado del correo entrante: MTA-STS, TLS-RPT y DANE ----------

/// Lo que se espera publicado para el cifrado de la entrada (sale de `mail_tls`).
#[derive(Debug, Default, Clone)]
pub struct TlsExpect {
    /// Política MTA-STS servida ahora: (texto, id). `None` si MTA-STS está apagado.
    pub mta_sts: Option<(String, String)>,
    /// A dónde debe apuntar `mta-sts.<dominio>` (el nombre público de RustMail).
    pub web_host: String,
    /// Valor del TXT `_smtp._tls` (se pide con MTA-STS activo o si ya hay TLSA).
    pub tlsrpt: String,
    /// MX propio (modo SMTP) y TLSA 3 1 1 de su clave actual y de la siguiente.
    pub mx_host: Option<String>,
    pub tlsa: Vec<String>,
}

/// Lo publicado ahora mismo para el cifrado de la entrada.
#[derive(Debug, Default, Clone)]
pub struct PublishedTls {
    pub mta_sts_txt: Vec<String>,
    /// Resultado de descargar `https://mta-sts.<dominio>/.well-known/mta-sts.txt`.
    pub policy: Option<Result<String, String>>,
    pub tlsrpt: Vec<String>,
    pub tlsa: Vec<String>,
    /// El dominio tiene registro DS en su zona padre (DNSSEC activo).
    pub dnssec: bool,
}

fn norm_txt(s: &str) -> String {
    s.split(';').map(|p| p.trim().to_ascii_lowercase()).filter(|p| !p.is_empty()).collect::<Vec<_>>().join("; ")
}

/// Registros de MTA-STS, TLS-RPT y DANE con su estado. Puro (sin red) para poder probarlo.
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
            note: Some("Anuncia la política MTA-STS. El id cambia cada vez que cambia la política: actualízalo cuando RustMail te lo indique.".into()),
        });
        let (status, found, note) = match &p.policy {
            Some(Ok(body)) if body.replace('\r', "") == text.replace('\r', "") => (Status::Ok, vec![], None),
            Some(Ok(body)) => (Status::Mismatch, vec![body.replace("\r\n", " · ").replace('\n', " · ")], Some("Se descargó una política distinta de la que sirve RustMail (¿caché o proxy?).".to_string())),
            Some(Err(err)) => (Status::Missing, vec![], Some(format!("No se pudo descargar https://mta-sts.{domain}/.well-known/mta-sts.txt: {err}"))),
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
                "Sirve la política por HTTPS. Tu proxy (Caddy) o Cloudflare deben tener un certificado válido para este nombre y reenviarlo a RustMail.".into()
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
            note: Some("Los remitentes te enviarán a diario informes de cifrado (TLS-RPT); RustMail los resume en Administración → Cifrado.".into()),
        });
    }
    if let (Some(mx), Some(current)) = (&e.mx_host, e.tlsa.first()) {
        // DANE solo tiene sentido con DNSSEC; se muestra si lo hay o si ya hay TLSA publicado.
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
                "DANE: con DNSSEC, los remitentes comprueban la clave del certificado del MX. Publica también el de la clave siguiente para poder renovar o rotar sin cortes.".to_string()
            } else {
                "Hay TLSA publicado pero el dominio no tiene DNSSEC: los remitentes lo ignoran.".to_string()
            };
            if status == Status::Mismatch {
                note = format!("Ningún TLSA publicado coincide con la clave actual: los remitentes con DANE no te entregarán. {note}");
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
                    note: Some("Clave siguiente: publícala ya junto a la actual; así una rotación de clave no deja de validar.".into()),
                });
            }
        }
    }
    out
}

/// Consulta DNS (y HTTPS de la política) para el cifrado de la entrada.
pub async fn lookup_tls(domain: &str, mx_host: Option<&str>, fetch_policy: bool) -> anyhow::Result<PublishedTls> {
    use mail_auth::hickory_resolver::proto::rr::{RData, RecordType};
    let auth = MessageAuthenticator::new_system_conf()?;
    let r = auth.resolver();
    let fqdn = |n: &str| format!("{}.", n.trim_end_matches('.'));
    let txt_of = |name: String| async move {
        match tokio::time::timeout(TIMEOUT, r.txt_lookup(name)).await {
            Ok(Ok(l)) => l
                .iter()
                .map(|t| t.txt_data().iter().map(|part| String::from_utf8_lossy(part).into_owned()).collect::<String>())
                .collect(),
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
    let (mta_sts_txt, tlsrpt, tlsa, dnssec, policy) = tokio::join!(
        txt_of(fqdn(&format!("_mta-sts.{domain}"))),
        txt_of(fqdn(&format!("_smtp._tls.{domain}"))),
        tlsa,
        dnssec,
        policy
    );
    Ok(PublishedTls { mta_sts_txt, policy, tlsrpt, tlsa, dnssec })
}

/// Descarga la política como lo haría un remitente: HTTPS con certificado válido y sin redirecciones.
pub async fn fetch_policy_text(domain: &str) -> Result<String, String> {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let client = reqwest::Client::builder()
        .timeout(TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| e.to_string())?;
    let res = client
        .get(format!("https://mta-sts.{domain}/.well-known/mta-sts.txt"))
        .send()
        .await
        .map_err(|e| {
            let mut msg = e.to_string();
            let mut src = std::error::Error::source(&e);
            while let Some(s) = src {
                msg = format!("{msg}: {s}");
                src = s.source();
            }
            msg
        })?;
    if !res.status().is_success() {
        return Err(format!("respondió {}", res.status()));
    }
    let body = res.bytes().await.map_err(|e| e.to_string())?;
    if body.len() > 64 * 1024 {
        return Err("respuesta demasiado grande".into());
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
        assert_eq!(by(&r, "spf").found.len(), 1, "solo cuenta los TXT de SPF");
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
        // Nada publicado y sin DNSSEC: faltan MTA-STS y TLS-RPT; DANE no se pide.
        let r = evaluate_tls("empresa.com", &e, &PublishedTls { policy: Some(Err("sin respuesta".into())), ..Default::default() });
        assert_eq!(by(&r, "mta-sts").status, Status::Missing);
        assert_eq!(by(&r, "mta-sts-host").status, Status::Missing);
        assert_eq!(by(&r, "tlsrpt").status, Status::Missing);
        assert!(r.iter().all(|x| x.purpose != "dane"));
        // Todo publicado (TXT con otro orden de espacios/mayúsculas), id viejo → distinto.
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
        // MTA-STS apagado: no se pide nada.
        assert!(evaluate_tls("empresa.com", &TlsExpect { mta_sts: None, tlsa: vec![], ..e }, &PublishedTls::default()).is_empty());
    }
}
