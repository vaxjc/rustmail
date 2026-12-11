//! Seguridad del inicio de sesión.
//!
//! - Verificación en dos pasos con app de autenticación (TOTP, RFC 6238: SHA-1, 6 cifras, 30 s,
//!   ±1 paso de margen y sin reutilizar un código dentro de su ventana).
//! - Códigos de recuperación de un solo uso (solo su SHA-256 en la BD).
//! - Llaves de acceso (WebAuthn, con `webauthn-rs`): estado de cada ceremonia en la BD.
//! - Inicio de sesión pendiente: tras la contraseña, un token de 5 minutos que *no* es una sesión.
//! - Dispositivos de confianza (30 días), límites de intentos por cuenta y por IP, política de la
//!   organización, detalle de las sesiones y registro de eventos de seguridad.

use crate::{
    auth::AuthVerdict,
    db::Db,
    ingest::{self, Ingestor, StoreOpts},
    rules, settings,
    smtp::InboundJob,
    users::{self, User},
    util,
};
use base64::Engine as _;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use webauthn_rs::prelude::{Passkey, Url, Uuid, Webauthn, WebauthnBuilder};

/// Vida del inicio de sesión pendiente (contraseña correcta, falta el segundo paso).
pub const PENDING_SECS: i64 = 5 * 60;
/// Intentos de segundo paso por inicio de sesión pendiente; después hay que repetir la contraseña.
pub const PENDING_MAX_ATTEMPTS: i64 = 5;
pub const TRUST_DAYS: i64 = 30;
pub const CEREMONY_SECS: i64 = 5 * 60;
pub const RECOVERY_CODES: usize = 10;
/// Ventana de los límites de intentos.
pub const THROTTLE_WINDOW: i64 = 15 * 60;
pub const MAX_ACCOUNT_FAILURES: i64 = 10;
pub const MAX_IP_FAILURES: i64 = 50;
pub const POLICY_KEY: &str = "security_policy";
pub const DEFAULT_GRACE_DAYS: i64 = 7;
/// Un alta de TOTP sin confirmar caduca a los 15 minutos.
const TOTP_PENDING_SECS: i64 = 15 * 60;
const TOTP_STEP: i64 = 30;
const ISSUER: &str = "RustMail";

pub const ENROL_REQUIRED_MSG: &str =
    "Tu organización exige la verificación en dos pasos. Actívala en Configuración de la cuenta → Seguridad para continuar.";

pub fn sha256_hex(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}

pub fn random_token() -> String {
    let bytes: [u8; 32] = rand::random();
    hex::encode(bytes)
}

// ---------- Base32 (RFC 4648, sin relleno) ----------

const B32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

pub fn base32_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(5) * 8);
    let (mut buf, mut bits) = (0u64, 0u32);
    for &b in data {
        buf = (buf << 8) | u64::from(b);
        bits += 8;
        while bits >= 5 {
            out.push(B32[((buf >> (bits - 5)) & 31) as usize] as char);
            bits -= 5;
        }
        buf &= (1 << bits) - 1;
    }
    if bits > 0 {
        out.push(B32[((buf << (5 - bits)) & 31) as usize] as char);
    }
    out
}

pub fn base32_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut buf, mut bits) = (0u64, 0u32);
    for c in s.chars().filter(|c| !c.is_whitespace() && *c != '=' && *c != '-') {
        let v = B32.iter().position(|&x| x as char == c.to_ascii_uppercase())? as u64;
        buf = (buf << 5) | v;
        bits += 5;
        if bits >= 8 {
            out.push((buf >> (bits - 8)) as u8);
            bits -= 8;
            buf &= (1 << bits) - 1;
        }
    }
    Some(out)
}

// ---------- TOTP ----------

/// Código de 6 cifras para un paso de 30 s.
pub fn totp_at(secret: &[u8], step: i64) -> u32 {
    let mut mac = <Hmac<sha1::Sha1> as Mac>::new_from_slice(secret).expect("HMAC admite cualquier longitud de clave");
    mac.update(&(step as u64).to_be_bytes());
    let h = mac.finalize().into_bytes();
    let off = (h[19] & 0x0f) as usize;
    let bin = (u32::from(h[off]) & 0x7f) << 24 | u32::from(h[off + 1]) << 16 | u32::from(h[off + 2]) << 8 | u32::from(h[off + 3]);
    bin % 1_000_000
}

pub fn totp_step(now: i64) -> i64 {
    now.div_euclid(TOTP_STEP)
}

/// Solo cifras; acepta espacios o guiones («123 456»).
fn clean_code(code: &str) -> Option<u32> {
    let digits: String = code.chars().filter(|c| !c.is_whitespace() && *c != '-').collect();
    if digits.len() != 6 || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// Paso que coincide con el código (actual, anterior o siguiente) o `None`.
pub fn totp_match(secret: &[u8], code: &str, now: i64) -> Option<i64> {
    let code = clean_code(code)?;
    let step = totp_step(now);
    // Se calculan los tres siempre: el tiempo no depende de cuál coincide.
    let mut found = None;
    for s in [step - 1, step, step + 1] {
        if totp_at(secret, s) == code && found.is_none() {
            found = Some(s);
        }
    }
    found
}

fn pct(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~@".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn otpauth_uri(secret_b32: &str, email: &str) -> String {
    format!(
        "otpauth://totp/{}:{}?secret={secret_b32}&issuer={}&algorithm=SHA1&digits=6&period=30",
        pct(ISSUER),
        pct(email),
        pct(ISSUER)
    )
}

/// El URI `otpauth://` como QR en SVG (se pinta en el navegador tal cual).
pub fn qr_svg(data: &str) -> anyhow::Result<String> {
    use qrcode::{render::svg, EcLevel, QrCode};
    let code = QrCode::with_error_correction_level(data.as_bytes(), EcLevel::M)?;
    Ok(code
        .render::<svg::Color<'_>>()
        .min_dimensions(200, 200)
        .quiet_zone(true)
        .dark_color(svg::Color("#000000"))
        .light_color(svg::Color("#ffffff"))
        .build())
}

// ---------- Política de la organización ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Policy {
    /// «Exigir verificación en dos pasos».
    pub require_mfa: bool,
    /// Días para activarla desde que se exige (o desde que se crea la cuenta, si es posterior).
    pub grace_days: i64,
    /// Cuándo se activó la exigencia.
    pub enabled_at: Option<i64>,
}

