//! Direct delivery without a relay: a fake destination MX on 127.0.0.1 (ephemeral port) and a
//! made-up DNS (`MockNet`). Nothing goes out to the Internet.
//!
//! Covers: successful delivery with a verifiable DKIM signature, 4xx → retry → delivered, 5xx → bounce
//! with a notice (DSN) to the sender, expiry, nonexistent domain, per-sender limits, pause on
//! spikes, the authenticated submission server (no AUTH, no relay) and the DNS checks.

use mail_auth::{
    DkimResult, MessageAuthenticator, Parameters, ResolverCache, Txt,
    common::{parse::TxtRecordParser, verify::DomainKey},
};
use rustmail::{
    blob::{BlobStore, FsBlobStore},
    db::{self, Db},
    direct_send::{
        self as ds, DirectSettings, Engine, SendMode,
        client::Timeouts,
        dkim, engine,
        net::{DnsError, MockNet},
        readiness::{self, Level},
        submission::{self, SubmissionServer},
    },
    directory::Directory,
    queue::Queue,
    settings,
    smtp::INBOUND_JOB,
    users,
};
use std::{
    borrow::Borrow,
    collections::HashMap,
    hash::Hash,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    sync::watch,
};

const LOCALHOST: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

// ---------- Fake destination MX ----------

#[derive(Default)]
struct Script {
    /// RCPT responses per address (consumed in order; the last one repeats). Default 250.
    rcpt: HashMap<String, Vec<String>>,
    /// Received messages: (MAIL FROM, accepted RCPTs, data).
    received: Vec<(String, Vec<String>, Vec<u8>)>,
    connections: usize,
}

#[derive(Clone, Default)]
struct FakeMx(Arc<Mutex<Script>>);

impl FakeMx {
    fn on_rcpt(&self, addr: &str, replies: &[&str]) {
        self.0.lock().unwrap().rcpt.insert(addr.into(), replies.iter().map(|s| s.to_string()).collect());
    }
    fn received(&self) -> Vec<(String, Vec<String>, Vec<u8>)> {
        self.0.lock().unwrap().received.clone()
    }

    async fn start(&self) -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let me = self.clone();
        tokio::spawn(async move {
            while let Ok((s, _)) = l.accept().await {
                let me = me.clone();
                tokio::spawn(async move {
                    let _ = me.session(s).await;
                });
            }
        });
        port
    }

    fn rcpt_reply(&self, addr: &str) -> String {
        let mut g = self.0.lock().unwrap();
        match g.rcpt.get_mut(addr) {
            Some(v) if v.len() > 1 => v.remove(0),
            Some(v) => v[0].clone(),
            None => "250 2.1.5 OK".into(),
        }
    }

    async fn session(&self, s: TcpStream) -> std::io::Result<()> {
        self.0.lock().unwrap().connections += 1;
        let (r, mut w) = s.into_split();
        let mut r = BufReader::new(r);
        w.write_all(b"220 mx.destino.test ESMTP falso\r\n").await?;
        let (mut from, mut rcpts) = (String::new(), Vec::new());
        let mut line = String::new();
        loop {
            line.clear();
            if r.read_line(&mut line).await? == 0 {
                return Ok(());
            }
            let cmd = line.trim_end().to_string();
            let up = cmd.to_ascii_uppercase();
            let reply: String = if up.starts_with("EHLO") {
                "250-mx.destino.test\r\n250-PIPELINING\r\n250-8BITMIME\r\n250 SIZE 10000000".into()
            } else if up.starts_with("HELO") {
                "250 mx.destino.test".into()
            } else if up.starts_with("MAIL FROM:") {
                from = cmd[10..].trim().trim_start_matches('<').split('>').next().unwrap_or("").to_string();
                rcpts.clear();
                "250 2.1.0 OK".into()
            } else if up.starts_with("RCPT TO:") {
                let a = cmd[8..].trim().trim_start_matches('<').split('>').next().unwrap_or("").to_ascii_lowercase();
                let rep = self.rcpt_reply(&a);
                if rep.starts_with('2') {
                    rcpts.push(a);
                }
                rep
            } else if up == "DATA" {
                if rcpts.is_empty() {
                    "554 5.5.1 sin destinatarios".into()
                } else {
                    w.write_all(b"354 adelante\r\n").await?;
                    let mut data = Vec::new();
                    loop {
                        let mut l = Vec::new();
                        if r.read_until(b'\n', &mut l).await? == 0 {
                            return Ok(());
                        }
                        if l == b".\r\n" {
                            break;
                        }
                        data.extend_from_slice(if l.starts_with(b"..") { &l[1..] } else { &l });
                    }
                    self.0.lock().unwrap().received.push((from.clone(), rcpts.clone(), data));
                    "250 2.0.0 en cola".into()
                }
            } else if up == "RSET" || up == "NOOP" {
                "250 OK".into()
            } else if up == "QUIT" {
                w.write_all(b"221 adios\r\n").await?;
                return Ok(());
            } else {
                "502 5.5.2 no".into()
            };
            w.write_all(reply.as_bytes()).await?;
            w.write_all(b"\r\n").await?;
        }
    }
}

