//! Clave maestra (KEK): vive fuera de la base de datos y solo sirve para envolver las claves de datos.
//!
//! Proveedores:
//! - `RUSTMAIL_MASTER_KEY`: 32 bytes en base64 en una variable de entorno.
//! - Archivo de clave (`RUSTMAIL_MASTER_KEY_FILE` o, por defecto, `rustmail-master.key` junto al directorio
//!   de datos): mismo formato, permisos 0600 obligatorios.
//! - KMS (`RUSTMAIL_KMS_KEY_ID`): esqueleto documentado; aún no implementado (arranque rechazado).
//!
//! Para añadir un KMS (AWS KMS, Vault Transit, GCP…): implementar [`KekProvider`] con `wrap`/`unwrap`
//! llamando a Encrypt/Decrypt del servicio (con la AAD como «encryption context») y devolver `None` en
//! `derive` (las funciones que derivan claves locales —SQLCipher y copias— dirán que no están disponibles).

use async_trait::async_trait;
use base64::{engine::general_purpose::STANDARD, Engine};
use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    XChaCha20Poly1305, XNonce,
};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};
use zeroize::Zeroizing;

pub const ENV_KEY: &str = "RUSTMAIL_MASTER_KEY";
pub const ENV_FILE: &str = "RUSTMAIL_MASTER_KEY_FILE";
pub const ENV_KMS: &str = "RUSTMAIL_KMS_KEY_ID";
pub const DEFAULT_FILE_NAME: &str = "rustmail-master.key";
/// Nombre del archivo de clave antes de llamarse RustMail («Órbita»). Si solo existe ese, se usa.
pub const LEGACY_FILE_NAME: &str = "orbita-master.key";

/// De dónde sale la clave maestra (se muestra en Administración → Cifrado; nunca la clave).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeySource {
    Env,
    File(PathBuf),
    /// Generada en este arranque (instalación nueva) en este archivo.
    Generated(PathBuf),
    Kms(String),
}

impl KeySource {
    pub fn kind(&self) -> &'static str {
        match self {
            KeySource::Env => "env",
            KeySource::File(_) => "file",
            KeySource::Generated(_) => "generated",
            KeySource::Kms(_) => "kms",
        }
    }

    pub fn describe(&self) -> String {
        match self {
            KeySource::Env => format!("variable de entorno {ENV_KEY}"),
            KeySource::File(p) => format!("archivo {}", p.display()),
            KeySource::Generated(p) => format!("archivo {} (generado en la instalación)", p.display()),
            KeySource::Kms(id) => format!("KMS ({id})"),
        }
    }
}

/// Proveedor de la clave maestra. Envuelve y desenvuelve claves pequeñas (claves de datos y de copias).
#[async_trait]
pub trait KekProvider: Send + Sync + 'static {
    fn source(&self) -> KeySource;
    /// Huella estable de la clave maestra (no permite recuperarla). Detecta una clave equivocada.
    fn fingerprint(&self) -> String;
    /// Cifra `key` ligándolo a `aad`. Resultado opaco (formato propio del proveedor).
    async fn wrap(&self, key: &[u8], aad: &[u8]) -> anyhow::Result<Vec<u8>>;
    /// Descifra lo que devolvió `wrap` con la misma `aad`. Falla si la clave maestra no es la buena.
    async fn unwrap(&self, wrapped: &[u8], aad: &[u8]) -> anyhow::Result<Zeroizing<Vec<u8>>>;
    /// Clave derivada para usos locales (SQLCipher). `None` si el proveedor no expone material (KMS).
    fn derive(&self, label: &str) -> Option<Zeroizing<[u8; 32]>> {
        let _ = label;
        None
    }
}

/// Clave maestra local (variable de entorno o archivo).
pub struct LocalKek {
    key: Zeroizing<[u8; 32]>,
    source: KeySource,
}

impl LocalKek {
    pub fn new(key: [u8; 32], source: KeySource) -> Self {
        Self { key: Zeroizing::new(key), source }
    }

    pub fn generate(source: KeySource) -> Self {
        Self::new(rand::random(), source)
    }

    fn hmac(&self, label: &str) -> [u8; 32] {
        let mut m = <Hmac<Sha256> as Mac>::new_from_slice(self.key.as_slice()).expect("HMAC acepta cualquier clave");
        m.update(label.as_bytes());
        m.finalize().into_bytes().into()
    }

    /// Texto base64 de la clave (solo para escribir el archivo o mostrarla una vez en `keys init`).
    pub fn encoded(&self) -> Zeroizing<String> {
        Zeroizing::new(STANDARD.encode(self.key.as_slice()))
    }
}

#[async_trait]
impl KekProvider for LocalKek {
    fn source(&self) -> KeySource {
        self.source.clone()
    }

    fn fingerprint(&self) -> String {
        hex::encode(&self.hmac("orbita-kek-fingerprint-v1")[..8])
    }

    async fn wrap(&self, key: &[u8], aad: &[u8]) -> anyhow::Result<Vec<u8>> {
        Ok(seal(&self.key, key, aad))
    }

