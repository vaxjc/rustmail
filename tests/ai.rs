//! IA: configuración de la organización y del usuario, prueba de conexión, consumo y cupo.

use rustmail::{
    api::{self, AppState, HttpConfig},
    auth::NoAuth,
    blob::{BlobStore, FsBlobStore},
    db::{self, Db},
    events::Events,
    ingest::Ingestor,
    queue::Queue,
    users,
};
use reqwest::Method;
use serde_json::{json, Value};
use std::sync::Arc;

mod support;
use support::ai_mock::{AiMock, Reply};

struct App {
    base: String,
    db: Db,
    _dir: tempfile::TempDir,
}

async fn start() -> App {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let dir = tempfile::tempdir().unwrap();
    let db = db::connect(&format!("sqlite://{}/t.db?mode=rwc", dir.path().display())).await.unwrap();
    users::create_user(&db, "ana@rustmail.test", "Ana Ventas", "clave-segura-1").await.unwrap();
    users::create_user(&db, "bruno@rustmail.test", "Bruno Soporte", "clave-segura-2").await.unwrap();
    sqlx::query("UPDATE users SET is_admin = 1 WHERE email = 'ana@rustmail.test'").execute(&db).await.unwrap();
    let blobs: Arc<dyn BlobStore> = Arc::new(FsBlobStore::new(dir.path().join("blobs")));
    let events = Events::default();
    let ing = Ingestor::new(db.clone(), blobs, Arc::new(NoAuth), events.clone());
    let queue = Queue::new(db.clone());
    let state = AppState::new(
        db.clone(),
        ing,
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
    App { base: format!("http://{addr}/api"), db, _dir: dir }
}

async fn login(app: &App, email: &str, password: &str) -> reqwest::Client {
    let c = reqwest::Client::builder().cookie_store(true).build().unwrap();
    let r = c.post(format!("{}/auth/login", app.base)).json(&json!({"email": email, "password": password})).send().await.unwrap();
    assert_eq!(r.status(), 200, "login {email}");
    c
}

async fn call(c: &reqwest::Client, method: Method, url: String, body: Option<Value>) -> (u16, Value) {
    let mut r = c.request(method, &url);
    if let Some(b) = body {
        r = r.json(&b);
    }
    let r = r.send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
}

#[tokio::test]
async fn admin_config_test_status_quota_and_own_key() {
    let app = start().await;
    let b = &app.base;
    let mock = AiMock::start().await;
    let ana = login(&app, "ana@rustmail.test", "clave-segura-1").await;
    let bruno = login(&app, "bruno@rustmail.test", "clave-segura-2").await;

    // Sin configurar: apagada.
    let (st, v) = call(&bruno, Method::GET, format!("{b}/ai/status"), None).await;
    assert_eq!(st, 200);
    assert_eq!(v["available"], false);
    assert!(v["reason"].as_str().unwrap().contains("no está activada"), "{v}");
    // Solo administradores.
    assert_eq!(call(&bruno, Method::GET, format!("{b}/admin/ai"), None).await.0, 403);

    // No se puede activar sin clave.
    let (st, v) = call(&ana, Method::PUT, format!("{b}/admin/ai"), Some(json!({"enabled": true}))).await;
    assert_eq!(st, 400, "{v}");
    assert!(v["error"].as_str().unwrap().contains("clave"));

    // Claude (formato Anthropic) contra el proveedor falso.
    let (st, v) = call(
        &ana,
        Method::PUT,
        format!("{b}/admin/ai"),
        Some(json!({"provider": {"kind": "anthropic", "base_url": mock.url, "api_key": "sk-ant-prueba-1234"}, "enabled": true, "org_instructions": "Firma siempre como Equipo RustMail."})),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["provider"]["key_hint"], "…1234");
    assert!(v.to_string().find("sk-ant-prueba").is_none(), "la clave nunca vuelve entera");
    assert_eq!(v["provider"]["effective_model"], "claude-opus-5-5");
    assert_eq!(v["provider"]["effective_fast_model"], "claude-haiku-5-5");

    // Prueba de conexión: modelos y respuesta.
    mock.always(Reply::text("OK"));
    let (st, v) = call(&ana, Method::POST, format!("{b}/admin/ai/test"), Some(json!({}))).await;
    assert_eq!(st, 200);
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(v["reply"], "OK");
    assert_eq!(v["models"], json!(["modelo-a", "modelo-b"]));
    let (_, headers, body) = mock.requests().into_iter().find(|(p, _, _)| p == "/v1/messages").unwrap();
    assert_eq!(headers["x-api-key"], "sk-ant-prueba-1234");
    assert_eq!(headers["anthropic-version"], "2026-10-21");
    assert_eq!(headers["anthropic-beta"], "server-side-fallback-2026-07-01");
    assert_eq!(body["model"], "claude-opus-5-5");
    assert_eq!(body["stream"], true);
    assert!(body.get("temperature").is_none());

    // Errores del proveedor: mensaje claro, no 500.
    mock.always(Reply::Error(401, "invalid x-api-key".into()));
    let (_, v) = call(&ana, Method::POST, format!("{b}/admin/ai/test"), Some(json!({}))).await;
    assert_eq!(v["ok"], false);
    assert!(v["error"].as_str().unwrap().contains("clave de API no es válida"), "{v}");

    // Estado para un usuario.
    let (_, v) = call(&bruno, Method::GET, format!("{b}/ai/status"), None).await;
    assert_eq!(v["available"], true, "{v}");
    assert_eq!(v["provider"], "Anthropic (Claude)");
    assert_eq!(v["features"]["writing"], true);

    // Cupo: con la clave de la organización, se agota.
    call(&ana, Method::PUT, format!("{b}/admin/ai"), Some(json!({"monthly_tokens_per_user": 50}))).await;
    sqlx::query("INSERT INTO ai_usage (user_id, feature, model, input_tokens, output_tokens, org_key, created_at) SELECT id, 'writing', 'm', 40, 20, 1, strftime('%s','now') FROM users WHERE email = 'bruno@rustmail.test'")
        .execute(&app.db)
        .await
        .unwrap();
    let (_, v) = call(&bruno, Method::GET, format!("{b}/ai/status"), None).await;
    assert_eq!(v["month_tokens"], 60);
    assert_eq!(v["monthly_limit"], 50);
    let (_, v) = call(&ana, Method::GET, format!("{b}/admin/ai"), None).await;
    assert_eq!(v["usage"]["users"][0]["email"], "bruno@rustmail.test", "{v}");

    // Clave propia (formato OpenAI, p. ej. Ollama): sin cupo y con su propio proveedor.
    mock.always(Reply::text("OK"));
    let (st, v) = call(
        &bruno,
        Method::PUT,
        format!("{b}/ai/settings"),
        Some(json!({"own": {"kind": "ollama", "base_url": mock.openai_base(), "model": "llama-local"}, "instructions": "Escribe corto.", "digest_hour": 7})),
    )
    .await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["own"]["kind"], "ollama");
    let (_, v) = call(&bruno, Method::POST, format!("{b}/ai/settings/test"), Some(json!({}))).await;
    assert_eq!(v["ok"], true, "{v}");
    let (_, _, body) = mock.requests().into_iter().rev().find(|(p, _, _)| p == "/v1/chat/completions").unwrap();
    assert_eq!(body["model"], "llama-local");
    assert!(body.get("max_tokens").is_some());
    let (_, v) = call(&bruno, Method::GET, format!("{b}/ai/status"), None).await;
    assert_eq!(v["own_key"], true);
    assert_eq!(v["provider"], "Ollama");

    // Si la organización prohíbe claves propias, vuelve a la de la organización.
    call(&ana, Method::PUT, format!("{b}/admin/ai"), Some(json!({"allow_user_keys": false}))).await;
    let (_, v) = call(&bruno, Method::GET, format!("{b}/ai/status"), None).await;
    assert_eq!(v["own_key"], false);
    assert_eq!(call(&bruno, Method::POST, format!("{b}/ai/settings/test"), Some(json!({}))).await.0, 403);

    // El usuario puede apagarla.
    call(&bruno, Method::PUT, format!("{b}/ai/settings"), Some(json!({"disabled": true}))).await;
    let (_, v) = call(&bruno, Method::GET, format!("{b}/ai/status"), None).await;
    assert_eq!(v["available"], false);

    // Con claves de API: los ajustes (con claves de proveedores) son solo web.
    let (_, k) = call(&ana, Method::POST, format!("{b}/account/api-keys"), Some(json!({"name": "x", "scope": "admin"}))).await;
    let token = k["token"].as_str().unwrap();
    let anon = reqwest::Client::new();
    assert_eq!(anon.get(format!("{b}/admin/ai")).bearer_auth(token).send().await.unwrap().status(), 403);
    assert_eq!(anon.get(format!("{b}/ai/settings")).bearer_auth(token).send().await.unwrap().status(), 403);
    assert_eq!(anon.get(format!("{b}/ai/status")).bearer_auth(token).send().await.unwrap().status(), 200);
}

