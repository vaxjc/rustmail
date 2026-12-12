//! Meet and AI: per-room roles and co-hosts, bans, stored chat, renaming breakout rooms, resuming a
//! call after a server restart, recordings saved to Drive, Web Push (RFC 8291) and, for AI, map-reduce
//! of long texts, cache lifetime, users' time zones, classification retries and the assistant's lock.

use axum::{Router, body::Bytes, extract::State, http::HeaderMap, http::StatusCode, routing::post};
use futures_util::{SinkExt, StreamExt};
use reqwest::Method;
use rustmail::{
    api::{self, AppState, HttpConfig},
    auth::NoAuth,
    blob::{BlobStore, FsBlobStore},
    db::{self, Db},
    events::Events,
    ingest::{self, Ingestor},
    queue::Queue,
    smtp::{INBOUND_JOB, InboundJob, InboundRecipient},
    users, util,
};
use serde_json::{Value, json};
use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio_tungstenite::tungstenite::Message;

mod support;
use support::ai_mock::{AiMock, Reply};

struct App {
    base: String,
    addr: SocketAddr,
    db: Db,
    queue: Queue,
    ing: Ingestor,
    state: AppState,
    dir: tempfile::TempDir,
    _tdb: rustmail::db::testing::TestDb,
}

fn cfg(dir: &std::path::Path) -> HttpConfig {
    HttpConfig {
        base_url: "http://rustmail.test".into(),
        ice_servers: json!([]),
        secure_cookies: false,
        web_dir: dir.join("web"),
        hostname: "mx.rustmail.test".into(),
        smtp_addr: "127.0.0.1:2525".into(),
        max_message_bytes: 1024 * 1024,
        cloudflare_api: "http://127.0.0.1:9".into(),
    }
}

/// An HTTP server over `db` (a second one simulates a restarted process).
async fn serve(db: &Db, ing: &Ingestor, queue: &Queue, dir: &std::path::Path) -> (String, SocketAddr, AppState) {
    let state = AppState::new(db.clone(), ing.clone(), queue.clone(), ing.events.clone(), cfg(dir));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = api::router(state.clone()).into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}/api"), addr, state)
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
    let ing = Ingestor::new(db.clone(), blobs, Arc::new(NoAuth), Events::default());
    let queue = Queue::new(db.clone());
    let (base, addr, state) = serve(&db, &ing, &queue, dir.path()).await;
    App { base, addr, db, queue, ing, state, dir, _tdb: tdb }
}

impl App {
    async fn login(&self, email: &str, password: &str) -> (reqwest::Client, String) {
        let c = reqwest::Client::builder().cookie_store(true).build().unwrap();
        let r = c.post(format!("{}/auth/login", self.base)).json(&json!({"email": email, "password": password})).send().await.unwrap();
        assert_eq!(r.status(), 200, "login {email}");
        let cookie = r.headers().get("set-cookie").unwrap().to_str().unwrap().split(';').next().unwrap().to_string();
        (c, cookie)
    }

    async fn drain(&self) {
        while ingest::run_once(&self.queue, &self.ing).await.unwrap() {}
    }

    /// Delivers a message from outside to `to`'s mailbox and processes the queue.
    async fn receive(&self, to: &str, raw: &str) {
        let u = users::user_by_email(&self.db, to).await.unwrap().unwrap();
        let key = self.ing.blobs.put(raw.as_bytes()).await.unwrap();
        let job = InboundJob {
            blob_key: key,
            size: raw.len(),
            remote_ip: "192.0.2.10".into(),
            helo: "mail.example".into(),
            envelope_from: "marta@cliente.example".into(),
            recipients: vec![InboundRecipient { address: to.into(), mailbox_id: u.mailbox_id }],
            received_at: util::now(),
            trusted: false,
        };
        self.queue.enqueue(INBOUND_JOB, &job).await.unwrap();
        self.drain().await;
    }

    async fn count(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_string())).fetch_one(&self.db).await.unwrap()
    }

    /// Waits until the meetings writer has stored what `sql` counts (it writes in the background).
    async fn wait_count(&self, sql: &str, n: i64) {
        for _ in 0..100 {
            if self.count(sql).await == n {
                return;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        panic!("timeout: {sql} != {n} (it's {})", self.count(sql).await);
    }
}

async fn call(c: &reqwest::Client, method: Method, url: String, body: Option<Value>) -> (u16, Value) {
    let mut r = c.request(method, &url);
    if let Some(b) = body {
        r = r.json(&b);
    }
    let r = r.send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
}

fn mail(id: &str, subject: &str, extra: &str, body: &str) -> String {
    format!(
        "From: Marta Ruiz <marta@cliente.example>\r\nTo: ana@rustmail.test\r\nSubject: {subject}\r\nMessage-ID: <{id}@cliente.example>\r\nDate: Tue, 08 Dec 2026 09:00:00 +0000\r\n{extra}MIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n"
    )
}

// ---------- WebSocket ----------

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn try_ws(addr: SocketAddr, path: &str, cookie: Option<&str>) -> Result<Ws, u16> {
    use tokio_tungstenite::tungstenite::{Error, client::IntoClientRequest};
    let mut req = format!("ws://{addr}{path}").into_client_request().unwrap();
    if let Some(c) = cookie {
        req.headers_mut().insert("cookie", c.parse().unwrap());
    }
    match tokio_tungstenite::connect_async(req).await {
        Ok((ws, _)) => Ok(ws),
        Err(Error::Http(r)) => Err(r.status().as_u16()),
        Err(e) => panic!("{e}"),
    }
}

async fn ws(addr: SocketAddr, path: &str, cookie: Option<&str>) -> Ws {
    try_ws(addr, path, cookie).await.unwrap_or_else(|s| panic!("{path}: {s}"))
}

async fn wait_for(ws: &mut Ws, ty: &str) -> Value {
    wait_where(ws, ty, |_| true).await
}

async fn wait_where(ws: &mut Ws, ty: &str, f: impl Fn(&Value) -> bool) -> Value {
    loop {
        let msg = tokio::time::timeout(Duration::from_secs(3), ws.next()).await.unwrap_or_else(|_| panic!("timeout waiting for {ty}"));
        match msg {
            Some(Ok(Message::Text(t))) => {
                let v: Value = serde_json::from_str(t.as_str()).unwrap();
                if v["type"] == ty && f(&v) {
                    return v;
                }
            }
            Some(Ok(_)) => {}
            other => panic!("socket closed waiting for {ty}: {other:?}"),
        }
    }
}

async fn send(ws: &mut Ws, v: Value) {
    ws.send(Message::Text(v.to_string().into())).await.unwrap();
}

/// Whether the socket is closed by the server (after being removed, for example).
async fn closed(ws: &mut Ws) -> bool {
    loop {
        match tokio::time::timeout(Duration::from_secs(3), ws.next()).await {
            Ok(Some(Ok(Message::Close(_)))) | Ok(None) | Ok(Some(Err(_))) => return true,
            Ok(Some(Ok(_))) => {}
            Err(_) => return false,
        }
    }
}

async fn new_room(c: &reqwest::Client, base: &str, name: &str) -> String {
    let (st, v) = call(c, Method::POST, format!("{base}/meet/rooms"), Some(json!({"name": name}))).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["room"]["members_are_hosts"], false, "new rooms: only the owner and co-hosts host");
    v["room"]["code"].as_str().unwrap().to_string()
}

