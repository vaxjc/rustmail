//! Web Push: notifications that reach the browser (or the phone) even with no RustMail tab open.
//!
//! - **Keys (VAPID, RFC 8292)**: a P-256 key pair is generated the first time it's needed and stored in
//!   the `vapid` setting, encrypted like every other secret (see `settings::SENSITIVE`). The public key
//!   is what browsers use to subscribe; the private one signs a short-lived token on each send.
//! - **Subscriptions**: one per browser and device (`push_subscriptions`); the push service's URL plus
//!   the browser's keys. A service that answers 404 or 410 means the subscription is gone: it's deleted.
//! - **Encryption (RFC 8291, `aes128gcm`)**: each message is encrypted for the browser with a fresh
//!   ephemeral key, so the push service only sees its size and timing, never its content.
//! - **When**: smart alerts (important mail), calendar invitations and someone waiting in the lobby of
//!   one of your rooms. They're only sent when the user has no RustMail tab open in this process
//!   ([`present`]): with a tab open, the page shows its own notification.
//!
//! The push service's URL comes from the browser; before sending, its host must resolve to public
//! addresses (no loopback, private or link-local networks) and use HTTPS.

use crate::{db::Db, settings, util};
use aes_gcm::{Aes128Gcm, KeyInit, aead::Aead};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use hkdf::Hkdf;
use p256::{
    PublicKey, SecretKey,
    ecdsa::{Signature, SigningKey, signature::Signer},
    elliptic_curve::sec1::ToSec1Point,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Sha256;
use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{Mutex, OnceLock},
    time::Duration,
};

pub const SETTINGS_KEY: &str = "vapid";
/// Record size announced in the header (the message is a single record).
const RECORD_SIZE: u32 = 4096;
/// Largest message body before encryption.
pub const MAX_PAYLOAD: usize = 3000;
/// Subscriptions per user (old ones are deleted).
pub const MAX_PER_USER: i64 = 20;

#[derive(Clone, Serialize, Deserialize)]
pub struct Vapid {
    /// Private scalar (base64url, 32 bytes).
    pub private: String,
    /// Uncompressed public point (base64url, 65 bytes): the browsers' `applicationServerKey`.
    pub public: String,
    /// Contact for the push services (`https://` of this server or `mailto:`).
    #[serde(default)]
    pub subject: String,
}

fn random_secret() -> SecretKey {
    loop {
        if let Ok(k) = SecretKey::from_slice(&rand::random::<[u8; 32]>()) {
            return k;
        }
    }
}

fn public_bytes(k: &SecretKey) -> Vec<u8> {
    k.public_key().to_sec1_point(false).as_bytes().to_vec()
}

/// The server's VAPID keys (created and stored the first time). `subject` is updated if it changes.
pub async fn vapid(db: &Db, subject: Option<&str>) -> anyhow::Result<Vapid> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    let _g = LOCK.get_or_init(Default::default).lock().await;
    let mut v = match settings::get::<Vapid>(db, SETTINGS_KEY).await? {
        Some(v) => v,
        None => {
            let k = random_secret();
            Vapid { private: B64.encode(k.to_bytes()), public: B64.encode(public_bytes(&k)), subject: String::new() }
        }
    };
    let new_subject = subject.map(str::trim).filter(|s| !s.is_empty() && *s != v.subject);
    if let Some(s) = new_subject {
        v.subject = s.to_string();
    }
    if new_subject.is_some() || settings::get::<Vapid>(db, SETTINGS_KEY).await?.is_none() {
        settings::set(db, SETTINGS_KEY, &v).await?;
    }
    Ok(v)
}

// ---------- RFC 8291 ----------

fn hkdf(salt: &[u8], ikm: &[u8], info: &[u8], len: usize) -> Vec<u8> {
    let mut out = vec![0u8; len];
    Hkdf::<Sha256>::new(Some(salt), ikm).expand(info, &mut out).expect("valid length");
    out
}

