//! Sending and operations end to end: SRS when forwarding (and reversing bounces), the bounce address
//! of auto-replies, relay retries and non-delivery notices, bounce and complaint reports with the
//! suppression list, storage cleanup, health and metrics, and scheduled backups to a local directory.

use rustmail::{
    api::{self, AppState, HttpConfig},
    auth::NoAuth,
    blob::{BlobStore, FsBlobStore},
    cleanup::{self, CleanupConfig},
    crypto::{
        backup,
        kek::{KeySource, LocalKek},
        keys::{Keyring, MasterKey},
    },
    db::{self, Db},
    directory::{Directory, RcptCheck},
    events::Events,
    ingest::{self, Ingestor},
    queue::Queue,
    smtp::{INBOUND_JOB, InboundJob, InboundRecipient},
    srs, users, util,
};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime},
};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

struct App {
    base: String,
    root: String,
    db: Db,
    queue: Queue,
    ing: Ingestor,
    blob_root: PathBuf,
    _dir: (tempfile::TempDir, rustmail::db::testing::TestDb),
}

async fn start_with(relay_url: Option<String>) -> App {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let dir = tempfile::tempdir().unwrap();
    let tdb = db::testing::new().await;
    let db = tdb.pool.clone();
    users::create_user(&db, "ana@rustmail.test", "Ana", "clave-segura-1").await.unwrap(); // admin
    users::create_user(&db, "bruno@rustmail.test", "Bruno", "clave-segura-2").await.unwrap();
    let blob_root = dir.path().join("blobs");
    let blobs: Arc<dyn BlobStore> = Arc::new(FsBlobStore::new(&blob_root));
    let events = Events::default();
    let mut ing = Ingestor::new(db.clone(), blobs, Arc::new(NoAuth), events.clone());
    ing.relay_url = relay_url;
    ing.hostname = "mx.rustmail.test".into();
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
    App { base: format!("http://{addr}/api"), root: format!("http://{addr}"), db, queue, ing, blob_root, _dir: (dir, tdb) }
}

async fn start() -> App {
    start_with(None).await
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

    /// Delivers `raw` from outside to `rcpts` (address, mailbox id) and processes the queue.
    async fn inbound(&self, envelope_from: &str, rcpts: Vec<InboundRecipient>, raw: &str) {
        let key = self.ing.blobs.put(raw.as_bytes()).await.unwrap();
        let job = InboundJob {
            blob_key: key,
            size: raw.len(),
            remote_ip: "192.0.2.10".into(),
            helo: "mail.example".into(),
            envelope_from: envelope_from.into(),
            recipients: rcpts,
            received_at: util::now(),
            trusted: false,
        };
        self.queue.enqueue(INBOUND_JOB, &job).await.unwrap();
        self.drain().await;
    }

    /// Delivers to an address the way the SMTP server would: through the directory.
    async fn receive_at(&self, to: &str, envelope_from: &str, raw: &str) {
        let RcptCheck::Accept(mbs) = Directory::new(self.db.clone()).check_recipient(to).await.unwrap() else {
            panic!("{to} should be accepted");
        };
        let rcpts = mbs.into_iter().map(|m| InboundRecipient { address: to.into(), mailbox_id: m }).collect();
        self.inbound(envelope_from, rcpts, raw).await;
    }

    /// Outbound (relay) jobs: (envelope sender, recipients, status, last error).
    async fn outbound(&self) -> Vec<(String, Vec<String>, String, Option<String>)> {
        let rows: Vec<(String, String, Option<String>)> =
            sqlx::query_as("SELECT payload, status, last_error FROM jobs WHERE kind = 'outbound' ORDER BY created_at, seq")
                .fetch_all(&self.db)
                .await
                .unwrap();
        rows.into_iter()
            .map(|(p, status, err)| {
                let v: Value = serde_json::from_str(&p).unwrap();
                let rcpts = v["recipients"].as_array().unwrap().iter().map(|r| r.as_str().unwrap().to_string()).collect();
                (v["from"].as_str().unwrap().to_string(), rcpts, status, err)
            })
            .collect()
    }

    async fn inbox_subjects(&self, email: &str) -> Vec<String> {
        let u = users::user_by_email(&self.db, email).await.unwrap().unwrap();
        sqlx::query_scalar("SELECT COALESCE(subject, '') FROM messages WHERE mailbox_id = $1 AND folder = 'inbox' ORDER BY received_at, id")
            .bind(&u.mailbox_id)
            .fetch_all(&self.db)
            .await
            .unwrap()
    }
}

