//! Admin: domains (with DNS check), users, aliases/lists, sending and receiving, queue.
//! Everything requires `AdminUser`.

use super::{AdminUser, ApiResult, AppState, bad, conflict, not_found, ok};
use crate::{
    directory::Directory,
    dns, send,
    settings::{self, InboundMode, Relay, Security},
    users, util,
};
use axum::{
    Json,
    extract::{Path, State},
};
use lettre::{AsyncTransport, Message, message::header::ContentType};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

// ---------- Resumen ----------

pub async fn overview(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    let (users, domains, aliases, messages): (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM users), (SELECT COUNT(*) FROM domains),
                (SELECT COUNT(*) FROM aliases), (SELECT COUNT(*) FROM messages)",
    )
    .fetch_one(&st.db)
    .await?;
    let (pending, dead) = queue_counts(&st).await?;
    Ok(Json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "hostname": st.cfg.hostname,
        "base_url": st.cfg.base_url,
        "smtp_addr": st.cfg.smtp_addr,
        "counts": {"users": users, "domains": domains, "aliases": aliases, "messages": messages},
        "queue": {"pending": pending, "dead": dead},
        "relay_configured": relay_source(&st).await? != "none" || crate::direct_send::send_mode(&st.db).await? == crate::direct_send::SendMode::Direct,
        "send_mode": crate::direct_send::send_mode(&st.db).await?,
        "role": crate::direct_send::role(&st.db).await?,
        "inbound_mode": settings::inbound_mode(&st.db).await?,
    })))
}

// ---------- Dominios ----------

#[derive(Serialize, sqlx::FromRow)]
pub struct DomainRow {
    id: String,
    name: String,
    created_at: i64,
    users: i64,
    aliases: i64,
    catch_all: Option<String>,
}

async fn domain_by_id(st: &AppState, id: &str) -> ApiResult<DomainRow> {
    sqlx::query_as::<_, DomainRow>(
        "SELECT d.id, d.name, d.created_at,
            (SELECT COUNT(*) FROM users u JOIN mailboxes m ON m.id = u.mailbox_id WHERE m.domain_id = d.id) AS users,
            (SELECT COUNT(*) FROM aliases a WHERE a.domain_id = d.id) AS aliases,
            (SELECT email FROM users WHERE id = d.catch_all_user_id) AS catch_all
         FROM domains d WHERE d.id = $1",
    )
    .bind(id)
    .fetch_optional(&st.db)
    .await?
    .ok_or_else(|| not_found("That domain doesn't exist"))
}

pub async fn list_domains(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    let rows: Vec<DomainRow> = sqlx::query_as(
        "SELECT d.id, d.name, d.created_at,
            (SELECT COUNT(*) FROM users u JOIN mailboxes m ON m.id = u.mailbox_id WHERE m.domain_id = d.id) AS users,
            (SELECT COUNT(*) FROM aliases a WHERE a.domain_id = d.id) AS aliases,
            (SELECT email FROM users WHERE id = d.catch_all_user_id) AS catch_all
         FROM domains d ORDER BY d.name",
    )
    .fetch_all(&st.db)
    .await?;
    Ok(Json(json!({"domains": rows})))
}

#[derive(Deserialize)]
pub struct NewDomain {
    name: String,
}

pub async fn create_domain(State(st): State<AppState>, _a: AdminUser, Json(b): Json<NewDomain>) -> ApiResult<Json<Value>> {
    let name = b.name.trim().trim_end_matches('.').to_lowercase();
    if !util::valid_domain(&name) {
        return Err(bad("Enter a valid domain, for example company.com"));
    }
    if Directory::new(st.db.clone()).domain_id(&name).await?.is_some() {
        return Err(conflict(format!("The domain {name} is already registered")));
    }
    let id = util::new_id("dom");
    sqlx::query("INSERT INTO domains (id, name, created_at) VALUES ($1, $2, $3)")
        .bind(&id)
        .bind(&name)
        .bind(util::now())
        .execute(&st.db)
        .await?;
    Ok(Json(json!({"domain": domain_by_id(&st, &id).await?})))
}

