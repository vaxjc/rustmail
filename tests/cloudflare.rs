//! Automatic setup with Cloudflare against an in-memory simulated Cloudflare API.

use axum::{
    Form, Json, Router,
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
    rules: Vec<Value>,
    sent: Vec<Value>,
    /// Extra behavior: turning on a subdomain also adds MX records to the zone.
    leaks_to_apex: bool,
    /// Access tokens given by the OAuth server so far, and the verifier's challenge it expects.
    oauth: u32,
    challenge: String,
    revoked: Vec<String>,
}

type S = Arc<Mutex<Cf>>;

fn ok(v: Value) -> (StatusCode, Json<Value>) {
    (StatusCode::OK, Json(json!({"success": true, "errors": [], "result": v})))
}

fn authed(h: &HeaderMap) -> Result<(), (StatusCode, Json<Value>)> {
    let given = h.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("");
    if given == format!("Bearer {TOKEN}") || given.starts_with("Bearer oauth-access-") {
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

fn failure(code: i64, message: &str) -> (StatusCode, Json<Value>) {
    (StatusCode::BAD_REQUEST, Json(json!({"success": false, "errors": [{"code": code, "message": message}], "result": null})))
}

async fn create_dns(h: HeaderMap, State(s): State<S>, Json(b): Json<Value>) -> R {
    authed(&h)?;
    let mut cf = s.lock().unwrap();
    let plain = |v: &Value| v["content"].as_str().unwrap().replace("\" \"", "").replace('"', "");
    if cf.dns.iter().any(|r| r["type"] == b["type"] && r["name"] == b["name"] && plain(r) == plain(&b)) {
        return Err(failure(81058, "An identical record already exists."));
    }
    Ok(ok(add_dns(&mut cf, b)))
}

async fn delete_dns(h: HeaderMap, State(s): State<S>, Path(id): Path<String>) -> R {
    authed(&h)?;
    s.lock().unwrap().dns.retain(|r| r["id"] != id);
    Ok(ok(json!({"id": id})))
}

async fn put_dns(h: HeaderMap, State(s): State<S>, Path(id): Path<String>, Json(mut b): Json<Value>) -> R {
    authed(&h)?;
    b["id"] = json!(id);
    let mut cf = s.lock().unwrap();
    let r = cf.dns.iter_mut().find(|r| r["id"] == id).unwrap();
    *r = b.clone();
    Ok(ok(b))
}

fn routing_records(name: &str) -> Vec<Value> {
    let mut v: Vec<Value> = (1..=3)
        .map(|i| json!({"type": "MX", "name": name, "content": format!("route{i}.mx.cloudflare.net"), "priority": 10 + i}))
        .collect();
    v.push(json!({"type": "TXT", "name": name, "content": "v=spf1 include:_spf.mx.cloudflare.net ~all"}));
    v
}

async fn routing(h: HeaderMap, State(s): State<S>) -> R {
    authed(&h)?;
    let on = s.lock().unwrap().routing;
    Ok(ok(json!({"enabled": on, "status": if on {"ready"} else {"unconfigured"}})))
}

/// The real shapes: the plain list for the zone, `{errors, records}` for a subdomain.
async fn routing_dns(h: HeaderMap, State(s): State<S>, Query(q): Query<HashMap<String, String>>) -> R {
    authed(&h)?;
    let Some(sub) = q.get("subdomain") else { return Ok(ok(json!(routing_records("empresa.test")))) };
    let cf = s.lock().unwrap();
    let missing: Vec<Value> = routing_records(sub)
        .into_iter()
        .filter(|w| !cf.dns.iter().any(|r| r["type"] == w["type"] && r["name"] == w["name"] && r["content"] == w["content"]))
        .map(|m| json!({"code": "mx.missing", "missing": m}))
        .collect();
    Ok(ok(json!({"records": routing_records(sub), "errors": missing})))
}

async fn enable_routing(h: HeaderMap, State(s): State<S>, Json(b): Json<Value>) -> R {
    authed(&h)?;
    // The name is only for subdomains: the zone's own is refused.
    let name = match b["name"].as_str() {
        Some("empresa.test") => return Err(failure(2007, "Invalid Input: must be a subdomains of empresa.test")),
        Some(n) => n.to_string(),
        None => "empresa.test".to_string(),
    };
    let mut cf = s.lock().unwrap();
    // Like Cloudflare: it doesn't coexist with another provider's MX.
    if cf.dns.iter().any(|r| r["type"] == "MX" && r["name"] == name && !r["content"].as_str().unwrap().ends_with(".mx.cloudflare.net")) {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({"success": false, "errors": [{"code": 2008, "message": "MX records conflict"}], "result": null})),
        ));
    }
    cf.routing = name == "empresa.test";
    // An SPF record that's already there is left alone, and Cloudflare's isn't added.
    let has_spf = cf.dns.iter().any(|r| r["name"] == name.as_str() && r["content"].as_str().unwrap().contains("v=spf1"));
    for r in routing_records(&name).into_iter().filter(|r| !(has_spf && r["type"] == "TXT")) {
        add_dns(&mut cf, r);
    }
    if cf.leaks_to_apex {
        for r in routing_records("empresa.test") {
            add_dns(&mut cf, r);
        }
    }
    Ok(ok(json!({"enabled": true})))
}

