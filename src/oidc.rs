//! Single sign-on with OpenID Connect (Admin → Sign-in).
//!
//! Authorization code flow with PKCE (S256), as a confidential client:
//!
//! 1. `start`: random `state`, `nonce` and PKCE verifier. The browser gets the `state` in an
//!    `HttpOnly` cookie and in the provider's URL; the database keeps only its SHA-256 with the nonce,
//!    the verifier and where to go afterwards (10 minutes, single-use).
//! 2. `finish` (the provider's redirect to `/api/auth/oidc/callback`): the `state` in the URL must
//!    match the cookie's; the code is exchanged at the token endpoint with the verifier and the client
//!    secret, and the ID token is validated: signature with the provider's JWKS (RS256/384/512,
//!    PS256/384/512, ES256/384 or EdDSA; never `none` or HMAC), `iss`, `aud`/`azp`, `exp`, `iat`
//!    and `nonce`.
//! 3. The account: the one already linked to that `iss` + `sub`; otherwise the one with the same
//!    email, only if the provider says it's verified (`email_verified`) and its domain is allowed;
//!    otherwise, if the admin allows it, a new account in one of the organization's domains.
//!
//! The provider's settings live in the `oidc` setting, encrypted at rest like every other secret
//! (see `crate::settings::SENSITIVE`). Discovery and keys are cached for an hour; an unknown `kid`
//! refreshes the keys once (rotation).

use crate::{db::Db, directory::Directory, settings, users, util};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
    time::Duration,
};

pub const SETTINGS_KEY: &str = "oidc";
/// Lifetime of a sign-in in progress at the provider.
pub const REQUEST_SECS: i64 = 10 * 60;
/// Path of the redirect URI under the public URL.
pub const CALLBACK_PATH: &str = "/api/auth/oidc/callback";
/// Tolerated clock difference with the provider.
const SKEW: i64 = 120;
const CACHE_SECS: i64 = 3600;
const MAX_BODY: usize = 1024 * 1024;
const HTTP_TIMEOUT: Duration = Duration::from_secs(10);

/// What the admin configures.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct OidcConfig {
    #[serde(default)]
    pub enabled: bool,
    /// Shown on the sign-in page: "Sign in with <name>".
    #[serde(default)]
    pub provider_name: String,
    #[serde(default)]
    pub issuer: String,
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
    /// Email domains that may sign in this way (empty: the organization's domains).
    #[serde(default)]
    pub allowed_domains: Vec<String>,
    /// Create the account on the first sign-in (in one of the organization's domains) instead of only
    /// linking existing accounts.
    #[serde(default)]
    pub auto_create: bool,
}

impl OidcConfig {
    pub fn ready(&self) -> bool {
        self.enabled && !self.issuer.is_empty() && !self.client_id.is_empty() && !self.client_secret.is_empty()
    }

    /// Normalised and checked (for saving).
    pub fn validated(mut self) -> Result<Self, String> {
        self.provider_name = self.provider_name.trim().to_string();
        self.issuer = self.issuer.trim().to_string();
        self.client_id = self.client_id.trim().to_string();
        self.client_secret = self.client_secret.trim().to_string();
        if self.provider_name.chars().count() > 40 {
            return Err("The provider name can have at most 40 characters".into());
        }
        if !self.issuer.is_empty() {
            check_url(&self.issuer).map_err(|e| format!("Issuer: {e}"))?;
        }
        if self.client_id.len() > 500 || self.client_secret.len() > 2000 {
            return Err("The client ID or secret is too long".into());
        }
        let mut domains = Vec::new();
        for d in &self.allowed_domains {
            let d = d.trim().trim_start_matches('@').trim_end_matches('.').to_ascii_lowercase();
            if d.is_empty() {
                continue;
            }
            if !util::valid_domain(&d) {
                return Err(format!("“{d}” isn't a valid domain"));
            }
            if !domains.contains(&d) {
                domains.push(d);
            }
        }
        if domains.len() > 50 {
            return Err("At most 50 allowed domains".into());
        }
        self.allowed_domains = domains;
        if self.enabled && (self.issuer.is_empty() || self.client_id.is_empty() || self.client_secret.is_empty()) {
            return Err("To turn on single sign-on, enter the issuer, the client ID and the client secret".into());
        }
        if self.enabled && self.provider_name.is_empty() {
            return Err("Enter the provider's name (it appears on the sign-in page)".into());
        }
        Ok(self)
    }
}

pub async fn config(db: &Db) -> anyhow::Result<OidcConfig> {
    Ok(settings::get(db, SETTINGS_KEY).await?.unwrap_or_default())
}

pub async fn save(db: &Db, cfg: &OidcConfig) -> anyhow::Result<()> {
    settings::set(db, SETTINGS_KEY, cfg).await?;
    clear_cache();
    Ok(())
}

