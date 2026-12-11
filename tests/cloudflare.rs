//! Automatic setup with Cloudflare against an in-memory simulated Cloudflare API.

use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    routing::{get, put},
};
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
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

const TOKEN: &str = "cf-token-de-prueba-0123456789abcdef";

#[derive(Default)]
struct Cf {
    dns: Vec<Value>,
    next_id: u32,
    routing: bool,
    catch_all: Value,
    workers: HashMap<String, String>,
    subdomains: Vec<Value>,
}

type S = Arc<Mutex<Cf>>;

fn ok(v: Value) -> (StatusCode, Json<Value>) {
    (StatusCode::OK, Json(json!({"success": true, "errors": [], "result": v})))
}

fn authed(h: &HeaderMap) -> Result<(), (StatusCode, Json<Value>)> {
    if h.get("authorization").and_then(|v| v.to_str().ok()) == Some(&format!("Bearer {TOKEN}")) {
        Ok(())
    } else {
        Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({"success": false, "errors": [{"code": 9109, "message": "Invalid access token"}], "result": null})),
        ))
    }
}

type R = Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)>;

fn zone() -> Value {
    json!({"id": "z1", "name": "empresa.test", "status": "active", "account": {"id": "acc1", "name": "Empresa"}})
}

async fn zones(h: HeaderMap, Query(q): Query<HashMap<String, String>>) -> R {
    authed(&h)?;
    Ok(ok(match q.get("name") {
        Some(n) if n != "empresa.test" => json!([]),
        _ => json!([zone()]),
    }))
}

fn add_dns(cf: &mut Cf, mut r: Value) -> Value {
    cf.next_id += 1;
    r["id"] = json!(format!("r{}", cf.next_id));
    cf.dns.push(r.clone());
    r
}

async fn list_dns(h: HeaderMap, State(s): State<S>, Query(q): Query<HashMap<String, String>>) -> R {
    authed(&h)?;
    let cf = s.lock().unwrap();
    Ok(ok(json!(
        cf.dns
            .iter()
            .filter(|r| Some(r["type"].as_str().unwrap()) == q.get("type").map(|s| s.as_str())
                && Some(r["name"].as_str().unwrap()) == q.get("name").map(|s| s.as_str()))
            .collect::<Vec<_>>()
    )))
}

async fn create_dns(h: HeaderMap, State(s): State<S>, Json(b): Json<Value>) -> R {
    authed(&h)?;
    Ok(ok(add_dns(&mut s.lock().unwrap(), b)))
}

async fn delete_dns(h: HeaderMap, State(s): State<S>, Path(id): Path<String>) -> R {
    authed(&h)?;
    s.lock().unwrap().dns.retain(|r| r["id"] != id);
    Ok(ok(json!({"id": id})))
}

fn routing_records() -> Vec<Value> {
    let mut v: Vec<Value> = (1..=3)
        .map(|i| json!({"type": "MX", "name": "empresa.test", "content": format!("route{i}.mx.cloudflare.net"), "priority": 10 + i}))
        .collect();
    v.push(json!({"type": "TXT", "name": "empresa.test", "content": "v=spf1 include:_spf.mx.cloudflare.net ~all"}));
    v
}

async fn routing(h: HeaderMap, State(s): State<S>) -> R {
    authed(&h)?;
    let on = s.lock().unwrap().routing;
    Ok(ok(json!({"enabled": on, "status": if on {"ready"} else {"unconfigured"}})))
}

async fn routing_dns(h: HeaderMap, State(s): State<S>) -> R {
    authed(&h)?;
    let cf = s.lock().unwrap();
    let missing: Vec<Value> = routing_records()
        .into_iter()
        .filter(|w| !cf.dns.iter().any(|r| r["type"] == w["type"] && r["content"] == w["content"]))
        .map(|m| json!({"code": "missing", "missing": m}))
        .collect();
    Ok(ok(json!({"record": routing_records(), "errors": missing})))
}

async fn enable_routing(h: HeaderMap, State(s): State<S>, Json(b): Json<Value>) -> R {
    authed(&h)?;
    assert_eq!(b["name"], "empresa.test");
    let mut cf = s.lock().unwrap();
    // Like Cloudflare: it doesn't coexist with another provider's MX.
    if cf.dns.iter().any(|r| r["type"] == "MX" && !r["content"].as_str().unwrap().ends_with(".mx.cloudflare.net")) {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({"success": false, "errors": [{"code": 2008, "message": "MX records conflict"}], "result": null})),
        ));
    }
    cf.routing = true;
    for r in routing_records() {
        add_dns(&mut cf, r);
    }
    Ok(ok(json!({"enabled": true})))
}

async fn get_catch_all(h: HeaderMap, State(s): State<S>) -> R {
    authed(&h)?;
    Ok(ok(s.lock().unwrap().catch_all.clone()))
}

async fn put_catch_all(h: HeaderMap, State(s): State<S>, Json(b): Json<Value>) -> R {
    authed(&h)?;
    s.lock().unwrap().catch_all = b.clone();
    Ok(ok(b))
}

