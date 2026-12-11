//! Fotos de perfil: subir PNG/JPEG/WebP (cuerpo tal cual y multipart), rechazar SVG/HTML/GIF, tamaño,
//! dimensiones y números mágicos falsos, EXIF eliminado al volver a codificar, blob cifrado en reposo,
//! cabeceras al servirla (ETag/304, caché privada, nosniff), acceso solo con sesión de la instalación
//! (otra instalación = otra organización → 401), alcances de las claves de API, CSRF, administración y
//! `avatar_url` en /me, la lista de usuarios, contactos, Drive y el directorio de fotos.

use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use reqwest::{header, multipart, Client, StatusCode};
use rustmail::{
    api::{self, AppState, HttpConfig},
    apikeys::{self, Scope},
    auth::NoAuth,
    blob::{BlobStore, FsBlobStore},
    crypto::{
        self,
        kek::{KeySource, LocalKek},
        keys::{Keyring, MasterKey},
        EncryptedBlobStore,
    },
    db::{self, Db},
    events::Events,
    ingest::Ingestor,
    queue::Queue,
    users::{self, User},
};
use serde_json::{json, Value};
use std::{
    io::Cursor,
    path::PathBuf,
    sync::{Arc, OnceLock},
};

fn master() -> Arc<MasterKey> {
    static M: OnceLock<Arc<MasterKey>> = OnceLock::new();
    M.get_or_init(|| {
        let m = MasterKey::new(Arc::new(LocalKek::generate(KeySource::Env)));
        crypto::install(m.clone());
        m
    })
    .clone()
}

struct App {
    base: String,
    db: Db,
    blob_dir: PathBuf,
    ana: User,
    bruno: User,
    _dir: tempfile::TempDir,
}

/// Instancia completa con el almacén de blobs cifrado (como en producción con el cifrado activado).
async fn start(domain: &str) -> App {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let dir = tempfile::tempdir().unwrap();
    let db = db::connect(&format!("sqlite://{}/t.db?mode=rwc", dir.path().display())).await.unwrap();
    let ana = users::create_user(&db, &format!("ana@{domain}"), "Ana Admin", "clave-segura-1").await.unwrap();
    let bruno = users::create_user(&db, &format!("bruno@{domain}"), "Bruno Ventas", "clave-segura-2").await.unwrap();
    let kr = Keyring::open(&db, master()).await.unwrap();
    let blob_dir = dir.path().join("blobs");
    let blobs: Arc<dyn BlobStore> = EncryptedBlobStore::wrap(Arc::new(FsBlobStore::new(&blob_dir)), kr);
    let events = Events::default();
    let ing = Ingestor::new(db.clone(), blobs, Arc::new(NoAuth), events.clone());
    let state = AppState::new(
        db.clone(),
        ing,
        Queue::new(db.clone()),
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
    App { base: format!("http://{addr}/api"), db, blob_dir, ana, bruno, _dir: dir }
}

impl App {
    async fn login(&self, email: &str, password: &str) -> Client {
        let c = Client::builder().cookie_store(true).build().unwrap();
        let r = c.post(format!("{}/auth/login", self.base)).json(&json!({"email": email, "password": password})).send().await.unwrap();
        assert_eq!(r.status(), 200, "login {email}");
        c
    }
    fn files(&self) -> Vec<PathBuf> {
        fn walk(p: &std::path::Path, out: &mut Vec<PathBuf>) {
            for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
                if e.path().is_dir() { walk(&e.path(), out) } else { out.push(e.path()) }
            }
        }
        let mut out = Vec::new();
        walk(&self.blob_dir.join("avatars"), &mut out);
        out
    }
}

fn encode(img: DynamicImage, fmt: ImageFormat) -> Vec<u8> {
    let mut out = Vec::new();
    img.write_to(&mut Cursor::new(&mut out), fmt).unwrap();
    out
}

fn photo(w: u32, h: u32) -> DynamicImage {
    DynamicImage::ImageRgba8(RgbaImage::from_fn(w, h, |x, y| Rgba([(x % 256) as u8, (y % 256) as u8, 128, 255])))
}

fn png(w: u32, h: u32) -> Vec<u8> {
    encode(photo(w, h), ImageFormat::Png)
}

fn webp(w: u32, h: u32) -> Vec<u8> {
    encode(photo(w, h), ImageFormat::WebP)
}

