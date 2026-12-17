//! Automatic setup with Cloudflare (admins only).
//!
//! - `GET/PUT/DELETE /api/admin/cloudflare`: connect with an API token and list its zones.
//! - `PUT /api/admin/cloudflare/oauth`, `POST …/oauth/start`, `GET …/oauth/callback`: "Connect with
//!   Cloudflare" (OAuth with PKCE, see `crate::connect`) instead of pasting a token.
//! - `GET /api/admin/domains/{id}/cloudflare`: the domain's receiving and sending status in Cloudflare.
//! - `POST /api/admin/domains/{id}/cloudflare/receive`: Email Routing + Worker + catch-all rule (or one rule
//!   per address if the domain is below the zone: Cloudflare's catch-all only covers the zone itself).
//! - `POST /api/admin/domains/{id}/cloudflare/send`: Email Service subdomain + DNS (+ relay).
//!
//! Setup steps always return a `steps` list with what was done, so that a failure halfway
//! makes clear what was left changed.

use super::{AdminUser, ApiError, ApiResult, AppState, bad, not_found};
use crate::{
    cloudflare::{self, Client, Connection, DnsRecord, Zone},
    connect, oidc,
    settings::{self, InboundMode, Relay, Security},
};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Redirect, Response},
};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use serde::Deserialize;
use serde_json::{Value, json};

const KEY: &str = "cloudflare";

fn cf_err(e: cloudflare::CfError) -> ApiError {
    ApiError(StatusCode::BAD_GATEWAY, e.message)
}

async fn connection(st: &AppState) -> ApiResult<Option<Connection>> {
    Ok(settings::get::<Connection>(&st.db, KEY).await?)
}

/// The connection with a ready client (the OAuth token is renewed if needed).
pub(super) async fn client(st: &AppState) -> ApiResult<(Connection, Client)> {
    cloudflare::open(&st.db, &st.cfg.cloudflare_api)
        .await
        .map_err(|e| ApiError(StatusCode::BAD_GATEWAY, e.to_string()))?
        .ok_or_else(|| bad("Connect Cloudflare first"))
}

async fn domain_name(st: &AppState, id: &str) -> ApiResult<String> {
    sqlx::query_scalar("SELECT name FROM domains WHERE id = $1")
        .bind(id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| not_found("That domain doesn't exist"))
}

fn zone_json(z: &Zone) -> Value {
    json!({"id": z.id, "name": z.name, "status": z.status, "account": z.account.as_ref().map(|a| json!({"id": a.id, "name": a.name}))})
}

async fn status_json(st: &AppState) -> ApiResult<Value> {
    let oauth = json!({
        "client_id": client_id(st).await?,
        "from_env": env_client_id().is_some(),
        "redirect_uri": redirect_uri(st),
    });
    let Some(c) = connection(st).await? else {
        return Ok(json!({"connected": false, "oauth": oauth}));
    };
    let (zones, error) = match client(st).await {
        Ok((_, cl)) => match cl.zones().await {
            Ok(z) => (z.iter().map(zone_json).collect::<Vec<_>>(), None),
            Err(e) => (vec![], Some(e.message)),
        },
        Err(e) => (vec![], Some(e.1)),
    };
    Ok(json!({
        "connected": true,
        "method": if c.oauth.is_some() { "oauth" } else { "token" },
        "oauth": oauth,
        // An OAuth access token changes every few minutes: showing its end would be meaningless.
        "token_hint": if c.oauth.is_some() { String::new() } else { cloudflare::token_hint(&c.token) },
        "worker_name": c.worker_name,
        "zones": zones,
        "error": error,
    }))
}

pub async fn get_connection(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    Ok(Json(status_json(&st).await?))
}

#[derive(Deserialize)]
pub struct ConnectInput {
    token: String,
    #[serde(default)]
    worker_name: Option<String>,
}

fn valid_worker_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 63
        && n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !n.starts_with('-')
        && !n.ends_with('-')
}

