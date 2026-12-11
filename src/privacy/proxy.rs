//! Proxy de imágenes remotas de los correos.
//!
//! El navegador nunca pide nada al remitente: pide `/api/mail/proxy?u=…&sig=…` a RustMail y RustMail
//! descarga la imagen sin cookies, sin `Referer` y con un User-Agent genérico. Así el remitente no
//! ve la IP del lector, su navegador ni (con la caché) cuántas veces abre el mensaje.
//!
//! No es un proxy abierto:
//! - la URL va firmada con HMAC-SHA256 (secreto del servidor + buzón del usuario): solo sirve para
//!   el usuario al que se le mostró el mensaje y no se pueden fabricar URLs nuevas;
//! - solo http/https, sin usuario/contraseña en la URL;
//! - **SSRF**: se rechazan IPs privadas, de bucle local, de enlace local (incluida la de metadatos
//!   169.254.169.254), CGNAT, multidifusión, reservadas y sus equivalentes IPv6 (también las IPv4
//!   incrustadas en IPv6). La comprobación se hace *después* de resolver el DNS y el cliente HTTP
//!   usa un resolvedor propio que vuelve a filtrar, así que un nombre que cambia de IP entre la
//!   comprobación y la conexión (DNS rebinding) tampoco pasa. Las redirecciones se siguen a mano
//!   (máximo 4) y cada salto se valida igual;
//! - límite de tamaño (10 MB), tiempos de espera y solo tipos de imagen (sin SVG).
//!
//! Para pruebas locales existe una lista de excepciones (IPs o redes) desactivada por defecto:
//! ajuste `privacy_proxy_allow` o variable `RUSTMAIL_PROXY_ALLOW_PRIVATE` (p. ej. `127.0.0.1`).
//! **Nunca** la actives en producción.

use crate::{db::Db, settings};
use base64::Engine as _;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

pub const MAX_BYTES: usize = 10 * 1024 * 1024;
const MAX_REDIRECTS: usize = 4;
const USER_AGENT: &str = "Mozilla/5.0 (compatible; ImageProxy/1.0)";
pub const SECRET_KEY: &str = "privacy_proxy_secret";
pub const ALLOW_KEY: &str = "privacy_proxy_allow";
pub const ALLOW_ENV: &str = "RUSTMAIL_PROXY_ALLOW_PRIVATE";

/// Tipos que se reenvían. SVG no: puede llevar scripts si alguien abre la URL directamente.
const IMAGE_TYPES: &[&str] = &["image/png", "image/jpeg", "image/jpg", "image/pjpeg", "image/gif", "image/webp", "image/avif", "image/bmp", "image/x-icon", "image/vnd.microsoft.icon"];

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ProxyError {
    #[error("URL no válida")]
    BadUrl,
    #[error("Destino no permitido")]
    Forbidden,
    #[error("La imagen supera el tamaño máximo")]
    TooLarge,
    #[error("El recurso no es una imagen")]
    NotImage,
    #[error("No se pudo descargar la imagen: {0}")]
    Upstream(String),
}

// ---------- Firma ----------

/// Secreto del proxy (se crea la primera vez).
pub async fn secret(db: &Db) -> anyhow::Result<String> {
    if let Some(s) = settings::get::<String>(db, SECRET_KEY).await? {
        return Ok(s);
    }
    let s = settings::new_secret();
    sqlx::query("INSERT INTO settings (key, value) VALUES (?, ?) ON CONFLICT(key) DO NOTHING")
        .bind(SECRET_KEY)
        .bind(serde_json::to_string(&s)?)
        .execute(db)
        .await?;
    Ok(settings::get(db, SECRET_KEY).await?.unwrap_or(s))
}

fn mac(secret: &str, mailbox_id: &str, url: &str) -> Hmac<Sha256> {
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(secret.as_bytes()).expect("HMAC acepta cualquier longitud");
    m.update(mailbox_id.as_bytes());
    m.update(b"\n");
    m.update(url.as_bytes());
    m
}

pub fn sign(secret: &str, mailbox_id: &str, url: &str) -> String {
    hex::encode(&mac(secret, mailbox_id, url).finalize().into_bytes()[..20])
}

