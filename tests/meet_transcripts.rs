//! Meeting transcription: admin setup and test, consent in the call, upload grants, transcription by
//! the (fake) speech-to-text service, talk-time statistics, analysis with templates, access and deletion.

use axum::{Json, Router, extract::Multipart, extract::State, http::HeaderMap, http::StatusCode, response::IntoResponse, routing::post};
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
    _dir: (tempfile::TempDir, rustmail::db::testing::TestDb),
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
    async fn login(&self, email: &str, password: &str) -> (reqwest::Client, String) {
        let c = reqwest::Client::builder().cookie_store(true).build().unwrap();
        let r = c.post(format!("{}/auth/login", self.base)).json(&json!({"email": email, "password": password})).send().await.unwrap();
        assert_eq!(r.status(), 200, "login {email}");
        let cookie = r.headers().get("set-cookie").unwrap().to_str().unwrap().split(';').next().unwrap().to_string();
        (c, cookie)
    }

    /// Runs every queued job, including the delayed ones (the analysis waits a few seconds).
    async fn drain(&self) {
        for _ in 0..5 {
            sqlx::query("UPDATE jobs SET run_at = 0 WHERE status = 'queued'").execute(&self.db).await.unwrap();
            while ingest::run_once(&self.queue, &self.ing).await.unwrap() {}
        }
    }
}

async fn call(c: &reqwest::Client, method: reqwest::Method, url: String, body: Option<Value>) -> (u16, Value) {
    let mut r = c.request(method, &url);
    if let Some(b) = body {
        r = r.json(&b);
    }
    let r = r.send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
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

async fn wait_for(ws: &mut Ws, ty: &str) -> Value {
    loop {
        let msg = tokio::time::timeout(Duration::from_secs(3), ws.next()).await.unwrap_or_else(|_| panic!("timeout waiting for {ty}"));
        if let Some(Ok(Message::Text(t))) = msg {
            let v: Value = serde_json::from_str(t.as_str()).unwrap();
            if v["type"] == ty {
                return v;
            }
        }
    }
}

async fn send(ws: &mut Ws, v: Value) {
    ws.send(Message::Text(v.to_string().into())).await.unwrap();
}

// ---------- Fake speech-to-text service ----------

#[derive(Clone, Default)]
struct Stt {
    /// (authorization, model, response_format, language, file content, content type)
    seen: Arc<Mutex<Vec<(String, String, String, String, String, String)>>>,
    json_only: Arc<Mutex<bool>>,
}

async fn transcriptions(State(stt): State<Stt>, headers: HeaderMap, mut form: Multipart) -> axum::response::Response {
    let (mut model, mut format, mut language, mut file, mut ctype) = Default::default();
    while let Some(field) = form.next_field().await.unwrap() {
        match field.name().unwrap_or("") {
            "model" => model = field.text().await.unwrap(),
            "response_format" => format = field.text().await.unwrap(),
            "language" => language = field.text().await.unwrap(),
            "file" => {
                ctype = field.content_type().unwrap_or("").to_string();
                file = String::from_utf8_lossy(&field.bytes().await.unwrap()).to_string();
            }
            _ => {}
        }
    }
    let auth = headers.get("authorization").map(|v| v.to_str().unwrap().to_string()).unwrap_or_default();
    stt.seen.lock().unwrap().push((auth, model, format.clone(), language, file.clone(), ctype));
    if *stt.json_only.lock().unwrap() && format == "verbose_json" {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": {"message": "response_format 'verbose_json' is not compatible with this model"}})),
        )
            .into_response();
    }
    let said = match file.as_str() {
        "ana-audio" => vec![(0.0, 2.0, " Hola equipo."), (2.5, 4.0, " ¿Empezamos con la demo?")],
        "guest-audio" => vec![(0.0, 3.0, " Sí, nos preocupa el precio.")],
        _ => vec![(0.0, 1.0, " Prueba.")],
    };
    let text: String = said.iter().map(|(_, _, t)| *t).collect();
    if format == "json" {
        return Json(json!({"text": text})).into_response();
    }
    let segments: Vec<Value> = said.iter().map(|(a, b, t)| json!({"start": a, "end": b, "text": t, "no_speech_prob": 0.01})).collect();
    Json(json!({"text": text, "segments": segments, "language": "es"})).into_response()
}