pub async fn connect(State(st): State<AppState>, _a: AdminUser, Json(b): Json<ConnectInput>) -> ApiResult<Json<Value>> {
    let token = b.token.trim().trim_start_matches("Bearer ").trim().to_string();
    if token.len() < 20 || token.contains(char::is_whitespace) {
        return Err(bad("Paste the Cloudflare API token secret (not its ID)"));
    }
    let worker_name = b.worker_name.map(|w| w.trim().to_lowercase()).filter(|w| !w.is_empty());
    let worker_name = match worker_name {
        Some(w) if !valid_worker_name(&w) => {
            return Err(bad("The Worker name only allows lowercase letters, numbers and hyphens (max. 63)"));
        }
        Some(w) => w,
        None => connection(&st).await?.map(|c| c.worker_name).unwrap_or_else(|| cloudflare::DEFAULT_WORKER.into()),
    };
    // Check before saving: a token that can't see any zone is useless.
    let zones = Client::new(&st.cfg.cloudflare_api, &token).zones().await.map_err(cf_err)?;
    if zones.is_empty() {
        return Err(bad("The token works but can't see any zone: under “Zone Resources” choose your domains (or “All zones”)"));
    }
    let old = connection(&st).await?;
    settings::set(&st.db, KEY, &Connection::with_token(token.clone(), worker_name)).await?;
    if let Some(old) = old.filter(|c| c.oauth.is_some()) {
        // Sending went through the OAuth grant: it goes on with the token, over SMTP.
        if sends_with_oauth(&st).await? {
            settings::set(&st.db, settings::RELAY, &relay_for(&Connection::with_token(token, String::new()))).await?;
        }
        revoke(&st, &old).await;
    }
    Ok(Json(status_json(&st).await?))
}

async fn sends_with_oauth(st: &AppState) -> ApiResult<bool> {
    Ok(settings::relay(&st.db).await?.is_some_and(|r| r.username == cloudflare::OAUTH_RELAY_USER))
}

fn relay_for(c: &Connection) -> Relay {
    let oauth = c.oauth.is_some();
    Relay {
        host: cloudflare::SMTP_HOST.into(),
        port: 465,
        username: if oauth { cloudflare::OAUTH_RELAY_USER.into() } else { "api_token".into() },
        password: if oauth { String::new() } else { c.token.clone() },
        security: Security::Tls,
    }
}

/// Takes the permission back in Cloudflare (best effort: it may be expired or revoked already).
async fn revoke(st: &AppState, c: &Connection) {
    let Some(o) = &c.oauth else { return };
    let url = format!("{}/oauth2/revoke", cloudflare::auth_base(&st.cfg.cloudflare_api));
    for t in o.refresh_token.iter().chain([&c.token]) {
        if let Err(e) = connect::revoke(&url, &o.client_id, t).await {
            tracing::warn!(error = %e, "couldn't revoke the Cloudflare authorization");
        }
    }
}

pub async fn disconnect(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    let c = connection(&st).await?;
    // With OAuth, sending depends on the connection: without it that relay could never work.
    if sends_with_oauth(&st).await? {
        settings::remove(&st.db, settings::RELAY).await?;
    }
    settings::remove(&st.db, KEY).await?;
    if let Some(c) = c {
        revoke(&st, &c).await;
    }
    Ok(Json(status_json(&st).await?))
}

// ---------- "Connect with Cloudflare" (OAuth) ----------

const CLIENT_ID_KEY: &str = "cloudflare_oauth_client";
const STATE_COOKIE: &str = "cf_oauth_state";
const OAUTH_PATH: &str = "/api/admin/cloudflare/oauth";
/// Only what the setup uses. Nothing that could create other tokens. `workers-scripts.edit` updates
/// a Worker but can't create it; the one that can (`Admin`) could also delete every Worker in the
/// account, so the Worker is created once by hand, empty.
const SCOPES: &str =
    "zone.read dns.write zone-settings.write email-routing-rule.write workers-scripts.edit email-sending.write offline_access";

