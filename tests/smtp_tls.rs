//! Encryption of incoming mail: STARTTLS (RFC 3207) with a self-signed certificate and a rustls
//! client, implicit TLS, certificate reload, MTA-STS by `Host`, `enforce` guards,
//! ACME HTTP-01 challenge and TLS-RPT reports.

use rustls::pki_types::{CertificateDer, ServerName, pem::PemObject};
use rustmail::{
    api::{self, AppState, HttpConfig},
    auth::NoAuth,
    blob::{BlobStore, FsBlobStore},
    config::{Config, SmtpLimits},
    db::{self, Db},
    directory::Directory,
    events::Events,
    ingest::{self, Ingestor},
    mail_tls::{TlsHub, TlsOptions, cert::Source, mta_sts, tlsrpt},
    queue::Queue,
    smtp::SmtpServer,
    users,
};
use serde_json::{Value, json};
use std::{net::SocketAddr, sync::Arc};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    sync::watch,
};

const HOST: &str = "mx.nuestro.test";

#[allow(deprecated)]
fn ring() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

/// Self-signed certificate for `HOST`: (PEM chain, PEM key).
fn self_signed() -> (String, String) {
    let ck = rcgen::generate_simple_self_signed(vec![HOST.to_string()]).unwrap();
    (ck.cert.pem(), ck.signing_key.serialize_pem())
}

struct Harness {
    addr: SocketAddr,
    tls_addr: SocketAddr,
    db: Db,
    queue: Queue,
    ingestor: Ingestor,
    hub: TlsHub,
    cert_pem: String,
    blobs: Arc<dyn BlobStore>,
    _dir: (tempfile::TempDir, db::testing::TestDb),
    _stop: watch::Sender<bool>,
}

async fn start(with_cert: bool) -> Harness {
    ring();
    let dir = tempfile::tempdir().unwrap();
    let tdb = db::testing::new().await;
    let db = tdb.pool.clone();
    let directory = Directory::new(db.clone());
    directory.add_mailbox("bob@nuestro.test").await.unwrap();
    let cfg = Config {
        smtp_addr: "127.0.0.1:0".parse().unwrap(),
        hostname: HOST.into(),
        database_url: String::new(),
        blob_dir: dir.path().join("blobs"),
        limits: SmtpLimits::default(),
        verify_auth: false,
        workers: 1,
        http_addr: "127.0.0.1:0".parse().unwrap(),
        base_url: "http://localhost".into(),
        relay_url: None,
        web_dir: dir.path().join("web"),
        ice_servers: json!([]),
        secure_cookies: false,
    };
    let mut opts = TlsOptions::disabled(HOST);
    opts.dir = dir.path().join("tls");
    let hub = TlsHub::new(opts);
    let (cert_pem, key_pem) = self_signed();
    if with_cert {
        hub.install_pem(cert_pem.as_bytes(), key_pem.as_bytes(), Source::Files).unwrap();
    }
    let blobs: Arc<dyn BlobStore> = Arc::new(FsBlobStore::new(&cfg.blob_dir));
    let queue = Queue::new(db.clone());
    let ingestor = Ingestor::new(db.clone(), blobs.clone(), Arc::new(NoAuth), Default::default());
    let server = SmtpServer::new(&cfg, directory, blobs.clone(), queue.clone()).with_tls(hub.clone());
    let (stop, stop_rx) = watch::channel(false);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(server.clone().serve(listener, stop_rx.clone()));
    let tls_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tls_addr = tls_listener.local_addr().unwrap();
    tokio::spawn(server.serve_implicit_tls(tls_listener, stop_rx));
    Harness { addr, tls_addr, db, queue, ingestor, hub, cert_pem, blobs, _dir: (dir, tdb), _stop: stop }
}

impl Harness {
    async fn drain(&self) {
        while ingest::run_once(&self.queue, &self.ingestor).await.unwrap() {}
    }

    /// rustls client that trusts the server's self-signed certificate.
    fn connector(&self) -> tokio_rustls::TlsConnector {
        let mut roots = rustls::RootCertStore::empty();
        for c in CertificateDer::pem_slice_iter(self.cert_pem.as_bytes()) {
            roots.add(c.unwrap()).unwrap();
        }
        // ring, as in the server (src/mail_tls): rustls deprecates it for lacking post-quantum key exchange.
        #[allow(deprecated)]
        let cfg = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
        tokio_rustls::TlsConnector::from(Arc::new(cfg))
    }
}