/// Comparación en tiempo constante (vía `verify_truncated_left`).
pub fn verify(secret: &str, mailbox_id: &str, url: &str, sig: &str) -> bool {
    let Ok(bytes) = hex::decode(sig) else { return false };
    bytes.len() == 20 && mac(secret, mailbox_id, url).verify_truncated_left(&bytes).is_ok()
}

/// URL del proxy para una imagen remota absoluta.
pub fn proxy_url(secret: &str, mailbox_id: &str, url: &str) -> String {
    let u = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(url.as_bytes());
    format!("/api/mail/proxy?u={u}&sig={}", sign(secret, mailbox_id, url))
}

pub fn decode_param(u: &str) -> Option<String> {
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(u.trim_end_matches('=')).ok()?;
    String::from_utf8(bytes).ok()
}

// ---------- SSRF ----------

/// Direcciones a las que el proxy nunca se conecta.
pub fn ip_blocked(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v4_blocked(v),
        IpAddr::V6(v) => v6_blocked(v),
    }
}

fn v4_blocked(v: Ipv4Addr) -> bool {
    let o = v.octets();
    v.is_unspecified()
        || v.is_loopback()                                   // 127.0.0.0/8
        || v.is_private()                                    // 10/8, 172.16/12, 192.168/16
        || v.is_link_local()                                 // 169.254/16 (metadatos de la nube)
        || v.is_broadcast()
        || v.is_multicast()                                  // 224/4
        || v.is_documentation()                              // 192.0.2/24, 198.51.100/24, 203.0.113/24
        || o[0] == 0                                         // 0/8
        || (o[0] == 100 && (o[1] & 0xc0) == 64)              // 100.64/10 (CGNAT)
        || (o[0] == 192 && o[1] == 0 && o[2] == 0)           // 192.0.0/24
        || (o[0] == 198 && (o[1] & 0xfe) == 18)              // 198.18/15
        || o[0] >= 240 // 240/4 reservadas
}

fn v6_blocked(v: Ipv6Addr) -> bool {
    let s = v.segments();
    if let Some(v4) = v.to_ipv4_mapped() {
        return v4_blocked(v4); // ::ffff:a.b.c.d
    }
    // 64:ff9b::/96 (NAT64) y 2002::/16 (6to4) llevan una IPv4 dentro.
    if s[0] == 0x64 && s[1] == 0xff9b && s[2..6] == [0, 0, 0, 0] {
        return v4_blocked(Ipv4Addr::new((s[6] >> 8) as u8, s[6] as u8, (s[7] >> 8) as u8, s[7] as u8));
    }
    if s[0] == 0x2002 {
        return v4_blocked(Ipv4Addr::new((s[1] >> 8) as u8, s[1] as u8, (s[2] >> 8) as u8, s[2] as u8));
    }
    v.is_unspecified()
        || v.is_loopback()
        || v.is_multicast()
        || (s[0] & 0xfe00) == 0xfc00          // fc00::/7 (únicas locales; incluye fd00:ec2::254)
        || (s[0] & 0xffc0) == 0xfe80          // fe80::/10 enlace local
        || (s[0] & 0xffc0) == 0xfec0          // fec0::/10 sitio local (obsoleta)
        || (s[0] == 0x2001 && s[1] == 0x0db8) // documentación
        || (s[0] == 0x0100 && s[1..4] == [0, 0, 0]) // 100::/64 descarte
        || (s[0..6] == [0, 0, 0, 0, 0, 0])    // ::a.b.c.d (compatibles, obsoletas)
}

/// Excepciones (solo pruebas): IPs o redes en notación CIDR.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AllowList(Vec<(IpAddr, u8)>);

impl AllowList {
    pub fn parse(s: &str) -> Self {
        AllowList(
            s.split([',', ' ', '\n'])
                .map(str::trim)
                .filter(|x| !x.is_empty())
                .filter_map(|x| {
                    let (ip, bits) = x.split_once('/').unwrap_or((x, ""));
                    let ip: IpAddr = ip.trim_matches(['[', ']']).parse().ok()?;
                    let max = if ip.is_ipv4() { 32 } else { 128 };
                    let bits = if bits.is_empty() { max } else { bits.parse::<u8>().ok()?.min(max) };
                    Some((ip, bits))
                })
                .collect(),
        )
    }

