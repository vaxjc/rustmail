//! Todo lo que el envío directo pregunta a la red: DNS (MX, A/AAAA, TXT, PTR), la política
//! MTA-STS por HTTPS y la prueba del puerto 25. Va detrás de un trait para que las pruebas usen
//! [`MockNet`] (un MX falso en 127.0.0.1 y un DNS inventado) sin tocar Internet.

use async_trait::async_trait;
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr},
    sync::Mutex,
    time::Duration,
};

const DNS_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DnsError {
    /// El nombre no existe (NXDOMAIN): el dominio de destino está mal escrito o caducó.
    NxDomain,
    /// Fallo pasajero (tiempo agotado, SERVFAIL…): se reintenta más tarde.
    Temporary(String),
}

impl std::fmt::Display for DnsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DnsError::NxDomain => write!(f, "el dominio no existe"),
            DnsError::Temporary(e) => write!(f, "error temporal de DNS: {e}"),
        }
    }
}

pub type Lookup<T> = Result<T, DnsError>;

#[async_trait]
pub trait Net: Send + Sync {
    /// Registros MX (preferencia, host). Vacío = el dominio existe pero no tiene MX.
    async fn mx(&self, domain: &str) -> Lookup<Vec<(u16, String)>>;
    /// Direcciones IPv4 e IPv6 de un nombre.
    async fn ips(&self, host: &str) -> Lookup<Vec<IpAddr>>;
    async fn txt(&self, name: &str) -> Lookup<Vec<String>>;
    async fn ptr(&self, ip: IpAddr) -> Lookup<Vec<String>>;
    /// Solo A (para las listas negras DNSBL, que responden 127.0.0.x).
    async fn a(&self, name: &str) -> Lookup<Vec<Ipv4Addr>>;
    /// Descarga `https://mta-sts.<dominio>/.well-known/mta-sts.txt`.
    async fn mta_sts_policy(&self, domain: &str) -> Result<String, String>;
    /// Abre una conexión al puerto 25 de `host`, lee el saludo y cierra con QUIT. No envía correo.
    async fn probe_port25(&self, host: &str) -> Result<String, String>;
    /// IP de origen con la que este servidor sale a Internet (sin enviar paquetes).
    fn local_ip(&self) -> Option<IpAddr>;
    /// Puerto SMTP de los MX de destino (25; las pruebas usan otro).
    fn smtp_port(&self) -> u16 {
        25
    }
}

/// Resolver del sistema (el mismo de `mail-auth` que usa el resto de RustMail).
pub struct SystemNet {
    auth: mail_auth::MessageAuthenticator,
}

impl SystemNet {
    pub fn new() -> anyhow::Result<Self> {
        Ok(Self { auth: mail_auth::MessageAuthenticator::new_system_conf()? })
    }
}

fn fqdn(n: &str) -> String {
    format!("{}.", n.trim_end_matches('.'))
}

fn map_err(e: mail_auth::hickory_resolver::proto::ProtoError) -> DnsError {
    if e.is_nx_domain() { DnsError::NxDomain } else { DnsError::Temporary(e.to_string()) }
}

/// Convierte el resultado de hickory: «sin registros» es una lista vacía, no un error.
fn records<T>(r: Result<Result<Vec<T>, mail_auth::hickory_resolver::proto::ProtoError>, tokio::time::error::Elapsed>) -> Lookup<Vec<T>> {
    match r {
        Err(_) => Err(DnsError::Temporary("tiempo de espera agotado".into())),
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) if e.is_nx_domain() => Err(DnsError::NxDomain),
        Ok(Err(e)) if e.is_no_records_found() => Ok(Vec::new()),
        Ok(Err(e)) => Err(map_err(e)),
    }
}

#[async_trait]
impl Net for SystemNet {
    async fn mx(&self, domain: &str) -> Lookup<Vec<(u16, String)>> {
        let r = self.auth.resolver();
        records(
            tokio::time::timeout(DNS_TIMEOUT, async {
                r.mx_lookup(fqdn(domain)).await.map(|l| l.iter().map(|m| (m.preference(), m.exchange().to_string().trim_end_matches('.').to_string())).collect())
            })
            .await,
        )
    }

    async fn ips(&self, host: &str) -> Lookup<Vec<IpAddr>> {
        let r = self.auth.resolver();
        records(tokio::time::timeout(DNS_TIMEOUT, async { r.lookup_ip(fqdn(host)).await.map(|l| l.iter().collect()) }).await)
    }

    async fn txt(&self, name: &str) -> Lookup<Vec<String>> {
        let r = self.auth.resolver();
        records(
            tokio::time::timeout(DNS_TIMEOUT, async {
                r.txt_lookup(fqdn(name)).await.map(|l| {
                    l.iter().map(|t| t.txt_data().iter().map(|p| String::from_utf8_lossy(p).into_owned()).collect::<String>()).collect()
                })
            })
            .await,
        )
    }

    async fn ptr(&self, ip: IpAddr) -> Lookup<Vec<String>> {
        let r = self.auth.resolver();
        records(
            tokio::time::timeout(DNS_TIMEOUT, async {
                r.reverse_lookup(ip).await.map(|l| l.iter().map(|p| p.to_string().trim_end_matches('.').to_ascii_lowercase()).collect())
            })
            .await,
        )
    }

    async fn a(&self, name: &str) -> Lookup<Vec<Ipv4Addr>> {
        let r = self.auth.resolver();
        records(tokio::time::timeout(DNS_TIMEOUT, async { r.ipv4_lookup(fqdn(name)).await.map(|l| l.iter().map(|a| a.0).collect()) }).await)
    }