/// Minimal SMTP client over any stream (plaintext or TLS).
struct Client<S> {
    r: BufReader<S>,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Client<S> {
    fn new(s: S) -> Self {
        Client { r: BufReader::new(s) }
    }

    async fn read(&mut self) -> String {
        let mut all = String::new();
        loop {
            let mut line = String::new();
            if self.r.read_line(&mut line).await.unwrap() == 0 {
                return all;
            }
            all.push_str(&line);
            if line.as_bytes().get(3) != Some(&b'-') {
                return all;
            }
        }
    }

    async fn send(&mut self, raw: &str) {
        self.r.get_mut().write_all(raw.as_bytes()).await.unwrap();
        self.r.get_mut().flush().await.unwrap();
    }

    async fn cmd(&mut self, line: &str) -> String {
        self.send(&format!("{line}\r\n")).await;
        self.read().await
    }

    fn into_inner(self) -> S {
        assert!(self.r.buffer().is_empty(), "nothing must be left read before the TLS handshake");
        self.r.into_inner()
    }
}

async fn plain(addr: SocketAddr) -> Client<TcpStream> {
    let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
    assert!(c.read().await.starts_with("220 "));
    c
}

#[tokio::test]
async fn starttls_handshake_state_reset_and_delivery_records_tls() {
    let h = start(true).await;
    let mut c = plain(h.addr).await;

    // Before TLS: STARTTLS advertised.
    let ehlo = c.cmd("EHLO remitente.example").await;
    assert!(ehlo.contains("250-STARTTLS"), "{ehlo}");
    // Prior state that must be forgotten (RFC 3207 §4.2).
    assert!(c.cmd("MAIL FROM:<antes@remitente.example>").await.starts_with("250"));
    // STARTTLS with or without arguments: the verb is enough.
    assert!(c.cmd("STARTTLS").await.starts_with("220 "));

    let tls = h.connector().connect(ServerName::try_from(HOST).unwrap(), c.into_inner()).await.expect("TLS handshake");
    let (_, conn) = tls.get_ref();
    assert_eq!(conn.protocol_version(), Some(rustls::ProtocolVersion::TLSv1_3));
    let mut t = Client::new(tls);

    // No new 220: the client speaks first. Without EHLO, MAIL is rejected (state reset).
    assert!(t.cmd("MAIL FROM:<a@remitente.example>").await.starts_with("503"), "the previous EHLO must be forgotten");
    let ehlo = t.cmd("EHLO remitente.example").await;
    assert!(!ehlo.contains("STARTTLS"), "after TLS, STARTTLS isn't advertised: {ehlo}");
    assert!(ehlo.contains("250-PIPELINING"));
    // The earlier transaction isn't still open.
    assert!(t.cmd("MAIL FROM:<a@remitente.example>").await.starts_with("250"));
    // Second STARTTLS: rejected.
    assert!(t.cmd("STARTTLS").await.starts_with("503"));
    assert!(t.cmd("RCPT TO:<bob@nuestro.test>").await.starts_with("250"));
    assert!(t.cmd("DATA").await.starts_with("354"));
    t.send("From: a@remitente.example\r\nTo: bob@nuestro.test\r\nSubject: Cifrado\r\n\r\nHola por TLS.\r\n.\r\n").await;
    assert!(t.read().await.starts_with("250"));
    assert!(t.cmd("QUIT").await.starts_with("221"));

    h.drain().await;
    let (version, cipher, blob): (Option<String>, Option<String>, String) =
        sqlx::query_as("SELECT tls_version, tls_cipher, blob_key FROM messages WHERE subject = 'Cifrado'").fetch_one(&h.db).await.unwrap();
    assert_eq!(version.as_deref(), Some("TLSv1.3"));
    assert!(cipher.unwrap().starts_with("TLS13_"));
    let raw = String::from_utf8(h.blobs.get(&blob).await.unwrap()).unwrap();
    let received = raw.split("\r\n\r\n").next().unwrap();
    assert!(received.starts_with("Received: from remitente.example"), "{received}");
    assert!(received.contains("with ESMTPS id"), "{received}");
    assert!(received.contains("(using TLSv1.3 with cipher TLS13_"), "{received}");
}

#[tokio::test]
async fn plaintext_still_accepted_without_tls_metadata() {
    let h = start(true).await;
    let mut c = plain(h.addr).await;
    c.cmd("EHLO remitente.example").await;
    assert!(c.cmd("MAIL FROM:<a@remitente.example>").await.starts_with("250"));
    assert!(c.cmd("RCPT TO:<bob@nuestro.test>").await.starts_with("250"));
    c.cmd("DATA").await;
    c.send("Subject: En claro\r\n\r\nsin cifrar\r\n.\r\n").await;
    assert!(c.read().await.starts_with("250"));
    h.drain().await;
    let (version, blob): (Option<String>, String) =
        sqlx::query_as("SELECT tls_version, blob_key FROM messages WHERE subject = 'En claro'").fetch_one(&h.db).await.unwrap();
    assert!(version.is_none());
    let raw = String::from_utf8(h.blobs.get(&blob).await.unwrap()).unwrap();
    assert!(raw.contains("with ESMTP id") && !raw.contains("ESMTPS"));
}

#[tokio::test]
async fn no_certificate_no_starttls() {
    let h = start(false).await;
    let mut c = plain(h.addr).await;
    let ehlo = c.cmd("EHLO remitente.example").await;
    assert!(!ehlo.contains("STARTTLS"), "{ehlo}");
    assert!(c.cmd("STARTTLS").await.starts_with("454"));
    // The session stays in plaintext.
    assert!(c.cmd("NOOP").await.starts_with("250"));
    // When a certificate is loaded it's advertised without restarting.
    let (cert, key) = self_signed();
    h.hub.install_pem(cert.as_bytes(), key.as_bytes(), Source::Files).unwrap();
    assert!(c.cmd("EHLO remitente.example").await.contains("250-STARTTLS"));
}

#[tokio::test]
async fn commands_pipelined_after_starttls_are_discarded() {
    let h = start(true).await;
    let mut c = plain(h.addr).await;
    c.cmd("EHLO remitente.example").await;
    // Injection: a plaintext command after STARTTLS must not run inside TLS.
    c.send("STARTTLS\r\nMAIL FROM:<inyectado@malo.example>\r\n").await;
    assert!(c.read().await.starts_with("220 "));
    let s = c.r.into_inner();
    let tls = h.connector().connect(ServerName::try_from(HOST).unwrap(), s).await.unwrap();
    let mut t = Client::new(tls);
    // The first response is to our EHLO, not to the injected MAIL.
    let first = t.cmd("EHLO remitente.example").await;
    assert!(first.starts_with("250-"), "{first}");
    assert!(t.cmd("MAIL FROM:<legitimo@remitente.example>").await.starts_with("250"), "no transaction opened by the injection");
}

#[tokio::test]
async fn implicit_tls_listener() {
    let h = start(true).await;
    let tcp = TcpStream::connect(h.tls_addr).await.unwrap();
    let tls = h.connector().connect(ServerName::try_from(HOST).unwrap(), tcp).await.unwrap();
    let mut t = Client::new(tls);
    assert!(t.read().await.starts_with("220 "), "greeting inside TLS");
    let ehlo = t.cmd("EHLO remitente.example").await;
    assert!(!ehlo.contains("STARTTLS"));
    assert!(t.cmd("STARTTLS").await.starts_with("503"));
}

#[tokio::test]
async fn pem_files_hot_reload() {
    ring();
    let dir = tempfile::tempdir().unwrap();
    let (c1, k1) = self_signed();
    let cert_path = dir.path().join("cert.pem");
    let key_path = dir.path().join("key.pem");
    std::fs::write(&cert_path, &c1).unwrap();
    std::fs::write(&key_path, &k1).unwrap();
    let mut opts = TlsOptions::disabled(HOST);
    opts.cert_path = Some(cert_path.clone());
    opts.key_path = Some(key_path.clone());
    let hub = TlsHub::new(opts);
    hub.load_initial().await;
    let first = hub.info().unwrap();
    assert_eq!(first.source, Source::Files);
    assert!(!hub.reload_files(false), "no changes, no reload");

    // A broken file doesn't knock out the certificate in use.
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&key_path, "basura").unwrap();
    assert!(!hub.reload_files(false));
    assert!(hub.file_error().is_some());
    assert_eq!(hub.info().unwrap().spki_sha256, first.spki_sha256);

