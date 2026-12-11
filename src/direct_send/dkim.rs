//! Firma DKIM propia (RFC 6376, y Ed25519 según RFC 8463) para cada dominio remitente.
//!
//! Por dominio se generan dos claves con el selector `rustmail<aaaamm>`: RSA-2048 (la que entienden
//! todos) y Ed25519 (`rustmail<aaaamm>e`). La RSA firma desde el principio; la Ed25519 empieza a
//! firmar cuando su registro aparece publicado en el DNS (lo detectan las comprobaciones), para no
//! añadir firmas que el destinatario no puede verificar.
//!
//! Las claves privadas se guardan en la BD cifradas en reposo (`crate::crypto::secret`, formato
//! `enc:v1:` si hay clave maestra) y nunca salen por la API. Todo acceso pasa por [`seal`] / [`unseal`].

use crate::{db::Db, util};
use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use mail_auth::{
    common::headers::HeaderWriter,
    common::crypto::{Ed25519Key, RsaKey, Sha256},
    dkim::{DkimSigner, generate::DkimKeyPair},
};
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs1KeyDer};
use serde::Serialize;

/// Cabeceras que se firman (solo se incluyen las presentes).
const SIGNED_HEADERS: [&str; 14] = [
    "From", "Reply-To", "Subject", "Date", "To", "Cc", "Message-ID", "In-Reply-To", "References", "MIME-Version",
    "Content-Type", "Content-Transfer-Encoding", "List-Unsubscribe", "List-Unsubscribe-Post",
];

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct DkimKey {
    pub id: String,
    pub domain: String,
    pub selector: String,
    pub algorithm: String,
    pub public_key: String,
    pub active: bool,
    pub created_at: i64,
}

impl DkimKey {
    /// Nombre del registro TXT: `<selector>._domainkey.<dominio>`.
    pub fn dns_host(&self) -> String {
        format!("{}._domainkey.{}", self.selector, self.domain)
    }

    /// Valor del TXT. Los paneles DNS parten solos los valores de más de 255 caracteres.
    pub fn dns_value(&self) -> String {
        let k = if self.algorithm == "ed25519" { "ed25519" } else { "rsa" };
        format!("v=DKIM1; k={k}; p={}", self.public_key)
    }
}

/// Propósito (AAD) del secreto de la clave privada; lo usa también `crypto::migrate`.
pub fn secret_purpose(domain: &str, selector: &str) -> String {
    format!("dkim:{domain}:{selector}")
}

/// Punto único de almacenamiento de la clave privada: DER en base64, cifrado si hay clave maestra.
async fn seal(db: &Db, domain: &str, selector: &str, der: &[u8]) -> anyhow::Result<String> {
    crate::crypto::secret::seal(db, &secret_purpose(domain, selector), &B64.encode(der)).await
}

async fn unseal(db: &Db, domain: &str, selector: &str, stored: &str) -> anyhow::Result<Vec<u8>> {
    let b64 = crate::crypto::secret::open(db, &secret_purpose(domain, selector), stored).await?;
    Ok(B64.decode(b64.trim())?)
}

/// Clave pública RSA en formato SubjectPublicKeyInfo (el `p=` habitual) a partir de la PKCS#1.
fn rsa_spki(pkcs1: &[u8]) -> Vec<u8> {
    fn der_len(n: usize) -> Vec<u8> {
        if n < 128 {
            vec![n as u8]
        } else if n < 256 {
            vec![0x81, n as u8]
        } else {
            vec![0x82, (n >> 8) as u8, n as u8]
        }
    }
    // AlgorithmIdentifier { rsaEncryption, NULL }
    let alg: [u8; 15] = [0x30, 0x0d, 0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01, 0x05, 0x00];
    let mut bit = vec![0x03];
    bit.extend(der_len(pkcs1.len() + 1));
    bit.push(0);
    bit.extend_from_slice(pkcs1);
    let mut out = vec![0x30];
    out.extend(der_len(alg.len() + bit.len()));
    out.extend_from_slice(&alg);
    out.extend(bit);
    out
}

