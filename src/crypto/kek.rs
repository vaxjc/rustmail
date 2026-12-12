//! Master key (KEK): lives outside the database and is only used to wrap the data keys.
//!
//! Providers:
//! - `RUSTMAIL_MASTER_KEY`: 32 bytes in base64 in an environment variable.
//! - Key file (`RUSTMAIL_MASTER_KEY_FILE` or, by default, `rustmail-master.key` next to the data
//!   directory that holds the blobs): same format, 0600 permissions required.
//! - KMS (`RUSTMAIL_KMS_KEY_ID`): documented skeleton; not implemented yet (startup refused).
//!
//! To add a KMS (AWS KMS, Vault Transit, GCP…): implement [`KekProvider`] with `wrap`/`unwrap`
//! calling the service's Encrypt/Decrypt (with the AAD as "encryption context").

use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead, KeyInit, Payload},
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
/// Key file name before the RustMail rename ("Órbita"). If only that one exists, it's used.
pub const LEGACY_FILE_NAME: &str = "orbita-master.key";

/// Where the master key comes from (shown in Admin → Encryption; never the key itself).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeySource {
    Env,
    File(PathBuf),
    /// Generated on this startup (new installation) in this file.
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
            KeySource::Env => format!("environment variable {ENV_KEY}"),
            KeySource::File(p) => format!("file {}", p.display()),
            KeySource::Generated(p) => format!("file {} (generated at installation)", p.display()),
            KeySource::Kms(id) => format!("KMS ({id})"),
        }
    }
}

/// Master key provider. Wraps and unwraps small keys (data keys and backup keys).
#[async_trait]
pub trait KekProvider: Send + Sync + 'static {
    fn source(&self) -> KeySource;
    /// Stable master key fingerprint (doesn't allow recovering it). Detects a wrong key.
    fn fingerprint(&self) -> String;
    /// Encrypts `key` binding it to `aad`. Opaque result (provider-specific format).
    async fn wrap(&self, key: &[u8], aad: &[u8]) -> anyhow::Result<Vec<u8>>;
    /// Decrypts what `wrap` returned with the same `aad`. Fails if the master key isn't the right one.
    async fn unwrap(&self, wrapped: &[u8], aad: &[u8]) -> anyhow::Result<Zeroizing<Vec<u8>>>;
}

/// Local master key (environment variable or file).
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
        let mut m = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(self.key.as_slice()).expect("HMAC accepts any key");
        m.update(label.as_bytes());
        m.finalize().into_bytes().into()
    }

    /// Base64 text of the key (only to write the file or show it once in `keys init`).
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
        open(&self.key, wrapped, aad).ok_or_else(|| anyhow::anyhow!("the master key doesn't decrypt this key (wrong key?)"))
    }
}

/// Skeleton of a KMS provider. Encrypts nothing: startup is refused with a clear message.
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

pub const KMS_PENDING: &str = "The KMS provider (RUSTMAIL_KMS_KEY_ID) isn't implemented yet in this version of RustMail. \
Use RUSTMAIL_MASTER_KEY or a key file (RUSTMAIL_MASTER_KEY_FILE).";

/// nonce (24) || XChaCha20-Poly1305(msg, aad).
pub(crate) fn seal(key: &[u8; 32], msg: &[u8], aad: &[u8]) -> Vec<u8> {
    let nonce: [u8; 24] = rand::random();
    let c = XChaCha20Poly1305::new(key.into());
    let ct = c.encrypt(&XNonce::from(nonce), Payload { msg, aad }).expect("in-memory encryption doesn't fail");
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
    c.decrypt(&XNonce::try_from(&data[..24]).ok()?, Payload { msg: &data[24..], aad }).ok().map(Zeroizing::new)
}

// ---------- Key file and text ----------

/// Reads the key from text: base64 of 32 bytes; empty lines and comments (`#`) are ignored.
pub fn parse_key(text: &str) -> anyhow::Result<[u8; 32]> {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#')).unwrap_or("");
    let raw = Zeroizing::new(STANDARD.decode(line).map_err(|_| anyhow::anyhow!("the master key isn't valid base64"))?);
    anyhow::ensure!(raw.len() == 32, "the master key must be 32 bytes (it's {})", raw.len());
    let mut k = [0u8; 32];
    k.copy_from_slice(&raw);
    Ok(k)
}

