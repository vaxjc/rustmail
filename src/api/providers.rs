//! One-step setup of sending services for a domain (see `crate::providers`). Admins only.
//!
//! - `GET /api/admin/domains/{id}/sending-setup`: services offered and where the domain's DNS is.
//! - `POST /api/admin/domains/{id}/sending-setup`: registers the domain in the service, publishes its
//!   records (if Cloudflare is connected), asks for verification and, once verified, creates the
//!   sending credential and switches the sending server. While the DNS isn't verified it answers
//!   `pending: true` and changes nothing in RustMail; repeating it carries on.
//! - `POST /api/admin/providers/resend/start` and `GET …/callback`: "Connect with Resend" (OAuth).
//!
//! The key sent in the request isn't stored.

use super::{
    AdminUser, ApiError, ApiResult, AppState, bad,
    cloudflare::{self as cf_api, CallbackQuery, Steps},
    not_found,
};
use crate::{
    cloudflare::{self, DnsRecord},
    connect, direct_send, dns, oidc,
    providers::{self, Account, Kind},
    settings,
};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Redirect, Response},
};
use axum_extra::extract::cookie::{Cookie, CookieJar};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Temporary Resend authorization: "token" in the name → stored encrypted.
const RESEND_TOKEN: &str = providers::RESEND_TOKEN;
const RESEND_CLIENT: &str = "resend_oauth_client";
const STATE_COOKIE: &str = "resend_oauth_state";
const OAUTH_PATH: &str = "/api/admin/providers/resend";

#[derive(Serialize, Deserialize)]
struct ResendClient {
    client_id: String,
    redirect_uri: String,
}

fn redirect_uri(st: &AppState) -> String {
    format!("{}{OAUTH_PATH}/callback", st.cfg.base_url.trim_end_matches('/'))
}

async fn domain_name(st: &AppState, id: &str) -> ApiResult<String> {
    sqlx::query_scalar("SELECT name FROM domains WHERE id = $1")
        .bind(id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| not_found("That domain doesn't exist"))
}

pub async fn domain_setup(State(st): State<AppState>, _a: AdminUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let domain = domain_name(&st, &id).await?;
    let nameservers = dns::nameservers(&domain).await;
    let relay = settings::relay(&st.db).await?;
    let direct = direct_send::send_mode(&st.db).await? == direct_send::SendMode::Direct;
    let list: Vec<Value> = Kind::ALL
        .iter()
        .map(|k| {
            json!({
                "id": k.id(),
                "name": k.name(),
                "regions": k.regions(),
                "per_domain": k.per_domain(),
                // Resend only sends the browser back to an HTTPS address.
                "connect": *k == Kind::Resend && (st.cfg.base_url.starts_with("https://") || providers::resend_base().starts_with("http://")),
                "active": !direct && relay.as_ref().is_some_and(|r| k.owns_host(&r.host)),
            })
        })
        .collect();
    Ok(Json(json!({
        "domain": domain,
        "nameservers": nameservers,
        "dns_at_cloudflare": dns::at_cloudflare(&nameservers),
        "cloudflare_connected": settings::get::<cloudflare::Connection>(&st.db, cloudflare::SETTINGS_KEY).await?.is_some(),
        "resend_connected": settings::get::<providers::ResendGrant>(&st.db, RESEND_TOKEN).await?.is_some_and(|g| g.fresh()),
        "providers": list,
    })))
}

#[derive(Deserialize)]
pub struct SetupInput {
    provider: Kind,
    /// API key (access key ID with SES). Without it, the authorization given with "Connect" is used.
    #[serde(default)]
    key: Option<String>,
    /// Secret access key (SES).
    #[serde(default)]
    secret: Option<String>,
    #[serde(default)]
    region: Option<String>,
}

fn reply(ok: bool, pending: bool, error: Option<String>, steps: Steps, records: Vec<Value>, dns_link: Option<String>) -> Json<Value> {
    Json(json!({"ok": ok, "pending": pending, "error": error, "steps": steps.0, "records": records, "dns_link": dns_link}))
}

