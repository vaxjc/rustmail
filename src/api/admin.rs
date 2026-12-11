//! Administración: dominios (con comprobación DNS), usuarios, alias/listas, envío y recepción, cola.
//! Todo exige `AdminUser`.

use super::{bad, conflict, not_found, ok, AdminUser, ApiResult, AppState};
use crate::{
    directory::Directory,
    dns,
    send,
    settings::{self, InboundMode, Relay, Security},
    users, util,
};
use axum::{
    extract::{Path, State},
    Json,
};
use lettre::{message::header::ContentType, AsyncTransport, Message};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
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
         FROM domains d WHERE d.id = ?",
    )
    .bind(id)
    .fetch_optional(&st.db)
    .await?
    .ok_or_else(|| not_found("Ese dominio no existe"))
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
        return Err(bad("Escribe un dominio válido, por ejemplo empresa.com"));
    }
    if Directory::new(st.db.clone()).domain_id(&name).await?.is_some() {
        return Err(conflict(format!("El dominio {name} ya está dado de alta")));
    }
    let id = util::new_id("dom");
    sqlx::query("INSERT INTO domains (id, name, created_at) VALUES (?, ?, ?)")
        .bind(&id)
        .bind(&name)
        .bind(util::now())
        .execute(&st.db)
        .await?;
    Ok(Json(json!({"domain": domain_by_id(&st, &id).await?})))
}

/// Cambio parcial: sin `catch_all` no se toca; `null` o `""` lo quita; un correo lo fija.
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
        Some(email) => Some(
            users::user_by_email(&st.db, email)
                .await?
                .ok_or_else(|| bad(format!("No hay ningún usuario {email}")))?
                .id,
        ),
        None => None,
    };
    sqlx::query("UPDATE domains SET catch_all_user_id = ? WHERE id = ?").bind(user_id).bind(&id).execute(&st.db).await?;
    Ok(Json(json!({"domain": domain_by_id(&st, &id).await?})))
}

pub async fn delete_domain(State(st): State<AppState>, _a: AdminUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let d = domain_by_id(&st, &id).await?;
    let (mailboxes, aliases): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM mailboxes WHERE domain_id = ?1), (SELECT COUNT(*) FROM aliases WHERE domain_id = ?1)",
    )
    .bind(&id)
    .fetch_one(&st.db)
    .await?;
    if mailboxes > 0 || aliases > 0 {
        return Err(conflict(format!(
            "{} aún tiene {mailboxes} cuenta(s) y {aliases} alias. Elimínalos antes de borrar el dominio.",
            d.name
        )));
    }
    sqlx::query("DELETE FROM domains WHERE id = ?").bind(&id).execute(&st.db).await?;
    Ok(ok())
}

/// Host del relay de `RUSTMAIL_RELAY_URL` (`smtps://usuario:clave@host:465`).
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
    // Entrega directa: DKIM propio (TXT) y SPF con la IP de este servidor (ver crate::direct_send).
    if crate::direct_send::send_mode(&st.db).await? == crate::direct_send::SendMode::Direct {
        if let Ok(net) = crate::direct_send::net::SystemNet::new() {
            let s = crate::direct_send::direct_settings(&st.db).await?;
            let ip = crate::direct_send::readiness::sending_ip(&net, &s, &st.cfg.hostname).await;
            crate::direct_send::readiness::adjust_domain_records(&st.db, &net, &d.name, ip, &mut records).await?;
        }
    }
    // Cifrado de la entrada: MTA-STS, TLS-RPT y DANE (solo si hay algo que comprobar).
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
    /// Foto de perfil (`/api/users/{id}/avatar?v=…`) o `null`.
    avatar_url: Option<String>,
}

