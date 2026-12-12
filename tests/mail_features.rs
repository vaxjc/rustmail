//! Mail features end to end: address book (CRUD, vCard/CSV, autocomplete), manual Inbox tabs per
//! conversation and per sender, filters with headers, regular expressions and manual order,
//! per-mailbox storage quotas (API, SMTP 452/552) and mbox import in the background.

use rustmail::{
    api::{self, AppState, HttpConfig},
    auth::NoAuth,
    blob::{BlobStore, FsBlobStore},
    config::{Config, SmtpLimits},
    db::{self, Db},
    directory::Directory,
    events::Events,
    ingest::{self, Ingestor},
    queue::Queue,
    smtp::{INBOUND_JOB, InboundJob, InboundRecipient, SmtpServer},
    users, util,
};
use serde_json::{Value, json};
use std::{net::SocketAddr, sync::Arc};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    sync::watch,
};

struct App {
    base: String,
    smtp: SocketAddr,
    db: Db,
    queue: Queue,
    ing: Ingestor,
    _dir: (tempfile::TempDir, db::testing::TestDb),
    _stop: watch::Sender<bool>,
}

async fn start() -> App {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let dir = tempfile::tempdir().unwrap();
    let tdb = db::testing::new().await;
    let db = tdb.pool.clone();
    // The first user is the administrator.
    users::create_user(&db, "ana@rustmail.test", "Ana Ventas", "clave-segura-1").await.unwrap();
    users::create_user(&db, "bruno@rustmail.test", "Bruno", "clave-segura-2").await.unwrap();
    users::create_user(&db, "alba@rustmail.test", "Alba Org", "clave-segura-3").await.unwrap();
    let blobs: Arc<dyn BlobStore> = Arc::new(FsBlobStore::new(dir.path().join("blobs")));
    let events = Events::default();
    let ing = Ingestor::new(db.clone(), blobs.clone(), Arc::new(NoAuth), events.clone());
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

    // Inbound SMTP on the same database.
    let cfg = Config {
        smtp_addr: "127.0.0.1:0".parse().unwrap(),
        hostname: "mx.rustmail.test".into(),
        database_url: String::new(),
        blob_dir: dir.path().join("blobs"),
        limits: SmtpLimits::default(),
        verify_auth: false,
        workers: 1,
        http_addr: "127.0.0.1:0".parse().unwrap(),
        base_url: "http://localhost".into(),
        relay_url: None,
        web_dir: dir.path().join("web"),
        ice_servers: json!([]),
        secure_cookies: false,
    };
    let smtp_listener = TcpListener::bind(cfg.smtp_addr).await.unwrap();
    let smtp = smtp_listener.local_addr().unwrap();
    let (stop, stop_rx) = watch::channel(false);
    tokio::spawn(SmtpServer::new(&cfg, Directory::new(db.clone()), blobs, queue.clone()).serve(smtp_listener, stop_rx));
    App { base: format!("http://{addr}/api"), smtp, db, queue, ing, _dir: (dir, tdb), _stop: stop }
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

    async fn receive(&self, to: &str, raw: &str) {
        let u = users::user_by_email(&self.db, to).await.unwrap().unwrap();
        let key = self.ing.blobs.put(raw.as_bytes()).await.unwrap();
        let job = InboundJob {
            blob_key: key,
            size: raw.len(),
            remote_ip: "192.0.2.10".into(),
            helo: "mail.example".into(),
            envelope_from: "sender@example.com".into(),
            recipients: vec![InboundRecipient { address: to.into(), mailbox_id: u.mailbox_id }],
            received_at: util::now(),
            trusted: false,
        };
        self.queue.enqueue(INBOUND_JOB, &job).await.unwrap();
        self.drain().await;
    }

    async fn mailbox_of(&self, email: &str) -> String {
        users::user_by_email(&self.db, email).await.unwrap().unwrap().mailbox_id
    }
}

