//! Minimal Cloudflare API client to set up a domain's mail without touching the
//! dashboard: zone, DNS records, Email Routing (enable, "catch-all" rule to the Worker),
//! deployment of the RustMail Email Worker and the Email Service sending subdomain.
//!
//! The token is stored in `settings` (`cloudflare` key) and is never returned by the API.

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::time::Duration;

/// Code of the RustMail Email Worker, the same as `deploy/cloudflare/worker.js`.
pub const WORKER_JS: &str = include_str!("../deploy/cloudflare/worker.js");
pub const DEFAULT_WORKER: &str = "rustmail-email";
pub const DEFAULT_API: &str = "https://api.cloudflare.com/client/v4";
/// Cloudflare Email Service SMTP server.
pub const SMTP_HOST: &str = "smtp.mx.cloudflare.net";
/// `settings` key holding the saved connection.
pub const SETTINGS_KEY: &str = "cloudflare";

/// Saved connection (`cloudflare` setting).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Connection {
    pub token: String,
    #[serde(default = "default_worker")]
    pub worker_name: String,
}

fn default_worker() -> String {
    DEFAULT_WORKER.into()
}

#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct CfError {
    pub status: u16,
    pub codes: Vec<i64>,
    pub message: String,
}

impl CfError {
    fn new(status: u16, message: impl Into<String>) -> Self {
        Self { status, codes: vec![], message: message.into() }
    }
}

pub type CfResult<T> = Result<T, CfError>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Zone {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub account: Option<Account>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DnsRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttl: Option<u32>,
}