const GUEST_TOKEN: &str = "guest-browser-token-0001";

#[tokio::test]
async fn roles_bans_chat_and_breakout_names() {
    let app = start().await;
    let b = app.base.clone();
    let (ana, ana_cookie) = app.login("ana@rustmail.test", "clave-segura-1").await;
    let (bruno, bruno_cookie) = app.login("bruno@rustmail.test", "clave-segura-2").await;
    let code = new_room(&ana, &b, "Ventas").await;

    let mut a = ws(app.addr, &format!("/api/meet/ws/{code}"), Some(&ana_cookie)).await;
    let w = wait_for(&mut a, "welcome").await;
    assert_eq!((w["role"].as_str(), w["owner"].as_bool()), (Some("host"), Some(true)));
    // A member of the organization joins directly, but as a participant.
    let mut br = ws(app.addr, &format!("/api/meet/ws/{code}"), Some(&bruno_cookie)).await;
    let w = wait_for(&mut br, "welcome").await;
    assert_eq!((w["role"].as_str(), w["state"].as_str()), (Some("member"), Some("joined")));
    let (_, v) = call(&bruno, Method::GET, format!("{b}/meet/rooms/{code}"), None).await;
    assert_eq!(v["room"]["my_role"], "member");
    // A guest waits; a member can't let them in.
    let mut g = ws(app.addr, &format!("/api/meet/ws/{code}?name=Cliente&guest={GUEST_TOKEN}"), None).await;
    let gw = wait_for(&mut g, "welcome").await;
    assert_eq!(gw["state"], "waiting");
    let gid = gw["self_id"].as_str().unwrap().to_string();
    send(&mut br, json!({"type": "admit", "id": gid})).await;
    assert_eq!(wait_for(&mut br, "error").await["message"], "Only a host can do that");

    // Only the owner chooses co-hosts and changes the room.
    let (st, _) = call(&bruno, Method::PATCH, format!("{b}/meet/rooms/{code}"), Some(json!({"members_are_hosts": true}))).await;
    assert_eq!(st, 403);
    let (st, _) = call(&bruno, Method::GET, format!("{b}/meet/rooms/{code}/people"), None).await;
    assert_eq!(st, 403, "only hosts see co-hosts and bans");
    let (st, v) = call(&ana, Method::POST, format!("{b}/meet/rooms/{code}/cohosts"), Some(json!({"email": "BRUNO@rustmail.test"}))).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(wait_for(&mut br, "role").await["role"], "host", "promoted in the call right away");
    assert_eq!(wait_for(&mut br, "lobby").await["waiting"][0]["name"], "Cliente");
    send(&mut br, json!({"type": "admit", "id": gid})).await;
    wait_for(&mut g, "admitted").await;

    // Chat of the main room is stored; guests only get this call's.
    send(&mut g, json!({"type": "chat", "text": "Hola, ¿se me oye?"})).await;
    wait_for(&mut a, "chat").await;
    app.wait_count(&format!("SELECT COUNT(*) FROM meet_chat WHERE room_code = '{code}'"), 1).await;
    sqlx::query("INSERT INTO meet_chat (room_code, call_id, kind, sender_name, text, created_at) VALUES ($1, 'call_anterior', 'chat', 'Ana', 'De la llamada de ayer', 1)")
        .bind(&code)
        .execute(&app.db)
        .await
        .unwrap();
    send(&mut g, json!({"type": "chat_history"})).await;
    let h = wait_for(&mut g, "chat_history").await;
    let texts: Vec<&str> = h["messages"].as_array().unwrap().iter().map(|m| m["text"].as_str().unwrap()).collect();
    assert_eq!(texts, ["Hola, ¿se me oye?"]);
    send(&mut a, json!({"type": "chat_history"})).await;
    assert_eq!(wait_for(&mut a, "chat_history").await["messages"].as_array().unwrap().len(), 2, "members also see earlier calls");
    let (_, v) = call(&bruno, Method::GET, format!("{b}/meet/rooms/{code}/chat"), None).await;
    assert_eq!(v["messages"][0]["name"], "Cliente");
    assert_eq!(reqwest::get(format!("{b}/meet/rooms/{code}/chat")).await.unwrap().status(), 401, "not for guests");

    // Breakout rooms can be renamed; whoever is inside sees the new name.
    send(&mut br, json!({"type": "create_breakout", "name": "Sala 1", "take": gid})).await;
    let space = wait_for(&mut g, "space").await;
    assert_eq!(space["name"], "Sala 1");
    let bid = space["breakout"].as_str().unwrap().to_string();
    send(&mut a, json!({"type": "rename_breakout", "id": bid, "name": "Negociación"})).await;
    assert_eq!(wait_for(&mut g, "space").await["name"], "Negociación");
    app.wait_count(&format!("SELECT COUNT(*) FROM meet_live WHERE room_code = '{code}' AND breakouts LIKE '%Negociación%'"), 1).await;
    // A guest's chat in a breakout room isn't stored.
    send(&mut g, json!({"type": "chat", "text": "privado"})).await;
    wait_for(&mut br, "chat").await;
    send(&mut a, json!({"type": "close_all_breakouts"})).await;
    wait_for(&mut g, "space").await;

    // Removing and banning: the guest can't come back with the same browser, nor with the same
    // name from the same address.
    send(&mut a, json!({"type": "kick", "id": gid, "ban": true})).await;
    assert_eq!(wait_for(&mut g, "kicked").await["banned"], true);
    assert!(closed(&mut g).await);
    assert_eq!(try_ws(app.addr, &format!("/api/meet/ws/{code}?name=Otro&guest={GUEST_TOKEN}"), None).await.err(), Some(403));
    assert_eq!(try_ws(app.addr, &format!("/api/meet/ws/{code}?name=cliente"), None).await.err(), Some(403));
    let mut other = ws(app.addr, &format!("/api/meet/ws/{code}?name=Marta&guest=another-browser-token-02"), None).await;
    assert_eq!(wait_for(&mut other, "welcome").await["state"], "waiting", "someone else can still ask");
    // Nobody bans the owner.
    let aid = wait_where(&mut br, "participants", |v| v["participants"].as_array().is_some_and(|l| l.iter().any(|p| p["owner"] == true)))
        .await["participants"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["owner"] == true)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    send(&mut br, json!({"type": "kick", "id": aid, "ban": true})).await;
    assert_eq!(wait_for(&mut br, "error").await["message"], "You can't remove the room's owner");
    let (_, v) = call(&bruno, Method::GET, format!("{b}/meet/rooms/{code}/people"), None).await;
    assert_eq!(v["cohosts"][0]["email"], "bruno@rustmail.test");
    let bans = v["bans"].as_array().unwrap();
    assert_eq!((bans.len(), bans[0]["name"].as_str(), bans[0]["guest"].as_bool()), (1, Some("Cliente"), Some(true)));
    let ban_id = bans[0]["id"].as_str().unwrap();
    assert_eq!(call(&bruno, Method::DELETE, format!("{b}/meet/rooms/{code}/bans/{ban_id}"), None).await.0, 200);
    let mut g2 = ws(app.addr, &format!("/api/meet/ws/{code}?name=Cliente&guest={GUEST_TOKEN}"), None).await;
    assert_eq!(wait_for(&mut g2, "welcome").await["state"], "waiting", "back after lifting the ban");

    // The owner takes the co-host role away; a room where every member hosts gives it back.
    assert_eq!(
        call(
            &ana,
            Method::DELETE,
            format!("{b}/meet/rooms/{code}/cohosts/{}", users::user_by_email(&app.db, "bruno@rustmail.test").await.unwrap().unwrap().id),
            None
        )
        .await
        .0,
        200
    );
    assert_eq!(wait_for(&mut br, "role").await["role"], "member");
    let (st, v) =
        call(&ana, Method::PATCH, format!("{b}/meet/rooms/{code}"), Some(json!({"members_are_hosts": true, "chat_retention_days": 0})))
            .await;
    assert_eq!((st, &v["room"]["members_are_hosts"]), (200, &json!(true)), "{v}");
    assert_eq!(wait_for(&mut br, "role").await["role"], "host");
    assert_eq!(app.count(&format!("SELECT COUNT(*) FROM meet_chat WHERE room_code = '{code}'")).await, 0, "retention 0 deletes the chat");
    let (st, _) = call(&ana, Method::PATCH, format!("{b}/meet/rooms/{code}"), Some(json!({"chat_retention_days": -1}))).await;
    assert_eq!(st, 400);
}

