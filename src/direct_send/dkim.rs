//! Our own DKIM signing (RFC 6376, and Ed25519 per RFC 8463) for each sending domain.
//!
//! Two keys are generated per domain with the selector `rustmail<yyyymm>`: RSA-2048 (understood
//! by everyone) and Ed25519 (`rustmail<yyyymm>e`). RSA signs from the start; Ed25519 starts
//! signing once its record shows up published in DNS (detected by the checks), so as not to
//! add signatures the recipient can't verify.
//!
//! Private keys are stored in the DB encrypted at rest (`crate::crypto::secret`, `enc:v1:`
//! format if there's a master key) and never leave through the API. All access goes through [`seal`] / [`unseal`].

use crate::{db::Db, util};
use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use mail_auth::{
    common::crypto::{Ed25519Key, RsaKey, Sha256},
    common::headers::HeaderWriter,
    dkim::{DkimSigner, generate::DkimKeyPair},
};
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs1KeyDer};
use serde::Serialize;

/// Headers that get signed (only those present are included).
const SIGNED_HEADERS: [&str; 14] = [
    "From",
    "Reply-To",
    "Subject",
    "Date",
    "To",
    "Cc",
    "Message-ID",
    "In-Reply-To",
    "References",
    "MIME-Version",
    "Content-Type",
    "Content-Transfer-Encoding",
    "List-Unsubscribe",
    "List-Unsubscribe-Post",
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
    /// TXT record name: `<selector>._domainkey.<domain>`.
    pub fn dns_host(&self) -> String {
        format!("{}._domainkey.{}", self.selector, self.domain)
    }

    /// TXT value. DNS panels split values longer than 255 characters on their own.
    pub fn dns_value(&self) -> String {
        let k = if self.algorithm == "ed25519" { "ed25519" } else { "rsa" };
        format!("v=DKIM1; k={k}; p={}", self.public_key)
    }
}

/// Purpose (AAD) of the private key secret; also used by `crypto::migrate`.
pub fn secret_purpose(domain: &str, selector: &str) -> String {
    format!("dkim:{domain}:{selector}")
}

/// Single storage point for the private key: base64 DER, encrypted if there's a master key.
async fn seal(db: &Db, domain: &str, selector: &str, der: &[u8]) -> anyhow::Result<String> {
    crate::crypto::secret::seal(db, &secret_purpose(domain, selector), &B64.encode(der)).await
}

async fn unseal(db: &Db, domain: &str, selector: &str, stored: &str) -> anyhow::Result<Vec<u8>> {
    let b64 = crate::crypto::secret::open(db, &secret_purpose(domain, selector), stored).await?;
    Ok(B64.decode(b64.trim())?)
}

/// RSA public key in SubjectPublicKeyInfo format (the usual `p=`) from the PKCS#1 one.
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
    Ok(sqlx::query_as("SELECT id, domain, selector, algorithm, public_key, active, created_at FROM dkim_keys WHERE domain = $1 ORDER BY created_at DESC, algorithm DESC")
        .bind(domain.to_ascii_lowercase())
        .fetch_all(db)
        .await?)
}

pub async fn list(db: &Db) -> anyhow::Result<Vec<DkimKey>> {
    Ok(sqlx::query_as("SELECT id, domain, selector, algorithm, public_key, active, created_at FROM dkim_keys ORDER BY domain, created_at DESC, algorithm DESC")
        .fetch_all(db)
        .await?)
}

/// Free selector for the month: `rustmail202612`, and if that exists `rustmail202612b`, `c`…
async fn free_selector(db: &Db, domain: &str) -> anyhow::Result<String> {
    let base = format!("rustmail{}", chrono::Utc::now().format("%Y%m"));
    for suffix in std::iter::once(String::new()).chain(('b'..='z').map(String::from)) {
        let sel = format!("{base}{suffix}");
        let taken: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM dkim_keys WHERE domain = $1 AND (selector = $2 OR selector = $3)")
            .bind(domain)
            .bind(&sel)
            .bind(format!("{sel}e"))
            .fetch_one(db)
            .await?;
        if taken == 0 {
            return Ok(sel);
        }
    }
    anyhow::bail!("too many DKIM keys this month for {domain}")
}

