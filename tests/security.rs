//! Seguridad del inicio de sesión de punta a punta: verificación en dos pasos (TOTP y códigos de
//! recuperación), inicio de sesión pendiente, límites de intentos, política de la organización,
//! restablecimiento por un administrador, sesiones y llaves de acceso (WebAuthn) con un
//! autenticador de software (P-256, atestación «none»).

use base64::Engine as _;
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
use p256::ecdsa::{signature::Signer, Signature, SigningKey};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::Arc;

const ORIGIN: &str = "http://rustmail.test";

struct App {
    base: String,
    db: Db,
    _dir: tempfile::TempDir,
}

async fn start() -> App {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let dir = tempfile::tempdir().unwrap();
    let db = db::connect(&format!("sqlite://{}/t.db?mode=rwc", dir.path().display())).await.unwrap();
    // Ana es la primera: administradora.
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
    App { base: format!("http://{addr}/api"), db, _dir: dir }
}

fn browser() -> reqwest::Client {
    reqwest::Client::builder().cookie_store(true).user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) Chrome/131.0 Safari/537.36").build().unwrap()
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

    /// Sesión completa de un usuario sin verificación en dos pasos.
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

    /// Activa TOTP y devuelve (secreto, códigos de recuperación).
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

/// Código TOTP del paso actual + `offset`.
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

    // Contraseña correcta: no hay sesión todavía, solo un inicio de sesión pendiente.
    let dev = browser();
    let r = dev.post(format!("{b}/auth/login")).json(&json!({"email": "ana@rustmail.test", "password": "clave-segura-1"})).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert!(set_cookie(&r, "sid").is_none(), "sin sesión antes del segundo paso");
    let pending = set_cookie(&r, "opl").expect("cookie de inicio de sesión pendiente");
    let v: Value = r.json().await.unwrap();
    assert_eq!(v["mfa_required"], true);
    assert_eq!(v["methods"], json!(["totp", "recovery"]));
    assert!(v.get("user").is_none());
    assert_eq!(app.me(&dev).await, 401);

    // El token pendiente no sirve como sesión.
    let r = reqwest::Client::new().get(format!("{b}/auth/me")).header("cookie", format!("sid={pending}")).send().await.unwrap();
    assert_eq!(r.status(), 401);

    // Código malo → 401 genérico; el bueno (siguiente paso: el actual ya se gastó al activar) → sesión.
    let (st, v) = post(&dev, format!("{b}/auth/mfa/totp"), json!({"code": "123456"})).await;
    assert_eq!((st, v["error"].as_str().unwrap()), (401, "El código no es válido. Inténtalo de nuevo."));
    let next = code(&secret, 1);
    let (st, v) = post(&dev, format!("{b}/auth/mfa/totp"), json!({"code": next})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["user"]["email"], "ana@rustmail.test");
    assert_eq!(v["security"]["mfa_enabled"], true);
    assert_eq!(app.me(&dev).await, 200);
    // El token pendiente ya no vale para otro inicio de sesión.
    let r = reqwest::Client::new().post(format!("{b}/auth/mfa/totp")).header("cookie", format!("opl={pending}")).json(&json!({"code": code(&secret, 1)})).send().await.unwrap();
    assert_eq!(r.status(), 401);

    // Reutilizar el mismo código en otro inicio de sesión: rechazado.
    let dev2 = browser();
    assert_eq!(app.password(&dev2, "ana@rustmail.test", "clave-segura-1").await.1["mfa_required"], true);
    let (st, _) = post(&dev2, format!("{b}/auth/mfa/totp"), json!({"code": next})).await;
    assert_eq!(st, 401, "un código no se puede reutilizar dentro de su ventana");
    assert_eq!(app.me(&dev2).await, 401);

    // Sin inicio de sesión pendiente no hay segundo paso que valga.
    let (st, _) = post(&browser(), format!("{b}/auth/mfa/totp"), json!({"code": code(&secret, 0)})).await;
    assert_eq!(st, 401);

    // Desactivar exige la contraseña; después basta con la contraseña y llega un aviso por correo.
    let (st, _) = post(&ana, format!("{b}/account/security/totp/disable"), json!({"password": "mala"})).await;
    assert_eq!(st, 400);
    let (st, _) = post(&ana, format!("{b}/account/security/totp/disable"), json!({"password": "clave-segura-1"})).await;
    assert_eq!(st, 200);
    let (st, v) = app.password(&browser(), "ana@rustmail.test", "clave-segura-1").await;
    assert_eq!(st, 200);
    assert!(v["user"].is_object());
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE subject = 'La verificación en dos pasos está desactivada'").fetch_one(&app.db).await.unwrap();
    assert_eq!(n, 1);
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM recovery_codes").fetch_one(&app.db).await.unwrap();
    assert_eq!(n, 0, "sin segundo factor no quedan códigos de recuperación");
}