fn mail(from: &str, to: &str, subject: &str, message_id: &str) -> String {
    format!(
        "From: {from}\r\nTo: {to}\r\nSubject: {subject}\r\nMessage-ID: <{message_id}>\r\nMIME-Version: 1.0\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\r\nHola.\r\n"
    )
}

fn dsn(to: &str, failed: &str, status: &str, original_id: &str, original_from: &str) -> String {
    format!(
        "From: Mail Delivery System <MAILER-DAEMON@mx.remoto.example>\r\nTo: {to}\r\nSubject: Undelivered Mail\r\n\
         Message-ID: <dsn-{original_id}>\r\nMIME-Version: 1.0\r\n\
         Content-Type: multipart/report; report-type=delivery-status; boundary=\"b1\"\r\n\r\n\
         --b1\r\nContent-Type: text/plain\r\n\r\nNo se pudo entregar.\r\n\
         --b1\r\nContent-Type: message/delivery-status\r\n\r\nReporting-MTA: dns; mx.remoto.example\r\n\r\n\
         Final-Recipient: rfc822; {failed}\r\nAction: failed\r\nStatus: {status}\r\nDiagnostic-Code: smtp; 550 {status} No such user\r\n\r\n\
         --b1\r\nContent-Type: text/rfc822-headers\r\n\r\nFrom: {original_from}\r\nTo: {failed}\r\nMessage-ID: <{original_id}>\r\nSubject: Hola\r\n\r\n\
         --b1--\r\n"
    )
}

fn arf(to: &str, complainer: &str, original_id: &str, original_from: &str) -> String {
    format!(
        "From: fbl@isp.example\r\nTo: {to}\r\nSubject: Complaint\r\nMessage-ID: <arf-{original_id}>\r\nMIME-Version: 1.0\r\n\
         Content-Type: multipart/report; report-type=feedback-report; boundary=\"b2\"\r\n\r\n\
         --b2\r\nContent-Type: text/plain\r\n\r\nQueja.\r\n\
         --b2\r\nContent-Type: message/feedback-report\r\n\r\nFeedback-Type: abuse\r\nUser-Agent: fbl/1.0\r\nVersion: 1\r\nOriginal-Rcpt-To: <{complainer}>\r\n\r\n\
         --b2\r\nContent-Type: message/rfc822\r\n\r\nFrom: {original_from}\r\nTo: {complainer}\r\nMessage-ID: <{original_id}>\r\nSubject: Oferta\r\n\r\ntexto\r\n\
         --b2--\r\n"
    )
}

async fn call(c: &reqwest::Client, method: reqwest::Method, url: String, body: Value) -> (u16, Value) {
    let r = c.request(method, url).json(&body).send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
}

async fn send(c: &reqwest::Client, base: &str, to: &str, subject: &str) -> (u16, Value) {
    call(c, reqwest::Method::POST, format!("{base}/mail/send"), json!({"to": [to], "subject": subject, "text": "Hola"})).await
}

/// Message-ID of the last message `email` sent.
async fn last_sent_id(db: &Db, email: &str) -> String {
    let u = users::user_by_email(db, email).await.unwrap().unwrap();
    sqlx::query_scalar(
        "SELECT message_id FROM messages WHERE mailbox_id = $1 AND folder = 'sent' ORDER BY received_at DESC, id DESC LIMIT 1",
    )
    .bind(&u.mailbox_id)
    .fetch_one(db)
    .await
    .unwrap()
}

