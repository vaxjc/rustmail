//! Inbound SMTP server on tokio.
//!
//! Golden rules:
//! - Policy rejection (foreign domain, nonexistent mailbox, size) → 5xx, the sender doesn't retry.
//! - Our failure (disk, DB, queue) → 4xx, the sender retries. Mail is never silently lost.
//! - We only answer 250 at the end of DATA once the MIME is durably stored and queued.

use super::protocol::{Command, ReadLine, parse_command, read_line};
use crate::{
    blob::BlobStore,
    config::{Config, SmtpLimits},
    directory::{Directory, RcptCheck},
    mail_tls::{TlsHub, TlsInfo},
    queue::Queue,
    util,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, BufWriter},
    net::{TcpListener, TcpStream},
    sync::{OwnedSemaphorePermit, Semaphore, watch},
};
use tracing::{debug, info, warn};

pub const INBOUND_JOB: &str = "inbound";
const MAX_COMMAND_LINE: usize = 4096;

/// What SMTP leaves in the queue for the worker.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InboundJob {
    pub blob_key: String,
    pub size: usize,
    pub remote_ip: String,
    pub helo: String,
    pub envelope_from: String,
    pub recipients: Vec<InboundRecipient>,
    pub received_at: i64,
    /// Local delivery from an authenticated user (SPF/DKIM aren't verified).
    #[serde(default)]
    pub trusted: bool,
}

/// What SMTP adds to the queue job when the session was encrypted. It goes alongside the fields of
/// [`InboundJob`] in the same JSON (so `InboundJob` doesn't change) and the worker reads it separately.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InboundTls {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls: Option<TlsInfo>,
}

#[derive(Serialize)]
struct QueuedInbound<'a> {
    #[serde(flatten)]
    job: &'a InboundJob,
    #[serde(flatten)]
    tls: InboundTls,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InboundRecipient {
    pub address: String,
    pub mailbox_id: String,
}

#[derive(Clone)]
pub struct SmtpServer {
    hostname: Arc<str>,
    limits: SmtpLimits,
    directory: Directory,
    blobs: Arc<dyn BlobStore>,
    queue: Queue,
    per_ip: Arc<Mutex<HashMap<IpAddr, usize>>>,
    slots: Arc<Semaphore>,
    /// Certificate for STARTTLS and implicit TLS. Without it (or without a loaded certificate) STARTTLS isn't advertised.
    tls: Option<TlsHub>,
}

/// How a session ends: closed, or asking to switch to TLS with the returned stream.
enum Next<S> {
    Done,
    StartTls(S),
}

/// Releases the global slot and the per-IP counter when the connection closes, no matter what.
struct ConnGuard {
    ip: IpAddr,
    per_ip: Arc<Mutex<HashMap<IpAddr, usize>>>,
    _permit: OwnedSemaphorePermit,
}

impl Drop for ConnGuard {
    fn drop(&mut self) {
        let mut map = self.per_ip.lock().expect("healthy mutex");
        if let Some(n) = map.get_mut(&self.ip) {
            *n -= 1;
            if *n == 0 {
                map.remove(&self.ip);
            }
        }
    }
}

impl SmtpServer {
    pub fn new(cfg: &Config, directory: Directory, blobs: Arc<dyn BlobStore>, queue: Queue) -> Self {
        Self {
            hostname: cfg.hostname.as_str().into(),
            limits: cfg.limits.clone(),
            directory,
            blobs,
            queue,
            per_ip: Arc::default(),
            slots: Arc::new(Semaphore::new(cfg.limits.max_clients)),
            tls: None,
        }
    }

    /// Enables STARTTLS (and implicit TLS, if [`SmtpServer::serve_implicit_tls`] is used).
    pub fn with_tls(mut self, hub: TlsHub) -> Self {
        self.tls = Some(hub);
        self
    }

    fn tls_ready(&self) -> Option<&TlsHub> {
        self.tls.as_ref().filter(|h| h.available())
    }

    /// Accepts connections until `shutdown` becomes `true`.
    pub async fn serve(self, listener: TcpListener, shutdown: watch::Receiver<bool>) -> anyhow::Result<()> {
        self.accept_loop(listener, shutdown, false).await
    }