/// Encrypts `plaintext` for a browser (`ua_public`: its P-256 key, `auth`: its 16-byte secret) with the
/// ephemeral key `as_secret` and `salt`. Returns the whole `aes128gcm` body (header + one record).
pub fn encrypt_with(ua_public: &[u8], auth: &[u8], plaintext: &[u8], as_secret: &SecretKey, salt: &[u8; 16]) -> anyhow::Result<Vec<u8>> {
    let ua = PublicKey::from_sec1_bytes(ua_public).map_err(|_| anyhow::anyhow!("invalid browser key"))?;
    let ua_bytes = ua.to_sec1_point(false).as_bytes().to_vec();
    let as_public = public_bytes(as_secret);
    let shared = as_secret.diffie_hellman(&ua);
    // IKM = HKDF(auth, ecdh_secret, "WebPush: info" || 0x00 || ua_public || as_public)
    let mut key_info = b"WebPush: info\0".to_vec();
    key_info.extend_from_slice(&ua_bytes);
    key_info.extend_from_slice(&as_public);
    let ikm = hkdf(auth, shared.raw_secret_bytes().as_slice(), &key_info, 32);
    let cek = hkdf(salt, &ikm, b"Content-Encoding: aes128gcm\0", 16);
    let nonce = hkdf(salt, &ikm, b"Content-Encoding: nonce\0", 12);
    // A single record: the content followed by the last-record delimiter (0x02), no extra padding.
    let mut record = plaintext.to_vec();
    record.push(2);
    let cipher = Aes128Gcm::new_from_slice(&cek).map_err(|_| anyhow::anyhow!("invalid key"))?;
    let nonce: [u8; 12] = nonce.try_into().expect("12 bytes");
    let sealed = cipher.encrypt(&nonce.into(), record.as_slice()).map_err(|_| anyhow::anyhow!("encryption failed"))?;
    let mut out = Vec::with_capacity(86 + sealed.len());
    out.extend_from_slice(salt);
    out.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    out.push(as_public.len() as u8);
    out.extend_from_slice(&as_public);
    out.extend_from_slice(&sealed);
    Ok(out)
}

/// [`encrypt_with`] with a fresh key and salt.
pub fn encrypt(ua_public: &[u8], auth: &[u8], plaintext: &[u8]) -> anyhow::Result<Vec<u8>> {
    encrypt_with(ua_public, auth, plaintext, &random_secret(), &rand::random())
}

// ---------- RFC 8292 ----------

/// `Authorization` header for a push service (`endpoint`): a JWT signed with ES256 valid for 12 hours.
pub fn vapid_header(v: &Vapid, endpoint: &str, now: i64) -> anyhow::Result<String> {
    let url = reqwest::Url::parse(endpoint)?;
    let aud = url.origin().ascii_serialization();
    let header = B64.encode(br#"{"typ":"JWT","alg":"ES256"}"#);
    let sub = if v.subject.is_empty() { "mailto:postmaster@localhost".to_string() } else { v.subject.clone() };
    let claims = B64.encode(json!({"aud": aud, "exp": now + 12 * 3600, "sub": sub}).to_string());
    let signing_input = format!("{header}.{claims}");
    let key = SigningKey::from_slice(&B64.decode(&v.private)?).map_err(|_| anyhow::anyhow!("invalid VAPID key"))?;
    let sig: Signature = key.sign(signing_input.as_bytes());
    Ok(format!("vapid t={signing_input}.{}, k={}", B64.encode(sig.to_bytes()), v.public))
}

// ---------- Endpoint checks ----------

fn private_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => {
            a.is_private()
                || a.is_loopback()
                || a.is_link_local()
                || a.is_unspecified()
                || a.is_multicast()
                || a.is_broadcast()
                || a.octets()[0] == 100 && (a.octets()[1] & 0xc0) == 64
        }
        IpAddr::V6(a) => {
            let s = a.segments();
            a.is_loopback()
                || a.is_unspecified()
                || a.is_multicast()
                || (s[0] & 0xfe00) == 0xfc00
                || (s[0] & 0xffc0) == 0xfe80
                || a.to_ipv4_mapped().is_some_and(|v4| private_ip(IpAddr::V4(v4)))
        }
    }
}

