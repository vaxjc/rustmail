//! Who RustMail's web app trusts: reverse proxies (for the real client IP), host names
//! (`Host` header) and origins of requests that modify something (CSRF defense).
//!
//! - `RUSTMAIL_TRUSTED_PROXIES`: comma-separated list of IPs or CIDR networks whose `X-Forwarded-For` is
//!   trusted. By default only the machine itself (127.0.0.0/8 and ::1). `private` adds the private networks
//!   (10/8, 172.16/12, 192.168/16, fc00::/7), which is what Docker Compose needs. `none` trusts
//!   nobody. The client IP is the first one, starting from the right, that isn't a trusted
//!   proxy: whatever a client writes to the left of that chain doesn't count.
//! - `RUSTMAIL_TRUSTED_HOSTS`: names accepted in `Host` (comma-separated; `*` accepts any).
//!   By default the one in `RUSTMAIL_BASE_URL`. `localhost`, `127.0.0.1` and `[::1]` are always accepted (a
//!   DNS rebinding attack arrives with the attacker's name, never with these). An unknown `Host`
//!   gets 400, except `/.well-known/` (MTA-STS, ACME and WKD are served with each domain's name).
//!
//! The absolute links RustMail generates (invitations, Drive public links, protected mail,
//! `security.txt`) always come from `RUSTMAIL_BASE_URL`, never from the `Host` header.

use axum::{
    extract::{Request, State},
    http::{HeaderMap, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use std::{
    net::IpAddr,
    sync::{Arc, OnceLock},
};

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
        let addr: IpAddr = a.trim().parse().map_err(|_| format!("\"{s}\" is neither an IP nor a CIDR network"))?;
        let max = if addr.is_ipv4() { 32 } else { 128 };
        let prefix = match p {
            Some(p) => p
                .trim()
                .parse::<u8>()
                .ok()
                .filter(|p| *p <= max)
                .ok_or_else(|| format!("\"{s}\": the prefix must be between 0 and {max}"))?,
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

/// `::ffff:10.0.0.1` → `10.0.0.1` (dual-stack sockets).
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
    /// Only the machine itself (a Caddy or nginx on the same server).
    fn default() -> Self {
        Self(LOOPBACK.iter().map(|n| Net::parse(n).expect("valid network")).collect())
    }
}

impl Proxies {
    /// `loopback`, `private`, `none` or comma-separated IP/CIDR. Empty = default (loopback).
    pub fn parse(s: &str) -> Result<Self, String> {
        let mut nets = Vec::new();
        let mut any = false;
        for item in s.split(',').map(str::trim).filter(|i| !i.is_empty()) {
            any = true;
            match item.to_ascii_lowercase().as_str() {
                "none" => {}
                "loopback" | "localhost" => nets.extend(LOOPBACK.iter().map(|n| Net::parse(n).expect("valid network"))),
                "private" => nets.extend(LOOPBACK.iter().chain(PRIVATE).map(|n| Net::parse(n).expect("valid network"))),
                _ => nets.push(Net::parse(item)?),
            }
        }
        Ok(if any { Self(nets) } else { Self::default() })
    }

    pub fn contains(&self, ip: IpAddr) -> bool {
        self.0.iter().any(|n| n.contains(ip))
    }

    /// The ones in `RUSTMAIL_TRUSTED_PROXIES` (read once). An invalid value is rejected at startup
    /// (see [`validate_env`]); here it falls back to the default.
    pub fn from_env() -> &'static Proxies {
        static P: OnceLock<Proxies> = OnceLock::new();
        P.get_or_init(|| crate::envvar::var(PROXIES_ENV).ok().and_then(|v| Proxies::parse(&v).ok()).unwrap_or_default())
    }
}

/// Real client IP. `peer` is the TCP peer; if it's a trusted proxy, `X-Forwarded-For` is walked
/// from right to left skipping trusted proxies, and the first IP that isn't one is the client.
/// Without `peer` (server mounted without `ConnectInfo`, tests only) the last one in the chain is taken.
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
        // Something that isn't an IP: we can't go past the last known proxy.
        let Ok(ip) = hop.parse::<IpAddr>().map(canonical) else { return Some(current) };
        if !proxies.contains(ip) {
            return Some(ip);
        }
        current = ip;
    }
    Some(current)
}