pub async fn setup_domain(
    State(st): State<AppState>,
    _a: AdminUser,
    Path(id): Path<String>,
    Json(b): Json<SetupInput>,
) -> ApiResult<Json<Value>> {
    let domain = domain_name(&st, &id).await?;
    let kind = b.provider;
    let name = kind.name();
    let key = b.key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty());
    let with_grant = key.is_none() && kind == Kind::Resend;
    let key = match key {
        Some(k) => k,
        None if with_grant => providers::resend_token(&st.db)
            .await
            .map_err(|e| ApiError(StatusCode::BAD_GATEWAY, e.to_string()))?
            .ok_or_else(|| bad("Connect Resend first or paste an API key"))?,
        None => return Err(bad(format!("Paste the {name} API key"))),
    };
    let acc = Account {
        kind,
        key,
        secret: b.secret.map(|s| s.trim().to_string()).unwrap_or_default(),
        region: b.region.filter(|r| !r.is_empty()).unwrap_or_else(|| kind.regions().first().unwrap_or(&"").to_string()),
    };
    acc.validate().map_err(bad)?;

    let mut steps = Steps::default();
    let d = match acc.ensure_domain(&domain).await {
        Ok(d) => d,
        Err(e) => {
            steps.error("domain", &e.message);
            return Ok(reply(false, false, Some(e.message), steps, vec![], None));
        }
    };
    if d.created {
        steps.ok("domain", format!("{domain} registered in {name}"));
    } else {
        steps.skip("domain", format!("{domain} was already in {name}"));
    }

    // DNS: published through Cloudflare if it's connected and holds the zone; otherwise, shown to be copied.
    let zone = match cloudflare::open(&st.db, &st.cfg.cloudflare_api).await {
        Ok(Some((_, cl))) => match cl.zone_for(&domain).await {
            Ok(z) => z.map(|z| (cl, z)),
            Err(e) => {
                steps.warn("dns", format!("Couldn't look up the domain in Cloudflare: {}", e.message));
                None
            }
        },
        Ok(None) => None,
        Err(e) => {
            steps.warn("dns", e.to_string());
            None
        }
    };
    let published = zone.is_some();
    if let Some((cl, z)) = &zone {
        for r in &d.records {
            if let Err(e) = cf_api::publish_step(cl, &z.id, r, &mut steps).await {
                steps.error("dns", &e.message);
                return Ok(reply(false, false, Some(e.message), steps, records_json(&d.records, false), None));
            }
        }
        // DMARC, only if neither the domain nor its zone has a policy (a subdomain inherits the zone's).
        if let Err(e) = ensure_dmarc(cl, z, &domain, &mut steps).await {
            steps.warn("dns", e.message);
        }
    }
    let records = records_json(&d.records, published);

    let verified = d.verified
        || match acc.verify(&d).await {
            Ok(v) => v,
            Err(e) if matches!(e.status, 400 | 404 | 409 | 422 | 429) => false,
            Err(e) => {
                steps.error("verify", &e.message);
                return Ok(reply(false, false, Some(e.message), steps, records, None));
            }
        };
    if !verified {
        let link = if published { None } else { acc.dns_link(&d).await };
        return Ok(reply(false, true, None, steps, records, link));
    }
    steps.ok("verify", format!("{name} has verified {domain}"));

    let domains: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM domains").fetch_one(&st.db).await?;
    let relay = match acc.credentials(&d, &domain, domains == 1).await {
        Ok(r) => r,
        Err(e) => {
            steps.error("relay", &e.message);
            return Ok(reply(false, false, Some(e.message), steps, records, None));
        }
    };
    settings::set(&st.db, settings::RELAY, &relay).await?;
    direct_send::set_send_mode(&st.db, direct_send::SendMode::Relay).await?;
    steps.ok("relay", format!("Outgoing server: {name} ({}:{})", relay.host, relay.port));
    if with_grant {
        settings::remove(&st.db, RESEND_TOKEN).await?;
    }
    if domains > 1 {
        steps.warn(
            "relay",
            if kind.per_domain() {
                format!("{name} credentials only send for {domain}, and all of RustMail's domains use the same sending server: the others won't be able to send")
            } else {
                format!("All of RustMail's domains now send through {name}: set up the others there too")
            },
        );
    }
    if let Some(w) = acc.account_warning().await {
        steps.warn("account", w);
    }
    Ok(reply(true, false, None, steps, records, None))
}

fn records_json(r: &[DnsRecord], published: bool) -> Vec<Value> {
    r.iter()
        .map(|r| json!({"type": r.kind, "name": r.name, "content": r.content, "priority": r.priority, "published": published}))
        .collect()
}