pub fn redirect_uri(base_url: &str) -> String {
    format!("{}{CALLBACK_PATH}", base_url.trim_end_matches('/'))
}

/// Only `https://` (or `http://` towards this same machine, for tests and development).
pub fn check_url(s: &str) -> Result<reqwest::Url, String> {
    let u = reqwest::Url::parse(s).map_err(|_| "it isn't a valid URL".to_string())?;
    if !u.username().is_empty() || u.password().is_some() || u.fragment().is_some() {
        return Err("the URL can't have a user, password or fragment".into());
    }
    let loopback = match u.host() {
        Some(url::Host::Domain(d)) => d.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => return Err("the URL has no host".into()),
    };
    match u.scheme() {
        "https" => Ok(u),
        "http" if loopback => Ok(u),
        _ => Err("it must start with https://".into()),
    }
}

// ---------- Discovery and keys ----------

#[derive(Debug, Clone, Deserialize)]
pub struct Discovery {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub jwks_uri: String,
    #[serde(default)]
    pub userinfo_endpoint: Option<String>,
    #[serde(default)]
    pub token_endpoint_auth_methods_supported: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Jwks {
    #[serde(default)]
    pub keys: Vec<Jwk>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Jwk {
    #[serde(default)]
    pub kty: String,
    #[serde(default)]
    pub kid: Option<String>,
    #[serde(default)]
    pub alg: Option<String>,
    #[serde(default, rename = "use")]
    pub use_: Option<String>,
    #[serde(default)]
    pub n: Option<String>,
    #[serde(default)]
    pub e: Option<String>,
    #[serde(default)]
    pub crv: Option<String>,
    #[serde(default)]
    pub x: Option<String>,
    #[serde(default)]
    pub y: Option<String>,
}

#[derive(Clone)]
struct Cached {
    at: i64,
    discovery: Discovery,
    jwks: Jwks,
}

static CACHE: LazyLock<Mutex<HashMap<String, Cached>>> = LazyLock::new(Mutex::default);

fn clear_cache() {
    CACHE.lock().expect("mutex not poisoned").clear();
}

fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(HTTP_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(concat!("RustMail/", env!("CARGO_PKG_VERSION")))
        .build()
        .expect("HTTP client")
}

async fn read_json<T: serde::de::DeserializeOwned>(r: reqwest::Response, what: &str) -> anyhow::Result<T> {
    let status = r.status();
    if r.content_length().is_some_and(|n| n as usize > MAX_BODY) {
        anyhow::bail!("{what}: response too large");
    }
    let body = r.bytes().await?;
    if body.len() > MAX_BODY {
        anyhow::bail!("{what}: response too large");
    }
    if !status.is_success() {
        let detail: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        let err = detail["error"].as_str().unwrap_or("");
        anyhow::bail!("{what}: HTTP {}{}", status.as_u16(), if err.is_empty() { String::new() } else { format!(" ({err})") });
    }
    serde_json::from_slice(&body).map_err(|e| anyhow::anyhow!("{what}: invalid JSON ({e})"))
}

async fn fetch_discovery(issuer: &str) -> anyhow::Result<Discovery> {
    let url = format!("{}/.well-known/openid-configuration", issuer.trim_end_matches('/'));
    let d: Discovery = read_json(http().get(&url).send().await?, "discovery").await?;
    // The issuer of the document must be the configured one (OpenID Connect Discovery §4.3).
    if d.issuer.trim_end_matches('/') != issuer.trim_end_matches('/') {
        anyhow::bail!("discovery: the document's issuer ({}) isn't the configured one", d.issuer);
    }
    for (name, u) in
        [("authorization_endpoint", &d.authorization_endpoint), ("token_endpoint", &d.token_endpoint), ("jwks_uri", &d.jwks_uri)]
    {
        check_url(u).map_err(|e| anyhow::anyhow!("discovery: {name}: {e}"))?;
    }
    if let Some(u) = &d.userinfo_endpoint {
        check_url(u).map_err(|e| anyhow::anyhow!("discovery: userinfo_endpoint: {e}"))?;
    }
    Ok(d)
}

async fn fetch_jwks(uri: &str) -> anyhow::Result<Jwks> {
    read_json(http().get(uri).send().await?, "keys (JWKS)").await
}

/// Discovery and keys of the issuer (cached; `refresh` forces it).
pub async fn provider(issuer: &str, refresh: bool) -> anyhow::Result<(Discovery, Jwks)> {
    let now = util::now();
    if !refresh && let Some(c) = CACHE.lock().expect("mutex not poisoned").get(issuer).filter(|c| now - c.at < CACHE_SECS) {
        return Ok((c.discovery.clone(), c.jwks.clone()));
    }
    let discovery = fetch_discovery(issuer).await?;
    let jwks = fetch_jwks(&discovery.jwks_uri).await?;
    CACHE
        .lock()
        .expect("mutex not poisoned")
        .insert(issuer.to_string(), Cached { at: now, discovery: discovery.clone(), jwks: jwks.clone() });
    Ok((discovery, jwks))
}

/// Checks the configuration against the provider (Admin → Sign-in → Test): discovery and keys.
pub async fn test(cfg: &OidcConfig) -> anyhow::Result<Value> {
    check_url(&cfg.issuer).map_err(|e| anyhow::anyhow!("issuer: {e}"))?;
    let (d, jwks) = provider(&cfg.issuer, true).await?;
    let usable = jwks.keys.iter().filter(|k| k.use_.as_deref() != Some("enc")).count();
    if usable == 0 {
        anyhow::bail!("the provider doesn't publish any signing key");
    }
    Ok(serde_json::json!({
        "issuer": d.issuer,
        "authorization_endpoint": d.authorization_endpoint,
        "token_endpoint": d.token_endpoint,
        "keys": usable,
    }))
}

// ---------- ID token (JWT) ----------

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum TokenError {
    #[error("malformed token")]
    Malformed,
    #[error("signature algorithm not allowed: {0}")]
    Algorithm(String),
    #[error("no key of the provider matches the token")]
    UnknownKey,
    #[error("invalid signature")]
    Signature,
    #[error("invalid claim: {0}")]
    Claim(&'static str),
}

/// What RustMail uses from the ID token (or the userinfo endpoint).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Identity {
    pub issuer: String,
    pub subject: String,
    pub email: Option<String>,
    pub email_verified: bool,
    pub name: Option<String>,
}

fn b64(s: &str) -> Result<Vec<u8>, TokenError> {
    URL_SAFE_NO_PAD.decode(s.trim_end_matches('=')).map_err(|_| TokenError::Malformed)
}

fn key_fits(k: &Jwk, alg: &str) -> bool {
    if k.use_.as_deref().is_some_and(|u| u != "sig") || k.alg.as_deref().is_some_and(|a| a != alg) {
        return false;
    }
    match alg {
        "RS256" | "RS384" | "RS512" | "PS256" | "PS384" | "PS512" => k.kty == "RSA",
        "ES256" => k.kty == "EC" && k.crv.as_deref() == Some("P-256"),
        "ES384" => k.kty == "EC" && k.crv.as_deref() == Some("P-384"),
        "EdDSA" => k.kty == "OKP" && k.crv.as_deref() == Some("Ed25519"),
        _ => false,
    }
}

fn verify_with(k: &Jwk, alg: &str, msg: &[u8], sig: &[u8]) -> Result<(), TokenError> {
    use ring::signature as rs;
    let rsa = |params: &'static rs::RsaParameters| -> Result<(), TokenError> {
        let n = b64(k.n.as_deref().ok_or(TokenError::UnknownKey)?)?;
        let e = b64(k.e.as_deref().ok_or(TokenError::UnknownKey)?)?;
        rs::RsaPublicKeyComponents { n: &n, e: &e }.verify(params, msg, sig).map_err(|_| TokenError::Signature)
    };
    let ec = |params: &'static rs::EcdsaVerificationAlgorithm| -> Result<(), TokenError> {
        let mut point = vec![0x04];
        point.extend(b64(k.x.as_deref().ok_or(TokenError::UnknownKey)?)?);
        point.extend(b64(k.y.as_deref().ok_or(TokenError::UnknownKey)?)?);
        rs::UnparsedPublicKey::new(params, &point).verify(msg, sig).map_err(|_| TokenError::Signature)
    };
    match alg {
        "RS256" => rsa(&rs::RSA_PKCS1_2048_8192_SHA256),
        "RS384" => rsa(&rs::RSA_PKCS1_2048_8192_SHA384),
        "RS512" => rsa(&rs::RSA_PKCS1_2048_8192_SHA512),
        "PS256" => rsa(&rs::RSA_PSS_2048_8192_SHA256),
        "PS384" => rsa(&rs::RSA_PSS_2048_8192_SHA384),
        "PS512" => rsa(&rs::RSA_PSS_2048_8192_SHA512),
        "ES256" => ec(&rs::ECDSA_P256_SHA256_FIXED),
        "ES384" => ec(&rs::ECDSA_P384_SHA384_FIXED),
        "EdDSA" => {
            let x = b64(k.x.as_deref().ok_or(TokenError::UnknownKey)?)?;
            rs::UnparsedPublicKey::new(&rs::ED25519, &x).verify(msg, sig).map_err(|_| TokenError::Signature)
        }
        other => Err(TokenError::Algorithm(other.into())),
    }
}

