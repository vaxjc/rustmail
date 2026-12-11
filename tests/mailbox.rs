//! Mailbox management end to end: preferences, labels, filters on receipt, blocking, forwarding with
//! confirmation, auto-reply, snooze, mute and "Important".

use rustmail::{
    api::{self, AppState, HttpConfig},
    auth::NoAuth,
    blob::{BlobStore, FsBlobStore},
    db::{self, Db},
    events::Events,
    ingest::{self, Ingestor},
    queue::Queue,
    rules,
    smtp::{INBOUND_JOB, InboundJob, InboundRecipient},
    users, util,
};
use serde_json::{Value, json};
use std::sync::Arc;

struct App {
    base: String,
    db: Db,
    queue: Queue,
    ing: Ingestor,
    events: Events,
    _dir: (tempfile::TempDir, rustmail::db::testing::TestDb),
}

async fn start() -> App {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let dir = tempfile::tempdir().unwrap();
    let tdb = db::testing::new().await;
    let db = tdb.pool.clone();
    users::create_user(&db, "ana@rustmail.test", "Ana Ventas", "clave-segura-1").await.unwrap();
    users::create_user(&db, "bruno@rustmail.test", "Bruno", "clave-segura-2").await.unwrap();
    let blobs: Arc<dyn BlobStore> = Arc::new(FsBlobStore::new(dir.path().join("blobs")));
    let events = Events::default();
    let ing = Ingestor::new(db.clone(), blobs, Arc::new(NoAuth), events.clone());
    let queue = Queue::new(db.clone());
    let state = AppState::new(
        db.clone(),
        ing.clone(),
        queue.clone(),
        events.clone(),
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
    App { base: format!("http://{addr}/api"), db, queue, ing, events, _dir: (dir, tdb) }
}

impl App {
    /// Processes the queue. External sends fail (no relay) and stay queued with a deferred retry.
    async fn drain(&self) {
        while ingest::run_once(&self.queue, &self.ing).await.unwrap() {}
    }

    async fn login(&self, email: &str, password: &str) -> reqwest::Client {
        let c = reqwest::Client::builder().cookie_store(true).build().unwrap();
        let r = c.post(format!("{}/auth/login", self.base)).json(&json!({"email": email, "password": password})).send().await.unwrap();
        assert_eq!(r.status(), 200, "login {email}");
        c
    }

    /// Delivers a raw MIME message from outside to `to`'s mailbox.
    async fn receive(&self, to: &str, envelope_from: &str, raw: &str) {
        let u = users::user_by_email(&self.db, to).await.unwrap().unwrap();
        let key = self.ing.blobs.put(raw.as_bytes()).await.unwrap();
        let job = InboundJob {
            blob_key: key,
            size: raw.len(),
            remote_ip: "192.0.2.10".into(),
            helo: "mail.example".into(),
            envelope_from: envelope_from.into(),
            recipients: vec![InboundRecipient { address: to.into(), mailbox_id: u.mailbox_id }],
            received_at: util::now(),
            trusted: false,
        };
        self.queue.enqueue(INBOUND_JOB, &job).await.unwrap();
        self.drain().await;
    }

    /// Pending outbound (relay) jobs: (recipients, MIME).
    async fn outbound(&self) -> Vec<(Vec<String>, String)> {
        let rows: Vec<(String,)> =
            sqlx::query_as("SELECT payload FROM jobs WHERE kind = 'outbound' ORDER BY created_at, seq").fetch_all(&self.db).await.unwrap();
        let mut out = Vec::new();
        for (p,) in rows {
            let v: Value = serde_json::from_str(&p).unwrap();
            let raw = self.ing.blobs.get(v["blob_key"].as_str().unwrap()).await.unwrap();
            let rcpts = v["recipients"].as_array().unwrap().iter().map(|r| r.as_str().unwrap().to_string()).collect();
            out.push((rcpts, String::from_utf8_lossy(&raw).to_string()));
        }
        out
    }
}

fn mail(from: &str, subject: &str, extra: &str, body: &str) -> String {
    format!(
        "From: {from}\r\nTo: destino@rustmail.test\r\nSubject: {subject}\r\nMessage-ID: <{}@ejemplo.test>\r\n{extra}MIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n",
        util::new_id("m")
    )
}

async fn get(c: &reqwest::Client, url: String) -> Value {
    let r = c.get(&url).send().await.unwrap();
    assert!(r.status().is_success(), "GET {url} → {}", r.status());
    r.json().await.unwrap()
}

async fn send(c: &reqwest::Client, method: reqwest::Method, url: String, body: Value) -> (u16, Value) {
    let r = c.request(method, &url).json(&body).send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
}

async fn post(c: &reqwest::Client, url: String, body: Value) -> (u16, Value) {
    send(c, reqwest::Method::POST, url, body).await
}

async fn threads(c: &reqwest::Client, b: &str, query: &str) -> Vec<Value> {
    get(c, format!("{b}/mail/threads?{query}")).await["threads"].as_array().unwrap().clone()
}

fn subjects(t: &[Value]) -> Vec<String> {
    t.iter().map(|t| t["subject"].as_str().unwrap_or("").to_string()).collect()
}

#[tokio::test]
async fn prefs_roundtrip() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let p = get(&ana, format!("{b}/mail/prefs")).await;
    assert_eq!(p["prefs"]["page_size"], 50);
    assert_eq!(p["prefs"]["conversation_view"], true);
    assert_eq!(p["prefs"]["reading_pane"], "none");

    let (st, v) = send(
        &ana,
        reqwest::Method::PUT,
        format!("{b}/mail/prefs"),
        json!({"page_size": 25, "density": "compact", "reading_pane": "right", "inbox_type": "unread_first", "keyboard_shortcuts": false}),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    let p = get(&ana, format!("{b}/mail/prefs")).await["prefs"].clone();
    assert_eq!((p["page_size"].as_i64(), p["density"].as_str(), p["reading_pane"].as_str()), (Some(25), Some("compact"), Some("right")));
    assert_eq!(p["inbox_type"], "unread_first");
    assert_eq!(p["keyboard_shortcuts"], false);
    assert_eq!(p["show_snippets"], true, "what isn't sent is kept");

    assert_eq!(send(&ana, reqwest::Method::PUT, format!("{b}/mail/prefs"), json!({"page_size": 33})).await.0, 400);
    assert_eq!(send(&ana, reqwest::Method::PUT, format!("{b}/mail/prefs"), json!({"density": "enorme"})).await.0, 400);
    assert_eq!(send(&ana, reqwest::Method::PUT, format!("{b}/mail/prefs"), json!({"inventada": 1})).await.0, 400);
    // They're per user.
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    assert_eq!(get(&bruno, format!("{b}/mail/prefs")).await["prefs"]["page_size"], 50);
}

/// Inbox tabs: a notification-like message lands in Notifications, a newsletter in Promotions and a
/// person's mail in Primary; listings and unread counts agree, including with the Notifications tab off.
#[tokio::test]
async fn inbox_tabs_with_notifications() {
    let app = start().await;
    let b = &app.base;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    let to = "bruno@rustmail.test";
    app.receive(
        to,
        "",
        &mail(
            "Tienda <no-reply@tienda.example>",
            "Tu pedido 1234 ha salido",
            "Auto-Submitted: auto-generated\r\nList-Unsubscribe: <https://tienda.example/u>\r\n",
            "Seguimiento: 1Z999",
        ),
    )
    .await;
    app.receive(
        to,
        "bounce@github.example",
        &mail(
            "notifications@github.example",
            "[org/repo] PR #42",
            "X-GitHub-Reason: review_requested\r\nList-Unsubscribe: <https://github.example/u>\r\nList-Id: <repo.org.github.example>\r\n",
            "Review",
        ),
    )
    .await;
    app.receive(
        to,
        "news@tienda.example",
        &mail("news@tienda.example", "Rebajas", "List-Unsubscribe: <https://tienda.example/u>\r\nX-Campaign: rebajas\r\n", "30%"),
    )
    .await;
    app.receive(to, "luis@amigo.example", &mail("Luis <luis@amigo.example>", "Cena", "", "¿Quedamos?")).await;

    let notifications = threads(&bruno, b, "folder=inbox&category=notifications").await;
    let mut got = subjects(&notifications);
    got.sort();
    assert_eq!(got, ["Tu pedido 1234 ha salido", "[org/repo] PR #42"]);
    assert!(notifications.iter().all(|t| t["category"] == "notifications"));
    assert_eq!(subjects(&threads(&bruno, b, "folder=inbox&category=promotions").await), ["Rebajas"]);
    assert_eq!(subjects(&threads(&bruno, b, "folder=inbox&category=primary").await), ["Cena"]);
    assert_eq!(threads(&bruno, b, "folder=inbox").await.len(), 4, "without a category, every tab");
    assert_eq!(bruno.get(format!("{b}/mail/threads?folder=inbox&category=social")).send().await.unwrap().status(), 400);

    let c = get(&bruno, format!("{b}/mail/counts")).await;
    assert_eq!(
        (c["inbox_unread"].as_i64(), c["primary_unread"].as_i64(), c["promotions_unread"].as_i64(), c["notifications_unread"].as_i64()),
        (Some(4), Some(1), Some(1), Some(2)),
        "{c}"
    );

    // Reading a notification lowers only its tab's count.
    let tid = notifications[0]["id"].as_str().unwrap().to_string();
    let thread = get(&bruno, format!("{b}/mail/threads/{tid}")).await;
    let mid = thread["messages"][0]["id"].as_str().unwrap().to_string();
    let (st, v) = send(&bruno, reqwest::Method::PATCH, format!("{b}/mail/messages/{mid}"), json!({"is_read": true})).await;
    assert_eq!(st, 200, "{v}");
    let c = get(&bruno, format!("{b}/mail/counts")).await;
    assert_eq!((c["primary_unread"].as_i64(), c["notifications_unread"].as_i64()), (Some(1), Some(1)), "{c}");

    // Notifications tab off: that mail shows (and counts) in Primary again.
    assert_eq!(get(&bruno, format!("{b}/mail/prefs")).await["prefs"]["notifications_tab"], true);
    let (st, v) = send(&bruno, reqwest::Method::PUT, format!("{b}/mail/prefs"), json!({"notifications_tab": false})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(threads(&bruno, b, "folder=inbox&category=primary").await.len(), 3);
    let c = get(&bruno, format!("{b}/mail/counts")).await;
    assert_eq!((c["primary_unread"].as_i64(), c["notifications_unread"].as_i64()), (Some(2), Some(1)), "{c}");
}

#[tokio::test]
async fn nested_labels_rename_and_delete() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let (st, v) = post(&ana, format!("{b}/mail/labels"), json!({"name": " Clientes / Facturas ", "color": "#0D9488"})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["label"]["name"], "Clientes/Facturas");
    assert_eq!(v["label"]["color"], "#0d9488");
    let child = v["label"]["id"].as_str().unwrap().to_string();
    let labels = get(&ana, format!("{b}/mail/labels")).await["labels"].as_array().unwrap().clone();
    let names: Vec<&str> = labels.iter().map(|l| l["name"].as_str().unwrap()).collect();
    assert_eq!(names, vec!["Clientes", "Clientes/Facturas"], "the parent is created automatically");
    let parent = labels[0]["id"].as_str().unwrap().to_string();
    assert_eq!(post(&ana, format!("{b}/mail/labels"), json!({"name": "a//b"})).await.0, 400);
    assert_eq!(post(&ana, format!("{b}/mail/labels"), json!({"name": "X", "color": "red"})).await.0, 400);
    assert_eq!(post(&ana, format!("{b}/mail/labels"), json!({"name": "Clientes"})).await.0, 409);

    // Renaming the parent carries the children along; visibility and color.
    let (st, v) =
        send(&ana, reqwest::Method::PATCH, format!("{b}/mail/labels/{parent}"), json!({"name": "Cuentas", "visibility": "unread"})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["label"]["visibility"], "unread");
    let names: Vec<String> = get(&ana, format!("{b}/mail/labels")).await["labels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["name"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(names, vec!["Cuentas", "Cuentas/Facturas"]);
    assert_eq!(
        send(&ana, reqwest::Method::PATCH, format!("{b}/mail/labels/{parent}"), json!({"name": "Cuentas/Facturas/Dentro"})).await.0,
        400,
        "not inside itself"
    );
    let (st, v) = send(&ana, reqwest::Method::PATCH, format!("{b}/mail/labels/{child}"), json!({"color": null})).await;
    assert_eq!(st, 200);
    assert_eq!(v["label"]["color"], Value::Null);
    // Bruno can't touch Ana's.
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    assert_eq!(send(&bruno, reqwest::Method::PATCH, format!("{b}/mail/labels/{parent}"), json!({"name": "Mía"})).await.0, 404);

    // Deleting the parent also deletes the sublabel.
    assert_eq!(ana.delete(format!("{b}/mail/labels/{parent}")).send().await.unwrap().status(), 200);
    assert!(get(&ana, format!("{b}/mail/labels")).await["labels"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn filter_applied_at_ingest_with_label_and_archive() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let label = post(&ana, format!("{b}/mail/labels"), json!({"name": "Facturas"})).await.1["label"]["id"].as_str().unwrap().to_string();

    // Validation: no criteria, no actions or forwarding to an unconfirmed address → 400.
    assert_eq!(post(&ana, format!("{b}/mail/filters"), json!({"criteria": {}, "actions": {"archive": true}})).await.0, 400);
    assert_eq!(post(&ana, format!("{b}/mail/filters"), json!({"criteria": {"from": "x"}, "actions": {}})).await.0, 400);
    assert_eq!(
        post(&ana, format!("{b}/mail/filters"), json!({"criteria": {"from": "x"}, "actions": {"forward_to": "fuera@ejemplo.test"}}))
            .await
            .0,
        400
    );
    assert_eq!(
        post(&ana, format!("{b}/mail/filters"), json!({"criteria": {"from": "x"}, "actions": {"label_id": "lbl_ajena"}})).await.0,
        400
    );

    let (st, f) = post(
        &ana,
        format!("{b}/mail/filters"),
        json!({
            "criteria": {"from": "cliente.example", "subject": "factura"},
            "actions": {"archive": true, "label_id": label, "star": true, "mark_read": true, "important": true}
        }),
    )
    .await;
    assert_eq!(st, 200, "{f}");
    assert_eq!(get(&ana, format!("{b}/mail/filters")).await["filters"].as_array().unwrap().len(), 1);

    app.receive(
        "ana@rustmail.test",
        "marta@cliente.example",
        &mail("Marta <marta@cliente.example>", "Factura 2026-114", "", "Adjunto la factura."),
    )
    .await;
    app.receive("ana@rustmail.test", "marta@cliente.example", &mail("Marta <marta@cliente.example>", "Comida el viernes", "", "¿Vienes?"))
        .await;

    assert_eq!(subjects(&threads(&ana, b, "folder=inbox").await), vec!["Comida el viernes"], "the invoice skips the Inbox");
    let archived = threads(&ana, b, "folder=archive").await;
    assert_eq!(subjects(&archived), vec!["Factura 2026-114"]);
    let t = &archived[0];
    assert_eq!(t["labels"], json!([label]));
    assert_eq!(t["starred"], true);
    assert_eq!(t["unread"], false);
    assert_eq!(t["important"], true);
    assert_eq!(subjects(&threads(&ana, b, &format!("folder=all&label={label}")).await), vec!["Factura 2026-114"]);
    assert_eq!(subjects(&threads(&ana, b, "folder=important").await), vec!["Factura 2026-114"]);

    // Delete the filter: the next one is no longer archived.
    let id = f["filter"]["id"].as_str().unwrap();
    assert_eq!(ana.delete(format!("{b}/mail/filters/{id}")).send().await.unwrap().status(), 200);
    app.receive("ana@rustmail.test", "marta@cliente.example", &mail("Marta <marta@cliente.example>", "Factura 2026-115", "", "Otra."))
        .await;
    assert!(subjects(&threads(&ana, b, "folder=inbox").await).contains(&"Factura 2026-115".to_string()));
}

#[tokio::test]
async fn filter_apply_to_existing_and_preview() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    for (from, subject) in
        [("news@tienda.example", "Ofertas de invierno"), ("news@tienda.example", "Novedades"), ("marta@cliente.example", "Reunión")]
    {
        app.receive("ana@rustmail.test", from, &mail(from, subject, "", "texto")).await;
    }
    let (st, p) = post(&ana, format!("{b}/mail/filters/preview"), json!({"criteria": {"from": "tienda.example"}})).await;
    assert_eq!(st, 200, "{p}");
    assert_eq!(p["count"], 2);

    let (st, f) = post(
        &ana,
        format!("{b}/mail/filters"),
        json!({"criteria": {"from": "tienda.example"}, "actions": {"archive": true, "mark_read": true}, "apply_existing": true}),
    )
    .await;
    assert_eq!(st, 200, "{f}");
    assert_eq!(f["applied"], 2);
    assert_eq!(subjects(&threads(&ana, b, "folder=inbox").await), vec!["Reunión"]);
    let arch = threads(&ana, b, "folder=archive").await;
    assert_eq!(arch.len(), 2);
    assert!(arch.iter().all(|t| t["unread"] == false));

    // Edit the filter and apply it again (now to the trash).
    let id = f["filter"]["id"].as_str().unwrap();
    let (st, f2) = send(
        &ana,
        reqwest::Method::PATCH,
        format!("{b}/mail/filters/{id}"),
        json!({"criteria": {"from": "tienda.example", "subject": "ofertas"}, "actions": {"delete": true}, "apply_existing": true}),
    )
    .await;
    assert_eq!(st, 200, "{f2}");
    assert_eq!(f2["applied"], 1);
    assert_eq!(subjects(&threads(&ana, b, "folder=trash").await), vec!["Ofertas de invierno"]);
}

#[tokio::test]
async fn blocked_senders_go_to_spam() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    app.receive("ana@rustmail.test", "pesado@molesto.example", &mail("pesado@molesto.example", "Primero", "", "hola")).await;

    assert_eq!(post(&ana, format!("{b}/mail/blocked"), json!({"address": "no es correo"})).await.0, 400);
    assert_eq!(post(&ana, format!("{b}/mail/blocked"), json!({"address": "ana@rustmail.test"})).await.0, 400);
    let (st, v) = post(&ana, format!("{b}/mail/blocked"), json!({"address": "Pesado@Molesto.example", "move_existing": true})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["moved"], 1, "what was already there moves to Spam");
    assert_eq!(v["blocked"]["address"], "pesado@molesto.example");

    app.receive("ana@rustmail.test", "pesado@molesto.example", &mail("Pesado <pesado@molesto.example>", "Segundo", "", "hola otra vez"))
        .await;
    assert!(threads(&ana, b, "folder=inbox").await.is_empty());
    let mut spam = subjects(&threads(&ana, b, "folder=spam").await);
    spam.sort();
    assert_eq!(spam, vec!["Primero", "Segundo"]);

    // Whole domain.
    post(&ana, format!("{b}/mail/blocked"), json!({"address": "@spam.example"})).await;
    app.receive("ana@rustmail.test", "x@spam.example", &mail("x@spam.example", "Dominio", "", "z")).await;
    assert!(threads(&ana, b, "folder=inbox").await.is_empty());

    // A "never spam" filter beats the block.
    post(&ana, format!("{b}/mail/filters"), json!({"criteria": {"subject": "urgente"}, "actions": {"never_spam": true}})).await;
    app.receive("ana@rustmail.test", "x@spam.example", &mail("x@spam.example", "Urgente: contrato", "", "z")).await;
    assert_eq!(subjects(&threads(&ana, b, "folder=inbox").await), vec!["Urgente: contrato"]);

    // Unblock.
    let list = get(&ana, format!("{b}/mail/blocked")).await["blocked"].as_array().unwrap().clone();
    assert_eq!(list.len(), 2);
    let id = list.iter().find(|x| x["address"] == "pesado@molesto.example").unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(ana.delete(format!("{b}/mail/blocked/{id}")).send().await.unwrap().status(), 200);
    app.receive("ana@rustmail.test", "pesado@molesto.example", &mail("pesado@molesto.example", "Tercero", "", "hola")).await;
    assert!(subjects(&threads(&ana, b, "folder=inbox").await).contains(&"Tercero".to_string()));
}

#[tokio::test]
async fn vacation_replies_once_per_sender_and_never_to_bulk() {
    let app = start().await;
    let b = &app.base;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let now = util::now();

    // Turning it on without a message: error. Reversed range: error.
    assert_eq!(send(&bruno, reqwest::Method::PUT, format!("{b}/mail/vacation"), json!({"enabled": true})).await.0, 400);
    assert_eq!(
        send(
            &bruno,
            reqwest::Method::PUT,
            format!("{b}/mail/vacation"),
            json!({"enabled": true, "text": "x", "starts_at": now, "ends_at": now - 10})
        )
        .await
        .0,
        400
    );
    let (st, v) = send(
        &bruno,
        reqwest::Method::PUT,
        format!("{b}/mail/vacation"),
        json!({"enabled": true, "starts_at": now - 3600, "ends_at": now + 86400, "subject": "Fuera de la oficina",
               "html": "<p>Vuelvo el <b>lunes</b>.<script>alert(1)</script></p>"}),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["active"], true);
    assert!(!v["vacation"]["html"].as_str().unwrap().contains("script"), "HTML saneado");
    assert_eq!(v["vacation"]["text"], "Vuelvo el lunes.");

    // External: one reply through the relay, with RFC 3834 headers.
    app.receive("bruno@rustmail.test", "cliente@fuera.example", &mail("Cliente <cliente@fuera.example>", "Pedido", "", "¿Hay stock?"))
        .await;
    let out = app.outbound().await;
    assert_eq!(out.len(), 1, "one reply");
    assert_eq!(out[0].0, vec!["cliente@fuera.example"]);
    let raw = &out[0].1;
    assert!(raw.contains("Auto-Submitted: auto-replied"), "{raw}");
    assert!(raw.contains("In-Reply-To:"));
    assert!(raw.contains("Fuera de la oficina"));
    // Copy in Sent, inside the conversation.
    let sent = threads(&bruno, b, "folder=sent").await;
    assert_eq!(subjects(&sent), vec!["Pedido"]);

    // The same sender again: not repeated (4 days).
    app.receive("bruno@rustmail.test", "cliente@fuera.example", &mail("cliente@fuera.example", "Otra pregunta", "", "¿Y el precio?")).await;
    assert_eq!(app.outbound().await.len(), 1);

    // Never to lists, bulk, automated or no-reply senders.
    for (from, extra) in [
        ("boletin@lista.example", "List-Id: <noticias.lista.example>\r\n"),
        ("ofertas@tienda.example", "Precedence: bulk\r\n"),
        ("robot@sistema.example", "Auto-Submitted: auto-generated\r\n"),
        ("no-reply@servicio.example", ""),
        ("persona@otra.example", "X-Auto-Response-Suppress: OOF\r\n"),
    ] {
        app.receive("bruno@rustmail.test", from, &mail(from, "Aviso", extra, "texto")).await;
    }
    // Bounce (empty envelope sender).
    app.receive("bruno@rustmail.test", "", &mail("alguien@rebote.example", "Undelivered", "", "texto")).await;
    assert_eq!(app.outbound().await.len(), 1, "ninguna respuesta nueva");

    // Internal: it reaches Ana's Inbox.
    let (st, _) =
        post(&ana, format!("{b}/mail/send"), json!({"to": ["bruno@rustmail.test"], "subject": "¿Hablamos?", "text": "Llámame"})).await;
    assert_eq!(st, 200);
    app.drain().await;
    let inbox = threads(&ana, b, "folder=inbox").await;
    assert_eq!(inbox.len(), 1);
    let t = get(&ana, format!("{b}/mail/threads/{}", inbox[0]["id"].as_str().unwrap())).await;
    let msgs = t["messages"].as_array().unwrap();
    assert_eq!(msgs.len(), 2, "the reply lands in the same conversation");
    assert_eq!(msgs[1]["subject"], "Fuera de la oficina");
    assert_eq!(msgs[1]["from"]["email"], "bruno@rustmail.test");

    // Outside the dates it doesn't reply; and "only people in the organization".
    let (st, _) =
        send(&bruno, reqwest::Method::PUT, format!("{b}/mail/vacation"), json!({"enabled": true, "text": "Fuera", "internal_only": true}))
            .await;
    assert_eq!(st, 200);
    app.receive("bruno@rustmail.test", "nuevo@fuera.example", &mail("nuevo@fuera.example", "Hola", "", "texto")).await;
    assert_eq!(app.outbound().await.len(), 1, "external with internal_only: no");
    let (st, v) = send(
        &bruno,
        reqwest::Method::PUT,
        format!("{b}/mail/vacation"),
        json!({"enabled": true, "text": "Fuera", "starts_at": now + 86400}),
    )
    .await;
    assert_eq!(st, 200);
    assert_eq!(v["active"], false, "it hasn't started yet");
    app.receive("bruno@rustmail.test", "otro@fuera.example", &mail("otro@fuera.example", "Hola", "", "texto")).await;
    assert_eq!(app.outbound().await.len(), 1);
}

#[tokio::test]
async fn forwarding_requires_confirmation() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;

    assert_eq!(post(&ana, format!("{b}/mail/forwarding/addresses"), json!({"address": "ana@rustmail.test"})).await.0, 400);
    let (st, v) = post(&ana, format!("{b}/mail/forwarding/addresses"), json!({"address": "Bruno@rustmail.test"})).await;
    assert_eq!(st, 200, "{v}");
    let addr = &v["addresses"][0];
    assert_eq!(addr["status"], "pending");
    let id = addr["id"].as_str().unwrap().to_string();
    assert_eq!(post(&ana, format!("{b}/mail/forwarding/addresses"), json!({"address": "bruno@rustmail.test"})).await.0, 409);
    assert_eq!(post(&ana, format!("{b}/mail/forwarding/addresses/{id}/resend"), json!({})).await.0, 429, "wait a minute");

    // It can't be turned on without confirming.
    let (st, _) = send(
        &ana,
        reqwest::Method::PUT,
        format!("{b}/mail/forwarding"),
        json!({"enabled": true, "address": "bruno@rustmail.test", "disposition": "archive"}),
    )
    .await;
    assert_eq!(st, 400);

    // The code reaches the destination address.
    app.drain().await;
    let t = threads(&bruno, b, "folder=inbox").await;
    assert_eq!(t.len(), 1);
    let thread = get(&bruno, format!("{b}/mail/threads/{}", t[0]["id"].as_str().unwrap())).await;
    let text = thread["messages"][0]["text_body"].as_str().unwrap().to_string();
    let code: String = text.split("code: ").nth(1).unwrap().chars().take(6).collect();
    assert!(code.chars().all(|c| c.is_ascii_digit()), "{text}");

    let wrong = if code == "000000" { "111111" } else { "000000" };
    assert_eq!(post(&ana, format!("{b}/mail/forwarding/addresses/{id}/verify"), json!({"code": wrong})).await.0, 400);
    let (st, v) = post(&ana, format!("{b}/mail/forwarding/addresses/{id}/verify"), json!({"code": code})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["addresses"][0]["status"], "verified");

    let (st, v) = send(
        &ana,
        reqwest::Method::PUT,
        format!("{b}/mail/forwarding"),
        json!({"enabled": true, "address": "bruno@rustmail.test", "disposition": "archive"}),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["enabled"], true);

    // An email for Ana: a copy to Bruno, and Ana's is archived.
    app.receive(
        "ana@rustmail.test",
        "marta@cliente.example",
        &mail("Marta <marta@cliente.example>", "Presupuesto", "", "Adjunto presupuesto"),
    )
    .await;
    assert!(threads(&ana, b, "folder=inbox").await.is_empty());
    assert_eq!(subjects(&threads(&ana, b, "folder=archive").await), vec!["Presupuesto"]);
    let bt = threads(&bruno, b, "folder=inbox").await;
    assert!(subjects(&bt).contains(&"Presupuesto".to_string()), "{bt:?}");

    // External address: the code goes out through the relay; unconfirmed, it isn't valid for filters.
    let (st, _) = post(&ana, format!("{b}/mail/forwarding/addresses"), json!({"address": "yo@personal.example"})).await;
    assert_eq!(st, 200);
    let out = app.outbound().await;
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].0, vec!["yo@personal.example"]);
    assert!(out[0].1.contains("Auto-Submitted: auto-generated"));
    assert_eq!(
        post(&ana, format!("{b}/mail/filters"), json!({"criteria": {"from": "x"}, "actions": {"forward_to": "yo@personal.example"}}))
            .await
            .0,
        400
    );
    // To an internal or confirmed address, yes.
    assert_eq!(
        post(&ana, format!("{b}/mail/filters"), json!({"criteria": {"from": "x"}, "actions": {"forward_to": "bruno@rustmail.test"}}))
            .await
            .0,
        200
    );

    // Deleting the address turns off forwarding.
    let (st, v) = send(&ana, reqwest::Method::DELETE, format!("{b}/mail/forwarding/addresses/{id}"), json!({})).await;
    assert_eq!(st, 200);
    assert_eq!(v["enabled"], false);
}

