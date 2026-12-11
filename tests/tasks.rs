//! Tasks end to end: real HTTP API (session and keys), isolation between users and MCP.

use rustmail::{
    api::{self, AppState, HttpConfig},
    auth::NoAuth,
    blob::{BlobStore, FsBlobStore},
    db,
    events::Events,
    ingest::{self, Ingestor},
    queue::Queue,
    users,
};
use serde_json::{Value, json};
use std::{net::SocketAddr, sync::Arc};

struct App {
    base: String,
    addr: SocketAddr,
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
    users::create_user(&db, "ana@rustmail.test", "Ana", "clave-segura-1").await.unwrap();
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
    App { base: format!("http://{addr}/api"), addr, queue, ing, _dir: (dir, tdb) }
}

impl App {
    async fn login(&self, email: &str, password: &str) -> reqwest::Client {
        let c = reqwest::Client::builder().cookie_store(true).build().unwrap();
        let r = c.post(format!("{}/auth/login", self.base)).json(&json!({"email": email, "password": password})).send().await.unwrap();
        assert_eq!(r.status(), 200, "login {email}");
        c
    }

    async fn drain(&self) {
        while ingest::run_once(&self.queue, &self.ing).await.unwrap() {}
    }
}

async fn call(c: &reqwest::Client, method: &str, url: String, body: Option<Value>) -> (u16, Value) {
    let m = reqwest::Method::from_bytes(method.as_bytes()).unwrap();
    let mut r = c.request(m, &url);
    if let Some(b) = body {
        r = r.json(&b);
    }
    let r = r.send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
}

async fn ok(c: &reqwest::Client, method: &str, url: String, body: Option<Value>) -> Value {
    let (st, v) = call(c, method, url.clone(), body).await;
    assert_eq!(st, 200, "{method} {url} → {v}");
    v
}