fn env_client_id() -> Option<String> {
    crate::envvar::var("RUSTMAIL_CLOUDFLARE_CLIENT_ID").ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

async fn client_id(st: &AppState) -> ApiResult<Option<String>> {
    Ok(match env_client_id() {
        Some(c) => Some(c),
        None => settings::get::<String>(&st.db, CLIENT_ID_KEY).await?,
    })
}

fn redirect_uri(st: &AppState) -> String {
    format!("{}{OAUTH_PATH}/callback", st.cfg.base_url.trim_end_matches('/'))
}

#[derive(Deserialize)]
pub struct OauthClientInput {
    /// Empty = forget it.
    client_id: String,
}

/// Saves the id of the OAuth client the admin created in their Cloudflare account (it isn't a secret).
pub async fn set_oauth_client(State(st): State<AppState>, _a: AdminUser, Json(b): Json<OauthClientInput>) -> ApiResult<Json<Value>> {
    if env_client_id().is_some() {
        return Err(bad("The client ID is set with RUSTMAIL_CLOUDFLARE_CLIENT_ID: change it there"));
    }
    let id = b.client_id.trim();
    if id.is_empty() {
        settings::remove(&st.db, CLIENT_ID_KEY).await?;
    } else if id.len() > 200 || !id.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) {
        return Err(bad("That doesn't look like a client ID"));
    } else {
        settings::set(&st.db, CLIENT_ID_KEY, &id).await?;
    }
    Ok(Json(status_json(&st).await?))
}

#[derive(Deserialize)]
pub struct OauthStartInput {
    /// Page of the web app to go back to.
    #[serde(default)]
    next: Option<String>,
}

pub(super) fn state_cookie(st: &AppState, name: &'static str, path: &'static str, state: String) -> Cookie<'static> {
    Cookie::build((name, state))
        .http_only(true)
        .same_site(SameSite::Lax)
        .secure(st.cfg.secure_cookies)
        .path(path)
        .max_age(time::Duration::seconds(oidc::REQUEST_SECS))
        .build()
}

pub async fn start_oauth(
    State(st): State<AppState>,
    _a: AdminUser,
    jar: CookieJar,
    Json(b): Json<OauthStartInput>,
) -> ApiResult<(CookieJar, Json<Value>)> {
    let id = client_id(&st).await?.ok_or_else(|| bad("Enter the OAuth client ID first"))?;
    let (state, url) = connect::start(
        &st.db,
        &connect::Request {
            service: "cloudflare",
            authorize_url: &format!("{}/oauth2/auth", cloudflare::auth_base(&st.cfg.cloudflare_api)),
            client_id: &id,
            scope: SCOPES,
            redirect_uri: &redirect_uri(&st),
            next: &oidc::safe_next(b.next.as_deref()),
        },
    )
    .await?;
    Ok((jar.add(state_cookie(&st, STATE_COOKIE, OAUTH_PATH, state)), Json(json!({"url": url}))))
}