// ---------- Environment ----------

struct Env {
    db: Db,
    blobs: Arc<dyn BlobStore>,
    queue: Queue,
    net: Arc<MockNet>,
    engine: Engine,
    mx: FakeMx,
    _dir: (tempfile::TempDir, rustmail::db::testing::TestDb),
}

async fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let tdb = db::testing::new().await;
    let db = tdb.pool.clone();
    let blobs: Arc<dyn BlobStore> = Arc::new(FsBlobStore::new(dir.path().join("blobs")));
    let queue = Queue::new(db.clone());
    Directory::new(db.clone()).add_mailbox("ana@nuestro.test").await.unwrap();
    let mx = FakeMx::default();
    let port = mx.start().await;
    let net = Arc::new(MockNet::new(port));
    net.set_mx("destino.test", &[(10, "mx.destino.test")]);
    net.set_ips("mx.destino.test", &[LOCALHOST]);
    net.set_mx_error("noexiste.test", DnsError::NxDomain);
    // No warm-up or limits unless the test asks for them.
    let s = DirectSettings { warmup: false, ..DirectSettings::default() };
    settings::set(&db, ds::DIRECT_SETTINGS, &s).await.unwrap();
    ds::set_send_mode(&db, SendMode::Direct).await.unwrap();
    let t = Timeouts { connect: Duration::from_secs(5), command: Duration::from_secs(5), data_end: Duration::from_secs(5) };
    let engine = Engine::new(db.clone(), blobs.clone(), queue.clone(), net.clone(), "mail.nuestro.test").with_timeouts(t);
    Env { db, blobs, queue, net, engine, mx, _dir: (dir, tdb) }
}

fn message(from: &str, to: &str, subject: &str) -> Vec<u8> {
    format!(
        "From: Ana <{from}>\r\nTo: <{to}>\r\nSubject: {subject}\r\nDate: Thu, 10 Dec 2026 10:00:00 +0000\r\nMessage-ID: <{}@nuestro.test>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nHola.\r\n.empieza con punto\r\nAdiós.\r\n",
        rustmail::util::new_id("m")
    )
    .into_bytes()
}

impl Env {
    async fn send(&self, from: &str, to: &[&str], subject: &str) -> String {
        let raw = message(from, to[0], subject);
        let key = self.blobs.put(&raw).await.unwrap();
        let to: Vec<String> = to.iter().map(|s| s.to_string()).collect();
        ds::enqueue(&self.db, &key, raw.len(), from, &to, "local").await.unwrap();
        key
    }

    async fn row(&self, blob_key: &str) -> (String, i64, Option<String>) {
        sqlx::query_as("SELECT status, attempts, last_error FROM direct_queue WHERE blob_key = $1 AND is_dsn = FALSE")
            .bind(blob_key)
            .fetch_one(&self.db)
            .await
            .unwrap()
    }

    /// Moves the row's clock forward: so a retry is due now.
    async fn due_now(&self) {
        sqlx::query("UPDATE direct_queue SET next_attempt_at = 0").execute(&self.db).await.unwrap();
    }

    /// Notices (DSN) delivered to the sender's mailbox.
    async fn notices(&self) -> Vec<String> {
        let payloads: Vec<String> =
            sqlx::query_scalar("SELECT payload FROM jobs WHERE kind = $1").bind(INBOUND_JOB).fetch_all(&self.db).await.unwrap();
        let mut out = Vec::new();
        for p in payloads {
            let v: serde_json::Value = serde_json::from_str(&p).unwrap();
            let raw = self.blobs.get(v["blob_key"].as_str().unwrap()).await.unwrap();
            out.push(String::from_utf8_lossy(&raw).into_owned());
        }
        out
    }
}

