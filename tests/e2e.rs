//! De punta a punta: servidor SMTP real en un puerto local → disco → cola → worker → BD.

use rustmail::{
    auth::NoAuth,
    blob::{BlobStore, FsBlobStore},
    config::{Config, SmtpLimits},
    db::{self, Db},
    directory::Directory,
    ingest::{self, Ingestor},
    queue::Queue,
    smtp::SmtpServer,
};
use std::{net::SocketAddr, sync::Arc};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    sync::watch,
};

struct Harness {
    addr: SocketAddr,
    db: Db,
    queue: Queue,
    ingestor: Ingestor,
    _dir: tempfile::TempDir,
    _stop: watch::Sender<bool>,
}

async fn start(limits: SmtpLimits) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let db = db::connect(&format!("sqlite://{}/t.db?mode=rwc", dir.path().display()))
        .await
        .unwrap();
    let directory = Directory::new(db.clone());
    directory.add_mailbox("bob@nuestro.test").await.unwrap();
    directory.add_mailbox("ventas@nuestro.test").await.unwrap();

    let cfg = Config {
        smtp_addr: "127.0.0.1:0".parse().unwrap(),
        hostname: "mx.nuestro.test".into(),
        database_url: String::new(),
        blob_dir: dir.path().join("blobs"),
        limits,
        verify_auth: false,
        workers: 1,
        http_addr: "127.0.0.1:0".parse().unwrap(),
        base_url: "http://localhost".into(),
        relay_url: None,
        web_dir: dir.path().join("web"),
        ice_servers: serde_json::json!([]),
        secure_cookies: false,
    };
    let blobs: Arc<dyn BlobStore> = Arc::new(FsBlobStore::new(&cfg.blob_dir));
    let queue = Queue::new(db.clone());
    let ingestor = Ingestor::new(db.clone(), blobs.clone(), Arc::new(NoAuth), Default::default());
    let listener = TcpListener::bind(cfg.smtp_addr).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (stop, stop_rx) = watch::channel(false);
    tokio::spawn(SmtpServer::new(&cfg, directory, blobs, queue.clone()).serve(listener, stop_rx));
    Harness {
        addr,
        db,
        queue,
        ingestor,
        _dir: dir,
        _stop: stop,
    }
}

impl Harness {
    /// Vacía la cola como lo haría el worker.
    async fn drain(&self) {
        while ingest::run_once(&self.queue, &self.ingestor).await.unwrap() {}
    }

    async fn count(&self, sql: &'static str) -> i64 {
        sqlx::query_scalar(sql).fetch_one(&self.db).await.unwrap()
    }
}

/// Cliente SMTP mínimo que devuelve el código de cada respuesta (juntando las multilínea).
struct Client {
    r: BufReader<tokio::net::tcp::OwnedReadHalf>,
    w: tokio::net::tcp::OwnedWriteHalf,
}

impl Client {
    async fn connect(addr: SocketAddr) -> (Self, String) {
        let (r, w) = TcpStream::connect(addr).await.unwrap().into_split();
        let mut c = Client {
            r: BufReader::new(r),
            w,
        };
        let greeting = c.read().await;
        (c, greeting)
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
        self.w.write_all(raw.as_bytes()).await.unwrap();
    }

    async fn cmd(&mut self, line: &str) -> String {
        self.send(&format!("{line}\r\n")).await;
        self.read().await
    }

    /// Transacción completa; devuelve la respuesta final a DATA.
    async fn deliver(&mut self, from: &str, to: &[&str], body: &str) -> String {
        assert!(
            self.cmd(&format!("MAIL FROM:<{from}>"))
                .await
                .starts_with("250")
        );
        for rcpt in to {
            self.cmd(&format!("RCPT TO:<{rcpt}>")).await;
        }
        let r = self.cmd("DATA").await;
        if !r.starts_with("354") {
            return r;
        }
        self.send(&format!("{body}\r\n.\r\n")).await;
        self.read().await
    }
}

fn mail(from: &str, subject: &str, extra_headers: &str, body: &str) -> String {
    format!(
        "From: {from}\r\nTo: bob@nuestro.test\r\nSubject: {subject}\r\n{extra_headers}\r\n{body}"
    )
}