#[tokio::test]
async fn model_lists_for_own_and_org_provider() {
    let app = start().await;
    let b = &app.base;
    let mock = AiMock::start().await;
    let ana = login(&app, "ana@rustmail.test", "clave-segura-1").await;
    let bruno = login(&app, "bruno@rustmail.test", "clave-segura-2").await;
    let url = format!("{b}/ai/settings/models");

    // Sin sesión: 401. Con clave de API: solo web.
    let anon = reqwest::Client::new();
    assert_eq!(anon.post(&url).json(&json!({})).send().await.unwrap().status(), 401);
    let (_, k) = call(&bruno, Method::POST, format!("{b}/account/api-keys"), Some(json!({"name": "x", "scope": "write"}))).await;
    assert_eq!(anon.post(&url).bearer_auth(k["token"].as_str().unwrap()).json(&json!({})).send().await.unwrap().status(), 403);

    // La organización no permite claves propias: 403.
    call(&ana, Method::PUT, format!("{b}/admin/ai"), Some(json!({"allow_user_keys": false}))).await;
    assert_eq!(call(&bruno, Method::POST, url.clone(), Some(json!({}))).await.0, 403);
    call(&ana, Method::PUT, format!("{b}/admin/ai"), Some(json!({"allow_user_keys": true}))).await;

    // Sin clave: 400 con un mensaje claro (no se llama al proveedor).
    let (st, v) = call(&bruno, Method::POST, url.clone(), Some(json!({"kind": "openai", "base_url": mock.openai_base()}))).await;
    assert_eq!(st, 400, "{v}");
    assert!(v["error"].as_str().unwrap().contains("Falta la clave de API de OpenAI"), "{v}");

    // Con la clave del formulario (sin guardarla).
    let (st, v) = call(&bruno, Method::POST, url.clone(), Some(json!({"kind": "openai", "base_url": mock.openai_base(), "api_key": "sk-formulario"}))).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["models"], json!([{"id": "modelo-a"}, {"id": "modelo-b"}]));
    let (_, h, _) = mock.requests().into_iter().rev().find(|(p, _, _)| p == "/v1/models").unwrap();
    assert_eq!(h["authorization"], "Bearer sk-formulario");
    let (_, v) = call(&bruno, Method::GET, format!("{b}/ai/settings"), None).await;
    assert!(v["own"].is_null(), "listar no guarda nada: {v}");

    // Con la clave guardada, si no llega otra y no cambian el proveedor ni la URL.
    call(&bruno, Method::PUT, format!("{b}/ai/settings"), Some(json!({"own": {"kind": "openai", "base_url": mock.openai_base(), "api_key": "sk-guardada", "model": "modelo-a"}}))).await;
    mock.clear();
    let (st, v) = call(&bruno, Method::POST, url.clone(), Some(json!({"kind": "openai", "base_url": mock.openai_base()}))).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["models"][1]["id"], "modelo-b");
    assert_eq!(mock.requests()[0].1["authorization"], "Bearer sk-guardada");
    // Sin cuerpo: el proveedor guardado tal cual.
    assert_eq!(call(&bruno, Method::POST, url.clone(), None).await.0, 200);

    // Otra URL: la clave guardada no viaja a otro servidor.
    mock.clear();
    let (st, v) = call(&bruno, Method::POST, url.clone(), Some(json!({"kind": "openai", "base_url": format!("{}/v1/openai", mock.url)}))).await;
    assert_eq!(st, 400, "{v}");
    assert!(mock.requests().is_empty());
    // «Probar» con otra URL tampoco manda la clave guardada.
    let (_, v) = call(&bruno, Method::POST, format!("{b}/ai/settings/test"), Some(json!({"kind": "openai", "base_url": format!("{}/v1/openai", mock.url)}))).await;
    assert_eq!(v["ok"], false, "{v}");
    assert!(mock.requests().iter().all(|(_, h, _)| h.get("authorization").is_none()), "la clave guardada no debe viajar: {:?}", mock.requests());

    // Las mismas reglas de URL que al probar o guardar: solo http(s).
    for bad_url in ["file:///etc/passwd", "ftp://127.0.0.1/", "gopher://x"] {
        let body = json!({"kind": "compatible", "base_url": bad_url, "model": "m"});
        let (st, v) = call(&bruno, Method::POST, url.clone(), Some(body.clone())).await;
        assert_eq!(st, 400, "{bad_url}: {v}");
        assert!(v["error"].as_str().unwrap().contains("http"), "{v}");
        assert_eq!(call(&bruno, Method::POST, format!("{b}/ai/settings/test"), Some(body)).await.0, 400, "la prueba también lo rechaza");
    }

    // Ollama sin clave: API compatible (/v1) o nativa (/api/tags).
    let (st, v) = call(&bruno, Method::POST, url.clone(), Some(json!({"kind": "ollama", "base_url": mock.openai_base()}))).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["models"][0]["id"], "modelo-a");
    let (st, v) = call(&bruno, Method::POST, url.clone(), Some(json!({"kind": "ollama", "base_url": mock.url}))).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["models"], json!([{"id": "llama3.3:latest"}, {"id": "qwen3:8b"}]));

    // Servidor caído: 502 con un mensaje en castellano.
    let (st, v) = call(&bruno, Method::POST, url.clone(), Some(json!({"kind": "compatible", "base_url": "http://127.0.0.1:9/v1"}))).await;
    assert_eq!(st, 502, "{v}");
    assert!(v["error"].as_str().unwrap().contains("No se pudo conectar"), "{v}");
    // Una URL que no es una API de modelos.
    let (st, v) = call(&bruno, Method::POST, url.clone(), Some(json!({"kind": "compatible", "base_url": format!("{}/no-existe", mock.url)}))).await;
    assert_eq!(st, 502, "{v}");

    // La prueba sigue devolviendo solo los identificadores.
    mock.always(Reply::text("OK"));
    let (_, v) = call(&bruno, Method::POST, format!("{b}/ai/settings/test"), Some(json!({}))).await;
    assert_eq!(v["models"], json!(["modelo-a", "modelo-b"]), "{v}");

    // Administración: Anthropic con la clave guardada y nombres; solo administradores.
    call(&ana, Method::PUT, format!("{b}/admin/ai"), Some(json!({"provider": {"kind": "anthropic", "base_url": mock.url, "api_key": "sk-ant-org-9999"}}))).await;
    mock.clear();
    let (st, v) = call(&ana, Method::POST, format!("{b}/admin/ai/models"), Some(json!({"kind": "anthropic", "base_url": mock.url}))).await;
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["models"][0]["id"], "modelo-a");
    assert_eq!(mock.requests()[0].1["x-api-key"], "sk-ant-org-9999");
    assert_eq!(call(&bruno, Method::POST, format!("{b}/admin/ai/models"), Some(json!({}))).await.0, 403);
}