// ---------- DKIM: TXT cache to verify without DNS ----------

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

// ---------- Tests ----------

#[tokio::test]
async fn delivers_signed_and_dkim_verifies() {
    let e = env().await;
    let key = e.send("ana@nuestro.test", &["bea@destino.test", "carla@destino.test"], "Hola").await;
    assert_eq!(e.engine.run_due().await.unwrap(), 1, "one row per destination domain");
    let (status, attempts, _) = e.row(&key).await;
    assert_eq!((status.as_str(), attempts), ("sent", 1));
    let got = e.mx.received();
    assert_eq!(got.len(), 1);
    let (from, rcpts, data) = &got[0];
    assert_eq!(from, "ana@nuestro.test");
    assert_eq!(rcpts, &vec!["bea@destino.test".to_string(), "carla@destino.test".to_string()]);
    let text = String::from_utf8_lossy(data);
    assert!(text.starts_with("DKIM-Signature:"), "signed with DKIM: {text}");
    assert!(text.contains("s=rustmail"), "selector rustmailYYYYMM");
    assert!(text.contains("\r\n.empieza con punto\r\n"), "the leading dot survives dot-stuffing");
    let results = verify_dkim(&e.db, data).await;
    assert!(!results.is_empty() && results.iter().all(|r| r == "pass"), "DKIM verifies with mail-auth: {results:?}");
    // What's delivered counts toward the limits.
    let logged: i64 = sqlx::query_scalar("SELECT SUM(rcpts)::bigint FROM direct_send_log").fetch_one(&e.db).await.unwrap();
    assert_eq!(logged, 2);
}

#[tokio::test]
async fn temporary_failure_retries_then_delivers() {
    let e = env().await;
    e.mx.on_rcpt("bea@destino.test", &["451 4.7.1 Greylisting, vuelve luego", "250 2.1.5 OK"]);
    let key = e.send("ana@nuestro.test", &["bea@destino.test"], "Greylisting").await;
    e.engine.run_due().await.unwrap();
    let (status, attempts, err) = e.row(&key).await;
    assert_eq!((status.as_str(), attempts), ("deferred", 1));
    assert!(err.unwrap().contains("451"), "the last error is saved");
    // It isn't retried until its time comes.
    assert_eq!(e.engine.run_due().await.unwrap(), 0);
    e.due_now().await;
    e.engine.run_due().await.unwrap();
    let (status, attempts, _) = e.row(&key).await;
    assert_eq!((status.as_str(), attempts), ("sent", 2));
    assert_eq!(e.mx.received().len(), 1);
    assert!(e.notices().await.is_empty(), "no bounce");
}

#[tokio::test]
async fn permanent_failure_bounces_with_spanish_dsn() {
    let e = env().await;
    e.mx.on_rcpt("nadie@destino.test", &["550 5.1.1 User unknown"]);
    let key = e.send("ana@nuestro.test", &["nadie@destino.test", "bea@destino.test"], "Presupuesto").await;
    e.engine.run_due().await.unwrap();
    let (status, _, err) = e.row(&key).await;
    assert_eq!(status, "bounced");
    assert!(err.unwrap().contains("550"));
    assert_eq!(e.mx.received()[0].1, vec!["bea@destino.test".to_string()], "the other recipient is delivered");
    let notices = e.notices().await;
    assert_eq!(notices.len(), 1, "one notice to the sender");
    let n = &notices[0];
    assert!(n.contains("report-type=delivery-status"));
    assert!(n.contains("Final-Recipient: rfc822; nadie@destino.test"));
    assert!(n.contains("Action: failed") && n.contains("Status: 5.1.1"));
    assert!(!n.contains("Final-Recipient: rfc822; bea@destino.test"));
    assert!(n.contains("Content-Type: text/plain; charset=utf-8"));
    // Retrying a bounce now: only the failed one goes back to the queue.
    let id: String = sqlx::query_scalar("SELECT id FROM direct_queue WHERE blob_key = $1").bind(&key).fetch_one(&e.db).await.unwrap();
    assert!(engine::retry_now(&e.db, &id).await.unwrap());
    e.mx.on_rcpt("nadie@destino.test", &["250 OK"]);
    e.engine.run_due().await.unwrap();
    assert_eq!(e.row(&key).await.0, "sent");
    assert_eq!(e.mx.received()[1].1, vec!["nadie@destino.test".to_string()]);
}