#[tokio::test]
async fn calls_resume_after_a_restart() {
    let app = start().await;
    let b = app.base.clone();
    let (ana, ana_cookie) = app.login("ana@rustmail.test", "clave-segura-1").await;
    let code = new_room(&ana, &b, "Soporte").await;

    let mut a = ws(app.addr, &format!("/api/meet/ws/{code}"), Some(&ana_cookie)).await;
    let aw = wait_for(&mut a, "welcome").await;
    let ana_token = aw["resume_token"].as_str().unwrap().to_string();
    let mut g = ws(app.addr, &format!("/api/meet/ws/{code}?name=Cliente&guest={GUEST_TOKEN}"), None).await;
    let gw = wait_for(&mut g, "welcome").await;
    let (gid, gtoken) = (gw["self_id"].as_str().unwrap().to_string(), gw["resume_token"].as_str().unwrap().to_string());
    send(&mut a, json!({"type": "admit", "id": gid})).await;
    wait_for(&mut g, "admitted").await;
    send(&mut a, json!({"type": "create_breakout", "name": "Privada", "take": gid})).await;
    assert_eq!(wait_for(&mut g, "space").await["name"], "Privada");
    app.wait_count(&format!("SELECT COUNT(*) FROM meet_seats WHERE room_code = '{code}' AND state = 'joined' AND space IS NOT NULL"), 2)
        .await;

    // A dropped connection comes back with its token, keeping its place, without the waiting room.
    drop(g);
    app.wait_count(&format!("SELECT COUNT(*) FROM meet_seats WHERE room_code = '{code}' AND expires_at IS NOT NULL"), 1).await;
    let mut g = ws(app.addr, &format!("/api/meet/ws/{code}?resume={gtoken}&guest={GUEST_TOKEN}"), None).await;
    let w = wait_for(&mut g, "welcome").await;
    assert_eq!((w["self_id"].as_str(), w["state"].as_str(), w["resumed"].as_bool()), (Some(gid.as_str()), Some("joined"), Some(true)));
    assert_eq!(wait_for(&mut g, "space").await["name"], "Privada");
    // Someone else's token for another room doesn't resume anything.
    let other = new_room(&ana, &b, "Otra").await;
    let mut x = ws(app.addr, &format!("/api/meet/ws/{other}?resume={gtoken}&name=Intruso"), None).await;
    let xw = wait_for(&mut x, "welcome").await;
    assert_eq!((xw["resumed"].as_bool(), xw["state"].as_str()), (Some(false), Some("waiting")), "a new seat, through the waiting room");
    drop(x);

    // The server stops: the call isn't ended.
    app.state.meet.set_closing();
    drop(a);
    drop(g);
    app.wait_count(&format!("SELECT COUNT(*) FROM meet_seats WHERE room_code = '{code}' AND expires_at IS NOT NULL"), 2).await;
    assert_eq!(app.count(&format!("SELECT COUNT(*) FROM meet_live WHERE room_code = '{code}'")).await, 1);

    // A new process over the same database: both come back to the same call and breakout room.
    rustmail::meet::after_restart(&app.db).await.unwrap();
    let (_, addr2, _) = serve(&app.db, &app.ing, &app.queue, app.dir.path()).await;
    let mut g = ws(addr2, &format!("/api/meet/ws/{code}?resume={gtoken}&guest={GUEST_TOKEN}"), None).await;
    let w = wait_for(&mut g, "welcome").await;
    assert_eq!((w["self_id"].as_str(), w["state"].as_str()), (Some(gid.as_str()), Some("joined")));
    assert_eq!(wait_for(&mut g, "space").await["name"], "Privada");
    let mut a = ws(addr2, &format!("/api/meet/ws/{code}?resume={ana_token}"), Some(&ana_cookie)).await;
    let w = wait_for(&mut a, "welcome").await;
    assert_eq!((w["resumed"].as_bool(), w["role"].as_str()), (Some(true), Some("host")));
    let map = wait_for(&mut a, "breakouts").await;
    assert_eq!(map["breakouts"][0]["name"], "Privada");
    assert_eq!(map["roster"].as_array().unwrap().len(), 2);
    // A guest can't use the host's token.
    let mut y = ws(addr2, &format!("/api/meet/ws/{code}?resume={ana_token}&name=Falsa"), None).await;
    assert_eq!(wait_for(&mut y, "welcome").await["resumed"], false);

    // Leaving on purpose frees the seat.
    send(&mut g, json!({"type": "leave"})).await;
    drop(g);
    app.wait_count(&format!("SELECT COUNT(*) FROM meet_seats WHERE token_hash = '{}'", rustmail::meet::token_hash(&gtoken)), 0).await;
}