    /// Listens with TLS from the first byte (port 465 style). Without a certificate, it drops the connection.
    pub async fn serve_implicit_tls(self, listener: TcpListener, shutdown: watch::Receiver<bool>) -> anyhow::Result<()> {
        self.accept_loop(listener, shutdown, true).await
    }

    async fn accept_loop(self, listener: TcpListener, mut shutdown: watch::Receiver<bool>, implicit_tls: bool) -> anyhow::Result<()> {
        info!(addr = %listener.local_addr()?, implicit_tls, "SMTP listening");
        loop {
            tokio::select! {
                _ = shutdown.changed() => {
                    info!("SMTP: no longer accepting connections");
                    return Ok(());
                }
                accepted = listener.accept() => {
                    let (stream, peer) = match accepted {
                        Ok(v) => v,
                        Err(e) => { warn!(error = %e, "accept failed"); continue; }
                    };
                    let server = self.clone();
                    tokio::spawn(async move {
                        if let Err(e) = server.handle(stream, peer, implicit_tls).await {
                            debug!(%peer, error = %e, "connection ended with an error");
                        }
                    });
                }
            }
        }
    }

    fn admit(&self, ip: IpAddr) -> Option<ConnGuard> {
        let permit = self.slots.clone().try_acquire_owned().ok()?;
        let mut map = self.per_ip.lock().expect("healthy mutex");
        let n = map.entry(ip).or_insert(0);
        if *n >= self.limits.max_connections_per_ip {
            return None;
        }
        *n += 1;
        Some(ConnGuard { ip, per_ip: self.per_ip.clone(), _permit: permit })
    }

    async fn handle(self, mut stream: TcpStream, peer: SocketAddr, implicit_tls: bool) -> anyhow::Result<()> {
        let _ = stream.set_nodelay(true);
        // The slot is held for the whole connection, also after switching to TLS.
        let Some(_guard) = self.admit(peer.ip()) else {
            if !implicit_tls {
                stream.write_all("421 4.7.0 Too many connections, try again later\r\n".as_bytes()).await?;
            }
            return Ok(());
        };
        let idle = Duration::from_secs(self.limits.idle_timeout_secs);

        if implicit_tls {
            let Some(hub) = self.tls_ready() else {
                debug!(%peer, "implicit TLS without a certificate: closing the connection");
                return Ok(());
            };
            let tls = match tokio::time::timeout(idle, hub.acceptor().accept(stream)).await {
                Ok(Ok(s)) => s,
                Ok(Err(e)) => {
                    debug!(%peer, error = %e, "TLS handshake failed");
                    return Ok(());
                }
                Err(_) => return Ok(()),
            };
            let info = TlsInfo::from_conn(tls.get_ref().1);
            self.session(tls, peer, Some(info), true).await?;
            return Ok(());
        }

        match self.session(stream, peer, None, true).await? {
            Next::Done => Ok(()),
            Next::StartTls(raw) => {
                let Some(hub) = self.tls.as_ref() else { return Ok(()) };
                let tls = match tokio::time::timeout(idle, hub.acceptor().accept(raw)).await {
                    Ok(Ok(s)) => s,
                    Ok(Err(e)) => {
                        debug!(%peer, error = %e, "TLS handshake failed after STARTTLS");
                        return Ok(());
                    }
                    Err(_) => return Ok(()),
                };
                let info = TlsInfo::from_conn(tls.get_ref().1);
                debug!(%peer, version = info.version, cipher = info.cipher, "encrypted SMTP session");
                // RFC 3207: after the TLS handshake everything before is forgotten (EHLO included); no new 220.
                match self.session(tls, peer, Some(info), false).await? {
                    Next::Done | Next::StartTls(_) => Ok(()),
                }
            }
        }
    }

