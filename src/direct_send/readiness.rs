//! «¿Puede este servidor enviar correo?»: comprobaciones en vivo antes de activar la entrega
//! directa (administración, asistente e instalador). Cada una dice qué pasa y cómo arreglarlo.
//!
//! - Puerto 25 saliente (conecta al MX de algunos buzones grandes, lee el saludo y cierra: no envía nada).
//! - IP pública, registro A del nombre del servidor, PTR (DNS inverso) que coincide y se confirma.
//! - Listas negras (Spamhaus ZEN, Barracuda, SpamCop, Mailspike) por DNS.
//! - Por dominio: SPF que incluye la IP, DKIM publicado y DMARC presente.

use super::{DirectSettings, dkim, net::{DnsError, Net}};
use crate::{db::Db, dns::{DnsRecord, Status}, util};
use serde::Serialize;
use std::net::{IpAddr, Ipv4Addr};

/// Dominios cuyo MX se usa para probar el puerto 25 (buzones grandes, siempre en línea).
pub const PROBE_DOMAINS: [&str; 3] = ["outlook.com", "yahoo.com", "icloud.com"];

/// Listas negras consultadas: (zona, nombre, web para pedir la baja).
pub const DNSBLS: [(&str, &str, &str); 4] = [
    ("zen.spamhaus.org", "Spamhaus ZEN", "https://check.spamhaus.org/"),
    ("b.barracudacentral.org", "Barracuda", "https://www.barracudacentral.org/rbl/removal-request"),
    ("bl.spamcop.net", "SpamCop", "https://www.spamcop.net/bl.shtml"),
    ("bl.mailspike.net", "Mailspike", "https://mailspike.org/iplookup.html"),
];

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Ok,
    Warn,
    Fail,
    /// No se pudo comprobar (p. ej. Spamhaus no responde a resolvers públicos).
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
pub struct Check {
    pub id: String,
    pub title: String,
    pub status: Level,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
}

/// Registro DNS que hay que crear (o pedir al proveedor, en el caso del PTR).
#[derive(Debug, Clone, Serialize)]
pub struct DnsLine {
    pub kind: String,
    pub host: String,
    pub value: String,
    pub note: String,
    pub status: Level,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub ip: Option<String>,
    pub hostname: String,
    pub checks: Vec<Check>,
    pub records: Vec<DnsLine>,
    /// Sin ningún fallo (lo «no comprobable» no bloquea).
    pub ready: bool,
    pub checked_at: i64,
}

pub struct Input<'a> {
    pub hostname: &'a str,
    pub domains: Vec<String>,
    pub settings: &'a DirectSettings,
    /// Probar el puerto 25 contra Internet (en las pruebas se usa el doble de red).
    pub probe_port25: bool,
    /// Pedir también el MX de los dominios (RustMail completa recibiendo por SMTP).
    pub include_mx: bool,
}

fn check(id: impl Into<String>, title: impl Into<String>, status: Level, detail: impl Into<String>, fix: Option<String>) -> Check {
    Check { id: id.into(), title: title.into(), status, detail: detail.into(), fix }
}

fn is_global_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    !(ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() || ip.is_broadcast() || (o[0] == 100 && (64..128).contains(&o[1])))
}

fn is_global(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_global_v4(v4),
        IpAddr::V6(v6) => !(v6.is_loopback() || v6.is_unspecified() || (v6.segments()[0] & 0xfe00) == 0xfc00 || (v6.segments()[0] & 0xffc0) == 0xfe80),
    }
}

