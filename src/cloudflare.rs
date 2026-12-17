//! Minimal Cloudflare API client to set up a domain's mail without touching the
//! dashboard: zone, DNS records, Email Routing (enable, "catch-all" rule to the Worker),
//! deployment of the RustMail Email Worker and the Email Service sending subdomain.
//!
//! The connection is an API token pasted by the admin or an OAuth grant ("Connect with Cloudflare",
//! see `crate::connect`), whose short-lived access token is renewed by [`open`]. It's stored in
//! `settings` (`cloudflare` key) and is never returned by the API.

use crate::{db::Db, settings, util};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{collections::BTreeMap, time::Duration};

/// Code of the RustMail Email Worker, the same as `deploy/cloudflare/worker.js`.
pub const WORKER_JS: &str = include_str!("../deploy/cloudflare/worker.js");
pub const DEFAULT_WORKER: &str = "rustmail-email";
pub const DEFAULT_API: &str = "https://api.cloudflare.com/client/v4";
/// Cloudflare Email Service SMTP server.
pub const SMTP_HOST: &str = "smtp.mx.cloudflare.net";
/// `settings` key holding the saved connection.
pub const SETTINGS_KEY: &str = "cloudflare";

/// SMTP username stored in the relay when it sends with the OAuth grant: Cloudflare only documents API
/// tokens as SMTP passwords, so that mail goes out through its HTTP API instead (see [`send_mime`]).
pub const OAUTH_RELAY_USER: &str = "cloudflare_oauth";
/// Domains below a Cloudflare zone whose addresses have one Email Routing rule each (see [`sync_rules`]).
pub const ROUTED_SUBDOMAINS: &str = "cloudflare_routed_subdomains";
/// Cloudflare's limit of recipients per message.
pub const MAX_RECIPIENTS: usize = 50;

/// Saved connection (`cloudflare` setting).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Connection {
    /// API token or, with `oauth`, the current access token.
    pub token: String,
    #[serde(default = "default_worker")]
    pub worker_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth: Option<OAuthGrant>,
    /// Account that sends for each domain (filled in when sending is set up).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub accounts: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OAuthGrant {
    pub client_id: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    /// When the access token expires (epoch seconds).
    pub expires_at: i64,
}

impl Connection {
    pub fn with_token(token: String, worker_name: String) -> Self {
        Self { token, worker_name, oauth: None, accounts: BTreeMap::new() }
    }
}

/// API base: `RUSTMAIL_CLOUDFLARE_API` is only for tests.
pub fn api_base() -> String {
    crate::envvar::var("RUSTMAIL_CLOUDFLARE_API").unwrap_or_else(|_| DEFAULT_API.into())
}

/// Cloudflare's OAuth server. With a test API base, the same mock server plays both roles.
pub fn auth_base(api: &str) -> String {
    if api == DEFAULT_API { "https://dash.cloudflare.com".into() } else { api.trim_end_matches('/').into() }
}

/// One renewal at a time: refresh tokens may be single-use.
static RENEWING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The saved connection with a usable client, renewing the OAuth access token if it's about to expire.
pub async fn open(db: &Db, api: &str) -> anyhow::Result<Option<(Connection, Client)>> {
    let Some(mut c) = settings::get::<Connection>(db, SETTINGS_KEY).await? else { return Ok(None) };
    let stale = |c: &Connection| c.oauth.as_ref().is_some_and(|o| o.expires_at <= util::now() + 60);
    if stale(&c) {
        let _one = RENEWING.lock().await;
        // Another task may have renewed it (or disconnected) while this one waited.
        let Some(fresh) = settings::get::<Connection>(db, SETTINGS_KEY).await? else { return Ok(None) };
        c = fresh;
        if stale(&c)
            && let Some(o) = c.oauth.clone()
        {
            let refresh = o
                .refresh_token
                .as_deref()
                .ok_or_else(|| anyhow::anyhow!("The Cloudflare authorization expired: connect again (Admin → Domains)"))?;
            let t = crate::connect::refresh(&format!("{}/oauth2/token", auth_base(api)), &o.client_id, refresh)
                .await
                .map_err(|e| anyhow::anyhow!("Couldn't renew the Cloudflare authorization: {e}. If it persists, connect again"))?;
            c.token = t.access_token;
            c.oauth = Some(OAuthGrant {
                client_id: o.client_id,
                refresh_token: t.refresh_token.or(o.refresh_token),
                expires_at: util::now() + t.expires_in,
            });
            settings::set(db, SETTINGS_KEY, &c).await?;
        }
    }
    let cl = Client::new(api, &c.token);
    Ok(Some((c, cl)))
}

