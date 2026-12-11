//! Cifrado del correo entrante: certificado del MX (archivos PEM o ACME), STARTTLS en el SMTP,
//! MTA-STS, TLS-RPT y DANE.
//!
//! - [`TlsHub`] guarda el certificado vigente y lo entrega a rustls en cada conexión: cambiarlo
//!   (recarga de archivos o renovación ACME) no exige reiniciar nada.
//! - [`acme`] obtiene y renueva el certificado con Let's Encrypt (HTTP-01 o DNS-01 por Cloudflare).
//! - [`mta_sts`] calcula la política MTA-STS por dominio y la sirve por `Host`.
//! - [`tlsrpt`] recibe y resume los informes TLS-RPT (RFC 8460).
//! - [`cert`] analiza certificados y calcula el registro DANE (TLSA 3 1 1).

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

/// Versión y cifra negociadas en una sesión SMTP con TLS.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TlsInfo {
    /// `TLSv1.3`, `TLSv1.2`…
    pub version: String,
    /// Nombre IANA de la suite, p. ej. `TLS13_AES_256_GCM_SHA384`.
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

/// Opciones fijas (variables de entorno). Lo editable desde la web (ACME) vive en `settings`.
#[derive(Debug, Clone)]
pub struct TlsOptions {
    /// Nombre del MX: el certificado debe cubrirlo.
    pub hostname: String,
    /// Certificado y clave en PEM (`RUSTMAIL_TLS_CERT` / `RUSTMAIL_TLS_KEY`). Si están, mandan sobre ACME.
    pub cert_path: Option<PathBuf>,
    pub key_path: Option<PathBuf>,
    /// Carpeta para la cuenta y los certificados ACME (`RUSTMAIL_TLS_DIR`, por defecto `data/tls`).
    pub dir: PathBuf,
    /// Escucha opcional con TLS implícito, estilo puerto 465 (`RUSTMAIL_SMTPS_ADDR`).
    pub smtps_addr: Option<SocketAddr>,
    /// Cada cuánto se miran los archivos PEM por si cambiaron (`RUSTMAIL_TLS_RELOAD_SECS`, 30).
    pub reload_every: Duration,
    /// Base de la API de Cloudflare (DNS-01).
    pub cloudflare_api: String,
    /// Valores iniciales de ACME si no se han tocado desde la web.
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
            anyhow::bail!("RUSTMAIL_TLS_CERT y RUSTMAIL_TLS_KEY van juntas: indica las dos o ninguna");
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

    /// ¿Hay archivos PEM configurados? Entonces ACME no se usa.
    pub fn uses_files(&self) -> bool {
        self.cert_path.is_some() && self.key_path.is_some()
    }
}

/// Certificado cargado.
struct Loaded {
    key: Arc<CertifiedKey>,
    info: CertInfo,
}

/// Fechas de modificación de los PEM, para la recarga en caliente.
#[derive(Default, Clone, PartialEq, Eq)]
struct FileStamp(Option<SystemTime>, Option<SystemTime>);

struct Inner {
    opts: TlsOptions,
    current: RwLock<Option<Loaded>>,
    /// Desafíos HTTP-01 pendientes: token → autorización.
    challenges: Mutex<HashMap<String, String>>,
    status: Mutex<acme::AcmeStatus>,
    /// Último error al cargar los PEM configurados.
    file_error: Mutex<Option<String>>,
    stamp: Mutex<FileStamp>,
    /// Despierta al planificador ACME (ajustes cambiados o «Renovar ahora»).
    wake: Notify,
    server_config: OnceLock<Arc<ServerConfig>>,
}

/// Estado compartido del TLS del correo entrante. Barato de clonar.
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

/// Resolución del certificado por conexión: siempre el vigente (recarga sin reinicio).
#[derive(Debug)]
struct Resolver(TlsHub);

impl ResolvesServerCert for Resolver {
    fn resolve(&self, _hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        self.0.inner.current.read().expect("lock sano").as_ref().map(|l| l.key.clone())
    }
}

#[allow(deprecated)]
pub(crate) fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

