//! MTA-STS (and direct WKD) and `X-Forwarded-Host`: the header only counts if the connection comes from a trusted
//! proxy (`RUSTMAIL_TRUSTED_PROXIES`, see `crate::trust::request_host`). This file is its own
//! test binary: it sets `RUSTMAIL_TRUSTED_PROXIES=none` before starting, so not even the machine itself
//! (127.0.0.1) is a trusted proxy. The trusted-proxy case is in the `trust.rs` tests.

use rustmail::{
    api::{self, AppState, HttpConfig},
    auth::NoAuth,
    blob::{BlobStore, FsBlobStore},
    db,
    events::Events,
    ingest::Ingestor,
    queue::Queue,
    users,
};
use serde_json::json;
use std::{net::SocketAddr, sync::Arc};

#[tokio::test]
async fn forwarded_host_is_ignored_from_untrusted_peers() {
    // SAFETY: the only test in this binary; it's set before anything reads the environment.
    unsafe { std::env::set_var("RUSTMAIL_TRUSTED_PROXIES", "none") };
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let dir = tempfile::tempdir().unwrap();
    let tdb = db::testing::new().await;
    let db = tdb.pool.clone();
    users::create_user(&db, "ana@rustmail.test", "Ana", "clave-segura-1").await.unwrap();
    users::create_user(&db, "luis@otra.test", "Luis", "clave-segura-2").await.unwrap();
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
    // As in production: with the TCP peer's address.
    tokio::spawn(
        async move { axum::serve(listener, api::router(state).into_make_service_with_connect_info::<SocketAddr>()).await.unwrap() },
    );
    let root = format!("http://{addr}");

    // Policy in "testing" mode for rustmail.test; otra.test doesn't publish any.
    let admin = reqwest::Client::builder().cookie_store(true).build().unwrap();
    let r = admin
        .post(format!("{root}/api/auth/login"))
        .header("host", "rustmail.test")
        .json(&json!({"email": "ana@rustmail.test", "password": "clave-segura-1"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let id: String = sqlx::query_scalar("SELECT id FROM domains WHERE name = 'rustmail.test'").fetch_one(&db).await.unwrap();
    let r = admin
        .put(format!("{root}/api/admin/domains/{id}/mail-tls"))
        .header("host", "rustmail.test")
        .json(&json!({"mode": "testing"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200, "{:?}", r.text().await);

    let get = |host: &str, xfh: Option<&str>| {
        let mut r = reqwest::Client::new().get(format!("{root}/.well-known/mta-sts.txt")).header("host", host.to_string());
        if let Some(x) = xfh {
            r = r.header("x-forwarded-host", x.to_string());
        }
        async move {
            let r = r.send().await.unwrap();
            (r.status().as_u16(), r.text().await.unwrap())
        }
    };

    // By `Host`: served.
    let (st, body) = get("mta-sts.rustmail.test", None).await;
    assert_eq!(st, 200, "{body}");
    assert!(body.contains("mode: testing"), "{body}");
    // `X-Forwarded-Host` from a peer that isn't a trusted proxy: doesn't count (previously it served the policy
    // of any domain with any `Host`).
    assert_eq!(get("127.0.0.1", Some("mta-sts.rustmail.test")).await.0, 404);
    // Nor to change the domain of a valid `Host`.
    let (st, body) = get("mta-sts.otra.test", Some("mta-sts.rustmail.test")).await;
    assert_eq!(st, 404, "{body}");
    // Names that aren't `mta-sts.<registered mail domain>` or aren't valid names: 404.
    assert_eq!(get("mta-sts.desconocido.test", None).await.0, 404);
    assert_eq!(get("rustmail.test", None).await.0, 404);
    assert_eq!(get("mta-sts.rustmail.test.", None).await.0, 200, "the trailing dot is ignored");

    // Direct WKD: same rule with `openpgpkey.<domain>`.
    let wkd = |host: &str, xfh: Option<&str>| {
        let mut r = reqwest::Client::new().get(format!("{root}/.well-known/openpgpkey/policy")).header("host", host.to_string());
        if let Some(x) = xfh {
            r = r.header("x-forwarded-host", x.to_string());
        }
        async move { r.send().await.unwrap().status().as_u16() }
    };
    assert_eq!(wkd("openpgpkey.rustmail.test", None).await, 200);
    assert_eq!(wkd("127.0.0.1", Some("openpgpkey.rustmail.test")).await, 404);
}