impl Default for Policy {
    fn default() -> Self {
        Self { require_mfa: false, grace_days: DEFAULT_GRACE_DAYS, enabled_at: None }
    }
}

pub async fn policy(db: &Db) -> anyhow::Result<Policy> {
    Ok(settings::get(db, POLICY_KEY).await?.unwrap_or_default())
}

pub async fn set_policy(db: &Db, require_mfa: bool, grace_days: i64) -> anyhow::Result<Policy> {
    let old = policy(db).await?;
    let enabled_at = match (require_mfa, old.require_mfa) {
        (true, true) => old.enabled_at.or(Some(util::now())),
        (true, false) => Some(util::now()),
        (false, _) => None,
    };
    let p = Policy { require_mfa, grace_days, enabled_at };
    settings::set(db, POLICY_KEY, &p).await?;
    Ok(p)
}

// ---------- Estado del usuario ----------

#[derive(Debug, Clone, Serialize)]
pub struct MfaStatus {
    pub totp: bool,
    pub totp_enabled_at: Option<i64>,
    pub passkeys: i64,
    pub recovery_remaining: i64,
    pub recovery_generated_at: Option<i64>,
}

impl MfaStatus {
    /// Tiene algún segundo factor (app de autenticación o llave de acceso).
    pub fn enabled(&self) -> bool {
        self.totp || self.passkeys > 0
    }
}

pub async fn status(db: &Db, user_id: &str) -> anyhow::Result<MfaStatus> {
    let (totp_enabled_at, recovery_generated_at, passkeys, recovery_remaining): (Option<i64>, Option<i64>, i64, i64) = sqlx::query_as(
        "SELECT (SELECT totp_enabled_at FROM user_security WHERE user_id = ? AND totp_secret IS NOT NULL),
                (SELECT recovery_generated_at FROM user_security WHERE user_id = ?),
                (SELECT COUNT(*) FROM passkeys WHERE user_id = ?),
                (SELECT COUNT(*) FROM recovery_codes WHERE user_id = ? AND used_at IS NULL)",
    )
    .bind(user_id)
    .bind(user_id)
    .bind(user_id)
    .bind(user_id)
    .fetch_one(db)
    .await?;
    Ok(MfaStatus { totp: totp_enabled_at.is_some(), totp_enabled_at, passkeys, recovery_remaining, recovery_generated_at })
}

#[derive(Debug, Clone, Serialize)]
pub struct Enrolment {
    /// La organización exige la verificación en dos pasos y este usuario no la tiene.
    pub required: bool,
    /// Fin del periodo de gracia.
    pub deadline: Option<i64>,
    /// Periodo de gracia agotado: solo puede activar la verificación (o cerrar sesión).
    pub blocked: bool,
}

pub async fn enrolment_with(db: &Db, user_id: &str, p: &Policy) -> anyhow::Result<Enrolment> {
    let none = Enrolment { required: false, deadline: None, blocked: false };
    if !p.require_mfa || status(db, user_id).await?.enabled() {
        return Ok(none);
    }
    let created: Option<i64> = sqlx::query_scalar("SELECT created_at FROM users WHERE id = ?").bind(user_id).fetch_optional(db).await?;
    let start = p.enabled_at.unwrap_or(0).max(created.unwrap_or(0));
    let deadline = start + p.grace_days.max(0) * 86400;
    Ok(Enrolment { required: true, deadline: Some(deadline), blocked: util::now() >= deadline })
}

pub async fn enrolment(db: &Db, user_id: &str) -> anyhow::Result<Enrolment> {
    enrolment_with(db, user_id, &policy(db).await?).await
}

/// Fila de `user_security` (se crea la primera vez) → identificador WebAuthn del usuario.
pub async fn webauthn_id(db: &Db, user_id: &str) -> anyhow::Result<Uuid> {
    let mut bytes: [u8; 16] = rand::random();
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    sqlx::query("INSERT INTO user_security (user_id, webauthn_id) VALUES (?, ?) ON CONFLICT(user_id) DO NOTHING")
        .bind(user_id)
        .bind(Uuid::from_bytes(bytes).to_string())
        .execute(db)
        .await?;
    let id: String = sqlx::query_scalar("SELECT webauthn_id FROM user_security WHERE user_id = ?").bind(user_id).fetch_one(db).await?;
    Ok(Uuid::parse_str(&id)?)
}

pub async fn user_by_id(db: &Db, user_id: &str) -> anyhow::Result<Option<User>> {
    Ok(sqlx::query_as("SELECT id, email, name, is_admin, mailbox_id FROM users WHERE id = ? AND disabled = 0")
        .bind(user_id)
        .fetch_optional(db)
        .await?)
}