#[tokio::test]
async fn forwarding_rewrites_the_sender_with_srs_and_bounces_go_back() {
    let app = start().await;
    let ana = users::user_by_email(&app.db, "ana@rustmail.test").await.unwrap().unwrap();
    let now = util::now();
    sqlx::query(
        "INSERT INTO forwarding_addresses (id, user_id, address, status, created_at, verified_at) VALUES ('fwd1', $1, 'yo@personal.example', 'verified', $2, $2)",
    )
    .bind(&ana.id)
    .bind(now)
    .execute(&app.db)
    .await
    .unwrap();
    sqlx::query("INSERT INTO mail_forwarding (user_id, enabled, address, disposition, updated_at) VALUES ($1, TRUE, 'yo@personal.example', 'keep', $2)")
        .bind(&ana.id)
        .bind(now)
        .execute(&app.db)
        .await
        .unwrap();

    app.receive_at(
        "ana@rustmail.test",
        "marta@cliente.example",
        &mail("marta@cliente.example", "ana@rustmail.test", "Presupuesto", "p1@cliente.example"),
    )
    .await;
    let out = app.outbound().await;
    assert_eq!(out.len(), 1, "{out:?}");
    let (from, rcpts, status, _) = &out[0];
    assert_eq!(rcpts, &vec!["yo@personal.example".to_string()]);
    assert_eq!(status, "queued", "no relay: retried later");
    assert!(from.starts_with("SRS0=") && from.ends_with("=cliente.example=marta@rustmail.test"), "{from}");

    // A forged or tampered SRS address is refused at RCPT TO; ours is accepted without a mailbox.
    let dir = Directory::new(app.db.clone());
    assert!(matches!(dir.check_recipient(&from.replace("=marta@", "=pedro@")).await.unwrap(), RcptCheck::UnknownUser));
    assert!(matches!(dir.check_recipient("SRS0=abcd=AA=x.example=y@rustmail.test").await.unwrap(), RcptCheck::UnknownUser));
    match dir.check_recipient(from).await.unwrap() {
        RcptCheck::Accept(m) => assert_eq!(m, vec![srs::MAILBOX.to_string()]),
        other => panic!("{other:?}"),
    }

    // The destination bounces it: the bounce goes on to the original sender with a null sender.
    let before = app.inbox_subjects("ana@rustmail.test").await;
    app.receive_at(from, "", &dsn(from, "yo@personal.example", "5.2.2", "p1@cliente.example", "marta@cliente.example")).await;
    let out = app.outbound().await;
    assert_eq!(out.len(), 2, "{out:?}");
    assert_eq!(out[1].0, "", "null envelope sender: it can never bounce back here");
    assert_eq!(out[1].1, vec!["marta@cliente.example".to_string()]);
    assert_eq!(app.inbox_subjects("ana@rustmail.test").await, before, "the bounce doesn't land in Ana's mailbox");

    // Senders of our own domains aren't rewritten; the null sender stays null.
    assert_eq!(srs::forward_sender(&app.db, "bruno@rustmail.test", "rustmail.test").await.unwrap(), "bruno@rustmail.test");
    assert_eq!(srs::forward_sender(&app.db, "", "rustmail.test").await.unwrap(), "");
}