/// IP con la que sale el correo: la configurada, la de origen, la de la ruta o la del A del servidor.
async fn public_ip(net: &dyn Net, s: &DirectSettings, hostname: &str) -> (Option<IpAddr>, Check) {
    let title = "IP pública del servidor";
    for (v, how) in [(&s.public_ip, "indicada en los ajustes"), (&s.bind_ipv4, "IP de origen configurada")] {
        if let Ok(ip) = v.parse::<IpAddr>() {
            return (Some(ip), check("ip", title, Level::Ok, format!("{ip} ({how})."), None));
        }
    }
    if let Some(ip) = net.local_ip().filter(|ip| is_global(*ip) && ip.is_ipv4()) {
        return (Some(ip), check("ip", title, Level::Ok, format!("{ip} (detectada en la interfaz de red)."), None));
    }
    let from_dns = net.ips(hostname).await.ok().and_then(|v| v.into_iter().find(|ip| ip.is_ipv4()));
    match from_dns {
        Some(ip) => (
            Some(ip),
            check(
                "ip",
                title,
                Level::Warn,
                format!("El servidor está detrás de NAT (p. ej. Docker o una nube con IP privada). Se usa {ip}, la del registro A de {hostname}."),
                Some("Si no es la IP por la que sale el correo, indícala en «IP pública» de los ajustes de envío directo.".into()),
            ),
        ),
        None => (
            None,
            check(
                "ip",
                title,
                Level::Fail,
                "No se pudo averiguar la IP pública de este servidor.",
                Some(format!("Crea el registro A de {hostname} o indica la IP en los ajustes de envío directo.")),
            ),
        ),
    }
}

/// IP con la que sale el correo (para el SPF que se propone en Dominios).
pub async fn sending_ip(net: &dyn Net, s: &DirectSettings, hostname: &str) -> Option<IpAddr> {
    public_ip(net, s, hostname).await.0
}

async fn port25(net: &dyn Net) -> Check {
    let title = "Puerto 25 de salida";
    // MX de cada dominio de prueba y, después, las pruebas a la vez (cada una puede tardar 6 s).
    let mut hosts = Vec::new();
    for d in PROBE_DOMAINS {
        if let Ok(mut mx) = net.mx(d).await {
            if !mx.is_empty() {
                mx.sort_by_key(|(p, _)| *p);
                hosts.push(mx.remove(0).1);
            }
        }
    }
    let results = futures_util::future::join_all(hosts.iter().map(|h| net.probe_port25(h))).await;
    let mut errors = Vec::new();
    for (host, r) in hosts.iter().zip(results) {
        match r {
            Ok(banner) if banner.starts_with("220") => {
                return check("port25", title, Level::Ok, format!("Abierto: {host} respondió «{}».", util::truncate_chars(&banner, 80)), None);
            }
            Ok(banner) => errors.push(format!("{host}: respuesta inesperada «{}»", util::truncate_chars(&banner, 60))),
            Err(e) => errors.push(format!("{host}: {e}")),
        }
    }
    check(
        "port25",
        title,
        Level::Fail,
        if errors.is_empty() { "No se pudo probar (¿hay DNS?).".to_string() } else { format!("Parece bloqueado. {}", errors.join("; ")) },
        Some(
            "Muchos proveedores (sobre todo las nubes grandes) bloquean el puerto 25 de salida. Pide a tu proveedor que lo abra \
             (suele ser un formulario de soporte) o usa un servicio de envío como Amazon SES."
                .into(),
        ),
    )
}

async fn forward(net: &dyn Net, hostname: &str, ip: IpAddr) -> Check {
    let title = format!("Registro A de {hostname}");
    match net.ips(hostname).await {
        Ok(v) if v.contains(&ip) => check("a", title, Level::Ok, format!("{hostname} apunta a {ip}."), None),
        Ok(v) if !v.is_empty() => check(
            "a",
            title,
            Level::Fail,
            format!("{hostname} apunta a {}, no a {ip}.", v.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(", ")),
            Some(format!("Cambia el registro A de {hostname} a {ip}.")),
        ),
        _ => check("a", title, Level::Fail, format!("{hostname} no resuelve."), Some(format!("Crea el registro A {hostname} → {ip}."))),
    }
}