// ---------- App de autenticación ----------

/// Propósito (AAD) del cifrado de `totp_secret` y `totp_pending` (el mismo: confirmar copia uno en otro).
pub fn totp_purpose(user_id: &str) -> String {
    format!("totp:{user_id}")
}

/// Empieza el alta: secreto nuevo (pendiente hasta confirmarlo con un código). Devuelve el secreto en base32.
pub async fn totp_start(db: &Db, user_id: &str) -> anyhow::Result<String> {
    webauthn_id(db, user_id).await?;
    let secret: [u8; 20] = rand::random();
    let b32 = base32_encode(&secret);
    // El secreto se guarda cifrado (`enc:v1:`, ver crate::crypto::secret); en claro solo vuelve al usuario.
    let stored = crate::crypto::secret::seal(db, &totp_purpose(user_id), &b32).await?;
    sqlx::query("UPDATE user_security SET totp_pending = ?, totp_pending_at = ? WHERE user_id = ?")
        .bind(&stored)
        .bind(util::now())
        .bind(user_id)
        .execute(db)
        .await?;
    Ok(b32)
}

/// Confirma el alta con un código de la app. `true` si queda activada.
pub async fn totp_confirm(db: &Db, user_id: &str, code: &str) -> anyhow::Result<bool> {
    let row: Option<(Option<String>, Option<i64>)> =
        sqlx::query_as("SELECT totp_pending, totp_pending_at FROM user_security WHERE user_id = ?").bind(user_id).fetch_optional(db).await?;
    let Some((Some(pending), Some(at))) = row else { return Ok(false) };
    let now = util::now();
    if now - at > TOTP_PENDING_SECS {
        return Ok(false);
    }
    let plain = crate::crypto::secret::open(db, &totp_purpose(user_id), &pending).await?;
    let Some(secret) = base32_decode(&plain) else { return Ok(false) };
    let Some(step) = totp_match(&secret, code, now) else { return Ok(false) };
    let n = sqlx::query(
        "UPDATE user_security SET totp_secret = totp_pending, totp_enabled_at = ?, totp_last_step = ?, totp_pending = NULL, totp_pending_at = NULL
         WHERE user_id = ? AND totp_pending = ?",
    )
    .bind(now)
    .bind(step)
    .bind(user_id)
    .bind(&pending)
    .execute(db)
    .await?
    .rows_affected();
    Ok(n == 1)
}

/// Comprueba un código de la app y lo «gasta»: el mismo paso (o uno anterior) ya no vale.
pub async fn totp_verify(db: &Db, user_id: &str, code: &str) -> anyhow::Result<bool> {
    let row: Option<(Option<String>, Option<i64>)> =
        sqlx::query_as("SELECT totp_secret, totp_last_step FROM user_security WHERE user_id = ?").bind(user_id).fetch_optional(db).await?;
    let Some((Some(secret), last)) = row else { return Ok(false) };
    let secret = crate::crypto::secret::open(db, &totp_purpose(user_id), &secret).await?;
    let Some(secret) = base32_decode(&secret) else { return Ok(false) };
    let Some(step) = totp_match(&secret, code, util::now()) else { return Ok(false) };
    if last.is_some_and(|l| step <= l) {
        return Ok(false);
    }
    // Atómico: dos peticiones con el mismo código no pueden ganar las dos.
    let n = sqlx::query("UPDATE user_security SET totp_last_step = ? WHERE user_id = ? AND (totp_last_step IS NULL OR totp_last_step < ?)")
        .bind(step)
        .bind(user_id)
        .bind(step)
        .execute(db)
        .await?
        .rows_affected();
    Ok(n == 1)
}

pub async fn totp_disable(db: &Db, user_id: &str) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE user_security SET totp_secret = NULL, totp_enabled_at = NULL, totp_last_step = NULL, totp_pending = NULL, totp_pending_at = NULL WHERE user_id = ?",
    )
    .bind(user_id)
    .execute(db)
    .await?;
    Ok(())
}

// ---------- Códigos de recuperación ----------

const RECOVERY_ALPHABET: &[u8] = b"23456789abcdefghjkmnpqrstuvwxyz";

fn recovery_hash(user_id: &str, code: &str) -> String {
    let norm: String = code.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_lowercase()).collect();
    sha256_hex(&format!("{user_id}:{norm}"))
}

fn new_recovery_code() -> String {
    let mut s = String::with_capacity(11);
    while s.len() < 11 {
        if s.len() == 5 {
            s.push('-');
            continue;
        }
        let b: u8 = rand::random();
        // Rechazo para no sesgar: 248 = 31 × 8.
        if b < 248 {
            s.push(RECOVERY_ALPHABET[(b % 31) as usize] as char);
        }
    }
    s
}

