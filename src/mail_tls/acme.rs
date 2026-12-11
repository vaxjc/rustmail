//! Certificado automático del MX con ACME (Let's Encrypt).
//!
//! - Desafío HTTP-01: el servidor web de RustMail responde en `/.well-known/acme-challenge/{token}`
//!   (el nombre del MX debe llegar a RustMail por el puerto 80, directamente o a través del proxy).
//! - Desafío DNS-01: si Cloudflare está conectado y gestiona la zona del MX, RustMail publica y
//!   después borra el TXT `_acme-challenge.<mx>`.
//! - Renovación 30 días antes de caducar; si falla, reintentos con espera creciente (1 h → 24 h).
//! - La clave del certificado se conserva entre renovaciones para que el registro DANE (TLSA 3 1 1)
//!   no cambie. Siempre hay una «clave siguiente» preparada: su TLSA se publica antes de rotar.

use super::{TlsHub, cert::{self, CertInfo, Source}};
use crate::{cloudflare, db::Db, settings, util};
use instant_acme::{
    Account, AccountCredentials, AuthorizationStatus, ChallengeType, Identifier, LetsEncrypt, NewAccount, NewOrder, OrderStatus,
    RetryPolicy,
};
use rcgen::PublicKeyData;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::sync::watch;
use tracing::{info, warn};

/// Ajustes editables desde Administración (clave `mail_tls_acme` de `settings`).
pub const SETTINGS_KEY: &str = "mail_tls_acme";
/// Credenciales de la cuenta ACME por directorio (producción y staging son cuentas distintas).
const ACCOUNTS_KEY: &str = "mail_tls_acme_accounts";
/// Rotación de clave pedida: la próxima emisión usa la «clave siguiente».
const ROTATE_KEY: &str = "mail_tls_acme_rotate";

/// Se renueva cuando quedan 30 días o menos.
pub const RENEW_BEFORE_SECS: i64 = 30 * 86400;
/// Aunque no toque renovar, se vuelve a mirar como mucho cada 12 h.
const MAX_SLEEP_SECS: i64 = 12 * 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ChallengeKind {
    /// DNS-01 si Cloudflare gestiona la zona del MX; si no, HTTP-01.
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "http-01")]
    Http01,
    #[serde(rename = "dns-01")]
    Dns01,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct AcmeSettings {
    #[serde(default)]
    pub enabled: bool,
    /// Contacto para avisos de la CA (opcional).
    #[serde(default)]
    pub email: String,
    /// Directorio de pruebas de Let's Encrypt (certificados no válidos para los remitentes).
    #[serde(default)]
    pub staging: bool,
    #[serde(default)]
    pub challenge: ChallengeKind,
    /// Directorio ACME propio (p. ej. Pebble en pruebas). Tiene prioridad sobre `staging`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directory_url: Option<String>,
}

impl AcmeSettings {
    pub fn directory(&self) -> String {
        match &self.directory_url {
            Some(u) if !u.trim().is_empty() => u.trim().to_string(),
            _ if self.staging => LetsEncrypt::Staging.url().to_string(),
            _ => LetsEncrypt::Production.url().to_string(),
        }
    }
}

/// Estado visible en Administración.
#[derive(Debug, Clone, Serialize, Default)]
pub struct AcmeStatus {
    pub running: bool,
    pub last_attempt_at: Option<i64>,
    pub last_success_at: Option<i64>,
    pub last_error: Option<String>,
    /// Fallos seguidos (para la espera entre reintentos).
    pub failures: u32,
    pub next_check_at: Option<i64>,
    /// Método usado en el último intento: `http-01` o `dns-01`.
    pub last_method: Option<String>,
    /// Renovación pedida a mano («Renovar ahora»).
    #[serde(skip)]
    pub force: bool,
}

pub async fn load_settings(db: &Db, defaults: &AcmeSettings) -> anyhow::Result<AcmeSettings> {
    Ok(settings::get::<AcmeSettings>(db, SETTINGS_KEY).await?.unwrap_or_else(|| defaults.clone()))
}