/// Header of a JWT: (alg, kid).
pub fn token_header(token: &str) -> Result<(String, Option<String>), TokenError> {
    let h = token.split('.').next().ok_or(TokenError::Malformed)?;
    let h: Value = serde_json::from_slice(&b64(h)?).map_err(|_| TokenError::Malformed)?;
    let alg = h["alg"].as_str().ok_or(TokenError::Malformed)?.to_string();
    Ok((alg, h["kid"].as_str().map(str::to_string)))
}

/// Checks the signature with the provider's keys and returns the claims.
pub fn verify_signature(token: &str, jwks: &Jwks) -> Result<Value, TokenError> {
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 3 || token.len() > 64 * 1024 {
        return Err(TokenError::Malformed);
    }
    let (alg, kid) = token_header(token)?;
    if !matches!(alg.as_str(), "RS256" | "RS384" | "RS512" | "PS256" | "PS384" | "PS512" | "ES256" | "ES384" | "EdDSA") {
        return Err(TokenError::Algorithm(alg));
    }
    let candidates: Vec<&Jwk> =
        jwks.keys.iter().filter(|k| key_fits(k, &alg) && (kid.is_none() || k.kid.is_none() || k.kid == kid)).collect();
    // With a `kid` in the header, only the key with that `kid` (if the provider names its keys).
    let named: Vec<&Jwk> = candidates.iter().copied().filter(|k| kid.is_some() && k.kid == kid).collect();
    let candidates = if named.is_empty() { candidates } else { named };
    if candidates.is_empty() {
        return Err(TokenError::UnknownKey);
    }
    let msg = format!("{}.{}", parts[0], parts[1]);
    let sig = b64(parts[2])?;
    if !candidates.iter().any(|k| verify_with(k, &alg, msg.as_bytes(), &sig).is_ok()) {
        return Err(TokenError::Signature);
    }
    serde_json::from_slice(&b64(parts[1])?).map_err(|_| TokenError::Malformed)
}