/// Genera 10 códigos nuevos (invalida los anteriores) y los devuelve en claro, por única vez.
pub async fn recovery_generate(db: &Db, user_id: &str) -> anyhow::Result<Vec<String>> {
    webauthn_id(db, user_id).await?;
    let codes: Vec<String> = (0..RECOVERY_CODES).map(|_| new_recovery_code()).collect();
    let mut tx = db.begin().await?;
    sqlx::query("DELETE FROM recovery_codes WHERE user_id = ?").bind(user_id).execute(&mut *tx).await?;
    for c in &codes {
        sqlx::query("INSERT OR IGNORE INTO recovery_codes (user_id, code_hash) VALUES (?, ?)")
            .bind(user_id)
            .bind(recovery_hash(user_id, c))
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("UPDATE user_security SET recovery_generated_at = ? WHERE user_id = ?").bind(util::now()).bind(user_id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(codes)
}

/// Gasta un código de recuperación. `true` si era válido y no se había usado.
pub async fn recovery_consume(db: &Db, user_id: &str, code: &str) -> anyhow::Result<bool> {
    if code.trim().is_empty() || code.len() > 64 {
        return Ok(false);
    }
    Ok(sqlx::query("UPDATE recovery_codes SET used_at = ? WHERE user_id = ? AND code_hash = ? AND used_at IS NULL")
        .bind(util::now())
        .bind(user_id)
        .bind(recovery_hash(user_id, code))
        .execute(db)
        .await?
        .rows_affected()
        == 1)
}

/// Sin ningún segundo factor ya no tienen sentido los códigos ni los dispositivos de confianza.
pub async fn clear_if_no_factor(db: &Db, user_id: &str) -> anyhow::Result<bool> {
    if status(db, user_id).await?.enabled() {
        return Ok(false);
    }
    sqlx::query("DELETE FROM recovery_codes WHERE user_id = ?").bind(user_id).execute(db).await?;
    sqlx::query("UPDATE user_security SET recovery_generated_at = NULL WHERE user_id = ?").bind(user_id).execute(db).await?;
    sqlx::query("DELETE FROM trusted_devices WHERE user_id = ?").bind(user_id).execute(db).await?;
    Ok(true)
}

/// Restablecimiento por un administrador (móvil perdido): quita todos los factores.
pub async fn reset_all(db: &Db, user_id: &str) -> anyhow::Result<()> {
    totp_disable(db, user_id).await?;
    sqlx::query("DELETE FROM passkeys WHERE user_id = ?").bind(user_id).execute(db).await?;
    sqlx::query("DELETE FROM pending_logins WHERE user_id = ?").bind(user_id).execute(db).await?;
    clear_if_no_factor(db, user_id).await?;
    Ok(())
}

// ---------- Inicio de sesión pendiente del segundo paso ----------

pub async fn pending_create(db: &Db, user_id: &str) -> anyhow::Result<String> {
    let token = random_token();
    let now = util::now();
    sqlx::query("DELETE FROM pending_logins WHERE expires_at <= ?").bind(now).execute(db).await?;
    sqlx::query("INSERT INTO pending_logins (token_hash, user_id, created_at, expires_at) VALUES (?, ?, ?, ?)")
        .bind(sha256_hex(&token))
        .bind(user_id)
        .bind(now)
        .bind(now + PENDING_SECS)
        .execute(db)
        .await?;
    Ok(token)
}

/// Usuario y estado WebAuthn del inicio de sesión pendiente, si sigue vivo.
pub async fn pending_get(db: &Db, token: &str) -> anyhow::Result<Option<(String, Option<String>)>> {
    Ok(sqlx::query_as("SELECT user_id, webauthn_state FROM pending_logins WHERE token_hash = ? AND expires_at > ? AND attempts < ?")
        .bind(sha256_hex(token))
        .bind(util::now())
        .bind(PENDING_MAX_ATTEMPTS)
        .fetch_optional(db)
        .await?)
}

pub async fn pending_set_webauthn(db: &Db, token: &str, state: &str) -> anyhow::Result<()> {
    sqlx::query("UPDATE pending_logins SET webauthn_state = ? WHERE token_hash = ?").bind(state).bind(sha256_hex(token)).execute(db).await?;
    Ok(())
}

/// Un intento fallido; al llegar al máximo el inicio de sesión pendiente desaparece.
pub async fn pending_fail(db: &Db, token: &str) -> anyhow::Result<()> {
    let h = sha256_hex(token);
    sqlx::query("UPDATE pending_logins SET attempts = attempts + 1, webauthn_state = NULL WHERE token_hash = ?").bind(&h).execute(db).await?;
    sqlx::query("DELETE FROM pending_logins WHERE token_hash = ? AND attempts >= ?").bind(&h).bind(PENDING_MAX_ATTEMPTS).execute(db).await?;
    Ok(())
}

/// Se borra al usarse: un token pendiente sirve para un único inicio de sesión.
pub async fn pending_take(db: &Db, token: &str) -> anyhow::Result<bool> {
    Ok(sqlx::query("DELETE FROM pending_logins WHERE token_hash = ?").bind(sha256_hex(token)).execute(db).await?.rows_affected() == 1)
}

// ---------- Dispositivos de confianza ----------

pub async fn trust_device(db: &Db, user_id: &str, user_agent: Option<&str>) -> anyhow::Result<String> {
    let token = random_token();
    let now = util::now();
    sqlx::query("DELETE FROM trusted_devices WHERE expires_at <= ?").bind(now).execute(db).await?;
    sqlx::query("INSERT INTO trusted_devices (token_hash, user_id, user_agent, created_at, expires_at) VALUES (?, ?, ?, ?, ?)")
        .bind(sha256_hex(&token))
        .bind(user_id)
        .bind(user_agent.map(|u| util::truncate_chars(u, 400)))
        .bind(now)
        .bind(now + TRUST_DAYS * 86400)
        .execute(db)
        .await?;
    Ok(token)
}

pub async fn is_trusted(db: &Db, user_id: &str, token: &str) -> anyhow::Result<bool> {
    Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM trusted_devices WHERE token_hash = ? AND user_id = ? AND expires_at > ?)")
        .bind(sha256_hex(token))
        .bind(user_id)
        .bind(util::now())
        .fetch_one(db)
        .await?)
}

