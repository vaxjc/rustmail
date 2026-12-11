//! Signatures with images and HTML: upload images (PNG/JPEG/GIF/WebP; SVG, HTML and fake magic numbers →
//! 415; over 1 MB → 413), serve them only to their owner, API key scopes, HTML sanitizing
//! with the signatures profile, `data:` images turned into stored images, orphan cleanup and,
//! when sending, images embedded as `multipart/related` with `Content-ID` (no remote URLs), which the
//! web app shows in the sent and received message, with a verifiable DKIM signature.

use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use mail_auth::{
    DkimResult, MessageAuthenticator, Parameters, ResolverCache, Txt,
    common::{parse::TxtRecordParser, verify::DomainKey},
};
use reqwest::{Client, StatusCode, header, multipart};
use rustmail::{
    api::{self, AppState, HttpConfig},
    apikeys::{self, Scope},
    auth::NoAuth,
    blob::{BlobStore, FsBlobStore},
    db::{self, Db},
    direct_send::dkim,
    events::Events,
    ingest::{self, Ingestor},
    queue::Queue,
    users::{self, User},
};
use serde_json::{Value, json};
use std::{
    borrow::Borrow,
    collections::HashMap,
    hash::Hash,
    io::Cursor,
    sync::{Arc, Mutex},
    time::Instant,
};

struct App {
    base: String,
    db: Db,
    ing: Ingestor,
    queue: Queue,
    ana: User,
    _dir: (tempfile::TempDir, rustmail::db::testing::TestDb),
}

async fn start() -> App {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let dir = tempfile::tempdir().unwrap();
    let tdb = db::testing::new().await;
    let db = tdb.pool.clone();
    let ana = users::create_user(&db, "ana@rustmail.test", "Ana Ruiz", "clave-segura-1").await.unwrap();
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
            max_message_bytes: 10 * 1024 * 1024,
            cloudflare_api: "http://127.0.0.1:9".into(),
        },
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, api::router(state)).await.unwrap() });
    App { base: format!("http://{addr}/api"), db, ing, queue, ana, _dir: (dir, tdb) }
}

impl App {
    async fn login(&self, email: &str, password: &str) -> Client {
        let c = Client::builder().cookie_store(true).build().unwrap();
        let r = c.post(format!("{}/auth/login", self.base)).json(&json!({"email": email, "password": password})).send().await.unwrap();
        assert_eq!(r.status(), 200, "login {email}");
        c
    }
    /// Absolute URL of an `/api/...` route.
    fn abs(&self, path: &str) -> String {
        format!("{}{}", self.base.trim_end_matches("/api"), path)
    }
    async fn images(&self) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM signature_images").fetch_one(&self.db).await.unwrap()
    }
}

fn encode(img: DynamicImage, fmt: ImageFormat) -> Vec<u8> {
    let mut out = Vec::new();
    img.write_to(&mut Cursor::new(&mut out), fmt).unwrap();
    out
}

fn photo(w: u32, h: u32) -> DynamicImage {
    DynamicImage::ImageRgba8(RgbaImage::from_fn(w, h, |x, y| Rgba([(x % 256) as u8, (y % 256) as u8, 90, 255])))
}

fn png(w: u32, h: u32) -> Vec<u8> {
    encode(photo(w, h), ImageFormat::Png)
}

const GIF: &[u8] = b"GIF89a\x10\x00\x08\x00\x80\x00\x00\xff\xff\xff\x00\x00\x00!\xf9\x04\x00\x00\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;";

async fn upload(c: &Client, b: &str, ct: &str, data: Vec<u8>) -> (StatusCode, Value) {
    let r = c.post(format!("{b}/mail/signature-images")).header(header::CONTENT_TYPE, ct).body(data).send().await.unwrap();
    (r.status(), r.json().await.unwrap_or(Value::Null))
}

async fn call(c: &Client, m: reqwest::Method, url: String, body: Option<Value>) -> (StatusCode, Value) {
    let mut r = c.request(m, url);
    if let Some(b) = body {
        r = r.json(&b);
    }
    let r = r.send().await.unwrap();
    (r.status(), r.json().await.unwrap_or(Value::Null))
}