async fn ptr(net: &dyn Net, hostname: &str, ip: IpAddr) -> Check {
    let title = "DNS inverso (PTR)";
    let fix = Some(format!(
        "El PTR no se crea en tu DNS: se pide al proveedor del VPS (en su panel suele llamarse «Reverse DNS» o «rDNS»). Pon {hostname} para la IP {ip}."
    ));
    let names = match net.ptr(ip).await {
        Ok(v) => v,
        Err(DnsError::Temporary(e)) => return check("ptr", title, Level::Unknown, format!("No se pudo consultar: {e}"), fix),
        Err(DnsError::NxDomain) => vec![],
    };
    let want = hostname.trim_end_matches('.').to_ascii_lowercase();
    let names: Vec<String> = names.into_iter().map(|n| n.trim_end_matches('.').to_ascii_lowercase()).collect();
    if names.is_empty() {
        return check("ptr", title, Level::Fail, format!("La IP {ip} no tiene PTR. Los grandes buzones rechazan o mandan a spam el correo de IPs sin PTR."), fix);
    }
    if !names.contains(&want) {
        return check("ptr", title, Level::Fail, format!("El PTR de {ip} es {}, pero el servidor se presenta como {want}.", names.join(", ")), fix);
    }
    match net.ips(&want).await {
        Ok(v) if v.contains(&ip) => check("ptr", title, Level::Ok, format!("{ip} → {want} → {ip} (confirmado en los dos sentidos)."), None),
        _ => check("ptr", title, Level::Warn, format!("El PTR es {want}, pero {want} no apunta de vuelta a {ip}."), Some(format!("Crea el registro A {want} → {ip}."))),
    }
}

fn reverse_v4(ip: Ipv4Addr) -> String {
    let o = ip.octets();
    format!("{}.{}.{}.{}", o[3], o[2], o[1], o[0])
}

async fn blocklists(net: &dyn Net, ip: IpAddr) -> Check {
    let title = "Listas negras (DNSBL)";
    let IpAddr::V4(v4) = ip else {
        return check("dnsbl", title, Level::Unknown, "Solo se comprueban IPv4.", None);
    };
    let mut listed = Vec::new();
    let mut unknown = Vec::new();
    let mut clean = Vec::new();
    for (zone, name, url) in DNSBLS {
        match net.a(&format!("{}.{zone}", reverse_v4(v4))).await {
            Err(DnsError::NxDomain) => clean.push(name),
            Ok(v) if v.is_empty() => clean.push(name),
            // Spamhaus responde 127.255.255.x cuando la consulta llega por un resolver público o sin permiso.
            Ok(v) if v.iter().all(|a| a.octets()[..3] == [127, 255, 255]) => {
                unknown.push(format!("{name} (no responde a resolvers públicos: usa un resolver propio para comprobarlo)"))
            }
            Ok(v) if v.iter().any(|a| a.octets()[0] == 127) => listed.push(format!("{name} ({url})")),
            Ok(_) => unknown.push(format!("{name} (respuesta extraña)")),
            Err(DnsError::Temporary(e)) => unknown.push(format!("{name} ({e})")),
        }
    }
    if !listed.is_empty() {
        return check(
            "dnsbl",
            title,
            Level::Fail,
            if unknown.is_empty() { format!("La IP {ip} está en: {}.", listed.join(", ")) } else { format!("La IP {ip} está en: {}. Sin comprobar: {}.", listed.join(", "), unknown.join("; ")) },
            Some("Pide la baja en la web de cada lista (suele ser inmediata si la IP es nueva y limpia). Si no la conceden, pide otra IP al proveedor o usa un servicio de envío.".into()),
        );
    }
    if !unknown.is_empty() {
        return check("dnsbl", title, Level::Unknown, format!("Limpia en {}. Sin comprobar: {}.", if clean.is_empty() { "ninguna".to_string() } else { clean.join(", ") }, unknown.join("; ")), None);
    }
    check("dnsbl", title, Level::Ok, format!("{ip} no aparece en {}.", clean.join(", ")), None)
}

