//! Automatic setup of sending services: Resend, SendGrid, Mailgun, Postmark and Amazon SES.
//!
//! With the service's admin key (or, with Resend, its "Connect" button) RustMail registers the
//! domain, finds out which DNS records it needs, asks for them to be verified and gets the SMTP
//! credentials. The admin key is used for that and forgotten: what's stored is a credential that can
//! only send (with SES, the SMTP password derived from the key, which is how Amazon defines it).
//!
//! The API code (`crate::api::providers`) publishes the records and only switches the sending server
//! once the service says the domain is verified, so a working setup is never broken halfway.

use crate::{
    blob::s3,
    cloudflare::DnsRecord,
    db::Db,
    settings::{self, Relay, Security},
    util,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Resend,
    Sendgrid,
    Mailgun,
    Postmark,
    Ses,
}

impl Kind {
    pub const ALL: [Kind; 5] = [Kind::Resend, Kind::Sendgrid, Kind::Mailgun, Kind::Postmark, Kind::Ses];

    pub fn id(self) -> &'static str {
        match self {
            Kind::Resend => "resend",
            Kind::Sendgrid => "sendgrid",
            Kind::Mailgun => "mailgun",
            Kind::Postmark => "postmark",
            Kind::Ses => "ses",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Resend => "Resend",
            Kind::Sendgrid => "SendGrid",
            Kind::Mailgun => "Mailgun",
            Kind::Postmark => "Postmark",
            Kind::Ses => "Amazon SES",
        }
    }

    /// Regions offered; the first is the default. Empty if there's nothing to choose.
    pub fn regions(self) -> &'static [&'static str] {
        match self {
            Kind::Resend => &["us-east-1", "eu-west-1", "sa-east-1", "ap-northeast-1"],
            Kind::Sendgrid | Kind::Mailgun => &["us", "eu"],
            Kind::Postmark => &[],
            Kind::Ses => &[
                "us-east-1",
                "us-east-2",
                "us-west-2",
                "ca-central-1",
                "sa-east-1",
                "eu-west-1",
                "eu-west-2",
                "eu-west-3",
                "eu-central-1",
                "eu-north-1",
                "eu-south-1",
                "ap-south-1",
                "ap-northeast-1",
                "ap-southeast-1",
                "ap-southeast-2",
            ],
        }
    }

    /// Is this sending server the service's?
    pub fn owns_host(self, host: &str) -> bool {
        let h = host.to_ascii_lowercase();
        match self {
            Kind::Resend => h == "smtp.resend.com",
            Kind::Sendgrid => h.ends_with("sendgrid.net"),
            Kind::Mailgun => h.ends_with("mailgun.org"),
            Kind::Postmark => h.ends_with("postmarkapp.com"),
            Kind::Ses => h.starts_with("email-smtp.") && h.ends_with(".amazonaws.com"),
        }
    }

    /// Does the credential only work for the domain it was created for?
    pub fn per_domain(self) -> bool {
        self == Kind::Mailgun
    }
}

/// Access to the service's account, only while it's being set up.
pub struct Account {
    pub kind: Kind,
    /// API key (or the access key ID with SES).
    pub key: String,
    /// Secret access key (SES only).
    pub secret: String,
    pub region: String,
}

#[derive(Debug, Clone, thiserror::Error)]
#[error("{message}")]
pub struct ProviderError {
    pub status: u16,
    pub message: String,
}

type Res<T> = Result<T, ProviderError>;

/// A domain in the service.
#[derive(Debug, Clone)]
pub struct Domain {
    pub id: String,
    pub created: bool,
    pub verified: bool,
    pub records: Vec<DnsRecord>,
}

fn err(status: u16, message: impl Into<String>) -> ProviderError {
    ProviderError { status, message: message.into() }
}

/// Every API behind one test server (`{base}/{service}`); only for tests.
fn test_base() -> Option<String> {
    crate::envvar::var("RUSTMAIL_PROVIDERS_API").ok().filter(|v| !v.is_empty())
}

/// Resend's API and OAuth server.
pub fn resend_base() -> String {
    test_base().map(|b| format!("{b}/resend")).unwrap_or_else(|| "https://api.resend.com".into())
}

pub const RESEND_SCOPE: &str = "full_access";
/// Setting with the authorization given with "Connect with Resend" ("token": stored encrypted).
pub const RESEND_TOKEN: &str = "resend_oauth_token";
/// It only exists to finish a setup: after this long it's forgotten.
const GRANT_SECS: i64 = 3600;

