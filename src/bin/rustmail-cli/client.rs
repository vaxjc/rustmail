//! HTTP client for the RustMail API with `Authorization: Bearer obk_…`.

use crate::error::{Error, Result, other};
use reqwest::{Method, StatusCode, header};
use serde_json::Value;
use std::time::Duration;

pub struct Api {
    http: reqwest::Client,
    /// Server URL without `/api` (for links like `/meet/<code>`).
    pub base: String,
    token: String,
}

/// Installs the rustls crypto provider (reqwest is built with `rustls-no-provider`).
/// Certificate verification is done by `rustls-platform-verifier` with the system store.
/// *ring* is marked deprecated in rustls 0.23.48 (it has no post-quantum key exchange), but it is the
/// only provider compiled into this project; TLS 1.2/1.3 with X25519/ECDHE is still secure.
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
            // No redirects: the key must not travel to another URL.
            .redirect(reqwest::redirect::Policy::none())
            .https_only(!is_local_http(&base))
            .build()
            .map_err(|e| other(format!("Could not set up the HTTP client: {}", chain(&e))))?;
        Ok(Api { http, base, token })
    }

    pub fn url(&self, path: &str) -> String {
        format!("{}/api{}", self.base, path)
    }

    pub async fn get(&self, path: &str, query: &[(&str, String)]) -> Result<Value> {
        let mut url = reqwest::Url::parse(&self.url(path)).map_err(|e| other(format!("Invalid URL: {e}")))?;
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

    /// Unsent request (for bodies and responses that aren't JSON: Drive files).
    /// It is sent with [`Api::send_json`] or [`Api::send_raw`], which add the key.
    pub fn request(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        self.http.request(method, self.url(path))
    }

    /// Sends a request prepared with [`Api::request`] and returns its JSON (same errors as the rest).
    pub async fn send_json(&self, req: reqwest::RequestBuilder) -> Result<Value> {
        self.run(req).await
    }

    /// Sends a prepared request and returns the response as is if it succeeded (for streamed downloads).
    pub async fn send_raw(&self, req: reqwest::RequestBuilder) -> Result<reqwest::Response> {
        let resp = req
            .header(header::AUTHORIZATION, format!("Bearer {}", self.token))
            .send()
            .await
            .map_err(|e| Error::Api(format!("Could not connect to {}: {}", self.base, chain(&e))))?;
        let status = resp.status();
        if status.is_success() {
            return Ok(resp);
        }
        let text = resp.text().await.unwrap_or_default();
        let msg = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_string))
            .unwrap_or_else(|| format!("HTTP error {status}"));
        Err(if status == StatusCode::UNAUTHORIZED { Error::Auth(msg) } else { Error::Api(msg) })
    }

    async fn run(&self, req: reqwest::RequestBuilder) -> Result<Value> {
        let resp = req
            .header(header::AUTHORIZATION, format!("Bearer {}", self.token))
            .header(header::ACCEPT, "application/json")
            .send()
            .await
            .map_err(|e| Error::Api(format!("Could not connect to {}: {}", self.base, chain(&e))))?;
        let status = resp.status();
        let location = resp.headers().get(header::LOCATION).and_then(|v| v.to_str().ok()).map(str::to_string);
        let text = resp.text().await.map_err(|e| Error::Api(format!("Incomplete response from {}: {}", self.base, chain(&e))))?;
        let json: Option<Value> = serde_json::from_str(&text).ok();
        if status.is_success() {
            return json
                .ok_or_else(|| Error::Api(format!("The server didn't respond with JSON ({status}). Is {} a RustMail server?", self.base)));
        }
        if status.is_redirection() {
            return Err(Error::Api(format!(
                "The server responded with a redirect ({status}) to {}. Check the configured URL.",
                location.as_deref().unwrap_or("?")
            )));
        }
        let msg = json.as_ref().and_then(|v| v.get("error")).and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| match status {
            StatusCode::TOO_MANY_REQUESTS => "Too many requests; wait a minute and try again".into(),
            StatusCode::NOT_FOUND => format!("Not found (404). Is {} an up-to-date RustMail server?", self.base),
            _ => format!("HTTP error {status}"),
        });
        Err(if status == StatusCode::UNAUTHORIZED { Error::Auth(msg) } else { Error::Api(msg) })
    }
}

fn is_local_http(base: &str) -> bool {
    base.starts_with("http://")
}

/// Error message with its causes (e.g. the details of a TLS certificate failure).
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
