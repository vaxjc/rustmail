//! Inbound mail encryption: MX certificate (PEM files or ACME), STARTTLS in SMTP,
//! MTA-STS, TLS-RPT and DANE.
//!
//! - [`TlsHub`] holds the current certificate and hands it to rustls on every connection: changing it
//!   (file reload or ACME renewal) doesn't require restarting anything.
//! - [`acme`] obtains and renews the certificate with Let's Encrypt (HTTP-01 or DNS-01 via Cloudflare).
//! - [`mta_sts`] computes the per-domain MTA-STS policy and serves it by `Host`.
//! - [`tlsrpt`] receives and summarizes TLS-RPT reports (RFC 8460).
//! - [`cert`] analyzes certificates and computes the DANE record (TLSA 3 1 1).

pub mod acme;
pub mod cert;
pub mod mta_sts;
pub mod tlsrpt;

pub use cert::CertInfo;

use rustls::{
    ServerConfig,
    server::{ClientHello, ResolvesServerCert},
    sign::CertifiedKey,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, RwLock},
    time::{Duration, SystemTime},
};
use tokio::sync::{Notify, watch};
use tracing::{info, warn};

/// Version and cipher negotiated in a TLS SMTP session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TlsInfo {
    /// `TLSv1.3`, `TLSv1.2`…
    pub version: String,
    /// IANA suite name, e.g. `TLS13_AES_256_GCM_SHA384`.
    pub cipher: String,
}

impl TlsInfo {
    pub fn from_conn(c: &rustls::ServerConnection) -> Self {
        let version = match c.protocol_version() {
            Some(rustls::ProtocolVersion::TLSv1_3) => "TLSv1.3".to_string(),
            Some(rustls::ProtocolVersion::TLSv1_2) => "TLSv1.2".to_string(),
            Some(v) => format!("{v:?}"),
            None => "desconocida".into(),
        };
        let cipher = c
            .negotiated_cipher_suite()
            .map(|s| s.suite().as_str().map(str::to_string).unwrap_or_else(|| format!("{:?}", s.suite())))
            .unwrap_or_else(|| "desconocida".into());
        Self { version, cipher }
    }
}

/// Fixed options (environment variables). What's editable from the web app (ACME) lives in `settings`.
#[derive(Debug, Clone)]
pub struct TlsOptions {
    /// MX name: the certificate must cover it.
    pub hostname: String,
    /// Certificate and key in PEM (`RUSTMAIL_TLS_CERT` / `RUSTMAIL_TLS_KEY`). If set, they take precedence over ACME.
    pub cert_path: Option<PathBuf>,
    pub key_path: Option<PathBuf>,
    /// Folder for the ACME account and certificates (`RUSTMAIL_TLS_DIR`, `data/tls` by default).
    pub dir: PathBuf,
    /// Optional implicit-TLS listener, port-465 style (`RUSTMAIL_SMTPS_ADDR`).
    pub smtps_addr: Option<SocketAddr>,
    /// How often the PEM files are checked for changes (`RUSTMAIL_TLS_RELOAD_SECS`, 30).
    pub reload_every: Duration,
    /// Cloudflare API base (DNS-01).
    pub cloudflare_api: String,
    /// Initial ACME values if they haven't been touched from the web app.
    pub acme_defaults: acme::AcmeSettings,
}

impl TlsOptions {
    pub fn disabled(hostname: &str) -> Self {
        Self {
            hostname: hostname.to_string(),
            cert_path: None,
            key_path: None,
            dir: PathBuf::from("data/tls"),
            smtps_addr: None,
            reload_every: Duration::from_secs(30),
            cloudflare_api: crate::cloudflare::DEFAULT_API.into(),
            acme_defaults: acme::AcmeSettings::default(),
        }
    }