#[tokio::test]
async fn recordings_ask_consent_and_end_in_drive() {
    let app = start().await;
    let b = app.base.clone();
    let (ana, ana_cookie) = app.login("ana@rustmail.test", "clave-segura-1").await;
    let (bruno, bruno_cookie) = app.login("bruno@rustmail.test", "clave-segura-2").await;
    let code = new_room(&ana, &b, "Demo Cliente").await;
    let mut a = ws(app.addr, &format!("/api/meet/ws/{code}"), Some(&ana_cookie)).await;
    let aid = wait_for(&mut a, "welcome").await["self_id"].as_str().unwrap().to_string();
    let mut br = ws(app.addr, &format!("/api/meet/ws/{code}"), Some(&bruno_cookie)).await;
    let bid = wait_for(&mut br, "welcome").await["self_id"].as_str().unwrap().to_string();

    // Only a host records.
    send(&mut br, json!({"type": "start_recording"})).await;
    assert_eq!(wait_for(&mut br, "error").await["message"], "Only a host can do that");
    send(&mut a, json!({"type": "start_recording"})).await;
    let r = wait_where(&mut br, "recording", |v| v["active"] == true).await;
    assert_eq!((r["by"].as_str(), r["by_id"].as_str()), (Some("Ana Ventas"), Some(aid.as_str())));
    let rec = r["id"].as_str().unwrap().to_string();
    // Bruno declines to appear: everyone (and the recorder's browser) sees it.
    send(&mut br, json!({"type": "recording_consent", "allow": false})).await;
    let p = wait_where(&mut a, "participants", |v| v["participants"].as_array().unwrap().iter().any(|p| p["in_recording"] == false)).await;
    let me = p["participants"].as_array().unwrap().iter().find(|p| p["id"] == aid).unwrap().clone();
    assert_eq!(me["in_recording"], true);
    assert!(p["participants"].as_array().unwrap().iter().any(|p| p["id"] == bid));

    // Chunks from the host's browser; nobody else can add to it.
    let chunk = |c: &reqwest::Client, seq: i64, data: &'static [u8]| {
        c.post(format!("{b}/meet/recordings/{rec}/chunks?seq={seq}")).body(data).send()
    };
    assert_eq!(chunk(&ana, 0, b"WEBM-A").await.unwrap().status(), 200);
    assert_eq!(chunk(&ana, 1, b"-B").await.unwrap().status(), 200);
    assert_eq!(chunk(&ana, 1, b"-B").await.unwrap().status(), 200, "a retried chunk is harmless");
    assert_eq!(chunk(&bruno, 2, b"X").await.unwrap().status(), 404);
    // The host stops it and the page finishes it: a WebM in their Drive.
    send(&mut a, json!({"type": "stop_recording"})).await;
    wait_where(&mut br, "recording", |v| v["active"] == false).await;
    let (st, v) = call(&ana, Method::POST, format!("{b}/meet/recordings/{rec}/finish"), None).await;
    assert_eq!((st, v["recording"]["status"].as_str()), (200, Some("saved")), "{v}");
    let item = v["recording"]["drive_item_id"].as_str().unwrap().to_string();
    let body = ana.get(format!("{b}/drive/items/{item}/content")).send().await.unwrap().bytes().await.unwrap();
    assert_eq!(&body[..], b"WEBM-A-B");
    let (_, d) = call(&ana, Method::GET, format!("{b}/drive/items/{item}"), None).await;
    assert!(d["item"]["name"].as_str().unwrap().starts_with("Recording – Demo Cliente"), "{d}");
    assert_eq!(chunk(&ana, 2, b"tarde").await.unwrap().status(), 409, "already ended");
    let (_, v) = call(&ana, Method::GET, format!("{b}/meet/recordings"), None).await;
    assert_eq!(v["recordings"][0]["status"], "saved");
    assert_eq!(app.count("SELECT COUNT(*) FROM meet_recording_parts").await, 0, "chunks deleted");

    // The host's browser disappears mid-recording: a job saves what arrived.
    send(&mut a, json!({"type": "start_recording"})).await;
    let rec2 = wait_where(&mut br, "recording", |v| v["active"] == true).await["id"].as_str().unwrap().to_string();
    assert_eq!(ana.post(format!("{b}/meet/recordings/{rec2}/chunks?seq=0")).body("solo-esto").send().await.unwrap().status(), 200);
    drop(a);
    wait_where(&mut br, "recording", |v| v["active"] == false).await;
    app.wait_count(
        &format!("SELECT COUNT(*) FROM jobs WHERE kind = 'meet_recording_finish' AND status = 'queued' AND payload LIKE '%{rec2}%'"),
        1,
    )
    .await;
    sqlx::query("UPDATE meet_recordings SET updated_at = updated_at - 1000").execute(&app.db).await.unwrap();
    sqlx::query("UPDATE jobs SET run_at = 0 WHERE status = 'queued'").execute(&app.db).await.unwrap();
    app.drain().await;
    let (_, v) = call(&ana, Method::GET, format!("{b}/meet/recordings"), None).await;
    let r2 = v["recordings"].as_array().unwrap().iter().find(|r| r["id"] == rec2).unwrap().clone();
    assert_eq!(r2["status"], "saved", "{r2}");

    // Discarding a recording deletes what was uploaded.
    let mut a = ws(app.addr, &format!("/api/meet/ws/{code}"), Some(&ana_cookie)).await;
    wait_for(&mut a, "welcome").await;
    send(&mut a, json!({"type": "start_recording"})).await;
    let rec3 = wait_where(&mut a, "recording", |v| v["active"] == true).await["id"].as_str().unwrap().to_string();
    assert_eq!(ana.post(format!("{b}/meet/recordings/{rec3}/chunks?seq=0")).body("x").send().await.unwrap().status(), 200);
    assert_eq!(call(&ana, Method::POST, format!("{b}/meet/recordings/{rec3}/discard"), None).await.0, 200);
    wait_where(&mut a, "recording", |v| v["active"] == false).await;
    assert_eq!(app.count("SELECT COUNT(*) FROM meet_recording_parts").await, 0);
}