pub async fn save_settings(db: &Db, s: &AcmeSettings) -> anyhow::Result<()> {
    settings::set(db, SETTINGS_KEY, s).await
}

pub async fn rotation_pending(db: &Db) -> anyhow::Result<bool> {
    Ok(settings::get::<bool>(db, ROTATE_KEY).await?.unwrap_or(false))
}

pub async fn request_rotation(db: &Db) -> anyhow::Result<()> {
    settings::set(db, ROTATE_KEY, &true).await
}

/// ¿Se le puede pedir un certificado público a este nombre?
pub fn public_name_problem(host: &str) -> Option<String> {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    if h.parse::<std::net::IpAddr>().is_ok() {
        return Some("el nombre del servidor es una IP; ACME necesita un nombre DNS".into());
    }
    if !h.contains('.') || !util::valid_domain(&h) {
        return Some(format!("«{h}» no es un nombre DNS público"));
    }
    for suffix in [".localhost", ".local", ".test", ".example", ".invalid", ".internal", ".lan", ".home.arpa"] {
        if h.ends_with(suffix) || h == suffix.trim_start_matches('.') {
            return Some(format!("«{h}» no es un nombre público: una CA no puede comprobarlo (cambia RUSTMAIL_HOSTNAME)"));
        }
    }
    None
}

// ---------- Planificación (pura, probada) ----------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    Renew(String),
    /// Segundos hasta la próxima comprobación.
    Wait(i64),
}

/// Espera tras `n` fallos seguidos: 1 h, 2 h, 4 h… hasta 24 h.
pub fn backoff_secs(failures: u32) -> i64 {
    if failures == 0 {
        return 0;
    }
    (3600i64 << (failures - 1).min(5)).min(86400)
}

/// Decide si toca pedir un certificado ahora y, si no, cuándo volver a mirar.
pub fn plan(now: i64, cert: Option<&CertInfo>, host: &str, want_staging: bool, st: &AcmeStatus) -> Plan {
    if st.force {
        return Plan::Renew("renovación solicitada desde Administración".into());
    }
    let need = match cert {
        None => Some("no hay certificado".to_string()),
        Some(c) if c.source != Source::Acme => Some("el certificado actual no es de ACME".into()),
        Some(c) if !c.covers(host) => Some(format!("el certificado no cubre {host}")),
        Some(c) if c.staging && !want_staging => Some("el certificado es de pruebas (staging) y ahora se pide uno real".into()),
        Some(c) if c.not_after - now <= RENEW_BEFORE_SECS => Some(format!("caduca en {} día(s)", ((c.not_after - now).max(0)) / 86400)),
        Some(_) => None,
    };
    match (need, cert) {
        (Some(reason), _) => {
            if st.failures > 0 {
                if let Some(last) = st.last_attempt_at {
                    let retry_at = last + backoff_secs(st.failures);
                    if now < retry_at {
                        return Plan::Wait(retry_at - now);
                    }
                }
            }
            Plan::Renew(reason)
        }
        (None, Some(c)) => Plan::Wait((c.not_after - RENEW_BEFORE_SECS - now).clamp(60, MAX_SLEEP_SECS)),
        (None, None) => Plan::Wait(MAX_SLEEP_SECS),
    }
}

// ---------- Archivos ----------

fn acme_dir(hub: &TlsHub) -> PathBuf {
    hub.options().dir.join("acme")
}

struct Paths {
    chain: PathBuf,
    key: PathBuf,
    next_key: PathBuf,
}

fn paths(hub: &TlsHub) -> Paths {
    let d = acme_dir(hub);
    Paths { chain: d.join("cert.pem"), key: d.join("cert-key.pem"), next_key: d.join("next-key.pem") }
}

fn write_private(path: &Path, data: &[u8]) -> anyhow::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    {
        use std::io::Write;
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn new_key() -> anyhow::Result<rcgen::KeyPair> {
    Ok(rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256)?)
}