/// Generates a new key pair (RSA + Ed25519) for the domain. The previous ones stop signing
/// once the new RSA is published (until then they keep being used so nothing breaks).
pub async fn generate(db: &Db, domain: &str) -> anyhow::Result<Vec<DkimKey>> {
    let domain = domain.trim().trim_end_matches('.').to_ascii_lowercase();
    if !util::valid_domain(&domain) {
        anyhow::bail!("invalid domain: {domain}");
    }
    let selector = free_selector(db, &domain).await?;
    let first = keys_for(db, &domain).await?.is_empty();
    // Generating RSA-2048 costs ~100 ms of CPU: off the tokio thread.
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
        sqlx::query("INSERT INTO dkim_keys (id, domain, selector, algorithm, private_key, public_key, active, created_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)")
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

/// The domain's keys, generating them if it doesn't have any yet.
pub async fn ensure_keys(db: &Db, domain: &str) -> anyhow::Result<Vec<DkimKey>> {
    let k = keys_for(db, domain).await?;
    if !k.is_empty() {
        return Ok(k);
    }
    generate(db, domain).await
}

/// Enables or disables signing with a key (used by the DNS checks and the admin console).
pub async fn set_active(db: &Db, id: &str, active: bool) -> anyhow::Result<()> {
    if active {
        // Only one active RSA and one active Ed25519 per domain: the new one replaces the old one.
        sqlx::query(
            "UPDATE dkim_keys SET active = FALSE WHERE id != $1 AND (domain, algorithm) = (SELECT domain, algorithm FROM dkim_keys WHERE id = $1)",
        )
        .bind(id)
        .execute(db)
        .await?;
    }
    sqlx::query("UPDATE dkim_keys SET active = $1 WHERE id = $2").bind(active).bind(id).execute(db).await?;
    Ok(())
}

pub async fn delete(db: &Db, id: &str) -> anyhow::Result<bool> {
    Ok(sqlx::query("DELETE FROM dkim_keys WHERE id = $1").bind(id).execute(db).await?.rows_affected() > 0)
}

/// Domain of the From header (the one that counts for DMARC).
pub fn from_domain(raw: &[u8]) -> Option<String> {
    let msg = mail_parser::MessageParser::default().parse_headers(raw)?;
    let addr = msg.from()?.first()?.address()?;
    util::domain_of(&util::normalize_address(addr))
}

/// Signs `raw` with the active keys of the From domain. `None` if that domain has no keys.
pub async fn sign(db: &Db, raw: &[u8]) -> anyhow::Result<Option<Vec<u8>>> {
    let Some(domain) = from_domain(raw) else { return Ok(None) };
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT selector, algorithm, private_key FROM dkim_keys WHERE domain = $1 AND active = TRUE ORDER BY algorithm DESC",
    )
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
            let key = Ed25519Key::from_pkcs8_maybe_unchecked_der(&der).map_err(|e| anyhow::anyhow!("Ed25519 key for {domain}: {e}"))?;
            DkimSigner::from_key(key).domain(&domain).selector(&selector).headers(SIGNED_HEADERS).sign(raw)
        } else {
            let key = RsaKey::<Sha256>::from_key_der(PrivateKeyDer::Pkcs1(PrivatePkcs1KeyDer::from(der)))
                .map_err(|e| anyhow::anyhow!("RSA key for {domain}: {e}"))?;
            DkimSigner::from_key(key).domain(&domain).selector(&selector).headers(SIGNED_HEADERS).sign(raw)
        }
        .map_err(|e| anyhow::anyhow!("DKIM signature for {domain}: {e}"))?;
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
        let tdb = crate::db::testing::new().await;
        let db = tdb.pool.clone();
        let keys = ensure_keys(&db, "Empresa.com").await.unwrap();
        assert_eq!(keys.len(), 2);
        let rsa = keys.iter().find(|k| k.algorithm == "rsa").unwrap();
        assert!(rsa.active, "RSA signs from the start");
        assert!(rsa.selector.starts_with("rustmail") && rsa.selector.len() == 14);
        assert!(rsa.dns_value().starts_with("v=DKIM1; k=rsa; p=MIIBIjAN"), "standard SPKI");
        assert!(!keys.iter().find(|k| k.algorithm == "ed25519").unwrap().active);
        // Idempotent.
        assert_eq!(ensure_keys(&db, "empresa.com").await.unwrap().len(), 2);
        let raw = b"From: Ana <ana@empresa.com>\r\nTo: b@otro.test\r\nSubject: hola\r\n\r\ncuerpo\r\n";
        let signed = sign(&db, raw).await.unwrap().unwrap();
        let text = String::from_utf8(signed).unwrap();
        assert!(text.starts_with("DKIM-Signature:"));
        assert_eq!(text.matches("DKIM-Signature:").count(), 1);
        assert!(sign(&db, b"From: x@nadie.test\r\n\r\nx").await.unwrap().is_none());
        // Rotation: another selector in the same month.
        let all = generate(&db, "empresa.com").await.unwrap();
        assert_eq!(all.len(), 4);
        assert!(all.iter().any(|k| k.selector.ends_with('b')));
    }
}