/// Request host name (lowercase, without port or trailing dot) for routes that depend on the
/// name used to reach us (MTA-STS on `mta-sts.<domain>`, WKD on `openpgpkey.<domain>`).
/// `X-Forwarded-Host` is only trusted if the TCP peer (`peer`) is a trusted proxy
/// (`RUSTMAIL_TRUSTED_PROXIES`); otherwise, or without `peer`, the `Host` header wins. A name that isn't a
/// valid domain name returns `None`.
pub fn request_host(peer: Option<IpAddr>, headers: &HeaderMap, proxies: &Proxies) -> Option<String> {
    let first = |v: &axum::http::HeaderValue| {
        v.to_str().ok().and_then(|s| s.split(',').next()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
    };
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

/// `Host` or a URL's authority → (lowercase name, port).
fn split_authority(a: &str) -> (String, Option<String>) {
    let a = a.trim().trim_end_matches('.').to_ascii_lowercase();
    if let Some(rest) = a.strip_prefix('[') {
        if let Some((h, tail)) = rest.split_once(']') {
            return (format!("[{h}]"), tail.strip_prefix(':').map(str::to_string));
        }
    }
    match a.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') && p.bytes().all(|b| b.is_ascii_digit()) => {
            (h.trim_end_matches('.').to_string(), Some(p.to_string()))
        }
        _ => (a, None),
    }
}

/// Authority (`host[:port]`) of a `scheme://authority/…` URL.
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
    /// `spec`: value of `RUSTMAIL_TRUSTED_HOSTS` (or `None`); `base_url`: the public URL.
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
            // A full URL is accepted too.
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

    /// Is this `Host` header (or the authority of an `Origin`) accepted? An entry without a port applies
    /// to any port; with a port, only to that one.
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

/// Routes served with any `Host`: MTA-STS (`mta-sts.<domain>`), ACME challenges and WKD.
fn host_exempt(path: &str) -> bool {
    // Health checks and metrics come from Docker, a load balancer or Prometheus under any name; they
    // reveal nothing without the metrics token or an administrator's session (see api/ops.rs).
    path.starts_with("/.well-known/") || matches!(path, "/healthz" | "/readyz" | "/metrics")
}

/// Rejects (400) requests with a `Host` that isn't RustMail's.
pub async fn host_guard(State(hosts): State<Arc<Hosts>>, req: Request, next: Next) -> Response {
    if !host_exempt(req.uri().path()) {
        let host = req.headers().get(header::HOST).and_then(|v| v.to_str().ok()).or_else(|| req.uri().authority().map(|a| a.as_str()));
        if !host.is_some_and(|h| hosts.allows(h)) {
            // The API always responds with the usual JSON error body; everything else, in text.
            if req.uri().path().starts_with("/api/") {
                return (StatusCode::BAD_REQUEST, [(header::CONTENT_TYPE, "application/json")], r#"{"error":"Host name not allowed"}"#)
                    .into_response();
            }
            return (StatusCode::BAD_REQUEST, [(header::CONTENT_TYPE, "text/plain; charset=utf-8")], "Host name not allowed\n")
                .into_response();
        }
    }
    next.run(req).await
}

// ---------- CSRF ----------

/// Can this request go ahead? For methods that modify something and without an API key (`Bearer`):
/// - with `Origin`: it must be the request's own host or a trusted one (`null` never);
/// - without `Origin` but with `Sec-Fetch-Site`: only `same-origin` or `none` (the user typed the URL);
/// - with neither it isn't a browser (all current ones send `Origin` on POST/PUT/PATCH/
///   DELETE): `curl`, the CLI and tests pass, and the `SameSite=Lax` cookie covers the rest.
pub fn csrf_ok(method: &Method, headers: &HeaderMap, hosts: &Hosts) -> bool {
    if matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
        return true;
    }
    let bearer = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).is_some_and(|v| v.starts_with("Bearer "));
    if bearer {
        // A browser can't set `Authorization` on a cross-site request without CORS (RustMail doesn't allow it).
        return true;
    }
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok()).map(|h| split_authority(h));
    if let Some(origin) = headers.get(header::ORIGIN) {
        let Some(origin) = origin.to_str().ok().map(str::trim) else { return false };
        let Some(auth) = url_authority(origin) else { return false };
        if host.as_ref().is_some_and(|h| *h == split_authority(auth)) {
            return true;
        }
        // Another name of the same installation (RUSTMAIL_TRUSTED_HOSTS / RUSTMAIL_BASE_URL), but not
        // any `localhost`: a malicious local page must not be able to write to RustMail.
        let (oh, _) = split_authority(auth);
        return !is_loopback_name(&oh) && !hosts.any && hosts.allows(auth);
    }
    match headers.get("sec-fetch-site").and_then(|v| v.to_str().ok()) {
        Some(s) => matches!(s.trim().to_ascii_lowercase().as_str(), "same-origin" | "none"),
        None => true,
    }
}