fn read_key(path: &Path) -> anyhow::Result<Option<rcgen::KeyPair>> {
    match std::fs::read_to_string(path) {
        Ok(pem) => Ok(Some(rcgen::KeyPair::from_pem(&pem)?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// La clave siguiente (se crea si falta) y su TLSA, para publicarlo antes de rotar.
pub fn next_key_tlsa(hub: &TlsHub) -> anyhow::Result<String> {
    let p = paths(hub);
    let key = match read_key(&p.next_key)? {
        Some(k) => k,
        None => {
            let k = new_key()?;
            write_private(&p.next_key, k.serialize_pem().as_bytes())?;
            k
        }
    };
    Ok(cert::tlsa_311(&cert::spki_hash(&key.subject_public_key_info())))
}

/// Carga el último certificado ACME guardado, si lo hay.
pub fn load_stored(hub: &TlsHub) -> anyhow::Result<()> {
    let p = paths(hub);
    if !p.chain.exists() || !p.key.exists() {
        return Ok(());
    }
    let info = hub.install_pem(&std::fs::read(&p.chain)?, &std::fs::read(&p.key)?, Source::Acme)?;
    info!(subject = info.subject, not_after = info.not_after, "certificado ACME guardado cargado");
    Ok(())
}

// ---------- Planificador ----------

pub async fn run_scheduler(hub: TlsHub, db: Db, mut shutdown: watch::Receiver<bool>) {
    loop {
        if *shutdown.borrow() {
            return;
        }
        let settings = match load_settings(&db, &hub.options().acme_defaults).await {
            Ok(s) => s,
            Err(e) => {
                warn!(error = %e, "ACME: no se pudieron leer los ajustes");
                AcmeSettings::default()
            }
        };
        let wait = if !settings.enabled {
            hub.update_status(|s| {
                s.next_check_at = None;
                s.force = false;
            });
            MAX_SLEEP_SECS
        } else {
            let now = util::now();
            let p = plan(now, hub.info().as_ref(), hub.hostname(), settings.staging || settings.directory_url.is_some(), &hub.status());
            match p {
                Plan::Wait(secs) => secs,
                Plan::Renew(reason) => {
                    info!(reason, host = hub.hostname(), "ACME: pidiendo certificado");
                    attempt(&hub, &db, &settings).await;
                    // Tras un intento, se vuelve a planificar (éxito → espera larga; fallo → espera creciente).
                    continue;
                }
            }
        };
        hub.update_status(|s| s.next_check_at = settings.enabled.then_some(util::now() + wait));
        tokio::select! {
            _ = shutdown.changed() => return,
            _ = hub.wait_wake() => {}
            _ = tokio::time::sleep(Duration::from_secs(wait.max(1) as u64)) => {}
        }
    }
}

/// Un intento de emisión, con el estado actualizado antes y después.
pub async fn attempt(hub: &TlsHub, db: &Db, settings: &AcmeSettings) {
    hub.update_status(|s| {
        s.running = true;
        s.force = false;
        s.last_attempt_at = Some(util::now());
    });
    let result = issue(hub, db, settings).await;
    hub.update_status(|s| {
        s.running = false;
        match &result {
            Ok(_) => {
                s.last_success_at = Some(util::now());
                s.last_error = None;
                s.failures = 0;
            }
            Err(e) => {
                s.last_error = Some(format!("{e:#}"));
                s.failures = s.failures.saturating_add(1);
            }
        }
    });
    match result {
        Ok(info) => info!(subject = info.subject, not_after = info.not_after, issuer = info.issuer, "ACME: certificado emitido e instalado"),
        Err(e) => warn!(error = %format!("{e:#}"), "ACME: no se pudo obtener el certificado"),
    }
}

async fn account(db: &Db, settings: &AcmeSettings) -> anyhow::Result<Account> {
    let directory = settings.directory();
    let builder = || -> anyhow::Result<instant_acme::AccountBuilder> {
        Ok(match crate::envvar::var("RUSTMAIL_ACME_CA_ROOT").ok().filter(|v| !v.is_empty()) {
            // Raíz propia para un directorio de pruebas (Pebble).
            Some(root) => Account::builder_with_root(root)?,
            None => Account::builder()?,
        })
    };
    let mut accounts: BTreeMap<String, serde_json::Value> = settings::get(db, ACCOUNTS_KEY).await?.unwrap_or_default();
    if let Some(v) = accounts.get(&directory) {
        let creds: AccountCredentials = serde_json::from_value(v.clone())?;
        return Ok(builder()?.from_credentials(creds).await?);
    }
    let contact = (!settings.email.trim().is_empty()).then(|| format!("mailto:{}", settings.email.trim()));
    let contacts: Vec<&str> = contact.iter().map(String::as_str).collect();
    let (acc, creds) = builder()?
        .create(&NewAccount { contact: &contacts, terms_of_service_agreed: true, only_return_existing: false }, directory.clone(), None)
        .await?;
    accounts.insert(directory, serde_json::to_value(&creds)?);
    settings::set(db, ACCOUNTS_KEY, &accounts).await?;
    Ok(acc)
}

/// Cloudflare conectado y con la zona del MX: (cliente, id de zona).
async fn cloudflare_for(hub: &TlsHub, db: &Db) -> anyhow::Result<Option<(cloudflare::Client, String)>> {
    let Some(conn) = settings::get::<cloudflare::Connection>(db, cloudflare::SETTINGS_KEY).await? else {
        return Ok(None);
    };
    let cl = cloudflare::Client::new(&hub.options().cloudflare_api, &conn.token);
    Ok(cl.zone_for(hub.hostname()).await.map_err(|e| anyhow::anyhow!(e.message))?.map(|z| (cl, z.id)))
}

/// Pide un certificado para el MX y lo instala. Limpia siempre los desafíos.
pub async fn issue(hub: &TlsHub, db: &Db, settings: &AcmeSettings) -> anyhow::Result<CertInfo> {
    let host = hub.hostname().to_ascii_lowercase();
    if settings.directory_url.is_none() {
        if let Some(p) = public_name_problem(&host) {
            anyhow::bail!("{p}");
        }
    }
    if hub.options().uses_files() {
        anyhow::bail!("hay un certificado configurado por archivos (RUSTMAIL_TLS_CERT): ACME no se usa");
    }
    let cf = match settings.challenge {
        ChallengeKind::Http01 => None,
        ChallengeKind::Dns01 => Some(cloudflare_for(hub, db).await?.ok_or_else(|| {
            anyhow::anyhow!("DNS-01 necesita Cloudflare conectado con la zona de {host} (Administración → Dominios → Cloudflare)")
        })?),
        ChallengeKind::Auto => cloudflare_for(hub, db).await.unwrap_or(None),
    };
    let method = if cf.is_some() { "dns-01" } else { "http-01" };
    hub.update_status(|s| s.last_method = Some(method.into()));

    let acc = account(db, settings).await?;
    let ids = [Identifier::Dns(host.clone())];
    let mut order = acc.new_order(&NewOrder::new(&ids)).await?;

    let mut tokens: Vec<String> = Vec::new();
    let mut txt_ids: Vec<String> = Vec::new();
    let result: anyhow::Result<()> = async {
        let mut auths = order.authorizations();
        while let Some(a) = auths.next().await {
            let mut authz = a?;
            match authz.status {
                AuthorizationStatus::Pending => {}
                AuthorizationStatus::Valid => continue,
                s => anyhow::bail!("autorización en estado inesperado: {s:?}"),
            }
            match &cf {
                None => {
                    let mut ch = authz
                        .challenge(ChallengeType::Http01)
                        .ok_or_else(|| anyhow::anyhow!("la CA no ofrece el desafío HTTP-01"))?;
                    hub.set_challenge(&ch.token, ch.key_authorization().as_str());
                    tokens.push(ch.token.clone());
                    ch.set_ready().await?;
                }
                Some((cl, zone)) => {
                    let mut ch = authz
                        .challenge(ChallengeType::Dns01)
                        .ok_or_else(|| anyhow::anyhow!("la CA no ofrece el desafío DNS-01"))?;
                    let rec = cloudflare::DnsRecord {
                        id: None,
                        kind: "TXT".into(),
                        name: format!("_acme-challenge.{host}"),
                        content: ch.key_authorization().dns_value(),
                        priority: None,
                        ttl: Some(60),
                    };
                    let created = cl.create_dns(zone, &rec).await.map_err(|e| anyhow::anyhow!(e.message))?;
                    if let Some(id) = created.id {
                        txt_ids.push(id);
                    }
                    // Cloudflare publica en segundos; se deja margen a sus servidores autoritativos.
                    tokio::time::sleep(Duration::from_secs(15)).await;
                    ch.set_ready().await?;
                }
            }
        }
        let status = order.poll_ready(&RetryPolicy::new().timeout(Duration::from_secs(120))).await?;
        if status != OrderStatus::Ready {
            anyhow::bail!("la CA no validó el desafío ({status:?}){}", authz_hint(method, &host));
        }
        Ok(())
    }
    .await;
    for t in &tokens {
        hub.remove_challenge(t);
    }
    if let Some((cl, zone)) = &cf {
        for id in &txt_ids {
            if let Err(e) = cl.delete_dns(zone, id).await {
                warn!(error = %e.message, "ACME: no se pudo borrar el TXT del desafío");
            }
        }
    }
    result?;

    // Clave: la de siempre (TLSA estable) o la siguiente si se pidió rotar.
    let p = paths(hub);
    let rotate = rotation_pending(db).await?;
    let key = if rotate {
        match read_key(&p.next_key)? {
            Some(k) => k,
            None => new_key()?,
        }
    } else {
        match read_key(&p.key)? {
            Some(k) => k,
            None => new_key()?,
        }
    };
    let params = rcgen::CertificateParams::new(vec![host.clone()])?;
    let csr = params.serialize_request(&key)?;
    order.finalize_csr(csr.der()).await?;
    let chain = order.poll_certificate(&RetryPolicy::new().timeout(Duration::from_secs(120))).await?;

    let key_pem = key.serialize_pem();
    let info = hub.install_pem(chain.as_bytes(), key_pem.as_bytes(), Source::Acme)?;
    write_private(&p.key, key_pem.as_bytes())?;
    write_private(&p.chain, chain.as_bytes())?;
    if rotate || !p.next_key.exists() {
        let next = new_key()?;
        write_private(&p.next_key, next.serialize_pem().as_bytes())?;
        settings::remove(db, ROTATE_KEY).await?;
    }
    Ok(info)
}

fn authz_hint(method: &str, host: &str) -> String {
    match method {
        "http-01" => format!(
            ": comprueba que http://{host}/.well-known/acme-challenge/ llega a RustMail por el puerto 80 (registro A del MX y proxy)"
        ),
        _ => format!(": comprueba que el token de Cloudflare puede editar el DNS de la zona de {host}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cert(not_after: i64, staging: bool) -> CertInfo {
        CertInfo {
            source: Source::Acme,
            subject: "mx.empresa.com".into(),
            names: vec!["mx.empresa.com".into()],
            issuer: "Let's Encrypt (R11)".into(),
            not_before: 0,
            not_after,
            spki_sha256: String::new(),
            self_signed: false,
            staging,
        }
    }

    #[test]
    fn renewal_planning() {
        let now = 1_000_000_000;
        let ok = AcmeStatus::default();
        // Sin certificado: ahora.
        assert!(matches!(plan(now, None, "mx.empresa.com", false, &ok), Plan::Renew(_)));
        // Quedan 60 días: esperar (como mucho 12 h por vuelta).
        let c = cert(now + 60 * 86400, false);
        assert_eq!(plan(now, Some(&c), "mx.empresa.com", false, &ok), Plan::Wait(MAX_SLEEP_SECS));
        // Quedan 30 días y 1 hora: despierta justo al cumplirse los 30.
        let c = cert(now + 30 * 86400 + 3600, false);
        assert_eq!(plan(now, Some(&c), "mx.empresa.com", false, &ok), Plan::Wait(3600));
        // Quedan 29 días: renovar.
        let c = cert(now + 29 * 86400, false);
        assert!(matches!(plan(now, Some(&c), "mx.empresa.com", false, &ok), Plan::Renew(r) if r.contains("29")));
        // Otro nombre o de staging cuando se quiere uno real: renovar.
        let c = cert(now + 80 * 86400, false);
        assert!(matches!(plan(now, Some(&c), "mail.otra.com", false, &ok), Plan::Renew(_)));
        let c = cert(now + 80 * 86400, true);
        assert!(matches!(plan(now, Some(&c), "mx.empresa.com", false, &ok), Plan::Renew(_)));
        assert!(matches!(plan(now, Some(&c), "mx.empresa.com", true, &ok), Plan::Wait(_)));
        // Forzado.
        let forced = AcmeStatus { force: true, ..Default::default() };
        assert!(matches!(plan(now, Some(&cert(now + 80 * 86400, false)), "mx.empresa.com", false, &forced), Plan::Renew(_)));
    }

    #[test]
    fn retries_back_off() {
        let now = 2_000_000_000;
        let failed = |n: u32, ago: i64| AcmeStatus { failures: n, last_attempt_at: Some(now - ago), ..Default::default() };
        assert_eq!(backoff_secs(0), 0);
        assert_eq!(backoff_secs(1), 3600);
        assert_eq!(backoff_secs(2), 7200);
        assert_eq!(backoff_secs(10), 86400);
        // Un fallo hace 10 min: esperar los 50 que faltan para la hora.
        assert_eq!(plan(now, None, "mx.empresa.com", false, &failed(1, 600)), Plan::Wait(3000));
        // Pasada la espera, se reintenta.
        assert!(matches!(plan(now, None, "mx.empresa.com", false, &failed(1, 3601)), Plan::Renew(_)));
        // Muchos fallos: nunca más de un día.
        assert_eq!(plan(now, None, "mx.empresa.com", false, &failed(9, 0)), Plan::Wait(86400));
    }

    #[test]
    fn names_and_directories() {
        assert!(public_name_problem("mx.localhost").is_some());
        assert!(public_name_problem("mail.empresa.test").is_some());
        assert!(public_name_problem("203.0.113.5").is_some());
        assert!(public_name_problem("localhost").is_some());
        assert!(public_name_problem("mail.empresa.com").is_none());
        let s = AcmeSettings { staging: true, ..Default::default() };
        assert!(s.directory().contains("staging"));
        let s = AcmeSettings { directory_url: Some("https://127.0.0.1:14000/dir".into()), staging: true, ..Default::default() };
        assert_eq!(s.directory(), "https://127.0.0.1:14000/dir");
        assert!(AcmeSettings::default().directory().contains("acme-v02.api.letsencrypt.org"));
        let json = serde_json::to_string(&ChallengeKind::Dns01).unwrap();
        assert_eq!(json, "\"dns-01\"");
    }

    #[test]
    fn next_key_is_stable_until_rotation() {
        let dir = tempfile::tempdir().unwrap();
        let mut opts = super::super::TlsOptions::disabled("mx.empresa.com");
        opts.dir = dir.path().to_path_buf();
        let hub = TlsHub::new(opts);
        let a = next_key_tlsa(&hub).unwrap();
        let b = next_key_tlsa(&hub).unwrap();
        assert_eq!(a, b);
        assert!(a.starts_with("3 1 1 "));
    }
}