/// ¿Autoriza el SPF publicado a `ip`? Entiende ip4/ip6, a, mx, include y redirect (hasta 3 niveles).
fn spf_allows<'a>(net: &'a dyn Net, domain: &'a str, ip: IpAddr, depth: u8) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<bool>> + Send + 'a>> {
    Box::pin(async move {
        if depth > 3 {
            return None;
        }
        let txt = net.txt(domain).await.ok()?;
        let spf: Vec<&String> = txt.iter().filter(|t| t.to_ascii_lowercase().starts_with("v=spf1")).collect();
        if spf.len() != 1 {
            return Some(false);
        }
        for term in spf[0].split_whitespace().skip(1) {
            let t = term.trim_start_matches(['+', '~', '?']);
            if term.starts_with('-') {
                continue;
            }
            let lower = t.to_ascii_lowercase();
            let (mech, arg) = lower.split_once([':', '=']).map(|(m, a)| (m.to_string(), Some(a.to_string()))).unwrap_or((lower.clone(), None));
            let hit = match mech.as_str() {
                "ip4" | "ip6" => arg.as_deref().is_some_and(|a| cidr_contains(a, ip)),
                "a" => net.ips(arg.as_deref().unwrap_or(domain)).await.is_ok_and(|v| v.contains(&ip)),
                "mx" => {
                    let mut found = false;
                    for (_, h) in net.mx(arg.as_deref().unwrap_or(domain)).await.unwrap_or_default() {
                        if net.ips(&h).await.is_ok_and(|v| v.contains(&ip)) {
                            found = true;
                            break;
                        }
                    }
                    found
                }
                "include" | "redirect" => match &arg {
                    Some(a) => spf_allows(net, a, ip, depth + 1).await == Some(true),
                    None => false,
                },
                _ => false,
            };
            if hit {
                return Some(true);
            }
        }
        Some(false)
    })
}

fn cidr_contains(spec: &str, ip: IpAddr) -> bool {
    let (addr, bits) = spec.split_once('/').map(|(a, b)| (a, b.parse::<u32>().ok())).unwrap_or((spec, None));
    match (addr.parse::<IpAddr>(), ip) {
        (Ok(IpAddr::V4(net)), IpAddr::V4(ip)) => {
            let b = bits.unwrap_or(32).min(32);
            let mask = if b == 0 { 0 } else { u32::MAX << (32 - b) };
            u32::from(net) & mask == u32::from(ip) & mask
        }
        (Ok(IpAddr::V6(net)), IpAddr::V6(ip)) => {
            let b = bits.unwrap_or(128).min(128);
            let mask = if b == 0 { 0 } else { u128::MAX << (128 - b) };
            u128::from(net) & mask == u128::from(ip) & mask
        }
        _ => false,
    }
}

/// Valor de SPF propuesto: el publicado con `ip4:` añadido, o uno nuevo.
pub fn spf_value(existing: &[String], ip: IpAddr, with_mx: bool) -> String {
    let mech = if ip.is_ipv4() { format!("ip4:{ip}") } else { format!("ip6:{ip}") };
    let current: Vec<&String> = existing.iter().filter(|t| t.to_ascii_lowercase().starts_with("v=spf1")).collect();
    if let [one] = current.as_slice() {
        if one.split_whitespace().any(|w| w.eq_ignore_ascii_case(&mech)) {
            return one.to_string();
        }
        let mut words: Vec<String> = one.split_whitespace().map(str::to_string).collect();
        let pos = words.iter().position(|w| w.to_ascii_lowercase().ends_with("all") || w.to_ascii_lowercase().starts_with("redirect=")).unwrap_or(words.len());
        words.insert(pos, mech);
        return words.join(" ");
    }
    if with_mx { format!("v=spf1 mx {mech} ~all") } else { format!("v=spf1 {mech} ~all") }
}

