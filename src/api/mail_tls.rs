//! Encryption of incoming mail in Admin (see `crate::mail_tls`).
//!
//! - `GET /api/admin/mail-tls`: MX certificate, ACME, STARTTLS and DANE.
//! - `PUT /api/admin/mail-tls/acme`: ACME settings (enable, email, staging, challenge).
//! - `POST /api/admin/mail-tls/acme/renew`: request the certificate now.
//! - `POST /api/admin/mail-tls/acme/rotate-key`: the next issuance uses the next key (DANE).
//! - `GET /api/admin/mail-tls/reports`: summary of the TLS-RPT reports.
//! - `GET/PUT /api/admin/domains/{id}/mail-tls`: the domain's MTA-STS (off / testing / enforce).
//! - `POST /api/admin/domains/{id}/mail-tls/cloudflare`: publish the records in Cloudflare.
//!
//! Outside `/api` (no session): `/.well-known/mta-sts.txt` (by `Host`) and
//! `/.well-known/acme-challenge/{token}` (HTTP-01).

use super::{AdminUser, ApiError, ApiResult, AppState, bad, not_found};
use crate::{
    cloudflare::{self, Client, Connection, DnsRecord},
    mail_tls::{
        acme::{self, AcmeSettings, ChallengeKind},
        mta_sts::{self, Mode},
        tlsrpt,
    },
    settings::{self, InboundMode},
    util,
};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use serde::Deserialize;
use serde_json::{Value, json};

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/mail-tls", get(overview))
        .route("/admin/mail-tls/acme", put(put_acme))
        .route("/admin/mail-tls/acme/renew", post(renew))
        .route("/admin/mail-tls/acme/rotate-key", post(rotate_key))
        .route("/admin/mail-tls/reports", get(reports))
        .route("/admin/domains/{id}/mail-tls", get(domain_get).put(domain_put))
        .route("/admin/domains/{id}/mail-tls/cloudflare", post(domain_cloudflare))
}

/// Public routes under `/.well-known/`.
pub(crate) fn well_known() -> Router<AppState> {
    Router::new().route("/.well-known/mta-sts.txt", get(mta_sts_policy)).route("/.well-known/acme-challenge/{token}", get(acme_challenge))
}

fn text(status: StatusCode, body: String) -> Response {
    (status, [(header::CONTENT_TYPE, "text/plain; charset=utf-8"), (header::CACHE_CONTROL, "no-store")], body).into_response()
}

/// `https://mta-sts.<domain>/.well-known/mta-sts.txt`: the domain comes from the `Host` header.
/// `X-Forwarded-Host` only counts if the connection comes from a trusted proxy (`RUSTMAIL_TRUSTED_PROXIES`,
/// see `crate::trust::request_host`), and the name has to be `mta-sts.<domain>` for a mail domain
/// registered in RustMail: anything else gets a 404.
async fn mta_sts_policy(State(st): State<AppState>, req: axum::extract::Request) -> Response {
    let peer = req.extensions().get::<axum::extract::ConnectInfo<std::net::SocketAddr>>().map(|c| c.0.ip());
    let Some(host) = crate::trust::request_host(peer, req.headers(), crate::trust::Proxies::from_env()) else {
        return text(StatusCode::NOT_FOUND, "No MTA-STS policy for this domain\n".into());
    };
    match mta_sts::policy_for_host(&st.db, &host, &st.cfg.hostname).await {
        Ok(Some(p)) => text(StatusCode::OK, p.text),
        Ok(None) => text(StatusCode::NOT_FOUND, "No MTA-STS policy for this domain\n".into()),
        Err(e) => {
            tracing::error!(error = %e, "MTA-STS: error serving the policy");
            text(StatusCode::INTERNAL_SERVER_ERROR, "Internal error\n".into())
        }
    }
}

async fn acme_challenge(State(st): State<AppState>, Path(token): Path<String>) -> Response {
    match st.mail_tls.challenge(&token) {
        Some(k) => text(StatusCode::OK, k),
        None => text(StatusCode::NOT_FOUND, "Unknown challenge\n".into()),
    }
}

