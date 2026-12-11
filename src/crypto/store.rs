//! `EncryptedBlobStore`: wraps any `BlobStore` (disk or S3/R2) and encrypts everything that goes through it.
//!
//! Same contract as the underlying store (keys, ranges, limits, deletion), so mail, Drive,
//! native documents and protected mail use it without noticing. It also reads old plaintext
//! blobs (those the migration hasn't encrypted yet). `Stored::sha256` becomes a keyed HMAC-SHA256
//! of the plaintext: it works the same for deduplication and as an ETag without allowing anyone to check
//! whether someone stores a known file.

use super::{
    keys::{Keyring, Purpose},
    stream::{self, HEADER_LEN, Header, PlainInfo, SEG},
};
use crate::blob::{BlobStore, ByteStream, Stored, TooLarge, collect};
use async_trait::async_trait;
use axum::body::Bytes;
use futures_util::StreamExt;
use std::sync::{Arc, Mutex, atomic::AtomicBool};

pub struct EncryptedBlobStore {
    inner: Arc<dyn BlobStore>,
    kr: Keyring,
}

/// What [`EncryptedBlobStore::upgrade`] did with a blob.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Upgrade {
    /// It was plaintext and is now encrypted. `mac` = HMAC of the content (for `drive_blobs.sha256`).
    Encrypted { mac: String },
    /// It was encrypted with a retired data key: its key was rewrapped with the active one.
    Rewrapped,
    /// It was already up to date.
    Current,
    /// It no longer exists.
    Missing,
}

impl EncryptedBlobStore {
    pub fn new(inner: Arc<dyn BlobStore>, kr: Keyring) -> Self {
        Self { inner, kr }
    }

    pub fn wrap(inner: Arc<dyn BlobStore>, kr: Keyring) -> Arc<dyn BlobStore> {
        Arc::new(Self::new(inner, kr))
    }

    pub fn inner(&self) -> &Arc<dyn BlobStore> {
        &self.inner
    }

    pub fn keyring(&self) -> &Keyring {
        &self.kr
    }

    /// Blob header if encrypted (`None` = plaintext).
    pub async fn header(&self, key: &str) -> anyhow::Result<Option<Header>> {
        let head = match self.inner.open(key, Some((0, HEADER_LEN as u64 - 1))).await {
            Ok(s) => collect(s, HEADER_LEN * 2).await?,
            // Empty S3 objects answer 416 to any range: treated as "plaintext".
            Err(e) if e.to_string().contains("416") => Vec::new(),
            Err(e) => return Err(e),
        };
        if stream::is_encrypted(&head) { Ok(Some(Header::decode(&head)?)) } else { Ok(None) }
    }

    async fn new_blob(&self) -> anyhow::Result<(Header, stream::SegCipher)> {
        let (id, dek) = self.kr.active(Purpose::Data).await?;
        Header::new(&id, &dek)
    }

    async fn cipher_for(&self, h: &Header) -> anyhow::Result<stream::SegCipher> {
        let dek = self.kr.dek(&h.dek_hex()).await?;
        h.cipher(&dek)
    }

    /// Encrypts (or rewraps) in place a blob stored earlier. Idempotent: can be repeated harmlessly
    /// (used by the background migration, which resumes where it left off).
    pub async fn upgrade(&self, key: &str) -> anyhow::Result<Upgrade> {
        let h = match self.header(key).await {
            Ok(h) => h,
            Err(e) if is_not_found(&e) => return Ok(Upgrade::Missing),
            Err(e) => return Err(e),
        };
        match h {
            None => {
                let plain = match self.inner.open(key, None).await {
                    Ok(s) => s,
                    Err(e) if is_not_found(&e) => return Ok(Upgrade::Missing),
                    Err(e) => return Err(e),
                };
                let (header, c) = self.new_blob().await?;
                let (_, mac_key) = self.kr.active(Purpose::Hash).await?;
                let info = Arc::new(Mutex::new(PlainInfo::default()));
                let ct = stream::encrypt_stream(plain, header, c, Some(mac_key), u64::MAX, Arc::default(), info.clone());
                self.inner.replace(key, ct).await?;
                let mac = info.lock().expect("info lock").mac.clone().unwrap_or_default();
                Ok(Upgrade::Encrypted { mac })
            }
            Some(h) => {
                let (active, dek) = self.kr.active(Purpose::Data).await?;
                if h.dek_hex() == active {
                    return Ok(Upgrade::Current);
                }
                let old = self.kr.dek(&h.dek_hex()).await?;
                let nh = h.rewrap(&old, &active, &dek)?;
                // Only the header changes: the body is copied as is.
                let body = self.inner.open(key, Some((HEADER_LEN as u64, u64::MAX - 1))).await?;
                let head = crate::blob::once(Bytes::copy_from_slice(&nh.encode()));
                self.inner.replace(key, Box::pin(head.chain(body))).await?;
                Ok(Upgrade::Rewrapped)
            }
        }
    }
}