async fn unlock_routing(h: HeaderMap) -> R {
    authed(&h)?;
    Ok(ok(json!({})))
}

async fn list_rules(h: HeaderMap, State(s): State<S>) -> R {
    authed(&h)?;
    Ok(ok(json!(s.lock().unwrap().rules)))
}

async fn create_rule(h: HeaderMap, State(s): State<S>, Json(mut b): Json<Value>) -> R {
    authed(&h)?;
    let mut cf = s.lock().unwrap();
    cf.next_id += 1;
    b["id"] = json!(format!("rule{}", cf.next_id));
    cf.rules.push(b.clone());
    Ok(ok(b))
}

async fn delete_rule(h: HeaderMap, State(s): State<S>, Path(id): Path<String>) -> R {
    authed(&h)?;
    s.lock().unwrap().rules.retain(|r| r["id"] != id);
    Ok(ok(json!({"id": id})))
}

async fn send_raw(h: HeaderMap, State(s): State<S>, Json(b): Json<Value>) -> R {
    authed(&h)?;
    let bounced: Vec<&Value> = b["recipients"].as_array().unwrap().iter().filter(|r| r.as_str().unwrap().starts_with("rebota")).collect();
    let out = json!({"message_id": "m1", "delivered": [], "queued": [], "permanent_bounces": bounced, "suppressed_recipients": []});
    s.lock().unwrap().sent.push(b);
    Ok(ok(out))
}

async fn oauth_token(State(s): State<S>, Form(f): Form<HashMap<String, String>>) -> (StatusCode, Json<Value>) {
    use base64::Engine;
    use sha2::Digest;
    let mut cf = s.lock().unwrap();
    assert_eq!(f["client_id"], "cliente-1");
    let good = match f["grant_type"].as_str() {
        "authorization_code" => {
            let c = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sha2::Sha256::digest(f["code_verifier"].as_bytes()));
            f["code"] == "codigo-1" && c == cf.challenge && f["redirect_uri"].ends_with("/api/admin/cloudflare/oauth/callback")
        }
        // Single-use refresh tokens: only the last one works.
        "refresh_token" => f["refresh_token"] == format!("oauth-refresh-{}", cf.oauth),
        _ => false,
    };
    if !good {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": "invalid_grant"})));
    }
    cf.oauth += 1;
    let n = cf.oauth;
    // The first token is born almost expired, so that the next call has to renew it.
    let secs = if n == 1 { 10 } else { 3600 };
    (
        StatusCode::OK,
        Json(json!({"access_token": format!("oauth-access-{n}"), "refresh_token": format!("oauth-refresh-{n}"), "expires_in": secs})),
    )
}