/// Test servers only (`RUSTMAIL_PUSH_ALLOW_PRIVATE=1`): accept `http://` and local addresses.
fn allow_private() -> bool {
    crate::envvar::var("RUSTMAIL_PUSH_ALLOW_PRIVATE").is_ok_and(|v| v == "1")
}

/// A push service URL as the browser gave it: HTTPS, a host name, no credentials.
pub fn check_endpoint(endpoint: &str) -> Result<reqwest::Url, String> {
    let url = reqwest::Url::parse(endpoint.trim()).map_err(|_| "Invalid subscription URL".to_string())?;
    if endpoint.len() > 1000 || !url.username().is_empty() || url.password().is_some() || url.host_str().is_none() {
        return Err("Invalid subscription URL".into());
    }
    if url.scheme() != "https" && !(allow_private() && url.scheme() == "http") {
        return Err("The subscription URL must use HTTPS".into());
    }
    Ok(url)
}

/// The host resolves only to public addresses.
async fn resolves_public(url: &reqwest::Url) -> bool {
    if allow_private() {
        return true;
    }
    let Some(host) = url.host_str() else { return false };
    let port = url.port_or_known_default().unwrap_or(443);
    match tokio::net::lookup_host((host, port)).await {
        Ok(addrs) => {
            let addrs: Vec<_> = addrs.collect();
            !addrs.is_empty() && addrs.iter().all(|a| !private_ip(a.ip()))
        }
        Err(_) => false,
    }
}

// ---------- Presence ----------

fn presence() -> &'static Mutex<HashMap<String, usize>> {
    static P: OnceLock<Mutex<HashMap<String, usize>>> = OnceLock::new();
    P.get_or_init(Default::default)
}

/// While alive, the user has a RustMail tab open (one per general WebSocket).
pub struct Presence(String);

pub fn present(user_id: &str) -> Presence {
    *presence().lock().expect("healthy mutex").entry(user_id.to_string()).or_default() += 1;
    Presence(user_id.to_string())
}

impl Drop for Presence {
    fn drop(&mut self) {
        let mut p = presence().lock().expect("healthy mutex");
        if let Some(n) = p.get_mut(&self.0) {
            *n -= 1;
            if *n == 0 {
                p.remove(&self.0);
            }
        }
    }
}

pub fn has_open_tab(user_id: &str) -> bool {
    presence().lock().expect("healthy mutex").get(user_id).is_some_and(|n| *n > 0)
}

// ---------- Sending ----------

/// What a notification is about. The text is written in each device's language (the one the web app
/// had when it subscribed), see [`texts`].
#[derive(Debug, Clone, Serialize)]
pub enum Msg {
    /// Smart alert: mail the AI considers important.
    ImportantMail { from: String, subject: String },
    /// Someone is waiting in the lobby of a room you own or co-host.
    Lobby { name: String, room: String },
    /// The "send a test" button in the settings.
    Test,
}

/// Languages of the web app (see `web/src/lib/i18n`).
pub const LANGS: [&str; 9] = ["en", "es", "de", "fr", "it", "nl", "pl", "pt", "zh"];

pub fn clean_lang(l: &str) -> &'static str {
    let base = l.trim().split(['-', '_']).next().unwrap_or("").to_ascii_lowercase();
    LANGS.iter().find(|x| **x == base).copied().unwrap_or("en")
}