    pub fn from_env(hostname: &str, cloudflare_api: &str) -> anyhow::Result<Self> {
        let var = |k: &str| crate::envvar::var(k).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        let cert_path = var("RUSTMAIL_TLS_CERT").map(PathBuf::from);
        let key_path = var("RUSTMAIL_TLS_KEY").map(PathBuf::from);
        if cert_path.is_some() != key_path.is_some() {
            anyhow::bail!("RUSTMAIL_TLS_CERT and RUSTMAIL_TLS_KEY go together: set both or neither");
        }
        let truthy = |v: Option<String>| v.is_some_and(|v| matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "si" | "sí" | "yes"));
        let acme_defaults = acme::AcmeSettings {
            enabled: truthy(var("RUSTMAIL_ACME")),
            email: var("RUSTMAIL_ACME_EMAIL").unwrap_or_default(),
            staging: truthy(var("RUSTMAIL_ACME_STAGING")),
            challenge: match var("RUSTMAIL_ACME_CHALLENGE").as_deref() {
                Some("http-01") => acme::ChallengeKind::Http01,
                Some("dns-01") => acme::ChallengeKind::Dns01,
                _ => acme::ChallengeKind::Auto,
            },
            directory_url: var("RUSTMAIL_ACME_DIRECTORY"),
        };
        Ok(Self {
            hostname: hostname.to_string(),
            cert_path,
            key_path,
            dir: var("RUSTMAIL_TLS_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("data/tls")),
            smtps_addr: var("RUSTMAIL_SMTPS_ADDR").map(|v| v.parse()).transpose()?,
            reload_every: Duration::from_secs(var("RUSTMAIL_TLS_RELOAD_SECS").map(|v| v.parse()).transpose()?.unwrap_or(30)),
            cloudflare_api: cloudflare_api.to_string(),
            acme_defaults,
        })
    }

    /// Are PEM files configured? Then ACME isn't used.
    pub fn uses_files(&self) -> bool {
        self.cert_path.is_some() && self.key_path.is_some()
    }
}

/// Loaded certificate.
struct Loaded {
    key: Arc<CertifiedKey>,
    info: CertInfo,
}

/// PEM modification times, for hot reloading.
#[derive(Default, Clone, PartialEq, Eq)]
struct FileStamp(Option<SystemTime>, Option<SystemTime>);

struct Inner {
    opts: TlsOptions,
    current: RwLock<Option<Loaded>>,
    /// Pending HTTP-01 challenges: token → authorization.
    challenges: Mutex<HashMap<String, String>>,
    status: Mutex<acme::AcmeStatus>,
    /// Last error loading the configured PEM files.
    file_error: Mutex<Option<String>>,
    stamp: Mutex<FileStamp>,
    /// Wakes up the ACME scheduler (settings changed or "Renew now").
    wake: Notify,
    server_config: OnceLock<Arc<ServerConfig>>,
}

/// Shared state of inbound mail TLS. Cheap to clone.
#[derive(Clone)]
pub struct TlsHub {
    inner: Arc<Inner>,
}

impl Default for TlsHub {
    fn default() -> Self {
        Self::new(TlsOptions::disabled("mx.localhost"))
    }
}

impl std::fmt::Debug for TlsHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TlsHub").field("hostname", &self.inner.opts.hostname).field("available", &self.available()).finish()
    }
}

/// Per-connection certificate resolution: always the current one (reload without restart).
#[derive(Debug)]
struct Resolver(TlsHub);

impl ResolvesServerCert for Resolver {
    fn resolve(&self, _hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        self.0.inner.current.read().expect("healthy lock").as_ref().map(|l| l.key.clone())
    }
}

#[allow(deprecated)]
pub(crate) fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

