//! En quién confía la web de RustMail: proxies inversos (para la IP real del cliente), nombres de host
//! (cabecera `Host`) y orígenes de las peticiones que modifican algo (defensa CSRF).
//!
//! - `RUSTMAIL_TRUSTED_PROXIES`: lista de IP o redes CIDR separadas por comas cuyo `X-Forwarded-For` se
//!   cree. Por defecto solo el propio equipo (127.0.0.0/8 y ::1). `private` añade las redes privadas
//!   (10/8, 172.16/12, 192.168/16, fc00::/7), que es lo que hace falta con Docker Compose. `none` no
//!   confía en nadie. La IP del cliente es la primera, empezando por la derecha, que no es un proxy de
//!   confianza: lo que un cliente escriba a la izquierda de esa cadena no cuenta.
//! - `RUSTMAIL_TRUSTED_HOSTS`: nombres aceptados en `Host` (separados por comas; `*` acepta cualquiera).
//!   Por defecto el de `RUSTMAIL_BASE_URL`. `localhost`, `127.0.0.1` y `[::1]` se aceptan siempre (un
//!   ataque de DNS rebinding llega con el nombre del atacante, nunca con estos). Un `Host` desconocido
//!   recibe 400, salvo `/.well-known/` (MTA-STS, ACME y WKD se sirven con el nombre de cada dominio).
//!
//! Los enlaces absolutos que genera RustMail (invitaciones, enlaces públicos de Drive, correo protegido,
//! `security.txt`) salen siempre de `RUSTMAIL_BASE_URL`, nunca de la cabecera `Host`.

use axum::{
    extract::{Request, State},
    http::{header, HeaderMap, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};
use std::{net::IpAddr, sync::{Arc, OnceLock}};

pub const PROXIES_ENV: &str = "RUSTMAIL_TRUSTED_PROXIES";
pub const HOSTS_ENV: &str = "RUSTMAIL_TRUSTED_HOSTS";

// ---------- Proxies ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Net {
    addr: IpAddr,
    prefix: u8,
}

impl Net {
    fn parse(s: &str) -> Result<Self, String> {
        let (a, p) = match s.split_once('/') {
            Some((a, p)) => (a, Some(p)),
            None => (s, None),
        };
        let addr: IpAddr = a.trim().parse().map_err(|_| format!("«{s}» no es una IP ni una red CIDR"))?;
        let max = if addr.is_ipv4() { 32 } else { 128 };
        let prefix = match p {
            Some(p) => p.trim().parse::<u8>().ok().filter(|p| *p <= max).ok_or_else(|| format!("«{s}»: el prefijo debe estar entre 0 y {max}"))?,
            None => max,
        };
        Ok(Self { addr, prefix })
    }

    fn contains(&self, ip: IpAddr) -> bool {
        match (self.addr, canonical(ip)) {
            (IpAddr::V4(n), IpAddr::V4(i)) => {
                let mask = if self.prefix == 0 { 0 } else { u32::MAX << (32 - self.prefix as u32) };
                u32::from(n) & mask == u32::from(i) & mask
            }
            (IpAddr::V6(n), IpAddr::V6(i)) => {
                let mask = if self.prefix == 0 { 0 } else { u128::MAX << (128 - self.prefix as u32) };
                u128::from(n) & mask == u128::from(i) & mask
            }
            _ => false,
        }
    }
}

/// `::ffff:10.0.0.1` → `10.0.0.1` (sockets de doble pila).
fn canonical(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v) => v.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip),
        v4 => v4,
    }
}