impl TlsHub {
    pub fn new(opts: TlsOptions) -> Self {
        // reqwest e instant-acme van sin proveedor propio: el proceso usa ring.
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

    /// ¿Se puede ofrecer STARTTLS ahora mismo?
    pub fn available(&self) -> bool {
        self.inner.current.read().expect("lock sano").is_some()
    }

    pub fn info(&self) -> Option<CertInfo> {
        self.inner.current.read().expect("lock sano").as_ref().map(|l| l.info.clone())
    }

    pub fn file_error(&self) -> Option<String> {
        self.inner.file_error.lock().expect("lock sano").clone()
    }

    pub fn status(&self) -> acme::AcmeStatus {
        self.inner.status.lock().expect("lock sano").clone()
    }

    pub(crate) fn update_status(&self, f: impl FnOnce(&mut acme::AcmeStatus)) {
        f(&mut self.inner.status.lock().expect("lock sano"));
    }

    /// Configuración de rustls para el servidor SMTP (una sola; el certificado se resuelve en cada conexión).
    pub fn server_config(&self) -> Arc<ServerConfig> {
        self.inner
            .server_config
            .get_or_init(|| {
                let cfg = ServerConfig::builder_with_provider(provider())
                    .with_safe_default_protocol_versions()
                    .expect("versiones TLS por defecto")
                    .with_no_client_auth()
                    .with_cert_resolver(Arc::new(Resolver(self.clone())));
                Arc::new(cfg)
            })
            .clone()
    }

    pub fn acceptor(&self) -> tokio_rustls::TlsAcceptor {
        tokio_rustls::TlsAcceptor::from(self.server_config())
    }

    /// Pone en servicio un certificado (cadena y clave en PEM).
    pub fn install_pem(&self, chain_pem: &[u8], key_pem: &[u8], source: cert::Source) -> anyhow::Result<CertInfo> {
        let (key, info) = cert::load_pem(chain_pem, key_pem, source)?;
        *self.inner.current.write().expect("lock sano") = Some(Loaded { key: Arc::new(key), info: info.clone() });
        Ok(info)
    }

    /// Quita el certificado (STARTTLS deja de anunciarse).
    pub fn clear(&self) {
        *self.inner.current.write().expect("lock sano") = None;
    }

    // ---------- Desafíos HTTP-01 ----------

    pub fn challenge(&self, token: &str) -> Option<String> {
        self.inner.challenges.lock().expect("lock sano").get(token).cloned()
    }

    pub fn set_challenge(&self, token: &str, key_auth: &str) {
        self.inner.challenges.lock().expect("lock sano").insert(token.to_string(), key_auth.to_string());
    }

    pub(crate) fn remove_challenge(&self, token: &str) {
        self.inner.challenges.lock().expect("lock sano").remove(token);
    }

    // ---------- Arranque y tareas ----------

    /// Carga lo que haya al arrancar: los PEM configurados o, si no, el último certificado ACME guardado.
    pub async fn load_initial(&self) {
        if self.inner.opts.uses_files() {
            self.reload_files(true);
        } else if let Err(e) = acme::load_stored(self) {
            warn!(error = %e, "no se pudo cargar el certificado ACME guardado");
        }
        match self.info() {
            Some(i) => info!(subject = i.subject, not_after = i.not_after, source = ?i.source, "TLS del correo entrante listo (STARTTLS)"),
            None => info!("sin certificado para el correo entrante: STARTTLS no se anuncia"),
        }
    }

    fn stamp_of(&self) -> FileStamp {
        let m = |p: &Option<PathBuf>| p.as_deref().and_then(|p| std::fs::metadata(p).ok()).and_then(|m| m.modified().ok());
        FileStamp(m(&self.inner.opts.cert_path), m(&self.inner.opts.key_path))
    }

    /// Relee los PEM si cambiaron (o siempre con `force`). Si fallan, se mantiene el certificado anterior.
    pub fn reload_files(&self, force: bool) -> bool {
        let (Some(cp), Some(kp)) = (self.inner.opts.cert_path.clone(), self.inner.opts.key_path.clone()) else {
            return false;
        };
        let stamp = self.stamp_of();
        {
            let mut last = self.inner.stamp.lock().expect("lock sano");
            if !force && *last == stamp {
                return false;
            }
            *last = stamp;
        }
        match read_pair(&cp, &kp).and_then(|(c, k)| self.install_pem(&c, &k, cert::Source::Files)) {
            Ok(info) => {
                info!(subject = info.subject, not_after = info.not_after, "certificado TLS cargado desde archivos");
                *self.inner.file_error.lock().expect("lock sano") = None;
                true
            }
            Err(e) => {
                warn!(error = %e, "no se pudo cargar el certificado TLS configurado; se mantiene el anterior");
                *self.inner.file_error.lock().expect("lock sano") = Some(format!("{e:#}"));
                false
            }
        }
    }

    /// Pide al planificador ACME que mire ya (ajustes nuevos o renovación forzada).
    pub fn wake(&self) {
        self.inner.wake.notify_one();
    }

    /// Tareas de fondo: recarga de los PEM y planificador ACME, hasta `shutdown`.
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
    let c = std::fs::read(cert).map_err(|e| anyhow::anyhow!("no se pudo leer {}: {e}", cert.display()))?;
    let k = std::fs::read(key).map_err(|e| anyhow::anyhow!("no se pudo leer {}: {e}", key.display()))?;
    Ok((c, k))
}