// ---------- Certificate, ACME and DANE ----------

fn web_host(st: &AppState) -> String {
    reqwest::Url::parse(&st.cfg.base_url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_else(|| st.cfg.hostname.clone())
}

async fn cloudflare_connection(st: &AppState) -> ApiResult<Option<Connection>> {
    Ok(settings::get::<Connection>(&st.db, cloudflare::SETTINGS_KEY).await?)
}

/// TLSA for the current key and the next one (if the certificate is managed by ACME).
fn tlsa_records(st: &AppState) -> Vec<String> {
    let hub = &st.mail_tls;
    let mut out = Vec::new();
    if let Some(info) = hub.info() {
        out.push(info.tlsa());
        if info.source == crate::mail_tls::cert::Source::Acme {
            match acme::next_key_tlsa(hub) {
                Ok(n) if n != info.tlsa() => out.push(n),
                Ok(_) => {}
                Err(e) => tracing::warn!(error = %e, "couldn't prepare the next key"),
            }
        }
    }
    out
}

async fn overview_json(st: &AppState) -> ApiResult<Value> {
    let hub = &st.mail_tls;
    let opts = hub.options();
    let acme_settings = acme::load_settings(&st.db, &opts.acme_defaults).await?;
    let now = util::now();
    let cert = hub.info().map(|c| {
        json!({
            "source": c.source,
            "subject": c.subject,
            "names": c.names,
            "issuer": c.issuer,
            "not_before": c.not_before,
            "not_after": c.not_after,
            "days_left": (c.not_after - now).div_euclid(86400),
            "covers_hostname": c.covers(hub.hostname()),
            "self_signed": c.self_signed,
            "staging": c.staging,
            "trusted_problem": c.publicly_trusted_for(hub.hostname(), now).err(),
        })
    });
    let status = hub.status();
    let tlsa = tlsa_records(st);
    Ok(json!({
        "hostname": hub.hostname(),
        "starttls": hub.available(),
        "implicit_tls_addr": opts.smtps_addr.map(|a| a.to_string()),
        "smtp_addr": st.cfg.smtp_addr,
        "files": opts.uses_files().then(|| json!({
            "cert": opts.cert_path.as_ref().map(|p| p.display().to_string()),
            "key": opts.key_path.as_ref().map(|p| p.display().to_string()),
            "error": hub.file_error(),
            "reload_secs": opts.reload_every.as_secs(),
        })),
        "cert": cert,
        "acme": {
            "settings": acme_settings,
            "directory": acme_settings.directory(),
            "available": !opts.uses_files(),
            "name_problem": acme::public_name_problem(hub.hostname()),
            "status": status,
            "rotation_pending": acme::rotation_pending(&st.db).await?,
            "renew_before_days": acme::RENEW_BEFORE_SECS / 86400,
        },
        "dane": {
            "name": format!("_25._tcp.{}", hub.hostname()),
            "current": tlsa.first(),
            "next": tlsa.get(1),
        },
        "cloudflare_connected": cloudflare_connection(st).await?.is_some(),
        "inbound_mode": settings::inbound_mode(&st.db).await?,
    }))
}

async fn overview(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    Ok(Json(overview_json(&st).await?))
}

/// Partial update: whatever isn't sent is kept (`email: ""` removes the contact).
#[derive(Deserialize)]
struct AcmeInput {
    enabled: Option<bool>,
    email: Option<String>,
    staging: Option<bool>,
    challenge: Option<ChallengeKind>,
}

async fn put_acme(State(st): State<AppState>, _a: AdminUser, Json(b): Json<AcmeInput>) -> ApiResult<Json<Value>> {
    let old = acme::load_settings(&st.db, &st.mail_tls.options().acme_defaults).await?;
    let email = b.email.map(|e| e.trim().to_lowercase()).unwrap_or_else(|| old.email.clone());
    if !email.is_empty() && !util::valid_address(&email) {
        return Err(bad("Enter a valid contact email or leave it empty"));
    }
    let enabled = b.enabled.unwrap_or(old.enabled);
    if enabled && b.enabled.is_some() && st.mail_tls.options().uses_files() {
        return Err(bad("There's a certificate configured from files (RUSTMAIL_TLS_CERT): remove it to use ACME"));
    }
    let s = AcmeSettings {
        enabled,
        email,
        staging: b.staging.unwrap_or(old.staging),
        challenge: b.challenge.unwrap_or(old.challenge),
        directory_url: old.directory_url.clone(),
    };
    acme::save_settings(&st.db, &s).await?;
    // A directory or method change deserves a new attempt without waiting for the retry.
    if s != old {
        st.mail_tls.update_status(|x| x.failures = 0);
    }
    st.mail_tls.wake();
    Ok(Json(overview_json(&st).await?))
}

async fn renew(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    let s = acme::load_settings(&st.db, &st.mail_tls.options().acme_defaults).await?;
    if !s.enabled {
        return Err(bad("Turn on the automatic certificate first"));
    }
    if st.mail_tls.status().running {
        return Err(ApiError(StatusCode::CONFLICT, "There's already a request in progress".into()));
    }
    st.mail_tls.update_status(|x| x.force = true);
    st.mail_tls.wake();
    Ok(Json(overview_json(&st).await?))
}

async fn rotate_key(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    let s = acme::load_settings(&st.db, &st.mail_tls.options().acme_defaults).await?;
    if !s.enabled || st.mail_tls.info().is_none_or(|c| c.source != crate::mail_tls::cert::Source::Acme) {
        // Precondition: the server's state doesn't allow it (it isn't an error in the data sent).
        return Err(ApiError(
            StatusCode::CONFLICT,
            "Key rotation is only available with the automatic certificate (ACME) turned on and in use".into(),
        ));
    }
    acme::next_key_tlsa(&st.mail_tls)?;
    acme::request_rotation(&st.db).await?;
    st.mail_tls.update_status(|x| x.force = true);
    st.mail_tls.wake();
    Ok(Json(overview_json(&st).await?))
}

async fn reports(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    let since = util::now() - 30 * 86400;
    let (orgs, recent) = tlsrpt::summary(&st.db, since).await?;
    Ok(Json(json!({"since": since, "orgs": orgs, "recent": recent})))
}

// ---------- Per-domain MTA-STS ----------

async fn domain_name(st: &AppState, id: &str) -> ApiResult<String> {
    sqlx::query_scalar("SELECT name FROM domains WHERE id = $1")
        .bind(id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| not_found("That domain doesn't exist"))
}

/// Why it can't be enforced right now, or `None` if it can.
async fn enforce_problem(st: &AppState) -> ApiResult<Option<String>> {
    if settings::inbound_mode(&st.db).await? == InboundMode::Cloudflare {
        // Cloudflare's MX servers have valid public certificates.
        return Ok(None);
    }
    let host = st.mail_tls.hostname().to_string();
    Ok(match st.mail_tls.info() {
        None => Some(format!("{host} doesn't have a certificate yet: set one up in Admin → Encryption")),
        Some(c) => c.publicly_trusted_for(&host, util::now()).err().map(|e| format!("TLS can't be enforced: {e}")),
    })
}

/// What the domain page needs for MTA-STS, TLS-RPT and DANE.
pub(crate) async fn tls_expect(
    st: &AppState,
    domain_id: &str,
    domain: &str,
) -> ApiResult<(crate::dns::TlsExpect, mta_sts::DomainPolicy, Option<mta_sts::Served>)> {
    let policy = mta_sts::get(&st.db, domain_id).await?;
    let mode = settings::inbound_mode(&st.db).await?;
    let served = mta_sts::served(&policy, &mta_sts::mx_patterns(mode, &st.cfg.hostname), util::now());
    let own_mx = mode == InboundMode::Smtp;
    let expect = crate::dns::TlsExpect {
        mta_sts: served.as_ref().map(|s| (s.text.clone(), s.id.clone())),
        web_host: web_host(st),
        tlsrpt: tlsrpt::txt_record(domain),
        mx_host: own_mx.then(|| st.cfg.hostname.clone()),
        tlsa: if own_mx { tlsa_records(st) } else { vec![] },
    };
    Ok((expect, policy, served))
}

async fn domain_json(st: &AppState, id: &str) -> ApiResult<Value> {
    let domain = domain_name(st, id).await?;
    let (expect, policy, served) = tls_expect(st, id, &domain).await?;
    let mut records = vec![];
    if let Some(s) = &served {
        records.push(json!({"kind": "CNAME", "host": format!("mta-sts.{domain}"), "value": expect.web_host}));
        records.push(json!({"kind": "TXT", "host": format!("_mta-sts.{domain}"), "value": mta_sts::txt_record(&s.id)}));
    }
    records.push(json!({"kind": "TXT", "host": format!("_smtp._tls.{domain}"), "value": expect.tlsrpt}));
    Ok(json!({
        "domain": domain,
        "mode": policy.mode,
        "max_age": policy.max_age,
        "served": served,
        "policy_url": format!("https://mta-sts.{domain}/.well-known/mta-sts.txt"),
        "records": records,
        "tlsa": expect.mx_host.as_ref().map(|mx| json!({"name": format!("_25._tcp.{mx}"), "values": expect.tlsa})),
        "enforce_problem": enforce_problem(st).await?,
        "tlsrpt_address": tlsrpt::address(&domain),
        "cloudflare_connected": cloudflare_connection(st).await?.is_some(),
        "inbound_mode": settings::inbound_mode(&st.db).await?,
    }))
}

async fn domain_get(State(st): State<AppState>, _a: AdminUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    Ok(Json(domain_json(&st, &id).await?))
}

/// Partial update: without `mode` the current one is kept; without `max_age` the current one is kept if the mode doesn't
/// change, and if it changes the new mode's default value is used.
#[derive(Deserialize)]
struct DomainInput {
    mode: Option<String>,
    max_age: Option<i64>,
}

async fn domain_put(
    State(st): State<AppState>,
    _a: AdminUser,
    Path(id): Path<String>,
    Json(b): Json<DomainInput>,
) -> ApiResult<Json<Value>> {
    domain_name(&st, &id).await?;
    let cur = mta_sts::get(&st.db, &id).await?;
    let mode = match b.mode.as_deref() {
        Some(m) => Mode::parse(m).ok_or_else(|| bad("Invalid mode: off, testing or enforce"))?,
        None => cur.mode,
    };
    let max_age = b.max_age.unwrap_or_else(|| if mode == cur.mode { cur.max_age } else { mode.default_max_age() });
    if !(mta_sts::MIN_MAX_AGE..=mta_sts::MAX_MAX_AGE).contains(&max_age) {
        return Err(bad("max_age must be between 1 hour and 1 year (in seconds)"));
    }
    if mode == Mode::Enforce {
        if let Some(problem) = enforce_problem(&st).await? {
            return Err(ApiError(StatusCode::CONFLICT, problem));
        }
    }
    mta_sts::set(&st.db, &id, mode, max_age).await?;
    Ok(Json(domain_json(&st, &id).await?))
}

struct Steps(Vec<Value>);

impl Steps {
    fn push(&mut self, status: &str, step: &str, detail: impl Into<String>) {
        self.0.push(json!({"step": step, "status": status, "detail": detail.into()}));
    }
}

/// Creates or updates a single TXT with this prefix (`v=STSv1`, `v=TLSRPTv1`) on `name`.
async fn upsert_txt(
    cl: &Client,
    zone: &str,
    name: &str,
    prefix: &str,
    value: &str,
    steps: &mut Steps,
    step: &str,
) -> Result<(), cloudflare::CfError> {
    let existing: Vec<DnsRecord> = cl
        .dns_records(zone, "TXT", name)
        .await?
        .into_iter()
        .filter(|r| r.content.trim_matches('"').to_ascii_lowercase().starts_with(&prefix.to_ascii_lowercase()))
        .collect();
    let want = DnsRecord { id: None, kind: "TXT".into(), name: name.into(), content: value.into(), priority: None, ttl: None };
    match existing.first() {
        Some(r) if r.same(&want) => steps.push("skip", step, format!("TXT {name} was already published")),
        Some(r) => {
            let rid = r.id.clone().unwrap_or_default();
            cl.update_dns(zone, &rid, &want).await?;
            steps.push("ok", step, format!("TXT {name} updated: {value}"));
        }
        None => {
            cl.create_dns(zone, &want).await?;
            steps.push("ok", step, format!("Publicado TXT {name}: {value}"));
        }
    }
    Ok(())
}

async fn domain_cloudflare(State(st): State<AppState>, _a: AdminUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let domain = domain_name(&st, &id).await?;
    let conn = cloudflare_connection(&st).await?.ok_or_else(|| bad("Connect Cloudflare with an API token first"))?;
    let cl = Client::new(&st.cfg.cloudflare_api, &conn.token);
    let zone = cl
        .zone_for(&domain)
        .await
        .map_err(|e| ApiError(StatusCode::BAD_GATEWAY, e.message))?
        .ok_or_else(|| bad(format!("The token can't see any Cloudflare zone containing {domain}")))?;
    let z = zone.id.as_str();
    let (expect, _, served) = tls_expect(&st, &id, &domain).await?;
    let mut steps = Steps(vec![]);

    let result: Result<(), cloudflare::CfError> = async {
        if let Some(s) = &served {
            // mta-sts.<domain>: through Cloudflare's proxy, which provides the HTTPS certificate for that name.
            let name = format!("mta-sts.{domain}");
            let existing = cl.dns_records(z, "CNAME", &name).await?;
            let a = cl.dns_records(z, "A", &name).await?;
            if !existing.is_empty() || !a.is_empty() {
                steps.push("skip", "mta-sts-host", format!("{name} already exists in the zone (left untouched)"));
            } else {
                let rec = DnsRecord { id: None, kind: "CNAME".into(), name: name.clone(), content: expect.web_host.clone(), priority: None, ttl: None };
                cl.create_dns_proxied(z, &rec, true).await?;
                steps.push("ok", "mta-sts-host", format!("Published CNAME {name} → {} (proxied by Cloudflare)", expect.web_host));
                steps.push(
                    "warn",
                    "mta-sts-host",
                    format!("Make sure your proxy or tunnel forwards {name} to RustMail (in Cloudflare Tunnel, add that name to the configuration)"),
                );
            }
            upsert_txt(&cl, z, &format!("_mta-sts.{domain}"), "v=STSv1", &mta_sts::txt_record(&s.id), &mut steps, "mta-sts").await?;
        } else {
            steps.push("skip", "mta-sts", "MTA-STS is off: no policy is published");
        }
        upsert_txt(&cl, z, &format!("_smtp._tls.{domain}"), "v=TLSRPTv1", &expect.tlsrpt, &mut steps, "tlsrpt").await?;

        // DANE: only if the MX's zone has DNSSEC active in Cloudflare.
        if let (Some(mx), false) = (&expect.mx_host, expect.tlsa.is_empty()) {
            match cl.zone_for(mx).await? {
                Some(mz) if cl.dnssec_active(&mz.id).await.unwrap_or(false) => {
                    let name = format!("_25._tcp.{mx}");
                    for v in &expect.tlsa {
                        let hash = v.split_whitespace().last().unwrap_or_default();
                        match cl.create_tlsa(&mz.id, &name, 3, 1, 1, hash).await {
                            Ok(_) => steps.push("ok", "dane", format!("Publicado TLSA {name} {v}")),
                            // 81058: the identical record already exists.
                            Err(e) if e.codes.contains(&81058) || e.message.contains("already exists") => {
                                steps.push("skip", "dane", format!("TLSA {v} was already published"))
                            }
                            Err(e) => return Err(e),
                        }
                    }
                }
                _ => steps.push("skip", "dane", "DNSSEC isn't active in the MX's zone: DANE isn't published"),
            }
        }
        Ok(())
    }
    .await;
    Ok(Json(match result {
        Ok(()) => json!({"ok": true, "steps": steps.0}),
        Err(e) => {
            steps.push("error", "cloudflare", e.message.clone());
            json!({"ok": false, "error": e.message, "steps": steps.0})
        }
    }))
}