fn norm(s: &str) -> String {
    s.split(';').map(|p| p.split_whitespace().collect::<String>().to_ascii_lowercase()).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(";")
}

/// ¿Está publicado el TXT DKIM de la clave? (compara la clave pública, ignorando espacios).
pub async fn dkim_published(net: &dyn Net, key: &dkim::DkimKey) -> Option<bool> {
    let txt = net.txt(&key.dns_host()).await.ok()?;
    let want = norm(&key.dns_value());
    let p = |s: &str| s.split(';').find_map(|x| x.trim().strip_prefix("p=").map(|v| v.split_whitespace().collect::<String>()));
    Some(txt.iter().any(|t| norm(t) == want || p(t) == Some(key.public_key.clone())))
}

#[allow(clippy::too_many_arguments)]
async fn domain_checks(db: &Db, net: &dyn Net, domain: &str, hostname: &str, ip: Option<IpAddr>, include_mx: bool, checks: &mut Vec<Check>, records: &mut Vec<DnsLine>) -> anyhow::Result<()> {
    if include_mx {
        let mx = net.mx(domain).await.unwrap_or_default();
        let ok = mx.iter().any(|(_, h)| h.trim_end_matches('.').eq_ignore_ascii_case(hostname));
        records.push(DnsLine {
            kind: "MX".into(),
            host: domain.into(),
            value: hostname.into(),
            note: "Prioridad 10. El correo de este dominio llega a este servidor.".into(),
            status: if ok { Level::Ok } else { Level::Fail },
        });
    }
    let txt = net.txt(domain).await.unwrap_or_default();
    if let Some(ip) = ip {
        let ok = spf_allows(net, domain, ip, 0).await;
        let value = spf_value(&txt, ip, include_mx);
        let status = match ok {
            Some(true) => Level::Ok,
            None => Level::Unknown,
            Some(false) => Level::Fail,
        };
        let spf_count = txt.iter().filter(|t| t.to_ascii_lowercase().starts_with("v=spf1")).count();
        let detail = match (status, spf_count) {
            (Level::Ok, _) => format!("El SPF de {domain} autoriza a {ip}."),
            (_, 0) => format!("{domain} no tiene registro SPF."),
            (_, n) if n > 1 => format!("{domain} tiene {n} registros SPF; debe haber uno solo."),
            _ => format!("El SPF de {domain} no incluye la IP {ip}."),
        };
        checks.push(check(format!("spf:{domain}"), format!("SPF de {domain}"), status, detail, (status != Level::Ok).then(|| format!("Publica en {domain} el TXT: {value}"))));
        records.push(DnsLine { kind: "TXT".into(), host: domain.into(), value, note: "SPF: autoriza a este servidor a enviar con tu dominio (uno solo por dominio).".into(), status });
    }
    let keys = dkim::keys_for(db, domain).await?;
    if keys.is_empty() {
        checks.push(check(format!("dkim:{domain}"), format!("DKIM de {domain}"), Level::Warn, "Aún no hay clave DKIM para este dominio.", Some("Genera la clave en Administración → Envío y recepción → Firma DKIM.".into())));
    }
    // La más reciente de cada algoritmo.
    let mut shown = Vec::new();
    for k in keys.iter() {
        if shown.contains(&k.algorithm) {
            continue;
        }
        shown.push(k.algorithm.clone());
        let published = dkim_published(net, k).await;
        if k.algorithm == "ed25519" && published == Some(true) && !k.active {
            dkim::set_active(db, &k.id, true).await?;
        }
        if k.algorithm == "rsa" && published == Some(true) && !k.active {
            // Rotación: la nueva clave ya está publicada; pasa a firmar ella.
            dkim::set_active(db, &k.id, true).await?;
        }
        let status = match published {
            Some(true) => Level::Ok,
            None => Level::Unknown,
            Some(false) if k.algorithm == "ed25519" => Level::Warn,
            Some(false) => Level::Fail,
        };
        if k.algorithm == "rsa" {
            checks.push(check(
                format!("dkim:{domain}"),
                format!("DKIM de {domain}"),
                status,
                if status == Level::Ok { format!("Publicado en {}.", k.dns_host()) } else { format!("Falta el TXT {}.", k.dns_host()) },
                (status != Level::Ok).then(|| "Copia el registro TXT de la lista de abajo en tu proveedor DNS. Firmamos igualmente, pero sin publicar la clave la firma no vale.".into()),
            ));
        }
        records.push(DnsLine {
            kind: "TXT".into(),
            host: k.dns_host(),
            value: k.dns_value(),
            note: if k.algorithm == "rsa" {
                "DKIM (RSA-2048): firma tus mensajes. Imprescindible.".into()
            } else {
                "DKIM (Ed25519): firma adicional más moderna. Opcional; empieza a usarse en cuanto la publiques.".into()
            },
            status,
        });
    }

    let dmarc = net.txt(&format!("_dmarc.{domain}")).await.unwrap_or_default();
    let has = dmarc.iter().any(|t| t.to_ascii_lowercase().starts_with("v=dmarc1"));
    let status = if has { Level::Ok } else { Level::Fail };
    checks.push(check(
        format!("dmarc:{domain}"),
        format!("DMARC de {domain}"),
        status,
        if has { format!("Publicado: {}", dmarc.iter().find(|t| t.to_ascii_lowercase().starts_with("v=dmarc1")).cloned().unwrap_or_default()) } else { "No hay registro DMARC. Los grandes buzones lo exigen.".into() },
        (!has).then(|| format!("Crea el TXT _dmarc.{domain} con: v=DMARC1; p=none; adkim=r; aspf=r")),
    ));
    records.push(DnsLine {
        kind: "TXT".into(),
        host: format!("_dmarc.{domain}"),
        value: dmarc.into_iter().find(|t| t.to_ascii_lowercase().starts_with("v=dmarc1")).unwrap_or_else(|| "v=DMARC1; p=none; adkim=r; aspf=r".into()),
        note: "DMARC: empieza con p=none; cuando SPF y DKIM pasen unas semanas, súbelo a p=quarantine.".into(),
        status,
    });
    Ok(())
}