async fn scripts(h: HeaderMap, State(s): State<S>) -> R {
    authed(&h)?;
    Ok(ok(json!(s.lock().unwrap().workers.keys().map(|k| json!({"id": k})).collect::<Vec<_>>())))
}

async fn upload_script(h: HeaderMap, State(s): State<S>, Path((acc, name)): Path<(String, String)>, body: Bytes) -> R {
    authed(&h)?;
    assert_eq!(acc, "acc1");
    assert!(h.get("content-type").unwrap().to_str().unwrap().starts_with("multipart/form-data"));
    let text = String::from_utf8_lossy(&body).to_string();
    assert!(text.contains("export default") && text.contains("\"main_module\":\"worker.js\""));
    s.lock().unwrap().workers.insert(name.clone(), text);
    Ok(ok(json!({"id": name})))
}

async fn subdomains(h: HeaderMap, State(s): State<S>) -> R {
    authed(&h)?;
    Ok(ok(json!(s.lock().unwrap().subdomains)))
}

async fn create_subdomain(h: HeaderMap, State(s): State<S>, Json(b): Json<Value>) -> R {
    authed(&h)?;
    let sub = json!({"tag": "t1", "name": b["name"], "enabled": true});
    s.lock().unwrap().subdomains.push(sub.clone());
    Ok(ok(sub))
}

async fn subdomain_dns(h: HeaderMap) -> R {
    authed(&h)?;
    Ok(ok(json!([
        {"type": "TXT", "name": "empresa.test", "content": "v=spf1 include:_spf.mx.cloudflare.net ~all"},
        {"type": "TXT", "name": "cf2024-1._domainkey.empresa.test", "content": "v=DKIM1; h=sha256; k=rsa; p=MIIBIjANBg"},
        {"type": "TXT", "name": "_dmarc.empresa.test", "content": "v=DMARC1; p=none"},
    ])))
}

