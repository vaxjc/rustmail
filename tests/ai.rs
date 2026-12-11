//! AI: organization and user settings, connection test, usage and quota.

use reqwest::Method;
use rustmail::{
    api::{self, AppState, HttpConfig},
    auth::NoAuth,
    blob::{BlobStore, FsBlobStore},
    db::{self, Db},
    events::Events,
    ingest::Ingestor,
    queue::Queue,
    users,
};
use serde_json::{Value, json};
use std::sync::Arc;

mod support;
use support::ai_mock::{AiMock, Reply};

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
    users::create_user(&db, "ana@rustmail.test", "Ana Ventas", "clave-segura-1").await.unwrap();
    users::create_user(&db, "bruno@rustmail.test", "Bruno Soporte", "clave-segura-2").await.unwrap();
    sqlx::query("UPDATE users SET is_admin = TRUE WHERE email = 'ana@rustmail.test'").execute(&db).await.unwrap();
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
    App { base: format!("http://{addr}/api"), db, _dir: (dir, tdb) }
}

async fn login(app: &App, email: &str, password: &str) -> reqwest::Client {
    let c = reqwest::Client::builder().cookie_store(true).build().unwrap();
    let r = c.post(format!("{}/auth/login", app.base)).json(&json!({"email": email, "password": password})).send().await.unwrap();
    assert_eq!(r.status(), 200, "login {email}");
    c
}

async fn call(c: &reqwest::Client, method: Method, url: String, body: Option<Value>) -> (u16, Value) {
    let mut r = c.request(method, &url);
    if let Some(b) = body {
        r = r.json(&b);
    }
    let r = r.send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
}

#[tokio::test]
async fn admin_config_test_status_quota_and_own_key() {
    let app = start().await;
    let b = &app.base;
    let mock = AiMock::start().await;
    let ana = login(&app, "ana@rustmail.test", "clave-segura-1").await;
    let bruno = login(&app, "bruno@rustmail.test", "clave-segura-2").await;

    // Not configured: off.
    let (st, v) = call(&bruno, Method::GET, format!("{b}/ai/status"), None).await;
    assert_eq!(st, 200);
    assert_eq!(v["available"], false);
    assert!(v["reason"].as_str().unwrap().contains("isn't turned on"), "{v}");
    // Admins only.
    assert_eq!(call(&bruno, Method::GET, format!("{b}/admin/ai"), None).await.0, 403);

    // Can't be turned on without a key.
    let (st, v) = call(&ana, Method::PUT, format!("{b}/admin/ai"), Some(json!({"enabled": true}))).await;
    assert_eq!(st, 400, "{v}");
    assert!(v["error"].as_str().unwrap().contains("key"));

    // Claude (Anthropic format) against the fake provider.
    let (st, v) = call(
        &ana,
        Method::PUT,
        format!("{b}/admin/ai"),
        Some(json!({"provider": {"kind": "anthropic", "base_url": mock.url, "api_key": "sk-ant-prueba-1234"}, "enabled": true, "org_instructions": "Firma siempre como Equipo RustMail."})),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["provider"]["key_hint"], "…1234");
    assert!(v.to_string().find("sk-ant-prueba").is_none(), "the key is never returned in full");
    assert_eq!(v["provider"]["effective_model"], "claude-opus-5-5");
    assert_eq!(v["provider"]["effective_fast_model"], "claude-haiku-5-5");

    // Connection test: models and response.
    mock.always(Reply::text("OK"));
    let (st, v) = call(&ana, Method::POST, format!("{b}/admin/ai/test"), Some(json!({}))).await;
    assert_eq!(st, 200);
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(v["reply"], "OK");
    assert_eq!(v["models"], json!(["modelo-a", "modelo-b"]));
    let (_, headers, body) = mock.requests().into_iter().find(|(p, _, _)| p == "/v1/messages").unwrap();
    assert_eq!(headers["x-api-key"], "sk-ant-prueba-1234");
    assert_eq!(headers["anthropic-version"], "2026-10-21");
    assert_eq!(headers["anthropic-beta"], "server-side-fallback-2026-07-01");
    assert_eq!(body["model"], "claude-opus-5-5");
    assert_eq!(body["stream"], true);
    assert!(body.get("temperature").is_none());

    // Provider errors: a clear message, not a 500.
    mock.always(Reply::Error(401, "invalid x-api-key".into()));
    let (_, v) = call(&ana, Method::POST, format!("{b}/admin/ai/test"), Some(json!({}))).await;
    assert_eq!(v["ok"], false);
    assert!(v["error"].as_str().unwrap().contains("API key isn't valid"), "{v}");

    // Status for a user.
    let (_, v) = call(&bruno, Method::GET, format!("{b}/ai/status"), None).await;
    assert_eq!(v["available"], true, "{v}");
    assert_eq!(v["provider"], "Anthropic (Claude)");
    assert_eq!(v["features"]["writing"], true);

    // Quota: with the organization's key, it runs out.
    call(&ana, Method::PUT, format!("{b}/admin/ai"), Some(json!({"monthly_tokens_per_user": 50}))).await;
    sqlx::query("INSERT INTO ai_usage (user_id, feature, model, input_tokens, output_tokens, org_key, created_at) SELECT id, 'writing', 'm', 40, 20, TRUE, extract(epoch from now())::bigint FROM users WHERE email = 'bruno@rustmail.test'")
        .execute(&app.db)
        .await
        .unwrap();
    let (_, v) = call(&bruno, Method::GET, format!("{b}/ai/status"), None).await;
    assert_eq!(v["month_tokens"], 60);
    assert_eq!(v["monthly_limit"], 50);
    let (_, v) = call(&ana, Method::GET, format!("{b}/admin/ai"), None).await;
    assert_eq!(v["usage"]["users"][0]["email"], "bruno@rustmail.test", "{v}");

    // Own key (OpenAI format, e.g. Ollama): no quota and with its own provider.
    mock.always(Reply::text("OK"));
    let (st, v) = call(
        &bruno,
        Method::PUT,
        format!("{b}/ai/settings"),
        Some(json!({"own": {"kind": "ollama", "base_url": mock.openai_base(), "model": "llama-local"}, "instructions": "Escribe corto.", "digest_hour": 7})),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["own"]["kind"], "ollama");
    let (_, v) = call(&bruno, Method::POST, format!("{b}/ai/settings/test"), Some(json!({}))).await;
    assert_eq!(v["ok"], true, "{v}");
    let (_, _, body) = mock.requests().into_iter().rev().find(|(p, _, _)| p == "/v1/chat/completions").unwrap();
    assert_eq!(body["model"], "llama-local");
    assert!(body.get("max_tokens").is_some());
    let (_, v) = call(&bruno, Method::GET, format!("{b}/ai/status"), None).await;
    assert_eq!(v["own_key"], true);
    assert_eq!(v["provider"], "Ollama");

    // If the organization forbids own keys, it falls back to the organization's.
    call(&ana, Method::PUT, format!("{b}/admin/ai"), Some(json!({"allow_user_keys": false}))).await;
    let (_, v) = call(&bruno, Method::GET, format!("{b}/ai/status"), None).await;
    assert_eq!(v["own_key"], false);
    assert_eq!(call(&bruno, Method::POST, format!("{b}/ai/settings/test"), Some(json!({}))).await.0, 403);

    // The user can turn it off.
    call(&bruno, Method::PUT, format!("{b}/ai/settings"), Some(json!({"disabled": true}))).await;
    let (_, v) = call(&bruno, Method::GET, format!("{b}/ai/status"), None).await;
    assert_eq!(v["available"], false);

    // With API keys: the settings (which contain provider keys) are web-only.
    let (_, k) = call(&ana, Method::POST, format!("{b}/account/api-keys"), Some(json!({"name": "x", "scope": "admin"}))).await;
    let token = k["token"].as_str().unwrap();
    let anon = reqwest::Client::new();
    assert_eq!(anon.get(format!("{b}/admin/ai")).bearer_auth(token).send().await.unwrap().status(), 403);
    assert_eq!(anon.get(format!("{b}/ai/settings")).bearer_auth(token).send().await.unwrap().status(), 403);
    assert_eq!(anon.get(format!("{b}/ai/status")).bearer_auth(token).send().await.unwrap().status(), 200);
}