const LOOPBACK: &[&str] = &["127.0.0.0/8", "::1/128"];
const PRIVATE: &[&str] = &["10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "fc00::/7"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proxies(Vec<Net>);

impl Default for Proxies {
    /// Solo el propio equipo (un Caddy o nginx en el mismo servidor).
    fn default() -> Self {
        Self(LOOPBACK.iter().map(|n| Net::parse(n).expect("red válida")).collect())
    }
}

impl Proxies {
    /// `loopback`, `private`, `none` o IP/CIDR separados por comas. Vacío = por defecto (loopback).
    pub fn parse(s: &str) -> Result<Self, String> {
        let mut nets = Vec::new();
        let mut any = false;
        for item in s.split(',').map(str::trim).filter(|i| !i.is_empty()) {
            any = true;
            match item.to_ascii_lowercase().as_str() {
                "none" => {}
                "loopback" | "localhost" => nets.extend(LOOPBACK.iter().map(|n| Net::parse(n).expect("red válida"))),
                "private" => nets.extend(LOOPBACK.iter().chain(PRIVATE).map(|n| Net::parse(n).expect("red válida"))),
                _ => nets.push(Net::parse(item)?),
            }
        }
        Ok(if any { Self(nets) } else { Self::default() })
    }

    pub fn contains(&self, ip: IpAddr) -> bool {
        self.0.iter().any(|n| n.contains(ip))
    }

    /// Los de `RUSTMAIL_TRUSTED_PROXIES` (leídos una vez). Un valor inválido se rechaza al arrancar
    /// (ver [`validate_env`]); aquí cae al valor por defecto.
    pub fn from_env() -> &'static Proxies {
        static P: OnceLock<Proxies> = OnceLock::new();
        P.get_or_init(|| crate::envvar::var(PROXIES_ENV).ok().and_then(|v| Proxies::parse(&v).ok()).unwrap_or_default())
    }
}

/// IP real del cliente. `peer` es el par TCP; si es un proxy de confianza se recorre `X-Forwarded-For`
/// de derecha a izquierda saltando los proxies de confianza, y la primera IP que no lo es es el cliente.
/// Sin `peer` (servidor montado sin `ConnectInfo`, solo en pruebas) se toma la última de la cadena.
pub fn client_ip(peer: Option<IpAddr>, xff: Option<&str>, proxies: &Proxies) -> Option<IpAddr> {
    let hops: Vec<&str> = xff.map(|v| v.split(',').map(str::trim).filter(|s| !s.is_empty()).collect()).unwrap_or_default();
    let Some(peer) = peer.map(canonical) else {
        return hops.last().and_then(|s| s.parse::<IpAddr>().ok()).map(canonical);
    };
    if !proxies.contains(peer) {
        return Some(peer);
    }
    let mut current = peer;
    for hop in hops.iter().rev() {
        // Algo que no es una IP: no se puede seguir más allá del último proxy conocido.
        let Ok(ip) = hop.parse::<IpAddr>().map(canonical) else { return Some(current) };
        if !proxies.contains(ip) {
            return Some(ip);
        }
        current = ip;
    }
    Some(current)
}

/// Nombre de host de la petición (minúsculas, sin puerto ni punto final) para las rutas que dependen del
/// nombre con el que se llega (MTA-STS en `mta-sts.<dominio>`, WKD en `openpgpkey.<dominio>`).
/// `X-Forwarded-Host` solo se cree si el par TCP (`peer`) es un proxy de confianza
/// (`RUSTMAIL_TRUSTED_PROXIES`); si no, o sin `peer`, manda la cabecera `Host`. Un nombre que no es un
/// nombre de dominio válido devuelve `None`.
pub fn request_host(peer: Option<IpAddr>, headers: &HeaderMap, proxies: &Proxies) -> Option<String> {
    let first = |v: &axum::http::HeaderValue| v.to_str().ok().and_then(|s| s.split(',').next()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let forwarded = if peer.is_some_and(|p| proxies.contains(p)) { headers.get("x-forwarded-host").and_then(first) } else { None };
    let raw = forwarded.or_else(|| headers.get(header::HOST).and_then(first))?;
    let (host, _) = split_authority(&raw);
    crate::util::valid_domain(&host).then_some(host)
}

// ---------- Hosts ----------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hosts {
    any: bool,
    names: Vec<String>,
}

/// `Host` o autoridad de una URL → (nombre en minúsculas, puerto).
fn split_authority(a: &str) -> (String, Option<String>) {
    let a = a.trim().trim_end_matches('.').to_ascii_lowercase();
    if let Some(rest) = a.strip_prefix('[') {
        if let Some((h, tail)) = rest.split_once(']') {
            return (format!("[{h}]"), tail.strip_prefix(':').map(str::to_string));
        }
    }
    match a.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') && p.bytes().all(|b| b.is_ascii_digit()) => (h.trim_end_matches('.').to_string(), Some(p.to_string())),
        _ => (a, None),
    }
}

