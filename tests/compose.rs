//! Compose end to end: drafts, attachments, signatures, templates, undo, scheduled sends and aliases.

use reqwest::{Method, multipart};
use rustmail::{
    api::{self, AppState, HttpConfig},
    auth::NoAuth,
    blob::{BlobStore, FsBlobStore},
    db::{self, Db},
    events::Events,
    ingest::{self, Ingestor},
    queue::Queue,
    users, util,
};
use serde_json::{Value, json};
use std::{net::SocketAddr, sync::Arc};

struct App {
    base: String,
    addr: SocketAddr,
    db: Db,
    queue: Queue,
    ing: Ingestor,
    _dir: (tempfile::TempDir, rustmail::db::testing::TestDb),
}

async fn start() -> App {
    // reqwest comes without its own crypto provider (the binary uses ring).
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let dir = tempfile::tempdir().unwrap();
    let tdb = db::testing::new().await;
    let db = tdb.pool.clone();
    users::create_user(&db, "ana@rustmail.test", "Ana Ventas", "clave-segura-1").await.unwrap();
    users::create_user(&db, "bruno@rustmail.test", "Bruno Soporte", "clave-segura-2").await.unwrap();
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

    async fn login(&self, email: &str, password: &str) -> reqwest::Client {
        let c = reqwest::Client::builder().cookie_store(true).build().unwrap();
        let r = c.post(format!("{}/auth/login", self.base)).json(&json!({"email": email, "password": password})).send().await.unwrap();
        assert_eq!(r.status(), 200, "login {email}");
        c
    }

    /// Brings all pending jobs forward: as if time had passed.
    async fn time_travel(&self) {
        sqlx::query("UPDATE jobs SET run_at = $1 WHERE status = 'queued'").bind(util::now() - 1).execute(&self.db).await.unwrap();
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

async fn get(c: &reqwest::Client, url: String) -> Value {
    let (st, v) = call(c, Method::GET, url.clone(), None).await;
    assert_eq!(st, 200, "GET {url} → {v}");
    v
}

async fn post(c: &reqwest::Client, url: String, body: Value) -> (u16, Value) {
    call(c, Method::POST, url, Some(body)).await
}

async fn inbox(c: &reqwest::Client, b: &str) -> Vec<Value> {
    get(c, format!("{b}/mail/threads?folder=inbox")).await["threads"].as_array().unwrap().clone()
}

#[tokio::test]
async fn drafts_crud_and_reply_drafts() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;

    // Create (with a half-typed address: a draft isn't validated like a send).
    let (st, v) = post(&ana, format!("{b}/mail/drafts"), json!({"to": ["bruno@rustmail.test", "a-medias"], "subject": "Propuesta", "text": "Hola", "html": "<p>Hola<script>alert(1)</script></p>"})).await;
    assert_eq!(st, 200, "{v}");
    let d = &v["draft"];
    let id = d["id"].as_str().unwrap().to_string();
    assert_eq!(d["status"], "draft");
    assert_eq!(d["to"], json!(["bruno@rustmail.test", "a-medias"]));
    assert!(!d["html"].as_str().unwrap().contains("script"), "the HTML is sanitized on save");

    // Read, list, count.
    assert_eq!(get(&ana, format!("{b}/mail/drafts/{id}")).await["draft"]["subject"], "Propuesta");
    assert_eq!(get(&ana, format!("{b}/mail/drafts")).await["drafts"].as_array().unwrap().len(), 1);
    assert_eq!(get(&ana, format!("{b}/mail/drafts/counts")).await, json!({"drafts": 1, "scheduled": 0}));

    // Update (autosave): replaces the content.
    let (st, v) = call(
        &ana,
        Method::PUT,
        format!("{b}/mail/drafts/{id}"),
        Some(json!({"to": ["bruno@rustmail.test"], "subject": "Propuesta Q1", "text": "Hola Bruno"})),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["draft"]["subject"], "Propuesta Q1");
    assert_eq!(v["draft"]["to"], json!(["bruno@rustmail.test"]));

    // Other people's drafts: invisible.
    assert_eq!(call(&bruno, Method::GET, format!("{b}/mail/drafts/{id}"), None).await.0, 404);
    assert_eq!(call(&bruno, Method::PUT, format!("{b}/mail/drafts/{id}"), Some(json!({}))).await.0, 404);
    assert_eq!(call(&bruno, Method::DELETE, format!("{b}/mail/drafts/{id}"), None).await.0, 404);
    assert!(get(&bruno, format!("{b}/mail/drafts")).await["drafts"].as_array().unwrap().is_empty());

    // Send now (no delay): it goes out and the draft disappears.
    let (st, v) = post(&ana, format!("{b}/mail/drafts/{id}/send"), json!({"delay_seconds": 0})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["status"], "sent");
    app.drain().await;
    assert_eq!(call(&ana, Method::GET, format!("{b}/mail/drafts/{id}"), None).await.0, 404);
    let threads = inbox(&bruno, b).await;
    assert_eq!(threads[0]["subject"], "Propuesta Q1");

    // Reply draft: stays linked to the thread and is found by thread_id.
    let tid = threads[0]["id"].as_str().unwrap().to_string();
    let mid = get(&bruno, format!("{b}/mail/threads/{tid}")).await["messages"][0]["id"].as_str().unwrap().to_string();
    let (st, v) = post(
        &bruno,
        format!("{b}/mail/drafts"),
        json!({"to": ["ana@rustmail.test"], "subject": "Re: Propuesta Q1", "text": "Lo miro", "reply_to_message_id": mid}),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    let rid = v["draft"]["id"].as_str().unwrap().to_string();
    assert_eq!(v["draft"]["thread_id"], tid);
    let linked = get(&bruno, format!("{b}/mail/drafts?thread_id={tid}")).await;
    assert_eq!(linked["drafts"][0]["id"], rid);
    // Replying to someone else's message isn't allowed.
    assert_eq!(post(&ana, format!("{b}/mail/drafts"), json!({"reply_to_message_id": mid})).await.0, 400);
    // The sent reply lands in the same thread.
    assert_eq!(post(&bruno, format!("{b}/mail/drafts/{rid}/send"), json!({"delay_seconds": 0})).await.0, 200);
    app.drain().await;
    assert_eq!(get(&bruno, format!("{b}/mail/threads/{tid}")).await["messages"].as_array().unwrap().len(), 2);

    // Discard.
    let (_, v) = post(&ana, format!("{b}/mail/drafts"), json!({"subject": "Para tirar"})).await;
    let gone = v["draft"]["id"].as_str().unwrap().to_string();
    assert_eq!(call(&ana, Method::DELETE, format!("{b}/mail/drafts/{gone}"), None).await.0, 200);
    assert_eq!(get(&ana, format!("{b}/mail/drafts/counts")).await["drafts"], 0);

    // Sending an invalid draft: clear error and it stays in Drafts.
    let (_, v) = post(&ana, format!("{b}/mail/drafts"), json!({"to": ["nadie@rustmail.test"], "subject": "x"})).await;
    let bad = v["draft"]["id"].as_str().unwrap().to_string();
    let (st, v) = post(&ana, format!("{b}/mail/drafts/{bad}/send"), json!({})).await;
    assert_eq!(st, 400);
    assert!(v["error"].as_str().unwrap().contains("doesn't exist"), "{v}");
    assert_eq!(get(&ana, format!("{b}/mail/drafts/{bad}")).await["draft"]["status"], "draft");
}

#[tokio::test]
async fn attachments_roundtrip_and_forward() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;

    // Multipart (two files at once) and JSON in base64.
    let pdf: Vec<u8> = (0..50_000u32).map(|i| (i % 251) as u8).collect();
    let form = multipart::Form::new()
        .part("file", multipart::Part::bytes(pdf.clone()).file_name("presupuesto ñ.pdf").mime_str("application/pdf").unwrap())
        .part("file", multipart::Part::bytes(b"a,b\n1,2\n".to_vec()).file_name("datos.csv").mime_str("text/csv").unwrap());
    let r = ana.post(format!("{b}/mail/uploads")).multipart(form).send().await.unwrap();
    assert_eq!(r.status(), 200);
    let v: Value = r.json().await.unwrap();
    let ups = v["uploads"].as_array().unwrap();
    assert_eq!(ups.len(), 2);
    assert_eq!(ups[0]["filename"], "presupuesto ñ.pdf");
    assert_eq!(ups[0]["size"], 50_000);
    assert_eq!(ups[0]["content_type"], "application/pdf");
    let (pdf_id, csv_id) = (ups[0]["id"].as_str().unwrap().to_string(), ups[1]["id"].as_str().unwrap().to_string());
    let (st, v) =
        post(&ana, format!("{b}/mail/uploads"), json!({"filename": "notas.txt", "content_type": "text/plain", "data": "SG9sYSBCcnVubw=="}))
            .await;
    assert_eq!(st, 200, "{v}");
    let txt_id = v["uploads"][0]["id"].as_str().unwrap().to_string();
    // What was uploaded can be downloaded again; nobody else can.
    let back = ana.get(format!("{b}/mail/uploads/{txt_id}")).send().await.unwrap();
    assert_eq!(back.bytes().await.unwrap().as_ref(), b"Hola Bruno");
    assert_eq!(bruno.get(format!("{b}/mail/uploads/{txt_id}")).send().await.unwrap().status(), 404);
    // Size limit (max_message_bytes = 1 MiB in the tests).
    let big = multipart::Form::new().part("file", multipart::Part::bytes(vec![0u8; 1024 * 1024 + 10]).file_name("grande.bin"));
    let st = ana.post(format!("{b}/mail/uploads")).multipart(big).send().await.unwrap().status();
    assert_eq!(st, 413);
    // Remove an uploaded attachment.
    assert_eq!(call(&ana, Method::DELETE, format!("{b}/mail/uploads/{csv_id}"), None).await.0, 200);
    // A draft can't point to files that don't exist or aren't mine.
    assert_eq!(post(&bruno, format!("{b}/mail/drafts"), json!({"attachments": [pdf_id]})).await.0, 400);

    // Draft with attachments → send.
    let (st, v) = post(&ana, format!("{b}/mail/drafts"), json!({"to": ["bruno@rustmail.test"], "subject": "Presupuesto", "text": "Adjunto el presupuesto.", "html": "<p>Adjunto el <b>presupuesto</b>.</p>", "attachments": [pdf_id, txt_id]})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["draft"]["attachments"].as_array().unwrap().len(), 2);
    let id = v["draft"]["id"].as_str().unwrap();
    let (st, v) = post(&ana, format!("{b}/mail/drafts/{id}/send"), json!({"delay_seconds": 0})).await;
    assert_eq!(st, 200, "{v}");
    app.drain().await;

    // Bruno gets it with both attachments and downloads the PDF intact.
    let t = &inbox(&bruno, b).await[0];
    assert_eq!(t["has_attachments"], true);
    let thread = get(&bruno, format!("{b}/mail/threads/{}", t["id"].as_str().unwrap())).await;
    let m = &thread["messages"][0];
    assert!(m["html_body"].as_str().unwrap().contains("<b>presupuesto</b>"));
    assert_eq!(m["text_body"].as_str().unwrap().trim(), "Adjunto el presupuesto.");
    let atts = m["attachments"].as_array().unwrap();
    assert_eq!(atts.len(), 2);
    assert_eq!(atts[0]["filename"], "presupuesto ñ.pdf");
    assert_eq!(atts[1]["filename"], "notas.txt");
    let mid = m["id"].as_str().unwrap().to_string();
    let dl = bruno.get(format!("{b}/mail/messages/{mid}/attachments/0")).send().await.unwrap();
    assert_eq!(dl.status(), 200);
    assert_eq!(dl.bytes().await.unwrap().as_ref(), pdf.as_slice());
    // Ana's copy in Sent has them too.
    let sent = get(&ana, format!("{b}/mail/threads?folder=sent")).await;
    assert_eq!(sent["threads"][0]["has_attachments"], true);
    // After sending, the uploaded files are no longer listed as pending.
    assert_eq!(ana.get(format!("{b}/mail/uploads/{pdf_id}")).send().await.unwrap().status(), 404);

    // Forward with the original attachments: they are copied as Bruno's uploaded files.
    let (st, v) = post(&bruno, format!("{b}/mail/uploads/from-message"), json!({"message_id": mid, "index": 0})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["upload"]["filename"], "presupuesto ñ.pdf");
    let fwd = v["upload"]["id"].as_str().unwrap().to_string();
    assert_eq!(bruno.get(format!("{b}/mail/uploads/{fwd}")).send().await.unwrap().bytes().await.unwrap().as_ref(), pdf.as_slice());
    assert_eq!(post(&ana, format!("{b}/mail/uploads/from-message"), json!({"message_id": mid, "index": 0})).await.0, 404);
    // And also through /mail/send directly.
    let (st, v) = post(
        &bruno,
        format!("{b}/mail/send"),
        json!({"to": ["ana@rustmail.test"], "subject": "Fwd: Presupuesto", "text": "Te lo reenvío", "attachments": [fwd]}),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    app.drain().await;
    let at = &inbox(&ana, b).await[0];
    let am = &get(&ana, format!("{b}/mail/threads/{}", at["id"].as_str().unwrap())).await["messages"][0];
    assert_eq!(am["attachments"][0]["size"], 50_000);
}

#[tokio::test]
async fn signatures_templates_and_settings() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;

    let s = get(&ana, format!("{b}/mail/compose/settings")).await;
    assert_eq!(s["undo_seconds"], 5);
    assert_eq!(s["default_signature_new"], Value::Null);

    // Signatures: sanitized HTML, derived text; the first one becomes the default.
    let (st, v) = post(
        &ana,
        format!("{b}/mail/signatures"),
        json!({"name": "Trabajo", "html": "<div><b>Ana Ventas</b></div><div>RustMail &amp; Co<img src=x onerror=alert(1)></div>"}),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    let work = v["signature"]["id"].as_str().unwrap().to_string();
    assert!(!v["signature"]["html"].as_str().unwrap().contains("onerror"));
    assert_eq!(v["signature"]["text"], "Ana Ventas\nRustMail & Co");
    let (_, v) = post(&ana, format!("{b}/mail/signatures"), json!({"name": "Breve", "html": "<p>— Ana</p>", "text": "-- Ana"})).await;
    let short = v["signature"]["id"].as_str().unwrap().to_string();
    let list = get(&ana, format!("{b}/mail/signatures")).await;
    assert_eq!(list["signatures"].as_array().unwrap().len(), 2);
    assert_eq!(list["default_signature_new"], work);
    assert_eq!(list["default_signature_reply"], work);
    assert_eq!(post(&ana, format!("{b}/mail/signatures"), json!({"name": " ", "html": "x"})).await.0, 400);

    // Preferences: a different signature for replies, no signature for new messages and 10 s to undo.
    let (st, v) = call(
        &ana,
        Method::PUT,
        format!("{b}/mail/compose/settings"),
        Some(json!({"undo_seconds": 10, "default_signature_reply": short, "default_signature_new": null})),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    let s = get(&ana, format!("{b}/mail/compose/settings")).await;
    assert_eq!(
        (s["undo_seconds"].clone(), s["default_signature_new"].clone(), s["default_signature_reply"].clone()),
        (json!(10), Value::Null, json!(short))
    );
    assert_eq!(call(&ana, Method::PUT, format!("{b}/mail/compose/settings"), Some(json!({"undo_seconds": 7}))).await.0, 400);
    assert_eq!(
        call(&ana, Method::PUT, format!("{b}/mail/compose/settings"), Some(json!({"default_signature_new": "sig_ajena"}))).await.0,
        404
    );

    // Edit and delete a signature: once deleted it's no longer the default.
    let (st, v) = call(&ana, Method::PATCH, format!("{b}/mail/signatures/{short}"), Some(json!({"name": "Corta"}))).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["signature"]["text"], "-- Ana");
    assert_eq!(call(&ana, Method::DELETE, format!("{b}/mail/signatures/{short}"), None).await.0, 200);
    assert_eq!(get(&ana, format!("{b}/mail/compose/settings")).await["default_signature_reply"], Value::Null);

    // Templates: create, rename (no duplicates), delete.
    let (st, v) = post(
        &ana,
        format!("{b}/mail/templates"),
        json!({"name": "Gracias", "subject": "Gracias por tu interés", "html": "<p>Gracias por escribirnos.</p>"}),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    let tpl = v["template"]["id"].as_str().unwrap().to_string();
    assert_eq!(v["template"]["text"], "Gracias por escribirnos.");
    assert_eq!(post(&ana, format!("{b}/mail/templates"), json!({"name": "Gracias", "html": "<p>otra</p>"})).await.0, 409);
    let (_, v) = post(&ana, format!("{b}/mail/templates"), json!({"name": "Precios", "html": "<p>Tarifas</p>"})).await;
    let other = v["template"]["id"].as_str().unwrap().to_string();
    assert_eq!(call(&ana, Method::PATCH, format!("{b}/mail/templates/{other}"), Some(json!({"name": "Gracias"}))).await.0, 409);
    let (st, v) = call(&ana, Method::PATCH, format!("{b}/mail/templates/{tpl}"), Some(json!({"name": "Agradecimiento"}))).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["template"]["subject"], "Gracias por tu interés");
    assert_eq!(call(&ana, Method::DELETE, format!("{b}/mail/templates/{other}"), None).await.0, 200);
    let list = get(&ana, format!("{b}/mail/templates")).await;
    assert_eq!(list["templates"].as_array().unwrap().len(), 1);
    assert_eq!(list["templates"][0]["name"], "Agradecimiento");

    // Contacts: users in the organization and correspondents.
    let c = get(&ana, format!("{b}/mail/contacts?q=bru")).await;
    assert_eq!(c["contacts"][0]["email"], "bruno@rustmail.test");
    assert_eq!(c["contacts"][0]["name"], "Bruno Soporte");
    let me = get(&ana, format!("{b}/mail/contacts?q=ana")).await;
    assert!(me["contacts"].as_array().unwrap().iter().all(|x| x["email"] != "ana@rustmail.test"), "it doesn't suggest me");
}

#[tokio::test]
async fn undo_send_cancels_and_reopens() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;

    let (_, v) =
        post(&ana, format!("{b}/mail/drafts"), json!({"to": ["bruno@rustmail.test"], "subject": "Ups", "text": "Me equivoqué"})).await;
    let id = v["draft"]["id"].as_str().unwrap().to_string();
    // Without a delay: it uses the preference (5 s by default).
    let (st, v) = post(&ana, format!("{b}/mail/drafts/{id}/send"), json!({})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["status"], "scheduled");
    assert_eq!(v["schedule_kind"], "undo");
    let at = v["send_at"].as_i64().unwrap();
    assert!(at >= util::now() + 3 && at <= util::now() + 6);
    // While it's on its way: it isn't edited, isn't resent and doesn't show in Drafts or Scheduled.
    assert_eq!(call(&ana, Method::PUT, format!("{b}/mail/drafts/{id}"), Some(json!({"subject": "otro"}))).await.0, 409);
    assert_eq!(post(&ana, format!("{b}/mail/drafts/{id}/send"), json!({})).await.0, 409);
    assert_eq!(get(&ana, format!("{b}/mail/drafts/counts")).await, json!({"drafts": 0, "scheduled": 0}));
    app.drain().await;
    assert!(inbox(&bruno, b).await.is_empty(), "it hasn't gone out yet");

    // Undo: it becomes a draft again with its content.
    let (st, v) = post(&ana, format!("{b}/mail/drafts/{id}/cancel"), json!({})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["draft"]["status"], "draft");
    assert_eq!(v["draft"]["subject"], "Ups");
    app.time_travel().await;
    app.drain().await;
    assert!(inbox(&bruno, b).await.is_empty(), "cancelado: nunca sale");

    // Fixed and sent again with 10 s: when it's due, it goes out and the draft disappears.
    call(
        &ana,
        Method::PUT,
        format!("{b}/mail/drafts/{id}"),
        Some(json!({"to": ["bruno@rustmail.test"], "subject": "Bien", "text": "Ahora sí"})),
    )
    .await;
    let (_, v) = post(&ana, format!("{b}/mail/drafts/{id}/send"), json!({"delay_seconds": 10})).await;
    assert_eq!(v["status"], "scheduled");
    app.time_travel().await;
    app.drain().await;
    let t = inbox(&bruno, b).await;
    assert_eq!(t.len(), 1);
    assert_eq!(t[0]["subject"], "Bien");
    assert_eq!(call(&ana, Method::GET, format!("{b}/mail/drafts/{id}"), None).await.0, 404);
    // Already sent: undo is too late.
    assert_eq!(post(&ana, format!("{b}/mail/drafts/{id}/cancel"), json!({})).await.0, 409);
    assert_eq!(post(&ana, format!("{b}/mail/drafts/{id}/send"), json!({"delay_seconds": 99})).await.0, 404);
}

#[tokio::test]
async fn scheduled_send_runs_at_time() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;

    let (_, v) = post(
        &ana,
        format!("{b}/mail/drafts"),
        json!({"to": ["bruno@rustmail.test"], "subject": "Buenos días", "text": "Para mañana a las 8"}),
    )
    .await;
    let id = v["draft"]["id"].as_str().unwrap().to_string();
    // Out-of-range dates.
    assert_eq!(post(&ana, format!("{b}/mail/drafts/{id}/send"), json!({"send_at": util::now() + 10})).await.0, 400);
    assert_eq!(post(&ana, format!("{b}/mail/drafts/{id}/send"), json!({"send_at": util::now() + 400 * 86400})).await.0, 400);
    let when = util::now() + 3600;
    let (st, v) = post(&ana, format!("{b}/mail/drafts/{id}/send"), json!({"send_at": when})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!((v["schedule_kind"].clone(), v["send_at"].clone()), (json!("later"), json!(when)));
    let job_run_at: i64 = sqlx::query_scalar("SELECT run_at FROM jobs WHERE kind = 'scheduled_send'").fetch_one(&app.db).await.unwrap();
    assert_eq!(job_run_at, when, "the queue has it at the requested time");

    // In Scheduled, not in Drafts.
    let sched = get(&ana, format!("{b}/mail/drafts?status=scheduled")).await;
    assert_eq!(sched["drafts"][0]["id"], id);
    assert_eq!(sched["drafts"][0]["send_at"], when);
    assert_eq!(get(&ana, format!("{b}/mail/drafts/counts")).await, json!({"drafts": 0, "scheduled": 1}));
    app.drain().await;
    assert!(inbox(&bruno, b).await.is_empty(), "it doesn't go out before the time");

    // The time comes.
    app.time_travel().await;
    app.drain().await;
    let t = inbox(&bruno, b).await;
    assert_eq!(t[0]["subject"], "Buenos días");
    assert_eq!(get(&ana, format!("{b}/mail/drafts/counts")).await, json!({"drafts": 0, "scheduled": 0}));
    let status: String = sqlx::query_scalar("SELECT status FROM jobs WHERE kind = 'scheduled_send'").fetch_one(&app.db).await.unwrap();
    assert_eq!(status, "done");

    // Scheduled and then canceled: it goes back to Drafts and the job is canceled.
    let (_, v) = post(&ana, format!("{b}/mail/drafts"), json!({"to": ["bruno@rustmail.test"], "subject": "Lunes", "text": "x"})).await;
    let id2 = v["draft"]["id"].as_str().unwrap().to_string();
    post(&ana, format!("{b}/mail/drafts/{id2}/send"), json!({"send_at": util::now() + 7200})).await;
    let (st, v) = post(&ana, format!("{b}/mail/drafts/{id2}/cancel"), json!({})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(get(&ana, format!("{b}/mail/drafts/counts")).await, json!({"drafts": 1, "scheduled": 0}));
    app.time_travel().await;
    app.drain().await;
    assert_eq!(inbox(&bruno, b).await.len(), 1, "the canceled one doesn't go out");
    // Deleting a scheduled message also cancels its sending.
    post(&ana, format!("{b}/mail/drafts/{id2}/send"), json!({"send_at": util::now() + 7200})).await;
    assert_eq!(call(&ana, Method::DELETE, format!("{b}/mail/drafts/{id2}"), None).await.0, 200);
    app.time_travel().await;
    app.drain().await;
    assert_eq!(inbox(&bruno, b).await.len(), 1);
}

#[tokio::test]
async fn send_as_alias_allowed_and_denied() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await; // first account: admin
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    assert_eq!(
        post(&ana, format!("{b}/admin/aliases"), json!({"address": "ventas@rustmail.test", "targets": ["ana@rustmail.test"]})).await.0,
        200
    );
    let (st, v) =
        post(&ana, format!("{b}/admin/aliases"), json!({"address": "soporte@rustmail.test", "targets": ["bruno@rustmail.test"]})).await;
    assert_eq!(st, 200, "{v}");
    let soporte = v["alias"]["id"].as_str().unwrap().to_string();

    let ids = get(&ana, format!("{b}/mail/identities")).await;
    let emails: Vec<&str> = ids["identities"].as_array().unwrap().iter().map(|i| i["email"].as_str().unwrap()).collect();
    assert_eq!(emails, ["ana@rustmail.test", "ventas@rustmail.test"]);
    assert_eq!(ids["identities"][0]["primary"], true);

    // Allowed: an alias that delivers mail to her.
    let (st, v) = post(
        &ana,
        format!("{b}/mail/send"),
        json!({"from": "Ventas@RustMail.test", "to": ["bruno@rustmail.test"], "subject": "Desde ventas", "text": "Hola"}),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    app.drain().await;
    let t = &inbox(&bruno, b).await[0];
    assert_eq!(t["participants"][0]["email"], "ventas@rustmail.test");
    assert_eq!(t["participants"][0]["name"], "Ana Ventas");
    // Denied: someone else's address or an alias that isn't hers.
    for from in ["bruno@rustmail.test", "soporte@rustmail.test", "jefe@externo.example"] {
        let (st, v) =
            post(&ana, format!("{b}/mail/send"), json!({"from": from, "to": ["bruno@rustmail.test"], "subject": "x", "text": "x"})).await;
        assert_eq!(st, 400, "{from}: {v}");
        assert!(v["error"].as_str().unwrap().contains("You can't send as"));
        assert_eq!(post(&ana, format!("{b}/mail/drafts"), json!({"from": from})).await.0, 400);
    }
    // In drafts and scheduled sends: if the alias stops being hers before the time, it goes back to Drafts with the reason.
    let (st, v) = post(
        &bruno,
        format!("{b}/mail/drafts"),
        json!({"from": "soporte@rustmail.test", "to": ["ana@rustmail.test"], "subject": "Soporte", "text": "x"}),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["draft"]["from"], "soporte@rustmail.test");
    let id = v["draft"]["id"].as_str().unwrap().to_string();
    assert_eq!(post(&bruno, format!("{b}/mail/drafts/{id}/send"), json!({"send_at": util::now() + 600})).await.0, 200);
    assert_eq!(call(&ana, Method::DELETE, format!("{b}/admin/aliases/{soporte}"), None).await.0, 200);
    app.time_travel().await;
    app.drain().await;
    let d = get(&bruno, format!("{b}/mail/drafts/{id}")).await;
    assert_eq!(d["draft"]["status"], "draft");
    assert!(d["draft"]["last_error"].as_str().unwrap().contains("You can't send as"), "{d}");
    assert!(inbox(&ana, b).await.is_empty());
}

async fn mcp(app: &App, token: &str, body: Value) -> Value {
    let r = reqwest::Client::new().post(format!("http://{}/mcp", app.addr)).bearer_auth(token).json(&body).send().await.unwrap();
    assert_eq!(r.status(), 200);
    r.json().await.unwrap()
}

#[tokio::test]
async fn api_keys_and_mcp_tools() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let key = |scope: &'static str| {
        let ana = ana.clone();
        let b = b.clone();
        async move {
            let (st, v) = post(&ana, format!("{b}/account/api-keys"), json!({"name": scope, "scope": scope})).await;
            assert_eq!(st, 200, "{v}");
            v["token"].as_str().unwrap().to_string()
        }
    };
    let read = key("read").await;
    let write = key("write").await;
    let anon = reqwest::Client::new();

    // Scopes: reading with read; writing needs write.
    assert_eq!(anon.get(format!("{b}/mail/drafts")).bearer_auth(&read).send().await.unwrap().status(), 200);
    assert_eq!(anon.get(format!("{b}/mail/signatures")).bearer_auth(&read).send().await.unwrap().status(), 200);
    assert_eq!(anon.post(format!("{b}/mail/drafts")).bearer_auth(&read).json(&json!({})).send().await.unwrap().status(), 403);
    assert_eq!(
        anon.post(format!("{b}/mail/uploads"))
            .bearer_auth(&read)
            .json(&json!({"filename": "a", "data": ""}))
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    assert_eq!(
        anon.post(format!("{b}/mail/drafts")).bearer_auth(&write).json(&json!({"subject": "Con clave"})).send().await.unwrap().status(),
        200
    );

    // MCP: tools visible by scope.
    let list = mcp(&app, &read, json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})).await;
    let names: Vec<&str> = list["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"list_drafts") && names.contains(&"list_scheduled"));
    assert!(!names.contains(&"schedule_email") && !names.contains(&"create_draft"));

    let call_tool =
        |name: &str, args: Value| json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": name, "arguments": args}});
    let r = mcp(&app, &write, call_tool("create_draft", json!({"to": ["bruno@rustmail.test"], "subject": "Borrador MCP", "text": "Hola"})))
        .await;
    assert_eq!(r["result"]["isError"], false, "{r}");
    let r = mcp(&app, &write, call_tool("list_drafts", json!({}))).await;
    let drafts = r["result"]["structuredContent"]["drafts"].as_array().unwrap().clone();
    assert_eq!(drafts.len(), 2);
    let mcp_draft = drafts.iter().find(|d| d["subject"] == "Borrador MCP").unwrap()["id"].as_str().unwrap().to_string();

    let at = chrono::DateTime::from_timestamp(util::now() + 86400, 0).unwrap().to_rfc3339();
    let r = mcp(
        &app,
        &write,
        call_tool("schedule_email", json!({"to": ["bruno@rustmail.test"], "subject": "Programado MCP", "text": "Mañana", "send_at": at})),
    )
    .await;
    assert_eq!(r["result"]["isError"], false, "{r}");
    let sid = r["result"]["structuredContent"]["draft_id"].as_str().unwrap().to_string();
    let r = mcp(&app, &read, call_tool("list_scheduled", json!({}))).await;
    assert_eq!(r["result"]["structuredContent"]["drafts"][0]["id"], sid);
    // Scheduling in the past: error and no orphan draft.
    let r = mcp(
        &app,
        &write,
        call_tool("schedule_email", json!({"to": ["bruno@rustmail.test"], "subject": "Tarde", "text": "x", "send_at": "2020-01-01 08:00"})),
    )
    .await;
    assert_eq!(r["result"]["isError"], true);
    let r = mcp(&app, &write, call_tool("cancel_scheduled", json!({"id": sid}))).await;
    assert_eq!(r["result"]["structuredContent"]["draft"]["status"], "draft", "{r}");
    assert_eq!(get(&ana, format!("{b}/mail/drafts/counts")).await, json!({"drafts": 3, "scheduled": 0}));

    let r = mcp(&app, &write, call_tool("send_draft", json!({"id": mcp_draft}))).await;
    assert_eq!(r["result"]["structuredContent"]["status"], "sent", "{r}");
    app.drain().await;
    assert_eq!(get(&ana, format!("{b}/mail/threads?folder=sent")).await["threads"][0]["subject"], "Borrador MCP");
}