/// Ejecuta todas las comprobaciones.
pub async fn run(db: &Db, net: &dyn Net, input: Input<'_>) -> anyhow::Result<Report> {
    let hostname = input.hostname.trim_end_matches('.').to_ascii_lowercase();
    let mut checks = Vec::new();
    let mut records = Vec::new();
    if input.probe_port25 {
        checks.push(port25(net).await);
    }
    let (ip, ipcheck) = public_ip(net, input.settings, &hostname).await;
    checks.push(ipcheck);
    let ehlo = input.settings.ehlo(&hostname).to_ascii_lowercase();
    if let Some(ip) = ip {
        checks.push(forward(net, &ehlo, ip).await);
        checks.push(ptr(net, &ehlo, ip).await);
        checks.push(blocklists(net, ip).await);
        let a_ok = net.ips(&ehlo).await.is_ok_and(|v| v.contains(&ip));
        records.push(DnsLine { kind: "A".into(), host: ehlo.clone(), value: ip.to_string(), note: "Nombre del servidor de correo → su IP.".into(), status: if a_ok { Level::Ok } else { Level::Fail } });
        let ptr_ok = checks.iter().any(|c| c.id == "ptr" && c.status == Level::Ok);
        records.push(DnsLine {
            kind: "PTR".into(),
            host: ip.to_string(),
            value: ehlo.clone(),
            note: "DNS inverso: pídelo al proveedor del VPS (panel «Reverse DNS»/«rDNS»); no va en tu DNS.".into(),
            status: if ptr_ok { Level::Ok } else { Level::Fail },
        });
    }
    if ip.is_some_and(|i| i.is_ipv6()) || input.settings.ip_family != super::IpFamily::Ipv4 {
        checks.push(check("ipv6", "IPv6", Level::Warn, "Envías también por IPv6.", Some("Cada IPv6 de salida necesita su propio PTR y estar en el SPF; si no, déjalo en «solo IPv4».".into())));
    }
    for d in &input.domains {
        domain_checks(db, net, d, &hostname, ip, input.include_mx, &mut checks, &mut records).await?;
    }
    let ready = !checks.iter().any(|c| c.status == Level::Fail);
    Ok(Report { ip: ip.map(|i| i.to_string()), hostname, checks, records, ready, checked_at: util::now() })
}

