//! Admin for sending from the server itself (see `crate::direct_send`): sending mode,
//! settings and limits, pause, “Can this server send mail?” checks, direct outgoing
//! queue, DKIM keys and credentials for the dedicated outgoing server. Everything requires `AdminUser`.

use super::{AdminUser, ApiResult, AppState, bad, not_found, ok};
use crate::{
    direct_send::{self as ds, DirectSettings, Role, SendMode, dkim, engine, limits, net::SystemNet, readiness, submission},
    util,
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::{get, patch, post},
};
use lettre::message::{Message, header::ContentType};
use serde::Deserialize;
use serde_json::{Value, json};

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

/// Partial update: `settings` may carry only some fields; the rest are kept.
#[derive(Deserialize)]
struct Update {
    mode: Option<SendMode>,
    settings: Option<serde_json::Map<String, Value>>,
}

async fn update(State(st): State<AppState>, _a: AdminUser, Json(b): Json<Update>) -> ApiResult<Json<Value>> {
    if let Some(patch) = b.settings {
        let old = ds::direct_settings(&st.db).await?;
        // The fields sent replace the stored ones; the rest stay as they were.
        let mut merged = serde_json::to_value(&old).map_err(anyhow::Error::from)?;
        if let Some(obj) = merged.as_object_mut() {
            for (k, v) in patch {
                obj.insert(k, v);
            }
        }
        let mut s: DirectSettings = serde_json::from_value(merged)
            .map_err(|e| bad(format!("Invalid sending settings: {}", super::serde_message(&e.to_string()))))?;
        s.validate().map_err(bad)?;
        s.ehlo_name = s.ehlo_name.trim().to_ascii_lowercase();
        // The warm-up start isn't changed from outside (except by resetting it by turning `warmup` off and on).
        s.warmup_started_at = if s.warmup && !old.warmup { Some(util::now()) } else { old.warmup_started_at };
        crate::settings::set(&st.db, ds::DIRECT_SETTINGS, &s).await?;
    }
    if let Some(m) = b.mode {
        if m == SendMode::Relay && ds::role(&st.db).await? == Role::Relay {
            return Err(bad("A dedicated outgoing server always delivers directly"));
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
    let reason =
        if b.reason.trim().is_empty() { format!("Paused manually by {}", me.email) } else { util::truncate_chars(b.reason.trim(), 300) };
    limits::pause(&st.db, &reason).await?;
    // Manual pause: no need to notify by email.
    let mut p = ds::pause_state(&st.db).await?;
    p.notified = true;
    crate::settings::set(&st.db, ds::PAUSE, &p).await?;
    Ok(Json(state_json(&st).await?))
}

async fn resume(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    limits::resume(&st.db).await?;
    Ok(Json(state_json(&st).await?))
}

/// Domains that get checked: the organization's or, in the `relay` role, those of the credentials and keys.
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
    let net = SystemNet::new().map_err(|e| bad(format!("Couldn't use the system DNS: {e}")))?;
    let settings = ds::direct_settings(&st.db).await?;
    let role = ds::role(&st.db).await?;
    let mut domains = domains_to_check(&st).await?;
    if let Some(d) = q.domain.map(|d| d.trim().to_ascii_lowercase()).filter(|d| !d.is_empty()) {
        if !util::valid_domain(&d) {
            return Err(bad("Invalid domain"));
        }
        domains = vec![d];
    }
    // Without a DKIM key there's nothing to publish: it's created on check (it's cheap and will be needed).
    if ds::send_mode(&st.db).await? == SendMode::Direct {
        for d in &domains {
            dkim::ensure_keys(&st.db, d).await?;
        }
    }
    let include_mx = role == Role::Full && crate::settings::inbound_mode(&st.db).await? == crate::settings::InboundMode::Smtp;
    let report = readiness::run(
        &st.db,
        &net,
        readiness::Input {
            hostname: &st.cfg.hostname,
            domains,
            settings: &settings,
            probe_port25: q.probe.as_deref() != Some("0"),
            include_mx,
        },
    )
    .await?;
    Ok(Json(serde_json::to_value(report).map_err(anyhow::Error::from)?))
}

#[derive(Deserialize)]
struct TestBody {
    to: String,
}

/// Test email through direct delivery: it's queued and its id is returned to follow it in the queue.
async fn test(State(st): State<AppState>, AdminUser(me): AdminUser, Json(b): Json<TestBody>) -> ApiResult<Json<Value>> {
    let to = util::normalize_address(&b.to);
    if !util::valid_address(&to) && !(to.contains('@') && !to.contains(char::is_whitespace)) {
        return Err(bad("Enter a valid email address"));
    }
    let domain = util::domain_of(&me.email).unwrap_or_default();
    let msg = Message::builder()
        .from(format!("{} <{}>", me.name.replace(['<', '>', '"'], ""), me.email).parse().map_err(|_| bad("Your address isn't valid as a sender"))?)
        .to(to.parse().map_err(|_| bad("Enter a valid email address"))?)
        .subject("RustMail direct sending test")
        .message_id(Some(format!("<{}@{}>", util::new_id("test"), domain)))
        .header(ContentType::TEXT_PLAIN)
        .body(format!(
            "If you're reading this, this server delivers mail directly.\n\nCheck the headers: SPF, DKIM and DMARC should show “pass”.\n\nSent from {} by {}.",
            st.cfg.base_url, me.email
        ))
        .map_err(|e| bad(e.to_string()))?;
    let raw = msg.formatted();
    let key = st.ing.blobs.put(&raw).await?;
    ds::enqueue(&st.db, &key, raw.len(), &me.email, std::slice::from_ref(&to), "local").await?;
    let id: Option<String> = sqlx::query_scalar("SELECT id FROM direct_queue WHERE blob_key = $1 ORDER BY created_at DESC LIMIT 1")
        .bind(&key)
        .fetch_optional(&st.db)
        .await?;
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
        return Err(not_found("There's no send with that id that can be retried"));
    }
    Ok(ok())
}