/// Title and body of a notification in `lang`.
pub fn texts(msg: &Msg, lang: &str) -> (String, String) {
    let l = clean_lang(lang);
    match msg {
        Msg::ImportantMail { from, subject } => {
            let t = match l {
                "es" => "Correo importante de {}",
                "de" => "Wichtige E-Mail von {}",
                "fr" => "E-mail important de {}",
                "it" => "Email importante da {}",
                "nl" => "Belangrijke e-mail van {}",
                "pl" => "Ważny e-mail od {}",
                "pt" => "E-mail importante de {}",
                "zh" => "来自 {} 的重要邮件",
                _ => "Important email from {}",
            };
            (t.replace("{}", from), subject.clone())
        }
        Msg::Lobby { name, room } => {
            let t = match l {
                "es" => "{} espera para entrar",
                "de" => "{} wartet auf Einlass",
                "fr" => "{} attend pour entrer",
                "it" => "{} è in attesa di entrare",
                "nl" => "{} wacht om binnen te komen",
                "pl" => "{} czeka na wejście",
                "pt" => "{} está à espera para entrar",
                "zh" => "{} 正在等待加入",
                _ => "{} is waiting to join",
            };
            (t.replace("{}", name), room.clone())
        }
        Msg::Test => {
            let (t, b) = match l {
                "es" => ("Notificaciones activadas", "Así se verán los avisos de RustMail en este dispositivo."),
                "de" => ("Benachrichtigungen aktiviert", "So sehen RustMail-Hinweise auf diesem Gerät aus."),
                "fr" => ("Notifications activées", "Voici à quoi ressembleront les alertes RustMail sur cet appareil."),
                "it" => ("Notifiche attivate", "Ecco come appariranno gli avvisi di RustMail su questo dispositivo."),
                "nl" => ("Meldingen ingeschakeld", "Zo zien RustMail-meldingen eruit op dit apparaat."),
                "pl" => ("Powiadomienia włączone", "Tak będą wyglądać powiadomienia RustMail na tym urządzeniu."),
                "pt" => ("Notificações ativadas", "É assim que os avisos do RustMail aparecerão neste dispositivo."),
                "zh" => ("通知已开启", "RustMail 的提醒将在此设备上这样显示。"),
                _ => ("Notifications are on", "This is how RustMail alerts will look on this device."),
            };
            (t.to_string(), b.to_string())
        }
    }
}

/// A notification to send.
#[derive(Debug, Clone, Serialize)]
pub struct Notice {
    pub msg: Msg,
    /// Page to open when clicked (a path of this server).
    pub url: String,
    /// Notifications with the same tag replace each other.
    pub tag: String,
}

impl Notice {
    fn payload(&self, lang: &str) -> Vec<u8> {
        let (title, body) = texts(&self.msg, lang);
        let mut v =
            json!({"title": util::truncate_chars(&title, 120), "body": util::truncate_chars(&body, 400), "url": self.url, "tag": self.tag});
        let mut s = v.to_string();
        if s.len() > MAX_PAYLOAD {
            v["body"] = json!("");
            s = v.to_string();
        }
        s.into_bytes()
    }
}

fn http() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| {
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("HTTP client")
    })
}

/// Sends to one subscription. `Ok(false)` = the subscription no longer exists (delete it).
pub async fn send_one(v: &Vapid, endpoint: &str, p256dh: &str, auth: &str, lang: &str, notice: &Notice) -> anyhow::Result<bool> {
    let url = check_endpoint(endpoint).map_err(anyhow::Error::msg)?;
    if !resolves_public(&url).await {
        anyhow::bail!("the push service doesn't resolve to a public address");
    }
    let body = encrypt(&B64.decode(p256dh.trim_end_matches('='))?, &B64.decode(auth.trim_end_matches('='))?, &notice.payload(lang))?;
    let res = http()
        .post(url)
        .header("TTL", "86400")
        .header("Urgency", "normal")
        .header("Topic", util::truncate_chars(&notice.tag.replace(|c: char| !c.is_ascii_alphanumeric(), ""), 32))
        .header("Content-Encoding", "aes128gcm")
        .header("Content-Type", "application/octet-stream")
        .header("Authorization", vapid_header(v, endpoint, util::now())?)
        .body(body)
        .send()
        .await?;
    match res.status().as_u16() {
        200..=299 => Ok(true),
        404 | 410 => Ok(false),
        s => anyhow::bail!("the push service answered {s}"),
    }
}

/// Notifies every device of a user (in the background, without waiting). With `only_if_away`, nothing
/// is sent while they have a RustMail tab open.
pub fn notify(db: &Db, user_id: &str, notice: Notice, only_if_away: bool) {
    if only_if_away && has_open_tab(user_id) {
        return;
    }
    let (db, user_id) = (db.clone(), user_id.to_string());
    tokio::spawn(async move {
        if let Err(e) = notify_now(&db, &user_id, &notice).await {
            tracing::warn!(error = %e, "could not send the push notification");
        }
    });
}

