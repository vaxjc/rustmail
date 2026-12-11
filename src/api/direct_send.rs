//! Administración del envío desde el propio servidor (ver `crate::direct_send`): modo de envío,
//! ajustes y límites, pausa, comprobaciones «¿Puede este servidor enviar correo?», cola de salida
//! directa, claves DKIM y credenciales del servidor de envío dedicado. Todo exige `AdminUser`.

use super::{bad, not_found, ok, AdminUser, ApiResult, AppState};
use crate::{
    direct_send::{self as ds, dkim, engine, limits, net::SystemNet, readiness, submission, DirectSettings, Role, SendMode},
    util,
};
use axum::{
    extract::{Path, Query, State},
    routing::{get, patch, post},
    Json, Router,
};
use lettre::message::{header::ContentType, Message};
use serde::Deserialize;
use serde_json::{json, Value};

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/sending", get(overview).put(update))
        .route("/admin/sending/pause", post(pause))
        .route("/admin/sending/resume", post(resume))
        .route("/admin/sending/readiness", get(readiness_check))
        .route("/admin/sending/test", post(test))
        .route("/admin/sending/queue", get(queue))
        .route("/admin/sending/queue/{id}/retry", post(retry))
        .route("/admin/sending/queue/{id}", axum::routing::delete(remove))
        .route("/admin/sending/dkim", get(dkim_list).post(dkim_generate))
        .route("/admin/sending/dkim/{id}", patch(dkim_patch).delete(dkim_delete))
        .route("/admin/sending/credentials", get(creds).post(cred_create))
        .route("/admin/sending/credentials/{id}", patch(cred_patch).delete(cred_delete))
}

fn env_addr(k: &str) -> Option<String> {
    crate::envvar::var(k).ok().filter(|v| !v.trim().is_empty())
}

async fn state_json(st: &AppState) -> ApiResult<Value> {
    let role = ds::role(&st.db).await?;
    let settings = ds::direct_settings(&st.db).await?;
    let warmup_cap = limits::warmup_cap(&settings, util::now());
    let warmup_day = settings.warmup_started_at.map(|t| (util::now() - t).max(0) / 86_400 + 1);
    Ok(json!({
        "role": role,
        "mode": ds::send_mode(&st.db).await?,
        "settings": settings,
        "pause": ds::pause_state(&st.db).await?,
        "counts": engine::counts(&st.db).await?,
        "hostname": st.cfg.hostname,
        "warmup": {"day": warmup_day, "cap_today": warmup_cap},
        "submission": {
            "starttls": env_addr("RUSTMAIL_SUBMISSION_ADDR"),
            "implicit_tls": env_addr("RUSTMAIL_SUBMISSIONS_ADDR"),
            "tls_ready": st.mail_tls.available(),
            "enabled": role == Role::Relay || env_addr("RUSTMAIL_SUBMISSION_ADDR").is_some(),
        },
    }))
}

async fn overview(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    Ok(Json(state_json(&st).await?))
}

/// Cambio parcial: `settings` puede traer solo algunos campos; los demás se conservan.
#[derive(Deserialize)]
struct Update {
    mode: Option<SendMode>,
    settings: Option<serde_json::Map<String, Value>>,
}

async fn update(State(st): State<AppState>, _a: AdminUser, Json(b): Json<Update>) -> ApiResult<Json<Value>> {
    if let Some(patch) = b.settings {
        let old = ds::direct_settings(&st.db).await?;
        // Los campos enviados sustituyen a los guardados; el resto queda como estaba.
        let mut merged = serde_json::to_value(&old).map_err(anyhow::Error::from)?;
        if let Some(obj) = merged.as_object_mut() {
            for (k, v) in patch {
                obj.insert(k, v);
            }
        }
        let mut s: DirectSettings = serde_json::from_value(merged).map_err(|e| bad(format!("Ajustes de envío no válidos: {}", super::serde_message(&e.to_string()))))?;
        s.validate().map_err(bad)?;
        s.ehlo_name = s.ehlo_name.trim().to_ascii_lowercase();
        // El inicio del calentamiento no se toca desde fuera (salvo reiniciarlo con `warmup` apagado y encendido).
        s.warmup_started_at = if s.warmup && !old.warmup { Some(util::now()) } else { old.warmup_started_at };
        crate::settings::set(&st.db, ds::DIRECT_SETTINGS, &s).await?;
    }
    if let Some(m) = b.mode {
        if m == SendMode::Relay && ds::role(&st.db).await? == Role::Relay {
            return Err(bad("Un servidor de envío dedicado siempre entrega directamente"));
        }
        ds::set_send_mode(&st.db, m).await?;
    }
    Ok(Json(state_json(&st).await?))
}