fn mail(from: &str, subject: &str, extra: &str, body: &str) -> String {
    format!(
        "From: {from}\r\nTo: ana@rustmail.test\r\nSubject: {subject}\r\nMessage-ID: <{}@ejemplo.test>\r\n{extra}MIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n",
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

async fn upload(c: &reqwest::Client, url: String, body: Vec<u8>) -> (u16, Value) {
    let r = c.post(&url).header("content-type", "application/octet-stream").body(body).send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
}

async fn threads(c: &reqwest::Client, b: &str, query: &str) -> Vec<Value> {
    get(c, format!("{b}/mail/threads?{query}")).await["threads"].as_array().unwrap().clone()
}

fn subjects(t: &[Value]) -> Vec<String> {
    t.iter().map(|t| t["subject"].as_str().unwrap_or("").to_string()).collect()
}

// ---------- Address book ----------

#[tokio::test]
async fn contacts_crud_import_export_and_autocomplete() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;

    // Create (addresses normalised, repeated ones dropped) and validation.
    let (st, v) = post(
        &ana,
        format!("{b}/contacts"),
        json!({"name": "Alberto Ruiz", "emails": ["Alberto@Externo.TEST", "alberto@externo.test", "beto@otro.test"], "phones": ["+34 600 000 000"], "company": "Externo"}),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    let alberto = v["contact"]["id"].as_str().unwrap().to_string();
    assert_eq!(v["contact"]["emails"], json!(["alberto@externo.test", "beto@otro.test"]));
    let (st, _) = post(&ana, format!("{b}/contacts"), json!({"emails": ["no es una dirección"]})).await;
    assert_eq!(st, 400);
    let (st, _) = post(&ana, format!("{b}/contacts"), json!({"name": "  ", "emails": []})).await;
    assert_eq!(st, 400, "needs a name or an address");

    // Search and partial update.
    let found = get(&ana, format!("{b}/contacts?q=beto")).await;
    assert_eq!(found["contacts"].as_array().unwrap().len(), 1);
    assert!(get(&ana, format!("{b}/contacts?q=nadie")).await["contacts"].as_array().unwrap().is_empty());
    let (st, v) =
        send(&ana, reqwest::Method::PATCH, format!("{b}/contacts/{alberto}"), json!({"favorite": true, "notes": "Proveedor"})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!((v["contact"]["favorite"].as_bool(), v["contact"]["name"].as_str()), (Some(true), Some("Alberto Ruiz")));

    // Someone else's contacts aren't visible.
    assert_eq!(bruno.get(format!("{b}/contacts/{alberto}")).send().await.unwrap().status(), 404);
    assert!(get(&bruno, format!("{b}/contacts")).await["contacts"].as_array().unwrap().is_empty());

    // Compose autocomplete: the saved contact before the person in the organization.
    let s = get(&ana, format!("{b}/mail/contacts?q=al")).await;
    let list = s["contacts"].as_array().unwrap();
    assert_eq!(list[0]["email"], "alberto@externo.test", "{s}");
    assert_eq!(list[0]["saved"], true);
    assert!(list.iter().any(|c| c["email"] == "alba@rustmail.test" && c["saved"] == false), "{s}");

    // vCard import: one new, one duplicate (address already saved); CSV with a header line.
    let vcf = "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Carmen Díaz\r\nEMAIL;TYPE=work:carmen@cliente.test\r\nTEL:+34 911 111 111\r\nORG:Cliente S.A.\r\nEND:VCARD\r\n\
               BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Beto\r\nEMAIL:beto@otro.test\r\nEND:VCARD\r\n";
    let (st, v) = upload(&ana, format!("{b}/contacts/import"), vcf.as_bytes().to_vec()).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!((v["imported"].as_i64(), v["duplicates"].as_i64()), (Some(1), Some(1)), "{v}");
    let csv = "Name,E-mail Address,Phone,Company\nDavid Gil,david@prov.test,600111222,Prov\n,,,\n";
    let (st, v) = upload(&ana, format!("{b}/contacts/import"), csv.as_bytes().to_vec()).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["imported"], 1, "{v}");
    let (st, _) = upload(&ana, format!("{b}/contacts/import"), b"nothing useful here".to_vec()).await;
    assert_eq!(st, 400);
    assert_eq!(get(&ana, format!("{b}/contacts")).await["contacts"].as_array().unwrap().len(), 3);

    // Export: vCard 3 and 4, and CSV.
    let r = ana.get(format!("{b}/contacts/export")).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert!(r.headers()["content-type"].to_str().unwrap().starts_with("text/vcard"));
    let vcards = r.text().await.unwrap();
    assert_eq!(vcards.matches("BEGIN:VCARD").count(), 3, "{vcards}");
    assert!(vcards.contains("carmen@cliente.test") && vcards.contains("VERSION:3.0"), "{vcards}");
    let v4 = ana.get(format!("{b}/contacts/export?version=4")).send().await.unwrap().text().await.unwrap();
    assert!(v4.contains("VERSION:4.0"), "{v4}");
    let csv_out = ana.get(format!("{b}/contacts/export?format=csv")).send().await.unwrap().text().await.unwrap();
    assert!(csv_out.contains("David Gil") && csv_out.contains("david@prov.test"), "{csv_out}");
    // What's exported imports back as duplicates.
    let (_, v) = upload(&ana, format!("{b}/contacts/import"), vcards.into_bytes()).await;
    assert_eq!((v["imported"].as_i64(), v["duplicates"].as_i64()), (Some(0), Some(3)), "{v}");

    // Delete.
    let r = ana.delete(format!("{b}/contacts/{alberto}")).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(ana.get(format!("{b}/contacts/{alberto}")).send().await.unwrap().status(), 404);
    let s = get(&ana, format!("{b}/mail/contacts?q=alberto")).await;
    assert!(s["contacts"].as_array().unwrap().iter().all(|c| c["saved"] == false), "{s}");
}

// ---------- Manual Inbox tabs ----------

#[tokio::test]
async fn move_between_tabs_and_remember_the_sender() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let news = "List-Unsubscribe: <https://tienda.example/baja>\r\n";
    app.receive("ana@rustmail.test", &mail("Tienda <ofertas@tienda.example>", "Rebajas 1", news, "Ofertas")).await;
    let promos = threads(&ana, b, "folder=inbox&category=promotions").await;
    assert_eq!(subjects(&promos), ["Rebajas 1"]);
    let tid = promos[0]["id"].as_str().unwrap().to_string();

    // Wrong input.
    let (st, _) = post(&ana, format!("{b}/mail/threads/category"), json!({"thread_ids": [tid], "category": "social"})).await;
    assert_eq!(st, 400);

    // Only this conversation.
    let (st, v) = post(&ana, format!("{b}/mail/threads/category"), json!({"thread_ids": [tid], "category": "primary"})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["senders"], json!([]));
    assert_eq!(subjects(&threads(&ana, b, "folder=inbox&category=primary").await), ["Rebajas 1"]);
    assert!(threads(&ana, b, "folder=inbox&category=promotions").await.is_empty());
    // The next one from that sender is still classified automatically.
    app.receive("ana@rustmail.test", &mail("Tienda <ofertas@tienda.example>", "Rebajas 2", news, "Más")).await;
    assert_eq!(subjects(&threads(&ana, b, "folder=inbox&category=promotions").await), ["Rebajas 2"]);

    // "Always from this sender": into Notifications, now and in the future.
    let t2 = threads(&ana, b, "folder=inbox&category=promotions").await[0]["id"].as_str().unwrap().to_string();
    let (st, v) =
        post(&ana, format!("{b}/mail/threads/category"), json!({"thread_ids": [t2], "category": "notifications", "remember": true})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["senders"], json!(["ofertas@tienda.example"]));
    app.receive("ana@rustmail.test", &mail("Tienda <OFERTAS@tienda.example>", "Rebajas 3", news, "Aún más")).await;
    let notif = subjects(&threads(&ana, b, "folder=inbox&category=notifications").await);
    assert!(notif.contains(&"Rebajas 2".to_string()) && notif.contains(&"Rebajas 3".to_string()), "{notif:?}");
    let s = get(&ana, format!("{b}/mail/sender-categories")).await;
    assert_eq!(s["senders"][0]["address"], "ofertas@tienda.example");
    assert_eq!(s["senders"][0]["category"], "notifications");

    // Removing it: automatic classification again (what's already there stays).
    let r = ana.delete(format!("{b}/mail/sender-categories/ofertas@tienda.example")).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(ana.delete(format!("{b}/mail/sender-categories/ofertas@tienda.example")).send().await.unwrap().status(), 404);
    app.receive("ana@rustmail.test", &mail("Tienda <ofertas@tienda.example>", "Rebajas 4", news, "Última")).await;
    assert_eq!(subjects(&threads(&ana, b, "folder=inbox&category=promotions").await), ["Rebajas 4"]);

    // Someone else's conversations can't be moved.
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    let (st, v) = post(&bruno, format!("{b}/mail/threads/category"), json!({"thread_ids": [tid], "category": "promotions"})).await;
    assert_eq!((st, v["updated"].as_i64()), (200, Some(0)), "{v}");
    assert!(subjects(&threads(&ana, b, "folder=inbox&category=primary").await).contains(&"Rebajas 1".to_string()));
}

// ---------- Filters ----------

#[tokio::test]
async fn filters_with_headers_regex_and_order() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let (_, l) = post(&ana, format!("{b}/mail/labels"), json!({"name": "Masivo"})).await;
    let masivo = l["label"]["id"].as_str().unwrap().to_string();
    let (_, l) = post(&ana, format!("{b}/mail/labels"), json!({"name": "Facturas"})).await;
    let facturas = l["label"]["id"].as_str().unwrap().to_string();

    // Validation: bad regex, bad header name, "exists" outside headers.
    for bad in [
        json!({"field": "subject", "op": "matches", "value": "(sin cerrar"}),
        json!({"field": "header", "header": "Mal: nombre", "op": "contains", "value": "x"}),
        json!({"field": "subject", "op": "exists"}),
        json!({"field": "subject", "op": "matches", "value": "a{1000}{1000}"}),
    ] {
        let (st, v) = post(&ana, format!("{b}/mail/filters"), json!({"criteria": {"conditions": [bad]}, "actions": {"star": true}})).await;
        assert_eq!(st, 400, "{bad} → {v}");
    }

    // Existing mail with an arbitrary header: preview and "apply to existing" read the original MIME.
    app.receive("ana@rustmail.test", &mail("Boletín <news@lista.example>", "Novedades", "X-Campaign: verano-2026\r\n", "Hola")).await;
    let (st, v) = post(
        &ana,
        format!("{b}/mail/filters/preview"),
        json!({"criteria": {"conditions": [{"field": "header", "header": "x-campaign", "op": "matches", "value": "^verano-\\d{4}$"}]}}),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["count"], 1, "{v}");

    // 1st: bulk mail (header present) → label and stop. 2nd: subject regex → label Facturas and star.
    let (st, f1) = post(
        &ana,
        format!("{b}/mail/filters"),
        json!({"criteria": {"conditions": [{"field": "header", "header": "List-Id", "op": "exists"}]}, "actions": {"label_id": masivo, "stop": true}}),
    )
    .await;
    assert_eq!(st, 200, "{f1}");
    let (st, f2) = post(
        &ana,
        format!("{b}/mail/filters"),
        json!({"criteria": {"conditions": [{"field": "subject", "op": "matches", "value": "^factura[- ]\\d+"}]}, "actions": {"label_id": facturas, "star": true}}),
    )
    .await;
    assert_eq!(st, 200, "{f2}");
    let f1 = f1["filter"]["id"].as_str().unwrap().to_string();
    let f2 = f2["filter"]["id"].as_str().unwrap().to_string();
    let list = get(&ana, format!("{b}/mail/filters")).await;
    assert_eq!(list["filters"][0]["id"], f1.as_str());
    assert_eq!(list["filters"][0]["position"], 1);
    assert_eq!(list["filters"][1]["position"], 2);

    let invoice_list = "List-Id: <facturas.proveedor.example>\r\n";
    app.receive("ana@rustmail.test", &mail("Proveedor <cobros@proveedor.example>", "Factura 2026-07", invoice_list, "Adjunta")).await;
    app.receive("ana@rustmail.test", &mail("Proveedor <cobros@proveedor.example>", "FACTURA 31", "", "Directa")).await;
    let in_masivo = subjects(&threads(&ana, b, &format!("folder=all&label={masivo}")).await);
    let in_facturas = subjects(&threads(&ana, b, &format!("folder=all&label={facturas}")).await);
    assert_eq!(in_masivo, ["Factura 2026-07"], "first filter matched and stopped");
    assert_eq!(in_facturas, ["FACTURA 31"], "the stopped one doesn't get the second filter: {in_facturas:?}");

    // Reorder: now the regex goes first, and the bulk invoice gets both (the 2nd doesn't stop).
    let (st, _) = send(&ana, reqwest::Method::PUT, format!("{b}/mail/filters/order"), json!({"ids": [f2]})).await;
    assert_eq!(st, 400, "every filter must be listed");
    let (st, v) = send(&ana, reqwest::Method::PUT, format!("{b}/mail/filters/order"), json!({"ids": [f2, f1]})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["filters"][0]["id"], f2.as_str());
    app.receive("ana@rustmail.test", &mail("Proveedor <cobros@proveedor.example>", "Factura 2026-08", invoice_list, "Otra")).await;
    let in_facturas = subjects(&threads(&ana, b, &format!("folder=all&label={facturas}")).await);
    assert!(in_facturas.contains(&"Factura 2026-08".to_string()), "{in_facturas:?}");
    let in_masivo = subjects(&threads(&ana, b, &format!("folder=all&label={masivo}")).await);
    assert!(in_masivo.contains(&"Factura 2026-08".to_string()), "{in_masivo:?}");

    // Negative operators: an absent header satisfies "doesn't contain".
    let (st, v) = post(
        &ana,
        format!("{b}/mail/filters/preview"),
        json!({"criteria": {"conditions": [{"field": "header", "header": "List-Id", "op": "not_contains", "value": "facturas"}]}}),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    let subjects_found: Vec<&str> = v["threads"].as_array().unwrap().iter().map(|t| t["subject"].as_str().unwrap_or("")).collect();
    assert!(subjects_found.contains(&"FACTURA 31") && subjects_found.contains(&"Novedades"), "{v}");
    assert!(!subjects_found.iter().any(|s| s.starts_with("Factura 2026")), "{v}");
}

// ---------- Quotas ----------

/// Minimal SMTP dialogue: returns the reply to each line.
async fn smtp_dialogue(addr: SocketAddr, lines: &[&str]) -> Vec<String> {
    let (r, mut w) = TcpStream::connect(addr).await.unwrap().into_split();
    let mut r = BufReader::new(r);
    let read = async |r: &mut BufReader<tokio::net::tcp::OwnedReadHalf>| {
        let mut all = String::new();
        loop {
            let mut line = String::new();
            if r.read_line(&mut line).await.unwrap() == 0 {
                return all;
            }
            all.push_str(&line);
            if line.as_bytes().get(3) != Some(&b'-') {
                return all;
            }
        }
    };
    read(&mut r).await;
    let mut out = Vec::new();
    for l in lines {
        w.write_all(format!("{l}\r\n").as_bytes()).await.unwrap();
        out.push(read(&mut r).await);
    }
    out
}

#[tokio::test]
async fn storage_quotas() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;

    // No limit by default.
    let q = get(&bruno, format!("{b}/mail/quota")).await;
    assert_eq!((q["used"].as_i64(), q["quota"].is_null(), q["level"].as_str()), (Some(0), true, Some("ok")));
    // Only administrators manage quotas.
    assert_eq!(bruno.get(format!("{b}/admin/mail/quotas")).send().await.unwrap().status(), 403);

    app.receive("bruno@rustmail.test", &mail("Alguien <a@example.com>", "Uno", "", &"x".repeat(3000))).await;
    let used = get(&bruno, format!("{b}/mail/quota")).await["used"].as_i64().unwrap();
    assert!(used > 3000, "{used}");

    // Default for everyone, then Bruno's own (just above his usage → warning level).
    let (st, v) = send(&ana, reqwest::Method::PUT, format!("{b}/admin/mail/quotas"), json!({"default_quota_bytes": 10_000_000})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["default_quota_bytes"], 10_000_000);
    assert_eq!(get(&bruno, format!("{b}/mail/quota")).await["quota"], 10_000_000);
    let bruno_id = users::user_by_email(&app.db, "bruno@rustmail.test").await.unwrap().unwrap().id;
    let (st, v) = send(&ana, reqwest::Method::PUT, format!("{b}/admin/mail/quotas/{bruno_id}"), json!({"quota_bytes": used + 200})).await;
    assert_eq!(st, 200, "{v}");
    let row = v["users"].as_array().unwrap().iter().find(|u| u["email"] == "bruno@rustmail.test").unwrap().clone();
    assert_eq!((row["custom_quota"].as_bool(), row["level"].as_str()), (Some(true), Some("warning")), "{row}");
    let (st, _) = send(&ana, reqwest::Method::PUT, format!("{b}/admin/mail/quotas/{bruno_id}"), json!({"quota_bytes": -1})).await;
    assert_eq!(st, 400);

    // SMTP: a message that doesn't fit (declared SIZE) → 452; larger than the whole quota → 552.
    let r = smtp_dialogue(app.smtp, &["EHLO cliente.example", "MAIL FROM:<x@example.com> SIZE=500", "RCPT TO:<bruno@rustmail.test>"]).await;
    assert!(r[2].starts_with("452 4.2.2"), "{r:?}");
    let r = smtp_dialogue(
        app.smtp,
        &["EHLO cliente.example", &format!("MAIL FROM:<x@example.com> SIZE={}", used + 10_000), "RCPT TO:<bruno@rustmail.test>"],
    )
    .await;
    assert!(r[2].starts_with("552 5.2.2"), "{r:?}");
    // Another mailbox in the same transaction still receives.
    let r = smtp_dialogue(app.smtp, &["EHLO cliente.example", "MAIL FROM:<x@example.com> SIZE=500", "RCPT TO:<ana@rustmail.test>"]).await;
    assert!(r[2].starts_with("250"), "{r:?}");

    // Full: 452 without SIZE too.
    app.receive("bruno@rustmail.test", &mail("Alguien <a@example.com>", "Dos", "", &"y".repeat(500))).await;
    let q = get(&bruno, format!("{b}/mail/quota")).await;
    assert_eq!(q["level"], "full", "{q}");
    let r = smtp_dialogue(app.smtp, &["EHLO cliente.example", "MAIL FROM:<x@example.com>", "RCPT TO:<bruno@rustmail.test>"]).await;
    assert!(r[2].starts_with("452"), "{r:?}");
    let mb = app.mailbox_of("bruno@rustmail.test").await;
    assert_eq!(rustmail::quota::check(&app.db, &mb, None).await.unwrap(), rustmail::quota::Verdict::Full);

    // Back to the default: room again.
    let (st, _) = send(&ana, reqwest::Method::PUT, format!("{b}/admin/mail/quotas/{bruno_id}"), json!({"default": true})).await;
    assert_eq!(st, 200);
    let r = smtp_dialogue(app.smtp, &["EHLO cliente.example", "MAIL FROM:<x@example.com>", "RCPT TO:<bruno@rustmail.test>"]).await;
    assert!(r[2].starts_with("250"), "{r:?}");
    // Removing the default: no limit.
    let (st, v) = send(&ana, reqwest::Method::PUT, format!("{b}/admin/mail/quotas"), json!({"default_quota_bytes": null})).await;
    assert_eq!(st, 200, "{v}");
    assert!(v["default_quota_bytes"].is_null());
}