fn truthy(v: &Value) -> bool {
    v.as_bool().unwrap_or_else(|| v.as_str().is_some_and(|s| s.eq_ignore_ascii_case("true")))
}

/// Validates the claims of an ID token already verified (OpenID Connect Core §3.1.3.7).
pub fn check_claims(c: &Value, issuer: &str, client_id: &str, nonce: &str, now: i64) -> Result<Identity, TokenError> {
    if c["iss"].as_str() != Some(issuer) {
        return Err(TokenError::Claim("iss"));
    }
    let aud: Vec<&str> = match &c["aud"] {
        Value::String(s) => vec![s.as_str()],
        Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
        _ => vec![],
    };
    if !aud.contains(&client_id) {
        return Err(TokenError::Claim("aud"));
    }
    match c["azp"].as_str() {
        Some(azp) if azp != client_id => return Err(TokenError::Claim("azp")),
        None if aud.len() > 1 => return Err(TokenError::Claim("azp")),
        _ => {}
    }
    let exp = c["exp"].as_i64().ok_or(TokenError::Claim("exp"))?;
    if now > exp + SKEW {
        return Err(TokenError::Claim("exp"));
    }
    let iat = c["iat"].as_i64().ok_or(TokenError::Claim("iat"))?;
    if iat > now + SKEW || iat < now - 24 * 3600 {
        return Err(TokenError::Claim("iat"));
    }
    if c["nonce"].as_str() != Some(nonce) {
        return Err(TokenError::Claim("nonce"));
    }
    let subject = c["sub"].as_str().filter(|s| !s.is_empty() && s.len() <= 255).ok_or(TokenError::Claim("sub"))?;
    Ok(Identity {
        issuer: issuer.to_string(),
        subject: subject.to_string(),
        email: c["email"].as_str().map(util::normalize_address).filter(|e| util::valid_address(e)),
        email_verified: truthy(&c["email_verified"]),
        name: c["name"].as_str().map(|n| util::truncate_chars(n.trim(), 100)).filter(|n| !n.is_empty()),
    })
}

// ---------- The flow ----------

pub fn sha256_hex(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}

