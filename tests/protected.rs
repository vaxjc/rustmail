//! Correo protegido con contraseña, caducidad de mensajes y alias aleatorios («Ocultar mi correo»).
//!
//! El cifrado ocurre en el navegador (AES-256-GCM con clave de PBKDF2 → HKDF): aquí se simula el
//! cliente con bytes aleatorios como «cifrado» y una clave de acceso cuyo SHA-256 es el verificador.

use base64::{engine::general_purpose::STANDARD, Engine};
use rustmail::{
    api::{self, AppState, HttpConfig},
    apikeys::{self, Scope},
    auth::NoAuth,
    blob::{BlobStore, FsBlobStore},
    db::{self, Db},
    directory::{Directory, RcptCheck},
    events::Events,
    ingest::{self, Ingestor},
    protected::{self, TOMBSTONE},
    queue::Queue,
    users, util,
};
use reqwest::Method;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{net::SocketAddr, sync::Arc};

const SECRET_SUBJECT: &str = "Plan secreto Q3";
const SECRET_BODY: &str = "Contenido ultrasecreto 4242";

struct App {
    base: String,
    addr: SocketAddr,
    db: Db,
    queue: Queue,
    ing: Ingestor,
    dir: tempfile::TempDir,
}

async fn start() -> App {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let dir = tempfile::tempdir().unwrap();
    let db = db::connect(&format!("sqlite://{}/t.db?mode=rwc", dir.path().display())).await.unwrap();
    let ana = users::create_user(&db, "ana@rustmail.test", "Ana Ventas", "clave-segura-1").await.unwrap();
    users::create_user(&db, "bruno@rustmail.test", "Bruno Soporte", "clave-segura-2").await.unwrap();
    sqlx::query("UPDATE users SET is_admin = 1 WHERE id = ?").bind(&ana.id).execute(&db).await.unwrap();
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

    async fn time_travel(&self) {
        sqlx::query("UPDATE jobs SET run_at = ? WHERE status = 'queued'").bind(util::now() - 1).execute(&self.db).await.unwrap();
    }

    /// Trabajos de salida (externos) en cola: (destinatarios, MIME crudo y texto decodificado).
    async fn outbound(&self) -> Vec<(Vec<String>, String)> {
        let rows: Vec<String> = sqlx::query_scalar("SELECT payload FROM jobs WHERE kind = 'outbound' ORDER BY created_at, rowid").fetch_all(&self.db).await.unwrap();
        let mut out = Vec::new();
        for p in rows {
            let v: Value = serde_json::from_str(&p).unwrap();
            let raw = self.ing.blobs.get(v["blob_key"].as_str().unwrap()).await.unwrap();
            let rcpts = v["recipients"].as_array().unwrap().iter().map(|r| r.as_str().unwrap().to_string()).collect();
            let p = ingest::parse_mail(&raw).unwrap();
            let text = format!(
                "{}\n{}\n{}\n{}",
                p.subject.unwrap_or_default(),
                p.text_body.unwrap_or_default(),
                p.html_body.unwrap_or_default(),
                String::from_utf8_lossy(&raw)
            );
            out.push((rcpts, text));
        }
        out
    }

    /// Todo el texto de la BD (volcado de todas las tablas) para buscar en él.
    async fn table_dump(&self, tables: &[&str]) -> String {
        let mut s = String::new();
        for t in tables {
            let rows = sqlx::query(sqlx::AssertSqlSafe(format!("SELECT * FROM {t}"))).fetch_all(&self.db).await.unwrap();
            use sqlx::{Column, Row, ValueRef};
            for r in rows {
                for (i, c) in r.columns().iter().enumerate() {
                    let raw = r.try_get_raw(i).unwrap();
                    if raw.is_null() {
                        continue;
                    }
                    if let Ok(v) = r.try_get::<String, _>(i) {
                        s.push_str(&format!("{}={v}\n", c.name()));
                    }
                }
            }
        }
        s
    }

    fn blob_files(&self) -> Vec<Vec<u8>> {
        fn walk(p: &std::path::Path, out: &mut Vec<Vec<u8>>) {
            for e in std::fs::read_dir(p).unwrap() {
                let e = e.unwrap();
                if e.file_type().unwrap().is_dir() {
                    walk(&e.path(), out);
                } else {
                    out.push(std::fs::read(e.path()).unwrap());
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.dir.path().join("blobs"), &mut out);
        out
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

/// Lo que haría el navegador: sal, IV, clave de acceso (y su verificador) y un «cifrado» opaco.
struct FakeCrypto {
    auth: [u8; 32],
    ciphertext: Vec<u8>,
}

impl FakeCrypto {
    fn new() -> Self {
        let mut ciphertext = vec![0u8; 96];
        for b in ciphertext.iter_mut() {
            *b = rand_byte();
        }
        let mut auth = [0u8; 32];
        for b in auth.iter_mut() {
            *b = rand_byte();
        }
        FakeCrypto { auth, ciphertext }
    }
    fn auth_b64(&self) -> String {
        STANDARD.encode(self.auth)
    }
    fn protection(&self, link_expires_in: i64) -> Value {
        json!({
            "salt": STANDARD.encode([7u8; 16]),
            "iterations": 600_000,
            "iv": STANDARD.encode([9u8; 12]),
            "verifier": hex::encode(Sha256::digest(self.auth)),
            "hint": "el nombre del perro",
            "expires_in": link_expires_in,
            "ciphertext": STANDARD.encode(&self.ciphertext),
        })
    }
}

fn rand_byte() -> u8 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static S: AtomicU64 = AtomicU64::new(0x9E37_79B9_7F4A_7C15);
    let mut x = S.fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::Relaxed) ^ (util::now() as u64);
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    (x & 0xff) as u8
}

/// Crea un borrador y devuelve su id.
async fn draft(c: &reqwest::Client, b: &str, body: Value) -> String {
    let (st, v) = post(c, format!("{b}/mail/drafts"), body).await;
    assert_eq!(st, 200, "{v}");
    v["draft"]["id"].as_str().unwrap().to_string()
}

fn token_from(raw: &str) -> String {
    let i = raw.find("/p/").expect("enlace /p/ en el aviso") + 3;
    raw[i..i + 43].to_string()
}

async fn inbox(c: &reqwest::Client, b: &str) -> Vec<Value> {
    get(c, format!("{b}/mail/threads?folder=inbox")).await["threads"].as_array().unwrap().clone()
}

async fn unlock(b: &str, token: &str, auth: &str, ip: &str) -> (u16, Value) {
    let r = reqwest::Client::new()
        .post(format!("{b}/protected/{token}/unlock"))
        .header("x-forwarded-for", ip)
        .json(&json!({"auth": auth}))
        .send()
        .await
        .unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
}

#[tokio::test]
async fn protected_send_notice_ciphertext_attempts_reply_and_revoke() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    let crypto = FakeCrypto::new();

    // Borrador para un externo y un interno, con copia protegida.
    let id = draft(&ana, b, json!({"to": ["cliente@fuera.test"], "cc": ["bruno@rustmail.test"], "subject": SECRET_SUBJECT, "text": SECRET_BODY})).await;
    let (st, v) = call(&ana, Method::PUT, format!("{b}/mail/drafts/{id}/security"), Some(json!({"protection": crypto.protection(7 * 86400)}))).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["protected"], true);
    assert_eq!(v["external"], json!(["cliente@fuera.test"]));
    // Validación: pocas iteraciones, enlace demasiado largo.
    let mut weak = crypto.protection(3600);
    weak["iterations"] = json!(1000);
    assert_eq!(call(&ana, Method::PUT, format!("{b}/mail/drafts/{id}/security"), Some(json!({"protection": weak}))).await.0, 400);
    assert_eq!(call(&ana, Method::PUT, format!("{b}/mail/drafts/{id}/security"), Some(json!({"protection": crypto.protection(29 * 86400)}))).await.0, 400);
    // Borradores ajenos: invisibles.
    assert_eq!(call(&bruno, Method::PUT, format!("{b}/mail/drafts/{id}/security"), Some(json!({"expires_in": 3600}))).await.0, 404);
    assert_eq!(call(&bruno, Method::GET, format!("{b}/mail/drafts/{id}/security"), None).await.0, 404);
    assert_eq!(get(&ana, format!("{b}/mail/drafts/{id}/security")).await["protected"], true);

    // Envío con «Deshacer» (pasa por el trabajo programado, como desde la web).
    let (st, v) = post(&ana, format!("{b}/mail/drafts/{id}/send"), json!({"delay_seconds": 5})).await;
    assert_eq!(st, 200, "{v}");
    app.time_travel().await;
    app.drain().await;

    // El externo recibe solo el aviso: enlace y pista, sin asunto ni contenido.
    let out = app.outbound().await;
    assert_eq!(out.len(), 1, "un aviso por destinatario externo y ningún MIME con el contenido");
    let (rcpts, notice) = &out[0];
    assert_eq!(rcpts, &vec!["cliente@fuera.test".to_string()]);
    assert!(notice.contains("https://correo.rustmail.test/p/"), "{notice}");
    assert!(notice.contains("el nombre del perro"));
    assert!(notice.contains("Ana Ventas te ha enviado un mensaje protegido") || notice.contains("te ha enviado un mensaje protegido"));
    assert!(!notice.contains(SECRET_SUBJECT) && !notice.contains(SECRET_BODY) && !notice.contains("ultrasecreto"));
    let token = token_from(notice);

    // El interno recibe el correo normal.
    app.drain().await;
    let t = inbox(&bruno, b).await;
    assert_eq!(t.len(), 1);
    assert_eq!(t[0]["subject"], SECRET_SUBJECT);

    // Lo guardado para la copia protegida: solo el cifrado (ni asunto ni cuerpo en sus tablas o blobs).
    let dump = app.table_dump(&["protected_messages", "protected_recipients", "draft_security", "jobs"]).await;
    assert!(!dump.contains(SECRET_BODY) && !dump.contains(SECRET_SUBJECT), "{dump}");
    assert!(!dump.contains(&token), "el token del enlace no se guarda en claro");
    let (pm_id, key): (String, String) = sqlx::query_as("SELECT id, blob_key FROM protected_messages").fetch_one(&app.db).await.unwrap();
    assert_eq!(app.ing.blobs.get(&key).await.unwrap(), crypto.ciphertext, "el blob es exactamente el cifrado del navegador");
    let secret_blobs = app.blob_files().into_iter().filter(|f| f == &crypto.ciphertext).count();
    assert_eq!(secret_blobs, 1);
    let ds: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM draft_security").fetch_one(&app.db).await.unwrap();
    assert_eq!(ds, 0, "las opciones del borrador se consumen al enviar");

    // Página pública: datos para pedir la contraseña, nunca el cifrado.
    let anon = reqwest::Client::new();
    let meta: Value = anon.get(format!("{b}/protected/{token}")).send().await.unwrap().json().await.unwrap();
    assert_eq!(meta["status"], "active");
    assert_eq!(meta["hint"], "el nombre del perro");
    assert_eq!(meta["iterations"], 600_000);
    assert!(meta.get("ciphertext").is_none());
    assert_eq!(anon.get(format!("{b}/protected/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA")).send().await.unwrap().status(), 404);

    // Contraseña incorrecta: quedan intentos; al quinto fallo, bloqueo temporal (aunque luego acierte).
    let wrong = STANDARD.encode([1u8; 32]);
    for left in (1..=4).rev() {
        let (st, v) = unlock(b, &token, &wrong, "203.0.113.7").await;
        assert_eq!(st, 403, "{v}");
        assert_eq!(v["remaining"], left);
    }
    let (st, v) = unlock(b, &token, &wrong, "203.0.113.7").await;
    assert_eq!(st, 429, "{v}");
    assert!(v["locked_until"].as_i64().unwrap() > util::now());
    assert_eq!(unlock(b, &token, &crypto.auth_b64(), "203.0.113.8").await.0, 429, "bloqueado aunque la contraseña sea buena");
    let meta: Value = anon.get(format!("{b}/protected/{token}")).send().await.unwrap().json().await.unwrap();
    assert_eq!(meta["status"], "locked");
    // Pasa el bloqueo: la buena abre y devuelve el cifrado.
    sqlx::query("UPDATE protected_recipients SET locked_until = ?").bind(util::now() - 1).execute(&app.db).await.unwrap();
    let (st, v) = unlock(b, &token, &crypto.auth_b64(), "203.0.113.8").await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(STANDARD.decode(v["ciphertext"].as_str().unwrap()).unwrap(), crypto.ciphertext);
    assert_eq!(v["owner"], false);

    // Límite por IP: con 30 fallos en la hora, esa IP no puede probar más (otra sí).
    sqlx::query("INSERT INTO protected_throttle (key, failures, window_start) VALUES ('ip:198.51.100.9', 29, ?)").bind(util::now()).execute(&app.db).await.unwrap();
    assert_eq!(unlock(b, &token, &wrong, "198.51.100.9").await.0, 403);
    assert_eq!(unlock(b, &token, &crypto.auth_b64(), "198.51.100.9").await.0, 429, "IP bloqueada");
    assert_eq!(unlock(b, &token, &crypto.auth_b64(), "203.0.113.20").await.0, 200);

    // Estado para el remitente: abierto.
    let sent_thread = get(&ana, format!("{b}/mail/threads?folder=sent")).await["threads"][0]["id"].as_str().unwrap().to_string();
    let sec = get(&ana, format!("{b}/mail/threads/{sent_thread}/security")).await;
    let entry = sec["messages"].as_object().unwrap().values().find(|e| e.get("protected").is_some()).unwrap().clone();
    assert_eq!(entry["protected"]["id"], pm_id);
    assert_eq!(entry["protected"]["status"], "active");
    let r = &entry["protected"]["recipients"][0];
    assert_eq!(r["address"], "cliente@fuera.test");
    assert!(r["opened_at"].as_i64().is_some(), "abierto");
    // Bruno no ve la conversación de Ana ni sus mensajes protegidos.
    assert_eq!(call(&bruno, Method::GET, format!("{b}/mail/threads/{sent_thread}/security"), None).await.0, 404);
    assert_eq!(post(&bruno, format!("{b}/mail/protected/{pm_id}/revoke"), json!({})).await.0, 404);
    assert_eq!(call(&bruno, Method::GET, format!("{b}/mail/protected/{pm_id}/replies"), None).await.0, 404);

    // Respuesta segura: llega como aviso al buzón de Ana, enhebrada con el enviado.
    let reply_ct = STANDARD.encode(b"respuesta-cifrada-opaca-0123456789");
    let bad = reqwest::Client::new()
        .post(format!("{b}/protected/{token}/reply"))
        .header("x-forwarded-for", "203.0.113.30")
        .json(&json!({"auth": wrong, "iv": STANDARD.encode([3u8; 12]), "ciphertext": reply_ct}))
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), 403, "responder también exige la contraseña");
    let r = reqwest::Client::new()
        .post(format!("{b}/protected/{token}/reply"))
        .header("x-forwarded-for", "203.0.113.30")
        .json(&json!({"auth": crypto.auth_b64(), "iv": STANDARD.encode([3u8; 12]), "ciphertext": reply_ct}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    app.drain().await;
    let t = get(&ana, format!("{b}/mail/threads/{sent_thread}")).await;
    let msgs = t["messages"].as_array().unwrap();
    assert_eq!(msgs.len(), 2, "el aviso se enhebra con el mensaje enviado: {t}");
    let notice = &msgs[1];
    assert!(notice["subject"].as_str().unwrap().contains("Respuesta protegida de cliente@fuera.test"));
    assert!(!notice["text_body"].as_str().unwrap().contains("respuesta-cifrada"));
    assert_eq!(notice["folder"], "inbox");
    let sec = get(&ana, format!("{b}/mail/threads/{sent_thread}/security")).await;
    assert_eq!(sec["messages"][notice["id"].as_str().unwrap()]["protected_reply"]["from"], "cliente@fuera.test");
    let rep = get(&ana, format!("{b}/mail/protected/{pm_id}/replies")).await;
    assert_eq!(rep["replies"].as_array().unwrap().len(), 1);
    assert_eq!(rep["replies"][0]["ciphertext"], reply_ct);
    assert_eq!(rep["iterations"], 600_000);
    // El destinatario ve sus respuestas al volver a abrir.
    let (_, v) = unlock(b, &token, &crypto.auth_b64(), "203.0.113.20").await;
    assert_eq!(v["replies"].as_array().unwrap().len(), 1);

    // Revocar: el contenido se borra al momento y el enlace deja de funcionar.
    let (st, _) = post(&ana, format!("{b}/mail/protected/{pm_id}/revoke"), json!({})).await;
    assert_eq!(st, 200);
    assert!(app.ing.blobs.get(&key).await.is_err(), "cifrado borrado");
    let meta: Value = anon.get(format!("{b}/protected/{token}")).send().await.unwrap().json().await.unwrap();
    assert_eq!(meta["status"], "revoked");
    assert!(meta.get("salt").is_none());
    let (st, v) = unlock(b, &token, &crypto.auth_b64(), "203.0.113.20").await;
    assert_eq!(st, 410);
    assert_eq!(v["status"], "revoked");
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM protected_replies WHERE blob_key IS NOT NULL").fetch_one(&app.db).await.unwrap();
    assert_eq!(left, 0, "las respuestas también se borran");
    assert_eq!(get(&ana, format!("{b}/mail/protected/{pm_id}/replies")).await["replies"], json!([]));
}

#[tokio::test]
async fn hard_lock_after_twenty_failures() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let crypto = FakeCrypto::new();
    let id = draft(&ana, b, json!({"to": ["x@fuera.test"], "subject": "s", "text": "t"})).await;
    call(&ana, Method::PUT, format!("{b}/mail/drafts/{id}/security"), Some(json!({"protection": crypto.protection(3600)}))).await;
    assert_eq!(post(&ana, format!("{b}/mail/drafts/{id}/send"), json!({"delay_seconds": 0})).await.0, 200);
    let token = token_from(&app.outbound().await[0].1);
    sqlx::query("UPDATE protected_recipients SET total_failures = 19").execute(&app.db).await.unwrap();
    let (st, v) = unlock(b, &token, &STANDARD.encode([2u8; 32]), "192.0.2.1").await;
    assert_eq!(st, 429);
    assert!(v["locked_until"].is_null(), "bloqueo definitivo: {v}");
    assert_eq!(unlock(b, &token, &crypto.auth_b64(), "192.0.2.2").await.0, 429);
}

