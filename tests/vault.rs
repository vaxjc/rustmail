//! Bóveda y PGP: la entrega a un usuario con Bóveda no deja texto en claro (BD, índice ni blobs, con el
//! cifrado en reposo activado y sin él), los filtros de cabeceras siguen funcionando, la búsqueda y la IA
//! no ven el contenido, WKD sirve la clave correcta, las rutas de la clave cifrada (alta, secreto, frase,
//! contraseña, restablecimiento) y el aislamiento entre usuarios, la migración en los dos sentidos y el
//! envío cifrado de extremo a extremo.
//!
//! El navegador se simula con rPGP: las claves de `tests/fixtures/vault/` las generó OpenPGP.js
//! (Curve25519 «legacy», como las que crea RustMail) y los «blobs» del navegador son JSON opacos.

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use rustmail::{
    api::{self, AppState, HttpConfig},
    apikeys::{self, Scope},
    auth::NoAuth,
    blob::{BlobStore, FsBlobStore},
    crypto::{self, kek::{KeySource, LocalKek}, keys::{Keyring, MasterKey}, EncryptedBlobStore},
    db::{self, Db},
    directory::{Directory, RcptCheck},
    events::Events,
    ingest::{self, Ingestor},
    queue::Queue,
    smtp::{InboundJob, InboundRecipient, INBOUND_JOB},
    users, util,
    vault::{self, wkd},
};
use pgp::composed::{Deserializable, Message, SignedSecretKey};
use reqwest::Method;
use serde_json::{json, Value};
use std::{net::SocketAddr, path::Path, sync::{Arc, OnceLock}};

const MARCADOR: &str = "MARCADOR-BOVEDA-91c2e7";
const ANA_PUB: &str = include_str!("fixtures/vault/ana.pub.asc");
const ANA_SEC: &str = include_str!("fixtures/vault/ana.sec.asc");
const BRUNO_PUB: &str = include_str!("fixtures/vault/bruno.pub.asc");
const BRUNO_SEC: &str = include_str!("fixtures/vault/bruno.sec.asc");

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
    addr: SocketAddr,
    db: Db,
    queue: Queue,
    ing: Ingestor,
    dir: tempfile::TempDir,
}

async fn start(at_rest: bool) -> App {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let dir = tempfile::tempdir().unwrap();
    let db = db::connect(&format!("sqlite://{}/t.db?mode=rwc", dir.path().display())).await.unwrap();
    let ana = users::create_user(&db, "ana@rustmail.test", "Ana Ventas", "clave-segura-1").await.unwrap();
    users::create_user(&db, "bruno@rustmail.test", "Bruno Soporte", "clave-segura-2").await.unwrap();
    sqlx::query("UPDATE users SET is_admin = 1 WHERE id = ?").bind(&ana.id).execute(&db).await.unwrap();
    let fs: Arc<dyn BlobStore> = Arc::new(FsBlobStore::new(dir.path().join("blobs")));
    let blobs = if at_rest { EncryptedBlobStore::wrap(fs, Keyring::open(&db, master()).await.unwrap()) } else { fs };
    let events = Events::default();
    let ing = Ingestor::new(db.clone(), blobs, Arc::new(NoAuth), events.clone());
    let queue = Queue::new(db.clone());
    let state = AppState::new(
        db.clone(),
        ing.clone(),
        queue.clone(),
        events,
        HttpConfig {
            base_url: "https://correo.rustmail.test".into(),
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
    App { base: format!("http://{addr}/api"), addr, db, queue, ing, dir }
}

async fn call(c: &reqwest::Client, m: Method, url: String, body: Option<Value>) -> (u16, Value) {
    let mut r = c.request(m, url);
    if let Some(b) = body {
        r = r.json(&b);
    }
    let resp = r.send().await.unwrap();
    let st = resp.status().as_u16();
    (st, resp.json().await.unwrap_or(Value::Null))
}

fn blob(v: &str) -> Value {
    json!({"v": 1, "iv": "AAAA", "ct": v})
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

    /// Alta de la clave por la API (como el navegador) y activación de la Bóveda.
    async fn enrol(&self, c: &reqwest::Client, public: &str, password: &str, enable: bool) {
        let (st, v) = call(c, Method::PUT, format!("{}/vault/key", self.base), Some(json!({
            "public_key": public, "secret_blob": blob("privada"), "password_wrap": blob("k-contraseña"),
            "recovery_wrap": blob("k-frase"), "current_password": password,
        })))
        .await;
        assert_eq!(st, 200, "{v}");
        if enable {
            let (st, v) = call(c, Method::POST, format!("{}/vault/enable", self.base), Some(json!({}))).await;
            assert_eq!(st, 200, "{v}");
        }
    }

    /// Correo de fuera, como lo dejaría el SMTP: blob en claro + trabajo de entrada.
    async fn receive(&self, to: &str, raw: &str) -> String {
        let key = self.ing.blobs.put(raw.as_bytes()).await.unwrap();
        let RcptCheck::Accept(mbs) = Directory::new(self.db.clone()).check_recipient(to).await.unwrap() else { panic!("destinatario") };
        let job = InboundJob {
            blob_key: key.clone(),
            size: raw.len(),
            remote_ip: "203.0.113.9".into(),
            helo: "mx.fuera.example".into(),
            envelope_from: "cliente@fuera.example".into(),
            recipients: mbs.into_iter().map(|m| InboundRecipient { address: to.into(), mailbox_id: m }).collect(),
            received_at: util::now(),
            trusted: true,
        };
        self.queue.enqueue(INBOUND_JOB, &job).await.unwrap();
        self.drain().await;
        key
    }

    async fn mailbox(&self, email: &str) -> String {
        sqlx::query_scalar("SELECT mailbox_id FROM users WHERE email = ?").bind(email).fetch_one(&self.db).await.unwrap()
    }

    fn files(&self) -> Vec<(String, Vec<u8>)> {
        fn walk(p: &Path, out: &mut Vec<(String, Vec<u8>)>) {
            for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out)
                } else {
                    out.push((p.display().to_string(), std::fs::read(&p).unwrap()));
                }
            }
        }
        let mut out = Vec::new();
        walk(self.dir.path(), &mut out);
        out
    }

    async fn checkpoint(&self) {
        sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)").execute(&self.db).await.unwrap();
    }
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

