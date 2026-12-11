//! Cliente HTTP de la API de RustMail con `Authorization: Bearer obk_…`.

use crate::error::{other, Error, Result};
use reqwest::{header, Method, StatusCode};
use serde_json::Value;
use std::time::Duration;

pub struct Api {
    http: reqwest::Client,
    /// URL del servidor sin `/api` (para enlaces como `/meet/<código>`).
    pub base: String,
    token: String,
}

/// Instala el proveedor criptográfico de rustls (reqwest se compila con `rustls-no-provider`).
/// La verificación de certificados la hace `rustls-platform-verifier` con el almacén del sistema.
/// *ring* está marcado obsoleto en rustls 0.23.48 (no tiene intercambio post-cuántico), pero es el
/// único proveedor compilado en este proyecto; TLS 1.2/1.3 con X25519/ECDHE sigue siendo seguro.
#[allow(deprecated)]
pub fn install_crypto() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

impl Api {
    pub fn new(base: String, token: String) -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("rustmail-cli/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(120))
            // Sin redirecciones: la clave no debe viajar a otra URL.
            .redirect(reqwest::redirect::Policy::none())
            .https_only(!is_local_http(&base))
            .build()
            .map_err(|e| other(format!("No se pudo preparar el cliente HTTP: {}", chain(&e))))?;
        Ok(Api { http, base, token })
    }

    pub fn url(&self, path: &str) -> String {
        format!("{}/api{}", self.base, path)
    }

    pub async fn get(&self, path: &str, query: &[(&str, String)]) -> Result<Value> {
        let mut url = reqwest::Url::parse(&self.url(path)).map_err(|e| other(format!("URL no válida: {e}")))?;
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query.iter().map(|(k, v)| (*k, v.as_str())));
        }
        self.run(self.http.get(url)).await
    }

    pub async fn send(&self, method: Method, path: &str, body: Option<Value>) -> Result<Value> {
        let mut req = self.http.request(method, self.url(path));
        if let Some(b) = body {
            req = req.json(&b);
        }
        self.run(req).await
    }

    pub async fn post(&self, path: &str, body: Value) -> Result<Value> {
        self.send(Method::POST, path, Some(body)).await
    }

    pub async fn patch(&self, path: &str, body: Value) -> Result<Value> {
        self.send(Method::PATCH, path, Some(body)).await
    }

    pub async fn put(&self, path: &str, body: Value) -> Result<Value> {
        self.send(Method::PUT, path, Some(body)).await
    }

    pub async fn delete(&self, path: &str) -> Result<Value> {
        self.send(Method::DELETE, path, None).await
    }

    /// Petición sin enviar (para cuerpos y respuestas que no son JSON: archivos de Drive).
    /// Se envía con [`Api::send_json`] o [`Api::send_raw`], que ponen la clave.
    pub fn request(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        self.http.request(method, self.url(path))
    }

    /// Envía una petición preparada con [`Api::request`] y devuelve su JSON (mismos errores que el resto).
    pub async fn send_json(&self, req: reqwest::RequestBuilder) -> Result<Value> {
        self.run(req).await
    }

    /// Envía una petición preparada y devuelve la respuesta tal cual si fue bien (para descargas en flujo).
    pub async fn send_raw(&self, req: reqwest::RequestBuilder) -> Result<reqwest::Response> {
        let resp = req
            .header(header::AUTHORIZATION, format!("Bearer {}", self.token))
            .send()
            .await
            .map_err(|e| Error::Api(format!("No se pudo conectar con {}: {}", self.base, chain(&e))))?;
        let status = resp.status();
        if status.is_success() {
            return Ok(resp);
        }
        let text = resp.text().await.unwrap_or_default();
        let msg = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_string))
            .unwrap_or_else(|| format!("Error HTTP {status}"));
        Err(if status == StatusCode::UNAUTHORIZED { Error::Auth(msg) } else { Error::Api(msg) })
    }

    async fn run(&self, req: reqwest::RequestBuilder) -> Result<Value> {
        let resp = req
            .header(header::AUTHORIZATION, format!("Bearer {}", self.token))
            .header(header::ACCEPT, "application/json")
            .send()
            .await
            .map_err(|e| Error::Api(format!("No se pudo conectar con {}: {}", self.base, chain(&e))))?;
        let status = resp.status();
        let location = resp.headers().get(header::LOCATION).and_then(|v| v.to_str().ok()).map(str::to_string);
        let text = resp
            .text()
            .await
            .map_err(|e| Error::Api(format!("Respuesta incompleta de {}: {}", self.base, chain(&e))))?;
        let json: Option<Value> = serde_json::from_str(&text).ok();
        if status.is_success() {
            return json.ok_or_else(|| {
                Error::Api(format!("El servidor no respondió con JSON ({status}). ¿Es {} un servidor RustMail?", self.base))
            });
        }
        if status.is_redirection() {
            return Err(Error::Api(format!(
                "El servidor respondió con una redirección ({status}) a {}. Revisa la URL configurada.",
                location.as_deref().unwrap_or("?")
            )));
        }
        let msg = json
            .as_ref()
            .and_then(|v| v.get("error"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| match status {
                StatusCode::TOO_MANY_REQUESTS => "Demasiadas peticiones; espera un minuto y vuelve a intentarlo".into(),
                StatusCode::NOT_FOUND => format!("No encontrado (404). ¿Es {} un servidor RustMail actualizado?", self.base),
                _ => format!("Error HTTP {status}"),
            });
        Err(if status == StatusCode::UNAUTHORIZED { Error::Auth(msg) } else { Error::Api(msg) })
    }
}

fn is_local_http(base: &str) -> bool {
    base.starts_with("http://")
}

/// Mensaje de error con sus causas (p. ej. el detalle de un fallo de certificado TLS).
fn chain(e: &dyn std::error::Error) -> String {
    let mut s = e.to_string();
    let mut cur = e.source();
    while let Some(c) = cur {
        let m = c.to_string();
        if !s.contains(&m) {
            s.push_str(": ");
            s.push_str(&m);
        }
        cur = c.source();
    }
    s
}