    /// An SMTP session over `stream` (plaintext or already encrypted with `tls`).
    async fn session<S: AsyncRead + AsyncWrite + Unpin + Send>(
        &self,
        stream: S,
        peer: SocketAddr,
        tls: Option<TlsInfo>,
        greet: bool,
    ) -> anyhow::Result<Next<S>> {
        let (rd, wr) = tokio::io::split(stream);
        let mut reader = BufReader::new(rd);
        let mut writer = BufWriter::new(wr);

        if greet {
            reply(&mut writer, &format!("220 {} ESMTP rustmail", self.hostname)).await?;
            writer.flush().await?;
        }

        let mut s = Session::default();
        let mut line = Vec::with_capacity(512);
        let idle = Duration::from_secs(self.limits.idle_timeout_secs);
        // Checked on every EHLO/STARTTLS: a freshly loaded certificate works without reconnecting.
        let offer_starttls = || tls.is_none() && self.tls_ready().is_some();

        loop {
            // PIPELINING: we only flush the output buffer when there are no commands left to read.
            if reader.buffer().is_empty() {
                writer.flush().await?;
            }
            let read = match tokio::time::timeout(idle, read_line(&mut reader, &mut line, MAX_COMMAND_LINE)).await {
                Ok(r) => r?,
                Err(_) => {
                    reply(&mut writer, "421 4.4.2 Timed out").await?;
                    break;
                }
            };
            match read {
                ReadLine::Eof => break,
                ReadLine::TooLong => {
                    if s.error(&mut writer, "500 5.5.2 Line too long", self.limits.max_errors).await? {
                        break;
                    }
                    continue;
                }
                ReadLine::Line => {}
            }
            let text = String::from_utf8_lossy(&line);
            match parse_command(&text) {
                Command::Ehlo(domain) => {
                    s.reset();
                    s.helo = Some(domain);
                    let mut ext = vec![
                        format!("250-{} at your service", self.hostname),
                        format!("250-SIZE {}", self.limits.max_message_bytes),
                        "250-8BITMIME".into(),
                        "250-PIPELINING".into(),
                        "250-SMTPUTF8".into(),
                    ];
                    // Only in plaintext and with a certificate: after STARTTLS it's no longer advertised (RFC 3207).
                    if offer_starttls() {
                        ext.push("250-STARTTLS".into());
                    }
                    ext.push("250 ENHANCEDSTATUSCODES".into());
                    for l in ext {
                        reply(&mut writer, &l).await?;
                    }
                }
                Command::Helo(domain) => {
                    s.reset();
                    s.helo = Some(domain);
                    reply(&mut writer, &format!("250 {}", self.hostname)).await?;
                }
                Command::Mail { from, size } => {
                    if s.helo.is_none() {
                        reply(&mut writer, "503 5.5.1 Primero EHLO").await?;
                    } else if s.mail_from.is_some() {
                        reply(&mut writer, "503 5.5.1 A transaction is already in progress").await?;
                    } else if size.is_some_and(|n| n > self.limits.max_message_bytes) {
                        reply(&mut writer, "552 5.3.4 Message exceeds the maximum size").await?;
                    } else {
                        s.mail_from = Some(from);
                        s.declared_size = size.map(|n| n as u64);
                        reply(&mut writer, "250 2.1.0 OK").await?;
                    }
                }
                Command::Rcpt(to) => {
                    if s.mail_from.is_none() {
                        reply(&mut writer, "503 5.5.1 Primero MAIL FROM").await?;
                    } else if s.rcpts.len() >= self.limits.max_recipients {
                        reply(&mut writer, "452 4.5.3 Too many recipients").await?;
                    } else {
                        let msg = match self.directory.check_recipient(&to).await {
                            Ok(RcptCheck::Accept(mailboxes)) => {
                                // Storage quotas: full mailboxes don't receive (for a list, only its other members do).
                                match self.directory.with_room(mailboxes, s.declared_size).await {
                                    Ok((room, None)) => {
                                        for mailbox_id in room {
                                            if !s.rcpts.iter().any(|r| r.mailbox_id == mailbox_id) {
                                                s.rcpts.push(InboundRecipient { address: to.clone(), mailbox_id });
                                            }
                                        }
                                        "250 2.1.5 OK"
                                    }
                                    Ok((_, Some(refusal))) => refusal,
                                    Err(e) => {
                                        warn!(error = %e, "quota lookup failed");
                                        "451 4.3.0 Temporary error, try again later"
                                    }
                                }
                            }
                            // Rejection at RCPT: the sender finds out right away, without us having to receive the body.
                            Ok(RcptCheck::UnknownUser) => "550 5.1.1 No such mailbox",
                            Ok(RcptCheck::RelayDenied) => "550 5.7.1 Relaying not permitted",
                            Err(e) => {
                                warn!(error = %e, "recipient lookup failed");
                                "451 4.3.0 Temporary error, try again later"
                            }
                        };
                        if msg.starts_with('5') {
                            if s.error(&mut writer, msg, self.limits.max_errors).await? {
                                break;
                            }
                        } else {
                            reply(&mut writer, msg).await?;
                        }
                    }
                }
                Command::Data => {
                    if s.mail_from.is_none() || s.rcpts.is_empty() {
                        reply(&mut writer, "554 5.5.1 No valid recipients").await?;
                        continue;
                    }
                    reply(&mut writer, "354 Go ahead; end with <CRLF>.<CRLF>").await?;
                    writer.flush().await?;
                    let outcome = self.receive_data(&mut reader, &s, peer.ip(), idle, tls.as_ref()).await;
                    let msg = match outcome {
                        Ok(DataOutcome::Queued(id)) => format!("250 2.0.0 OK queued {id}"),
                        Ok(DataOutcome::TooBig) => "552 5.3.4 Message exceeds the maximum size".into(),
                        Ok(DataOutcome::Disconnected) => break,
                        Ok(DataOutcome::Timeout) => {
                            reply(&mut writer, "421 4.4.2 Timed out").await?;
                            break;
                        }
                        Err(e) => {
                            warn!(error = %e, "could not store or queue the message");
                            "451 4.3.0 Temporary error, try again later".into()
                        }
                    };
                    reply(&mut writer, &msg).await?;
                    s.reset();
                }
                Command::Rset => {
                    s.reset();
                    reply(&mut writer, "250 2.0.0 OK").await?;
                }
                Command::Noop => reply(&mut writer, "250 2.0.0 OK").await?,
                Command::Vrfy => reply(&mut writer, "252 2.5.0 Addresses aren't verified").await?,
                Command::Quit => {
                    reply(&mut writer, "221 2.0.0 Bye").await?;
                    break;
                }
                Command::StartTls => {
                    if tls.is_some() {
                        // Second STARTTLS in an already encrypted session.
                        if s.error(&mut writer, "503 5.5.1 TLS already active", self.limits.max_errors).await? {
                            break;
                        }
                    } else if !offer_starttls() {
                        reply(&mut writer, "454 4.7.0 TLS not available right now").await?;
                    } else {
                        reply(&mut writer, "220 2.0.0 Ready to start TLS").await?;
                        writer.flush().await?;
                        if !reader.buffer().is_empty() {
                            // Commands sent before the TLS handshake (injection attack like CVE-2011-0411): discarded.
                            warn!(%peer, bytes = reader.buffer().len(), "plaintext data after STARTTLS: discarded");
                        }
                        let rd = reader.into_inner();
                        let wr = writer.into_inner();
                        return Ok(Next::StartTls(rd.unsplit(wr)));
                    }
                }
                Command::Auth => reply(&mut writer, "502 5.5.1 AUTH isn't offered on the MX").await?,
                Command::Unknown(_) => {
                    if s.error(&mut writer, "500 5.5.1 Command not recognized", self.limits.max_errors).await? {
                        break;
                    }
                }
                Command::Invalid(msg) => {
                    if s.error(&mut writer, msg, self.limits.max_errors).await? {
                        break;
                    }
                }
            }
        }
        writer.flush().await?;
        Ok(Next::Done)
    }