/// Remembers which account sends for `domain`.
pub async fn remember_account(db: &Db, domain: &str, account: &str) -> anyhow::Result<()> {
    let _one = RENEWING.lock().await;
    if let Some(mut c) = settings::get::<Connection>(db, SETTINGS_KEY).await?
        && c.accounts.insert(domain.to_string(), account.to_string()).as_deref() != Some(account)
    {
        settings::set(db, SETTINGS_KEY, &c).await?;
    }
    Ok(())
}

fn default_worker() -> String {
    DEFAULT_WORKER.into()
}

#[derive(Debug, Clone, thiserror::Error)]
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
            txt_value(s).trim_end_matches('.').to_ascii_lowercase()
        }
        self.kind.eq_ignore_ascii_case(&other.kind)
            && norm(&self.name) == norm(&other.name)
            && norm(&self.content) == norm(&other.content)
            && (self.kind != "MX" || self.priority == other.priority)
    }
}

/// The text of a TXT record without its quotes. Values over 255 characters (a 2048-bit DKIM key) come
/// split in several quoted strings, which count as one.
fn txt_value(s: &str) -> String {
    let s = s.trim();
    if s.starts_with('"') { s.split('"').skip(1).step_by(2).collect() } else { s.to_string() }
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
    pub id: Option<String>,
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

    /// The address a literal rule is for.
    pub fn address(&self) -> Option<String> {
        self.matchers.iter().find(|m| m["type"] == "literal" && m["field"] == "to").and_then(|m| m["value"].as_str()).map(str::to_lowercase)
    }
}

/// Outcome of handing a message to Email Service.
#[derive(Debug, Default, Deserialize)]
pub struct SendOutcome {
    #[serde(default)]
    pub permanent_bounces: Vec<String>,
    #[serde(default)]
    pub suppressed_recipients: Vec<String>,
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
            return " — the token is missing the account permission \"Workers Scripts: Edit\". If you connected without a token, the Worker has to exist already: create an empty one with that name in Cloudflare (Workers & Pages → Create → Hello World).";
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