#[tokio::test]
async fn auto_replies_use_the_bounce_address() {
    let app = start().await;
    let b = &app.base;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    let now = util::now();
    let (st, v) = call(
        &bruno,
        reqwest::Method::PUT,
        format!("{b}/mail/vacation"),
        json!({"enabled": true, "starts_at": now - 60, "ends_at": now + 86400, "subject": "Fuera", "text": "Vuelvo el lunes."}),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    app.receive_at(
        "bruno@rustmail.test",
        "cliente@fuera.example",
        &mail("cliente@fuera.example", "bruno@rustmail.test", "Pedido", "q1@fuera.example"),
    )
    .await;
    let out = app.outbound().await;
    assert_eq!(out.len(), 1, "{out:?}");
    assert_eq!(out[0].0, "rustmail-bounces@rustmail.test");

    // Its bounce is recorded as a report and never reaches Bruno's mailbox.
    let before = app.inbox_subjects("bruno@rustmail.test").await;
    let reply_id = last_sent_id(&app.db, "bruno@rustmail.test").await;
    app.receive_at(
        "rustmail-bounces@rustmail.test",
        "",
        &dsn("rustmail-bounces@rustmail.test", "cliente@fuera.example", "5.1.1", &reply_id, "bruno@rustmail.test"),
    )
    .await;
    assert_eq!(app.inbox_subjects("bruno@rustmail.test").await, before);
    let (kind, verified): (String, bool) =
        sqlx::query_as("SELECT kind, verified FROM mail_reports WHERE address = 'cliente@fuera.example'").fetch_one(&app.db).await.unwrap();
    assert_eq!(kind, "bounce");
    assert!(verified, "it refers to the auto-reply really sent from here");
    let n: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM suppressions WHERE address = 'cliente@fuera.example'").fetch_one(&app.db).await.unwrap();
    assert_eq!(n, 1);
}

#[tokio::test]
async fn bounces_and_complaints_feed_the_suppression_list() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;

    assert_eq!(send(&ana, b, "nadie@remoto.example", "Hola").await.0, 200);
    app.drain().await;
    let sent_id = last_sent_id(&app.db, "ana@rustmail.test").await;

    // A real hard bounce (it refers to a message Ana sent to that address): suppressed.
    app.receive_at("ana@rustmail.test", "", &dsn("ana@rustmail.test", "Nadie@Remoto.example", "5.1.1", &sent_id, "ana@rustmail.test"))
        .await;
    // A forged one (nobody sent that message) and a mailbox-full one: recorded, not suppressed.
    app.receive_at(
        "ana@rustmail.test",
        "",
        &dsn("ana@rustmail.test", "otro@remoto.example", "5.1.1", "falso@x.example", "ana@rustmail.test"),
    )
    .await;
    assert_eq!(send(&ana, b, "lleno@remoto.example", "Hola").await.0, 200);
    app.drain().await;
    let full_id = last_sent_id(&app.db, "ana@rustmail.test").await;
    app.receive_at("ana@rustmail.test", "", &dsn("ana@rustmail.test", "lleno@remoto.example", "5.2.2", &full_id, "ana@rustmail.test"))
        .await;
    // The same report twice counts once.
    app.receive_at("ana@rustmail.test", "", &dsn("ana@rustmail.test", "Nadie@Remoto.example", "5.1.1", &sent_id, "ana@rustmail.test"))
        .await;
    // The bounce is still delivered to Ana, as usual.
    assert!(app.inbox_subjects("ana@rustmail.test").await.iter().any(|s| s == "Undelivered Mail"));

    // A spam complaint about a message Ana sent: suppressed too.
    assert_eq!(send(&ana, b, "enfadado@isp.example", "Oferta").await.0, 200);
    app.drain().await;
    let offer_id = last_sent_id(&app.db, "ana@rustmail.test").await;
    app.receive_at(
        "ana@rustmail.test",
        "fbl@isp.example",
        &arf("ana@rustmail.test", "enfadado@isp.example", &offer_id, "ana@rustmail.test"),
    )
    .await;

    // Sending to them is refused with a clear message, from any sender; others go out.
    let (st, v) = send(&bruno, b, "NADIE@remoto.example", "Otra vez").await;
    assert_eq!(st, 400, "{v}");
    assert!(v["error"].as_str().unwrap().contains("suppression list"), "{v}");
    assert_eq!(send(&ana, b, "enfadado@isp.example", "Otra oferta").await.0, 400);
    assert_eq!(send(&ana, b, "otro@remoto.example", "Sí").await.0, 200);
    assert_eq!(send(&ana, b, "lleno@remoto.example", "Sí").await.0, 200);

    // Admin: the list, the reports, and removing an address.
    assert_eq!(call(&bruno, reqwest::Method::GET, format!("{b}/admin/suppressions"), Value::Null).await.0, 403);
    let (st, v) = call(&ana, reqwest::Method::GET, format!("{b}/admin/suppressions"), Value::Null).await;
    assert_eq!(st, 200);
    assert_eq!(v["total"], 2, "{v}");
    let items = v["items"].as_array().unwrap();
    let nadie = items.iter().find(|i| i["address"] == "nadie@remoto.example").expect("lowercase");
    assert_eq!(nadie["reason"], "bounce");
    assert_eq!(nadie["hits"], 1);
    assert!(nadie["detail"].as_str().unwrap().starts_with("5.1.1"));
    assert_eq!(items.iter().find(|i| i["address"] == "enfadado@isp.example").unwrap()["reason"], "complaint");
    let (_, v) = call(&ana, reqwest::Method::GET, format!("{b}/admin/suppressions?q=isp"), Value::Null).await;
    assert_eq!(v["items"].as_array().unwrap().len(), 1);

    let (st, v) = call(&ana, reqwest::Method::GET, format!("{b}/admin/mail-reports"), Value::Null).await;
    assert_eq!(st, 200);
    let reports = v["items"].as_array().unwrap();
    assert_eq!(reports.len(), 4, "{v}");
    let forged = reports.iter().find(|r| r["address"] == "otro@remoto.example").unwrap();
    assert_eq!(forged["verified"], false);

    let id = nadie["id"].as_str().unwrap();
    assert_eq!(call(&bruno, reqwest::Method::DELETE, format!("{b}/admin/suppressions/{id}"), Value::Null).await.0, 403);
    assert_eq!(call(&ana, reqwest::Method::DELETE, format!("{b}/admin/suppressions/{id}"), Value::Null).await.0, 200);
    assert_eq!(call(&ana, reqwest::Method::DELETE, format!("{b}/admin/suppressions/{id}"), Value::Null).await.0, 404);
    assert_eq!(send(&ana, b, "nadie@remoto.example", "De nuevo").await.0, 200);
}