/// Fails at startup if `RUSTMAIL_TRUSTED_PROXIES` can't be understood (better than trusting something unexpected).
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

        // Direct peer from the Internet: X-Forwarded-For is ignored (the client writes it).
        assert_eq!(client_ip(Some(ip("198.51.100.1")), Some("1.2.3.4"), &def), Some(ip("198.51.100.1")));
        // From the local proxy: the last one in the chain.
        assert_eq!(client_ip(Some(ip("127.0.0.1")), Some("1.2.3.4, 198.51.100.9"), &def), Some(ip("198.51.100.9")));
        // Private network without `private`: the peer is the client.
        assert_eq!(client_ip(Some(ip("172.18.0.2")), Some("198.51.100.9"), &def), Some(ip("172.18.0.2")));
        // Several trusted proxies: skipped from the right; whatever is on the left doesn't count.
        assert_eq!(client_ip(Some(ip("172.18.0.2")), Some("6.6.6.6, 198.51.100.9, 10.0.0.3"), &private), Some(ip("198.51.100.9")));
        // Garbage in the chain: stays at the last known proxy.
        assert_eq!(client_ip(Some(ip("127.0.0.1")), Some("nada"), &def), Some(ip("127.0.0.1")));
        assert_eq!(client_ip(Some(ip("127.0.0.1")), None, &def), Some(ip("127.0.0.1")));
    }

    #[test]
    fn request_host_trusts_forwarded_only_from_proxies() {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, "mta-sts.empresa.com:443".parse().unwrap());
        h.insert("x-forwarded-host", "mta-sts.otra.com, mta-sts.x.com".parse().unwrap());
        let def = Proxies::default();
        // From the local proxy: X-Forwarded-Host counts (the first one).
        assert_eq!(request_host(Some(ip("127.0.0.1")), &h, &def).as_deref(), Some("mta-sts.otra.com"));
        // Internet peer or no peer: the client writes X-Forwarded-Host; Host wins.
        assert_eq!(request_host(Some(ip("198.51.100.7")), &h, &def).as_deref(), Some("mta-sts.empresa.com"));
        assert_eq!(request_host(None, &h, &def).as_deref(), Some("mta-sts.empresa.com"));
        assert_eq!(request_host(Some(ip("127.0.0.1")), &h, &Proxies::parse("none").unwrap()).as_deref(), Some("mta-sts.empresa.com"));
        // Invalid names.
        let mut bad = HeaderMap::new();
        bad.insert(header::HOST, "mta-sts.empresa.com/../x".parse().unwrap());
        assert_eq!(request_host(None, &bad, &def), None);
        assert_eq!(request_host(None, &HeaderMap::new(), &def), None);
    }

    #[test]
    fn hosts() {
        let h = Hosts::new(None, "https://correo.empresa.com");
        assert!(
            h.allows("correo.empresa.com") && h.allows("CORREO.empresa.com:443") && h.allows("localhost:8241") && h.allows("127.0.0.1:9")
        );
        assert!(!h.allows("evil.example") && !h.allows("correo.empresa.com.evil.example") && !h.allows(""));
        let h = Hosts::new(Some("otra.empresa.com, https://web.empresa.com:8443"), "https://correo.empresa.com");
        assert!(
            h.allows("otra.empresa.com")
                && h.allows("web.empresa.com:8443")
                && !h.allows("web.empresa.com:9999")
                && h.allows("correo.empresa.com")
        );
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
        assert!(csrf_ok(
            &post,
            &mk(&[("host", "rustmail.example"), ("origin", "https://malo.example"), ("authorization", "Bearer obk_x")]),
            &hosts
        ));
        assert!(csrf_ok(&Method::GET, &mk(&[("origin", "https://malo.example")]), &hosts));
        // Request served by 127.0.0.1 with an Origin of the public name (proxy that rewrites Host).
        assert!(csrf_ok(&post, &mk(&[("host", "127.0.0.1:8241"), ("origin", "https://rustmail.example")]), &hosts));
        // But a page on another localhost port doesn't.
        assert!(!csrf_ok(&post, &mk(&[("host", "rustmail.example"), ("origin", "http://localhost:3000")]), &hosts));
    }
}
