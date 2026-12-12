//! Calendar end to end: iCalendar invitations, answers (in the app, from the email link and from
//! another calendar's reply), change and cancellation notices, free/busy and booking pages.

use rustmail::{
    api::{self, AppState, HttpConfig},
    auth::NoAuth,
    blob::{BlobStore, FsBlobStore},
    db::{self, Db},
    events::Events,
    ingest::{self, Ingestor},
    queue::Queue,
    smtp::{INBOUND_JOB, InboundJob, InboundRecipient},
    users,
};
use serde_json::{Value, json};
use std::sync::Arc;

struct App {
    base: String,
    db: Db,
    queue: Queue,
    ing: Ingestor,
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
    App { base: format!("http://{addr}/api"), db, queue, ing, _dir: (dir, tdb) }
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

    /// Emails waiting to go out to `rcpt`, as raw MIME.
    async fn outbound_to(&self, rcpt: &str) -> Vec<String> {
        let payloads: Vec<String> =
            sqlx::query_scalar("SELECT payload FROM jobs WHERE kind = 'outbound' ORDER BY seq").fetch_all(&self.db).await.unwrap();
        let mut out = Vec::new();
        for p in payloads {
            let v: Value = serde_json::from_str(&p).unwrap();
            if v["recipients"].as_array().unwrap().iter().any(|r| r == rcpt) {
                let raw = self.ing.blobs.get(v["blob_key"].as_str().unwrap()).await.unwrap();
                // Raw (headers, attachment names) plus each part decoded (they may go encoded).
                let mut text = String::from_utf8_lossy(&raw).into_owned();
                let msg = mail_parser::MessageParser::default().parse(&raw).unwrap();
                for p in &msg.parts {
                    if let Some(t) = p.text_contents() {
                        text.push('\n');
                        text.push_str(t);
                    }
                }
                out.push(text);
            }
        }
        out
    }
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

fn status_of(ev: &Value, email: &str) -> String {
    ev["attendees"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["email"] == email)
        .map(|a| a["status"].as_str().unwrap().to_string())
        .unwrap_or_default()
}

async fn event(c: &reqwest::Client, b: &str, id: &str, at: i64) -> Value {
    let l = get(c, format!("{b}/calendar/events?from={}&to={}", at - 86400, at + 86400)).await;
    l["events"].as_array().unwrap().iter().find(|e| e["id"] == id).cloned().unwrap_or(Value::Null)
}

/// Subjects of the threads in a user's mailbox.
async fn subjects(c: &reqwest::Client, b: &str) -> Vec<String> {
    let l = get(c, format!("{b}/mail/threads?folder=all")).await;
    l["threads"].as_array().unwrap().iter().map(|t| t["subject"].as_str().unwrap_or_default().to_string()).collect()
}

#[tokio::test]
async fn invitations_answers_and_notices() {
    let app = start().await;
    let b = app.base.clone();
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    let anon = reqwest::Client::new();

    let start = 1_900_000_000i64;
    let (st, ev) = post(
        &ana,
        format!("{b}/calendar/events"),
        json!({"title": "Plan Q1", "start_at": start, "end_at": start + 3600, "attendees": ["bruno@rustmail.test", "carla@example.org"], "with_meet": true}),
    )
    .await;
    assert_eq!(st, 200, "{ev}");
    let id = ev["event"]["id"].as_str().unwrap().to_string();
    app.drain().await;

    // Bruno (same organization) gets it in his inbox, with the iCalendar.
    let inv = get(&bruno, format!("{b}/mail/threads?q=subject:invitation")).await;
    assert_eq!(inv["threads"].as_array().unwrap().len(), 1);
    let blob: String = sqlx::query_scalar(
        "SELECT m.blob_key FROM messages m JOIN users u ON u.mailbox_id = m.mailbox_id WHERE u.email = 'bruno@rustmail.test' AND m.subject LIKE 'Invitation:%'",
    )
    .fetch_one(&app.db)
    .await
    .unwrap();
    let raw = String::from_utf8_lossy(&app.ing.blobs.get(&blob).await.unwrap()).into_owned();
    assert!(raw.contains("text/calendar"), "{raw}");
    assert!(raw.contains("METHOD:REQUEST"));
    assert!(raw.contains(&format!("UID:{id}@rustmail.test")));
    assert!(raw.contains("/rsvp/"), "personal answer link");
    // Carla (outside) gets hers through the outbound queue, with her own link.
    let out = app.outbound_to("carla@example.org").await;
    assert_eq!(out.len(), 1);
    assert!(out[0].contains("METHOD:REQUEST") && out[0].contains("invite.ics"));
    // Ana doesn't get a copy in Sent.
    assert!(subjects(&ana, &b).await.iter().all(|s| !s.starts_with("Invitation:")));

    // Bruno answers in the app.
    let (st, r) = post(&bruno, format!("{b}/calendar/events/{id}/rsvp"), json!({"status": "accepted"})).await;
    assert_eq!(st, 200, "{r}");
    assert_eq!(r["event"]["my_status"], "accepted");
    let (st, _) = post(&bruno, format!("{b}/calendar/events/{id}/rsvp"), json!({"status": "maybe"})).await;
    assert_eq!(st, 400);
    let (st, _) = post(&ana, format!("{b}/calendar/events/{id}/rsvp"), json!({"status": "accepted"})).await;
    assert_eq!(st, 404, "the organizer isn't a guest");

    // Carla answers from the link in her email, without an account.
    let token: String = sqlx::query_scalar("SELECT token FROM event_attendees WHERE event_id = $1 AND email = 'carla@example.org'")
        .bind(&id)
        .fetch_one(&app.db)
        .await
        .unwrap();
    assert!(out[0].contains(&token));
    let i = get(&anon, format!("{b}/public/invitations/{token}")).await;
    assert_eq!(i["invitation"]["title"], "Plan Q1");
    assert_eq!(i["invitation"]["organizer"], "Ana Ventas");
    assert!(i["meet_url"].as_str().unwrap().contains("/meet/"));
    let (st, _) = post(&anon, format!("{b}/public/invitations/{token}"), json!({"status": "declined"})).await;
    assert_eq!(st, 200);
    let r = anon.get(format!("{b}/public/invitations/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA")).send().await.unwrap();
    assert_eq!(r.status(), 404);
    let e = event(&ana, &b, &id, start).await;
    assert_eq!(status_of(&e, "bruno@rustmail.test"), "accepted");
    assert_eq!(status_of(&e, "carla@example.org"), "declined");

    // Bruno's calendar answers with an iCalendar REPLY (as Outlook or Apple do): it's applied.
    let reply = format!(
        "From: Bruno <bruno@rustmail.test>\r\nTo: ana@rustmail.test\r\nSubject: Tentative: Plan Q1\r\nMIME-Version: 1.0\r\n\
         Content-Type: text/calendar; method=REPLY; charset=UTF-8\r\n\r\n\
         BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:REPLY\r\nBEGIN:VEVENT\r\nUID:{id}@rustmail.test\r\n\
         ATTENDEE;PARTSTAT=TENTATIVE;CN=Bruno:mailto:bruno@rustmail.test\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    );
    let ana_mailbox: String =
        sqlx::query_scalar("SELECT mailbox_id FROM users WHERE email = 'ana@rustmail.test'").fetch_one(&app.db).await.unwrap();
    let deliver = |raw: String, from: &str, trusted: bool| {
        let (ing, queue, mb, from) = (app.ing.clone(), app.queue.clone(), ana_mailbox.clone(), from.to_string());
        async move {
            let key = ing.blobs.put(raw.as_bytes()).await.unwrap();
            let job = InboundJob {
                blob_key: key,
                size: raw.len(),
                remote_ip: "203.0.113.9".into(),
                helo: "mx.example.org".into(),
                envelope_from: from,
                recipients: vec![InboundRecipient { address: "ana@rustmail.test".into(), mailbox_id: mb }],
                received_at: rustmail::util::now(),
                trusted,
            };
            queue.enqueue(INBOUND_JOB, &job).await.unwrap();
        }
    };
    deliver(reply.clone(), "bruno@rustmail.test", true).await;
    app.drain().await;
    assert_eq!(status_of(&event(&ana, &b, &id, start).await, "bruno@rustmail.test"), "tentative");
    // The same reply without authentication (no DMARC pass) changes nothing.
    deliver(reply.replace("TENTATIVE", "DECLINED"), "bruno@rustmail.test", false).await;
    app.drain().await;
    assert_eq!(status_of(&event(&ana, &b, &id, start).await, "bruno@rustmail.test"), "tentative");

    // A change of time: everyone gets the update and is asked again; SEQUENCE grows.
    let (st, r) =
        send(&ana, reqwest::Method::PATCH, format!("{b}/calendar/events/{id}"), json!({"start_at": start + 1800, "end_at": start + 5400}))
            .await;
    assert_eq!(st, 200, "{r}");
    assert_eq!(r["event"]["sequence"], 1);
    assert_eq!(status_of(&r["event"], "bruno@rustmail.test"), "needs_action");
    app.drain().await;
    assert!(subjects(&bruno, &b).await.iter().any(|s| s.starts_with("Updated: Plan Q1")));
    let out = app.outbound_to("carla@example.org").await;
    assert_eq!(out.len(), 2);
    assert!(out[1].contains("SEQUENCE:1"));
    // A change only of color tells nobody.
    let (st, r) = send(&ana, reqwest::Method::PATCH, format!("{b}/calendar/events/{id}"), json!({"color": "#16a34a"})).await;
    assert_eq!(st, 200);
    assert_eq!(r["event"]["sequence"], 1);
    assert_eq!(app.outbound_to("carla@example.org").await.len(), 2);

    // Carla is taken off: she gets the cancellation; Bruno keeps his link.
    let bruno_token: String = sqlx::query_scalar("SELECT token FROM event_attendees WHERE event_id = $1 AND email = 'bruno@rustmail.test'")
        .bind(&id)
        .fetch_one(&app.db)
        .await
        .unwrap();
    let (st, _) =
        send(&ana, reqwest::Method::PATCH, format!("{b}/calendar/events/{id}"), json!({"attendees": ["bruno@rustmail.test"]})).await;
    assert_eq!(st, 200);
    let out = app.outbound_to("carla@example.org").await;
    assert_eq!(out.len(), 3);
    assert!(out[2].contains("METHOD:CANCEL") && out[2].contains("cancel.ics"));
    let still: String = sqlx::query_scalar("SELECT token FROM event_attendees WHERE event_id = $1 AND email = 'bruno@rustmail.test'")
        .bind(&id)
        .fetch_one(&app.db)
        .await
        .unwrap();
    assert_eq!(still, bruno_token);

    // Free/busy: Ana sees when Bruno is busy (never what).
    let fb = get(
        &ana,
        format!("{b}/calendar/freebusy?emails=bruno@rustmail.test,nadie@rustmail.test&from={}&to={}", start - 3600, start + 86400),
    )
    .await;
    let people = fb["people"].as_array().unwrap();
    let bruno_busy = people.iter().find(|p| p["email"] == "bruno@rustmail.test").unwrap();
    assert_eq!(bruno_busy["busy"], json!([[start + 1800, start + 5400]]));
    assert!(fb.to_string().find("Plan Q1").is_none());
    assert_eq!(fb["unknown"], json!(["nadie@rustmail.test"]));
    // Without guests: only me.
    let fb = get(&ana, format!("{b}/calendar/freebusy?from={}&to={}", start - 3600, start + 86400)).await;
    assert_eq!(fb["people"].as_array().unwrap().len(), 1);

    // Deleting it sends the cancellation.
    let r = ana.delete(format!("{b}/calendar/events/{id}")).send().await.unwrap();
    assert_eq!(r.status(), 200);
    app.drain().await;
    assert!(subjects(&bruno, &b).await.iter().any(|s| s.starts_with("Cancelled: Plan Q1")));
    let r = anon.get(format!("{b}/public/invitations/{bruno_token}")).send().await.unwrap();
    assert_eq!(r.status(), 404, "the link dies with the event");
}

#[tokio::test]
async fn booking_pages() {
    let app = start().await;
    let b = app.base.clone();
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let anon = reqwest::Client::new();

    // Validation.
    let (st, _) = post(&ana, format!("{b}/calendar/booking-pages"), json!({"title": "Mala", "timezone": "Mars/Base"})).await;
    assert_eq!(st, 400);
    let (st, _) = post(&ana, format!("{b}/calendar/booking-pages"), json!({"title": "Mala", "availability": {"mon": [[600, 500]]}})).await;
    assert_eq!(st, 400);

    // Every day, all day, in UTC; 30 minutes; 15 minutes after each; 1 hour of notice.
    let all: Value = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"]
        .iter()
        .map(|d| (d.to_string(), json!([[0, 1440]])))
        .collect::<serde_json::Map<_, _>>()
        .into();
    let (st, p) = post(
        &ana,
        format!("{b}/calendar/booking-pages"),
        json!({"slug": "Demo con Ana", "title": "Demo", "duration_min": 30, "buffer_after_min": 15, "min_notice_min": 60, "timezone": "UTC", "availability": all}),
    )
    .await;
    assert_eq!(st, 200, "{p}");
    assert_eq!(p["page"]["slug"], "demo-con-ana");
    assert!(p["page"]["url"].as_str().unwrap().ends_with("/book/demo-con-ana"));
    let page_id = p["page"]["id"].as_str().unwrap().to_string();
    let (st, _) = post(&ana, format!("{b}/calendar/booking-pages"), json!({"slug": "demo-con-ana", "title": "Otra"})).await;
    assert_eq!(st, 400, "the link is taken");

    // The public page: what it offers, never Ana's calendar.
    let pg = get(&anon, format!("{b}/public/book/demo-con-ana")).await;
    assert_eq!(pg["page"]["owner"]["name"], "Ana Ventas");
    assert!(pg["page"].get("availability").is_none());

    // Ana has a meeting tomorrow 10:00–11:00 UTC: it and the slot that would end too close to it (15-minute margin) aren't offered.
    let now = rustmail::util::now();
    let day = (now / 86400 + 1) * 86400;
    let (st, _) =
        post(&ana, format!("{b}/calendar/events"), json!({"title": "Ocupada", "start_at": day + 36000, "end_at": day + 39600})).await;
    assert_eq!(st, 200);
    let s = get(&anon, format!("{b}/public/book/demo-con-ana/slots?from={day}&to={}", day + 86400)).await;
    let slots: Vec<i64> = s["slots"].as_array().unwrap().iter().map(|v| v.as_i64().unwrap()).collect();
    assert!(slots.contains(&(day + 32400)), "9:00 free");
    assert!(!slots.contains(&(day + 34200)), "9:30 ends at 10:00 plus the margin");
    assert!(!slots.contains(&(day + 36000)) && !slots.contains(&(day + 37800)));
    assert!(slots.contains(&(day + 39600)), "11:00 free again");
    let early = get(&anon, format!("{b}/public/book/demo-con-ana/slots?from={}&to={}", now, now + 3600)).await;
    assert!(early["slots"].as_array().unwrap().is_empty(), "1 hour of notice");

    // Carla books 9:00.
    let (st, r) = post(
        &anon,
        format!("{b}/public/book/demo-con-ana"),
        json!({"start": day + 32400, "name": "Carla", "email": "carla@example.org", "notes": "Sobre precios"}),
    )
    .await;
    assert_eq!(st, 200, "{r}");
    let token = r["token"].as_str().unwrap().to_string();
    assert!(r["manage_url"].as_str().unwrap().contains(&token));
    assert!(r["meet_url"].as_str().unwrap().contains("/meet/"));
    // The same time is no longer free; bad data is refused.
    let (st, _) =
        post(&anon, format!("{b}/public/book/demo-con-ana"), json!({"start": day + 32400, "name": "Otro", "email": "otro@example.org"}))
            .await;
    assert_eq!(st, 409);
    let (st, _) = post(
        &anon,
        format!("{b}/public/book/demo-con-ana"),
        json!({"start": day + 32400 + 7, "name": "Otro", "email": "otro@example.org"}),
    )
    .await;
    assert_eq!(st, 409, "not a start the page offers");
    let (st, _) =
        post(&anon, format!("{b}/public/book/demo-con-ana"), json!({"start": day + 72000, "name": "Otro", "email": "no-es-email"})).await;
    assert_eq!(st, 400);

    // In Ana's calendar, with Carla as a guest who already accepted; Carla gets the invitation with the cancel link.
    let l = get(&ana, format!("{b}/calendar/events?from={day}&to={}", day + 86400)).await;
    let ev = l["events"].as_array().unwrap().iter().find(|e| e["title"] == "Demo — Carla").cloned().unwrap();
    assert_eq!(status_of(&ev, "carla@example.org"), "accepted");
    assert!(ev["description"].as_str().unwrap().contains("Sobre precios"));
    assert!(ev["booking_id"].is_string());
    let out = app.outbound_to("carla@example.org").await;
    assert_eq!(out.len(), 1);
    assert!(out[0].contains("METHOD:REQUEST") && out[0].contains(&format!("/book/manage/{token}")));
    assert!(!out[0].contains("/rsvp/"), "whoever booked doesn't need to answer");
    // Ana gets a notice.
    app.drain().await;
    let threads = get(&ana, format!("{b}/mail/threads?folder=all")).await;
    assert!(
        threads["threads"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["subject"].as_str().unwrap_or_default().starts_with("Carla (carla@example.org) booked"))
    );
    let pages = get(&ana, format!("{b}/calendar/booking-pages")).await;
    assert_eq!(pages["bookings"].as_array().unwrap().len(), 1);

    // Carla sees and cancels her booking: the event disappears and she gets the cancellation.
    let bk = get(&anon, format!("{b}/public/bookings/{token}")).await;
    assert_eq!(bk["booking"]["status"], "confirmed");
    assert_eq!(bk["owner"], "Ana Ventas");
    let (st, _) = post(&anon, format!("{b}/public/bookings/{token}/cancel"), json!({})).await;
    assert_eq!(st, 200);
    let (st, _) = post(&anon, format!("{b}/public/bookings/{token}/cancel"), json!({})).await;
    assert_eq!(st, 400);
    assert_eq!(get(&anon, format!("{b}/public/bookings/{token}")).await["booking"]["status"], "cancelled");
    let l = get(&ana, format!("{b}/calendar/events?from={day}&to={}", day + 86400)).await;
    assert!(l["events"].as_array().unwrap().iter().all(|e| e["title"] != "Demo — Carla"));
    let out = app.outbound_to("carla@example.org").await;
    assert!(out.last().unwrap().contains("METHOD:CANCEL"));
    let s = get(&anon, format!("{b}/public/book/demo-con-ana/slots?from={day}&to={}", day + 86400)).await;
    assert!(s["slots"].as_array().unwrap().iter().any(|v| v.as_i64() == Some(day + 32400)), "9:00 free again");

    // A paused page takes nothing.
    let (st, _) = send(&ana, reqwest::Method::PATCH, format!("{b}/calendar/booking-pages/{page_id}"), json!({"active": false})).await;
    assert_eq!(st, 200);
    let r = anon.get(format!("{b}/public/book/demo-con-ana")).send().await.unwrap();
    assert_eq!(r.status(), 404);
    let r = ana.delete(format!("{b}/calendar/booking-pages/{page_id}")).send().await.unwrap();
    assert_eq!(r.status(), 200);
}
