//! RustMail Drive end to end: upload/download (with ranges), folders, move/copy, trash, quota,
//! permissions between users, links (expiry, password, read-only), S3 storage against an
//! in-process fake server, resumable uploads, MCP, Mail integration and the internal API
//! for native documents.

use axum::{
    Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, Method as HMethod, StatusCode, Uri},
    response::Response,
};
use reqwest::{Method, multipart};
use rustmail::{
    api::{self, AppState, HttpConfig},
    apikeys::{self, Scope},
    auth::NoAuth,
    blob::{BlobStore, FsBlobStore},
    db::{self, Db},
    drive::{Drive, DriveError, Kind, Role},
    events::Events,
    ingest::{self, Ingestor},
    queue::Queue,
    smtp::{INBOUND_JOB, InboundJob, InboundRecipient},
    users::{self, User},
    util,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    net::SocketAddr,
    sync::{Arc, Mutex},
};

struct App {
    base: String,
    addr: SocketAddr,
    db: Db,
    queue: Queue,
    ing: Ingestor,
    blob_dir: std::path::PathBuf,
    ana: User,
    bruno: User,
    carla: User,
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
    let carla = users::create_user(&db, "carla@rustmail.test", "Carla Diseño", "clave-segura-3").await.unwrap();
    let blob_dir = dir.path().join("blobs");
    let blobs: Arc<dyn BlobStore> = Arc::new(FsBlobStore::new(&blob_dir));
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
    App { base: format!("http://{addr}/api"), addr, db, queue, ing, blob_dir, ana, bruno, carla, _dir: (dir, tdb) }
}

