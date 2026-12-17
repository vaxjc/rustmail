//! "There's a new version" notice: asks a fake GitHub, stores the answer and only tells administrators.

use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode},
    routing::get,
};
use rustmail::{
    api::{self, AppState, HttpConfig},
    auth::NoAuth,
    blob::{BlobStore, FsBlobStore},
    db,
    events::Events,
    ingest::Ingestor,
    queue::Queue,
    updates, users,
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

async fn serve(r: Router) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, r).await.unwrap() });
    url
}

fn release(tag: &str, url: &str) -> Value {
    json!({"tag_name": tag, "html_url": url, "published_at": "2030-01-01T00:00:00Z", "draft": false, "prerelease": false})
}

async fn feed(body: Value) -> String {
    serve(Router::new().route("/", get(move || async move { Json(body) }))).await
}

#[tokio::test]
async fn stores_the_latest_release_and_survives_errors() {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let tdb = db::testing::new().await;
    let db = &tdb.pool;
    let s = updates::status(db).await.unwrap();
    assert!(s.enabled && !s.available && s.state.checked_at.is_none());

    // A server that's down: the error is stored and doesn't count as a check for "once a minute".
    let down = serve(Router::new().route("/", get(|| async { StatusCode::SERVICE_UNAVAILABLE }))).await;
    updates::check(db, &down).await.unwrap();
    let s = updates::status(db).await.unwrap();
    assert_eq!(s.state.error.as_deref(), Some("HTTP 503"));
    assert!(!s.available);

    // New version. The request says nothing about this installation.
    let seen: Arc<Mutex<HeaderMap>> = Arc::default();
    let seen2 = seen.clone();
    let url = serve(Router::new().route(
        "/",
        get(move |h: HeaderMap| async move {
            *seen2.lock().unwrap() = h;
            Json(release("v99.0.0", "https://example.test/v99"))
        }),
    ))
    .await;
    updates::check(db, &url).await.unwrap();
    assert_eq!(seen.lock().unwrap()["user-agent"], "RustMail");
    let s = updates::status(db).await.unwrap();
    assert!(s.available && s.state.error.is_none());
    let r = s.state.latest.unwrap();
    assert_eq!((r.version.as_str(), r.url.as_str()), ("99.0.0", "https://example.test/v99"));

    // Again within a minute: doesn't ask.
    updates::check(db, &feed(release("v100.0.0", "https://example.test/v100")).await).await.unwrap();
    assert_eq!(updates::status(db).await.unwrap().state.latest.unwrap().version, "99.0.0");

    // Turned off: the notice goes away.
    updates::set_enabled(db, false).await.unwrap();
    assert!(!updates::status(db).await.unwrap().available);
}

#[tokio::test]
async fn rejects_prereleases_and_unsafe_links() {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let tdb = db::testing::new().await;
    let db = &tdb.pool;
    updates::check(db, &feed(release("v99.0.0-rc.1", "https://example.test/")).await).await.unwrap();
    assert!(updates::status(db).await.unwrap().state.latest.is_none());
    updates::check(db, &feed(release("v99.0.0", "javascript:alert(1)")).await).await.unwrap();
    assert!(updates::status(db).await.unwrap().state.latest.unwrap().url.starts_with("https://github.com/"));
}

#[tokio::test]
async fn only_administrators_see_and_change_it() {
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
    let cfg = HttpConfig {
        base_url: "http://rustmail.test".into(),
        ice_servers: json!([]),
        secure_cookies: false,
        web_dir: dir.path().join("web"),
        hostname: "mx.rustmail.test".into(),
        smtp_addr: "127.0.0.1:2525".into(),
        max_message_bytes: 1024 * 1024,
        cloudflare_api: "http://127.0.0.1:9".into(),
    };
    let base = serve(api::router(AppState::new(db.clone(), ing, Queue::new(db.clone()), events, cfg))).await;
    let login = |email: &'static str, password: &'static str| {
        let base = base.clone();
        async move {
            let c = reqwest::Client::builder().cookie_store(true).build().unwrap();
            let r = c.post(format!("{base}/api/auth/login")).json(&json!({"email": email, "password": password})).send().await.unwrap();
            assert_eq!(r.status(), 200);
            c
        }
    };
    let url = format!("{base}/api/admin/updates");
    let bruno = login("bruno@rustmail.test", "clave-segura-2").await;
    assert_eq!(bruno.get(&url).send().await.unwrap().status(), 403);
    assert_eq!(bruno.put(&url).json(&json!({"enabled": false})).send().await.unwrap().status(), 403);

    let ana = login("ana@rustmail.test", "clave-segura-1").await;
    let s: Value = ana.get(&url).send().await.unwrap().json().await.unwrap();
    assert_eq!((s["enabled"].as_bool(), s["available"].as_bool()), (Some(true), Some(false)));
    assert_eq!(s["current"], env!("CARGO_PKG_VERSION"));
    let s: Value = ana.put(&url).json(&json!({"enabled": false})).send().await.unwrap().json().await.unwrap();
    assert_eq!(s["enabled"], false);
    // Turned off, it doesn't go out to the Internet even if asked.
    assert_eq!(ana.post(format!("{url}/check")).send().await.unwrap().status(), 400);
}