const GPS: &[u8] = b"GPS-SECRETO-40.4168N-3.7038W";

/// JPEG con un segmento APP1 «Exif» que lleva una marca reconocible.
fn jpeg_with_exif(w: u32, h: u32) -> Vec<u8> {
    let plain = encode(DynamicImage::ImageRgb8(photo(w, h).to_rgb8()), ImageFormat::Jpeg);
    let mut payload = b"Exif\0\0".to_vec();
    payload.extend_from_slice(GPS);
    let len = (payload.len() + 2) as u16;
    let mut out = plain[..2].to_vec(); // SOI
    out.extend_from_slice(&[0xFF, 0xE1]);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&payload);
    out.extend_from_slice(&plain[2..]);
    out
}

async fn put_raw(c: &Client, url: &str, ct: &str, data: Vec<u8>) -> (StatusCode, Value) {
    let r = c.put(url).header(header::CONTENT_TYPE, ct).body(data).send().await.unwrap();
    (r.status(), r.json().await.unwrap_or(Value::Null))
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

#[tokio::test]
async fn upload_validate_serve_and_delete() {
    let app = start("rustmail.test").await;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    let b = &app.base;
    let own = format!("{b}/account/avatar");

    // Sin foto: /me con avatar_url null y la imagen da 404.
    let me: Value = ana.get(format!("{b}/auth/me")).send().await.unwrap().json().await.unwrap();
    assert!(me["user"]["avatar_url"].is_null(), "{me}");
    assert_eq!(bruno.get(format!("{b}/users/{}/avatar", app.ana.id)).send().await.unwrap().status(), 404);

    // PNG tal cual (no cuadrada y grande: se recorta y se reduce a 512).
    let (st, v) = put_raw(&ana, &own, "image/png", png(1200, 800)).await;
    assert_eq!(st, 200, "{v}");
    let url = v["avatar_url"].as_str().unwrap().to_string();
    assert!(url.starts_with(&format!("/api/users/{}/avatar?v=", app.ana.id)), "{url}");
    let me: Value = ana.get(format!("{b}/auth/me")).send().await.unwrap().json().await.unwrap();
    assert_eq!(me["user"]["avatar_url"], url.as_str());
    // También en la respuesta del inicio de sesión.
    let r: Value = Client::new()
        .post(format!("{b}/auth/login"))
        .json(&json!({"email": "ana@rustmail.test", "password": "clave-segura-1"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r["user"]["avatar_url"], url.as_str(), "{r}");

    // Otro usuario de la organización la ve, con las cabeceras correctas.
    let full = format!("http://{}{url}", b.trim_start_matches("http://").trim_end_matches("/api"));
    let r = bruno.get(&full).send().await.unwrap();
    assert_eq!(r.status(), 200);
    let h = r.headers().clone();
    assert_eq!(h[header::CONTENT_TYPE], "image/jpeg");
    assert_eq!(h["x-content-type-options"], "nosniff");
    assert!(h[header::CACHE_CONTROL].to_str().unwrap().starts_with("private"));
    assert!(h[header::CONTENT_DISPOSITION].to_str().unwrap().starts_with("inline"));
    let etag = h[header::ETAG].to_str().unwrap().to_string();
    let body = r.bytes().await.unwrap();
    let img = image::load_from_memory(&body).unwrap();
    assert_eq!((img.width(), img.height()), (512, 512));
    let r = bruno.get(&full).header(header::IF_NONE_MATCH, &etag).send().await.unwrap();
    assert_eq!(r.status(), 304);

    // Guardada en el almacén de blobs, cifrada (nunca en la BD).
    let files = app.files();
    assert_eq!(files.len(), 1);
    assert!(std::fs::read(&files[0]).unwrap().starts_with(b"ORBENC01"), "el blob está cifrado en reposo");

    // JPEG con EXIF: se vuelve a codificar y la marca desaparece. Sustituye la anterior (un solo blob).
    let (st, v) = put_raw(&ana, &own, "image/jpeg", jpeg_with_exif(300, 300)).await;
    assert_eq!(st, 200, "{v}");
    let url2 = v["avatar_url"].as_str().unwrap().to_string();
    assert_ne!(url, url2, "la versión cambia con la foto");
    let body = bruno.get(format!("{b}/users/{}/avatar", app.ana.id)).send().await.unwrap().bytes().await.unwrap();
    assert!(!contains(&body, GPS) && !contains(&body, b"Exif"), "EXIF eliminado");
    assert_eq!(image::load_from_memory(&body).unwrap().width(), 300);
    assert_eq!(app.files().len(), 1, "la foto anterior se borró del almacén");

    // WebP por multipart.
    let form = multipart::Form::new().part("file", multipart::Part::bytes(webp(256, 256)).file_name("yo.webp").mime_str("image/webp").unwrap());
    let r = ana.put(&own).multipart(form).send().await.unwrap();
    assert_eq!(r.status(), 200);

    // Rechazos.
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>"#.to_vec();
    assert_eq!(put_raw(&ana, &own, "image/svg+xml", svg.clone()).await.0, 415);
    assert_eq!(put_raw(&ana, &own, "image/png", svg).await.0, 415, "el Content-Type no decide");
    assert_eq!(put_raw(&ana, &own, "image/png", b"<!doctype html><html><body>hola</body></html>".to_vec()).await.0, 415);
    assert_eq!(put_raw(&ana, &own, "image/gif", b"GIF89a\x01\x00\x01\x00\x80\x00\x00".to_vec()).await.0, 415);
    let mut fake = png(10, 10);
    fake[3] = b'X'; // número mágico roto
    assert_eq!(put_raw(&ana, &own, "image/png", fake).await.0, 415);
    let truncated = png(64, 64)[..40].to_vec();
    assert_eq!(put_raw(&ana, &own, "image/png", truncated).await.0, 400);
    assert_eq!(put_raw(&ana, &own, "image/png", png(2100, 4)).await.0, 400, "más de 2048 px");
    let mut big = png(8, 8);
    big.resize(2 * 1024 * 1024 + 10, 0);
    assert_eq!(put_raw(&ana, &own, "image/png", big).await.0, 413);
    assert_eq!(put_raw(&ana, &own, "image/png", Vec::new()).await.0, 400);
    // Lo rechazado no cambia la foto guardada.
    assert_eq!(app.files().len(), 1);

    // Sin sesión: 401, tanto la imagen como subir.
    let anon = Client::new();
    assert_eq!(anon.get(format!("{b}/users/{}/avatar", app.ana.id)).send().await.unwrap().status(), 401);
    assert_eq!(anon.get(format!("{b}/users/avatars")).send().await.unwrap().status(), 401);
    assert_eq!(put_raw(&anon, &own, "image/png", png(10, 10)).await.0, 401);

    // CSRF: desde otro origen, no.
    let r = ana.put(&own).header(header::ORIGIN, "https://malo.example").header(header::CONTENT_TYPE, "image/png").body(png(10, 10)).send().await.unwrap();
    assert_eq!(r.status(), 403);

    // Directorio de fotos.
    let v: Value = bruno.get(format!("{b}/users/avatars")).send().await.unwrap().json().await.unwrap();
    assert_eq!(v["avatars"].as_array().unwrap().len(), 1);
    assert_eq!(v["avatars"][0]["email"], "ana@rustmail.test");

    // Quitar.
    let r = ana.delete(&own).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(bruno.get(format!("{b}/users/{}/avatar", app.ana.id)).send().await.unwrap().status(), 404);
    assert!(app.files().is_empty(), "blob borrado");
    let me: Value = ana.get(format!("{b}/auth/me")).send().await.unwrap().json().await.unwrap();
    assert!(me["user"]["avatar_url"].is_null());
    assert_eq!(ana.delete(&own).send().await.unwrap().status(), 200, "quitar sin foto no es un error");
}

#[tokio::test]
async fn other_installation_cannot_see_it() {
    let a = start("rustmail.test").await;
    let other = start("otra.test").await;
    let ana = a.login("ana@rustmail.test", "clave-segura-1").await;
    assert_eq!(put_raw(&ana, &format!("{}/account/avatar", a.base), "image/png", png(64, 64)).await.0, 200);
    // Sesión y clave de API de otra organización (otra instalación): no valen aquí.
    let intruso = other.login("ana@otra.test", "clave-segura-1").await;
    let cookie_url = format!("{}/users/{}/avatar", a.base, a.ana.id);
    let r = intruso.get(cookie_url.replace(&a.base, &other.base)).send().await.unwrap();
    assert_eq!(r.status(), 404, "en su instalación ese usuario no existe");
    let (_, token) = apikeys::create(&other.db, &other.ana.id, "x", Scope::Read, None).await.unwrap();
    let r = Client::new().get(&cookie_url).bearer_auth(token).send().await.unwrap();
    assert_eq!(r.status(), 401);
}

#[tokio::test]
async fn api_keys_admin_and_avatar_url_in_lists() {
    let app = start("rustmail.test").await;
    let b = &app.base;
    let own = format!("{b}/account/avatar");
    let api = Client::new();
    let (_, read) = apikeys::create(&app.db, &app.bruno.id, "r", Scope::Read, None).await.unwrap();
    let (_, write) = apikeys::create(&app.db, &app.bruno.id, "w", Scope::Write, None).await.unwrap();
    // Clave `read`: puede ver fotos, no cambiar la suya.
    let r = api.put(&own).bearer_auth(&read).header(header::CONTENT_TYPE, "image/png").body(png(32, 32)).send().await.unwrap();
    assert_eq!(r.status(), 403);
    // Clave `write`: sí puede cambiar la suya (y quitarla).
    let r = api.put(&own).bearer_auth(&write).header(header::CONTENT_TYPE, "image/png").body(png(32, 32)).send().await.unwrap();
    assert_eq!(r.status(), 200);
    let r = api.get(format!("{b}/users/{}/avatar", app.bruno.id)).bearer_auth(&read).send().await.unwrap();
    assert_eq!(r.status(), 200);
    // …pero no la de otro (rutas de administración: alcance admin y dueño administrador).
    let admin_url = format!("{b}/admin/users/{}/avatar", app.ana.id);
    let r = api.put(&admin_url).bearer_auth(&write).header(header::CONTENT_TYPE, "image/png").body(png(32, 32)).send().await.unwrap();
    assert_eq!(r.status(), 403);

    // Un usuario normal con sesión no puede usar las rutas de administración.
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    assert_eq!(put_raw(&bruno, &admin_url, "image/png", png(32, 32)).await.0, 403);
    assert_eq!(bruno.delete(format!("{b}/admin/users/{}/avatar", app.bruno.id)).send().await.unwrap().status(), 403);

    // El administrador cambia y quita la foto de otro.
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let bruno_admin = format!("{b}/admin/users/{}/avatar", app.bruno.id);
    let (st, v) = put_raw(&ana, &bruno_admin, "image/webp", webp(100, 100)).await;
    assert_eq!(st, 200, "{v}");
    let url = v["avatar_url"].as_str().unwrap().to_string();
    assert_eq!(put_raw(&ana, &format!("{b}/admin/users/usr_noexiste/avatar"), "image/png", png(8, 8)).await.0, 404);

    // avatar_url en la lista de usuarios, contactos y personas de Drive.
    let v: Value = ana.get(format!("{b}/admin/users")).send().await.unwrap().json().await.unwrap();
    let row = v["users"].as_array().unwrap().iter().find(|u| u["id"] == app.bruno.id.as_str()).unwrap().clone();
    assert_eq!(row["avatar_url"], url.as_str());
    let row = v["users"].as_array().unwrap().iter().find(|u| u["id"] == app.ana.id.as_str()).unwrap().clone();
    assert!(row["avatar_url"].is_null());
    let v: Value = ana.get(format!("{b}/mail/contacts?q=bruno")).send().await.unwrap().json().await.unwrap();
    assert_eq!(v["contacts"][0]["avatar_url"], url.as_str(), "{v}");
    let v: Value = ana.get(format!("{b}/drive/people?q=bruno")).send().await.unwrap().json().await.unwrap();
    assert_eq!(v["people"][0]["avatar_url"], url.as_str(), "{v}");
    let me: Value = bruno.get(format!("{b}/auth/me")).send().await.unwrap().json().await.unwrap();
    assert_eq!(me["user"]["avatar_url"], url.as_str());

    assert_eq!(ana.delete(&bruno_admin).send().await.unwrap().status(), 200);
    let me: Value = bruno.get(format!("{b}/auth/me")).send().await.unwrap().json().await.unwrap();
    assert!(me["user"]["avatar_url"].is_null());

    // Borrar un usuario borra también su foto del almacén.
    assert_eq!(put_raw(&ana, &bruno_admin, "image/png", png(20, 20)).await.0, 200);
    assert_eq!(app.files().len(), 1);
    assert_eq!(ana.delete(format!("{b}/admin/users/{}", app.bruno.id)).send().await.unwrap().status(), 200);
    assert!(app.files().is_empty());
}
