//! Análisis de certificados: nombres, emisor, caducidad y huella de la clave pública para DANE.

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
    /// Let's Encrypt (u otra CA ACME) gestionado por RustMail.
    Acme,
}

#[derive(Debug, Clone, Serialize)]
pub struct CertInfo {
    pub source: Source,
    /// CN del sujeto (o el primer nombre si no tiene CN).
    pub subject: String,
    /// Nombres DNS que cubre (SAN).
    pub names: Vec<String>,
    /// Organización y CN del emisor, p. ej. «Let's Encrypt (R11)».
    pub issuer: String,
    pub not_before: i64,
    pub not_after: i64,
    /// SHA-256 de la clave pública (SubjectPublicKeyInfo) en hex: el dato de TLSA 3 1 1.
    pub spki_sha256: String,
    pub self_signed: bool,
    /// Emitido por un entorno de pruebas (Let's Encrypt staging, Pebble…): no lo aceptan los remitentes.
    pub staging: bool,
}

impl CertInfo {
    /// ¿Cubre este nombre? Admite comodín de un nivel (`*.empresa.com`).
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

    /// Válido para que un remitente con MTA-STS en `enforce` lo acepte: vigente, para este nombre
    /// y de una CA pública (ni autofirmado ni de pruebas). Devuelve el motivo si no lo es.
    pub fn publicly_trusted_for(&self, host: &str, now: i64) -> Result<(), String> {
        if !self.covers(host) {
            return Err(format!("el certificado no cubre {host} (cubre: {})", self.names.join(", ")));
        }
        if !self.valid_at(now) {
            return Err("el certificado está caducado o aún no es válido".into());
        }
        if self.self_signed {
            return Err("el certificado es autofirmado".into());
        }
        if self.staging {
            return Err("el certificado es de un entorno de pruebas (staging)".into());
        }
        Ok(())
    }

    /// Registro TLSA «3 1 1» (DANE-EE, clave pública, SHA-256) para el MX.
    pub fn tlsa(&self) -> String {
        tlsa_311(&self.spki_sha256)
    }
}

pub fn tlsa_311(spki_sha256_hex: &str) -> String {
    format!("3 1 1 {spki_sha256_hex}")
}

/// SHA-256 en hex de una SubjectPublicKeyInfo en DER.
pub fn spki_hash(spki_der: &[u8]) -> String {
    hex::encode(Sha256::digest(spki_der))
}

/// Analiza el primer certificado de la cadena.
pub fn inspect(der: &[u8], source: Source) -> anyhow::Result<CertInfo> {
    let (_, cert) = parse_x509_certificate(der).map_err(|e| anyhow::anyhow!("certificado ilegible: {e}"))?;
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

/// Lee cadena + clave PEM y comprueba que la clave corresponde al certificado.
pub fn load_pem(chain_pem: &[u8], key_pem: &[u8], source: Source) -> anyhow::Result<(CertifiedKey, CertInfo)> {
    let chain: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(chain_pem)
        .collect::<Result<_, _>>()
        .map_err(|e| anyhow::anyhow!("el certificado no es PEM válido: {e:?}"))?;
    if chain.is_empty() {
        anyhow::bail!("el archivo de certificado no contiene ningún certificado");
    }
    let key = PrivateKeyDer::from_pem_slice(key_pem).map_err(|e| anyhow::anyhow!("la clave privada no es PEM válida: {e:?}"))?;
    let info = inspect(&chain[0], source)?;
    let ck = CertifiedKey::from_der(chain, key, &super::provider())
        .map_err(|e| anyhow::anyhow!("la clave privada no corresponde al certificado o no es compatible: {e}"))?;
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
        assert!(info.publicly_trusted_for("mx.empresa.test", crate::util::now()).unwrap_err().contains("autofirmado"));
        // La huella de la clave pública es la misma calculada desde la clave: TLSA estable al renovar con la misma clave.
        assert_eq!(info.spki_sha256, spki_hash(&key.subject_public_key_info()));
        assert!(info.tlsa().starts_with("3 1 1 "));
        assert_eq!(info.tlsa().len(), 6 + 64);
        // Clave que no corresponde.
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
