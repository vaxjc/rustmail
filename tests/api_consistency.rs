//! API consistency:
//! - admin `PUT`/`PATCH` requests are partial updates (what isn't sent is kept; explicit `null`
//!   where it makes sense);
//! - web-only routes rejected in `apikeys::check`, before counting the key's request limit;
//! - status codes (400/403/409/429) and axum errors in the `{"error": "..."}` shape with our own messages.

use reqwest::Method;
use rustmail::{
    api::{self, AppState, HttpConfig},
    apikeys::{self, Scope},
    auth::NoAuth,
    blob::{BlobStore, FsBlobStore},
    db::{self, Db},
    events::Events,
    ingest::Ingestor,
    queue::Queue,
    users::{self, User},
};
use serde_json::{Value, json};
use std::sync::Arc;

struct App {
    base: String,
    db: Db,
    ana: User,
    bruno: User,
    _dir: (tempfile::TempDir, rustmail::db::testing::TestDb),
}

async fn start() -> App {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let dir = tempfile::tempdir().unwrap();
    let tdb = db::testing::new().await;
    let db = tdb.pool.clone();
    // The first user is an admin.
    let ana = users::create_user(&db, "ana@rustmail.test", "Ana", "clave-segura-1").await.unwrap();
    let bruno = users::create_user(&db, "bruno@rustmail.test", "Bruno", "clave-segura-2").await.unwrap();
    let blobs: Arc<dyn BlobStore> = Arc::new(FsBlobStore::new(dir.path().join("blobs")));
    let events = Events::default();
    let ing = Ingestor::new(db.clone(), blobs, Arc::new(NoAuth), events.clone());
    let state = AppState::new(
        db.clone(),
        ing,
        Queue::new(db.clone()),
        events,
        HttpConfig {
            base_url: "http://rustmail.test".into(),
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
    App { base: format!("http://{addr}/api"), db, ana, bruno, _dir: (dir, tdb) }
}

impl App {
    async fn login(&self, email: &str, password: &str) -> reqwest::Client {
        let c = reqwest::Client::builder().cookie_store(true).build().unwrap();
        let r = c.post(format!("{}/auth/login", self.base)).json(&json!({"email": email, "password": password})).send().await.unwrap();
        assert_eq!(r.status(), 200);
        c
    }
}

async fn call(c: &reqwest::Client, method: Method, url: String, body: Option<Value>) -> (u16, Value) {
    let mut r = c.request(method, url);
    if let Some(b) = body {
        r = r.json(&b);
    }
    let r = r.send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
}

async fn ok(c: &reqwest::Client, method: Method, url: String, body: Option<Value>) -> Value {
    let (st, v) = call(c, method.clone(), url.clone(), body).await;
    assert_eq!(st, 200, "{method} {url} → {v}");
    v
}

// ---------- Issue 1: partial updates ----------

#[tokio::test]
async fn admin_puts_are_partial_updates() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    use Method as M;

    // Random aliases: only what is sent changes; `domain: null` removes the fixed domain.
    sqlx::query("INSERT INTO domains (id, name, created_at) VALUES ('dom_x', 'alias.test', 0)").execute(&app.db).await.unwrap();
    ok(&ana, M::PUT, format!("{b}/admin/hidden-aliases"), Some(json!({"enabled": false, "max_per_user": 7, "domain": "alias.test"}))).await;
    let v = ok(&ana, M::PUT, format!("{b}/admin/hidden-aliases"), Some(json!({"max_per_user": 3}))).await;
    assert_eq!(v["settings"], json!({"enabled": false, "max_per_user": 3, "domain": "alias.test"}), "{v}");
    let v = ok(&ana, M::PUT, format!("{b}/admin/hidden-aliases"), Some(json!({}))).await;
    assert_eq!(v["settings"], json!({"enabled": false, "max_per_user": 3, "domain": "alias.test"}), "{v}");
    let v = ok(&ana, M::PUT, format!("{b}/admin/hidden-aliases"), Some(json!({"domain": null}))).await;
    assert_eq!(v["settings"], json!({"enabled": false, "max_per_user": 3, "domain": null}), "{v}");
    assert_eq!(call(&ana, M::PUT, format!("{b}/admin/hidden-aliases"), Some(json!({"max_per_user": 5000}))).await.0, 400);

    // Vault and PGP: each switch separately.
    let v = ok(&ana, M::PUT, format!("{b}/admin/vault/policy"), Some(json!({"allow_pgp": false}))).await;
    assert_eq!(v["policy"], json!({"allow_vault": true, "allow_pgp": false}));
    let v = ok(&ana, M::PUT, format!("{b}/admin/vault/policy"), Some(json!({"allow_vault": false}))).await;
    assert_eq!(v["policy"], json!({"allow_vault": false, "allow_pgp": false}), "allow_pgp doesn't go back to true");
    let v = ok(&ana, M::PUT, format!("{b}/admin/vault/policy"), Some(json!({}))).await;
    assert_eq!(v["policy"], json!({"allow_vault": false, "allow_pgp": false}));

    // Drive storage: without `default_quota_bytes` it is kept; `null` = no limit.
    let v = ok(
        &ana,
        M::PUT,
        format!("{b}/admin/drive/storage"),
        Some(json!({"backend": "local", "default_quota_bytes": 5000, "max_versions": 4})),
    )
    .await;
    assert_eq!((v["settings"]["default_quota_bytes"].as_i64(), v["settings"]["max_versions"].as_i64()), (Some(5000), Some(4)), "{v}");
    let v = ok(&ana, M::PUT, format!("{b}/admin/drive/storage"), Some(json!({"dedupe": false}))).await;
    assert_eq!((v["settings"]["default_quota_bytes"].as_i64(), v["settings"]["max_versions"].as_i64()), (Some(5000), Some(4)), "{v}");
    assert_eq!(v["settings"]["backend"], "local");
    let v = ok(&ana, M::PUT, format!("{b}/admin/drive/storage"), Some(json!({"default_quota_bytes": null}))).await;
    assert!(v["settings"]["default_quota_bytes"].is_null(), "{v}");
    assert_eq!(v["settings"]["max_versions"], 4);

    // A user's quota: `{}` changes nothing; `null` = no limit; `default: true` removes it.
    let quota = |v: &Value, email: &str| v["users"].as_array().unwrap().iter().find(|u| u["email"] == email).unwrap().clone();
    let url = format!("{b}/admin/drive/quotas/{}", app.bruno.id);
    ok(&ana, M::PUT, url.clone(), Some(json!({"quota_bytes": 1234}))).await;
    ok(&ana, M::PUT, url.clone(), Some(json!({}))).await;
    let u = quota(&ok(&ana, M::GET, format!("{b}/admin/drive/usage"), None).await, "bruno@rustmail.test");
    assert_eq!((u["custom_quota"].as_bool(), u["quota"].as_i64()), (Some(true), Some(1234)), "{u}");
    ok(&ana, M::PUT, url.clone(), Some(json!({"quota_bytes": null}))).await;
    let u = quota(&ok(&ana, M::GET, format!("{b}/admin/drive/usage"), None).await, "bruno@rustmail.test");
    assert_eq!((u["custom_quota"].as_bool(), u["quota"].is_null()), (Some(true), true), "{u}");
    assert_eq!(call(&ana, M::PUT, url.clone(), Some(json!({"default": true, "quota_bytes": 5}))).await.0, 400);
    ok(&ana, M::PUT, url.clone(), Some(json!({"default": true}))).await;
    let u = quota(&ok(&ana, M::GET, format!("{b}/admin/drive/usage"), None).await, "bruno@rustmail.test");
    assert_eq!(u["custom_quota"], false, "{u}");

    // Send limits.
    ok(
        &ana,
        M::PUT,
        format!("{b}/admin/security/send-limits"),
        Some(json!({"max_recipients": 5, "min_interval_secs": 30, "daily_recipients": 50})),
    )
    .await;
    let v = ok(&ana, M::PUT, format!("{b}/admin/security/send-limits"), Some(json!({"max_recipients": 8}))).await;
    assert_eq!(v["limits"], json!({"max_recipients": 8, "min_interval_secs": 30, "daily_recipients": 50}));

    // Two-step verification policy: changing the grace period doesn't turn off the requirement, or vice versa.
    ok(&ana, M::PUT, format!("{b}/admin/security/policy"), Some(json!({"require_mfa": false, "grace_days": 30}))).await;
    let v = ok(&ana, M::PUT, format!("{b}/admin/security/policy"), Some(json!({"grace_days": 12}))).await;
    assert_eq!((v["policy"]["require_mfa"].as_bool(), v["policy"]["grace_days"].as_i64()), (Some(false), Some(12)), "{v}");

    // Direct sending: a partial `settings` doesn't reset the rest.
    let before = ok(&ana, M::GET, format!("{b}/admin/sending"), None).await["settings"].clone();
    let v = ok(&ana, M::PUT, format!("{b}/admin/sending"), Some(json!({"settings": {"concurrency": 3}}))).await;
    assert_eq!(v["settings"]["concurrency"], 3);
    for k in ["per_destination", "sender_hour", "sender_day", "max_age_hours", "warmup_schedule", "ehlo_name"] {
        assert_eq!(v["settings"][k], before[k], "{k}");
    }
    ok(&ana, M::PUT, format!("{b}/admin/sending"), Some(json!({"settings": {"per_destination": 4}}))).await;
    let v = ok(&ana, M::GET, format!("{b}/admin/sending"), None).await;
    assert_eq!((v["settings"]["concurrency"].as_i64(), v["settings"]["per_destination"].as_i64()), (Some(3), Some(4)), "{v}");
    assert_eq!(call(&ana, M::PUT, format!("{b}/admin/sending"), Some(json!({"settings": {"concurrency": "muchas"}}))).await.0, 400);

    // Domain: `{}` doesn't remove the catch-all; `null` does.
    let dom = ok(&ana, M::POST, format!("{b}/admin/domains"), Some(json!({"name": "catch.test"}))).await["domain"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let v = ok(&ana, M::PATCH, format!("{b}/admin/domains/{dom}"), Some(json!({"catch_all": "ana@rustmail.test"}))).await;
    assert_eq!(v["domain"]["catch_all"], "ana@rustmail.test", "{v}");
    let v = ok(&ana, M::PATCH, format!("{b}/admin/domains/{dom}"), Some(json!({}))).await;
    assert_eq!(v["domain"]["catch_all"], "ana@rustmail.test", "{v}");
    let v = ok(&ana, M::PATCH, format!("{b}/admin/domains/{dom}"), Some(json!({"catch_all": null}))).await;
    assert!(v["domain"]["catch_all"].is_null(), "{v}");

    // Per-domain MTA-STS: without `max_age` and with the same mode, it is kept.
    let v = ok(&ana, M::PUT, format!("{b}/admin/domains/{dom}/mail-tls"), Some(json!({"mode": "testing", "max_age": 7200}))).await;
    assert_eq!(v["policy"]["max_age"].as_i64().or(v["max_age"].as_i64()), Some(7200), "{v}");
    let v = ok(&ana, M::PUT, format!("{b}/admin/domains/{dom}/mail-tls"), Some(json!({}))).await;
    assert_eq!(v["policy"]["max_age"].as_i64().or(v["max_age"].as_i64()), Some(7200), "{v}");

    // ACME: changing the email doesn't turn off or change the method.
    ok(
        &ana,
        M::PUT,
        format!("{b}/admin/mail-tls/acme"),
        Some(json!({"enabled": false, "email": "tls@rustmail.test", "staging": true, "challenge": "http-01"})),
    )
    .await;
    ok(&ana, M::PUT, format!("{b}/admin/mail-tls/acme"), Some(json!({"email": "otro@rustmail.test"}))).await;
    let s: Value = rustmail::settings::get(&app.db, rustmail::mail_tls::acme::SETTINGS_KEY).await.unwrap().unwrap();
    assert_eq!(
        (s["email"].as_str(), s["staging"].as_bool(), s["challenge"].as_str()),
        (Some("otro@rustmail.test"), Some(true), Some("http-01")),
        "{s}"
    );
}

// ---------- Issues 2, 3 and 5: web-only routes and reading limits with a key ----------

#[tokio::test]
async fn web_only_routes_are_rejected_before_rate_limit() {
    let app = start().await;
    let b = &app.base;
    let (_, key) = apikeys::create(&app.db, &app.ana.id, "auto", Scope::Admin, None).await.unwrap();
    let c = reqwest::Client::new();
    let web_only = "This can only be done from the web app, not with an API key";

    // Vault key routes, WKD/Autocrypt options, enable/disable and real-time editing.
    let routes: &[(Method, &str)] = &[
        (Method::PUT, "/vault/key"),
        (Method::DELETE, "/vault/key"),
        (Method::GET, "/vault/key/secret"),
        (Method::PUT, "/vault/key/public"),
        (Method::PUT, "/vault/key/recovery"),
        (Method::PUT, "/vault/key/password-wrap"),
        (Method::PATCH, "/vault/key/options"),
        (Method::POST, "/vault/enable"),
        (Method::POST, "/vault/disable"),
        (Method::GET, "/office/doc_x/ws"),
        (Method::PUT, "/admin/security/send-limits"),
    ];
    for (m, p) in routes {
        let r = c.request(m.clone(), format!("{b}{p}")).bearer_auth(&key).json(&json!({"publish_wkd": true})).send().await.unwrap();
        assert_eq!(r.status(), 403, "{m} {p}");
        let v: Value = r.json().await.unwrap();
        assert_eq!(v["error"], web_only, "{m} {p}: the rejection is the central one, not the handler's");
    }
    // Rejected before counting: more than 120 attempts don't use up the key's quota.
    for _ in 0..(api::KEY_RATE_PER_MIN + 10) {
        let r = c.patch(format!("{b}/vault/key/options")).bearer_auth(&key).json(&json!({"publish_wkd": true})).send().await.unwrap();
        assert_eq!(r.status(), 403);
    }
    let r = c.get(format!("{b}/vault/status")).bearer_auth(&key).send().await.unwrap();
    assert_eq!(r.status(), 200, "the key hasn't used up its quota on the rejections");

    // Send limits: an admin reads them with their key; changing them is still web-only.
    let r = c.get(format!("{b}/admin/security/send-limits")).bearer_auth(&key).send().await.unwrap();
    assert_eq!(r.status(), 200);
    let v: Value = r.json().await.unwrap();
    assert_eq!(v["limits"]["max_recipients"], 100, "{v}");
    let (_, bruno_key) = apikeys::create(&app.db, &app.bruno.id, "bruno", Scope::Admin, None).await.unwrap();
    assert_eq!(
        c.get(format!("{b}/admin/security/send-limits")).bearer_auth(&bruno_key).send().await.unwrap().status(),
        403,
        "owner isn't an admin"
    );
    assert_eq!(
        c.get(format!("{b}/admin/security")).bearer_auth(&key).send().await.unwrap().status(),
        403,
        "the rest of /admin/security is still web-only"
    );
    // With a web session everything stays the same.
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    assert_eq!(
        call(&ana, Method::PATCH, format!("{b}/vault/key/options"), Some(json!({"publish_wkd": true}))).await.0,
        404,
        "no encryption key yet"
    );
}

// ---------- Issue 5: 429 with Retry-After ----------

#[tokio::test]
async fn rate_limits_answer_429_with_retry_after() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    ok(
        &ana,
        Method::PUT,
        format!("{b}/admin/security/send-limits"),
        Some(json!({"max_recipients": 3, "min_interval_secs": 60, "daily_recipients": 0})),
    )
    .await;
    let rcpts = |n: usize| (0..n).map(|i| format!("p{i}@fuera.example")).collect::<Vec<_>>();

    // Per-message maximum: still 400 (the data is invalid), without Retry-After.
    let r = bruno.post(format!("{b}/mail/send")).json(&json!({"to": rcpts(4), "subject": "x", "text": "x"})).send().await.unwrap();
    assert_eq!(r.status(), 400);
    assert!(r.headers().get("retry-after").is_none());

    // Time between sends: 429 with Retry-After.
    assert_eq!(
        call(&bruno, Method::POST, format!("{b}/mail/send"), Some(json!({"to": rcpts(1), "subject": "1", "text": "x"}))).await.0,
        200
    );
    let r = bruno.post(format!("{b}/mail/send")).json(&json!({"to": rcpts(1), "subject": "2", "text": "x"})).send().await.unwrap();
    assert_eq!(r.status(), 429);
    let secs: i64 = r.headers().get("retry-after").unwrap().to_str().unwrap().parse().unwrap();
    assert!((1..=60).contains(&secs), "{secs}");
    let v: Value = r.json().await.unwrap();
    assert!(v["error"].as_str().unwrap().contains("Wait"), "{v}");

    // The same when sending a draft without delay.
    let d = ok(&bruno, Method::POST, format!("{b}/mail/drafts"), Some(json!({"to": rcpts(1), "subject": "b", "text": "b"}))).await;
    let id = d["draft"]["id"].as_str().or(d["id"].as_str()).unwrap().to_string();
    let r = bruno.post(format!("{b}/mail/drafts/{id}/send")).json(&json!({"delay_seconds": 0})).send().await.unwrap();
    assert_eq!(r.status(), 429);
    assert!(r.headers().get("retry-after").is_some());

    // Daily quota: 429 with Retry-After (when there's room within the 24 h window).
    ok(&ana, Method::PUT, format!("{b}/admin/security/send-limits"), Some(json!({"min_interval_secs": 0, "daily_recipients": 3}))).await;
    sqlx::query("UPDATE send_log SET sent_at = sent_at - 3600").execute(&app.db).await.unwrap();
    assert_eq!(
        call(&bruno, Method::POST, format!("{b}/mail/send"), Some(json!({"to": rcpts(2), "subject": "3", "text": "x"}))).await.0,
        200
    );
    let r = bruno.post(format!("{b}/mail/send")).json(&json!({"to": rcpts(1), "subject": "4", "text": "x"})).send().await.unwrap();
    assert_eq!(r.status(), 429);
    let secs: i64 = r.headers().get("retry-after").unwrap().to_str().unwrap().parse().unwrap();
    assert!(secs > 3600 && secs <= 86400, "{secs}");
}

// ---------- Issue 6: status codes and axum errors ----------

#[tokio::test]
async fn status_codes_and_json_rejections() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;

    // Random aliases: no body is fine; maximum and policy → 403; malformed data → 400/422.
    ok(&ana, Method::PUT, format!("{b}/admin/hidden-aliases"), Some(json!({"max_per_user": 1}))).await;
    let r = bruno.post(format!("{b}/mail/hidden-aliases")).send().await.unwrap();
    assert_eq!(r.status(), 200, "no body");
    let (st, v) = call(&bruno, Method::POST, format!("{b}/mail/hidden-aliases"), Some(json!({}))).await;
    assert_eq!(st, 403, "maximum reached: {v}");
    assert!(v["error"].as_str().unwrap().contains("maximum"), "{v}");
    ok(&ana, Method::PUT, format!("{b}/admin/hidden-aliases"), Some(json!({"enabled": false}))).await;
    assert_eq!(call(&ana, Method::POST, format!("{b}/mail/hidden-aliases"), Some(json!({}))).await.0, 403);
    let (st, v) = call(&ana, Method::POST, format!("{b}/mail/hidden-aliases"), Some(json!({"note": 5}))).await;
    assert_eq!(st, 422, "{v}");
    assert!(v["error"].as_str().unwrap().starts_with("Invalid data"), "{v}");
    let r = ana.post(format!("{b}/mail/hidden-aliases")).header("content-type", "application/json").body("{nota").send().await.unwrap();
    assert_eq!(r.status(), 400);
    assert!(r.json::<Value>().await.unwrap()["error"].as_str().unwrap().contains("JSON"));

    // Image proxy: missing parameters → 400.
    let (st, v) = call(&ana, Method::GET, format!("{b}/mail/proxy"), None).await;
    assert_eq!(st, 400, "{v}");
    assert_eq!(call(&ana, Method::GET, format!("{b}/mail/proxy?u=abc"), None).await.0, 400);

    // Rotating the certificate key without ACME: 409 (precondition), with our own message.
    let (st, v) = call(&ana, Method::POST, format!("{b}/admin/mail-tls/acme/rotate-key"), None).await;
    assert_eq!(st, 409, "{v}");
    assert!(v["error"].as_str().unwrap().contains("ACME"), "{v}");

    // Copying in Drive without a body: default options (previously, 415 in plain text).
    let r = ana.post(format!("{b}/drive/folders")).json(&json!({"name": "Carpeta"})).send().await.unwrap();
    assert_eq!(r.status(), 200);
    let id = r.json::<Value>().await.unwrap()["item"]["id"].as_str().unwrap().to_string();
    let r = ana.post(format!("{b}/drive/items/{id}/copy")).send().await.unwrap();
    assert_eq!(r.status(), 200, "no body");
    let r = ana.post(format!("{b}/drive/items/{id}/copy")).header("content-type", "application/json").body("").send().await.unwrap();
    assert_eq!(r.status(), 200, "empty body with a JSON Content-Type");
    let r = ana.post(format!("{b}/drive/items/{id}/copy")).header("content-type", "text/plain").body("hola").send().await.unwrap();
    assert_eq!(r.status(), 415);
    assert!(r.headers()["content-type"].to_str().unwrap().starts_with("application/json"));

    // axum rejections on any route: always JSON with our own message.
    let checks: Vec<(reqwest::RequestBuilder, u16, &str)> = vec![
        (ana.post(format!("{b}/mail/labels")).body("{}"), 415, "Content-Type"),
        (ana.post(format!("{b}/mail/labels")).header("content-type", "application/json").body("{"), 400, "JSON"),
        (ana.post(format!("{b}/mail/labels")).json(&json!({})), 422, "missing the “name” field"),
        (ana.post(format!("{b}/mail/labels")).json(&json!({"name": 3})), 422, "invalid data type"),
        (ana.delete(format!("{b}/mail/send")), 405, "Method not allowed"),
        (ana.get(format!("{b}/mail/threads?limit=muchos")), 400, "Invalid URL parameters"),
    ];
    for (req, code, needle) in checks {
        let r = req.send().await.unwrap();
        assert_eq!(r.status().as_u16(), code, "{needle}");
        assert!(r.headers()["content-type"].to_str().unwrap().starts_with("application/json"), "{needle}");
        let v: Value = r.json().await.unwrap();
        let msg = v["error"].as_str().unwrap_or_default();
        assert!(msg.contains(needle), "\"{msg}\" doesn't contain \"{needle}\"");
        assert!(!msg.contains("Failed to") && !msg.contains("missing field"), "no raw axum text: {msg}");
    }
}
