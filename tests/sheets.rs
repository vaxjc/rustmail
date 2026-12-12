//! Spreadsheets: MCP tools (sheets_create, sheets_get_range, sheets_update_range,
//! sheets_append_rows), permissions, the Yjs model written by the server and AI not configured.

use reqwest::Method;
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
    sheets,
    users::{self, User},
};
use serde_json::{Value, json};
use std::{net::SocketAddr, sync::Arc};
use yrs::{Any, Array, Map, Out, Transact};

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
    /// The `yrs::Doc` saved in Drive for a workbook.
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

#[test]
fn model_written_by_the_server_matches_the_web_schema() {
    let doc = office::new_doc();
    sheets::build(
        &doc,
        &[sheets::NewSheet { name: "Ventas".into(), rows: vec![vec![json!("Mes"), json!("Total")], vec![json!("Enero"), json!(120)]] }],
        true,
    )
    .unwrap();
    let order = doc.get_or_insert_array("sheetOrder");
    let sheets_map = doc.get_or_insert_map("sheets");
    let settings = doc.get_or_insert_map("wbSettings");
    let txn = doc.transact();
    assert_eq!(order.len(&txn), 1);
    let Some(Out::Any(Any::String(id))) = order.get(&txn, 0) else { panic!("sheet id") };
    let Some(Out::YMap(s)) = sheets_map.get(&txn, &id) else { panic!("sheet as Y.Map") };
    assert!(matches!(s.get(&txn, "name"), Some(Out::Any(Any::String(n))) if &*n == "Ventas"));
    let Some(Out::YArray(rows)) = s.get(&txn, "rows") else { panic!("rows as Y.Array") };
    let Some(Out::YArray(cols)) = s.get(&txn, "cols") else { panic!("cols as Y.Array") };
    assert!(rows.len(&txn) >= 1000 && cols.len(&txn) >= 26);
    for k in ["cells", "styles", "rowMeta", "colMeta", "merges", "validations", "condFormats", "charts"] {
        assert!(matches!(s.get(&txn, k), Some(Out::YMap(_))), "{k}");
    }
    let Some(Out::Any(Any::String(r1))) = rows.get(&txn, 1) else { panic!() };
    let Some(Out::Any(Any::String(c1))) = cols.get(&txn, 1) else { panic!() };
    let Some(Out::YMap(cells)) = s.get(&txn, "cells") else { panic!() };
    assert!(matches!(cells.get(&txn, &format!("{r1}:{c1}")), Some(Out::Any(Any::Number(n))) if n == 120.0.into()));
    assert!(matches!(settings.get(&txn, "decimal"), Some(Out::Any(Any::String(d))) if &*d == ","));
}

