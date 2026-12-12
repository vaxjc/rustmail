//! Accounts and security end to end: single sign-on with a fake OpenID Connect provider (discovery,
//! JWKS, PKCE, state, nonce, linking and creating accounts, two-step verification after the
//! provider), password recovery by email, the admin audit log (filters, CSV, retention), persistent
//! attempt limits with manual unblocking, `rustmail promote`/`demote` and the security headers.

use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing,
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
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
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

const ORIGIN: &str = "http://rustmail.test";

struct App {
    root: String,
    base: String,
    db: Db,
    queue: Queue,
    ing: Ingestor,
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
    let web = dir.path().join("web");
    std::fs::create_dir_all(&web).unwrap();
    std::fs::write(web.join("index.html"), "<!doctype html><title>RustMail</title>").unwrap();
    let blobs: Arc<dyn BlobStore> = Arc::new(FsBlobStore::new(dir.path().join("blobs")));
    let events = Events::default();
    let ing = Ingestor::new(db.clone(), blobs, Arc::new(NoAuth), events.clone());
    let queue = Queue::new(db.clone());
    let state = AppState::new(
        db.clone(),
        ing.clone(),
        queue.clone(),
        events,
        HttpConfig {
            base_url: ORIGIN.into(),
            ice_servers: json!([]),
            secure_cookies: false,
            web_dir: web,
            hostname: "mx.rustmail.test".into(),
            smtp_addr: "127.0.0.1:2525".into(),
            max_message_bytes: 1024 * 1024,
            cloudflare_api: "http://127.0.0.1:9".into(),
        },
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, api::router(state).into_make_service_with_connect_info::<std::net::SocketAddr>()).await.unwrap()
    });
    App { root: format!("http://{addr}"), base: format!("http://{addr}/api"), db, queue, ing, _dir: (dir, tdb) }
}

/// A browser: keeps cookies and doesn't follow redirects (to see where the server sends it).
fn browser() -> reqwest::Client {
    reqwest::Client::builder()
        .cookie_store(true)
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) Chrome/131.0 Safari/537.36")
        .build()
        .unwrap()
}

async fn send(c: &reqwest::Client, method: reqwest::Method, url: String, body: Value) -> (u16, Value) {
    let r = c.request(method, &url).json(&body).send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
}

async fn post(c: &reqwest::Client, url: String, body: Value) -> (u16, Value) {
    send(c, reqwest::Method::POST, url, body).await
}

async fn put(c: &reqwest::Client, url: String, body: Value) -> (u16, Value) {
    send(c, reqwest::Method::PUT, url, body).await
}

async fn get(c: &reqwest::Client, url: String) -> (u16, Value) {
    let r = c.get(&url).send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
}

impl App {
    async fn login(&self, c: &reqwest::Client, email: &str, password: &str) -> (u16, Value) {
        post(c, format!("{}/auth/login", self.base), json!({"email": email, "password": password})).await
    }

    async fn session(&self, email: &str, password: &str) -> reqwest::Client {
        let c = browser();
        let (st, v) = self.login(&c, email, password).await;
        assert_eq!(st, 200, "{v}");
        assert!(v["user"].is_object(), "{v}");
        c
    }

    async fn me(&self, c: &reqwest::Client) -> (u16, Value) {
        get(c, format!("{}/auth/me", self.base)).await
    }
}

fn callback_url(base: &str, pairs: &[(&str, &str)]) -> String {
    let mut q = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in pairs {
        q.append_pair(k, v);
    }
    format!("{base}/auth/oidc/callback?{}", q.finish())
}

fn location(r: &reqwest::Response) -> String {
    r.headers().get("location").map(|v| v.to_str().unwrap().to_string()).unwrap_or_default()
}

// ---------- A fake OpenID Connect provider ----------

struct Provider {
    issuer: String,
    key: EcdsaKeyPair,
    /// code → (claims of the ID token, PKCE challenge).
    codes: Mutex<HashMap<String, (Value, String)>>,
    /// Requests to the token endpoint with a wrong client secret.
    bad_secret: Mutex<u32>,
}

const CLIENT_ID: &str = "rustmail-test";
const CLIENT_SECRET: &str = "s3cr3t-del-cliente";

fn b64(b: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(b)
}

impl Provider {
    fn id_token(&self, claims: &Value) -> String {
        let h = b64(json!({"alg": "ES256", "kid": "k1", "typ": "JWT"}).to_string().as_bytes());
        let c = b64(claims.to_string().as_bytes());
        let sig = self.key.sign(&ring::rand::SystemRandom::new(), format!("{h}.{c}").as_bytes()).unwrap();
        format!("{h}.{c}.{}", b64(sig.as_ref()))
    }