fn secret_key(armored: &str) -> SignedSecretKey {
    SignedSecretKey::from_reader_single(armored.as_bytes()).unwrap().0
}

fn decrypt(sec: &str, data: &[u8]) -> Vec<u8> {
    let mut m = Message::from_bytes(data).unwrap().decrypt(&"".into(), &secret_key(sec)).unwrap();
    if m.is_compressed() {
        m = m.decompress().unwrap();
    }
    m.as_data_vec().unwrap()
}

fn mail(subject: &str, body: &str) -> String {
    format!(
        "From: Cliente <cliente@fuera.example>\r\nTo: ana@rustmail.test\r\nSubject: {subject}\r\nMessage-ID: <{}@fuera.example>\r\nDate: Thu, 10 Dec 2026 10:00:00 +0000\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n",
        util::new_id("m")
    )
}

// ---------- Entrega ----------

async fn delivery_leaves_no_plaintext(at_rest: bool) {
    let app = start(at_rest).await;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    app.enrol(&ana, ANA_PUB, "clave-segura-1", true).await;

    let raw = mail(&format!("Asunto {MARCADOR}"), &format!("Cuerpo con {MARCADOR} y más texto."));
    let src = app.receive("ana@rustmail.test", &raw).await;
    let mb = app.mailbox("ana@rustmail.test").await;

    // Fila: metadatos sí, contenido no.
    let (id, subject, snippet, text, html, vault, meta, blob_key, from): (String, Option<String>, Option<String>, Option<String>, Option<String>, bool, Option<String>, String, String) =
        sqlx::query_as("SELECT id, subject, snippet, text_body, html_body, vault, vault_meta, blob_key, from_addr FROM messages WHERE mailbox_id = ?")
            .bind(&mb)
            .fetch_one(&app.db)
            .await
            .unwrap();
    assert!(vault && subject.is_none() && snippet.is_none() && text.is_none() && html.is_none());
    assert_eq!(from, "cliente@fuera.example");
    assert_ne!(blob_key, src);
    let t: (Option<String>, Option<String>, String) = sqlx::query_as("SELECT subject, snippet, subject_key FROM threads WHERE mailbox_id = ?").bind(&mb).fetch_one(&app.db).await.unwrap();
    assert_eq!(t, (None, None, String::new()));

    // El MIME en claro ya no existe; el cifrado lo abre solo la clave privada de Ana.
    assert!(app.ing.blobs.get(&src).await.is_err(), "el MIME en claro se borra tras la entrega");
    let stored = app.ing.blobs.get(&blob_key).await.unwrap();
    assert!(vault::pgp::looks_encrypted(&stored));
    assert_eq!(decrypt(ANA_SEC, &stored), raw.as_bytes());
    let env: Value = serde_json::from_slice(&decrypt(ANA_SEC, &B64.decode(meta.unwrap()).unwrap())).unwrap();
    assert_eq!(env["subject"], format!("Asunto {MARCADOR}"));
    assert!(env["snippet"].as_str().unwrap().contains(MARCADOR));
    assert!(Message::from_bytes(&stored[..]).unwrap().decrypt(&"".into(), &secret_key(BRUNO_SEC)).is_err(), "otra clave no lo abre");

    // Ni en la BD (con su WAL), ni en el índice, ni en ningún archivo.
    app.checkpoint().await;
    for (path, bytes) in app.files() {
        assert!(!contains(&bytes, MARCADOR.as_bytes()), "texto en claro en {path}");
    }
    let hits: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM messages_fts WHERE messages_fts MATCH ?").bind(format!("\"{MARCADOR}\"")).fetch_one(&app.db).await.unwrap();
    assert_eq!(hits, 0);

    // La API devuelve el sobre cifrado y el MIME cifrado; la búsqueda del servidor no encuentra nada.
    let (st, v) = call(&ana, Method::GET, format!("{}/mail/threads?folder=inbox", app.base), None).await;
    assert_eq!(st, 200);
    assert!(v["threads"][0]["subject"].is_null() && v["threads"][0]["vault_meta"].is_string());
    let (_, v) = call(&ana, Method::GET, format!("{}/mail/threads/{}", app.base, v["threads"][0]["id"].as_str().unwrap()), None).await;
    assert_eq!(v["messages"][0]["vault"], true);
    assert!(v["messages"][0]["text_body"].is_null());
    let r = ana.get(format!("{}/vault/messages/{id}/raw", app.base)).send().await.unwrap();
    assert_eq!(r.headers()["x-rustmail-vault"], "1");
    assert_eq!(r.bytes().await.unwrap().to_vec(), stored);
    let (_, v) = call(&ana, Method::GET, format!("{}/mail/threads?q={MARCADOR}", app.base), None).await;
    assert_eq!(v["threads"].as_array().unwrap().len(), 0, "la búsqueda del servidor no ve el contenido");
    let (_, v) = call(&ana, Method::GET, format!("{}/mail/threads?q=from:cliente@fuera.example", app.base), None).await;
    assert_eq!(v["threads"].as_array().unwrap().len(), 1, "los metadatos sí se pueden buscar");
}

