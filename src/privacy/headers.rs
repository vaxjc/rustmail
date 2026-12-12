//! Security headers for every HTTP response and `/.well-known/security.txt`.
//!
//! - Strict `Content-Security-Policy` for the app (compatible with the Vite build: only
//!   same-origin scripts, no `eval`). Inline styles are allowed because email HTML is
//!   rendered in an `<iframe srcdoc>`, which inherits this policy, and emails are laid out
//!   with `style="…"`. API responses carry `default-src 'none'`.
//!   If a handler already set its own CSP (attachments, Drive, image proxy) it's respected.
//! - `X-Frame-Options: DENY` (+ `frame-ancestors 'none'`), except responses whose CSP already allows
//!   framing them on the same origin (`frame-ancestors 'self'`: Drive PDF preview), which
//!   carry `SAMEORIGIN`. The mail viewer uses `srcdoc`, which is not a framed load.
//! - `Permissions-Policy`: camera, microphone and screen sharing for the same origin only (Meet).
//! - `Referrer-Policy: strict-origin-when-cross-origin` (the API already uses `same-origin`).
//! - `Strict-Transport-Security` only if RustMail is served over HTTPS (secure cookies); then the app's
//!   CSP also carries `upgrade-insecure-requests`.
//! - `Cross-Origin-Opener-Policy: same-origin` for the app's pages: another site that opens RustMail
//!   in a window can't keep a handle on it. Pages of the app opened from the app (Drive previews,
//!   documents in a new tab) are same-origin and keep working; single sign-on is a top-level redirect.
//! - `X-Permitted-Cross-Domain-Policies: none` and `Origin-Agent-Cluster: ?1`.
//!
//! What the app needs and the policy allows: Meet's WebSocket signalling and media
//! (`connect-src 'self'` covers `wss:` to the same host; STUN/TURN aren't subject to CSP; camera,
//! microphone and screen sharing by `Permissions-Policy`), Drive previews in same-origin frames, the
//! document, spreadsheet and presentation editors (same-origin scripts and WebSocket, `blob:` images
//! and workers) and the Vault (WebCrypto and PBKDF2 in JavaScript, no WebAssembly).

use axum::{
    extract::{Request, State},
    http::{HeaderValue, header},
    middleware::Next,
    response::Response,
};
use std::sync::Arc;

pub const APP_CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; \
font-src 'self' data:; connect-src 'self'; media-src 'self' blob:; frame-src 'self'; worker-src 'self' blob:; \
manifest-src 'self'; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'";
pub const API_CSP: &str = "default-src 'none'; frame-ancestors 'none'";
pub const PERMISSIONS_POLICY: &str = "camera=(self), microphone=(self), display-capture=(self), fullscreen=(self), geolocation=(), payment=(), usb=(), midi=(), magnetometer=(), gyroscope=(), accelerometer=()";
pub const HSTS_ENV: &str = "RUSTMAIL_HSTS_MAX_AGE";
pub const DEFAULT_HSTS_MAX_AGE: u64 = 31_536_000;

#[derive(Debug, Clone)]
pub struct HeaderPolicy {
    hsts: Option<HeaderValue>,
    app_csp: HeaderValue,
}

impl HeaderPolicy {
    /// `secure`: RustMail is served over HTTPS. `max_age` 0 disables HSTS.
    pub fn new(secure: bool, max_age: u64) -> Self {
        let hsts =
            (secure && max_age > 0).then(|| HeaderValue::from_str(&format!("max-age={max_age}; includeSubDomains")).expect("valid header"));
        let app_csp = if secure {
            HeaderValue::from_str(&format!("{APP_CSP}; upgrade-insecure-requests")).expect("valid header")
        } else {
            HeaderValue::from_static(APP_CSP)
        };
        Self { hsts, app_csp }
    }

    /// With `RUSTMAIL_HSTS_MAX_AGE` (seconds; one year by default).
    pub fn from_env(secure: bool) -> Self {
        let max_age = crate::envvar::var(HSTS_ENV).ok().and_then(|v| v.trim().parse().ok()).unwrap_or(DEFAULT_HSTS_MAX_AGE);
        Self::new(secure, max_age)
    }
}

pub async fn security_headers(State(p): State<Arc<HeaderPolicy>>, req: Request, next: Next) -> Response {
    let api = {
        let path = req.uri().path();
        path.starts_with("/api/") || path == "/api" || path == "/mcp"
    };
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.entry(header::X_CONTENT_TYPE_OPTIONS).or_insert(HeaderValue::from_static("nosniff"));
    h.entry(header::REFERRER_POLICY).or_insert(HeaderValue::from_static("strict-origin-when-cross-origin"));
    h.entry("permissions-policy").or_insert(HeaderValue::from_static(PERMISSIONS_POLICY));
    h.entry("x-permitted-cross-domain-policies").or_insert(HeaderValue::from_static("none"));
    h.entry("origin-agent-cluster").or_insert(HeaderValue::from_static("?1"));
    let html = h.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|c| c.starts_with("text/html"));
    if !api && html {
        h.entry("cross-origin-opener-policy").or_insert(HeaderValue::from_static("same-origin"));
    }
    let csp = h
        .entry(header::CONTENT_SECURITY_POLICY)
        .or_insert(if api { HeaderValue::from_static(API_CSP) } else { p.app_csp.clone() })
        .to_str()
        .unwrap_or("")
        .to_string();
    let framable = csp.contains("frame-ancestors 'self'");
    h.entry(header::X_FRAME_OPTIONS).or_insert(HeaderValue::from_static(if framable { "SAMEORIGIN" } else { "DENY" }));
    if let Some(v) = &p.hsts {
        h.entry(header::STRICT_TRANSPORT_SECURITY).or_insert(v.clone());
    }
    res
}

/// Contents of `security.txt` (RFC 9116). Expires one year from `now`.
pub fn security_txt(contact: &str, base_url: &str, now: i64) -> String {
    let expires = chrono::DateTime::from_timestamp(now + 365 * 86400, 0).unwrap_or_default().format("%Y-%m-%dT%H:%M:%SZ");
    let contact = if contact.contains(':') { contact.to_string() } else { format!("mailto:{contact}") };
    let base = base_url.trim_end_matches('/');
    format!(
        "# Report security issues in this RustMail installation.\nContact: {contact}\nExpires: {expires}\nPreferred-Languages: en, es\nCanonical: {base}/.well-known/security.txt\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsts_only_when_secure() {
        assert!(HeaderPolicy::new(false, 100).hsts.is_none());
        assert!(HeaderPolicy::new(true, 0).hsts.is_none());
        assert_eq!(HeaderPolicy::new(true, 600).hsts.unwrap(), "max-age=600; includeSubDomains");
        assert!(HeaderPolicy::new(true, 600).app_csp.to_str().unwrap().ends_with("; upgrade-insecure-requests"));
        assert_eq!(HeaderPolicy::new(false, 600).app_csp, APP_CSP);
    }

    #[test]
    fn security_txt_format() {
        let t = security_txt("seguridad@rustmail.example", "https://rustmail.example/", 0);
        assert!(t.contains("Contact: mailto:seguridad@rustmail.example\n"));
        assert!(t.contains("Expires: 1971-01-01T00:00:00Z"));
        assert!(t.contains("Canonical: https://rustmail.example/.well-known/security.txt"));
        assert!(security_txt("https://rustmail.example/seguridad", "x", 0).contains("Contact: https://rustmail.example/seguridad"));
    }
}
