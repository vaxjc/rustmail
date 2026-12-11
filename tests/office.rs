//! Capa común de los editores (Documentos, Hojas de cálculo, Presentaciones): WebSocket de colaboración
//! (permisos, sincronización entre dos clientes con yrs, lectores que no pueden cambiar nada), guardado y
//! compactación en versiones de Drive, restaurar (épocas), comentarios con permisos y herramientas MCP.

use futures_util::{SinkExt, StreamExt};
use rustmail::{
    api::{self, AppState, HttpConfig},
    apikeys::{self, Scope},
    auth::NoAuth,
    blob::{BlobStore, FsBlobStore},
    db::{self, Db},
    drive::Drive,
    events::Events,
    ingest::Ingestor,
    office::{self, docmd, sync},
    queue::Queue,
    users::{self, User},
};
use reqwest::Method;
use serde_json::{json, Value};
use std::{net::SocketAddr, sync::Arc, time::Duration};
use tokio_tungstenite::tungstenite::Message;
use yrs::{updates::decoder::Decode, updates::encoder::Encode, ReadTxn, StateVector, Transact, Update};

struct App {
    base: String,
    addr: SocketAddr,
    db: Db,
    ing: Ingestor,
    ana: User,
    _dir: tempfile::TempDir,
}

async fn start() -> App {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let dir = tempfile::tempdir().unwrap();
    let db = db::connect(&format!("sqlite://{}/t.db?mode=rwc", dir.path().display())).await.unwrap();
    let ana = users::create_user(&db, "ana@rustmail.test", "Ana Ventas", "clave-segura-1").await.unwrap();
    users::create_user(&db, "bruno@rustmail.test", "Bruno Soporte", "clave-segura-2").await.unwrap();
    users::create_user(&db, "carla@rustmail.test", "Carla Diseño", "clave-segura-3").await.unwrap();
    users::create_user(&db, "dani@rustmail.test", "Dani Fuera", "clave-segura-4").await.unwrap();
    let blobs: Arc<dyn BlobStore> = Arc::new(FsBlobStore::new(dir.path().join("blobs")));
    let events = Events::default();
    let ing = Ingestor::new(db.clone(), blobs, Arc::new(NoAuth), events.clone());
    let queue = Queue::new(db.clone());
    let state = AppState::new(
        db.clone(),
        ing.clone(),
        queue,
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
    App { base: format!("http://{addr}/api"), addr, db, ing, ana, _dir: dir }
}

/// Cliente HTTP con sesión y la cookie de sesión (para el WebSocket).
async fn login(app: &App, email: &str, password: &str) -> (reqwest::Client, String) {
    let c = reqwest::Client::builder().cookie_store(true).build().unwrap();
    let r = c.post(format!("{}/auth/login", app.base)).json(&json!({"email": email, "password": password})).send().await.unwrap();
    assert_eq!(r.status(), 200, "login {email}");
    let cookie = r.headers().get("set-cookie").unwrap().to_str().unwrap().split(';').next().unwrap().to_string();
    (c, cookie)
}

async fn call(c: &reqwest::Client, method: Method, url: String, body: Option<Value>) -> (u16, Value) {
    let mut r = c.request(method, &url);
    if let Some(b) = body {
        r = r.json(&b);
    }
    let r = r.send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
}

async fn ok(c: &reqwest::Client, method: Method, url: String, body: Option<Value>) -> Value {
    let (st, v) = call(c, method.clone(), url.clone(), body).await;
    assert_eq!(st, 200, "{method} {url} → {v}");
    v
}

// ---------- Cliente Yjs de prueba sobre el WebSocket ----------

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

enum Msg {
    Step1(Vec<u8>),
    Step2(Vec<u8>),
    Update(Vec<u8>),
    Awareness,
    Denied(String),
    Control(Value),
}

fn parse(buf: &[u8]) -> Msg {
    let mut r = sync::Reader::new(buf);
    match r.var_uint().unwrap() {
        sync::MSG_SYNC => match r.var_uint().unwrap() {
            0 => Msg::Step1(r.var_bytes().unwrap().to_vec()),
            1 => Msg::Step2(r.var_bytes().unwrap().to_vec()),
            _ => Msg::Update(r.var_bytes().unwrap().to_vec()),
        },
        sync::MSG_AWARENESS => Msg::Awareness,
        sync::MSG_AUTH => {
            r.var_uint().unwrap();
            Msg::Denied(r.var_string().unwrap())
        }
        sync::MSG_CONTROL => Msg::Control(serde_json::from_str(&r.var_string().unwrap()).unwrap()),
        t => panic!("mensaje desconocido {t}"),
    }
}

struct Peer {
    ws: Ws,
    doc: yrs::Doc,
    hello: Value,
}

async fn ws_try(app: &App, id: &str, cookie: Option<&str>, bearer: Option<&str>, epoch: &str) -> Result<Ws, u16> {
    use tokio_tungstenite::tungstenite::{client::IntoClientRequest, Error};
    let mut req = format!("ws://{}/api/office/{id}/ws?epoch={epoch}", app.addr).into_client_request().unwrap();
    if let Some(c) = cookie {
        req.headers_mut().insert("cookie", c.parse().unwrap());
    }
    if let Some(b) = bearer {
        req.headers_mut().insert("authorization", format!("Bearer {b}").parse().unwrap());
    }
    match tokio_tungstenite::connect_async(req).await {
        Ok((ws, _)) => Ok(ws),
        Err(Error::Http(r)) => Err(r.status().as_u16()),
        Err(e) => panic!("{e}"),
    }
}

async fn next(ws: &mut Ws) -> Option<Msg> {
    loop {
        match tokio::time::timeout(Duration::from_secs(5), ws.next()).await.expect("timeout esperando un mensaje") {
            Some(Ok(Message::Binary(b))) => return Some(parse(&b)),
            Some(Ok(Message::Close(_))) | None => return None,
            Some(Ok(_)) => continue,
            Some(Err(e)) => panic!("{e}"),
        }
    }
}

impl Peer {
    /// Conecta y sincroniza: hello + paso 1 del servidor; manda su paso 1 y aplica el paso 2.
    async fn join(app: &App, id: &str, cookie: &str) -> Peer {
        let mut ws = ws_try(app, id, Some(cookie), None, "").await.expect("conexión");
        let doc = office::new_doc();
        let hello = match next(&mut ws).await {
            Some(Msg::Control(v)) => v,
            _ => panic!("se esperaba hello"),
        };
        assert_eq!(hello["t"], "hello");
        let server_sv = match next(&mut ws).await {
            Some(Msg::Step1(sv)) => sv,
            _ => panic!("se esperaba el paso 1"),
        };
        assert!(StateVector::decode_v1(&server_sv).is_ok());
        let sv = doc.transact().state_vector().encode_v1();
        ws.send(Message::Binary(sync::step1(&sv).into())).await.unwrap();
        let mut p = Peer { ws, doc, hello };
        p.wait_sync().await;
        p
    }

    async fn wait_sync(&mut self) {
        loop {
            match next(&mut self.ws).await.expect("cerrado") {
                Msg::Step2(u) => {
                    self.apply(&u);
                    return;
                }
                Msg::Update(u) => self.apply(&u),
                _ => {}
            }
        }
    }

    fn apply(&self, u: &[u8]) {
        self.doc.transact_mut().apply_update(Update::decode_v1(u).unwrap()).unwrap();
    }

    /// Añade un párrafo (Markdown) al documento local y manda el cambio.
    async fn append(&mut self, md: &str) {
        let before = self.doc.transact().state_vector();
        docmd::append_blocks(&self.doc, &docmd::parse_markdown(md));
        let diff = self.doc.transact().encode_state_as_update_v1(&before);
        self.ws.send(Message::Binary(sync::update(&diff).into())).await.unwrap();
    }

    /// Espera a recibir cambios hasta que el texto contenga `needle`.
    async fn wait_text(&mut self, needle: &str) {
        for _ in 0..50 {
            if docmd::to_text(&self.doc).contains(needle) {
                return;
            }
            match next(&mut self.ws).await.expect("cerrado") {
                Msg::Update(u) | Msg::Step2(u) => self.apply(&u),
                _ => {}
            }
        }
        panic!("no llegó «{needle}»: {}", docmd::to_text(&self.doc));
    }

    async fn wait_control(&mut self, t: &str) -> Value {
        loop {
            match next(&mut self.ws).await {
                Some(Msg::Control(v)) if v["t"] == t => return v,
                Some(Msg::Update(u)) => self.apply(&u),
                Some(_) => {}
                None => panic!("cerrado esperando {t}"),
            }
        }
    }
}

async fn create_doc(app: &App, c: &reqwest::Client, name: &str, md: &str) -> String {
    let v = ok(c, Method::POST, format!("{}/office/items", app.base), Some(json!({"kind": "doc", "name": name, "markdown": md}))).await;
    assert_eq!(v["item"]["kind"], "doc");
    assert_eq!(v["url"], format!("/docs/{}", v["item"]["id"].as_str().unwrap()));
    v["item"]["id"].as_str().unwrap().to_string()
}

fn drive(app: &App) -> Drive {
    Drive::new(app.db.clone(), app.ing.blobs.clone())
}

// ---------- Pruebas ----------

#[tokio::test]
async fn websocket_permissions_and_live_sync() {
    let app = start().await;
    let (ana, ana_ck) = login(&app, "ana@rustmail.test", "clave-segura-1").await;
    let (_bruno, bruno_ck) = login(&app, "bruno@rustmail.test", "clave-segura-2").await;
    let (_carla, carla_ck) = login(&app, "carla@rustmail.test", "clave-segura-3").await;
    let (_dani, dani_ck) = login(&app, "dani@rustmail.test", "clave-segura-4").await;
    let id = create_doc(&app, &ana, "Plan", "# Plan\n\nPrimer párrafo").await;
    let d = drive(&app);
    d.share(&app.ana, &id, "bruno@rustmail.test", "editor").await.unwrap();
    d.share(&app.ana, &id, "carla@rustmail.test", "viewer").await.unwrap();

    // Sin sesión, sin acceso o con una clave de API: no hay WebSocket.
    assert_eq!(ws_try(&app, &id, None, None, "").await.err(), Some(401));
    assert!(matches!(ws_try(&app, &id, Some(&dani_ck), None, "").await.err(), Some(403) | Some(404)));
    let (_, key) = apikeys::create(&app.db, &app.ana.id, "k", Scope::Write, None).await.unwrap();
    assert_eq!(ws_try(&app, &id, None, Some(&key), "").await.err(), Some(403));
    // El rechazo es el central de `apikeys::check` (antes de contar peticiones), no el del manejador.
    {
        use tokio_tungstenite::tungstenite::{client::IntoClientRequest, Error};
        let mut req = format!("ws://{}/api/office/{id}/ws", app.addr).into_client_request().unwrap();
        req.headers_mut().insert("authorization", format!("Bearer {key}").parse().unwrap());
        match tokio_tungstenite::connect_async(req).await {
            Err(Error::Http(r)) => {
                let body = String::from_utf8(r.body().clone().unwrap_or_default()).unwrap();
                assert!(body.contains("solo se puede hacer desde la web"), "{body}");
            }
            other => panic!("se esperaba 403: {:?}", other.map(|_| ())),
        }
    }

    // Dos editores: lo que escribe uno le llega al otro.
    let mut a = Peer::join(&app, &id, &ana_ck).await;
    assert_eq!(a.hello["role"], "owner");
    assert!(docmd::to_text(&a.doc).contains("Primer párrafo"), "{}", docmd::to_text(&a.doc));
    let mut b = Peer::join(&app, &id, &bruno_ck).await;
    assert_eq!(b.hello["role"], "editor");
    a.append("Escrito por **Ana**").await;
    a.wait_control("saved").await;
    b.wait_text("Escrito por Ana").await;
    b.append("Respuesta de Bruno").await;
    a.wait_text("Respuesta de Bruno").await;

    // El lector recibe el contenido y los cambios, pero los suyos se descartan.
    let mut c = Peer::join(&app, &id, &carla_ck).await;
    assert_eq!(c.hello["role"], "viewer");
    assert!(docmd::to_text(&c.doc).contains("Respuesta de Bruno"));
    c.append("Intruso").await;
    loop {
        match next(&mut c.ws).await.expect("cerrado") {
            Msg::Denied(reason) => {
                assert!(reason.contains("ver"), "{reason}");
                break;
            }
            Msg::Control(v) => assert_ne!(v["t"], "saved"),
            _ => {}
        }
    }
    a.append("Último de Ana").await;
    c.wait_text("Último de Ana").await;
    let v = ok(&ana, Method::GET, format!("{}/office/items/{id}/doc?format=text", app.base), None).await;
    let text = v["content"].as_str().unwrap();
    assert!(text.contains("Respuesta de Bruno") && text.contains("Último de Ana"), "{text}");
    assert!(!text.contains("Intruso"), "{text}");

    // La presencia lleva el nombre real (el servidor la reescribe).
    let mut aw = Vec::new();
    sync::write_var_uint(&mut aw, 1);
    sync::write_var_uint(&mut aw, a.doc.client_id().get());
    sync::write_var_uint(&mut aw, 1);
    sync::write_var_string(&mut aw, &json!({"user": {"name": "Suplantador", "email": "x@y.z"}}).to_string());
    a.ws.send(Message::Binary(sync::awareness(&aw).into())).await.unwrap();
    loop {
        if let Msg::Awareness = next(&mut b.ws).await.expect("cerrado") {
            break;
        }
    }
    let _ = (a.ws.close(None).await, b.ws.close(None).await, c.ws.close(None).await);
}

#[tokio::test]
async fn saving_creates_drive_versions_and_restore_starts_new_epoch() {
    let app = start().await;
    let (ana, ana_ck) = login(&app, "ana@rustmail.test", "clave-segura-1").await;
    let id = create_doc(&app, &ana, "Informe", "Versión inicial").await;
    let v0 = ok(&ana, Method::GET, format!("{}/office/items/{id}/versions", app.base), None).await;
    let first = v0["current"].as_i64().unwrap();

    let mut a = Peer::join(&app, &id, &ana_ck).await;
    let epoch = a.hello["epoch"].as_str().unwrap().to_string();
    a.append("Cambio en vivo").await;
    a.wait_control("saved").await;
    // Guardar ya: compacta el diario en una versión nueva de Drive.
    let f = ok(&ana, Method::POST, format!("{}/office/items/{id}/flush", app.base), Some(json!({}))).await;
    let saved = f["version"].as_i64().unwrap();
    assert!(saved > first, "{f}");
    a.wait_control("version").await;
    let pending: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM office_updates WHERE item_id = ?").bind(&id).fetch_one(&app.db).await.unwrap();
    assert_eq!(pending, 0, "el diario se vacía al compactar");

    // La instantánea en Drive tiene el formato común y la vista previa.
    let r = ana.get(format!("{}/drive/items/{id}/content", app.base)).send().await.unwrap();
    assert_eq!(r.status(), 200);
    let snap: Value = serde_json::from_slice(&r.bytes().await.unwrap()).unwrap();
    assert_eq!(snap["format"], office::SNAPSHOT_FORMAT);
    assert_eq!(snap["kind"], "doc");
    assert_eq!(snap["epoch"], epoch.as_str());
    assert!(snap["text"].as_str().unwrap().contains("Cambio en vivo"));
    let prev = ok(&ana, Method::GET, format!("{}/office/previews?ids={id}", app.base), None).await;
    assert!(prev["previews"][&id].as_str().unwrap().contains("Cambio en vivo"));

    // Nombrar una versión.
    ok(&ana, Method::POST, format!("{}/office/items/{id}/versions/name", app.base), Some(json!({"version": saved, "name": "Revisada"}))).await;
    let vs = ok(&ana, Method::GET, format!("{}/office/items/{id}/versions", app.base), None).await;
    assert!(vs["versions"].as_array().unwrap().iter().any(|v| v["version"] == saved && v["name"] == "Revisada"), "{vs}");

    // Restaurar la primera: nueva época, los conectados reciben «reset» y el texto vuelve atrás.
    ok(&ana, Method::POST, format!("{}/office/items/{id}/restore", app.base), Some(json!({"version": first}))).await;
    let reset = a.wait_control("reset").await;
    assert_ne!(reset["epoch"], epoch.as_str());
    let t = ok(&ana, Method::GET, format!("{}/office/items/{id}/doc?format=text", app.base), None).await;
    assert_eq!(t["content"].as_str().unwrap().trim(), "Versión inicial");
    let vs = ok(&ana, Method::GET, format!("{}/office/items/{id}/versions", app.base), None).await;
    assert!(vs["current"].as_i64().unwrap() > saved);
    // Un cliente con la época vieja recibe «reset» al conectar.
    let mut old = ws_try(&app, &id, Some(&ana_ck), None, &epoch).await.unwrap();
    match next(&mut old).await {
        Some(Msg::Control(v)) => assert_eq!(v["t"], "reset"),
        _ => panic!("se esperaba reset"),
    }

    // Al cerrar la última conexión también se guarda lo pendiente.
    let mut a = Peer::join(&app, &id, &ana_ck).await;
    a.append("Antes de cerrar").await;
    a.wait_control("saved").await;
    let before = ok(&ana, Method::GET, format!("{}/office/items/{id}/versions", app.base), None).await["current"].as_i64().unwrap();
    a.ws.close(None).await.unwrap();
    let mut done = false;
    for _ in 0..50 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let cur = ok(&ana, Method::GET, format!("{}/office/items/{id}/versions", app.base), None).await["current"].as_i64().unwrap();
        if cur > before {
            done = true;
            break;
        }
    }
    assert!(done, "no se guardó al cerrar");
}

