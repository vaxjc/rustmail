//! Presentations: MCP tools (slides_create, slides_get, slides_add_slide), the Yjs model written
//! by the server, each presentation's images (permissions) and AI not configured.

use reqwest::{Method, multipart};
use rustmail::{
    api::{self, AppState, HttpConfig},
    apikeys::{self, Scope},
    auth::NoAuth,
    blob::{BlobStore, FsBlobStore},
    db::{self, Db},
    drive::Drive,
    events::Events,
    ingest::Ingestor,
    office,
    queue::Queue,
    slides::{self, OutlineSlide},
    users::{self, User},
};
use serde_json::{Value, json};
use std::{net::SocketAddr, sync::Arc};
use yrs::{Any, Array, GetString, Map, Out, Text, Transact};

struct App {
    base: String,
    addr: SocketAddr,
    db: Db,
    ing: Ingestor,
    ana: User,
    bruno: User,
    _dir: (tempfile::TempDir, rustmail::db::testing::TestDb),
}

async fn start() -> App {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let dir = tempfile::tempdir().unwrap();
    let tdb = db::testing::new().await;
    let db = tdb.pool.clone();
    let ana = users::create_user(&db, "ana@rustmail.test", "Ana Ventas", "clave-segura-1").await.unwrap();
    let bruno = users::create_user(&db, "bruno@rustmail.test", "Bruno Soporte", "clave-segura-2").await.unwrap();
    users::create_user(&db, "carla@rustmail.test", "Carla Diseño", "clave-segura-3").await.unwrap();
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
    App { base: format!("http://{addr}/api"), addr, db, ing, ana, bruno, _dir: (dir, tdb) }
}

