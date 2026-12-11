//! Small secrets in text columns: `enc:v1:<data key id>:<base64url(nonce || ciphertext)>`.
//!
//! XChaCha20-Poly1305 with a random 24-byte nonce and AAD = purpose (e.g. `settings:relay` or
//! `totp:<user>`): a secret copied to another row or another setting doesn't decrypt. Anything not starting
//! with `enc:v1:` is read as is (old plaintext values, until the startup migration encrypts them).
//! Neither the plaintext nor the ciphertext is ever logged.

use super::{
    kek,
    keys::{Keyring, Purpose},
};
use crate::db::Db;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};

pub const PREFIX: &str = "enc:v1:";

pub fn is_sealed(s: &str) -> bool {
    s.starts_with(PREFIX)
}

fn aad(purpose: &str) -> Vec<u8> {
    format!("orbita-secret-v1|{purpose}").into_bytes()
}

/// Id of the data key it was encrypted with (`None` if plaintext or malformed).
pub fn key_id(s: &str) -> Option<&str> {
    s.strip_prefix(PREFIX)?.split_once(':').map(|(id, _)| id)
}

pub async fn seal_with(kr: &Keyring, purpose: &str, plain: &str) -> anyhow::Result<String> {
    let (id, k) = kr.active(Purpose::Data).await?;
    Ok(format!("{PREFIX}{id}:{}", URL_SAFE_NO_PAD.encode(kek::seal(&k, plain.as_bytes(), &aad(purpose)))))
}

pub async fn open_with(kr: &Keyring, purpose: &str, stored: &str) -> anyhow::Result<String> {
    let Some(rest) = stored.strip_prefix(PREFIX) else { return Ok(stored.to_string()) };
    let (id, b64) = rest.split_once(':').ok_or_else(|| anyhow::anyhow!("malformed encrypted secret"))?;
    let data = URL_SAFE_NO_PAD.decode(b64).map_err(|_| anyhow::anyhow!("malformed encrypted secret"))?;
    let k = kr.dek(id).await?;
    let plain = kek::open(&k, &data, &aad(purpose))
        .ok_or_else(|| anyhow::anyhow!("could not decrypt a secret ({purpose}): wrong key or tampered data"))?;
    Ok(String::from_utf8(plain.to_vec())?)
}

/// Encrypts with the process key; with no encryption configured (tests, tools) leaves it in plaintext.
pub async fn seal(db: &Db, purpose: &str, plain: &str) -> anyhow::Result<String> {
    match Keyring::global(db) {
        Some(kr) => seal_with(&kr, purpose, plain).await,
        None => Ok(plain.to_string()),
    }
}

/// Decrypts if needed. An encrypted value without a master key in the process is an error (the
/// ciphertext is never returned as if it were the secret).
pub async fn open(db: &Db, purpose: &str, stored: &str) -> anyhow::Result<String> {
    if !is_sealed(stored) {
        return Ok(stored.to_string());
    }
    let kr = Keyring::global(db).ok_or_else(|| anyhow::anyhow!("there are encrypted secrets but the master key is missing"))?;
    open_with(&kr, purpose, stored).await
}

/// Same as [`seal`] for nullable columns.
pub async fn seal_opt(db: &Db, purpose: &str, plain: Option<&str>) -> anyhow::Result<Option<String>> {
    match plain {
        Some(p) => Ok(Some(seal(db, purpose, p).await?)),
        None => Ok(None),
    }
}
