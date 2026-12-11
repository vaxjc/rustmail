//! Organization send limits: recipients per message, time between sends and daily quota,
//! applied the same to the web app, the API with a key, MCP and drafts.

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
use std::{net::SocketAddr, sync::Arc};

struct App {
    base: String,
    addr: SocketAddr,
    db: Db,
    _dir: (tempfile::TempDir, rustmail::db::testing::TestDb),
}

async fn start() -> App {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let dir = tempfile::tempdir().unwrap();
    let tdb = db::testing::new().await;
    let db = tdb.pool.clone();
    users::create_user(&db, "ana@rustmail.test", "Ana", "clave-segura-1").await.unwrap();
    users::create_user(&db, "bruno@rustmail.test", "Bruno", "clave-segura-2").await.unwrap();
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
    App { base: format!("http://{addr}/api"), addr, db, _dir: (dir, tdb) }
}

impl App {
    async fn login(&self, email: &str, password: &str) -> reqwest::Client {
        let c = reqwest::Client::builder().cookie_store(true).build().unwrap();
        let r = c.post(format!("{}/auth/login", self.base)).json(&json!({"email": email, "password": password})).send().await.unwrap();
        assert_eq!(r.status(), 200);
        c
    }
}

async fn call(c: &reqwest::Client, method: reqwest::Method, url: String, body: Value) -> (u16, Value) {
    let r = c.request(method, url).json(&body).send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
}

fn rcpts(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("persona{i}@fuera.example")).collect()
}

#[tokio::test]
async fn limits_apply_to_web_api_and_mcp() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await; // admin
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    use reqwest::Method as M;

    // Default: 100 recipients, no rate, 1000 a day.
    let (st, v) = call(&ana, M::GET, format!("{b}/admin/security/send-limits"), Value::Null).await;
    assert_eq!(st, 200);
    assert_eq!(v["limits"], json!({"max_recipients": 100, "min_interval_secs": 0, "daily_recipients": 1000}));
    let (st, v) = call(&bruno, M::POST, format!("{b}/mail/send"), json!({"to": rcpts(101), "subject": "x", "text": "x"})).await;
    assert_eq!(st, 400);
    assert!(v["error"].as_str().unwrap().contains("the maximum per message is 100"), "{v}");

    // Only an admin changes the limits, and with reasonable values.
    assert_eq!(
        call(
            &bruno,
            M::PUT,
            format!("{b}/admin/security/send-limits"),
            json!({"max_recipients": 5, "min_interval_secs": 0, "daily_recipients": 10})
        )
        .await
        .0,
        403
    );
    let (st, v) = call(
        &ana,
        M::PUT,
        format!("{b}/admin/security/send-limits"),
        json!({"max_recipients": 0, "min_interval_secs": 0, "daily_recipients": 10}),
    )
    .await;
    assert_eq!(st, 400, "{v}");
    let (st, _) = call(
        &ana,
        M::PUT,
        format!("{b}/admin/security/send-limits"),
        json!({"max_recipients": 5, "min_interval_secs": 0, "daily_recipients": 12}),
    )
    .await;
    assert_eq!(st, 200);

    // Recipients per message (To + Cc + Bcc).
    let (st, v) = call(
        &bruno,
        M::POST,
        format!("{b}/mail/send"),
        json!({"to": rcpts(3), "cc": ["a@fuera.example", "b@fuera.example"], "bcc": ["c@fuera.example"], "subject": "x", "text": "x"}),
    )
    .await;
    assert_eq!(st, 400);
    assert!(v["error"].as_str().unwrap().contains("you added 6 and the maximum per message is 5"), "{v}");
    // A scheduled send is rejected when scheduling it, not when it's due.
    let (_, d) = call(&bruno, M::POST, format!("{b}/mail/drafts"), json!({"to": rcpts(6), "subject": "p", "text": "p"})).await;
    let id = d["draft"]["id"].as_str().or(d["id"].as_str()).unwrap().to_string();
    let (st, v) = call(&bruno, M::POST, format!("{b}/mail/drafts/{id}/send"), json!({"send_at": rustmail::util::now() + 3600})).await;
    assert_eq!(st, 400, "{v}");

    // Daily quota: 12 recipients in 24 h.
    assert_eq!(call(&bruno, M::POST, format!("{b}/mail/send"), json!({"to": rcpts(5), "subject": "1", "text": "x"})).await.0, 200);
    assert_eq!(call(&bruno, M::POST, format!("{b}/mail/send"), json!({"to": rcpts(5), "subject": "2", "text": "x"})).await.0, 200);
    let (st, v) = call(&bruno, M::POST, format!("{b}/mail/send"), json!({"to": rcpts(3), "subject": "3", "text": "x"})).await;
    assert_eq!(st, 429, "daily quota: rate limit");
    let msg = v["error"].as_str().unwrap();
    assert!(msg.contains("daily sending limit") && msg.contains("12 recipients") && msg.contains("You can send again in"), "{msg}");
    let (_, u) = call(&bruno, M::GET, format!("{b}/mail/send-limits"), Value::Null).await;
    assert_eq!(u["used_24h"], 10);
    // The same via MCP (which uses the API internally) with an API key.
    let (_, k) = call(&bruno, M::POST, format!("{b}/account/api-keys"), json!({"name": "mcp", "scope": "write"})).await;
    let token = k["token"].as_str().unwrap();
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "send_email", "arguments": {"to": rcpts(3), "subject": "mcp", "text": "x"}}});
    let r: Value = reqwest::Client::new()
        .post(format!("http://{}/mcp", app.addr))
        .bearer_auth(token)
        .json(&body)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r["result"]["isError"], true, "{r}");
    assert!(r.to_string().contains("daily sending limit"), "{r}");
    // And via the API with a key.
    let r = reqwest::Client::new()
        .post(format!("{b}/mail/send"))
        .bearer_auth(token)
        .json(&json!({"to": rcpts(3), "subject": "api", "text": "x"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 429);
    assert!(r.headers().get("retry-after").is_some());
    // Ana doesn't share Bruno's quota.
    assert_eq!(call(&ana, M::POST, format!("{b}/mail/send"), json!({"to": rcpts(2), "subject": "ana", "text": "x"})).await.0, 200);

    // Minimum interval between sends.
    let (st, _) = call(
        &ana,
        M::PUT,
        format!("{b}/admin/security/send-limits"),
        json!({"max_recipients": 5, "min_interval_secs": 60, "daily_recipients": 0}),
    )
    .await;
    assert_eq!(st, 200);
    let (st, v) =
        call(&ana, M::POST, format!("{b}/mail/send"), json!({"to": ["bruno@rustmail.test"], "subject": "seguido", "text": "x"})).await;
    assert_eq!(st, 429);
    assert!(v["error"].as_str().unwrap().contains("Wait") && v["error"].as_str().unwrap().contains("one every 60 seconds"), "{v}");
    // Once the period has passed (simulated by moving the record back), it can again.
    sqlx::query("UPDATE send_log SET sent_at = sent_at - 120").execute(&app.db).await.unwrap();
    assert_eq!(
        call(&ana, M::POST, format!("{b}/mail/send"), json!({"to": ["bruno@rustmail.test"], "subject": "luego", "text": "x"})).await.0,
        200
    );
}