// ---------- mbox import ----------

fn mbox_message(from: &str, subject: &str, message_id: &str, body: &str) -> String {
    format!(
        "From {from} Mon Jan  1 10:00:00 2024\nFrom: {from}\nTo: ana@rustmail.test\nSubject: {subject}\nMessage-ID: <{message_id}>\nDate: Mon, 1 Jan 2024 10:00:00 +0000\n\n{body}\n\n"
    )
}

#[tokio::test]
async fn mbox_import_in_the_background() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let (_, l) = post(&ana, format!("{b}/mail/labels"), json!({"name": "Importado"})).await;
    let label = l["label"]["id"].as_str().unwrap().to_string();

    let mut file = String::new();
    file.push_str(&mbox_message(
        "carla@antiguo.example",
        "Hola desde el pasado",
        "uno@antiguo.example",
        "Primer mensaje\n>From here, escaped",
    ));
    file.push_str(&mbox_message("ana@rustmail.test", "Lo que envié", "dos@antiguo.example", "Mi respuesta"));
    file.push_str(&mbox_message("carla@antiguo.example", "Repetido", "uno@antiguo.example", "Mismo Message-ID"));

    // Validation.
    let (st, _) = upload(&ana, format!("{b}/mail/imports?folder=spam"), file.clone().into_bytes()).await;
    assert_eq!(st, 400);
    let (st, _) = upload(&ana, format!("{b}/mail/imports"), Vec::new()).await;
    assert_eq!(st, 400);

    let (st, v) =
        upload(&ana, format!("{b}/mail/imports?folder=archive&label_id={label}&filename=viejo.mbox"), file.clone().into_bytes()).await;
    assert_eq!(st, 202, "{v}");
    let id = v["import"]["id"].as_str().unwrap().to_string();
    assert_eq!(v["import"]["status"], "queued");
    assert_eq!(v["import"]["filename"], "viejo.mbox");
    // One at a time.
    let (st, _) = upload(&ana, format!("{b}/mail/imports"), file.clone().into_bytes()).await;
    assert_eq!(st, 409);

    app.drain().await;
    let v = get(&ana, format!("{b}/mail/imports/{id}")).await["import"].clone();
    assert_eq!(v["status"], "done", "{v}");
    assert_eq!((v["imported"].as_i64(), v["duplicates"].as_i64(), v["failed"].as_i64()), (Some(2), Some(1), Some(0)), "{v}");
    assert_eq!(v["percent"], 100.0);

    let archived = threads(&ana, b, "folder=archive").await;
    assert_eq!(subjects(&archived), ["Hola desde el pasado"]);
    assert_eq!(archived[0]["unread"], false, "imported as read: {}", archived[0]);
    assert!(archived[0]["labels"].as_array().unwrap().iter().any(|x| x == label.as_str()), "{}", archived[0]);
    assert_eq!(subjects(&threads(&ana, b, "folder=sent").await), ["Lo que envié"]);
    assert!(threads(&ana, b, "folder=inbox").await.is_empty(), "nothing in the Inbox, no notifications");
    // Unescaped `>From ` line and the original date.
    let t = get(&ana, format!("{b}/mail/threads/{}", archived[0]["id"].as_str().unwrap())).await;
    let m = &t["messages"][0];
    assert!(m["text_body"].as_str().unwrap().contains("\nFrom here, escaped"), "{m}");

    // Importing the same file again: everything is a duplicate.
    let (st, v) = upload(&ana, format!("{b}/mail/imports"), file.into_bytes()).await;
    assert_eq!(st, 202, "{v}");
    let id2 = v["import"]["id"].as_str().unwrap().to_string();
    app.drain().await;
    let v = get(&ana, format!("{b}/mail/imports/{id2}")).await["import"].clone();
    assert_eq!((v["status"].as_str(), v["imported"].as_i64(), v["duplicates"].as_i64()), (Some("done"), Some(0), Some(3)), "{v}");
    assert_eq!(get(&ana, format!("{b}/mail/imports")).await["imports"].as_array().unwrap().len(), 2);

    // Cancelling before it runs: nothing is imported.
    let (st, v) =
        upload(&ana, format!("{b}/mail/imports"), mbox_message("x@antiguo.example", "Cancelado", "tres@antiguo.example", "z").into_bytes())
            .await;
    assert_eq!(st, 202, "{v}");
    let id3 = v["import"]["id"].as_str().unwrap().to_string();
    let (st, v) = post(&ana, format!("{b}/mail/imports/{id3}/cancel"), json!({})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["import"]["status"], "cancelled");
    app.drain().await;
    assert!(threads(&ana, b, "folder=all&q=Cancelado").await.is_empty());

    // Someone else's import isn't visible.
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    assert_eq!(bruno.get(format!("{b}/mail/imports/{id}")).send().await.unwrap().status(), 404);

    // A full mailbox can't start an import (507), and one that fills up mid-way stops.
    let ana_id = users::user_by_email(&app.db, "ana@rustmail.test").await.unwrap().unwrap().id;
    let mb = app.mailbox_of("ana@rustmail.test").await;
    let used = rustmail::quota::usage(&app.db, &mb).await.unwrap();
    let (st, _) = send(&ana, reqwest::Method::PUT, format!("{b}/admin/mail/quotas/{ana_id}"), json!({"quota_bytes": used + 300})).await;
    assert_eq!(st, 200);
    let mut big = String::new();
    for i in 0..3 {
        big.push_str(&mbox_message("x@antiguo.example", &format!("Grande {i}"), &format!("g{i}@antiguo.example"), &"z".repeat(200)));
    }
    let (st, v) = upload(&ana, format!("{b}/mail/imports"), big.into_bytes()).await;
    assert_eq!(st, 202, "{v}");
    let id4 = v["import"]["id"].as_str().unwrap().to_string();
    app.drain().await;
    let v = get(&ana, format!("{b}/mail/imports/{id4}")).await["import"].clone();
    assert_eq!(v["status"], "failed", "{v}");
    assert!(v["error"].as_str().unwrap().contains("storage limit"), "{v}");
    assert!(v["imported"].as_i64().unwrap() < 3, "{v}");
    let (st, _) = send(&ana, reqwest::Method::PUT, format!("{b}/admin/mail/quotas/{ana_id}"), json!({"quota_bytes": 1})).await;
    assert_eq!(st, 200);
    let (st, _) = upload(&ana, format!("{b}/mail/imports"), b"From a@b Mon Jan  1 10:00:00 2024\nSubject: x\n\ny\n".to_vec()).await;
    assert_eq!(st, 507);
}