/// Partial update: without `catch_all` it isn't touched; `null` or `""` removes it; an email address sets it.
#[derive(Deserialize)]
pub struct DomainPatch {
    #[serde(default, deserialize_with = "util::double_option")]
    catch_all: Option<Option<String>>,
}

pub async fn update_domain(
    State(st): State<AppState>,
    _a: AdminUser,
    Path(id): Path<String>,
    Json(b): Json<DomainPatch>,
) -> ApiResult<Json<Value>> {
    domain_by_id(&st, &id).await?;
    let Some(catch_all) = b.catch_all else {
        return Ok(Json(json!({"domain": domain_by_id(&st, &id).await?})));
    };
    let user_id = match catch_all.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(email) => Some(users::user_by_email(&st.db, email).await?.ok_or_else(|| bad(format!("There's no user {email}")))?.id),
        None => None,
    };
    sqlx::query("UPDATE domains SET catch_all_user_id = $1 WHERE id = $2").bind(user_id).bind(&id).execute(&st.db).await?;
    Ok(Json(json!({"domain": domain_by_id(&st, &id).await?})))
}

pub async fn delete_domain(State(st): State<AppState>, _a: AdminUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let d = domain_by_id(&st, &id).await?;
    let (mailboxes, aliases): (i64, i64) =
        sqlx::query_as("SELECT (SELECT COUNT(*) FROM mailboxes WHERE domain_id = $1), (SELECT COUNT(*) FROM aliases WHERE domain_id = $1)")
            .bind(&id)
            .fetch_one(&st.db)
            .await?;
    if mailboxes > 0 || aliases > 0 {
        return Err(conflict(format!(
            "{} still has {mailboxes} account(s) and {aliases} alias(es). Delete them before deleting the domain.",
            d.name
        )));
    }
    sqlx::query("DELETE FROM domains WHERE id = $1").bind(&id).execute(&st.db).await?;
    Ok(ok())
}

/// Relay host from `RUSTMAIL_RELAY_URL` (`smtps://user:password@host:465`).
fn url_host(url: &str) -> Option<String> {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let rest = rest.rsplit_once('@').map_or(rest, |(_, r)| r);
    let host = rest.split(['/', '?']).next()?.split(':').next()?;
    (!host.is_empty()).then(|| host.to_string())
}

pub async fn domain_dns(State(st): State<AppState>, _a: AdminUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let d = domain_by_id(&st, &id).await?;
    let mode = settings::inbound_mode(&st.db).await?;
    let relay_host = match settings::relay(&st.db).await? {
        Some(r) => Some(r.host),
        None => st.ing.relay_url.as_deref().and_then(url_host),
    };
    let published = dns::lookup(&d.name, &st.cfg.hostname, mode).await?;
    let mut records = dns::evaluate(&d.name, &st.cfg.hostname, mode, relay_host.as_deref(), &published);
    // Direct delivery: own DKIM (TXT) and SPF with this server's IP (see crate::direct_send).
    if crate::direct_send::send_mode(&st.db).await? == crate::direct_send::SendMode::Direct {
        if let Ok(net) = crate::direct_send::net::SystemNet::new() {
            let s = crate::direct_send::direct_settings(&st.db).await?;
            let ip = crate::direct_send::readiness::sending_ip(&net, &s, &st.cfg.hostname).await;
            crate::direct_send::readiness::adjust_domain_records(&st.db, &net, &d.name, ip, &mut records).await?;
        }
    }
    // Incoming encryption: MTA-STS, TLS-RPT and DANE (only if there's something to check).
    let (expect, _, served) = super::mail_tls::tls_expect(&st, &id, &d.name).await?;
    if served.is_some() || !expect.tlsa.is_empty() {
        let published = dns::lookup_tls(&d.name, expect.mx_host.as_deref(), served.is_some()).await.unwrap_or_default();
        records.extend(dns::evaluate_tls(&d.name, &expect, &published));
    }
    Ok(Json(json!({"records": records, "mode": mode})))
}

