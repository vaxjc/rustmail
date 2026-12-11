//! Content store: raw mail MIME, uploaded attachments and Drive files.
//! `BlobStore` port with two adapters: local disk (`FsBlobStore`) and S3-compatible object
//! storage (`s3::S3BlobStore`: AWS S3, Cloudflare R2, MinIO).
//!
//! Content is always addressed by a key the store itself generates (never by a user's file
//! name), so there's no way to escape the root.

pub mod s3;

use async_trait::async_trait;
use axum::body::Bytes;
use futures_util::{Stream, StreamExt};
use sha2::{Digest, Sha256};
use std::{io::SeekFrom, path::PathBuf, pin::Pin};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

/// Byte stream (uploads and downloads without loading the whole file in memory).
pub type ByteStream = Pin<Box<dyn Stream<Item = std::io::Result<Bytes>> + Send + 'static>>;

/// Result of storing a stream.
#[derive(Debug, Clone)]
pub struct Stored {
    pub key: String,
    pub size: u64,
    /// Hex SHA-256 (for deduplication and as ETag).
    pub sha256: String,
}

/// The stream exceeded the allowed maximum (quota or upload limit). Nothing is left stored.
#[derive(Debug, thiserror::Error)]
#[error("content exceeds the allowed maximum ({max} bytes)")]
pub struct TooLarge {
    pub max: u64,
}

/// Read size for downloads.
const READ_CHUNK: usize = 64 * 1024;
/// Suffix of [`BlobStore::replace`] temp files on disk (they aren't blobs: ignored when walking).
pub const REPLACE_SUFFIX: &str = "reescribiendo";

#[async_trait]
pub trait BlobStore: Send + Sync + 'static {
    /// Stores the bytes and returns the key. Must be durable on return (fsync).
    async fn put(&self, data: &[u8]) -> anyhow::Result<String>;
    async fn get(&self, key: &str) -> anyhow::Result<Vec<u8>>;

    /// Stores a stream with a new key under `ns` (e.g. `drive`). If it exceeds `max` bytes it fails with
    /// [`TooLarge`] leaving nothing behind. By default it buffers in memory; the real adapters do it in chunks.
    async fn put_stream(&self, ns: &str, mut stream: ByteStream, max: u64) -> anyhow::Result<Stored> {
        let _ = ns;
        let mut buf = Vec::new();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            if (buf.len() + chunk.len()) as u64 > max {
                return Err(TooLarge { max }.into());
            }
            buf.extend_from_slice(&chunk);
        }
        let sha256 = hex::encode(Sha256::digest(&buf));
        let size = buf.len() as u64;
        Ok(Stored { key: self.put(&buf).await?, size, sha256 })
    }

    /// Reads the content as a stream; `range` = bytes `[start, end]` (both inclusive).
    async fn open(&self, key: &str, range: Option<(u64, u64)>) -> anyhow::Result<ByteStream> {
        let data = self.get(key).await?;
        let data = match range {
            Some((a, b)) => data.get(a as usize..=(b as usize).min(data.len().saturating_sub(1))).unwrap_or_default().to_vec(),
            None => data,
        };
        Ok(Box::pin(futures_util::stream::once(async move { Ok(Bytes::from(data)) })))
    }

    /// Deletes the content. Deleting something that no longer exists is not an error.
    async fn delete(&self, key: &str) -> anyhow::Result<()> {
        let _ = key;
        anyhow::bail!("this store doesn't support deletion")
    }

    /// Atomically rewrites the content of an existing key (readers see the old or the
    /// new content, never a mix). Only used by encryption at rest to encrypt in place what was stored
    /// before and to rewrap keys on rotation (see `crate::crypto`).
    #[doc(hidden)]
    async fn replace(&self, key: &str, stream: ByteStream) -> anyhow::Result<()> {
        let _ = (key, stream);
        anyhow::bail!("this store doesn't support rewriting content")
    }

    /// Encryption keys if this store encrypts what it stores (`crate::crypto::EncryptedBlobStore`).
    /// Used to also encrypt stores created on the fly (Drive's S3).
    #[doc(hidden)]
    fn keyring(&self) -> Option<crate::crypto::Keyring> {
        None
    }
}