/// Para Administración → Dominios en modo directo: el DKIM propio (TXT) en lugar del «del proveedor»
/// y el SPF con la IP de este servidor.
pub async fn adjust_domain_records(db: &Db, net: &dyn Net, domain: &str, ip: Option<IpAddr>, records: &mut Vec<DnsRecord>) -> anyhow::Result<()> {
    let keys = dkim::ensure_keys(db, domain).await?;
    let mut dkim_records = Vec::new();
    let mut seen = Vec::new();
    for k in &keys {
        if seen.contains(&k.algorithm) {
            continue;
        }
        seen.push(k.algorithm.clone());
        let published = dkim_published(net, k).await;
        let found = net.txt(&k.dns_host()).await.unwrap_or_default();
        dkim_records.push(DnsRecord {
            purpose: "dkim",
            kind: "TXT",
            host: k.dns_host(),
            value: k.dns_value(),
            priority: None,
            status: match published {
                Some(true) => Status::Ok,
                _ if k.algorithm == "ed25519" => Status::Optional,
                _ if found.is_empty() => Status::Missing,
                _ => Status::Mismatch,
            },
            found,
            note: Some(if k.algorithm == "rsa" {
                "Clave DKIM de este servidor (entrega directa). Si tu panel DNS lo pide, parte el valor en trozos de 255 caracteres.".into()
            } else {
                "Firma Ed25519 adicional (opcional).".into()
            }),
        });
    }
    if let Some(pos) = records.iter().position(|r| r.purpose == "dkim") {
        records.splice(pos..=pos, dkim_records);
    } else {
        records.extend(dkim_records);
    }
    if let (Some(ip), Some(spf)) = (ip, records.iter_mut().find(|r| r.purpose == "spf")) {
        spf.value = spf_value(&spf.found, ip, false);
        let ok = spf_allows(net, domain, ip, 0).await == Some(true);
        spf.status = if ok { Status::Ok } else if spf.found.is_empty() { Status::Missing } else { Status::Mismatch };
        spf.note = Some(format!("Entrega directa: el SPF debe autorizar la IP de este servidor ({ip})."));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spf_and_cidr() {
        let ip: IpAddr = "203.0.113.5".parse().unwrap();
        assert!(cidr_contains("203.0.113.0/24", ip));
        assert!(!cidr_contains("203.0.114.0/24", ip));
        assert!(cidr_contains("203.0.113.5", ip));
        assert_eq!(spf_value(&["v=spf1 include:amazonses.com ~all".into()], ip, false), "v=spf1 include:amazonses.com ip4:203.0.113.5 ~all");
        assert_eq!(spf_value(&[], ip, true), "v=spf1 mx ip4:203.0.113.5 ~all");
        assert_eq!(spf_value(&["v=spf1 ip4:203.0.113.5 -all".into()], ip, false), "v=spf1 ip4:203.0.113.5 -all");
        assert_eq!(reverse_v4("1.2.3.4".parse().unwrap()), "4.3.2.1");
        assert!(!is_global("10.0.0.1".parse().unwrap()) && !is_global("100.64.1.1".parse().unwrap()) && is_global("203.0.113.5".parse().unwrap()));
    }
}
