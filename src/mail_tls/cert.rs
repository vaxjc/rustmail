//! Certificate analysis: names, issuer, expiry and public key fingerprint for DANE.

use rustls::{
    pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
    sign::CertifiedKey,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use x509_parser::{extensions::GeneralName, prelude::*};

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// `RUSTMAIL_TLS_CERT` / `RUSTMAIL_TLS_KEY`.
    Files,
    /// Let's Encrypt (or another ACME CA) managed by RustMail.
    Acme,
}

#[derive(Debug, Clone, Serialize)]
pub struct CertInfo {
    pub source: Source,
    /// Subject CN (or the first name if there's no CN).
    pub subject: String,
    /// DNS names it covers (SAN).
    pub names: Vec<String>,
    /// Issuer organization and CN, e.g. "Let's Encrypt (R11)".
    pub issuer: String,
    pub not_before: i64,
    pub not_after: i64,
    /// SHA-256 of the public key (SubjectPublicKeyInfo) in hex: the TLSA 3 1 1 data.
    pub spki_sha256: String,
    pub self_signed: bool,
    /// Issued by a test environment (Let's Encrypt staging, Pebble…): senders don't accept it.
    pub staging: bool,
}

impl CertInfo {
    /// Does it cover this name? Allows a one-level wildcard (`*.empresa.com`).
    pub fn covers(&self, host: &str) -> bool {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        self.names.iter().any(|n| {
            let n = n.trim_end_matches('.').to_ascii_lowercase();
            match n.strip_prefix("*.") {
                Some(base) => host.split_once('.').is_some_and(|(label, rest)| !label.is_empty() && rest == base),
                None => n == host,
            }
        })
    }

    pub fn valid_at(&self, now: i64) -> bool {
        self.not_before <= now && now < self.not_after
    }

    /// Valid for a sender with MTA-STS in `enforce` to accept it: current, for this name
    /// and from a public CA (neither self-signed nor test). Returns the reason if not.
    pub fn publicly_trusted_for(&self, host: &str, now: i64) -> Result<(), String> {
        if !self.covers(host) {
            return Err(format!("the certificate doesn't cover {host} (covers: {})", self.names.join(", ")));
        }
        if !self.valid_at(now) {
            return Err("the certificate is expired or not yet valid".into());
        }
        if self.self_signed {
            return Err("the certificate is self-signed".into());
        }
        if self.staging {
            return Err("the certificate is from a test environment (staging)".into());
        }
        Ok(())
    }

    /// TLSA record "3 1 1" (DANE-EE, public key, SHA-256) for the MX.
    pub fn tlsa(&self) -> String {
        tlsa_311(&self.spki_sha256)
    }
}

pub fn tlsa_311(spki_sha256_hex: &str) -> String {
    format!("3 1 1 {spki_sha256_hex}")
}

/// Hex SHA-256 of a DER SubjectPublicKeyInfo.
pub fn spki_hash(spki_der: &[u8]) -> String {
    hex::encode(Sha256::digest(spki_der))
}

/// Parses the first certificate in the chain.
pub fn inspect(der: &[u8], source: Source) -> anyhow::Result<CertInfo> {
    let (_, cert) = parse_x509_certificate(der).map_err(|e| anyhow::anyhow!("unreadable certificate: {e}"))?;
    let cn = |n: &X509Name<'_>| n.iter_common_name().next().and_then(|c| c.as_str().ok()).map(str::to_string);
    let mut names: Vec<String> = Vec::new();
    if let Ok(Some(san)) = cert.subject_alternative_name() {
        for n in &san.value.general_names {
            if let GeneralName::DNSName(d) = n {
                names.push(d.to_ascii_lowercase());
            }
        }
    }
    let subject_cn = cn(cert.subject());
    if names.is_empty() {
        if let Some(c) = &subject_cn {
            names.push(c.to_ascii_lowercase());
        }
    }
    let issuer_cn = cn(cert.issuer()).unwrap_or_default();
    let issuer_org = cert.issuer().iter_organization().next().and_then(|o| o.as_str().ok()).map(str::to_string);
    let issuer = match issuer_org {
        Some(o) if !issuer_cn.is_empty() && o != issuer_cn => format!("{o} ({issuer_cn})"),
        Some(o) => o,
        None => issuer_cn.clone(),
    };
    let self_signed = cert.subject().as_raw() == cert.issuer().as_raw();
    let lower = issuer.to_ascii_lowercase();
    let staging = lower.contains("staging") || lower.contains("pebble") || lower.contains("fake le") || lower.contains("(stg-");
    Ok(CertInfo {
        source,
        subject: subject_cn.or_else(|| names.first().cloned()).unwrap_or_default(),
        names,
        issuer,
        not_before: cert.validity().not_before.timestamp(),
        not_after: cert.validity().not_after.timestamp(),
        spki_sha256: spki_hash(cert.public_key().raw),
        self_signed,
        staging,
    })
}

/// Reads PEM chain + key and checks that the key matches the certificate.
pub fn load_pem(chain_pem: &[u8], key_pem: &[u8], source: Source) -> anyhow::Result<(CertifiedKey, CertInfo)> {
    let chain: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(chain_pem)
        .collect::<Result<_, _>>()
        .map_err(|e| anyhow::anyhow!("the certificate is not valid PEM: {e:?}"))?;
    if chain.is_empty() {
        anyhow::bail!("the certificate file doesn't contain any certificate");
    }
    let key = PrivateKeyDer::from_pem_slice(key_pem).map_err(|e| anyhow::anyhow!("the private key is not valid PEM: {e:?}"))?;
    let info = inspect(&chain[0], source)?;
    let ck = CertifiedKey::from_der(chain, key, &super::provider())
        .map_err(|e| anyhow::anyhow!("the private key doesn't match the certificate or isn't supported: {e}"))?;
    Ok((ck, info))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rcgen::PublicKeyData;

    #[test]
    fn self_signed_info_and_tlsa() {
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap();
        let params = rcgen::CertificateParams::new(vec!["mx.empresa.test".to_string()]).unwrap();
        let cert = params.self_signed(&key).unwrap();
        let (_, info) = load_pem(cert.pem().as_bytes(), key.serialize_pem().as_bytes(), Source::Files).unwrap();
        assert!(info.covers("MX.empresa.test."));
        assert!(!info.covers("otro.empresa.test"));
        assert!(info.self_signed);
        assert!(info.publicly_trusted_for("mx.empresa.test", crate::util::now()).unwrap_err().contains("self-signed"));
        // The public key fingerprint is the same as computed from the key: TLSA stays stable when renewing with the same key.
        assert_eq!(info.spki_sha256, spki_hash(&key.subject_public_key_info()));
        assert!(info.tlsa().starts_with("3 1 1 "));
        assert_eq!(info.tlsa().len(), 6 + 64);
        // Key that doesn't match.
        let other = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap();
        assert!(load_pem(cert.pem().as_bytes(), other.serialize_pem().as_bytes(), Source::Files).is_err());
    }

    #[test]
    fn wildcard_cover() {
        let info = CertInfo {
            source: Source::Acme,
            subject: "*.empresa.test".into(),
            names: vec!["*.empresa.test".into()],
            issuer: "Let's Encrypt (R11)".into(),
            not_before: 0,
            not_after: i64::MAX,
            spki_sha256: String::new(),
            self_signed: false,
            staging: false,
        };
        assert!(info.covers("mx.empresa.test"));
        assert!(!info.covers("a.b.empresa.test"));
        assert!(!info.covers("empresa.test"));
        assert!(info.publicly_trusted_for("mx.empresa.test", 10).is_ok());
    }
}