#[tokio::test]
async fn delivery_to_vault_user_stores_no_plaintext_with_encryption_at_rest() {
    delivery_leaves_no_plaintext(true).await;
}

#[tokio::test]
async fn delivery_to_vault_user_stores_no_plaintext_without_encryption_at_rest() {
    delivery_leaves_no_plaintext(false).await;
}

#[tokio::test]
async fn shared_mime_is_kept_for_plain_recipients_and_swept_later() {
    let app = start(false).await;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    app.enrol(&ana, ANA_PUB, "clave-segura-1", true).await;
    let raw = mail("Para los dos", "hola");
    let key = app.ing.blobs.put(raw.as_bytes()).await.unwrap();
    let rcpts: Vec<InboundRecipient> = vec![
        InboundRecipient { address: "ana@rustmail.test".into(), mailbox_id: app.mailbox("ana@rustmail.test").await },
        InboundRecipient { address: "bruno@rustmail.test".into(), mailbox_id: app.mailbox("bruno@rustmail.test").await },
    ];
    let job = InboundJob { blob_key: key.clone(), size: raw.len(), remote_ip: "203.0.113.9".into(), helo: "x".into(), envelope_from: "c@fuera.example".into(), recipients: rcpts, received_at: util::now(), trusted: true };
    app.queue.enqueue(INBOUND_JOB, &job).await.unwrap();
    app.drain().await;
    // Bruno (sin Bóveda) sigue necesitando el MIME en claro.
    assert!(app.ing.blobs.get(&key).await.is_ok());
    let bruno_subject: Option<String> = sqlx::query_scalar("SELECT subject FROM messages WHERE mailbox_id = ?").bind(app.mailbox("bruno@rustmail.test").await).fetch_one(&app.db).await.unwrap();
    assert_eq!(bruno_subject.as_deref(), Some("Para los dos"));
    // Cuando Bruno borra su copia, el barrido elimina el MIME en claro.
    sqlx::query("DELETE FROM messages WHERE blob_key = ?").bind(&key).execute(&app.db).await.unwrap();
    assert_eq!(vault::sweep(&app.db, app.ing.blobs.as_ref()).await.unwrap(), 1);
    assert!(app.ing.blobs.get(&key).await.is_err());
    // Reintentar el trabajo no duplica la copia cifrada de Ana.
    sqlx::query("UPDATE jobs SET status = 'queued', locked_until = NULL").execute(&app.db).await.unwrap();
    let _ = ingest::run_once(&app.queue, &app.ing).await;
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE mailbox_id = ?").bind(app.mailbox("ana@rustmail.test").await).fetch_one(&app.db).await.unwrap();
    assert_eq!(n, 1);
}