pub async fn trusted_count(db: &Db, user_id: &str) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar("SELECT COUNT(*) FROM trusted_devices WHERE user_id = ? AND expires_at > ?")
        .bind(user_id)
        .bind(util::now())
        .fetch_one(db)
        .await?)
}

pub async fn revoke_trusted(db: &Db, user_id: &str) -> anyhow::Result<u64> {
    Ok(sqlx::query("DELETE FROM trusted_devices WHERE user_id = ?").bind(user_id).execute(db).await?.rows_affected())
}

/// Navegador conocido (cookie de dispositivo). Devuelve el token a guardar en la cookie y si es
/// la primera vez que se ve en esta cuenta (y no es el primer inicio de sesión de la cuenta).
pub async fn note_device(db: &Db, user_id: &str, device: Option<&str>) -> anyhow::Result<(String, bool)> {
    let token = device.filter(|d| d.len() == 64 && d.chars().all(|c| c.is_ascii_hexdigit())).map(str::to_string).unwrap_or_else(random_token);
    let h = sha256_hex(&token);
    let now = util::now();
    let known: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM known_devices WHERE user_id = ? AND device_hash = ?)")
        .bind(user_id)
        .bind(&h)
        .fetch_one(db)
        .await?;
    let any: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM known_devices WHERE user_id = ?)").bind(user_id).fetch_one(db).await?;
    sqlx::query(
        "INSERT INTO known_devices (user_id, device_hash, first_seen, last_seen) VALUES (?, ?, ?, ?)
         ON CONFLICT(user_id, device_hash) DO UPDATE SET last_seen = excluded.last_seen",
    )
    .bind(user_id)
    .bind(&h)
    .bind(now)
    .bind(now)
    .execute(db)
    .await?;
    Ok((token, !known && any))
}

/// ¿Hay ya una sesión abierta de esta cuenta desde el mismo navegador (mismo agente de usuario y
/// misma IP)? Sirve para no avisar de «dispositivo nuevo» cuando solo se borraron las cookies.
pub async fn seen_browser(db: &Db, user_id: &str, client: &ClientInfo) -> anyhow::Result<bool> {
    Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM sessions WHERE user_id = ? AND ip IS ? AND user_agent IS ? AND expires_at > ?)")
        .bind(user_id)
        // Se compara con la IP tal y como se habría guardado (NULL con «No registrar IPs»).
        .bind(crate::privacy::retention::storable_ip(db, client.ip.as_deref()).await)
        .bind(client.user_agent.as_deref())
        .bind(util::now())
        .fetch_one(db)
        .await?)
}

// ---------- Límites de intentos ----------

fn limit_for(key: &str) -> i64 {
    if key.starts_with("ip:") { MAX_IP_FAILURES } else { MAX_ACCOUNT_FAILURES }
}

pub fn account_key(email: &str) -> String {
    format!("acct:{}", util::normalize_address(email))
}

pub fn ip_key(ip: Option<&str>) -> Option<String> {
    ip.map(|i| format!("ip:{i}"))
}