#[tokio::test]
async fn unknown_domain_bounces_immediately() {
    let e = env().await;
    let key = e.send("ana@nuestro.test", &["x@noexiste.test"], "Nada").await;
    e.engine.run_due().await.unwrap();
    let (status, _, err) = e.row(&key).await;
    assert_eq!(status, "bounced");
    assert!(err.unwrap().contains("5.1.2"));
    assert_eq!(e.notices().await.len(), 1);
}

#[tokio::test]
async fn expires_after_max_age_and_warns_sender() {
    let e = env().await;
    e.mx.on_rcpt("bea@destino.test", &["421 4.3.2 Sistema no disponible"]);
    let key = e.send("ana@nuestro.test", &["bea@destino.test"], "Caduca").await;
    e.engine.run_due().await.unwrap();
    assert_eq!(e.row(&key).await.0, "deferred");
    // The 5 days go by.
    sqlx::query("UPDATE direct_queue SET expires_at = 1, created_at = 0, next_attempt_at = 0").execute(&e.db).await.unwrap();
    e.engine.run_due().await.unwrap();
    let (status, attempts, _) = e.row(&key).await;
    assert_eq!((status.as_str(), attempts), ("expired", 2));
    let notices = e.notices().await;
    assert_eq!(notices.len(), 1);
    assert!(notices[0].contains("Action: failed"));
    assert!(notices[0].contains("Status: 4.3.2") || notices[0].contains("Status: 4."), "estado 4.x.x: {}", notices[0]);
    let counts = engine::counts(&e.db).await.unwrap();
    assert_eq!(counts.pending, 0);
}

#[tokio::test]
async fn delay_notice_once() {
    let e = env().await;
    e.mx.on_rcpt("bea@destino.test", &["450 4.2.0 Buzón ocupado"]);
    let key = e.send("ana@nuestro.test", &["bea@destino.test"], "Retraso").await;
    // It's been in the queue for 5 hours (notice at 4).
    sqlx::query("UPDATE direct_queue SET created_at = created_at - 5 * 3600").execute(&e.db).await.unwrap();
    e.engine.run_due().await.unwrap();
    e.due_now().await;
    e.engine.run_due().await.unwrap();
    assert_eq!(e.row(&key).await.0, "deferred");
    let notices = e.notices().await;
    assert_eq!(notices.len(), 1, "a single delay notice");
    assert!(notices[0].contains("Action: delayed"));
}

#[tokio::test]
async fn sender_hourly_limit_defers_without_attempt() {
    let e = env().await;
    let s = DirectSettings { warmup: false, sender_hour: 2, ..DirectSettings::default() };
    settings::set(&e.db, ds::DIRECT_SETTINGS, &s).await.unwrap();
    let k1 = e.send("ana@nuestro.test", &["a@destino.test"], "1").await;
    let k2 = e.send("ana@nuestro.test", &["b@destino.test"], "2").await;
    let k3 = e.send("ana@nuestro.test", &["c@destino.test"], "3").await;
    e.engine.run_due().await.unwrap();
    assert_eq!(e.row(&k1).await.0, "sent");
    assert_eq!(e.row(&k2).await.0, "sent");
    let (status, attempts, err) = e.row(&k3).await;
    assert_eq!((status.as_str(), attempts), ("deferred", 0), "deferred without using up an attempt");
    assert!(err.unwrap().contains("Sender limit reached"));
    assert_eq!(e.mx.received().len(), 2);
}

#[tokio::test]
async fn warmup_caps_daily_volume() {
    let e = env().await;
    let mut s = DirectSettings { warmup: true, warmup_schedule: vec![1, 5], ..DirectSettings::default() };
    s.warmup_started_at = Some(rustmail::util::now());
    settings::set(&e.db, ds::DIRECT_SETTINGS, &s).await.unwrap();
    let k1 = e.send("ana@nuestro.test", &["a@destino.test"], "1").await;
    let k2 = e.send("ana@nuestro.test", &["b@destino.test"], "2").await;
    e.engine.run_due().await.unwrap();
    assert_eq!(e.row(&k1).await.0, "sent");
    let (status, _, err) = e.row(&k2).await;
    assert_eq!(status, "deferred");
    assert!(err.unwrap().contains("IP warm-up"));
}

