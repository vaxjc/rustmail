//! Server-side OpenPGP (rPGP): only the bare minimum.
//!
//! - Validate the public key the browser uploads (binding signatures, address, encryption subkey).
//! - Encrypt the mail arriving in the Vault with that public key. The server never has the private key.
//!
//! Format: binary OpenPGP message, SEIPD v1 with AES-256 (readable by GnuPG 2.2+, OpenPGP.js and any
//! RFC 4880/9580 implementation).

use pgp::{
    composed::{Deserializable, MessageBuilder, SignedPublicKey, SignedPublicSubKey},
    crypto::sym::SymmetricKeyAlgorithm,
    packet::Signature,
    ser::Serialize,
    types::KeyDetails,
};

/// Limit for an uploaded public key (elliptic curve ones take < 2 KB; RSA 4096 with signatures, < 64 KB).
pub const MAX_KEY_BYTES: usize = 256 * 1024;

/// Already validated public key.
#[derive(Debug, Clone)]
pub struct ParsedKey {
    /// Uppercase hexadecimal.
    pub fingerprint: String,
    pub armored: String,
    pub binary: Vec<u8>,
    pub created_at: i64,
    pub expires_at: Option<i64>,
    /// Addresses from the user IDs, lowercased.
    pub emails: Vec<String>,
}

impl ParsedKey {
    pub fn has_email(&self, email: &str) -> bool {
        let e = email.trim().to_lowercase();
        self.emails.iter().any(|x| *x == e)
    }
}

/// `Ana <ana@x.com>` → `ana@x.com`; a bare address works too.
fn email_of(uid: &str) -> Option<String> {
    let s = match (uid.rfind('<'), uid.rfind('>')) {
        (Some(a), Some(b)) if b > a => &uid[a + 1..b],
        _ => uid,
    };
    let s = s.trim().to_lowercase();
    (s.contains('@') && !s.contains(char::is_whitespace)).then_some(s)
}

/// Expiry declared in the most recent self-signature (Unix seconds), if any.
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
    // Without explicit flags it's accepted (old keys); with flags, it must allow encryption.
    let any_flag = flags.encrypt_comms() || flags.encrypt_storage() || flags.sign() || flags.certify();
    !any_flag || flags.encrypt_comms() || flags.encrypt_storage()
}

fn read_key(input: &[u8]) -> Result<SignedPublicKey, String> {
    if input.len() > MAX_KEY_BYTES {
        return Err("The public key is too large".into());
    }
    let (key, _) = SignedPublicKey::from_reader_single(input).map_err(|_| "Not a valid OpenPGP public key".to_string())?;
    key.verify_bindings().map_err(|_| "The key's signatures aren't valid".to_string())?;
    Ok(key)
}

/// Validates a public key (armored or binary): correct signatures, at least one current, unexpired
/// encryption subkey. Returns fingerprint, binary, normalized armor, dates and addresses.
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
        return Err("The key is revoked".into());
    }
    let expires_at = expiry_from(created, &self_sigs);
    if expires_at.is_some_and(|e| e <= now) {
        return Err("The key has expired".into());
    }
    if !key.public_subkeys.iter().any(|k| subkey_usable(k, now)) {
        return Err("The key has no current encryption subkey".into());
    }
    let binary = key.to_bytes().map_err(|e| format!("Couldn't serialize the key: {e}"))?;
    let armored = key.to_armored_string(Default::default()).map_err(|e| format!("Couldn't serialize the key: {e}"))?;
    Ok(ParsedKey { fingerprint: format!("{:X}", key.fingerprint()), armored, binary, created_at: created, expires_at, emails })
}

/// Encrypts `data` for the public key (armored or binary) with all its current encryption subkeys.
pub fn encrypt_to(public_key: &[u8], data: &[u8]) -> anyhow::Result<Vec<u8>> {
    let key = read_key(public_key).map_err(anyhow::Error::msg)?;
    let now = crate::util::now();
    let subs: Vec<&SignedPublicSubKey> = key.public_subkeys.iter().filter(|k| subkey_usable(k, now)).collect();
    anyhow::ensure!(!subs.is_empty(), "the key has no current encryption subkeys");
    let mut b = MessageBuilder::from_bytes("", data.to_vec()).seipd_v1(rand08::rngs::OsRng, SymmetricKeyAlgorithm::AES256);
    for sk in subs {
        b.encrypt_to_key(rand08::rngs::OsRng, sk).map_err(|e| anyhow::anyhow!("couldn't encrypt: {e}"))?;
    }
    b.to_vec(rand08::rngs::OsRng).map_err(|e| anyhow::anyhow!("couldn't encrypt: {e}"))
}

/// Does it start like a public-key-encrypted OpenPGP message (PKESK packet, tag 1)?
/// Cheap check that what the browser uploads isn't plaintext MIME by mistake.
pub fn looks_encrypted(data: &[u8]) -> bool {
    match data.first() {
        // New format: 0b11TTTTTT with tag 1.
        Some(0xC1) => true,
        // Old format: 0b10TTTTLL with tag 1.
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