/// ¿Alguna de las claves ha superado su límite en la ventana actual?
pub async fn throttled(db: &Db, keys: &[String]) -> anyhow::Result<bool> {
    let now = util::now();
    for k in keys {
        let row: Option<(i64, i64)> = sqlx::query_as("SELECT failures, window_start FROM auth_throttle WHERE key = ?").bind(k).fetch_optional(db).await?;
        if let Some((n, start)) = row {
            if now - start < THROTTLE_WINDOW && n >= limit_for(k) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

pub async fn record_failure(db: &Db, keys: &[String]) -> anyhow::Result<()> {
    let now = util::now();
    sqlx::query("DELETE FROM auth_throttle WHERE window_start <= ?").bind(now - THROTTLE_WINDOW).execute(db).await?;
    for k in keys {
        sqlx::query(
            "INSERT INTO auth_throttle (key, failures, window_start) VALUES (?, 1, ?)
             ON CONFLICT(key) DO UPDATE SET failures = failures + 1",
        )
        .bind(k)
        .bind(now)
        .execute(db)
        .await?;
    }
    Ok(())
}

pub async fn clear_failures(db: &Db, key: &str) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM auth_throttle WHERE key = ?").bind(key).execute(db).await?;
    Ok(())
}

// ---------- Eventos de seguridad ----------

#[derive(Debug, Clone, Default)]
pub struct ClientInfo {
    pub ip: Option<String>,
    pub user_agent: Option<String>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct SecurityEvent {
    pub kind: String,
    pub ip: Option<String>,
    pub user_agent: Option<String>,
    pub created_at: i64,
    pub by_admin: bool,
}

pub async fn record_event(db: &Db, user_id: &str, actor_id: Option<&str>, kind: &str, client: &ClientInfo) -> anyhow::Result<()> {
    sqlx::query("INSERT INTO security_events (user_id, actor_id, kind, ip, user_agent, created_at) VALUES (?, ?, ?, ?, ?, ?)")
        .bind(user_id)
        .bind(actor_id)
        .bind(kind)
        .bind(crate::privacy::retention::storable_ip(db, client.ip.as_deref()).await)
        .bind(client.user_agent.as_deref().map(|u| util::truncate_chars(u, 400)))
        .bind(util::now())
        .execute(db)
        .await?;
    Ok(())
}

pub async fn events(db: &Db, user_id: &str, limit: i64) -> anyhow::Result<Vec<SecurityEvent>> {
    Ok(sqlx::query_as(
        "SELECT kind, ip, user_agent, created_at, (actor_id IS NOT NULL AND actor_id != user_id) AS by_admin
         FROM security_events WHERE user_id = ? ORDER BY created_at DESC, id DESC LIMIT ?",
    )
    .bind(user_id)
    .bind(limit)
    .fetch_all(db)
    .await?)
}

// ---------- Sesiones ----------

/// Abre una sesión guardando de dónde y cómo se abrió.
pub async fn open_session(db: &Db, user_id: &str, client: &ClientInfo, method: &str) -> anyhow::Result<String> {
    let token = users::create_session(db, user_id).await?;
    sqlx::query("UPDATE sessions SET ip = ?, user_agent = ?, last_seen_at = ?, method = ? WHERE token_hash = ?")
        .bind(crate::privacy::retention::storable_ip(db, client.ip.as_deref()).await)
        .bind(client.user_agent.as_deref().map(|u| util::truncate_chars(u, 400)))
        .bind(util::now())
        .bind(method)
        .bind(sha256_hex(&token))
        .execute(db)
        .await?;
    Ok(token)
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionInfo {
    pub id: String,
    pub current: bool,
    pub created_at: i64,
    pub last_seen_at: Option<i64>,
    pub ip: Option<String>,
    pub browser: String,
    pub os: String,
    pub method: Option<String>,
}

pub async fn list_sessions(db: &Db, user_id: &str, current: Option<&str>) -> anyhow::Result<Vec<SessionInfo>> {
    let rows: Vec<(String, i64, Option<i64>, Option<String>, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT token_hash, created_at, last_seen_at, ip, user_agent, method FROM sessions
         WHERE user_id = ? AND expires_at > ? ORDER BY COALESCE(last_seen_at, created_at) DESC",
    )
    .bind(user_id)
    .bind(util::now())
    .fetch_all(db)
    .await?;
    let current = current.map(sha256_hex);
    Ok(rows
        .into_iter()
        .map(|(h, created_at, last_seen_at, ip, ua, method)| {
            let (browser, os) = describe_agent(ua.as_deref().unwrap_or(""));
            SessionInfo { id: h[..16].to_string(), current: current.as_deref() == Some(h.as_str()), created_at, last_seen_at, ip, browser, os, method }
        })
        .collect())
}

pub async fn revoke_session(db: &Db, user_id: &str, id: &str) -> anyhow::Result<bool> {
    if id.len() != 16 || !id.chars().all(|c| c.is_ascii_hexdigit()) {
        return Ok(false);
    }
    Ok(sqlx::query("DELETE FROM sessions WHERE user_id = ? AND substr(token_hash, 1, 16) = ?")
        .bind(user_id)
        .bind(id.to_ascii_lowercase())
        .execute(db)
        .await?
        .rows_affected()
        > 0)
}

/// Resultado de buscar la sesión de una cookie.
pub enum SessionLookup {
    None,
    User(User),
    /// La organización exige la verificación en dos pasos y el periodo de gracia terminó.
    Blocked,
}

/// Rutas que siguen abiertas para quien debe activar la verificación en dos pasos.
fn allowed_while_blocked(path: &str) -> bool {
    ["/auth/", "/account/security", "/account/sessions", "/setup"].iter().any(|p| path.starts_with(p))
}

/// Sesión de la cookie → usuario. Anota «visto por última vez» (resolución de un minuto) y aplica
/// la política de la organización. `path` sin el prefijo `/api`.
pub async fn session_user(db: &Db, token: &str, path: &str) -> anyhow::Result<SessionLookup> {
    let Some(user) = users::user_for_session(db, token).await? else { return Ok(SessionLookup::None) };
    let h = sha256_hex(token);
    let now = util::now();
    let seen: Option<Option<i64>> = sqlx::query_scalar("SELECT last_seen_at FROM sessions WHERE token_hash = ?").bind(&h).fetch_optional(db).await?;
    if seen.flatten().is_none_or(|t| now - t >= 60) {
        sqlx::query("UPDATE sessions SET last_seen_at = ? WHERE token_hash = ?").bind(now).bind(&h).execute(db).await?;
    }
    if !allowed_while_blocked(path) {
        let p = policy(db).await?;
        if p.require_mfa && enrolment_with(db, &user.id, &p).await?.blocked {
            return Ok(SessionLookup::Blocked);
        }
    }
    Ok(SessionLookup::User(user))
}

/// «Chrome», «macOS» a partir del User-Agent (lo justo para reconocer el dispositivo).
pub fn describe_agent(ua: &str) -> (String, String) {
    let browser = if ua.is_empty() {
        "Navegador desconocido"
    } else if ua.contains("Edg/") {
        "Edge"
    } else if ua.contains("OPR/") {
        "Opera"
    } else if ua.contains("Firefox/") {
        "Firefox"
    } else if ua.contains("Chrome/") || ua.contains("CriOS/") {
        "Chrome"
    } else if ua.contains("Safari/") {
        "Safari"
    } else if ua.starts_with("rustmail-cli") || ua.starts_with("orbita/") {
        // `orbita/…`: versiones anteriores de la CLI (antes de llamarse RustMail).
        "CLI rustmail-cli"
    } else {
        "Otro navegador"
    };
    let os = if ua.contains("iPhone") {
        "iPhone"
    } else if ua.contains("iPad") {
        "iPad"
    } else if ua.contains("Android") {
        "Android"
    } else if ua.contains("Mac OS X") || ua.contains("Macintosh") {
        "macOS"
    } else if ua.contains("Windows") {
        "Windows"
    } else if ua.contains("CrOS") {
        "ChromeOS"
    } else if ua.contains("Linux") {
        "Linux"
    } else {
        "Sistema desconocido"
    };
    (browser.to_string(), os.to_string())
}

// ---------- Llaves de acceso (WebAuthn) ----------

/// Relying party a partir de la URL pública. En `localhost` (y `*.localhost`) se admite cualquier
/// puerto, para desarrollo. `RUSTMAIL_WEBAUTHN_ORIGINS` añade orígenes extra (separados por comas).
pub fn webauthn(base_url: &str) -> anyhow::Result<Webauthn> {
    let url = Url::parse(base_url)?;
    let host = url.domain().ok_or_else(|| anyhow::anyhow!("las llaves de acceso necesitan un nombre de dominio en la URL pública"))?.to_string();
    let local = host == "localhost" || host.ends_with(".localhost");
    let mut b = WebauthnBuilder::new(&host, &url)?.rp_name(ISSUER).allow_any_port(local);
    let extra: Vec<Url> = crate::envvar::var("RUSTMAIL_WEBAUTHN_ORIGINS")
        .unwrap_or_default()
        .split(',')
        .filter(|s| !s.trim().is_empty())
        .filter_map(|s| Url::parse(s.trim()).ok())
        .collect();
    for o in &extra {
        b = b.append_allowed_origin(o);
    }
    Ok(b.build()?)
}

pub fn b64url(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// Guarda el estado de una ceremonia y devuelve el token que lleva el cliente.
pub async fn ceremony_put(db: &Db, kind: &str, user_id: Option<&str>, state: &str) -> anyhow::Result<String> {
    let token = random_token();
    let now = util::now();
    sqlx::query("DELETE FROM webauthn_ceremonies WHERE expires_at <= ?").bind(now).execute(db).await?;
    sqlx::query("INSERT INTO webauthn_ceremonies (id, kind, user_id, state, expires_at) VALUES (?, ?, ?, ?, ?)")
        .bind(sha256_hex(&token))
        .bind(kind)
        .bind(user_id)
        .bind(state)
        .bind(now + CEREMONY_SECS)
        .execute(db)
        .await?;
    Ok(token)
}

/// Recupera (y borra: un solo uso) el estado de una ceremonia del tipo y usuario indicados.
pub async fn ceremony_take(db: &Db, kind: &str, token: &str, user_id: Option<&str>) -> anyhow::Result<Option<String>> {
    Ok(sqlx::query_scalar("DELETE FROM webauthn_ceremonies WHERE id = ? AND kind = ? AND user_id IS ? AND expires_at > ? RETURNING state")
        .bind(sha256_hex(token))
        .bind(kind)
        .bind(user_id)
        .bind(util::now())
        .fetch_optional(db)
        .await?)
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct PasskeyInfo {
    pub id: String,
    pub name: String,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
}

pub async fn passkeys(db: &Db, user_id: &str) -> anyhow::Result<Vec<PasskeyInfo>> {
    Ok(sqlx::query_as("SELECT id, name, created_at, last_used_at FROM passkeys WHERE user_id = ? ORDER BY created_at, id")
        .bind(user_id)
        .fetch_all(db)
        .await?)
}

pub async fn passkey_creds(db: &Db, user_id: &str) -> anyhow::Result<Vec<Passkey>> {
    let rows: Vec<String> = sqlx::query_scalar("SELECT passkey FROM passkeys WHERE user_id = ?").bind(user_id).fetch_all(db).await?;
    Ok(rows.iter().filter_map(|r| serde_json::from_str(r).ok()).collect())
}

/// Llave por id de credencial (base64url) → (id, usuario, llave).
pub async fn passkey_by_credential(db: &Db, cred_id: &[u8]) -> anyhow::Result<Option<(String, String, Passkey)>> {
    let row: Option<(String, String, String)> = sqlx::query_as("SELECT id, user_id, passkey FROM passkeys WHERE credential_id = ?")
        .bind(b64url(cred_id))
        .fetch_optional(db)
        .await?;
    Ok(row.and_then(|(id, u, pk)| serde_json::from_str(&pk).ok().map(|pk| (id, u, pk))))
}

/// Guarda una llave nueva. `None` si esa credencial ya estaba registrada (en cualquier cuenta).
pub async fn passkey_add(db: &Db, user_id: &str, name: &str, pk: &Passkey) -> anyhow::Result<Option<PasskeyInfo>> {
    let info = PasskeyInfo { id: util::new_id("pk"), name: name.to_string(), created_at: util::now(), last_used_at: None };
    let res = sqlx::query("INSERT INTO passkeys (id, user_id, name, credential_id, passkey, created_at) VALUES (?, ?, ?, ?, ?, ?) ON CONFLICT(credential_id) DO NOTHING")
        .bind(&info.id)
        .bind(user_id)
        .bind(name)
        .bind(b64url(pk.cred_id()))
        .bind(serde_json::to_string(pk)?)
        .bind(info.created_at)
        .execute(db)
        .await?;
    Ok((res.rows_affected() == 1).then_some(info))
}

/// Tras usar una llave: contador actualizado y «último uso».
pub async fn passkey_used(db: &Db, id: &str, pk: &Passkey) -> anyhow::Result<()> {
    sqlx::query("UPDATE passkeys SET passkey = ?, last_used_at = ? WHERE id = ?")
        .bind(serde_json::to_string(pk)?)
        .bind(util::now())
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn passkey_rename(db: &Db, user_id: &str, id: &str, name: &str) -> anyhow::Result<bool> {
    Ok(sqlx::query("UPDATE passkeys SET name = ? WHERE id = ? AND user_id = ?").bind(name).bind(id).bind(user_id).execute(db).await?.rows_affected() == 1)
}

pub async fn passkey_delete(db: &Db, user_id: &str, id: &str) -> anyhow::Result<bool> {
    Ok(sqlx::query("DELETE FROM passkeys WHERE id = ? AND user_id = ?").bind(id).bind(user_id).execute(db).await?.rows_affected() == 1)
}

pub async fn user_by_webauthn_id(db: &Db, id: &Uuid) -> anyhow::Result<Option<User>> {
    Ok(sqlx::query_as(
        "SELECT u.id, u.email, u.name, u.is_admin, u.mailbox_id FROM user_security s JOIN users u ON u.id = s.user_id
         WHERE s.webauthn_id = ? AND u.disabled = 0",
    )
    .bind(id.to_string())
    .fetch_optional(db)
    .await?)
}

/// Pide al navegador que, si puede, guarde la llave como «descubrible» (necesario para entrar sin
/// escribir el correo y para el autocompletado). webauthn-rs la marca como desaconsejada.
pub fn prefer_resident_key(options: &mut serde_json::Value) {
    if let Some(sel) = options.pointer_mut("/publicKey/authenticatorSelection").and_then(|v| v.as_object_mut()) {
        sel.insert("residentKey".into(), "preferred".into());
        sel.insert("requireResidentKey".into(), false.into());
    }
}

// ---------- Avisos por correo ----------

/// Aviso de seguridad como correo interno en Recibidos del propio usuario (no sale fuera).
pub async fn notify(ing: &Ingestor, user: &User, subject: &str, text: &str) -> anyhow::Result<()> {
    let domain = util::domain_of(&user.email).unwrap_or_else(|| "localhost".into());
    let from = format!("seguridad-noreply@{domain}");
    let html = format!(
        "<div style=\"font-family:system-ui,sans-serif;line-height:1.5\">{}</div>",
        text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('\n', "<br>")
    );
    let raw = rules::build_mime("RustMail · Seguridad", &from, &user.email, subject, text, Some(&html), None, &[("Auto-Submitted", "auto-generated")])?;
    let parsed = ingest::parse_mail(&raw).ok_or_else(|| anyhow::anyhow!("aviso sin MIME válido"))?;
    let blob_key = ing.blobs.put(&raw).await?;
    let job = InboundJob {
        blob_key,
        size: raw.len(),
        remote_ip: "127.0.0.1".into(),
        helo: domain,
        envelope_from: from,
        recipients: vec![],
        received_at: util::now(),
        trusted: true,
    };
    let verdict = AuthVerdict { spf: "pass".into(), dkim: "pass".into(), dmarc: "pass".into() };
    ing.store(&job, &user.mailbox_id, &parsed, &verdict, &StoreOpts::inbound()).await.map_err(|e| anyhow::anyhow!("{e}"))?;
    ing.events.mail(&user.mailbox_id);
    Ok(())
}

pub fn when_text(ts: i64) -> String {
    chrono::DateTime::from_timestamp(ts, 0).map(|d| d.format("%d/%m/%Y %H:%M UTC").to_string()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc6238_and_base32() {
        // RFC 6238, apéndice B (SHA-1): T = 59 → 94287082 (las 6 últimas cifras).
        let secret = b"12345678901234567890";
        assert_eq!(totp_at(secret, 59 / 30), 287082);
        assert_eq!(totp_at(secret, 1111111109 / 30), 81804);
        assert_eq!(base32_encode(b"foobar"), "MZXW6YTBOI");
        assert_eq!(base32_decode("mzxw 6ytb oi").unwrap(), b"foobar");
        let s: [u8; 20] = rand::random();
        assert_eq!(base32_decode(&base32_encode(&s)).unwrap(), s);
        let now = 1_700_000_000;
        let code = format!("{:06}", totp_at(&s, totp_step(now) + 1));
        assert_eq!(totp_match(&s, &code, now), Some(totp_step(now) + 1));
        assert_eq!(totp_match(&s, &format!("{:06}", totp_at(&s, totp_step(now) + 2)), now), None);
        assert!(totp_match(&s, "12345", now).is_none());
    }

    #[test]
    fn recovery_codes_look_right() {
        let c = new_recovery_code();
        assert_eq!(c.len(), 11);
        assert_eq!(&c[5..6], "-");
        assert_eq!(recovery_hash("u", &c), recovery_hash("u", &c.to_uppercase().replace('-', " ")));
        assert!(otpauth_uri("ABC", "ana@rustmail.test").starts_with("otpauth://totp/RustMail:ana@rustmail.test?secret=ABC&issuer=RustMail"));
        assert!(qr_svg("otpauth://totp/x").unwrap().contains("<svg"));
    }

    #[test]
    fn agents() {
        let mac = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36";
        assert_eq!(describe_agent(mac), ("Chrome".into(), "macOS".into()));
        let iphone = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1";
        assert_eq!(describe_agent(iphone), ("Safari".into(), "iPhone".into()));
    }

    #[test]
    fn relying_party() {
        assert!(webauthn("https://correo.empresa.com").is_ok());
        assert!(webauthn("http://localhost:8080").is_ok());
        assert!(webauthn("http://sec.localhost:8121").is_ok());
        assert!(webauthn("http://127.0.0.1:8080").is_err());
    }
}