#[tokio::test]
async fn spike_pauses_sending_and_alerts_admins() {
    let e = env().await;
    users::create_user(&e.db, "admin@nuestro.test", "Admin", "una-clave-larga-de-prueba").await.unwrap();
    let s = DirectSettings { warmup: false, spike_10min: 2, ..DirectSettings::default() };
    settings::set(&e.db, ds::DIRECT_SETTINGS, &s).await.unwrap();
    let key = e.send("ana@nuestro.test", &["a@destino.test", "b@destino.test", "c@destino.test"], "Masivo").await;
    assert!(ds::pause_state(&e.db).await.unwrap().paused, "the spike pauses sending");
    e.engine.run_due().await.unwrap();
    let (status, attempts, err) = e.row(&key).await;
    assert_eq!((status.as_str(), attempts), ("deferred", 0));
    assert!(err.unwrap().contains("paused"));
    assert!(e.mx.received().is_empty());
    assert!(e.notices().await.iter().any(|n| n.contains("To: <admin@nuestro.test>")), "aviso al administrador");
    rustmail::direct_send::limits::resume(&e.db).await.unwrap();
    e.due_now().await;
    e.engine.run_due().await.unwrap();
    assert_eq!(e.row(&key).await.0, "sent");
}

#[tokio::test]
async fn mta_sts_enforce_skips_unlisted_mx() {
    let e = env().await;
    e.net.set_txt("_mta-sts.destino.test", &["v=STSv1; id=1"]);
    e.net.set_policy("destino.test", Ok("version: STSv1\nmode: enforce\nmx: otro.destino.test\nmax_age: 86400\n".into()));
    let key = e.send("ana@nuestro.test", &["bea@destino.test"], "STS").await;
    e.engine.run_due().await.unwrap();
    let (status, _, err) = e.row(&key).await;
    assert_eq!(status, "deferred");
    assert!(err.unwrap().contains("MTA-STS"));
    assert!(e.mx.received().is_empty(), "never delivered to an MX outside the policy");
}

#[tokio::test]
async fn enqueue_is_idempotent() {
    let e = env().await;
    let raw = message("ana@nuestro.test", "bea@destino.test", "Una vez");
    let key = e.blobs.put(&raw).await.unwrap();
    let to = vec!["bea@destino.test".to_string(), "x@otro.test".to_string()];
    assert_eq!(ds::enqueue(&e.db, &key, raw.len(), "ana@nuestro.test", &to, "local").await.unwrap(), 2);
    assert_eq!(ds::enqueue(&e.db, &key, raw.len(), "ana@nuestro.test", &to, "local").await.unwrap(), 0);
    let _ = &e.queue;
}

// ---------- Authenticated submission server (relay role) ----------

struct Client {
    r: BufReader<tokio::net::tcp::OwnedReadHalf>,
    w: tokio::net::tcp::OwnedWriteHalf,
}

impl Client {
    async fn connect(addr: SocketAddr) -> Self {
        let s = TcpStream::connect(addr).await.unwrap();
        let (r, w) = s.into_split();
        let mut c = Client { r: BufReader::new(r), w };
        assert!(c.reply().await.starts_with("220"));
        c
    }
    async fn reply(&mut self) -> String {
        let mut all = String::new();
        loop {
            let mut l = String::new();
            tokio::time::timeout(Duration::from_secs(10), self.r.read_line(&mut l)).await.unwrap().unwrap();
            all.push_str(&l);
            if l.len() < 4 || l.as_bytes()[3] != b'-' {
                return all;
            }
        }
    }
    async fn cmd(&mut self, c: &str) -> String {
        self.w.write_all(format!("{c}\r\n").as_bytes()).await.unwrap();
        self.reply().await
    }
}

fn plain(user: &str, pass: &str) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(format!("\0{user}\0{pass}"))
}

async fn submission_server(e: &Env) -> SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    let (tx, rx) = watch::channel(false);
    std::mem::forget(tx);
    let srv = SubmissionServer::new(e.db.clone(), e.blobs.clone(), "envio.nuestro.test", 1024 * 1024).with_engine(e.engine.clone());
    tokio::spawn(srv.serve(l, rx));
    addr
}