/// Sends to every device of the user and returns how many accepted it.
pub async fn notify_now(db: &Db, user_id: &str, notice: &Notice) -> anyhow::Result<usize> {
    let subs: Vec<(String, String, String, String, String)> =
        sqlx::query_as("SELECT id, endpoint, p256dh, auth, lang FROM push_subscriptions WHERE user_id = $1")
            .bind(user_id)
            .fetch_all(db)
            .await?;
    if subs.is_empty() {
        return Ok(0);
    }
    let v = vapid(db, None).await?;
    let mut sent = 0;
    for (id, endpoint, p256dh, auth, lang) in subs {
        match send_one(&v, &endpoint, &p256dh, &auth, &lang, notice).await {
            Ok(true) => {
                sent += 1;
                sqlx::query("UPDATE push_subscriptions SET last_used_at = $1, failures = 0 WHERE id = $2")
                    .bind(util::now())
                    .bind(&id)
                    .execute(db)
                    .await?;
            }
            Ok(false) => {
                sqlx::query("DELETE FROM push_subscriptions WHERE id = $1").bind(&id).execute(db).await?;
            }
            Err(e) => {
                tracing::debug!(error = %e, "push failed");
                // After many failures in a row, the subscription is dropped.
                sqlx::query("DELETE FROM push_subscriptions WHERE id = $1 AND failures >= 20").bind(&id).execute(db).await?;
                sqlx::query("UPDATE push_subscriptions SET failures = failures + 1 WHERE id = $1").bind(&id).execute(db).await?;
            }
        }
    }
    Ok(sent)
}

/// Saves (or renews) a browser's subscription.
pub async fn subscribe(db: &Db, user_id: &str, endpoint: &str, p256dh: &str, auth: &str, label: &str, lang: &str) -> Result<Value, String> {
    check_endpoint(endpoint)?;
    let key = B64.decode(p256dh.trim().trim_end_matches('=')).map_err(|_| "Invalid browser key".to_string())?;
    PublicKey::from_sec1_bytes(&key).map_err(|_| "Invalid browser key".to_string())?;
    let secret = B64.decode(auth.trim().trim_end_matches('=')).map_err(|_| "Invalid authentication secret".to_string())?;
    if secret.len() != 16 {
        return Err("Invalid authentication secret".into());
    }
    let id = util::new_id("psh");
    let now = util::now();
    let label = util::truncate_chars(label.trim(), 120);
    let res: Result<String, sqlx::Error> = async {
        let id: String = sqlx::query_scalar(
            "INSERT INTO push_subscriptions (id, user_id, endpoint, p256dh, auth, label, lang, created_at) VALUES ($1, $2, $3, $4, $5, $6, $8, $7)
             ON CONFLICT (endpoint) DO UPDATE SET user_id = $2, p256dh = $4, auth = $5, label = $6, lang = $8, failures = 0
             RETURNING id",
        )
        .bind(&id)
        .bind(user_id)
        .bind(endpoint.trim())
        .bind(B64.encode(&key))
        .bind(B64.encode(&secret))
        .bind(&label)
        .bind(now)
        .bind(clean_lang(lang))
        .fetch_one(db)
        .await?;
        // Only the most recent ones are kept.
        sqlx::query(
            "DELETE FROM push_subscriptions WHERE user_id = $1 AND id NOT IN (SELECT id FROM push_subscriptions WHERE user_id = $1 ORDER BY created_at DESC LIMIT $2)",
        )
        .bind(user_id)
        .bind(MAX_PER_USER)
        .execute(db)
        .await?;
        Ok(id)
    }
    .await;
    let id = res.map_err(|e| e.to_string())?;
    Ok(json!({"id": id, "label": label, "created_at": now}))
}

/// The user's devices (without their keys).
pub async fn list(db: &Db, user_id: &str) -> anyhow::Result<Vec<Value>> {
    let rows: Vec<(String, String, String, i64, Option<i64>)> = sqlx::query_as(
        "SELECT id, label, lang, created_at, last_used_at FROM push_subscriptions WHERE user_id = $1 ORDER BY created_at DESC",
    )
    .bind(user_id)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, label, lang, c, u)| json!({"id": id, "label": label, "lang": lang, "created_at": c, "last_used_at": u}))
        .collect())
}