#[tokio::test]
async fn expiry_job_tombstones_messages_and_protected_links() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;

    // Mensaje que caduca en 1 hora, con adjunto, a un interno.
    let (st, v) = post(&ana, format!("{b}/mail/uploads"), json!({"filename": "plan.txt", "content_type": "text/plain", "data": STANDARD.encode("adjunto-confidencial")})).await;
    assert_eq!(st, 200, "{v}");
    let up = v["uploads"][0]["id"].as_str().unwrap().to_string();
    let id = draft(&ana, b, json!({"to": ["bruno@rustmail.test"], "subject": "Efímero", "text": "palabraclave efimera", "attachments": [up]})).await;
    assert_eq!(call(&ana, Method::PUT, format!("{b}/mail/drafts/{id}/security"), Some(json!({"expires_in": 60}))).await.0, 400, "mínimo 5 minutos");
    let (st, v) = call(&ana, Method::PUT, format!("{b}/mail/drafts/{id}/security"), Some(json!({"expires_in": 3600}))).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["protected"], false);
    let (st, v) = post(&ana, format!("{b}/mail/drafts/{id}/send"), json!({"delay_seconds": 0})).await;
    assert_eq!(st, 200, "{v}");
    let sent_at = util::now();
    app.drain().await;
    let thread = inbox(&bruno, b).await[0]["id"].as_str().unwrap().to_string();
    let msg = get(&bruno, format!("{b}/mail/threads/{thread}")).await["messages"][0].clone();
    assert_eq!(msg["attachments"].as_array().unwrap().len(), 1);
    let sec = get(&bruno, format!("{b}/mail/threads/{thread}/security")).await;
    let e = &sec["messages"][msg["id"].as_str().unwrap()];
    assert!((e["expires_at"].as_i64().unwrap() - (sent_at + 3600)).abs() <= 2);
    assert_eq!(e["expired"], false);
    let old_key: String = sqlx::query_scalar("SELECT blob_key FROM message_expiry").fetch_one(&app.db).await.unwrap();
    assert_eq!(get(&bruno, format!("{b}/mail/threads?q=palabraclave")).await["threads"].as_array().unwrap().len(), 1);

    // Antes de tiempo, nada.
    let s = protected::sweep(&app.ing, sent_at + 3500).await.unwrap();
    assert_eq!(s.messages_expired, 0);
    // Vence: lápida en las dos copias (Enviados de Ana y Recibidos de Bruno), sin cuerpo, adjuntos ni blob.
    let s = protected::sweep(&app.ing, sent_at + 3700).await.unwrap();
    assert_eq!(s.messages_expired, 1);
    let msg = get(&bruno, format!("{b}/mail/threads/{thread}")).await["messages"][0].clone();
    assert_eq!(msg["text_body"].as_str().unwrap().trim(), TOMBSTONE);
    assert!(msg["html_body"].is_null());
    assert_eq!(msg["attachments"], json!([]));
    assert_eq!(msg["subject"], "Efímero", "queda la lápida con el asunto");
    let sent = get(&ana, format!("{b}/mail/threads?folder=sent")).await["threads"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(get(&ana, format!("{b}/mail/threads/{sent}")).await["messages"][0]["text_body"].as_str().unwrap().trim(), TOMBSTONE);
    assert!(app.ing.blobs.get(&old_key).await.is_err(), "MIME original borrado");
    assert!(
        app.blob_files().iter().all(|f| {
            let s = String::from_utf8_lossy(f);
            !s.contains("palabraclave") && !s.contains("adjunto-confidencial") && !s.contains("YWRqdW50by1jb25maWRlbmNpYWw")
        }),
        "ningún blob conserva el cuerpo ni el adjunto (tampoco la subida de Redactar)"
    );
    assert!(get(&bruno, format!("{b}/mail/threads?q=palabraclave")).await["threads"].as_array().unwrap().is_empty(), "fuera del índice de búsqueda");
    let sec = get(&bruno, format!("{b}/mail/threads/{thread}/security")).await;
    assert_eq!(sec["messages"][msg["id"].as_str().unwrap()]["expired"], true);
    assert_eq!(protected::sweep(&app.ing, sent_at + 7200).await.unwrap().messages_expired, 0, "una sola vez");

    // Enlace protegido que caduca: el barrido borra el cifrado y la página dice «caducado».
    // (el mensaje caduca en 10 min y el enlace en 7 días: el enlace caduca con el mensaje)
    let crypto = FakeCrypto::new();
    let id = draft(&ana, b, json!({"to": ["fuera@fuera.test"], "subject": "s", "text": "t"})).await;
    call(&ana, Method::PUT, format!("{b}/mail/drafts/{id}/security"), Some(json!({"expires_in": 600, "protection": crypto.protection(7 * 86400)}))).await;
    post(&ana, format!("{b}/mail/drafts/{id}/send"), json!({"delay_seconds": 0})).await;
    let token = token_from(&app.outbound().await.last().unwrap().1);
    let key: String = sqlx::query_scalar("SELECT blob_key FROM protected_messages").fetch_one(&app.db).await.unwrap();
    let s = protected::sweep(&app.ing, util::now() + 601).await.unwrap();
    assert_eq!(s.protected_expired, 1);
    assert!(app.ing.blobs.get(&key).await.is_err());
    let meta: Value = reqwest::Client::new().get(format!("{b}/protected/{token}")).send().await.unwrap().json().await.unwrap();
    assert_eq!(meta["status"], "expired");
    assert_eq!(unlock(b, &token, &crypto.auth_b64(), "192.0.2.5").await.0, 410);

    // Opciones de un borrador descartado: el barrido borra el cifrado huérfano.
    let id = draft(&ana, b, json!({"to": ["z@fuera.test"], "subject": "s", "text": "t"})).await;
    call(&ana, Method::PUT, format!("{b}/mail/drafts/{id}/security"), Some(json!({"protection": crypto.protection(3600)}))).await;
    let orphan: String = sqlx::query_scalar("SELECT blob_key FROM draft_security").fetch_one(&app.db).await.unwrap();
    assert_eq!(call(&ana, Method::DELETE, format!("{b}/mail/drafts/{id}"), None).await.0, 200);
    assert_eq!(protected::sweep(&app.ing, util::now() + 120).await.unwrap().orphans, 1);
    assert!(app.ing.blobs.get(&orphan).await.is_err());
}