fn is_not_found(e: &anyhow::Error) -> bool {
    e.downcast_ref::<std::io::Error>().is_some_and(|io| io.kind() == std::io::ErrorKind::NotFound)
        || e.to_string().contains("404")
        || e.to_string().contains("NoSuchKey")
}

#[async_trait]
impl BlobStore for EncryptedBlobStore {
    async fn put(&self, data: &[u8]) -> anyhow::Result<String> {
        let (h, c) = self.new_blob().await?;
        let ct = stream::encrypt_all(&h, &c, data)?;
        self.inner.put(&ct).await
    }

    async fn get(&self, key: &str) -> anyhow::Result<Vec<u8>> {
        let raw = self.inner.get(key).await?;
        if !stream::is_encrypted(&raw) {
            return Ok(raw);
        }
        let h = Header::decode(&raw)?;
        let c = self.cipher_for(&h).await?;
        stream::decrypt_body(&c, &raw[HEADER_LEN..])
    }

    async fn put_stream(&self, ns: &str, stream: ByteStream, max: u64) -> anyhow::Result<Stored> {
        let (h, c) = self.new_blob().await?;
        let (_, mac_key) = self.kr.active(Purpose::Hash).await?;
        let over = Arc::new(AtomicBool::new(false));
        let info = Arc::new(Mutex::new(PlainInfo::default()));
        let ct = stream::encrypt_stream(stream, h, c, Some(mac_key), max, over.clone(), info.clone());
        match self.inner.put_stream(ns, ct, u64::MAX).await {
            Ok(s) => {
                let i = info.lock().expect("info lock");
                Ok(Stored { key: s.key, size: i.size, sha256: i.mac.clone().unwrap_or_default() })
            }
            Err(_) if over.load(std::sync::atomic::Ordering::SeqCst) => Err(TooLarge { max }.into()),
            Err(e) => Err(e),
        }
    }

    async fn open(&self, key: &str, range: Option<(u64, u64)>) -> anyhow::Result<ByteStream> {
        match range {
            None => {
                // A single request: the beginning is checked to know whether it's encrypted.
                let mut s = self.inner.open(key, None).await?;
                let mut head = Vec::with_capacity(HEADER_LEN);
                while head.len() < HEADER_LEN {
                    match s.next().await {
                        Some(Ok(b)) => head.extend_from_slice(&b),
                        Some(Err(e)) => return Err(e.into()),
                        None => break,
                    }
                }
                if !stream::is_encrypted(&head) {
                    return Ok(Box::pin(crate::blob::once(head).chain(s)));
                }
                let h = Header::decode(&head)?;
                let c = self.cipher_for(&h).await?;
                let rest = head.split_off(HEADER_LEN);
                let body: ByteStream = Box::pin(crate::blob::once(rest).chain(s));
                Ok(stream::decrypt_stream(body, c, 0, 0, u64::MAX, true))
            }
            Some((a, b)) => {
                let Some(h) = self.header(key).await? else {
                    return self.inner.open(key, range).await;
                };
                let c = self.cipher_for(&h).await?;
                if b < a {
                    return Ok(crate::blob::once(Vec::new()));
                }
                let first = a / SEG as u64;
                let last = b / SEG as u64;
                let from = stream::seg_offset(first);
                let to = stream::seg_offset(last + 1) - 1;
                let body = match self.inner.open(key, Some((from, to))).await {
                    Ok(s) => s,
                    // Range beyond the end of the object (S3): nothing to return.
                    Err(e) if e.to_string().contains("416") => return Ok(crate::blob::once(Vec::new())),
                    Err(e) => return Err(e),
                };
                let skip = (a - first * SEG as u64) as usize;
                Ok(stream::decrypt_stream(body, c, first, skip, b - a + 1, false))
            }
        }
    }

    async fn delete(&self, key: &str) -> anyhow::Result<()> {
        self.inner.delete(key).await
    }

    async fn replace(&self, key: &str, stream: ByteStream) -> anyhow::Result<()> {
        let (h, c) = self.new_blob().await?;
        let ct = stream::encrypt_stream(stream, h, c, None, u64::MAX, Arc::default(), Arc::default());
        self.inner.replace(key, ct).await
    }

    fn keyring(&self) -> Option<Keyring> {
        Some(self.kr.clone())
    }
}