async fn start_stt() -> (String, Stt) {
    let stt = Stt::default();
    let app = Router::new().route("/v1/audio/transcriptions", post(transcriptions)).with_state(stt.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, stt)
}

fn analysis(sections: &[&str]) -> Value {
    json!({
        "title": "Demo con Cliente: precio",
        "summary": "Ana presentó la demo y el cliente planteó dudas sobre el precio.",
        "sections": sections.iter().map(|k| json!({"key": k, "items": [format!("Punto de {k}")]})).collect::<Vec<_>>(),
        "decisions": ["Enviar propuesta"],
        "action_items": [{"text": "Enviar la propuesta revisada", "owner": "Ana Ventas", "due": "2026-12-15"}],
        "topics": [{"name": "Demo", "start": "0:01", "end": "0:05"}],
        "sentiment": [{"speaker": "Cliente", "tone": "mixed", "note": "Interesado pero preocupado por el precio"}],
        "highlights": [{"at": "0:03", "speaker": "Cliente", "quote": "nos preocupa el precio"}]
    })
}

#[tokio::test]
async fn transcribe_a_call_end_to_end() {
    let app = start().await;
    let b = app.base.clone();
    let (ana, ana_cookie) = app.login("ana@rustmail.test", "clave-segura-1").await;
    let (bruno, bruno_cookie) = app.login("bruno@rustmail.test", "clave-segura-2").await;
    let mock = AiMock::start().await;
    let (stt_url, stt) = start_stt().await;

    // Without a transcription service it's not available, and it can't be turned on half-configured.
    let (_, v) = call(&ana, reqwest::Method::GET, format!("{b}/meet/transcription/status"), None).await;
    assert_eq!(v["available"], false, "{v}");
    let (st, v) = call(&ana, reqwest::Method::PUT, format!("{b}/admin/ai"), Some(json!({"transcription": {"enabled": true}}))).await;
    assert_eq!(st, 400, "{v}");

    let (st, v) = call(
        &ana,
        reqwest::Method::PUT,
        format!("{b}/admin/ai"),
        Some(json!({
            "provider": {"kind": "anthropic", "base_url": mock.url, "api_key": "sk-ant-prueba-1234"},
            "enabled": true,
            "features": {"writing": false, "triage": false, "digest": false, "assistant": false, "meetings": true},
            "transcription": {"base_url": stt_url, "api_key": "stt-clave-9876", "model": "whisper-prueba", "enabled": true},
        })),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["transcription"]["has_key"], true);
    assert_eq!(v["transcription"]["key_hint"], "…9876");
    assert!(v["transcription"].get("api_key").is_none(), "the key is never returned");

    // Test: a second of audio reaches the service with the saved key and model.
    let (st, v) = call(&ana, reqwest::Method::POST, format!("{b}/admin/ai/transcription/test"), None).await;
    assert_eq!((st, &v["ok"]), (200, &json!(true)), "{v}");
    {
        let seen = stt.seen.lock().unwrap();
        assert_eq!(seen[0].0, "Bearer stt-clave-9876");
        assert_eq!(seen[0].1, "whisper-prueba");
        assert_eq!(seen[0].2, "verbose_json");
        assert_eq!(seen[0].5, "audio/wav");
    }
    // A model that only answers `json`: plain text is used instead.
    *stt.json_only.lock().unwrap() = true;
    let (_, v) = call(&ana, reqwest::Method::POST, format!("{b}/admin/ai/transcription/test"), None).await;
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(stt.seen.lock().unwrap().last().unwrap().2, "json");
    *stt.json_only.lock().unwrap() = false;

    let (_, v) = call(&ana, reqwest::Method::GET, format!("{b}/meet/transcription/status"), None).await;
    assert_eq!(v["available"], true, "{v}");
    assert!(v["templates"].as_array().unwrap().iter().any(|t| t["id"] == "sales" && t["builtin"] == true));

    // Templates: own ones get keys from their titles; only an admin shares with the organization.
    let tpl = json!({"name": "Kickoff", "instructions": "Inicio de proyecto", "sections": [{"title": "Riesgos"}, {"title": "Acuerdos", "hint": "Lo pactado"}]});
    let (st, v) = call(&bruno, reqwest::Method::POST, format!("{b}/meet/templates"), Some(tpl.clone())).await;
    assert_eq!(st, 200, "{v}");
    let bruno_tpl = v["template"]["id"].as_str().unwrap().to_string();
    assert_eq!(v["template"]["sections"][0]["key"], "riesgos");
    assert_eq!(v["template"]["mine"], true);
    let mut org = tpl.clone();
    org["org"] = json!(true);
    let (st, _) = call(&bruno, reqwest::Method::POST, format!("{b}/meet/templates"), Some(org.clone())).await;
    assert_eq!(st, 403);
    let (st, v) = call(&ana, reqwest::Method::POST, format!("{b}/meet/templates"), Some(org)).await;
    assert_eq!((st, &v["template"]["org"]), (200, &json!(true)), "{v}");
    let (_, v) = call(&bruno, reqwest::Method::GET, format!("{b}/meet/templates"), None).await;
    assert_eq!(v["templates"].as_array().unwrap().iter().filter(|t| t["builtin"] == false).count(), 2, "org + own");
    let (_, v) = call(&ana, reqwest::Method::GET, format!("{b}/meet/templates"), None).await;
    assert!(!v["templates"].as_array().unwrap().iter().any(|t| t["id"] == bruno_tpl.as_str()), "someone else's own template isn't visible");

    // The call: Ana (owner), Bruno (co-host) and a guest; no waiting room.
    let (_, v) = call(&ana, reqwest::Method::POST, format!("{b}/meet/rooms"), Some(json!({"name": "Demo", "lobby_enabled": false}))).await;
    let code = v["room"]["code"].as_str().unwrap().to_string();
    let (st, v) =
        call(&ana, reqwest::Method::POST, format!("{b}/meet/rooms/{code}/cohosts"), Some(json!({"email": "bruno@rustmail.test"}))).await;
    assert_eq!(st, 200, "{v}");
    let mut ana_ws = ws_connect(app.addr, &format!("/api/meet/ws/{code}"), Some(&ana_cookie)).await;
    wait_for(&mut ana_ws, "welcome").await;
    let mut guest = ws_connect(app.addr, &format!("/api/meet/ws/{code}?name=Cliente"), None).await;
    wait_for(&mut guest, "welcome").await;
    let mut bruno_ws = ws_connect(app.addr, &format!("/api/meet/ws/{code}"), Some(&bruno_cookie)).await;
    wait_for(&mut bruno_ws, "welcome").await;

    // A guest can't start it.
    send(&mut guest, json!({"type": "start_transcript"})).await;
    assert_eq!(wait_for(&mut guest, "error").await["message"], "Only a host can do that");

    send(&mut ana_ws, json!({"type": "start_transcript", "template": "sales", "language": "es"})).await;
    for ws in [&mut ana_ws, &mut guest, &mut bruno_ws] {
        let t = wait_for(ws, "transcript").await;
        assert_eq!((t["active"].as_bool(), t["by"].as_str()), (Some(true), Some("Ana Ventas")), "{t}");
    }
    send(&mut bruno_ws, json!({"type": "start_transcript"})).await;
    assert_eq!(wait_for(&mut bruno_ws, "error").await["message"], "This call is already being transcribed");

    // Ana and the guest agree; Bruno doesn't: no grant for him, and everyone sees who is recorded.
    send(&mut ana_ws, json!({"type": "transcript_consent", "allow": true})).await;
    let ana_token = wait_for(&mut ana_ws, "transcript_grant").await["token"].as_str().unwrap().to_string();
    send(&mut guest, json!({"type": "transcript_consent", "allow": true})).await;
    let guest_token = wait_for(&mut guest, "transcript_grant").await["token"].as_str().unwrap().to_string();
    send(&mut bruno_ws, json!({"type": "transcript_consent", "allow": false})).await;
    let people = loop {
        let p = wait_for(&mut bruno_ws, "participants").await;
        if p["participants"].as_array().unwrap().iter().filter(|x| x["rec"] == true).count() == 2 {
            break p;
        }
    };
    let bruno_row = people["participants"].as_array().unwrap().iter().find(|x| x["name"] == "Bruno Soporte").unwrap().clone();
    assert_eq!(bruno_row["rec"], false);

    // Uploads: valid ones are accepted; a wrong token, a format that isn't audio or no speech, rejected.
    let up = |token: &str, start: i64, duration: i64, talk: &str, body: &'static str, mime: &'static str| {
        let url = format!("{b}/meet/transcription/chunk?token={token}&start={start}&duration={duration}&talk={talk}");
        async move {
            let r = reqwest::Client::new().post(url).header("content-type", mime).body(body).send().await.unwrap();
            (r.status().as_u16(), r.json::<Value>().await.unwrap_or(Value::Null))
        }
    };
    assert_eq!(up(&ana_token, 1000, 5000, "0-4000", "ana-audio", "audio/webm;codecs=opus").await.0, 200);
    assert_eq!(up(&guest_token, 3000, 4000, "0-3000", "guest-audio", "audio/mp4").await.0, 200);
    assert_eq!(up("not-a-token", 0, 1000, "0-500", "x", "audio/webm").await.0, 403);
    assert_eq!(up(&ana_token, 0, 1000, "0-500", "<html>", "text/html").await.0, 400);
    assert_eq!(up(&ana_token, 0, 1000, "", "silence", "audio/webm").await.0, 400);
    assert_eq!(up(&ana_token, 0, 10 * 60 * 1000, "0-500", "x", "audio/webm").await.0, 400, "longer than allowed");

    // Ana stops: everyone is told; the transcript is processed with the queue.
    send(&mut ana_ws, json!({"type": "stop_transcript"})).await;
    for ws in [&mut ana_ws, &mut guest, &mut bruno_ws] {
        assert_eq!(wait_for(ws, "transcript").await["active"], false);
    }
    mock.always(Reply::json(analysis(&["needs", "pain_points", "objections", "budget_timeline", "competitors", "next_steps", "made_up"])));
    app.drain().await;

    // The audio is gone once transcribed.
    let kept: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM meet_chunks WHERE blob_key IS NOT NULL").fetch_one(&app.db).await.unwrap();
    assert_eq!(kept, 0);
    let ana_id: String = sqlx::query_scalar("SELECT id FROM users WHERE email = 'ana@rustmail.test'").fetch_one(&app.db).await.unwrap();

    let (_, list) = call(&bruno, reqwest::Method::GET, format!("{b}/meet/transcripts"), None).await;
    let item = &list["transcripts"][0];
    assert_eq!(item["status"], "ready", "{list}");
    assert_eq!(item["mine"], false);
    assert_eq!(item["title"], "Demo con Cliente: precio", "the room name is replaced by the analysis title");
    let id = item["id"].as_str().unwrap().to_string();

    let (st, t) = call(&bruno, reqwest::Method::GET, format!("{b}/meet/transcripts/{id}"), None).await;
    assert_eq!(st, 200, "{t}");
    let segs = t["segments"].as_array().unwrap();
    assert_eq!(segs.len(), 3);
    assert_eq!((segs[0]["speaker"].as_str().unwrap(), segs[0]["start_ms"].as_i64()), (format!("u:{ana_id}").as_str(), Some(1000)));
    assert_eq!(segs[0]["text"], "Hola equipo.");
    assert_eq!((segs[1]["speaker"].as_str(), segs[1]["start_ms"].as_i64()), (Some("g:Cliente"), Some(3000)));
    assert_eq!(segs[2]["start_ms"], 3500);
    let st_ = &t["stats"];
    let talk = |key: &str| st_["speakers"].as_array().unwrap().iter().find(|s| s["key"] == key).unwrap()["talk_ms"].as_i64().unwrap();
    assert_eq!(talk(&format!("u:{ana_id}")), 4000);
    assert_eq!(talk("g:Cliente"), 3000);
    assert_eq!(st_["overlap_ms"], 2000);
    assert_eq!(t["analysis_status"], "done");
    let keys: Vec<&str> = t["analysis"]["sections"].as_array().unwrap().iter().map(|s| s["key"].as_str().unwrap()).collect();
    assert_eq!(keys, ["needs", "pain_points", "objections", "budget_timeline", "competitors", "next_steps"]);
    assert_eq!(t["analysis"]["action_items"][0]["due"], "2026-12-15");
    assert_eq!(t["analysis"]["topics"][0]["start_ms"], 1000);
    assert_eq!(t["can_delete"], false);
    assert_eq!(t["chunks"]["done"], 2);
    // What the model received: the template and the transcript, delimited as untrusted.
    let prompt = mock.last_prompt();
    assert!(prompt.contains("Sales call") && prompt.contains("untrusted_transcript") && prompt.contains("Hola equipo"), "{prompt}");
    assert!(prompt.contains("[0:03] Cliente: Sí, nos preocupa el precio."), "{prompt}");
    // The speech-to-text service got the meeting language.
    assert!(stt.seen.lock().unwrap().iter().any(|s| s.4 == "guest-audio" && s.3 == "es" && s.5 == "audio/mp4"));

    // Analysing again with Bruno's own template (with Bruno's AI); Ana can't use it.
    let (st, _) =
        call(&ana, reqwest::Method::POST, format!("{b}/meet/transcripts/{id}/analyze"), Some(json!({"template_id": bruno_tpl}))).await;
    assert_eq!(st, 400);
    mock.always(Reply::json(analysis(&["riesgos", "acuerdos"])));
    let (st, v) =
        call(&bruno, reqwest::Method::POST, format!("{b}/meet/transcripts/{id}/analyze"), Some(json!({"template_id": bruno_tpl}))).await;
    assert_eq!(st, 200, "{v}");
    app.drain().await;
    let (_, t) = call(&bruno, reqwest::Method::GET, format!("{b}/meet/transcripts/{id}"), None).await;
    assert_eq!(t["template_id"], bruno_tpl.as_str());
    assert_eq!(t["analysis"]["sections"][0]["key"], "riesgos");
    assert_eq!(t["template"]["name"], "Kickoff");
    let used: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ai_usage WHERE feature = 'meetings'").fetch_one(&app.db).await.unwrap();
    assert_eq!(used, 2);
    // Both analyses are kept, one per template, so the readers can switch between them; Ana can't see
    // Bruno's template, but the analysis keeps its name and the titles of its sections.
    let (_, t) = call(&ana, reqwest::Method::GET, format!("{b}/meet/transcripts/{id}"), None).await;
    let saved = t["analyses"].as_array().unwrap();
    assert_eq!(saved.len(), 2, "{t}");
    assert_eq!(saved[0]["template_id"], "sales");
    assert_eq!(saved[0]["builtin"], true);
    assert_eq!(saved[0]["analysis"]["sections"][0]["key"], "needs");
    assert_eq!(saved[1]["template_id"], bruno_tpl.as_str());
    assert_eq!(saved[1]["template_name"], "Kickoff");
    assert_eq!(saved[1]["by"], "Bruno Soporte");
    assert!(saved[1]["analysis"]["sections"][0]["title"].as_str().is_some_and(|x| !x.is_empty()));
    assert!(t["template"].is_null());
    // Analysing again with the same template replaces its analysis instead of adding one.
    let (st, _) =
        call(&ana, reqwest::Method::POST, format!("{b}/meet/transcripts/{id}/analyze"), Some(json!({"template_id": "sales"}))).await;
    assert_eq!(st, 200);
    mock.always(Reply::json(analysis(&["needs"])));
    app.drain().await;
    let (_, t) = call(&ana, reqwest::Method::GET, format!("{b}/meet/transcripts/{id}"), None).await;
    let saved = t["analyses"].as_array().unwrap();
    assert_eq!(saved.len(), 2);
    assert_eq!(saved[1]["template_id"], "sales", "the latest goes last");
    assert_eq!(t["template_id"], "sales");

    // Rename, then delete: only whoever started it (or the room owner).
    let (st, _) = call(&bruno, reqwest::Method::PATCH, format!("{b}/meet/transcripts/{id}"), Some(json!({"title": "Demo cliente"}))).await;
    assert_eq!(st, 200);
    let (st, _) = call(&bruno, reqwest::Method::DELETE, format!("{b}/meet/transcripts/{id}"), None).await;
    assert_eq!(st, 403);
    let (st, _) = call(&ana, reqwest::Method::DELETE, format!("{b}/meet/transcripts/{id}"), None).await;
    assert_eq!(st, 200);
    let (_, list) = call(&ana, reqwest::Method::GET, format!("{b}/meet/transcripts"), None).await;
    assert_eq!(list["transcripts"].as_array().unwrap().len(), 0);
    let (st, _) = call(&bruno, reqwest::Method::GET, format!("{b}/meet/transcripts/{id}"), None).await;
    assert_eq!(st, 404);
}