#[tokio::test]
async fn protection_without_external_recipients_sends_normally() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let crypto = FakeCrypto::new();
    let id = draft(&ana, b, json!({"to": ["bruno@rustmail.test"], "subject": "Interno", "text": "hola"})).await;
    let (_, v) = call(&ana, Method::PUT, format!("{b}/mail/drafts/{id}/security"), Some(json!({"protection": crypto.protection(3600)}))).await;
    assert_eq!(v["external"], json!([]));
    assert_eq!(post(&ana, format!("{b}/mail/drafts/{id}/send"), json!({"delay_seconds": 0})).await.0, 200);
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM protected_messages").fetch_one(&app.db).await.unwrap();
    assert_eq!(n, 0);
    assert!(app.blob_files().iter().all(|f| f != &crypto.ciphertext), "el cifrado sin uso se borra");
}

#[tokio::test]
async fn hidden_aliases_create_deliver_disable_counters_and_isolation() {
    let app = start().await;
    let b = &app.base;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;

    let (st, v) = post(&ana, format!("{b}/mail/hidden-aliases"), json!({"note": "tienda de bicis"})).await;
    assert_eq!(st, 200, "{v}");
    let a = v["alias"].clone();
    let addr = a["address"].as_str().unwrap().to_string();
    let aid = a["id"].as_str().unwrap().to_string();
    assert!(addr.ends_with("@rustmail.test"), "{addr}");
    assert_eq!(addr.split('@').next().unwrap().split('.').count(), 3, "palabra.palabra.NN: {addr}");
    assert_eq!(a["enabled"], true);
    assert_eq!(a["note"], "tienda de bicis");
    let list = get(&ana, format!("{b}/mail/hidden-aliases")).await;
    assert_eq!(list["aliases"].as_array().unwrap().len(), 1);
    assert_eq!(list["settings"]["enabled"], true);
    // Identidades de Redactar: se puede enviar como el alias.
    let ids = get(&ana, format!("{b}/mail/identities")).await;
    assert!(ids["identities"].as_array().unwrap().iter().any(|i| i["email"] == addr.as_str()));

    // Aislamiento: Bruno no lo ve ni lo toca ni envía como él.
    assert!(get(&bruno, format!("{b}/mail/hidden-aliases")).await["aliases"].as_array().unwrap().is_empty());
    assert_eq!(call(&bruno, Method::PATCH, format!("{b}/mail/hidden-aliases/{aid}"), Some(json!({"enabled": false}))).await.0, 404);
    assert_eq!(call(&bruno, Method::DELETE, format!("{b}/mail/hidden-aliases/{addr}"), None).await.0, 404);
    let (st, _) = post(&bruno, format!("{b}/mail/send"), json!({"from": addr, "to": ["ana@rustmail.test"], "subject": "x", "text": "x"})).await;
    assert_eq!(st, 400);

    // Entrega: llega al buzón de Ana con la insignia del alias y suma «recibidos».
    let (st, v) = post(&bruno, format!("{b}/mail/send"), json!({"to": [addr], "subject": "Oferta bicis", "text": "Descuento"})).await;
    assert_eq!(st, 200, "{v}");
    app.drain().await;
    let t = inbox(&ana, b).await;
    assert_eq!(t.len(), 1);
    let th = t[0]["id"].as_str().unwrap().to_string();
    let m = get(&ana, format!("{b}/mail/threads/{th}")).await["messages"][0].clone();
    let mid = m["id"].as_str().unwrap().to_string();
    let sec = get(&ana, format!("{b}/mail/threads/{th}/security")).await;
    assert_eq!(sec["messages"][&mid]["alias"]["address"], addr.as_str());
    assert_eq!(sec["messages"][&mid]["alias"]["note"], "tienda de bicis");
    assert_eq!(get(&ana, format!("{b}/mail/hidden-aliases/for-message/{mid}")).await["alias"]["id"], aid.as_str());
    assert!(get(&bruno, format!("{b}/mail/hidden-aliases/for-message/{mid}")).await["alias"].is_null());
    let a = &get(&ana, format!("{b}/mail/hidden-aliases")).await["aliases"][0];
    assert_eq!(a["received"], 1);
    assert!(a["last_used_at"].as_i64().is_some());

    // Responder desde el alias: sale con el alias y sin el nombre real.
    let (st, v) = post(&ana, format!("{b}/mail/send"), json!({"from": addr, "to": ["bruno@rustmail.test"], "subject": "Re: Oferta bicis", "text": "Gracias", "reply_to_message_id": mid})).await;
    assert_eq!(st, 200, "{v}");
    app.drain().await;
    let bt = inbox(&bruno, b).await;
    let bm = get(&bruno, format!("{b}/mail/threads/{}", bt[0]["id"].as_str().unwrap())).await["messages"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(bm["from"]["email"], addr.as_str());
    assert!(bm["from"]["name"].is_null() || !bm["from"]["name"].as_str().unwrap().contains("Ana"), "{bm}");

    // Desactivado (rechazar): «no existe» y cuenta como bloqueado; en RCPT, 550.
    let (st, v) = call(&ana, Method::PATCH, format!("{b}/mail/hidden-aliases/{aid}"), Some(json!({"enabled": false}))).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["alias"]["on_disabled"], "reject");
    assert_eq!(post(&bruno, format!("{b}/mail/send"), json!({"to": [addr], "subject": "otra", "text": "x"})).await.0, 400);
    assert_eq!(Directory::new(app.db.clone()).check_recipient(&addr).await.unwrap(), RcptCheck::UnknownUser);
    let ids = get(&ana, format!("{b}/mail/identities")).await;
    assert!(!ids["identities"].as_array().unwrap().iter().any(|i| i["email"] == addr.as_str()), "desactivado no sirve de remitente");

    // Desactivado (descartar): se acepta sin avisar y no llega.
    let (st, _) = call(&ana, Method::PATCH, format!("{b}/mail/hidden-aliases/{addr}"), Some(json!({"on_disabled": "drop"}))).await;
    assert_eq!(st, 200);
    assert_eq!(call(&ana, Method::PATCH, format!("{b}/mail/hidden-aliases/{aid}"), Some(json!({"on_disabled": "otra"}))).await.0, 400);
    assert!(matches!(Directory::new(app.db.clone()).check_recipient(&addr).await.unwrap(), RcptCheck::Accept(_)));
    let (st, _) = post(&bruno, format!("{b}/mail/send"), json!({"to": [addr], "subject": "Spam", "text": "x"})).await;
    assert_eq!(st, 200);
    app.drain().await;
    assert_eq!(inbox(&ana, b).await.len(), 1, "descartado");
    let a = &get(&ana, format!("{b}/mail/hidden-aliases")).await["aliases"][0];
    assert_eq!(a["blocked"], 3, "dos rechazos (envío y RCPT) y un descarte: {a}");
    assert_eq!(a["received"], 1);

    // Reactivar y borrar.
    assert_eq!(call(&ana, Method::PATCH, format!("{b}/mail/hidden-aliases/{aid}"), Some(json!({"enabled": true, "note": "bicis (filtrado)"}))).await.0, 200);
    assert_eq!(call(&ana, Method::DELETE, format!("{b}/mail/hidden-aliases/{aid}"), None).await.0, 200);
    let sec = get(&ana, format!("{b}/mail/threads/{th}/security")).await;
    assert_eq!(sec["messages"][&mid]["alias"]["deleted"], true, "la insignia se mantiene");
    assert_eq!(Directory::new(app.db.clone()).check_recipient(&addr).await.unwrap(), RcptCheck::UnknownUser);

    // Ajustes de la organización: máximo por usuario, desactivar y dominio.
    assert_eq!(call(&bruno, Method::PUT, format!("{b}/admin/hidden-aliases"), Some(json!({"enabled": true, "max_per_user": 5}))).await.0, 403);
    let (st, v) = call(&ana, Method::PUT, format!("{b}/admin/hidden-aliases"), Some(json!({"enabled": true, "max_per_user": 1, "domain": "no-es-nuestro.test"}))).await;
    assert_eq!(st, 400, "{v}");
    let (st, v) = call(&ana, Method::PUT, format!("{b}/admin/hidden-aliases"), Some(json!({"enabled": true, "max_per_user": 1, "domain": "rustmail.test"}))).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(post(&bruno, format!("{b}/mail/hidden-aliases"), json!({})).await.0, 200);
    let (st, v) = post(&bruno, format!("{b}/mail/hidden-aliases"), json!({})).await;
    assert_eq!(st, 403, "máximo alcanzado (política, no conflicto): {v}");
    call(&ana, Method::PUT, format!("{b}/admin/hidden-aliases"), Some(json!({"enabled": false, "max_per_user": 10}))).await;
    assert_eq!(post(&ana, format!("{b}/mail/hidden-aliases"), json!({})).await.0, 403);
    // Cambio parcial: el dominio fijado antes se conserva.
    assert_eq!(call(&ana, Method::GET, format!("{b}/admin/hidden-aliases"), None).await.1["settings"]["domain"], "rustmail.test");
    assert_eq!(get(&ana, format!("{b}/mail/hidden-aliases")).await["settings"]["enabled"], false);
}

