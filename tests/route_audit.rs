//! Route audit: no handler that changes anything is reachable via GET, and requests with a
//! cookie that modify something from another site (foreign Origin, `Origin: null`, `Sec-Fetch-Site:
//! cross-site`) are rejected on every route. Also: unknown `Host` → 400 and the server version
//! isn't shown without an admin session.
//!
//! The routes come from the source code (`src/api/mod.rs` and the `routes()` it merges), so a
//! new route is picked up by the audit automatically.

use reqwest::Method;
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
use std::{collections::BTreeSet, net::SocketAddr, path::Path, sync::Arc};

// ---------- Routes from the source code ----------

/// Files with `.route(…)` that end up under `/api` (plus mod.rs itself).
const ROUTE_FILES: &[&str] = &[
    "src/api/mod.rs",
    "src/api/protected.rs",
    "src/api/hidden_aliases.rs",
    "src/api/mail_tls.rs",
    "src/api/direct_send.rs",
    "src/api/privacy.rs",
    "src/api/encryption.rs",
    "src/api/ops.rs",
    "src/api/slides.rs",
    "src/office/http.rs",
    "src/vault/http.rs",
];

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Route {
    file: String,
    method: String,
    path: String,
    handler: String,
}

fn read(p: &str) -> Option<String> {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(p)).ok()
}

/// Index after the bracket that closes the one opening at `open` (the character at `open` is `(` or `{`).
fn matching(s: &[u8], open: usize) -> usize {
    let (o, c) = (s[open], if s[open] == b'(' { b')' } else { b'}' });
    let mut depth = 0;
    let mut k = open;
    while k < s.len() {
        if s[k] == o {
            depth += 1;
        } else if s[k] == c {
            depth -= 1;
            if depth == 0 {
                return k + 1;
            }
        }
        k += 1;
    }
    s.len()
}

fn ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b':'
}