#[tokio::test]
async fn relay_requires_auth_and_is_never_open() {
    let e = env().await;
    let pass = "clave-de-prueba-muy-larga-123";
    submission::create_credential(&e.db, "rustmail-oficina", pass, &["cliente.test".into()], Some("prueba")).await.unwrap();
    let addr = submission_server(&e).await;

    // No AUTH: nothing, not even to "own" domains.
    let mut c = Client::connect(addr).await;
    let ehlo = c.cmd("EHLO cliente").await;
    assert!(ehlo.contains("AUTH PLAIN LOGIN"), "{ehlo}");
    assert!(c.cmd("MAIL FROM:<ana@cliente.test>").await.starts_with("530"));
    assert!(c.cmd("RCPT TO:<x@destino.test>").await.starts_with("530"));
    assert!(c.cmd("DATA").await.starts_with("530"));
    // Wrong password.
    assert!(c.cmd(&format!("AUTH PLAIN {}", plain("rustmail-oficina", "mala"))).await.starts_with("535"));
    assert!(c.cmd(&format!("AUTH PLAIN {}", plain("nadie", pass))).await.starts_with("535"));
    assert!(c.cmd("MAIL FROM:<ana@cliente.test>").await.starts_with("530"));
    c.cmd("QUIT").await;

    // With AUTH (LOGIN), but a sender from a domain that isn't allowed.
    let mut c = Client::connect(addr).await;
    c.cmd("EHLO cliente").await;
    use base64::Engine as _;
    let b64 = |s: &str| base64::engine::general_purpose::STANDARD.encode(s);
    assert!(c.cmd("AUTH LOGIN").await.starts_with("334"));
    assert!(c.cmd(&b64("rustmail-oficina")).await.starts_with("334"));
    assert!(c.cmd(&b64(pass)).await.starts_with("235"));
    assert!(c.cmd("MAIL FROM:<ana@otro.test>").await.starts_with("553"), "only its domains");
    // Valid sender but someone else's From header: rejected.
    assert!(c.cmd("MAIL FROM:<ana@cliente.test>").await.starts_with("250"));
    assert!(c.cmd("RCPT TO:<bea@destino.test>").await.starts_with("250"));
    assert!(c.cmd("DATA").await.starts_with("354"));
    let bad = String::from_utf8(message("jefe@banco.test", "bea@destino.test", "Suplantación")).unwrap();
    assert!(c.cmd(&format!("{bad}.")).await.starts_with("550"));
    // And a good one.
    assert!(c.cmd("MAIL FROM:<ana@cliente.test>").await.starts_with("250"));
    assert!(c.cmd("RCPT TO:<bea@destino.test>").await.starts_with("250"));
    assert!(c.cmd("DATA").await.starts_with("354"));
    let good = String::from_utf8(message("ana@cliente.test", "bea@destino.test", "Desde otra RustMail")).unwrap();
    let r = c.cmd(&format!("{good}.")).await;
    assert!(r.starts_with("250"), "{r}");
    c.cmd("QUIT").await;

    let src: String = sqlx::query_scalar("SELECT source FROM direct_queue").fetch_one(&e.db).await.unwrap();
    assert_eq!(src, "relay:rustmail-oficina");
    // Delivered directly to the destination MX, signed with the client domain's key.
    e.engine.run_due().await.unwrap();
    let got = e.mx.received();
    assert_eq!(got.len(), 1);
    let text = String::from_utf8_lossy(&got[0].2);
    assert!(text.contains("d=cliente.test"), "DKIM signature from the client's domain");
    assert!(text.contains("authenticated as rustmail-oficina"));
    assert!(verify_dkim(&e.db, &got[0].2).await.iter().all(|r| r == "pass"));
    // The third-party message isn't kept in the store.
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM direct_queue WHERE status = 'sent'").fetch_one(&e.db).await.unwrap();
    assert_eq!(left, 1);

    // Credential disabled: out.
    let cred = submission::credential_by_name(&e.db, "rustmail-oficina").await.unwrap().unwrap();
    submission::set_disabled(&e.db, &cred.id, true).await.unwrap();
    let mut c = Client::connect(addr).await;
    c.cmd("EHLO cliente").await;
    assert!(c.cmd(&format!("AUTH PLAIN {}", plain("rustmail-oficina", pass))).await.starts_with("535"));
}