impl App {
    async fn login(&self, email: &str, password: &str) -> reqwest::Client {
        let c = reqwest::Client::builder().cookie_store(true).build().unwrap();
        let r = c.post(format!("{}/auth/login", self.base)).json(&json!({"email": email, "password": password})).send().await.unwrap();
        assert_eq!(r.status(), 200, "login {email}");
        c
    }
    fn drive(&self) -> Drive {
        Drive::new(self.db.clone(), self.ing.blobs.clone())
    }
    /// The `yrs::Doc` saved in Drive for a presentation.
    async fn stored_doc(&self, user: &User, id: &str) -> yrs::Doc {
        let d = self.drive().read_document(user, id).await.unwrap();
        let snap = office::Snapshot::from_json(&d.content).expect("snapshot");
        let doc = office::new_doc();
        office::apply_update(&doc, &snap.update).unwrap();
        doc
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

async fn mcp(app: &App, token: &str, id: i64, name: &str, args: Value) -> Value {
    let body = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": args}});
    let r = reqwest::Client::new().post(format!("http://{}/mcp", app.addr)).bearer_auth(token).json(&body).send().await.unwrap();
    assert_eq!(r.status(), 200);
    r.json::<Value>().await.unwrap()["result"].clone()
}

// 1×1 PNG (transparent).
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00,
    0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63,
    0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60,
    0x82,
];

async fn upload(c: &reqwest::Client, b: &str, name: &str, mime: &str, data: Vec<u8>) -> String {
    let part = multipart::Part::bytes(data).file_name(name.to_string()).mime_str(mime).unwrap();
    let r = c.post(format!("{b}/drive/files")).multipart(multipart::Form::new().part("file", part)).send().await.unwrap();
    assert_eq!(r.status(), 200);
    let v: Value = r.json().await.unwrap();
    v["items"][0]["id"].as_str().unwrap().to_string()
}

#[test]
fn model_written_by_the_server_matches_the_web_schema() {
    let doc = office::new_doc();
    let outline = vec![
        OutlineSlide {
            title: "Contexto".into(),
            bullets: vec!["Ventas +18 %".into(), "Dos mercados nuevos".into()],
            notes: "Empezar por el dato.".into(),
            ..Default::default()
        },
        OutlineSlide { title: "Bloque 2".into(), ..Default::default() },
        OutlineSlide { title: "Comparativa".into(), bullets: (1..=8).map(|i| format!("Punto {i}")).collect(), ..Default::default() },
    ];
    slides::build(&doc, "Informe trimestral", "Equipo comercial", &outline, "16:9");
    {
        let meta = doc.get_or_insert_map("meta");
        let arr = doc.get_or_insert_array("slides");
        let txn = doc.transact();
        assert!(matches!(meta.get(&txn, "format"), Some(Out::Any(Any::String(s))) if &*s == "rustmail-slides"));
        assert!(matches!(meta.get(&txn, "theme"), Some(Out::Any(Any::Map(_)))), "the theme is a plain object");
        assert_eq!(arr.len(&txn), 4, "portada + 3");
        // Slide 2: title and body with bullets as a paragraph attribute on the line break.
        let Some(Out::YMap(s)) = arr.get(&txn, 1) else { panic!("slide") };
        assert!(matches!(s.get(&txn, "layout"), Some(Out::Any(Any::String(l))) if &*l == "title-body"));
        let Some(Out::YText(notes)) = s.get(&txn, "notes") else { panic!("notes as Y.Text") };
        assert_eq!(notes.get_string(&txn), "Empezar por el dato.");
        let Some(Out::YArray(els)) = s.get(&txn, "elements") else { panic!("elements") };
        let Some(Out::YMap(body)) = els.get(&txn, 1) else { panic!("body") };
        let Some(Out::YText(t)) = body.get(&txn, "text") else { panic!("text") };
        assert_eq!(t.get_string(&txn), "Ventas +18 %\nDos mercados nuevos\n", "ends with a line break");
        let diff = t.diff(&txn, yrs::types::text::YChange::identity);
        let lists: Vec<bool> = diff
            .iter()
            .filter(|d| matches!(&d.insert, Out::Any(Any::String(s)) if s.contains('\n')))
            .map(|d| d.attributes.as_ref().and_then(|a| a.get("list").cloned()) == Some(Any::from("bullet")))
            .collect();
        assert_eq!(lists, vec![true, true]);
        assert!(
            diff.iter()
                .filter(|d| matches!(&d.insert, Out::Any(Any::String(s)) if !s.contains('\n')))
                .all(|d| d.attributes.as_ref().is_none_or(|a| !a.contains_key("list"))),
            "the text doesn't inherit the paragraph attribute"
        );
        // More than 6 bullets → two columns.
        let Some(Out::YMap(s4)) = arr.get(&txn, 3) else { panic!() };
        assert!(matches!(s4.get(&txn, "layout"), Some(Out::Any(Any::String(l))) if &*l == "two-columns"));
    }
    let o = slides::outline(&doc);
    assert_eq!(o["slides"][0]["title"], "Informe trimestral");
    assert_eq!(o["slides"][0]["text"], json!(["Equipo comercial"]));
    assert_eq!(o["slides"][1]["text"], json!(["- Ventas +18 %", "- Dos mercados nuevos"]));
    assert_eq!(o["slides"][2]["layout"], "section");
    let text = slides::outline_text(&o, true);
    assert!(text.contains("2. Contexto\n   - Ventas +18 %"), "{text}");
    assert!(text.contains("Notas: Empezar por el dato."), "{text}");
    let (n, _) =
        slides::add_slide(&doc, &OutlineSlide { title: "Cierre".into(), bullets: vec!["Gracias".into()], ..Default::default() }, Some(2));
    assert_eq!(n, 2);
    assert_eq!(slides::outline(&doc)["slides"][1]["title"], "Cierre");
    assert!(slides::preview(&doc).starts_with("1. Informe trimestral"));
}

#[tokio::test]
async fn mcp_tools_create_read_and_add_slides() {
    let app = start().await;
    let b = &app.base;
    let (_, write) = apikeys::create(&app.db, &app.ana.id, "w", Scope::Write, None).await.unwrap();
    let (_, read) = apikeys::create(&app.db, &app.ana.id, "r", Scope::Read, None).await.unwrap();
    let (_, other) = apikeys::create(&app.db, &app.bruno.id, "o", Scope::Write, None).await.unwrap();

    let c = reqwest::Client::new();
    let r: Value = c
        .post(format!("http://{}/mcp", app.addr))
        .bearer_auth(&write)
        .json(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let tools = r["result"]["tools"].as_array().unwrap();
    for (name, ro) in [("slides_create", false), ("slides_get", true), ("slides_add_slide", false)] {
        let t = tools.iter().find(|t| t["name"] == name).unwrap_or_else(|| panic!("missing {name}"));
        assert_eq!(t["annotations"]["readOnlyHint"], ro, "{name}");
    }

    let v = mcp(
        &app,
        &write,
        2,
        "slides_create",
        json!({
            "title": "Plan de formación",
            "subtitle": "Primer trimestre",
            "slides": [
                {"title": "Objetivos", "bullets": ["Reducir incidencias", "Autonomía del equipo"], "notes": "Tono cercano."},
                {"title": "Calendario", "bullets": ["Enero: bases", "Febrero: práctica"], "layout": "two-columns"}
            ]
        }),
    )
    .await;
    assert_eq!(v["isError"], false, "{v}");
    let id = v["structuredContent"]["id"].as_str().unwrap().to_string();
    assert_eq!(v["structuredContent"]["slides"], 3);
    assert_eq!(v["structuredContent"]["url"], format!("/slides/{id}"));

    // Invalid layout: clear error.
    let v = mcp(&app, &write, 3, "slides_create", json!({"title": "X", "slides": [{"title": "A", "layout": "mosaico"}]})).await;
    assert_eq!(v["isError"], true);

    let v = mcp(&app, &read, 4, "slides_get", json!({"id": id})).await;
    assert_eq!(v["isError"], false, "{v}");
    let outline = v["structuredContent"]["outline"].as_str().unwrap();
    assert!(outline.starts_with("1. Plan de formación\n   Primer trimestre"), "{outline}");
    assert!(outline.contains("2. Objetivos\n   - Reducir incidencias\n   - Autonomía del equipo\n   Notas: Tono cercano."), "{outline}");
    assert!(outline.contains("3. Calendario"), "{outline}");

    // With a read-only key nothing can be added; with a write key it can, at the requested position.
    let v = mcp(&app, &read, 5, "slides_add_slide", json!({"id": id, "title": "Nada"})).await;
    assert_eq!(v["isError"], true);
    let v = mcp(
        &app,
        &write,
        6,
        "slides_add_slide",
        json!({"id": id, "title": "Agenda", "bullets": ["Objetivos", "Calendario"], "notes": "Dos minutos.", "position": 2}),
    )
    .await;
    assert_eq!(v["isError"], false, "{v}");
    assert_eq!(v["structuredContent"]["index"], 2);
    let v = mcp(&app, &read, 7, "slides_get", json!({"id": id, "include_notes": false})).await;
    let outline = v["structuredContent"]["outline"].as_str().unwrap();
    assert!(outline.contains("2. Agenda\n   - Objetivos"), "{outline}");
    assert!(!outline.contains("Notas:"), "{outline}");
    assert_eq!(v["structuredContent"]["slides"], 4);

    // What's added stays saved in Drive (Yjs snapshot with the web app's schema).
    let doc = app.stored_doc(&app.ana, &id).await;
    let o = slides::outline(&doc);
    assert_eq!(o["slides"].as_array().unwrap().len(), 4);
    assert_eq!(o["slides"][1]["notes"], "Dos minutos.");

    // Someone without access doesn't see or change it.
    let v = mcp(&app, &other, 8, "slides_get", json!({"id": id})).await;
    assert_eq!(v["isError"], true);
    let v = mcp(&app, &other, 9, "slides_add_slide", json!({"id": id, "title": "Intrusa"})).await;
    assert_eq!(v["isError"], true);

    // A document that isn't a presentation is rejected.
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let (st, v) = call(&ana, Method::POST, format!("{b}/office/items"), Some(json!({"kind": "doc", "name": "Notas"}))).await;
    assert_eq!(st, 200, "{v}");
    let doc_id = v["item"]["id"].as_str().unwrap();
    let v = mcp(&app, &write, 10, "slides_get", json!({"id": doc_id})).await;
    assert_eq!(v["isError"], true);
}

#[tokio::test]
async fn images_are_visible_to_whoever_can_see_the_deck() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    let carla = app.login("carla@rustmail.test", "clave-segura-3").await;

    let (st, v) =
        call(&ana, Method::POST, format!("{b}/slides/items"), Some(json!({"title": "Catálogo", "slides": [{"title": "Portada"}]}))).await;
    assert_eq!(st, 200, "{v}");
    let deck = v["item"]["id"].as_str().unwrap().to_string();
    let img = upload(&ana, b, "foto.png", "image/png", PNG.to_vec()).await;
    let txt = upload(&ana, b, "nota.txt", "text/plain", b"hola".to_vec()).await;

    // Only images, and only whoever can edit the presentation.
    let (st, _) = call(&ana, Method::POST, format!("{b}/slides/{deck}/assets"), Some(json!({"item_id": txt}))).await;
    assert_eq!(st, 400);
    let (st, v) = call(&ana, Method::POST, format!("{b}/slides/{deck}/assets"), Some(json!({"item_id": img}))).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["src"], format!("asset:{img}"));