#[tokio::test]
async fn mcp_send_with_alias_html_attachment_signature_and_labels() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    assert_eq!(
        post(&ana, format!("{b}/admin/aliases"), json!({"address": "ventas@rustmail.test", "targets": ["ana@rustmail.test"]})).await.0,
        200
    );
    let (st, _) =
        post(&ana, format!("{b}/mail/signatures"), json!({"name": "Trabajo", "html": "<b>Ana</b> · Ventas", "text": "Ana · Ventas"})).await;
    assert_eq!(st, 200);
    let (_, v) = post(&ana, format!("{b}/account/api-keys"), json!({"name": "w", "scope": "write"})).await;
    let write = v["token"].as_str().unwrap().to_string();
    let call_tool =
        |name: &str, args: Value| json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": name, "arguments": args}});

    let r = mcp(&app, &write, call_tool("list_identities", json!({}))).await;
    let ids = r["result"]["structuredContent"]["identities"].as_array().unwrap();
    assert!(ids.iter().any(|i| i["email"] == "ventas@rustmail.test"), "{r}");

    // Sending with an alias, HTML, a base64 attachment and the default signature.
    let r = mcp(
        &app,
        &write,
        call_tool(
            "send_email",
            json!({
                "from": "ventas@rustmail.test", "to": ["bruno@rustmail.test"], "subject": "Propuesta MCP",
                "text": "Hola Bruno", "html": "<p>Hola <i>Bruno</i></p>",
                "attachments": [{"filename": "nota.txt", "content_type": "text/plain", "data_base64": "aG9sYQ=="}]
            }),
        ),
    )
    .await;
    assert_eq!(r["result"]["isError"], false, "{r}");
    app.drain().await;
    let threads = get(&bruno, format!("{b}/mail/threads?folder=inbox")).await;
    let t = threads["threads"].as_array().unwrap().iter().find(|t| t["subject"] == "Propuesta MCP").expect("arrived").clone();
    let full = get(&bruno, format!("{b}/mail/threads/{}", t["id"].as_str().unwrap())).await;
    let m = &full["messages"][0];
    assert_eq!(m["from"]["email"], "ventas@rustmail.test", "{m}");
    assert_eq!(m["attachments"][0]["filename"], "nota.txt", "{m}");
    let html = m["html_body"].as_str().unwrap_or_default();
    assert!(html.contains("<i>Bruno</i>") && html.contains("<b>Ana</b>"), "{html}");
    assert!(m["text_body"].as_str().unwrap_or_default().replace("\r\n", "\n").contains("-- \nAna · Ventas"), "{m}");

    // No signature if requested.
    let r = mcp(
        &app,
        &write,
        call_tool("send_email", json!({"to": ["bruno@rustmail.test"], "subject": "Sin firma", "text": "solo esto", "signature": false})),
    )
    .await;
    assert_eq!(r["result"]["isError"], false, "{r}");

    // mark_thread: important and labels; snoozed/important as folders.
    let (_, l) = post(&ana, format!("{b}/mail/labels"), json!({"name": "Clientes"})).await;
    let label = l["label"]["id"].as_str().unwrap().to_string();
    let sent = get(&ana, format!("{b}/mail/threads?folder=sent")).await;
    let tid =
        sent["threads"].as_array().unwrap().iter().find(|t| t["subject"] == "Propuesta MCP").unwrap()["id"].as_str().unwrap().to_string();
    let r = mcp(&app, &write, call_tool("mark_thread", json!({"thread_ids": [tid], "action": "important"}))).await;
    assert_eq!(r["result"]["isError"], false, "{r}");
    let r = mcp(&app, &write, call_tool("list_threads", json!({"folder": "important"}))).await;
    assert!(r["result"]["structuredContent"]["threads"].as_array().unwrap().iter().any(|t| t["id"] == tid.as_str()), "{r}");
    let r = mcp(&app, &write, call_tool("mark_thread", json!({"thread_ids": [tid], "action": "add_label"}))).await;
    assert_eq!(r["result"]["isError"], true, "without label_id it must fail: {r}");
    let r = mcp(&app, &write, call_tool("mark_thread", json!({"thread_ids": [tid], "action": "add_label", "label_id": label}))).await;
    assert_eq!(r["result"]["isError"], false, "{r}");
    let r = mcp(&app, &write, call_tool("list_threads", json!({"label": label}))).await;
    assert_eq!(r["result"]["structuredContent"]["threads"][0]["id"], tid.as_str(), "{r}");
    let r = mcp(&app, &write, call_tool("list_threads", json!({"folder": "snoozed"}))).await;
    assert_eq!(r["result"]["isError"], false, "{r}");
}