pub struct FsBlobStore {
    root: PathBuf,
}

impl FsBlobStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn path_for(&self, key: &str) -> anyhow::Result<PathBuf> {
        // We generate the key ourselves, but it's validated anyway: never escape `root`.
        anyhow::ensure!(valid_key(key), "invalid blob key");
        Ok(self.root.join(key))
    }
}

/// Safe key: relative, no `..` and only `[A-Za-z0-9/_-.]`.
pub fn valid_key(key: &str) -> bool {
    !key.is_empty() && !key.contains("..") && !key.starts_with('/') && key.chars().all(|c| c.is_ascii_alphanumeric() || "/_-.".contains(c))
}

/// New key for a namespace: `ns/YYYY/MM/DD/<ulid>`.
pub fn new_key(ns: &str) -> String {
    let ns: String = ns.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
    let date = chrono::Utc::now().format("%Y/%m/%d");
    format!("{}/{date}/{}", if ns.is_empty() { "blobs" } else { &ns }, ulid::Ulid::generate().to_string().to_lowercase())
}

#[async_trait]
impl BlobStore for FsBlobStore {
    async fn put(&self, data: &[u8]) -> anyhow::Result<String> {
        let date = chrono::Utc::now().format("%Y/%m/%d");
        let key = format!("raw/{date}/{}.eml", ulid::Ulid::generate().to_string().to_lowercase());
        let path = self.path_for(&key)?;
        let dir = path.parent().expect("the key has a directory");
        tokio::fs::create_dir_all(dir).await?;
        // Write to temp + fsync + rename: a power cut never leaves a half-written .eml.
        let tmp = path.with_extension("tmp");
        let mut f = tokio::fs::File::create(&tmp).await?;
        f.write_all(data).await?;
        f.sync_all().await?;
        drop(f);
        tokio::fs::rename(&tmp, &path).await?;
        Ok(key)
    }

    async fn get(&self, key: &str) -> anyhow::Result<Vec<u8>> {
        Ok(tokio::fs::read(self.path_for(key)?).await?)
    }

    async fn put_stream(&self, ns: &str, mut stream: ByteStream, max: u64) -> anyhow::Result<Stored> {
        let key = new_key(ns);
        let path = self.path_for(&key)?;
        tokio::fs::create_dir_all(path.parent().expect("the key has a directory")).await?;
        let tmp = path.with_extension("part");
        let mut f = tokio::fs::File::create(&tmp).await?;
        let mut hasher = Sha256::new();
        let mut size = 0u64;
        let res: anyhow::Result<()> = async {
            while let Some(chunk) = stream.next().await {
                let chunk = chunk?;
                size += chunk.len() as u64;
                if size > max {
                    return Err(TooLarge { max }.into());
                }
                hasher.update(&chunk);
                f.write_all(&chunk).await?;
            }
            f.sync_all().await?;
            Ok(())
        }
        .await;
        drop(f);
        if let Err(e) = res {
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(e);
        }
        tokio::fs::rename(&tmp, &path).await?;
        Ok(Stored { key, size, sha256: hex::encode(hasher.finalize()) })
    }

    async fn open(&self, key: &str, range: Option<(u64, u64)>) -> anyhow::Result<ByteStream> {
        let mut f = tokio::fs::File::open(self.path_for(key)?).await?;
        let len = f.metadata().await?.len();
        let (start, remaining) = match range {
            Some((a, b)) => (a, if a >= len { 0 } else { b.min(len - 1) - a + 1 }),
            None => (0, len),
        };
        if start > 0 {
            f.seek(SeekFrom::Start(start)).await?;
        }
        let reader = f.take(remaining);
        Ok(Box::pin(futures_util::stream::unfold(reader, |mut r| async move {
            let mut buf = vec![0u8; READ_CHUNK];
            match r.read(&mut buf).await {
                Ok(0) => None,
                Ok(n) => {
                    buf.truncate(n);
                    Some((Ok(Bytes::from(buf)), r))
                }
                Err(e) => Some((Err(e), r)),
            }
        })))
    }