fn titles(v: &Value) -> Vec<String> {
    v["tasks"].as_array().unwrap().iter().map(|t| t["title"].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn lists_tasks_ordering_and_repeat() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;

    // "My tasks" appears automatically and can't be deleted.
    let v = ok(&ana, "GET", format!("{b}/tasks/lists"), None).await;
    let lists = v["lists"].as_array().unwrap();
    assert_eq!(lists.len(), 1);
    assert_eq!(lists[0]["name"], "Mis tareas");
    assert_eq!(lists[0]["is_default"], true);
    let def = lists[0]["id"].as_str().unwrap().to_string();
    assert_eq!(call(&ana, "DELETE", format!("{b}/tasks/lists/{def}"), None).await.0, 400);

    // Lists: create, rename, validate.
    let trabajo =
        ok(&ana, "POST", format!("{b}/tasks/lists"), Some(json!({"name": "Trabajo"}))).await["list"]["id"].as_str().unwrap().to_string();
    assert_eq!(call(&ana, "POST", format!("{b}/tasks/lists"), Some(json!({"name": "  "}))).await.0, 400);
    let v = ok(&ana, "PATCH", format!("{b}/tasks/lists/{trabajo}"), Some(json!({"name": "Oficina"}))).await;
    assert_eq!(v["list"]["name"], "Oficina");

    // Create: without a list it goes to "My tasks", at the very top.
    let a = ok(&ana, "POST", format!("{b}/tasks"), Some(json!({"title": "A"}))).await["task"].clone();
    assert_eq!(a["list_id"], def.as_str());
    let bb = ok(
        &ana,
        "POST",
        format!("{b}/tasks"),
        Some(json!({"title": "B", "due_date": "2026-12-11", "due_time": "09:30", "starred": true, "notes": "nota"})),
    )
    .await["task"]
        .clone();
    let c = ok(&ana, "POST", format!("{b}/tasks"), Some(json!({"title": "C", "due_date": "2026-12-20"}))).await["task"].clone();
    let (aid, bid, cid) = (a["id"].as_str().unwrap(), bb["id"].as_str().unwrap(), c["id"].as_str().unwrap());
    assert_eq!(bb["due_time"], "09:30");
    assert_eq!(bb["starred"], true);
    let v = ok(&ana, "GET", format!("{b}/tasks?list_id={def}"), None).await;
    assert_eq!(titles(&v), ["C", "B", "A"]);

    // Validation.
    assert_eq!(call(&ana, "POST", format!("{b}/tasks"), Some(json!({"title": ""}))).await.0, 400);
    assert_eq!(call(&ana, "POST", format!("{b}/tasks"), Some(json!({"title": "x", "due_date": "2026-13-01"}))).await.0, 400);
    assert_eq!(call(&ana, "POST", format!("{b}/tasks"), Some(json!({"title": "x", "due_time": "10:00"}))).await.0, 400);
    assert_eq!(call(&ana, "POST", format!("{b}/tasks"), Some(json!({"title": "x", "repeat": {"freq": "hourly"}}))).await.0, 400);
    assert_eq!(call(&ana, "POST", format!("{b}/tasks"), Some(json!({"title": "x", "list_id": "tl_nada"}))).await.0, 404);

    // Reorder: A first, then after C.
    ok(&ana, "POST", format!("{b}/tasks/{aid}/move"), Some(json!({"after_id": null}))).await;
    assert_eq!(titles(&ok(&ana, "GET", format!("{b}/tasks?list_id={def}"), None).await), ["A", "C", "B"]);
    ok(&ana, "POST", format!("{b}/tasks/{aid}/move"), Some(json!({"after_id": cid}))).await;
    assert_eq!(titles(&ok(&ana, "GET", format!("{b}/tasks?list_id={def}"), None).await), ["C", "A", "B"]);
    assert_eq!(call(&ana, "POST", format!("{b}/tasks/{aid}/move"), Some(json!({"after_id": "tsk_nada"}))).await.0, 400);

    // Subtasks (one level): at the end of their parent's, they move with it.
    let s1 = ok(&ana, "POST", format!("{b}/tasks"), Some(json!({"title": "B.1", "parent_id": bid}))).await["task"].clone();
    let s2 = ok(&ana, "POST", format!("{b}/tasks"), Some(json!({"title": "B.2", "parent_id": bid}))).await["task"].clone();
    assert_eq!(s1["parent_id"], bid);
    let s1id = s1["id"].as_str().unwrap();
    assert_eq!(call(&ana, "POST", format!("{b}/tasks"), Some(json!({"title": "B.1.a", "parent_id": s1id}))).await.0, 400, "a single level");
    assert_eq!(
        call(&ana, "POST", format!("{b}/tasks/{bid}/move"), Some(json!({"parent_id": aid}))).await.0,
        400,
        "a task with subtasks can't be a subtask"
    );
    let v = ok(&ana, "GET", format!("{b}/tasks?list_id={def}"), None).await;
    assert_eq!(titles(&v), ["C", "A", "B", "B.1", "B.2"]);

    // Move to another list (at the top): the subtasks go along.
    let v = ok(&ana, "POST", format!("{b}/tasks/{bid}/move"), Some(json!({"list_id": trabajo}))).await;
    assert_eq!(v["task"]["list_id"], trabajo.as_str());
    let v = ok(&ana, "GET", format!("{b}/tasks?list_id={trabajo}"), None).await;
    assert_eq!(titles(&v), ["B", "B.1", "B.2"]);
    // A subtask becomes a top-level task in another list.
    let s2id = s2["id"].as_str().unwrap();
    let v = ok(&ana, "POST", format!("{b}/tasks/{s2id}/move"), Some(json!({"list_id": def, "parent_id": null, "after_id": aid}))).await;
    assert_eq!(v["task"]["parent_id"], Value::Null);
    assert_eq!(titles(&ok(&ana, "GET", format!("{b}/tasks?list_id={def}"), None).await), ["C", "A", "B.2"]);

    // Edit: remove the time along with the date; linking to something nonexistent fails.
    let v = ok(&ana, "PATCH", format!("{b}/tasks/{bid}"), Some(json!({"title": "B editada", "due_date": null}))).await;
    assert_eq!(v["task"]["title"], "B editada");
    assert_eq!(v["task"]["due_date"], Value::Null);
    assert_eq!(v["task"]["due_time"], Value::Null);
    assert_eq!(v["task"]["notes"], "nota", "what isn't sent doesn't change");
    assert_eq!(call(&ana, "PATCH", format!("{b}/tasks/{bid}"), Some(json!({"thread_id": "thr_nada"}))).await.0, 404);
    assert_eq!(call(&ana, "PATCH", format!("{b}/tasks/{bid}"), Some(json!({"title": " "}))).await.0, 400);

    // Date range and starred.
    let v = ok(&ana, "GET", format!("{b}/tasks?due_from=2026-12-15&due_to=2026-12-31"), None).await;
    assert_eq!(titles(&v), ["C"]);
    assert_eq!(call(&ana, "GET", format!("{b}/tasks?due_from=ayer"), None).await.0, 400);
    ok(&ana, "PATCH", format!("{b}/tasks/{cid}"), Some(json!({"starred": true}))).await;
    let mut st = titles(&ok(&ana, "GET", format!("{b}/tasks?starred=true"), None).await);
    st.sort();
    assert_eq!(st, ["B editada", "C"]);

    // Completing the parent completes the subtasks; reopening a subtask reopens the parent.
    let v = ok(&ana, "POST", format!("{b}/tasks/{bid}/complete"), None).await;
    assert_eq!(v["task"]["completed"], true);
    assert!(v["task"]["completed_at"].is_i64());
    assert_eq!(v["next"], Value::Null);
    let v = ok(&ana, "GET", format!("{b}/tasks/{s1id}"), None).await;
    assert_eq!(v["task"]["completed"], true);
    ok(&ana, "POST", format!("{b}/tasks/{s1id}/uncomplete"), None).await;
    assert_eq!(ok(&ana, "GET", format!("{b}/tasks/{bid}"), None).await["task"]["completed"], false);
    let v = ok(&ana, "GET", format!("{b}/tasks/lists"), None).await;
    let of = v["lists"].as_array().unwrap().iter().find(|l| l["id"] == trabajo.as_str()).unwrap().clone();
    assert_eq!(of["count"], 1, "pending, not counting subtasks");

    // Repeat: completing it creates the next one (with its subtasks, pending) and it inherits the repeat.
    let r = ok(&ana, "POST", format!("{b}/tasks"), Some(json!({"title": "Informe", "due_date": "2026-01-31", "due_time": "08:00", "repeat": {"freq": "monthly", "interval": 1}, "list_id": trabajo}))).await["task"].clone();
    let rid = r["id"].as_str().unwrap();
    ok(&ana, "POST", format!("{b}/tasks"), Some(json!({"title": "Datos", "parent_id": rid}))).await;
    let v = ok(&ana, "PATCH", format!("{b}/tasks/{rid}"), Some(json!({"completed": true}))).await;
    assert_eq!(v["task"]["completed"], true);
    assert_eq!(v["task"]["repeat"], Value::Null, "the repeat moves to the next one");
    let v = ok(&ana, "GET", format!("{b}/tasks?list_id={trabajo}&completed=false"), None).await;
    let next = v["tasks"].as_array().unwrap().iter().find(|t| t["title"] == "Informe").unwrap().clone();
    assert_eq!(next["due_date"], "2026-02-28");
    assert_eq!(next["due_time"], "08:00");
    assert_eq!(next["repeat"], json!({"freq": "monthly", "interval": 1}));
    assert!(v["tasks"].as_array().unwrap().iter().any(|t| t["title"] == "Datos" && t["parent_id"] == next["id"]));
    // Completing twice doesn't duplicate.
    let v = ok(&ana, "POST", format!("{b}/tasks/{rid}/complete"), None).await;
    assert_eq!(v["next"], Value::Null);
    let v = ok(&ana, "POST", format!("{b}/tasks/{}/complete", next["id"].as_str().unwrap()), None).await;
    assert_eq!(v["next"]["due_date"], "2026-03-28");

    // Delete the list's completed tasks: their subtasks too.
    let before = ok(&ana, "GET", format!("{b}/tasks?list_id={trabajo}"), None).await["tasks"].as_array().unwrap().len();
    let v = ok(&ana, "POST", format!("{b}/tasks/lists/{trabajo}/clear-completed"), None).await;
    let deleted = v["deleted"].as_u64().unwrap() as usize;
    assert_eq!(deleted, 4, "{v}");
    let after = ok(&ana, "GET", format!("{b}/tasks?list_id={trabajo}"), None).await;
    assert_eq!(after["tasks"].as_array().unwrap().len(), before - deleted);
    assert!(after["tasks"].as_array().unwrap().iter().all(|t| t["completed"] == false));

    // Delete a task (with subtasks) and a list (with tasks).
    ok(&ana, "DELETE", format!("{b}/tasks/{bid}"), None).await;
    assert_eq!(call(&ana, "GET", format!("{b}/tasks/{s1id}"), None).await.0, 404);
    ok(&ana, "DELETE", format!("{b}/tasks/lists/{trabajo}"), None).await;
    assert_eq!(ok(&ana, "GET", format!("{b}/tasks?list_id={trabajo}"), None).await["tasks"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn isolation_mail_link_and_api_keys() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;

    let t = ok(&ana, "POST", format!("{b}/tasks"), Some(json!({"title": "Privada"}))).await["task"].clone();
    let tid = t["id"].as_str().unwrap();
    let list = t["list_id"].as_str().unwrap();

    // Bruno doesn't see or touch anything of Ana's: 404, not 403.
    assert_eq!(call(&bruno, "GET", format!("{b}/tasks/{tid}"), None).await.0, 404);
    assert_eq!(call(&bruno, "PATCH", format!("{b}/tasks/{tid}"), Some(json!({"title": "mía"}))).await.0, 404);
    assert_eq!(call(&bruno, "POST", format!("{b}/tasks/{tid}/complete"), None).await.0, 404);
    assert_eq!(call(&bruno, "POST", format!("{b}/tasks/{tid}/move"), Some(json!({"after_id": null}))).await.0, 404);
    assert_eq!(call(&bruno, "DELETE", format!("{b}/tasks/{tid}"), None).await.0, 404);
    assert_eq!(call(&bruno, "PATCH", format!("{b}/tasks/lists/{list}"), Some(json!({"name": "x"}))).await.0, 404);
    assert_eq!(call(&bruno, "POST", format!("{b}/tasks/lists/{list}/clear-completed"), None).await.0, 404);
    assert_eq!(call(&bruno, "POST", format!("{b}/tasks"), Some(json!({"title": "x", "list_id": list}))).await.0, 404);
    assert_eq!(call(&bruno, "POST", format!("{b}/tasks"), Some(json!({"title": "x", "parent_id": tid}))).await.0, 404);
    let v = ok(&bruno, "GET", format!("{b}/tasks"), None).await;
    assert!(v["tasks"].as_array().unwrap().is_empty());
    assert_eq!(ok(&bruno, "GET", format!("{b}/tasks/lists"), None).await["lists"].as_array().unwrap().len(), 1);
    assert_eq!(ok(&ana, "GET", format!("{b}/tasks/{tid}"), None).await["task"]["title"], "Privada");
    assert_eq!(reqwest::Client::new().get(format!("{b}/tasks")).send().await.unwrap().status(), 401);

    // Link to a conversation: only from one's own mailbox; the task shows the subject.
    ok(&ana, "POST", format!("{b}/mail/send"), Some(json!({"to": ["bruno@rustmail.test"], "subject": "Presupuesto 2027", "text": "Hola"})))
        .await;
    app.drain().await;
    let thr = ok(&bruno, "GET", format!("{b}/mail/threads?folder=inbox"), None).await["threads"][0]["id"].as_str().unwrap().to_string();
    let v = ok(&bruno, "POST", format!("{b}/tasks"), Some(json!({"title": "Presupuesto 2027", "thread_id": thr}))).await;
    assert_eq!(v["task"]["thread_id"], thr.as_str());
    assert_eq!(v["task"]["thread_subject"], "Presupuesto 2027");
    assert_eq!(call(&ana, "POST", format!("{b}/tasks"), Some(json!({"title": "x", "thread_id": thr}))).await.0, 404, "hilo ajeno");
    let v = ok(&bruno, "GET", format!("{b}/tasks?thread_id={thr}"), None).await;
    assert_eq!(v["tasks"].as_array().unwrap().len(), 1);

    // API keys: read lists, doesn't write; write does.
    let key = |scope: &str| {
        let bruno = bruno.clone();
        let b = b.clone();
        let scope = scope.to_string();
        async move {
            ok(&bruno, "POST", format!("{b}/account/api-keys"), Some(json!({"name": scope, "scope": scope}))).await["token"]
                .as_str()
                .unwrap()
                .to_string()
        }
    };
    let read = key("read").await;
    let write = key("write").await;
    let anon = reqwest::Client::new();
    assert_eq!(anon.get(format!("{b}/tasks")).bearer_auth(&read).send().await.unwrap().status(), 200);
    assert_eq!(anon.get(format!("{b}/tasks/lists")).bearer_auth(&read).send().await.unwrap().status(), 200);
    assert_eq!(anon.post(format!("{b}/tasks")).bearer_auth(&read).json(&json!({"title": "x"})).send().await.unwrap().status(), 403);
    assert_eq!(anon.post(format!("{b}/tasks/lists")).bearer_auth(&read).json(&json!({"name": "x"})).send().await.unwrap().status(), 403);
    let r = anon.post(format!("{b}/tasks")).bearer_auth(&write).json(&json!({"title": "Con clave"})).send().await.unwrap();
    assert_eq!(r.status(), 200);
    let id = r.json::<Value>().await.unwrap()["task"]["id"].as_str().unwrap().to_string();
    assert_eq!(anon.post(format!("{b}/tasks/{id}/complete")).bearer_auth(&read).send().await.unwrap().status(), 403);
    assert_eq!(anon.post(format!("{b}/tasks/{id}/complete")).bearer_auth(&write).send().await.unwrap().status(), 200);
    assert_eq!(
        anon.get(format!("{b}/tasks/{tid}")).bearer_auth(&write).send().await.unwrap().status(),
        404,
        "Bruno's key doesn't see Ana's stuff"
    );
}

async fn mcp(app: &App, token: &str, id: i64, name: &str, args: Value) -> Value {
    let body = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": args}});
    let r = reqwest::Client::new().post(format!("http://{}/mcp", app.addr)).bearer_auth(token).json(&body).send().await.unwrap();
    assert_eq!(r.status(), 200);
    r.json::<Value>().await.unwrap()["result"].clone()
}

#[tokio::test]
async fn mcp_tools() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let mk = |scope: &'static str| {
        let ana = ana.clone();
        let b = b.clone();
        async move {
            ok(&ana, "POST", format!("{b}/account/api-keys"), Some(json!({"name": scope, "scope": scope}))).await["token"]
                .as_str()
                .unwrap()
                .to_string()
        }
    };
    let read = mk("read").await;
    let write = mk("write").await;

    // tools/list: read only sees the read ones (readOnlyHint), write sees all.
    let list = |token: String| {
        let addr = app.addr;
        async move {
            let r = reqwest::Client::new()
                .post(format!("http://{addr}/mcp"))
                .bearer_auth(token)
                .json(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}))
                .send()
                .await
                .unwrap();
            r.json::<Value>().await.unwrap()["result"]["tools"].as_array().unwrap().clone()
        }
    };
    let ro = list(read.clone()).await;
    let find = |l: &[Value], n: &str| l.iter().find(|t| t["name"] == n).cloned();
    assert_eq!(find(&ro, "list_tasks").unwrap()["annotations"]["readOnlyHint"], true);
    assert!(find(&ro, "list_task_lists").is_some());
    assert!(find(&ro, "create_task").is_none() && find(&ro, "delete_task").is_none());
    let rw = list(write.clone()).await;
    for n in ["create_task", "update_task", "complete_task", "delete_task"] {
        assert_eq!(find(&rw, n).unwrap()["annotations"]["readOnlyHint"], false, "{n}");
    }

    // The read key doesn't create.
    let r = mcp(&app, &read, 2, "create_task", json!({"title": "x"})).await;
    assert_eq!(r["isError"], true);

    // Create with date and time, in a list by name; list; change; complete with repeat; delete.
    ok(&ana, "POST", format!("{b}/tasks/lists"), Some(json!({"name": "Casa"}))).await;
    let r = mcp(
        &app,
        &write,
        3,
        "create_task",
        json!({"title": "Pagar luz", "list": "casa", "due": "2026-12-11 10:00", "repeat": {"freq": "monthly"}, "notes": "Factura"}),
    )
    .await;
    assert_eq!(r["isError"], false, "{r}");
    let t = r["structuredContent"]["task"].clone();
    assert_eq!((t["due_date"].as_str(), t["due_time"].as_str()), (Some("2026-12-11"), Some("10:00")));
    let id = t["id"].as_str().unwrap().to_string();
    let r = mcp(&app, &write, 4, "create_task", json!({"title": "Llamar", "due": "2026-12-12"})).await;
    assert_eq!(r["structuredContent"]["task"]["due_time"], Value::Null);
    assert_eq!(mcp(&app, &write, 5, "create_task", json!({"title": "x", "due": "pasado mañana"})).await["isError"], true);
    assert_eq!(mcp(&app, &write, 6, "create_task", json!({"title": "x", "list": "No existe"})).await["isError"], true);

    let r = mcp(&app, &read, 7, "list_task_lists", json!({})).await;
    assert_eq!(r["structuredContent"]["lists"].as_array().unwrap().len(), 2);
    let r = mcp(&app, &read, 8, "list_tasks", json!({"list": "Casa"})).await;
    let tasks = r["structuredContent"]["tasks"].as_array().unwrap().clone();
    assert_eq!(tasks.len(), 1);
    assert!(tasks[0].get("created_at").is_none(), "no internal fields");
    let r = mcp(&app, &read, 9, "list_tasks", json!({"due_from": "2026-12-12", "due_to": "2026-12-12"})).await;
    assert_eq!(r["structuredContent"]["tasks"][0]["title"], "Llamar");

    let r = mcp(&app, &write, 10, "update_task", json!({"id": id, "title": "Pagar la luz", "starred": true, "due": ""})).await;
    assert_eq!(r["isError"], false, "{r}");
    assert_eq!(r["structuredContent"]["task"]["starred"], true);
    assert_eq!(r["structuredContent"]["task"]["due_date"], Value::Null);
    assert_eq!(r["structuredContent"]["task"]["notes"], "Factura");
    let r = mcp(&app, &write, 11, "update_task", json!({"id": id, "due": "2026-12-11"})).await;
    assert_eq!(r["structuredContent"]["task"]["due_date"], "2026-12-11");

    let r = mcp(&app, &write, 12, "complete_task", json!({"id": id})).await;
    assert_eq!(r["structuredContent"]["task"]["completed"], true);
    assert_eq!(r["structuredContent"]["next"]["due_date"], "2027-01-11");
    let r = mcp(&app, &write, 13, "complete_task", json!({"id": id, "completed": false})).await;
    assert_eq!(r["structuredContent"]["task"]["completed"], false);
    let r = mcp(&app, &read, 14, "list_tasks", json!({"list": "Casa", "include_completed": true})).await;
    assert_eq!(r["structuredContent"]["tasks"].as_array().unwrap().len(), 2);

    assert_eq!(mcp(&app, &write, 15, "delete_task", json!({"id": id})).await["isError"], false);
    assert_eq!(mcp(&app, &write, 16, "delete_task", json!({"id": id})).await["isError"], true);
}