#[derive(Deserialize)]
struct PauseBody {
    #[serde(default)]
    reason: String,
}

async fn pause(State(st): State<AppState>, AdminUser(me): AdminUser, Json(b): Json<PauseBody>) -> ApiResult<Json<Value>> {
    let reason = if b.reason.trim().is_empty() { format!("Pausado a mano por {}", me.email) } else { util::truncate_chars(b.reason.trim(), 300) };
    limits::pause(&st.db, &reason).await?;
    // Pausa manual: no hace falta avisar por correo.
    let mut p = ds::pause_state(&st.db).await?;
    p.notified = true;
    crate::settings::set(&st.db, ds::PAUSE, &p).await?;
    Ok(Json(state_json(&st).await?))
}

async fn resume(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    limits::resume(&st.db).await?;
    Ok(Json(state_json(&st).await?))
}

/// Dominios que se comprueban: los de la organización o, en el rol `relay`, los de las credenciales y claves.
async fn domains_to_check(st: &AppState) -> ApiResult<Vec<String>> {
    let mut d: Vec<String> = sqlx::query_scalar("SELECT name FROM domains ORDER BY name").fetch_all(&st.db).await?;
    if ds::role(&st.db).await? == Role::Relay {
        for k in dkim::list(&st.db).await? {
            if !d.contains(&k.domain) {
                d.push(k.domain);
            }
        }
    }
    d.truncate(20);
    Ok(d)
}

#[derive(Deserialize)]
struct ReadinessQuery {
    #[serde(default)]
    probe: Option<String>,
    domain: Option<String>,
}

async fn readiness_check(State(st): State<AppState>, _a: AdminUser, Query(q): Query<ReadinessQuery>) -> ApiResult<Json<Value>> {
    let net = SystemNet::new().map_err(|e| bad(format!("No se pudo usar el DNS del sistema: {e}")))?;
    let settings = ds::direct_settings(&st.db).await?;
    let role = ds::role(&st.db).await?;
    let mut domains = domains_to_check(&st).await?;
    if let Some(d) = q.domain.map(|d| d.trim().to_ascii_lowercase()).filter(|d| !d.is_empty()) {
        if !util::valid_domain(&d) {
            return Err(bad("Dominio no válido"));
        }
        domains = vec![d];
    }
    // Sin clave DKIM no hay nada que publicar: se crea al comprobar (es barato y hará falta).
    if ds::send_mode(&st.db).await? == SendMode::Direct {
        for d in &domains {
            dkim::ensure_keys(&st.db, d).await?;
        }
    }
    let include_mx = role == Role::Full && crate::settings::inbound_mode(&st.db).await? == crate::settings::InboundMode::Smtp;
    let report = readiness::run(
        &st.db,
        &net,
        readiness::Input { hostname: &st.cfg.hostname, domains, settings: &settings, probe_port25: q.probe.as_deref() != Some("0"), include_mx },
    )
    .await?;
    Ok(Json(serde_json::to_value(report).map_err(anyhow::Error::from)?))
}

#[derive(Deserialize)]
struct TestBody {
    to: String,
}

/// Correo de prueba por la entrega directa: se encola y se devuelve su id para seguirlo en la cola.
async fn test(State(st): State<AppState>, AdminUser(me): AdminUser, Json(b): Json<TestBody>) -> ApiResult<Json<Value>> {
    let to = util::normalize_address(&b.to);
    if !util::valid_address(&to) && !(to.contains('@') && !to.contains(char::is_whitespace)) {
        return Err(bad("Escribe una dirección de correo válida"));
    }
    let domain = util::domain_of(&me.email).unwrap_or_default();
    let msg = Message::builder()
        .from(format!("{} <{}>", me.name.replace(['<', '>', '"'], ""), me.email).parse().map_err(|_| bad("Tu dirección no es válida como remitente"))?)
        .to(to.parse().map_err(|_| bad("Escribe una dirección de correo válida"))?)
        .subject("Prueba de envío directo de RustMail")
        .message_id(Some(format!("<{}@{}>", util::new_id("test"), domain)))
        .header(ContentType::TEXT_PLAIN)
        .body(format!(
            "Si lees esto, este servidor entrega correo directamente.\n\nRevisa las cabeceras: SPF, DKIM y DMARC deberían salir «pass».\n\nEnviado desde {} por {}.",
            st.cfg.base_url, me.email
        ))
        .map_err(|e| bad(e.to_string()))?;
    let raw = msg.formatted();
    let key = st.ing.blobs.put(&raw).await?;
    ds::enqueue(&st.db, &key, raw.len(), &me.email, std::slice::from_ref(&to), "local").await?;
    let id: Option<String> = sqlx::query_scalar("SELECT id FROM direct_queue WHERE blob_key = ? ORDER BY created_at DESC LIMIT 1").bind(&key).fetch_optional(&st.db).await?;
    Ok(Json(json!({"id": id})))
}