// ---------- Usuarios ----------

#[derive(Serialize, sqlx::FromRow)]
pub struct AdminUserRow {
    id: String,
    email: String,
    name: String,
    is_admin: bool,
    disabled: bool,
    created_at: i64,
    last_login_at: Option<i64>,
    message_count: i64,
    /// Profile photo (`/api/users/{id}/avatar?v=…`) or `null`.
    avatar_url: Option<String>,
}

async fn user_row(st: &AppState, id: &str) -> ApiResult<AdminUserRow> {
    sqlx::query_as(
        "SELECT u.id, u.email, u.name, u.is_admin, u.disabled, u.created_at, u.last_login_at,
            (SELECT COUNT(*) FROM messages m WHERE m.mailbox_id = u.mailbox_id) AS message_count,
            (SELECT '/api/users/' || a.user_id || '/avatar?v=' || a.version FROM user_avatars a WHERE a.user_id = u.id) AS avatar_url
         FROM users u WHERE u.id = $1",
    )
    .bind(id)
    .fetch_optional(&st.db)
    .await?
    .ok_or_else(|| not_found("That user doesn't exist"))
}

pub async fn list_users(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    let rows: Vec<AdminUserRow> = sqlx::query_as(
        "SELECT u.id, u.email, u.name, u.is_admin, u.disabled, u.created_at, u.last_login_at,
            (SELECT COUNT(*) FROM messages m WHERE m.mailbox_id = u.mailbox_id) AS message_count,
            (SELECT '/api/users/' || a.user_id || '/avatar?v=' || a.version FROM user_avatars a WHERE a.user_id = u.id) AS avatar_url
         FROM users u ORDER BY u.email",
    )
    .fetch_all(&st.db)
    .await?;
    Ok(Json(json!({"users": rows})))
}

/// New address (user or alias): valid, on one of our domains, and free.
async fn check_new_address(st: &AppState, raw: &str) -> ApiResult<(String, String)> {
    let addr = util::normalize_address(raw);
    if !util::valid_address(&addr) {
        return Err(bad("The address isn't valid (use letters, numbers, period, hyphen or +)"));
    }
    let domain = util::domain_of(&addr).unwrap_or_default();
    let dir = Directory::new(st.db.clone());
    let Some(domain_id) = dir.domain_id(&domain).await? else {
        return Err(bad(format!("The domain {domain} isn't registered. Add it in Domains.")));
    };
    if dir.address_taken(&addr).await? {
        return Err(conflict(format!("{addr} already exists (as an account or an alias)")));
    }
    Ok((addr, domain_id))
}

#[derive(Deserialize)]
pub struct NewUser {
    email: String,
    name: String,
    password: String,
    #[serde(default)]
    is_admin: bool,
}

pub async fn create_user(State(st): State<AppState>, _a: AdminUser, Json(b): Json<NewUser>) -> ApiResult<Json<Value>> {
    let (email, _) = check_new_address(&st, &b.email).await?;
    if b.name.trim().is_empty() {
        return Err(bad("Enter the name"));
    }
    users::check_password(&b.password).map_err(|e| bad(e.to_string()))?;
    let u = users::create_user(&st.db, &email, &b.name, &b.password).await?;
    if b.is_admin {
        sqlx::query("UPDATE users SET is_admin = TRUE WHERE id = $1").bind(&u.id).execute(&st.db).await?;
    }
    Ok(Json(json!({"user": user_row(&st, &u.id).await?})))
}

#[derive(Deserialize)]
pub struct UserPatch {
    name: Option<String>,
    is_admin: Option<bool>,
    disabled: Option<bool>,
    password: Option<String>,
}