impl TlsHub {
    pub fn new(opts: TlsOptions) -> Self {
        // reqwest and instant-acme come without their own provider: the process uses ring.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        Self {
            inner: Arc::new(Inner {
                opts,
                current: RwLock::default(),
                challenges: Mutex::default(),
                status: Mutex::default(),
                file_error: Mutex::default(),
                stamp: Mutex::default(),
                wake: Notify::new(),
                server_config: OnceLock::new(),
            }),
        }
    }

    pub fn options(&self) -> &TlsOptions {
        &self.inner.opts
    }

    pub fn hostname(&self) -> &str {
        &self.inner.opts.hostname
    }

    /// Can STARTTLS be offered right now?
    pub fn available(&self) -> bool {
        self.inner.current.read().expect("healthy lock").is_some()
    }

    pub fn info(&self) -> Option<CertInfo> {
        self.inner.current.read().expect("healthy lock").as_ref().map(|l| l.info.clone())
    }

    pub fn file_error(&self) -> Option<String> {
        self.inner.file_error.lock().expect("healthy lock").clone()
    }

    pub fn status(&self) -> acme::AcmeStatus {
        self.inner.status.lock().expect("healthy lock").clone()
    }

    pub(crate) fn update_status(&self, f: impl FnOnce(&mut acme::AcmeStatus)) {
        f(&mut self.inner.status.lock().expect("healthy lock"));
    }

    /// rustls configuration for the SMTP server (a single one; the certificate is resolved on each connection).
    pub fn server_config(&self) -> Arc<ServerConfig> {
        self.inner
            .server_config
            .get_or_init(|| {
                let cfg = ServerConfig::builder_with_provider(provider())
                    .with_safe_default_protocol_versions()
                    .expect("default TLS versions")
                    .with_no_client_auth()
                    .with_cert_resolver(Arc::new(Resolver(self.clone())));
                Arc::new(cfg)
            })
            .clone()
    }

    pub fn acceptor(&self) -> tokio_rustls::TlsAcceptor {
        tokio_rustls::TlsAcceptor::from(self.server_config())
    }

    /// Puts a certificate into service (chain and key in PEM).
    pub fn install_pem(&self, chain_pem: &[u8], key_pem: &[u8], source: cert::Source) -> anyhow::Result<CertInfo> {
        let (key, info) = cert::load_pem(chain_pem, key_pem, source)?;
        *self.inner.current.write().expect("healthy lock") = Some(Loaded { key: Arc::new(key), info: info.clone() });
        Ok(info)
    }

    /// Removes the certificate (STARTTLS stops being advertised).
    pub fn clear(&self) {
        *self.inner.current.write().expect("healthy lock") = None;
    }

    // ---------- HTTP-01 challenges ----------

    pub fn challenge(&self, token: &str) -> Option<String> {
        self.inner.challenges.lock().expect("healthy lock").get(token).cloned()
    }

    pub fn set_challenge(&self, token: &str, key_auth: &str) {
        self.inner.challenges.lock().expect("healthy lock").insert(token.to_string(), key_auth.to_string());
    }

    pub(crate) fn remove_challenge(&self, token: &str) {
        self.inner.challenges.lock().expect("healthy lock").remove(token);
    }

    // ---------- Startup and tasks ----------

    /// Loads whatever there is at startup: the configured PEM files or, failing that, the last stored ACME certificate.
    pub async fn load_initial(&self) {
        if self.inner.opts.uses_files() {
            self.reload_files(true);
        } else if let Err(e) = acme::load_stored(self) {
            warn!(error = %e, "could not load the stored ACME certificate");
        }
        match self.info() {
            Some(i) => info!(subject = i.subject, not_after = i.not_after, source = ?i.source, "inbound mail TLS ready (STARTTLS)"),
            None => info!("no certificate for inbound mail: STARTTLS isn't advertised"),
        }
    }

    fn stamp_of(&self) -> FileStamp {
        let m = |p: &Option<PathBuf>| p.as_deref().and_then(|p| std::fs::metadata(p).ok()).and_then(|m| m.modified().ok());
        FileStamp(m(&self.inner.opts.cert_path), m(&self.inner.opts.key_path))
    }

    /// Rereads the PEM files if they changed (or always with `force`). If they fail, the previous certificate is kept.
    pub fn reload_files(&self, force: bool) -> bool {
        let (Some(cp), Some(kp)) = (self.inner.opts.cert_path.clone(), self.inner.opts.key_path.clone()) else {
            return false;
        };
        let stamp = self.stamp_of();
        {
            let mut last = self.inner.stamp.lock().expect("healthy lock");
            if !force && *last == stamp {
                return false;
            }
            *last = stamp;
        }
        match read_pair(&cp, &kp).and_then(|(c, k)| self.install_pem(&c, &k, cert::Source::Files)) {
            Ok(info) => {
                info!(subject = info.subject, not_after = info.not_after, "TLS certificate loaded from files");
                *self.inner.file_error.lock().expect("healthy lock") = None;
                true
            }
            Err(e) => {
                warn!(error = %e, "could not load the configured TLS certificate; keeping the previous one");
                *self.inner.file_error.lock().expect("healthy lock") = Some(format!("{e:#}"));
                false
            }
        }
    }

    /// Asks the ACME scheduler to check now (new settings or forced renewal).
    pub fn wake(&self) {
        self.inner.wake.notify_one();
    }

    /// Background tasks: PEM reload and ACME scheduler, until `shutdown`.
    pub async fn run(self, db: crate::db::Db, mut shutdown: watch::Receiver<bool>) {
        if self.inner.opts.uses_files() {
            loop {
                tokio::select! {
                    _ = shutdown.changed() => return,
                    _ = tokio::time::sleep(self.inner.opts.reload_every) => { self.reload_files(false); }
                }
            }
        }
        acme::run_scheduler(self, db, shutdown).await;
    }

    pub(crate) async fn wait_wake(&self) {
        self.inner.wake.notified().await;
    }
}

fn read_pair(cert: &Path, key: &Path) -> anyhow::Result<(Vec<u8>, Vec<u8>)> {
    let c = std::fs::read(cert).map_err(|e| anyhow::anyhow!("could not read {}: {e}", cert.display()))?;
    let k = std::fs::read(key).map_err(|e| anyhow::anyhow!("could not read {}: {e}", key.display()))?;
    Ok((c, k))
}