    /// Records Email Routing needs on `domain` (MX and SPF) and which ones are missing. Cloudflare
    /// answers with the plain list for the zone itself and with `{records, errors}` for a subdomain;
    /// what's missing is always checked against the zone's DNS.
    pub async fn routing_dns(&self, zone: &Zone, domain: &str) -> CfResult<(Vec<DnsRecord>, Vec<DnsRecord>)> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum R {
            List(Vec<DnsRecord>),
            Object {
                #[serde(default, alias = "record")]
                records: Vec<DnsRecord>,
            },
        }
        let z = &zone.id;
        let sub = if zone.name.eq_ignore_ascii_case(domain) { String::new() } else { format!("?subdomain={domain}") };
        let (R::List(records) | R::Object { records }) = self.get(&format!("/zones/{z}/email/routing/dns{sub}")).await?;
        let mut missing = Vec::new();
        for r in &records {
            // Only the domain's own MX and SPF decide whether mail arrives (the list also has DKIM).
            if !r.name.trim_end_matches('.').eq_ignore_ascii_case(domain) {
                continue;
            }
            let published = self.dns_records(z, &r.kind, domain).await?;
            let norm = |s: &str| s.trim_matches('"').trim_end_matches('.').to_ascii_lowercase();
            let found = match r.kind.as_str() {
                // Another SPF that already includes Cloudflare's is fine too.
                "TXT" if norm(&r.content).starts_with("v=spf1") => published.iter().any(|p| {
                    norm(&p.content).starts_with("v=spf1") && includes_of(&r.content).iter().all(|i| norm(&p.content).contains(i))
                }),
                _ => published.iter().any(|p| norm(&p.content) == norm(&r.content)),
            };
            if !found {
                missing.push(r.clone());
            }
        }
        Ok((records, missing))
    }

    /// Lifts the lock Email Routing puts on the MX records of the zone itself.
    pub async fn unlock_routing_dns(&self, zone: &str) -> CfResult<Value> {
        self.json(reqwest::Method::PATCH, &format!("/zones/{zone}/email/routing/dns"), json!({})).await
    }

    /// Enables Email Routing for the zone itself, or for a `subdomain`: Cloudflare publishes its MX
    /// and SPF there (the SPF only if there's none). Giving the zone's own name is an error (2007).
    pub async fn enable_routing(&self, zone: &str, subdomain: Option<&str>) -> CfResult<Value> {
        let body = subdomain.map_or_else(|| json!({}), |name| json!({"name": name}));
        self.json(reqwest::Method::POST, &format!("/zones/{zone}/email/routing/dns"), body).await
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

    /// Every Email Routing rule of the zone.
    pub async fn rules(&self, zone: &str) -> CfResult<Vec<Rule>> {
        let mut out = Vec::new();
        for page in 1..=200 {
            let batch: Vec<Rule> = self.get(&format!("/zones/{zone}/email/routing/rules?per_page=50&page={page}")).await?;
            let n = batch.len();
            out.extend(batch);
            if n < 50 {
                break;
            }
        }
        Ok(out)
    }

    pub async fn create_worker_rule(&self, zone: &str, address: &str, worker: &str) -> CfResult<Rule> {
        self.json(
            reqwest::Method::POST,
            &format!("/zones/{zone}/email/routing/rules"),
            json!({
                "name": format!("RustMail: {address}"),
                "enabled": true,
                "matchers": [{"type": "literal", "field": "to", "value": address}],
                "actions": [{"type": "worker", "value": [worker]}],
            }),
        )
        .await
    }

    pub async fn delete_rule(&self, zone: &str, id: &str) -> CfResult<Value> {
        self.send("/email/routing/rules", self.http.delete(format!("{}/zones/{zone}/email/routing/rules/{id}", self.base))).await
    }

    /// Sends a finished message through Email Service's HTTP API.
    pub async fn send_mime(&self, account: &str, from: &str, recipients: &[String], mime: &str) -> CfResult<SendOutcome> {
        self.json(
            reqwest::Method::POST,
            &format!("/accounts/{account}/email/sending/send_raw"),
            json!({"from": from, "recipients": recipients, "mime_message": mime}),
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

/// The `include:` mechanisms of an SPF record, lowercase.
pub fn includes_of(spf: &str) -> Vec<String> {
    spf.trim_matches('"').to_ascii_lowercase().split_whitespace().filter(|w| w.starts_with("include:")).map(str::to_string).collect()
}

/// `current` with the mechanisms of `wanted` it lacks, before its final `all`. `None` if it can't be
/// merged safely: a `redirect=` (the rest of the record would change meaning), more than 255
/// characters or too many lookups (RFC 7208 allows 10).
pub fn merge_spf(current: &str, wanted: &str) -> Option<String> {
    let cur = current.trim_matches('"').trim();
    let mut words: Vec<String> = cur.split_whitespace().map(str::to_string).collect();
    if words.iter().any(|w| w.to_ascii_lowercase().starts_with("redirect=")) {
        return None;
    }
    let is_all = |w: &str| matches!(w.to_ascii_lowercase().as_str(), "all" | "+all" | "-all" | "~all" | "?all");
    let mut at = words.iter().position(|w| is_all(w)).unwrap_or(words.len());
    for w in wanted.trim_matches('"').split_whitespace().skip(1).filter(|w| !is_all(w)) {
        if !words.iter().any(|x| x.eq_ignore_ascii_case(w)) {
            words.insert(at, w.to_string());
            at += 1;
        }
    }
    let lookups = words
        .iter()
        .filter(|w| {
            let w = w.to_ascii_lowercase();
            let w = w.trim_start_matches(['+', '-', '~', '?']);
            ["include:", "a:", "a/", "mx:", "mx/", "exists:", "ptr"].iter().any(|p| w.starts_with(p)) || w == "a" || w == "mx"
        })
        .count();
    let out = words.join(" ");
    (out.len() <= 255 && lookups <= 10).then_some(out)
}

/// What [`publish`] did with a record.
#[derive(Debug, PartialEq, Eq)]
pub enum Published {
    Already,
    Created,
    /// An SPF record was already there: the new text.
    Merged(String),
    /// It can't be added without breaking what's there: the reason.
    Conflict(String),
}

/// Publishes one record without breaking what's already there: a second SPF is merged into the
/// first, an existing DMARC policy is kept, and an MX or a CNAME is never added next to somebody else's.
pub async fn publish(cl: &Client, zone: &str, r: &DnsRecord) -> CfResult<Published> {
    let there = cl.dns_records(zone, &r.kind, &r.name).await?;
    if there.iter().any(|e| e.same(r)) {
        return Ok(Published::Already);
    }
    let text = |s: &str| s.trim_matches('"').trim().to_ascii_lowercase();
    if r.kind == "TXT" && text(&r.content).starts_with("v=spf1") {
        let spf: Vec<&DnsRecord> = there.iter().filter(|t| text(&t.content).starts_with("v=spf1")).collect();
        if let Some(old) = spf.first() {
            let merged = if spf.len() == 1 { merge_spf(&old.content, &r.content) } else { None };
            let (Some(merged), Some(id)) = (merged, old.id.as_deref()) else {
                return Ok(Published::Conflict(format!(
                    "{} already has an SPF record ({}); add this by hand: {}",
                    r.name, old.content, r.content
                )));
            };
            if text(&merged) == text(&old.content) {
                return Ok(Published::Already);
            }
            cl.update_dns(zone, id, &DnsRecord { id: None, content: merged.clone(), ..r.clone() }).await?;
            return Ok(Published::Merged(merged));
        }
    }
    if r.kind == "TXT" && text(&r.content).starts_with("v=dmarc1") && there.iter().any(|t| text(&t.content).starts_with("v=dmarc1")) {
        return Ok(Published::Already);
    }
    if matches!(r.kind.as_str(), "MX" | "CNAME") && !there.is_empty() {
        return Ok(Published::Conflict(format!("{} already has another {} record ({})", r.name, r.kind, there[0].content)));
    }
    match cl.create_dns(zone, &DnsRecord { id: None, ..r.clone() }).await {
        Ok(_) => Ok(Published::Created),
        // "An identical record already exists": Cloudflare publishes some of them on its own.
        Err(e) if e.codes.contains(&81058) => Ok(Published::Already),
        Err(e) => Err(e),
    }
}

/// Hands a message to Email Service with the OAuth grant. Up to [`MAX_RECIPIENTS`] recipients.
pub async fn deliver(db: &Db, api: &str, from: &str, recipients: &[String], raw: Vec<u8>) -> Result<(), crate::send::RelayError> {
    use crate::send::RelayError;
    let (c, cl) = open(db, api)
        .await?
        .ok_or_else(|| anyhow::anyhow!("Cloudflare isn't connected: connect it again or choose another sending server"))?;
    let mime = String::from_utf8(raw).map_err(|_| RelayError::Permanent {
        code: None,
        message: "Cloudflare only accepts messages whose text is ASCII or UTF-8".into(),
    })?;
    // The API needs a sender: for the null one, the address that only records bounces.
    let from = match from {
        "" => mail_parser::MessageParser::default()
            .parse_headers(mime.as_bytes())
            .and_then(|m| m.from().and_then(|f| f.first()).and_then(|a| a.address()).and_then(util::domain_of))
            .map(|d| crate::srs::bounce_address(&d))
            .ok_or_else(|| RelayError::Permanent { code: None, message: "the message has no sender".into() })?,
        f => f.to_string(),
    };
    let domain = util::domain_of(&from).unwrap_or_default();
    let account = match c.accounts.get(&domain) {
        Some(a) => a.clone(),
        None => {
            let zone = cl.zone_for(&domain).await.map_err(anyhow::Error::from)?;
            let a = zone.and_then(|z| z.account).ok_or_else(|| anyhow::anyhow!("{domain} isn't in the connected Cloudflare account"))?.id;
            remember_account(db, &domain, &a).await?;
            a
        }
    };
    let r = cl.send_mime(&account, &from, recipients, &mime).await.map_err(|e| match e.status {
        400 | 404 | 409 | 413 | 422 => RelayError::Permanent { code: None, message: e.message },
        _ => RelayError::Temporary(e.into()),
    })?;
    let failed: Vec<String> = r.permanent_bounces.into_iter().chain(r.suppressed_recipients).collect();
    if failed.is_empty() {
        tracing::info!(rcpts = recipients.len(), "external mail handed to Cloudflare Email Service");
        return Ok(());
    }
    Err(RelayError::Partial { message: format!("Cloudflare Email Service refused: {}", failed.join(", ")), failed })
}

/// Every address of `domain` that receives mail: mailboxes, aliases (random ones too) and RustMail's
/// own report addresses.
pub async fn addresses(db: &Db, domain: &str) -> anyhow::Result<Vec<String>> {
    let mut v: Vec<String> = sqlx::query_scalar(
        "SELECT LOWER(address) FROM (SELECT address FROM mailboxes UNION SELECT address FROM aliases UNION SELECT address FROM hidden_aliases) a
         WHERE LOWER(split_part(address, '@', 2)) = LOWER($1)",
    )
    .bind(domain)
    .fetch_all(db)
    .await?;
    v.push(format!("{}@{domain}", crate::mail_tls::tlsrpt::LOCAL_PART));
    v.push(crate::srs::bounce_address(domain));
    v.sort();
    v.dedup();
    Ok(v)
}

/// Result of [`sync_rules`].
#[derive(Debug, Default, PartialEq, Eq)]
pub struct RuleSync {
    pub created: usize,
    pub deleted: usize,
    /// Addresses without a rule of RustMail's: the owner sends them elsewhere, or they're too long.
    pub kept: Vec<String>,
}

/// Matches the zone's literal rules with the addresses of a subdomain (Cloudflare's catch-all only
/// covers the zone itself). Only rules pointing at RustMail's Worker are ever deleted.
pub async fn sync_rules(cl: &Client, zone: &str, worker: &str, domain: &str, wanted: &[String]) -> CfResult<RuleSync> {
    let suffix = format!("@{}", domain.to_ascii_lowercase());
    let existing: Vec<(String, Rule)> =
        cl.rules(zone).await?.into_iter().filter_map(|r| r.address().map(|a| (a, r))).filter(|(a, _)| a.ends_with(&suffix)).collect();
    let mut out = RuleSync::default();
    for (a, r) in &existing {
        if !wanted.contains(a)
            && r.points_to_worker(worker)
            && let Some(id) = &r.id
        {
            cl.delete_rule(zone, id).await?;
            out.deleted += 1;
        }
    }
    for a in wanted {
        // Longest address Cloudflare accepts in a rule.
        if a.len() > 90 {
            out.kept.push(a.clone());
            continue;
        }
        match existing.iter().find(|(x, _)| x == a) {
            Some((_, r)) if r.points_to_worker(worker) => {}
            Some(_) => out.kept.push(a.clone()),
            None => {
                cl.create_worker_rule(zone, a, worker).await?;
                out.created += 1;
            }
        }
    }
    Ok(out)
}

/// Subdomains with one rule per address and a digest of the addresses already in Cloudflare.
pub async fn routed_subdomains(db: &Db) -> anyhow::Result<BTreeMap<String, String>> {
    Ok(settings::get(db, ROUTED_SUBDOMAINS).await?.unwrap_or_default())
}

pub fn digest(addresses: &[String]) -> String {
    crate::oidc::sha256_hex(&addresses.join("\n"))
}

pub async fn mark_routed(db: &Db, domain: &str, addresses: &[String]) -> anyhow::Result<()> {
    let mut m = routed_subdomains(db).await?;
    m.insert(domain.to_string(), digest(addresses));
    settings::set(db, ROUTED_SUBDOMAINS, &m).await
}

/// Brings Cloudflare up to date with the accounts and aliases created or deleted since last time.
pub async fn sync_once(db: &Db, api: &str) -> anyhow::Result<()> {
    let routed = routed_subdomains(db).await?;
    let mut pending = Vec::new();
    for (domain, seen) in routed {
        // A domain deleted from RustMail: its rules go away too.
        let ours: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM domains WHERE name = $1)").bind(&domain).fetch_one(db).await?;
        let a = if ours { addresses(db, &domain).await? } else { vec![] };
        if digest(&a) != seen {
            pending.push((domain, a));
        }
    }
    if pending.is_empty() {
        return Ok(());
    }
    let Some((c, cl)) = open(db, api).await? else { return Ok(()) };
    for (domain, a) in pending {
        let Some(zone) = cl.zone_for(&domain).await? else { continue };
        let r = sync_rules(&cl, &zone.id, &c.worker_name, &domain, &a).await?;
        tracing::info!(domain, created = r.created, deleted = r.deleted, "Cloudflare routing rules updated");
        if a.is_empty() {
            let mut m = routed_subdomains(db).await?;
            m.remove(&domain);
            settings::set(db, ROUTED_SUBDOMAINS, &m).await?;
        } else {
            mark_routed(db, &domain, &a).await?;
        }
    }
    Ok(())
}

/// Background task: new addresses start receiving within seconds.
pub async fn run_rule_sync(db: Db, api: String, mut stop: tokio::sync::watch::Receiver<bool>) {
    let mut wait = 15;
    loop {
        tokio::select! {
            _ = stop.changed() => return,
            _ = tokio::time::sleep(Duration::from_secs(wait)) => {}
        }
        if let Err(e) = crate::providers::forget_stale_grant(&db).await {
            tracing::warn!(error = %e, "couldn't clean up an unfinished Resend authorization");
        }
        wait = match sync_once(&db, &api).await {
            Ok(()) => 15,
            Err(e) => {
                tracing::warn!(error = %e, "couldn't update the Cloudflare routing rules; will retry");
                (wait * 2).min(900)
            }
        };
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
        let split = DnsRecord { content: "\"v=spf1 include:_spf.mx\" \".cloudflare.net ~all\"".into(), ..a.clone() };
        assert!(split.same(&b), "a long value comes in several strings");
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
        let r = Rule { id: None, enabled: true, actions: vec![json!({"type": "worker", "value": ["rustmail-email"]})], matchers: vec![] };
        assert!(r.points_to_worker("rustmail-email"));
        assert!(!r.points_to_worker("otro"));
        let off = Rule { enabled: false, ..r };
        assert!(!off.points_to_worker("rustmail-email"));
    }

    #[test]
    fn spf_merging() {
        let cf = "\"v=spf1 include:_spf.mx.cloudflare.net ~all\"";
        assert_eq!(
            merge_spf("v=spf1 include:zohomail.com -all", cf).unwrap(),
            "v=spf1 include:zohomail.com include:_spf.mx.cloudflare.net -all"
        );
        // Nothing to add, no final `all`, and cases that aren't touched.
        assert_eq!(merge_spf(cf, cf).unwrap(), "v=spf1 include:_spf.mx.cloudflare.net ~all");
        assert_eq!(merge_spf("v=spf1 mx", cf).unwrap(), "v=spf1 mx include:_spf.mx.cloudflare.net");
        assert!(merge_spf("v=spf1 redirect=_spf.example.com", cf).is_none());
        let full = format!("v=spf1 {} ~all", (0..10).map(|i| format!("include:s{i}.test")).collect::<Vec<_>>().join(" "));
        assert!(merge_spf(&full, cf).is_none());
    }
}