#[tokio::test]
async fn api_key_scopes_and_mcp_tools() {
    let app = start().await;
    let b = &app.base;
    let (ana_id, bruno_id): (String, String) = (
        sqlx::query_scalar("SELECT id FROM users WHERE email = 'ana@rustmail.test'").fetch_one(&app.db).await.unwrap(),
        sqlx::query_scalar("SELECT id FROM users WHERE email = 'bruno@rustmail.test'").fetch_one(&app.db).await.unwrap(),
    );
    let (_, read) = apikeys::create(&app.db, &ana_id, "lectura", Scope::Read, None).await.unwrap();
    let (_, write) = apikeys::create(&app.db, &ana_id, "escritura", Scope::Write, None).await.unwrap();
    let (_, bruno_write) = apikeys::create(&app.db, &bruno_id, "bruno", Scope::Write, None).await.unwrap();
    let c = reqwest::Client::new();
    let st = |r: reqwest::Response| r.status().as_u16();

    assert_eq!(st(c.get(format!("{b}/mail/hidden-aliases")).bearer_auth(&read).send().await.unwrap()), 200);
    assert_eq!(st(c.post(format!("{b}/mail/hidden-aliases")).bearer_auth(&read).json(&json!({})).send().await.unwrap()), 403);
    let r = c.post(format!("{b}/mail/hidden-aliases")).bearer_auth(&write).json(&json!({"note": "por clave"})).send().await.unwrap();
    assert_eq!(r.status(), 200);
    let addr = r.json::<Value>().await.unwrap()["alias"]["address"].as_str().unwrap().to_string();
    assert_eq!(st(c.patch(format!("{b}/mail/hidden-aliases/{addr}")).bearer_auth(&read).json(&json!({"enabled": false})).send().await.unwrap()), 403);
    assert_eq!(st(c.patch(format!("{b}/mail/hidden-aliases/{addr}")).bearer_auth(&bruno_write).json(&json!({"enabled": false})).send().await.unwrap()), 404);
    assert_eq!(st(c.put(format!("{b}/admin/hidden-aliases")).bearer_auth(&write).json(&json!({"enabled": false})).send().await.unwrap()), 403, "ajustes: alcance admin");
    assert_eq!(st(c.put(format!("{b}/mail/drafts/x/security")).bearer_auth(&read).json(&json!({})).send().await.unwrap()), 403);
    assert_eq!(st(c.post(format!("{b}/mail/protected/x/revoke")).bearer_auth(&read).send().await.unwrap()), 403);

    // MCP: la clave de lectura ve list_hidden_aliases pero no las de escritura.
    let mcp = |token: String, body: Value| {
        let c = c.clone();
        let url = format!("http://{}/mcp", app.addr);
        async move { c.post(url).bearer_auth(token).json(&body).send().await.unwrap().json::<Value>().await.unwrap() }
    };
    let names = |v: &Value| v["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let v = mcp(read.clone(), json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})).await;
    let n = names(&v);
    assert!(n.contains(&"list_hidden_aliases".into()) && !n.contains(&"create_hidden_alias".into()) && !n.contains(&"toggle_hidden_alias".into()));
    let v = mcp(write.clone(), json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})).await;
    assert!(names(&v).contains(&"toggle_hidden_alias".into()));
    let call = |id: i64, name: &str, args: Value| json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": args}});
    let v = mcp(write.clone(), call(3, "create_hidden_alias", json!({"note": "desde MCP"}))).await;
    assert_eq!(v["result"]["isError"], false, "{v}");
    let v = mcp(write.clone(), call(4, "toggle_hidden_alias", json!({"alias": addr, "enabled": false, "on_disabled": "drop"}))).await;
    assert_eq!(v["result"]["isError"], false, "{v}");
    assert_eq!(v["result"]["structuredContent"]["alias"]["enabled"], false);
    let v = mcp(read.clone(), call(5, "list_hidden_aliases", json!({}))).await;
    let list = v["result"]["structuredContent"]["aliases"].as_array().unwrap().clone();
    assert_eq!(list.len(), 2);
    assert!(list.iter().any(|a| a["note"] == "desde MCP"));
    let v = mcp(read.clone(), call(6, "toggle_hidden_alias", json!({"alias": addr, "enabled": true}))).await;
    assert_eq!(v["result"]["isError"], true, "lectura no puede escribir");
    let v = mcp(bruno_write.clone(), call(7, "toggle_hidden_alias", json!({"alias": addr, "enabled": true}))).await;
    assert_eq!(v["result"]["isError"], true, "alias de otro usuario");
}