    // New certificate: used in the following connections.
    let (c2, k2) = self_signed();
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&cert_path, &c2).unwrap();
    std::fs::write(&key_path, &k2).unwrap();
    assert!(hub.reload_files(false));
    assert!(hub.file_error().is_none());
    assert_ne!(hub.info().unwrap().spki_sha256, first.spki_sha256);
}

// ---------- HTTP: MTA-STS, ACME HTTP-01, guards and TLS-RPT ----------

struct Web {
    base: String,
    root: String,
    db: Db,
    hub: TlsHub,
    queue: Queue,
    ing: Ingestor,
    _dir: (tempfile::TempDir, db::testing::TestDb),
}

async fn web() -> Web {
    ring();
    let dir = tempfile::tempdir().unwrap();
    let tdb = db::testing::new().await;
    let db = tdb.pool.clone();
    users::create_user(&db, "ana@nuestro.test", "Ana", "clave-segura-1").await.unwrap();
    let blobs: Arc<dyn BlobStore> = Arc::new(FsBlobStore::new(dir.path().join("blobs")));
    let events = Events::default();
    let ing = Ingestor::new(db.clone(), blobs, Arc::new(NoAuth), events.clone());
    let queue = Queue::new(db.clone());
    let mut state = AppState::new(
        db.clone(),
        ing.clone(),
        queue.clone(),
        events,
        HttpConfig {
            base_url: "https://rustmail.nuestro.test".into(),
            ice_servers: json!([]),
            secure_cookies: false,
            web_dir: dir.path().join("web"),
            hostname: HOST.into(),
            smtp_addr: "127.0.0.1:2525".into(),
            max_message_bytes: 1024 * 1024,
            cloudflare_api: "http://127.0.0.1:9".into(),
        },
    );
    let mut opts = TlsOptions::disabled(HOST);
    opts.dir = dir.path().join("tls");
    let hub = TlsHub::new(opts);
    state.mail_tls = hub.clone();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, api::router(state)).await.unwrap() });
    Web { base: format!("http://{addr}/api"), root: format!("http://{addr}"), db, hub, queue, ing, _dir: (dir, tdb) }
}