    async fn mta_sts_policy(&self, domain: &str) -> Result<String, String> {
        crate::dns::fetch_policy_text(domain).await
    }

    async fn probe_port25(&self, host: &str) -> Result<String, String> {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let connect = tokio::net::TcpStream::connect((host, 25));
        let stream = match tokio::time::timeout(Duration::from_secs(6), connect).await {
            Ok(Ok(s)) => s,
            Ok(Err(e)) => return Err(e.to_string()),
            Err(_) => return Err("sin respuesta en 6 s".into()),
        };
        let mut r = BufReader::new(stream);
        let mut line = String::new();
        match tokio::time::timeout(Duration::from_secs(10), r.read_line(&mut line)).await {
            Ok(Ok(n)) if n > 0 => {}
            _ => return Err("la conexión se abrió pero no llegó el saludo SMTP".into()),
        }
        let _ = r.get_mut().write_all(b"QUIT\r\n").await;
        Ok(line.trim().to_string())
    }

    fn local_ip(&self) -> Option<IpAddr> {
        // `connect` en UDP no envía nada: solo pregunta a la tabla de rutas por la IP de salida.
        let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
        s.connect("1.1.1.1:53").ok()?;
        Some(s.local_addr().ok()?.ip())
    }
}

/// DNS y red inventados para las pruebas (y para el modo de ensayo del instalador).
#[derive(Default)]
pub struct MockNet {
    pub mx: Mutex<HashMap<String, Lookup<Vec<(u16, String)>>>>,
    pub ips: Mutex<HashMap<String, Vec<IpAddr>>>,
    pub txt: Mutex<HashMap<String, Vec<String>>>,
    pub ptr: Mutex<HashMap<IpAddr, Vec<String>>>,
    pub a: Mutex<HashMap<String, Vec<Ipv4Addr>>>,
    pub policies: Mutex<HashMap<String, Result<String, String>>>,
    pub probe: Mutex<HashMap<String, Result<String, String>>>,
    pub local: Mutex<Option<IpAddr>>,
    pub port: u16,
}

impl MockNet {
    pub fn new(port: u16) -> Self {
        Self { port, ..Default::default() }
    }
    pub fn set_mx(&self, domain: &str, mx: &[(u16, &str)]) {
        self.mx.lock().expect("mutex").insert(domain.into(), Ok(mx.iter().map(|(p, h)| (*p, h.to_string())).collect()));
    }
    pub fn set_mx_error(&self, domain: &str, e: DnsError) {
        self.mx.lock().expect("mutex").insert(domain.into(), Err(e));
    }
    pub fn set_ips(&self, host: &str, ips: &[IpAddr]) {
        self.ips.lock().expect("mutex").insert(host.into(), ips.to_vec());
    }
    pub fn set_txt(&self, name: &str, txt: &[&str]) {
        self.txt.lock().expect("mutex").insert(name.into(), txt.iter().map(|s| s.to_string()).collect());
    }
    pub fn set_ptr(&self, ip: IpAddr, names: &[&str]) {
        self.ptr.lock().expect("mutex").insert(ip, names.iter().map(|s| s.to_string()).collect());
    }
    pub fn set_a(&self, name: &str, ips: &[Ipv4Addr]) {
        self.a.lock().expect("mutex").insert(name.into(), ips.to_vec());
    }
    pub fn set_policy(&self, domain: &str, p: Result<String, String>) {
        self.policies.lock().expect("mutex").insert(domain.into(), p);
    }
    pub fn set_probe(&self, host: &str, r: Result<String, String>) {
        self.probe.lock().expect("mutex").insert(host.into(), r);
    }
    pub fn set_local_ip(&self, ip: IpAddr) {
        *self.local.lock().expect("mutex") = Some(ip);
    }
}

#[async_trait]
impl Net for MockNet {
    async fn mx(&self, domain: &str) -> Lookup<Vec<(u16, String)>> {
        let d = domain.trim_end_matches('.');
        match self.mx.lock().expect("mutex").get(d) {
            Some(r) => r.clone(),
            None if self.ips.lock().expect("mutex").contains_key(d) => Ok(vec![]),
            None => Err(DnsError::NxDomain),
        }
    }
    async fn ips(&self, host: &str) -> Lookup<Vec<IpAddr>> {
        Ok(self.ips.lock().expect("mutex").get(host.trim_end_matches('.')).cloned().unwrap_or_default())
    }
    async fn txt(&self, name: &str) -> Lookup<Vec<String>> {
        Ok(self.txt.lock().expect("mutex").get(name.trim_end_matches('.')).cloned().unwrap_or_default())
    }
    async fn ptr(&self, ip: IpAddr) -> Lookup<Vec<String>> {
        Ok(self.ptr.lock().expect("mutex").get(&ip).cloned().unwrap_or_default())
    }
    async fn a(&self, name: &str) -> Lookup<Vec<Ipv4Addr>> {
        match self.a.lock().expect("mutex").get(name.trim_end_matches('.')) {
            Some(v) => Ok(v.clone()),
            None => Err(DnsError::NxDomain),
        }
    }
    async fn mta_sts_policy(&self, domain: &str) -> Result<String, String> {
        self.policies.lock().expect("mutex").get(domain).cloned().unwrap_or_else(|| Err("sin política".into()))
    }
    async fn probe_port25(&self, host: &str) -> Result<String, String> {
        self.probe.lock().expect("mutex").get(host).cloned().unwrap_or_else(|| Err("tiempo de espera agotado".into()))
    }
    fn local_ip(&self) -> Option<IpAddr> {
        *self.local.lock().expect("mutex")
    }
    fn smtp_port(&self) -> u16 {
        self.port
    }
}
