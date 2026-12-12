//! Calendar, part 2, end to end: repeating events (this / this and following / all, DST, free/busy),
//! time zones in the iCalendar, reminders that survive restarts, the private feed, importing,
//! subscriptions (with their SSRF protection), several calendars shared with permissions, rooms that
//! answer by themselves and team booking pages.

use rustmail::{
    api::{self, AppState, HttpConfig},
    auth::NoAuth,
    blob::{BlobStore, FsBlobStore},
    db::{self, Db},
    events::{Event as BusEvent, Events},
    ingest::{self, Ingestor},
    queue::Queue,
    users,
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

struct App {
    base: String,
    root: String,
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
    users::create_user(&db, "carla@rustmail.test", "Carla", "clave-segura-3").await.unwrap();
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
    App { base: format!("http://{addr}/api"), root: format!("http://{addr}"), db, queue, ing, events, _dir: (dir, tdb) }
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

    /// Emails waiting to go out to `rcpt`, raw MIME plus each text part decoded.
    async fn outbound_to(&self, rcpt: &str) -> Vec<String> {
        let payloads: Vec<String> =
            sqlx::query_scalar("SELECT payload FROM jobs WHERE kind = 'outbound' ORDER BY seq").fetch_all(&self.db).await.unwrap();
        let mut out = Vec::new();
        for p in payloads {
            let v: Value = serde_json::from_str(&p).unwrap();
            if v["recipients"].as_array().unwrap().iter().any(|r| r == rcpt) {
                let raw = self.ing.blobs.get(v["blob_key"].as_str().unwrap()).await.unwrap();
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

async fn patch(c: &reqwest::Client, url: String, body: Value) -> (u16, Value) {
    send(c, reqwest::Method::PATCH, url, body).await
}

async fn put(c: &reqwest::Client, url: String, body: Value) -> (u16, Value) {
    send(c, reqwest::Method::PUT, url, body).await
}

async fn delete(c: &reqwest::Client, url: String) -> u16 {
    c.delete(&url).send().await.unwrap().status().as_u16()
}

fn ts(s: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(s).unwrap().timestamp()
}

async fn events(c: &reqwest::Client, b: &str, from: i64, to: i64) -> Vec<Value> {
    get(c, format!("{b}/calendar/events?from={from}&to={to}")).await["events"].as_array().unwrap().clone()
}

/// Subjects of the threads in a user's mailbox.
async fn subjects(c: &reqwest::Client, b: &str) -> Vec<String> {
    let l = get(c, format!("{b}/mail/threads?folder=all")).await;
    l["threads"].as_array().unwrap().iter().map(|t| t["subject"].as_str().unwrap_or_default().to_string()).collect()
}

#[tokio::test]
async fn repeating_events_scopes_dst_and_freebusy() {
    let app = start().await;
    let b = app.base.clone();
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let (from, to) = (ts("2027-03-01T00:00:00Z"), ts("2027-05-01T00:00:00Z"));

    // Every Monday at 10:00 in Madrid, four times, with a guest from outside.
    let (st, body) = post(
        &ana,
        format!("{b}/calendar/events"),
        json!({
            "title": "Weekly sync", "start_at": ts("2027-03-15T09:00:00Z"), "end_at": ts("2027-03-15T10:00:00Z"),
            "timezone": "Europe/Madrid", "rrule": "FREQ=WEEKLY;BYDAY=MO;COUNT=4", "attendees": ["dora@fuera.test"]
        }),
    )
    .await;
    assert_eq!(st, 200, "{body}");
    let id = body["event"]["id"].as_str().unwrap().to_string();
    assert_eq!(body["event"]["rrule"], "FREQ=WEEKLY;BYDAY=MO;COUNT=4");
    assert_eq!(body["event"]["timezone"], "Europe/Madrid");
    // Bad rules and zones are refused.
    let (st, _) =
        post(&ana, format!("{b}/calendar/events"), json!({"title": "x", "start_at": from, "end_at": from + 60, "rrule": "FREQ=HOURLY"}))
            .await;
    assert_eq!(st, 400);
    let (st, _) =
        post(&ana, format!("{b}/calendar/events"), json!({"title": "x", "start_at": from, "end_at": from + 60, "timezone": "Mars/Base"}))
            .await;
    assert_eq!(st, 400);

    // Expanded on the server: 10:00 local stays 10:00 after the change to summer time (28 March).
    let list = events(&ana, &b, from, to).await;
    let starts: Vec<i64> = list.iter().map(|e| e["start_at"].as_i64().unwrap()).collect();
    assert_eq!(
        starts,
        vec![ts("2027-03-15T09:00:00Z"), ts("2027-03-22T09:00:00Z"), ts("2027-03-29T08:00:00Z"), ts("2027-04-05T08:00:00Z")]
    );
    assert!(list.iter().all(|e| e["series_id"] == id.as_str() && e["recurrence_id"] == e["start_at"]));
    // A range in the middle gets only what overlaps it.
    assert_eq!(events(&ana, &b, ts("2027-03-29T00:00:00Z"), ts("2027-03-30T00:00:00Z")).await.len(), 1);

    // The invitation carries the zone, its VTIMEZONE and the rule.
    let inv = app.outbound_to("dora@fuera.test").await;
    assert_eq!(inv.len(), 1);
    assert!(inv[0].contains("DTSTART;TZID=Europe/Madrid:20270315T100000"), "{}", inv[0]);
    assert!(inv[0].contains("RRULE:FREQ=WEEKLY;BYDAY=MO;COUNT=4"));
    assert!(inv[0].contains("BEGIN:VTIMEZONE"));
    assert!(inv[0].contains("Every week on Monday, 4 times"));

    // Only this one: the second moves an hour later and gets another title.
    let second = ts("2027-03-22T09:00:00Z");
    let (st, body) = patch(
        &ana,
        format!("{b}/calendar/events/{id}?scope=this&occurrence={second}"),
        json!({"title": "Sync (moved)", "start_at": second + 3600, "end_at": second + 7200}),
    )
    .await;
    assert_eq!(st, 200, "{body}");
    let list = events(&ana, &b, from, to).await;
    assert_eq!(list.len(), 4);
    let moved = list.iter().find(|e| e["title"] == "Sync (moved)").unwrap();
    assert_eq!(moved["start_at"], second + 3600);
    assert_eq!(moved["series_id"], id.as_str());
    assert_eq!(moved["recurrence_id"], second);
    assert_ne!(moved["id"], id.as_str());
    // The guest got the series with the changed occurrence.
    let upd = app.outbound_to("dora@fuera.test").await;
    assert_eq!(upd.len(), 2);
    assert!(upd[1].contains("RECURRENCE-ID;TZID=Europe/Madrid:20270322T100000"), "{}", upd[1]);
    assert!(upd[1].contains("Updated: Weekly sync"));

    // Deleting only the last one.
    let last = ts("2027-04-05T08:00:00Z");
    assert_eq!(delete(&ana, format!("{b}/calendar/events/{id}?scope=this&occurrence={last}")).await, 200);
    assert_eq!(events(&ana, &b, from, to).await.len(), 3);
    // `this` without saying which is refused, and an occurrence that doesn't exist too.
    assert_eq!(delete(&ana, format!("{b}/calendar/events/{id}?scope=this")).await, 400);
    let (st, _) = patch(&ana, format!("{b}/calendar/events/{id}?scope=following&occurrence={}", second + 60), json!({"title": "x"})).await;
    assert_eq!(st, 400);

    // Free/busy counts the occurrences, with the moved one where it is now.
    let fb = get(&ana, format!("{b}/calendar/freebusy?from={from}&to={}", from + 50 * 86400)).await;
    let busy: Vec<(i64, i64)> =
        fb["people"][0]["busy"].as_array().unwrap().iter().map(|p| (p[0].as_i64().unwrap(), p[1].as_i64().unwrap())).collect();
    assert_eq!(
        busy,
        vec![
            (ts("2027-03-15T09:00:00Z"), ts("2027-03-15T10:00:00Z")),
            (second + 3600, second + 7200),
            (ts("2027-03-29T08:00:00Z"), ts("2027-03-29T09:00:00Z"))
        ]
    );

    // This and following: from the third on, another title (a new series takes over).
    let third = ts("2027-03-29T08:00:00Z");
    let (st, body) = patch(&ana, format!("{b}/calendar/events/{id}?scope=following&occurrence={third}"), json!({"title": "Sync v2"})).await;
    assert_eq!(st, 200, "{body}");
    let new_id = body["split"]["id"].as_str().unwrap().to_string();
    assert_ne!(new_id, id);
    assert!(body["event"]["rrule"].as_str().unwrap().contains("UNTIL="), "{}", body["event"]);
    let list = events(&ana, &b, from, to).await;
    let titles: Vec<&str> = list.iter().map(|e| e["title"].as_str().unwrap()).collect();
    assert_eq!(titles, vec!["Weekly sync", "Sync (moved)", "Sync v2"]);
    assert_eq!(list[2]["series_id"], new_id.as_str());
    // The new series keeps what was left of COUNT (the one deleted before is still deleted).
    assert_eq!(list[2]["rrule"], "FREQ=WEEKLY;BYDAY=MO;COUNT=2");

    // Moving the whole first series from one of its occurrences moves every occurrence by as much.
    let first = ts("2027-03-15T09:00:00Z");
    let (st, body) = patch(
        &ana,
        format!("{b}/calendar/events/{id}?scope=all&occurrence={first}"),
        json!({"start_at": first + 1800, "end_at": first + 5400}),
    )
    .await;
    assert_eq!(st, 200, "{body}");
    let list = events(&ana, &b, from, ts("2027-03-28T00:00:00Z")).await;
    let starts: Vec<i64> = list.iter().map(|e| e["start_at"].as_i64().unwrap()).collect();
    // The changed occurrence no longer matches the series and is dropped with the change.
    assert_eq!(starts, vec![first + 1800, second + 1800]);

    // And deleting the second series entirely.
    assert_eq!(delete(&ana, format!("{b}/calendar/events/{new_id}?scope=all")).await, 200);
    assert_eq!(events(&ana, &b, from, to).await.len(), 2);
    let cancel = app.outbound_to("dora@fuera.test").await;
    assert!(cancel.last().unwrap().contains("METHOD:CANCEL"));
}

#[tokio::test]
async fn reminders_are_delivered_once_even_after_a_restart() {
    let app = start().await;
    let b = app.base.clone();
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let mut bus = app.events.subscribe();
    let now = rustmail::util::now();

    // Default reminders: an email 30 minutes before.
    let (st, body) = put(&ana, format!("{b}/calendar/settings"), json!({"default_reminders": [{"minutes": 30, "method": "email"}]})).await;
    assert_eq!(st, 200, "{body}");
    let (st, _) = put(&ana, format!("{b}/calendar/settings"), json!({"default_reminders": [{"minutes": -5}]})).await;
    assert_eq!(st, 400);
    let (_, body) =
        post(&ana, format!("{b}/calendar/events"), json!({"title": "Far", "start_at": now + 86400, "end_at": now + 90000})).await;
    assert_eq!(body["event"]["reminders"], json!([{"minutes": 30, "method": "email"}]));

    // An event in five minutes with a notification and an email ten minutes before: both are due.
    let (_, body) = post(
        &ana,
        format!("{b}/calendar/events"),
        json!({"title": "Standup", "start_at": now + 300, "end_at": now + 1200,
               "reminders": [{"minutes": 10, "method": "notify"}, {"minutes": 10, "method": "email"}]}),
    )
    .await;
    let id = body["event"]["id"].as_str().unwrap().to_string();
    let n = rustmail::reminders::deliver_due(&app.ing, &app.queue, &app.events, now).await.unwrap();
    assert_eq!(n, 2);
    // A second process, or the same after a restart: nothing is repeated.
    assert_eq!(rustmail::reminders::deliver_due(&app.ing, &app.queue, &app.events, now + 30).await.unwrap(), 0);
    let mut got = None;
    while let Ok(e) = bus.try_recv() {
        if let BusEvent::Reminder { event_id, title, .. } = e {
            got = Some((event_id, title));
        }
    }
    assert_eq!(got, Some((id.clone(), "Standup".to_string())));
    app.drain().await;
    assert!(subjects(&ana, &b).await.iter().any(|s| s.starts_with("Reminder: Standup")));
    let recent = get(&ana, format!("{b}/calendar/reminders/recent")).await;
    assert_eq!(recent["reminders"].as_array().unwrap().len(), 1);
    assert_eq!(recent["reminders"][0]["event_id"], id.as_str());

    // A reminder missed while the server was down still goes out if the event hasn't started…
    let (_, body) = post(
        &ana,
        format!("{b}/calendar/events"),
        json!({"title": "Missed", "start_at": now + 120, "end_at": now + 600, "reminders": [{"minutes": 60, "method": "notify"}]}),
    )
    .await;
    assert!(body["event"]["id"].is_string());
    // …but not one for an event that ended long ago.
    post(
        &ana,
        format!("{b}/calendar/events"),
        json!({"title": "Old", "start_at": now - 7200, "end_at": now - 3600, "reminders": [{"minutes": 10, "method": "notify"}]}),
    )
    .await;
    assert_eq!(rustmail::reminders::deliver_due(&app.ing, &app.queue, &app.events, now + 60).await.unwrap(), 1);

    // Each occurrence of a series has its own reminder; my reminders can change for an event I see.
    let (_, body) = post(
        &ana,
        format!("{b}/calendar/events"),
        json!({"title": "Daily", "start_at": now - 86400 + 900, "end_at": now - 86400 + 1800, "rrule": "FREQ=DAILY",
               "reminders": []}),
    )
    .await;
    let daily = body["event"]["id"].as_str().unwrap().to_string();
    assert_eq!(rustmail::reminders::deliver_due(&app.ing, &app.queue, &app.events, now + 60).await.unwrap(), 0);
    let (st, body) = put(&ana, format!("{b}/calendar/events/{daily}/reminders"), json!({"reminders": [{"minutes": 15}]})).await;
    assert_eq!(st, 200, "{body}");
    assert_eq!(rustmail::reminders::deliver_due(&app.ing, &app.queue, &app.events, now + 60).await.unwrap(), 1);
    let occ: i64 =
        sqlx::query_scalar("SELECT occurrence FROM reminders_sent WHERE event_id = $1").bind(&daily).fetch_one(&app.db).await.unwrap();
    assert_eq!(occ, now + 900);
    // Bruno can't touch reminders of an event he doesn't see.
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    let (st, _) = put(&bruno, format!("{b}/calendar/events/{daily}/reminders"), json!({"reminders": []})).await;
    assert_eq!(st, 404);
}

/// A tiny server that publishes an iCalendar (its body can be changed).
async fn ics_server(body: Arc<Mutex<String>>) -> String {
    use axum::{Router, routing::get};
    let app = Router::new()
        .route("/cal.ics", get(move || async move { ([("content-type", "text/calendar")], body.lock().unwrap().clone()) }))
        .route("/redirect", get(|| async { axum::response::Redirect::temporary("http://169.254.169.254/latest") }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("127.0.0.1:{}", addr.port())
}

const ICS_TWO: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nX-WR-CALNAME:Festivos\r\n\
BEGIN:VEVENT\r\nUID:fiesta-1@fuera.test\r\nDTSTART;VALUE=DATE:20271012\r\nSUMMARY:Fiesta nacional\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:clase@fuera.test\r\nDTSTART;TZID=Europe/Madrid:20271004T180000\r\nDTEND;TZID=Europe/Madrid:20271004T190000\r\n\
RRULE:FREQ=WEEKLY;COUNT=3\r\nEXDATE;TZID=Europe/Madrid:20271011T180000\r\nSUMMARY:Clase\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

#[tokio::test]
async fn feed_import_and_subscriptions() {
    let app = start().await;
    let b = app.base.clone();
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let anon = reqwest::Client::new();
    let (from, to) = (ts("2027-10-01T00:00:00Z"), ts("2027-11-01T00:00:00Z"));

    // Import: two events, one of them a series with a removed occurrence.
    let (st, body) = post(&ana, format!("{b}/calendar/import"), json!({"ics": ICS_TWO})).await;
    assert_eq!(st, 200, "{body}");
    assert_eq!(body["summary"], json!({"created": 2, "updated": 0, "removed": 0, "skipped": 0}));
    let list = events(&ana, &b, from, to).await;
    let titles: Vec<&str> = list.iter().map(|e| e["title"].as_str().unwrap()).collect();
    assert_eq!(titles, vec!["Clase", "Fiesta nacional", "Clase"]);
    assert_eq!(list[0]["start_at"], ts("2027-10-04T16:00:00Z"));
    assert_eq!(list[0]["timezone"], "Europe/Madrid");
    // Again, changed: matched by UID, nothing duplicated.
    let (_, body) = post(&ana, format!("{b}/calendar/import"), json!({"ics": ICS_TWO.replace("Fiesta nacional", "Fiesta")})).await;
    assert_eq!(body["summary"], json!({"created": 0, "updated": 2, "removed": 0, "skipped": 0}));
    assert_eq!(events(&ana, &b, from, to).await.len(), 3);
    let (st, _) = post(&ana, format!("{b}/calendar/import"), json!({"ics": "hello"})).await;
    assert_eq!(st, 400);

    // The private feed: off until asked for, then a secret address anyone can read; changing it
    // or turning it off stops the old one.
    let s = get(&ana, format!("{b}/calendar/settings")).await;
    assert_eq!(s["feed_url"], Value::Null);
    let (_, body) = post(&ana, format!("{b}/calendar/feed"), json!({})).await;
    let url = body["feed_url"].as_str().unwrap().to_string();
    assert!(url.starts_with("http://rustmail.test/ical/") && url.ends_with(".ics"), "{url}");
    let local = url.replace("http://rustmail.test", &app.root);
    let r = anon.get(&local).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert!(r.headers()["content-type"].to_str().unwrap().starts_with("text/calendar"));
    let feed = r.text().await.unwrap();
    assert!(feed.contains("METHOD:PUBLISH") && feed.contains("SUMMARY:Clase") && feed.contains("RRULE:FREQ=WEEKLY;COUNT=3"), "{feed}");
    assert!(feed.contains("EXDATE;TZID=Europe/Madrid:20271011T180000"));
    let (_, body) = post(&ana, format!("{b}/calendar/feed"), json!({})).await;
    let url2 = body["feed_url"].as_str().unwrap().replace("http://rustmail.test", &app.root);
    assert_eq!(anon.get(&local).send().await.unwrap().status(), 404);
    assert_eq!(anon.get(&url2).send().await.unwrap().status(), 200);
    assert_eq!(delete(&ana, format!("{b}/calendar/feed")).await, 200);
    assert_eq!(anon.get(&url2).send().await.unwrap().status(), 404);
    assert_eq!(anon.get(format!("{}/ical/nope.ics", app.root)).send().await.unwrap().status(), 404);

    // Subscriptions: private addresses are refused (SSRF), redirects included.
    let source = Arc::new(Mutex::new(ICS_TWO.replace("fuera.test", "sub.test")));
    let host = ics_server(source.clone()).await;
    let (st, err) = post(&ana, format!("{b}/calendar/subscriptions"), json!({"url": format!("http://{host}/cal.ics")})).await;
    assert_eq!(st, 400);
    assert!(err["error"].as_str().unwrap().contains("private network"), "{err}");
    for bad in ["http://169.254.169.254/latest/meta-data", "http://[::1]/x.ics", "http://localhost/x.ics", "ftp://example.com/x.ics"] {
        let (st, _) = post(&ana, format!("{b}/calendar/subscriptions"), json!({"url": bad})).await;
        assert_eq!(st, 400, "{bad}");
    }
    // Allowed only through the test exception (never in production).
    rustmail::settings::set(&app.db, rustmail::privacy::proxy::ALLOW_KEY, &"127.0.0.1".to_string()).await.unwrap();
    let (st, _) = post(&ana, format!("{b}/calendar/subscriptions"), json!({"url": format!("http://{host}/redirect")})).await;
    assert_eq!(st, 400, "the redirect to the metadata address is checked too");
    let (st, body) = post(&ana, format!("{b}/calendar/subscriptions"), json!({"url": format!("webcal://{host}/cal.ics")})).await;
    // webcal:// is https://, and the test server speaks http: it can't connect.
    assert_eq!(st, 400, "{body}");
    let (st, body) =
        post(&ana, format!("{b}/calendar/subscriptions"), json!({"url": format!("http://{host}/cal.ics"), "color": "#123456"})).await;
    assert_eq!(st, 200, "{body}");
    let sub = body["calendar"].clone();
    assert_eq!(sub["name"], "Festivos");
    assert_eq!(sub["kind"], "subscription");
    let sub_id = sub["id"].as_str().unwrap().to_string();
    let list = events(&ana, &b, from, to).await;
    let mine: Vec<&Value> = list.iter().filter(|e| e["calendar_id"] == sub_id.as_str()).collect();
    assert_eq!(mine.len(), 3);
    // Read-only.
    assert!(mine.iter().all(|e| e["can_edit"] == false && e["is_owner"] == false));
    let ev_id = mine[0]["id"].as_str().unwrap();
    let (st, _) = patch(&ana, format!("{b}/calendar/events/{ev_id}"), json!({"title": "mine"})).await;
    assert_eq!(st, 403);
    assert_eq!(delete(&ana, format!("{b}/calendar/events/{ev_id}")).await, 403);
    let (st, _) = post(&ana, format!("{b}/calendar/import"), json!({"ics": ICS_TWO, "calendar_id": sub_id})).await;
    assert_eq!(st, 400);
    // The source drops an event: refreshing drops it here too.
    *source.lock().unwrap() =
        ICS_TWO.replace("fuera.test", "sub.test").split("BEGIN:VEVENT\r\nUID:clase").next().unwrap().to_string() + "END:VCALENDAR\r\n";
    let (st, body) = post(&ana, format!("{b}/calendar/calendars/{sub_id}/refresh"), json!({})).await;
    assert_eq!(st, 200, "{body}");
    assert_eq!(body["summary"]["removed"], 1);
    assert_eq!(events(&ana, &b, from, to).await.iter().filter(|e| e["calendar_id"] == sub_id.as_str()).count(), 1);
    // The subscription isn't republished in the feed.
    let (_, body) = post(&ana, format!("{b}/calendar/feed"), json!({})).await;
    let feed =
        anon.get(body["feed_url"].as_str().unwrap().replace("http://rustmail.test", &app.root)).send().await.unwrap().text().await.unwrap();
    assert_eq!(feed.matches("BEGIN:VEVENT").count(), 2, "{feed}");
}

#[tokio::test]
async fn shared_calendars_and_rooms() {
    let app = start().await;
    let b = app.base.clone();
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    let at = ts("2027-06-07T09:00:00Z");

    // Ana's calendars: the default one and a new one.
    let cals = get(&ana, format!("{b}/calendar/calendars")).await;
    assert_eq!(cals["calendars"].as_array().unwrap().len(), 1);
    assert_eq!(cals["calendars"][0]["is_default"], true);
    let (st, body) = post(&ana, format!("{b}/calendar/calendars"), json!({"name": "Proyecto", "color": "#0f766e"})).await;
    assert_eq!(st, 200, "{body}");
    let team = body["calendar"]["id"].as_str().unwrap().to_string();
    let (st, _) = post(&ana, format!("{b}/calendar/calendars"), json!({"name": "x", "color": "red"})).await;
    assert_eq!(st, 400);
    let (_, body) = post(
        &ana,
        format!("{b}/calendar/events"),
        json!({"title": "Plan secreto", "location": "Sala 1", "start_at": at, "end_at": at + 3600, "calendar_id": team}),
    )
    .await;
    let ev = body["event"]["id"].as_str().unwrap().to_string();
    assert_eq!(body["event"]["calendar_id"], team.as_str());

    // Not shared: Bruno sees nothing.
    assert!(events(&bruno, &b, at - 86400, at + 86400).await.is_empty());
    // Free/busy only: the time, never the details.
    let (st, body) = put(
        &ana,
        format!("{b}/calendar/calendars/{team}/shares"),
        json!({"shares": [{"email": "bruno@rustmail.test", "permission": "freebusy"}]}),
    )
    .await;
    assert_eq!(st, 200, "{body}");
    assert_eq!(body["calendar"]["shares"][0]["permission"], "freebusy");
    let list = events(&bruno, &b, at - 86400, at + 86400).await;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["title"], "Busy");
    assert_eq!(list[0]["busy_only"], true);
    assert_eq!(list[0]["location"], Value::Null);
    let shared = get(&bruno, format!("{b}/calendar/calendars")).await;
    assert_eq!(shared["shared"][0]["id"], team.as_str());
    assert_eq!(shared["shared"][0]["permission"], "freebusy");
    // Read: the details, but no changes.
    put(&ana, format!("{b}/calendar/calendars/{team}/shares"), json!({"shares": [{"email": "bruno@rustmail.test", "permission": "read"}]}))
        .await;
    let list = events(&bruno, &b, at - 86400, at + 86400).await;
    assert_eq!(list[0]["title"], "Plan secreto");
    assert_eq!(list[0]["can_edit"], false);
    let (st, _) = patch(&bruno, format!("{b}/calendar/events/{ev}"), json!({"title": "hack"})).await;
    assert_eq!(st, 403);
    let (st, _) =
        post(&bruno, format!("{b}/calendar/events"), json!({"title": "x", "start_at": at, "end_at": at + 60, "calendar_id": team})).await;
    assert_eq!(st, 400);
    // Edit: Bruno changes and adds events; Ana stays the organizer.
    put(&ana, format!("{b}/calendar/calendars/{team}/shares"), json!({"shares": [{"email": "bruno@rustmail.test", "permission": "edit"}]}))
        .await;
    let (st, body) = patch(&bruno, format!("{b}/calendar/events/{ev}"), json!({"title": "Plan"})).await;
    assert_eq!(st, 200, "{body}");
    let (st, body) = post(
        &bruno,
        format!("{b}/calendar/events"),
        json!({"title": "By Bruno", "start_at": at + 7200, "end_at": at + 9000, "calendar_id": team}),
    )
    .await;
    assert_eq!(st, 200, "{body}");
    assert_eq!(body["event"]["owner"]["email"], "ana@rustmail.test");
    assert_eq!(body["event"]["is_owner"], false);
    assert_eq!(body["event"]["can_edit"], true);
    // Sharing with someone outside the organization, or deleting the default calendar, is refused.
    let (st, _) =
        put(&ana, format!("{b}/calendar/calendars/{team}/shares"), json!({"shares": [{"email": "x@fuera.test", "permission": "read"}]}))
            .await;
    assert_eq!(st, 400);
    let default = cals["calendars"][0]["id"].as_str().unwrap();
    assert_eq!(delete(&ana, format!("{b}/calendar/calendars/{default}")).await, 400);
    assert_eq!(delete(&bruno, format!("{b}/calendar/calendars/{team}")).await, 404);

    // Rooms: only administrators create them (Ana is the first user, so she is one).
    let (st, _) = post(&bruno, format!("{b}/admin/calendar/resources"), json!({"name": "Sala Norte"})).await;
    assert_eq!(st, 403);
    let (st, body) = post(&ana, format!("{b}/admin/calendar/resources"), json!({"name": "Sala Norte", "capacity": 8})).await;
    assert_eq!(st, 200, "{body}");
    let room = body["resource"]["resource_email"].as_str().unwrap().to_string();
    assert_eq!(room, "sala-norte-room@rustmail.test");
    let res = get(&bruno, format!("{b}/calendar/calendars")).await;
    assert_eq!(res["resources"][0]["resource_email"], room.as_str());
    // Bruno books it: free, so it accepts by itself.
    let slot = ts("2027-06-08T10:00:00Z");
    let (_, body) = post(
        &bruno,
        format!("{b}/calendar/events"),
        json!({"title": "Con sala", "start_at": slot, "end_at": slot + 3600, "attendees": [room]}),
    )
    .await;
    assert_eq!(body["event"]["attendees"][0]["status"], "accepted");
    // Ana wants it at an overlapping time every day: it declines.
    let (_, body) = post(
        &ana,
        format!("{b}/calendar/events"),
        json!({"title": "Diaria", "start_at": slot - 86400 + 1800, "end_at": slot - 86400 + 5400, "rrule": "FREQ=DAILY;COUNT=5", "attendees": [room]}),
    )
    .await;
    assert_eq!(body["event"]["attendees"][0]["status"], "declined");
    let daily = body["event"]["id"].as_str().unwrap().to_string();
    // Moved to the afternoon it's free again and accepts.
    let (_, body) = patch(
        &ana,
        format!("{b}/calendar/events/{daily}"),
        json!({"start_at": slot - 86400 + 6 * 3600, "end_at": slot - 86400 + 7 * 3600}),
    )
    .await;
    assert_eq!(body["event"]["attendees"][0]["status"], "accepted");
    // Its free/busy shows what it accepted; rooms get no email.
    let fb = get(&bruno, format!("{b}/calendar/freebusy?emails={room}&from={}&to={}", slot - 86400, slot + 86400)).await;
    let busy = fb["people"].as_array().unwrap().iter().find(|p| p["email"] == room.as_str()).unwrap()["busy"].as_array().unwrap().clone();
    assert!(busy.iter().any(|p| p[0] == slot), "{busy:?}");
    assert!(app.outbound_to(&room).await.is_empty());
    let jobs: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM jobs WHERE payload LIKE $1").bind(format!("%{room}%")).fetch_one(&app.db).await.unwrap();
    assert_eq!(jobs, 0);
}

#[tokio::test]
async fn team_booking_pages() {
    let app = start().await;
    let b = app.base.clone();
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    let anon = reqwest::Client::new();
    let all: Value = json!({"mon": [[540, 1020]], "tue": [[540, 1020]], "wed": [[540, 1020]], "thu": [[540, 1020]], "fri": [[540, 1020]], "sat": [[540, 1020]], "sun": [[540, 1020]]});
    // A day a week from now, 9:00–17:00 UTC.
    let day = (rustmail::util::now() / 86400 + 7) * 86400;

    // Round robin between Ana and Bruno.
    let (st, body) = post(
        &ana,
        format!("{b}/calendar/booking-pages"),
        json!({"slug": "equipo", "title": "Equipo", "duration_min": 60, "min_notice_min": 0, "timezone": "UTC", "availability": all,
               "mode": "round_robin", "hosts": ["bruno@rustmail.test"], "with_meet": false}),
    )
    .await;
    assert_eq!(st, 200, "{body}");
    assert_eq!(body["page"]["mode"], "round_robin");
    assert_eq!(body["page"]["hosts"][0]["email"], "bruno@rustmail.test");
    let (st, _) = post(&ana, format!("{b}/calendar/booking-pages"), json!({"title": "x", "mode": "random"})).await;
    assert_eq!(st, 400);
    let (st, _) =
        post(&ana, format!("{b}/calendar/booking-pages"), json!({"title": "x", "mode": "collective", "hosts": ["nadie@fuera.test"]})).await;
    assert_eq!(st, 400);
    let pg = get(&anon, format!("{b}/public/book/equipo")).await;
    assert_eq!(pg["page"]["team"], json!(["Bruno"]));

    // Ana has a weekly meeting at 9:00: round robin still offers 9:00 (Bruno is free).
    post(
        &ana,
        format!("{b}/calendar/events"),
        json!({"title": "Semanal", "start_at": day - 7 * 86400 + 9 * 3600, "end_at": day - 7 * 86400 + 10 * 3600, "rrule": "FREQ=WEEKLY"}),
    )
    .await;
    let slots = get(&anon, format!("{b}/public/book/equipo/slots?from={day}&to={}", day + 86400)).await;
    let nine = day + 9 * 3600;
    assert!(slots["slots"].as_array().unwrap().contains(&json!(nine)));
    // The first booking at 9:00 goes to Bruno (the only one free); a second one at 9:00 can't be.
    let book = |n: &str, at: i64| json!({"start": at, "name": n, "email": format!("{n}@fuera.test")});
    let (st, body) = post(&anon, format!("{b}/public/book/equipo"), book("eva", nine)).await;
    assert_eq!(st, 200, "{body}");
    assert_eq!(events(&bruno, &b, day, day + 86400).await[0]["title"], "Equipo — eva");
    let (st, _) = post(&anon, format!("{b}/public/book/equipo"), book("fede", nine)).await;
    assert_eq!(st, 409);
    // At 11:00 both are free: it goes to Ana, who has fewer bookings from the page.
    let (st, _) = post(&anon, format!("{b}/public/book/equipo"), book("gema", day + 11 * 3600)).await;
    assert_eq!(st, 200);
    assert!(events(&ana, &b, day, day + 86400).await.iter().any(|e| e["title"] == "Equipo — gema"));
    // And the next one at 11:00 to Bruno.
    let (st, _) = post(&anon, format!("{b}/public/book/equipo"), book("hugo", day + 11 * 3600)).await;
    assert_eq!(st, 200);
    assert!(events(&bruno, &b, day, day + 86400).await.iter().any(|e| e["title"] == "Equipo — hugo"));
    // Bruno sees the bookings he hosts.
    let mine = get(&bruno, format!("{b}/calendar/booking-pages")).await;
    assert_eq!(mine["bookings"].as_array().unwrap().len(), 2);

    // Collective: only when both are free, and both attend.
    let (st, body) = post(
        &ana,
        format!("{b}/calendar/booking-pages"),
        json!({"slug": "juntos", "title": "Juntos", "duration_min": 60, "min_notice_min": 0, "timezone": "UTC", "availability": all,
               "mode": "collective", "hosts": ["bruno@rustmail.test"], "with_meet": false}),
    )
    .await;
    assert_eq!(st, 200, "{body}");
    let slots: Vec<i64> = get(&anon, format!("{b}/public/book/juntos/slots?from={day}&to={}", day + 86400)).await["slots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_i64().unwrap())
        .collect();
    // 9:00 (Ana's weekly meeting and Bruno's booking) and 11:00 (both booked) are out; 10:00 is free.
    assert!(!slots.contains(&nine) && !slots.contains(&(day + 11 * 3600)), "{slots:?}");
    assert!(slots.contains(&(day + 10 * 3600)));
    let (st, body) = post(&anon, format!("{b}/public/book/juntos"), book("ines", day + 10 * 3600)).await;
    assert_eq!(st, 200, "{body}");
    let ev = events(&ana, &b, day, day + 86400).await.into_iter().find(|e| e["title"] == "Juntos — ines").unwrap();
    let mut att: Vec<(String, String)> = ev["attendees"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| (a["email"].as_str().unwrap().to_string(), a["status"].as_str().unwrap().to_string()))
        .collect();
    att.sort();
    assert_eq!(att, vec![("bruno@rustmail.test".into(), "accepted".into()), ("ines@fuera.test".into(), "accepted".into())]);
    // Bruno got the invitation in his mailbox.
    app.drain().await;
    assert!(subjects(&bruno, &b).await.iter().any(|s| s.starts_with("Invitation: Juntos — ines")));
}
