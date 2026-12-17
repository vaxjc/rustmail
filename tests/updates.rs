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
    crypto::{
        self, Keyring,
        kek::{KeySource, LocalKek},
        keys::MasterKey,
    },
    db,
    events::Events,
    ingest::Ingestor,
    queue::Queue,
    update_install::{self, Method, Reason, Stage},
    updates, users,
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, OnceLock};

async fn serve(r: Router) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, r).await.unwrap() });
    url
}

fn release(tag: &str, url: &str) -> Value {
    json!({"tag_name": tag, "html_url": url, "published_at": "2030-01-01T00:00:00Z", "draft": false, "prerelease": false})
}

fn master() -> Arc<MasterKey> {
    static M: OnceLock<Arc<MasterKey>> = OnceLock::new();
    M.get_or_init(|| {
        let m = MasterKey::new(Arc::new(LocalKek::generate(KeySource::Env)));
        crypto::install(m.clone());
        m
    })
    .clone()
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
    Keyring::open(&db, master()).await.unwrap();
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
    // The deploy address is a credential: it's checked, stored encrypted and never returned.
    let hook = format!("{url}/webhook");
    assert_eq!(bruno.put(&hook).json(&json!({"url": "https://panel.test/x"})).send().await.unwrap().status(), 403);
    assert_eq!(ana.put(&hook).json(&json!({"url": "http://panel.test/x"})).send().await.unwrap().status(), 400);
    let r = ana.put(&hook).json(&json!({"url": "https://panel.test/secret-path"})).send().await.unwrap();
    let body = r.text().await.unwrap();
    assert!(body.contains(r#""method":"webhook""#) && !body.contains("secret-path"), "{body}");
    let s: Value = ana.put(&hook).json(&json!({"url": null})).send().await.unwrap().json().await.unwrap();
    assert!(s["method"].is_null());
    // Nothing newer, nothing to install.
    assert_eq!(bruno.post(format!("{url}/install")).send().await.unwrap().status(), 403);
    assert_eq!(ana.post(format!("{url}/install")).send().await.unwrap().status(), 400);
    // Turned off, it doesn't go out to the Internet even if asked.
    assert_eq!(ana.post(format!("{url}/check")).send().await.unwrap().status(), 400);
}

#[tokio::test]
async fn updating_backs_up_first_and_then_asks_the_panel() {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let dir = tempfile::tempdir().unwrap();
    let tdb = db::testing::new().await;
    let db = &tdb.pool;
    let keyring = Keyring::open(db, master()).await.unwrap();
    let kek = keyring.master.provider.as_ref();
    let backups = dir.path().join("update-backups");
    let files = || std::fs::read_dir(&backups).map(|d| d.count()).unwrap_or(0);

    updates::check(db, &feed(release("v99.0.0", "https://example.test/v99")).await).await.unwrap();
    assert!(update_install::start(db).await.unwrap().is_err(), "nobody can install it");

    // The panel: says no, then yes.
    let hits: Arc<Mutex<u32>> = Arc::default();
    let h = hits.clone();
    let panel = serve(
        Router::new()
            .route("/no", axum::routing::post(|| async { Json(json!({"deployments": 0, "reason": "auto deploy disabled"})) }))
            .route("/moved", axum::routing::post(|| async { axum::response::Redirect::temporary("/yes") }))
            .route(
                "/yes",
                axum::routing::post(move || async move {
                    *h.lock().unwrap() += 1;
                    (StatusCode::ACCEPTED, Json(json!({"deployments": 1})))
                }),
            ),
    )
    .await;
    update_install::set_webhook(db, Some(format!("{panel}/no"))).await.unwrap();
    let stored: String = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'updates_webhook_token'").fetch_one(db).await.unwrap();
    assert!(!stored.contains("127.0.0.1"), "stored encrypted: {stored}");

    for (path, detail) in [("no", "auto deploy disabled"), ("moved", "HTTP 307")] {
        update_install::start(db).await.unwrap().unwrap();
        assert!(update_install::start(db).await.unwrap().is_err(), "one at a time");
        update_install::perform(db, &tdb.url, kek, &backups, &Method::Webhook(format!("{panel}/{path}"))).await.unwrap();
        let r = update_install::last_run(db).await.unwrap().unwrap();
        assert_eq!((r.stage, r.reason, r.detail.as_deref()), (Stage::Failed, Some(Reason::Rejected), Some(detail)));
    }
    assert_eq!(*hits.lock().unwrap(), 0, "redirects aren't followed");

    update_install::start(db).await.unwrap().unwrap();
    update_install::perform(db, &tdb.url, kek, &backups, &Method::Webhook(format!("{panel}/yes"))).await.unwrap();
    let r = updates::status(db).await.unwrap().run.unwrap();
    assert_eq!((r.stage, r.to.as_str(), *hits.lock().unwrap()), (Stage::Installing, "99.0.0", 1));
    assert!(backups.join(r.backup.unwrap()).is_file() && files() <= 3);
    // Asked for once: the worker waking up again doesn't repeat it.
    update_install::perform(db, &tdb.url, kek, &backups, &Method::Webhook(format!("{panel}/yes"))).await.unwrap();
    assert_eq!(*hits.lock().unwrap(), 1);
}

#[tokio::test]
async fn without_a_backup_nothing_is_installed() {
    let dir = tempfile::tempdir().unwrap();
    let tdb = db::testing::new().await;
    let db = &tdb.pool;
    let keyring = Keyring::open(db, master()).await.unwrap();
    let kek = keyring.master.provider.as_ref();
    updates::check(db, &feed(release("v99.0.0", "https://example.test/v99")).await).await.unwrap();
    update_install::set_webhook(db, Some("https://panel.test/x".into())).await.unwrap();
    let host = Method::Host(dir.path().to_path_buf());
    std::fs::create_dir(dir.path().join("request")).unwrap();
    let request = dir.path().join("request/update");

    // The backup folder can't be created: there's a file in its place.
    std::fs::write(dir.path().join("file"), "").unwrap();
    update_install::start(db).await.unwrap().unwrap();
    update_install::perform(db, &tdb.url, kek, &dir.path().join("file/backups"), &host).await.unwrap();
    assert_eq!(update_install::last_run(db).await.unwrap().unwrap().reason, Some(Reason::Backup));
    assert!(!request.exists());

    update_install::start(db).await.unwrap().unwrap();
    update_install::perform(db, &tdb.url, kek, &dir.path().join("backups"), &host).await.unwrap();
    assert_eq!(update_install::last_run(db).await.unwrap().unwrap().stage, Stage::Installing);
    assert!(request.is_file());
}