async fn ensure_dmarc(cl: &cloudflare::Client, z: &cloudflare::Zone, domain: &str, steps: &mut Steps) -> Result<(), cloudflare::CfError> {
    for name in [domain, z.name.as_str()] {
        let there = cl.dns_records(&z.id, "TXT", &format!("_dmarc.{name}")).await?;
        if there.iter().any(|r| r.content.trim_matches('"').to_ascii_lowercase().starts_with("v=dmarc1")) {
            return Ok(());
        }
    }
    let r = DnsRecord {
        id: None,
        kind: "TXT".into(),
        name: format!("_dmarc.{domain}"),
        content: "v=DMARC1; p=none".into(),
        priority: None,
        ttl: None,
    };
    cf_api::publish_step(cl, &z.id, &r, steps).await
}

// ---------- "Connect with Resend" (OAuth) ----------

#[derive(Deserialize)]
pub struct StartInput {
    #[serde(default)]
    next: Option<String>,
}

pub async fn start_resend(
    State(st): State<AppState>,
    _a: AdminUser,
    jar: CookieJar,
    Json(b): Json<StartInput>,
) -> ApiResult<(CookieJar, Json<Value>)> {
    let redirect = redirect_uri(&st);
    let base = providers::resend_base();
    let client = match settings::get::<ResendClient>(&st.db, RESEND_CLIENT).await?.filter(|c| c.redirect_uri == redirect) {
        Some(c) => c,
        None => {
            let client_id =
                connect::register(&format!("{base}/oauth/register"), &redirect, providers::RESEND_SCOPE).await.map_err(|e| {
                    ApiError(StatusCode::BAD_GATEWAY, format!("Resend didn't accept the connection: {e}. You can paste an API key instead"))
                })?;
            let c = ResendClient { client_id, redirect_uri: redirect.clone() };
            settings::set(&st.db, RESEND_CLIENT, &c).await?;
            c
        }
    };
    let (state, url) = connect::start(
        &st.db,
        &connect::Request {
            service: "resend",
            authorize_url: &format!("{base}/oauth/authorize"),
            client_id: &client.client_id,
            scope: providers::RESEND_SCOPE,
            redirect_uri: &redirect,
            next: &oidc::safe_next(b.next.as_deref()),
        },
    )
    .await?;
    Ok((jar.add(cf_api::state_cookie(&st, STATE_COOKIE, OAUTH_PATH, state)), Json(json!({"url": url}))))
}

/// The browser comes back from Resend (same guarantees as Cloudflare's callback).
pub async fn resend_callback(State(st): State<AppState>, _a: AdminUser, jar: CookieJar, Query(q): Query<CallbackQuery>) -> Response {
    let cookie = jar.get(STATE_COOKIE).map(|c| c.value().to_string());
    let jar = jar.remove(Cookie::build(STATE_COOKIE).path(OAUTH_PATH).build());
    let (next, code) = finish_resend(&st, cookie, q).await;
    (jar, Redirect::to(&cf_api::with_param(&next, "resend", code))).into_response()
}

async fn finish_resend(st: &AppState, cookie: Option<String>, q: CallbackQuery) -> (String, &'static str) {
    let fallback = "/admin/domains".to_string();
    let state = match (q.state, cookie) {
        (Some(s), Some(c)) if !s.is_empty() && s == c => s,
        _ => return (fallback, "expired"),
    };
    let Ok(Some((client_id, verifier, next))) = connect::take(&st.db, "resend", &state).await else { return (fallback, "expired") };
    if q.error.is_some() {
        return (next, "denied");
    }
    let Some(code) = q.code.filter(|c| !c.is_empty() && c.len() <= 4096) else { return (next, "failed") };
    let url = format!("{}/oauth/token", providers::resend_base());
    let saved: anyhow::Result<()> = async {
        let t = connect::exchange(&url, &client_id, &code, &redirect_uri(st), &verifier).await?;
        settings::set(&st.db, RESEND_TOKEN, &providers::ResendGrant::new(client_id, t)).await
    }
    .await;
    match saved {
        Ok(()) => (next, "connected"),
        Err(e) => {
            tracing::warn!(error = %e, "Connect with Resend: the authorization failed");
            // A client Resend no longer recognizes would fail forever: the next attempt registers again.
            let _ = settings::remove(&st.db, RESEND_CLIENT).await;
            (next, "failed")
        }
    }
}