async fn oauth_revoke(State(s): State<S>, Form(f): Form<HashMap<String, String>>) -> StatusCode {
    s.lock().unwrap().revoked.push(f["token"].clone());
    StatusCode::OK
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
    let mut cf = s.lock().unwrap();
    // The OAuth permission updates Workers, but doesn't create them.
    if h["authorization"].to_str().unwrap().contains("oauth-access-") && !cf.workers.contains_key(&name) {
        return Err((
            StatusCode::FORBIDDEN,
            Json(json!({"success": false, "errors": [{"code": 10403, "message": "No access to the specified resource."}], "result": null})),
        ));
    }
    cf.workers.insert(name.clone(), text);
    Ok(ok(json!({"id": name})))
}

async fn subdomains(h: HeaderMap, State(s): State<S>) -> R {
    authed(&h)?;
    Ok(ok(json!(s.lock().unwrap().subdomains)))
}

async fn create_subdomain(h: HeaderMap, State(s): State<S>, Json(b): Json<Value>) -> R {
    authed(&h)?;
    let sub = json!({"tag": "t1", "name": b["name"], "enabled": true});
    let mut cf = s.lock().unwrap();
    cf.subdomains.push(sub.clone());
    // Cloudflare publishes the DKIM key itself, and a long one comes split in two strings.
    if b["name"] == "empresa.test" {
        let (a, z) = LONG_DKIM.split_at(255);
        add_dns(&mut cf, json!({"type": "TXT", "name": "cf-bounce._domainkey.empresa.test", "content": format!("\"{a}\" \"{z}\"")}));
    }
    Ok(ok(sub))
}

const LONG_DKIM: &str = concat!(
    "v=DKIM1; h=sha256; k=rsa; p=",
    "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
    "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB",
    "CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC",
);