#[tokio::test]
async fn mcp_tools_create_read_update_and_append() {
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
    for (name, ro) in [("sheets_create", false), ("sheets_get_range", true), ("sheets_update_range", false), ("sheets_append_rows", false)]
    {
        let t = tools.iter().find(|t| t["name"] == name).unwrap_or_else(|| panic!("missing {name}"));
        assert_eq!(t["annotations"]["readOnlyHint"], ro, "{name}");
    }

    let v = mcp(
        &app,
        &write,
        2,
        "sheets_create",
        json!({
            "title": "Gastos de diciembre",
            "sheets": [
                {"name": "Gastos", "rows": [["Concepto", "Importe"], ["Luz", 54.2], ["Agua", 21], ["Total", "=SUM(B2:B3)"]]},
                {"name": "Notas"}
            ]
        }),
    )
    .await;
    assert_eq!(v["isError"], false, "{v}");
    let id = v["structuredContent"]["id"].as_str().unwrap().to_string();
    assert_eq!(v["structuredContent"]["url"], format!("/sheets/{id}"));
    assert_eq!(v["structuredContent"]["sheets"][1]["name"], "Notas");

    let v = mcp(&app, &read, 3, "sheets_get_range", json!({"id": id, "range": "Gastos!A1:B4"})).await;
    assert_eq!(v["isError"], false, "{v}");
    let sc = &v["structuredContent"];
    assert_eq!(sc["values"][1], json!(["Luz", 54.2]));
    assert_eq!(sc["formulas"][3][1], "=SUM(B2:B3)");
    assert_eq!(sc["values"][3][1], Value::Null, "without a browser there's no computed result");
    assert_eq!(sc["range"], "Gastos!A1:B4");

    // Invalid range or nonexistent sheet: clear error.
    let v = mcp(&app, &read, 4, "sheets_get_range", json!({"id": id, "range": "Gastos!A1:B"})).await;
    assert_eq!(v["isError"], true);
    let v = mcp(&app, &read, 5, "sheets_get_range", json!({"id": id, "range": "Otra!A1"})).await;
    assert_eq!(v["isError"], true);

    // With a read-only key nothing is written; with a write key it is.
    let v = mcp(&app, &read, 6, "sheets_update_range", json!({"id": id, "range": "C1", "values": [["Pagado"]]})).await;
    assert_eq!(v["isError"], true);
    let v =
        mcp(&app, &write, 7, "sheets_update_range", json!({"id": id, "range": "Gastos!C1", "values": [["Pagado"], [true], [false]]})).await;
    assert_eq!(v["isError"], false, "{v}");
    assert_eq!(v["structuredContent"]["updated"]["range"], "Gastos!C1:C3");
    let v = mcp(&app, &write, 8, "sheets_append_rows", json!({"id": id, "sheet": "Gastos", "values": [["Gas", 33.5, false]]})).await;
    assert_eq!(v["isError"], false, "{v}");
    assert_eq!(v["structuredContent"]["appended"]["range"], "Gastos!A5:C5");
    let v = mcp(&app, &write, 9, "sheets_append_rows", json!({"id": id, "values": [[{"x": 1}]]})).await;
    assert_eq!(v["isError"], true, "cells don't accept objects");

    // The whole used area, without a range.
    let v = mcp(&app, &read, 10, "sheets_get_range", json!({"id": id})).await;
    let vals = v["structuredContent"]["values"].as_array().unwrap();
    assert_eq!(vals.len(), 5);
    assert_eq!(vals[4], json!(["Gas", 33.5, false]));
    assert_eq!(vals[1][2], json!(true));

    // It stays saved in Drive.
    let doc = app.stored_doc(&app.ana, &id).await;
    let r = sheets::get_range(&doc, "Gastos!A5", 10).unwrap();
    assert_eq!(r["values"], json!([["Gas"]]));

    // Someone without access doesn't see or change it; as a viewer, she sees it but doesn't change it.
    let v = mcp(&app, &other, 11, "sheets_get_range", json!({"id": id})).await;
    assert_eq!(v["isError"], true);
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let (st, v) =
        call(&ana, Method::POST, format!("{b}/drive/items/{id}/shares"), Some(json!({"email": "bruno@rustmail.test", "role": "viewer"})))
            .await;
    assert_eq!(st, 200, "{v}");
    let v = mcp(&app, &other, 12, "sheets_get_range", json!({"id": id, "range": "A1"})).await;
    assert_eq!(v["isError"], false, "{v}");
    let v = mcp(&app, &other, 13, "sheets_update_range", json!({"id": id, "range": "A1", "values": [["Intrusa"]]})).await;
    assert_eq!(v["isError"], true);

    // A document that isn't a spreadsheet is rejected.
    let (st, v) = call(&ana, Method::POST, format!("{b}/office/items"), Some(json!({"kind": "doc", "name": "Notas"}))).await;
    assert_eq!(st, 200, "{v}");
    let doc_id = v["item"]["id"].as_str().unwrap();
    let v = mcp(&app, &write, 14, "sheets_get_range", json!({"id": doc_id})).await;
    assert_eq!(v["isError"], true);

    // An empty workbook created from the web app (no structure yet) reads without error.
    let (st, v) = call(&ana, Method::POST, format!("{b}/office/items"), Some(json!({"kind": "sheet", "name": "Vacío"}))).await;
    assert_eq!(st, 200, "{v}");
    let empty = v["item"]["id"].as_str().unwrap();
    let v = mcp(&app, &read, 15, "sheets_get_range", json!({"id": empty})).await;
    assert_eq!(v["isError"], true, "no sheets: {v}");
}

#[tokio::test]
async fn ai_endpoints_need_ai_configured() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let (st, _) = call(&ana, Method::POST, format!("{b}/sheets/ai/formula"), Some(json!({"request": ""}))).await;
    assert_eq!(st, 400);
    let (st, v) =
        call(&ana, Method::POST, format!("{b}/sheets/ai/formula"), Some(json!({"request": "suma de la columna B", "table": "fila\tA\tB"})))
            .await;
    assert_eq!(st, 409, "AI not configured: {v}");
    let (st, _) = call(&ana, Method::POST, format!("{b}/sheets/ai/analyze"), Some(json!({"table": "fila\tA\n1\t5"}))).await;
    assert_eq!(st, 409);
    let (st, _) = call(&ana, Method::POST, format!("{b}/sheets/ai/fill"), Some(json!({"table": "x", "column": "B", "rows": []}))).await;
    assert_eq!(st, 400);
}