#[tokio::test]
async fn header_filters_apply_and_content_filters_and_ai_are_skipped() {
    let app = start(true).await;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    // IA de la organización activa (el proveedor no hace falta: solo se mira si se encolaría).
    let (st, v) = call(&ana, Method::PUT, format!("{}/admin/ai", app.base), Some(json!({"provider": {"kind": "ollama", "base_url": "http://127.0.0.1:9", "model": "m"}, "enabled": true}))).await;
    assert_eq!(st, 200, "{v}");
    app.enrol(&ana, ANA_PUB, "clave-segura-1", true).await;
    let (_, l) = call(&ana, Method::POST, format!("{}/mail/labels", app.base), Some(json!({"name": "Clientes"}))).await;
    let label = l["label"]["id"].as_str().or(l["id"].as_str()).unwrap().to_string();
    let (st, v) = call(&ana, Method::POST, format!("{}/mail/filters", app.base), Some(json!({"criteria": {"from": "cliente@fuera.example"}, "actions": {"star": true, "label_id": label}}))).await;
    assert_eq!(st, 200, "{v}");
    let (st, v) = call(&ana, Method::POST, format!("{}/mail/filters", app.base), Some(json!({"criteria": {"subject": "factura"}, "actions": {"archive": true}}))).await;
    assert_eq!(st, 200, "{v}");

    app.receive("ana@rustmail.test", &mail("Factura de diciembre", "adjunta")).await;
    let mb = app.mailbox("ana@rustmail.test").await;
    let (folder, starred, thread): (String, bool, String) = sqlx::query_as("SELECT folder, is_starred, thread_id FROM messages WHERE mailbox_id = ?").bind(&mb).fetch_one(&app.db).await.unwrap();
    assert!(starred, "filtro por remitente aplicado");
    assert_eq!(folder, "inbox", "el filtro por asunto no se aplica en la Bóveda");
    let labelled: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM thread_labels WHERE thread_id = ?)").bind(&thread).fetch_one(&app.db).await.unwrap();
    assert!(labelled);
    let triage: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM jobs WHERE kind = 'ai_triage'").fetch_one(&app.db).await.unwrap();
    assert_eq!(triage, 0, "sin clasificación con IA");

    // Estado de la IA: apagada para el correo de Ana, no para Bruno.
    let (_, a) = call(&ana, Method::GET, format!("{}/ai/status", app.base), None).await;
    let (_, b) = call(&bruno, Method::GET, format!("{}/ai/status", app.base), None).await;
    assert_eq!(a["features"]["triage"], false);
    assert_eq!(a["features"]["writing"], false);
    assert_eq!(b["features"]["triage"], true, "{b}");
    let (st, _) = call(&ana, Method::POST, format!("{}/ai/write/threads/{thread}/summary", app.base), Some(json!({}))).await;
    assert!(st >= 400, "el resumen con IA se niega en la Bóveda");
}

// ---------- WKD ----------