#[tokio::test]
async fn recovery_codes_are_single_use_and_pending_expires() {
    let app = start().await;
    let b = &app.base;
    let bruno = app.session("bruno@rustmail.test", "clave-segura-2").await;
    let (_, codes) = app.enrol_totp(&bruno).await;
    // Solo hashes en la BD.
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
    assert_eq!(st, 401, "un código de recuperación solo sirve una vez");
    // Tras 5 fallos el inicio de sesión pendiente desaparece: ni un código bueno sirve ya.
    for _ in 0..4 {
        assert_eq!(post(&dev, format!("{b}/auth/mfa/recovery"), json!({"code": "zzzzz-zzzzz"})).await.0, 401);
    }
    let (st, v) = post(&dev, format!("{b}/auth/mfa/recovery"), json!({"code": codes[1]})).await;
    assert_eq!(st, 401);
    assert!(v["error"].as_str().unwrap().contains("caducado"), "{v}");

    // Regenerar invalida los anteriores.
    let (st, v) = post(&bruno, format!("{b}/account/security/recovery-codes"), json!({"password": "clave-segura-2"})).await;
    assert_eq!(st, 200);
    let fresh = v["recovery_codes"][0].as_str().unwrap().to_string();
    let dev = browser();
    app.password(&dev, "bruno@rustmail.test", "clave-segura-2").await;
    assert_eq!(post(&dev, format!("{b}/auth/mfa/recovery"), json!({"code": codes[2]})).await.0, 401);
    assert_eq!(post(&dev, format!("{b}/auth/mfa/recovery"), json!({"code": fresh})).await.0, 200);

    // «No volver a preguntar en este dispositivo»: el siguiente inicio de sesión no pide el segundo paso.
    let dev = browser();
    app.password(&dev, "bruno@rustmail.test", "clave-segura-2").await;
    let fresh2 = v["recovery_codes"][1].as_str().unwrap();
    assert_eq!(post(&dev, format!("{b}/auth/mfa/recovery"), json!({"code": fresh2, "remember": true})).await.0, 200);
    post(&dev, format!("{b}/auth/logout"), json!({})).await;
    let (st, v) = app.password(&dev, "bruno@rustmail.test", "clave-segura-2").await;
    assert_eq!(st, 200);
    assert!(v["user"].is_object(), "dispositivo de confianza: {v}");
    // Revocados los dispositivos de confianza, vuelve a pedirlo.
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
    assert_eq!(st, 429, "cuenta bloqueada aunque la contraseña sea buena");
    assert!(v["error"].as_str().unwrap().contains("Demasiados intentos"));
    // Otra cuenta no se ve afectada.
    assert_eq!(app.password(&c, "ana@rustmail.test", "clave-segura-1").await.0, 200);

    // Por IP: con 50 fallos recientes desde una IP, esa IP no puede intentarlo con ninguna cuenta.
    sqlx::query("INSERT INTO auth_throttle (key, failures, window_start) VALUES ('ip:203.0.113.9', 50, ?)")
        .bind(rustmail::util::now())
        .execute(&app.db)
        .await
        .unwrap();
    let login = |ip: &'static str| {
        let c = browser();
        let url = format!("{}/auth/login", app.base);
        async move { c.post(url).header("x-forwarded-for", ip).json(&json!({"email": "ana@rustmail.test", "password": "clave-segura-1"})).send().await.unwrap().status().as_u16() }
    };
    assert_eq!(login("203.0.113.9").await, 429);
    assert_eq!(login("198.51.100.7").await, 200);
    // Los fallos desde una IP cuentan para esa IP.
    let c = browser();
    c.post(format!("{}/auth/login", app.base)).header("x-forwarded-for", "198.51.100.8").json(&json!({"email": "nadie@rustmail.test", "password": "x"})).send().await.unwrap();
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

    // Una clave de API de Bruno sigue funcionando igual (es un factor aparte), pero no toca la seguridad.
    let (st, v) = post(&bruno, format!("{b}/account/api-keys"), json!({"name": "CLI", "scope": "write"})).await;
    assert_eq!(st, 200);
    let key = v["token"].as_str().unwrap().to_string();
    let anon = reqwest::Client::new();
    assert_eq!(anon.get(format!("{b}/auth/me")).bearer_auth(&key).send().await.unwrap().status(), 200);
    assert_eq!(anon.get(format!("{b}/mail/threads")).bearer_auth(&key).send().await.unwrap().status(), 200);
    assert_eq!(anon.get(format!("{b}/account/security")).bearer_auth(&key).send().await.unwrap().status(), 403);
    assert_eq!(anon.post(format!("{b}/auth/mfa/totp")).bearer_auth(&key).json(&json!({"code": "1"})).send().await.unwrap().status(), 403);

    // Administración: estado de cada usuario.
    let (st, v) = get(&ana, format!("{b}/admin/security")).await;
    assert_eq!(st, 200);
    let bid: String = sqlx::query_scalar("SELECT id FROM users WHERE email = 'bruno@rustmail.test'").fetch_one(&app.db).await.unwrap();
    let row = v["users"].as_array().unwrap().iter().find(|u| u["id"] == bid.as_str()).unwrap().clone();
    assert_eq!((row["mfa_enabled"].clone(), row["totp"].clone()), (json!(true), json!(true)));
    // Bruno no es administrador.
    assert_eq!(get(&bruno, format!("{b}/admin/security")).await.0, 403);
    assert_eq!(post(&bruno, format!("{b}/admin/security/users/{bid}/reset"), json!({})).await.0, 403);

    // Bruno pierde el móvil: Ana lo restablece y Bruno entra solo con la contraseña.
    let (st, _) = post(&ana, format!("{b}/admin/security/users/{bid}/reset"), json!({})).await;
    assert_eq!(st, 200);
    let (st, v) = app.password(&browser(), "bruno@rustmail.test", "clave-segura-2").await;
    assert_eq!(st, 200);
    assert!(v["user"].is_object(), "{v}");
    assert!(security::totp_match(&secret, &code(&secret, 0), rustmail::util::now()).is_some());
    let kinds: Vec<String> = sqlx::query_scalar("SELECT kind FROM security_events WHERE user_id = ? AND actor_id IS NOT NULL").bind(&bid).fetch_all(&app.db).await.unwrap();
    assert!(kinds.contains(&"mfa_reset_by_admin".to_string()), "{kinds:?}");

    // Política: con periodo de gracia, avisa pero no bloquea.
    let r = ana.put(format!("{b}/admin/security/policy")).json(&json!({"require_mfa": true, "grace_days": 7})).send().await.unwrap();
    assert_eq!(r.status(), 200);
    let dev = browser();
    let (_, v) = app.password(&dev, "bruno@rustmail.test", "clave-segura-2").await;
    assert_eq!(v["security"]["enrolment"]["required"], true);
    assert_eq!(v["security"]["enrolment"]["blocked"], false);
    assert_eq!(get(&dev, format!("{b}/mail/threads")).await.0, 200);

    // Sin periodo de gracia: tras entrar, solo puede activar la verificación.
    let r = ana.put(format!("{b}/admin/security/policy")).json(&json!({"require_mfa": true, "grace_days": 0})).send().await.unwrap();
    assert_eq!(r.status(), 200);
    let (st, v) = app.password(&dev, "bruno@rustmail.test", "clave-segura-2").await;
    assert_eq!(st, 200);
    assert_eq!(v["security"]["enrolment"]["blocked"], true);
    let (st, v) = get(&dev, format!("{b}/mail/threads")).await;
    assert_eq!(st, 403);
    assert!(v["error"].as_str().unwrap().contains("verificación en dos pasos"));
    assert_eq!(get(&dev, format!("{b}/auth/me")).await.0, 200);
    assert_eq!(get(&dev, format!("{b}/account/security")).await.0, 200);
    // Ana (administradora, sin 2FA) también queda obligada…
    assert_eq!(get(&ana, format!("{b}/mail/threads")).await.0, 403);
    // …pero la clave de API de Bruno no cambia.
    assert_eq!(anon.get(format!("{b}/mail/threads")).bearer_auth(&key).send().await.unwrap().status(), 200);
    // Bruno la activa y ya puede trabajar.
    app.enrol_totp(&dev).await;
    assert_eq!(get(&dev, format!("{b}/mail/threads")).await.0, 200);
    // Las rutas de administración siguen accesibles para que Ana pueda desactivar la política tras activar la suya.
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
    // Segundo dispositivo: aviso por correo «Nuevo inicio de sesión».
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE subject = 'Nuevo inicio de sesión en tu cuenta'").fetch_one(&app.db).await.unwrap();
    assert_eq!(n, 1);
    // El mismo navegador otra vez: sin aviso.
    app.password(&phone, "ana@rustmail.test", "clave-segura-1").await;
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE subject = 'Nuevo inicio de sesión en tu cuenta'").fetch_one(&app.db).await.unwrap();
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
    // Bruno no puede cerrar sesiones de Ana.
    let bruno = app.session("bruno@rustmail.test", "clave-segura-2").await;
    let (_, v) = get(&laptop, format!("{b}/account/sessions")).await;
    let id = v["sessions"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(bruno.delete(format!("{b}/account/sessions/{id}")).send().await.unwrap().status(), 404);
    assert_eq!(app.me(&laptop).await, 200);
}