pub(crate) fn random_b64(n: usize) -> String {
    let bytes: Vec<u8> = (0..n).map(|_| rand::random::<u8>()).collect();
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn pkce_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// Only internal paths of the web app (no `//host` or `/\host`).
pub fn safe_next(next: Option<&str>) -> String {
    match next {
        Some(n) if n.starts_with('/') && !n.starts_with("//") && !n.starts_with("/\\") && !n.contains(['\r', '\n']) && n.len() <= 500 => {
            n.to_string()
        }
        _ => "/mail/inbox".to_string(),
    }
}

/// Remembers a request in progress (also used by `crate::connect`): only the hash of its `state`.
pub(crate) async fn save_request(db: &Db, state: &str, nonce: &str, verifier: &str, next: &str) -> anyhow::Result<()> {
    let now = util::now();
    sqlx::query("DELETE FROM oidc_requests WHERE expires_at <= $1").bind(now).execute(db).await?;
    sqlx::query(
        "INSERT INTO oidc_requests (state_hash, nonce, verifier, next_path, created_at, expires_at) VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(sha256_hex(state))
    .bind(nonce)
    .bind(verifier)
    .bind(next)
    .bind(now)
    .bind(now + REQUEST_SECS)
    .execute(db)
    .await?;
    Ok(())
}

/// Starts a sign-in: returns (state for the cookie, URL of the provider).
pub async fn start(db: &Db, cfg: &OidcConfig, base_url: &str, next: Option<&str>) -> anyhow::Result<(String, String)> {
    let (d, _) = provider(&cfg.issuer, false).await?;
    let state = random_b64(32);
    let nonce = random_b64(32);
    let verifier = random_b64(48);
    save_request(db, &state, &nonce, &verifier, &safe_next(next)).await?;
    let mut url = reqwest::Url::parse(&d.authorization_endpoint)?;
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", &cfg.client_id)
        .append_pair("redirect_uri", &redirect_uri(base_url))
        .append_pair("scope", "openid email profile")
        .append_pair("state", &state)
        .append_pair("nonce", &nonce)
        .append_pair("code_challenge", &pkce_challenge(&verifier))
        .append_pair("code_challenge_method", "S256");
    Ok((state, url.to_string()))
}

/// Why a sign-in with the provider didn't work. The code goes to the web app (`/login?sso_error=`),
/// which explains it; the details only go to the server log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// Missing or different `state`, or the sign-in expired.
    State,
    /// The person cancelled or the provider refused.
    Denied,
    /// No email, or the provider doesn't say it's verified.
    Unverified,
    /// The email's domain isn't allowed.
    Domain,
    /// No account with that email and creating them isn't allowed.
    NoAccount,
    /// The account is deactivated.
    Disabled,
    /// Single sign-on is turned off.
    Off,
    /// Too many failed sign-ins from this IP.
    TooMany,
    /// Anything else (network, token, signature…).
    Failed,
}

impl Failure {
    pub fn code(self) -> &'static str {
        match self {
            Failure::State => "state",
            Failure::Denied => "denied",
            Failure::Unverified => "unverified",
            Failure::Domain => "domain",
            Failure::NoAccount => "no_account",
            Failure::Disabled => "disabled",
            Failure::Off => "off",
            Failure::TooMany => "too_many",
            Failure::Failed => "failed",
        }
    }
}

/// The sign-in in progress for this `state` (it's deleted: single-use). Returns (nonce, verifier, next).
pub async fn take_request(db: &Db, state: &str) -> anyhow::Result<Option<(String, String, String)>> {
    Ok(sqlx::query_as("DELETE FROM oidc_requests WHERE state_hash = $1 AND expires_at > $2 RETURNING nonce, verifier, next_path")
        .bind(sha256_hex(state))
        .bind(util::now())
        .fetch_optional(db)
        .await?)
}

pub(crate) fn form(pairs: &[(&str, &str)]) -> String {
    let mut s = form_urlencoded::Serializer::new(String::new());
    for (k, v) in pairs {
        s.append_pair(k, v);
    }
    s.finish()
}