impl Web {
    async fn admin(&self) -> reqwest::Client {
        let c = reqwest::Client::builder().cookie_store(true).build().unwrap();
        let r = c
            .post(format!("{}/auth/login", self.base))
            .json(&json!({"email": "ana@nuestro.test", "password": "clave-segura-1"}))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        c
    }

    async fn domain_id(&self) -> String {
        sqlx::query_scalar("SELECT id FROM domains WHERE name = 'nuestro.test'").fetch_one(&self.db).await.unwrap()
    }

    async fn policy(&self, host: &str) -> (u16, String) {
        let r = reqwest::Client::new().get(format!("{}/.well-known/mta-sts.txt", self.root)).header("host", host).send().await.unwrap();
        (r.status().as_u16(), r.text().await.unwrap())
    }
}

async fn put(c: &reqwest::Client, url: String, body: Value) -> (u16, Value) {
    let r = c.put(&url).json(&body).send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
}

#[tokio::test]
async fn mta_sts_policy_by_host_txt_id_and_enforce_guard() {
    let w = web().await;
    let c = w.admin().await;
    let id = w.domain_id().await;
    let url = format!("{}/admin/domains/{id}/mail-tls", w.base);

    // Off: no policy.
    assert_eq!(w.policy("mta-sts.nuestro.test").await.0, 404);

    // enforce without a valid certificate: rejected.
    let (status, body) = put(&c, url.clone(), json!({"mode": "enforce"})).await;
    assert_eq!(status, 409, "{body}");
    assert!(body["error"].as_str().unwrap().contains("certificate"));

    // testing: policy served by Host, with the MX and the TXT with its id.
    let (status, body) = put(&c, url.clone(), json!({"mode": "testing", "max_age": 86400})).await;
    assert_eq!(status, 200, "{body}");
    let (code, text) = w.policy("mta-sts.nuestro.test").await;
    assert_eq!(code, 200);
    assert_eq!(text, format!("version: STSv1\r\nmode: testing\r\nmx: {HOST}\r\nmax_age: 86400\r\n"));
    let id1 = body["served"]["id"].as_str().unwrap().to_string();
    assert_eq!(id1, mta_sts::policy_id(&text));
    let records = body["records"].as_array().unwrap();
    assert!(records.iter().any(|r| r["host"] == "_mta-sts.nuestro.test" && r["value"] == format!("v=STSv1; id={id1}")));
    assert!(records.iter().any(|r| r["host"] == "mta-sts.nuestro.test" && r["kind"] == "CNAME" && r["value"] == "rustmail.nuestro.test"));
    assert!(records.iter().any(|r| r["host"] == "_smtp._tls.nuestro.test" && r["value"] == tlsrpt::txt_record("nuestro.test")));
    // Other names don't serve a policy (nor do foreign domains).
    assert_eq!(w.policy("nuestro.test").await.0, 404);
    assert_eq!(w.policy("mta-sts.ajeno.example").await.0, 404);
    // With a port in Host it also works.
    assert_eq!(w.policy("mta-sts.nuestro.test:443").await.0, 200);

    // Changing the policy changes the id.
    let (_, body) = put(&c, url.clone(), json!({"mode": "testing", "max_age": 172800})).await;
    let id2 = body["served"]["id"].as_str().unwrap().to_string();
    assert_ne!(id1, id2);

    // A self-signed certificate doesn't allow enforce either.
    let (cert, key) = self_signed();
    w.hub.install_pem(cert.as_bytes(), key.as_bytes(), Source::Files).unwrap();
    let (status, body) = put(&c, url.clone(), json!({"mode": "enforce"})).await;
    assert_eq!(status, 409);
    assert!(body["error"].as_str().unwrap().contains("self-signed"));

    // Turning off: "mode: none" is served for max_age (orderly withdrawal) with a new id.
    let (status, body) = put(&c, url.clone(), json!({"mode": "off"})).await;
    assert_eq!(status, 200);
    assert_eq!(body["served"]["mode"], "none");
    assert_ne!(body["served"]["id"], id2);
    let (code, text) = w.policy("mta-sts.nuestro.test").await;
    assert_eq!(code, 200);
    assert!(text.contains("mode: none"));

    // Invalid values.
    assert_eq!(put(&c, url.clone(), json!({"mode": "quizás"})).await.0, 400);
    assert_eq!(put(&c, url, json!({"mode": "testing", "max_age": 5})).await.0, 400);
}