/// Autoridad (`host[:puerto]`) de una URL `esquema://autoridad/…`.
pub fn url_authority(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let auth = &rest[..end];
    let auth = auth.rsplit_once('@').map(|(_, h)| h).unwrap_or(auth);
    (!auth.is_empty()).then_some(auth)
}

fn is_loopback_name(h: &str) -> bool {
    h == "localhost" || h.ends_with(".localhost") || h == "[::1]" || h.parse::<std::net::Ipv4Addr>().is_ok_and(|i| i.is_loopback())
}

impl Hosts {
    /// `spec`: valor de `RUSTMAIL_TRUSTED_HOSTS` (o `None`); `base_url`: la URL pública.
    pub fn new(spec: Option<&str>, base_url: &str) -> Self {
        let mut names: Vec<String> = Vec::new();
        let mut any = false;
        let mut explicit = false;
        for item in spec.unwrap_or("").split(',').map(str::trim).filter(|i| !i.is_empty()) {
            explicit = true;
            if item == "*" {
                any = true;
                continue;
            }
            // Se admite también una URL completa.
            let auth = url_authority(item).unwrap_or(item);
            names.push(auth.trim().trim_end_matches('.').to_ascii_lowercase());
        }
        if !explicit || !any {
            if let Some(a) = url_authority(base_url) {
                let a = a.to_ascii_lowercase();
                if !names.contains(&a) {
                    names.push(a);
                }
            }
        }
        Self { any, names }
    }

    pub fn from_env(base_url: &str) -> Self {
        Self::new(crate::envvar::var(HOSTS_ENV).ok().as_deref(), base_url)
    }

    /// ¿Se acepta esta cabecera `Host` (o la autoridad de un `Origin`)? Una entrada sin puerto vale
    /// para cualquier puerto; con puerto, solo para ese.
    pub fn allows(&self, authority: &str) -> bool {
        if self.any {
            return true;
        }
        let (host, port) = split_authority(authority);
        if host.is_empty() {
            return false;
        }
        if is_loopback_name(&host) {
            return true;
        }
        self.names.iter().any(|n| {
            let (nh, np) = split_authority(n);
            nh == host && (np.is_none() || np == port)
        })
    }
}

/// Rutas que se sirven con cualquier `Host`: MTA-STS (`mta-sts.<dominio>`), desafíos ACME y WKD.
fn host_exempt(path: &str) -> bool {
    path.starts_with("/.well-known/") || path == "/healthz"
}

/// Rechaza (400) las peticiones con un `Host` que no es de RustMail.
pub async fn host_guard(State(hosts): State<Arc<Hosts>>, req: Request, next: Next) -> Response {
    if !host_exempt(req.uri().path()) {
        let host = req.headers().get(header::HOST).and_then(|v| v.to_str().ok()).or_else(|| req.uri().authority().map(|a| a.as_str()));
        if !host.is_some_and(|h| hosts.allows(h)) {
            // La API responde siempre con el cuerpo de error JSON habitual; el resto, en texto.
            if req.uri().path().starts_with("/api/") {
                return (StatusCode::BAD_REQUEST, [(header::CONTENT_TYPE, "application/json")], r#"{"error":"Nombre de servidor no permitido"}"#).into_response();
            }
            return (StatusCode::BAD_REQUEST, [(header::CONTENT_TYPE, "text/plain; charset=utf-8")], "Nombre de servidor no permitido\n").into_response();
        }
    }
    next.run(req).await
}

// ---------- CSRF ----------

/// ¿Puede seguir esta petición? Para métodos que modifican algo y sin clave de API (`Bearer`):
/// - con `Origin`: debe ser el mismo host de la petición o uno de confianza (`null` nunca);
/// - sin `Origin` pero con `Sec-Fetch-Site`: solo `same-origin` o `none` (el usuario escribió la URL);
/// - sin ninguna de las dos no es un navegador (todos los actuales mandan `Origin` en POST/PUT/PATCH/
///   DELETE): `curl`, la CLI y las pruebas pasan, y la cookie `SameSite=Lax` cubre lo demás.
pub fn csrf_ok(method: &Method, headers: &HeaderMap, hosts: &Hosts) -> bool {
    if matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
        return true;
    }
    let bearer = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).is_some_and(|v| v.starts_with("Bearer "));
    if bearer {
        // Un navegador no puede poner `Authorization` en una petición a otro sitio sin CORS (RustMail no lo permite).
        return true;
    }
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok()).map(|h| split_authority(h));
    if let Some(origin) = headers.get(header::ORIGIN) {
        let Some(origin) = origin.to_str().ok().map(str::trim) else { return false };
        let Some(auth) = url_authority(origin) else { return false };
        if host.as_ref().is_some_and(|h| *h == split_authority(auth)) {
            return true;
        }
        // Otro nombre de la misma instalación (RUSTMAIL_TRUSTED_HOSTS / RUSTMAIL_BASE_URL), pero no
        // cualquier `localhost`: una página local maliciosa no debe poder escribir en RustMail.
        let (oh, _) = split_authority(auth);
        return !is_loopback_name(&oh) && !hosts.any && hosts.allows(auth);
    }
    match headers.get("sec-fetch-site").and_then(|v| v.to_str().ok()) {
        Some(s) => matches!(s.trim().to_ascii_lowercase().as_str(), "same-origin" | "none"),
        None => true,
    }
}

