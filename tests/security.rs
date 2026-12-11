//! Sign-in security end to end: two-step verification (TOTP and recovery
//! codes), pending sign-in, attempt limits, organization policy,
//! reset by an admin, sessions and passkeys (WebAuthn) with a
//! software authenticator (P-256, "none" attestation).

use base64::Engine as _;
use p256::ecdsa::{Signature, SigningKey, signature::Signer};
use rustmail::{
    api::{self, AppState, HttpConfig},
    auth::NoAuth,
    blob::{BlobStore, FsBlobStore},
    db::{self, Db},
    events::Events,
    ingest::Ingestor,
    queue::Queue,
    security, users,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Arc;

const ORIGIN: &str = "http://rustmail.test";

struct App {
    base: String,
    db: Db,
    _dir: (tempfile::TempDir, rustmail::db::testing::TestDb),
}

async fn start() -> App {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let dir = tempfile::tempdir().unwrap();
    let tdb = db::testing::new().await;
    let db = tdb.pool.clone();
    // Ana is the first: admin.
    users::create_user(&db, "ana@rustmail.test", "Ana", "clave-segura-1").await.unwrap();
    users::create_user(&db, "bruno@rustmail.test", "Bruno", "clave-segura-2").await.unwrap();
    let blobs: Arc<dyn BlobStore> = Arc::new(FsBlobStore::new(dir.path().join("blobs")));
    let events = Events::default();
    let ing = Ingestor::new(db.clone(), blobs, Arc::new(NoAuth), events.clone());
    let queue = Queue::new(db.clone());
    let state = AppState::new(
        db.clone(),
        ing,
        queue,
        events,
        HttpConfig {
            base_url: ORIGIN.into(),
            ice_servers: json!([]),
            secure_cookies: false,
            web_dir: dir.path().join("web"),
            hostname: "mx.rustmail.test".into(),
            smtp_addr: "127.0.0.1:2525".into(),
            max_message_bytes: 1024 * 1024,
            cloudflare_api: "http://127.0.0.1:9".into(),
        },
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, api::router(state)).await.unwrap() });
    App { base: format!("http://{addr}/api"), db, _dir: (dir, tdb) }
}

fn browser() -> reqwest::Client {
    reqwest::Client::builder()
        .cookie_store(true)
        .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) Chrome/131.0 Safari/537.36")
        .build()
        .unwrap()
}

async fn post(c: &reqwest::Client, url: String, body: Value) -> (u16, Value) {
    let r = c.post(&url).json(&body).send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
}

async fn get(c: &reqwest::Client, url: String) -> (u16, Value) {
    let r = c.get(&url).send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
}

impl App {
    async fn password(&self, c: &reqwest::Client, email: &str, password: &str) -> (u16, Value) {
        post(c, format!("{}/auth/login", self.base), json!({"email": email, "password": password})).await
    }

    /// Full session of a user without two-step verification.
    async fn session(&self, email: &str, password: &str) -> reqwest::Client {
        let c = browser();
        let (st, v) = self.password(&c, email, password).await;
        assert_eq!(st, 200, "{v}");
        assert!(v["user"].is_object(), "{v}");
        c
    }

    async fn me(&self, c: &reqwest::Client) -> u16 {
        get(c, format!("{}/auth/me", self.base)).await.0
    }

    /// Turns on TOTP and returns (secret, recovery codes).
    async fn enrol_totp(&self, c: &reqwest::Client) -> (Vec<u8>, Vec<String>) {
        let (st, v) = post(c, format!("{}/account/security/totp/start", self.base), json!({})).await;
        assert_eq!(st, 200, "{v}");
        assert!(v["uri"].as_str().unwrap().starts_with("otpauth://totp/"));
        assert!(v["qr_svg"].as_str().unwrap().contains("<svg"));
        let secret = security::base32_decode(v["secret"].as_str().unwrap()).unwrap();
        let (st, _) = post(c, format!("{}/account/security/totp/confirm", self.base), json!({"code": "000000x"})).await;
        assert_eq!(st, 400);
        let (st, v) = post(c, format!("{}/account/security/totp/confirm", self.base), json!({"code": code(&secret, 0)})).await;
        assert_eq!(st, 200, "{v}");
        let codes: Vec<String> = v["recovery_codes"].as_array().unwrap().iter().map(|c| c.as_str().unwrap().to_string()).collect();
        assert_eq!(codes.len(), 10);
        (secret, codes)
    }
}