#[tokio::test]
async fn upload_validate_serve_and_ownership() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;

    // No session: 401.
    assert_eq!(upload(&Client::new(), b, "image/png", png(10, 10)).await.0, 401);
    assert_eq!(Client::new().get(format!("{b}/mail/signature-images")).send().await.unwrap().status(), 401);

    // Wide PNG: scaled down to 600 px wide keeping the aspect ratio.
    let (st, v) = upload(&ana, b, "image/png", png(1200, 300)).await;
    assert_eq!(st, 200, "{v}");
    let img = &v["image"];
    assert_eq!((img["width"].as_i64(), img["height"].as_i64(), img["content_type"].as_str()), (Some(600), Some(150), Some("image/png")));
    let id = img["id"].as_str().unwrap().to_string();
    let url = img["url"].as_str().unwrap().to_string();
    assert_eq!(url, format!("/api/mail/signature-images/{id}"));

    // JPEG via multipart and GIF as is.
    let jpeg = encode(DynamicImage::ImageRgb8(photo(40, 20).to_rgb8()), ImageFormat::Jpeg);
    let form = multipart::Form::new().part("file", multipart::Part::bytes(jpeg).file_name("logo.jpg"));
    let r = ana.post(format!("{b}/mail/signature-images")).multipart(form).send().await.unwrap();
    assert_eq!(r.status(), 200);
    let (st, v) = upload(&ana, b, "image/gif", GIF.to_vec()).await;
    assert_eq!((st, v["image"]["content_type"].as_str()), (StatusCode::OK, Some("image/gif")), "{v}");

    // Rejections based on the content, not the header.
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" onload="alert(1)"/>"#.to_vec();
    assert_eq!(upload(&ana, b, "image/svg+xml", svg.clone()).await.0, 415);
    assert_eq!(upload(&ana, b, "image/png", svg).await.0, 415, "SVG disguised as PNG");
    assert_eq!(upload(&ana, b, "image/png", b"<html><script>alert(1)</script></html>".to_vec()).await.0, 415);
    assert_eq!(upload(&ana, b, "image/jpeg", b"hola, no soy una imagen".to_vec()).await.0, 415, "fake magic numbers");
    let mut big = png(16, 16);
    big.resize(1024 * 1024 + 10, 0);
    assert_eq!(upload(&ana, b, "image/png", big).await.0, 413);
    let mut huge = png(16, 16);
    huge.resize(3 * 1024 * 1024, 0);
    assert_eq!(upload(&ana, b, "image/png", huge).await.0, 413, "exceeds the body limit");

    // Serving it: only to its owner, with the security headers.
    let r = ana.get(app.abs(&url)).send().await.unwrap();
    assert_eq!(r.status(), 200);
    let h = r.headers().clone();
    assert_eq!(h[header::CONTENT_TYPE], "image/png");
    assert_eq!(h["x-content-type-options"], "nosniff");
    assert!(h[header::CONTENT_SECURITY_POLICY].to_str().unwrap().contains("sandbox"));
    assert!(h[header::CACHE_CONTROL].to_str().unwrap().starts_with("private"));
    let etag = h[header::ETAG].to_str().unwrap().to_string();
    let got = image::load_from_memory(&r.bytes().await.unwrap()).unwrap();
    assert_eq!((got.width(), got.height()), (600, 150));
    assert_eq!(ana.get(app.abs(&url)).header(header::IF_NONE_MATCH, &etag).send().await.unwrap().status(), 304);
    assert_eq!(bruno.get(app.abs(&url)).send().await.unwrap().status(), 404, "another user doesn't see it");
    assert_eq!(call(&bruno, reqwest::Method::DELETE, app.abs(&url), None).await.0, 404, "nor delete it");
    assert_eq!(Client::new().get(app.abs(&url)).send().await.unwrap().status(), 401);
    let (_, list) = call(&bruno, reqwest::Method::GET, format!("{b}/mail/signature-images"), None).await;
    assert_eq!(list["images"].as_array().unwrap().len(), 0);
    let (_, list) = call(&ana, reqwest::Method::GET, format!("{b}/mail/signature-images"), None).await;
    assert_eq!(list["images"].as_array().unwrap().len(), 3);

    // API keys: `read` views, `write` uploads and deletes.
    let (_, read) = apikeys::create(&app.db, &app.ana.id, "r", Scope::Read, None).await.unwrap();
    let (_, write) = apikeys::create(&app.db, &app.ana.id, "w", Scope::Write, None).await.unwrap();
    let api = Client::new();
    assert_eq!(api.get(app.abs(&url)).bearer_auth(&read).send().await.unwrap().status(), 200);
    let r = api
        .post(format!("{b}/mail/signature-images"))
        .bearer_auth(&read)
        .header(header::CONTENT_TYPE, "image/png")
        .body(png(8, 8))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    assert_eq!(api.delete(app.abs(&url)).bearer_auth(&read).send().await.unwrap().status(), 403);
    let r = api
        .post(format!("{b}/mail/signature-images"))
        .bearer_auth(&write)
        .header(header::CONTENT_TYPE, "image/png")
        .body(png(8, 8))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);

    // Delete: the blob and the row disappear.
    assert_eq!(api.delete(app.abs(&url)).bearer_auth(&write).send().await.unwrap().status(), 200);
    assert_eq!(ana.get(app.abs(&url)).send().await.unwrap().status(), 404);
}