#[derive(Serialize, Deserialize)]
pub struct ResendGrant {
    client_id: String,
    access_token: String,
    refresh_token: Option<String>,
    expires_at: i64,
    created_at: i64,
}

impl ResendGrant {
    pub fn new(client_id: String, t: crate::connect::Tokens) -> Self {
        let now = util::now();
        Self { client_id, access_token: t.access_token, refresh_token: t.refresh_token, expires_at: now + t.expires_in, created_at: now }
    }

    pub fn fresh(&self) -> bool {
        util::now() - self.created_at < GRANT_SECS
    }
}

static RENEWING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Access token of the authorization in progress, renewed if needed.
pub async fn resend_token(db: &Db) -> anyhow::Result<Option<String>> {
    let _one = RENEWING.lock().await;
    let Some(mut g) = settings::get::<ResendGrant>(db, RESEND_TOKEN).await?.filter(ResendGrant::fresh) else { return Ok(None) };
    if g.expires_at <= util::now() + 60 {
        let Some(refresh) = g.refresh_token.clone() else { return Ok(None) };
        let t = crate::connect::refresh(&format!("{}/oauth/token", resend_base()), &g.client_id, &refresh)
            .await
            .map_err(|e| anyhow::anyhow!("Couldn't renew the Resend authorization: {e}. Connect again"))?;
        g.access_token = t.access_token;
        g.refresh_token = t.refresh_token.or(g.refresh_token);
        g.expires_at = util::now() + t.expires_in;
        settings::set(db, RESEND_TOKEN, &g).await?;
    }
    Ok(Some(g.access_token))
}

/// Forgets an authorization whose setup was never finished.
pub async fn forget_stale_grant(db: &Db) -> anyhow::Result<()> {
    if settings::get::<ResendGrant>(db, RESEND_TOKEN).await?.is_some_and(|g| !g.fresh()) {
        settings::remove(db, RESEND_TOKEN).await?;
    }
    Ok(())
}

fn record(kind: &str, name: impl Into<String>, content: impl Into<String>, priority: Option<u16>) -> DnsRecord {
    let clean = |s: String| s.trim().trim_end_matches('.').to_string();
    DnsRecord { id: None, kind: kind.to_uppercase(), name: clean(name.into()), content: clean(content.into()), priority, ttl: None }
}