/// TOTP code for the current step + `offset`.
fn code(secret: &[u8], offset: i64) -> String {
    format!("{:06}", security::totp_at(secret, security::totp_step(rustmail::util::now()) + offset))
}

fn set_cookie(r: &reqwest::Response, name: &str) -> Option<String> {
    r.headers().get_all("set-cookie").iter().filter_map(|v| v.to_str().ok()).find_map(|v| {
        let first = v.split(';').next()?;
        let (k, val) = first.split_once('=')?;
        (k == name && !val.is_empty()).then(|| val.to_string())
    })
}

#[tokio::test]
async fn totp_enrol_login_and_replay() {
    let app = start().await;
    let b = &app.base;
    let ana = app.session("ana@rustmail.test", "clave-segura-1").await;
    let (secret, _) = app.enrol_totp(&ana).await;
    let (_, s) = get(&ana, format!("{b}/account/security")).await;
    assert_eq!(s["mfa_enabled"], true);
    assert_eq!(s["recovery"]["remaining"], 10);

    // Correct password: no session yet, only a pending sign-in.
    let dev = browser();
    let r = dev
        .post(format!("{b}/auth/login"))
        .json(&json!({"email": "ana@rustmail.test", "password": "clave-segura-1"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert!(set_cookie(&r, "sid").is_none(), "no session before the second step");
    let pending = set_cookie(&r, "opl").expect("pending sign-in cookie");
    let v: Value = r.json().await.unwrap();
    assert_eq!(v["mfa_required"], true);
    assert_eq!(v["methods"], json!(["totp", "recovery"]));
    assert!(v.get("user").is_none());
    assert_eq!(app.me(&dev).await, 401);

    // The pending token doesn't work as a session.
    let r = reqwest::Client::new().get(format!("{b}/auth/me")).header("cookie", format!("sid={pending}")).send().await.unwrap();
    assert_eq!(r.status(), 401);

    // Bad code → generic 401; the good one (next step: the current one was used up when turning it on) → session.
    let (st, v) = post(&dev, format!("{b}/auth/mfa/totp"), json!({"code": "123456"})).await;
    assert_eq!((st, v["error"].as_str().unwrap()), (401, "The code isn't valid. Try again."));
    let next = code(&secret, 1);
    let (st, v) = post(&dev, format!("{b}/auth/mfa/totp"), json!({"code": next})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["user"]["email"], "ana@rustmail.test");
    assert_eq!(v["security"]["mfa_enabled"], true);
    assert_eq!(app.me(&dev).await, 200);
    // The pending token is no longer valid for another sign-in.
    let r = reqwest::Client::new()
        .post(format!("{b}/auth/mfa/totp"))
        .header("cookie", format!("opl={pending}"))
        .json(&json!({"code": code(&secret, 1)}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);

    // Reusing the same code in another sign-in: rejected.
    let dev2 = browser();
    assert_eq!(app.password(&dev2, "ana@rustmail.test", "clave-segura-1").await.1["mfa_required"], true);
    let (st, _) = post(&dev2, format!("{b}/auth/mfa/totp"), json!({"code": next})).await;
    assert_eq!(st, 401, "a code can't be reused within its window");
    assert_eq!(app.me(&dev2).await, 401);

    // Without a pending sign-in no second step is valid.
    let (st, _) = post(&browser(), format!("{b}/auth/mfa/totp"), json!({"code": code(&secret, 0)})).await;
    assert_eq!(st, 401);

    // Turning it off requires the password; afterwards the password is enough and an email notice arrives.
    let (st, _) = post(&ana, format!("{b}/account/security/totp/disable"), json!({"password": "mala"})).await;
    assert_eq!(st, 400);
    let (st, _) = post(&ana, format!("{b}/account/security/totp/disable"), json!({"password": "clave-segura-1"})).await;
    assert_eq!(st, 200);
    let (st, v) = app.password(&browser(), "ana@rustmail.test", "clave-segura-1").await;
    assert_eq!(st, 200);
    assert!(v["user"].is_object());
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE subject = 'Two-step verification is turned off'")
        .fetch_one(&app.db)
        .await
        .unwrap();
    assert_eq!(n, 1);
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM recovery_codes").fetch_one(&app.db).await.unwrap();
    assert_eq!(n, 0, "without a second factor no recovery codes remain");
}

#[tokio::test]
async fn recovery_codes_are_single_use_and_pending_expires() {
    let app = start().await;
    let b = &app.base;
    let bruno = app.session("bruno@rustmail.test", "clave-segura-2").await;
    let (_, codes) = app.enrol_totp(&bruno).await;
    // Only hashes in the DB.
    let stored: Vec<String> = sqlx::query_scalar("SELECT code_hash FROM recovery_codes").fetch_all(&app.db).await.unwrap();
    assert!(stored.iter().all(|h| h.len() == 64 && !codes.contains(h)));

    let dev = browser();
    app.password(&dev, "bruno@rustmail.test", "clave-segura-2").await;
    let (st, v) = post(&dev, format!("{b}/auth/mfa/recovery"), json!({"code": codes[0].to_uppercase()})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["recovery_remaining"], 9);

    let dev = browser();
    app.password(&dev, "bruno@rustmail.test", "clave-segura-2").await;
    let (st, _) = post(&dev, format!("{b}/auth/mfa/recovery"), json!({"code": codes[0]})).await;
    assert_eq!(st, 401, "a recovery code only works once");
    // After 5 failures the pending sign-in disappears: not even a good code works anymore.
    for _ in 0..4 {
        assert_eq!(post(&dev, format!("{b}/auth/mfa/recovery"), json!({"code": "zzzzz-zzzzz"})).await.0, 401);
    }
    let (st, v) = post(&dev, format!("{b}/auth/mfa/recovery"), json!({"code": codes[1]})).await;
    assert_eq!(st, 401);
    assert!(v["error"].as_str().unwrap().contains("expired"), "{v}");

    // Regenerating invalidates the previous ones.
    let (st, v) = post(&bruno, format!("{b}/account/security/recovery-codes"), json!({"password": "clave-segura-2"})).await;
    assert_eq!(st, 200);
    let fresh = v["recovery_codes"][0].as_str().unwrap().to_string();
    let dev = browser();
    app.password(&dev, "bruno@rustmail.test", "clave-segura-2").await;
    assert_eq!(post(&dev, format!("{b}/auth/mfa/recovery"), json!({"code": codes[2]})).await.0, 401);
    assert_eq!(post(&dev, format!("{b}/auth/mfa/recovery"), json!({"code": fresh})).await.0, 200);

    // "Don't ask again on this device": the next sign-in doesn't ask for the second step.
    let dev = browser();
    app.password(&dev, "bruno@rustmail.test", "clave-segura-2").await;
    let fresh2 = v["recovery_codes"][1].as_str().unwrap();
    assert_eq!(post(&dev, format!("{b}/auth/mfa/recovery"), json!({"code": fresh2, "remember": true})).await.0, 200);
    post(&dev, format!("{b}/auth/logout"), json!({})).await;
    let (st, v) = app.password(&dev, "bruno@rustmail.test", "clave-segura-2").await;
    assert_eq!(st, 200);
    assert!(v["user"].is_object(), "trusted device: {v}");
    // Once trusted devices are revoked, it asks again.
    let r = bruno.delete(format!("{b}/account/security/trusted-devices")).send().await.unwrap();
    assert_eq!(r.status(), 200);
    post(&dev, format!("{b}/auth/logout"), json!({})).await;
    assert_eq!(app.password(&dev, "bruno@rustmail.test", "clave-segura-2").await.1["mfa_required"], true);
}

#[tokio::test]
async fn rate_limits_per_account_and_ip() {
    let app = start().await;
    let c = browser();
    for _ in 0..10 {
        assert_eq!(app.password(&c, "bruno@rustmail.test", "mala").await.0, 401);
    }
    let (st, v) = app.password(&c, "bruno@rustmail.test", "clave-segura-2").await;
    assert_eq!(st, 429, "account locked even though the password is right");
    assert!(v["error"].as_str().unwrap().contains("Too many attempts"));
    // Another account isn't affected.
    assert_eq!(app.password(&c, "ana@rustmail.test", "clave-segura-1").await.0, 200);

    // Per IP: with 50 recent failures from an IP, that IP can't try with any account.
    sqlx::query("INSERT INTO auth_throttle (key, failures, window_start) VALUES ('ip:203.0.113.9', 50, $1)")
        .bind(rustmail::util::now())
        .execute(&app.db)
        .await
        .unwrap();
    let login = |ip: &'static str| {
        let c = browser();
        let url = format!("{}/auth/login", app.base);
        async move {
            c.post(url)
                .header("x-forwarded-for", ip)
                .json(&json!({"email": "ana@rustmail.test", "password": "clave-segura-1"}))
                .send()
                .await
                .unwrap()
                .status()
                .as_u16()
        }
    };
    assert_eq!(login("203.0.113.9").await, 429);
    assert_eq!(login("198.51.100.7").await, 200);
    // Failures from an IP count toward that IP.
    let c = browser();
    c.post(format!("{}/auth/login", app.base))
        .header("x-forwarded-for", "198.51.100.8")
        .json(&json!({"email": "nadie@rustmail.test", "password": "x"}))
        .send()
        .await
        .unwrap();
    let n: i64 = sqlx::query_scalar("SELECT failures FROM auth_throttle WHERE key = 'ip:198.51.100.8'").fetch_one(&app.db).await.unwrap();
    assert_eq!(n, 1);
}

#[tokio::test]
async fn admin_reset_policy_and_api_keys() {
    let app = start().await;
    let b = &app.base;
    let ana = app.session("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.session("bruno@rustmail.test", "clave-segura-2").await;
    let (secret, _) = app.enrol_totp(&bruno).await;

    // An API key of Bruno's keeps working the same (it's a separate factor), but it doesn't touch security.
    let (st, v) = post(&bruno, format!("{b}/account/api-keys"), json!({"name": "CLI", "scope": "write"})).await;
    assert_eq!(st, 200);
    let key = v["token"].as_str().unwrap().to_string();
    let anon = reqwest::Client::new();
    assert_eq!(anon.get(format!("{b}/auth/me")).bearer_auth(&key).send().await.unwrap().status(), 200);
    assert_eq!(anon.get(format!("{b}/mail/threads")).bearer_auth(&key).send().await.unwrap().status(), 200);
    assert_eq!(anon.get(format!("{b}/account/security")).bearer_auth(&key).send().await.unwrap().status(), 403);
    assert_eq!(anon.post(format!("{b}/auth/mfa/totp")).bearer_auth(&key).json(&json!({"code": "1"})).send().await.unwrap().status(), 403);

    // Admin: each user's status.
    let (st, v) = get(&ana, format!("{b}/admin/security")).await;
    assert_eq!(st, 200);
    let bid: String = sqlx::query_scalar("SELECT id FROM users WHERE email = 'bruno@rustmail.test'").fetch_one(&app.db).await.unwrap();
    let row = v["users"].as_array().unwrap().iter().find(|u| u["id"] == bid.as_str()).unwrap().clone();
    assert_eq!((row["mfa_enabled"].clone(), row["totp"].clone()), (json!(true), json!(true)));
    // Bruno isn't an admin.
    assert_eq!(get(&bruno, format!("{b}/admin/security")).await.0, 403);
    assert_eq!(post(&bruno, format!("{b}/admin/security/users/{bid}/reset"), json!({})).await.0, 403);

    // Bruno loses his phone: Ana resets it and Bruno signs in with just the password.
    let (st, _) = post(&ana, format!("{b}/admin/security/users/{bid}/reset"), json!({})).await;
    assert_eq!(st, 200);
    let (st, v) = app.password(&browser(), "bruno@rustmail.test", "clave-segura-2").await;
    assert_eq!(st, 200);
    assert!(v["user"].is_object(), "{v}");
    assert!(security::totp_match(&secret, &code(&secret, 0), rustmail::util::now()).is_some());
    let kinds: Vec<String> = sqlx::query_scalar("SELECT kind FROM security_events WHERE user_id = $1 AND actor_id IS NOT NULL")
        .bind(&bid)
        .fetch_all(&app.db)
        .await
        .unwrap();
    assert!(kinds.contains(&"mfa_reset_by_admin".to_string()), "{kinds:?}");

    // Policy: with a grace period, it warns but doesn't block.
    let r = ana.put(format!("{b}/admin/security/policy")).json(&json!({"require_mfa": true, "grace_days": 7})).send().await.unwrap();
    assert_eq!(r.status(), 200);
    let dev = browser();
    let (_, v) = app.password(&dev, "bruno@rustmail.test", "clave-segura-2").await;
    assert_eq!(v["security"]["enrolment"]["required"], true);
    assert_eq!(v["security"]["enrolment"]["blocked"], false);
    assert_eq!(get(&dev, format!("{b}/mail/threads")).await.0, 200);

    // No grace period: after signing in, he can only turn on verification.
    let r = ana.put(format!("{b}/admin/security/policy")).json(&json!({"require_mfa": true, "grace_days": 0})).send().await.unwrap();
    assert_eq!(r.status(), 200);
    let (st, v) = app.password(&dev, "bruno@rustmail.test", "clave-segura-2").await;
    assert_eq!(st, 200);
    assert_eq!(v["security"]["enrolment"]["blocked"], true);
    let (st, v) = get(&dev, format!("{b}/mail/threads")).await;
    assert_eq!(st, 403);
    assert!(v["error"].as_str().unwrap().contains("two-step verification"));
    assert_eq!(get(&dev, format!("{b}/auth/me")).await.0, 200);
    assert_eq!(get(&dev, format!("{b}/account/security")).await.0, 200);
    // Ana (admin, no 2FA) is also required…
    assert_eq!(get(&ana, format!("{b}/mail/threads")).await.0, 403);
    // …but Bruno's API key doesn't change.
    assert_eq!(anon.get(format!("{b}/mail/threads")).bearer_auth(&key).send().await.unwrap().status(), 200);
    // Bruno turns it on and can now work.
    app.enrol_totp(&dev).await;
    assert_eq!(get(&dev, format!("{b}/mail/threads")).await.0, 200);
    // Admin routes stay accessible so Ana can turn off the policy after turning on her own.
    app.enrol_totp(&ana).await;
    let r = ana.put(format!("{b}/admin/security/policy")).json(&json!({"require_mfa": false})).send().await.unwrap();
    assert_eq!(r.status(), 200);
}

#[tokio::test]
async fn sessions_list_revoke_and_new_device_notice() {
    let app = start().await;
    let b = &app.base;
    let laptop = app.session("ana@rustmail.test", "clave-segura-1").await;
    let phone = reqwest::Client::builder()
        .cookie_store(true)
        .user_agent("Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1")
        .build()
        .unwrap();
    let (st, _) = app.password(&phone, "ana@rustmail.test", "clave-segura-1").await;
    assert_eq!(st, 200);
    // Second device: "New sign-in" email notice.
    let n: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE subject = 'New sign-in to your account'").fetch_one(&app.db).await.unwrap();
    assert_eq!(n, 1);
    // The same browser again: no notice.
    app.password(&phone, "ana@rustmail.test", "clave-segura-1").await;
    let n: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE subject = 'New sign-in to your account'").fetch_one(&app.db).await.unwrap();
    assert_eq!(n, 1);

    let (st, v) = get(&laptop, format!("{b}/account/sessions")).await;
    assert_eq!(st, 200);
    let list = v["sessions"].as_array().unwrap();
    assert_eq!(list.len(), 3);
    let mine = list.iter().find(|s| s["current"] == true).unwrap();
    assert_eq!((mine["browser"].as_str(), mine["os"].as_str()), (Some("Chrome"), Some("macOS")));
    let phones: Vec<&Value> = list.iter().filter(|s| s["os"] == "iPhone").collect();
    assert_eq!(phones.len(), 2);
    for p in phones {
        let r = laptop.delete(format!("{b}/account/sessions/{}", p["id"].as_str().unwrap())).send().await.unwrap();
        assert_eq!(r.status(), 200);
    }
    assert_eq!(app.me(&phone).await, 401);
    assert_eq!(app.me(&laptop).await, 200);
    assert_eq!(laptop.delete(format!("{b}/account/sessions/0123456789abcdef")).send().await.unwrap().status(), 404);
    // Bruno can't close Ana's sessions.
    let bruno = app.session("bruno@rustmail.test", "clave-segura-2").await;
    let (_, v) = get(&laptop, format!("{b}/account/sessions")).await;
    let id = v["sessions"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(bruno.delete(format!("{b}/account/sessions/{id}")).send().await.unwrap().status(), 404);
    assert_eq!(app.me(&laptop).await, 200);
}

// ---------- Passkeys with a software authenticator ----------

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn unb64(s: &str) -> Vec<u8> {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(s).unwrap()
}

fn cbor_bytes(out: &mut Vec<u8>, b: &[u8]) {
    match b.len() {
        n if n < 24 => out.push(0x40 | n as u8),
        n if n < 256 => out.extend([0x58, n as u8]),
        n => out.extend([0x59, (n >> 8) as u8, n as u8]),
    }
    out.extend_from_slice(b);
}

fn cbor_text(out: &mut Vec<u8>, s: &str) {
    out.push(0x60 | s.len() as u8);
    out.extend_from_slice(s.as_bytes());
}

struct SoftKey {
    sk: SigningKey,
    cred_id: Vec<u8>,
    user_handle: Vec<u8>,
    counter: u32,
}

impl SoftKey {
    /// Responds to `navigator.credentials.create` ("none" attestation, UP + UV).
    fn create(options: &Value) -> (SoftKey, Value) {
        let pk = &options["publicKey"];
        let rp_id = pk["rp"]["id"].as_str().unwrap();
        let sk = SigningKey::from_slice(&rand_bytes::<32>()).unwrap();
        let cred_id = rand_bytes::<16>().to_vec();
        let point = sk.verifying_key().to_encoded_point(false);
        let mut cose = vec![0xa5, 0x01, 0x02, 0x03, 0x26, 0x20, 0x01, 0x21];
        cbor_bytes(&mut cose, point.x().unwrap());
        cose.push(0x22);
        cbor_bytes(&mut cose, point.y().unwrap());
        let mut auth = Sha256::digest(rp_id.as_bytes()).to_vec();
        auth.push(0x45); // UP | UV | AT
        auth.extend(0u32.to_be_bytes());
        auth.extend([0u8; 16]);
        auth.extend((cred_id.len() as u16).to_be_bytes());
        auth.extend(&cred_id);
        auth.extend(cose);
        let mut att = vec![0xa3];
        cbor_text(&mut att, "fmt");
        cbor_text(&mut att, "none");
        cbor_text(&mut att, "attStmt");
        att.push(0xa0);
        cbor_text(&mut att, "authData");
        cbor_bytes(&mut att, &auth);
        let client_data =
            json!({"type": "webauthn.create", "challenge": pk["challenge"], "origin": ORIGIN, "crossOrigin": false}).to_string();
        let cred = json!({
            "id": b64(&cred_id), "rawId": b64(&cred_id), "type": "public-key",
            "response": {"attestationObject": b64(&att), "clientDataJSON": b64(client_data.as_bytes())},
            "extensions": {},
        });
        let user_handle = unb64(pk["user"]["id"].as_str().unwrap());
        (SoftKey { sk, cred_id, user_handle, counter: 0 }, cred)
    }

    /// Responds to `navigator.credentials.get`.
    fn get(&mut self, options: &Value) -> Value {
        let pk = &options["publicKey"];
        self.counter += 1;
        let rp_id = pk["rpId"].as_str().unwrap();
        let mut auth = Sha256::digest(rp_id.as_bytes()).to_vec();
        auth.push(0x05); // UP | UV
        auth.extend(self.counter.to_be_bytes());
        let client_data = json!({"type": "webauthn.get", "challenge": pk["challenge"], "origin": ORIGIN, "crossOrigin": false}).to_string();
        let mut msg = auth.clone();
        msg.extend(Sha256::digest(client_data.as_bytes()));
        let sig: Signature = self.sk.sign(&msg);
        json!({
            "id": b64(&self.cred_id), "rawId": b64(&self.cred_id), "type": "public-key",
            "response": {
                "authenticatorData": b64(&auth), "clientDataJSON": b64(client_data.as_bytes()),
                "signature": b64(sig.to_der().as_bytes()), "userHandle": b64(&self.user_handle),
            },
            "extensions": {},
        })
    }
}

fn rand_bytes<const N: usize>() -> [u8; N] {
    let mut out = [0u8; N];
    for (i, chunk) in out.chunks_mut(32).enumerate() {
        let h = Sha256::digest(format!("{}-{i}-{:?}", rustmail::util::new_id("r"), std::time::SystemTime::now()));
        chunk.copy_from_slice(&h[..chunk.len()]);
    }
    out
}

#[tokio::test]
async fn passkeys_register_sign_in_and_second_step() {
    let app = start().await;
    let b = &app.base;
    let ana = app.session("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.session("bruno@rustmail.test", "clave-segura-2").await;

    // Registration: options preferring a discoverable key; the state lives on the server.
    let (st, start) = post(&ana, format!("{b}/account/security/passkeys/register/start"), json!({})).await;
    assert_eq!(st, 200, "{start}");
    assert_eq!(start["options"]["publicKey"]["rp"]["id"], "rustmail.test");
    assert_eq!(start["options"]["publicKey"]["authenticatorSelection"]["residentKey"], "preferred");
    let token = start["token"].as_str().unwrap().to_string();
    let (mut key, cred) = SoftKey::create(&start["options"]);

    // Someone else's token doesn't work, and Ana's can't be used in another ceremony.
    let (st, _) = post(
        &bruno,
        format!("{b}/account/security/passkeys/register/finish"),
        json!({"token": token, "name": "Robada", "credential": cred}),
    )
    .await;
    assert_eq!(st, 400);
    let (st, v) = post(
        &ana,
        format!("{b}/account/security/passkeys/register/finish"),
        json!({"token": token, "name": "MacBook", "credential": cred}),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["passkey"]["name"], "MacBook");
    assert_eq!(v["recovery_codes"].as_array().unwrap().len(), 10, "first passkey → recovery codes");
    let pk_id = v["passkey"]["id"].as_str().unwrap().to_string();
    // Repeating the same ceremony: the state was single-use.
    let (st, v) =
        post(&ana, format!("{b}/account/security/passkeys/register/finish"), json!({"token": token, "name": "Otra", "credential": cred}))
            .await;
    assert_eq!(st, 400);
    assert!(v["error"].as_str().unwrap().contains("expired"));
    // The same credential can't be registered twice.
    let (_, start2) = post(&ana, format!("{b}/account/security/passkeys/register/start"), json!({})).await;
    assert_eq!(start2["options"]["publicKey"]["excludeCredentials"].as_array().unwrap().len(), 1);

    // Rename and list.
    let r = ana.patch(format!("{b}/account/security/passkeys/{pk_id}")).json(&json!({"name": "MacBook Pro"})).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(
        bruno.patch(format!("{b}/account/security/passkeys/{pk_id}")).json(&json!({"name": "x"})).send().await.unwrap().status(),
        404
    );
    let (_, s) = get(&ana, format!("{b}/account/security")).await;
    assert_eq!(s["passkeys"][0]["name"], "MacBook Pro");
    assert_eq!(s["mfa_enabled"], true);

    // Sign in with just the passkey (button or autofill): no password or second step.
    let dev = browser();
    let (st, start) = post(&dev, format!("{b}/auth/passkey/start"), json!({})).await;
    assert_eq!(st, 200);
    assert_eq!(start["options"]["mediation"], "conditional");
    let assertion = key.get(&start["options"]);
    let (st, v) = post(&dev, format!("{b}/auth/passkey/finish"), json!({"token": start["token"], "credential": assertion})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["user"]["email"], "ana@rustmail.test");
    assert_eq!(app.me(&dev).await, 200);
    // Reusing the ceremony or the assertion: rejected.
    let (st, _) = post(&browser(), format!("{b}/auth/passkey/finish"), json!({"token": start["token"], "credential": assertion})).await;
    assert_eq!(st, 401);
    // An assertion with another key's signature: rejected.
    let (_, start) = post(&browser(), format!("{b}/auth/passkey/start"), json!({})).await;
    let mut forged = SoftKey {
        sk: SigningKey::from_slice(&rand_bytes::<32>()).unwrap(),
        cred_id: key.cred_id.clone(),
        user_handle: key.user_handle.clone(),
        counter: 10,
    };
    let (st, _) =
        post(&browser(), format!("{b}/auth/passkey/finish"), json!({"token": start["token"], "credential": forged.get(&start["options"])}))
            .await;
    assert_eq!(st, 401);
    let (_, l) = get(&ana, format!("{b}/account/security")).await;
    assert!(l["passkeys"][0]["last_used_at"].is_i64());

    // The passkey as the second step after the password.
    let dev = browser();
    let (_, v) = app.password(&dev, "ana@rustmail.test", "clave-segura-1").await;
    assert_eq!(v["methods"], json!(["passkey", "recovery"]));
    // Without requesting the challenge first, finishing doesn't work.
    let (st, _) = post(&dev, format!("{b}/auth/mfa/passkey/finish"), json!({"credential": key.get(&start["options"])})).await;
    assert_eq!(st, 401);
    let (st, opts) = post(&dev, format!("{b}/auth/mfa/passkey/start"), json!({})).await;
    assert_eq!(st, 200, "{opts}");
    assert_eq!(opts["options"]["publicKey"]["allowCredentials"].as_array().unwrap().len(), 1);
    let (st, v) = post(&dev, format!("{b}/auth/mfa/passkey/finish"), json!({"credential": key.get(&opts["options"])})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(app.me(&dev).await, 200);

    // Ana's passkey isn't valid as Bruno's second step.
    app.enrol_totp(&bruno).await;
    let dev = browser();
    app.password(&dev, "bruno@rustmail.test", "clave-segura-2").await;
    assert_eq!(post(&dev, format!("{b}/auth/mfa/passkey/start"), json!({})).await.0, 400, "Bruno has no passkeys");

    // Deleting the only passkey turns off Ana's two-step verification.
    assert_eq!(ana.delete(format!("{b}/account/security/passkeys/{pk_id}")).send().await.unwrap().status(), 200);
    let (_, s) = get(&ana, format!("{b}/account/security")).await;
    assert_eq!(s["mfa_enabled"], false);
    let (_, start) = post(&browser(), format!("{b}/auth/passkey/start"), json!({})).await;
    let (st, _) =
        post(&browser(), format!("{b}/auth/passkey/finish"), json!({"token": start["token"], "credential": key.get(&start["options"])}))
            .await;
    assert_eq!(st, 401, "a deleted passkey no longer signs in");
}
