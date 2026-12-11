//! HTTP API end to end: real server, real cookies, real WebSockets.

use futures_util::{SinkExt, StreamExt};
use rustmail::{
    api::{self, AppState, HttpConfig},
    auth::NoAuth,
    blob::{BlobStore, FsBlobStore},
    db::{self, Db},
    events::Events,
    ingest::{self, Ingestor},
    queue::Queue,
    users,
};
use serde_json::{Value, json};
use std::{net::SocketAddr, sync::Arc, time::Duration};
use tokio_tungstenite::tungstenite::Message;

struct App {
    base: String,
    addr: SocketAddr,
    db: Db,
    queue: Queue,
    ing: Ingestor,
    _dir: (tempfile::TempDir, rustmail::db::testing::TestDb),
}

async fn start() -> App {
    start_with(true).await
}

async fn start_with(seed: bool) -> App {
    // reqwest comes without its own crypto provider (the binary uses ring): it is installed here.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let dir = tempfile::tempdir().unwrap();
    let tdb = db::testing::new().await;
    let db = tdb.pool.clone();
    if seed {
        users::create_user(&db, "ana@rustmail.test", "Ana Ventas", "clave-segura-1").await.unwrap();
        users::create_user(&db, "bruno@rustmail.test", "Bruno", "clave-segura-2").await.unwrap();
    }
    let blobs: Arc<dyn BlobStore> = Arc::new(FsBlobStore::new(dir.path().join("blobs")));
    let events = Events::default();
    let ing = Ingestor::new(db.clone(), blobs, Arc::new(NoAuth), events.clone());
    let queue = Queue::new(db.clone());
    let state = AppState::new(
        db.clone(),
        ing.clone(),
        queue.clone(),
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
    App { base: format!("http://{addr}/api"), addr, db, queue, ing, _dir: (dir, tdb) }
}

impl App {
    async fn drain(&self) {
        while ingest::run_once(&self.queue, &self.ing).await.unwrap() {}
    }

    async fn login(&self, email: &str, password: &str) -> (reqwest::Client, String) {
        let c = reqwest::Client::builder().cookie_store(true).build().unwrap();
        let r = c.post(format!("{}/auth/login", self.base)).json(&json!({"email": email, "password": password})).send().await.unwrap();
        assert_eq!(r.status(), 200, "login {email}");
        let cookie = r.headers().get("set-cookie").unwrap().to_str().unwrap().split(';').next().unwrap().to_string();
        (c, cookie)
    }
}

async fn get(c: &reqwest::Client, url: String) -> Value {
    let r = c.get(&url).send().await.unwrap();
    assert!(r.status().is_success(), "GET {url} → {}", r.status());
    r.json().await.unwrap()
}

async fn post(c: &reqwest::Client, url: String, body: Value) -> (u16, Value) {
    let r = c.post(&url).json(&body).send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
}

#[tokio::test]
async fn auth_mail_and_calendar() {
    let app = start().await;
    let b = &app.base;

    // No session: 401. Wrong password: 401.
    let anon = reqwest::Client::new();
    assert_eq!(anon.get(format!("{b}/mail/threads")).send().await.unwrap().status(), 401);
    assert_eq!(post(&anon, format!("{b}/auth/login"), json!({"email": "ana@rustmail.test", "password": "mal"})).await.0, 401);

    let (ana, _) = app.login("ana@rustmail.test", "clave-segura-1").await;
    let (bruno, _) = app.login("bruno@rustmail.test", "clave-segura-2").await;
    assert_eq!(get(&ana, format!("{b}/auth/me")).await["user"]["name"], "Ana Ventas");

    // CSRF: a mutation from another origin is rejected.
    let r = ana
        .post(format!("{b}/mail/send"))
        .header("origin", "https://malo.test")
        .json(&json!({"to": ["bruno@rustmail.test"]}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);

    // Ana writes to Bruno.
    let (st, sent) = post(
        &ana,
        format!("{b}/mail/send"),
        json!({"to": ["bruno@rustmail.test"], "subject": "Propuesta Q1", "text": "Hola Bruno, te paso la propuesta."}),
    )
    .await;
    assert_eq!(st, 200, "{sent}");
    assert_eq!(sent["external"], 0);
    // Nonexistent recipient in our domain: clear error.
    let (st, err) = post(&ana, format!("{b}/mail/send"), json!({"to": ["nadie@rustmail.test"], "subject": "x", "text": "x"})).await;
    assert_eq!(st, 400);
    assert!(err["error"].as_str().unwrap().contains("doesn't exist"));

    app.drain().await;

    // In Ana's Sent and in Bruno's Inbox.
    let ana_sent = get(&ana, format!("{b}/mail/threads?folder=sent")).await;
    assert_eq!(ana_sent["threads"].as_array().unwrap().len(), 1);
    let inbox = get(&bruno, format!("{b}/mail/threads?folder=inbox")).await;
    let t = &inbox["threads"][0];
    assert_eq!(t["subject"], "Propuesta Q1");
    assert_eq!(t["unread"], true);
    assert_eq!(get(&bruno, format!("{b}/mail/counts")).await["inbox_unread"], 1);

    // Bruno opens and replies; the reply lands in the same thread for both.
    let tid = t["id"].as_str().unwrap().to_string();
    let thread = get(&bruno, format!("{b}/mail/threads/{tid}")).await;
    let mid = thread["messages"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(thread["messages"][0]["from"]["email"], "ana@rustmail.test");
    // Ana can't see Bruno's thread by id (different mailboxes, different ids).
    assert_eq!(ana.get(format!("{b}/mail/threads/{tid}")).send().await.unwrap().status(), 404);

    let (st, _) = post(
        &bruno,
        format!("{b}/mail/send"),
        json!({"to": ["ana@rustmail.test"], "subject": "Re: Propuesta Q1", "text": "Recibida, gracias.", "reply_to_message_id": mid}),
    )
    .await;
    assert_eq!(st, 200);
    app.drain().await;
    let bt = get(&bruno, format!("{b}/mail/threads/{tid}")).await;
    assert_eq!(bt["messages"].as_array().unwrap().len(), 2, "reply in Bruno's same thread");
    let ana_threads = get(&ana, format!("{b}/mail/threads?folder=all")).await;
    assert_eq!(ana_threads["threads"].as_array().unwrap().len(), 1, "and in Ana's same thread");
    assert_eq!(ana_threads["threads"][0]["message_count"], 2);

    // Search with operators.
    let found = get(&ana, format!("{b}/mail/threads?q=from:bruno%20recibida")).await;
    assert_eq!(found["threads"].as_array().unwrap().len(), 1);
    let none = get(&ana, format!("{b}/mail/threads?q=from:bruno%20inexistente")).await;
    assert_eq!(none["threads"].as_array().unwrap().len(), 0);

    // Labels and actions.
    let (_, lbl) = post(&bruno, format!("{b}/mail/labels"), json!({"name": "Clientes", "color": "#2a7"})).await;
    let lid = lbl["label"]["id"].as_str().unwrap();
    post(&bruno, format!("{b}/mail/threads/actions"), json!({"thread_ids": [tid], "action": "add_label", "label_id": lid})).await;
    let by_label = get(&bruno, format!("{b}/mail/threads?folder=all&label={lid}")).await;
    assert_eq!(by_label["threads"][0]["labels"][0], lid);
    post(&bruno, format!("{b}/mail/threads/actions"), json!({"thread_ids": [tid], "action": "archive"})).await;
    assert_eq!(get(&bruno, format!("{b}/mail/threads?folder=inbox")).await["threads"].as_array().unwrap().len(), 0);
    post(&bruno, format!("{b}/mail/threads/actions"), json!({"thread_ids": [tid], "action": "trash"})).await;
    post(&bruno, format!("{b}/mail/threads/actions"), json!({"thread_ids": [tid], "action": "delete_forever"})).await;
    assert_eq!(get(&bruno, format!("{b}/mail/threads?folder=all")).await["threads"].as_array().unwrap().len(), 0);
    // Ana isn't affected.
    assert_eq!(get(&ana, format!("{b}/mail/threads?folder=all")).await["threads"].as_array().unwrap().len(), 1);

    // Chinese has no spaces between words: a word inside a sentence is still found, in order.
    let (st, _) = post(
        &bruno,
        format!("{b}/mail/send"),
        json!({"to": ["ana@rustmail.test"], "subject": "季度会议安排", "text": "请在周五之前确认预算。"}),
    )
    .await;
    assert_eq!(st, 200);
    app.drain().await;
    let enc = |s: &str| {
        s.bytes().map(|c| if c.is_ascii_alphanumeric() { (c as char).to_string() } else { format!("%{c:02X}") }).collect::<String>()
    };
    let q = |s: &str| format!("{b}/mail/threads?folder=all&q={}", enc(s));
    for (query, hits) in [("会议", 1), ("预算", 1), ("确认预算", 1), ("议会", 0), ("会议 预算", 1), ("会议 -预算", 0)] {
        let r = get(&ana, q(query)).await;
        assert_eq!(r["threads"].as_array().unwrap().len(), hits, "search {query:?}");
    }

    // Calendar: Ana creates an event with Bruno and a video call; Bruno sees it and gets the invitation.
    let start = 1_900_000_000i64;
    let (st, ev) = post(&ana, format!("{b}/calendar/events"), json!({"title": "Demo cliente", "start_at": start, "end_at": start + 3600, "attendees": ["bruno@rustmail.test"], "with_meet": true})).await;
    assert_eq!(st, 200, "{ev}");
    let code = ev["event"]["meet_code"].as_str().unwrap().to_string();
    let bev = get(&bruno, format!("{b}/calendar/events?from={}&to={}", start - 10, start + 10)).await;
    assert_eq!(bev["events"][0]["title"], "Demo cliente");
    assert_eq!(bev["events"][0]["is_owner"], false);
    app.drain().await;
    let inv = get(&bruno, format!("{b}/mail/threads?q=subject:invitation")).await;
    assert_eq!(inv["threads"].as_array().unwrap().len(), 1, "invitation received");
    let detail = get(&bruno, format!("{b}/mail/threads/{}", inv["threads"][0]["id"].as_str().unwrap())).await;
    assert!(detail["messages"][0]["text_body"].as_str().unwrap().contains(&format!("/meet/{code}")));
    // Bruno can't delete Ana's event.
    let r = bruno.delete(format!("{b}/calendar/events/{}", ev["event"]["id"].as_str().unwrap())).send().await.unwrap();
    assert_eq!(r.status(), 403);
    let (st, _) = post(&ana, format!("{b}/calendar/events"), json!({"title": "Mal", "start_at": start, "end_at": start - 1})).await;
    assert_eq!(st, 400);

    let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM jobs WHERE status <> 'done'").fetch_one(&app.db).await.unwrap();
    assert_eq!(rows, 0, "all jobs processed");
}

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn ws_connect(addr: SocketAddr, path: &str, cookie: Option<&str>) -> Ws {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let mut req = format!("ws://{addr}{path}").into_client_request().unwrap();
    if let Some(c) = cookie {
        req.headers_mut().insert("cookie", c.parse().unwrap());
    }
    tokio_tungstenite::connect_async(req).await.unwrap().0
}

/// Reads messages until it finds one of the requested type.
async fn wait_for(ws: &mut Ws, ty: &str) -> Value {
    loop {
        let msg = tokio::time::timeout(Duration::from_secs(3), ws.next()).await.unwrap_or_else(|_| panic!("timeout waiting for {ty}"));
        match msg {
            Some(Ok(Message::Text(t))) => {
                let v: Value = serde_json::from_str(t.as_str()).unwrap();
                if v["type"] == ty {
                    return v;
                }
            }
            Some(Ok(_)) => continue,
            other => panic!("socket closed while waiting for {ty}: {other:?}"),
        }
    }
}

async fn send_ws(ws: &mut Ws, v: Value) {
    ws.send(Message::Text(v.to_string().into())).await.unwrap();
}

#[tokio::test]
async fn meet_lobby_admit_and_transfer() {
    let app = start().await;
    let b = &app.base;
    let (ana, ana_cookie) = app.login("ana@rustmail.test", "clave-segura-1").await;
    let (bruno, bruno_cookie) = app.login("bruno@rustmail.test", "clave-segura-2").await;

    let (_, r1) = post(&ana, format!("{b}/meet/rooms"), json!({"name": "Recepción ventas", "lobby_enabled": true})).await;
    let (_, r2) = post(&bruno, format!("{b}/meet/rooms"), json!({"name": "Sala de Bruno"})).await;
    let lobby_code = r1["room"]["code"].as_str().unwrap().to_string();
    let bruno_code = r2["room"]["code"].as_str().unwrap().to_string();

    // The room's public page.
    let public = get(&reqwest::Client::new(), format!("{b}/meet/rooms/{lobby_code}")).await;
    assert_eq!(public["room"]["name"], "Recepción ventas");
    assert_eq!(reqwest::get(format!("{b}/meet/rooms/no-existe-xxx")).await.unwrap().status(), 404);

    // Ana (host) joins directly.
    let mut host = ws_connect(app.addr, &format!("/api/meet/ws/{lobby_code}"), Some(&ana_cookie)).await;
    let w = wait_for(&mut host, "welcome").await;
    assert_eq!((w["role"].as_str(), w["state"].as_str()), (Some("host"), Some("joined")));
    let host_id = w["self_id"].as_str().unwrap().to_string();

    // A customer without an account waits in the lobby.
    let mut guest = ws_connect(app.addr, &format!("/api/meet/ws/{lobby_code}?name=Cliente%20Potencial"), None).await;
    let gw = wait_for(&mut guest, "welcome").await;
    assert_eq!(gw["state"], "waiting");
    let guest_id = gw["self_id"].as_str().unwrap().to_string();
    let lobby = wait_for(&mut host, "lobby").await;
    let lobby = if lobby["waiting"].as_array().unwrap().is_empty() { wait_for(&mut host, "lobby").await } else { lobby };
    assert_eq!(lobby["waiting"][0]["name"], "Cliente Potencial");
    let rooms = get(&ana, format!("{b}/meet/rooms")).await;
    let r = rooms["rooms"].as_array().unwrap().iter().find(|r| r["code"] == lobby_code.as_str()).unwrap().clone();
    assert_eq!((r["live_count"].as_i64(), r["waiting_count"].as_i64()), (Some(1), Some(1)));

    // Admit and signal.
    send_ws(&mut host, json!({"type": "admit", "id": guest_id})).await;
    wait_for(&mut guest, "admitted").await;
    let p = wait_for(&mut guest, "participants").await;
    assert_eq!(p["participants"].as_array().unwrap().len(), 2);
    send_ws(&mut guest, json!({"type": "signal", "to": host_id, "data": {"sdp": {"type": "offer", "sdp": "v=0"}}})).await;
    let s = wait_for(&mut host, "signal").await;
    assert_eq!(s["from"], guest_id.as_str());
    send_ws(&mut guest, json!({"type": "chat", "text": "Hola, me interesa el plan anual"})).await;
    assert_eq!(wait_for(&mut host, "chat").await["name"], "Cliente Potencial");

    // Transfer the customer to Bruno's room: they join directly with the token.
    send_ws(&mut host, json!({"type": "move", "id": guest_id, "code": bruno_code})).await;
    let moved = wait_for(&mut guest, "moved").await;
    assert_eq!(moved["code"], bruno_code.as_str());
    wait_for(&mut host, "peer_left").await;

    let mut bruno_ws = ws_connect(app.addr, &format!("/api/meet/ws/{bruno_code}"), Some(&bruno_cookie)).await;
    wait_for(&mut bruno_ws, "welcome").await;
    let token = moved["token"].as_str().unwrap();
    let mut guest2 = ws_connect(app.addr, &format!("/api/meet/ws/{bruno_code}?name=Cliente%20Potencial&transfer={token}"), None).await;
    assert_eq!(wait_for(&mut guest2, "welcome").await["state"], "joined", "joins without waiting");
    // The token can't be reused.
    let mut reuse = ws_connect(app.addr, &format!("/api/meet/ws/{bruno_code}?name=Otro&transfer={token}"), None).await;
    assert_eq!(wait_for(&mut reuse, "welcome").await["state"], "waiting");

    // A guest can't use host actions.
    send_ws(&mut guest2, json!({"type": "kick", "id": "x"})).await;
    assert_eq!(wait_for(&mut guest2, "error").await["message"], "Only a host can do that");
}

async fn send_json(c: &reqwest::Client, method: reqwest::Method, url: String, body: Value) -> (u16, Value) {
    let r = c.request(method, &url).json(&body).send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
}

#[tokio::test]
async fn setup_admin_aliases_and_inbound() {
    use reqwest::Method;
    let app = start_with(false).await;
    let b = &app.base;
    let admin = reqwest::Client::builder().cookie_store(true).build().unwrap();

    // Setup: only while there are no users.
    assert_eq!(get(&admin, format!("{b}/setup")).await["needed"], true);
    let (st, e) = post(
        &admin,
        format!("{b}/setup"),
        json!({"domain": "empresa.test", "name": "Ada", "email": "ada@otra.test", "password": "clave-segura-9"}),
    )
    .await;
    assert_eq!(st, 400, "{e}");
    let (st, e) = post(
        &admin,
        format!("{b}/setup"),
        json!({"domain": "Empresa.test", "name": "Ada", "email": "ada@empresa.test", "password": "clave-segura-9"}),
    )
    .await;
    assert_eq!(st, 200, "{e}");
    assert_eq!(get(&admin, format!("{b}/auth/me")).await["user"]["is_admin"], true);
    assert_eq!(get(&admin, format!("{b}/setup")).await["needed"], false);
    assert_eq!(
        post(
            &reqwest::Client::new(),
            format!("{b}/setup"),
            json!({"domain": "x.test", "name": "X", "email": "x@x.test", "password": "clave-segura-9"})
        )
        .await
        .0,
        409
    );

    // Users.
    let (st, e) =
        post(&admin, format!("{b}/admin/users"), json!({"email": "bruno@empresa.test", "name": "Bruno", "password": "clave-bruno-1"}))
            .await;
    assert_eq!(st, 200, "{e}");
    let bruno_id = e["user"]["id"].as_str().unwrap().to_string();
    assert_eq!(e["user"]["is_admin"], false);
    assert_eq!(
        post(&admin, format!("{b}/admin/users"), json!({"email": "x@desconocido.test", "name": "X", "password": "clave-segura-1"})).await.0,
        400
    );
    assert_eq!(
        post(&admin, format!("{b}/admin/users"), json!({"email": "bruno@empresa.test", "name": "B", "password": "clave-segura-1"})).await.0,
        409
    );
    let (bruno, _) = app.login("bruno@empresa.test", "clave-bruno-1").await;
    assert_eq!(bruno.get(format!("{b}/admin/users")).send().await.unwrap().status(), 403);

    // Aliases (list) and catch-all.
    let (st, e) = post(
        &admin,
        format!("{b}/admin/aliases"),
        json!({"address": "ventas@empresa.test", "targets": ["ada@empresa.test", "bruno@empresa.test"]}),
    )
    .await;
    assert_eq!(st, 200, "{e}");
    assert_eq!(e["alias"]["targets"], json!(["ada@empresa.test", "bruno@empresa.test"]));
    assert_eq!(
        post(&admin, format!("{b}/admin/aliases"), json!({"address": "bruno@empresa.test", "targets": ["ada@empresa.test"]})).await.0,
        409
    );
    assert_eq!(
        post(&admin, format!("{b}/admin/aliases"), json!({"address": "x@empresa.test", "targets": ["nadie@empresa.test"]})).await.0,
        400
    );
    let domains = get(&admin, format!("{b}/admin/domains")).await;
    let dom_id = domains["domains"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(domains["domains"][0]["users"], 2);
    let (st, e) = send_json(&admin, Method::PATCH, format!("{b}/admin/domains/{dom_id}"), json!({"catch_all": "bruno@empresa.test"})).await;
    assert_eq!(st, 200, "{e}");
    assert_eq!(e["domain"]["catch_all"], "bruno@empresa.test");

    // HTTP inbound (Cloudflare): secret required; aliases, catch-all and rejections.
    let cfg = get(&admin, format!("{b}/admin/settings")).await;
    let secret = cfg["inbound_secret"].as_str().unwrap().to_string();
    assert_eq!(cfg["relay_source"], "none");
    let raw = "From: Cliente <cliente@fuera.test>\r\nTo: ventas@empresa.test\r\nSubject: Quiero una demo\r\nMessage-ID: <demo-1@fuera.test>\r\n\r\nHola, me interesa.\r\n";
    let anon = reqwest::Client::new();
    let r = anon.post(format!("{b}/inbound")).header("x-envelope-to", "ventas@empresa.test").body(raw).send().await.unwrap();
    assert_eq!(r.status(), 401);
    let r = anon.post(format!("{b}/inbound")).bearer_auth(&secret).header("x-envelope-to", "x@otro.test").body(raw).send().await.unwrap();
    assert_eq!(r.status(), 404);
    let r = anon
        .post(format!("{b}/inbound"))
        .bearer_auth(&secret)
        .header("x-envelope-from", "cliente@fuera.test")
        .header("x-envelope-to", "ventas@empresa.test, perdido@empresa.test, x@otro.test")
        .header("x-remote-ip", "203.0.113.9")
        .body(raw)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 202);
    assert_eq!(r.json::<Value>().await.unwrap()["rejected"], json!(["x@otro.test"]));
    app.drain().await;
    for c in [&admin, &bruno] {
        let inbox = get(c, format!("{b}/mail/threads?folder=inbox")).await;
        let threads = inbox["threads"].as_array().unwrap();
        assert_eq!(threads.len(), 1, "a single copy even when it arrives via alias and catch-all: {inbox}");
        assert_eq!(threads[0]["subject"], "Quiero una demo");
    }

    // Sending: the password is never returned and is kept if not sent.
    let relay = json!({"host": "email-smtp.eu-west-1.amazonaws.com", "port": 465, "username": "AKIAEXAMPLE", "password": "secreto-ses", "security": "tls"});
    let (st, e) =
        send_json(&admin, Method::PUT, format!("{b}/admin/settings"), json!({"relay": relay, "inbound_mode": "cloudflare"})).await;
    assert_eq!(st, 200, "{e}");
    assert_eq!(e["relay"]["has_password"], true);
    assert!(!e.to_string().contains("secreto-ses"));
    assert_eq!(e["inbound_mode"], "cloudflare");
    let (st, _) = send_json(
        &admin,
        Method::PUT,
        format!("{b}/admin/settings"),
        json!({"relay": {"host": "email-smtp.eu-west-1.amazonaws.com", "port": 587, "username": "AKIAEXAMPLE", "security": "starttls"}}),
    )
    .await;
    assert_eq!(st, 200);
    let kept = rustmail::settings::relay(&app.db).await.unwrap().unwrap();
    assert_eq!((kept.port, kept.password.as_str()), (587, "secreto-ses"));
    assert_eq!(send_json(&admin, Method::PUT, format!("{b}/admin/settings"), json!({"ice_servers": [{"nope": 1}]})).await.0, 400);
    let (st, e) = send_json(&admin, Method::PUT, format!("{b}/admin/settings"), json!({"relay": null})).await;
    assert_eq!((st, e["relay_source"].as_str()), (200, Some("none")));
    assert_eq!(get(&admin, format!("{b}/admin/overview")).await["counts"]["aliases"], 1);

    // Disabling Bruno cuts off his session; you can't disable or delete yourself.
    let me = get(&admin, format!("{b}/auth/me")).await["user"]["id"].as_str().unwrap().to_string();
    assert_eq!(send_json(&admin, Method::PATCH, format!("{b}/admin/users/{me}"), json!({"disabled": true})).await.0, 400);
    assert_eq!(send_json(&admin, Method::DELETE, format!("{b}/admin/users/{me}"), json!({})).await.0, 400);
    let (st, _) = send_json(&admin, Method::PATCH, format!("{b}/admin/users/{bruno_id}"), json!({"disabled": true})).await;
    assert_eq!(st, 200);
    assert_eq!(bruno.get(format!("{b}/auth/me")).send().await.unwrap().status(), 401);
    assert_eq!(post(&anon, format!("{b}/auth/login"), json!({"email": "bruno@empresa.test", "password": "clave-bruno-1"})).await.0, 401);

    // My account: changing the password requires the current one.
    assert_eq!(
        post(&admin, format!("{b}/account/password"), json!({"current_password": "mala", "new_password": "nueva-clave-1"})).await.0,
        400
    );
    assert_eq!(
        post(&admin, format!("{b}/account/password"), json!({"current_password": "clave-segura-9", "new_password": "nueva-clave-1"}))
            .await
            .0,
        200
    );
    assert_eq!(get(&admin, format!("{b}/auth/me")).await["user"]["email"], "ada@empresa.test", "the current session is still alive");

    // A domain with accounts isn't deleted; deleting Bruno empties its catch-all.
    assert_eq!(send_json(&admin, Method::DELETE, format!("{b}/admin/domains/{dom_id}"), json!({})).await.0, 409);
    assert_eq!(send_json(&admin, Method::DELETE, format!("{b}/admin/users/{bruno_id}"), json!({})).await.0, 200);
    let d = get(&admin, format!("{b}/admin/domains")).await;
    assert_eq!(d["domains"][0]["catch_all"], Value::Null);
    assert_eq!(d["domains"][0]["users"], 1);
    let aliases = get(&admin, format!("{b}/admin/aliases")).await;
    assert_eq!(aliases["aliases"][0]["targets"], json!(["ada@empresa.test"]));
    assert_eq!(get(&admin, format!("{b}/admin/queue")).await["dead"], 0);
}

async fn new_key(c: &reqwest::Client, b: &str, scope: &str) -> String {
    let (st, v) = post(c, format!("{b}/account/api-keys"), json!({"name": format!("clave {scope}"), "scope": scope})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["key"]["scope"], scope);
    v["token"].as_str().unwrap().to_string()
}

async fn mcp(app: &App, token: &str, body: Value) -> (u16, Value) {
    let r = reqwest::Client::new().post(format!("http://{}/mcp", app.addr)).bearer_auth(token).json(&body).send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
}

#[tokio::test]
async fn api_keys_scopes_and_mcp() {
    let app = start().await;
    let b = &app.base;
    let (ana, _) = app.login("ana@rustmail.test", "clave-segura-1").await; // first account: admin
    let (bruno, _) = app.login("bruno@rustmail.test", "clave-segura-2").await;
    let anon = reqwest::Client::new();

    // Scopes.
    let read = new_key(&bruno, b, "read").await;
    let write = new_key(&bruno, b, "write").await;
    assert_eq!(post(&bruno, format!("{b}/account/api-keys"), json!({"name": "x", "scope": "admin"})).await.0, 403);
    let admin = new_key(&ana, b, "admin").await;
    let me = anon.get(format!("{b}/auth/me")).bearer_auth(&read).send().await.unwrap();
    assert_eq!(me.status(), 200);
    assert_eq!(me.json::<Value>().await.unwrap()["user"]["email"], "bruno@rustmail.test");
    let r = anon
        .post(format!("{b}/mail/send"))
        .bearer_auth(&read)
        .json(&json!({"to": ["ana@rustmail.test"], "subject": "x", "text": "x"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    assert!(r.json::<Value>().await.unwrap()["error"].as_str().unwrap().contains("scope: read"));
    let r = anon.get(format!("{b}/account/api-keys")).bearer_auth(&admin).send().await.unwrap();
    assert_eq!(r.status(), 403, "keys don't manage keys");
    assert_eq!(anon.get(format!("{b}/admin/users")).bearer_auth(&write).send().await.unwrap().status(), 403, "bruno isn't an admin");
    assert_eq!(
        anon.post(format!("{b}/admin/domains")).bearer_auth(&admin).json(&json!({"name": "nueva.test"})).send().await.unwrap().status(),
        200
    );
    assert_eq!(anon.get(format!("{b}/auth/me")).bearer_auth("obk_inventada").send().await.unwrap().status(), 401);
    // A request with a key doesn't need to pass the Origin check (there's no cookie).
    assert_eq!(
        anon.get(format!("{b}/mail/counts")).bearer_auth(&read).header("origin", "https://otro.test").send().await.unwrap().status(),
        200
    );

    // MCP: no key 401; initialize; tools by scope and role.
    let r = anon.post(format!("http://{}/mcp", app.addr)).json(&json!({"jsonrpc": "2.0", "id": 1, "method": "ping"})).send().await.unwrap();
    assert_eq!(r.status(), 401);
    assert_eq!(anon.get(format!("http://{}/mcp", app.addr)).send().await.unwrap().status(), 405);
    let (st, v) = mcp(&app, &read, json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}})).await;
    assert_eq!(st, 200);
    assert_eq!(v["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(v["result"]["serverInfo"]["name"], "rustmail");
    assert_eq!(mcp(&app, &read, json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).await.0, 202);
    let names =
        |v: &Value| v["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let (_, v) = mcp(&app, &read, json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})).await;
    let read_tools = names(&v);
    assert!(
        read_tools.contains(&"search_mail".into())
            && !read_tools.contains(&"send_email".into())
            && !read_tools.contains(&"list_users".into())
    );
    let (_, v) = mcp(&app, &admin, json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list"})).await;
    assert!(names(&v).contains(&"create_user".into()));

    // Send with the write key; read it with Ana's over MCP.
    let call = |id: i64, name: &str, args: Value| json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": args}});
    let (_, v) = mcp(&app, &read, call(4, "send_email", json!({"to": ["ana@rustmail.test"], "subject": "x", "text": "x"}))).await;
    assert_eq!(v["result"]["isError"], true);
    let (_, v) = mcp(
        &app,
        &write,
        call(5, "send_email", json!({"to": ["ana@rustmail.test"], "subject": "Cotización MCP", "text": "Hola Ana, va la cotización."})),
    )
    .await;
    assert_eq!(v["result"]["isError"], false, "{v}");
    app.drain().await;
    let (_, v) = mcp(&app, &admin, call(6, "search_mail", json!({"q": "subject:cotización"}))).await;
    let threads = v["result"]["structuredContent"]["threads"].as_array().unwrap().clone();
    assert_eq!(threads.len(), 1, "{v}");
    let (_, v) = mcp(&app, &admin, call(7, "get_thread", json!({"id": threads[0]["id"]}))).await;
    assert_eq!(v["result"]["structuredContent"]["messages"][0]["text_body"].as_str().unwrap().trim(), "Hola Ana, va la cotización.");
    let (_, v) = mcp(
        &app,
        &write,
        call(8, "create_event", json!({"title": "Demo con cliente", "start": "2026-12-11T15:00:00Z", "with_meet": true})),
    )
    .await;
    assert_eq!(v["result"]["isError"], false, "{v}");
    let (_, v) = mcp(&app, &write, call(9, "list_events", json!({"from": "2026-12-11", "to": "2026-12-12"}))).await;
    assert_eq!(v["result"]["structuredContent"]["events"].as_array().unwrap().len(), 1, "{v}");
    let (_, v) = mcp(&app, &admin, call(10, "check_domain_dns", json!({"domain": "no-existe.test"}))).await;
    assert_eq!(v["result"]["isError"], true);
    let (_, v) = mcp(&app, &read, json!({"jsonrpc": "2.0", "id": 11, "method": "nada"})).await;
    assert_eq!(v["error"]["code"], -32601);
    let (_, v) =
        mcp(&app, &read, json!([{"jsonrpc": "2.0", "id": 12, "method": "ping"}, {"jsonrpc": "2.0", "method": "notifications/x"}])).await;
    assert_eq!(v.as_array().unwrap().len(), 1);

    // Revoking cuts the key off instantly.
    let keys = get(&bruno, format!("{b}/account/api-keys")).await;
    let id = keys["keys"].as_array().unwrap().iter().find(|k| k["scope"] == "write").unwrap()["id"].as_str().unwrap().to_string();
    assert!(keys.to_string().contains("obk_") && !keys.to_string().contains(&write), "only the prefix, never the token");
    assert_eq!(bruno.delete(format!("{b}/account/api-keys/{id}")).send().await.unwrap().status(), 200);
    assert_eq!(anon.get(format!("{b}/auth/me")).bearer_auth(&write).send().await.unwrap().status(), 401);

    // Public OpenAPI.
    let r = anon.get(format!("{b}/openapi.json")).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert!(r.json::<Value>().await.unwrap()["openapi"].as_str().unwrap().starts_with("3.1"));
}