async fn remove(State(st): State<AppState>, _a: AdminUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    if !engine::remove(&st.db, &id).await? {
        return Err(not_found("There's no send with that id (or it's being delivered right now)"));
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
        return Err(bad("Enter a valid domain, for example company.com"));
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
        return Err(not_found("That key doesn't exist"));
    }
    dkim::set_active(&st.db, &id, b.active).await?;
    dkim_list(State(st), a).await
}

async fn dkim_delete(State(st): State<AppState>, a: AdminUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    if !dkim::delete(&st.db, &id).await? {
        return Err(not_found("That key doesn't exist"));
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

/// Creates a credential. If no password is given one is generated (and returned only this once).
async fn cred_create(State(st): State<AppState>, _a: AdminUser, Json(b): Json<CredNew>) -> ApiResult<Json<Value>> {
    if submission::credential_by_name(&st.db, &b.username).await?.is_some() {
        return Err(super::conflict("There's already a credential with that username"));
    }
    let password = b.password.filter(|p| !p.is_empty()).unwrap_or_else(|| {
        let bytes: [u8; 18] = rand::random();
        base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, bytes)
    });
    let c = submission::create_credential(
        &st.db,
        &b.username,
        &password,
        &b.allowed_domains,
        b.note.as_deref().map(str::trim).filter(|n| !n.is_empty()),
    )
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
        return Err(not_found("That credential doesn't exist"));
    }
    Ok(Json(json!({"credentials": submission::list_credentials(&st.db).await?})))
}

async fn cred_delete(State(st): State<AppState>, _a: AdminUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    if !submission::delete_credential(&st.db, &id).await? {
        return Err(not_found("That credential doesn't exist"));
    }
    Ok(ok())
}