    // Ana shares the presentation (not the image) with Bruno as a viewer.
    let (st, v) =
        call(&ana, Method::POST, format!("{b}/drive/items/{deck}/shares"), Some(json!({"email": "bruno@rustmail.test", "role": "viewer"})))
            .await;
    assert_eq!(st, 200, "{v}");
    let r = bruno.get(format!("{b}/slides/{deck}/assets/{img}")).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()["content-type"], "image/png");
    assert_eq!(r.bytes().await.unwrap().as_ref(), PNG);
    // But he can't see the Drive file directly, or register images (he isn't an editor).
    assert_ne!(bruno.get(format!("{b}/drive/items/{img}/content")).send().await.unwrap().status(), 200);
    let (st, _) = call(&bruno, Method::POST, format!("{b}/slides/{deck}/assets"), Some(json!({"item_id": img}))).await;
    assert_ne!(st, 200);
    // Carla doesn't see the presentation: nor the image. And an unregistered image isn't served.
    assert_ne!(carla.get(format!("{b}/slides/{deck}/assets/{img}")).send().await.unwrap().status(), 200);
    assert_eq!(ana.get(format!("{b}/slides/{deck}/assets/{txt}")).send().await.unwrap().status(), 404);
    assert_eq!(reqwest::get(format!("{b}/slides/{deck}/assets/{img}")).await.unwrap().status(), 401);
}

#[tokio::test]
async fn ai_endpoints_need_ai_configured() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let (st, _) = call(&ana, Method::POST, format!("{b}/slides/ai/outline"), Some(json!({}))).await;
    assert_eq!(st, 400, "no topic or document");
    let (st, v) = call(&ana, Method::POST, format!("{b}/slides/ai/outline"), Some(json!({"topic": "Plan de formación"}))).await;
    assert_eq!(st, 409, "AI not configured: {v}");
    let (st, _) = call(&ana, Method::POST, format!("{b}/slides/ai/notes"), Some(json!({"slide_text": "Título: Hola"}))).await;
    assert_eq!(st, 409);
    let (st, _) = call(&ana, Method::POST, format!("{b}/slides/ai/improve"), Some(json!({"blocks": []}))).await;
    assert_eq!(st, 400);
}
