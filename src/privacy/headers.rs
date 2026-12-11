//! Cabeceras de seguridad para todas las respuestas HTTP y `/.well-known/security.txt`.
//!
//! - `Content-Security-Policy` estricta para la aplicación (compatible con el build de Vite: solo
//!   scripts del propio origen, sin `eval`). Los estilos en línea se permiten porque el HTML de los
//!   correos se pinta en un `<iframe srcdoc>`, que hereda esta política, y los correos se maquetan
//!   con `style="…"`. Las respuestas de la API llevan `default-src 'none'`.
//!   Si un manejador ya fijó su propia CSP (adjuntos, Drive, proxy de imágenes) se respeta.
//! - `X-Frame-Options: DENY` (+ `frame-ancestors 'none'`), salvo las respuestas cuya CSP ya permite
//!   enmarcarlas en el propio origen (`frame-ancestors 'self'`: vista previa de PDF de Drive), que
//!   llevan `SAMEORIGIN`. El visor de correo usa `srcdoc`, que no es una carga enmarcada.
//! - `Permissions-Policy`: cámara, micrófono y compartir pantalla solo para el propio origen (Meet).
//! - `Referrer-Policy: strict-origin-when-cross-origin` (la API ya usa `same-origin`).
//! - `Strict-Transport-Security` solo si RustMail se sirve por HTTPS (cookies seguras).

use axum::{
    extract::{Request, State},
    http::{header, HeaderValue},
    middleware::Next,
    response::Response,
};
use std::sync::Arc;

pub const APP_CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; \
font-src 'self' data:; connect-src 'self'; media-src 'self' blob:; frame-src 'self'; worker-src 'self' blob:; \
manifest-src 'self'; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'";
pub const API_CSP: &str = "default-src 'none'; frame-ancestors 'none'";
pub const PERMISSIONS_POLICY: &str =
    "camera=(self), microphone=(self), display-capture=(self), fullscreen=(self), geolocation=(), payment=(), usb=(), midi=(), magnetometer=(), gyroscope=(), accelerometer=()";
pub const HSTS_ENV: &str = "RUSTMAIL_HSTS_MAX_AGE";
pub const DEFAULT_HSTS_MAX_AGE: u64 = 31_536_000;

#[derive(Debug, Clone)]
pub struct HeaderPolicy {
    hsts: Option<HeaderValue>,
}

impl HeaderPolicy {
    /// `secure`: RustMail se sirve por HTTPS. `max_age` 0 desactiva HSTS.
    pub fn new(secure: bool, max_age: u64) -> Self {
        let hsts = (secure && max_age > 0).then(|| HeaderValue::from_str(&format!("max-age={max_age}; includeSubDomains")).expect("cabecera válida"));
        Self { hsts }
    }

    /// Con `RUSTMAIL_HSTS_MAX_AGE` (segundos; por defecto un año).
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
    let csp = h
        .entry(header::CONTENT_SECURITY_POLICY)
        .or_insert(HeaderValue::from_static(if api { API_CSP } else { APP_CSP }))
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

/// Contenido de `security.txt` (RFC 9116). Caduca a un año vista desde `now`.
pub fn security_txt(contact: &str, base_url: &str, now: i64) -> String {
    let expires = chrono::DateTime::from_timestamp(now + 365 * 86400, 0).unwrap_or_default().format("%Y-%m-%dT%H:%M:%SZ");
    let contact = if contact.contains(':') { contact.to_string() } else { format!("mailto:{contact}") };
    let base = base_url.trim_end_matches('/');
    format!(
        "# Informa de fallos de seguridad de esta instalación de RustMail.\nContact: {contact}\nExpires: {expires}\nPreferred-Languages: es, en\nCanonical: {base}/.well-known/security.txt\n"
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