#[tokio::test]
async fn relay_locks_out_after_repeated_failures() {
    let e = env().await;
    submission::create_credential(&e.db, "oficina", "clave-de-prueba-muy-larga-123", &[], None).await.unwrap();
    let addr = submission_server(&e).await;
    let mut c = Client::connect(addr).await;
    c.cmd("EHLO cliente").await;
    for _ in 0..5 {
        assert!(c.cmd(&format!("AUTH PLAIN {}", plain("oficina", "mala"))).await.starts_with("535"));
    }
    let r = c.cmd(&format!("AUTH PLAIN {}", plain("oficina", "clave-de-prueba-muy-larga-123"))).await;
    assert!(r.starts_with("454"), "temporary lockout after 5 failures: {r}");
    let mut buf = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(2), c.r.read_to_end(&mut buf)).await;
}

#[tokio::test]
async fn credentials_validation() {
    let e = env().await;
    assert!(submission::create_credential(&e.db, "ok-user", "corta", &[], None).await.is_err());
    assert!(submission::create_credential(&e.db, "x", "clave-de-prueba-muy-larga-123", &[], None).await.is_err());
    assert!(
        submission::create_credential(&e.db, "ok-user", "clave-de-prueba-muy-larga-123", &["no es dominio".into()], None).await.is_err()
    );
    let c = submission::create_credential(&e.db, "OK-User", "clave-de-prueba-muy-larga-123", &["Cliente.Test".into()], None).await.unwrap();
    assert_eq!(c.username, "ok-user");
    assert_eq!(c.allowed_domains, vec!["cliente.test".to_string()]);
    assert!(!dkim::keys_for(&e.db, "cliente.test").await.unwrap().is_empty(), "DKIM keys created for its domains");
    let hash: String = sqlx::query_scalar("SELECT password_hash FROM relay_credentials").fetch_one(&e.db).await.unwrap();
    assert!(hash.starts_with("$argon2"), "nunca en claro");
}

// ---------- "Can this server send mail?" checks ----------

#[tokio::test]
async fn readiness_all_good() {
    let e = env().await;
    let ip: IpAddr = "203.0.113.7".parse().unwrap();
    let net = MockNet::new(25);
    net.set_local_ip(ip);
    net.set_mx("outlook.com", &[(10, "mx1.outlook.test")]);
    net.set_probe("mx1.outlook.test", Ok("220 mx1 ESMTP listo".into()));
    net.set_ips("mail.nuestro.test", &[ip]);
    net.set_ptr(ip, &["mail.nuestro.test."]);
    net.set_txt("nuestro.test", &["v=spf1 ip4:203.0.113.0/24 -all"]);
    net.set_txt("_dmarc.nuestro.test", &["v=DMARC1; p=none"]);
    let keys = dkim::ensure_keys(&e.db, "nuestro.test").await.unwrap();
    for k in &keys {
        net.set_txt(&k.dns_host(), &[k.dns_value().as_str()]);
    }
    let s = DirectSettings::default();
    let r = readiness::run(
        &e.db,
        &net,
        readiness::Input {
            hostname: "mail.nuestro.test",
            domains: vec!["nuestro.test".into()],
            settings: &s,
            probe_port25: true,
            include_mx: false,
        },
    )
    .await
    .unwrap();
    let st = |id: &str| r.checks.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("missing {id}: {:#?}", r.checks)).status;
    assert_eq!(st("port25"), Level::Ok);
    assert_eq!(st("ptr"), Level::Ok);
    assert_eq!(st("a"), Level::Ok);
    assert_eq!(st("dnsbl"), Level::Ok);
    assert_eq!(st("spf:nuestro.test"), Level::Ok);
    assert_eq!(st("dkim:nuestro.test"), Level::Ok);
    assert_eq!(st("dmarc:nuestro.test"), Level::Ok);
    assert!(r.ready, "{:#?}", r.checks);
    assert_eq!(r.ip.as_deref(), Some("203.0.113.7"));
    // The published Ed25519 key starts signing too.
    assert!(dkim::keys_for(&e.db, "nuestro.test").await.unwrap().iter().all(|k| k.active));
}