    async fn receive_data<R: tokio::io::AsyncBufRead + Unpin>(
        &self,
        reader: &mut R,
        s: &Session,
        ip: IpAddr,
        idle: Duration,
        tls: Option<&TlsInfo>,
    ) -> anyhow::Result<DataOutcome> {
        let max = self.limits.max_message_bytes;
        let helo = s.helo.clone().unwrap_or_default();
        let envelope_from = s.mail_from.clone().unwrap_or_default();
        let received_at = util::now();
        let trace_id = util::new_id("rcv");

        // Our own Received header goes first: it's the only trace line that can be trusted.
        let mut body = received_header(&helo, ip, &self.hostname, &trace_id, tls, &chrono::Utc::now().to_rfc2822()).into_bytes();
        let header_len = body.len();

        let mut line = Vec::with_capacity(1024);
        let mut too_big = false;
        loop {
            let read = match tokio::time::timeout(idle, read_line(reader, &mut line, 1024 * 1024)).await {
                Ok(r) => r?,
                Err(_) => return Ok(DataOutcome::Timeout),
            };
            match read {
                ReadLine::Eof => return Ok(DataOutcome::Disconnected),
                ReadLine::TooLong => {
                    too_big = true;
                    continue;
                }
                ReadLine::Line => {}
            }
            if line == b".\r\n" || line == b".\n" {
                break;
            }
            if too_big {
                continue; // keep reading until the final dot so we can answer 552 cleanly
            }
            // Dot-stuffing: ".." at the start of a line is a literal ".".
            let content = if line.starts_with(b"..") { &line[1..] } else { &line[..] };
            body.extend_from_slice(content);
            // We normalize lone LFs to CRLF (DKIM and parsers expect it that way).
            if body.ends_with(b"\n") && !body.ends_with(b"\r\n") {
                body.pop();
                body.extend_from_slice(b"\r\n");
            }
            if body.len() - header_len > max {
                too_big = true;
                body.truncate(header_len);
            }
        }
        if too_big {
            return Ok(DataOutcome::TooBig);
        }

        let size = body.len();
        let blob_key = self.blobs.put(&body).await?;
        let job = InboundJob {
            blob_key,
            size,
            remote_ip: ip.to_string(),
            helo,
            envelope_from,
            recipients: s.rcpts.clone(),
            received_at,
            trusted: false,
        };
        let queued = QueuedInbound { job: &job, tls: InboundTls { tls: tls.cloned() } };
        self.queue.enqueue(INBOUND_JOB, &queued).await?;
        crate::metrics::count_received("smtp");
        info!(trace_id, size, tls = tls.map(|t| t.version.as_str()).unwrap_or("no"), rcpts = job.recipients.len(), "message accepted");
        Ok(DataOutcome::Queued(trace_id))
    }
}