fn routes() -> Vec<Route> {
    let mut out = Vec::new();
    for f in ROUTE_FILES {
        let Some(src) = read(f) else { continue };
        let b = src.as_bytes();
        let mut i = 0;
        while let Some(rel) = src[i..].find(".route(") {
            let open = i + rel + ".route".len();
            let close = matching(b, open);
            let arg = &src[open + 1..close - 1];
            i = close;
            let Some(q0) = arg.find('"') else { continue };
            let Some(q1) = arg[q0 + 1..].find('"') else { continue };
            let path = arg[q0 + 1..q0 + 1 + q1].to_string();
            for m in ["get", "post", "put", "patch", "delete"] {
                let pat = format!("{m}(");
                let mut j = 0;
                while let Some(r) = arg[j..].find(&pat) {
                    let at = j + r;
                    j = at + pat.len();
                    // Bare `get(` or `routing::get(` / `.get(`, never `get_item(` or `budget(`.
                    let prev = arg[..at].bytes().last();
                    if prev.is_some_and(|p| p.is_ascii_alphanumeric() || p == b'_') {
                        continue;
                    }
                    let h: String = arg[j..].bytes().take_while(|c| ident_char(*c)).map(char::from).collect();
                    if !h.is_empty() {
                        out.push(Route { file: f.to_string(), method: m.to_uppercase(), path: path.clone(), handler: h });
                    }
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Body of `fn name` in the handler's file.
fn handler_body(r: &Route) -> Option<String> {
    let parts: Vec<&str> = r.handler.split("::").collect();
    let func = *parts.last()?;
    let file = match parts.len() {
        n if n >= 2 && parts[n - 2] != "crate" && read(&format!("src/api/{}.rs", parts[n - 2])).is_some() => {
            format!("src/api/{}.rs", parts[n - 2])
        }
        _ => r.file.clone(),
    };
    let src = read(&file)?;
    let at = src.find(&format!("fn {func}("))?;
    let brace = at + src[at..].find('{')?;
    Some(src[at..matching(src.as_bytes(), brace)].to_string())
}

const MUTATING_VERBS: &[&str] = &[
    "create",
    "delete",
    "remove",
    "update",
    "send",
    "set",
    "put",
    "post",
    "revoke",
    "reset",
    "rotate",
    "retry",
    "trash",
    "restore",
    "empty",
    "upload",
    "add",
    "block",
    "unblock",
    "verify",
    "cancel",
    "complete",
    "move",
    "archive",
    "dismiss",
    "scan",
    "connect",
    "disconnect",
    "setup",
    "rename",
    "decide",
    "import",
    "enable",
    "disable",
    "approve",
    "reject",
    "mark",
    "toggle",
    "purge",
    "clear",
    "unlock",
    "share",
    "publish",
    "apply",
    "write",
    "save",
    "start",
    "finish",
    "confirm",
    "test",
];

/// GETs with a verb name, reviewed by hand: they only read.
const GET_NAME_OK: &[&str] = &[
    "account::setup_status", // is the setup wizard needed?
    "drive::upload_status",  // progress of a multipart upload
    "drive::trash",          // lists the trash
];

/// Maintenance SQL (not user data) tolerated in a GET: the exact text, not the table.
const SQL_OK: &[&str] = &[];

/// Same handler for GET and a modifying method: only the ones that respond 405 to everything.
const SHARED_OK: &[&str] = &["mcp::not_allowed"];

#[test]
fn no_state_change_via_get() {
    let all = routes();
    assert!(all.len() > 150, "no se han encontrado las rutas ({}): ¿ha cambiado la forma de declararlas?", all.len());
    assert!(all.iter().any(|r| r.method == "POST" && r.path == "/mail/send"));
    let gets: BTreeSet<&str> = all.iter().filter(|r| r.method == "GET").map(|r| r.handler.as_str()).collect();
    let muts: BTreeSet<&str> = all.iter().filter(|r| r.method != "GET").map(|r| r.handler.as_str()).collect();
    let shared: Vec<&&str> = gets.intersection(&muts).filter(|h| !SHARED_OK.contains(h)).collect();
    assert!(shared.is_empty(), "handlers that change something and also respond to GET: {shared:?}");

    let mut problems = Vec::new();
    for r in all.iter().filter(|r| r.method == "GET") {
        let func = r.handler.rsplit("::").next().unwrap_or("");
        if MUTATING_VERBS.iter().any(|v| func == *v || func.starts_with(&format!("{v}_"))) && !GET_NAME_OK.contains(&r.handler.as_str()) {
            problems.push(format!("GET {} → {} (nombre de acción)", r.path, r.handler));
        }
        if let Some(body) = handler_body(r) {
            let body = SQL_OK.iter().fold(body.to_string(), |b, ok| b.replace(ok, ""));
            for sql in ["INSERT INTO", "DELETE FROM", "REPLACE INTO"] {
                if body.contains(sql) {
                    problems.push(format!("GET {} → {} contiene {sql}", r.path, r.handler));
                }
            }
            if body.contains("UPDATE ") && body.contains(" SET ") {
                problems.push(format!("GET {} → {} contiene UPDATE … SET", r.path, r.handler));
            }
        }
    }
    assert!(problems.is_empty(), "rutas GET que parecen modificar estado:\n{}", problems.join("\n"));
}

// ---------- Test server ----------

struct App {
    root: String,
    addr: SocketAddr,
    _dir: (tempfile::TempDir, rustmail::db::testing::TestDb),
}

async fn start() -> App {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let dir = tempfile::tempdir().unwrap();
    let tdb = db::testing::new().await;
    let db = tdb.pool.clone();
    users::create_user(&db, "ana@rustmail.test", "Ana", "clave-segura-1").await.unwrap();
    let web = dir.path().join("web");
    std::fs::create_dir_all(&web).unwrap();
    std::fs::write(web.join("index.html"), "<!doctype html><title>RustMail</title>").unwrap();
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
            web_dir: web,
            hostname: "mx.rustmail.test".into(),
            smtp_addr: "127.0.0.1:2525".into(),
            max_message_bytes: 1024 * 1024,
            cloudflare_api: "http://127.0.0.1:9".into(),
        },
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, api::router(state)).await.unwrap() });
    App { root: format!("http://{addr}"), addr, _dir: (dir, tdb) }
}

impl App {
    async fn login(&self) -> reqwest::Client {
        let c = reqwest::Client::builder().cookie_store(true).build().unwrap();
        let r = c
            .post(format!("{}/api/auth/login", self.root))
            .json(&json!({"email": "ana@rustmail.test", "password": "clave-segura-1"}))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        c
    }
}

/// `/x/{id}/y/{*rest}` → `/x/x1/y/x1`.
fn concrete(path: &str) -> String {
    path.split('/').map(|s| if s.starts_with('{') { "x1" } else { s }).collect::<Vec<_>>().join("/")
}

#[tokio::test]
async fn cross_site_unsafe_requests_are_rejected_everywhere() {
    let app = start().await;
    let ana = app.login().await;
    let all = routes();
    let mutating: Vec<&Route> = all.iter().filter(|r| r.method != "GET").collect();
    assert!(mutating.len() > 100);
    let attacks: [(&str, &str); 4] = [
        ("origin", "https://malo.example"),
        ("origin", "null"),
        ("origin", "http://rustmail.test.malo.example"),
        ("sec-fetch-site", "cross-site"),
    ];
    for r in &mutating {
        let url = format!("{}/api{}", app.root, concrete(&r.path));
        let method = Method::from_bytes(r.method.as_bytes()).unwrap();
        for (h, v) in attacks {
            let res = ana.request(method.clone(), &url).header(h, v).json(&json!({})).send().await.unwrap();
            let status = res.status().as_u16();
            let body: Value = res.json().await.unwrap_or(Value::Null);
            assert_eq!((status, body["error"].as_str()), (403, Some("Origin not allowed")), "{} {} with {h}: {v}", r.method, r.path);
        }
    }
    // A cookie isn't even needed: without a session it's also cut off before the handler.
    let anon = reqwest::Client::new();
    let res = anon
        .post(format!("{}/api/auth/login", app.root))
        .header("origin", "https://malo.example")
        .json(&json!({"email": "ana@rustmail.test", "password": "clave-segura-1"}))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 403, "login CSRF");
    let res = anon
        .post(format!("{}/api/auth/login", app.root))
        .header("sec-fetch-site", "same-site")
        .json(&json!({"email": "ana@rustmail.test", "password": "clave-segura-1"}))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 403, "a sibling subdomain isn't the same origin either");

    // The same origin (or a browser that says same-origin) does pass.
    let same = format!("http://{}", app.addr);
    let res = ana
        .post(format!("{}/api/mail/threads/actions", app.root))
        .header("origin", &same)
        .json(&json!({"thread_ids": [], "action": "archive"}))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    let res = ana
        .post(format!("{}/api/mail/threads/actions", app.root))
        .header("sec-fetch-site", "same-origin")
        .json(&json!({"thread_ids": [], "action": "archive"}))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    // The install's public name (base_url) is also trusted even if the Host is different.
    let res = ana
        .post(format!("{}/api/mail/threads/actions", app.root))
        .header("origin", "http://rustmail.test")
        .json(&json!({"thread_ids": [], "action": "archive"}))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);

    // An API key (Bearer) carries no cookie: a foreign Origin doesn't matter.
    let key: Value = ana
        .post(format!("{}/api/account/api-keys", app.root))
        .json(&json!({"name": "audit", "scope": "write"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let token = key["token"].as_str().unwrap();
    let res = anon
        .post(format!("{}/api/mail/threads/actions", app.root))
        .bearer_auth(token)
        .header("origin", "https://malo.example")
        .json(&json!({"thread_ids": [], "action": "archive"}))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);

    // /mcp lives outside /api: with a cookie and no key it does nothing (401).
    let res = ana
        .post(format!("{}/mcp", app.root))
        .header("origin", "https://malo.example")
        .json(&json!({"jsonrpc": "2.0", "id": 1, "method": "ping"}))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 401);
}