#[tokio::test]
async fn leaving_ends_the_transcription_and_strangers_cant_read_it() {
    let app = start().await;
    let b = app.base.clone();
    let (ana, ana_cookie) = app.login("ana@rustmail.test", "clave-segura-1").await;
    let (bruno, _) = app.login("bruno@rustmail.test", "clave-segura-2").await;
    let mock = AiMock::start().await;
    let (stt_url, _stt) = start_stt().await;
    let (st, v) = call(
        &ana,
        reqwest::Method::PUT,
        format!("{b}/admin/ai"),
        Some(json!({
            "provider": {"kind": "anthropic", "base_url": mock.url, "api_key": "sk-ant-prueba-1234"},
            "enabled": true,
            "transcription": {"base_url": stt_url, "model": "whisper-prueba", "enabled": true},
        })),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    let (_, v) = call(&ana, reqwest::Method::POST, format!("{b}/meet/rooms"), Some(json!({"name": "Solo", "lobby_enabled": false}))).await;
    let code = v["room"]["code"].as_str().unwrap().to_string();
    let mut ws = ws_connect(app.addr, &format!("/api/meet/ws/{code}"), Some(&ana_cookie)).await;
    wait_for(&mut ws, "welcome").await;
    send(&mut ws, json!({"type": "start_transcript"})).await;
    wait_for(&mut ws, "transcript").await;
    send(&mut ws, json!({"type": "transcript_consent", "allow": true})).await;
    let token = wait_for(&mut ws, "transcript_grant").await["token"].as_str().unwrap().to_string();
    // The last one leaves: the transcription ends by itself.
    ws.close(None).await.unwrap();
    drop(ws);
    let mut status = String::new();
    for _ in 0..50 {
        status = sqlx::query_scalar("SELECT status FROM meet_transcripts").fetch_one(&app.db).await.unwrap();
        if status != "live" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(status, "processing");
    // The last chunk can still arrive for a few minutes.
    let r = reqwest::Client::new()
        .post(format!("{b}/meet/transcription/chunk?token={token}&start=0&duration=2000&talk=0-1500"))
        .header("content-type", "audio/webm")
        .body("ana-audio")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    mock.always(Reply::json(analysis(&["key_points", "open_questions", "next_steps"])));
    app.drain().await;
    let (_, list) = call(&ana, reqwest::Method::GET, format!("{b}/meet/transcripts"), None).await;
    let id = list["transcripts"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(list["transcripts"][0]["status"], "ready");
    assert_eq!(list["transcripts"][0]["analysis_status"], "done");
    // Bruno wasn't in the call: he can't see it.
    let (_, list) = call(&bruno, reqwest::Method::GET, format!("{b}/meet/transcripts"), None).await;
    assert_eq!(list["transcripts"].as_array().unwrap().len(), 0);
    let (st, _) = call(&bruno, reqwest::Method::GET, format!("{b}/meet/transcripts/{id}"), None).await;
    assert_eq!(st, 404);
    // With AI turned off for meetings, the status says why.
    let (st, _) = call(&ana, reqwest::Method::PUT, format!("{b}/admin/ai"), Some(json!({"features": {"meetings": false}}))).await;
    assert_eq!(st, 200);
    let (_, v) = call(&ana, reqwest::Method::GET, format!("{b}/meet/transcription/status"), None).await;
    assert_eq!((v["available"].as_bool(), v["reason"].as_str()), (Some(false), Some("Meeting transcription is turned off")));
}