#[tokio::test]
async fn snooze_returns_to_inbox_and_mute_skips_inbox() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    app.receive("ana@rustmail.test", "marta@cliente.example", &mail("marta@cliente.example", "Pospón esto", "", "a")).await;
    app.receive(
        "ana@rustmail.test",
        "luis@cliente.example",
        &mail("luis@cliente.example", "Hilo ruidoso", "Message-ID: <ruido1@cliente.example>\r\n", "a"),
    )
    .await;
    let inbox = threads(&ana, b, "folder=inbox").await;
    let id_of = |s: &str| inbox.iter().find(|t| t["subject"] == s).unwrap()["id"].as_str().unwrap().to_string();
    let snz = id_of("Pospón esto");
    let noisy = id_of("Hilo ruidoso");
    ana.post(format!("{b}/mail/threads/actions")).json(&json!({"thread_ids": [snz], "action": "read"})).send().await.unwrap();

    let now = util::now();
    assert_eq!(post(&ana, format!("{b}/mail/threads/state"), json!({"thread_ids": [snz], "action": "snooze"})).await.0, 400);
    assert_eq!(
        post(&ana, format!("{b}/mail/threads/state"), json!({"thread_ids": [snz], "action": "snooze", "until": now - 5})).await.0,
        400
    );
    let (st, v) =
        post(&ana, format!("{b}/mail/threads/state"), json!({"thread_ids": [snz], "action": "snooze", "until": now + 3600})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(subjects(&threads(&ana, b, "folder=inbox").await), vec!["Hilo ruidoso"]);
    let snoozed = threads(&ana, b, "folder=snoozed").await;
    assert_eq!(subjects(&snoozed), vec!["Pospón esto"]);
    assert_eq!(snoozed[0]["snoozed_until"], now + 3600);
    assert_eq!(get(&ana, format!("{b}/mail/threads/{snz}")).await["thread"]["snoozed_until"], now + 3600);

    // Before the time it doesn't come back; afterwards, it comes back at the top and unread.
    assert_eq!(rules::sweep_snoozed(&app.db, &app.events, now + 60).await.unwrap(), 0);
    assert_eq!(rules::sweep_snoozed(&app.db, &app.events, now + 3601).await.unwrap(), 1);
    let inbox = threads(&ana, b, "folder=inbox").await;
    assert_eq!(subjects(&inbox), vec!["Pospón esto", "Hilo ruidoso"], "it comes back to the top");
    assert_eq!(inbox[0]["unread"], true);
    assert!(threads(&ana, b, "folder=snoozed").await.is_empty());

    // Mute: it is archived and new replies don't return to the Inbox.
    let (st, _) = post(&ana, format!("{b}/mail/threads/state"), json!({"thread_ids": [noisy], "action": "mute"})).await;
    assert_eq!(st, 200);
    assert_eq!(get(&ana, format!("{b}/mail/threads/{noisy}")).await["thread"]["muted"], true);
    app.receive(
        "ana@rustmail.test",
        "luis@cliente.example",
        &mail(
            "luis@cliente.example",
            "Re: Hilo ruidoso",
            "In-Reply-To: <ruido1@cliente.example>\r\nReferences: <ruido1@cliente.example>\r\n",
            "b",
        ),
    )
    .await;
    assert_eq!(subjects(&threads(&ana, b, "folder=inbox").await), vec!["Pospón esto"]);
    let t = get(&ana, format!("{b}/mail/threads/{noisy}")).await;
    assert_eq!(t["messages"].as_array().unwrap().len(), 2, "the reply is in the thread, archived");
    // Unmute: the next reply does arrive.
    post(&ana, format!("{b}/mail/threads/state"), json!({"thread_ids": [noisy], "action": "unmute"})).await;
    app.receive(
        "ana@rustmail.test",
        "luis@cliente.example",
        &mail(
            "luis@cliente.example",
            "Re: Hilo ruidoso",
            "In-Reply-To: <ruido1@cliente.example>\r\nReferences: <ruido1@cliente.example>\r\n",
            "c",
        ),
    )
    .await;
    assert_eq!(threads(&ana, b, "folder=inbox").await.len(), 2);

    // A new reply wakes up a snoozed conversation.
    post(&ana, format!("{b}/mail/threads/state"), json!({"thread_ids": [noisy], "action": "snooze", "until": now + 86400})).await;
    assert_eq!(threads(&ana, b, "folder=inbox").await.len(), 1);
    app.receive(
        "ana@rustmail.test",
        "luis@cliente.example",
        &mail(
            "luis@cliente.example",
            "Re: Hilo ruidoso",
            "In-Reply-To: <ruido1@cliente.example>\r\nReferences: <ruido1@cliente.example>\r\n",
            "d",
        ),
    )
    .await;
    assert_eq!(threads(&ana, b, "folder=inbox").await.len(), 2);
    assert!(threads(&ana, b, "folder=snoozed").await.is_empty());

    // Important + "important first" order; moving to a label archives and labels.
    post(&ana, format!("{b}/mail/threads/state"), json!({"thread_ids": [snz], "action": "important"})).await;
    let first = threads(&ana, b, "folder=inbox&sort=important_first").await;
    assert_eq!(first[0]["id"], snz.as_str());
    assert_eq!(subjects(&threads(&ana, b, "folder=important").await), vec!["Pospón esto"]);
    let label = post(&ana, format!("{b}/mail/labels"), json!({"name": "Clientes"})).await.1["label"]["id"].as_str().unwrap().to_string();
    let (st, _) = post(&ana, format!("{b}/mail/threads/state"), json!({"thread_ids": [snz], "action": "move_to", "label_id": label})).await;
    assert_eq!(st, 200);
    assert!(!threads(&ana, b, "folder=inbox").await.iter().any(|t| t["id"] == snz.as_str()));
    assert_eq!(threads(&ana, b, &format!("folder=all&label={label}")).await.len(), 1);
    // Message view: one item per message.
    assert_eq!(threads(&ana, b, "folder=all&view=messages").await.len(), 5);

    // Other people's threads: not touched.
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    let (_, v) = post(&bruno, format!("{b}/mail/threads/state"), json!({"thread_ids": [snz], "action": "mute"})).await;
    assert_eq!(v["updated"], 0);
}