async fn mock_cloudflare() -> (String, S) {
    let s: S = Arc::new(Mutex::new(Cf {
        catch_all: json!({"enabled": false, "matchers": [{"type": "all"}], "actions": [{"type": "drop"}]}),
        ..Default::default()
    }));
    let app = Router::new()
        .route("/zones", get(zones))
        .route("/zones/z1/dns_records", get(list_dns).post(create_dns))
        .route("/zones/z1/dns_records/{id}", axum::routing::delete(delete_dns))
        .route("/zones/z1/email/routing", get(routing))
        .route("/zones/z1/email/routing/dns", get(routing_dns).post(enable_routing))
        .route("/zones/z1/email/routing/rules/catch_all", get(get_catch_all).put(put_catch_all))
        .route("/accounts/acc1/workers/scripts", get(scripts))
        .route("/accounts/{acc}/workers/scripts/{name}", put(upload_script))
        .route("/zones/z1/email/sending/subdomains", get(subdomains).post(create_subdomain))
        .route("/zones/z1/email/sending/subdomains/t1/dns", get(subdomain_dns))
        .with_state(s.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (format!("http://{addr}"), s)
}

async fn call(c: &reqwest::Client, m: reqwest::Method, url: String, body: Option<Value>) -> (u16, Value) {
    let mut r = c.request(m, &url);
    if let Some(b) = body {
        r = r.json(&b);
    }
    let r = r.send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
}

#[tokio::test]
async fn cloudflare_connect_receive_and_send() {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let (cf_api, cf) = mock_cloudflare().await;
    // Another provider's MX that will have to be replaced.
    add_dns(&mut cf.lock().unwrap(), json!({"type": "MX", "name": "empresa.test", "content": "mx.otro-proveedor.test", "priority": 10}));

    let dir = tempfile::tempdir().unwrap();
    let tdb = db::testing::new().await;
    let db = tdb.pool.clone();
    users::create_user(&db, "ana@rustmail.test", "Ana", "clave-segura-1").await.unwrap();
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
            max_message_bytes: 1 << 20,
            cloudflare_api: cf_api,
        },
    );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let b = format!("http://{}/api", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, api::router(state)).await.unwrap() });

    let ana = reqwest::Client::builder().cookie_store(true).build().unwrap();
    assert_eq!(
        call(
            &ana,
            reqwest::Method::POST,
            format!("{b}/auth/login"),
            Some(json!({"email": "ana@rustmail.test", "password": "clave-segura-1"}))
        )
        .await
        .0,
        200
    );
    let (st, d) = call(&ana, reqwest::Method::POST, format!("{b}/admin/domains"), Some(json!({"name": "empresa.test"}))).await;
    assert_eq!(st, 200, "{d}");
    let id = d["domain"]["id"].as_str().or(d["id"].as_str()).unwrap().to_string();
    use reqwest::Method as M;

    // Not connected: clear error.
    let (st, v) = call(&ana, M::GET, format!("{b}/admin/domains/{id}/cloudflare"), None).await;
    assert_eq!(st, 400);
    assert!(v["error"].as_str().unwrap().contains("Connect"));

    // Bad token: 502 with a hint. Good token: connected and the zones are visible; the token isn't returned.
    let (st, v) = call(&ana, M::PUT, format!("{b}/admin/cloudflare"), Some(json!({"token": "token-malo-0123456789abcdef"}))).await;
    assert_eq!(st, 502);
    assert!(v["error"].as_str().unwrap().contains("isn't valid"), "{v}");
    let (st, v) = call(&ana, M::PUT, format!("{b}/admin/cloudflare"), Some(json!({"token": format!("Bearer {TOKEN}")}))).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["connected"], true);
    assert_eq!(v["zones"][0]["name"], "empresa.test");
    assert_eq!(v["token_hint"], "…cdef");
    assert!(!v.to_string().contains(TOKEN));

    // Initial state: there's a third-party MX and nothing configured.
    let (_, s) = call(&ana, M::GET, format!("{b}/admin/domains/{id}/cloudflare"), None).await;
    assert_eq!(s["zone"]["id"], "z1");
    assert_eq!(s["receive"]["ready"], false);
    assert_eq!(s["receive"]["conflicting_mx"]["value"].as_array().unwrap().len(), 1, "{s}");
    assert_eq!(s["receive"]["worker_deployed"]["value"], false);

    // Receiving: requires HTTPS, then confirmation to replace the MX.
    let (st, _) = call(&ana, M::POST, format!("{b}/admin/domains/{id}/cloudflare/receive"), Some(json!({}))).await;
    assert_eq!(st, 400);
    let url = "https://correo.empresa.test/api/inbound";
    let (st, v) = call(&ana, M::POST, format!("{b}/admin/domains/{id}/cloudflare/receive"), Some(json!({"inbound_url": url}))).await;
    assert_eq!(st, 409);
    assert!(v["error"].as_str().unwrap().contains("mx.otro-proveedor.test"));
    assert!(cf.lock().unwrap().workers.is_empty(), "nothing changes without confirming");
    let (st, v) =
        call(&ana, M::POST, format!("{b}/admin/domains/{id}/cloudflare/receive"), Some(json!({"inbound_url": url, "replace_mx": true})))
            .await;
    assert_eq!(st, 200);
    assert_eq!(v["ok"], true, "{v}");
    let secret = call(&ana, M::GET, format!("{b}/admin/settings"), None).await.1["inbound_secret"].as_str().unwrap().to_string();
    {
        let cf = cf.lock().unwrap();
        let w = &cf.workers["rustmail-email"];
        assert!(w.contains(url) && w.contains(&secret), "the Worker carries the URL and the secret");
        assert!(cf.routing);
        assert!(!cf.dns.iter().any(|r| r["content"] == "mx.otro-proveedor.test"));
        assert_eq!(cf.catch_all["actions"][0], json!({"type": "worker", "value": ["rustmail-email"]}));
    }
    let (_, s) = call(&ana, M::GET, format!("{b}/admin/domains/{id}/cloudflare"), None).await;
    assert_eq!(s["receive"]["ready"], true, "{s}");
    assert_eq!(s["receive"]["inbound_mode"], "cloudflare");

    // Repeating is harmless: what's already done is skipped.
    let (_, v) = call(&ana, M::POST, format!("{b}/admin/domains/{id}/cloudflare/receive"), Some(json!({"inbound_url": url}))).await;
    assert_eq!(v["ok"], true);
    let statuses: Vec<&str> = v["steps"].as_array().unwrap().iter().map(|s| s["status"].as_str().unwrap()).collect();
    assert!(statuses.contains(&"skip"), "{v}");
    assert_eq!(cf.lock().unwrap().dns.iter().filter(|r| r["type"] == "MX").count(), 3);

    // Sending: domain registration, DKIM and DMARC published, SPF already present, relay with the same token.
    let (st, v) = call(&ana, M::POST, format!("{b}/admin/domains/{id}/cloudflare/send"), Some(json!({"set_relay": true}))).await;
    assert_eq!(st, 200);
    assert_eq!(v["ok"], true, "{v}");
    {
        let cf = cf.lock().unwrap();
        assert!(cf.dns.iter().any(|r| r["name"] == "cf2024-1._domainkey.empresa.test"));
        assert!(cf.dns.iter().any(|r| r["name"] == "_dmarc.empresa.test"));
        assert_eq!(cf.dns.iter().filter(|r| r["content"].as_str().unwrap().starts_with("v=spf1")).count(), 1, "no duplicate SPF");
    }
    let (_, settings) = call(&ana, M::GET, format!("{b}/admin/settings"), None).await;
    assert_eq!(settings["relay"]["host"], "smtp.mx.cloudflare.net");
    assert_eq!(settings["relay"]["username"], "api_token");
    assert!(!settings.to_string().contains(TOKEN));
    let (_, s) = call(&ana, M::GET, format!("{b}/admin/domains/{id}/cloudflare"), None).await;
    assert_eq!(s["send"]["ready"], true, "{s}");

    // Disconnecting forgets the token.
    let (_, v) = call(&ana, M::DELETE, format!("{b}/admin/cloudflare"), None).await;
    assert_eq!(v["connected"], false);
    assert_eq!(call(&ana, M::GET, format!("{b}/admin/domains/{id}/cloudflare"), None).await.0, 400);
}