/// Deletes a device of the user, by id or by its push service URL (what the browser knows).
pub async fn unsubscribe(db: &Db, user_id: &str, id: Option<&str>, endpoint: Option<&str>) -> anyhow::Result<bool> {
    let n = sqlx::query("DELETE FROM push_subscriptions WHERE user_id = $1 AND (id = $2 OR endpoint = $3)")
        .bind(user_id)
        .bind(id)
        .bind(endpoint.map(str::trim))
        .execute(db)
        .await?
        .rows_affected();
    Ok(n > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b64(s: &str) -> Vec<u8> {
        B64.decode(s).unwrap()
    }

    /// Example of RFC 8291, appendix A.
    #[test]
    fn rfc8291_example() {
        let as_secret = SecretKey::from_slice(&b64("yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw")).unwrap();
        assert_eq!(
            B64.encode(public_bytes(&as_secret)),
            "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8"
        );
        let ua_public = b64("BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4");
        let auth = b64("BTBZMqHH6r4Tts7J_aSIgg");
        let salt: [u8; 16] = b64("DGv6ra1nlYgDCS1FRnbzlw").try_into().unwrap();
        let out = encrypt_with(&ua_public, &auth, b"When I grow up, I want to be a watermelon", &as_secret, &salt).unwrap();
        assert_eq!(
            B64.encode(out),
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN"
        );
    }

    #[test]
    fn vapid_token_verifies() {
        use p256::ecdsa::{VerifyingKey, signature::Verifier};
        let k = random_secret();
        let v =
            Vapid { private: B64.encode(k.to_bytes()), public: B64.encode(public_bytes(&k)), subject: "https://mail.example.com".into() };
        let h = vapid_header(&v, "https://push.example.net/send/abc", 1000).unwrap();
        let t = h.strip_prefix("vapid t=").unwrap().split(", k=").next().unwrap();
        let (input, sig) = t.rsplit_once('.').unwrap();
        let claims: Value = serde_json::from_slice(&B64.decode(input.split('.').nth(1).unwrap()).unwrap()).unwrap();
        assert_eq!(claims["aud"], "https://push.example.net");
        assert_eq!(claims["exp"], 1000 + 12 * 3600);
        let vk = VerifyingKey::from_sec1_bytes(&B64.decode(&v.public).unwrap()).unwrap();
        let sig = Signature::from_slice(&B64.decode(sig).unwrap()).unwrap();
        assert!(vk.verify(input.as_bytes(), &sig).is_ok());
    }

    #[test]
    fn endpoints_and_addresses() {
        assert!(check_endpoint("https://push.example.net/x").is_ok());
        assert!(check_endpoint("http://push.example.net/x").is_err());
        assert!(check_endpoint("https://user:pw@push.example.net/x").is_err());
        assert!(private_ip("10.1.2.3".parse().unwrap()));
        assert!(private_ip("100.64.0.1".parse().unwrap()));
        assert!(private_ip("::1".parse().unwrap()));
        assert!(private_ip("fd00::1".parse().unwrap()));
        assert!(!private_ip("93.184.216.34".parse().unwrap()));
    }

    #[test]
    fn texts_in_every_language() {
        for l in LANGS {
            let (t, b) = texts(&Msg::Lobby { name: "Ana".into(), room: "Ventas".into() }, l);
            assert!(t.contains("Ana") && b == "Ventas", "{l}");
            assert!(!texts(&Msg::Test, l).0.is_empty());
        }
        assert_eq!(clean_lang("es-ES"), "es");
        assert_eq!(clean_lang("xx"), "en");
        assert_eq!(texts(&Msg::ImportantMail { from: "Marta".into(), subject: "Factura".into() }, "fr").0, "E-mail important de Marta");
    }

    #[test]
    fn presence_counts_tabs() {
        assert!(!has_open_tab("usr_presence"));
        let a = present("usr_presence");
        let b = present("usr_presence");
        drop(a);
        assert!(has_open_tab("usr_presence"));
        drop(b);
        assert!(!has_open_tab("usr_presence"));
    }
}