#[derive(Deserialize)]
struct QueueQuery {
    #[serde(default)]
    filter: Option<String>,
}

async fn queue(State(st): State<AppState>, _a: AdminUser, Query(q): Query<QueueQuery>) -> ApiResult<Json<Value>> {
    let filter = q.filter.unwrap_or_else(|| "pending".into());
    Ok(Json(json!({"counts": engine::counts(&st.db).await?, "items": engine::list(&st.db, &filter, 200).await?})))
}

async fn retry(State(st): State<AppState>, _a: AdminUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    if !engine::retry_now(&st.db, &id).await? {
        return Err(not_found("No hay ningún envío con ese id que se pueda reintentar"));
    }
    Ok(ok())
}

async fn remove(State(st): State<AppState>, _a: AdminUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    if !engine::remove(&st.db, &id).await? {
        return Err(not_found("No hay ningún envío con ese id (o se está entregando ahora mismo)"));
    }
    Ok(ok())
}

async fn dkim_list(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    let keys: Vec<Value> = dkim::list(&st.db)
        .await?
        .into_iter()
        .map(|k| json!({"id": k.id, "domain": k.domain, "selector": k.selector, "algorithm": k.algorithm, "active": k.active, "created_at": k.created_at, "dns_host": k.dns_host(), "dns_value": k.dns_value()}))
        .collect();
    Ok(Json(json!({"keys": keys})))
}

#[derive(Deserialize)]
struct DkimNew {
    domain: String,
}

async fn dkim_generate(State(st): State<AppState>, _a: AdminUser, Json(b): Json<DkimNew>) -> ApiResult<Json<Value>> {
    let d = b.domain.trim().trim_end_matches('.').to_ascii_lowercase();
    if !util::valid_domain(&d) {
        return Err(bad("Escribe un dominio válido, por ejemplo empresa.com"));
    }
    dkim::generate(&st.db, &d).await.map_err(|e| bad(e.to_string()))?;
    dkim_list(State(st), _a).await
}

#[derive(Deserialize)]
struct DkimPatch {
    active: bool,
}

async fn dkim_patch(State(st): State<AppState>, a: AdminUser, Path(id): Path<String>, Json(b): Json<DkimPatch>) -> ApiResult<Json<Value>> {
    if !dkim::list(&st.db).await?.iter().any(|k| k.id == id) {
        return Err(not_found("Esa clave no existe"));
    }
    dkim::set_active(&st.db, &id, b.active).await?;
    dkim_list(State(st), a).await
}

async fn dkim_delete(State(st): State<AppState>, a: AdminUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    if !dkim::delete(&st.db, &id).await? {
        return Err(not_found("Esa clave no existe"));
    }
    dkim_list(State(st), a).await
}

async fn creds(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"credentials": submission::list_credentials(&st.db).await?})))
}

#[derive(Deserialize)]
struct CredNew {
    username: String,
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    allowed_domains: Vec<String>,
    #[serde(default)]
    note: Option<String>,
}

/// Crea una credencial. Si no se da contraseña se genera una (y se devuelve solo esta vez).
async fn cred_create(State(st): State<AppState>, _a: AdminUser, Json(b): Json<CredNew>) -> ApiResult<Json<Value>> {
    if submission::credential_by_name(&st.db, &b.username).await?.is_some() {
        return Err(super::conflict("Ya hay una credencial con ese usuario"));
    }
    let password = b.password.filter(|p| !p.is_empty()).unwrap_or_else(|| {
        let bytes: [u8; 18] = rand::random();
        base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, bytes)
    });
    let c = submission::create_credential(&st.db, &b.username, &password, &b.allowed_domains, b.note.as_deref().map(str::trim).filter(|n| !n.is_empty()))
        .await
        .map_err(|e| bad(e.to_string()))?;
    Ok(Json(json!({"credential": c, "password": password})))
}

#[derive(Deserialize)]
struct CredPatch {
    disabled: bool,
}

async fn cred_patch(State(st): State<AppState>, _a: AdminUser, Path(id): Path<String>, Json(b): Json<CredPatch>) -> ApiResult<Json<Value>> {
    if !submission::set_disabled(&st.db, &id, b.disabled).await? {
        return Err(not_found("Esa credencial no existe"));
    }
    Ok(Json(json!({"credentials": submission::list_credentials(&st.db).await?})))
}

async fn cred_delete(State(st): State<AppState>, _a: AdminUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    if !submission::delete_credential(&st.db, &id).await? {
        return Err(not_found("Esa credencial no existe"));
    }
    Ok(ok())
}