/// Reads a key file checking that only its owner can read it (0600).
pub fn read_key_file(path: &Path) -> anyhow::Result<[u8; 32]> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let meta = std::fs::metadata(path).map_err(|e| anyhow::anyhow!("could not read the master key file {}: {e}", path.display()))?;
        let mode = meta.permissions().mode() & 0o777;
        anyhow::ensure!(
            mode & 0o077 == 0,
            "the master key file {} has permissions that are too open ({mode:o}). Run: chmod 600 {}",
            path.display(),
            path.display()
        );
    }
    let text = Zeroizing::new(
        std::fs::read_to_string(path).map_err(|e| anyhow::anyhow!("could not read the master key file {}: {e}", path.display()))?,
    );
    parse_key(&text).map_err(|e| anyhow::anyhow!("{} ({})", e, path.display()))
}

/// Writes a new key to `path` with 0600 permissions. Never overwrites an existing file.
pub fn write_key_file(path: &Path, kek: &LocalKek) -> anyhow::Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| anyhow::anyhow!("could not create {}: {e}", dir.display()))?;
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => anyhow::anyhow!("{} already exists: a master key is never overwritten", path.display()),
        _ => anyhow::anyhow!("could not create the master key file {}: {e}", path.display()),
    })?;
    let body = Zeroizing::new(format!(
        "# RustMail master key (XChaCha20-Poly1305, 32 bytes in base64).\n\
         # Without it, mail, files and encrypted secrets can NOT be read: if it's lost, the data is lost.\n\
         # Keep a copy off this server (password manager or safe) and don't put it in the data backups.\n\
         {}\n",
        kek.encoded().as_str()
    ));
    f.write_all(body.as_bytes())?;
    f.sync_all()?;
    Ok(())
}

/// Default key file path: next to the data directory (not inside it, so that a copy of the data
/// directory does not carry the key with it). The data directory is the parent of the blob directory:
/// `data/blobs` -> `./rustmail-master.key`, `/var/lib/rustmail/blobs` -> `/var/lib/rustmail-master.key`.
pub fn default_key_path(blob_dir: &Path) -> PathBuf {
    let data_dir = blob_dir.parent().filter(|p| !p.as_os_str().is_empty()).map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("data"));
    let base = data_dir.parent().filter(|p| !p.as_os_str().is_empty()).map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
    base.join(DEFAULT_FILE_NAME)
}

/// If `path` (`…/rustmail-master.key`) doesn't exist but the old file in the same folder
/// (`…/orbita-master.key`) does, returns the old one and warns: a new key is never generated when
/// a previous installation's key exists.
pub fn legacy_key_fallback(path: PathBuf) -> PathBuf {
    if path.exists() || path.file_name().and_then(|n| n.to_str()) != Some(DEFAULT_FILE_NAME) {
        return path;
    }
    let old = path.with_file_name(LEGACY_FILE_NAME);
    if old.exists() {
        crate::envvar::notice(&format!(
            "using the old key file {} (rename it to {} or set RUSTMAIL_MASTER_KEY_FILE)",
            old.display(),
            path.display()
        ));
        return old;
    }
    path
}

/// Result of looking up the configured master key.
pub enum Resolved {
    Found(Arc<dyn KekProvider>),
    /// No key: neither variable nor file. `path` = where it would be generated on a new installation.
    Missing {
        path: PathBuf,
    },
}

/// Looks up the key in this order: KMS, `RUSTMAIL_MASTER_KEY`, `RUSTMAIL_MASTER_KEY_FILE`, default file
/// (derived from the blob directory, see [`default_key_path`]).
pub fn resolve(blob_dir: &Path) -> anyhow::Result<Resolved> {
    let env = |k: &str| crate::envvar::var(k).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    if let Some(id) = env(ENV_KMS) {
        return Ok(Resolved::Found(Arc::new(KmsKek { key_id: id })));
    }
    if let Some(v) = crate::envvar::var(ENV_KEY).ok().filter(|v| !v.trim().is_empty()) {
        let v = Zeroizing::new(v);
        let k = parse_key(&v).map_err(|e| anyhow::anyhow!("{ENV_KEY}: {e}"))?;
        return Ok(Resolved::Found(Arc::new(LocalKek::new(k, KeySource::Env))));
    }
    let path = env(ENV_FILE).map(PathBuf::from).unwrap_or_else(|| default_key_path(blob_dir));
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
        assert_eq!(default_key_path(Path::new("data/blobs")), PathBuf::from("./rustmail-master.key"));
        assert_eq!(default_key_path(Path::new("/var/lib/rustmail/blobs")), PathBuf::from("/var/lib/rustmail-master.key"));
        assert_eq!(default_key_path(Path::new("/data/blobs")), PathBuf::from("/rustmail-master.key"));
        let k = LocalKek::generate(KeySource::Env);
        let text = format!("# comment\n\n{}\n", k.encoded().as_str());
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
        // A name chosen by the user is never replaced.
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