    async fn delete(&self, key: &str) -> anyhow::Result<()> {
        match tokio::fs::remove_file(self.path_for(key)?).await {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    async fn replace(&self, key: &str, mut stream: ByteStream) -> anyhow::Result<()> {
        let path = self.path_for(key)?;
        anyhow::ensure!(tokio::fs::try_exists(&path).await?, std::io::Error::from(std::io::ErrorKind::NotFound));
        // Temp file next to the original + fsync + rename: either the old content stays whole or the new one does.
        let tmp = PathBuf::from(format!("{}.{REPLACE_SUFFIX}", path.display()));
        let mut f = tokio::fs::File::create(&tmp).await?;
        let res: anyhow::Result<()> = async {
            while let Some(chunk) = stream.next().await {
                f.write_all(&chunk?).await?;
            }
            f.sync_all().await?;
            Ok(())
        }
        .await;
        drop(f);
        if let Err(e) = res {
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(e);
        }
        tokio::fs::rename(&tmp, &path).await?;
        Ok(())
    }
}

/// Reads a whole stream (with a limit) — for small content such as native documents.
pub async fn collect(mut s: ByteStream, max: usize) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::new();
    while let Some(c) = s.next().await {
        let c = c?;
        anyhow::ensure!(out.len() + c.len() <= max, TooLarge { max: max as u64 });
        out.extend_from_slice(&c);
    }
    Ok(out)
}

/// Single-chunk in-memory stream.
pub fn once(data: impl Into<Bytes>) -> ByteStream {
    let b: Bytes = data.into();
    Box::pin(futures_util::stream::once(async move { Ok(b) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn roundtrip_and_rejects_traversal() {
        let dir = tempfile::tempdir().unwrap();
        let store = FsBlobStore::new(dir.path());
        let key = store.put(b"hola").await.unwrap();
        assert_eq!(store.get(&key).await.unwrap(), b"hola");
        assert!(store.get("../etc/passwd").await.is_err());
        assert!(store.open("../etc/passwd", None).await.is_err());
        assert!(store.delete("/etc/passwd").await.is_err());
    }

    #[tokio::test]
    async fn streams_ranges_limits_and_delete() {
        let dir = tempfile::tempdir().unwrap();
        let store = FsBlobStore::new(dir.path());
        let parts: Vec<std::io::Result<Bytes>> = vec![Ok(Bytes::from_static(b"0123")), Ok(Bytes::from_static(b"456789"))];
        let s = store.put_stream("drive", Box::pin(futures_util::stream::iter(parts)), 100).await.unwrap();
        assert_eq!(s.size, 10);
        assert_eq!(s.sha256, hex::encode(Sha256::digest(b"0123456789")));
        assert!(s.key.starts_with("drive/"));
        assert_eq!(collect(store.open(&s.key, None).await.unwrap(), 100).await.unwrap(), b"0123456789");
        assert_eq!(collect(store.open(&s.key, Some((2, 5))).await.unwrap(), 100).await.unwrap(), b"2345");
        assert_eq!(collect(store.open(&s.key, Some((8, 99))).await.unwrap(), 100).await.unwrap(), b"89");
        let too_big = store.put_stream("drive", once(vec![0u8; 11]), 10).await.unwrap_err();
        assert!(too_big.downcast_ref::<TooLarge>().is_some());
        store.delete(&s.key).await.unwrap();
        store.delete(&s.key).await.unwrap();
        assert!(store.open(&s.key, None).await.is_err());
    }
}