pub async fn update_user(
    State(st): State<AppState>,
    AdminUser(me): AdminUser,
    Path(id): Path<String>,
    Json(b): Json<UserPatch>,
) -> ApiResult<Json<Value>> {
    user_row(&st, &id).await?;
    if id == me.id && (b.is_admin == Some(false) || b.disabled == Some(true)) {
        return Err(bad("You can't remove your own admin role or deactivate your own account"));
    }
    if let Some(name) = &b.name {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 100 {
            return Err(bad("The name must be between 1 and 100 characters"));
        }
    }
    if let Some(p) = &b.password {
        users::check_password(p).map_err(|e| bad(e.to_string()))?;
    }
    if let Some(name) = &b.name {
        sqlx::query("UPDATE users SET name = $1 WHERE id = $2").bind(name.trim()).bind(&id).execute(&st.db).await?;
    }
    if let Some(v) = b.is_admin {
        sqlx::query("UPDATE users SET is_admin = $1 WHERE id = $2").bind(v).bind(&id).execute(&st.db).await?;
    }
    if let Some(v) = b.disabled {
        sqlx::query("UPDATE users SET disabled = $1 WHERE id = $2").bind(v).bind(&id).execute(&st.db).await?;
        if v {
            users::revoke_sessions(&st.db, &id, None).await?;
        }
    }
    if let Some(p) = &b.password {
        users::set_password(&st.db, &id, p).await?;
        // Vault/PGP: the key wrapped with the old password no longer opens; the recovery phrase remains.
        crate::vault::on_admin_password_reset(&st.db, &id).await?;
        if id != me.id {
            users::revoke_sessions(&st.db, &id, None).await?;
        }
    }
    Ok(Json(json!({"user": user_row(&st, &id).await?})))
}

pub async fn delete_user(State(st): State<AppState>, AdminUser(me): AdminUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    if id == me.id {
        return Err(bad("You can't delete your own account"));
    }
    let mailbox_id: Option<String> =
        sqlx::query_scalar("SELECT mailbox_id FROM users WHERE id = $1").bind(&id).fetch_optional(&st.db).await?;
    let Some(mailbox_id) = mailbox_id else {
        return Err(not_found("That user doesn't exist"));
    };
    // The photo lives in the blob store: the row goes in cascade, the blob is deleted here.
    crate::avatars::remove(&st.db, &st.ing.blobs, &id).await?;
    // Deleting the mailbox cascades (ON DELETE CASCADE) to the user, their mail, sessions, events and rooms.
    sqlx::query("DELETE FROM mailboxes WHERE id = $1").bind(&mailbox_id).execute(&st.db).await?;
    Ok(ok())
}

// ---------- Aliases and lists ----------

#[derive(Serialize)]
pub struct AliasOut {
    id: String,
    address: String,
    targets: Vec<String>,
    created_at: i64,
}

async fn aliases(st: &AppState, only: Option<&str>) -> ApiResult<Vec<AliasOut>> {
    let rows: Vec<(String, String, i64, Option<String>)> = sqlx::query_as(
        "SELECT a.id, a.address, a.created_at, u.email FROM aliases a
         LEFT JOIN alias_targets t ON t.alias_id = a.id LEFT JOIN users u ON u.id = t.user_id
         WHERE $1 IS NULL OR a.id = $1 ORDER BY a.address, u.email",
    )
    .bind(only)
    .fetch_all(&st.db)
    .await?;
    let mut out: BTreeMap<String, AliasOut> = BTreeMap::new();
    for (id, address, created_at, email) in rows {
        let a = out.entry(address.clone()).or_insert(AliasOut { id, address, targets: vec![], created_at });
        a.targets.extend(email);
    }
    Ok(out.into_values().collect())
}