#[tokio::test]
async fn wkd_serves_the_published_key() {
    let app = start(false).await;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    app.enrol(&ana, ANA_PUB, "clave-segura-1", false).await;
    let bin: Vec<u8> = sqlx::query_scalar("SELECT public_key_bin FROM user_pgp_keys").fetch_one(&app.db).await.unwrap();
    let parsed = vault::pgp::parse_public_key(ANA_PUB.as_bytes()).unwrap();
    assert_eq!(bin, parsed.binary);
    let hash = wkd::local_hash("ana");
    let web = reqwest::Client::new();
    let root = format!("http://{}", app.addr);

    let r = web.get(format!("{root}/.well-known/openpgpkey/rustmail.test/hu/{hash}?l=ana")).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()["content-type"], "application/octet-stream");
    assert_eq!(r.headers()["access-control-allow-origin"], "*");
    let got = r.bytes().await.unwrap().to_vec();
    assert_eq!(got, bin);
    let k = vault::pgp::parse_public_key(&got).unwrap();
    assert_eq!(k.fingerprint, parsed.fingerprint);
    assert!(k.has_email("ana@rustmail.test"));
    // Método directo: el dominio sale de Host.
    let r = web.get(format!("{root}/.well-known/openpgpkey/hu/{hash}")).header("host", "openpgpkey.rustmail.test").send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(r.bytes().await.unwrap().to_vec(), bin);
    // Hash de otra persona, `l` que no corresponde, otro dominio: nada.
    assert_eq!(web.get(format!("{root}/.well-known/openpgpkey/rustmail.test/hu/{}", wkd::local_hash("bruno"))).send().await.unwrap().status(), 404);
    assert_eq!(web.get(format!("{root}/.well-known/openpgpkey/rustmail.test/hu/{hash}?l=bruno")).send().await.unwrap().status(), 404);
    assert_eq!(web.get(format!("{root}/.well-known/openpgpkey/otro.example/hu/{hash}")).send().await.unwrap().status(), 404);
    assert_eq!(web.get(format!("{root}/.well-known/openpgpkey/rustmail.test/policy")).send().await.unwrap().status(), 200);
    assert_eq!(web.get(format!("{root}/.well-known/openpgpkey/otro.example/policy")).send().await.unwrap().status(), 404);
    // Sin publicar, o con PGP desactivado por la organización, deja de servirse.
    let (st, _) = call(&ana, Method::PATCH, format!("{}/vault/key/options", app.base), Some(json!({"publish_wkd": false}))).await;
    assert_eq!(st, 200);
    assert_eq!(web.get(format!("{root}/.well-known/openpgpkey/rustmail.test/hu/{hash}")).send().await.unwrap().status(), 404);
    call(&ana, Method::PATCH, format!("{}/vault/key/options", app.base), Some(json!({"publish_wkd": true}))).await;
    let (st, _) = call(&ana, Method::PUT, format!("{}/admin/vault/policy", app.base), Some(json!({"allow_vault": true, "allow_pgp": false}))).await;
    assert_eq!(st, 200);
    assert_eq!(web.get(format!("{root}/.well-known/openpgpkey/rustmail.test/hu/{hash}")).send().await.unwrap().status(), 404);
}

// ---------- Clave cifrada, contraseña, aislamiento ----------

