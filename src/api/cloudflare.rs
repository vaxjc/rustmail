//! Automatic setup with Cloudflare (admins only).
//!
//! - `GET/PUT/DELETE /api/admin/cloudflare`: connect with an API token and list its zones.
//! - `GET /api/admin/domains/{id}/cloudflare`: the domain's receiving and sending status in Cloudflare.
//! - `POST /api/admin/domains/{id}/cloudflare/receive`: Email Routing + Worker + catch-all rule.
//! - `POST /api/admin/domains/{id}/cloudflare/send`: Email Service subdomain + DNS (+ relay).
//!
//! Setup steps always return a `steps` list with what was done, so that a failure halfway
//! makes clear what was left changed.

use super::{AdminUser, ApiError, ApiResult, AppState, bad, not_found};
use crate::{
    cloudflare::{self, Client, Connection, DnsRecord, Zone},
    settings::{self, InboundMode, Relay, Security},
};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::Deserialize;
use serde_json::{Value, json};

const KEY: &str = "cloudflare";

fn cf_err(e: cloudflare::CfError) -> ApiError {
    ApiError(StatusCode::BAD_GATEWAY, e.message)
}

async fn connection(st: &AppState) -> ApiResult<Option<Connection>> {
    Ok(settings::get::<Connection>(&st.db, KEY).await?)
}

async fn client(st: &AppState) -> ApiResult<(Connection, Client)> {
    let c = connection(st).await?.ok_or_else(|| bad("Connect Cloudflare with an API token first"))?;
    let cl = Client::new(&st.cfg.cloudflare_api, &c.token);
    Ok((c, cl))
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
    let Some(c) = connection(st).await? else {
        return Ok(json!({"connected": false}));
    };
    let cl = Client::new(&st.cfg.cloudflare_api, &c.token);
    let (zones, error) = match cl.zones().await {
        Ok(z) => (z.iter().map(zone_json).collect::<Vec<_>>(), None),
        Err(e) => (vec![], Some(e.message)),
    };
    Ok(json!({
        "connected": true,
        "token_hint": cloudflare::token_hint(&c.token),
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
    settings::set(&st.db, KEY, &Connection { token, worker_name }).await?;
    Ok(Json(status_json(&st).await?))
}

pub async fn disconnect(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    settings::remove(&st.db, KEY).await?;
    Ok(Json(json!({"connected": false})))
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
        let present = existing.iter().any(|e| e.same(&r));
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
    let routing_dns = cl.routing_dns(z).await;
    let conflicts = conflicting_mx(&cl, z, &domain).await;
    let catch_all = cl.catch_all(z).await.map(|r| r.points_to_worker(&c.worker_name));
    let worker = match zone.account.as_ref() {
        Some(a) => cl.worker_exists(&a.id, &c.worker_name).await,
        None => Err(cloudflare::CfError { status: 0, codes: vec![], message: "The zone doesn't report its account".into() }),
    };
    let mode = settings::inbound_mode(&st.db).await?;
    let receive_ready = routing.as_ref().is_ok_and(|r| r.enabled)
        && routing_dns.as_ref().is_ok_and(|(_, missing)| missing.is_empty())
        && conflicts.as_ref().is_ok_and(|c| c.is_empty())
        && catch_all.as_ref().is_ok_and(|ok| *ok)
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
    let relay_is_cf = settings::relay(&st.db).await?.is_some_and(|r| r.host == cloudflare::SMTP_HOST);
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
            "catch_all_to_worker": part(catch_all),
            "worker_deployed": part(worker),
            "inbound_mode": mode,
        },
        "send": {
            "ready": send_ready,
            "subdomain": part(subdomain),
            "records": send_records,
            "relay_is_cloudflare": relay_is_cf,
        },
    })))
}

struct Steps(Vec<Value>);

impl Steps {
    fn ok(&mut self, step: &str, detail: impl Into<String>) {
        self.0.push(json!({"step": step, "status": "ok", "detail": detail.into()}));
    }
    fn skip(&mut self, step: &str, detail: impl Into<String>) {
        self.0.push(json!({"step": step, "status": "skip", "detail": detail.into()}));
    }
    fn warn(&mut self, step: &str, detail: impl Into<String>) {
        self.0.push(json!({"step": step, "status": "warn", "detail": detail.into()}));
    }
    fn fail(mut self, step: &str, e: cloudflare::CfError) -> Json<Value> {
        self.0.push(json!({"step": step, "status": "error", "detail": e.message}));
        Json(json!({"ok": false, "error": e.message, "steps": self.0}))
    }
    fn done(self) -> Json<Value> {
        Json(json!({"ok": true, "steps": self.0}))
    }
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

    let enabled = cl.routing(z).await.map(|r| r.enabled).unwrap_or(false);
    let missing = cl.routing_dns(z).await.map(|(_, m)| m.len()).unwrap_or(1);
    if enabled && missing == 0 {
        steps.skip("routing", "Email Routing was already active with its records");
    } else {
        if let Err(e) = cl.enable_routing(z, &zone.name).await {
            return Ok(steps.fail("routing", e));
        }
        steps.ok("routing", "Email Routing enabled; Cloudflare published its MX and SPF records");
    }

    match cl.catch_all(z).await {
        Ok(rule) if rule.points_to_worker(&c.worker_name) => {
            steps.skip("catch_all", "The catch-all rule was already sending mail to the Worker");
        }
        _ => {
            if let Err(e) = cl.set_catch_all_worker(z, &c.worker_name).await {
                return Ok(steps.fail("catch_all", e));
            }
            steps.ok("catch_all", format!("All mail for {} goes to the Worker; RustMail rejects mailboxes that don't exist", zone.name));
        }
    }
    if zone.name != domain {
        steps.warn("catch_all", format!("The catch-all rule for zone {} also covers other subdomains", zone.name));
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
    for (r, present) in records {
        let label = format!("{} {}", r.kind, r.name);
        if present {
            steps.skip("dns", format!("{label} was already published"));
            continue;
        }
        // Two SPF records on the same name invalidate both: the second isn't created, a warning is shown.
        if r.kind.eq_ignore_ascii_case("TXT") && r.content.trim_matches('"').starts_with("v=spf1") {
            let txt = match cl.dns_records(z, "TXT", &r.name).await {
                Ok(t) => t,
                Err(e) => return Ok(steps.fail("dns", e)),
            };
            if let Some(spf) = txt.iter().find(|t| t.content.trim_matches('"').starts_with("v=spf1")) {
                steps.warn(
                    "dns",
                    format!(
                        "{} already has an SPF record ({}); add what Cloudflare asks for by hand: {}",
                        r.name,
                        spf.content.trim_matches('"'),
                        r.content.trim_matches('"')
                    ),
                );
                continue;
            }
        }
        if let Err(e) = cl.create_dns(z, &r).await {
            return Ok(steps.fail("dns", e));
        }
        steps.ok("dns", format!("Publicado {label}"));
    }

    if b.set_relay {
        let relay = Relay {
            host: cloudflare::SMTP_HOST.into(),
            port: 465,
            username: "api_token".into(),
            password: c.token.clone(),
            security: Security::Tls,
        };
        settings::set(&st.db, settings::RELAY, &relay).await?;
        steps.ok("relay", "Outgoing server: Cloudflare Email Service (smtp.mx.cloudflare.net:465)");
    }
    Ok(steps.done())
}
