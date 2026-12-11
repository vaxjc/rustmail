//! Cifrado del correo entrante en Administración (ver `crate::mail_tls`).
//!
//! - `GET /api/admin/mail-tls`: certificado del MX, ACME, STARTTLS y DANE.
//! - `PUT /api/admin/mail-tls/acme`: ajustes de ACME (activar, correo, staging, desafío).
//! - `POST /api/admin/mail-tls/acme/renew`: pedir el certificado ya.
//! - `POST /api/admin/mail-tls/acme/rotate-key`: la próxima emisión usa la clave siguiente (DANE).
//! - `GET /api/admin/mail-tls/reports`: resumen de los informes TLS-RPT.
//! - `GET/PUT /api/admin/domains/{id}/mail-tls`: MTA-STS del dominio (off / testing / enforce).
//! - `POST /api/admin/domains/{id}/mail-tls/cloudflare`: publicar los registros en Cloudflare.
//!
//! Fuera de `/api` (sin sesión): `/.well-known/mta-sts.txt` (por `Host`) y
//! `/.well-known/acme-challenge/{token}` (HTTP-01).

use super::{bad, not_found, AdminUser, ApiError, ApiResult, AppState};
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
    extract::{Path, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};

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

/// Rutas públicas bajo `/.well-known/`.
pub(crate) fn well_known() -> Router<AppState> {
    Router::new()
        .route("/.well-known/mta-sts.txt", get(mta_sts_policy))
        .route("/.well-known/acme-challenge/{token}", get(acme_challenge))
}

fn text(status: StatusCode, body: String) -> Response {
    (status, [(header::CONTENT_TYPE, "text/plain; charset=utf-8"), (header::CACHE_CONTROL, "no-store")], body).into_response()
}

/// `https://mta-sts.<dominio>/.well-known/mta-sts.txt`: el dominio sale de la cabecera `Host`.
/// `X-Forwarded-Host` solo cuenta si la conexión viene de un proxy de confianza (`RUSTMAIL_TRUSTED_PROXIES`,
/// ver `crate::trust::request_host`), y el nombre tiene que ser `mta-sts.<dominio>` de un dominio de
/// correo dado de alta en RustMail: cualquier otro recibe 404.
async fn mta_sts_policy(State(st): State<AppState>, req: axum::extract::Request) -> Response {
    let peer = req.extensions().get::<axum::extract::ConnectInfo<std::net::SocketAddr>>().map(|c| c.0.ip());
    let Some(host) = crate::trust::request_host(peer, req.headers(), crate::trust::Proxies::from_env()) else {
        return text(StatusCode::NOT_FOUND, "No hay política MTA-STS para este dominio\n".into());
    };
    match mta_sts::policy_for_host(&st.db, &host, &st.cfg.hostname).await {
        Ok(Some(p)) => text(StatusCode::OK, p.text),
        Ok(None) => text(StatusCode::NOT_FOUND, "No hay política MTA-STS para este dominio\n".into()),
        Err(e) => {
            tracing::error!(error = %e, "MTA-STS: error al servir la política");
            text(StatusCode::INTERNAL_SERVER_ERROR, "Error interno\n".into())
        }
    }
}

async fn acme_challenge(State(st): State<AppState>, Path(token): Path<String>) -> Response {
    match st.mail_tls.challenge(&token) {
        Some(k) => text(StatusCode::OK, k),
        None => text(StatusCode::NOT_FOUND, "Desafío desconocido\n".into()),
    }
}

// ---------- Certificado, ACME y DANE ----------