#[derive(Deserialize, Default)]
pub struct CallbackQuery {
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

/// `path` with one more query parameter.
pub(super) fn with_param(path: &str, key: &str, value: &str) -> String {
    format!("{path}{}{key}={value}", if path.contains('?') { '&' } else { '?' })
}

/// The browser comes back from Cloudflare. A `GET` by protocol: it only acts on an authorization this
/// same browser started (cookie = `state`, single-use), like the single sign-on one.
pub async fn oauth_callback(State(st): State<AppState>, _a: AdminUser, jar: CookieJar, Query(q): Query<CallbackQuery>) -> Response {
    let cookie = jar.get(STATE_COOKIE).map(|c| c.value().to_string());
    let jar = jar.remove(Cookie::build(STATE_COOKIE).path(OAUTH_PATH).build());
    let (next, result) = finish_oauth(&st, cookie, q).await;
    let to = match result {
        Ok(()) => with_param(&next, "cloudflare", "connected"),
        Err(code) => with_param(&next, "cloudflare", code),
    };
    (jar, Redirect::to(&to)).into_response()
}

async fn finish_oauth(st: &AppState, cookie: Option<String>, q: CallbackQuery) -> (String, Result<(), &'static str>) {
    let fallback = "/admin/domains".to_string();
    let state = match (q.state, cookie) {
        (Some(s), Some(c)) if !s.is_empty() && s == c => s,
        _ => return (fallback, Err("expired")),
    };
    let Ok(Some((id, verifier, next))) = connect::take(&st.db, "cloudflare", &state).await else { return (fallback, Err("expired")) };
    if q.error.is_some() {
        return (next, Err("denied"));
    }
    let Some(code) = q.code.filter(|c| !c.is_empty() && c.len() <= 4096) else { return (next, Err("failed")) };
    let r: anyhow::Result<bool> = async {
        let url = format!("{}/oauth2/token", cloudflare::auth_base(&st.cfg.cloudflare_api));
        let t = connect::exchange(&url, &id, &code, &redirect_uri(st), &verifier).await?;
        if Client::new(&st.cfg.cloudflare_api, &t.access_token).zones().await?.is_empty() {
            return Ok(false);
        }
        let old = settings::get::<Connection>(&st.db, KEY).await?;
        let c = Connection {
            token: t.access_token,
            worker_name: old.map(|c| c.worker_name).unwrap_or_else(|| cloudflare::DEFAULT_WORKER.into()),
            oauth: Some(cloudflare::OAuthGrant {
                client_id: id,
                refresh_token: t.refresh_token,
                expires_at: crate::util::now() + t.expires_in,
            }),
            accounts: Default::default(),
        };
        settings::set(&st.db, KEY, &c).await?;
        Ok(true)
    }
    .await;
    match r {
        Ok(true) => (next, Ok(())),
        Ok(false) => (next, Err("no_zones")),
        Err(e) => {
            tracing::warn!(error = %e, "Connect with Cloudflare: the authorization failed");
            (next, Err("failed"))
        }
    }
}

/// Result of a partial check: the value or the error as text, without cutting off the rest.
fn part<T: serde::Serialize>(r: Result<T, cloudflare::CfError>) -> Value {
    match r {
        Ok(v) => json!({"ok": true, "value": v}),
        Err(e) => json!({"ok": false, "error": e.message}),
    }
}

async fn find_zone(cl: &Client, domain: &str) -> ApiResult<Zone> {
    cl.zone_for(domain).await.map_err(cf_err)?.ok_or_else(|| bad(format!("The token can't see any Cloudflare zone containing {domain}")))
}

async fn conflicting_mx(cl: &Client, zone: &str, domain: &str) -> Result<Vec<DnsRecord>, cloudflare::CfError> {
    Ok(cl.dns_records(zone, "MX", domain).await?.into_iter().filter(|r| !cloudflare::is_routing_mx(&r.content)).collect())
}

/// Sending records with a flag for whether they're already published in the zone.
async fn sending_records(cl: &Client, zone: &str, tag: &str) -> Result<Vec<(DnsRecord, bool)>, cloudflare::CfError> {
    let wanted = cl.sending_dns(zone, tag).await?;
    let mut out = Vec::new();
    for r in wanted {
        let existing = cl.dns_records(zone, &r.kind, &r.name).await?;
        let text = |s: &str| s.trim_matches('"').to_ascii_lowercase();
        let want = text(&r.content);
        // An SPF merged with another provider's, or the owner's own DMARC policy, count as published.
        let present = existing.iter().any(|e| {
            let have = text(&e.content);
            e.same(&r)
                || (want.starts_with("v=spf1")
                    && have.starts_with("v=spf1")
                    && cloudflare::includes_of(&want).iter().all(|i| have.contains(i)))
                || (want.starts_with("v=dmarc1") && have.starts_with("v=dmarc1"))
        });
        out.push((r, present));
    }
    Ok(out)
}

const INBOUND_URL_KEY: &str = "cloudflare_inbound_url";

/// The last URL used for the Worker, or the one derived from the server's public URL.
async fn inbound_url_default(st: &AppState) -> ApiResult<String> {
    Ok(match settings::get::<String>(&st.db, INBOUND_URL_KEY).await? {
        Some(u) => u,
        None => format!("{}/api/inbound", st.cfg.base_url.trim_end_matches('/')),
    })
}

pub async fn domain_status(State(st): State<AppState>, _a: AdminUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let domain = domain_name(&st, &id).await?;
    let (c, cl) = client(&st).await?;
    let zone = cl.zone_for(&domain).await.map_err(cf_err)?;
    let Some(zone) = zone else {
        return Ok(Json(json!({"domain": domain, "zone": null, "inbound_url": inbound_url_default(&st).await?})));
    };
    let z = &zone.id;

    let routing = cl.routing(z).await;
    let routing_dns = cl.routing_dns(&zone, &domain).await;
    let below = !zone.name.eq_ignore_ascii_case(&domain);
    let conflicts = conflicting_mx(&cl, z, &domain).await;
    // The zone's catch-all doesn't cover domains below it: there, one rule per address.
    let delivery = if below {
        let wanted = cloudflare::addresses(&st.db, &domain).await?;
        cl.rules(z).await.map(|rules| {
            let to_worker = |a: &String| rules.iter().any(|r| r.address().as_ref() == Some(a) && r.points_to_worker(&c.worker_name));
            let missing: Vec<&String> = wanted.iter().filter(|a| !to_worker(a)).collect();
            (missing.is_empty(), json!({"total": wanted.len(), "missing": missing}))
        })
    } else {
        cl.catch_all(z).await.map(|r| {
            let ok = r.points_to_worker(&c.worker_name);
            (ok, json!(ok))
        })
    };
    let worker = match zone.account.as_ref() {
        Some(a) => cl.worker_exists(&a.id, &c.worker_name).await,
        None => Err(cloudflare::CfError { status: 0, codes: vec![], message: "The zone doesn't report its account".into() }),
    };
    let mode = settings::inbound_mode(&st.db).await?;
    // For a domain below the zone, its own MX records tell whether routing is on.
    let receive_ready = (below || routing.as_ref().is_ok_and(|r| r.enabled))
        && routing_dns.as_ref().is_ok_and(|(_, missing)| missing.is_empty())
        && conflicts.as_ref().is_ok_and(|c| c.is_empty())
        && delivery.as_ref().is_ok_and(|(ok, _)| *ok)
        && worker.as_ref().is_ok_and(|ok| *ok)
        && mode == InboundMode::Cloudflare;

    let subdomain = cl.sending_subdomains(z).await.map(|subs| subs.into_iter().find(|s| s.name.eq_ignore_ascii_case(&domain)));
    let send_records = match &subdomain {
        Ok(Some(s)) => part(
            sending_records(&cl, z, &s.tag)
                .await
                .map(|v| v.into_iter().map(|(r, present)| json!({"record": r, "present": present})).collect::<Vec<_>>()),
        ),
        _ => json!({"ok": true, "value": []}),
    };
    let direct = crate::direct_send::send_mode(&st.db).await? == crate::direct_send::SendMode::Direct;
    let relay = settings::relay(&st.db).await?;
    let relay_is_cf = !direct && relay.as_ref().is_some_and(|r| r.host == cloudflare::SMTP_HOST);
    // What sends today, if it isn't Cloudflare: replacing it is always the admin's decision.
    let other_relay = match relay {
        _ if direct => Some(st.cfg.hostname.clone()),
        Some(r) => Some(r.host),
        None => st.ing.relay_url.as_ref().map(|_| "RUSTMAIL_RELAY_URL".to_string()),
    }
    .filter(|_| !relay_is_cf);
    let send_ready = matches!(&subdomain, Ok(Some(_)))
        && send_records["ok"] == true
        && send_records["value"].as_array().is_some_and(|v| v.iter().all(|r| r["present"] == true))
        && relay_is_cf;

    Ok(Json(json!({
        "domain": domain,
        "zone": zone_json(&zone),
        "worker_name": c.worker_name,
        "inbound_url": inbound_url_default(&st).await?,
        "receive": {
            "ready": receive_ready,
            "routing": part(routing),
            "dns": part(routing_dns.map(|(records, missing)| json!({"records": records, "missing": missing}))),
            "conflicting_mx": part(conflicts),
            "below_zone": below,
            "catch_all_to_worker": if below { Value::Null } else { part(delivery.as_ref().map(|d| d.1.clone()).map_err(Clone::clone)) },
            "address_rules": if below { part(delivery.map(|d| d.1)) } else { Value::Null },
            "worker_deployed": part(worker),
            "inbound_mode": mode,
        },
        "send": {
            "ready": send_ready,
            "subdomain": part(subdomain),
            "records": send_records,
            "relay_is_cloudflare": relay_is_cf,
            "other_relay": other_relay,
        },
    })))
}

/// Publishes a record and notes down what was done.
pub(super) async fn publish_step(cl: &Client, zone: &str, r: &DnsRecord, steps: &mut Steps) -> Result<(), cloudflare::CfError> {
    let label = format!("{} {}", r.kind, r.name);
    match cloudflare::publish(cl, zone, r).await? {
        cloudflare::Published::Already => steps.skip("dns", format!("{label} was already published")),
        cloudflare::Published::Created => steps.ok("dns", format!("Published {label}")),
        cloudflare::Published::Merged(v) => steps.ok("dns", format!("Added to the SPF record of {}: {v}", r.name)),
        cloudflare::Published::Conflict(why) => steps.warn("dns", why),
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct Steps(pub(super) Vec<Value>);

impl Steps {
    pub(super) fn ok(&mut self, step: &str, detail: impl Into<String>) {
        self.0.push(json!({"step": step, "status": "ok", "detail": detail.into()}));
    }
    pub(super) fn skip(&mut self, step: &str, detail: impl Into<String>) {
        self.0.push(json!({"step": step, "status": "skip", "detail": detail.into()}));
    }
    pub(super) fn warn(&mut self, step: &str, detail: impl Into<String>) {
        self.0.push(json!({"step": step, "status": "warn", "detail": detail.into()}));
    }
    pub(super) fn error(&mut self, step: &str, detail: &str) {
        self.0.push(json!({"step": step, "status": "error", "detail": detail}));
    }
    fn fail(mut self, step: &str, e: cloudflare::CfError) -> Json<Value> {
        self.0.push(json!({"step": step, "status": "error", "detail": e.message}));
        Json(json!({"ok": false, "error": e.message, "steps": self.0}))
    }
    fn done(self) -> Json<Value> {
        Json(json!({"ok": true, "steps": self.0}))
    }
}

/// Enables Email Routing on `domain`. If it's below the zone, makes sure the zone's own mail isn't
/// touched: MX records Cloudflare might add to the zone itself are taken back.
async fn enable_routing(cl: &Client, zone: &Zone, domain: &str) -> Result<(), cloudflare::CfError> {
    let z = zone.id.as_str();
    if zone.name.eq_ignore_ascii_case(domain) {
        return cl.enable_routing(z, None).await.map(|_| ());
    }
    let before: Vec<Option<String>> = cl.dns_records(z, "MX", &zone.name).await?.into_iter().map(|r| r.id).collect();
    cl.enable_routing(z, Some(domain)).await?;
    let added: Vec<DnsRecord> = cl
        .dns_records(z, "MX", &zone.name)
        .await?
        .into_iter()
        .filter(|r| cloudflare::is_routing_mx(&r.content) && !before.contains(&r.id))
        .collect();
    if added.is_empty() {
        return Ok(());
    }
    let _ = cl.unlock_routing_dns(z).await;
    for r in &added {
        if let Some(id) = &r.id {
            cl.delete_dns(z, id).await?;
        }
    }
    Err(cloudflare::CfError {
        status: 0,
        codes: vec![],
        message: format!(
            "Cloudflare added its MX records to {} instead of only to {domain}. They've been removed so as not to affect its mail: turn on Email Routing for {domain} in the Cloudflare dashboard and try again",
            zone.name
        ),
    })
}

#[derive(Deserialize)]
pub struct ReceiveInput {
    #[serde(default)]
    inbound_url: Option<String>,
    /// Confirmation to delete another provider's MX records (stops receiving through it).
    #[serde(default)]
    replace_mx: bool,
}

pub async fn setup_receive(
    State(st): State<AppState>,
    _a: AdminUser,
    Path(id): Path<String>,
    Json(b): Json<ReceiveInput>,
) -> ApiResult<Json<Value>> {
    let domain = domain_name(&st, &id).await?;
    let inbound_url = b.inbound_url.map(|u| u.trim().to_string()).filter(|u| !u.is_empty()).unwrap_or(inbound_url_default(&st).await?);
    if !inbound_url.starts_with("https://") || inbound_url.contains(char::is_whitespace) {
        return Err(bad(
            "The Cloudflare Worker needs to reach RustMail over HTTPS: enter the public URL, e.g. https://mail.example.com/api/inbound",
        ));
    }
    let (c, cl) = client(&st).await?;
    let zone = find_zone(&cl, &domain).await?;
    let account = zone.account.clone().ok_or_else(|| bad("Cloudflare didn't report the zone's account"))?;
    let z = zone.id.as_str();

    // Before changing anything: are there MX records from another provider?
    let conflicts = conflicting_mx(&cl, z, &domain).await.map_err(cf_err)?;
    if !conflicts.is_empty() && !b.replace_mx {
        let list = conflicts.iter().map(|r| format!("{} {}", r.priority.unwrap_or(0), r.content)).collect::<Vec<_>>().join(", ");
        return Err(ApiError(
            StatusCode::CONFLICT,
            format!(
                "{domain} already receives mail on another service (MX: {list}). Confirm you want to replace them: that service will stop receiving the domain's mail."
            ),
        ));
    }

    let mut steps = Steps(vec![]);
    let secret = settings::inbound_secret(&st.db).await?;
    if let Err(e) = cl.deploy_worker(&account.id, &c.worker_name, &inbound_url, &secret).await {
        return Ok(steps.fail("worker", e));
    }
    steps.ok("worker", format!("Worker “{}” deployed; delivering to {inbound_url}", c.worker_name));
    settings::set(&st.db, INBOUND_URL_KEY, &inbound_url).await?;

    for r in &conflicts {
        let Some(rid) = r.id.as_deref() else { continue };
        if let Err(e) = cl.delete_dns(z, rid).await {
            return Ok(steps.fail("mx", e));
        }
        steps.ok("mx", format!("Borrado MX {} {}", r.priority.unwrap_or(0), r.content));
    }

    let below = !zone.name.eq_ignore_ascii_case(&domain);
    let enabled = cl.routing(z).await.map(|r| r.enabled).unwrap_or(false)
        || (below && cloudflare::routed_subdomains(&st.db).await?.contains_key(&domain));
    let mx_published = cl.routing_dns(&zone, &domain).await.is_ok_and(|(_, missing)| missing.iter().all(|r| r.kind != "MX"));
    if enabled && mx_published {
        steps.skip("routing", "Email Routing was already active with its records");
    } else if let Err(e) = enable_routing(&cl, &zone, &domain).await {
        return Ok(steps.fail("routing", e));
    } else {
        steps.ok("routing", format!("Email Routing enabled for {domain}; Cloudflare published its MX and SPF records"));
    }
    // If the domain already had an SPF record, Cloudflare leaves its own out: it's added to that one.
    let missing = cl.routing_dns(&zone, &domain).await.map(|(_, m)| m).unwrap_or_default();
    for r in missing.iter().filter(|r| r.kind == "TXT") {
        if let Err(e) = publish_step(&cl, z, r, &mut steps).await {
            return Ok(steps.fail("dns", e));
        }
    }

    if below {
        // The zone's catch-all (and the mail of the zone itself) is left alone.
        let wanted = cloudflare::addresses(&st.db, &domain).await?;
        let r = match cloudflare::sync_rules(&cl, z, &c.worker_name, &domain, &wanted).await {
            Ok(r) => r,
            Err(e) => return Ok(steps.fail("rules", e)),
        };
        cloudflare::mark_routed(&st.db, &domain, &wanted).await?;
        if r.created + r.deleted == 0 {
            steps.skip("rules", "Every address already had its rule to the Worker");
        } else {
            steps.ok("rules", format!("{} addresses of {domain} go to the Worker; new ones are added on their own", wanted.len()));
        }
        if !r.kept.is_empty() {
            steps.warn(
                "rules",
                format!("Not delivered to RustMail, because another rule of yours handles them or they're too long: {}", r.kept.join(", ")),
            );
        }
        steps.warn(
            "rules",
            format!("{domain} is below the zone {}: Cloudflare needs one rule per address (200 at most), so a catch-all mailbox and user+tag addresses don't receive there", zone.name),
        );
    } else {
        match cl.catch_all(z).await {
            Ok(rule) if rule.points_to_worker(&c.worker_name) => {
                steps.skip("catch_all", "The catch-all rule was already sending mail to the Worker");
            }
            _ => {
                if let Err(e) = cl.set_catch_all_worker(z, &c.worker_name).await {
                    return Ok(steps.fail("catch_all", e));
                }
                steps.ok("catch_all", format!("All mail for {domain} goes to the Worker; RustMail rejects mailboxes that don't exist"));
            }
        }
    }

    settings::set(&st.db, settings::INBOUND_MODE, &InboundMode::Cloudflare).await?;
    steps.ok("mode", "Receiving mode: Cloudflare");
    Ok(steps.done())
}

#[derive(Deserialize)]
pub struct SendInput {
    /// Use Cloudflare Email Service (SMTP) as the outgoing server with the same token.
    #[serde(default)]
    set_relay: bool,
}

pub async fn setup_send(
    State(st): State<AppState>,
    _a: AdminUser,
    Path(id): Path<String>,
    Json(b): Json<SendInput>,
) -> ApiResult<Json<Value>> {
    let domain = domain_name(&st, &id).await?;
    let (c, cl) = client(&st).await?;
    let zone = find_zone(&cl, &domain).await?;
    let z = zone.id.as_str();
    let mut steps = Steps(vec![]);

    let existing = match cl.sending_subdomains(z).await {
        Ok(s) => s.into_iter().find(|s| s.name.eq_ignore_ascii_case(&domain)),
        Err(e) => return Ok(steps.fail("subdomain", e)),
    };
    let sub = match existing {
        Some(s) => {
            steps.skip("subdomain", format!("{domain} was already registered for sending"));
            s
        }
        None => match cl.create_sending_subdomain(z, &domain).await {
            Ok(s) => {
                steps.ok("subdomain", format!("{domain} registered in Cloudflare Email Service"));
                s
            }
            Err(e) => return Ok(steps.fail("subdomain", e)),
        },
    };

    let records = match sending_records(&cl, z, &sub.tag).await {
        Ok(r) => r,
        Err(e) => return Ok(steps.fail("dns", e)),
    };
    for (r, _) in records {
        if let Err(e) = publish_step(&cl, z, &r, &mut steps).await {
            return Ok(steps.fail("dns", e));
        }
    }
    if let Some(a) = &zone.account {
        cloudflare::remember_account(&st.db, &domain, &a.id).await?;
    }

    if b.set_relay {
        settings::set(&st.db, settings::RELAY, &relay_for(&c)).await?;
        crate::direct_send::set_send_mode(&st.db, crate::direct_send::SendMode::Relay).await?;
        steps.ok(
            "relay",
            if c.oauth.is_some() {
                "Outgoing server: Cloudflare Email Service (through its API)"
            } else {
                "Outgoing server: Cloudflare Email Service (smtp.mx.cloudflare.net:465)"
            },
        );
    }
    Ok(steps.done())
}