#[tokio::test]
async fn mutating_only_routes_refuse_get() {
    let app = start().await;
    let ana = app.login().await;
    let all = routes();
    let get_paths: BTreeSet<&str> = all.iter().filter(|r| r.method == "GET").map(|r| r.path.as_str()).collect();
    let mut checked = 0;
    for r in all.iter().filter(|r| r.method != "GET" && !get_paths.contains(r.path.as_str())) {
        let url = format!("{}/api{}", app.root, concrete(&r.path));
        let status = ana.get(&url).send().await.unwrap().status().as_u16();
        // 405: the route exists but GET doesn't reach any handler. (If a route with a parameter matches
        // another, more general GET, axum picks the static one; that's why this case is enough.)
        assert_eq!(status, 405, "GET {} should be 405 ({} {})", r.path, r.method, r.handler);
        checked += 1;
    }
    assert!(checked > 50, "{checked}");
}

#[tokio::test]
async fn untrusted_host_and_hidden_version() {
    let app = start().await;
    let c = reqwest::Client::new();
    // Foreign Host (DNS rebinding, tampered header): 400 on the web app and the API.
    for path in ["/", "/api/auth/me", "/api/setup"] {
        let r = c.get(format!("{}{path}", app.root)).header("host", "evil.example").send().await.unwrap();
        assert_eq!(r.status(), 400, "{path}");
    }
    let r =
        c.post(format!("{}/api/auth/login", app.root)).header("host", "rustmail.test.evil.example").json(&json!({})).send().await.unwrap();
    assert_eq!(r.status(), 400);
    // The install's names and localhost are accepted.
    assert_eq!(c.get(format!("{}/api/auth/me", app.root)).header("host", "rustmail.test").send().await.unwrap().status(), 401);
    assert_eq!(c.get(format!("{}/api/auth/me", app.root)).header("host", "localhost:8241").send().await.unwrap().status(), 401);
    // /.well-known/ is served under each domain's name (MTA-STS, ACME, security.txt).
    let r = c.get(format!("{}/.well-known/security.txt", app.root)).header("host", "mta-sts.cliente.example").send().await.unwrap();
    assert_ne!(r.status(), 400);

    // Version: not in headers or the public spec; yes for an admin.
    let r = c.get(format!("{}/api/openapi.json", app.root)).send().await.unwrap();
    assert!(r.headers().get("server").is_none() && r.headers().get("x-powered-by").is_none());
    let spec: Value = r.json().await.unwrap();
    assert_eq!(spec["info"]["version"], "-");
    let r = c.get(format!("{}/api/nada", app.root)).send().await.unwrap();
    assert!(r.headers().get("server").is_none());
    let text = r.text().await.unwrap();
    assert!(!text.contains(env!("CARGO_PKG_VERSION")), "{text}");
    let ana = app.login().await;
    let spec: Value = ana.get(format!("{}/api/openapi.json", app.root)).send().await.unwrap().json().await.unwrap();
    assert_ne!(spec["info"]["version"], "-");
    let ov: Value = ana.get(format!("{}/api/admin/overview", app.root)).send().await.unwrap().json().await.unwrap();
    assert_eq!(ov["version"], env!("CARGO_PKG_VERSION"));
}