#[tokio::test]
async fn model_lists_for_own_and_org_provider() {
    let app = start().await;
    let b = &app.base;
    let mock = AiMock::start().await;
    let ana = login(&app, "ana@rustmail.test", "clave-segura-1").await;
    let bruno = login(&app, "bruno@rustmail.test", "clave-segura-2").await;
    let url = format!("{b}/ai/settings/models");

    // No session: 401. With an API key: web-only.
    let anon = reqwest::Client::new();
    assert_eq!(anon.post(&url).json(&json!({})).send().await.unwrap().status(), 401);
    let (_, k) = call(&bruno, Method::POST, format!("{b}/account/api-keys"), Some(json!({"name": "x", "scope": "write"}))).await;
    assert_eq!(anon.post(&url).bearer_auth(k["token"].as_str().unwrap()).json(&json!({})).send().await.unwrap().status(), 403);

    // The organization doesn't allow own keys: 403.
    call(&ana, Method::PUT, format!("{b}/admin/ai"), Some(json!({"allow_user_keys": false}))).await;
    assert_eq!(call(&bruno, Method::POST, url.clone(), Some(json!({}))).await.0, 403);
    call(&ana, Method::PUT, format!("{b}/admin/ai"), Some(json!({"allow_user_keys": true}))).await;

    // No key: 400 with a clear message (the provider isn't called).
    let (st, v) = call(&bruno, Method::POST, url.clone(), Some(json!({"kind": "openai", "base_url": mock.openai_base()}))).await;
    assert_eq!(st, 400, "{v}");
    assert!(v["error"].as_str().unwrap().contains("Missing the OpenAI API key"), "{v}");

    // With the key from the form (without saving it).
    let (st, v) = call(
        &bruno,
        Method::POST,
        url.clone(),
        Some(json!({"kind": "openai", "base_url": mock.openai_base(), "api_key": "sk-formulario"})),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["models"], json!([{"id": "modelo-a"}, {"id": "modelo-b"}]));
    let (_, h, _) = mock.requests().into_iter().rev().find(|(p, _, _)| p == "/v1/models").unwrap();
    assert_eq!(h["authorization"], "Bearer sk-formulario");
    let (_, v) = call(&bruno, Method::GET, format!("{b}/ai/settings"), None).await;
    assert!(v["own"].is_null(), "listing doesn't save anything: {v}");

    // With the saved key, if no other one is sent and neither the provider nor the URL changes.
    call(
        &bruno,
        Method::PUT,
        format!("{b}/ai/settings"),
        Some(json!({"own": {"kind": "openai", "base_url": mock.openai_base(), "api_key": "sk-guardada", "model": "modelo-a"}})),
    )
    .await;
    mock.clear();
    let (st, v) = call(&bruno, Method::POST, url.clone(), Some(json!({"kind": "openai", "base_url": mock.openai_base()}))).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["models"][1]["id"], "modelo-b");
    assert_eq!(mock.requests()[0].1["authorization"], "Bearer sk-guardada");
    // No body: the saved provider as is.
    assert_eq!(call(&bruno, Method::POST, url.clone(), None).await.0, 200);

    // Another URL: the saved key doesn't travel to another server.
    mock.clear();
    let (st, v) =
        call(&bruno, Method::POST, url.clone(), Some(json!({"kind": "openai", "base_url": format!("{}/v1/openai", mock.url)}))).await;
    assert_eq!(st, 400, "{v}");
    assert!(mock.requests().is_empty());
    // "Test" with another URL doesn't send the saved key either.
    let (_, v) = call(
        &bruno,
        Method::POST,
        format!("{b}/ai/settings/test"),
        Some(json!({"kind": "openai", "base_url": format!("{}/v1/openai", mock.url)})),
    )
    .await;
    assert_eq!(v["ok"], false, "{v}");
    assert!(
        mock.requests().iter().all(|(_, h, _)| h.get("authorization").is_none()),
        "la clave guardada no debe viajar: {:?}",
        mock.requests()
    );

    // The same URL rules as when testing or saving: only http(s).
    for bad_url in ["file:///etc/passwd", "ftp://127.0.0.1/", "gopher://x"] {
        let body = json!({"kind": "compatible", "base_url": bad_url, "model": "m"});
        let (st, v) = call(&bruno, Method::POST, url.clone(), Some(body.clone())).await;
        assert_eq!(st, 400, "{bad_url}: {v}");
        assert!(v["error"].as_str().unwrap().contains("http"), "{v}");
        assert_eq!(call(&bruno, Method::POST, format!("{b}/ai/settings/test"), Some(body)).await.0, 400, "the test rejects it too");
    }

    // Ollama without a key: compatible API (/v1) or native (/api/tags).
    let (st, v) = call(&bruno, Method::POST, url.clone(), Some(json!({"kind": "ollama", "base_url": mock.openai_base()}))).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["models"][0]["id"], "modelo-a");
    let (st, v) = call(&bruno, Method::POST, url.clone(), Some(json!({"kind": "ollama", "base_url": mock.url}))).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["models"], json!([{"id": "llama3.3:latest"}, {"id": "qwen3:8b"}]));

    // Server down: 502 with a readable message.
    let (st, v) = call(&bruno, Method::POST, url.clone(), Some(json!({"kind": "compatible", "base_url": "http://127.0.0.1:9/v1"}))).await;
    assert_eq!(st, 502, "{v}");
    assert!(v["error"].as_str().unwrap().contains("Couldn't connect"), "{v}");
    // A URL that isn't a models API.
    let (st, v) =
        call(&bruno, Method::POST, url.clone(), Some(json!({"kind": "compatible", "base_url": format!("{}/no-existe", mock.url)}))).await;
    assert_eq!(st, 502, "{v}");

    // The test still returns only the identifiers.
    mock.always(Reply::text("OK"));
    let (_, v) = call(&bruno, Method::POST, format!("{b}/ai/settings/test"), Some(json!({}))).await;
    assert_eq!(v["models"], json!(["modelo-a", "modelo-b"]), "{v}");

    // Admin: Anthropic with the saved key and names; admins only.
    call(
        &ana,
        Method::PUT,
        format!("{b}/admin/ai"),
        Some(json!({"provider": {"kind": "anthropic", "base_url": mock.url, "api_key": "sk-ant-org-9999"}})),
    )
    .await;
    mock.clear();
    let (st, v) = call(&ana, Method::POST, format!("{b}/admin/ai/models"), Some(json!({"kind": "anthropic", "base_url": mock.url}))).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["models"][0]["id"], "modelo-a");
    assert_eq!(mock.requests()[0].1["x-api-key"], "sk-ant-org-9999");
    assert_eq!(call(&bruno, Method::POST, format!("{b}/admin/ai/models"), Some(json!({}))).await.0, 403);
}