/// Falla al arrancar si `RUSTMAIL_TRUSTED_PROXIES` no se entiende (mejor que confiar en algo inesperado).
pub fn validate_env() -> anyhow::Result<()> {
    if let Ok(v) = crate::envvar::var(PROXIES_ENV) {
        Proxies::parse(&v).map_err(|e| anyhow::anyhow!("{PROXIES_ENV}: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn proxies_and_client_ip() {
        let def = Proxies::default();
        assert!(def.contains(ip("127.0.0.1")) && def.contains(ip("::1")) && def.contains(ip("::ffff:127.0.0.1")));
        assert!(!def.contains(ip("10.0.0.5")) && !def.contains(ip("172.18.0.2")));
        let private = Proxies::parse("private").unwrap();
        assert!(private.contains(ip("172.18.0.2")) && private.contains(ip("fd00::1")) && !private.contains(ip("8.8.8.8")));
        let custom = Proxies::parse("203.0.113.0/24, 2001:db8::/32").unwrap();
        assert!(custom.contains(ip("203.0.113.77")) && custom.contains(ip("2001:db8::5")) && !custom.contains(ip("127.0.0.1")));
        assert!(Proxies::parse("10.0.0.0/33").is_err() && Proxies::parse("hola").is_err());
        assert_eq!(Proxies::parse("none").unwrap(), Proxies(vec![]));
        assert_eq!(Proxies::parse("").unwrap(), Proxies::default());

        // Par directo de Internet: se ignora X-Forwarded-For (lo escribe el cliente).
        assert_eq!(client_ip(Some(ip("198.51.100.1")), Some("1.2.3.4"), &def), Some(ip("198.51.100.1")));
        // Desde el proxy local: la última de la cadena.
        assert_eq!(client_ip(Some(ip("127.0.0.1")), Some("1.2.3.4, 198.51.100.9"), &def), Some(ip("198.51.100.9")));
        // Red privada sin `private`: el par es el cliente.
        assert_eq!(client_ip(Some(ip("172.18.0.2")), Some("198.51.100.9"), &def), Some(ip("172.18.0.2")));
        // Varios proxies de confianza: se saltan desde la derecha; lo de la izquierda no cuenta.
        assert_eq!(client_ip(Some(ip("172.18.0.2")), Some("6.6.6.6, 198.51.100.9, 10.0.0.3"), &private), Some(ip("198.51.100.9")));
        // Basura en la cadena: se queda en el último proxy conocido.
        assert_eq!(client_ip(Some(ip("127.0.0.1")), Some("nada"), &def), Some(ip("127.0.0.1")));
        assert_eq!(client_ip(Some(ip("127.0.0.1")), None, &def), Some(ip("127.0.0.1")));
    }

    #[test]
    fn request_host_trusts_forwarded_only_from_proxies() {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, "mta-sts.empresa.com:443".parse().unwrap());
        h.insert("x-forwarded-host", "mta-sts.otra.com, mta-sts.x.com".parse().unwrap());
        let def = Proxies::default();
        // Desde el proxy local: vale X-Forwarded-Host (la primera).
        assert_eq!(request_host(Some(ip("127.0.0.1")), &h, &def).as_deref(), Some("mta-sts.otra.com"));
        // Par de Internet o sin par: X-Forwarded-Host lo escribe el cliente; manda Host.
        assert_eq!(request_host(Some(ip("198.51.100.7")), &h, &def).as_deref(), Some("mta-sts.empresa.com"));
        assert_eq!(request_host(None, &h, &def).as_deref(), Some("mta-sts.empresa.com"));
        assert_eq!(request_host(Some(ip("127.0.0.1")), &h, &Proxies::parse("none").unwrap()).as_deref(), Some("mta-sts.empresa.com"));
        // Nombres no válidos.
        let mut bad = HeaderMap::new();
        bad.insert(header::HOST, "mta-sts.empresa.com/../x".parse().unwrap());
        assert_eq!(request_host(None, &bad, &def), None);
        assert_eq!(request_host(None, &HeaderMap::new(), &def), None);
    }

    #[test]
    fn hosts() {
        let h = Hosts::new(None, "https://correo.empresa.com");
        assert!(h.allows("correo.empresa.com") && h.allows("CORREO.empresa.com:443") && h.allows("localhost:8241") && h.allows("127.0.0.1:9"));
        assert!(!h.allows("evil.example") && !h.allows("correo.empresa.com.evil.example") && !h.allows(""));
        let h = Hosts::new(Some("otra.empresa.com, https://web.empresa.com:8443"), "https://correo.empresa.com");
        assert!(h.allows("otra.empresa.com") && h.allows("web.empresa.com:8443") && !h.allows("web.empresa.com:9999") && h.allows("correo.empresa.com"));
        assert!(Hosts::new(Some("*"), "https://x.com").allows("lo-que-sea"));
    }

    #[test]
    fn csrf() {
        let hosts = Hosts::new(None, "https://rustmail.example");
        let mk = |pairs: &[(&str, &str)]| {
            let mut h = HeaderMap::new();
            for (k, v) in pairs {
                h.insert(axum::http::HeaderName::from_bytes(k.as_bytes()).unwrap(), v.parse().unwrap());
            }
            h
        };
        let post = Method::POST;
        assert!(csrf_ok(&post, &mk(&[("host", "rustmail.example"), ("origin", "https://rustmail.example")]), &hosts));
        assert!(!csrf_ok(&post, &mk(&[("host", "rustmail.example"), ("origin", "https://malo.example")]), &hosts));
        assert!(!csrf_ok(&post, &mk(&[("host", "rustmail.example"), ("origin", "null")]), &hosts));
        assert!(!csrf_ok(&post, &mk(&[("host", "rustmail.example"), ("sec-fetch-site", "cross-site")]), &hosts));
        assert!(!csrf_ok(&post, &mk(&[("host", "rustmail.example"), ("sec-fetch-site", "same-site")]), &hosts));
        assert!(csrf_ok(&post, &mk(&[("host", "rustmail.example"), ("sec-fetch-site", "same-origin")]), &hosts));
        assert!(csrf_ok(&post, &mk(&[("host", "rustmail.example")]), &hosts));
        assert!(csrf_ok(&post, &mk(&[("host", "rustmail.example"), ("origin", "https://malo.example"), ("authorization", "Bearer obk_x")]), &hosts));
        assert!(csrf_ok(&Method::GET, &mk(&[("origin", "https://malo.example")]), &hosts));
        // Petición servida por 127.0.0.1 con Origin del nombre público (proxy que reescribe Host).
        assert!(csrf_ok(&post, &mk(&[("host", "127.0.0.1:8241"), ("origin", "https://rustmail.example")]), &hosts));
        // Pero una página en otro puerto de localhost no.
        assert!(!csrf_ok(&post, &mk(&[("host", "rustmail.example"), ("origin", "http://localhost:3000")]), &hosts));
    }
}