/// A tiny SMTP relay that rejects recipients whose address contains "rechaza" (550 5.1.1).
async fn fake_relay() -> (String, Arc<std::sync::Mutex<Vec<String>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let delivered = Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = delivered.clone();
    tokio::spawn(async move {
        loop {
            let Ok((sock, _)) = listener.accept().await else { return };
            let log = log.clone();
            tokio::spawn(async move {
                let (r, mut w) = sock.into_split();
                let mut r = BufReader::new(r);
                let _ = w.write_all(b"220 relay.test ESMTP\r\n").await;
                let mut rcpts: Vec<String> = Vec::new();
                let mut line = String::new();
                loop {
                    line.clear();
                    if r.read_line(&mut line).await.unwrap_or(0) == 0 {
                        return;
                    }
                    let up = line.to_ascii_uppercase();
                    let reply: &[u8] = if up.starts_with("EHLO") {
                        b"250-relay.test\r\n250 8BITMIME\r\n"
                    } else if up.starts_with("RCPT") {
                        if line.contains("rechaza") {
                            b"550 5.1.1 No such user\r\n"
                        } else {
                            rcpts.push(line.trim().to_string());
                            b"250 OK\r\n"
                        }
                    } else if up.starts_with("DATA") {
                        let _ = w.write_all(b"354 go\r\n").await;
                        loop {
                            line.clear();
                            if r.read_line(&mut line).await.unwrap_or(0) == 0 || line == ".\r\n" {
                                break;
                            }
                        }
                        log.lock().unwrap().append(&mut rcpts);
                        b"250 queued\r\n"
                    } else if up.starts_with("QUIT") {
                        let _ = w.write_all(b"221 bye\r\n").await;
                        return;
                    } else {
                        b"250 OK\r\n"
                    };
                    if w.write_all(reply).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    (format!("smtp://{addr}"), delivered)
}

#[tokio::test]
async fn relay_rejections_notify_the_sender_and_deliver_the_rest() {
    let (url, delivered) = fake_relay().await;
    let app = start_with(Some(url)).await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let (st, v) = call(
        &ana,
        reqwest::Method::POST,
        format!("{b}/mail/send"),
        json!({"to": ["bien@remoto.example", "rechaza@remoto.example"], "subject": "Mitad", "text": "Hola"}),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    app.drain().await;
    let delivered = delivered.lock().unwrap().clone();
    assert!(delivered.iter().any(|r| r.contains("bien@remoto.example")), "{delivered:?}");
    assert!(!delivered.iter().any(|r| r.contains("rechaza")));
    let out = app.outbound().await;
    assert_eq!(out.len(), 3, "the original, split into one job per recipient: {out:?}");
    let rejected = out.iter().find(|o| o.1 == vec!["rechaza@remoto.example".to_string()]).unwrap();
    assert_eq!(rejected.2, "dead");
    assert!(rejected.3.as_deref().unwrap().contains("550"), "{rejected:?}");
    assert!(out.iter().filter(|o| o.2 == "done").count() == 2);
    // Ana gets a non-delivery notice for the rejected one only.
    let inbox = app.inbox_subjects("ana@rustmail.test").await;
    assert_eq!(inbox.iter().filter(|s| s.starts_with("Undeliverable")).count(), 1, "{inbox:?}");
}

#[tokio::test]
async fn relay_failures_are_retried_for_five_days_then_reported() {
    let app = start().await; // no relay: every attempt is a temporary failure
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    assert_eq!(send(&ana, b, "lejos@remoto.example", "Paciencia").await.0, 200);
    app.drain().await;
    let (status, attempts, run_at, expires_at): (String, i64, i64, Option<i64>) =
        sqlx::query_as("SELECT status, attempts, run_at, expires_at FROM jobs WHERE kind = 'outbound'").fetch_one(&app.db).await.unwrap();
    let now = util::now();
    assert_eq!((status.as_str(), attempts), ("queued", 1));
    assert!(run_at > now, "retried later");
    let deadline = expires_at.expect("deadline set on the first failure");
    assert!((deadline - now - 5 * 86_400).abs() < 60, "5 days");

    // Many attempts later, still within the window: still queued (the queue's 8-attempt limit doesn't apply).
    sqlx::query("UPDATE jobs SET attempts = 30, run_at = 0 WHERE kind = 'outbound'").execute(&app.db).await.unwrap();
    app.drain().await;
    let status: String = sqlx::query_scalar("SELECT status FROM jobs WHERE kind = 'outbound'").fetch_one(&app.db).await.unwrap();
    assert_eq!(status, "queued");
    assert!(app.inbox_subjects("ana@rustmail.test").await.is_empty());

    // Past the deadline: given up and Ana gets a notice.
    sqlx::query("UPDATE jobs SET run_at = 0, expires_at = $1 WHERE kind = 'outbound'").bind(now - 1).execute(&app.db).await.unwrap();
    app.drain().await;
    let (status, err): (String, String) =
        sqlx::query_as("SELECT status, last_error FROM jobs WHERE kind = 'outbound'").fetch_one(&app.db).await.unwrap();
    assert_eq!(status, "dead");
    assert!(err.contains("5 days"), "{err}");
    assert_eq!(app.inbox_subjects("ana@rustmail.test").await.len(), 1, "one non-delivery notice");

    // Retrying it by hand starts a new window.
    let id: String = sqlx::query_scalar("SELECT id FROM jobs WHERE kind = 'outbound'").fetch_one(&app.db).await.unwrap();
    assert_eq!(call(&ana, reqwest::Method::POST, format!("{b}/admin/queue/{id}/retry"), json!({})).await.0, 200);
    let exp: Option<i64> = sqlx::query_scalar("SELECT expires_at FROM jobs WHERE id = $1").bind(&id).fetch_one(&app.db).await.unwrap();
    assert_eq!(exp, None);
}

fn age(root: &Path, key: &str, hours: u64) {
    let f = std::fs::File::options().write(true).open(root.join(key)).unwrap();
    f.set_modified(SystemTime::now() - Duration::from_secs(hours * 3600)).unwrap();
}

#[tokio::test]
async fn cleanup_frees_space_and_keeps_what_is_used() {
    let app = start().await;
    let b = &app.base;
    let ana_c = app.login("ana@rustmail.test", "clave-segura-1").await;
    let ana = users::user_by_email(&app.db, "ana@rustmail.test").await.unwrap().unwrap();
    let now = util::now();

    // A delivered message (referenced by `messages`), an orphan, a fresh orphan and a blob only a queued job uses.
    app.receive_at("ana@rustmail.test", "x@fuera.example", &mail("x@fuera.example", "ana@rustmail.test", "Guardar", "g1@fuera.example"))
        .await;
    let kept: String =
        sqlx::query_scalar("SELECT blob_key FROM messages WHERE mailbox_id = $1").bind(&ana.mailbox_id).fetch_one(&app.db).await.unwrap();
    let orphan = app.ing.blobs.put(b"nadie me usa").await.unwrap();
    let fresh = app.ing.blobs.put(b"recien escrito").await.unwrap();
    let in_job = app.ing.blobs.put(b"en un trabajo").await.unwrap();
    app.queue.enqueue_at("custom", &json!({"blob_key": in_job}), now + 3600).await.unwrap();
    // Uploads: an old one nothing uses, an old one a draft uses, a recent one.
    let mut uploads = Vec::new();
    for (id, created) in [("upl_viejo", now - 10 * 86_400), ("upl_borrador", now - 10 * 86_400), ("upl_nuevo", now)] {
        let key = app.ing.blobs.put(id.as_bytes()).await.unwrap();
        sqlx::query("INSERT INTO compose_uploads (id, user_id, filename, content_type, size, blob_key, created_at) VALUES ($1, $2, 'a.txt', 'text/plain', 3, $3, $4)")
            .bind(id)
            .bind(&ana.id)
            .bind(&key)
            .bind(created)
            .execute(&app.db)
            .await
            .unwrap();
        uploads.push(key);
    }
    sqlx::query("INSERT INTO drafts (id, user_id, attachments, created_at, updated_at) VALUES ('drf1', $1, '[\"upl_borrador\"]', $2, $2)")
        .bind(&ana.id)
        .bind(now)
        .execute(&app.db)
        .await
        .unwrap();
    for key in [&kept, &orphan, &in_job, &uploads[0], &uploads[1], &uploads[2]] {
        age(&app.blob_root, key, 48);
    }
    // Jobs: an old finished one, a recent finished one. Sessions: an expired one.
    sqlx::query("INSERT INTO jobs (id, kind, payload, status, run_at, created_at) VALUES ('job_viejo', 'x', '{}', 'done', 0, $1), ('job_nuevo', 'x', '{}', 'done', 0, $2)")
        .bind(now - 40 * 86_400)
        .bind(now)
        .execute(&app.db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO sessions (token_hash, user_id, created_at, expires_at) VALUES ('caducada', $1, 0, $2)")
        .bind(&ana.id)
        .bind(now - 10)
        .execute(&app.db)
        .await
        .unwrap();

    let cfg = CleanupConfig::default();
    let s = cleanup::run_once(&app.db, app.ing.blobs.as_ref(), &app.blob_root, &cfg).await.unwrap().expect("not locked");
    let exists = |k: &str| app.blob_root.join(k).exists();
    assert!(exists(&kept) && exists(&fresh) && exists(&in_job), "used or too new");
    assert!(exists(&uploads[1]) && exists(&uploads[2]), "upload in a draft, recent upload");
    assert!(!exists(&orphan) && !exists(&uploads[0]), "orphans go");
    assert_eq!(s.blobs_deleted, 2, "{s:?}");
    assert!(s.bytes_freed > 0);
    assert_eq!(s.uploads_deleted, 1);
    assert_eq!(s.jobs_deleted, 1);
    assert!(s.sessions_deleted >= 1);
    let jobs: Vec<String> = sqlx::query_scalar("SELECT id FROM jobs WHERE kind = 'x' ORDER BY id").fetch_all(&app.db).await.unwrap();
    assert_eq!(jobs, vec!["job_nuevo"]);
    // The message is still readable.
    assert_eq!(app.inbox_subjects("ana@rustmail.test").await, vec!["Guardar"]);

    // Admin: the runs and asking for one now.
    let (st, v) = call(&ana_c, reqwest::Method::GET, format!("{b}/admin/storage/cleanup"), Value::Null).await;
    assert_eq!(st, 200);
    assert_eq!(v["runs"].as_array().unwrap().len(), 1);
    assert_eq!(v["total"]["blobs_deleted"], 2);
    assert_eq!(v["config"]["blob_grace_hours"], 24);
    assert_eq!(call(&ana_c, reqwest::Method::POST, format!("{b}/admin/storage/cleanup"), json!({})).await.0, 202);
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    assert_eq!(call(&bruno, reqwest::Method::POST, format!("{b}/admin/storage/cleanup"), json!({})).await.0, 403);

    // A second run finds nothing more.
    let s = cleanup::run_once(&app.db, app.ing.blobs.as_ref(), &app.blob_root, &cfg).await.unwrap().unwrap();
    assert_eq!(s.blobs_deleted, 0);
}

#[tokio::test]
async fn health_and_metrics() {
    // Only this test reads the token (the variable is process-wide).
    // SAFETY: set before any request that reads it; no other test in this binary reads it.
    unsafe { std::env::set_var("RUSTMAIL_METRICS_TOKEN", "token-de-metricas-123") };
    let app = start().await;
    let http = reqwest::Client::new();
    let r = http.get(format!("{}/healthz", app.root)).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(r.text().await.unwrap(), "ok\n");
    assert_eq!(http.get(format!("{}/readyz", app.root)).send().await.unwrap().status(), 200);
    // Health checks answer under any host name.
    let r = http.get(format!("{}/healthz", app.root)).header("Host", "otro.example").send().await.unwrap();
    assert_eq!(r.status(), 200);

    let r = http.get(format!("{}/metrics", app.root)).send().await.unwrap();
    assert_eq!(r.status(), 401);
    assert!(r.headers().get("www-authenticate").is_some());
    assert_eq!(http.get(format!("{}/metrics", app.root)).bearer_auth("otro").send().await.unwrap().status(), 401);
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    assert_eq!(bruno.get(format!("{}/metrics", app.root)).send().await.unwrap().status(), 401);

    let r = http.get(format!("{}/metrics", app.root)).bearer_auth("token-de-metricas-123").send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert!(r.headers()["content-type"].to_str().unwrap().starts_with("text/plain; version=0.0.4"));
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    assert_eq!(send(&ana, &app.base, "x@remoto.example", "Métrica").await.0, 200);
    let body = ana.get(format!("{}/metrics", app.root)).send().await.unwrap().text().await.unwrap();
    for needle in [
        "# TYPE rustmail_jobs gauge",
        "rustmail_jobs{kind=\"outbound\",status=\"queued\"} 1",
        "rustmail_messages_received_total{via=\"smtp\"}",
        "rustmail_delivery_failures_total{via=\"relay\",kind=\"permanent\"}",
        "rustmail_suppressions 0",
        "rustmail_sessions_active",
        "rustmail_uptime_seconds",
        "rustmail_db_pool_max_connections",
    ] {
        assert!(body.contains(needle), "{needle} missing in:\n{body}");
    }
}

#[tokio::test]
async fn scheduled_backups_to_a_local_directory() {
    let app = start().await;
    let master = MasterKey::new(Arc::new(LocalKek::generate(KeySource::Env)));
    Keyring::open(&app.db, master.clone()).await.unwrap();
    app.ing.blobs.put(b"correo que va en la copia").await.unwrap();
    let out = app._dir.0.path().join("copias");
    let sched =
        backup::Schedule { enabled: true, interval_hours: 24, retention: 2, include_blobs: true, destination: backup::DEST_LOCAL.into() };
    let url = app._dir.1.url.clone();
    let mut names = Vec::new();
    for _ in 0..3 {
        let v = backup::run_local(&app.db, &url, &master, &app.blob_root, &out, &sched).await.unwrap();
        assert_eq!(v["destination"], "local");
        names.push(v["key"].as_str().unwrap().to_string());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let mut files: Vec<String> = std::fs::read_dir(&out).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    files.sort();
    let mut expected = names[1..].to_vec();
    expected.sort();
    assert_eq!(files, expected, "retention keeps the 2 newest, no temp files left");
    for f in &files {
        assert!(f.starts_with("rustmail-backup-") && f.ends_with(".obk"));
        let data = std::fs::read(out.join(f)).unwrap();
        assert!(!data.windows(9).any(|w| w == b"correo qu"), "encrypted");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(out.join(f)).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT location, key FROM enc_backups ORDER BY created_at, id").fetch_all(&app.db).await.unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|r| r.0 == "local"));
    // Without RUSTMAIL_BACKUP_DIR the local destination isn't ready (the server never writes elsewhere).
    assert!(backup::destination_ready(&app.db, backup::DEST_LOCAL).await.is_err());
    assert!(backup::destination_ready(&app.db, "ftp").await.is_err());
}
