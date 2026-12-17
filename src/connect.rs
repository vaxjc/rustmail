//! "Connect with…" buttons: OAuth 2.0 authorization code with PKCE (S256) against services that let
//! RustMail configure them (Cloudflare and Resend). RustMail is a public client: there's no secret.
//!
//! The state lives in `oidc_requests` like a single sign-on (only its SHA-256, single-use, 10
//! minutes) and is bound to the browser by an `HttpOnly` cookie. `nonce` holds which service the
//! request was for, so a state from one flow is useless in another.

use crate::{db::Db, oidc, util};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

const MAX_BODY: usize = 1024 * 1024;

/// What a request in progress needs when the browser comes back.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pending {
    pub service: String,
    pub client_id: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Tokens {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default = "default_expiry")]
    pub expires_in: i64,
}

fn default_expiry() -> i64 {
    900
}

/// What identifies an authorization request.
pub struct Request<'a> {
    pub service: &'a str,
    pub authorize_url: &'a str,
    pub client_id: &'a str,
    pub scope: &'a str,
    pub redirect_uri: &'a str,
    /// Page of the web app to go back to.
    pub next: &'a str,
}

/// Starts an authorization: returns (state for the cookie, URL to send the browser to).
pub async fn start(db: &Db, r: &Request<'_>) -> anyhow::Result<(String, String)> {
    let state = oidc::random_b64(32);
    let verifier = oidc::random_b64(48);
    let pending = serde_json::to_string(&Pending { service: r.service.into(), client_id: r.client_id.into() })?;
    oidc::save_request(db, &state, &pending, &verifier, r.next).await?;
    let mut url = reqwest::Url::parse(r.authorize_url)?;
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", r.client_id)
        .append_pair("redirect_uri", r.redirect_uri)
        .append_pair("scope", r.scope)
        .append_pair("state", &state)
        .append_pair("code_challenge", &oidc::pkce_challenge(&verifier))
        .append_pair("code_challenge_method", "S256");
    Ok((state, url.into()))
}

/// The request in progress for this `state` (single-use): (client id, verifier, page to go back to).
pub async fn take(db: &Db, service: &str, state: &str) -> anyhow::Result<Option<(String, String, String)>> {
    let Some((nonce, verifier, next)) = oidc::take_request(db, state).await? else { return Ok(None) };
    Ok(serde_json::from_str::<Pending>(&nonce).ok().filter(|p| p.service == service).map(|p| (p.client_id, verifier, next)))
}

fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(concat!("RustMail/", env!("CARGO_PKG_VERSION")))
        .build()
        .expect("HTTP client")
}

async fn read(res: reqwest::Response) -> anyhow::Result<Value> {
    let status = res.status();
    let body = res.bytes().await?;
    anyhow::ensure!(body.len() <= MAX_BODY, "response too large");
    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    if !status.is_success() {
        let why = ["error_description", "message", "error"].iter().find_map(|k| v[*k].as_str()).unwrap_or("");
        anyhow::bail!(
            "HTTP {}{}",
            status.as_u16(),
            if why.is_empty() { String::new() } else { format!(": {}", util::truncate_chars(why, 200)) }
        );
    }
    Ok(v)
}

async fn post_form(url: &str, pairs: &[(&str, &str)]) -> anyhow::Result<Value> {
    let res = http()
        .post(url)
        .header(reqwest::header::ACCEPT, "application/json")
        .header(reqwest::header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(oidc::form(pairs))
        .send()
        .await
        .map_err(|e| e.without_url())?;
    read(res).await
}

pub async fn exchange(token_url: &str, client_id: &str, code: &str, redirect_uri: &str, verifier: &str) -> anyhow::Result<Tokens> {
    let v = post_form(
        token_url,
        &[
            ("grant_type", "authorization_code"),
            ("client_id", client_id),
            ("code", code),
            ("redirect_uri", redirect_uri),
            ("code_verifier", verifier),
        ],
    )
    .await?;
    Ok(serde_json::from_value(v)?)
}

pub async fn refresh(token_url: &str, client_id: &str, refresh_token: &str) -> anyhow::Result<Tokens> {
    let v = post_form(token_url, &[("grant_type", "refresh_token"), ("client_id", client_id), ("refresh_token", refresh_token)]).await?;
    Ok(serde_json::from_value(v)?)
}

pub async fn revoke(revoke_url: &str, client_id: &str, token: &str) -> anyhow::Result<()> {
    let res = http()
        .post(revoke_url)
        .header(reqwest::header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(oidc::form(&[("client_id", client_id), ("token", token)]))
        .send()
        .await
        .map_err(|e| e.without_url())?;
    anyhow::ensure!(res.status().is_success(), "HTTP {}", res.status().as_u16());
    Ok(())
}

/// Registers this install as a client (RFC 7591): returns its `client_id`.
pub async fn register(register_url: &str, redirect_uri: &str, scope: &str) -> anyhow::Result<String> {
    let res = http()
        .post(register_url)
        .json(&json!({
            "client_name": "RustMail",
            "redirect_uris": [redirect_uri],
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "none",
            "scope": scope,
        }))
        .send()
        .await
        .map_err(|e| e.without_url())?;
    let v = read(res).await?;
    v["client_id"].as_str().map(str::to_string).ok_or_else(|| anyhow::anyhow!("no client_id in the response"))
}