    async fn unwrap(&self, wrapped: &[u8], aad: &[u8]) -> anyhow::Result<Zeroizing<Vec<u8>>> {
        open(&self.key, wrapped, aad).ok_or_else(|| anyhow::anyhow!("la clave maestra no descifra esta clave (¿clave equivocada?)"))
    }

    fn derive(&self, label: &str) -> Option<Zeroizing<[u8; 32]>> {
        Some(Zeroizing::new(self.hmac(&format!("orbita-derive-v1|{label}"))))
    }
}

/// Esqueleto de un proveedor KMS. No cifra nada: el arranque se rechaza con un mensaje claro.
pub struct KmsKek {
    pub key_id: String,
}

#[async_trait]
impl KekProvider for KmsKek {
    fn source(&self) -> KeySource {
        KeySource::Kms(self.key_id.clone())
    }
    fn fingerprint(&self) -> String {
        format!("kms:{}", self.key_id)
    }
    async fn wrap(&self, _key: &[u8], _aad: &[u8]) -> anyhow::Result<Vec<u8>> {
        anyhow::bail!("{}", KMS_PENDING)
    }
    async fn unwrap(&self, _wrapped: &[u8], _aad: &[u8]) -> anyhow::Result<Zeroizing<Vec<u8>>> {
        anyhow::bail!("{}", KMS_PENDING)
    }
}

pub const KMS_PENDING: &str = "El proveedor KMS (RUSTMAIL_KMS_KEY_ID) aún no está implementado en esta versión de RustMail. \
Usa RUSTMAIL_MASTER_KEY o un archivo de clave (RUSTMAIL_MASTER_KEY_FILE).";

/// nonce (24) || XChaCha20-Poly1305(msg, aad).
pub(crate) fn seal(key: &[u8; 32], msg: &[u8], aad: &[u8]) -> Vec<u8> {
    let nonce: [u8; 24] = rand::random();
    let c = XChaCha20Poly1305::new(key.into());
    let ct = c.encrypt(XNonce::from_slice(&nonce), Payload { msg, aad }).expect("cifrar en memoria no falla");
    let mut out = Vec::with_capacity(24 + ct.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    out
}

pub(crate) fn open(key: &[u8; 32], data: &[u8], aad: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    if data.len() < 24 + 16 {
        return None;
    }
    let c = XChaCha20Poly1305::new(key.into());
    c.decrypt(XNonce::from_slice(&data[..24]), Payload { msg: &data[24..], aad }).ok().map(Zeroizing::new)
}

// ---------- Archivo y texto de la clave ----------

/// Lee la clave de un texto: base64 de 32 bytes; se ignoran líneas vacías y comentarios (`#`).
pub fn parse_key(text: &str) -> anyhow::Result<[u8; 32]> {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#')).unwrap_or("");
    let raw = Zeroizing::new(STANDARD.decode(line).map_err(|_| anyhow::anyhow!("la clave maestra no es base64 válido"))?);
    anyhow::ensure!(raw.len() == 32, "la clave maestra debe tener 32 bytes (tiene {})", raw.len());
    let mut k = [0u8; 32];
    k.copy_from_slice(&raw);
    Ok(k)
}

/// Lee un archivo de clave comprobando que solo su dueño puede leerlo (0600).
pub fn read_key_file(path: &Path) -> anyhow::Result<[u8; 32]> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let meta = std::fs::metadata(path).map_err(|e| anyhow::anyhow!("no se pudo leer el archivo de la clave maestra {}: {e}", path.display()))?;
        let mode = meta.permissions().mode() & 0o777;
        anyhow::ensure!(
            mode & 0o077 == 0,
            "el archivo de la clave maestra {} tiene permisos demasiado abiertos ({mode:o}). Ejecuta: chmod 600 {}",
            path.display(),
            path.display()
        );
    }
    let text = Zeroizing::new(std::fs::read_to_string(path).map_err(|e| anyhow::anyhow!("no se pudo leer el archivo de la clave maestra {}: {e}", path.display()))?);
    parse_key(&text).map_err(|e| anyhow::anyhow!("{} ({})", e, path.display()))
}

/// Escribe una clave nueva en `path` con permisos 0600. Nunca sobrescribe un archivo existente.
pub fn write_key_file(path: &Path, kek: &LocalKek) -> anyhow::Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| anyhow::anyhow!("no se pudo crear {}: {e}", dir.display()))?;
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => anyhow::anyhow!("ya existe {}: no se sobrescribe una clave maestra", path.display()),
        _ => anyhow::anyhow!("no se pudo crear el archivo de la clave maestra {}: {e}", path.display()),
    })?;
    let body = Zeroizing::new(format!(
        "# Clave maestra de RustMail (XChaCha20-Poly1305, 32 bytes en base64).\n\
         # Sin ella NO se pueden leer el correo, los archivos ni los secretos cifrados: si se pierde, se pierden los datos.\n\
         # Guarda una copia fuera de este servidor (gestor de contraseñas o caja fuerte) y no la metas en las copias de los datos.\n\
         {}\n",
        kek.encoded().as_str()
    ));
    f.write_all(body.as_bytes())?;
    f.sync_all()?;
    Ok(())
}