enum DataOutcome {
    Queued(String),
    TooBig,
    Timeout,
    Disconnected,
}

#[derive(Default)]
struct Session {
    helo: Option<String>,
    mail_from: Option<String>,
    /// `SIZE=` declared in `MAIL FROM` (checked against mailbox quotas at `RCPT TO`).
    declared_size: Option<u64>,
    rcpts: Vec<InboundRecipient>,
    errors: usize,
}

impl Session {
    fn reset(&mut self) {
        self.mail_from = None;
        self.declared_size = None;
        self.rcpts.clear();
    }

    /// Counts a client error. Returns `true` if the connection must be cut (too many errors).
    async fn error<W: AsyncWrite + Unpin>(&mut self, w: &mut W, msg: &str, max: usize) -> std::io::Result<bool> {
        self.errors += 1;
        if self.errors > max {
            reply(w, "421 4.7.0 Too many errors, closing").await?;
            return Ok(true);
        }
        reply(w, msg).await?;
        Ok(false)
    }
}

/// Our `Received` header (RFC 5321 §4.4): `with ESMTPS` and the cipher if the session was encrypted.
pub fn received_header(helo: &str, ip: IpAddr, host: &str, id: &str, tls: Option<&TlsInfo>, date: &str) -> String {
    match tls {
        Some(t) => format!(
            "Received: from {helo} ([{ip}])\r\n\t(using {v} with cipher {c})\r\n\tby {host} (rustmail) with ESMTPS id {id};\r\n\t{date}\r\n",
            v = t.version,
            c = t.cipher,
        ),
        None => format!("Received: from {helo} ([{ip}])\r\n\tby {host} (rustmail) with ESMTP id {id};\r\n\t{date}\r\n"),
    }
}

async fn reply<W: AsyncWrite + Unpin>(w: &mut W, line: &str) -> std::io::Result<()> {
    w.write_all(line.as_bytes()).await?;
    w.write_all(b"\r\n").await
}