/// Destination emails → user ids. They must all exist.
async fn resolve_targets(st: &AppState, targets: &[String]) -> ApiResult<Vec<String>> {
    if targets.is_empty() {
        return Err(bad("Choose at least one recipient"));
    }
    if targets.len() > 500 {
        return Err(bad("Too many recipients"));
    }
    let mut ids = Vec::new();
    let mut missing = Vec::new();
    for t in targets {
        match users::user_by_email(&st.db, t).await? {
            Some(u) if !ids.contains(&u.id) => ids.push(u.id),
            Some(_) => {}
            None => missing.push(t.trim().to_string()),
        }
    }
    if !missing.is_empty() {
        return Err(bad(format!("These users don't exist: {}", missing.join(", "))));
    }
    Ok(ids)
}

async fn set_targets(st: &AppState, alias_id: &str, ids: &[String]) -> ApiResult<()> {
    let mut tx = st.db.begin().await?;
    sqlx::query("DELETE FROM alias_targets WHERE alias_id = $1").bind(alias_id).execute(&mut *tx).await?;
    for uid in ids {
        sqlx::query("INSERT INTO alias_targets (alias_id, user_id) VALUES ($1, $2)").bind(alias_id).bind(uid).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

pub async fn list_aliases(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"aliases": aliases(&st, None).await?})))
}

#[derive(Deserialize)]
pub struct NewAlias {
    address: String,
    targets: Vec<String>,
}

pub async fn create_alias(State(st): State<AppState>, _a: AdminUser, Json(b): Json<NewAlias>) -> ApiResult<Json<Value>> {
    let (address, domain_id) = check_new_address(&st, &b.address).await?;
    let ids = resolve_targets(&st, &b.targets).await?;
    let id = util::new_id("als");
    sqlx::query("INSERT INTO aliases (id, domain_id, address, created_at) VALUES ($1, $2, $3, $4)")
        .bind(&id)
        .bind(&domain_id)
        .bind(&address)
        .bind(util::now())
        .execute(&st.db)
        .await?;
    set_targets(&st, &id, &ids).await?;
    let alias = aliases(&st, Some(&id)).await?.pop();
    Ok(Json(json!({"alias": alias})))
}

#[derive(Deserialize)]
pub struct AliasPatch {
    targets: Vec<String>,
}

pub async fn update_alias(
    State(st): State<AppState>,
    _a: AdminUser,
    Path(id): Path<String>,
    Json(b): Json<AliasPatch>,
) -> ApiResult<Json<Value>> {
    if aliases(&st, Some(&id)).await?.is_empty() {
        return Err(not_found("That alias doesn't exist"));
    }
    let ids = resolve_targets(&st, &b.targets).await?;
    set_targets(&st, &id, &ids).await?;
    Ok(Json(json!({"alias": aliases(&st, Some(&id)).await?.pop()})))
}

pub async fn delete_alias(State(st): State<AppState>, _a: AdminUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let n = sqlx::query("DELETE FROM aliases WHERE id = $1").bind(&id).execute(&st.db).await?.rows_affected();
    if n == 0 {
        return Err(not_found("That alias doesn't exist"));
    }
    Ok(ok())
}

// ---------- Sending and receiving ----------

async fn relay_source(st: &AppState) -> ApiResult<&'static str> {
    Ok(if settings::relay(&st.db).await?.is_some() {
        "settings"
    } else if st.ing.relay_url.is_some() {
        "env"
    } else {
        "none"
    })
}

pub async fn ice_servers(st: &AppState) -> ApiResult<Value> {
    Ok(settings::get::<Value>(&st.db, settings::ICE_SERVERS).await?.unwrap_or_else(|| st.cfg.ice_servers.clone()))
}

