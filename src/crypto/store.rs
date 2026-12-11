//! `EncryptedBlobStore`: envuelve cualquier `BlobStore` (disco o S3/R2) y cifra todo lo que pasa por él.
//!
//! Mismo contrato que el almacén de debajo (claves, rangos, límites, borrado), así que el correo, Drive,
//! los documentos nativos y el correo protegido lo usan sin enterarse. Lee también blobs antiguos en
//! claro (los que aún no ha cifrado la migración). `Stored::sha256` pasa a ser un HMAC-SHA256 con clave
//! del contenido en claro: sirve igual para deduplicar y como ETag sin permitir comprobar si alguien
//! guarda un archivo conocido.

use super::{
    keys::{Keyring, Purpose},
    stream::{self, Header, PlainInfo, HEADER_LEN, SEG},
};
use crate::blob::{collect, BlobStore, ByteStream, Stored, TooLarge};
use async_trait::async_trait;
use axum::body::Bytes;
use futures_util::StreamExt;
use std::sync::{atomic::AtomicBool, Arc, Mutex};

pub struct EncryptedBlobStore {
    inner: Arc<dyn BlobStore>,
    kr: Keyring,
}

/// Qué hizo [`EncryptedBlobStore::upgrade`] con un blob.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Upgrade {
    /// Estaba en claro y ahora está cifrado. `mac` = HMAC del contenido (para `drive_blobs.sha256`).
    Encrypted { mac: String },
    /// Estaba cifrado con una clave de datos retirada: se reenvolvió su clave con la activa.
    Rewrapped,
    /// Ya estaba al día.
    Current,
    /// Ya no existe.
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

    /// Cabecera del blob si está cifrado (`None` = en claro).
    pub async fn header(&self, key: &str) -> anyhow::Result<Option<Header>> {
        let head = match self.inner.open(key, Some((0, HEADER_LEN as u64 - 1))).await {
            Ok(s) => collect(s, HEADER_LEN * 2).await?,
            // Objetos vacíos en S3 responden 416 a cualquier rango: se tratan como «en claro».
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

    /// Cifra (o reenvuelve) en su sitio un blob guardado antes. Idempotente: se puede repetir sin daño
    /// (lo usa la migración en segundo plano, que se reanuda donde lo dejó).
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
                let mac = info.lock().expect("info sana").mac.clone().unwrap_or_default();
                Ok(Upgrade::Encrypted { mac })
            }
            Some(h) => {
                let (active, dek) = self.kr.active(Purpose::Data).await?;
                if h.dek_hex() == active {
                    return Ok(Upgrade::Current);
                }
                let old = self.kr.dek(&h.dek_hex()).await?;
                let nh = h.rewrap(&old, &active, &dek)?;
                // Solo cambia la cabecera: el cuerpo se copia tal cual.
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
                let i = info.lock().expect("info sana");
                Ok(Stored { key: s.key, size: i.size, sha256: i.mac.clone().unwrap_or_default() })
            }
            Err(_) if over.load(std::sync::atomic::Ordering::SeqCst) => Err(TooLarge { max }.into()),
            Err(e) => Err(e),
        }
    }

    async fn open(&self, key: &str, range: Option<(u64, u64)>) -> anyhow::Result<ByteStream> {
        match range {
            None => {
                // Una sola petición: se mira el principio para saber si está cifrado.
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
                    // Rango más allá del final del objeto (S3): no hay nada que devolver.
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