/// `rustmail-cli tasks list|add|done|rm` with the compiled binary.
#[tokio::test(flavor = "multi_thread")]
async fn cli_tasks() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let token = ok(&ana, "POST", format!("{b}/account/api-keys"), Some(json!({"name": "cli", "scope": "write"}))).await["token"]
        .as_str()
        .unwrap()
        .to_string();
    ok(&ana, "POST", format!("{b}/tasks/lists"), Some(json!({"name": "Trabajo"}))).await;
    let home = tempfile::tempdir().unwrap();
    let url = format!("http://{}", app.addr);
    let run = |args: Vec<&'static str>| {
        let (url, token, home) = (url.clone(), token.clone(), home.path().to_path_buf());
        async move {
            let o = tokio::process::Command::new(env!("CARGO_BIN_EXE_rustmail-cli"))
                .args(&args)
                .env("RUSTMAIL_URL", url)
                .env("RUSTMAIL_TOKEN", token)
                .env("XDG_CONFIG_HOME", &home)
                .env("HOME", &home)
                .env("COLUMNS", "120")
                .output()
                .await
                .unwrap();
            (
                o.status.code().unwrap_or(-1),
                String::from_utf8_lossy(&o.stdout).into_owned(),
                String::from_utf8_lossy(&o.stderr).into_owned(),
            )
        }
    };

    let (code, out, err) =
        run(vec!["--json", "tasks", "add", "Enviar", "propuesta", "--due", "2026-12-11 10:00", "--list", "trabajo", "--starred"]).await;
    assert_eq!(code, 0, "{err}");
    let t: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(t["task"]["title"], "Enviar propuesta");
    assert_eq!(t["task"]["due_time"], "10:00");
    let id = t["task"]["id"].as_str().unwrap().to_string();
    let (code, out, _) = run(vec!["tasks", "add", "Comprar pan"]).await;
    assert_eq!(code, 0);
    assert!(out.contains("Task created"), "{out}");
    assert_eq!(run(vec!["tasks", "add", "x", "--due", "el jueves"]).await.0, 2);
    assert_eq!(run(vec!["tasks", "add", "x", "--list", "No existe"]).await.0, 2);

    let (code, out, _) = run(vec!["tasks", "list"]).await;
    assert_eq!(code, 0);
    assert!(out.contains("Enviar propuesta") && out.contains("Comprar pan") && out.contains("2026-12-11 10:00"), "{out}");
    let (_, out, _) = run(vec!["tasks", "list", "--list", "Trabajo"]).await;
    assert!(out.contains("Enviar propuesta") && !out.contains("Comprar pan"), "{out}");

    let id_s: &'static str = Box::leak(id.into_boxed_str());
    let (code, out, _) = run(vec!["tasks", "done", id_s]).await;
    assert_eq!(code, 0);
    assert!(out.contains("Task completed"), "{out}");
    let (_, out, _) = run(vec!["tasks", "list"]).await;
    assert!(!out.contains("Enviar propuesta"), "{out}");
    let (_, out, _) = run(vec!["tasks", "list", "--all"]).await;
    assert!(out.contains("Enviar propuesta"), "{out}");
    assert_eq!(run(vec!["tasks", "done", id_s, "--undo"]).await.0, 0);
    assert_eq!(run(vec!["tasks", "rm", id_s]).await.0, 0);
    assert_eq!(run(vec!["tasks", "rm", id_s]).await.0, 1, "no longer exists");
    assert_eq!(run(vec!["tasks", "rm", "../x"]).await.0, 2);
}