impl App {
    async fn login(&self, email: &str, password: &str) -> reqwest::Client {
        let c = reqwest::Client::builder().cookie_store(true).build().unwrap();
        let r = c.post(format!("{}/auth/login", self.base)).json(&json!({"email": email, "password": password})).send().await.unwrap();
        assert_eq!(r.status(), 200, "login {email}");
        c
    }
    async fn clients(&self) -> (reqwest::Client, reqwest::Client, reqwest::Client) {
        (
            self.login("ana@rustmail.test", "clave-segura-1").await,
            self.login("bruno@rustmail.test", "clave-segura-2").await,
            self.login("carla@rustmail.test", "clave-segura-3").await,
        )
    }
    fn drive(&self) -> Drive {
        Drive::new(self.db.clone(), self.ing.blobs.clone())
    }
    /// Files saved by Drive on the local disk.
    fn drive_files(&self) -> usize {
        fn walk(p: &std::path::Path) -> usize {
            std::fs::read_dir(p).map(|d| d.flatten().map(|e| if e.path().is_dir() { walk(&e.path()) } else { 1 }).sum()).unwrap_or(0)
        }
        walk(&self.blob_dir.join("drive"))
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

async fn upload(c: &reqwest::Client, b: &str, parent: Option<&str>, name: &str, mime: &str, data: Vec<u8>) -> (u16, Value) {
    let mut part = multipart::Part::bytes(data).file_name(name.to_string());
    if !mime.is_empty() {
        part = part.mime_str(mime).unwrap();
    }
    let form = multipart::Form::new().part("file", part);
    let url = match parent {
        Some(p) => format!("{b}/drive/files?parent_id={p}"),
        None => format!("{b}/drive/files"),
    };
    let r = c.post(url).multipart(form).send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
}

async fn upload_ok(c: &reqwest::Client, b: &str, parent: Option<&str>, name: &str, mime: &str, data: Vec<u8>) -> Value {
    let (st, v) = upload(c, b, parent, name, mime, data).await;
    assert_eq!(st, 200, "subida {name}: {v}");
    v["items"][0].clone()
}

async fn folder(c: &reqwest::Client, b: &str, parent: Option<&str>, name: &str) -> String {
    let (st, v) = post(c, format!("{b}/drive/folders"), json!({"name": name, "parent_id": parent})).await;
    assert_eq!(st, 200, "{v}");
    v["item"]["id"].as_str().unwrap().to_string()
}

fn names(v: &Value) -> Vec<String> {
    v["items"].as_array().unwrap().iter().map(|i| i["name"].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn upload_download_ranges_and_folders() {
    let app = start().await;
    let b = &app.base;
    let (ana, _, _) = app.clients().await;
    let docs = folder(&ana, b, None, "Documentos").await;
    let sub = folder(&ana, b, Some(&docs), "Contratos").await;
    let data: Vec<u8> = (0..=255u8).cycle().take(100_000).collect();
    let f = upload_ok(&ana, b, Some(&docs), "datos.bin", "application/octet-stream", data.clone()).await;
    let id = f["id"].as_str().unwrap();
    assert_eq!(f["size"], 100_000);
    assert_eq!(f["role"], "owner");
    assert_eq!(f["parent_id"], docs.as_str());

    // Listings and breadcrumbs.
    let root = get(&ana, format!("{b}/drive/items")).await;
    assert_eq!(names(&root), vec!["Documentos"]);
    let inside = get(&ana, format!("{b}/drive/items?parent={docs}")).await;
    assert_eq!(names(&inside), vec!["Contratos", "datos.bin"], "carpetas primero");
    let deep = get(&ana, format!("{b}/drive/items?parent={sub}")).await;
    assert_eq!(
        deep["path"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect::<Vec<_>>(),
        vec!["Documentos", "Contratos"]
    );

    // Full download, with a range, with a suffix and out of range.
    let r = ana.get(format!("{b}/drive/items/{id}/content?download=1")).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()["accept-ranges"], "bytes");
    assert!(r.headers()["content-disposition"].to_str().unwrap().starts_with("attachment"));
    assert_eq!(r.headers()["x-content-type-options"], "nosniff");
    let etag = r.headers()["etag"].to_str().unwrap().to_string();
    assert_eq!(r.bytes().await.unwrap().to_vec(), data);
    let r = ana.get(format!("{b}/drive/items/{id}/content")).header("range", "bytes=1000-1999").send().await.unwrap();
    assert_eq!(r.status(), 206);
    assert_eq!(r.headers()["content-range"], "bytes 1000-1999/100000");
    assert_eq!(r.bytes().await.unwrap().to_vec(), data[1000..2000].to_vec());
    let r = ana.get(format!("{b}/drive/items/{id}/content")).header("range", "bytes=-10").send().await.unwrap();
    assert_eq!(r.status(), 206);
    assert_eq!(r.bytes().await.unwrap().to_vec(), data[99_990..].to_vec());
    let r = ana.get(format!("{b}/drive/items/{id}/content")).header("range", "bytes=200000-").send().await.unwrap();
    assert_eq!(r.status(), 416);
    assert_eq!(r.headers()["content-range"], "bytes */100000");
    let r = ana.get(format!("{b}/drive/items/{id}/content")).header("if-none-match", &etag).send().await.unwrap();
    assert_eq!(r.status(), 304);

    // HTML and SVG: preview without scripts (CSP sandbox); what can't be previewed is always downloaded.
    let html = upload_ok(&ana, b, None, "pagina.html", "text/html", b"<script>alert(1)</script><p>hola</p>".to_vec()).await;
    let r = ana.get(format!("{b}/drive/items/{}/content", html["id"].as_str().unwrap())).send().await.unwrap();
    assert!(r.headers()["content-security-policy"].to_str().unwrap().starts_with("sandbox"));
    assert!(r.headers()["content-disposition"].to_str().unwrap().starts_with("inline"));
    let r = ana.get(format!("{b}/drive/items/{}/content?download=1", html["id"].as_str().unwrap())).send().await.unwrap();
    assert_eq!(r.headers()["content-type"], "application/octet-stream", "a downloaded HTML file isn't served as HTML");
    let zip = upload_ok(&ana, b, None, "fotos.zip", "application/zip", vec![1, 2, 3]).await;
    let r = ana.get(format!("{b}/drive/items/{}/content", zip["id"].as_str().unwrap())).send().await.unwrap();
    assert!(r.headers()["content-disposition"].to_str().unwrap().starts_with("attachment"));
    let txt = upload_ok(&ana, b, None, "notas.md", "", "# Hola\nmundo".as_bytes().to_vec()).await;
    assert_eq!(txt["mime"], "text/markdown", "the type is inferred from the extension");
    let r = ana.get(format!("{b}/drive/items/{}/content", txt["id"].as_str().unwrap())).send().await.unwrap();
    assert_eq!(r.headers()["content-type"], "text/plain; charset=utf-8");
    let v = get(&ana, format!("{b}/drive/items/{}?text=1", txt["id"].as_str().unwrap())).await;
    assert_eq!(v["text"], "# Hola\nmundo");

    // New version via PUT and the version list.
    let r = ana
        .put(format!("{b}/drive/items/{}/content?expected_version=1", txt["id"].as_str().unwrap()))
        .body("# Adiós")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let r =
        ana.put(format!("{b}/drive/items/{}/content?expected_version=1", txt["id"].as_str().unwrap())).body("tarde").send().await.unwrap();
    assert_eq!(r.status(), 409, "expected version is stale");
    let vs = get(&ana, format!("{b}/drive/items/{}/versions", txt["id"].as_str().unwrap())).await;
    assert_eq!(vs["versions"].as_array().unwrap().len(), 2);
    let old =
        ana.get(format!("{b}/drive/items/{}/content?version=1", txt["id"].as_str().unwrap())).send().await.unwrap().text().await.unwrap();
    assert_eq!(old, "# Hola\nmundo");

    // Odd names don't turn into paths; empty names aren't valid.
    let (st, v) = post(&ana, format!("{b}/drive/folders"), json!({"name": "../../etc"})).await;
    assert_eq!(st, 200);
    assert_eq!(v["item"]["name"], "..-..-etc");
    let (st, _) = post(&ana, format!("{b}/drive/folders"), json!({"name": "  "})).await;
    assert_eq!(st, 400);
    // Activity.
    let act = get(&ana, format!("{b}/drive/items/{id}/activity")).await;
    assert_eq!(act["activity"][0]["action"], "uploaded");
}

#[tokio::test]
async fn move_copy_rename_star_search_recent() {
    let app = start().await;
    let b = &app.base;
    let (ana, _, _) = app.clients().await;
    let a = folder(&ana, b, None, "A").await;
    let a2 = folder(&ana, b, Some(&a), "A2").await;
    let bf = folder(&ana, b, None, "B").await;
    let f = upload_ok(&ana, b, Some(&a), "Presupuesto 2026.pdf", "application/pdf", b"%PDF-1.4 hola".to_vec()).await;
    let id = f["id"].as_str().unwrap().to_string();

    // Move (PATCH) and no cycles.
    let (st, v) = call(&ana, Method::PATCH, format!("{b}/drive/items/{id}"), Some(json!({"parent_id": bf}))).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["item"]["parent_id"], bf.as_str());
    let (st, _) = call(&ana, Method::PATCH, format!("{b}/drive/items/{a}"), Some(json!({"parent_id": a2}))).await;
    assert_eq!(st, 400, "a folder can't go into its own subfolder");
    let (st, _) = call(&ana, Method::PATCH, format!("{b}/drive/items/{a}"), Some(json!({"parent_id": a}))).await;
    assert_eq!(st, 400);
    let (st, _) = call(&ana, Method::PATCH, format!("{b}/drive/items/{a}"), Some(json!({"parent_id": id}))).await;
    assert_eq!(st, 400, "it isn't moved inside a file");

    // Rename, star, copy (file and folder with contents).
    let (st, v) =
        call(&ana, Method::PATCH, format!("{b}/drive/items/{id}"), Some(json!({"name": "Presupuesto final.pdf", "starred": true}))).await;
    assert_eq!(st, 200);
    assert_eq!(v["item"]["name"], "Presupuesto final.pdf");
    assert_eq!(v["item"]["starred"], true);
    assert_eq!(names(&get(&ana, format!("{b}/drive/starred")).await), vec!["Presupuesto final.pdf"]);
    let (st, v) = post(&ana, format!("{b}/drive/items/{id}/copy"), json!({})).await;
    assert_eq!(st, 200);
    assert_eq!(v["item"]["name"], "Copy of Presupuesto final.pdf");
    let copy_id = v["item"]["id"].as_str().unwrap().to_string();
    let body = ana.get(format!("{b}/drive/items/{copy_id}/content")).send().await.unwrap().bytes().await.unwrap();
    assert_eq!(&body[..], b"%PDF-1.4 hola");
    upload_ok(&ana, b, Some(&a2), "dentro.txt", "text/plain", b"x".to_vec()).await;
    let (st, v) = post(&ana, format!("{b}/drive/items/{a}/copy"), json!({"parent_id": bf})).await;
    assert_eq!(st, 200, "{v}");
    let ca = v["item"]["id"].as_str().unwrap().to_string();
    let inner = get(&ana, format!("{b}/drive/items?parent={ca}")).await;
    assert_eq!(names(&inner), vec!["A2"]);
    let a2c = inner["items"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(names(&get(&ana, format!("{b}/drive/items?parent={a2c}")).await), vec!["dentro.txt"]);
    let (st, _) = post(&ana, format!("{b}/drive/items/{a}/copy"), json!({"parent_id": a2})).await;
    assert_eq!(st, 400, "it isn't copied into itself");

    // Search by name, type, owner and date; recent.
    let s = get(&ana, format!("{b}/drive/search?q=presupuesto")).await;
    assert_eq!(s["items"].as_array().unwrap().len(), 2);
    let s = get(&ana, format!("{b}/drive/search?type=folder")).await;
    assert_eq!(s["items"].as_array().unwrap().len(), 5);
    let s = get(&ana, format!("{b}/drive/search?type=pdf&owner=me")).await;
    assert_eq!(s["items"].as_array().unwrap().len(), 2);
    let s = get(&ana, format!("{b}/drive/search?q=presupuesto&owner=others")).await;
    assert!(s["items"].as_array().unwrap().is_empty());
    let s = get(&ana, format!("{b}/drive/search?q=presupuesto&after={}", util::now() + 3600)).await;
    assert!(s["items"].as_array().unwrap().is_empty());
    let s = get(&ana, format!("{b}/drive/search?q=100%25")).await;
    assert!(s["items"].as_array().unwrap().is_empty(), "wildcards are escaped");
    let r = get(&ana, format!("{b}/drive/recent")).await;
    assert!(names(&r).contains(&"Presupuesto final.pdf".to_string()));

    // Bulk actions.
    let (st, v) =
        post(&ana, format!("{b}/drive/items/actions"), json!({"ids": [id, copy_id], "action": "move", "parent_id": "root"})).await;
    assert_eq!(st, 200);
    assert_eq!(v["done"], 2);
    let root = names(&get(&ana, format!("{b}/drive/items")).await);
    assert!(root.contains(&"Presupuesto final.pdf".to_string()) && root.contains(&"Copy of Presupuesto final.pdf".to_string()));
}

#[tokio::test]
async fn trash_lifecycle_and_auto_purge() {
    let app = start().await;
    let b = &app.base;
    let (ana, _, _) = app.clients().await;
    let f = folder(&ana, b, None, "Viejo").await;
    let child = upload_ok(&ana, b, Some(&f), "a.txt", "text/plain", b"contenido-a".to_vec()).await;
    let cid = child["id"].as_str().unwrap().to_string();
    let loose = upload_ok(&ana, b, None, "suelto.txt", "text/plain", b"contenido-suelto".to_vec()).await;
    let lid = loose["id"].as_str().unwrap().to_string();
    assert_eq!(app.drive_files(), 2);

    let (st, _) = post(&ana, format!("{b}/drive/items/{f}/trash"), json!({})).await;
    assert_eq!(st, 200);
    assert_eq!(names(&get(&ana, format!("{b}/drive/items")).await), vec!["suelto.txt"]);
    assert_eq!(names(&get(&ana, format!("{b}/drive/trash")).await), vec!["Viejo"], "only what was trashed directly");
    assert!(get(&ana, format!("{b}/drive/search?q=a.txt")).await["items"].as_array().unwrap().is_empty());
    let (st, _) = post(&ana, format!("{b}/drive/items/{cid}/restore"), json!({})).await;
    assert_eq!(st, 400, "the folder is restored, not its contents");
    let (st, v) = post(&ana, format!("{b}/drive/items/{f}/restore"), json!({})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(names(&get(&ana, format!("{b}/drive/items?parent={f}")).await), vec!["a.txt"]);

    // Delete forever: the content disappears from disk.
    post(&ana, format!("{b}/drive/items/{f}/trash"), json!({})).await;
    let (st, _) = call(&ana, Method::DELETE, format!("{b}/drive/items/{f}"), None).await;
    assert_eq!(st, 200);
    assert_eq!(app.drive_files(), 1);
    let (st, _) = call(&ana, Method::GET, format!("{b}/drive/items/{cid}"), None).await;
    assert_eq!(st, 404);

    // Empty trash.
    post(&ana, format!("{b}/drive/items/{lid}/trash"), json!({})).await;
    let (st, v) = post(&ana, format!("{b}/drive/trash/empty"), json!({})).await;
    assert_eq!((st, v["deleted"].as_i64()), (200, Some(1)));
    assert_eq!(app.drive_files(), 0);

    // After 30 days it's deleted automatically.
    let old = upload_ok(&ana, b, None, "caduca.txt", "text/plain", b"x".to_vec()).await;
    let oid = old["id"].as_str().unwrap();
    post(&ana, format!("{b}/drive/items/{oid}/trash"), json!({})).await;
    sqlx::query("UPDATE drive_items SET trashed_at = $1 WHERE id = $2")
        .bind(util::now() - 31 * 86400)
        .bind(oid)
        .execute(&app.db)
        .await
        .unwrap();
    assert!(get(&ana, format!("{b}/drive/trash")).await["items"].as_array().unwrap().is_empty());
    assert_eq!(app.drive_files(), 0);
}

#[tokio::test]
async fn quota_and_resumable_uploads() {
    let app = start().await;
    let b = &app.base;
    let (ana, bruno, _) = app.clients().await;
    // Ana is an admin (first user): default quota of 1000 bytes.
    let (st, v) = call(
        &ana,
        Method::PUT,
        format!("{b}/admin/drive/storage"),
        Some(json!({"backend": "local", "default_quota_bytes": 1000, "max_versions": 3})),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    let (st, _) = call(&bruno, Method::PUT, format!("{b}/admin/drive/storage"), Some(json!({"backend": "local"}))).await;
    assert_eq!(st, 403);
    upload_ok(&bruno, b, None, "uno.bin", "application/octet-stream", vec![1; 600]).await;
    let (st, v) = upload(&bruno, b, None, "dos.bin", "application/octet-stream", vec![2; 600]).await;
    assert_eq!(st, 413, "{v}");
    let u = get(&bruno, format!("{b}/drive/usage")).await;
    assert_eq!((u["usage"]["used"].as_i64(), u["usage"]["quota"].as_i64()), (Some(600), Some(1000)));
    assert_eq!(app.drive_files(), 1, "what doesn't fit leaves nothing behind");
    // A resumable upload announced larger than the free space is rejected at the start.
    let (st, _) = post(&bruno, format!("{b}/drive/uploads"), json!({"name": "grande.bin", "size": 5000})).await;
    assert_eq!(st, 413);
    // Own quota with no limit.
    let (st, _) = call(&ana, Method::PUT, format!("{b}/admin/drive/quotas/{}", app.bruno.id), Some(json!({"quota_bytes": null}))).await;
    assert_eq!(st, 200);
    upload_ok(&bruno, b, None, "dos.bin", "application/octet-stream", vec![2; 600]).await;
    let usage = get(&ana, format!("{b}/admin/drive/usage")).await;
    let row = usage["users"].as_array().unwrap().iter().find(|u| u["email"] == "bruno@rustmail.test").unwrap().clone();
    assert_eq!((row["used"].as_i64(), row["custom_quota"].as_bool(), row["files"].as_i64()), (Some(1200), Some(true), Some(2)));
    call(&ana, Method::PUT, format!("{b}/admin/drive/quotas/{}", app.bruno.id), Some(json!({"default": true}))).await;
    assert_eq!(get(&bruno, format!("{b}/drive/usage")).await["usage"]["quota"], 1000);

    // Chunked resumable upload (Ana, no own quota → 1000 bytes; she's given 1 MB).
    call(&ana, Method::PUT, format!("{b}/admin/drive/quotas/{}", app.ana.id), Some(json!({"quota_bytes": 1_000_000}))).await;
    let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    let (st, v) = post(&ana, format!("{b}/drive/uploads"), json!({"name": "video.mp4", "size": data.len()})).await;
    assert_eq!(st, 200, "{v}");
    let uid = v["upload"]["id"].as_str().unwrap().to_string();
    let put = |off: usize, end: usize| ana.put(format!("{b}/drive/uploads/{uid}?offset={off}")).body(data[off..end].to_vec()).send();
    assert_eq!(put(0, 100_000).await.unwrap().status(), 200);
    assert_eq!(put(0, 100_000).await.unwrap().status(), 409, "not the same chunk twice");
    assert_eq!(put(150_000, 200_000).await.unwrap().status(), 409, "skipping data isn't allowed");
    let (st, _) = post(&ana, format!("{b}/drive/uploads/{uid}/complete"), json!({})).await;
    assert_eq!(st, 409, "data still missing");
    let s = get(&ana, format!("{b}/drive/uploads/{uid}")).await;
    assert_eq!(s["upload"]["received"], 100_000);
    assert_eq!(put(100_000, 300_000).await.unwrap().status(), 200);
    let r = ana.put(format!("{b}/drive/uploads/{uid}?offset=300000")).body(vec![0u8; 10]).send().await.unwrap();
    assert_eq!(r.status(), 400, "going past the announced size isn't allowed");
    let (st, v) = post(&ana, format!("{b}/drive/uploads/{uid}/complete"), json!({})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["item"]["mime"], "video/mp4");
    let got =
        ana.get(format!("{b}/drive/items/{}/content", v["item"]["id"].as_str().unwrap())).send().await.unwrap().bytes().await.unwrap();
    assert_eq!(got.to_vec(), data);
    assert_eq!(std::fs::read_dir(app.blob_dir.join("drive-parts")).map(|_| ()).is_ok(), true);
    let (st, _) = call(&bruno, Method::GET, format!("{b}/drive/uploads/{uid}"), None).await;
    assert_eq!(st, 404, "the upload belongs to its owner");
    // Cancel.
    let (_, v) = post(&ana, format!("{b}/drive/uploads"), json!({"name": "x.bin", "size": 10})).await;
    let uid2 = v["upload"]["id"].as_str().unwrap().to_string();
    ana.put(format!("{b}/drive/uploads/{uid2}?offset=0")).body(vec![1u8; 5]).send().await.unwrap();
    let (st, _) = call(&ana, Method::DELETE, format!("{b}/drive/uploads/{uid2}"), None).await;
    assert_eq!(st, 200);

    // Only the last 3 versions are kept.
    let f = upload_ok(&ana, b, None, "v.txt", "text/plain", b"v1".to_vec()).await;
    let fid = f["id"].as_str().unwrap();
    for i in 2..=5 {
        let r = ana.put(format!("{b}/drive/items/{fid}/content")).body(format!("v{i}")).send().await.unwrap();
        assert_eq!(r.status(), 200);
    }
    let vs = get(&ana, format!("{b}/drive/items/{fid}/versions")).await;
    assert_eq!(vs["versions"].as_array().unwrap().iter().map(|v| v["version"].as_i64().unwrap()).collect::<Vec<_>>(), vec![5, 4, 3]);
}

#[tokio::test]
async fn share_roles_groups_and_cross_user() {
    let app = start().await;
    let b = &app.base;
    let (ana, bruno, carla) = app.clients().await;
    let proj = folder(&ana, b, None, "Proyecto").await;
    let f = upload_ok(&ana, b, Some(&proj), "plan.txt", "text/plain", b"plan secreto".to_vec()).await;
    let fid = f["id"].as_str().unwrap().to_string();

    // Not shared: 404 for everyone else on everything (it isn't revealed that it exists).
    for (m, url, body) in [
        (Method::GET, format!("{b}/drive/items/{fid}"), None),
        (Method::GET, format!("{b}/drive/items/{fid}/content"), None),
        (Method::GET, format!("{b}/drive/items?parent={proj}"), None),
        (Method::PATCH, format!("{b}/drive/items/{fid}"), Some(json!({"name": "mío"}))),
        (Method::POST, format!("{b}/drive/items/{fid}/trash"), Some(json!({}))),
        (Method::DELETE, format!("{b}/drive/items/{fid}"), None),
        (Method::GET, format!("{b}/drive/items/{fid}/shares"), None),
        (Method::POST, format!("{b}/drive/items/{fid}/copy"), Some(json!({}))),
        (Method::PUT, format!("{b}/drive/items/{fid}/link"), Some(json!({"audience": "anyone"}))),
        (Method::POST, format!("{b}/drive/items/{fid}/mail-upload"), Some(json!({}))),
    ] {
        let (st, _) = call(&bruno, m.clone(), url.clone(), body).await;
        assert_eq!(st, 404, "{m} {url}");
    }
    let (st, _) = upload(&bruno, b, Some(&proj), "intruso.txt", "text/plain", b"x".to_vec()).await;
    assert_eq!(st, 404);
    assert!(get(&bruno, format!("{b}/drive/search?q=plan")).await["items"].as_array().unwrap().is_empty());
    let (st, v) = post(&bruno, format!("{b}/drive/items/actions"), json!({"ids": [fid], "action": "trash"})).await;
    assert_eq!((st, v["done"].as_i64()), (200, Some(0)));

    // Viewer: sees and downloads (inherited from the folder), but doesn't change anything.
    let (st, v) = post(&ana, format!("{b}/drive/items/{proj}/shares"), json!({"email": "bruno@rustmail.test", "role": "viewer"})).await;
    assert_eq!(st, 200, "{v}");
    let share_id = v["share"]["id"].as_str().unwrap().to_string();
    let shared = get(&bruno, format!("{b}/drive/shared")).await;
    assert_eq!(names(&shared), vec!["Proyecto"]);
    assert_eq!(shared["items"][0]["role"], "viewer");
    let inside = get(&bruno, format!("{b}/drive/items?parent={proj}")).await;
    assert_eq!(names(&inside), vec!["plan.txt"]);
    assert_eq!(inside["path"].as_array().unwrap().len(), 1);
    let body = bruno.get(format!("{b}/drive/items/{fid}/content")).send().await.unwrap().text().await.unwrap();
    assert_eq!(body, "plan secreto");
    assert_eq!(get(&bruno, format!("{b}/drive/search?q=plan")).await["items"].as_array().unwrap().len(), 1);
    let (st, _) = call(&bruno, Method::PATCH, format!("{b}/drive/items/{fid}"), Some(json!({"name": "mío"}))).await;
    assert_eq!(st, 403);
    let (st, _) = upload(&bruno, b, Some(&proj), "intruso.txt", "text/plain", b"x".to_vec()).await;
    assert_eq!(st, 403);
    let (st, _) = post(&bruno, format!("{b}/drive/items/{fid}/trash"), json!({})).await;
    assert_eq!(st, 403);
    let (st, _) = post(&bruno, format!("{b}/drive/items/{proj}/shares"), json!({"email": "carla@rustmail.test", "role": "editor"})).await;
    assert_eq!(st, 403, "a viewer doesn't share");
    // A viewer can star and copy to their drive (the copy is theirs).
    let (st, _) = call(&bruno, Method::PATCH, format!("{b}/drive/items/{fid}"), Some(json!({"starred": true}))).await;
    assert_eq!(st, 200);
    assert!(get(&ana, format!("{b}/drive/items/{fid}")).await["item"]["starred"] == false, "stars are per user");
    let (st, v) = post(&bruno, format!("{b}/drive/items/{fid}/copy"), json!({})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["item"]["owner_id"], app.bruno.id.as_str());
    assert_eq!(v["item"]["parent_id"], Value::Null);

    // Editor: uploads inside (the file belongs to the folder's owner), renames, trashes; doesn't delete forever.
    let (st, _) = call(&ana, Method::PATCH, format!("{b}/drive/items/{proj}/shares/{share_id}"), Some(json!({"role": "editor"}))).await;
    assert_eq!(st, 200);
    let up = upload_ok(&bruno, b, Some(&proj), "aporte.txt", "text/plain", b"de bruno".to_vec()).await;
    assert_eq!(up["owner_id"], app.ana.id.as_str());
    assert_eq!(up["created_by"], app.bruno.id.as_str());
    let (st, _) = call(&bruno, Method::PATCH, format!("{b}/drive/items/{fid}"), Some(json!({"name": "plan v2.txt"}))).await;
    assert_eq!(st, 200);
    let (st, _) = call(&bruno, Method::PATCH, format!("{b}/drive/items/{fid}"), Some(json!({"parent_id": "root"}))).await;
    assert_eq!(st, 403, "it doesn't move it out to their own drive");
    let (st, _) = post(&bruno, format!("{b}/drive/items/{}/trash", up["id"].as_str().unwrap()), json!({})).await;
    assert_eq!(st, 200);
    assert_eq!(names(&get(&ana, format!("{b}/drive/trash")).await), vec!["aporte.txt"], "it goes to the owner's trash");
    let (st, _) = call(&bruno, Method::DELETE, format!("{b}/drive/items/{fid}"), None).await;
    assert_eq!(st, 403);
    let (st, _) = post(&bruno, format!("{b}/drive/items/{}/restore", up["id"].as_str().unwrap()), json!({})).await;
    assert_eq!(st, 404, "someone else's trash isn't visible");
    // Bruno (editor) can share; nobody can share with the owner or with unknown people.
    let (st, _) = post(&bruno, format!("{b}/drive/items/{fid}/shares"), json!({"email": "ana@rustmail.test", "role": "viewer"})).await;
    assert_eq!(st, 400);
    let (st, _) = post(&ana, format!("{b}/drive/items/{fid}/shares"), json!({"email": "nadie@fuera.test", "role": "viewer"})).await;
    assert_eq!(st, 400);
    let (st, _) = post(&ana, format!("{b}/drive/items/{fid}/shares"), json!({"email": "carla@rustmail.test", "role": "owner"})).await;
    assert_eq!(st, 400, "ownership isn't given away");

    // Carla still has no access; through a group (alias) she does.
    let (st, _) = call(&carla, Method::GET, format!("{b}/drive/items/{fid}"), None).await;
    assert_eq!(st, 404);
    let dom: String = sqlx::query_scalar("SELECT id FROM domains WHERE name = 'rustmail.test'").fetch_one(&app.db).await.unwrap();
    sqlx::query("INSERT INTO aliases (id, domain_id, address, created_at) VALUES ('ali_eq', $1, 'equipo@rustmail.test', 0)")
        .bind(&dom)
        .execute(&app.db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO alias_targets (alias_id, user_id) VALUES ('ali_eq', $1)").bind(&app.carla.id).execute(&app.db).await.unwrap();
    let (st, v) = post(&ana, format!("{b}/drive/items/{fid}/shares"), json!({"email": "equipo@rustmail.test", "role": "commenter"})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["share"]["kind"], "group");
    let v = get(&carla, format!("{b}/drive/items/{fid}")).await;
    assert_eq!(v["item"]["role"], "commenter");
    assert_eq!(v["path"].as_array().unwrap().len(), 1, "the breadcrumbs start at the shared item");
    assert_eq!(names(&get(&carla, format!("{b}/drive/shared")).await), vec!["plan v2.txt"]);
    let (st, _) = call(&carla, Method::GET, format!("{b}/drive/items?parent={proj}"), None).await;
    assert_eq!(st, 404, "sharing a file doesn't open its folder");
    // Who has access: only editors see the list.
    let s = get(&ana, format!("{b}/drive/items/{fid}/shares")).await;
    assert_eq!(s["shares"].as_array().unwrap().len(), 1);
    let s = get(&carla, format!("{b}/drive/items/{fid}/shares")).await;
    assert_eq!((s["can_manage"].as_bool(), s["shares"].as_array().unwrap().len()), (Some(false), 0));
    // Remove Bruno's access.
    let (st, _) = call(&ana, Method::DELETE, format!("{b}/drive/items/{proj}/shares/{share_id}"), None).await;
    assert_eq!(st, 200);
    let (st, _) = call(&bruno, Method::GET, format!("{b}/drive/items/{fid}"), None).await;
    assert_eq!(st, 404);
    assert!(
        get(&bruno, format!("{b}/drive/starred")).await["items"].as_array().unwrap().is_empty(),
        "starred items without access aren't shown"
    );
    // Bruno's stuff is still his and private.
    let mine = get(&bruno, format!("{b}/drive/items")).await;
    assert_eq!(names(&mine), vec!["Copy of plan.txt"]);
    let (st, _) = call(&ana, Method::GET, format!("{b}/drive/items/{}", mine["items"][0]["id"].as_str().unwrap()), None).await;
    assert_eq!(st, 404);
}

#[tokio::test]
async fn link_sharing_expiry_password_and_view_only() {
    let app = start().await;
    let b = &app.base;
    let (ana, bruno, _) = app.clients().await;
    let anon = reqwest::Client::builder().cookie_store(true).build().unwrap();
    let f = upload_ok(&ana, b, None, "foto.png", "image/png", b"\x89PNG-falsa".to_vec()).await;
    let fid = f["id"].as_str().unwrap().to_string();

    let (st, v) = call(&ana, Method::PUT, format!("{b}/drive/items/{fid}/link"), Some(json!({"audience": "anyone"}))).await;
    assert_eq!(st, 200, "{v}");
    let token = v["link"]["token"].as_str().unwrap().to_string();
    assert_eq!(v["link_url"], format!("http://rustmail.test/d/{token}"));
    let p = get(&anon, format!("{b}/drive/public/{token}")).await;
    assert_eq!(p["item"]["name"], "foto.png");
    assert_eq!(p["owner"]["name"], "Ana Ventas");
    assert!(p["item"].get("owner_email").is_none(), "the owner's email isn't leaked");
    let r = anon.get(format!("{b}/drive/public/{token}/content?download=1")).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(r.bytes().await.unwrap().to_vec(), b"\x89PNG-falsa".to_vec());
    // The link doesn't give access by id and doesn't show up in "shared with me".
    let (st, _) = call(&bruno, Method::GET, format!("{b}/drive/items/{fid}"), None).await;
    assert_eq!(st, 404);
    assert!(get(&bruno, format!("{b}/drive/shared")).await["items"].as_array().unwrap().is_empty());
    // "anyone" as editor is downgraded to commenter.
    let (_, v) = call(&ana, Method::PUT, format!("{b}/drive/items/{fid}/link"), Some(json!({"role": "editor"}))).await;
    assert_eq!(v["link"]["role"], "commenter");

    // Read-only: preview yes, download no.
    call(&ana, Method::PUT, format!("{b}/drive/items/{fid}/link"), Some(json!({"allow_download": false}))).await;
    assert_eq!(anon.get(format!("{b}/drive/public/{token}/content")).send().await.unwrap().status(), 200);
    assert_eq!(anon.get(format!("{b}/drive/public/{token}/content?download=1")).send().await.unwrap().status(), 403);
    assert_eq!(get(&anon, format!("{b}/drive/public/{token}")).await["allow_download"], false);
    call(&ana, Method::PUT, format!("{b}/drive/items/{fid}/link"), Some(json!({"allow_download": true}))).await;

    // Password.
    let (st, _) = call(&ana, Method::PUT, format!("{b}/drive/items/{fid}/link"), Some(json!({"password": "abc"}))).await;
    assert_eq!(st, 400, "password too short");
    call(&ana, Method::PUT, format!("{b}/drive/items/{fid}/link"), Some(json!({"password": "sesamo-123"}))).await;
    let (st, v) = call(&anon, Method::GET, format!("{b}/drive/public/{token}"), None).await;
    assert_eq!((st, v["code"].as_str()), (401, Some("need_password")));
    assert_eq!(anon.get(format!("{b}/drive/public/{token}/content")).send().await.unwrap().status(), 401);
    let (st, _) = post(&anon, format!("{b}/drive/public/{token}/unlock"), json!({"password": "mala"})).await;
    assert_eq!(st, 403);
    let (st, _) = post(&anon, format!("{b}/drive/public/{token}/unlock"), json!({"password": "sesamo-123"})).await;
    assert_eq!(st, 200);
    assert_eq!(get(&anon, format!("{b}/drive/public/{token}")).await["item"]["name"], "foto.png");
    // Changing the password invalidates the cookie.
    call(&ana, Method::PUT, format!("{b}/drive/items/{fid}/link"), Some(json!({"password": "otra-clave-9"}))).await;
    assert_eq!(call(&anon, Method::GET, format!("{b}/drive/public/{token}"), None).await.0, 401);
    let (_, v) = call(&ana, Method::PUT, format!("{b}/drive/items/{fid}/link"), Some(json!({"password": ""}))).await;
    assert_eq!(v["link"]["has_password"], false);

    // Organization: no session, no; with a session, yes.
    call(&ana, Method::PUT, format!("{b}/drive/items/{fid}/link"), Some(json!({"audience": "org"}))).await;
    let (st, v) = call(&anon, Method::GET, format!("{b}/drive/public/{token}"), None).await;
    assert_eq!((st, v["code"].as_str()), (401, Some("need_login")));
    assert_eq!(get(&bruno, format!("{b}/drive/public/{token}")).await["signed_in"], true);

    // Expiry.
    let (st, _) = call(&ana, Method::PUT, format!("{b}/drive/items/{fid}/link"), Some(json!({"expires_at": util::now() - 10}))).await;
    assert_eq!(st, 400);
    call(&ana, Method::PUT, format!("{b}/drive/items/{fid}/link"), Some(json!({"audience": "anyone", "expires_at": util::now() + 3600})))
        .await;
    assert_eq!(call(&anon, Method::GET, format!("{b}/drive/public/{token}"), None).await.0, 200);
    sqlx::query("UPDATE drive_links SET expires_at = $1 WHERE token = $2")
        .bind(util::now() - 1)
        .bind(&token)
        .execute(&app.db)
        .await
        .unwrap();
    let (st, v) = call(&anon, Method::GET, format!("{b}/drive/public/{token}"), None).await;
    assert_eq!((st, v["code"].as_str()), (404, Some("not_found")));
    let (_, v) = call(&ana, Method::PUT, format!("{b}/drive/items/{fid}/link"), Some(json!({"expires_at": null}))).await;
    assert_eq!(v["link"]["expires_at"], Value::Null);
    assert_eq!(call(&anon, Method::GET, format!("{b}/drive/public/{token}"), None).await.0, 200);
    // Turned off, or in the trash: 404.
    call(&ana, Method::PUT, format!("{b}/drive/items/{fid}/link"), Some(json!({"audience": "off"}))).await;
    assert_eq!(call(&anon, Method::GET, format!("{b}/drive/public/{token}"), None).await.0, 404);
    call(&ana, Method::PUT, format!("{b}/drive/items/{fid}/link"), Some(json!({"audience": "anyone"}))).await;
    post(&ana, format!("{b}/drive/items/{fid}/trash"), json!({})).await;
    assert_eq!(call(&anon, Method::GET, format!("{b}/drive/public/{token}"), None).await.0, 404);
    assert_eq!(call(&anon, Method::GET, format!("{b}/drive/public/zz{token}"), None).await.0, 404);

    // Folder link: you can browse inside, but nothing outside.
    let pf = folder(&ana, b, None, "Público").await;
    let sub = folder(&ana, b, Some(&pf), "Sub").await;
    let inner = upload_ok(&ana, b, Some(&sub), "dentro.txt", "text/plain", b"hola de dentro".to_vec()).await;
    let outside = upload_ok(&ana, b, None, "fuera.txt", "text/plain", b"privado".to_vec()).await;
    let (_, v) = call(&ana, Method::PUT, format!("{b}/drive/items/{pf}/link"), Some(json!({"audience": "anyone"}))).await;
    let ft = v["link"]["token"].as_str().unwrap().to_string();
    let p = get(&anon, format!("{b}/drive/public/{ft}")).await;
    assert_eq!(p["children"][0]["name"], "Sub");
    let p = get(&anon, format!("{b}/drive/public/{ft}?item={sub}")).await;
    assert_eq!(p["children"][0]["name"], "dentro.txt");
    assert_eq!(p["path"].as_array().unwrap().len(), 2);
    let t = anon
        .get(format!("{b}/drive/public/{ft}/content?item={}", inner["id"].as_str().unwrap()))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert_eq!(t, "hola de dentro");
    let r = anon.get(format!("{b}/drive/public/{ft}/content?item={}", outside["id"].as_str().unwrap())).send().await.unwrap();
    assert_eq!(r.status(), 404, "nothing outside the linked folder");
    assert_eq!(call(&anon, Method::GET, format!("{b}/drive/public/{ft}?item={fid}"), None).await.0, 404);
}

// ---------- Fake S3 ----------

#[derive(Clone, Default)]
struct S3Mock {
    objects: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    uploads: Arc<Mutex<HashMap<String, BTreeMap<u32, Vec<u8>>>>>,
    requests: Arc<Mutex<Vec<String>>>,
}

fn q(uri: &Uri) -> Vec<(String, String)> {
    uri.query()
        .unwrap_or("")
        .split('&')
        .filter(|s| !s.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (k.to_string(), v.to_string())
        })
        .collect()
}

/// Minimal S3: object PUT/GET (with Range)/DELETE and multipart uploads. Checks the SigV4 signature
/// by recomputing it, and that `x-amz-content-sha256` matches the body.
async fn s3_handler(State(m): State<S3Mock>, method: HMethod, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    let resp = |code: u16, body: Vec<u8>| Response::builder().status(code).body(axum::body::Body::from(body)).unwrap();
    let qs = q(&uri);
    m.requests.lock().unwrap().push(format!("{method} {}", uri));
    let h = |k: &str| headers.get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let auth = h("authorization");
    if !auth.contains("Credential=CLAVE/") {
        return resp(403, b"<Error><Code>InvalidAccessKeyId</Code><Message>Clave desconocida</Message></Error>".to_vec());
    }
    let payload = h("x-amz-content-sha256");
    if payload != hex::encode(Sha256::digest(&body)) {
        return resp(400, b"<Error><Code>XAmzContentSHA256Mismatch</Code></Error>".to_vec());
    }
    let range = h("range");
    let mut extra: Vec<(&str, &str)> = vec![];
    if !range.is_empty() {
        extra.push(("range", range.as_str()));
    }
    let qref: Vec<(&str, &str)> = qs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let expected = rustmail::blob::s3::sign(
        method.as_str(),
        "http://x",
        &h("host"),
        uri.path(),
        &qref,
        &extra,
        &payload,
        "auto",
        "CLAVE",
        "SECRETO",
        &h("x-amz-date"),
    );
    let exp_auth = expected.headers.iter().find(|(k, _)| k == "authorization").unwrap().1.clone();
    if exp_auth != auth {
        return resp(403, b"<Error><Code>SignatureDoesNotMatch</Code></Error>".to_vec());
    }
    let key = uri.path().trim_start_matches('/').to_string();
    assert!(key.starts_with("bucket-rustmail/"), "estilo ruta: {key}");
    let get_q = |k: &str| qs.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
    match method {
        HMethod::PUT if get_q("partNumber").is_some() => {
            let n: u32 = get_q("partNumber").unwrap().parse().unwrap();
            m.uploads.lock().unwrap().get_mut(&get_q("uploadId").unwrap()).unwrap().insert(n, body.to_vec());
            Response::builder().header("etag", format!("\"etag{n}\"")).body(axum::body::Body::empty()).unwrap()
        }
        HMethod::PUT => {
            m.objects.lock().unwrap().insert(key, body.to_vec());
            resp(200, vec![])
        }
        HMethod::POST if get_q("uploads").is_some() => {
            let id = format!("up{}", m.uploads.lock().unwrap().len() + 1);
            m.uploads.lock().unwrap().insert(id.clone(), BTreeMap::new());
            resp(200, format!("<InitiateMultipartUploadResult><UploadId>{id}</UploadId></InitiateMultipartUploadResult>").into_bytes())
        }
        HMethod::POST if get_q("uploadId").is_some() => {
            let parts = m.uploads.lock().unwrap().remove(&get_q("uploadId").unwrap()).unwrap();
            let xml = String::from_utf8_lossy(&body).to_string();
            assert_eq!(xml.matches("<Part>").count(), parts.len());
            let all: Vec<u8> = parts.into_values().flatten().collect();
            m.objects.lock().unwrap().insert(key, all);
            resp(200, b"<CompleteMultipartUploadResult/>".to_vec())
        }
        HMethod::GET => match m.objects.lock().unwrap().get(&key) {
            None => resp(404, b"<Error><Code>NoSuchKey</Code></Error>".to_vec()),
            Some(data) => match range.strip_prefix("bytes=").and_then(|r| r.split_once('-')) {
                Some((a, z)) => {
                    let a: usize = a.parse().unwrap();
                    let z: usize = z.parse::<usize>().unwrap().min(data.len() - 1);
                    Response::builder().status(StatusCode::PARTIAL_CONTENT).body(axum::body::Body::from(data[a..=z].to_vec())).unwrap()
                }
                None => resp(200, data.clone()),
            },
        },
        HMethod::DELETE => {
            m.objects.lock().unwrap().remove(&key);
            resp(204, vec![])
        }
        _ => resp(405, vec![]),
    }
}

#[tokio::test]
async fn s3_backend_against_mock() {
    let app = start().await;
    let b = &app.base;
    let (ana, _, _) = app.clients().await;
    let mock = S3Mock::default();
    let router = Router::new().fallback(s3_handler).layer(axum::extract::DefaultBodyLimit::disable()).with_state(mock.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let s3_addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let s3 = json!({"endpoint": format!("http://{s3_addr}"), "region": "auto", "bucket": "bucket-rustmail", "access_key": "CLAVE", "secret_key": "SECRETO", "prefix": "rustmail/", "path_style": true});

    // Test connection: with the right key it works; with another, a readable error. Nothing is left written.
    let (st, v) = post(&ana, format!("{b}/admin/drive/storage/test"), json!({"s3": s3})).await;
    assert_eq!((st, v["ok"].as_bool()), (200, Some(true)), "{v}");
    let mut bad = s3.clone();
    bad["access_key"] = json!("OTRA");
    let (_, v) = post(&ana, format!("{b}/admin/drive/storage/test"), json!({"s3": bad})).await;
    assert_eq!(v["ok"], false);
    assert!(v["error"].as_str().unwrap().contains("InvalidAccessKeyId"), "{v}");
    assert!(mock.objects.lock().unwrap().is_empty());

    // What was uploaded to disk before is still served after switching to S3.
    let local = upload_ok(&ana, b, None, "local.txt", "text/plain", b"en disco".to_vec()).await;
    let (st, v) = call(&ana, Method::PUT, format!("{b}/admin/drive/storage"), Some(json!({"backend": "s3", "s3": s3}))).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["settings"]["s3"]["has_secret"], true);
    assert!(v["settings"]["s3"].get("secret_key").is_none(), "the secret is never returned");
    // Saving without a secret keeps the previous one.
    let mut no_secret = s3.clone();
    no_secret["secret_key"] = json!("");
    let (st, _) =
        call(&ana, Method::PUT, format!("{b}/admin/drive/storage"), Some(json!({"backend": "s3", "s3": no_secret, "dedupe": true}))).await;
    assert_eq!(st, 200);

    let small = upload_ok(&ana, b, None, "nube.txt", "text/plain", b"en la nube".to_vec()).await;
    {
        let objs = mock.objects.lock().unwrap();
        assert_eq!(objs.len(), 1);
        let k = objs.keys().next().unwrap();
        assert!(k.starts_with("bucket-rustmail/rustmail/drive/"), "{k}");
    }
    let sid = small["id"].as_str().unwrap();
    assert_eq!(ana.get(format!("{b}/drive/items/{sid}/content")).send().await.unwrap().text().await.unwrap(), "en la nube");
    let r = ana.get(format!("{b}/drive/items/{sid}/content")).header("range", "bytes=3-5").send().await.unwrap();
    assert_eq!(r.status(), 206);
    assert_eq!(r.text().await.unwrap(), "la ");
    let lid = local["id"].as_str().unwrap();
    assert_eq!(ana.get(format!("{b}/drive/items/{lid}/content")).send().await.unwrap().text().await.unwrap(), "en disco");

    // Large file: multipart upload (2 parts of 8 MiB + the rest).
    let big: Vec<u8> = (0..(17 * 1024 * 1024 + 123)).map(|i: usize| (i % 253) as u8).collect();
    let item = upload_ok(&ana, b, None, "grande.bin", "application/octet-stream", big.clone()).await;
    assert!(mock.requests.lock().unwrap().iter().any(|r| r.contains("?uploads")), "it used multipart");
    let got = ana.get(format!("{b}/drive/items/{}/content", item["id"].as_str().unwrap())).send().await.unwrap().bytes().await.unwrap();
    assert_eq!(got.len(), big.len());
    assert!(got.to_vec() == big);

    // Deduplication: the same content is stored once; deleting one leaves the other.
    let dup = upload_ok(&ana, b, None, "nube-2.txt", "text/plain", b"en la nube".to_vec()).await;
    assert_eq!(mock.objects.lock().unwrap().len(), 2, "nube.txt and grande.bin; the identical copy takes no space");
    call(&ana, Method::DELETE, format!("{b}/drive/items/{sid}"), None).await;
    assert_eq!(
        ana.get(format!("{b}/drive/items/{}/content", dup["id"].as_str().unwrap())).send().await.unwrap().text().await.unwrap(),
        "en la nube"
    );
    call(&ana, Method::DELETE, format!("{b}/drive/items/{}", dup["id"].as_str().unwrap()), None).await;
    call(&ana, Method::DELETE, format!("{b}/drive/items/{}", item["id"].as_str().unwrap()), None).await;
    assert!(mock.objects.lock().unwrap().is_empty(), "deleting forever deletes the object");
    // Settings: the secret only shows as "configured" and the keys API doesn't touch them.
    let s = get(&ana, format!("{b}/admin/drive/storage")).await;
    assert_eq!(s["settings"]["backend"], "s3");
    assert_eq!(s["settings"]["dedupe"], true);
}

// ---------- API keys and MCP ----------

async fn mcp(app: &App, token: &str, id: i64, name: &str, args: Value) -> Value {
    let body = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": args}});
    let r = reqwest::Client::new().post(format!("http://{}/mcp", app.addr)).bearer_auth(token).json(&body).send().await.unwrap();
    assert_eq!(r.status(), 200);
    r.json::<Value>().await.unwrap()["result"].clone()
}

#[tokio::test]
async fn api_keys_scopes_and_mcp_tools() {
    let app = start().await;
    let b = &app.base;
    let (_, write) = apikeys::create(&app.db, &app.bruno.id, "w", Scope::Write, None).await.unwrap();
    let (_, read) = apikeys::create(&app.db, &app.bruno.id, "r", Scope::Read, None).await.unwrap();
    let (_, admin) = apikeys::create(&app.db, &app.ana.id, "a", Scope::Admin, None).await.unwrap();
    let c = reqwest::Client::new();
    assert_eq!(c.get(format!("{b}/drive/items")).bearer_auth(&read).send().await.unwrap().status(), 200);
    assert_eq!(c.post(format!("{b}/drive/folders")).bearer_auth(&read).json(&json!({"name": "x"})).send().await.unwrap().status(), 403);
    assert_eq!(c.post(format!("{b}/drive/folders")).bearer_auth(&write).json(&json!({"name": "x"})).send().await.unwrap().status(), 200);
    assert_eq!(
        c.get(format!("{b}/admin/drive/storage")).bearer_auth(&admin).send().await.unwrap().status(),
        403,
        "storage secrets only from the web"
    );
    assert_eq!(c.get(format!("{b}/admin/drive/usage")).bearer_auth(&admin).send().await.unwrap().status(), 200);
    assert_eq!(c.get(format!("{b}/drive/items")).send().await.unwrap().status(), 401);

    // tools/list: Drive tools with their scope.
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
    for (name, ro) in [
        ("drive_list", true),
        ("drive_search", true),
        ("drive_get", true),
        ("drive_create_folder", false),
        ("drive_upload", false),
        ("drive_move", false),
        ("drive_share", false),
        ("drive_trash", false),
    ] {
        let t = tools.iter().find(|t| t["name"] == name).unwrap_or_else(|| panic!("missing {name}"));
        assert_eq!(t["annotations"]["readOnlyHint"], ro, "{name}");
    }

    let v = mcp(&app, &write, 2, "drive_create_folder", json!({"name": "Informes"})).await;
    assert_eq!(v["isError"], false, "{v}");
    let folder_id = v["structuredContent"]["item"]["id"].as_str().unwrap().to_string();
    let data = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, "Ventas de noviembre: +18 %");
    let v = mcp(&app, &write, 3, "drive_upload", json!({"name": "resumen.txt", "data_base64": data})).await;
    assert_eq!(v["isError"], false, "{v}");
    let fid = v["structuredContent"]["item"]["id"].as_str().unwrap().to_string();
    let v = mcp(&app, &read, 4, "drive_get", json!({"id": fid})).await;
    assert_eq!(v["structuredContent"]["text"], "Ventas de noviembre: +18 %");
    let v = mcp(&app, &read, 5, "drive_search", json!({"q": "resumen", "type": "text"})).await;
    assert_eq!(v["structuredContent"]["items"].as_array().unwrap().len(), 1);
    let v = mcp(&app, &write, 6, "drive_move", json!({"ids": [fid], "parent_id": folder_id})).await;
    assert_eq!(v["structuredContent"]["done"], 1, "{v}");
    let v = mcp(&app, &read, 7, "drive_list", json!({"folder_id": folder_id})).await;
    assert_eq!(v["structuredContent"]["items"][0]["name"], "resumen.txt");
    let v = mcp(&app, &write, 8, "drive_share", json!({"id": fid, "email": "carla@rustmail.test", "role": "editor", "link": "org"})).await;
    assert_eq!(v["isError"], false, "{v}");
    assert!(v["structuredContent"]["link"]["url"].as_str().unwrap().starts_with("http://rustmail.test/d/"));
    assert!(Drive::new(app.db.clone(), app.ing.blobs.clone()).can(&app.carla, &fid, Role::Editor).await.unwrap());
    let v = mcp(&app, &read, 9, "drive_upload", json!({"name": "x.txt", "data_base64": data})).await;
    assert_eq!(v["isError"], true, "a read key doesn't upload");
    let v = mcp(&app, &write, 10, "drive_trash", json!({"ids": [fid]})).await;
    assert_eq!(v["structuredContent"]["done"], 1);
    let v = mcp(&app, &read, 11, "drive_list", json!({"view": "trash"})).await;
    assert_eq!(v["structuredContent"]["items"][0]["name"], "resumen.txt");
    let v = mcp(&app, &write, 12, "drive_get", json!({"id": "drv_no_existe"})).await;
    assert_eq!(v["isError"], true);
    // Base64 too large.
    let huge = "A".repeat(15 * 1024 * 1024);
    let r = c.post(format!("{b}/drive/files/base64")).bearer_auth(&write).json(&json!({"name": "x", "data": huge})).send().await.unwrap();
    assert_eq!(r.status(), 413);
}

// ---------- Mail ----------

#[tokio::test]
async fn mail_attachment_to_drive_and_drive_to_compose() {
    let app = start().await;
    let b = &app.base;
    let (ana, bruno, _) = app.clients().await;
    let raw = "From: Cliente <cliente@ejemplo.com>\r\nTo: ana@rustmail.test\r\nSubject: Contrato\r\nMIME-Version: 1.0\r\n\
Content-Type: multipart/mixed; boundary=\"XX\"\r\n\r\n--XX\r\nContent-Type: text/plain\r\n\r\nAdjunto el contrato.\r\n--XX\r\n\
Content-Type: application/pdf; name=\"contrato.pdf\"\r\nContent-Disposition: attachment; filename=\"contrato.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERi0xLjQgY29udHJhdG8=\r\n--XX--\r\n";
    let key = app.ing.blobs.put(raw.as_bytes()).await.unwrap();
    app.queue
        .enqueue(
            INBOUND_JOB,
            &InboundJob {
                blob_key: key,
                size: raw.len(),
                remote_ip: "192.0.2.1".into(),
                helo: "x".into(),
                envelope_from: "cliente@ejemplo.com".into(),
                recipients: vec![InboundRecipient { address: "ana@rustmail.test".into(), mailbox_id: app.ana.mailbox_id.clone() }],
                received_at: util::now(),
                trusted: false,
            },
        )
        .await
        .unwrap();
    while ingest::run_once(&app.queue, &app.ing).await.unwrap() {}
    let msg_id: String =
        sqlx::query_scalar("SELECT id FROM messages WHERE mailbox_id = $1").bind(&app.ana.mailbox_id).fetch_one(&app.db).await.unwrap();

    let dest = folder(&ana, b, None, "Del correo").await;
    let (st, v) = post(&ana, format!("{b}/drive/from-mail"), json!({"message_id": msg_id, "index": 0, "parent_id": dest})).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["item"]["name"], "contrato.pdf");
    assert_eq!(v["item"]["mime"], "application/pdf");
    let fid = v["item"]["id"].as_str().unwrap().to_string();
    assert_eq!(
        ana.get(format!("{b}/drive/items/{fid}/content")).send().await.unwrap().bytes().await.unwrap().to_vec(),
        b"%PDF-1.4 contrato".to_vec()
    );
    let (st, _) = post(&bruno, format!("{b}/drive/from-mail"), json!({"message_id": msg_id, "index": 0})).await;
    assert_eq!(st, 404, "not someone else's email");
    let (st, _) = post(&ana, format!("{b}/drive/from-mail"), json!({"message_id": msg_id, "index": 5})).await;
    assert_eq!(st, 404);

    // From Drive to Compose: copy as an attachment.
    let (st, v) = post(&ana, format!("{b}/drive/items/{fid}/mail-upload"), json!({})).await;
    assert_eq!(st, 200, "{v}");
    let up = v["upload"]["id"].as_str().unwrap();
    assert_eq!(v["upload"]["filename"], "contrato.pdf");
    let r = ana.get(format!("{b}/mail/uploads/{up}")).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(r.bytes().await.unwrap().to_vec(), b"%PDF-1.4 contrato".to_vec());
    // Too large for an email (test limit: 1 MB).
    let big = upload_ok(&ana, b, None, "grande.bin", "application/octet-stream", vec![0; 1024 * 1024 + 1]).await;
    let (st, v) = post(&ana, format!("{b}/drive/items/{}/mail-upload", big["id"].as_str().unwrap()), json!({})).await;
    assert_eq!(st, 413);
    assert!(v["error"].as_str().unwrap().contains("link"));
}

// ---------- Legacy MIME types (Órbita -> RustMail) ----------

/// Native documents with the pre-rename MIME type (`application/vnd.orbita.*`) are still readable.
/// (The SQLite-era data migration 0024 that rewrote them is gone: the PostgreSQL schema starts fresh.)
#[tokio::test]
async fn legacy_native_mime_is_readable() {
    let app = start().await;
    let d = app.drive();
    let doc = d.create_document(&app.ana, None, Kind::Doc, "Antiguo", &json!({"blocks": []})).await.unwrap();
    sqlx::query("UPDATE drive_items SET mime = 'application/vnd.orbita.doc+json' WHERE id = $1")
        .bind(&doc.id)
        .execute(&app.db)
        .await
        .unwrap();
    sqlx::query("UPDATE drive_versions SET mime = 'application/vnd.orbita.doc+json' WHERE item_id = $1")
        .bind(&doc.id)
        .execute(&app.db)
        .await
        .unwrap();
    assert!(d.read_document(&app.ana, &doc.id).await.is_ok());
}

// ---------- Internal API for native documents ----------

#[tokio::test]
async fn native_documents_internal_api() {
    let app = start().await;
    let d = app.drive();
    let doc = d.create_document(&app.ana, None, Kind::Doc, "Acta", &json!({"blocks": [{"type": "p", "text": "Hola"}]})).await.unwrap();
    assert_eq!((doc.kind.as_str(), doc.version, doc.mime.as_str()), ("doc", 1, "application/vnd.rustmail.doc+json"));
    let r = d.read_document(&app.ana, &doc.id).await.unwrap();
    assert_eq!(r.content["blocks"][0]["text"], "Hola");
    let v2 = d.write_document(&app.ana, &doc.id, &json!({"blocks": []}), Some(1)).await.unwrap();
    assert_eq!(v2.version, 2);
    assert!(matches!(d.write_document(&app.ana, &doc.id, &json!({}), Some(1)).await, Err(DriveError::Conflict(_))));
    // Permissions: Bruno doesn't see it; as a commenter he reads it but can't write it.
    assert!(!d.can(&app.bruno, &doc.id, Role::Viewer).await.unwrap());
    assert!(matches!(d.read_document(&app.bruno, &doc.id).await, Err(DriveError::NotFound)));
    d.share(&app.ana, &doc.id, "bruno@rustmail.test", "commenter").await.unwrap();
    assert!(d.can(&app.bruno, &doc.id, Role::Commenter).await.unwrap());
    assert!(!d.can(&app.bruno, &doc.id, Role::Editor).await.unwrap());
    assert!(d.read_document(&app.bruno, &doc.id).await.is_ok());
    assert!(matches!(d.write_document(&app.bruno, &doc.id, &json!({}), None).await, Err(DriveError::Forbidden(_))));
    assert_eq!(d.role_of(&app.ana.id, &doc.id).await.unwrap(), Some(Role::Owner));
    // A spreadsheet and a presentation; a regular file isn't a document.
    let sheet = d.create_document(&app.ana, None, Kind::Sheet, "Cuentas", &json!({"cells": {}})).await.unwrap();
    assert_eq!(sheet.kind, "sheet");
    assert!(d.create_document(&app.ana, None, Kind::File, "x", &json!({})).await.is_err());
    let f = d.create_file(&app.ana, None, "a.txt", None, Kind::File, rustmail::blob::once(b"hola".to_vec()), Some(4)).await.unwrap();
    assert!(matches!(d.read_document(&app.ana, &f.id).await, Err(DriveError::Invalid(_))));
    // The documents show up in Drive and can be searched by type.
    let found = d.search(&app.ana, &rustmail::drive::SearchQuery { kind: Some("doc".into()), ..Default::default() }).await.unwrap();
    assert_eq!(found.len(), 1);
    // Carla, without access, doesn't even know it exists.
    assert!(matches!(d.access(&app.carla, &doc.id, Role::Viewer).await, Err(DriveError::NotFound)));
}