// ---------- Llaves de acceso con un autenticador de software ----------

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
    /// Responde a `navigator.credentials.create` (atestación «none», UP + UV).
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
        let client_data = json!({"type": "webauthn.create", "challenge": pk["challenge"], "origin": ORIGIN, "crossOrigin": false}).to_string();
        let cred = json!({
            "id": b64(&cred_id), "rawId": b64(&cred_id), "type": "public-key",
            "response": {"attestationObject": b64(&att), "clientDataJSON": b64(client_data.as_bytes())},
            "extensions": {},
        });
        let user_handle = unb64(pk["user"]["id"].as_str().unwrap());
        (SoftKey { sk, cred_id, user_handle, counter: 0 }, cred)
    }

    /// Responde a `navigator.credentials.get`.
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

    // Alta: opciones con preferencia de llave descubrible; el estado vive en el servidor.
    let (st, start) = post(&ana, format!("{b}/account/security/passkeys/register/start"), json!({})).await;
    assert_eq!(st, 200, "{start}");
    assert_eq!(start["options"]["publicKey"]["rp"]["id"], "rustmail.test");
    assert_eq!(start["options"]["publicKey"]["authenticatorSelection"]["residentKey"], "preferred");
    let token = start["token"].as_str().unwrap().to_string();
    let (mut key, cred) = SoftKey::create(&start["options"]);

    // El token de otra persona no sirve, y el de Ana no se puede usar en otra ceremonia.
    let (st, _) = post(&bruno, format!("{b}/account/security/passkeys/register/finish"), json!({"token": token, "name": "Robada", "credential": cred})).await;
    assert_eq!(st, 400);
    let (st, v) = post(&ana, format!("{b}/account/security/passkeys/register/finish"), json!({"token": token, "name": "MacBook", "credential": cred})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["passkey"]["name"], "MacBook");
    assert_eq!(v["recovery_codes"].as_array().unwrap().len(), 10, "primera llave → códigos de recuperación");
    let pk_id = v["passkey"]["id"].as_str().unwrap().to_string();
    // Repetir la misma ceremonia: el estado era de un solo uso.
    let (st, v) = post(&ana, format!("{b}/account/security/passkeys/register/finish"), json!({"token": token, "name": "Otra", "credential": cred})).await;
    assert_eq!(st, 400);
    assert!(v["error"].as_str().unwrap().contains("caducado"));
    // La misma credencial no se puede registrar dos veces.
    let (_, start2) = post(&ana, format!("{b}/account/security/passkeys/register/start"), json!({})).await;
    assert_eq!(start2["options"]["publicKey"]["excludeCredentials"].as_array().unwrap().len(), 1);

    // Renombrar y listar.
    let r = ana.patch(format!("{b}/account/security/passkeys/{pk_id}")).json(&json!({"name": "MacBook Pro"})).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(bruno.patch(format!("{b}/account/security/passkeys/{pk_id}")).json(&json!({"name": "x"})).send().await.unwrap().status(), 404);
    let (_, s) = get(&ana, format!("{b}/account/security")).await;
    assert_eq!(s["passkeys"][0]["name"], "MacBook Pro");
    assert_eq!(s["mfa_enabled"], true);

    // Entrar solo con la llave (botón o autocompletado): sin contraseña ni segundo paso.
    let dev = browser();
    let (st, start) = post(&dev, format!("{b}/auth/passkey/start"), json!({})).await;
    assert_eq!(st, 200);
    assert_eq!(start["options"]["mediation"], "conditional");
    let assertion = key.get(&start["options"]);
    let (st, v) = post(&dev, format!("{b}/auth/passkey/finish"), json!({"token": start["token"], "credential": assertion})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["user"]["email"], "ana@rustmail.test");
    assert_eq!(app.me(&dev).await, 200);
    // Reutilizar la ceremonia o la aserción: rechazado.
    let (st, _) = post(&browser(), format!("{b}/auth/passkey/finish"), json!({"token": start["token"], "credential": assertion})).await;
    assert_eq!(st, 401);
    // Una aserción con la firma de otra clave: rechazada.
    let (_, start) = post(&browser(), format!("{b}/auth/passkey/start"), json!({})).await;
    let mut forged = SoftKey { sk: SigningKey::from_slice(&rand_bytes::<32>()).unwrap(), cred_id: key.cred_id.clone(), user_handle: key.user_handle.clone(), counter: 10 };
    let (st, _) = post(&browser(), format!("{b}/auth/passkey/finish"), json!({"token": start["token"], "credential": forged.get(&start["options"])})).await;
    assert_eq!(st, 401);
    let (_, l) = get(&ana, format!("{b}/account/security")).await;
    assert!(l["passkeys"][0]["last_used_at"].is_i64());

    // La llave como segundo paso tras la contraseña.
    let dev = browser();
    let (_, v) = app.password(&dev, "ana@rustmail.test", "clave-segura-1").await;
    assert_eq!(v["methods"], json!(["passkey", "recovery"]));
    // Sin pedir antes el reto, terminar no sirve.
    let (st, _) = post(&dev, format!("{b}/auth/mfa/passkey/finish"), json!({"credential": key.get(&start["options"])})).await;
    assert_eq!(st, 401);
    let (st, opts) = post(&dev, format!("{b}/auth/mfa/passkey/start"), json!({})).await;
    assert_eq!(st, 200, "{opts}");
    assert_eq!(opts["options"]["publicKey"]["allowCredentials"].as_array().unwrap().len(), 1);
    let (st, v) = post(&dev, format!("{b}/auth/mfa/passkey/finish"), json!({"credential": key.get(&opts["options"])})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(app.me(&dev).await, 200);

    // La llave de Ana no vale como segundo paso de Bruno.
    app.enrol_totp(&bruno).await;
    let dev = browser();
    app.password(&dev, "bruno@rustmail.test", "clave-segura-2").await;
    assert_eq!(post(&dev, format!("{b}/auth/mfa/passkey/start"), json!({})).await.0, 400, "Bruno no tiene llaves");

    // Eliminar la única llave apaga la verificación en dos pasos de Ana.
    assert_eq!(ana.delete(format!("{b}/account/security/passkeys/{pk_id}")).send().await.unwrap().status(), 200);
    let (_, s) = get(&ana, format!("{b}/account/security")).await;
    assert_eq!(s["mfa_enabled"], false);
    let (_, start) = post(&browser(), format!("{b}/auth/passkey/start"), json!({})).await;
    let (st, _) = post(&browser(), format!("{b}/auth/passkey/finish"), json!({"token": start["token"], "credential": key.get(&start["options"])})).await;
    assert_eq!(st, 401, "una llave eliminada ya no abre sesión");
}