    pub fn contains(&self, ip: IpAddr) -> bool {
        self.0.iter().any(|(net, bits)| match (net, ip) {
            (IpAddr::V4(n), IpAddr::V4(i)) => {
                let mask = if *bits == 0 { 0 } else { u32::MAX << (32 - *bits as u32) };
                (u32::from(*n) & mask) == (u32::from(i) & mask)
            }
            (IpAddr::V6(n), IpAddr::V6(i)) => {
                let mask = if *bits == 0 { 0 } else { u128::MAX << (128 - *bits as u32) };
                (u128::from(*n) & mask) == (u128::from(i) & mask)
            }
            _ => false,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn key(&self) -> String {
        self.0.iter().map(|(i, b)| format!("{i}/{b}")).collect::<Vec<_>>().join(",")
    }

    pub fn permits(&self, ip: IpAddr) -> bool {
        !ip_blocked(ip) || self.contains(ip)
    }
}

/// Excepciones vigentes: ajuste de la BD + variable de entorno.
pub async fn allow_list(db: &Db) -> AllowList {
    let mut s = settings::get::<String>(db, ALLOW_KEY).await.ok().flatten().unwrap_or_default();
    if let Ok(e) = crate::envvar::var(ALLOW_ENV) {
        s.push(',');
        s.push_str(&e);
    }
    AllowList::parse(&s)
}

/// Resolvedor DNS que solo devuelve direcciones permitidas (y falla si alguna no lo es).
struct GuardedResolver {
    allow: AllowList,
}

impl reqwest::dns::Resolve for GuardedResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let allow = self.allow.clone();
        let host = name.as_str().to_string();
        Box::pin(async move {
            let addrs = resolve_checked(&host, &allow).await.map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { Box::new(e) })?;
            Ok(Box::new(addrs.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

/// Resuelve `host` y comprueba todas las direcciones. Una sola prohibida invalida el nombre entero.
pub async fn resolve_checked(host: &str, allow: &AllowList) -> Result<Vec<SocketAddr>, ProxyError> {
    let addrs: Vec<SocketAddr> = tokio::time::timeout(Duration::from_secs(5), tokio::net::lookup_host((host, 0)))
        .await
        .map_err(|_| ProxyError::Upstream("el DNS no responde".into()))?
        .map_err(|_| ProxyError::Upstream("no se encontró el servidor".into()))?
        .collect();
    if addrs.is_empty() {
        return Err(ProxyError::Upstream("no se encontró el servidor".into()));
    }
    if addrs.iter().any(|a| !allow.permits(a.ip())) {
        return Err(ProxyError::Forbidden);
    }
    Ok(addrs)
}

/// Comprueba la forma de la URL y su destino (IP literal o nombre resuelto).
pub async fn check_url(url: &reqwest::Url, allow: &AllowList) -> Result<(), ProxyError> {
    if !matches!(url.scheme(), "http" | "https") || !url.username().is_empty() || url.password().is_some() {
        return Err(ProxyError::BadUrl);
    }
    let host = url.host_str().ok_or(ProxyError::BadUrl)?;
    if let Some(v6) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        let ip: Ipv6Addr = v6.parse().map_err(|_| ProxyError::BadUrl)?;
        return allow.permits(IpAddr::V6(ip)).then_some(()).ok_or(ProxyError::Forbidden);
    }
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        return allow.permits(IpAddr::V4(ip)).then_some(()).ok_or(ProxyError::Forbidden);
    }
    // Un nombre: se resuelve y se comprueban todas sus direcciones (`localhost` incluido).
    resolve_checked(host.trim_end_matches('.'), allow).await.map(|_| ())
}

fn client(allow: &AllowList) -> reqwest::Client {
    static CLIENTS: OnceLock<Mutex<HashMap<String, reqwest::Client>>> = OnceLock::new();
    let key = allow.key();
    let mut map = CLIENTS.get_or_init(Default::default).lock().expect("mutex sano");
    map.entry(key)
        .or_insert_with(|| {
            #[allow(deprecated)]
            let _ = rustls::crypto::ring::default_provider().install_default();
            reqwest::Client::builder()
                .user_agent(USER_AGENT)
                .redirect(reqwest::redirect::Policy::none())
                .referer(false)
                .no_proxy()
                .connect_timeout(Duration::from_secs(5))
                .read_timeout(Duration::from_secs(10))
                .timeout(Duration::from_secs(20))
                .dns_resolver(Arc::new(GuardedResolver { allow: allow.clone() }))
                .build()
                .expect("cliente HTTP del proxy")
        })
        .clone()
}

#[derive(Debug, Clone)]
pub struct Fetched {
    pub content_type: String,
    pub body: axum::body::Bytes,
}

/// Descarga una imagen remota con todas las protecciones.
pub async fn fetch(raw_url: &str, allow: &AllowList) -> Result<Fetched, ProxyError> {
    let mut url = reqwest::Url::parse(raw_url).map_err(|_| ProxyError::BadUrl)?;
    // La caché solo se consulta para destinos que hoy siguen siendo válidos.
    check_url(&url, allow).await?;
    if let Some(hit) = cache_get(raw_url) {
        return Ok(hit);
    }
    let http = client(allow);
    let mut hops = 0;
    let resp = loop {
        check_url(&url, allow).await?;
        let r = http
            .get(url.clone())
            .header(reqwest::header::ACCEPT, "image/avif,image/webp,image/png,image/jpeg,image/gif;q=0.9,*/*;q=0.1")
            .send()
            .await
            .map_err(|e| if is_forbidden(&e) { ProxyError::Forbidden } else { ProxyError::Upstream(short_err(&e)) })?;
        if r.status().is_redirection() {
            hops += 1;
            if hops > MAX_REDIRECTS {
                return Err(ProxyError::Upstream("demasiadas redirecciones".into()));
            }
            let loc = r.headers().get(reqwest::header::LOCATION).and_then(|v| v.to_str().ok()).ok_or(ProxyError::Upstream("redirección sin destino".into()))?;
            url = url.join(loc).map_err(|_| ProxyError::BadUrl)?;
            continue;
        }
        break r;
    };
    if !resp.status().is_success() {
        return Err(ProxyError::Upstream(format!("respuesta {}", resp.status().as_u16())));
    }
    let ct = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.split(';').next().unwrap_or("").trim().to_ascii_lowercase())
        .unwrap_or_default();
    if !IMAGE_TYPES.contains(&ct.as_str()) {
        return Err(ProxyError::NotImage);
    }
    if resp.content_length().is_some_and(|n| n as usize > MAX_BYTES) {
        return Err(ProxyError::TooLarge);
    }
    let mut resp = resp;
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| ProxyError::Upstream(short_err(&e)))? {
        if body.len() + chunk.len() > MAX_BYTES {
            return Err(ProxyError::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    // Lo que dice ser imagen pero empieza como HTML no se sirve.
    let head = String::from_utf8_lossy(&body[..body.len().min(64)]).trim_start().to_ascii_lowercase();
    if head.starts_with('<') {
        return Err(ProxyError::NotImage);
    }
    let f = Fetched { content_type: if ct == "image/jpg" || ct == "image/pjpeg" { "image/jpeg".into() } else { ct }, body: body.into() };
    cache_put(raw_url, &f);
    Ok(f)
}

fn is_forbidden(e: &reqwest::Error) -> bool {
    let mut src: Option<&dyn std::error::Error> = Some(e);
    while let Some(s) = src {
        if let Some(p) = s.downcast_ref::<ProxyError>() {
            return *p == ProxyError::Forbidden;
        }
        src = s.source();
    }
    false
}

fn short_err(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        "tiempo de espera agotado".into()
    } else if e.is_connect() {
        "no se pudo conectar".into()
    } else {
        "error de red".into()
    }
}

// ---------- Caché en memoria ----------
// Pequeña y con caducidad: evita que el remitente vea cada apertura del mensaje. Clave: SHA-256
// de la URL (la autorización se comprueba antes de mirar la caché).

const CACHE_MAX_BYTES: usize = 32 * 1024 * 1024;
const CACHE_ITEM_MAX: usize = 2 * 1024 * 1024;
const CACHE_TTL: Duration = Duration::from_secs(6 * 3600);

#[derive(Default)]
struct Cache {
    items: HashMap<[u8; 32], (Instant, Fetched)>,
    bytes: usize,
}

fn cache() -> &'static Mutex<Cache> {
    static C: OnceLock<Mutex<Cache>> = OnceLock::new();
    C.get_or_init(Default::default)
}

fn cache_key(url: &str) -> [u8; 32] {
    Sha256::digest(url.as_bytes()).into()
}

fn cache_get(url: &str) -> Option<Fetched> {
    let mut c = cache().lock().ok()?;
    let k = cache_key(url);
    match c.items.get(&k) {
        Some((at, f)) if at.elapsed() < CACHE_TTL => Some(f.clone()),
        Some(_) => {
            if let Some((_, f)) = c.items.remove(&k) {
                c.bytes -= f.body.len();
            }
            None
        }
        None => None,
    }
}

fn cache_put(url: &str, f: &Fetched) {
    if f.body.len() > CACHE_ITEM_MAX {
        return;
    }
    let Ok(mut c) = cache().lock() else { return };
    while c.bytes + f.body.len() > CACHE_MAX_BYTES {
        // Fuera la más antigua.
        let Some(oldest) = c.items.iter().min_by_key(|(_, (at, _))| *at).map(|(k, _)| *k) else { break };
        if let Some((_, old)) = c.items.remove(&oldest) {
            c.bytes -= old.body.len();
        }
    }
    if let Some((_, old)) = c.items.insert(cache_key(url), (Instant::now(), f.clone())) {
        c.bytes -= old.body.len();
    }
    c.bytes += f.body.len();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocked_ranges() {
        for ip in [
            "127.0.0.1", "10.1.2.3", "172.16.0.1", "192.168.1.1", "169.254.169.254", "100.64.0.1", "0.0.0.0", "224.0.0.1",
            "255.255.255.255", "::1", "::", "fe80::1", "fd00:ec2::254", "::ffff:127.0.0.1", "::ffff:10.0.0.1", "64:ff9b::a9fe:a9fe",
            "2002:7f00:1::", "198.18.0.1",
        ] {
            assert!(ip_blocked(ip.parse().unwrap()), "{ip} debería estar bloqueada");
        }
        for ip in ["93.184.216.34", "1.1.1.1", "2606:4700:4700::1111", "::ffff:8.8.4.4"] {
            assert!(!ip_blocked(ip.parse().unwrap()), "{ip} debería estar permitida");
        }
    }

    #[test]
    fn allow_list() {
        let a = AllowList::parse("127.0.0.1, 10.0.0.0/8 ::1");
        assert!(a.permits("127.0.0.1".parse().unwrap()));
        assert!(a.permits("10.9.9.9".parse().unwrap()));
        assert!(a.permits("::1".parse().unwrap()));
        assert!(!a.permits("127.0.0.2".parse().unwrap()));
        assert!(!a.permits("169.254.169.254".parse().unwrap()));
        assert!(AllowList::parse("").is_empty());
    }

    #[test]
    fn signatures() {
        let url = "https://tienda.example/logo.png";
        let s = sign("secreto", "mbx_1", url);
        assert!(verify("secreto", "mbx_1", url, &s));
        assert!(!verify("secreto", "mbx_2", url, &s));
        assert!(!verify("otro", "mbx_1", url, &s));
        assert!(!verify("secreto", "mbx_1", "https://tienda.example/otro.png", &s));
        assert!(!verify("secreto", "mbx_1", url, "zz"));
        let p = proxy_url("secreto", "mbx_1", url);
        let u = p.split("u=").nth(1).unwrap().split('&').next().unwrap();
        assert_eq!(decode_param(u).as_deref(), Some(url));
    }
}