async fn settings_json(st: &AppState) -> ApiResult<Value> {
    let relay = settings::relay(&st.db).await?.map(
        |r| json!({"host": r.host, "port": r.port, "username": r.username, "security": r.security, "has_password": !r.password.is_empty()}),
    );
    let relay = match (relay, st.ing.relay_url.as_deref()) {
        (Some(r), _) => Some(r),
        // Configured via environment: the host is shown, never the URL (it contains the password).
        (None, Some(url)) => url_host(url).map(|h| json!({"host": h, "port": 0, "username": "", "security": "tls", "has_password": true})),
        (None, None) => None,
    };
    Ok(json!({
        "relay": relay,
        "relay_source": relay_source(st).await?,
        "inbound_mode": settings::inbound_mode(&st.db).await?,
        "inbound_secret": settings::inbound_secret(&st.db).await?,
        "inbound_url": format!("{}/api/inbound", st.cfg.base_url.trim_end_matches('/')),
        "hostname": st.cfg.hostname,
        "base_url": st.cfg.base_url,
        "smtp_addr": st.cfg.smtp_addr,
        "max_message_mb": (st.cfg.max_message_bytes as f64 / (1024.0 * 1024.0) * 10.0).round() / 10.0,
        "ice_servers": ice_servers(st).await?,
    }))
}

pub async fn get_settings(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    Ok(Json(settings_json(&st).await?))
}

#[derive(Deserialize)]
struct RelayInput {
    host: String,
    port: u16,
    #[serde(default)]
    username: String,
    password: Option<String>,
    security: Security,
}

fn valid_ice(v: &Value) -> bool {
    let urls_ok = |u: &Value| match u {
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty() && a.iter().all(|x| x.as_str().is_some_and(|s| !s.is_empty())),
        _ => false,
    };
    v.as_array().is_some_and(|a| a.len() <= 20 && a.iter().all(|s| s.get("urls").is_some_and(urls_ok)))
}

/// Partial body: only what's included changes. `relay: null` removes the saved relay.
pub async fn put_settings(State(st): State<AppState>, _a: AdminUser, Json(b): Json<Value>) -> ApiResult<Json<Value>> {
    if let Some(r) = b.get("relay") {
        if r.is_null() {
            settings::remove(&st.db, settings::RELAY).await?;
        } else {
            let r: RelayInput = serde_json::from_value(r.clone()).map_err(|e| bad(format!("Invalid outgoing server: {e}")))?;
            let host = r.host.trim().to_lowercase();
            if host.is_empty() || host.contains(char::is_whitespace) || host.contains('/') {
                return Err(bad("Enter the SMTP server, for example email-smtp.eu-west-1.amazonaws.com"));
            }
            if r.port == 0 {
                return Err(bad("The port isn't valid"));
            }
            let password = match r.password.filter(|p| !p.is_empty()) {
                Some(p) => p,
                None => settings::relay(&st.db).await?.map(|old| old.password).unwrap_or_default(),
            };
            let relay = Relay { host, port: r.port, username: r.username.trim().to_string(), password, security: r.security };
            settings::set(&st.db, settings::RELAY, &relay).await?;
        }
    }
    if let Some(m) = b.get("inbound_mode") {
        let mode: InboundMode = serde_json::from_value(m.clone()).map_err(|_| bad("Invalid receiving mode"))?;
        settings::set(&st.db, settings::INBOUND_MODE, &mode).await?;
    }
    if let Some(ice) = b.get("ice_servers") {
        if !valid_ice(ice) {
            return Err(bad("ICE servers must be a list of objects with “urls”, e.g. [{\"urls\":\"stun:stun.cloudflare.com:3478\"}]"));
        }
        settings::set(&st.db, settings::ICE_SERVERS, ice).await?;
    }
    Ok(Json(settings_json(&st).await?))
}

#[derive(Deserialize)]
pub struct RelayTest {
    to: String,
}