#[tokio::test]
async fn key_blobs_password_rotation_and_isolation() {
    let app = start(false).await;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    let b = &app.base;
    let body = |pk: &str, pw: &str| json!({"public_key": pk, "secret_blob": blob("s"), "password_wrap": blob("p"), "recovery_wrap": blob("r"), "current_password": pw});

    // Contraseña incorrecta, clave de otra persona, basura: no.
    assert_eq!(call(&ana, Method::PUT, format!("{b}/vault/key"), Some(body(ANA_PUB, "mala"))).await.0, 400);
    let (st, v) = call(&ana, Method::PUT, format!("{b}/vault/key"), Some(body(BRUNO_PUB, "clave-segura-1"))).await;
    assert_eq!(st, 400, "{v}");
    assert_eq!(call(&ana, Method::PUT, format!("{b}/vault/key"), Some(body("no es una clave", "clave-segura-1"))).await.0, 400);
    // Activar sin clave: no.
    assert_eq!(call(&ana, Method::POST, format!("{b}/vault/enable"), Some(json!({}))).await.0, 400);
    app.enrol(&ana, ANA_PUB, "clave-segura-1", true).await;

    let (st, v) = call(&ana, Method::GET, format!("{b}/vault/key/secret"), None).await;
    assert_eq!(st, 200);
    assert_eq!(v["secret_blob"], blob("privada"));
    assert_eq!(v["recovery_wrap"], blob("k-frase"));
    // Con clave de API: nunca.
    let ana_id: String = sqlx::query_scalar("SELECT id FROM users WHERE email = 'ana@rustmail.test'").fetch_one(&app.db).await.unwrap();
    let (_, token) = apikeys::create(&app.db, &ana_id, "prueba", Scope::Write, None).await.unwrap();
    let r = reqwest::Client::new().get(format!("{b}/vault/key/secret")).bearer_auth(&token).send().await.unwrap();
    assert_eq!(r.status(), 403);
    // Aislamiento: Bruno no tiene clave y no ve nada de Ana.
    assert_eq!(call(&bruno, Method::GET, format!("{b}/vault/key/secret"), None).await.0, 404);
    let (_, s) = call(&bruno, Method::GET, format!("{b}/vault/status"), None).await;
    assert!(s["key"].is_null() && s["vault"]["enabled"] == false);
    app.receive("ana@rustmail.test", &mail("Privado", "solo Ana")).await;
    let msg: String = sqlx::query_scalar("SELECT id FROM messages").fetch_one(&app.db).await.unwrap();
    assert_eq!(bruno.get(format!("{b}/vault/messages/{msg}/raw")).send().await.unwrap().status(), 404);
    assert_eq!(call(&bruno, Method::POST, format!("{b}/vault/messages/{msg}/encrypt"), Some(json!({"data": "wV4=", "meta": "wV4="}))).await.0, 400, "Bruno no tiene Bóveda");
    assert_eq!(call(&ana, Method::GET, format!("{b}/vault/messages/{msg}/raw"), None).await.0, 200);

    // Nueva frase de recuperación.
    assert_eq!(call(&ana, Method::PUT, format!("{b}/vault/key/recovery"), Some(json!({"recovery_wrap": blob("frase-2")}))).await.0, 200);
    assert_eq!(call(&ana, Method::GET, format!("{b}/vault/key/secret"), None).await.1["recovery_wrap"], blob("frase-2"));
    // Cambiar la contraseña exige volver a envolver K.
    let (st, v) = call(&ana, Method::POST, format!("{b}/account/password"), Some(json!({"current_password": "clave-segura-1", "new_password": "clave-nueva-9"}))).await;
    assert_eq!(st, 400, "{v}");
    let (st, v) = call(&ana, Method::POST, format!("{b}/account/password"), Some(json!({"current_password": "clave-segura-1", "new_password": "clave-nueva-9", "vault_password_wrap": blob("k-nueva")}))).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(call(&ana, Method::GET, format!("{b}/vault/key/secret"), None).await.1["password_wrap"], blob("k-nueva"));

    // Restablecimiento por un administrador: el envoltorio queda obsoleto hasta recuperar con la frase.
    let (_, adm) = call(&ana, Method::GET, format!("{b}/admin/vault"), None).await;
    let me = adm["users"].as_array().unwrap().iter().find(|u| u["email"] == "ana@rustmail.test").unwrap().clone();
    assert_eq!(me["vault_enabled"], true);
    assert!(me.get("public_key").is_none() && me.get("secret_blob").is_none(), "el administrador no ve claves");
    assert_eq!(call(&bruno, Method::GET, format!("{b}/admin/vault"), None).await.0, 403);
    let (st, _) = call(&ana, Method::PATCH, format!("{b}/admin/users/{ana_id}"), Some(json!({"password": "restablecida-1"}))).await;
    assert_eq!(st, 200);
    let ana = app.login("ana@rustmail.test", "restablecida-1").await;
    assert_eq!(call(&ana, Method::GET, format!("{b}/vault/key/secret"), None).await.1["password_stale"], true);
    assert_eq!(call(&ana, Method::PUT, format!("{b}/vault/key/password-wrap"), Some(json!({"password_wrap": blob("tras-frase"), "current_password": "mala"}))).await.0, 400);
    assert_eq!(call(&ana, Method::PUT, format!("{b}/vault/key/password-wrap"), Some(json!({"password_wrap": blob("tras-frase"), "current_password": "restablecida-1"}))).await.0, 200);
    assert_eq!(call(&ana, Method::GET, format!("{b}/vault/key/secret"), None).await.1["password_stale"], false);

    // Cambiar de clave con correo cifrado: no. Renovar la misma: sí. Borrarla con Bóveda: no.
    let (st, _) = call(&ana, Method::PUT, format!("{b}/vault/key/public"), Some(json!({"public_key": ANA_PUB, "secret_blob": blob("renovada")}))).await;
    assert_eq!(st, 200);
    let (st, _) = call(&ana, Method::DELETE, format!("{b}/vault/key"), Some(json!({"current_password": "restablecida-1"}))).await;
    assert_eq!(st, 409);
}

// ---------- Migración y envío cifrado ----------