// ---------- Web Push ----------

type Delivery = (String, HeaderMap, Vec<u8>);

#[derive(Clone, Default)]
struct PushService {
    got: Arc<Mutex<Vec<Delivery>>>,
}

async fn push_endpoint(
    State(s): State<PushService>,
    axum::extract::Path(id): axum::extract::Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> StatusCode {
    s.got.lock().unwrap().push((id.clone(), headers, body.to_vec()));
    if id == "gone" { StatusCode::GONE } else { StatusCode::CREATED }
}

fn hkdf(salt: &[u8], ikm: &[u8], info: &[u8], len: usize) -> Vec<u8> {
    let mut out = vec![0u8; len];
    hkdf::Hkdf::<sha2::Sha256>::new(Some(salt), ikm).expand(info, &mut out).unwrap();
    out
}

/// What the browser does (RFC 8291): decrypts an `aes128gcm` body with its key and secret.
fn decrypt(ua: &p256::SecretKey, auth: &[u8], body: &[u8]) -> Value {
    use aes_gcm::{Aes128Gcm, KeyInit, aead::Aead};
    use p256::elliptic_curve::sec1::ToSec1Point;
    let salt = &body[..16];
    let id_len = body[20] as usize;
    let as_public = &body[21..21 + id_len];
    let ua_public = ua.public_key().to_sec1_point(false).as_bytes().to_vec();
    let shared = ua.diffie_hellman(&p256::PublicKey::from_sec1_bytes(as_public).unwrap());
    let mut info = b"WebPush: info\0".to_vec();
    info.extend_from_slice(&ua_public);
    info.extend_from_slice(as_public);
    let ikm = hkdf(auth, shared.raw_secret_bytes().as_slice(), &info, 32);
    let cek = hkdf(salt, &ikm, b"Content-Encoding: aes128gcm\0", 16);
    let nonce: [u8; 12] = hkdf(salt, &ikm, b"Content-Encoding: nonce\0", 12).try_into().unwrap();
    let mut plain = Aes128Gcm::new_from_slice(&cek).unwrap().decrypt(&nonce.into(), &body[21 + id_len..]).unwrap();
    assert_eq!(plain.pop(), Some(2), "last-record delimiter");
    serde_json::from_slice(&plain).unwrap()
}

#[tokio::test]
async fn web_push_subscriptions_and_notifications() {
    // SAFETY: only this test in this binary reads the variable (accept the local push service).
    unsafe { std::env::set_var("RUSTMAIL_PUSH_ALLOW_PRIVATE", "1") };
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
    use p256::elliptic_curve::sec1::ToSec1Point;
    let app = start().await;
    let b = app.base.clone();
    let (ana, _) = app.login("ana@rustmail.test", "clave-segura-1").await;
    let svc = PushService::default();
    let router = Router::new().route("/push/{id}", post(push_endpoint)).with_state(svc.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let push_base = format!("http://{}/push", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

    let (_, k) = call(&ana, Method::GET, format!("{b}/push/key"), None).await;
    let server_key = B64.decode(k["public_key"].as_str().unwrap()).unwrap();
    assert_eq!((server_key.len(), server_key[0]), (65, 4), "uncompressed P-256 point");
    let (_, k2) = call(&ana, Method::GET, format!("{b}/push/key"), None).await;
    assert_eq!(k, k2, "the same keys every time");

    // The browser's keys.
    let ua = p256::SecretKey::from_slice(&[7u8; 32]).unwrap();
    let p256dh = B64.encode(ua.public_key().to_sec1_point(false).as_bytes());
    let auth = [9u8; 16];
    let sub = |endpoint: String, lang: &str| json!({"endpoint": endpoint, "keys": {"p256dh": p256dh, "auth": B64.encode(auth)}, "label": "Firefox · Linux", "lang": lang});
    let (st, v) = call(
        &ana,
        Method::POST,
        format!("{b}/push/subscriptions"),
        Some(json!({"endpoint": format!("{push_base}/x"), "keys": {"p256dh": "AAAA", "auth": "BBBB"}})),
    )
    .await;
    assert_eq!(st, 400, "{v}");
    let (st, v) = call(&ana, Method::POST, format!("{b}/push/subscriptions"), Some(sub(format!("{push_base}/ana-1"), "es-ES"))).await;
    assert_eq!(st, 200, "{v}");
    let (_, v) = call(&ana, Method::GET, format!("{b}/push/subscriptions"), None).await;
    assert_eq!((v["subscriptions"].as_array().unwrap().len(), v["subscriptions"][0]["lang"].as_str()), (1, Some("es")));
    assert!(v["subscriptions"][0].get("p256dh").is_none(), "keys aren't returned");

    // Test notification: encrypted for the browser and signed with VAPID.
    let (_, v) = call(&ana, Method::POST, format!("{b}/push/test"), None).await;
    assert_eq!(v["sent"], 1, "{v}");
    let (id, headers, body) = svc.got.lock().unwrap()[0].clone();
    assert_eq!(id, "ana-1");
    assert_eq!(headers["content-encoding"], "aes128gcm");
    let authz = headers["authorization"].to_str().unwrap();
    assert!(authz.starts_with("vapid t=") && authz.ends_with(&format!("k={}", k["public_key"].as_str().unwrap())), "{authz}");
    let msg = decrypt(&ua, &auth, &body);
    assert_eq!(msg["title"], "Notificaciones activadas", "in the device's language");

    // Someone waits in the lobby of Ana's room while she isn't in the call.
    let code = new_room(&ana, &b, "Ventas").await;
    let mut g = ws(app.addr, &format!("/api/meet/ws/{code}?name=Marta"), None).await;
    assert_eq!(wait_for(&mut g, "welcome").await["state"], "waiting");
    for _ in 0..100 {
        if svc.got.lock().unwrap().len() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    let body = svc.got.lock().unwrap()[1].2.clone();
    let msg = decrypt(&ua, &auth, &body);
    assert_eq!((msg["title"].as_str(), msg["body"].as_str()), (Some("Marta espera para entrar"), Some("Ventas")));
    assert_eq!(msg["url"], format!("/meet/{code}"));

    // A subscription the push service says is gone is deleted.
    call(&ana, Method::POST, format!("{b}/push/subscriptions"), Some(sub(format!("{push_base}/gone"), "en"))).await;
    let (_, v) = call(&ana, Method::POST, format!("{b}/push/test"), None).await;
    assert_eq!(v["sent"], 1);
    assert_eq!(app.count("SELECT COUNT(*) FROM push_subscriptions").await, 1);
    // Unsubscribing this browser by its URL.
    let (st, _) =
        call(&ana, Method::DELETE, format!("{b}/push/subscriptions/-"), Some(json!({"endpoint": format!("{push_base}/ana-1")}))).await;
    assert_eq!(st, 200);
    assert_eq!(app.count("SELECT COUNT(*) FROM push_subscriptions").await, 0);
}

// ---------- AI ----------

async fn enable_ai(app: &App, admin: &reqwest::Client, mock: &AiMock, triage: bool) {
    let (st, v) = call(
        admin,
        Method::PUT,
        format!("{}/admin/ai", app.base),
        Some(json!({
            "provider": {"kind": "anthropic", "base_url": mock.url, "api_key": "sk-ant-prueba-1234"},
            "enabled": true,
            "features": {"writing": true, "triage": triage, "digest": false, "assistant": true},
        })),
    )
    .await;
    assert_eq!(st, 200, "{v}");
}

fn summary_json() -> Value {
    json!({"overview": "Negociación larga del contrato.", "key_points": ["Precio"], "decisions": [], "open_questions": []})
}

#[tokio::test]
async fn long_texts_are_processed_in_parts() {
    let app = start().await;
    let b = app.base.clone();
    let (ana, _) = app.login("ana@rustmail.test", "clave-segura-1").await;
    let mock = AiMock::start().await;
    enable_ai(&app, &ana, &mock, false).await;
    mock.on(|body| {
        let p = body.to_string();
        if p.contains("Write brief notes") {
            Reply::text("Notas: Marta pide rebaja del precio.")
        } else if p.contains("Translate this part") {
            Reply::json(json!({"detected_language": "español", "same_language": false, "text": "Part translated."}))
        } else {
            Reply::json(summary_json())
        }
    });

    // A thread of three long messages (≈45,000 characters): notes per part, then the summary.
    let para = "La cláusula de precio se revisará cada trimestre según el índice acordado. ".repeat(200);
    let mut prev = String::new();
    for i in 1..=3 {
        let extra = if prev.is_empty() {
            String::new()
        } else {
            format!("In-Reply-To: <{prev}@cliente.example>\r\nReferences: <{prev}@cliente.example>\r\n")
        };
        let id = format!("largo{i}");
        app.receive("ana@rustmail.test", &mail(&id, if i == 1 { "Contrato" } else { "Re: Contrato" }, &extra, &para)).await;
        prev = id;
    }
    let (_, v) = call(&ana, Method::GET, format!("{b}/mail/threads?folder=inbox"), None).await;
    let tid = v["threads"][0]["id"].as_str().unwrap().to_string();
    mock.clear();
    let (st, v) = call(&ana, Method::POST, format!("{b}/ai/write/threads/{tid}/summary"), Some(json!({}))).await;
    assert_eq!(st, 200, "{v}");
    let parts = v["summary"]["parts"].as_u64().unwrap() as usize;
    assert!(parts >= 2, "{v}");
    let reqs = mock.requests();
    assert_eq!(reqs.len(), parts + 1, "one call per part plus the final one");
    let last = reqs.last().unwrap().2.to_string();
    assert!(last.contains("Notas: Marta pide rebaja") && !last.contains("cláusula de precio"), "the summary is written from the notes");
    assert_eq!(v["summary"]["overview"], "Negociación larga del contrato.");

    // A single message longer than the context: translated in parts, in order.
    app.receive("ana@rustmail.test", &mail("enorme", "Anexo", "", &"Texto del anexo técnico con muchos detalles. ".repeat(1000))).await;
    let mid: String = sqlx::query_scalar("SELECT id FROM messages WHERE subject = 'Anexo'").fetch_one(&app.db).await.unwrap();
    mock.clear();
    let (st, v) = call(&ana, Method::POST, format!("{b}/ai/write/messages/{mid}/translate"), Some(json!({"language": "inglés"}))).await;
    assert_eq!(st, 200, "{v}");
    let n = v["parts"].as_u64().unwrap() as usize;
    assert!(n >= 4, "{v}");
    assert_eq!(mock.requests().len(), n);
    assert_eq!(v["text"].as_str().unwrap().matches("Part translated.").count(), n);

    // Cache lifetime: reused while it's valid, regenerated once it expires, and swept.
    let (st, v) = call(&ana, Method::PUT, format!("{b}/admin/ai"), Some(json!({"cache_ttl_days": 5000}))).await;
    assert_eq!(st, 400, "{v}");
    let (st, v) = call(&ana, Method::PUT, format!("{b}/admin/ai"), Some(json!({"cache_ttl_days": 2}))).await;
    assert_eq!((st, &v["cache_ttl_days"]), (200, &json!(2)));
    mock.clear();
    let (_, v) = call(&ana, Method::POST, format!("{b}/ai/write/messages/{mid}/translate"), Some(json!({"language": "inglés"}))).await;
    assert_eq!((v["cached"].as_bool(), mock.requests().len()), (Some(true), 0));
    sqlx::query("UPDATE ai_write_cache SET created_at = created_at - 3 * 86400").execute(&app.db).await.unwrap();
    let (_, v) = call(&ana, Method::POST, format!("{b}/ai/write/messages/{mid}/translate"), Some(json!({"language": "inglés"}))).await;
    assert_eq!(v["cached"], false, "expired: generated again");
    sqlx::query("UPDATE ai_write_cache SET created_at = created_at - 3 * 86400").execute(&app.db).await.unwrap();
    assert!(rustmail::ai::purge_expired_cache(&app.db, util::now()).await.unwrap() >= 1);
    assert_eq!(app.count("SELECT COUNT(*) FROM ai_write_cache").await, 0);
}

#[tokio::test]
async fn time_zones_triage_retries_and_assistant_lock() {
    let app = start().await;
    let b = app.base.clone();
    let (ana, _) = app.login("ana@rustmail.test", "clave-segura-1").await;
    let mock = AiMock::start().await;
    enable_ai(&app, &ana, &mock, false).await;

    // Each user's time zone: validated, and used to resolve dates when the browser doesn't send it.
    let (st, _) = call(&ana, Method::PUT, format!("{b}/ai/settings"), Some(json!({"timezone": "Marte/Olimpo"}))).await;
    assert_eq!(st, 400);
    let (st, v) = call(&ana, Method::PUT, format!("{b}/ai/settings"), Some(json!({"timezone": "Asia/Kolkata"}))).await;
    assert_eq!((st, v["timezone"].as_str()), (200, Some("Asia/Kolkata")), "{v}");
    app.receive("ana@rustmail.test", &mail("cita", "Reunión", "", "¿Nos vemos mañana a las 10?")).await;
    let mid: String = sqlx::query_scalar("SELECT id FROM messages WHERE subject = 'Reunión'").fetch_one(&app.db).await.unwrap();
    mock.always(Reply::json(json!({"tasks": [], "meetings": [], "deadlines": []})));
    let (st, _) = call(&ana, Method::POST, format!("{b}/ai/write/messages/{mid}/actions"), Some(json!({}))).await;
    assert_eq!(st, 200);
    let prompt = mock.last_prompt();
    assert!(prompt.contains("+05:30") && prompt.contains("Asia/Kolkata"), "{prompt}");
    // The digest goes by the user's local day.
    assert!(rustmail::tz::local_date(1_796_945_400, Some("Asia/Kolkata")).to_string() == "2026-12-11");

    // Classification: a provider failure is retried through the queue, up to the limit.
    enable_ai(&app, &ana, &mock, true).await;
    let (st, _) = call(&ana, Method::PUT, format!("{b}/admin/ai"), Some(json!({"triage_max_attempts": 0}))).await;
    assert_eq!(st, 400);
    call(&ana, Method::PUT, format!("{b}/admin/ai"), Some(json!({"triage_max_attempts": 3}))).await;
    mock.always(Reply::Error(529, "saturado".into()));
    app.receive("ana@rustmail.test", &mail("t1", "Factura pendiente", "", "Por favor revisa la factura.")).await;
    let state = || async {
        sqlx::query_as::<_, (String, i32)>(
            "SELECT a.status, a.attempts FROM ai_triage a JOIN messages m ON m.id = a.message_id WHERE m.subject = 'Factura pendiente'",
        )
        .fetch_one(&app.db)
        .await
        .unwrap()
    };
    assert_eq!(state().await, ("deferred".into(), 1));
    let delayed = app
        .count(&format!("SELECT COUNT(*) FROM jobs WHERE kind = 'ai_triage' AND status = 'queued' AND run_at > {}", util::now() + 30))
        .await;
    assert_eq!(delayed, 1, "retried later, with backoff");
    let retry = || async {
        sqlx::query("UPDATE jobs SET run_at = 0 WHERE status = 'queued'").execute(&app.db).await.unwrap();
        app.drain().await;
    };
    retry().await;
    assert_eq!(state().await, ("deferred".into(), 2));
    retry().await;
    assert_eq!(state().await, ("error".into(), 3), "gives up at the limit");
    assert_eq!(app.count("SELECT COUNT(*) FROM jobs WHERE kind = 'ai_triage' AND status = 'queued'").await, 0);
    // A failure followed by a success ends classified.
    app.receive("ana@rustmail.test", &mail("t2", "Contrato firmado", "", "Te mando el contrato.")).await;
    mock.always(Reply::json(json!({"priority": "normal", "category": "trabajo", "summary": "Contrato", "needs_reply": false, "deadline": "", "labels": [], "rules": []})));
    retry().await;
    let st: String =
        sqlx::query_scalar("SELECT a.status FROM ai_triage a JOIN messages m ON m.id = a.message_id WHERE m.subject = 'Contrato firmado'")
            .fetch_one(&app.db)
            .await
            .unwrap();
    assert_eq!(st, "done");

    // The assistant: one response at a time per conversation, also across processes (advisory lock).
    let (st, v) = call(&ana, Method::POST, format!("{b}/ai/assistant/conversations"), Some(json!({}))).await;
    assert_eq!(st, 200, "{v}");
    let conv = v["conversation"]["id"].as_str().unwrap().to_string();
    let key = {
        use sha2::{Digest, Sha256};
        let h = Sha256::digest(conv.as_bytes());
        i32::from_be_bytes([h[0], h[1], h[2], h[3]]) & 0x7fff_ffff
    };
    let mut other = app.db.acquire().await.unwrap();
    let got: bool =
        sqlx::query_scalar("SELECT pg_try_advisory_lock($1, $2)").bind(0x524D_4153i32).bind(key).fetch_one(&mut *other).await.unwrap();
    assert!(got);
    let (st, v) = call(&ana, Method::POST, format!("{b}/ai/assistant/conversations/{conv}/messages"), Some(json!({"text": "Hola"}))).await;
    assert_eq!(st, 409, "{v}");
    let (st, _) = call(&ana, Method::DELETE, format!("{b}/ai/assistant/conversations/{conv}"), None).await;
    assert_eq!(st, 409, "can't delete it while it's replying");
    let _: bool =
        sqlx::query_scalar("SELECT pg_advisory_unlock($1, $2)").bind(0x524D_4153i32).bind(key).fetch_one(&mut *other).await.unwrap();
    mock.always(Reply::text("¡Hola!"));
    let r = ana.post(format!("{b}/ai/assistant/conversations/{conv}/messages")).json(&json!({"text": "Hola"})).send().await.unwrap();
    assert_eq!(r.status(), 200);
    let _ = r.text().await.unwrap();
    // The lock is released when the response ends.
    for _ in 0..100 {
        let busy: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_locks WHERE locktype = 'advisory' AND objid = $1::int::oid)")
            .bind(key)
            .fetch_one(&app.db)
            .await
            .unwrap();
        if !busy {
            break;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    assert_eq!(call(&ana, Method::DELETE, format!("{b}/ai/assistant/conversations/{conv}"), None).await.0, 200);
}
