//! Secretos pequeños en columnas de texto: `enc:v1:<id de la clave de datos>:<base64url(nonce || cifrado)>`.
//!
//! XChaCha20-Poly1305 con nonce aleatorio de 24 bytes y AAD = propósito (p. ej. `settings:relay` o
//! `totp:<usuario>`): un secreto copiado a otra fila o a otro ajuste no se descifra. Lo que no empieza
//! por `enc:v1:` se lee tal cual (valores antiguos en claro, hasta que la migración del arranque los cifra).
//! Nunca se registran (logs) ni el texto en claro ni el cifrado.

use super::{kek, keys::{Keyring, Purpose}};
use crate::db::Db;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};

pub const PREFIX: &str = "enc:v1:";

pub fn is_sealed(s: &str) -> bool {
    s.starts_with(PREFIX)
}

fn aad(purpose: &str) -> Vec<u8> {
    format!("orbita-secret-v1|{purpose}").into_bytes()
}

/// Id de la clave de datos con la que se cifró (`None` si está en claro o mal formado).
pub fn key_id(s: &str) -> Option<&str> {
    s.strip_prefix(PREFIX)?.split_once(':').map(|(id, _)| id)
}

pub async fn seal_with(kr: &Keyring, purpose: &str, plain: &str) -> anyhow::Result<String> {
    let (id, k) = kr.active(Purpose::Data).await?;
    Ok(format!("{PREFIX}{id}:{}", URL_SAFE_NO_PAD.encode(kek::seal(&k, plain.as_bytes(), &aad(purpose)))))
}

pub async fn open_with(kr: &Keyring, purpose: &str, stored: &str) -> anyhow::Result<String> {
    let Some(rest) = stored.strip_prefix(PREFIX) else { return Ok(stored.to_string()) };
    let (id, b64) = rest.split_once(':').ok_or_else(|| anyhow::anyhow!("secreto cifrado mal formado"))?;
    let data = URL_SAFE_NO_PAD.decode(b64).map_err(|_| anyhow::anyhow!("secreto cifrado mal formado"))?;
    let k = kr.dek(id).await?;
    let plain = kek::open(&k, &data, &aad(purpose)).ok_or_else(|| anyhow::anyhow!("no se pudo descifrar un secreto ({purpose}): clave equivocada o dato alterado"))?;
    Ok(String::from_utf8(plain.to_vec())?)
}

/// Cifra con la clave del proceso; sin cifrado configurado (pruebas, herramientas) lo deja en claro.
pub async fn seal(db: &Db, purpose: &str, plain: &str) -> anyhow::Result<String> {
    match Keyring::global(db) {
        Some(kr) => seal_with(&kr, purpose, plain).await,
        None => Ok(plain.to_string()),
    }
}

/// Descifra si hace falta. Un valor cifrado sin clave maestra en el proceso es un error (nunca se
/// devuelve el texto cifrado como si fuera el secreto).
pub async fn open(db: &Db, purpose: &str, stored: &str) -> anyhow::Result<String> {
    if !is_sealed(stored) {
        return Ok(stored.to_string());
    }
    let kr = Keyring::global(db).ok_or_else(|| anyhow::anyhow!("hay secretos cifrados pero falta la clave maestra"))?;
    open_with(&kr, purpose, stored).await
}

/// Igual que [`seal`] para columnas que admiten NULL.
pub async fn seal_opt(db: &Db, purpose: &str, plain: Option<&str>) -> anyhow::Result<Option<String>> {
    match plain {
        Some(p) => Ok(Some(seal(db, purpose, p).await?)),
        None => Ok(None),
    }
}