#[tokio::test]
async fn full_conversation_flow() {
    let h = start(SmtpLimits::default()).await;
    let (mut c, greeting) = Client::connect(h.addr).await;
    assert!(greeting.starts_with("220 mx.nuestro.test"));

    let ehlo = c.cmd("EHLO cliente.externo.test").await;
    assert!(
        ehlo.contains("PIPELINING") && ehlo.contains("SIZE 26214400"),
        "{ehlo}"
    );

    // Destinatarios: inexistente y dominio ajeno se rechazan en RCPT, el bueno se acepta.
    assert!(
        c.cmd("MAIL FROM:<ana@externo.test>")
            .await
            .starts_with("250")
    );
    assert!(
        c.cmd("RCPT TO:<nadie@nuestro.test>")
            .await
            .starts_with("550 5.1.1")
    );
    assert!(
        c.cmd("RCPT TO:<alguien@otro.test>")
            .await
            .starts_with("550 5.7.1")
    );
    assert!(c.cmd("RCPT TO:<Bob@Nuestro.TEST>").await.starts_with("250"));
    assert!(c.cmd("DATA").await.starts_with("354"));
    let first = mail(
        "Ana <ana@externo.test>",
        "Presupuesto 2027",
        "Message-ID: <m1@externo.test>\r\n",
        "Hola Bob,\r\n..empieza con punto\r\n",
    );
    c.send(&format!("{first}\r\n.\r\n")).await;
    assert!(c.read().await.starts_with("250 2.0.0"));

    // Respuesta con cabeceras: mismo hilo.
    let reply = mail(
        "ana@externo.test",
        "Re: Presupuesto 2027",
        "Message-ID: <m2@externo.test>\r\nIn-Reply-To: <m1@externo.test>\r\nReferences: <m1@externo.test>\r\n",
        "Otra cosa",
    );
    assert!(
        c.deliver("ana@externo.test", &["bob@nuestro.test"], &reply)
            .await
            .starts_with("250")
    );

    // Cliente que pierde las cabeceras: se agrupa por asunto porque Ana ya participa.
    let lost = mail(
        "ana@externo.test",
        "RV: presupuesto 2027",
        "Message-ID: <m3@externo.test>\r\n",
        "Sin cabeceras",
    );
    assert!(
        c.deliver("ana@externo.test", &["bob@nuestro.test"], &lost)
            .await
            .starts_with("250")
    );

    // Ataque: un extraño cita el Message-ID del hilo para colarse. Debe abrir un hilo aparte.
    let hijack = mail(
        "eva@malo.test",
        "Re: Presupuesto 2027",
        "Message-ID: <x@malo.test>\r\nIn-Reply-To: <m1@externo.test>\r\n",
        "Cambia el IBAN",
    );
    assert!(
        c.deliver("eva@malo.test", &["bob@nuestro.test"], &hijack)
            .await
            .starts_with("250")
    );

    // Boletín: Promociones.
    let news = mail(
        "ofertas@tienda.test",
        "50% hoy",
        "List-Unsubscribe: <https://tienda.test/baja>\r\n",
        "Compra ya",
    );
    assert!(
        c.deliver("ofertas@tienda.test", &["bob@nuestro.test"], &news)
            .await
            .starts_with("250")
    );
    assert!(c.cmd("QUIT").await.starts_with("221"));

    h.drain().await;

    assert_eq!(h.count("SELECT COUNT(*) FROM messages").await, 5);
    assert_eq!(
        h.count("SELECT COUNT(*) FROM threads").await,
        3,
        "conversación de Ana, la de Eva y el boletín"
    );
    assert_eq!(h.count("SELECT MAX(message_count) FROM threads").await, 3);
    let eva_thread: String =
        sqlx::query_scalar("SELECT thread_id FROM messages WHERE from_addr = 'eva@malo.test'")
            .fetch_one(&h.db)
            .await
            .unwrap();
    let ana_thread: String =
        sqlx::query_scalar("SELECT thread_id FROM messages WHERE message_id = 'm1@externo.test'")
            .fetch_one(&h.db)
            .await
            .unwrap();
    assert_ne!(eva_thread, ana_thread, "secuestro de hilo bloqueado");
    let cat: String =
        sqlx::query_scalar("SELECT category FROM messages WHERE from_addr = 'ofertas@tienda.test'")
            .fetch_one(&h.db)
            .await
            .unwrap();
    assert_eq!(cat, "promotions");
    let body: String =
        sqlx::query_scalar("SELECT text_body FROM messages WHERE message_id = 'm1@externo.test'")
            .fetch_one(&h.db)
            .await
            .unwrap();
    assert!(
        body.contains("\n.empieza con punto"),
        "dot-stuffing deshecho: {body:?}"
    );
    // Log de cambios: un evento por mensaje y otro por hilo.
    assert_eq!(h.count("SELECT COUNT(*) FROM changes").await, 10);
    assert_eq!(
        h.count("SELECT COUNT(*) FROM jobs WHERE status = 'done'")
            .await,
        5
    );
}

