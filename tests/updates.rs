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
    self_update::{self, Reason, Run, Stage},
    updates, users,
};
use serde_json::{Value, json};
use sha2::Digest;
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
    let auto = format!("{url}/auto");
    assert_eq!(bruno.put(&auto).json(&json!({"enabled": true})).send().await.unwrap().status(), 403);
    let s: Value = ana.put(&auto).json(&json!({"enabled": true})).send().await.unwrap().json().await.unwrap();
    assert_eq!(s["auto"], true);
    // Nothing newer, nothing to install.
    assert_eq!(bruno.post(format!("{url}/install")).send().await.unwrap().status(), 403);
    assert_eq!(ana.post(format!("{url}/install")).send().await.unwrap().status(), 400);
    // Turned off, it doesn't go out to the Internet even if asked.
    assert_eq!(ana.post(format!("{url}/check")).send().await.unwrap().status(), 400);
}

/// A release with a file for this system. `program` is what `rustmail` runs; `digest`, what GitHub says about it.
async fn release_with_file(version: &str, program: &str, digest: Option<&str>) -> String {
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
    for (name, body) in [("rustmail", program), ("web/index.html", "<p>new</p>")] {
        let mut h = tar::Header::new_gnu();
        h.set_mode(0o755);
        h.set_size(body.len() as u64);
        tar.append_data(&mut h, name, body.as_bytes()).unwrap();
    }
    let file = tar.into_inner().unwrap().finish().unwrap();
    let sum: String = sha2::Sha256::digest(&file).iter().map(|b| format!("{b:02x}")).collect();
    let files = serve(Router::new().route("/file", get(move || async move { file }))).await;
    let mut r = release(&format!("v{version}"), "https://example.test/");
    r["assets"] = json!([{
        "name": format!("rustmail-{version}-{}.tar.gz", self_update::target()),
        "browser_download_url": format!("{files}/file"),
        "digest": digest.map(String::from).unwrap_or(format!("sha256:{sum}")),
    }]);
    feed(r).await
}

#[tokio::test]
async fn backs_up_downloads_checks_and_tries_the_new_version() {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let tdb = db::testing::new().await;
    let db = &tdb.pool;
    let keyring = Keyring::open(db, master()).await.unwrap();
    let kek = keyring.master.provider.as_ref();
    updates::check(db, &feed(release("v99.0.0", "https://example.test/v99")).await).await.unwrap();
    let db_url = tdb.url.as_str();
    let update = |feed: String, data: std::path::PathBuf| async move {
        self_update::start(db).await.unwrap().unwrap();
        assert!(self_update::start(db).await.unwrap().is_err(), "one at a time");
        let restart = self_update::perform(db, db_url, kek, &data, &feed).await.unwrap();
        let run: Run = self_update::last_run(db).await.unwrap().unwrap();
        (restart, run)
    };
    let good = "#!/bin/sh\necho rustmail 99.0.0\n";
    let current = data.join("app/current.json");

    // Without a backup nothing is installed: there's a file where the folder goes.
    std::fs::write(data.join("file"), "").unwrap();
    let (restart, run) = update(release_with_file("99.0.0", good, None).await, data.join("file")).await;
    assert_eq!((restart, run.stage, run.reason), (false, Stage::Failed, Some(Reason::Backup)));

    // No file for this system, a file that isn't what was published, and a program that doesn't run here.
    let (_, run) = update(feed(release("v99.0.0", "https://example.test/")).await, data.into()).await;
    assert_eq!(run.reason, Some(Reason::Download));
    let wrong = format!("sha256:{}", "0".repeat(64));
    let (_, run) = update(release_with_file("99.0.0", good, Some(&wrong)).await, data.into()).await;
    assert_eq!((run.reason, run.detail.as_deref()), (Some(Reason::Download), Some("the file doesn't match its checksum")));
    let broken = "#!/bin/sh\necho missing library >&2\nexit 127\n";
    let (_, run) = update(release_with_file("99.0.0", broken, None).await, data.into()).await;
    assert_eq!((run.reason, run.detail.as_deref()), (Some(Reason::Start), Some("missing library")));
    let (_, run) = update(release_with_file("0.0.1", good, None).await, data.into()).await;
    assert_eq!(run.reason, Some(Reason::Download), "never an earlier version");
    assert!(!current.exists() && !data.join("app/99.0.0").exists());

    let (restart, run) = update(release_with_file("99.0.0", good, None).await, data.into()).await;
    assert_eq!((restart, run.stage, run.to.as_str()), (true, Stage::Restarting, "99.0.0"));
    assert!(data.join("app/99.0.0/web/index.html").is_file() && current.is_file());
    let backups = data.join("update-backups");
    assert!(backups.join(run.backup.unwrap()).is_file() && std::fs::read_dir(&backups).unwrap().count() == 3);
    // Asked for once: waking up again doesn't repeat it.
    assert!(!self_update::perform(db, db_url, kek, data, "http://127.0.0.1:9").await.unwrap());
}

#[tokio::test]
async fn installs_on_its_own_only_if_turned_on_and_once_per_version() {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let tdb = db::testing::new().await;
    let db = &tdb.pool;
    updates::check(db, &feed(release("v99.0.0", "https://example.test/v99")).await).await.unwrap();
    self_update::auto_install(db).await.unwrap();
    assert!(self_update::last_run(db).await.unwrap().is_none());
    self_update::set_auto(db, true).await.unwrap();
    self_update::auto_install(db).await.unwrap();
    let mut run = self_update::last_run(db).await.unwrap().unwrap();
    assert_eq!(run.to, "99.0.0");
    run.stage = Stage::Failed;
    rustmail::settings::set(db, "updates_run", &run).await.unwrap();
    self_update::auto_install(db).await.unwrap();
    assert_eq!(self_update::last_run(db).await.unwrap().unwrap().stage, Stage::Failed);
}