#[tokio::test]
async fn mcp_mailbox_tools() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let (st, v) = post(&ana, format!("{b}/account/api-keys"), json!({"name": "agente", "scope": "write"})).await;
    assert_eq!(st, 200, "{v}");
    let token = v["token"].as_str().unwrap().to_string();
    let mcp = b.trim_end_matches("/api").to_string() + "/mcp";
    let call = |name: &str, args: Value| {
        let c = reqwest::Client::new();
        let mcp = mcp.clone();
        let token = token.clone();
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}});
        async move { c.post(mcp).bearer_auth(token).json(&body).send().await.unwrap().json::<Value>().await.unwrap()["result"].clone() }
    };
    post(&ana, format!("{b}/mail/labels"), json!({"name": "Proveedores"})).await;
    let r = call("create_filter", json!({"from": "proveedor.example", "label": "proveedores", "archive": true})).await;
    assert_eq!(r["isError"], false, "{r}");
    let r = call("list_filters", json!({})).await;
    assert_eq!(r["structuredContent"]["filters"].as_array().unwrap().len(), 1);
    let r = call("set_vacation", json!({"enabled": true, "message": "De viaje", "end": "2099-01-31"})).await;
    assert_eq!(r["isError"], false, "{r}");
    assert_eq!(r["structuredContent"]["vacation"]["text"], "De viaje");
    let r = call("block_sender", json!({"address": "@molesto.example"})).await;
    assert_eq!(r["isError"], false, "{r}");
    // Forwarding isn't available to API keys.
    let r = reqwest::Client::new().get(format!("{b}/mail/forwarding")).bearer_auth(&token).send().await.unwrap();
    assert_eq!(r.status(), 403);
}