#[tokio::test]
async fn pipelining_multiple_recipients_and_idempotency() {
    let h = start(SmtpLimits::default()).await;
    let (mut c, _) = Client::connect(h.addr).await;
    c.cmd("EHLO x.test").await;
    // Todo en una sola escritura, como hace un MTA con PIPELINING.
    let body = mail("ana@externo.test", "Hola a los dos", "", "cuerpo");
    c.send(&format!("MAIL FROM:<ana@externo.test>\r\nRCPT TO:<bob@nuestro.test>\r\nRCPT TO:<ventas@nuestro.test>\r\nDATA\r\n{body}\r\n.\r\nQUIT\r\n"))
        .await;
    let mut codes = Vec::new();
    for _ in 0..6 {
        codes.push(c.read().await.get(..3).unwrap_or("").to_string());
    }
    assert_eq!(codes, ["250", "250", "250", "354", "250", "221"]);

    // El trabajo se procesa dos veces (como tras una caída del worker): no hay duplicados.
    let payload: String = sqlx::query_scalar("SELECT payload FROM jobs")
        .fetch_one(&h.db)
        .await
        .unwrap();
    h.drain().await;
    let job: rustmail::smtp::InboundJob = serde_json::from_str(&payload).unwrap();
    h.ingestor.process(&job).await.unwrap();
    assert_eq!(
        h.count("SELECT COUNT(*) FROM messages").await,
        2,
        "un mensaje por buzón, sin duplicar"
    );
}

#[tokio::test]
async fn size_limits_and_abuse() {
    let h = start(SmtpLimits {
        max_message_bytes: 1000,
        max_errors: 3,
        ..SmtpLimits::default()
    })
    .await;
    let (mut c, _) = Client::connect(h.addr).await;

    assert!(
        c.cmd("MAIL FROM:<a@b.test>").await.starts_with("503"),
        "MAIL antes de EHLO"
    );
    c.cmd("EHLO x.test").await;
    assert!(
        c.cmd("MAIL FROM:<a@b.test> SIZE=5000")
            .await
            .starts_with("552"),
        "SIZE declarado demasiado grande"
    );

    // Mensaje que miente sobre su tamaño: se corta durante DATA.
    let big = mail("a@b.test", "grande", "", &"x".repeat(2000));
    assert!(
        c.deliver("a@b.test", &["bob@nuestro.test"], &big)
            .await
            .starts_with("552")
    );
    assert_eq!(
        h.count("SELECT COUNT(*) FROM jobs").await,
        0,
        "nada encolado"
    );

    // Tras demasiados comandos inválidos se corta la conexión.
    c.cmd("FOO").await;
    c.cmd("BAR").await;
    c.cmd("BAZ").await;
    assert!(c.cmd("QUX").await.starts_with("421"));
}

#[tokio::test]
async fn per_ip_connection_limit() {
    let h = start(SmtpLimits {
        max_connections_per_ip: 2,
        ..SmtpLimits::default()
    })
    .await;
    let (_a, g1) = Client::connect(h.addr).await;
    let (_b, g2) = Client::connect(h.addr).await;
    let (_c, g3) = Client::connect(h.addr).await;
    assert!(g1.starts_with("220") && g2.starts_with("220"));
    assert!(
        g3.starts_with("421"),
        "tercera conexión desde la misma IP rechazada: {g3}"
    );
}