#[tokio::test]
async fn acme_http01_challenge_and_admin_overview() {
    let w = web().await;
    let c = w.admin().await;
    let r = reqwest::get(format!("{}/.well-known/acme-challenge/tok123", w.root)).await.unwrap();
    assert_eq!(r.status(), 404);
    w.hub.set_challenge("tok123", "tok123.huella");
    let r = reqwest::get(format!("{}/.well-known/acme-challenge/tok123", w.root)).await.unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(r.text().await.unwrap(), "tok123.huella");

    // Summary: no certificate, STARTTLS off; the .test name isn't public for ACME.
    let v: Value = c.get(format!("{}/admin/mail-tls", w.base)).send().await.unwrap().json().await.unwrap();
    assert_eq!(v["hostname"], HOST);
    assert_eq!(v["starttls"], false);
    assert!(v["acme"]["name_problem"].as_str().is_some());
    // Save ACME settings (nothing is requested unless enabled) and validate the email.
    let (status, v) = put(
        &c,
        format!("{}/admin/mail-tls/acme", w.base),
        json!({"enabled": false, "email": "admin@nuestro.test", "staging": true, "challenge": "http-01"}),
    )
    .await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["acme"]["settings"]["staging"], true);
    assert!(v["acme"]["directory"].as_str().unwrap().contains("staging"));
    assert_eq!(put(&c, format!("{}/admin/mail-tls/acme", w.base), json!({"enabled": false, "email": "no es correo"})).await.0, 400);

    // With a certificate: DANE 3 1 1 of its public key.
    let (cert, key) = self_signed();
    let info = w.hub.install_pem(cert.as_bytes(), key.as_bytes(), Source::Files).unwrap();
    let v: Value = c.get(format!("{}/admin/mail-tls", w.base)).send().await.unwrap().json().await.unwrap();
    assert_eq!(v["starttls"], true);
    assert_eq!(v["cert"]["self_signed"], true);
    assert_eq!(v["dane"]["current"], format!("3 1 1 {}", info.spki_sha256));
    assert_eq!(v["dane"]["name"], format!("_25._tcp.{HOST}"));
}

fn report_mail(json_report: &str) -> String {
    use base64::Engine;
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    std::io::Write::write_all(&mut gz, json_report.as_bytes()).unwrap();
    let b64 = base64::engine::general_purpose::STANDARD.encode(gz.finish().unwrap());
    format!(
        "From: informes@remitente.example\r\nTo: tlsrpt@nuestro.test\r\nSubject: Report Domain: nuestro.test\r\nTLS-Report-Domain: nuestro.test\r\n\
         MIME-Version: 1.0\r\nContent-Type: multipart/report; report-type=tlsrpt; boundary=\"b1\"\r\n\r\n\
         --b1\r\nContent-Type: text/plain\r\n\r\nInforme TLS.\r\n\
         --b1\r\nContent-Type: application/tlsrpt+gzip\r\nContent-Disposition: attachment; filename=\"remitente.example!nuestro.test!1.json.gz\"\r\n\
         Content-Transfer-Encoding: base64\r\n\r\n{b64}\r\n--b1--\r\n"
    )
}