fn enc(s: &str) -> String {
    form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

/// Exchanges the code and validates the ID token. Returns the person's identity.
pub async fn exchange(cfg: &OidcConfig, base_url: &str, code: &str, nonce: &str, verifier: &str) -> anyhow::Result<Identity> {
    let (d, jwks) = provider(&cfg.issuer, false).await?;
    let redirect = redirect_uri(base_url);
    // client_secret_basic by default (RFC 6749 §2.3.1: id and secret form-encoded before Base64);
    // client_secret_post if that's the only one the provider supports.
    let post_only = !d.token_endpoint_auth_methods_supported.is_empty()
        && !d.token_endpoint_auth_methods_supported.iter().any(|m| m == "client_secret_basic")
        && d.token_endpoint_auth_methods_supported.iter().any(|m| m == "client_secret_post");
    let mut pairs =
        vec![("grant_type", "authorization_code"), ("code", code), ("redirect_uri", redirect.as_str()), ("code_verifier", verifier)];
    let mut req = http().post(&d.token_endpoint).header(reqwest::header::ACCEPT, "application/json");
    if post_only {
        pairs.push(("client_id", &cfg.client_id));
        pairs.push(("client_secret", &cfg.client_secret));
    } else {
        pairs.push(("client_id", &cfg.client_id));
        let basic = base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", enc(&cfg.client_id), enc(&cfg.client_secret)));
        req = req.header(reqwest::header::AUTHORIZATION, format!("Basic {basic}"));
    }
    let res = req.header(reqwest::header::CONTENT_TYPE, "application/x-www-form-urlencoded").body(form(&pairs)).send().await?;
    let tokens: Value = read_json(res, "token endpoint").await?;
    let id_token = tokens["id_token"].as_str().ok_or_else(|| anyhow::anyhow!("the provider didn't return an ID token"))?;
    let claims = match verify_signature(id_token, &jwks) {
        // The provider may have rotated its keys: fetch them again once.
        Err(TokenError::UnknownKey) => {
            let (_, jwks) = provider(&cfg.issuer, true).await?;
            verify_signature(id_token, &jwks)?
        }
        other => other?,
    };
    let mut id = check_claims(&claims, &d.issuer, &cfg.client_id, nonce, util::now())?;
    // Some providers only put the email in userinfo.
    if id.email.is_none()
        && let (Some(ui), Some(at)) = (&d.userinfo_endpoint, tokens["access_token"].as_str())
    {
        let info: Value = read_json(http().get(ui).bearer_auth(at).send().await?, "userinfo").await?;
        if info["sub"].as_str() == Some(id.subject.as_str()) {
            id.email = info["email"].as_str().map(util::normalize_address).filter(|e| util::valid_address(e));
            id.email_verified = truthy(&info["email_verified"]);
            if id.name.is_none() {
                id.name = info["name"].as_str().map(|n| util::truncate_chars(n.trim(), 100)).filter(|n| !n.is_empty());
            }
        }
    }
    Ok(id)
}

/// Is the email's domain allowed? With an empty list, those of the organization.
async fn domain_allowed(db: &Db, cfg: &OidcConfig, email: &str) -> anyhow::Result<bool> {
    let Some(domain) = util::domain_of(email) else { return Ok(false) };
    if cfg.allowed_domains.is_empty() {
        return Ok(Directory::new(db.clone()).domain_id(&domain).await?.is_some());
    }
    Ok(cfg.allowed_domains.contains(&domain))
}

/// The RustMail account for this identity (linking or creating it as configured).
pub async fn account_for(db: &Db, cfg: &OidcConfig, id: &Identity) -> anyhow::Result<Result<users::User, Failure>> {
    let linked: Option<(String, bool)> = sqlx::query_as(
        "SELECT u.id, u.disabled FROM user_identities i JOIN users u ON u.id = i.user_id WHERE i.issuer = $1 AND i.subject = $2",
    )
    .bind(&id.issuer)
    .bind(&id.subject)
    .fetch_optional(db)
    .await?;
    let user_id = match linked {
        Some((_, true)) => return Ok(Err(Failure::Disabled)),
        Some((uid, false)) => uid,
        None => {
            let Some(email) = id.email.as_deref().filter(|_| id.email_verified) else { return Ok(Err(Failure::Unverified)) };
            if !domain_allowed(db, cfg, email).await? {
                return Ok(Err(Failure::Domain));
            }
            let existing: Option<(String, bool)> =
                sqlx::query_as("SELECT id, disabled FROM users WHERE email = $1").bind(email).fetch_optional(db).await?;
            let uid = match existing {
                Some((_, true)) => return Ok(Err(Failure::Disabled)),
                Some((uid, false)) => uid,
                None => {
                    let domain = util::domain_of(email).unwrap_or_default();
                    // New accounts only in the organization's domains (never registers a new domain).
                    if !cfg.auto_create || Directory::new(db.clone()).domain_id(&domain).await?.is_none() {
                        return Ok(Err(Failure::NoAccount));
                    }
                    let name = id.name.clone().unwrap_or_else(|| email.split('@').next().unwrap_or(email).to_string());
                    // Unknown random password: they sign in with the provider (or recover it by email).
                    let password = hex::encode(rand::random::<[u8; 32]>());
                    let u = users::create_user(db, email, &name, &password).await?;
                    tracing::info!(email = %u.email, "account created on the first single sign-on");
                    u.id
                }
            };
            sqlx::query(
                "INSERT INTO user_identities (issuer, subject, user_id, email, created_at) VALUES ($1, $2, $3, $4, $5)
                 ON CONFLICT (issuer, subject) DO NOTHING",
            )
            .bind(&id.issuer)
            .bind(&id.subject)
            .bind(&uid)
            .bind(email)
            .bind(util::now())
            .execute(db)
            .await?;
            uid
        }
    };
    sqlx::query("UPDATE user_identities SET last_login_at = $1, email = COALESCE($2, email) WHERE issuer = $3 AND subject = $4")
        .bind(util::now())
        .bind(id.email.as_deref())
        .bind(&id.issuer)
        .bind(&id.subject)
        .execute(db)
        .await?;
    sqlx::query("UPDATE users SET last_login_at = $1 WHERE id = $2").bind(util::now()).bind(&user_id).execute(db).await?;
    let user: Option<users::User> =
        sqlx::query_as("SELECT id, email, name, is_admin, mailbox_id FROM users WHERE id = $1 AND disabled = FALSE")
            .bind(&user_id)
            .fetch_optional(db)
            .await?;
    Ok(user.ok_or(Failure::Disabled))
}

/// Accounts linked to a provider identity (for the admin).
pub async fn linked_count(db: &Db) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar("SELECT COUNT(*) FROM user_identities").fetch_one(db).await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn jwt(header: Value, claims: &Value, sign: impl Fn(&[u8]) -> Vec<u8>) -> String {
        let h = URL_SAFE_NO_PAD.encode(header.to_string());
        let c = URL_SAFE_NO_PAD.encode(claims.to_string());
        let sig = sign(format!("{h}.{c}").as_bytes());
        format!("{h}.{c}.{}", URL_SAFE_NO_PAD.encode(sig))
    }

    fn claims(now: i64) -> Value {
        json!({"iss": "https://idp.example", "aud": "rustmail", "sub": "u-1", "exp": now + 300, "iat": now,
               "nonce": "n0", "email": "Ana@Empresa.com", "email_verified": true, "name": "Ana"})
    }

    fn es256() -> (ring::signature::EcdsaKeyPair, Jwk) {
        use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
        let rng = ring::rand::SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
        let kp = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &rng).unwrap();
        let p = kp.public_key().as_ref();
        let jwk = Jwk {
            kty: "EC".into(),
            kid: Some("ec1".into()),
            crv: Some("P-256".into()),
            x: Some(URL_SAFE_NO_PAD.encode(&p[1..33])),
            y: Some(URL_SAFE_NO_PAD.encode(&p[33..])),
            ..Default::default()
        };
        (kp, jwk)
    }

    #[test]
    fn es256_and_claims() {
        let now = util::now();
        let (kp, jwk) = es256();
        let rng = ring::rand::SystemRandom::new();
        let sign = |m: &[u8]| kp.sign(&rng, m).unwrap().as_ref().to_vec();
        let jwks = Jwks { keys: vec![jwk] };
        let t = jwt(json!({"alg": "ES256", "kid": "ec1"}), &claims(now), sign);
        let c = verify_signature(&t, &jwks).unwrap();
        let id = check_claims(&c, "https://idp.example", "rustmail", "n0", now).unwrap();
        assert_eq!(id.subject, "u-1");
        assert_eq!(id.email.as_deref(), Some("ana@empresa.com"));
        assert!(id.email_verified);

        // Tampered payload.
        let mut parts: Vec<String> = t.split('.').map(String::from).collect();
        let mut other = claims(now);
        other["sub"] = json!("admin");
        parts[1] = URL_SAFE_NO_PAD.encode(other.to_string());
        assert_eq!(verify_signature(&parts.join("."), &jwks), Err(TokenError::Signature));
        // `none` and HMAC are never accepted, even with a "valid" shape.
        let none = format!("{}.{}.", URL_SAFE_NO_PAD.encode(r#"{"alg":"none"}"#), URL_SAFE_NO_PAD.encode(claims(now).to_string()));
        assert!(matches!(verify_signature(&none, &jwks), Err(TokenError::Algorithm(_)) | Err(TokenError::Malformed)));
        let hs = jwt(json!({"alg": "HS256"}), &claims(now), |_| vec![1, 2, 3]);
        assert_eq!(verify_signature(&hs, &jwks), Err(TokenError::Algorithm("HS256".into())));
        // Unknown kid.
        let t2 = jwt(json!({"alg": "ES256", "kid": "other"}), &claims(now), sign);
        assert_eq!(verify_signature(&t2, &jwks), Err(TokenError::UnknownKey));

        // Claims.
        let base = claims(now);
        let check = |f: &dyn Fn(&mut Value)| {
            let mut c = base.clone();
            f(&mut c);
            check_claims(&c, "https://idp.example", "rustmail", "n0", now)
        };
        assert_eq!(check(&|c| c["iss"] = json!("https://evil.example")), Err(TokenError::Claim("iss")));
        assert_eq!(check(&|c| c["aud"] = json!("other")), Err(TokenError::Claim("aud")));
        assert_eq!(check(&|c| c["aud"] = json!(["rustmail", "other"])), Err(TokenError::Claim("azp")));
        assert!(
            check(&|c| {
                c["aud"] = json!(["rustmail", "other"]);
                c["azp"] = json!("rustmail")
            })
            .is_ok()
        );
        assert_eq!(check(&|c| c["exp"] = json!(now - 600)), Err(TokenError::Claim("exp")));
        assert_eq!(check(&|c| c["iat"] = json!(now + 3600)), Err(TokenError::Claim("iat")));
        assert_eq!(check(&|c| c["nonce"] = json!("replayed")), Err(TokenError::Claim("nonce")));
        assert_eq!(check(&|c| c["sub"] = json!("")), Err(TokenError::Claim("sub")));
        assert!(!check(&|c| c["email_verified"] = json!(false)).unwrap().email_verified);
        assert!(check(&|c| c["email_verified"] = json!("true")).unwrap().email_verified);
    }

    #[test]
    fn rs256_with_rotation_and_wrong_key() {
        use mail_auth::dkim::generate::DkimKeyPair;
        let now = util::now();
        let pair = DkimKeyPair::generate_rsa(2048).unwrap();
        let kp = ring::signature::RsaKeyPair::from_der(pair.private_key()).unwrap();
        let comps = ring::rsa::PublicKeyComponents::<Vec<u8>>::from(kp.public());
        let jwk = Jwk {
            kty: "RSA".into(),
            kid: Some("r1".into()),
            alg: Some("RS256".into()),
            use_: Some("sig".into()),
            n: Some(URL_SAFE_NO_PAD.encode(&comps.n)),
            e: Some(URL_SAFE_NO_PAD.encode(&comps.e)),
            ..Default::default()
        };
        let rng = ring::rand::SystemRandom::new();
        let sign = |m: &[u8]| {
            let mut sig = vec![0; kp.public().modulus_len()];
            kp.sign(&ring::signature::RSA_PKCS1_SHA256, &rng, m, &mut sig).unwrap();
            sig
        };
        let t = jwt(json!({"alg": "RS256", "kid": "r1"}), &claims(now), sign);
        assert!(verify_signature(&t, &Jwks { keys: vec![jwk.clone()] }).is_ok());
        // Same token, but the provider says this key is only for RS512: not used.
        let only512 = Jwk { alg: Some("RS512".into()), ..jwk.clone() };
        assert_eq!(verify_signature(&t, &Jwks { keys: vec![only512] }), Err(TokenError::UnknownKey));
        // An EC key with the same kid doesn't count for RS256.
        let (_, mut ec) = es256();
        ec.kid = Some("r1".into());
        assert_eq!(verify_signature(&t, &Jwks { keys: vec![ec] }), Err(TokenError::UnknownKey));
        // Encryption keys aren't used to verify.
        let enc = Jwk { use_: Some("enc".into()), ..jwk };
        assert_eq!(verify_signature(&t, &Jwks { keys: vec![enc] }), Err(TokenError::UnknownKey));
    }

    #[test]
    fn urls_next_and_config() {
        assert!(check_url("https://idp.example/realms/x").is_ok());
        assert!(check_url("http://127.0.0.1:9000").is_ok());
        assert!(check_url("http://localhost:9000").is_ok());
        assert!(check_url("http://idp.example").is_err());
        assert!(check_url("https://user:pw@idp.example").is_err());
        assert!(check_url("ftp://idp.example").is_err());
        assert_eq!(safe_next(Some("/calendar")), "/calendar");
        assert_eq!(safe_next(Some("//evil.example")), "/mail/inbox");
        assert_eq!(safe_next(Some("/\\evil.example")), "/mail/inbox");
        assert_eq!(safe_next(Some("https://evil.example")), "/mail/inbox");
        assert_eq!(safe_next(None), "/mail/inbox");
        assert_eq!(pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");

        let c = OidcConfig {
            enabled: true,
            provider_name: " Keycloak ".into(),
            issuer: "https://sso.empresa.com/realms/main".into(),
            client_id: "rustmail".into(),
            client_secret: "s".into(),
            allowed_domains: vec!["@Empresa.com".into(), "empresa.com".into(), " ".into()],
            auto_create: false,
        }
        .validated()
        .unwrap();
        assert_eq!(c.provider_name, "Keycloak");
        assert_eq!(c.allowed_domains, vec!["empresa.com"]);
        assert!(OidcConfig { enabled: true, ..c.clone() }.ready());
        assert!(OidcConfig { client_secret: String::new(), ..c.clone() }.validated().is_err());
        assert!(OidcConfig { issuer: "http://sso.empresa.com".into(), ..c.clone() }.validated().is_err());
        assert!(OidcConfig { allowed_domains: vec!["no domain".into()], ..c }.validated().is_err());
    }
}
