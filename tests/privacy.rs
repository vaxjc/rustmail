//! Privacidad de punta a punta: proxy de imágenes (firma, SSRF, tipos y tamaño), rastreadores,
//! enlaces sin parámetros de seguimiento, avisos sobre el remitente, retención de IP y cabeceras
//! de seguridad.

use axum::{
    body::Body,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::Response,
    routing::get,
    Router,
};
use rustmail::{
    api::{self, AppState, HttpConfig},
    auth::NoAuth,
    blob::{BlobStore, FsBlobStore},
    db::{self, Db},
    events::Events,
    ingest::{self, Ingestor},
    privacy::{lookalike, proxy, retention},
    queue::Queue,
    settings,
    smtp::{InboundJob, InboundRecipient, INBOUND_JOB},
    users, util,
};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

struct App {
    root: String,
    base: String,
    db: Db,
    queue: Queue,
    ing: Ingestor,
    _dir: tempfile::TempDir,
}

async fn start_with(secure: bool) -> App {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let dir = tempfile::tempdir().unwrap();
    let db = db::connect(&format!("sqlite://{}/t.db?mode=rwc", dir.path().display())).await.unwrap();
    users::create_user(&db, "ana@rustmail.test", "Ana", "clave-segura-1").await.unwrap();
    users::create_user(&db, "bruno@rustmail.test", "Bruno", "clave-segura-2").await.unwrap();
    let web = dir.path().join("web");
    std::fs::create_dir_all(&web).unwrap();
    std::fs::write(web.join("index.html"), "<!doctype html><title>RustMail</title>").unwrap();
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
            base_url: if secure { "https://rustmail.test".into() } else { "http://rustmail.test".into() },
            ice_servers: json!([]),
            secure_cookies: secure,
            web_dir: web,
            hostname: "mx.rustmail.test".into(),
            smtp_addr: "127.0.0.1:2525".into(),
            max_message_bytes: 1024 * 1024,
            cloudflare_api: "http://127.0.0.1:9".into(),
        },
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, api::router(state).into_make_service_with_connect_info::<std::net::SocketAddr>()).await.unwrap()
    });
    App { root: format!("http://{addr}"), base: format!("http://{addr}/api"), db, queue, ing, _dir: dir }
}

async fn start() -> App {
    start_with(false).await
}

impl App {
    async fn login(&self, email: &str, password: &str) -> reqwest::Client {
        let c = reqwest::Client::builder().cookie_store(true).build().unwrap();
        let r = c.post(format!("{}/auth/login", self.base)).json(&json!({"email": email, "password": password})).send().await.unwrap();
        assert_eq!(r.status(), 200, "login {email}");
        c
    }

    /// Entrega un MIME crudo desde fuera al buzón de `to` y devuelve el id del hilo.
    async fn receive(&self, to: &str, raw: &str) -> String {
        let u = users::user_by_email(&self.db, to).await.unwrap().unwrap();
        let key = self.ing.blobs.put(raw.as_bytes()).await.unwrap();
        let job = InboundJob {
            blob_key: key.clone(),
            size: raw.len(),
            remote_ip: "198.51.100.7".into(),
            helo: "mail.example".into(),
            envelope_from: "rebotes@ejemplo.test".into(),
            recipients: vec![InboundRecipient { address: to.into(), mailbox_id: u.mailbox_id.clone() }],
            received_at: util::now(),
            trusted: false,
        };
        self.queue.enqueue(INBOUND_JOB, &job).await.unwrap();
        while ingest::run_once(&self.queue, &self.ing).await.unwrap() {}
        sqlx::query_scalar("SELECT thread_id FROM messages WHERE blob_key = ? AND mailbox_id = ?").bind(key).bind(u.mailbox_id).fetch_one(&self.db).await.unwrap()
    }

    async fn thread(&self, c: &reqwest::Client, id: &str) -> Value {
        let r = c.get(format!("{}/mail/threads/{id}", self.base)).send().await.unwrap();
        assert_eq!(r.status(), 200);
        r.json().await.unwrap()
    }

    async fn proxy_url(&self, email: &str, url: &str) -> String {
        let u = users::user_by_email(&self.db, email).await.unwrap().unwrap();
        let secret = proxy::secret(&self.db).await.unwrap();
        format!("{}{}", self.root, proxy::proxy_url(&secret, &u.mailbox_id, url))
    }
}