#[tokio::test]
async fn signature_html_is_sanitized_and_images_are_collected() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    let (_, v) = upload(&ana, b, "image/png", png(120, 40)).await;
    let logo = v["image"]["url"].as_str().unwrap().to_string();

    // Signature from a generator: table, inline styles, own image, external image and an embedded `data:` one,
    // and everything dangerous that could slip in.
    use base64::Engine;
    let data_uri = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png(30, 30)));
    let html = format!(
        concat!(
            r#"<style>td{{background:url(https://t.test/x)}}</style><script>alert(1)</script>"#,
            r#"<table cellpadding="0" style="border-collapse:collapse;font-family:Arial"><tr>"#,
            r#"<td style="padding:4px;background-image:url(https://t.test/bg.png);width:expression(alert(1))"><a href="https://empresa.test"><img src="{logo}" width="120" alt="Empresa"></a></td>"#,
            r#"<td style="color:#333;font-size:12px"><b>Ana</b> <img src="{data}" alt="icono"> <img src="https://cdn.empresa.test/b.png" onerror="alert(2)">"#,
            r#"<a href="javascript:alert(3)">x</a><iframe src="https://t.test"></iframe></td></tr></table>"#,
        ),
        logo = logo,
        data = data_uri
    );
    let (st, v) = call(&ana, reqwest::Method::POST, format!("{b}/mail/signatures"), Some(json!({"name": "Trabajo", "html": html}))).await;
    assert_eq!(st, 200, "{v}");
    let saved = v["signature"]["html"].as_str().unwrap().to_string();
    for bad in ["<style", "<script", "alert", "url(", "expression", "javascript:", "<iframe", "onerror", "t.test", "data:"] {
        assert!(!saved.contains(bad), "{bad} en {saved}");
    }
    for good in [
        "<table",
        "border-collapse:collapse",
        "padding:4px",
        "color:#333",
        "font-size:12px",
        &logo,
        "https://cdn.empresa.test/b.png",
        "https://empresa.test",
    ] {
        assert!(saved.contains(good), "falta {good} en {saved}");
    }
    assert_eq!(v["warnings"].as_array().unwrap().len(), 1, "warning about the external image: {v}");
    assert!(v["warnings"][0].as_str().unwrap().contains("External images may not show"));
    // The `data:` image is now a signature image.
    assert_eq!(app.images().await, 2);
    let sig_id = v["signature"]["id"].as_str().unwrap().to_string();

    // Bruno can't use one of Ana's images in his signature.
    let (st, v) = call(
        &bruno,
        reqwest::Method::POST,
        format!("{b}/mail/signatures"),
        Some(json!({"name": "x", "html": format!(r#"<img src="{logo}">"#)})),
    )
    .await;
    assert_eq!(st, 400, "{v}");

    // Deleting an image used by a signature: 409.
    assert_eq!(call(&ana, reqwest::Method::DELETE, app.abs(&logo), None).await.0, 409);

    // Editing the signature to remove the images: they're deleted (nothing else uses them).
    let (st, _) = call(&ana, reqwest::Method::PATCH, format!("{b}/mail/signatures/{sig_id}"), Some(json!({"html": "<b>Ana</b>"}))).await;
    assert_eq!(st, 200);
    assert_eq!(app.images().await, 0, "orphaned images deleted on edit");
    assert_eq!(ana.get(app.abs(&logo)).send().await.unwrap().status(), 404);

    // Deleting the signature deletes its images, except those used by another signature or a draft.
    let (_, v) = upload(&ana, b, "image/png", png(20, 20)).await;
    let a = v["image"]["url"].as_str().unwrap().to_string();
    let (_, v) = upload(&ana, b, "image/png", png(21, 21)).await;
    let shared = v["image"]["url"].as_str().unwrap().to_string();
    let (_, s1) = call(
        &ana,
        reqwest::Method::POST,
        format!("{b}/mail/signatures"),
        Some(json!({"name": "A", "html": format!(r#"<img src="{a}"><img src="{shared}">"#)})),
    )
    .await;
    let (_, _) = call(
        &ana,
        reqwest::Method::POST,
        format!("{b}/mail/drafts"),
        Some(json!({"to": ["bruno@rustmail.test"], "html": format!(r#"<p>hola</p><img src="{shared}">"#), "text": "hola"})),
    )
    .await;
    assert_eq!(app.images().await, 2);
    let s1 = s1["signature"]["id"].as_str().unwrap();
    assert_eq!(call(&ana, reqwest::Method::DELETE, format!("{b}/mail/signatures/{s1}"), None).await.0, 200);
    assert_eq!(app.images().await, 1, "the one used by a draft is kept");
    assert_eq!(ana.get(app.abs(&shared)).send().await.unwrap().status(), 200);
}

// ---------- DKIM: TXT cache to verify without DNS (as in tests/direct_send.rs) ----------

struct TxtCache(Mutex<HashMap<String, Txt>>);

impl ResolverCache<String, Txt> for TxtCache {
    fn get<Q>(&self, name: &Q) -> Option<Txt>
    where
        String: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.0.lock().unwrap().get(name).cloned()
    }
    fn remove<Q>(&self, name: &Q) -> Option<Txt>
    where
        String: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.0.lock().unwrap().remove(name)
    }
    fn insert(&self, key: String, value: Txt, _: Instant) {
        self.0.lock().unwrap().insert(key, value);
    }
}

async fn verify_dkim(db: &Db, raw: &[u8]) -> Vec<String> {
    let cache = TxtCache(Mutex::default());
    for k in dkim::list(db).await.unwrap() {
        let key = DomainKey::parse(k.dns_value().as_bytes()).unwrap();
        cache.0.lock().unwrap().insert(format!("{}.", k.dns_host()), Txt::DomainKey(Arc::new(key)));
    }
    let auth = MessageAuthenticator::new_cloudflare().unwrap();
    let msg = mail_auth::AuthenticatedMessage::parse(raw).unwrap();
    let out = auth.verify_dkim(Parameters::new(&msg).with_txt_cache(&cache)).await;
    out.iter().map(|o| if matches!(o.result(), DkimResult::Pass) { "pass".to_string() } else { format!("{:?}", o.result()) }).collect()
}

#[tokio::test]
async fn send_embeds_signature_images_as_related_parts() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    let logo_bytes = png(64, 32);
    let (_, v) = upload(&ana, b, "image/png", logo_bytes).await;
    let logo = v["image"]["url"].as_str().unwrap().to_string();
    let logo_id = v["image"]["id"].as_str().unwrap().to_string();
    let (_, sig) = call(&ana, reqwest::Method::POST, format!("{b}/mail/signatures"), Some(json!({"name": "T", "html": format!(r#"<table><tr><td><img src="{logo}" alt="Logo" width="64"></td><td>Ana</td></tr></table>"#)}))).await;
    let sig_html = sig["signature"]["html"].as_str().unwrap().to_string();

    // Sending with "Undo" (draft → send with delay 0), as the web app does.
    let body = format!(r#"<div>Hola Bruno</div><div><br></div><div data-rustmail-signature="1">--&nbsp;<br>{sig_html}</div>"#);
    let (st, d) = call(
        &ana,
        reqwest::Method::POST,
        format!("{b}/mail/drafts"),
        Some(json!({"to": ["bruno@rustmail.test"], "subject": "Con firma", "html": body, "text": "Hola Bruno\n\n-- \nAna"})),
    )
    .await;
    assert_eq!(st, 200, "{d}");
    let draft_id = d["draft"]["id"].as_str().or(d["id"].as_str()).unwrap().to_string();
    let (st, v) = call(&ana, reqwest::Method::POST, format!("{b}/mail/drafts/{draft_id}/send"), Some(json!({"delay_seconds": 0}))).await;
    assert_eq!(st, 200, "{v}");

    // The sent MIME: multipart/related with the inline image and `cid:`; no internal or remote URL.
    let (msg_id, key): (String, String) = sqlx::query_as("SELECT id, blob_key FROM messages WHERE folder = 'sent' AND mailbox_id = $1")
        .bind(&app.ana.mailbox_id)
        .fetch_one(&app.db)
        .await
        .unwrap();
    let raw = app.ing.blobs.get(&key).await.unwrap();
    let text = String::from_utf8_lossy(&raw).to_string();
    assert!(text.contains("multipart/related"), "{text}");
    assert!(text.contains("multipart/alternative"));
    assert!(text.contains(&format!("Content-ID: <{logo_id}.")), "{text}");
    assert!(text.to_ascii_lowercase().contains("content-disposition: inline"));
    assert!(!text.contains("/api/mail/signature-images"), "no internal URL: {text}");
    assert!(!text.contains("http://rustmail.test"), "no remote URL");
    let parsed = mail_parser::MessageParser::default().parse(&raw).unwrap();
    let html = parsed.body_html(0).unwrap().to_string();
    assert!(html.contains(&format!("src=\"cid:{logo_id}.")), "{html}");
    let part = parsed
        .parts
        .iter()
        .find(|p| mail_parser::MimeHeaders::content_id(*p).is_some_and(|c| c.starts_with(&logo_id)))
        .expect("inline part");
    let img = image::load_from_memory(part.contents()).unwrap();
    assert_eq!((img.width(), img.height()), (64, 32));

    // The copy in Sent shows the image (served from the MIME) and no "attachments".
    let thread: String = sqlx::query_scalar("SELECT thread_id FROM messages WHERE id = $1").bind(&msg_id).fetch_one(&app.db).await.unwrap();
    let (_, t) = call(&ana, reqwest::Method::GET, format!("{b}/mail/threads/{thread}"), None).await;
    let m = &t["messages"][0];
    let shown = m["html_body"].as_str().unwrap();
    let prefix = format!("/api/mail/messages/{msg_id}/inline/");
    let at = shown.find(&prefix).unwrap_or_else(|| panic!("{shown}"));
    let src: String = shown[at..].chars().take_while(|c| *c != '"').collect();
    assert_eq!(m["attachments"].as_array().unwrap().len(), 0, "{m}");
    let has_att: bool =
        sqlx::query_scalar("SELECT has_attachments FROM messages WHERE id = $1").bind(&msg_id).fetch_one(&app.db).await.unwrap();
    assert!(!has_att);
    let r = ana.get(app.abs(&src.replace("&amp;", "&"))).send().await.unwrap();
    assert_eq!(r.status(), 200, "{src}");
    assert_eq!(r.headers()[header::CONTENT_TYPE], "image/png");
    assert_eq!(r.headers()["x-content-type-options"], "nosniff");
    assert_eq!(bruno.get(app.abs(&src)).send().await.unwrap().status(), 404, "it isn't their message");

    // Bruno receives it (local delivery) and also sees the image.
    while ingest::run_once(&app.queue, &app.ing).await.unwrap() {}
    let bruno_mbx: String =
        sqlx::query_scalar("SELECT mailbox_id FROM users WHERE email = 'bruno@rustmail.test'").fetch_one(&app.db).await.unwrap();
    let (bmsg, bthread): (String, String) = sqlx::query_as("SELECT id, thread_id FROM messages WHERE mailbox_id = $1 AND folder = 'inbox'")
        .bind(&bruno_mbx)
        .fetch_one(&app.db)
        .await
        .unwrap();
    let (_, t) = call(&bruno, reqwest::Method::GET, format!("{b}/mail/threads/{bthread}"), None).await;
    let shown = t["messages"][0]["html_body"].as_str().unwrap().to_string();
    let prefix = format!("/api/mail/messages/{bmsg}/inline/");
    let at = shown.find(&prefix).unwrap_or_else(|| panic!("{shown}"));
    let src: String = shown[at..].chars().take_while(|c| *c != '"').collect();
    assert_eq!(bruno.get(app.abs(&src)).send().await.unwrap().status(), 200);

    // DKIM signs and verifies the message with the embedded parts.
    dkim::ensure_keys(&app.db, "rustmail.test").await.unwrap();
    let signed = dkim::sign(&app.db, &raw).await.unwrap().unwrap();
    let results = verify_dkim(&app.db, &signed).await;
    assert!(!results.is_empty() && results.iter().all(|r| r == "pass"), "DKIM: {results:?}");

    // Another user's images aren't embedded: the `src` stays empty.
    let (st, _) = call(
        &bruno,
        reqwest::Method::POST,
        format!("{b}/mail/send"),
        Some(json!({"to": ["ana@rustmail.test"], "subject": "x", "text": "x", "html": format!(r#"<p>x</p><img src="{logo}">"#)})),
    )
    .await;
    assert_eq!(st, 200);
    let key: String = sqlx::query_scalar("SELECT blob_key FROM messages WHERE folder = 'sent' AND mailbox_id = $1")
        .bind(&bruno_mbx)
        .fetch_one(&app.db)
        .await
        .unwrap();
    let raw = String::from_utf8_lossy(&app.ing.blobs.get(&key).await.unwrap()).to_string();
    assert!(!raw.contains("multipart/related") && !raw.contains("/api/mail/signature-images"), "{raw}");
}