    /// The person signs in at the provider: the authorization URL that RustMail sent the browser to
    /// gets a code for these claims (with the request's nonce).
    fn authorize(&self, auth_url: &str, mut claims: Value) -> (String, String) {
        let u = reqwest::Url::parse(auth_url).unwrap();
        let q: HashMap<String, String> = u.query_pairs().into_owned().collect();
        assert_eq!(q["response_type"], "code");
        assert_eq!(q["client_id"], CLIENT_ID);
        assert_eq!(q["redirect_uri"], format!("{ORIGIN}/api/auth/oidc/callback"));
        assert_eq!(q["code_challenge_method"], "S256");
        assert!(q["scope"].split(' ').any(|s| s == "openid"));
        let now = rustmail::util::now();
        claims["iss"] = json!(self.issuer);
        claims["aud"] = json!(CLIENT_ID);
        claims["iat"] = json!(now);
        claims["exp"] = json!(now + 300);
        if claims.get("nonce").is_none() {
            claims["nonce"] = json!(q["nonce"]);
        }
        let code = format!("code-{}", rand_hex());
        self.codes.lock().unwrap().insert(code.clone(), (claims, q["code_challenge"].clone()));
        (code, q["state"].clone())
    }
}

fn rand_hex() -> String {
    hex::encode(rand::random::<[u8; 8]>())
}

async fn discovery(State(p): State<Arc<Provider>>) -> Json<Value> {
    Json(json!({
        "issuer": p.issuer,
        "authorization_endpoint": format!("{}/authorize", p.issuer),
        "token_endpoint": format!("{}/token", p.issuer),
        "jwks_uri": format!("{}/jwks", p.issuer),
        "token_endpoint_auth_methods_supported": ["client_secret_basic"],
    }))
}

async fn jwks(State(p): State<Arc<Provider>>) -> Json<Value> {
    let pk = p.key.public_key().as_ref();
    Json(
        json!({"keys": [{"kty": "EC", "crv": "P-256", "kid": "k1", "use": "sig", "alg": "ES256", "x": b64(&pk[1..33]), "y": b64(&pk[33..65])}]}),
    )
}

async fn token(State(p): State<Arc<Provider>>, headers: HeaderMap, body: String) -> axum::response::Response {
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes()).into_owned().collect();
    let basic = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{CLIENT_ID}:{CLIENT_SECRET}")));
    if headers.get("authorization").and_then(|v| v.to_str().ok()) != Some(basic.as_str()) {
        *p.bad_secret.lock().unwrap() += 1;
        return (StatusCode::UNAUTHORIZED, Json(json!({"error": "invalid_client"}))).into_response();
    }
    let Some((claims, challenge)) = form.get("code").and_then(|c| p.codes.lock().unwrap().remove(c)) else {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": "invalid_grant"}))).into_response();
    };
    let verifier = form.get("code_verifier").cloned().unwrap_or_default();
    if b64(&Sha256::digest(verifier.as_bytes())) != challenge || form.get("grant_type").map(String::as_str) != Some("authorization_code") {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": "invalid_grant"}))).into_response();
    }
    Json(json!({"id_token": p.id_token(&claims), "access_token": "at", "token_type": "Bearer"})).into_response()
}

async fn provider() -> Arc<Provider> {
    let rng = ring::rand::SystemRandom::new();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
    let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &rng).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let issuer = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let p = Arc::new(Provider { issuer, key, codes: Mutex::default(), bad_secret: Mutex::default() });
    let app = Router::new()
        .route("/.well-known/openid-configuration", routing::get(discovery))
        .route("/jwks", routing::get(jwks))
        .route("/token", routing::post(token))
        .with_state(p.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    p
}

impl App {
    async fn configure_sso(&self, admin: &reqwest::Client, p: &Provider, extra: Value) {
        let mut body = json!({
            "enabled": true,
            "provider_name": "Acme ID",
            "issuer": p.issuer,
            "client_id": CLIENT_ID,
            "client_secret": CLIENT_SECRET,
            "allowed_domains": [],
            "auto_create": false,
        });
        for (k, v) in extra.as_object().unwrap() {
            body[k] = v.clone();
        }
        let (st, v) = put(admin, format!("{}/admin/sso", self.base), body).await;
        assert_eq!(st, 200, "{v}");
    }

    /// Starts a sign-in with the provider in `c` → the provider's URL.
    async fn sso_start(&self, c: &reqwest::Client, next: &str) -> String {
        let (st, v) = post(c, format!("{}/auth/oidc/start", self.base), json!({"next": next})).await;
        assert_eq!(st, 200, "{v}");
        v["url"].as_str().unwrap().to_string()
    }

    async fn callback(&self, c: &reqwest::Client, code: &str, state: &str) -> reqwest::Response {
        c.get(callback_url(&self.base, &[("code", code), ("state", state)])).send().await.unwrap()
    }

    /// Full sign-in with the provider for these claims → where the browser ends up.
    async fn sso(&self, c: &reqwest::Client, p: &Provider, claims: Value) -> String {
        let url = self.sso_start(c, "/calendar").await;
        let (code, state) = p.authorize(&url, claims);
        let r = self.callback(c, &code, &state).await;
        assert!(r.status().is_redirection(), "{}", r.status());
        location(&r)
    }
}

