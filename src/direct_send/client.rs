//! Minimal SMTP client for delivering to the destination MX (RFC 5321): EHLO, opportunistic STARTTLS
//! (or mandatory and verified if the domain publishes MTA-STS "enforce"), MAIL, RCPT per recipient
//! and DATA with *dot-stuffing*. Returns each recipient's result separately.

use rustls::{
    DigitallySignedStruct, SignatureScheme,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    pki_types::{CertificateDer, ServerName, UnixTime},
};
use std::{
    net::{IpAddr, SocketAddr},
    sync::{Arc, OnceLock},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    net::{TcpSocket, TcpStream},
};

#[derive(Debug, Clone, Copy)]
pub struct Timeouts {
    pub connect: Duration,
    pub command: Duration,
    pub data_end: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self { connect: Duration::from_secs(30), command: Duration::from_secs(120), data_end: Duration::from_secs(300) }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TlsMode {
    /// STARTTLS if the server offers it, without requiring a valid certificate (usual in SMTP).
    Opportunistic,
    /// MTA-STS "enforce": mandatory STARTTLS and a valid certificate for the MX name.
    Required,
    /// Plaintext (second attempt if the opportunistic TLS handshake fails).
    Disabled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub code: u16,
    pub text: String,
}

impl Reply {
    pub fn line(&self) -> String {
        format!("{} {}", self.code, self.text)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RcptOutcome {
    Delivered(Reply),
    /// 4xx: retried later.
    Temp(Reply),
    /// 5xx: will never be delivered; the sender is notified.
    Perm(Reply),
}

/// Failure affecting all recipients of this connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostFailure {
    /// Couldn't connect, the server answered 4xx or hung up: the next MX is tried or it's retried.
    Temp(String),
    /// 5xx at greeting, MAIL or DATA: not retried.
    Perm(String),
    /// The TLS handshake failed (in opportunistic mode it's retried in plaintext).
    TlsFailed(String),
}

pub struct Attempt<'a> {
    pub ehlo: &'a str,
    pub from: &'a str,
    pub rcpts: &'a [String],
    pub data: &'a [u8],
    pub tls: TlsMode,
    pub bind: Option<IpAddr>,
    pub port: u16,
    pub timeouts: Timeouts,
}

/// Result of a delivery to a specific host, with the encryption used (for the log).
#[derive(Debug, Clone)]
pub struct HostResult {
    pub rcpts: Vec<RcptOutcome>,
    pub tls: bool,
}

struct Smtp<S> {
    r: BufReader<S>,
    timeout: Duration,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Smtp<S> {
    async fn read(&mut self, t: Duration) -> Result<Reply, HostFailure> {
        let mut text = Vec::new();
        let mut code = 0u16;
        for _ in 0..100 {
            let mut line = String::new();
            let n = match tokio::time::timeout(t, self.r.read_line(&mut line)).await {
                Ok(Ok(n)) => n,
                Ok(Err(e)) => return Err(HostFailure::Temp(format!("read error: {e}"))),
                Err(_) => return Err(HostFailure::Temp("the server didn't respond in time".into())),
            };
            if n == 0 {
                return Err(HostFailure::Temp("the server closed the connection".into()));
            }
            let l = line.trim_end();
            if l.len() < 3 || !l.as_bytes()[..3].iter().all(u8::is_ascii_digit) {
                return Err(HostFailure::Temp(format!("invalid SMTP response: {}", crate::util::truncate_chars(l, 200))));
            }
            code = l[..3].parse().unwrap_or(0);
            text.push(l.get(4..).unwrap_or("").to_string());
            if l.as_bytes().get(3) != Some(&b'-') {
                return Ok(Reply { code, text: crate::util::truncate_chars(&text.join(" / "), 1000) });
            }
        }
        Ok(Reply { code, text: "response too long".into() })
    }

    async fn cmd(&mut self, line: &str) -> Result<Reply, HostFailure> {
        self.send(line.as_bytes()).await?;
        self.send(b"\r\n").await?;
        self.flush().await?;
        self.read(self.timeout).await
    }

    async fn send(&mut self, b: &[u8]) -> Result<(), HostFailure> {
        self.r.get_mut().write_all(b).await.map_err(|e| HostFailure::Temp(format!("write error: {e}")))
    }

    async fn flush(&mut self) -> Result<(), HostFailure> {
        self.r.get_mut().flush().await.map_err(|e| HostFailure::Temp(format!("write error: {e}")))
    }
}

fn host_fail(r: &Reply, what: &str) -> HostFailure {
    let msg = format!("{what}: {}", r.line());
    if r.code >= 500 { HostFailure::Perm(msg) } else { HostFailure::Temp(msg) }
}

async fn connect(ip: IpAddr, a: &Attempt<'_>) -> Result<TcpStream, HostFailure> {
    let addr = SocketAddr::new(ip, a.port);
    let fut = async {
        let sock = if ip.is_ipv4() { TcpSocket::new_v4()? } else { TcpSocket::new_v6()? };
        if let Some(b) = a.bind.filter(|b| b.is_ipv4() == ip.is_ipv4()) {
            sock.bind(SocketAddr::new(b, 0))?;
        }
        sock.connect(addr).await
    };
    match tokio::time::timeout(a.timeouts.connect, fut).await {
        Ok(Ok(s)) => {
            let _ = s.set_nodelay(true);
            Ok(s)
        }
        Ok(Err(e)) => Err(HostFailure::Temp(format!("could not connect to {addr}: {e}"))),
        Err(_) => Err(HostFailure::Temp(format!("{addr} didn't respond (port 25 blocked?)"))),
    }
}

/// Delivers `a.data` to the recipients on MX `mx_host` (address `ip`).
pub async fn deliver(ip: IpAddr, mx_host: &str, a: &Attempt<'_>) -> Result<HostResult, HostFailure> {
    let tcp = connect(ip, a).await?;
    let mut s = Smtp { r: BufReader::new(tcp), timeout: a.timeouts.command };
    let greet = s.read(a.timeouts.command).await?;
    if greet.code != 220 {
        return Err(host_fail(&greet, "greeting rejected"));
    }
    let ehlo = ehlo(&mut s, a.ehlo).await?;
    let offers_tls = ehlo.text.to_ascii_uppercase().split(" / ").any(|l| l.trim() == "STARTTLS");
    match a.tls {
        TlsMode::Disabled => transaction(&mut s, &ehlo, a, false).await,
        TlsMode::Required | TlsMode::Opportunistic if offers_tls => {
            let r = s.cmd("STARTTLS").await?;
            if r.code != 220 {
                if a.tls == TlsMode::Required {
                    return Err(HostFailure::Temp(format!("STARTTLS rejected and the domain requires TLS (MTA-STS): {}", r.line())));
                }
                return transaction(&mut s, &ehlo, a, false).await;
            }
            let tcp = s.r.into_inner();
            let connector =
                tokio_rustls::TlsConnector::from(if a.tls == TlsMode::Required { verified_config() } else { any_cert_config() });
            let name = ServerName::try_from(mx_host.trim_end_matches('.').to_string())
                .map_err(|_| HostFailure::Temp(format!("invalid MX name: {mx_host}")))?;
            let tls = match tokio::time::timeout(a.timeouts.command, connector.connect(name, tcp)).await {
                Ok(Ok(t)) => t,
                Ok(Err(e)) => return Err(HostFailure::TlsFailed(format!("TLS handshake with {mx_host} failed: {e}"))),
                Err(_) => return Err(HostFailure::TlsFailed(format!("no response to the TLS handshake from {mx_host}"))),
            };
            let mut s = Smtp { r: BufReader::new(tls), timeout: a.timeouts.command };
            let ehlo = ehlo_tls(&mut s, a.ehlo).await?;
            transaction(&mut s, &ehlo, a, true).await
        }
        TlsMode::Required => {
            Err(HostFailure::Temp(format!("{mx_host} doesn't offer STARTTLS and the domain requires TLS (MTA-STS \"enforce\")")))
        }
        TlsMode::Opportunistic => transaction(&mut s, &ehlo, a, false).await,
    }
}

async fn ehlo<S: AsyncRead + AsyncWrite + Unpin>(s: &mut Smtp<S>, name: &str) -> Result<Reply, HostFailure> {
    let r = s.cmd(&format!("EHLO {name}")).await?;
    if r.code == 250 {
        return Ok(r);
    }
    // Old servers without ESMTP.
    let h = s.cmd(&format!("HELO {name}")).await?;
    if h.code == 250 { Ok(Reply { code: 250, text: String::new() }) } else { Err(host_fail(&h, "HELO rejected")) }
}

async fn ehlo_tls<S: AsyncRead + AsyncWrite + Unpin>(s: &mut Smtp<S>, name: &str) -> Result<Reply, HostFailure> {
    let r = s.cmd(&format!("EHLO {name}")).await?;
    if r.code == 250 { Ok(r) } else { Err(host_fail(&r, "EHLO after STARTTLS rejected")) }
}

async fn transaction<S: AsyncRead + AsyncWrite + Unpin>(
    s: &mut Smtp<S>,
    ehlo: &Reply,
    a: &Attempt<'_>,
    tls: bool,
) -> Result<HostResult, HostFailure> {
    let ext = ehlo.text.to_ascii_uppercase();
    let has = |e: &str| ext.split(" / ").any(|l| l.trim() == e || l.trim().starts_with(&format!("{e} ")));
    let mut mail = format!("MAIL FROM:<{}>", a.from);
    if has("SIZE") {
        mail.push_str(&format!(" SIZE={}", a.data.len()));
    }
    if has("8BITMIME") && a.data.iter().any(|b| *b >= 0x80) {
        mail.push_str(" BODY=8BITMIME");
    }
    let r = s.cmd(&mail).await?;
    if r.code != 250 {
        let _ = s.cmd("QUIT").await;
        return Err(host_fail(&r, "sender rejected"));
    }
    let mut out = Vec::with_capacity(a.rcpts.len());
    let mut accepted = 0;
    for rcpt in a.rcpts {
        let r = s.cmd(&format!("RCPT TO:<{rcpt}>")).await?;
        out.push(match r.code {
            250 | 251 => {
                accepted += 1;
                RcptOutcome::Delivered(r)
            }
            c if c >= 500 => RcptOutcome::Perm(r),
            _ => RcptOutcome::Temp(r),
        });
    }
    if accepted == 0 {
        let _ = s.cmd("QUIT").await;
        return Ok(HostResult { rcpts: out, tls });
    }
    let r = s.cmd("DATA").await?;
    if r.code != 354 {
        let _ = s.cmd("QUIT").await;
        return Err(host_fail(&r, "DATA rejected"));
    }
    s.send(&dot_stuff(a.data)).await?;
    s.flush().await?;
    let r = s.read(a.timeouts.data_end).await?;
    let _ = s.cmd("QUIT").await;
    if r.code != 250 {
        // A rejection at the end of DATA applies to everyone accepted at RCPT.
        let fail = |_: &Reply| if r.code >= 500 { RcptOutcome::Perm(r.clone()) } else { RcptOutcome::Temp(r.clone()) };
        return Ok(HostResult {
            rcpts: out.into_iter().map(|o| if let RcptOutcome::Delivered(x) = &o { fail(x) } else { o }).collect(),
            tls,
        });
    }
    let rcpts = out.into_iter().map(|o| if let RcptOutcome::Delivered(_) = o { RcptOutcome::Delivered(r.clone()) } else { o }).collect();
    Ok(HostResult { rcpts, tls })
}

/// Body ready for DATA: CRLF on every line, ".." at the start of lines beginning with "." and a final ".".
pub fn dot_stuff(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 64);
    for line in data.split_inclusive(|b| *b == b'\n') {
        let body = line.strip_suffix(b"\n").unwrap_or(line);
        let body = body.strip_suffix(b"\r").unwrap_or(body);
        if body.first() == Some(&b'.') {
            out.push(b'.');
        }
        out.extend_from_slice(body);
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(b".\r\n");
    out
}

#[allow(deprecated)]
fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// TLS with full verification against the system roots (MTA-STS "enforce").
fn verified_config() -> Arc<rustls::ClientConfig> {
    static CFG: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    CFG.get_or_init(|| {
        let mut roots = rustls::RootCertStore::empty();
        let loaded = rustls_native_certs::load_native_certs();
        for c in loaded.certs {
            let _ = roots.add(c);
        }
        if roots.is_empty() {
            tracing::warn!("no system root certificates found: deliveries to domains with MTA-STS will fail");
        }
        Arc::new(
            rustls::ClientConfig::builder_with_provider(provider())
                .with_safe_default_protocol_versions()
                .expect("default TLS versions")
                .with_root_certificates(roots)
                .with_no_client_auth(),
        )
    })
    .clone()
}

/// Opportunistic TLS: encrypts even if the certificate isn't valid (better than plaintext, as MTAs do).
fn any_cert_config() -> Arc<rustls::ClientConfig> {
    static CFG: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    CFG.get_or_init(|| {
        let p = provider();
        Arc::new(
            rustls::ClientConfig::builder_with_provider(p.clone())
                .with_safe_default_protocol_versions()
                .expect("default TLS versions")
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(AnyCert(p)))
                .with_no_client_auth(),
        )
    })
    .clone()
}

#[derive(Debug)]
struct AnyCert(Arc<rustls::crypto::CryptoProvider>);

impl ServerCertVerifier for AnyCert {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dot_stuffing() {
        assert_eq!(dot_stuff(b"a\n.b\r\nc"), b"a\r\n..b\r\nc\r\n.\r\n".to_vec());
        assert_eq!(dot_stuff(b"x\r\n"), b"x\r\n.\r\n".to_vec());
    }
}