#[tokio::test]
async fn migration_both_ways_and_end_to_end_send() {
    let app = start(true).await;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    let b = &app.base;
    // Correo antiguo en claro.
    app.receive("ana@rustmail.test", &mail(&format!("Antiguo {MARCADOR}"), "texto antiguo")).await;
    app.enrol(&ana, ANA_PUB, "clave-segura-1", true).await;
    let (_, m) = call(&ana, Method::GET, format!("{b}/vault/migration?direction=to"), None).await;
    assert_eq!(m["remaining"], 1);
    let id = m["messages"][0]["id"].as_str().unwrap().to_string();
    // El navegador baja el MIME en claro, lo cifra y lo sube.
    let plain = ana.get(format!("{b}/vault/messages/{id}/raw")).send().await.unwrap().bytes().await.unwrap().to_vec();
    assert!(contains(&plain, MARCADOR.as_bytes()));
    let data = vault::pgp::encrypt_to(ANA_PUB.as_bytes(), &plain).unwrap();
    let meta = vault::pgp::encrypt_to(ANA_PUB.as_bytes(), br#"{"v":1,"subject":"x"}"#).unwrap();
    assert_eq!(call(&ana, Method::POST, format!("{b}/vault/messages/{id}/encrypt"), Some(json!({"data": B64.encode(&plain), "meta": B64.encode(&meta)}))).await.0, 400, "en claro: no");
    let (st, v) = call(&ana, Method::POST, format!("{b}/vault/messages/{id}/encrypt"), Some(json!({"data": B64.encode(&data), "meta": B64.encode(&meta)}))).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(call(&ana, Method::GET, format!("{b}/vault/migration?direction=to"), None).await.1["remaining"], 0);
    let s: Option<String> = sqlx::query_scalar("SELECT subject FROM messages WHERE id = ?").bind(&id).fetch_one(&app.db).await.unwrap();
    assert!(s.is_none());
    let (_, v) = call(&ana, Method::GET, format!("{b}/mail/threads?q={MARCADOR}"), None).await;
    assert_eq!(v["threads"].as_array().unwrap().len(), 0, "fuera del índice");
    // Al terminar, el navegador pide compactar el índice (sin VACUUM: secure_delete pone a cero lo liberado).
    assert_eq!(call(&ana, Method::POST, format!("{b}/vault/migration/finish"), Some(json!({}))).await.0, 200);
    app.checkpoint().await;
    for (path, bytes) in app.files() {
        assert!(!contains(&bytes, MARCADOR.as_bytes()), "texto en claro en {path}");
    }

    // Envío cifrado de extremo a extremo a Bruno (también con clave): el servidor nunca ve el texto.
    app.enrol(&bruno, BRUNO_PUB, "clave-segura-2", false).await;
    let inner = format!("Content-Type: text/plain; charset=utf-8\r\n\r\nSecreto {MARCADOR}\r\n");
    let pgp_body = vault::pgp::encrypt_to(BRUNO_PUB.as_bytes(), inner.as_bytes()).unwrap();
    let outer = format!(
        "From: Ana Ventas <ana@rustmail.test>\r\nTo: bruno@rustmail.test\r\nSubject: ...\r\nMessage-ID: <e2e1@rustmail.test>\r\nDate: Thu, 10 Dec 2026 11:00:00 +0000\r\nMIME-Version: 1.0\r\nContent-Type: multipart/encrypted; protocol=\"application/pgp-encrypted\"; boundary=\"b1\"\r\n\r\n--b1\r\nContent-Type: application/pgp-encrypted\r\n\r\nVersion: 1\r\n\r\n--b1\r\nContent-Type: application/octet-stream; name=\"encrypted.asc\"\r\n\r\n{}\r\n--b1--\r\n",
        B64.encode(&pgp_body)
    );
    let sent_copy = vault::pgp::encrypt_to(ANA_PUB.as_bytes(), inner.as_bytes()).unwrap();
    let (st, v) = call(&ana, Method::POST, format!("{b}/vault/send"), Some(json!({"raw": B64.encode(outer.as_bytes()), "sent_copy": B64.encode(&plain), "sent_meta": B64.encode(&meta)}))).await;
    assert_eq!(st, 400, "copia de Enviados en claro: no ({v})");
    let (st, v) = call(&ana, Method::POST, format!("{b}/vault/send"), Some(json!({"raw": B64.encode(outer.as_bytes()), "sent_copy": B64.encode(&sent_copy), "sent_meta": B64.encode(&meta)}))).await;
    assert_eq!(st, 200, "{v}");
    let forged = outer.replace("From: Ana Ventas <ana@rustmail.test>", "From: Jefa <jefa@rustmail.test>");
    assert_eq!(call(&ana, Method::POST, format!("{b}/vault/send"), Some(json!({"raw": B64.encode(forged.as_bytes()), "sent_copy": B64.encode(&sent_copy), "sent_meta": B64.encode(&meta)}))).await.0, 400);
    app.drain().await;
    let (folder, vault_flag): (String, bool) = sqlx::query_as("SELECT folder, vault FROM messages WHERE id = ?").bind(v["message_id"].as_str().unwrap()).fetch_one(&app.db).await.unwrap();
    assert_eq!((folder.as_str(), vault_flag), ("sent", true));
    let bruno_mb = app.mailbox("bruno@rustmail.test").await;
    let bid: String = sqlx::query_scalar("SELECT id FROM messages WHERE mailbox_id = ?").bind(&bruno_mb).fetch_one(&app.db).await.unwrap();
    let got = bruno.get(format!("{b}/vault/messages/{bid}/raw")).send().await.unwrap().bytes().await.unwrap().to_vec();
    let enc = ingest::parse_mail(&got).unwrap();
    assert!(!enc.text_body.unwrap_or_default().contains(MARCADOR));
    // Bruno descifra la parte cifrada con su clave.
    assert!(contains(&decrypt(BRUNO_SEC, &pgp_body), MARCADOR.as_bytes()));

    // Salir de la Bóveda: primero desactivar, luego el navegador sube el MIME descifrado.
    assert_eq!(call(&ana, Method::POST, format!("{b}/vault/messages/{id}/decrypt"), Some(json!({"raw": B64.encode(&plain)}))).await.0, 400, "con la Bóveda activa: no");
    assert_eq!(call(&ana, Method::POST, format!("{b}/vault/disable"), Some(json!({}))).await.0, 200);
    let stored: String = sqlx::query_scalar("SELECT blob_key FROM messages WHERE id = ?").bind(&id).fetch_one(&app.db).await.unwrap();
    let back = decrypt(ANA_SEC, &app.ing.blobs.get(&stored).await.unwrap());
    let (st, v) = call(&ana, Method::POST, format!("{b}/vault/messages/{id}/decrypt"), Some(json!({"raw": B64.encode(&back)}))).await;
    assert_eq!(st, 200, "{v}");
    let s: Option<String> = sqlx::query_scalar("SELECT subject FROM messages WHERE id = ?").bind(&id).fetch_one(&app.db).await.unwrap();
    assert_eq!(s.unwrap(), format!("Antiguo {MARCADOR}"));
    let (_, v) = call(&ana, Method::GET, format!("{b}/mail/threads?q={MARCADOR}"), None).await;
    assert_eq!(v["threads"].as_array().unwrap().len(), 1, "vuelve al índice");
    assert!(app.ing.blobs.get(&stored).await.is_err(), "el cifrado se borra");
}

#[tokio::test]
async fn contacts_keys_and_lookup() {
    let app = start(false).await;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    let b = &app.base;
    app.enrol(&bruno, BRUNO_PUB, "clave-segura-2", false).await;
    // Usuario de la organización: se encuentra sin hacer nada.
    let (_, v) = call(&ana, Method::POST, format!("{b}/vault/lookup"), Some(json!({"emails": ["bruno@rustmail.test", "nadie@fuera.example"]}))).await;
    assert_eq!(v["keys"]["bruno@rustmail.test"]["source"], "org");
    assert!(v["keys"]["nadie@fuera.example"].is_null());
    // Importar a mano: la dirección debe estar en la clave.
    assert_eq!(call(&ana, Method::PUT, format!("{b}/vault/contacts"), Some(json!({"email": "otra@fuera.example", "public_key": BRUNO_PUB}))).await.0, 400);
    let (st, c) = call(&ana, Method::PUT, format!("{b}/vault/contacts"), Some(json!({"email": "bruno@rustmail.test", "public_key": BRUNO_PUB}))).await;
    assert_eq!(st, 200);
    let fpr = c["fingerprint"].as_str().unwrap().to_string();
    assert_eq!(call(&ana, Method::PATCH, format!("{b}/vault/contacts/bruno@rustmail.test"), Some(json!({"verified": true, "fingerprint": "0000"}))).await.0, 400);
    let spaced: String = fpr.chars().collect::<Vec<_>>().chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join(" ");
    assert_eq!(call(&ana, Method::PATCH, format!("{b}/vault/contacts/bruno@rustmail.test"), Some(json!({"verified": true, "fingerprint": spaced}))).await.0, 200);
    let (_, v) = call(&ana, Method::POST, format!("{b}/vault/lookup"), Some(json!({"emails": ["Bruno@rustmail.test"]}))).await;
    assert_eq!(v["keys"]["bruno@rustmail.test"]["verified"], true);
    // Los contactos son de cada usuario.
    assert_eq!(call(&bruno, Method::GET, format!("{b}/vault/contacts"), None).await.1["contacts"].as_array().unwrap().len(), 0);
    // Autocrypt: un correo autenticado de un contacto deja su clave (si no hay una verificada).
    app.enrol(&ana, ANA_PUB, "clave-segura-1", false).await;
    let ext = vault::pgp::parse_public_key(BRUNO_PUB.as_bytes()).unwrap();
    let raw = format!(
        "Autocrypt: addr=bruno@rustmail.test; keydata={}\r\nFrom: bruno@rustmail.test\r\nTo: ana@rustmail.test\r\nSubject: hola\r\nMessage-ID: <ac1@rustmail.test>\r\n\r\nhola\r\n",
        B64.encode(&ext.binary)
    );
    sqlx::query("DELETE FROM pgp_contact_keys").execute(&app.db).await.unwrap();
    app.receive("ana@rustmail.test", &raw).await;
    let (_, l) = call(&ana, Method::GET, format!("{b}/vault/contacts"), None).await;
    assert_eq!(l["contacts"][0]["source"], "autocrypt");
    assert_eq!(l["contacts"][0]["fingerprint"], fpr);
}