fn html_mail(from: &str, subject: &str, extra: &str, html: &str) -> String {
    format!(
        "From: {from}\r\nTo: ana@rustmail.test\r\nSubject: {subject}\r\nMessage-ID: <{}@ejemplo.test>\r\n{extra}MIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{html}\r\n",
        util::new_id("m")
    )
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89";

/// Servidor «remoto» de imágenes (en 127.0.0.1): guarda las cabeceras de cada petición.
async fn image_server() -> (String, Arc<Mutex<Vec<HeaderMap>>>) {
    let seen: Arc<Mutex<Vec<HeaderMap>>> = Arc::default();
    async fn png(State(s): State<Arc<Mutex<Vec<HeaderMap>>>>, h: HeaderMap) -> Response {
        s.lock().unwrap().push(h);
        Response::builder().header("content-type", "image/png").body(Body::from(PNG)).unwrap()
    }
    let app = Router::new()
        .route("/logo.png", get(png))
        .route("/pagina", get(|| async { Response::builder().header("content-type", "text/html").body(Body::from("<h1>hola</h1>")).unwrap() }))
        .route("/disfrazada", get(|| async { Response::builder().header("content-type", "image/png").body(Body::from("<html>no</html>")).unwrap() }))
        .route("/vector.svg", get(|| async { Response::builder().header("content-type", "image/svg+xml").body(Body::from("<svg/>")).unwrap() }))
        .route(
            "/enorme.png",
            get(|| async { Response::builder().header("content-type", "image/png").body(Body::from(vec![0u8; proxy::MAX_BYTES + 1])).unwrap() }),
        )
        .route("/a-metadatos", get(|| async { Response::builder().status(StatusCode::FOUND).header("location", "http://169.254.169.254/latest/meta-data/").body(Body::empty()).unwrap() }))
        .route("/a-logo", get(|| async { Response::builder().status(StatusCode::FOUND).header("location", "/logo.png").body(Body::empty()).unwrap() }))
        .with_state(seen.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (url, seen)
}

#[tokio::test]
async fn proxy_requires_signature_and_session() {
    let app = start().await;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let url = "https://tienda.example/logo.png";
    let good = app.proxy_url("ana@rustmail.test", url).await;

    // Sin sesión: 401.
    let r = reqwest::get(&good).await.unwrap();
    assert_eq!(r.status(), 401);
    // Sin firma (petición incompleta): 400. Con firma falsa o con la firma de otro buzón: 403.
    let enc = good.split("u=").nth(1).unwrap().split('&').next().unwrap().to_string();
    let r = ana.get(format!("{}/mail/proxy?u={enc}", app.base)).send().await.unwrap();
    assert_eq!(r.status(), 400);
    for bad in [
        format!("{}/mail/proxy?u={enc}&sig={}", app.base, "0".repeat(40)),
        app.proxy_url("bruno@rustmail.test", url).await,
    ] {
        let r = ana.get(&bad).send().await.unwrap();
        assert_eq!(r.status(), 403, "{bad}");
    }
    // Firma válida para otra URL: no sirve para esta.
    let other = app.proxy_url("ana@rustmail.test", "https://tienda.example/otra.png").await;
    let sig = other.split("sig=").nth(1).unwrap();
    let r = ana.get(format!("{}/mail/proxy?u={enc}&sig={sig}", app.base)).send().await.unwrap();
    assert_eq!(r.status(), 403);
}

#[tokio::test]
async fn ssrf_is_blocked() {
    let app = start().await;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let (img, seen) = image_server().await;
    let port = img.rsplit(':').next().unwrap().to_string();
    for target in [
        format!("{img}/logo.png"),
        format!("http://127.0.0.2:{port}/logo.png"),
        "http://10.0.0.1/x.png".to_string(),
        "http://192.168.1.1/x.png".to_string(),
        "http://169.254.169.254/latest/meta-data/".to_string(),
        format!("http://[::1]:{port}/logo.png"),
        format!("http://[::ffff:127.0.0.1]:{port}/logo.png"),
        // Formas raras de escribir 127.0.0.1: la URL se normaliza antes de comprobarla.
        format!("http://0x7f.1:{port}/logo.png"),
        format!("http://2130706433:{port}/logo.png"),
        // Un nombre que resuelve a una IP de bucle local (como haría un DNS rebinding).
        format!("http://localhost:{port}/logo.png"),
    ] {
        let r = ana.get(app.proxy_url("ana@rustmail.test", &target).await).send().await.unwrap();
        assert_eq!(r.status(), 403, "{target} debería estar bloqueado");
    }
    assert!(seen.lock().unwrap().is_empty(), "el servidor interno no debe recibir ninguna petición");
    // Esquemas que no son http(s): 400.
    for target in ["ftp://tienda.example/a.png", "file:///etc/passwd", "http://usuario:clave@tienda.example/a.png"] {
        let r = ana.get(app.proxy_url("ana@rustmail.test", target).await).send().await.unwrap();
        assert_eq!(r.status(), 400, "{target}");
    }
    // La comprobación tras resolver el DNS, directamente.
    let allow = proxy::AllowList::default();
    assert_eq!(proxy::resolve_checked("localhost", &allow).await.unwrap_err(), proxy::ProxyError::Forbidden);
}

#[tokio::test]
async fn proxy_fetches_images_safely_with_test_allowlist() {
    let app = start().await;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let (img, seen) = image_server().await;
    // Excepción solo para pruebas (desactivada por defecto).
    settings::set(&app.db, proxy::ALLOW_KEY, &"127.0.0.1".to_string()).await.unwrap();

    let r = ana.get(app.proxy_url("ana@rustmail.test", &format!("{img}/logo.png")).await).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()["content-type"], "image/png");
    assert_eq!(r.headers()["x-content-type-options"], "nosniff");
    assert!(r.headers()["cache-control"].to_str().unwrap().starts_with("private"));
    assert!(r.headers()["content-security-policy"].to_str().unwrap().contains("sandbox"));
    assert_eq!(&r.bytes().await.unwrap()[..], PNG);
    {
        let seen = seen.lock().unwrap();
        let h = &seen[0];
        assert!(h.get("cookie").is_none() && h.get("referer").is_none(), "{h:?}");
        let ua = h["user-agent"].to_str().unwrap();
        assert!(!ua.to_lowercase().contains("rustmail") && !ua.contains("reqwest"), "{ua}");
    }
    // Redirección dentro del servidor permitido: se sigue.
    let r = ana.get(app.proxy_url("ana@rustmail.test", &format!("{img}/a-logo")).await).send().await.unwrap();
    assert_eq!(r.status(), 200);
    // Redirección a los metadatos de la nube: bloqueada aunque el origen esté permitido.
    let r = ana.get(app.proxy_url("ana@rustmail.test", &format!("{img}/a-metadatos")).await).send().await.unwrap();
    assert_eq!(r.status(), 403);
    // Solo imágenes (sin SVG), nada que parezca HTML y nada de más de 10 MB.
    for (path, code) in [("/pagina", 415), ("/vector.svg", 415), ("/disfrazada", 415), ("/enorme.png", 413), ("/no-existe.png", 502)] {
        let r = ana.get(app.proxy_url("ana@rustmail.test", &format!("{img}{path}")).await).send().await.unwrap();
        assert_eq!(r.status().as_u16(), code, "{path}");
    }
    // La excepción es solo para esa IP.
    let port = img.rsplit(':').next().unwrap();
    let r = ana.get(app.proxy_url("ana@rustmail.test", &format!("http://[::1]:{port}/logo.png")).await).send().await.unwrap();
    assert_eq!(r.status(), 403);
}

#[tokio::test]
async fn trackers_are_stripped_and_counted() {
    let app = start().await;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;
    let html = r#"<p>Ofertas</p>
        <img src="https://tienda.example/logo.png" alt="Logo" width="200">
        <img src="https://tienda.example/abierto.gif" width="1" height="1">
        <img src="https://mailtrack.io/trace/mail/abc.png">
        <img src="https://x.us5.list-manage.com/track/open.php?u=1&id=2">
        <img src="https://www.google-analytics.com/collect?v=1&tid=UA-1&t=event" alt="">
        <img src="https://ad.doubleclick.net/ddm/ad/abc;ord=1" width="300" height="250">
        <table><tr><td style="background-image:url(https://tienda.example/fondo.jpg)">x</td></tr></table>
        <a href="https://tienda.example/oferta?id=7&utm_source=boletin&utm_medium=email&fbclid=xyz">Ver oferta</a>"#;
    let t = app.receive("ana@rustmail.test", &html_mail("Tienda <ofertas@tienda.example>", "Ofertas", "", html)).await;
    let v = app.thread(&ana, &t).await;
    let m = &v["messages"][0];
    let p = &m["privacy"];
    assert_eq!(p["trackers"], 5, "{p}");
    assert_eq!(p["tracker_domains"], json!(["ad.doubleclick.net", "mailtrack.io", "tienda.example", "www.google-analytics.com", "x.us5.list-manage.com"]));
    assert_eq!(p["remote_images"], 2);
    assert_eq!(p["images_blocked"], false);
    assert_eq!(p["links_cleaned"], 1);
    assert_eq!(p["mode"], "proxy");
    let body = m["html_body"].as_str().unwrap();
    assert!(!body.contains("mailtrack") && !body.contains("abierto.gif") && !body.contains("list-manage"), "{body}");
    assert!(!body.contains("google-analytics") && !body.contains("doubleclick"), "{body}");
    assert!(!body.contains("src=\"https://"), "las imágenes no deben cargarse directamente: {body}");
    assert_eq!(body.matches("/api/mail/proxy?u=").count(), 2, "{body}");
    assert!(body.contains("href=\"https://tienda.example/oferta?id=7\""), "{body}");
    assert!(body.contains("rel=\"noopener noreferrer\""));

    // «Preguntar»: bloqueadas hasta pulsar «Mostrar imágenes».
    let r = ana.put(format!("{}/mail/privacy", app.base)).json(&json!({"remote_images": "ask"})).send().await.unwrap();
    assert_eq!(r.status(), 200);
    let v = app.thread(&ana, &t).await;
    let m = &v["messages"][0];
    assert_eq!(m["privacy"]["images_blocked"], true);
    assert_eq!(m["privacy"]["trackers"], 5);
    assert!(!m["html_body"].as_str().unwrap().contains("/api/mail/proxy"));
    let id = m["id"].as_str().unwrap();
    let shown: Value = ana.get(format!("{}/mail/messages/{id}/body?images=show", app.base)).send().await.unwrap().json().await.unwrap();
    assert_eq!(shown["privacy"]["images_blocked"], false);
    assert_eq!(shown["html_body"].as_str().unwrap().matches("/api/mail/proxy?u=").count(), 2);
    // Otro usuario no puede pedir el cuerpo de un mensaje ajeno.
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    assert_eq!(bruno.get(format!("{}/mail/messages/{id}/body", app.base)).send().await.unwrap().status(), 404);

    // «Mostrar siempre las imágenes de este remitente».
    let r = ana.post(format!("{}/mail/privacy/senders", app.base)).json(&json!({"address": "Ofertas@Tienda.example"})).send().await.unwrap();
    let prefs: Value = r.json().await.unwrap();
    assert_eq!(prefs["allowed_senders"], json!(["ofertas@tienda.example"]));
    let v = app.thread(&ana, &t).await;
    assert_eq!(v["messages"][0]["privacy"]["images_blocked"], false);
    assert_eq!(v["messages"][0]["privacy"]["sender_allowed"], true);

    // «Nunca»: ni con el botón (salvo remitentes de la lista).
    ana.delete(format!("{}/mail/privacy/senders/ofertas@tienda.example", app.base)).send().await.unwrap();
    ana.put(format!("{}/mail/privacy", app.base)).json(&json!({"remote_images": "never", "confirm_links": true})).send().await.unwrap();
    let shown: Value = ana.get(format!("{}/mail/messages/{id}/body?images=show", app.base)).send().await.unwrap().json().await.unwrap();
    assert_eq!(shown["privacy"]["images_blocked"], true);
    assert_eq!(shown["privacy"]["can_show"], false);
    let prefs: Value = ana.get(format!("{}/mail/privacy", app.base)).send().await.unwrap().json().await.unwrap();
    assert_eq!(prefs, json!({"remote_images": "never", "confirm_links": true, "allowed_senders": []}));
    let r = ana.put(format!("{}/mail/privacy", app.base)).json(&json!({"remote_images": "a veces"})).send().await.unwrap();
    assert_eq!(r.status(), 400);
}

#[tokio::test]
async fn sender_warnings() {
    let app = start().await;
    let ana = app.login("ana@rustmail.test", "clave-segura-1").await;

    // Dice ser de la organización y no pasa la autenticación: suplantación.
    let t = app.receive("ana@rustmail.test", &html_mail("Director <director@rustmail.test>", "Transferencia urgente", "", "<p>Paga esto hoy</p>")).await;
    sqlx::query("UPDATE messages SET spf = 'fail', dkim = 'none', dmarc = 'fail' WHERE thread_id = ?").bind(&t).execute(&app.db).await.unwrap();
    let s = &app.thread(&ana, &t).await["messages"][0]["sender"];
    assert_eq!(s["auth"], "fail");
    assert_eq!(s["spoofed_org"], true);

    // Dominio parecido al de la organización, primera vez y Reply-To a otro dominio.
    let raw = html_mail("Soporte <soporte@rustrnail.test>", "Tu cuenta", "Reply-To: cobros@pagos-rapidos.example\r\n", "<p>Verifica tu cuenta</p>");
    let t = app.receive("ana@rustmail.test", &raw).await;
    let s = &app.thread(&ana, &t).await["messages"][0]["sender"];
    assert_eq!(s["first_time"], true, "{s}");
    assert_eq!(s["lookalike"]["target"], "rustmail.test");
    assert_eq!(s["lookalike"]["reason"], "homoglyph");
    assert_eq!(s["lookalike"]["org"], true);
    assert_eq!(s["reply_to"]["domain"], "pagos-rapidos.example");
    assert_eq!(s["spoofed_org"], false);
    assert_eq!(s["auth"], "unknown");

    // SPF y DKIM fallan a la vez (sin DMARC publicado): aviso de autenticación.
    sqlx::query("UPDATE messages SET spf = 'softfail', dkim = 'fail', dmarc = 'none' WHERE thread_id = ?").bind(&t).execute(&app.db).await.unwrap();
    assert_eq!(app.thread(&ana, &t).await["messages"][0]["sender"]["auth"], "fail");

    // Segundo correo de la misma dirección: ya no es la primera vez. Verificado: ✓.
    let t2 = app.receive("ana@rustmail.test", &html_mail("Soporte <soporte@rustrnail.test>", "Otra cosa", "", "<p>Hola</p>")).await;
    sqlx::query("UPDATE messages SET spf = 'pass', dkim = 'pass', dmarc = 'pass' WHERE thread_id = ?").bind(&t2).execute(&app.db).await.unwrap();
    let s = &app.thread(&ana, &t2).await["messages"][0]["sender"];
    assert_eq!(s["first_time"], false);
    assert_eq!(s["auth"], "pass");

    // Un compañero (usuario de RustMail) no es «primera vez» y sus mensajes propios no llevan avisos.
    let t3 = app.receive("ana@rustmail.test", &html_mail("Bruno <bruno@rustmail.test>", "Hola", "", "<p>Hola</p>")).await;
    sqlx::query("UPDATE messages SET spf = 'pass', dkim = 'pass', dmarc = 'pass' WHERE thread_id = ?").bind(&t3).execute(&app.db).await.unwrap();
    let s = &app.thread(&ana, &t3).await["messages"][0]["sender"];
    assert_eq!((s["first_time"].clone(), s["spoofed_org"].clone(), s["lookalike"].clone()), (json!(false), json!(false), Value::Null));
}

#[test]
fn lookalike_detection() {
    let org = vec!["rustmail.com".to_string()];
    let friends = vec!["proveedor.example".to_string()];
    let cases = [
        ("rustrnail.com", Some(lookalike::Reason::Homoglyph)),
        ("rustm\u{430}il.com", Some(lookalike::Reason::Homoglyph)), // «а» cirílica
        ("rustmaill.com", Some(lookalike::Reason::Typo)),
        ("rustmal.com", Some(lookalike::Reason::Typo)),
        ("rustmail.co", Some(lookalike::Reason::OtherSuffix)),
        ("rustmail.com.verificar.example", Some(lookalike::Reason::Embedded)),
        ("proveedorr.example", Some(lookalike::Reason::Typo)),
        ("rustmail.com", None),
        ("mail.rustmail.com", None),
        ("tienda.example", None),
    ];
    for (d, want) in cases {
        let got = lookalike::find(d, &org, &friends).map(|l| l.reason);
        assert_eq!(got, want, "{d}");
    }
    // Punycode: se detecta y se muestra en Unicode.
    let l = lookalike::find("xn--80ak6aa92e.com", &[], &["apple.com".to_string()]).unwrap();
    assert_eq!((l.domain.as_str(), l.reason), ("аррӏе.com", lookalike::Reason::Homoglyph));
}

#[tokio::test]
async fn ip_retention_and_cleanup() {
    let app = start().await;
    let admin = app.login("ana@rustmail.test", "clave-segura-1").await;
    let bruno = app.login("bruno@rustmail.test", "clave-segura-2").await;
    let now = util::now();
    let old = now - 40 * 86400;
    let recent = now - 2 * 86400;
    let uid: String = sqlx::query_scalar("SELECT id FROM users WHERE email = 'bruno@rustmail.test'").fetch_one(&app.db).await.unwrap();

    // Por defecto: 30 días.
    let v: Value = admin.get(format!("{}/admin/privacy", app.base)).send().await.unwrap().json().await.unwrap();
    assert_eq!(v["ip_retention_days"], 30);
    assert_eq!(v["proxy_private_allowed"], false);

    let t = app.receive("ana@rustmail.test", &html_mail("x@tienda.example", "a", "", "<p>a</p>")).await;
    let t_old = app.receive("ana@rustmail.test", &html_mail("y@tienda.example", "b", "", "<p>b</p>")).await;
    sqlx::query("UPDATE messages SET received_at = ? WHERE thread_id = ?").bind(old).bind(&t_old).execute(&app.db).await.unwrap();
    sqlx::query("UPDATE jobs SET created_at = ? WHERE kind = 'inbound'").bind(old).execute(&app.db).await.unwrap();
    for (at, ip) in [(old, "203.0.113.1"), (recent, "203.0.113.2")] {
        sqlx::query("INSERT INTO security_events (user_id, kind, ip, created_at) VALUES (?, 'prueba', ?, ?)").bind(&uid).bind(ip).bind(at).execute(&app.db).await.unwrap();
        sqlx::query("INSERT INTO sessions (token_hash, user_id, created_at, expires_at, ip) VALUES (?, ?, ?, ?, ?)")
            .bind(util::new_id("h"))
            .bind(&uid)
            .bind(at)
            .bind(now + 86400)
            .bind(ip)
            .execute(&app.db)
            .await
            .unwrap();
    }
    let c = retention::cleanup(&app.db).await.unwrap();
    assert_eq!((c.messages, c.sessions, c.security_events), (1, 1, 1), "{c:?}");
    assert!(c.jobs >= 2, "{c:?}");
    let ip = |sql: &'static str| {
        let db = app.db.clone();
        async move { sqlx::query_scalar::<_, Option<String>>(sql).fetch_all(&db).await.unwrap() }
    };
    assert_eq!(ip("SELECT ip FROM security_events WHERE kind = 'prueba' ORDER BY created_at").await, vec![None, Some("203.0.113.2".into())]);
    let msg_ips: Vec<(String, Option<String>)> = sqlx::query_as("SELECT thread_id, remote_ip FROM messages").fetch_all(&app.db).await.unwrap();
    for (th, ip) in msg_ips {
        if th == t_old { assert_eq!(ip, None) } else if th == t { assert_eq!(ip.as_deref(), Some("198.51.100.7")) }
    }
    let payloads: Vec<String> = sqlx::query_scalar("SELECT payload FROM jobs WHERE kind = 'inbound'").fetch_all(&app.db).await.unwrap();
    assert!(payloads.iter().all(|p| p.contains("\"remote_ip\":\"0.0.0.0\"")), "{payloads:?}");

    // Solo administradores, y solo plazos admitidos.
    let r = bruno.put(format!("{}/admin/privacy", app.base)).json(&json!({"ip_retention_days": 0})).send().await.unwrap();
    assert_eq!(r.status(), 403);
    let r = admin.put(format!("{}/admin/privacy", app.base)).json(&json!({"ip_retention_days": 15})).send().await.unwrap();
    assert_eq!(r.status(), 400);

    // «No registrar IPs»: se borran todas y no se guardan nuevas.
    let r = admin.put(format!("{}/admin/privacy", app.base)).json(&json!({"ip_retention_days": 0})).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(ip("SELECT ip FROM security_events WHERE ip IS NOT NULL").await.len(), 0);
    assert_eq!(ip("SELECT ip FROM sessions WHERE ip IS NOT NULL").await.len(), 0);
    assert_eq!(ip("SELECT remote_ip FROM messages WHERE remote_ip IS NOT NULL").await.len(), 0);
    let _again = app.login("bruno@rustmail.test", "clave-segura-2").await;
    app.receive("ana@rustmail.test", &html_mail("z@tienda.example", "c", "", "<p>c</p>")).await;
    assert_eq!(ip("SELECT ip FROM sessions WHERE ip IS NOT NULL").await.len(), 0);
    assert_eq!(ip("SELECT ip FROM security_events WHERE ip IS NOT NULL").await.len(), 0);
    assert_eq!(ip("SELECT remote_ip FROM messages WHERE remote_ip IS NOT NULL").await.len(), 0);
    assert!(sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM security_events WHERE kind LIKE 'login:%'").fetch_one(&app.db).await.unwrap() > 0);

    // Contacto de security.txt.
    let r = admin.put(format!("{}/admin/privacy", app.base)).json(&json!({"security_contact": "javascript:alert(1)"})).send().await.unwrap();
    assert_eq!(r.status(), 400);
    let r = admin.put(format!("{}/admin/privacy", app.base)).json(&json!({"security_contact": "seguridad@rustmail.test"})).send().await.unwrap();
    assert_eq!(r.status(), 200);
    let txt = reqwest::get(format!("{}/.well-known/security.txt", app.root)).await.unwrap().text().await.unwrap();
    assert!(txt.contains("Contact: mailto:seguridad@rustmail.test"), "{txt}");
    assert!(txt.contains("Expires: "));
}

#[tokio::test]
async fn security_headers_present() {
    let app = start().await;
    // App (SPA), API y security.txt.
    for (path, csp_part) in [("/", "script-src 'self'"), ("/mail/inbox", "script-src 'self'"), ("/api/auth/me", "default-src 'none'"), ("/.well-known/security.txt", "script-src 'self'")] {
        let r = reqwest::get(format!("{}{path}", app.root)).await.unwrap();
        let h = r.headers();
        assert_eq!(h["x-content-type-options"], "nosniff", "{path}");
        assert_eq!(h["x-frame-options"], "DENY", "{path}");
        assert!(h["referrer-policy"].to_str().unwrap().contains("origin"), "{path}");
        let pp = h["permissions-policy"].to_str().unwrap();
        assert!(pp.contains("camera=(self)") && pp.contains("microphone=(self)") && pp.contains("display-capture=(self)"), "{pp}");
        let csp = h["content-security-policy"].to_str().unwrap();
        assert!(csp.contains(csp_part) && csp.contains("frame-ancestors 'none'"), "{path}: {csp}");
        assert!(!csp.contains("unsafe-eval"));
        assert!(h.get("strict-transport-security").is_none(), "sin HTTPS no hay HSTS");
    }
    let txt = reqwest::get(format!("{}/.well-known/security.txt", app.root)).await.unwrap();
    assert_eq!(txt.status(), 200);
    assert!(txt.headers()["content-type"].to_str().unwrap().starts_with("text/plain"));
    let txt = txt.text().await.unwrap();
    assert!(txt.contains("Contact: mailto:security@rustmail.test") && txt.contains("Canonical: http://rustmail.test/.well-known/security.txt"), "{txt}");

    // Con HTTPS: HSTS.
    let secure = start_with(true).await;
    let r = reqwest::get(format!("{}/api/auth/me", secure.root)).await.unwrap();
    assert!(r.headers()["strict-transport-security"].to_str().unwrap().starts_with("max-age="));
}