#[tokio::test]
async fn comments_crud_and_permissions() {
    let app = start().await;
    let (ana, _) = login(&app, "ana@rustmail.test", "clave-segura-1").await;
    let (bruno, _) = login(&app, "bruno@rustmail.test", "clave-segura-2").await;
    let (carla, _) = login(&app, "carla@rustmail.test", "clave-segura-3").await;
    let (dani, _) = login(&app, "dani@rustmail.test", "clave-segura-4").await;
    let id = create_doc(&app, &ana, "Contrato", "Cláusula primera").await;
    let d = drive(&app);
    d.share(&app.ana, &id, "bruno@rustmail.test", "commenter").await.unwrap();
    d.share(&app.ana, &id, "carla@rustmail.test", "viewer").await.unwrap();
    let url = format!("{}/office/items/{id}/comments", app.base);

    // Comentar con una mención: avisa a quien tiene acceso.
    let (st, v) = call(&ana, Method::POST, url.clone(), Some(json!({"body": "Revisa esto @bruno@rustmail.test y @dani@rustmail.test", "anchor": "{\"a\":1}", "quote": "Cláusula"}))).await;
    assert_eq!(st, 200, "{v}");
    let root = v["comment"]["id"].as_str().unwrap().to_string();
    assert_eq!(v["notified"], json!(["bruno@rustmail.test"]));
    assert_eq!(v["mentioned_without_access"], json!(["dani@rustmail.test"]));
    assert_eq!(v["mention_emails"], "sent");
    let mention_mails = || async {
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM messages m JOIN users u ON u.mailbox_id = m.mailbox_id WHERE u.email = 'ana@rustmail.test' AND m.subject LIKE '%te ha mencionado%'")
            .fetch_one(&app.db)
            .await
            .unwrap()
    };
    assert_eq!(mention_mails().await, 1);

    // Con clave de API: el comentario se guarda, pero las menciones no mandan correo en nombre de Ana.
    let (_, key) = apikeys::create(&app.db, &app.ana.id, "auto", Scope::Write, None).await.unwrap();
    let r = reqwest::Client::new()
        .post(url.clone())
        .bearer_auth(&key)
        .json(&json!({"body": "Desde la automatización @bruno@rustmail.test @dani@rustmail.test"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let v: Value = r.json().await.unwrap();
    assert_eq!(v["mention_emails"], "skipped", "{v}");
    assert_eq!(v["notified"], json!([]));
    assert_eq!(v["mentioned_without_access"], json!(["dani@rustmail.test"]), "se sigue avisando de quién no tiene acceso");
    assert_eq!(mention_mails().await, 1, "ningún correo nuevo");
    let auto = v["comment"]["id"].as_str().unwrap().to_string();
    ok(&ana, Method::DELETE, format!("{url}/{auto}"), None).await;

    // Comentarista: responde y resuelve; lector: solo ve; sin acceso: nada.
    let (st, v) = call(&bruno, Method::POST, url.clone(), Some(json!({"body": "Hecho", "parent_id": root}))).await;
    assert_eq!(st, 200, "{v}");
    let reply = v["comment"]["id"].as_str().unwrap().to_string();
    assert_eq!(call(&carla, Method::POST, url.clone(), Some(json!({"body": "Yo también"}))).await.0, 403);
    let list = ok(&carla, Method::GET, url.clone(), None).await;
    assert_eq!(list["comments"].as_array().unwrap().len(), 2);
    assert!(matches!(call(&dani, Method::GET, url.clone(), None).await.0, 403 | 404));

    // Editar el texto: solo su autor. Resolver: comentarista o más.
    assert_eq!(call(&bruno, Method::PATCH, format!("{url}/{root}"), Some(json!({"body": "cambiado"}))).await.0, 403);
    let v = ok(&ana, Method::PATCH, format!("{url}/{root}"), Some(json!({"body": "Revisa esto, por favor"}))).await;
    assert_eq!(v["comment"]["body"], "Revisa esto, por favor");
    assert_eq!(call(&carla, Method::PATCH, format!("{url}/{root}"), Some(json!({"resolved": true}))).await.0, 403);
    let v = ok(&bruno, Method::PATCH, format!("{url}/{root}"), Some(json!({"resolved": true}))).await;
    assert!(v["comment"]["resolved_at"].is_number(), "{v}");
    // Responder a un hilo resuelto lo reabre.
    ok(&ana, Method::POST, url.clone(), Some(json!({"body": "Una cosa más", "parent_id": root}))).await;
    let list = ok(&ana, Method::GET, url.clone(), None).await;
    let r = list["comments"].as_array().unwrap().iter().find(|c| c["id"] == root.as_str()).unwrap().clone();
    assert!(r["resolved_at"].is_null(), "{r}");

    // Borrar: el autor o un editor; un comentarista no borra lo ajeno.
    assert_eq!(call(&bruno, Method::DELETE, format!("{url}/{root}"), None).await.0, 403);
    ok(&bruno, Method::DELETE, format!("{url}/{reply}"), None).await;
    ok(&ana, Method::DELETE, format!("{url}/{root}"), None).await;
    let list = ok(&ana, Method::GET, url.clone(), None).await;
    assert_eq!(list["comments"].as_array().unwrap().len(), 0, "{list}");
}

async fn mcp(app: &App, token: &str, id: i64, name: &str, args: Value) -> Value {
    let body = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": args}});
    let r = reqwest::Client::new().post(format!("http://{}/mcp", app.addr)).bearer_auth(token).json(&body).send().await.unwrap();
    assert_eq!(r.status(), 200);
    r.json::<Value>().await.unwrap()["result"].clone()
}

#[tokio::test]
async fn mcp_docs_tools() {
    let app = start().await;
    let (_, write) = apikeys::create(&app.db, &app.ana.id, "w", Scope::Write, None).await.unwrap();
    let (_, read) = apikeys::create(&app.db, &app.ana.id, "r", Scope::Read, None).await.unwrap();

    let list: Value = reqwest::Client::new()
        .post(format!("http://{}/mcp", app.addr))
        .bearer_auth(&write)
        .json(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let names: Vec<&str> = list["result"]["tools"].as_array().unwrap().iter().filter_map(|t| t["name"].as_str()).collect();
    for n in ["docs_create", "docs_get", "docs_append", "docs_replace_text"] {
        assert!(names.contains(&n), "falta {n}");
    }

    let v = mcp(&app, &write, 2, "docs_create", json!({"title": "Notas", "markdown": "# Notas\n\nHola **mundo**\n\n- uno\n- dos"})).await;
    let id = v["structuredContent"]["id"].as_str().unwrap_or_else(|| panic!("{v}")).to_string();
    let v = mcp(&app, &read, 3, "docs_get", json!({"id": id})).await;
    let md = v["structuredContent"]["content"].as_str().unwrap();
    assert!(md.contains("# Notas") && md.contains("**mundo**") && md.contains("- dos"), "{md}");

    let v = mcp(&app, &write, 4, "docs_append", json!({"id": id, "markdown": "## Más\n\nOtro párrafo"})).await;
    assert_eq!(v["structuredContent"]["ok"], true, "{v}");
    let v = mcp(&app, &write, 5, "docs_replace_text", json!({"id": id, "find": "mundo", "replace": "equipo"})).await;
    assert_eq!(v["structuredContent"]["replaced"], 1, "{v}");
    let v = mcp(&app, &read, 6, "docs_get", json!({"id": id, "format": "text"})).await;
    let t = v["structuredContent"]["content"].as_str().unwrap();
    assert!(t.contains("Hola equipo") && t.contains("Otro párrafo"), "{t}");
    // Cada escritura deja una versión en Drive.
    let item = drive(&app).access(&app.ana, &id, rustmail::drive::Role::Viewer).await.unwrap();
    assert!(item.version >= 3, "versión {}", item.version);

    // Con la clave de solo lectura no se escribe.
    let v = mcp(&app, &read, 7, "docs_append", json!({"id": id, "text": "no"})).await;
    assert_eq!(v["isError"], true, "{v}");
}
