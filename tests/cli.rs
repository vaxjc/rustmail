//! `rustmail-cli` CLI end to end: a real in-process server and the compiled binary.
//!
//! Tests that need a key get one with `POST /api/account/api-keys` (web session),
//! as per docs/AUTOMATION_CONTRACT.md.

use rustmail::{
    api::{self, AppState, HttpConfig},
    auth::NoAuth,
    blob::{BlobStore, FsBlobStore},
    db,
    events::Events,
    ingest::{self, Ingestor},
    queue::Queue,
};
use serde_json::{Value, json};
use std::{path::Path, process::Stdio, sync::Arc};
use tokio::io::AsyncWriteExt;

const BIN: &str = env!("CARGO_BIN_EXE_rustmail-cli");

struct App {
    /// `http://127.0.0.1:<port>` (without `/api`).
    url: String,
    queue: Queue,
    ing: Ingestor,
    /// The admin's web session (Ada).
    admin: reqwest::Client,
    _dir: (tempfile::TempDir, rustmail::db::testing::TestDb),
}

#[allow(deprecated)]
fn install_crypto() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

async fn start() -> App {
    install_crypto();
    let dir = tempfile::tempdir().unwrap();
    let tdb = db::testing::new().await;
    let db = tdb.pool.clone();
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
    let url = format!("http://{addr}");

    // Setup: domain empresa.test and Ada as admin, signed in.
    let admin = reqwest::Client::builder().cookie_store(true).build().unwrap();
    let r = admin
        .post(format!("{url}/api/setup"))
        .json(&json!({"domain": "empresa.test", "name": "Ada", "email": "ada@empresa.test", "password": "clave-segura-9"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200, "setup");
    App { url, queue, ing, admin, _dir: (dir, tdb) }
}

impl App {
    async fn drain(&self) {
        while ingest::run_once(&self.queue, &self.ing).await.unwrap() {}
    }

    /// Creates a key with the web session. Depends on `POST /api/account/api-keys` on the server.
    async fn api_key(&self, scope: &str) -> String {
        let r = self
            .admin
            .post(format!("{}/api/account/api-keys", self.url))
            .json(&json!({"name": format!("cli-{scope}"), "scope": scope}))
            .send()
            .await
            .unwrap();
        let st = r.status();
        let body: Value = r.json().await.unwrap_or(Value::Null);
        assert!(st.is_success(), "these tests depend on POST /api/account/api-keys (server API keys): {st} {body}");
        let token = body["token"].as_str().expect("token in the response").to_string();
        assert!(token.starts_with("obk_"));
        token
    }
}

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
}

impl Out {
    fn json(&self) -> Value {
        serde_json::from_str(&self.stdout).unwrap_or_else(|e| panic!("invalid JSON output ({e}):\n{}", self.stdout))
    }
}

/// Runs the binary with `RUSTMAIL_URL`/`RUSTMAIL_TOKEN` (if given), its own `XDG_CONFIG_HOME` and,
/// optionally, text on standard input.
async fn rustmail_cli(cfg_home: &Path, env: Option<(&str, &str)>, args: &[&str], stdin: Option<&str>) -> Out {
    let mut cmd = tokio::process::Command::new(BIN);
    cmd.args(args)
        .env_remove("RUSTMAIL_URL")
        .env_remove("RUSTMAIL_TOKEN")
        .env("XDG_CONFIG_HOME", cfg_home)
        .env("HOME", cfg_home)
        .env("COLUMNS", "120")
        .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some((url, token)) = env {
        cmd.env("RUSTMAIL_URL", url).env("RUSTMAIL_TOKEN", token);
    }
    let mut child = cmd.spawn().expect("spawn rustmail-cli");
    if let Some(input) = stdin {
        let mut si = child.stdin.take().unwrap();
        si.write_all(input.as_bytes()).await.unwrap();
        drop(si);
    }
    let o = child.wait_with_output().await.unwrap();
    let out = Out {
        code: o.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
    };
    eprintln!("$ rustmail-cli {}\n[{}]\n{}{}", args.join(" "), out.code, out.stdout, out.stderr);
    out
}

#[tokio::test]
async fn version_and_usage_errors() {
    let home = tempfile::tempdir().unwrap();
    let o = rustmail_cli(home.path(), None, &["version"], None).await;
    assert_eq!(o.code, 0);
    assert_eq!(o.stdout.trim(), format!("rustmail-cli {}", env!("CARGO_PKG_VERSION")));

    // Incorrect usage → 2.
    assert_eq!(rustmail_cli(home.path(), None, &["mail", "send", "--subject", "x"], None).await.code, 2);
    assert_eq!(rustmail_cli(home.path(), None, &["mail", "list", "--folder", "nada"], None).await.code, 2);
    let o = rustmail_cli(home.path(), None, &["admin", "users", "delete", "x@empresa.test"], None).await;
    assert_eq!(o.code, 2);
    assert!(o.stderr.contains("--yes"), "{}", o.stderr);
    // Only https, except localhost.
    let o = rustmail_cli(home.path(), Some(("http://correo.empresa.test", "obk_x")), &["whoami"], None).await;
    assert_eq!(o.code, 2);
    // Nothing configured → not authenticated.
    let o = rustmail_cli(home.path(), None, &["whoami"], None).await;
    assert_eq!(o.code, 3);
    assert!(o.stderr.contains("rustmail-cli login"), "{}", o.stderr);
}

#[tokio::test(flavor = "multi_thread")]
async fn bad_token_exits_3() {
    let app = start().await;
    let home = tempfile::tempdir().unwrap();
    let bad = format!("obk_{}", "0".repeat(64));
    let o = rustmail_cli(home.path(), Some((&app.url, &bad)), &["whoami"], None).await;
    assert_eq!(o.code, 3, "{}", o.stderr);
    assert!(o.stderr.starts_with("rustmail-cli: "), "{}", o.stderr);
    assert!(o.stderr.contains("rustmail-cli login"), "{}", o.stderr);
    let o = rustmail_cli(home.path(), Some((&app.url, &bad)), &["--json", "mail", "list"], None).await;
    assert_eq!(o.code, 3);
    assert!(o.stdout.is_empty());
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn login_refuses_world_readable_config() {
    use std::os::unix::fs::PermissionsExt;
    let app = start().await;
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("rustmail");
    std::fs::create_dir_all(&dir).unwrap();
    let cfg = dir.join("config.json");
    std::fs::write(&cfg, r#"{"profiles":{"default":{"url":"http://127.0.0.1:1","token":"obk_filtrada"}}}"#).unwrap();
    std::fs::set_permissions(&cfg, std::fs::Permissions::from_mode(0o644)).unwrap();

    let o = rustmail_cli(home.path(), None, &["login", "--url", &app.url], Some("obk_loquesea\n")).await;
    assert_ne!(o.code, 0);
    assert!(o.stderr.contains("chmod 600"), "{}", o.stderr);
    assert!(o.stderr.contains("revoke"), "{}", o.stderr);
    // Nor is it used for other commands.
    let o = rustmail_cli(home.path(), None, &["whoami"], None).await;
    assert_ne!(o.code, 0);
    assert!(o.stderr.contains("chmod 600"), "{}", o.stderr);
    // It hasn't been touched.
    assert_eq!(std::fs::metadata(&cfg).unwrap().permissions().mode() & 0o777, 0o644);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn login_saves_private_config() {
    use std::os::unix::fs::PermissionsExt;
    let app = start().await;
    let token = app.api_key("read").await;
    let home = tempfile::tempdir().unwrap();

    // Bad key: nothing is saved.
    let o = rustmail_cli(home.path(), None, &["login", "--url", &app.url], Some(&format!("obk_{}\n", "f".repeat(64)))).await;
    assert_eq!(o.code, 3);
    assert!(!home.path().join("rustmail/config.json").exists());

    let o = rustmail_cli(home.path(), None, &["login", "--url", &format!("{}/", app.url)], Some(&format!("{token}\n"))).await;
    assert_eq!(o.code, 0, "{}", o.stderr);
    let cfg = home.path().join("rustmail/config.json");
    assert_eq!(std::fs::metadata(&cfg).unwrap().permissions().mode() & 0o777, 0o600);
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&cfg).unwrap()).unwrap();
    assert_eq!(saved["profiles"]["default"]["url"], app.url);
    assert_eq!(saved["profiles"]["default"]["token"], token);

    // Without environment variables, it uses the profile.
    let o = rustmail_cli(home.path(), None, &["whoami"], None).await;
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stdout.contains("ada@empresa.test"));
    // Another profile doesn't exist.
    assert_eq!(rustmail_cli(home.path(), None, &["--profile", "otra", "whoami"], None).await.code, 3);

    let o = rustmail_cli(home.path(), None, &["logout"], None).await;
    assert_eq!(o.code, 0);
    assert_eq!(rustmail_cli(home.path(), None, &["whoami"], None).await.code, 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn mail_calendar_meet_and_admin() {
    let app = start().await;
    let token = app.api_key("admin").await;
    let home = tempfile::tempdir().unwrap();
    let h = home.path();
    let env = Some((app.url.as_str(), token.as_str()));

    // whoami
    let o = rustmail_cli(h, env, &["whoami"], None).await;
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stdout.contains("Ada <ada@empresa.test>"), "{}", o.stdout);
    let o = rustmail_cli(h, env, &["whoami", "--json"], None).await;
    assert_eq!(o.json()["user"]["email"], "ada@empresa.test");
    assert_eq!(o.json()["user"]["is_admin"], true);

    // admin users add (password via stdin) / list
    let o = rustmail_cli(h, env, &["admin", "users", "add", "bruno@empresa.test", "--name", "Bruno"], Some("clave-bruno-1\n")).await;
    assert_eq!(o.code, 0, "{}", o.stderr);
    let o = rustmail_cli(h, env, &["admin", "users", "list"], None).await;
    assert_eq!(o.code, 0);
    assert!(o.stdout.contains("bruno@empresa.test") && o.stdout.contains("ada@empresa.test"), "{}", o.stdout);
    let o = rustmail_cli(h, env, &["--json", "admin", "users", "list"], None).await;
    let users = o.json()["users"].as_array().unwrap().clone();
    assert!(users.iter().any(|u| u["email"] == "bruno@empresa.test" && u["is_admin"] == false));
    // The password got through: Bruno can sign in.
    let r = reqwest::Client::new()
        .post(format!("{}/api/auth/login", app.url))
        .json(&json!({"email": "bruno@empresa.test", "password": "clave-bruno-1"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    // API errors → 1 with the server's message.
    let o = rustmail_cli(h, env, &["admin", "users", "add", "bruno@empresa.test", "--name", "B"], Some("clave-bruno-2\n")).await;
    assert_eq!(o.code, 1);
    assert!(o.stderr.starts_with("rustmail-cli: "));
    // Lookup by email.
    let o = rustmail_cli(h, env, &["admin", "users", "disable", "bruno@empresa.test"], None).await;
    assert_eq!(o.code, 0, "{}", o.stderr);
    let o = rustmail_cli(h, env, &["--json", "admin", "users", "list"], None).await;
    assert!(o.json()["users"].as_array().unwrap().iter().any(|u| u["email"] == "bruno@empresa.test" && u["disabled"] == true));
    assert_eq!(rustmail_cli(h, env, &["admin", "users", "enable", "bruno@empresa.test"], None).await.code, 0);
    assert_eq!(rustmail_cli(h, env, &["admin", "users", "disable", "nadie@empresa.test"], None).await.code, 1);

    // admin domains / aliases / overview
    let o = rustmail_cli(h, env, &["admin", "domains", "list"], None).await;
    assert!(o.stdout.contains("empresa.test"));
    let o = rustmail_cli(h, env, &["admin", "aliases", "add", "ventas@empresa.test", "--to", "ada@empresa.test,bruno@empresa.test"], None)
        .await;
    assert_eq!(o.code, 0, "{}", o.stderr);
    let o = rustmail_cli(h, env, &["admin", "aliases", "set", "ventas@empresa.test", "--to", "ada@empresa.test"], None).await;
    assert_eq!(o.code, 0, "{}", o.stderr);
    let o = rustmail_cli(h, env, &["--json", "admin", "aliases", "list"], None).await;
    assert_eq!(o.json()["aliases"][0]["targets"], json!(["ada@empresa.test"]));
    let o = rustmail_cli(h, env, &["--json", "admin", "overview"], None).await;
    assert_eq!(o.json()["counts"]["users"], 2);

    // mail send → mail list
    let o = rustmail_cli(
        h,
        env,
        &["mail", "send", "--to", "bruno@empresa.test", "--subject", "Hola desde la CLI"],
        Some("Cuerpo enviado por la entrada estándar.\n"),
    )
    .await;
    assert_eq!(o.code, 0, "{}", o.stderr);
    app.drain().await;
    let o = rustmail_cli(h, env, &["mail", "list", "--folder", "sent"], None).await;
    assert_eq!(o.code, 0);
    assert!(o.stdout.contains("Hola desde la CLI"), "{}", o.stdout);
    let o = rustmail_cli(h, env, &["mail", "list", "--folder", "sent", "--json"], None).await;
    let threads = o.json()["threads"].as_array().unwrap().clone();
    assert_eq!(threads[0]["subject"], "Hola desde la CLI");
    let tid = threads[0]["id"].as_str().unwrap().to_string();
    let o = rustmail_cli(h, env, &["mail", "read", &tid], None).await;
    assert_eq!(o.code, 0);
    assert!(o.stdout.contains("Cuerpo enviado por la entrada estándar."), "{}", o.stdout);
    let o = rustmail_cli(h, env, &["mail", "send", "--to", "ada@empresa.test", "--subject", "Con texto", "--text", "Hola"], None).await;
    assert_eq!(o.code, 0, "{}", o.stderr);
    app.drain().await;
    let o = rustmail_cli(h, env, &["--json", "mail", "counts"], None).await;
    assert!(o.json()["inbox_unread"].is_i64(), "{}", o.stdout);
    let o = rustmail_cli(h, env, &["mail", "counts"], None).await;
    assert!(o.stdout.contains("Inbox"), "{}", o.stdout);
    let o = rustmail_cli(h, env, &["mail", "list", "--folder", "all", "--query", "subject:texto"], None).await;
    assert!(o.stdout.contains("Con texto") && !o.stdout.contains("Hola desde la CLI"), "{}", o.stdout);

    // cal create / list / delete
    let o = rustmail_cli(
        h,
        env,
        &[
            "--json",
            "cal",
            "create",
            "--title",
            "Demo CLI",
            "--start",
            "2026-12-11 10:00",
            "--duration",
            "30m",
            "--attendees",
            "bruno@empresa.test",
            "--meet",
        ],
        None,
    )
    .await;
    assert_eq!(o.code, 0, "{}", o.stderr);
    let ev = o.json()["event"].clone();
    assert_eq!(ev["end_at"].as_i64().unwrap() - ev["start_at"].as_i64().unwrap(), 1800);
    let code = ev["meet_code"].as_str().expect("--meet creates a room").to_string();
    let o = rustmail_cli(h, env, &["cal", "list", "--from", "2026-12-11", "--to", "2026-12-11"], None).await;
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stdout.contains("Demo CLI") && o.stdout.contains(&format!("/meet/{code}")), "{}", o.stdout);
    let o = rustmail_cli(h, env, &["--json", "cal", "list", "--from", "2026-12-12", "--to", "2026-12-13"], None).await;
    assert_eq!(o.json()["events"].as_array().unwrap().len(), 0);
    let o = rustmail_cli(h, env, &["cal", "create", "--title", "x", "--start", "mañana"], None).await;
    assert_eq!(o.code, 2);
    let eid = ev["id"].as_str().unwrap();
    assert_eq!(rustmail_cli(h, env, &["cal", "delete", eid], None).await.code, 0);

    // meet create / list / delete
    let o = rustmail_cli(h, env, &["--json", "meet", "create", "--name", "Sala CLI", "--no-lobby"], None).await;
    assert_eq!(o.code, 0, "{}", o.stderr);
    let room = o.json()["room"].clone();
    assert_eq!(room["lobby_enabled"], false);
    let rcode = room["code"].as_str().unwrap().to_string();
    let o = rustmail_cli(h, env, &["meet", "list"], None).await;
    assert!(o.stdout.contains("Sala CLI") && o.stdout.contains(&rcode), "{}", o.stdout);
    assert_eq!(rustmail_cli(h, env, &["meet", "delete", &rcode], None).await.code, 0);

    // admin users delete with --yes
    let o = rustmail_cli(h, env, &["admin", "aliases", "delete", "ventas@empresa.test"], None).await;
    assert_eq!(o.code, 0, "{}", o.stderr);
    let o = rustmail_cli(h, env, &["admin", "users", "delete", "bruno@empresa.test", "--yes"], None).await;
    assert_eq!(o.code, 0, "{}", o.stderr);
    let o = rustmail_cli(h, env, &["--json", "admin", "users", "list"], None).await;
    assert_eq!(o.json()["users"].as_array().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn read_scope_cannot_write() {
    let app = start().await;
    let token = app.api_key("read").await;
    let home = tempfile::tempdir().unwrap();
    let env = Some((app.url.as_str(), token.as_str()));
    assert_eq!(rustmail_cli(home.path(), env, &["mail", "list"], None).await.code, 0);
    let o = rustmail_cli(home.path(), env, &["meet", "create", "--name", "x"], None).await;
    assert_eq!(o.code, 1);
    assert!(o.stderr.contains("scope"), "{}", o.stderr);
}

#[tokio::test(flavor = "multi_thread")]
async fn mail_drafts_schedule_alias_and_attachments() {
    let app = start().await;
    let token = app.api_key("write").await;
    let home = tempfile::tempdir().unwrap();
    let h = home.path();
    let env = Some((app.url.as_str(), token.as_str()));
    let web = |p: &str| format!("{}/api{p}", app.url);
    // Default signature and an alias for Ada (with the web session).
    let r = app.admin.post(web("/mail/signatures")).json(&json!({"name": "F", "html": "<b>Ada</b>", "text": "Ada"})).send().await.unwrap();
    assert!(r.status().is_success());
    let r = app
        .admin
        .post(web("/admin/aliases"))
        .json(&json!({"address": "hola@empresa.test", "targets": ["ada@empresa.test"]}))
        .send()
        .await
        .unwrap();
    assert!(r.status().is_success(), "{:?}", r.text().await);

    let o = rustmail_cli(h, env, &["mail", "identities"], None).await;
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stdout.contains("hola@empresa.test") && o.stdout.contains("alias"), "{}", o.stdout);

    // Sending with alias + attachment + signature.
    let file = h.join("informe.txt");
    std::fs::write(&file, "contenido del informe").unwrap();
    let o = rustmail_cli(
        h,
        env,
        &[
            "mail",
            "send",
            "--to",
            "ada@empresa.test",
            "-s",
            "Con adjunto",
            "--text",
            "Ahí va",
            "--from",
            "hola@empresa.test",
            "--attach",
            file.to_str().unwrap(),
        ],
        None,
    )
    .await;
    assert_eq!(o.code, 0, "{}", o.stderr);
    app.drain().await;
    let o = rustmail_cli(h, env, &["--json", "mail", "list", "-q", "subject:adjunto"], None).await;
    let tid = o.json()["threads"][0]["id"].as_str().expect("conversation").to_string();
    let o = rustmail_cli(h, env, &["--json", "mail", "read", &tid], None).await;
    let msgs = o.json()["messages"].as_array().unwrap().clone();
    let m = msgs.iter().find(|m| m["folder"] == "inbox").unwrap_or(&msgs[0]);
    assert_eq!(m["from"]["email"], "hola@empresa.test");
    assert_eq!(m["attachments"][0]["filename"], "informe.txt");
    assert!(m["text_body"].as_str().unwrap().contains("Ada"), "{m}");

    // Draft, schedule with --at, list, cancel, send draft and delete.
    let o = rustmail_cli(
        h,
        env,
        &["mail", "send", "--to", "ada@empresa.test", "-s", "Borrador CLI", "--text", "x", "--draft", "--no-signature"],
        None,
    )
    .await;
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stdout.contains("Drafts"), "{}", o.stdout);
    let o =
        rustmail_cli(h, env, &["mail", "send", "--to", "ada@empresa.test", "-s", "Para mañana", "--text", "y", "--at", "+2h"], None).await;
    assert_eq!(o.code, 0, "{}", o.stderr);
    let o = rustmail_cli(h, env, &["--json", "mail", "scheduled"], None).await;
    let sid = o.json()["drafts"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(o.json()["drafts"][0]["subject"], "Para mañana");
    let o = rustmail_cli(h, env, &["mail", "scheduled"], None).await;
    assert!(o.stdout.contains("Para mañana"), "{}", o.stdout);
    let o = rustmail_cli(h, env, &["mail", "cancel", &sid], None).await;
    assert_eq!(o.code, 0, "{}", o.stderr);
    let o = rustmail_cli(h, env, &["--json", "mail", "drafts"], None).await;
    let drafts = o.json()["drafts"].as_array().unwrap().clone();
    assert_eq!(drafts.len(), 2);
    let did = drafts.iter().find(|d| d["subject"] == "Borrador CLI").unwrap()["id"].as_str().unwrap().to_string();
    let o = rustmail_cli(h, env, &["mail", "send-draft", &did], None).await;
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stdout.contains("Sent"), "{}", o.stdout);
    let o = rustmail_cli(h, env, &["mail", "delete-draft", &sid], None).await;
    assert_eq!(o.code, 0, "{}", o.stderr);
    let o = rustmail_cli(h, env, &["--json", "mail", "drafts"], None).await;
    assert!(o.json()["drafts"].as_array().unwrap().is_empty());
    // Scheduling in the past: error and no orphan draft.
    let o =
        rustmail_cli(h, env, &["mail", "send", "--to", "ada@empresa.test", "-s", "Tarde", "--text", "z", "--at", "2020-01-01 08:00"], None)
            .await;
    assert_eq!(o.code, 1, "{}", o.stdout);
    let o = rustmail_cli(h, env, &["--json", "mail", "drafts"], None).await;
    assert!(o.json()["drafts"].as_array().unwrap().is_empty());

    // New folders.
    assert_eq!(rustmail_cli(h, env, &["mail", "list", "--folder", "snoozed"], None).await.code, 0);
    assert_eq!(rustmail_cli(h, env, &["mail", "list", "--folder", "important"], None).await.code, 0);
}