pub async fn relay_test(State(st): State<AppState>, AdminUser(me): AdminUser, Json(b): Json<RelayTest>) -> ApiResult<Json<Value>> {
    let to = util::normalize_address(&b.to);
    if !to.contains('@') || to.contains(char::is_whitespace) {
        return Err(bad("Enter a valid email address"));
    }
    let oauth = settings::relay(&st.db).await?.is_some_and(|r| r.username == crate::cloudflare::OAUTH_RELAY_USER);
    let transport = send::relay_transport(&st.ing)
        .await
        .map_err(|e| bad(format!("The outgoing server configuration isn't valid: {e}")))?
        .ok_or_else(|| bad("No outgoing server configured"))?;
    let msg = Message::builder()
        .from(
            format!("{} <{}>", util::header_safe(&me.name).replace(['<', '>', '"'], ""), me.email)
                .parse()
                .map_err(|_| bad("Your address isn't valid as a sender"))?,
        )
        .to(to.parse().map_err(|_| bad("Enter a valid email address"))?)
        .subject("RustMail sending test")
        .header(ContentType::TEXT_PLAIN)
        .body(format!("If you're reading this, RustMail's outgoing server works.\n\nSent from {} by {}.", st.cfg.base_url, me.email))
        .map_err(|e| bad(e.to_string()))?;
    if oauth {
        crate::cloudflare::deliver(&st.db, &st.cfg.cloudflare_api, &me.email, std::slice::from_ref(&to), msg.formatted())
            .await
            .map_err(|e| bad(format!("The outgoing server replied: {e}")))?;
        return Ok(ok());
    }
    transport.send(msg).await.map_err(|e| bad(format!("The outgoing server replied: {e}")))?;
    Ok(ok())
}

pub async fn rotate_inbound_secret(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    let s = settings::new_secret();
    settings::set(&st.db, settings::INBOUND_SECRET, &s).await?;
    Ok(Json(json!({"inbound_secret": s})))
}

// ---------- Cola ----------

async fn queue_counts(st: &AppState) -> ApiResult<(i64, i64)> {
    Ok(sqlx::query_as("SELECT (SELECT COUNT(*) FROM jobs WHERE status = 'queued'), (SELECT COUNT(*) FROM jobs WHERE status = 'dead')")
        .fetch_one(&st.db)
        .await?)
}

#[derive(Serialize, sqlx::FromRow)]
pub struct JobRow {
    id: String,
    kind: String,
    status: String,
    attempts: i64,
    last_error: Option<String>,
    run_at: i64,
    created_at: i64,
    updated_at: i64,
}

pub async fn queue(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    let (pending, dead) = queue_counts(&st).await?;
    let jobs: Vec<JobRow> = sqlx::query_as(
        "SELECT id, kind, status, attempts, last_error, run_at, created_at, GREATEST(created_at, COALESCE(locked_until - 300, 0)) AS updated_at
         FROM jobs WHERE status != 'done' ORDER BY (status = 'dead') DESC, run_at DESC LIMIT 100",
    )
    .fetch_all(&st.db)
    .await?;
    Ok(Json(json!({"pending": pending, "dead": dead, "jobs": jobs})))
}

pub async fn retry_job(State(st): State<AppState>, _a: AdminUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let n =
        sqlx::query(
            "UPDATE jobs SET status = 'queued', attempts = 0, run_at = $1, locked_until = NULL, expires_at = NULL WHERE id = $2 AND status = 'dead'",
        )
            .bind(util::now())
            .bind(&id)
            .execute(&st.db)
            .await?
            .rows_affected();
    if n == 0 {
        return Err(not_found("There's no failed job with that id"));
    }
    Ok(ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relay_url_host() {
        assert_eq!(
            url_host("smtps://AKIA:secreto@email-smtp.eu-west-1.amazonaws.com:465").as_deref(),
            Some("email-smtp.eu-west-1.amazonaws.com")
        );
        assert_eq!(url_host("smtp://smtp.resend.com:587?tls=required").as_deref(), Some("smtp.resend.com"));
        assert_eq!(url_host("smtp://p@ss:w@rd@host.com").as_deref(), Some("host.com"));
        assert!(valid_ice(
            &json!([{"urls": "stun:stun.cloudflare.com:3478"}, {"urls": ["turn:t.example.com"], "username": "u", "credential": "c"}])
        ));
        assert!(!valid_ice(&json!([{"url": "stun:x"}])));
        assert!(!valid_ice(&json!({"urls": "stun:x"})));
    }
}
