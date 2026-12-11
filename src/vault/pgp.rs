//! OpenPGP en el servidor (rPGP): solo lo imprescindible.
//!
//! - Validar la clave pública que sube el navegador (firmas de enlace, dirección, subclave de cifrado).
//! - Cifrar con esa clave pública el correo que llega a la Bóveda. El servidor nunca tiene la privada.
//!
//! Formato: mensaje OpenPGP binario, SEIPD v1 con AES-256 (lo leen GnuPG 2.2+, OpenPGP.js y cualquier
//! implementación de RFC 4880/9580).

use pgp::{
    composed::{Deserializable, MessageBuilder, SignedPublicKey, SignedPublicSubKey},
    crypto::sym::SymmetricKeyAlgorithm,
    packet::Signature,
    ser::Serialize,
    types::KeyDetails,
};

/// Límite de una clave pública subida (las de curvas elípticas ocupan < 2 KB; RSA 4096 con firmas, < 64 KB).
pub const MAX_KEY_BYTES: usize = 256 * 1024;

/// Clave pública ya validada.
#[derive(Debug, Clone)]
pub struct ParsedKey {
    /// Hexadecimal en mayúsculas.
    pub fingerprint: String,
    pub armored: String,
    pub binary: Vec<u8>,
    pub created_at: i64,
    pub expires_at: Option<i64>,
    /// Direcciones de los identificadores de usuario, en minúsculas.
    pub emails: Vec<String>,
}

impl ParsedKey {
    pub fn has_email(&self, email: &str) -> bool {
        let e = email.trim().to_lowercase();
        self.emails.iter().any(|x| *x == e)
    }
}

/// `Ana <ana@x.com>` → `ana@x.com`; una dirección sola también vale.
fn email_of(uid: &str) -> Option<String> {
    let s = match (uid.rfind('<'), uid.rfind('>')) {
        (Some(a), Some(b)) if b > a => &uid[a + 1..b],
        _ => uid,
    };
    let s = s.trim().to_lowercase();
    (s.contains('@') && !s.contains(char::is_whitespace)).then_some(s)
}

/// Caducidad declarada en la autofirma más reciente (segundos Unix), si la hay.
fn expiry_from(created: i64, sigs: &[Signature]) -> Option<i64> {
    let latest = sigs.iter().max_by_key(|s| s.created().map(|t| t.as_secs()).unwrap_or(0))?;
    latest.key_expiration_time().and_then(|d| d.as_secs()).map(|d| created + i64::from(d))
}

fn subkey_usable(sk: &SignedPublicSubKey, now: i64) -> bool {
    if !sk.algorithm().can_encrypt() {
        return false;
    }
    let created = i64::from(sk.created_at().as_secs());
    let Some(sig) = sk.signatures.iter().max_by_key(|s| s.created().map(|t| t.as_secs()).unwrap_or(0)) else { return false };
    if expiry_from(created, std::slice::from_ref(sig)).is_some_and(|e| e <= now) {
        return false;
    }
    let flags = sig.key_flags();
    // Sin marcas explícitas se acepta (claves antiguas); con marcas, debe permitir cifrar.
    let any_flag = flags.encrypt_comms() || flags.encrypt_storage() || flags.sign() || flags.certify();
    !any_flag || flags.encrypt_comms() || flags.encrypt_storage()
}

fn read_key(input: &[u8]) -> Result<SignedPublicKey, String> {
    if input.len() > MAX_KEY_BYTES {
        return Err("La clave pública es demasiado grande".into());
    }
    let (key, _) = SignedPublicKey::from_reader_single(input).map_err(|_| "No es una clave pública OpenPGP válida".to_string())?;
    key.verify_bindings().map_err(|_| "Las firmas de la clave no son válidas".to_string())?;
    Ok(key)
}