async fn user_row(st: &AppState, id: &str) -> ApiResult<AdminUserRow> {
    sqlx::query_as(
        "SELECT u.id, u.email, u.name, u.is_admin, u.disabled, u.created_at, u.last_login_at,
            (SELECT COUNT(*) FROM messages m WHERE m.mailbox_id = u.mailbox_id) AS message_count,
            (SELECT '/api/users/' || a.user_id || '/avatar?v=' || a.version FROM user_avatars a WHERE a.user_id = u.id) AS avatar_url
         FROM users u WHERE u.id = ?",
    )
    .bind(id)
    .fetch_optional(&st.db)
    .await?
    .ok_or_else(|| not_found("Ese usuario no existe"))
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

/// Dirección nueva (usuario o alias): válida, de un dominio nuestro y libre.
async fn check_new_address(st: &AppState, raw: &str) -> ApiResult<(String, String)> {
    let addr = util::normalize_address(raw);
    if !util::valid_address(&addr) {
        return Err(bad("La dirección no es válida (usa letras, números, punto, guion o +)"));
    }
    let domain = util::domain_of(&addr).unwrap_or_default();
    let dir = Directory::new(st.db.clone());
    let Some(domain_id) = dir.domain_id(&domain).await? else {
        return Err(bad(format!("El dominio {domain} no está dado de alta. Añádelo en Dominios.")));
    };
    if dir.address_taken(&addr).await? {
        return Err(conflict(format!("{addr} ya existe (como cuenta o como alias)")));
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
        return Err(bad("Escribe el nombre"));
    }
    users::check_password(&b.password).map_err(|e| bad(e.to_string()))?;
    let u = users::create_user(&st.db, &email, &b.name, &b.password).await?;
    if b.is_admin {
        sqlx::query("UPDATE users SET is_admin = 1 WHERE id = ?").bind(&u.id).execute(&st.db).await?;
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
        return Err(bad("No puedes quitarte el rol de administrador ni desactivar tu propia cuenta"));
    }
    if let Some(name) = &b.name {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 100 {
            return Err(bad("El nombre debe tener entre 1 y 100 caracteres"));
        }
    }
    if let Some(p) = &b.password {
        users::check_password(p).map_err(|e| bad(e.to_string()))?;
    }
    if let Some(name) = &b.name {
        sqlx::query("UPDATE users SET name = ? WHERE id = ?").bind(name.trim()).bind(&id).execute(&st.db).await?;
    }
    if let Some(v) = b.is_admin {
        sqlx::query("UPDATE users SET is_admin = ? WHERE id = ?").bind(v).bind(&id).execute(&st.db).await?;
    }
    if let Some(v) = b.disabled {
        sqlx::query("UPDATE users SET disabled = ? WHERE id = ?").bind(v).bind(&id).execute(&st.db).await?;
        if v {
            users::revoke_sessions(&st.db, &id, None).await?;
        }
    }
    if let Some(p) = &b.password {
        users::set_password(&st.db, &id, p).await?;
        // Bóveda/PGP: la clave envuelta con la contraseña anterior ya no se abre; queda la frase de recuperación.
        crate::vault::on_admin_password_reset(&st.db, &id).await?;
        if id != me.id {
            users::revoke_sessions(&st.db, &id, None).await?;
        }
    }
    Ok(Json(json!({"user": user_row(&st, &id).await?})))
}

pub async fn delete_user(State(st): State<AppState>, AdminUser(me): AdminUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    if id == me.id {
        return Err(bad("No puedes eliminar tu propia cuenta"));
    }
    let mailbox_id: Option<String> = sqlx::query_scalar("SELECT mailbox_id FROM users WHERE id = ?")
        .bind(&id)
        .fetch_optional(&st.db)
        .await?;
    let Some(mailbox_id) = mailbox_id else {
        return Err(not_found("Ese usuario no existe"));
    };
    // La foto vive en el almacén de blobs: la fila se va en cascada, el blob se borra aquí.
    crate::avatars::remove(&st.db, &st.ing.blobs, &id).await?;
    // Borrar el buzón arrastra (ON DELETE CASCADE) al usuario, su correo, sesiones, eventos y salas.
    sqlx::query("DELETE FROM mailboxes WHERE id = ?").bind(&mailbox_id).execute(&st.db).await?;
    Ok(ok())
}

// ---------- Alias y listas ----------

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
         WHERE ?1 IS NULL OR a.id = ?1 ORDER BY a.address, u.email",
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

/// Emails de destino → ids de usuario. Todos deben existir.
async fn resolve_targets(st: &AppState, targets: &[String]) -> ApiResult<Vec<String>> {
    if targets.is_empty() {
        return Err(bad("Elige al menos un destinatario"));
    }
    if targets.len() > 500 {
        return Err(bad("Demasiados destinatarios"));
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
        return Err(bad(format!("No existen estos usuarios: {}", missing.join(", "))));
    }
    Ok(ids)
}

async fn set_targets(st: &AppState, alias_id: &str, ids: &[String]) -> ApiResult<()> {
    let mut tx = st.db.begin().await?;
    sqlx::query("DELETE FROM alias_targets WHERE alias_id = ?").bind(alias_id).execute(&mut *tx).await?;
    for uid in ids {
        sqlx::query("INSERT INTO alias_targets (alias_id, user_id) VALUES (?, ?)").bind(alias_id).bind(uid).execute(&mut *tx).await?;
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
    sqlx::query("INSERT INTO aliases (id, domain_id, address, created_at) VALUES (?, ?, ?, ?)")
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
        return Err(not_found("Ese alias no existe"));
    }
    let ids = resolve_targets(&st, &b.targets).await?;
    set_targets(&st, &id, &ids).await?;
    Ok(Json(json!({"alias": aliases(&st, Some(&id)).await?.pop()})))
}

pub async fn delete_alias(State(st): State<AppState>, _a: AdminUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let n = sqlx::query("DELETE FROM aliases WHERE id = ?").bind(&id).execute(&st.db).await?.rows_affected();
    if n == 0 {
        return Err(not_found("Ese alias no existe"));
    }
    Ok(ok())
}

// ---------- Envío y recepción ----------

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
    let relay = settings::relay(&st.db).await?.map(|r| {
        json!({"host": r.host, "port": r.port, "username": r.username, "security": r.security, "has_password": !r.password.is_empty()})
    });
    let relay = match (relay, st.ing.relay_url.as_deref()) {
        (Some(r), _) => Some(r),
        // Configurado por entorno: se muestra el host, nunca la URL (lleva la contraseña).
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

/// Cuerpo parcial: solo cambia lo que viene. `relay: null` quita el relay guardado.
pub async fn put_settings(State(st): State<AppState>, _a: AdminUser, Json(b): Json<Value>) -> ApiResult<Json<Value>> {
    if let Some(r) = b.get("relay") {
        if r.is_null() {
            settings::remove(&st.db, settings::RELAY).await?;
        } else {
            let r: RelayInput = serde_json::from_value(r.clone()).map_err(|e| bad(format!("Servidor de envío inválido: {e}")))?;
            let host = r.host.trim().to_lowercase();
            if host.is_empty() || host.contains(char::is_whitespace) || host.contains('/') {
                return Err(bad("Escribe el servidor SMTP, por ejemplo email-smtp.eu-west-1.amazonaws.com"));
            }
            if r.port == 0 {
                return Err(bad("El puerto no es válido"));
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
        let mode: InboundMode = serde_json::from_value(m.clone()).map_err(|_| bad("Modo de recepción inválido"))?;
        settings::set(&st.db, settings::INBOUND_MODE, &mode).await?;
    }
    if let Some(ice) = b.get("ice_servers") {
        if !valid_ice(ice) {
            return Err(bad("Los servidores ICE deben ser una lista de objetos con «urls», p. ej. [{\"urls\":\"stun:stun.cloudflare.com:3478\"}]"));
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
        return Err(bad("Escribe una dirección de correo válida"));
    }
    let transport = send::relay_transport(&st.ing)
        .await
        .map_err(|e| bad(format!("La configuración del servidor de envío no es válida: {e}")))?
        .ok_or_else(|| bad("No hay servidor de envío configurado"))?;
    let msg = Message::builder()
        .from(format!("{} <{}>", util::header_safe(&me.name).replace(['<', '>', '"'], ""), me.email).parse().map_err(|_| bad("Tu dirección no es válida como remitente"))?)
        .to(to.parse().map_err(|_| bad("Escribe una dirección de correo válida"))?)
        .subject("Prueba de envío de RustMail")
        .header(ContentType::TEXT_PLAIN)
        .body(format!(
            "Si lees esto, el servidor de envío de RustMail funciona.\n\nEnviado desde {} por {}.",
            st.cfg.base_url, me.email
        ))
        .map_err(|e| bad(e.to_string()))?;
    transport.send(msg).await.map_err(|e| bad(format!("El servidor de envío respondió: {e}")))?;
    Ok(ok())
}

pub async fn rotate_inbound_secret(State(st): State<AppState>, _a: AdminUser) -> ApiResult<Json<Value>> {
    let s = settings::new_secret();
    settings::set(&st.db, settings::INBOUND_SECRET, &s).await?;
    Ok(Json(json!({"inbound_secret": s})))
}

// ---------- Cola ----------

async fn queue_counts(st: &AppState) -> ApiResult<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM jobs WHERE status = 'queued'), (SELECT COUNT(*) FROM jobs WHERE status = 'dead')",
    )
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
        "SELECT id, kind, status, attempts, last_error, run_at, created_at, MAX(created_at, COALESCE(locked_until - 300, 0)) AS updated_at
         FROM jobs WHERE status != 'done' ORDER BY (status = 'dead') DESC, run_at DESC LIMIT 100",
    )
    .fetch_all(&st.db)
    .await?;
    Ok(Json(json!({"pending": pending, "dead": dead, "jobs": jobs})))
}

pub async fn retry_job(State(st): State<AppState>, _a: AdminUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let n = sqlx::query(
        "UPDATE jobs SET status = 'queued', attempts = 0, run_at = ?, locked_until = NULL WHERE id = ? AND status = 'dead'",
    )
    .bind(util::now())
    .bind(&id)
    .execute(&st.db)
    .await?
    .rows_affected();
    if n == 0 {
        return Err(not_found("No hay ningún trabajo fallido con ese id"));
    }
    Ok(ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relay_url_host() {
        assert_eq!(url_host("smtps://AKIA:secreto@email-smtp.eu-west-1.amazonaws.com:465").as_deref(), Some("email-smtp.eu-west-1.amazonaws.com"));
        assert_eq!(url_host("smtp://smtp.resend.com:587?tls=required").as_deref(), Some("smtp.resend.com"));
        assert_eq!(url_host("smtp://p@ss:w@rd@host.com").as_deref(), Some("host.com"));
        assert!(valid_ice(&json!([{"urls": "stun:stun.cloudflare.com:3478"}, {"urls": ["turn:t.example.com"], "username": "u", "credential": "c"}])));
        assert!(!valid_ice(&json!([{"url": "stun:x"}])));
        assert!(!valid_ice(&json!({"urls": "stun:x"})));
    }
}