pub async fn keys_for(db: &Db, domain: &str) -> anyhow::Result<Vec<DkimKey>> {
    Ok(sqlx::query_as("SELECT id, domain, selector, algorithm, public_key, active, created_at FROM dkim_keys WHERE domain = ? ORDER BY created_at DESC, algorithm DESC")
        .bind(domain.to_ascii_lowercase())
        .fetch_all(db)
        .await?)
}

pub async fn list(db: &Db) -> anyhow::Result<Vec<DkimKey>> {
    Ok(sqlx::query_as("SELECT id, domain, selector, algorithm, public_key, active, created_at FROM dkim_keys ORDER BY domain, created_at DESC, algorithm DESC")
        .fetch_all(db)
        .await?)
}

/// Selector libre del mes: `rustmail202612`, y si ya existe `rustmail202612b`, `c`…
async fn free_selector(db: &Db, domain: &str) -> anyhow::Result<String> {
    let base = format!("rustmail{}", chrono::Utc::now().format("%Y%m"));
    for suffix in std::iter::once(String::new()).chain(('b'..='z').map(String::from)) {
        let sel = format!("{base}{suffix}");
        let taken: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM dkim_keys WHERE domain = ? AND (selector = ? OR selector = ?)")
            .bind(domain)
            .bind(&sel)
            .bind(format!("{sel}e"))
            .fetch_one(db)
            .await?;
        if taken == 0 {
            return Ok(sel);
        }
    }
    anyhow::bail!("demasiadas claves DKIM este mes para {domain}")
}

/// Genera un par de claves nuevo (RSA + Ed25519) para el dominio. Las anteriores dejan de firmar
/// cuando la nueva RSA ya está publicada (antes se siguen usando para no romper nada).
pub async fn generate(db: &Db, domain: &str) -> anyhow::Result<Vec<DkimKey>> {
    let domain = domain.trim().trim_end_matches('.').to_ascii_lowercase();
    if !util::valid_domain(&domain) {
        anyhow::bail!("dominio no válido: {domain}");
    }
    let selector = free_selector(db, &domain).await?;
    let first = keys_for(db, &domain).await?.is_empty();
    // Generar RSA-2048 cuesta ~100 ms de CPU: fuera del hilo de tokio.
    let (rsa, ed) = tokio::task::spawn_blocking(|| -> anyhow::Result<(DkimKeyPair, DkimKeyPair)> {
        Ok((
            DkimKeyPair::generate_rsa(2048).map_err(|e| anyhow::anyhow!("RSA: {e}"))?,
            DkimKeyPair::generate_ed25519().map_err(|e| anyhow::anyhow!("Ed25519: {e}"))?,
        ))
    })
    .await??;
    let now = util::now();
    for (alg, sel, pair, active) in [("rsa", selector.clone(), &rsa, first), ("ed25519", format!("{selector}e"), &ed, false)] {
        let public = if alg == "rsa" { B64.encode(rsa_spki(pair.public_key())) } else { B64.encode(pair.public_key()) };
        sqlx::query("INSERT INTO dkim_keys (id, domain, selector, algorithm, private_key, public_key, active, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)")
            .bind(util::new_id("dkim"))
            .bind(&domain)
            .bind(&sel)
            .bind(alg)
            .bind(seal(db, &domain, &sel, pair.private_key()).await?)
            .bind(public)
            .bind(active)
            .bind(now)
            .execute(db)
            .await?;
    }
    keys_for(db, &domain).await
}

/// Claves del dominio, generándolas si aún no tiene.
pub async fn ensure_keys(db: &Db, domain: &str) -> anyhow::Result<Vec<DkimKey>> {
    let k = keys_for(db, domain).await?;
    if !k.is_empty() {
        return Ok(k);
    }
    generate(db, domain).await
}

/// Activa o desactiva la firma con una clave (lo usan las comprobaciones DNS y la administración).
pub async fn set_active(db: &Db, id: &str, active: bool) -> anyhow::Result<()> {
    if active {
        // Una sola RSA y una sola Ed25519 activas por dominio: la nueva sustituye a la vieja.
        sqlx::query(
            "UPDATE dkim_keys SET active = 0 WHERE id != ?1 AND (domain, algorithm) = (SELECT domain, algorithm FROM dkim_keys WHERE id = ?1)",
        )
        .bind(id)
        .execute(db)
        .await?;
    }
    sqlx::query("UPDATE dkim_keys SET active = ? WHERE id = ?").bind(active).bind(id).execute(db).await?;
    Ok(())
}