/// Valida una clave pública (armadura o binario): firmas correctas, al menos una subclave de cifrado
/// vigente y sin caducar. Devuelve huella, binario, armadura normalizada, fechas y direcciones.
pub fn parse_public_key(input: &[u8]) -> Result<ParsedKey, String> {
    let key = read_key(input)?;
    let now = crate::util::now();
    let created = i64::from(key.primary_key.created_at().as_secs());
    let mut emails = Vec::new();
    let mut self_sigs: Vec<Signature> = key.details.direct_signatures.clone();
    for u in &key.details.users {
        if let Some(e) = std::str::from_utf8(u.id.id()).ok().and_then(email_of) {
            if !emails.contains(&e) {
                emails.push(e);
            }
        }
        self_sigs.extend(u.signatures.iter().cloned());
    }
    if !key.details.revocation_signatures.is_empty() {
        return Err("La clave está revocada".into());
    }
    let expires_at = expiry_from(created, &self_sigs);
    if expires_at.is_some_and(|e| e <= now) {
        return Err("La clave ha caducado".into());
    }
    if !key.public_subkeys.iter().any(|k| subkey_usable(k, now)) {
        return Err("La clave no tiene ninguna subclave de cifrado vigente".into());
    }
    let binary = key.to_bytes().map_err(|e| format!("No se pudo serializar la clave: {e}"))?;
    let armored = key.to_armored_string(Default::default()).map_err(|e| format!("No se pudo serializar la clave: {e}"))?;
    Ok(ParsedKey { fingerprint: format!("{:X}", key.fingerprint()), armored, binary, created_at: created, expires_at, emails })
}

/// Cifra `data` para la clave pública (armadura o binario) con todas sus subclaves de cifrado vigentes.
pub fn encrypt_to(public_key: &[u8], data: &[u8]) -> anyhow::Result<Vec<u8>> {
    let key = read_key(public_key).map_err(anyhow::Error::msg)?;
    let now = crate::util::now();
    let subs: Vec<&SignedPublicSubKey> = key.public_subkeys.iter().filter(|k| subkey_usable(k, now)).collect();
    anyhow::ensure!(!subs.is_empty(), "la clave no tiene subclaves de cifrado vigentes");
    let mut b = MessageBuilder::from_bytes("", data.to_vec()).seipd_v1(rand08::rngs::OsRng, SymmetricKeyAlgorithm::AES256);
    for sk in subs {
        b.encrypt_to_key(rand08::rngs::OsRng, sk).map_err(|e| anyhow::anyhow!("no se pudo cifrar: {e}"))?;
    }
    b.to_vec(rand08::rngs::OsRng).map_err(|e| anyhow::anyhow!("no se pudo cifrar: {e}"))
}

/// ¿Empieza como un mensaje OpenPGP cifrado con clave pública (paquete PKESK, etiqueta 1)?
/// Comprobación barata de que lo que sube el navegador no es MIME en claro por error.
pub fn looks_encrypted(data: &[u8]) -> bool {
    match data.first() {
        // Formato nuevo: 0b11TTTTTT con etiqueta 1.
        Some(0xC1) => true,
        // Formato antiguo: 0b10TTTTLL con etiqueta 1.
        Some(b) => (b & 0xC0) == 0x80 && ((b >> 2) & 0x0F) == 1,
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uid_emails() {
        assert_eq!(email_of("Ana Ruiz <Ana@Ejemplo.com>").as_deref(), Some("ana@ejemplo.com"));
        assert_eq!(email_of("ana@ejemplo.com").as_deref(), Some("ana@ejemplo.com"));
        assert_eq!(email_of("Ana Ruiz"), None);
    }

    #[test]
    fn packet_sniffing() {
        assert!(looks_encrypted(&[0xC1, 0x5E]));
        assert!(looks_encrypted(&[0x84, 0x5E]));
        assert!(looks_encrypted(&[0x85, 0x01, 0x0C]));
        assert!(!looks_encrypted(b"From: a@b.c\r\n"));
        assert!(!looks_encrypted(&[0xC6]));
        assert!(!looks_encrypted(&[]));
    }
}