const REPORT: &str = r#"{
  "organization-name": "Remitente Ejemplo",
  "date-range": {"start-datetime": "2026-12-09T00:00:00Z", "end-datetime": "2099-12-09T23:59:59Z"},
  "contact-info": "postmaster@remitente.example",
  "report-id": "informe-1",
  "policies": [
    {"policy": {"policy-type": "sts", "policy-domain": "nuestro.test"},
     "summary": {"total-successful-session-count": 40, "total-failure-session-count": 2},
     "failure-details": [{"result-type": "certificate-host-mismatch", "sending-mta-ip": "198.51.100.9", "receiving-mx-hostname": "mx.nuestro.test", "failed-session-count": 2}]},
    {"policy": {"policy-type": "sts", "policy-domain": "ajeno.example"},
     "summary": {"total-successful-session-count": 5, "total-failure-session-count": 0}}
  ]
}"#;

#[tokio::test]
async fn tlsrpt_reports_over_smtp_tls_are_parsed_and_summarised() {
    let h = start(true).await;
    let mut c = plain(h.addr).await;
    c.cmd("EHLO remitente.example").await;
    assert!(c.cmd("STARTTLS").await.starts_with("220"));
    let tls = h.connector().connect(ServerName::try_from(HOST).unwrap(), c.into_inner()).await.unwrap();
    let mut t = Client::new(tls);
    t.cmd("EHLO remitente.example").await;
    assert!(t.cmd("MAIL FROM:<informes@remitente.example>").await.starts_with("250"));
    // The reports address is accepted without a mailbox; another nonexistent one isn't.
    assert!(t.cmd("RCPT TO:<tlsrpt@nuestro.test>").await.starts_with("250"));
    assert!(t.cmd("RCPT TO:<nadie@nuestro.test>").await.starts_with("550"));
    assert!(t.cmd("DATA").await.starts_with("354"));
    t.send(&format!("{}\r\n.\r\n", report_mail(REPORT))).await;
    assert!(t.read().await.starts_with("250"));
    h.drain().await;

    // Only our domain's policy; no message is created.
    let rows: Vec<(String, String, i64, i64)> =
        sqlx::query_as("SELECT domain, org_name, success_count, failure_count FROM tls_reports").fetch_all(&h.db).await.unwrap();
    assert_eq!(rows, vec![("nuestro.test".to_string(), "Remitente Ejemplo".to_string(), 40, 2)]);
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM messages").fetch_one(&h.db).await.unwrap();
    assert_eq!(n, 0);

    // Repeating the same report doesn't duplicate it.
    let job_raw = report_mail(REPORT);
    assert_eq!(tlsrpt::ingest(&h.db, job_raw.as_bytes()).await.unwrap(), 0);

    let (orgs, recent) = tlsrpt::summary(&h.db, 0).await.unwrap();
    assert_eq!(orgs.len(), 1);
    assert_eq!(orgs[0].success, 40);
    assert_eq!(orgs[0].failure, 2);
    assert_eq!(orgs[0].failure_types, vec![("certificate-host-mismatch".to_string(), 2)]);
    assert_eq!(recent[0].failures[0].sending_mta_ip.as_deref(), Some("198.51.100.9"));
}

#[tokio::test]
async fn tlsrpt_admin_summary_endpoint() {
    let w = web().await;
    let c = w.admin().await;
    let n = tlsrpt::ingest(&w.db, report_mail(REPORT).as_bytes()).await.unwrap();
    assert_eq!(n, 1);
    let v: Value = c.get(format!("{}/admin/mail-tls/reports", w.base)).send().await.unwrap().json().await.unwrap();
    assert_eq!(v["orgs"][0]["org"], "Remitente Ejemplo");
    assert_eq!(v["orgs"][0]["failure"], 2);
    assert_eq!(v["recent"][0]["domain"], "nuestro.test");
    // Without an admin session, nothing.
    let r = reqwest::get(format!("{}/admin/mail-tls/reports", w.base)).await.unwrap();
    assert_eq!(r.status(), 401);
    let _ = (&w.queue, &w.ing);
}