#[tokio::test]
async fn sso_links_creates_and_refuses() {
    let app = start().await;
    let b = &app.base;
    let p = provider().await;
    let anon = browser();
    // Off: no button and no sign-in.
    assert_eq!(get(&anon, format!("{b}/auth/sso")).await.1["enabled"], false);
    assert_eq!(post(&anon, format!("{b}/auth/oidc/start"), json!({})).await.0, 404);

    let ana = app.session("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.session("bruno@rustmail.test", "clave-segura-2").await;
    assert_eq!(put(&bruno, format!("{b}/admin/sso"), json!({"enabled": false})).await.0, 403);
    // Turning it on with an unreachable provider is refused.
    let (st, v) = put(
        &ana,
        format!("{b}/admin/sso"),
        json!({"enabled": true, "provider_name": "X", "issuer": "http://127.0.0.1:9", "client_id": "a", "client_secret": "b"}),
    )
    .await;
    assert_eq!(st, 400, "{v}");
    // Only https (or this machine).
    let (st, _) = put(&ana, format!("{b}/admin/sso"), json!({"enabled": false, "issuer": "http://idp.example.com"})).await;
    assert_eq!(st, 400);
    let (st, v) = post(&ana, format!("{b}/admin/sso/test"), json!({"enabled": false, "issuer": p.issuer, "client_id": CLIENT_ID})).await;
    assert_eq!((st, &v["ok"]), (200, &json!(true)), "{v}");

    app.configure_sso(&ana, &p, json!({})).await;
    let (_, v) = get(&ana, format!("{b}/admin/sso")).await;
    assert_eq!(v["config"]["has_secret"], true);
    assert_eq!(v["config"]["redirect_uri"], format!("{ORIGIN}/api/auth/oidc/callback"));
    assert!(!v.to_string().contains(CLIENT_SECRET), "the secret is never returned: {v}");
    // Encrypted at rest with the master key, like every other secret.
    assert!(rustmail::settings::is_sensitive(rustmail::oidc::SETTINGS_KEY));
    // Saving again without the secret keeps it.
    app.configure_sso(&ana, &p, json!({"client_secret": ""})).await;
    let (_, v) = get(&anon, format!("{b}/auth/sso")).await;
    assert_eq!((v["enabled"].clone(), v["provider_name"].clone()), (json!(true), json!("Acme ID")));

    // Links the existing account by its verified email; the session opens and goes to `next`.
    let c = browser();
    let to = app.sso(&c, &p, json!({"sub": "u-bruno", "email": "Bruno@RustMail.test", "email_verified": true, "name": "Bruno"})).await;
    assert_eq!(to, "/calendar");
    let (st, me) = app.me(&c).await;
    assert_eq!((st, me["user"]["email"].as_str().or(me["email"].as_str())), (200, Some("bruno@rustmail.test")), "{me}");
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM user_identities WHERE subject = 'u-bruno'").fetch_one(&app.db).await.unwrap();
    assert_eq!(n, 1);
    // Later on the link is by `sub`, even if the provider changes the email.
    let c = browser();
    assert_eq!(app.sso(&c, &p, json!({"sub": "u-bruno", "email": "otro@example.org"})).await, "/calendar");
    assert_eq!(app.me(&c).await.0, 200);

    // Without a verified email, no link.
    let c = browser();
    let to = app.sso(&c, &p, json!({"sub": "u-x", "email": "ana@rustmail.test", "email_verified": false})).await;
    assert_eq!(to, "/login?sso_error=unverified");
    assert_eq!(app.me(&c).await.0, 401);
    // A domain that isn't allowed (the organization's by default).
    let to = app.sso(&browser(), &p, json!({"sub": "u-y", "email": "eva@otro.test", "email_verified": true})).await;
    assert_eq!(to, "/login?sso_error=domain");
    // No account and creating them isn't allowed.
    let to = app.sso(&browser(), &p, json!({"sub": "u-carla", "email": "carla@rustmail.test", "email_verified": true})).await;
    assert_eq!(to, "/login?sso_error=no_account");
    // With auto_create, the account is created in the organization's domain.
    app.configure_sso(&ana, &p, json!({"auto_create": true})).await;
    let c = browser();
    let to = app.sso(&c, &p, json!({"sub": "u-carla", "email": "carla@rustmail.test", "email_verified": true, "name": "Carla Ruiz"})).await;
    assert_eq!(to, "/calendar");
    let carla = users::user_by_email(&app.db, "carla@rustmail.test").await.unwrap().unwrap();
    assert_eq!(carla.name, "Carla Ruiz");
    assert!(!carla.is_admin);
    // Allowed domains: only those listed.
    app.configure_sso(&ana, &p, json!({"auto_create": false, "allowed_domains": ["example.org"]})).await;
    let to = app.sso(&browser(), &p, json!({"sub": "u-ana", "email": "ana@rustmail.test", "email_verified": true})).await;
    assert_eq!(to, "/login?sso_error=domain");
    // A deactivated account can't sign in.
    sqlx::query("UPDATE users SET disabled = TRUE WHERE email = 'carla@rustmail.test'").execute(&app.db).await.unwrap();
    let to = app.sso(&browser(), &p, json!({"sub": "u-carla"})).await;
    assert_eq!(to, "/login?sso_error=disabled");
}

#[tokio::test]
async fn sso_state_nonce_pkce_and_secret() {
    let app = start().await;
    let b = &app.base;
    let p = provider().await;
    let ana = app.session("ana@rustmail.test", "clave-segura-1").await;
    app.configure_sso(&ana, &p, json!({})).await;
    let claims = json!({"sub": "u-bruno", "email": "bruno@rustmail.test", "email_verified": true});

    // A `state` this browser didn't start (login CSRF) is refused.
    let c = browser();
    let url = app.sso_start(&c, "/mail/inbox").await;
    let (code, state) = p.authorize(&url, claims.clone());
    let other = browser();
    let r = app.callback(&other, &code, &state).await;
    assert_eq!(location(&r), "/login?sso_error=state");
    assert_eq!(app.me(&other).await.0, 401);
    // A wrong state in the same browser either.
    let r = app.callback(&c, &code, "otro").await;
    assert_eq!(location(&r), "/login?sso_error=state");

    // Single-use: the second time with the same state is refused.
    let c = browser();
    let url = app.sso_start(&c, "//evil.example/x").await;
    let (code, state) = p.authorize(&url, claims.clone());
    let cookie_jar_state = state.clone();
    let r = app.callback(&c, &code, &state).await;
    assert_eq!(location(&r), "/mail/inbox", "an external `next` is ignored");
    let r = c
        .get(callback_url(b, &[("code", code.as_str()), ("state", state.as_str())]))
        .header("cookie", format!("oidc_state={cookie_jar_state}"))
        .send()
        .await
        .unwrap();
    assert_eq!(location(&r), "/login?sso_error=state");

    // A different nonce in the ID token.
    let c = browser();
    let url = app.sso_start(&c, "/").await;
    let mut bad = claims.clone();
    bad["nonce"] = json!("otro-nonce");
    let (code, state) = p.authorize(&url, bad);
    assert_eq!(location(&app.callback(&c, &code, &state).await), "/login?sso_error=failed");
    assert_eq!(app.me(&c).await.0, 401);

    // The provider cancelled.
    let c = browser();
    let url = app.sso_start(&c, "/").await;
    let (_, state) = p.authorize(&url, claims.clone());
    let r = c.get(callback_url(b, &[("error", "access_denied"), ("state", state.as_str())])).send().await.unwrap();
    assert_eq!(location(&r), "/login?sso_error=denied");

    // A wrong verifier (PKCE): a code stolen from the URL doesn't work in another sign-in.
    let c1 = browser();
    let url1 = app.sso_start(&c1, "/").await;
    let (code1, _) = p.authorize(&url1, claims.clone());
    let c2 = browser();
    let url2 = app.sso_start(&c2, "/").await;
    let (_, state2) = p.authorize(&url2, claims.clone());
    assert_eq!(location(&app.callback(&c2, &code1, &state2).await), "/login?sso_error=failed");

    // The secret is sent to the token endpoint; changing the client ID without a secret forgets it.
    assert_eq!(*p.bad_secret.lock().unwrap(), 0);
    let (st, v) = put(
        &ana,
        format!("{b}/admin/sso"),
        json!({"enabled": true, "provider_name": "Acme ID", "issuer": p.issuer, "client_id": "otro-cliente", "client_secret": ""}),
    )
    .await;
    assert_eq!(st, 400, "{v}");
}

#[tokio::test]
async fn sso_keeps_two_step_verification() {
    let app = start().await;
    let b = &app.base;
    let p = provider().await;
    let ana = app.session("ana@rustmail.test", "clave-segura-1").await;
    app.configure_sso(&ana, &p, json!({})).await;
    // Bruno turns on TOTP.
    let bruno = app.session("bruno@rustmail.test", "clave-segura-2").await;
    let (_, v) = post(&bruno, format!("{b}/account/security/totp/start"), json!({})).await;
    let secret = security::base32_decode(v["secret"].as_str().unwrap()).unwrap();
    let code = |off: i64| format!("{:06}", security::totp_at(&secret, security::totp_step(rustmail::util::now()) + off));
    assert_eq!(post(&bruno, format!("{b}/account/security/totp/confirm"), json!({"code": code(0)})).await.0, 200);

    let c = browser();
    let to = app.sso(&c, &p, json!({"sub": "u-bruno", "email": "bruno@rustmail.test", "email_verified": true})).await;
    assert_eq!(to, "/login?sso=mfa&next=%2Fcalendar");
    assert_eq!(app.me(&c).await.0, 401, "no session until the second step");
    let (st, v) = get(&c, format!("{b}/auth/mfa/pending")).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["methods"], json!(["totp", "recovery"]));
    assert_eq!(v["email"], "bruno@rustmail.test");
    assert_eq!(get(&browser(), format!("{b}/auth/mfa/pending")).await.0, 401);
    let (st, v) = post(&c, format!("{b}/auth/mfa/totp"), json!({"code": code(1), "remember": false})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(app.me(&c).await.0, 200);
}

// ---------- Password recovery ----------

/// The reset link that arrived at Bruno's mailbox (the recovery address in this test).
async fn reset_link(app: &App, after: usize) -> String {
    let db = &app.db;
    for _ in 0..100 {
        // Delivers what's queued (there's no worker in these tests).
        while rustmail::ingest::run_once(&app.queue, &app.ing).await.unwrap() {}
        let bodies: Vec<String> = sqlx::query_scalar(
            "SELECT text_body FROM messages WHERE subject = 'Reset your RustMail password' AND text_body IS NOT NULL ORDER BY received_at, id",
        )
        .fetch_all(db)
        .await
        .unwrap();
        if bodies.len() > after {
            let body = &bodies[after];
            let start = body.find("/reset-password#").expect("link") + "/reset-password#".len();
            return body[start..].split_whitespace().next().unwrap().to_string();
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("the reset email didn't arrive");
}

async fn reset_mails(app: &App) -> i64 {
    while rustmail::ingest::run_once(&app.queue, &app.ing).await.unwrap() {}
    let db = &app.db;
    sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE subject = 'Reset your RustMail password'").fetch_one(db).await.unwrap()
}

#[tokio::test]
async fn password_recovery_by_email() {
    let app = start().await;
    let b = &app.base;
    let ana = app.session("ana@rustmail.test", "clave-segura-1").await;
    let other_session = app.session("ana@rustmail.test", "clave-segura-1").await;

    // The recovery address needs the password and can't be the account's own.
    let url = format!("{b}/account/recovery-email");
    assert_eq!(put(&ana, url.clone(), json!({"email": "bruno@rustmail.test", "password": "mala"})).await.0, 400);
    assert_eq!(put(&ana, url.clone(), json!({"email": "ana@rustmail.test", "password": "clave-segura-1"})).await.0, 400);
    let (st, v) = put(&ana, url.clone(), json!({"email": "Bruno@rustmail.test", "password": "clave-segura-1"})).await;
    assert_eq!((st, v["recovery_email"].clone()), (200, json!("bruno@rustmail.test")), "{v}");
    assert_eq!(get(&ana, format!("{b}/account/security")).await.1["recovery_email"], "bruno@rustmail.test");

    // The same answer whether or not the account exists (no enumeration).
    let anon = browser();
    let forgot = format!("{b}/auth/password/forgot");
    let (st1, v1) = post(&anon, forgot.clone(), json!({"email": "nadie@rustmail.test"})).await;
    let (st2, v2) = post(&anon, forgot.clone(), json!({"email": "ANA@rustmail.test"})).await;
    assert_eq!((st1, &v1), (st2, &v2));
    assert_eq!(st1, 200);
    let token = reset_link(&app, 0).await;
    assert_eq!(token.len(), 64, "{token}");
    let stored: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM password_resets WHERE token_hash = $1").bind(&token).fetch_one(&app.db).await.unwrap();
    assert_eq!(stored, 0, "only the hash is stored");
    let expires: i64 = sqlx::query_scalar("SELECT expires_at - created_at FROM password_resets").fetch_one(&app.db).await.unwrap();
    assert_eq!(expires, 30 * 60);
    // Bruno has no recovery address: nothing is sent.
    post(&anon, forgot.clone(), json!({"email": "bruno@rustmail.test"})).await;

    assert_eq!(post(&anon, format!("{b}/auth/password/check"), json!({"token": token})).await.1["valid"], true);
    assert_eq!(post(&anon, format!("{b}/auth/password/check"), json!({"token": "x"})).await.1["valid"], false);
    // Weak password: refused without using up the link.
    assert_eq!(post(&anon, format!("{b}/auth/password/reset"), json!({"token": token, "password": "123"})).await.0, 400);
    let (st, v) = post(&anon, format!("{b}/auth/password/reset"), json!({"token": token, "password": "nueva-clave-99"})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["email"], "ana@rustmail.test");
    // Single-use.
    let (st, _) = post(&anon, format!("{b}/auth/password/reset"), json!({"token": token, "password": "otra-clave-99"})).await;
    assert_eq!(st, 400);
    // Every session is closed; the new password works and the old one doesn't.
    assert_eq!(app.me(&ana).await.0, 401);
    assert_eq!(app.me(&other_session).await.0, 401);
    assert_eq!(app.login(&browser(), "ana@rustmail.test", "clave-segura-1").await.0, 401);
    app.session("ana@rustmail.test", "nueva-clave-99").await;
    assert_eq!(reset_mails(&app).await, 1, "no email for an account without a recovery address");

    // Expired links don't work.
    post(&anon, forgot.clone(), json!({"email": "ana@rustmail.test"})).await;
    let token = reset_link(&app, 1).await;
    sqlx::query("UPDATE password_resets SET expires_at = $1").bind(rustmail::util::now() - 1).execute(&app.db).await.unwrap();
    assert_eq!(post(&anon, format!("{b}/auth/password/reset"), json!({"token": token, "password": "nueva-clave-100"})).await.0, 400);

    // Per account: at most 3 requests an hour (silently, same answer).
    post(&anon, forgot.clone(), json!({"email": "ana@rustmail.test"})).await;
    let (st, _) = post(&anon, forgot.clone(), json!({"email": "ana@rustmail.test"})).await;
    assert_eq!(st, 200);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(reset_mails(&app).await, 3);
    // Per IP: 429 after 10 requests an hour.
    let mut last = 0;
    for i in 0..8 {
        last = post(&anon, forgot.clone(), json!({"email": format!("n{i}@rustmail.test")})).await.0;
    }
    assert_eq!(last, 429);
}

// ---------- Audit log ----------

#[tokio::test]
async fn audit_log_records_filters_and_exports() {
    let app = start().await;
    let b = &app.base;
    let ana = app.session("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.session("bruno@rustmail.test", "clave-segura-2").await;

    let (st, v) = post(
        &ana,
        format!("{b}/admin/users"),
        json!({"email": "carla@rustmail.test", "name": "Carla", "password": "clave-de-carla-1", "is_admin": false}),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    let (st, _) = put(&ana, format!("{b}/admin/security/policy"), json!({"require_mfa": false, "grace_days": 5})).await;
    assert_eq!(st, 200);
    // A refused change (validation) isn't recorded, and neither are reads or non-admins.
    assert_eq!(put(&ana, format!("{b}/admin/security/policy"), json!({"require_mfa": false, "grace_days": 999})).await.0, 400);
    assert_eq!(put(&bruno, format!("{b}/admin/security/policy"), json!({"require_mfa": true, "grace_days": 1})).await.0, 403);
    get(&ana, format!("{b}/admin/users")).await;

    assert_eq!(get(&bruno, format!("{b}/admin/audit")).await.0, 403);
    let (st, v) = get(&ana, format!("{b}/admin/audit")).await;
    assert_eq!(st, 200, "{v}");
    let entries = v["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2, "{v}");
    assert_eq!(entries[0]["action"], "PUT /admin/security/policy");
    assert_eq!(entries[0]["actor_email"], "ana@rustmail.test");
    assert_eq!(entries[0]["via"], "web");
    assert_eq!(entries[0]["details"]["grace_days"], 5);
    assert_eq!(entries[1]["action"], "POST /admin/users");
    assert_eq!(entries[1]["details"]["email"], "carla@rustmail.test");
    assert_eq!(entries[1]["details"]["password"], "[hidden]");
    assert!(!v.to_string().contains("clave-de-carla-1"));
    assert_eq!(v["retention_days"], 365);

    // Changing a user: the target is its email.
    let carla = users::user_by_email(&app.db, "carla@rustmail.test").await.unwrap().unwrap();
    let (st, _) = send(&ana, reqwest::Method::PATCH, format!("{b}/admin/users/{}", carla.id), json!({"is_admin": true})).await;
    assert_eq!(st, 200);
    let (_, v) = get(&ana, format!("{b}/admin/audit?target=carla")).await;
    assert_eq!(v["entries"].as_array().unwrap().len(), 1, "{v}");
    assert_eq!(v["entries"][0]["action"], "PATCH /admin/users/{id}");
    assert_eq!(v["entries"][0]["target"], "carla@rustmail.test");

    // Filters and pages.
    let (_, v) = get(&ana, format!("{b}/admin/audit?action=policy")).await;
    assert_eq!(v["entries"].as_array().unwrap().len(), 1);
    let (_, v) = get(&ana, format!("{b}/admin/audit?actor=bruno")).await;
    assert!(v["entries"].as_array().unwrap().is_empty());
    let (_, v) = get(&ana, format!("{b}/admin/audit?limit=2")).await;
    assert_eq!(v["entries"].as_array().unwrap().len(), 2);
    let next = v["next_before"].as_i64().unwrap();
    let (_, v) = get(&ana, format!("{b}/admin/audit?limit=2&before={next}")).await;
    assert_eq!(v["entries"].as_array().unwrap().len(), 1);
    assert!(v["next_before"].is_null());
    let now = rustmail::util::now();
    let (_, v) = get(&ana, format!("{b}/admin/audit?from={}", now + 3600)).await;
    assert!(v["entries"].as_array().unwrap().is_empty());

    // CSV.
    let r = ana.get(format!("{b}/admin/audit/export?action=users")).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert!(r.headers()["content-type"].to_str().unwrap().starts_with("text/csv"));
    assert!(r.headers()["content-disposition"].to_str().unwrap().starts_with("attachment; filename=\"rustmail-audit-"));
    let csv = r.text().await.unwrap();
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!(lines[0], "id,time,actor,via,action,target,details,ip,status");
    assert_eq!(lines.len(), 3, "{csv}");
    assert!(!csv.contains("clave-de-carla-1"));
    assert_eq!(bruno.get(format!("{b}/admin/audit/export")).send().await.unwrap().status(), 403);

    // Retention: limits, and old entries are deleted.
    assert_eq!(put(&ana, format!("{b}/admin/audit/settings"), json!({"retention_days": 3})).await.0, 400);
    sqlx::query("UPDATE audit_log SET created_at = created_at - 40 * 86400 WHERE action = 'POST /admin/users'")
        .execute(&app.db)
        .await
        .unwrap();
    let (st, v) = put(&ana, format!("{b}/admin/audit/settings"), json!({"retention_days": 30})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["purged"], 1);
    let (_, v) = get(&ana, format!("{b}/admin/audit")).await;
    assert_eq!(v["retention_days"], 30);
    assert!(v["entries"].as_array().unwrap().iter().any(|e| e["action"] == "PUT /admin/audit/settings"));
    assert!(!v["entries"].as_array().unwrap().iter().any(|e| e["action"] == "POST /admin/users"));
}

// ---------- Attempt limits ----------

#[tokio::test]
async fn attempt_limits_are_persistent_and_can_be_unblocked() {
    let app = start().await;
    let b = &app.base;
    let ana = app.session("ana@rustmail.test", "clave-segura-1").await;
    let c = browser();
    for _ in 0..10 {
        assert_eq!(app.login(&c, "bruno@rustmail.test", "mala").await.0, 401);
    }
    assert_eq!(app.login(&c, "bruno@rustmail.test", "clave-segura-2").await.0, 429);
    // In PostgreSQL: one row per failure.
    let n: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM auth_failures WHERE key = 'acct:bruno@rustmail.test'").fetch_one(&app.db).await.unwrap();
    assert_eq!(n, 10);

    // An IP with failures (through a trusted proxy).
    for _ in 0..3 {
        c.post(format!("{b}/auth/login"))
            .header("x-forwarded-for", "203.0.113.20")
            .json(&json!({"email": "nadie@rustmail.test", "password": "x"}))
            .send()
            .await
            .unwrap();
    }
    let (st, v) = get(&ana, format!("{b}/admin/security/failures")).await;
    assert_eq!(st, 200, "{v}");
    let entries = v["entries"].as_array().unwrap();
    assert_eq!(entries[0]["kind"], "account");
    assert_eq!(entries[0]["value"], "bruno@rustmail.test");
    assert_eq!(entries[0]["blocked"], true);
    assert!(entries[0]["blocked_until"].as_i64().unwrap() > rustmail::util::now());
    assert!(entries.iter().any(|e| e["kind"] == "ip" && e["value"] == "203.0.113.20" && e["blocked"] == false && e["failures"] == 3));
    assert_eq!(v["max_account_failures"], 10);
    assert_eq!(v["max_ip_failures"], 50);

    // Only admins; and the unblock clears it.
    let bruno_c = browser();
    assert_eq!(
        post(&bruno_c, format!("{b}/admin/security/failures/unblock"), json!({"kind": "account", "value": "bruno@rustmail.test"})).await.0,
        401
    );
    assert_eq!(post(&ana, format!("{b}/admin/security/failures/unblock"), json!({"kind": "user", "value": "x"})).await.0, 400);
    let (st, v) =
        post(&ana, format!("{b}/admin/security/failures/unblock"), json!({"kind": "account", "value": "Bruno@rustmail.test"})).await;
    assert_eq!((st, v["cleared"].clone()), (200, json!(10)), "{v}");
    assert_eq!(app.login(&browser(), "bruno@rustmail.test", "clave-segura-2").await.0, 200);
    let (_, v) = post(&ana, format!("{b}/admin/security/failures/unblock"), json!({"kind": "ip", "value": "203.0.113.20"})).await;
    assert_eq!(v["cleared"], 3);
    let (_, v) = get(&ana, format!("{b}/admin/audit?action=unblock")).await;
    assert_eq!(v["entries"][0]["details"]["value"], "203.0.113.20");

    // The sliding window: old failures no longer count.
    sqlx::query("INSERT INTO auth_failures (key, at) SELECT 'acct:bruno@rustmail.test', $1 FROM generate_series(1, 10)")
        .bind(rustmail::util::now() - 16 * 60)
        .execute(&app.db)
        .await
        .unwrap();
    assert_eq!(app.login(&browser(), "bruno@rustmail.test", "clave-segura-2").await.0, 200);
}

// ---------- rustmail promote / demote ----------

#[test]
fn promote_and_demote_from_the_command_line() {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let tdb = rt.block_on(db::testing::empty());
    let dir = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_rustmail"))
            .args(args)
            .env("RUSTMAIL_DATABASE_URL", &tdb.url)
            .env("RUSTMAIL_BLOB_DIR", dir.path().join("blobs"))
            .env("RUSTMAIL_MASTER_KEY_FILE", dir.path().join("master.key"))
            .env_remove("RUSTMAIL_MASTER_KEY")
            .env_remove("RUSTMAIL_KMS_KEY_ID")
            .env_remove("SUDO_USER")
            .env("RUST_LOG", "error")
            .env("HOME", dir.path())
            .env("USER", "operador")
            .output()
            .unwrap();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).to_string(),
            String::from_utf8_lossy(&out.stderr).to_string(),
        )
    };
    // Ana is the first: administrator.
    assert_eq!(run(&["add-user", "ana@rustmail.test", "Ana", "clave-segura-1"]).0, 0);
    assert_eq!(run(&["add-user", "bruno@rustmail.test", "Bruno", "clave-segura-2"]).0, 0);
    let pool = rt.block_on(sqlx::PgPool::connect(&tdb.url)).unwrap();
    let is_admin = |email: &str| rt.block_on(users::user_by_email(&pool, email)).unwrap().unwrap().is_admin;
    assert!(is_admin("ana@rustmail.test") && !is_admin("bruno@rustmail.test"));

    let (code, out, err) = run(&["promote", "Bruno@RustMail.test"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("bruno@rustmail.test is now an administrator"), "{out}");
    assert!(is_admin("bruno@rustmail.test"));
    let (code, out, _) = run(&["promote", "bruno@rustmail.test"]);
    assert_eq!(code, 0);
    assert!(out.contains("already"), "{out}");
    let (code, _, err) = run(&["promote", "nadie@rustmail.test"]);
    assert_eq!(code, 1);
    assert!(err.contains("There's no user nadie@rustmail.test"), "{err}");

    let (code, out, err) = run(&["demote", "ana@rustmail.test"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(!is_admin("ana@rustmail.test"));
    // Never the last active administrator.
    let (code, _, err) = run(&["demote", "bruno@rustmail.test"]);
    assert_eq!(code, 1);
    assert!(err.contains("only active administrator"), "{err}");
    assert!(is_admin("bruno@rustmail.test"));

    // Both changes are in the audit log.
    let rows: Vec<(String, String, Option<String>)> = rt
        .block_on(sqlx::query_as("SELECT action, actor_email, target FROM audit_log WHERE via = 'cli' ORDER BY id").fetch_all(&pool))
        .unwrap();
    assert_eq!(
        rows,
        vec![
            ("cli:promote".into(), "server command line (operador)".into(), Some("bruno@rustmail.test".into())),
            ("cli:demote".into(), "server command line (operador)".into(), Some("ana@rustmail.test".into())),
        ]
    );
    rt.block_on(pool.close());
}

// ---------- Security headers ----------

#[tokio::test]
async fn strict_csp_and_security_headers() {
    let app = start().await;
    for path in ["/", "/mail/inbox", "/meet/abc", "/drive", "/docs/d1", "/vault", "/reset-password"] {
        let r = reqwest::get(format!("{}{path}", app.root)).await.unwrap();
        assert_eq!(r.status(), 200, "{path}");
        let h = r.headers();
        let csp = h["content-security-policy"].to_str().unwrap();
        for part in [
            "default-src 'self'",
            "script-src 'self';",
            "connect-src 'self'",
            "media-src 'self' blob:",
            "worker-src 'self' blob:",
            "object-src 'none'",
            "base-uri 'self'",
            "form-action 'self'",
            "frame-ancestors 'none'",
        ] {
            assert!(csp.contains(part), "{path}: {part} in {csp}");
        }
        assert!(
            !csp.contains("unsafe-eval") && !csp.contains("wasm-unsafe-eval") && !csp.contains("script-src 'self' 'unsafe-inline'"),
            "{csp}"
        );
        assert!(!csp.contains("upgrade-insecure-requests"), "plain HTTP in this test");
        assert_eq!(h["cross-origin-opener-policy"], "same-origin", "{path}");
        assert_eq!(h["x-permitted-cross-domain-policies"], "none");
        assert_eq!(h["origin-agent-cluster"], "?1");
        assert_eq!(h["x-frame-options"], "DENY");
        assert_eq!(h["x-content-type-options"], "nosniff");
        // Meet: camera, microphone and screen sharing on this origin.
        let pp = h["permissions-policy"].to_str().unwrap();
        assert!(pp.contains("camera=(self)") && pp.contains("microphone=(self)") && pp.contains("display-capture=(self)"), "{pp}");
    }
    let r = reqwest::get(format!("{}/auth/sso", app.base)).await.unwrap();
    assert_eq!(r.headers()["content-security-policy"], "default-src 'none'; frame-ancestors 'none'");
    assert!(r.headers().get("cross-origin-opener-policy").is_none(), "only on the app's pages");
}