pub async fn delete(db: &Db, id: &str) -> anyhow::Result<bool> {
    Ok(sqlx::query("DELETE FROM dkim_keys WHERE id = ?").bind(id).execute(db).await?.rows_affected() > 0)
}

/// Dominio de la cabecera From (el que cuenta para DMARC).
pub fn from_domain(raw: &[u8]) -> Option<String> {
    let msg = mail_parser::MessageParser::default().parse_headers(raw)?;
    let addr = msg.from()?.first()?.address()?;
    util::domain_of(&util::normalize_address(addr))
}

/// Firma `raw` con las claves activas del dominio del From. `None` si ese dominio no tiene claves.
pub async fn sign(db: &Db, raw: &[u8]) -> anyhow::Result<Option<Vec<u8>>> {
    let Some(domain) = from_domain(raw) else { return Ok(None) };
    let rows: Vec<(String, String, String)> =
        sqlx::query_as("SELECT selector, algorithm, private_key FROM dkim_keys WHERE domain = ? AND active = 1 ORDER BY algorithm DESC")
            .bind(&domain)
            .fetch_all(db)
            .await?;
    if rows.is_empty() {
        return Ok(None);
    }
    let mut headers = String::new();
    for (selector, alg, private) in rows {
        let der = unseal(db, &domain, &selector, &private).await?;
        let sig = if alg == "ed25519" {
            let key = Ed25519Key::from_pkcs8_maybe_unchecked_der(&der).map_err(|e| anyhow::anyhow!("clave Ed25519 de {domain}: {e}"))?;
            DkimSigner::from_key(key).domain(&domain).selector(&selector).headers(SIGNED_HEADERS).sign(raw)
        } else {
            let key = RsaKey::<Sha256>::from_key_der(PrivateKeyDer::Pkcs1(PrivatePkcs1KeyDer::from(der)))
                .map_err(|e| anyhow::anyhow!("clave RSA de {domain}: {e}"))?;
            DkimSigner::from_key(key).domain(&domain).selector(&selector).headers(SIGNED_HEADERS).sign(raw)
        }
        .map_err(|e| anyhow::anyhow!("firma DKIM de {domain}: {e}"))?;
        headers.push_str(&sig.to_header());
    }
    let mut out = headers.into_bytes();
    out.extend_from_slice(raw);
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn generate_sign_and_rotate() {
        let db = crate::db::connect("sqlite::memory:").await.unwrap();
        let keys = ensure_keys(&db, "Empresa.com").await.unwrap();
        assert_eq!(keys.len(), 2);
        let rsa = keys.iter().find(|k| k.algorithm == "rsa").unwrap();
        assert!(rsa.active, "la RSA firma desde el principio");
        assert!(rsa.selector.starts_with("rustmail") && rsa.selector.len() == 14);
        assert!(rsa.dns_value().starts_with("v=DKIM1; k=rsa; p=MIIBIjAN"), "SPKI estándar");
        assert!(!keys.iter().find(|k| k.algorithm == "ed25519").unwrap().active);
        // Idempotente.
        assert_eq!(ensure_keys(&db, "empresa.com").await.unwrap().len(), 2);
        let raw = b"From: Ana <ana@empresa.com>\r\nTo: b@otro.test\r\nSubject: hola\r\n\r\ncuerpo\r\n";
        let signed = sign(&db, raw).await.unwrap().unwrap();
        let text = String::from_utf8(signed).unwrap();
        assert!(text.starts_with("DKIM-Signature:"));
        assert_eq!(text.matches("DKIM-Signature:").count(), 1);
        assert!(sign(&db, b"From: x@nadie.test\r\n\r\nx").await.unwrap().is_none());
        // Rotación: otro selector del mismo mes.
        let all = generate(&db, "empresa.com").await.unwrap();
        assert_eq!(all.len(), 4);
        assert!(all.iter().any(|k| k.selector.ends_with('b')));
    }
}