/// Ruta del archivo de la base de datos (`sqlite://ruta?...`). `None` en memoria.
pub fn db_file(database_url: &str) -> Option<PathBuf> {
    let p = database_url.strip_prefix("sqlite://").or_else(|| database_url.strip_prefix("sqlite:"))?;
    let p = p.split('?').next().unwrap_or("");
    if p.is_empty() || p.contains(":memory:") {
        return None;
    }
    Some(PathBuf::from(p))
}

/// Ruta por defecto del archivo de clave: junto al directorio de datos (no dentro, para que una copia
/// del directorio de datos no lleve la clave con ella). `data/rustmail.db` → `./rustmail-master.key`.
pub fn default_key_path(database_url: &str) -> PathBuf {
    let data_dir = db_file(database_url).and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_else(|| PathBuf::from("data"));
    let base = data_dir.parent().filter(|p| !p.as_os_str().is_empty()).map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
    base.join(DEFAULT_FILE_NAME)
}

/// Si `path` (`…/rustmail-master.key`) no existe pero sí el archivo antiguo de la misma carpeta
/// (`…/orbita-master.key`), devuelve el antiguo y lo avisa: nunca se genera una clave nueva cuando
/// existe la de una instalación anterior.
pub fn legacy_key_fallback(path: PathBuf) -> PathBuf {
    if path.exists() || path.file_name().and_then(|n| n.to_str()) != Some(DEFAULT_FILE_NAME) {
        return path;
    }
    let old = path.with_file_name(LEGACY_FILE_NAME);
    if old.exists() {
        crate::envvar::notice(&format!(
            "se usa el archivo de clave antiguo {} (renómbralo a {} o define RUSTMAIL_MASTER_KEY_FILE)",
            old.display(),
            path.display()
        ));
        return old;
    }
    path
}

/// Resultado de buscar la clave maestra configurada.
pub enum Resolved {
    Found(Arc<dyn KekProvider>),
    /// No hay clave: ni variable ni archivo. `path` = dónde se generaría en una instalación nueva.
    Missing { path: PathBuf },
}

/// Busca la clave en este orden: KMS, `RUSTMAIL_MASTER_KEY`, `RUSTMAIL_MASTER_KEY_FILE`, archivo por defecto.
pub fn resolve(database_url: &str) -> anyhow::Result<Resolved> {
    let env = |k: &str| crate::envvar::var(k).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    if let Some(id) = env(ENV_KMS) {
        return Ok(Resolved::Found(Arc::new(KmsKek { key_id: id })));
    }
    if let Some(v) = crate::envvar::var(ENV_KEY).ok().filter(|v| !v.trim().is_empty()) {
        let v = Zeroizing::new(v);
        let k = parse_key(&v).map_err(|e| anyhow::anyhow!("{ENV_KEY}: {e}"))?;
        return Ok(Resolved::Found(Arc::new(LocalKek::new(k, KeySource::Env))));
    }
    let path = env(ENV_FILE).map(PathBuf::from).unwrap_or_else(|| default_key_path(database_url));
    let path = legacy_key_fallback(path);
    if path.exists() {
        let k = read_key_file(&path)?;
        return Ok(Resolved::Found(Arc::new(LocalKek::new(k, KeySource::File(path)))));
    }
    Ok(Resolved::Missing { path })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_and_parse() {
        assert_eq!(default_key_path("sqlite://data/rustmail.db?mode=rwc"), PathBuf::from("./rustmail-master.key"));
        assert_eq!(default_key_path("sqlite:///var/lib/rustmail/rustmail.db?mode=rwc"), PathBuf::from("/var/lib/rustmail-master.key"));
        let k = LocalKek::generate(KeySource::Env);
        let text = format!("# comentario\n\n{}\n", k.encoded().as_str());
        assert_eq!(parse_key(&text).unwrap(), *k.key);
        assert!(parse_key("aG9sYQ==").is_err());
    }

    #[test]
    fn legacy_key_file() {
        let d = tempfile::tempdir().unwrap();
        let new = d.path().join(DEFAULT_FILE_NAME);
        assert_eq!(legacy_key_fallback(new.clone()), new);
        std::fs::write(d.path().join(LEGACY_FILE_NAME), "x").unwrap();
        assert_eq!(legacy_key_fallback(new.clone()), d.path().join(LEGACY_FILE_NAME));
        std::fs::write(&new, "y").unwrap();
        assert_eq!(legacy_key_fallback(new.clone()), new);
        // Un nombre elegido por el usuario no se sustituye nunca.
        let other = d.path().join("otra.key");
        assert_eq!(legacy_key_fallback(other.clone()), other);
    }

    #[tokio::test]
    async fn wrap_binds_aad() {
        let k = LocalKek::generate(KeySource::Env);
        let w = k.wrap(b"secreto", b"a").await.unwrap();
        assert_eq!(k.unwrap(&w, b"a").await.unwrap().as_slice(), b"secreto");
        assert!(k.unwrap(&w, b"b").await.is_err());
        assert!(LocalKek::generate(KeySource::Env).unwrap(&w, b"a").await.is_err());
    }
}