async fn subdomain_dns(h: HeaderMap) -> R {
    authed(&h)?;
    Ok(ok(json!([
        {"type": "TXT", "name": "cf-bounce._domainkey.empresa.test", "content": LONG_DKIM},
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
        .route("/zones/z1/dns_records/{id}", axum::routing::delete(delete_dns).put(put_dns).patch(put_dns))
        .route("/zones/z1/email/routing", get(routing))
        .route("/zones/z1/email/routing/dns", get(routing_dns).post(enable_routing).patch(unlock_routing))
        .route("/zones/z1/email/routing/rules", get(list_rules).post(create_rule))
        .route("/zones/z1/email/routing/rules/{id}", axum::routing::delete(delete_rule))
        .route("/accounts/acc1/email/sending/send_raw", axum::routing::post(send_raw))
        .route("/oauth2/token", axum::routing::post(oauth_token))
        .route("/oauth2/revoke", axum::routing::post(oauth_revoke))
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

struct App {
    ana: reqwest::Client,
    base: String,
    domain: String,
    db: rustmail::db::Db,
    ing: Ingestor,
    _keep: (tempfile::TempDir, db::testing::TestDb),
}

/// RustMail with an admin signed in and a domain.
async fn start(cf_api: &str, domain: &str) -> App {
    let dir = tempfile::tempdir().unwrap();
    let tdb = db::testing::new().await;
    let db = tdb.pool.clone();
    users::create_user(&db, "ana@rustmail.test", "Ana", "clave-segura-1").await.unwrap();
    let blobs: Arc<dyn BlobStore> = Arc::new(FsBlobStore::new(dir.path().join("blobs")));
    let events = Events::default();
    let ing = Ingestor::new(db.clone(), blobs, Arc::new(NoAuth), events.clone());
    let state = AppState::new(
        db.clone(),
        ing.clone(),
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
            cloudflare_api: cf_api.into(),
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
    let (st, d) = call(&ana, reqwest::Method::POST, format!("{b}/admin/domains"), Some(json!({"name": domain}))).await;
    assert_eq!(st, 200, "{d}");
    let id = d["domain"]["id"].as_str().or(d["id"].as_str()).unwrap().to_string();
    App { ana, base: b, domain: id, db, ing, _keep: (dir, tdb) }
}

#[tokio::test]
async fn cloudflare_connect_receive_and_send() {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let (cf_api, cf) = mock_cloudflare().await;
    // Another provider's MX that will have to be replaced.
    add_dns(&mut cf.lock().unwrap(), json!({"type": "MX", "name": "empresa.test", "content": "mx.otro-proveedor.test", "priority": 10}));

    let app = start(&cf_api, "empresa.test").await;
    let (ana, b, id) = (app.ana.clone(), app.base.clone(), app.domain.clone());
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
    // Another sending server in use: the status says so, and setting up doesn't hide it.
    let other = rustmail::settings::Relay {
        host: "smtp.otro.test".into(),
        port: 465,
        username: "u".into(),
        password: "p".into(),
        security: rustmail::settings::Security::Tls,
    };
    rustmail::settings::set(&app.db, rustmail::settings::RELAY, &other).await.unwrap();
    let (_, s0) = call(&ana, M::GET, format!("{b}/admin/domains/{id}/cloudflare"), None).await;
    assert_eq!((&s0["send"]["other_relay"], &s0["send"]["relay_is_cloudflare"]), (&json!("smtp.otro.test"), &json!(false)));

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
    assert_eq!(s["send"]["other_relay"], Value::Null);

    // An SPF of another provider is kept and gets Cloudflare's added, in a single record.
    {
        let mut cf = cf.lock().unwrap();
        for r in cf.dns.iter_mut().filter(|r| r["content"].as_str().unwrap().starts_with("v=spf1")) {
            r["content"] = json!("v=spf1 include:otro.test -all");
        }
    }
    let (_, v) = call(&ana, M::POST, format!("{b}/admin/domains/{id}/cloudflare/send"), Some(json!({"set_relay": false}))).await;
    assert_eq!(v["ok"], true, "{v}");
    let spf: Vec<String> = cf
        .lock()
        .unwrap()
        .dns
        .iter()
        .filter_map(|r| r["content"].as_str().filter(|c| c.starts_with("v=spf1")).map(str::to_string))
        .collect();
    assert_eq!(spf, ["v=spf1 include:otro.test include:_spf.mx.cloudflare.net -all"]);

    // Disconnecting forgets the token.
    let (_, v) = call(&ana, M::DELETE, format!("{b}/admin/cloudflare"), None).await;
    assert_eq!(v["connected"], false);
    assert_eq!(call(&ana, M::GET, format!("{b}/admin/domains/{id}/cloudflare"), None).await.0, 400);
}

fn rule_addresses(cf: &S) -> Vec<String> {
    let mut v: Vec<String> = cf.lock().unwrap().rules.iter().map(|r| r["matchers"][0]["value"].as_str().unwrap().to_string()).collect();
    v.sort();
    v
}

/// The domain is below the zone (`correo.empresa.test` in the zone `empresa.test`, whose mail is elsewhere):
/// nothing of the zone's own mail may change.
#[tokio::test]
async fn subdomain_leaves_the_zone_alone() {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    use reqwest::Method as M;
    let (cf_api, cf) = mock_cloudflare().await;
    let apex_mx = json!({"type": "MX", "name": "empresa.test", "content": "mx.zoho.test", "priority": 10});
    add_dns(&mut cf.lock().unwrap(), apex_mx);
    let theirs = json!({"id": "suya", "enabled": true, "matchers": [{"type": "literal", "field": "to", "value": "ventas@correo.empresa.test"}],
        "actions": [{"type": "forward", "value": ["otra@parte.test"]}]});
    cf.lock().unwrap().rules.push(theirs.clone());
    let app = start(&cf_api, "correo.empresa.test").await;
    let (ana, b, id) = (&app.ana, &app.base, &app.domain);
    for a in ["juan", "ventas"] {
        users::create_user(&app.db, &format!("{a}@correo.empresa.test"), a, "clave-segura-1").await.unwrap();
    }
    call(ana, M::PUT, format!("{b}/admin/cloudflare"), Some(json!({"token": TOKEN}))).await;
    let url = format!("{b}/admin/domains/{id}/cloudflare");
    let (_, s) = call(ana, M::GET, url.clone(), None).await;
    assert_eq!(s["receive"]["ready"], false);
    assert_eq!(s["receive"]["below_zone"], true);
    assert_eq!(s["receive"]["conflicting_mx"]["value"], json!([]), "the zone's MX isn't a conflict: {s}");
    assert_eq!(s["receive"]["dns"]["value"]["missing"].as_array().unwrap().len(), 4, "{s}");

    let input = json!({"inbound_url": "https://correo.empresa.test/api/inbound"});
    let catch_all = cf.lock().unwrap().catch_all.clone();
    let (st, v) = call(ana, M::POST, format!("{url}/receive"), Some(input.clone())).await;
    assert_eq!((st, &v["ok"]), (200, &json!(true)), "{v}");
    {
        let cf = cf.lock().unwrap();
        assert_eq!(cf.catch_all, catch_all, "the zone's catch-all isn't touched");
        let apex: Vec<&str> =
            cf.dns.iter().filter(|r| r["type"] == "MX" && r["name"] == "empresa.test").map(|r| r["content"].as_str().unwrap()).collect();
        assert_eq!(apex, ["mx.zoho.test"], "nor its MX");
        assert_eq!(cf.dns.iter().filter(|r| r["type"] == "MX" && r["name"] == "correo.empresa.test").count(), 3);
        assert!(cf.rules.contains(&theirs), "nor somebody else's rule");
    }
    let bounces = rustmail::srs::bounce_address("correo.empresa.test");
    let mut want =
        vec![bounces.clone(), "juan@correo.empresa.test".into(), "tlsrpt@correo.empresa.test".into(), "ventas@correo.empresa.test".into()];
    want.sort();
    assert_eq!(rule_addresses(&cf), want);
    assert!(v["steps"].to_string().contains("ventas@correo.empresa.test"), "warned about the rule that isn't ours: {v}");
    let (_, s) = call(ana, M::GET, url.clone(), None).await;
    assert_eq!(s["receive"]["address_rules"]["value"]["missing"], json!(["ventas@correo.empresa.test"]), "{s}");
    // Once that rule is gone, repeating finishes the job and everything is ready.
    cf.lock().unwrap().rules.retain(|r| r["id"] != "suya");
    call(ana, M::POST, format!("{url}/receive"), Some(input.clone())).await;
    let (_, s) = call(ana, M::GET, url.clone(), None).await;
    assert_eq!(s["receive"]["ready"], true, "{s}");

    // An account created later and one deleted: the background task brings the rules up to date.
    users::create_user(&app.db, "nueva@correo.empresa.test", "Nueva", "clave-segura-1").await.unwrap();
    rustmail::cloudflare::sync_once(&app.db, &cf_api).await.unwrap();
    assert!(rule_addresses(&cf).contains(&"nueva@correo.empresa.test".to_string()));
    sqlx::query("DELETE FROM users WHERE email = 'nueva@correo.empresa.test'").execute(&app.db).await.unwrap();
    sqlx::query("DELETE FROM mailboxes WHERE address = 'nueva@correo.empresa.test'").execute(&app.db).await.unwrap();
    rustmail::cloudflare::sync_once(&app.db, &cf_api).await.unwrap();
    assert_eq!(rule_addresses(&cf), want);
}

/// If Cloudflare also adds its MX to the zone, they're taken back and the setup stops with a clear error.
#[tokio::test]
async fn subdomain_takes_back_records_added_to_the_zone() {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    use reqwest::Method as M;
    let (cf_api, cf) = mock_cloudflare().await;
    cf.lock().unwrap().leaks_to_apex = true;
    add_dns(&mut cf.lock().unwrap(), json!({"type": "MX", "name": "empresa.test", "content": "mx.zoho.test", "priority": 10}));
    let app = start(&cf_api, "correo.empresa.test").await;
    call(&app.ana, M::PUT, format!("{}/admin/cloudflare", app.base), Some(json!({"token": TOKEN}))).await;
    let (_, v) = call(
        &app.ana,
        M::POST,
        format!("{}/admin/domains/{}/cloudflare/receive", app.base, app.domain),
        Some(json!({"inbound_url": "https://correo.empresa.test/api/inbound"})),
    )
    .await;
    assert_eq!(v["ok"], false, "{v}");
    let cf = cf.lock().unwrap();
    let apex: Vec<&Value> = cf.dns.iter().filter(|r| r["type"] == "MX" && r["name"] == "empresa.test").collect();
    assert_eq!(apex.len(), 1, "{apex:?}");
    assert!(cf.rules.is_empty());
}

/// "Connect with Cloudflare": authorization, renewal, sending through the API and disconnecting.
#[tokio::test]
async fn oauth_connection() {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    use reqwest::Method as M;
    let (cf_api, cf) = mock_cloudflare().await;
    // The outgoing queue takes the address from the environment, not from HttpConfig.
    unsafe { std::env::set_var("RUSTMAIL_CLOUDFLARE_API", &cf_api) };
    let app = start(&cf_api, "empresa.test").await;
    let (b, id) = (&app.base, &app.domain);
    let ana = &app.ana;
    let path = "/api/admin/cloudflare/oauth";

    let (st, v) = call(ana, M::POST, format!("{b}/admin/cloudflare/oauth/start"), Some(json!({}))).await;
    assert_eq!(st, 400, "no client ID yet: {v}");
    let (_, v) = call(ana, M::PUT, format!("{b}/admin/cloudflare/oauth"), Some(json!({"client_id": " cliente-1 "}))).await;
    assert_eq!(v["oauth"]["client_id"], "cliente-1", "{v}");
    assert_eq!(v["oauth"]["redirect_uri"], format!("http://rustmail.test{path}/callback"));
    let (st, _) = call(ana, M::PUT, format!("{b}/admin/cloudflare/oauth"), Some(json!({"client_id": "con espacios"}))).await;
    assert_eq!(st, 400);

    let begin = async || {
        let (_, v) =
            call(ana, M::POST, format!("{b}/admin/cloudflare/oauth/start"), Some(json!({"next": format!("/admin/domains/{id}")}))).await;
        let url = reqwest::Url::parse(v["url"].as_str().unwrap()).unwrap();
        let q: HashMap<String, String> = url.query_pairs().into_owned().collect();
        assert_eq!(q["code_challenge_method"], "S256");
        assert!(q["scope"].contains("workers-scripts.edit"), "{}", q["scope"]);
        assert!(q["scope"].contains("offline_access") && !q["scope"].contains("api-tokens"), "{}", q["scope"]);
        cf.lock().unwrap().challenge = q["code_challenge"].clone();
        q["state"].clone()
    };
    // The browser's return isn't followed: what matters is where it's sent.
    let back = async |c: &reqwest::Client, q: String| {
        let r = c.get(format!("{b}/admin/cloudflare/oauth/callback?{q}")).send().await.unwrap();
        r.url().query().unwrap_or("").to_string() + r.url().path()
    };
    // A state that isn't this browser's, the admin saying no, and a wrong code: nothing is connected.
    let state = begin().await;
    assert!(back(ana, "code=codigo-1&state=otro".into()).await.starts_with("cloudflare=expired"));
    assert!(back(ana, format!("code=codigo-1&state={state}")).await.starts_with("cloudflare=expired"), "its cookie is gone");
    let state = begin().await;
    assert!(back(ana, format!("error=access_denied&state={state}")).await.starts_with("cloudflare=denied"));
    let state = begin().await;
    assert!(back(ana, format!("code=malo&state={state}")).await.starts_with("cloudflare=failed"));
    let (_, v) = call(ana, M::GET, format!("{b}/admin/cloudflare"), None).await;
    assert_eq!(v["connected"], false);
    // Without a session the return does nothing.
    let anon = reqwest::Client::new();
    assert_eq!(anon.get(format!("{b}/admin/cloudflare/oauth/callback?code=x&state=y")).send().await.unwrap().status(), 401);

    let state = begin().await;
    assert_eq!(back(ana, format!("code=codigo-1&state={state}")).await, format!("cloudflare=connected/admin/domains/{id}"));
    assert!(back(ana, format!("code=codigo-1&state={state}")).await.starts_with("cloudflare=expired"), "single-use");
    let (_, v) = call(ana, M::GET, format!("{b}/admin/cloudflare"), None).await;
    assert_eq!((&v["connected"], &v["method"]), (&json!(true), &json!("oauth")), "{v}");
    assert!(!v.to_string().contains("oauth-access") && !v.to_string().contains("oauth-refresh"), "{v}");
    // The first token was about to expire: it was renewed, and several requests at once renew it once.
    assert_eq!(cf.lock().unwrap().oauth, 2);

    // Another app already sends from the domain: its SPF has to survive.
    add_dns(
        &mut cf.lock().unwrap(),
        json!({"type": "TXT", "name": "empresa.test", "content": "\"v=spf1 include:_spf.otra-app.test ~all\""}),
    );
    let receive = async || {
        let body = json!({"inbound_url": "https://correo.empresa.test/api/inbound"});
        call(ana, M::POST, format!("{b}/admin/domains/{id}/cloudflare/receive"), Some(body)).await.1
    };
    let v = receive().await;
    assert_eq!(v["ok"], false, "this permission can't create the Worker: {v}");
    assert!(v.to_string().contains("create an empty one"), "{v}");
    cf.lock().unwrap().workers.insert("rustmail-email".into(), String::new());
    let v = receive().await;
    assert_eq!(v["ok"], true, "{v}");
    let (_, v) = call(ana, M::POST, format!("{b}/admin/domains/{id}/cloudflare/send"), Some(json!({"set_relay": true}))).await;
    assert_eq!(v["ok"], true, "{v}");
    {
        let cf = cf.lock().unwrap();
        let at = |name: &str, what: &str| -> Vec<String> {
            let all = cf.dns.iter().filter(|r| r["name"] == name).map(|r| r["content"].as_str().unwrap().to_string());
            all.filter(|c| c.contains(what)).collect()
        };
        assert_eq!(at("empresa.test", "v=spf1"), ["v=spf1 include:_spf.otra-app.test include:_spf.mx.cloudflare.net ~all"]);
        assert_eq!(at("cf-bounce._domainkey.empresa.test", "DKIM1").len(), 1, "not published twice");
    }
    let (_, s) = call(ana, M::GET, format!("{b}/admin/domains/{id}/cloudflare"), None).await;
    assert_eq!((&s["receive"]["ready"], &s["send"]["ready"]), (&json!(true), &json!(true)), "{s}");
    let relay = rustmail::settings::relay(&app.db).await.unwrap().unwrap();
    assert_eq!((relay.username.as_str(), relay.password.as_str()), (rustmail::cloudflare::OAUTH_RELAY_USER, ""));

    // Sending goes through the API: the sender's account, and the recipients in groups of 50.
    let raw = b"From: ana@empresa.test\r\nTo: x@fuera.test\r\nSubject: hola\r\n\r\nHola\r\n";
    let blob_key = app.ing.blobs.put(raw).await.unwrap();
    let queue = Queue::new(app.db.clone());
    let recipients: Vec<String> = (0..60).map(|i| format!("p{i}@fuera.test")).chain(["rebota@fuera.test".to_string()]).collect();
    let job = rustmail::send::OutboundJob { blob_key, from: "ana@empresa.test".into(), recipients };
    queue.enqueue(rustmail::send::OUTBOUND_JOB, &job).await.unwrap();
    for _ in 0..3 {
        let j = queue.claim().await.unwrap().expect("a job");
        rustmail::outbound::run_job(&queue, &app.ing, &j).await.unwrap();
    }
    {
        let cf = cf.lock().unwrap();
        let sizes: Vec<usize> = cf.sent.iter().map(|m| m["recipients"].as_array().unwrap().len()).collect();
        assert_eq!(sizes.iter().sum::<usize>(), 61, "{sizes:?}");
        assert!(sizes.iter().all(|n| *n <= 50));
        assert_eq!(cf.sent[0]["from"], "ana@empresa.test");
        assert!(cf.sent[0]["mime_message"].as_str().unwrap().contains("Subject: hola"));
    }

    // Disconnecting takes the permission back and stops sending through a connection that's gone.
    let (_, v) = call(ana, M::DELETE, format!("{b}/admin/cloudflare"), None).await;
    assert_eq!(v["connected"], false);
    assert!(rustmail::settings::relay(&app.db).await.unwrap().is_none());
    assert_eq!(cf.lock().unwrap().revoked, ["oauth-refresh-2", "oauth-access-2"]);
}