/// Number that some APIs return as text.
fn number(v: &Value) -> Option<u16> {
    v.as_u64().and_then(|n| u16::try_from(n).ok()).or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

/// Password made here for services that let the client choose it (Mailgun).
fn password() -> String {
    crate::oidc::random_b64(24)
}

/// Amazon's SMTP password for an IAM secret key (algorithm published by AWS).
pub fn ses_smtp_password(secret: &str, region: &str) -> String {
    let mut k = s3::hmac(format!("AWS4{secret}").as_bytes(), b"11111111");
    for part in [region, "ses", "aws4_request", "SendRawEmail"] {
        k = s3::hmac(&k, part.as_bytes());
    }
    let mut out = vec![0x04u8];
    out.extend_from_slice(&k);
    STANDARD.encode(out)
}

impl Account {
    pub fn validate(&self) -> Result<(), String> {
        let bad = |s: &str| s.is_empty() || s.len() > 4096 || s.contains(char::is_whitespace) || s.chars().any(char::is_control);
        if bad(&self.key) {
            return Err(format!("Paste the {} API key", self.kind.name()));
        }
        if self.kind == Kind::Ses && bad(&self.secret) {
            return Err("Paste the secret access key too".into());
        }
        if !self.kind.regions().is_empty() && !self.kind.regions().contains(&self.region.as_str()) {
            return Err("Choose a region from the list".into());
        }
        Ok(())
    }

    fn base(&self) -> String {
        if let Some(b) = test_base() {
            return format!("{b}/{}", self.kind.id());
        }
        let eu = self.region == "eu";
        match self.kind {
            Kind::Resend => "https://api.resend.com".into(),
            Kind::Sendgrid => format!("https://api.{}sendgrid.com", if eu { "eu." } else { "" }),
            Kind::Mailgun => format!("https://api.{}mailgun.net", if eu { "eu." } else { "" }),
            Kind::Postmark => "https://api.postmarkapp.com".into(),
            Kind::Ses => format!("https://email.{}.amazonaws.com", self.region),
        }
    }

    async fn call(&self, method: reqwest::Method, path: &str, body: Option<Value>) -> Res<Value> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("RustMail/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("HTTP client");
        let base = self.base();
        let mut req = http.request(method.clone(), format!("{base}{path}")).header(reqwest::header::ACCEPT, "application/json");
        match self.kind {
            Kind::Resend | Kind::Sendgrid => req = req.bearer_auth(&self.key),
            Kind::Postmark => req = req.header("X-Postmark-Account-Token", &self.key),
            Kind::Mailgun => req = req.basic_auth("api", Some(&self.key)),
            Kind::Ses => {
                let payload = body.as_ref().map(Value::to_string).unwrap_or_default();
                let url = reqwest::Url::parse(&base).map_err(|e| err(0, e.to_string()))?;
                let host = match url.port() {
                    Some(p) => format!("{}:{p}", url.host_str().unwrap_or("")),
                    None => url.host_str().unwrap_or("").to_string(),
                };
                let now = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
                let hash = hex::encode(Sha256::digest(payload.as_bytes()));
                let signed =
                    s3::sign_for("ses", method.as_str(), &base, &host, path, &[], &[], &hash, &self.region, &self.key, &self.secret, &now);
                for (k, v) in signed.headers {
                    req = req.header(k, v);
                }
                if body.is_some() {
                    req = req.header(reqwest::header::CONTENT_TYPE, "application/json").body(payload);
                }
            }
        }
        if let Some(b) = body {
            match self.kind {
                Kind::Ses => {}
                Kind::Mailgun => {
                    let mut form = reqwest::multipart::Form::new();
                    for (k, v) in b.as_object().into_iter().flatten() {
                        form = form.text(k.clone(), v.as_str().unwrap_or_default().to_string());
                    }
                    req = req.multipart(form);
                }
                _ => req = req.json(&b),
            }
        }
        let name = self.kind.name();
        let res = req.send().await.map_err(|e| err(0, format!("Couldn't reach {name}: {}", e.without_url())))?;
        let status = res.status().as_u16();
        let bytes = res.bytes().await.map_err(|e| err(0, format!("Couldn't reach {name}: {}", e.without_url())))?;
        let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        if (200..300).contains(&status) {
            return Ok(v);
        }
        let why = v["message"]
            .as_str()
            .or(v["Message"].as_str())
            .or(v["errors"][0]["message"].as_str())
            .or(v["error"].as_str())
            .unwrap_or("")
            .to_string();
        let why = util::truncate_chars(&why, 300);
        let hint = if matches!(status, 401 | 403) { " Check that the key is right and has permission to manage domains." } else { "" };
        Err(err(status, format!("{name} replied {status}{}{why}.{hint}", if why.is_empty() { "" } else { ": " }).replace("..", ".")))
    }

    async fn get(&self, path: &str) -> Res<Value> {
        self.call(reqwest::Method::GET, path, None).await
    }
    async fn post(&self, path: &str, body: Value) -> Res<Value> {
        self.call(reqwest::Method::POST, path, Some(body)).await
    }
    async fn put(&self, path: &str, body: Option<Value>) -> Res<Value> {
        self.call(reqwest::Method::PUT, path, body).await
    }

    /// The domain in the service: registers it if it isn't there.
    pub async fn ensure_domain(&self, domain: &str) -> Res<Domain> {
        match self.kind {
            Kind::Resend => {
                let list = self.get("/domains?limit=100").await?;
                let found = list["data"].as_array().into_iter().flatten().find(|d| same(&d["name"], domain)).and_then(|d| text(&d["id"]));
                let (id, created) = match found {
                    Some(id) => (id, false),
                    None => {
                        let d = self.post("/domains", json!({"name": domain, "region": self.region})).await?;
                        (need(&d["id"], self.kind)?, true)
                    }
                };
                let d = self.get(&format!("/domains/{id}")).await?;
                let records = d["records"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    // Only what's needed to send: never an MX that would take over the domain's mail.
                    .filter(|r| !same(&r["record"], "Receiving") && !same(&r["record"], "Inbound"))
                    .map(|r| {
                        let name = r["name"].as_str().unwrap_or("").trim_end_matches('.');
                        record(
                            r["type"].as_str().unwrap_or(""),
                            absolute(name, domain),
                            r["value"].as_str().unwrap_or(""),
                            number(&r["priority"]),
                        )
                    })
                    .filter(|r| !(r.kind == "MX" && r.name.eq_ignore_ascii_case(domain)))
                    .collect();
                Ok(Domain { id, created, verified: same(&d["status"], "verified"), records })
            }
            Kind::Sendgrid => {
                let list = self.get(&format!("/v3/whitelabel/domains?domain={domain}&limit=50")).await?;
                let found = list
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|d| same(&d["domain"], domain) && d["automatic_security"] == true && d["legacy"] != true);
                let (d, created) = match found {
                    Some(d) => (d.clone(), false),
                    None => (self.post("/v3/whitelabel/domains", json!({"domain": domain, "automatic_security": true})).await?, true),
                };
                let records = d["dns"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .map(|(_, r)| {
                        record(
                            r["type"].as_str().unwrap_or("CNAME"),
                            r["host"].as_str().unwrap_or(""),
                            r["data"].as_str().unwrap_or(""),
                            None,
                        )
                    })
                    .filter(|r| !r.name.is_empty() && r.kind != "MX")
                    .collect();
                Ok(Domain { id: need(&d["id"], self.kind)?, created, verified: d["valid"] == true, records })
            }
            Kind::Mailgun => {
                let path = format!("/v4/domains/{domain}");
                let (d, created) = match self.get(&path).await {
                    Ok(d) => (d, false),
                    Err(e) if e.status == 404 => {
                        (self.post("/v4/domains", json!({"name": domain, "smtp_password": password()})).await?, true)
                    }
                    Err(e) => return Err(e),
                };
                let records = d["sending_dns_records"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|r| {
                        record(
                            r["record_type"].as_str().unwrap_or(""),
                            r["name"].as_str().unwrap_or(domain),
                            r["value"].as_str().unwrap_or(""),
                            None,
                        )
                    })
                    // `receiving_dns_records` (MX) would send the domain's mail to Mailgun: never used.
                    .filter(|r| r.kind != "MX")
                    .collect();
                Ok(Domain { id: domain.into(), created, verified: same(&d["domain"]["state"], "active"), records })
            }
            Kind::Postmark => {
                let list = self.get("/domains?count=500&offset=0").await?;
                let found =
                    list["Domains"].as_array().into_iter().flatten().find(|d| same(&d["Name"], domain)).and_then(|d| text(&d["ID"]));
                let (id, created) = match found {
                    Some(id) => (id, false),
                    None => {
                        let d = self.post("/domains", json!({"Name": domain, "ReturnPathDomain": format!("pm-bounces.{domain}")})).await?;
                        (need(&d["ID"], self.kind)?, true)
                    }
                };
                let mut d = self.get(&format!("/domains/{id}")).await?;
                if text(&d["ReturnPathDomain"]).is_none_or(|r| r.is_empty()) {
                    d = self.put(&format!("/domains/{id}"), Some(json!({"ReturnPathDomain": format!("pm-bounces.{domain}")}))).await?;
                }
                let pick = |a: &str, b: &str| text(&d[a]).filter(|s| !s.is_empty()).or_else(|| text(&d[b])).unwrap_or_default();
                let records = [
                    record("TXT", pick("DKIMPendingHost", "DKIMHost"), pick("DKIMPendingTextValue", "DKIMTextValue"), None),
                    record("CNAME", pick("ReturnPathDomain", ""), pick("ReturnPathDomainCNAMEValue", ""), None),
                ]
                .into_iter()
                .filter(|r| !r.name.is_empty() && !r.content.is_empty())
                .collect();
                Ok(Domain { id, created, verified: d["DKIMVerified"] == true && d["ReturnPathDomainVerified"] == true, records })
            }
            Kind::Ses => {
                let path = format!("/v2/email/identities/{domain}");
                let created = match self.get(&path).await {
                    Ok(_) => false,
                    Err(e) if e.status == 404 => {
                        self.post("/v2/email/identities", json!({"EmailIdentity": domain})).await?;
                        true
                    }
                    Err(e) => return Err(e),
                };
                let mut d = self.get(&path).await?;
                let mail_from = format!("bounce.{domain}");
                if text(&d["MailFromAttributes"]["MailFromDomain"]).is_none_or(|m| m.is_empty()) {
                    self.put(
                        &format!("{path}/mail-from"),
                        Some(json!({"MailFromDomain": mail_from, "BehaviorOnMxFailure": "USE_DEFAULT_VALUE"})),
                    )
                    .await?;
                    d["MailFromAttributes"]["MailFromDomain"] = json!(mail_from);
                }
                let mail_from = text(&d["MailFromAttributes"]["MailFromDomain"]).unwrap_or(mail_from);
                let zone = text(&d["DkimAttributes"]["SigningHostedZone"]).unwrap_or_else(|| "dkim.amazonses.com".into());
                let mut records: Vec<DnsRecord> = d["DkimAttributes"]["Tokens"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(|t| record("CNAME", format!("{t}._domainkey.{domain}"), format!("{t}.{zone}"), None))
                    .collect();
                records.push(record("MX", mail_from.clone(), format!("feedback-smtp.{}.amazonses.com", self.region), Some(10)));
                records.push(record("TXT", mail_from, "v=spf1 include:amazonses.com ~all", None));
                Ok(Domain { id: domain.into(), created, verified: d["VerifiedForSendingStatus"] == true, records })
            }
        }
    }

    /// Asks the service to look at the DNS now. `true` if the domain can already send.
    pub async fn verify(&self, d: &Domain) -> Res<bool> {
        let id = &d.id;
        match self.kind {
            Kind::Resend => {
                // Asking again while a check is running is an error in some states: the status decides.
                let asked = self.post(&format!("/domains/{id}/verify"), json!({})).await;
                let now = self.get(&format!("/domains/{id}")).await?;
                if same(&now["status"], "verified") {
                    return Ok(true);
                }
                asked.map(|_| false)
            }
            Kind::Sendgrid => Ok(self.post(&format!("/v3/whitelabel/domains/{id}/validate"), json!({})).await?["valid"] == true),
            Kind::Mailgun => Ok(same(&self.put(&format!("/v4/domains/{id}/verify"), None).await?["domain"]["state"], "active")),
            Kind::Postmark => {
                let dkim = self.put(&format!("/domains/{id}/verifyDkim"), None).await?;
                let path = self.put(&format!("/domains/{id}/verifyReturnPath"), None).await?;
                Ok(dkim["DKIMVerified"] == true && path["ReturnPathDomainVerified"] == true)
            }
            // Amazon checks on its own every few minutes.
            Kind::Ses => Ok(self.get(&format!("/v2/email/identities/{id}")).await?["VerifiedForSendingStatus"] == true),
        }
    }

    /// The SMTP credentials, limited to sending (and to this domain if `only_domain`).
    pub async fn credentials(&self, d: &Domain, domain: &str, only_domain: bool) -> Res<Relay> {
        let smtp = |host: String, port, security, username: String, password: String| Relay { host, port, username, password, security };
        let eu = self.region == "eu";
        match self.kind {
            Kind::Resend => {
                let mut b = json!({"name": "RustMail", "permission": "sending_access"});
                if only_domain {
                    b["domain_id"] = json!(d.id);
                }
                let k = self.post("/api-keys", b).await?;
                Ok(smtp("smtp.resend.com".into(), 465, Security::Tls, "resend".into(), need(&k["token"], self.kind)?))
            }
            Kind::Sendgrid => {
                let k = self.post("/v3/api_keys", json!({"name": "RustMail", "scopes": ["mail.send"]})).await?;
                let host = if eu { "smtp.eu.sendgrid.net" } else { "smtp.sendgrid.net" };
                Ok(smtp(host.into(), 465, Security::Tls, "apikey".into(), need(&k["api_key"], self.kind)?))
            }
            Kind::Mailgun => {
                let (login, pass) = ("rustmail", password());
                // If that user exists (setup run before), it just gets a new password.
                match self.post(&format!("/v3/domains/{domain}/credentials"), json!({"login": login, "password": pass})).await {
                    Ok(_) => {}
                    Err(e) if matches!(e.status, 400 | 409) => {
                        self.put(&format!("/v3/domains/{domain}/credentials/{login}"), Some(json!({"password": pass}))).await?;
                    }
                    Err(e) => return Err(e),
                }
                let host = if eu { "smtp.eu.mailgun.org" } else { "smtp.mailgun.org" };
                Ok(smtp(host.into(), 465, Security::Tls, format!("{login}@{domain}"), pass))
            }
            Kind::Postmark => {
                let list = self.get("/servers?count=500&offset=0&name=RustMail").await?;
                let found = list["Servers"].as_array().into_iter().flatten().find(|s| same(&s["Name"], "RustMail")).cloned();
                let s = match found {
                    Some(s) => s,
                    None => self.post("/servers", json!({"Name": "RustMail", "SmtpApiActivated": true})).await?,
                };
                let token = need(&s["ApiTokens"][0], self.kind)?;
                Ok(smtp("smtp.postmarkapp.com".into(), 587, Security::Starttls, token.clone(), token))
            }
            Kind::Ses => Ok(smtp(
                format!("email-smtp.{}.amazonaws.com", self.region),
                465,
                Security::Tls,
                self.key.clone(),
                ses_smtp_password(&self.secret, &self.region),
            )),
        }
    }

    /// Something about the account that will limit sending, in words. Never an error.
    pub async fn account_warning(&self) -> Option<String> {
        match self.kind {
            Kind::Ses => (self.get("/v2/email/account").await.ok()?["ProductionAccessEnabled"] == false).then(|| {
                format!("Your Amazon SES account is in the sandbox in {}: it only sends to verified addresses until you request production access in the SES console", self.region)
            }),
            Kind::Postmark => {
                Some("If your Postmark account is new, it only sends to your own domains until Postmark approves it (you request it in its dashboard)".into())
            }
            _ => None,
        }
    }

    /// Resend: page of the DNS provider that adds the records with one click, if it supports it.
    pub async fn dns_link(&self, d: &Domain) -> Option<String> {
        if self.kind != Kind::Resend {
            return None;
        }
        let v = self.get(&format!("/domains/{}/connect-link", d.id)).await.ok()?;
        let links = v["links"].as_array()?;
        let link = links.iter().find(|l| same(&l["purpose"], "sending")).or(links.first())?;
        link["url"].as_str().filter(|u| v["supported"] == true && u.starts_with("https://")).map(str::to_string)
    }
}

fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::to_string).or_else(|| v.as_i64().map(|n| n.to_string()))
}

fn same(v: &Value, s: &str) -> bool {
    v.as_str().is_some_and(|x| x.trim_end_matches('.').eq_ignore_ascii_case(s))
}

fn need(v: &Value, kind: Kind) -> Res<String> {
    text(v).filter(|s| !s.is_empty()).ok_or_else(|| err(0, format!("{} sent an unexpected response", kind.name())))
}

/// Full name of a record Resend gives relative to something: for a subdomain its docs don't say whether
/// to the registrable domain (`send.mail`) or to the subdomain itself (`send`). Both end up below the
/// domain being set up, never in the parent's own records.
fn absolute(name: &str, domain: &str) -> String {
    let apex = psl::domain_str(domain).unwrap_or(domain);
    let n = name.to_ascii_lowercase();
    if n.is_empty() || n == "@" {
        return domain.to_string();
    }
    if n == apex || n.ends_with(&format!(".{apex}")) {
        return name.to_string();
    }
    match domain.strip_suffix(apex).map(|s| s.trim_end_matches('.')) {
        Some(sub) if !sub.is_empty() && n.ends_with(&format!(".{sub}")) => format!("{name}.{apex}"),
        _ => format!("{name}.{domain}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ses_password() {
        // Known answer computed separately with the algorithm AWS publishes.
        let p = ses_smtp_password("wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY", "us-east-1");
        assert_eq!(STANDARD.decode(&p).unwrap().len(), 33);
        assert_eq!(STANDARD.decode(&p).unwrap()[0], 4);
        assert_eq!(p, EXPECTED);
    }
    const EXPECTED: &str = "BLBM/9hSUELfq8Gw+rU1YcBjkOxGbhT2XG763xVLGWL9";

    #[test]
    fn names() {
        assert_eq!(absolute("send", "empresa.test"), "send.empresa.test");
        assert_eq!(absolute("resend._domainkey.correo", "correo.empresa.test"), "resend._domainkey.correo.empresa.test");
        assert_eq!(absolute("resend._domainkey", "correo.empresa.test"), "resend._domainkey.correo.empresa.test");
        assert_eq!(absolute("send.send", "send.empresa.test"), "send.send.empresa.test");
        assert_eq!(absolute("send", "send.empresa.test"), "send.send.empresa.test");
        assert_eq!(absolute("send.empresa.test", "empresa.test"), "send.empresa.test");
        assert_eq!(absolute("@", "empresa.test"), "empresa.test");
    }
}