impl DnsRecord {
    /// Equality "for DNS purposes": type, name, content and priority, case-insensitive, without the trailing
    /// dot and without quotes in TXT records (Cloudflare adds or removes them depending on the case).
    pub fn same(&self, other: &DnsRecord) -> bool {
        fn norm(s: &str) -> String {
            s.trim().trim_matches('"').trim_end_matches('.').to_ascii_lowercase()
        }
        self.kind.eq_ignore_ascii_case(&other.kind)
            && norm(&self.name) == norm(&other.name)
            && norm(&self.content) == norm(&other.content)
            && (self.kind != "MX" || self.priority == other.priority)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoutingSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rule {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub actions: Vec<Value>,
    #[serde(default)]
    pub matchers: Vec<Value>,
}

impl Rule {
    pub fn points_to_worker(&self, worker: &str) -> bool {
        self.enabled
            && self
                .actions
                .iter()
                .any(|a| a["type"] == "worker" && a["value"].as_array().is_some_and(|v| v.iter().any(|x| x.as_str() == Some(worker))))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SendingSubdomain {
    pub tag: String,
    pub name: String,
    #[serde(default)]
    pub enabled: bool,
}

pub struct Client {
    http: reqwest::Client,
    base: String,
    token: String,
}

#[derive(Deserialize)]
struct Envelope<T> {
    #[serde(default)]
    success: bool,
    #[serde(default)]
    errors: Vec<ErrItem>,
    result: Option<T>,
}

#[derive(Deserialize)]
struct ErrItem {
    #[serde(default)]
    code: i64,
    #[serde(default)]
    message: String,
}

/// Hint for the most common permission errors.
fn hint(status: u16, codes: &[i64], path: &str) -> &'static str {
    if codes.contains(&9109) || codes.contains(&6003) || codes.contains(&6111) || status == 401 {
        return " — the token isn't valid: copy the token's secret (not its ID) and without \"Bearer\".";
    }
    if codes.contains(&10000) || codes.contains(&9106) || status == 403 {
        if path.contains("/workers/") {
            return " — the token is missing the account permission \"Workers Scripts: Edit\".";
        }
        if path.contains("/email/sending") {
            return " — the token is missing \"Email Sending: Edit\" (and the domain must be onboarded in Email Service).";
        }
        if path.contains("/email/routing") {
            return " — the token is missing \"Email Routing Rules: Edit\" and \"Zone Settings: Edit\" for this zone.";
        }
        if path.contains("/dns_records") {
            return " — the token is missing \"DNS: Edit\" for this zone.";
        }
        return " — the token lacks permissions for this operation.";
    }
    ""
}

impl Client {
    pub fn new(base: &str, token: &str) -> Self {
        // reqwest uses `rustls-no-provider`: the process uses ring.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("rustmail/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("HTTP client");
        Self { http, base: base.trim_end_matches('/').to_string(), token: token.trim().to_string() }
    }

    async fn send<T: DeserializeOwned>(&self, path: &str, req: reqwest::RequestBuilder) -> CfResult<T> {
        let res = req.bearer_auth(&self.token).send().await.map_err(|e| CfError::new(0, format!("Couldn't reach Cloudflare: {e}")))?;
        let status = res.status().as_u16();
        let body = res.bytes().await.unwrap_or_default();
        let env: Envelope<T> = match serde_json::from_slice(&body) {
            Ok(e) => e,
            Err(_) => {
                return Err(CfError::new(status, format!("Cloudflare answered {status} without JSON at {path}")));
            }
        };
        if !env.success {
            let codes: Vec<i64> = env.errors.iter().map(|e| e.code).collect();
            let detail = env
                .errors
                .iter()
                .map(|e| if e.code != 0 { format!("{} ({})", e.message, e.code) } else { e.message.clone() })
                .collect::<Vec<_>>()
                .join("; ");
            let detail = if detail.is_empty() { format!("error {status}") } else { detail };
            return Err(CfError { status, message: format!("Cloudflare: {detail}{}", hint(status, &codes, path)), codes });
        }
        env.result.ok_or_else(|| CfError::new(status, format!("Cloudflare returned no result at {path}")))
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> CfResult<T> {
        self.send(path, self.http.get(format!("{}{path}", self.base))).await
    }

    async fn json<T: DeserializeOwned>(&self, method: reqwest::Method, path: &str, body: Value) -> CfResult<T> {
        self.send(path, self.http.request(method, format!("{}{path}", self.base)).json(&body)).await
    }

    /// Active zones the token can reach (max. 200: plenty for a mail server).
    pub async fn zones(&self) -> CfResult<Vec<Zone>> {
        let mut out = Vec::new();
        for page in 1..=4 {
            let batch: Vec<Zone> = self.get(&format!("/zones?per_page=50&page={page}")).await?;
            let n = batch.len();
            out.extend(batch);
            if n < 50 {
                break;
            }
        }
        Ok(out)
    }

    /// The zone containing `domain`: the domain itself or the closest parent.
    pub async fn zone_for(&self, domain: &str) -> CfResult<Option<Zone>> {
        let labels: Vec<&str> = domain.split('.').collect();
        for i in 0..labels.len().saturating_sub(1) {
            let candidate = labels[i..].join(".");
            let zones: Vec<Zone> = self.get(&format!("/zones?name={candidate}")).await?;
            if let Some(z) = zones.into_iter().find(|z| z.name.eq_ignore_ascii_case(&candidate)) {
                return Ok(Some(z));
            }
        }
        Ok(None)
    }

    pub async fn dns_records(&self, zone: &str, kind: &str, name: &str) -> CfResult<Vec<DnsRecord>> {
        self.get(&format!("/zones/{zone}/dns_records?type={kind}&name={name}&per_page=100")).await
    }

    pub async fn create_dns(&self, zone: &str, r: &DnsRecord) -> CfResult<DnsRecord> {
        let mut body = json!({"type": r.kind, "name": r.name, "content": r.content, "ttl": r.ttl.unwrap_or(1)});
        if let Some(p) = r.priority {
            body["priority"] = json!(p);
        }
        self.json(reqwest::Method::POST, &format!("/zones/{zone}/dns_records"), body).await
    }

    /// Creates a record with explicit `proxied` (e.g. `mta-sts.<domain>` behind the Cloudflare proxy).
    pub async fn create_dns_proxied(&self, zone: &str, r: &DnsRecord, proxied: bool) -> CfResult<DnsRecord> {
        let body = json!({"type": r.kind, "name": r.name, "content": r.content, "ttl": r.ttl.unwrap_or(1), "proxied": proxied});
        self.json(reqwest::Method::POST, &format!("/zones/{zone}/dns_records"), body).await
    }

    /// Changes the content of an existing record (e.g. the `id` of the `_mta-sts` TXT).
    pub async fn update_dns(&self, zone: &str, id: &str, r: &DnsRecord) -> CfResult<DnsRecord> {
        let body = json!({"type": r.kind, "name": r.name, "content": r.content, "ttl": r.ttl.unwrap_or(1)});
        self.json(reqwest::Method::PATCH, &format!("/zones/{zone}/dns_records/{id}"), body).await
    }

    /// TLSA record (DANE): Cloudflare takes it as fields, not as text.
    pub async fn create_tlsa(&self, zone: &str, name: &str, usage: u8, selector: u8, matching: u8, hash_hex: &str) -> CfResult<Value> {
        let body = json!({
            "type": "TLSA",
            "name": name,
            "ttl": 1,
            "data": {"usage": usage, "selector": selector, "matching_type": matching, "certificate": hash_hex},
        });
        self.json(reqwest::Method::POST, &format!("/zones/{zone}/dns_records"), body).await
    }

    /// Does the zone have DNSSEC enabled in Cloudflare?
    pub async fn dnssec_active(&self, zone: &str) -> CfResult<bool> {
        #[derive(Deserialize)]
        struct D {
            #[serde(default)]
            status: String,
        }
        let d: D = self.get(&format!("/zones/{zone}/dnssec")).await?;
        Ok(d.status == "active")
    }

    pub async fn delete_dns(&self, zone: &str, id: &str) -> CfResult<Value> {
        self.send("/dns_records", self.http.delete(format!("{}/zones/{zone}/dns_records/{id}", self.base))).await
    }

    pub async fn routing(&self, zone: &str) -> CfResult<RoutingSettings> {
        self.get(&format!("/zones/{zone}/email/routing")).await
    }

    /// Records Email Routing needs (MX and SPF) and which ones are missing.
    pub async fn routing_dns(&self, zone: &str) -> CfResult<(Vec<DnsRecord>, Vec<DnsRecord>)> {
        #[derive(Deserialize)]
        struct R {
            #[serde(default)]
            record: Vec<DnsRecord>,
            #[serde(default)]
            errors: Vec<Missing>,
        }
        #[derive(Deserialize)]
        struct Missing {
            missing: Option<DnsRecord>,
        }
        let r: R = self.get(&format!("/zones/{zone}/email/routing/dns")).await?;
        Ok((r.record, r.errors.into_iter().filter_map(|e| e.missing).collect()))
    }

    /// Enables Email Routing: Cloudflare publishes its MX and SPF in the zone.
    pub async fn enable_routing(&self, zone: &str, name: &str) -> CfResult<Value> {
        self.json(reqwest::Method::POST, &format!("/zones/{zone}/email/routing/dns"), json!({"name": name})).await
    }

    pub async fn catch_all(&self, zone: &str) -> CfResult<Rule> {
        self.get(&format!("/zones/{zone}/email/routing/rules/catch_all")).await
    }

    pub async fn set_catch_all_worker(&self, zone: &str, worker: &str) -> CfResult<Rule> {
        self.json(
            reqwest::Method::PUT,
            &format!("/zones/{zone}/email/routing/rules/catch_all"),
            json!({
                "name": format!("RustMail: all mail to {worker}"),
                "enabled": true,
                "matchers": [{"type": "all"}],
                "actions": [{"type": "worker", "value": [worker]}],
            }),
        )
        .await
    }

    pub async fn worker_exists(&self, account: &str, name: &str) -> CfResult<bool> {
        #[derive(Deserialize)]
        struct S {
            id: String,
        }
        let scripts: Vec<S> = self.get(&format!("/accounts/{account}/workers/scripts")).await?;
        Ok(scripts.iter().any(|s| s.id == name))
    }

    /// Uploads (or updates) the Email Worker with the RustMail URL and the shared secret.
    pub async fn deploy_worker(&self, account: &str, name: &str, inbound_url: &str, secret: &str) -> CfResult<Value> {
        let metadata = json!({
            "main_module": "worker.js",
            "compatibility_date": "2025-11-01",
            "bindings": [
                {"type": "plain_text", "name": "RUSTMAIL_INBOUND_URL", "text": inbound_url},
                {"type": "secret_text", "name": "RUSTMAIL_INBOUND_SECRET", "text": secret},
            ],
            "observability": {"enabled": true},
        });
        let form = reqwest::multipart::Form::new()
            .part("metadata", reqwest::multipart::Part::text(metadata.to_string()).mime_str("application/json").expect("mime"))
            .part(
                "worker.js",
                reqwest::multipart::Part::text(WORKER_JS).file_name("worker.js").mime_str("application/javascript+module").expect("mime"),
            );
        let path = format!("/accounts/{account}/workers/scripts/{name}");
        self.send(&path, self.http.put(format!("{}{path}", self.base)).multipart(form)).await
    }

    pub async fn sending_subdomains(&self, zone: &str) -> CfResult<Vec<SendingSubdomain>> {
        self.get(&format!("/zones/{zone}/email/sending/subdomains")).await
    }

    pub async fn create_sending_subdomain(&self, zone: &str, name: &str) -> CfResult<SendingSubdomain> {
        self.json(reqwest::Method::POST, &format!("/zones/{zone}/email/sending/subdomains"), json!({"name": name})).await
    }

    pub async fn sending_dns(&self, zone: &str, tag: &str) -> CfResult<Vec<DnsRecord>> {
        self.get(&format!("/zones/{zone}/email/sending/subdomains/{tag}/dns")).await
    }
}

/// Is it an Email Routing MX?
pub fn is_routing_mx(content: &str) -> bool {
    content.trim_end_matches('.').to_ascii_lowercase().ends_with(".mx.cloudflare.net")
}

/// Last 4 characters, to show which token is saved without revealing it.
pub fn token_hint(token: &str) -> String {
    let t: Vec<char> = token.chars().collect();
    let tail: String = t[t.len().saturating_sub(4)..].iter().collect();
    format!("…{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_equality_ignores_case_quotes_and_dots() {
        let a = DnsRecord {
            id: None,
            kind: "TXT".into(),
            name: "Ej.com".into(),
            content: "\"v=spf1 include:_spf.mx.cloudflare.net ~all\"".into(),
            priority: None,
            ttl: None,
        };
        let b = DnsRecord {
            id: Some("x".into()),
            kind: "txt".into(),
            name: "ej.com.".into(),
            content: "v=spf1 include:_spf.mx.cloudflare.net ~all".into(),
            priority: None,
            ttl: Some(1),
        };
        assert!(a.same(&b));
        let mx1 = DnsRecord {
            id: None,
            kind: "MX".into(),
            name: "ej.com".into(),
            content: "route1.mx.cloudflare.net".into(),
            priority: Some(10),
            ttl: None,
        };
        let mut mx2 = mx1.clone();
        mx2.priority = Some(20);
        assert!(!mx1.same(&mx2));
        assert!(is_routing_mx("route3.mx.cloudflare.net."));
        assert!(!is_routing_mx("aspmx.l.example.com"));
        assert_eq!(token_hint("abcdef123"), "…f123");
        assert!(WORKER_JS.contains("RUSTMAIL_INBOUND_SECRET"));
    }

    #[test]
    fn worker_rule_detection() {
        let r = Rule { enabled: true, actions: vec![json!({"type": "worker", "value": ["rustmail-email"]})], matchers: vec![] };
        assert!(r.points_to_worker("rustmail-email"));
        assert!(!r.points_to_worker("otro"));
        let off = Rule { enabled: false, ..r };
        assert!(!off.points_to_worker("rustmail-email"));
    }
}