#[tokio::test]
async fn readiness_reports_problems_with_fixes() {
    let e = env().await;
    let ip: IpAddr = "203.0.113.9".parse().unwrap();
    let net = MockNet::new(25);
    net.set_local_ip(ip);
    net.set_mx("outlook.com", &[(10, "mx1.outlook.test")]);
    net.set_mx("yahoo.com", &[(10, "mx1.yahoo.test")]);
    // Port 25 blocked (timeout on all of them).
    net.set_ips("mail.nuestro.test", &[ip]);
    net.set_ptr(ip, &["vmi9.contaboserver.net"]);
    net.set_txt("nuestro.test", &["v=spf1 include:_spf.proveedor.test ~all"]);
    // On Spamcop; Spamhaus answers "public resolver".
    net.set_a("9.113.0.203.bl.spamcop.net", &[Ipv4Addr::new(127, 0, 0, 2)]);
    net.set_a("9.113.0.203.zen.spamhaus.org", &[Ipv4Addr::new(127, 255, 255, 254)]);
    let s = DirectSettings::default();
    let r = readiness::run(
        &e.db,
        &net,
        readiness::Input {
            hostname: "mail.nuestro.test",
            domains: vec!["nuestro.test".into()],
            settings: &s,
            probe_port25: true,
            include_mx: true,
        },
    )
    .await
    .unwrap();
    let get = |id: &str| r.checks.iter().find(|c| c.id == id).unwrap().clone();
    assert_eq!(get("port25").status, Level::Fail);
    assert!(get("port25").fix.unwrap().contains("Amazon SES"));
    assert_eq!(get("ptr").status, Level::Fail);
    assert!(get("ptr").fix.unwrap().contains("mail.nuestro.test"));
    // Recognizes the provider by the generic name and says where its panel sets the PTR.
    assert!(get("ptr").fix.unwrap().contains("Contabo"));
    assert_eq!(get("ptr").code, "ptr.mismatch");
    assert_eq!(get("ptr").params["provider"], "Contabo");
    assert_eq!(get("ptr").params["host"], "mail.nuestro.test");
    assert!(r.checks.iter().all(|c| !c.code.is_empty()), "every result can be translated: {:#?}", r.checks);
    let bl = get("dnsbl");
    assert_eq!(bl.status, Level::Fail);
    assert!(bl.detail.contains("SpamCop"));
    assert!(get("spf:nuestro.test").fix.unwrap().contains("ip4:203.0.113.9"), "suggests adding the IP to the existing SPF");
    assert!(get("spf:nuestro.test").fix.unwrap().contains("include:_spf.proveedor.test"), "without losing what was already there");
    assert_eq!(get("dkim:nuestro.test").status, Level::Fail, "the key exists but isn't published");
    assert_eq!(get("dmarc:nuestro.test").status, Level::Fail);
    assert!(!r.ready);
    // Exact DNS records to create.
    let kinds: Vec<(&str, &str)> = r.records.iter().map(|d| (d.kind.as_str(), d.host.as_str())).collect();
    assert!(kinds.contains(&("A", "mail.nuestro.test")));
    assert!(kinds.contains(&("PTR", "203.0.113.9")));
    assert!(kinds.contains(&("MX", "nuestro.test")));
    assert!(kinds.contains(&("TXT", "_dmarc.nuestro.test")));
    assert!(r.records.iter().any(|d| d.host.starts_with("rustmail")
        && d.host.ends_with("._domainkey.nuestro.test")
        && d.value.starts_with("v=DKIM1; k=rsa; p=")));
    // Spamhaus with a public resolver: "can't be checked", not "listed".
    let txt = rustmail::direct_send::render(&r);
    assert!(txt.contains("Spamhaus") && txt.contains("public resolvers"), "{txt}");
}

#[tokio::test]
async fn relay_mode_still_signs_when_dkim_key_exists() {
    let e = env().await;
    dkim::ensure_keys(&e.db, "nuestro.test").await.unwrap();
    let raw = message("ana@nuestro.test", "x@destino.test", "Por relay");
    let signed = dkim::sign(&e.db, &raw).await.unwrap().expect("signature");
    assert!(verify_dkim(&e.db, &signed).await.iter().all(|r| r == "pass"));
    assert!(dkim::sign(&e.db, &message("ana@ajeno.test", "x@destino.test", "x")).await.unwrap().is_none(), "no key, no signature");
}