fn web_host(st: &AppState) -> String {
    reqwest::Url::parse(&st.cfg.base_url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_else(|| st.cfg.hostname.clone())
}

async fn cloudflare_connection(st: &AppState) -> ApiResult<Option<Connection>> {
    Ok(settings::get::<Connection>(&st.db, cloudflare::SETTINGS_KEY).await?)
}

/// TLSA de la clave actual y de la siguiente (si el certificado lo gestiona ACME).
fn tlsa_records(st: &AppState) -> Vec<String> {
    let hub = &st.mail_tls;
    let mut out = Vec::new();
    if let Some(info) = hub.info() {
        out.push(info.tlsa());
        if info.source == crate::mail_tls::cert::Source::Acme {
            match acme::next_key_tlsa(hub) {
                Ok(n) if n != info.tlsa() => out.push(n),
                Ok(_) => {}
                Err(e) => tracing::warn!(error = %e, "no se pudo preparar la clave siguiente"),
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

/// Cambio parcial: lo que no se envía se conserva (`email: ""` quita el contacto).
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
        return Err(bad("Escribe un correo de contacto válido o déjalo vacío"));
    }
    let enabled = b.enabled.unwrap_or(old.enabled);
    if enabled && b.enabled.is_some() && st.mail_tls.options().uses_files() {
        return Err(bad("Hay un certificado configurado por archivos (RUSTMAIL_TLS_CERT): quítalo para usar ACME"));
    }
    let s = AcmeSettings {
        enabled,
        email,
        staging: b.staging.unwrap_or(old.staging),
        challenge: b.challenge.unwrap_or(old.challenge),
        directory_url: old.directory_url.clone(),
    };
    acme::save_settings(&st.db, &s).await?;
    // Un cambio de directorio o de método merece un intento nuevo sin esperar al reintento.
    if s != old {
        st.mail_tls.update_status(|x| x.failures = 0);
    }
    st.mail_tls.wake();
    Ok(Json(overview_json(&st).await?))
}

async fn renew(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    let s = acme::load_settings(&st.db, &st.mail_tls.options().acme_defaults).await?;
    if !s.enabled {
        return Err(bad("Activa primero el certificado automático"));
    }
    if st.mail_tls.status().running {
        return Err(ApiError(StatusCode::CONFLICT, "Ya hay una solicitud en curso".into()));
    }
    st.mail_tls.update_status(|x| x.force = true);
    st.mail_tls.wake();
    Ok(Json(overview_json(&st).await?))
}

async fn rotate_key(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    let s = acme::load_settings(&st.db, &st.mail_tls.options().acme_defaults).await?;
    if !s.enabled || st.mail_tls.info().is_none_or(|c| c.source != crate::mail_tls::cert::Source::Acme) {
        // Precondición: el estado del servidor no lo permite (no es un error en los datos enviados).
        return Err(ApiError(StatusCode::CONFLICT, "La rotación de clave solo está disponible con el certificado automático (ACME) activado y en uso".into()));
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

// ---------- MTA-STS por dominio ----------

async fn domain_name(st: &AppState, id: &str) -> ApiResult<String> {
    sqlx::query_scalar("SELECT name FROM domains WHERE id = ?")
        .bind(id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| not_found("Ese dominio no existe"))
}

/// Por qué no se puede exigir (enforce) ahora mismo, o `None` si se puede.
async fn enforce_problem(st: &AppState) -> ApiResult<Option<String>> {
    if settings::inbound_mode(&st.db).await? == InboundMode::Cloudflare {
        // Los MX de Cloudflare tienen certificados públicos válidos.
        return Ok(None);
    }
    let host = st.mail_tls.hostname().to_string();
    Ok(match st.mail_tls.info() {
        None => Some(format!("{host} aún no tiene certificado: configura uno en Administración → Cifrado")),
        Some(c) => c.publicly_trusted_for(&host, util::now()).err().map(|e| format!("No se puede exigir TLS: {e}")),
    })
}

/// Lo que la página del dominio necesita para MTA-STS, TLS-RPT y DANE.
pub(crate) async fn tls_expect(st: &AppState, domain_id: &str, domain: &str) -> ApiResult<(crate::dns::TlsExpect, mta_sts::DomainPolicy, Option<mta_sts::Served>)> {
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

/// Cambio parcial: sin `mode` se conserva el actual; sin `max_age` se conserva el actual si el modo no
/// cambia, y si cambia se usa el valor por defecto del modo nuevo.
#[derive(Deserialize)]
struct DomainInput {
    mode: Option<String>,
    max_age: Option<i64>,
}

async fn domain_put(State(st): State<AppState>, _a: AdminUser, Path(id): Path<String>, Json(b): Json<DomainInput>) -> ApiResult<Json<Value>> {
    domain_name(&st, &id).await?;
    let cur = mta_sts::get(&st.db, &id).await?;
    let mode = match b.mode.as_deref() {
        Some(m) => Mode::parse(m).ok_or_else(|| bad("Modo inválido: off, testing o enforce"))?,
        None => cur.mode,
    };
    let max_age = b.max_age.unwrap_or_else(|| if mode == cur.mode { cur.max_age } else { mode.default_max_age() });
    if !(mta_sts::MIN_MAX_AGE..=mta_sts::MAX_MAX_AGE).contains(&max_age) {
        return Err(bad("max_age debe estar entre 1 hora y 1 año (en segundos)"));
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

/// Crea o actualiza un TXT único con este prefijo (`v=STSv1`, `v=TLSRPTv1`) en `name`.
async fn upsert_txt(cl: &Client, zone: &str, name: &str, prefix: &str, value: &str, steps: &mut Steps, step: &str) -> Result<(), cloudflare::CfError> {
    let existing: Vec<DnsRecord> = cl
        .dns_records(zone, "TXT", name)
        .await?
        .into_iter()
        .filter(|r| r.content.trim_matches('"').to_ascii_lowercase().starts_with(&prefix.to_ascii_lowercase()))
        .collect();
    let want = DnsRecord { id: None, kind: "TXT".into(), name: name.into(), content: value.into(), priority: None, ttl: None };
    match existing.first() {
        Some(r) if r.same(&want) => steps.push("skip", step, format!("TXT {name} ya estaba publicado")),
        Some(r) => {
            let rid = r.id.clone().unwrap_or_default();
            cl.update_dns(zone, &rid, &want).await?;
            steps.push("ok", step, format!("TXT {name} actualizado: {value}"));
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
    let conn = cloudflare_connection(&st).await?.ok_or_else(|| bad("Conecta primero Cloudflare con un token de API"))?;
    let cl = Client::new(&st.cfg.cloudflare_api, &conn.token);
    let zone = cl
        .zone_for(&domain)
        .await
        .map_err(|e| ApiError(StatusCode::BAD_GATEWAY, e.message))?
        .ok_or_else(|| bad(format!("El token no ve ninguna zona de Cloudflare que contenga {domain}")))?;
    let z = zone.id.as_str();
    let (expect, _, served) = tls_expect(&st, &id, &domain).await?;
    let mut steps = Steps(vec![]);

    let result: Result<(), cloudflare::CfError> = async {
        if let Some(s) = &served {
            // mta-sts.<dominio>: con el proxy de Cloudflare, que pone el certificado HTTPS de ese nombre.
            let name = format!("mta-sts.{domain}");
            let existing = cl.dns_records(z, "CNAME", &name).await?;
            let a = cl.dns_records(z, "A", &name).await?;
            if !existing.is_empty() || !a.is_empty() {
                steps.push("skip", "mta-sts-host", format!("{name} ya existe en la zona (no se toca)"));
            } else {
                let rec = DnsRecord { id: None, kind: "CNAME".into(), name: name.clone(), content: expect.web_host.clone(), priority: None, ttl: None };
                cl.create_dns_proxied(z, &rec, true).await?;
                steps.push("ok", "mta-sts-host", format!("Publicado CNAME {name} → {} (con proxy de Cloudflare)", expect.web_host));
                steps.push(
                    "warn",
                    "mta-sts-host",
                    format!("Asegúrate de que tu proxy o túnel reenvía {name} a RustMail (en Cloudflare Tunnel, añade ese nombre a la configuración)"),
                );
            }
            upsert_txt(&cl, z, &format!("_mta-sts.{domain}"), "v=STSv1", &mta_sts::txt_record(&s.id), &mut steps, "mta-sts").await?;
        } else {
            steps.push("skip", "mta-sts", "MTA-STS está apagado: no se publica política");
        }
        upsert_txt(&cl, z, &format!("_smtp._tls.{domain}"), "v=TLSRPTv1", &expect.tlsrpt, &mut steps, "tlsrpt").await?;

        // DANE: solo si la zona del MX tiene DNSSEC activo en Cloudflare.
        if let (Some(mx), false) = (&expect.mx_host, expect.tlsa.is_empty()) {
            match cl.zone_for(mx).await? {
                Some(mz) if cl.dnssec_active(&mz.id).await.unwrap_or(false) => {
                    let name = format!("_25._tcp.{mx}");
                    for v in &expect.tlsa {
                        let hash = v.split_whitespace().last().unwrap_or_default();
                        match cl.create_tlsa(&mz.id, &name, 3, 1, 1, hash).await {
                            Ok(_) => steps.push("ok", "dane", format!("Publicado TLSA {name} {v}")),
                            // 81058: el registro idéntico ya existe.
                            Err(e) if e.codes.contains(&81058) || e.message.contains("already exists") => {
                                steps.push("skip", "dane", format!("TLSA {v} ya estaba publicado"))
                            }
                            Err(e) => return Err(e),
                        }
                    }
                }
                _ => steps.push("skip", "dane", "DNSSEC no está activo en la zona del MX: DANE no se publica"),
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