#[tokio::test]
async fn cli_alias_new_ls_off_on() {
    let app = start().await;
    let ana_id: String = sqlx::query_scalar("SELECT id FROM users WHERE email = 'ana@rustmail.test'").fetch_one(&app.db).await.unwrap();
    let (_, token) = apikeys::create(&app.db, &ana_id, "cli", Scope::Write, None).await.unwrap();
    let url = app.base.trim_end_matches("/api").to_string();
    let home = tempfile::tempdir().unwrap();
    let run = |args: &'static [&'static str], extra: Option<String>| {
        let (url, token, home) = (url.clone(), token.clone(), home.path().to_path_buf());
        async move {
            let mut cmd = tokio::process::Command::new(env!("CARGO_BIN_EXE_rustmail-cli"));
            cmd.args(args);
            if let Some(e) = extra {
                cmd.arg(e);
            }
            let o = cmd.env("RUSTMAIL_URL", url).env("RUSTMAIL_TOKEN", token).env("XDG_CONFIG_HOME", &home).env("HOME", &home).output().await.unwrap();
            (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
        }
    };
    let (code, out, err) = run(&["--json", "alias", "new", "--note", "boletín"], None).await;
    assert_eq!(code, 0, "{out}{err}");
    let v: Value = serde_json::from_str(&out).unwrap();
    let addr = v["alias"]["address"].as_str().unwrap().to_string();
    assert_eq!(v["alias"]["note"], "boletín");
    let (code, out, _) = run(&["alias", "ls"], None).await;
    assert_eq!(code, 0);
    assert!(out.contains(&addr) && out.contains("boletín"), "{out}");
    let (code, out, err) = run(&["--json", "alias", "off", "--drop"], Some(addr.clone())).await;
    assert_eq!(code, 0, "{out}{err}");
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!((v["alias"]["enabled"].as_bool(), v["alias"]["on_disabled"].as_str()), (Some(false), Some("drop")));
    let (code, out, _) = run(&["alias", "on"], Some(addr.clone())).await;
    assert_eq!(code, 0);
    assert!(out.contains("Alias activado"), "{out}");
    let (code, _, err) = run(&["alias", "on", "hal_no_existe"], None).await;
    assert_ne!(code, 0);
    assert!(err.contains("no encontrado"), "{err}");
}
