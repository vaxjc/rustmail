//! Encrypted blob format: fixed 128-byte header + STREAM segments (XChaCha20-Poly1305,
//! `StreamBE32`) of 64 KiB of plaintext, each with its 16-byte tag.
//!
//! ```text
//! 0   8  magic "ORBENC01"
//! 8   1  version (1)
//! 9   1  log2 of the segment size (16 = 64 KiB)
//! 10  2  reserved (0)
//! 12 16  id of the data key (DEK) that wraps the blob key
//! 28 24  wrapper nonce
//! 52 48  blob key (32) encrypted with the DEK + tag (16); AAD = bytes 0..28
//! 100 19 STREAM nonce prefix (random per blob)
//! 119 9  reserved (0)
//! 128 …  segments: the i-th starts at 128 + i·(65536+16)
//! ```
//!
//! Each segment is authenticated with its position and the "last" flag: they can't be reordered,
//! removed or truncated without it being noticed. The last segment is always shorter than a full one (empty
//! if the size is a multiple of 64 KiB), so the encrypted size identifies the last one without reading more.
//! Reading a range only decrypts the segments that cover it.

use crate::blob::ByteStream;
use aead_stream::{NewStream, StreamBE32, StreamPrimitive};
use axum::body::Bytes;
use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead, KeyInit, Payload},
};
use futures_util::StreamExt;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use zeroize::Zeroizing;

pub const MAGIC: &[u8; 8] = b"ORBENC01";
pub const VERSION: u8 = 1;
pub const SEG_LOG: u8 = 16;
pub const SEG: usize = 1 << SEG_LOG;
pub const TAG: usize = 16;
/// Size of a full segment once encrypted.
pub const CSEG: usize = SEG + TAG;
pub const HEADER_LEN: usize = 128;
const SEG_AAD: &[u8] = b"orbita-blob-v1";

/// Does it start with an encrypted blob header?
pub fn is_encrypted(prefix: &[u8]) -> bool {
    prefix.len() >= HEADER_LEN && &prefix[..8] == MAGIC
}

/// Offset of segment `i` in the encrypted blob.
pub fn seg_offset(i: u64) -> u64 {
    HEADER_LEN as u64 + i * CSEG as u64
}

/// Encrypted size of `plain` plaintext bytes.
pub fn ciphertext_len(plain: u64) -> u64 {
    let full = plain / SEG as u64;
    HEADER_LEN as u64 + full * CSEG as u64 + (plain - full * SEG as u64) + TAG as u64
}

#[derive(Clone)]
pub struct Header {
    pub dek_id: [u8; 16],
    pub wrap_nonce: [u8; 24],
    pub wrapped_key: [u8; 48],
    pub prefix: [u8; 19],
}

impl Header {
    pub fn encode(&self) -> [u8; HEADER_LEN] {
        let mut h = [0u8; HEADER_LEN];
        h[..8].copy_from_slice(MAGIC);
        h[8] = VERSION;
        h[9] = SEG_LOG;
        h[12..28].copy_from_slice(&self.dek_id);
        h[28..52].copy_from_slice(&self.wrap_nonce);
        h[52..100].copy_from_slice(&self.wrapped_key);
        h[100..119].copy_from_slice(&self.prefix);
        h
    }

    pub fn decode(b: &[u8]) -> anyhow::Result<Header> {
        anyhow::ensure!(is_encrypted(b), "not an encrypted blob");
        anyhow::ensure!(b[8] == VERSION && b[9] == SEG_LOG, "unknown encrypted blob version ({}, {})", b[8], b[9]);
        let mut h = Header { dek_id: [0; 16], wrap_nonce: [0; 24], wrapped_key: [0; 48], prefix: [0; 19] };
        h.dek_id.copy_from_slice(&b[12..28]);
        h.wrap_nonce.copy_from_slice(&b[28..52]);
        h.wrapped_key.copy_from_slice(&b[52..100]);
        h.prefix.copy_from_slice(&b[100..119]);
        Ok(h)
    }

    pub fn dek_hex(&self) -> String {
        hex::encode(self.dek_id)
    }

    fn wrap_aad(dek_id: &[u8; 16]) -> Vec<u8> {
        let mut a = b"orbita-blob-key-v1|".to_vec();
        a.extend_from_slice(MAGIC);
        a.extend_from_slice(&[VERSION, SEG_LOG, 0, 0]);
        a.extend_from_slice(dek_id);
        a
    }

    /// New header with a random blob key wrapped by DEK `dek_id`.
    pub fn new(dek_id_hex: &str, dek: &[u8; 32]) -> anyhow::Result<(Header, SegCipher)> {
        let key = Zeroizing::new(rand::random::<[u8; 32]>());
        let prefix: [u8; 19] = rand::random();
        let h = Self::wrap_key(dek_id_hex, dek, &key, prefix)?;
        Ok((h, SegCipher::new(&key, &prefix)))
    }

    fn wrap_key(dek_id_hex: &str, dek: &[u8; 32], key: &[u8; 32], prefix: [u8; 19]) -> anyhow::Result<Header> {
        let mut dek_id = [0u8; 16];
        hex::decode_to_slice(dek_id_hex, &mut dek_id).map_err(|_| anyhow::anyhow!("invalid data key id"))?;
        let wrap_nonce: [u8; 24] = rand::random();
        let ct = XChaCha20Poly1305::new(dek.into())
            .encrypt(&XNonce::from(wrap_nonce), Payload { msg: key, aad: &Self::wrap_aad(&dek_id) })
            .map_err(|_| anyhow::anyhow!("could not wrap the blob key"))?;
        let mut wrapped_key = [0u8; 48];
        wrapped_key.copy_from_slice(&ct);
        Ok(Header { dek_id, wrap_nonce, wrapped_key, prefix })
    }

    fn blob_key(&self, dek: &[u8; 32]) -> anyhow::Result<Zeroizing<[u8; 32]>> {
        let k = XChaCha20Poly1305::new(dek.into())
            .decrypt(&XNonce::from(self.wrap_nonce), Payload { msg: &self.wrapped_key, aad: &Self::wrap_aad(&self.dek_id) })
            .map_err(|_| anyhow::anyhow!("could not open the blob key: wrong key or tampered header"))?;
        let mut out = Zeroizing::new([0u8; 32]);
        out.copy_from_slice(&k);
        Ok(out)
    }

    /// Cipher for this blob's segments.
    pub fn cipher(&self, dek: &[u8; 32]) -> anyhow::Result<SegCipher> {
        Ok(SegCipher::new(&*self.blob_key(dek)?, &self.prefix))
    }

    /// The same blob key wrapped with another DEK (rotation). The segments don't change.
    pub fn rewrap(&self, old_dek: &[u8; 32], new_id_hex: &str, new_dek: &[u8; 32]) -> anyhow::Result<Header> {
        let key = self.blob_key(old_dek)?;
        Self::wrap_key(new_id_hex, new_dek, &key, self.prefix)
    }
}

/// A blob's STREAM: encrypts and decrypts individual segments by position (range reads).
pub struct SegCipher {
    s: StreamBE32<XChaCha20Poly1305>,
}

impl SegCipher {
    pub fn new(key: &[u8; 32], prefix: &[u8; 19]) -> Self {
        Self { s: StreamBE32::from_aead(XChaCha20Poly1305::new(key.into()), &(*prefix).into()) }
    }

    pub fn seal(&self, idx: u64, last: bool, data: &mut Vec<u8>) -> anyhow::Result<()> {
        let pos = u32::try_from(idx).map_err(|_| anyhow::anyhow!("blob too large"))?;
        self.s.encrypt_in_place(pos, last, SEG_AAD, data).map_err(|_| anyhow::anyhow!("could not encrypt"))
    }

    pub fn open(&self, idx: u64, last: bool, data: &mut Vec<u8>) -> anyhow::Result<()> {
        let pos = u32::try_from(idx).map_err(|_| anyhow::anyhow!("blob too large"))?;
        self.s
            .decrypt_in_place(pos, last, SEG_AAD, data)
            .map_err(|_| anyhow::anyhow!("the encrypted content is damaged or has been tampered with (segment {idx})"))
    }
}

/// Encrypts in memory (mail and small attachments).
pub fn encrypt_all(header: &Header, c: &SegCipher, plain: &[u8]) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(ciphertext_len(plain.len() as u64) as usize);
    out.extend_from_slice(&header.encode());
    let mut chunks = plain.chunks(SEG).peekable();
    let mut idx = 0u64;
    // Full segments; the last one is always short (empty if `plain` is a multiple of SEG).
    while let Some(ch) = chunks.next() {
        let last = ch.len() < SEG;
        let mut buf = ch.to_vec();
        c.seal(idx, last, &mut buf)?;
        out.extend_from_slice(&buf);
        idx += 1;
        if last {
            return Ok(out);
        }
        if chunks.peek().is_none() {
            break;
        }
    }
    let mut buf = Vec::new();
    c.seal(idx, true, &mut buf)?;
    out.extend_from_slice(&buf);
    Ok(out)
}

/// Decrypts a complete body (without header). Detects truncation.
pub fn decrypt_body(c: &SegCipher, body: &[u8]) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(body.len());
    let mut idx = 0u64;
    let mut rest = body;
    loop {
        if rest.len() >= CSEG {
            let mut buf = rest[..CSEG].to_vec();
            c.open(idx, false, &mut buf)?;
            out.extend_from_slice(&buf);
            rest = &rest[CSEG..];
            idx += 1;
        } else {
            anyhow::ensure!(rest.len() >= TAG, "the encrypted content is truncated");
            let mut buf = rest.to_vec();
            c.open(idx, true, &mut buf)?;
            out.extend_from_slice(&buf);
            return Ok(out);
        }
    }
}

/// HMAC-SHA256 of the plaintext with the deduplication key.
pub fn hmac(key: &[u8; 32]) -> Hmac<Sha256> {
    <Hmac<Sha256> as KeyInit>::new_from_slice(key).expect("HMAC accepts any key")
}

/// What's known about the plaintext once a stream has been encrypted.
#[derive(Default)]
pub struct PlainInfo {
    pub size: u64,
    pub mac: Option<String>,
}

/// Encrypts a plaintext stream: header + segments. Counts the plaintext size (`max`), computes the HMAC and
/// leaves both in `info` at the end. If it exceeds `max`, sets `over` and stops with an error.
pub fn encrypt_stream(
    input: ByteStream,
    header: Header,
    c: SegCipher,
    mac_key: Option<Zeroizing<[u8; 32]>>,
    max: u64,
    over: Arc<AtomicBool>,
    info: Arc<Mutex<PlainInfo>>,
) -> ByteStream {
    struct St {
        input: ByteStream,
        c: SegCipher,
        mac: Option<Hmac<Sha256>>,
        buf: Vec<u8>,
        idx: u64,
        size: u64,
        header: Option<[u8; HEADER_LEN]>,
        done: bool,
        max: u64,
        over: Arc<AtomicBool>,
        info: Arc<Mutex<PlainInfo>>,
    }
    let st = St {
        input,
        c,
        mac: mac_key.map(|k| hmac(&k)),
        buf: Vec::with_capacity(SEG),
        idx: 0,
        size: 0,
        header: Some(header.encode()),
        done: false,
        max,
        over,
        info,
    };
    Box::pin(futures_util::stream::unfold(st, |mut st| async move {
        if let Some(h) = st.header.take() {
            return Some((Ok(Bytes::copy_from_slice(&h)), st));
        }
        if st.done {
            return None;
        }
        loop {
            if st.buf.len() >= SEG {
                let rest = st.buf.split_off(SEG);
                let mut seg = std::mem::replace(&mut st.buf, rest);
                if let Err(e) = st.c.seal(st.idx, false, &mut seg) {
                    st.done = true;
                    return Some((Err(std::io::Error::other(e)), st));
                }
                st.idx += 1;
                return Some((Ok(Bytes::from(seg)), st));
            }
            match st.input.next().await {
                Some(Ok(chunk)) => {
                    st.size += chunk.len() as u64;
                    if st.size > st.max {
                        st.over.store(true, Ordering::SeqCst);
                        st.done = true;
                        return Some((Err(std::io::Error::other("content exceeds the allowed maximum")), st));
                    }
                    if let Some(m) = st.mac.as_mut() {
                        m.update(&chunk);
                    }
                    st.buf.extend_from_slice(&chunk);
                }
                Some(Err(e)) => {
                    st.done = true;
                    return Some((Err(e), st));
                }
                None => {
                    let mut seg = std::mem::take(&mut st.buf);
                    st.done = true;
                    if let Err(e) = st.c.seal(st.idx, true, &mut seg) {
                        return Some((Err(std::io::Error::other(e)), st));
                    }
                    let mut info = st.info.lock().expect("healthy info");
                    info.size = st.size;
                    info.mac = st.mac.take().map(|m| hex::encode(m.finalize().into_bytes()));
                    drop(info);
                    return Some((Ok(Bytes::from(seg)), st));
                }
            }
        }
    }))
}

/// Decrypts a stream of segments starting at segment `first`. Skips `skip` bytes of the first
/// decrypted segment and delivers at most `limit` bytes. `whole` = read until the end of the blob:
/// then a missing last segment → error (truncated).
pub fn decrypt_stream(input: ByteStream, c: SegCipher, first: u64, skip: usize, limit: u64, whole: bool) -> ByteStream {
    struct St {
        input: ByteStream,
        c: SegCipher,
        buf: Vec<u8>,
        idx: u64,
        skip: usize,
        left: u64,
        ended: bool,
        done: bool,
        whole: bool,
    }
    let st = St { input, c, buf: Vec::with_capacity(CSEG), idx: first, skip, left: limit, ended: false, done: false, whole };
    Box::pin(futures_util::stream::unfold(st, |mut st| async move {
        loop {
            if st.done || st.left == 0 {
                return None;
            }
            while !st.ended && st.buf.len() < CSEG {
                match st.input.next().await {
                    Some(Ok(b)) => st.buf.extend_from_slice(&b),
                    Some(Err(e)) => {
                        st.done = true;
                        return Some((Err(e), st));
                    }
                    None => st.ended = true,
                }
            }
            let (mut seg, last) = if st.buf.len() >= CSEG {
                let rest = st.buf.split_off(CSEG);
                (std::mem::replace(&mut st.buf, rest), false)
            } else if !st.buf.is_empty() {
                (std::mem::take(&mut st.buf), true)
            } else {
                st.done = true;
                if st.whole {
                    return Some((Err(std::io::Error::other("the encrypted content is truncated")), st));
                }
                return None;
            };
            if let Err(e) = st.c.open(st.idx, last, &mut seg) {
                st.done = true;
                return Some((Err(std::io::Error::other(e)), st));
            }
            st.idx += 1;
            if last {
                st.done = true;
            }
            let start = st.skip.min(seg.len());
            st.skip -= start;
            let mut out = seg.split_off(start);
            if out.len() as u64 > st.left {
                out.truncate(st.left as usize);
            }
            st.left -= out.len() as u64;
            if out.is_empty() {
                continue;
            }
            return Some((Ok(Bytes::from(out)), st));
        }
    }))
}

// ---------- Synchronous version (backups) ----------

/// Writer that encrypts in STREAM segments into `w`. [`SegWriter::finish`] must be called.
pub struct SegWriter<W: std::io::Write> {
    w: W,
    c: SegCipher,
    buf: Vec<u8>,
    idx: u64,
}

impl<W: std::io::Write> SegWriter<W> {
    pub fn new(w: W, c: SegCipher) -> Self {
        Self { w, c, buf: Vec::with_capacity(SEG), idx: 0 }
    }

    pub fn finish(mut self) -> std::io::Result<W> {
        let mut seg = std::mem::take(&mut self.buf);
        self.c.seal(self.idx, true, &mut seg).map_err(std::io::Error::other)?;
        self.w.write_all(&seg)?;
        self.w.flush()?;
        Ok(self.w)
    }
}

impl<W: std::io::Write> std::io::Write for SegWriter<W> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let n = data.len().min(SEG - self.buf.len());
        self.buf.extend_from_slice(&data[..n]);
        if self.buf.len() == SEG {
            let mut seg = std::mem::replace(&mut self.buf, Vec::with_capacity(SEG));
            self.c.seal(self.idx, false, &mut seg).map_err(std::io::Error::other)?;
            self.w.write_all(&seg)?;
            self.idx += 1;
        }
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.w.flush()
    }
}

/// Reader that decrypts STREAM segments from `r` (checks the last segment: detects truncation).
pub struct SegReader<R: std::io::Read> {
    r: R,
    c: SegCipher,
    out: Vec<u8>,
    pos: usize,
    idx: u64,
    finished: bool,
}

impl<R: std::io::Read> SegReader<R> {
    pub fn new(r: R, c: SegCipher) -> Self {
        Self { r, c, out: Vec::new(), pos: 0, idx: 0, finished: false }
    }
}

impl<R: std::io::Read> std::io::Read for SegReader<R> {
    fn read(&mut self, dst: &mut [u8]) -> std::io::Result<usize> {
        while self.pos >= self.out.len() {
            if self.finished {
                return Ok(0);
            }
            let mut seg = vec![0u8; CSEG];
            let mut n = 0;
            while n < CSEG {
                let m = self.r.read(&mut seg[n..])?;
                if m == 0 {
                    break;
                }
                n += m;
            }
            seg.truncate(n);
            let last = n < CSEG;
            if last && n < TAG {
                return Err(std::io::Error::other("the encrypted backup is truncated"));
            }
            self.c.open(self.idx, last, &mut seg).map_err(std::io::Error::other)?;
            self.idx += 1;
            self.finished = last;
            self.out = seg;
            self.pos = 0;
        }
        let n = dst.len().min(self.out.len() - self.pos);
        dst[..n].copy_from_slice(&self.out[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> ([u8; 32], Header, SegCipher) {
        let dek: [u8; 32] = rand::random();
        let (h, c) = Header::new(&hex::encode([7u8; 16]), &dek).unwrap();
        (dek, h, c)
    }

    #[test]
    fn sizes_and_roundtrip() {
        for n in [0usize, 1, SEG - 1, SEG, SEG + 1, 3 * SEG, 3 * SEG + 5] {
            let (dek, h, c) = setup();
            let plain: Vec<u8> = (0..n).map(|i| (i % 251) as u8).collect();
            let ct = encrypt_all(&h, &c, &plain).unwrap();
            assert_eq!(ct.len() as u64, ciphertext_len(n as u64), "n={n}");
            let h2 = Header::decode(&ct).unwrap();
            let c2 = h2.cipher(&dek).unwrap();
            assert_eq!(decrypt_body(&c2, &ct[HEADER_LEN..]).unwrap(), plain);
            // Truncating at a segment boundary is detected.
            if n >= SEG {
                assert!(decrypt_body(&c2, &ct[HEADER_LEN..HEADER_LEN + CSEG]).is_err());
            }
        }
    }

    #[test]
    fn rewrap_keeps_segments() {
        let (dek, h, c) = setup();
        let ct = encrypt_all(&h, &c, b"hola mundo").unwrap();
        let dek2: [u8; 32] = rand::random();
        let h2 = h.rewrap(&dek, &hex::encode([9u8; 16]), &dek2).unwrap();
        assert!(h2.cipher(&dek).is_err());
        assert_eq!(decrypt_body(&h2.cipher(&dek2).unwrap(), &ct[HEADER_LEN..]).unwrap(), b"hola mundo");
    }

    #[test]
    fn sync_writer_reader() {
        use std::io::{Read, Write};
        let (_, _, c) = setup();
        let key: [u8; 32] = rand::random();
        let prefix: [u8; 19] = rand::random();
        let mut w = SegWriter::new(Vec::new(), SegCipher::new(&key, &prefix));
        let data: Vec<u8> = (0..(2 * SEG + 10)).map(|i| (i % 7) as u8).collect();
        w.write_all(&data).unwrap();
        let ct = w.finish().unwrap();
        let mut back = Vec::new();
        SegReader::new(&ct[..], SegCipher::new(&key, &prefix)).read_to_end(&mut back).unwrap();
        assert_eq!(back, data);
        let mut bad = Vec::new();
        assert!(SegReader::new(&ct[..CSEG], SegCipher::new(&key, &prefix)).read_to_end(&mut bad).is_err());
        drop(c);
    }
}

#[cfg(test)]
mod format_vectors {
    use super::*;

    /// Data encrypted by earlier versions must stay readable: these ciphertexts were produced by
    /// RustMail 0.1.0 and pin the segment (STREAM) and key-wrapping formats byte for byte.
    #[test]
    fn ciphertext_format_is_stable() {
        let c = SegCipher::new(&[7u8; 32], &[9u8; 19]);
        let mut a = b"segment zero".to_vec();
        c.seal(0, false, &mut a).unwrap();
        assert_eq!(hex::encode(&a), "a5798c0ee0d5410105bb1867e42e45291536c0e7db7a56f87258fda0");
        let mut b = b"end".to_vec();
        c.seal(1, true, &mut b).unwrap();
        assert_eq!(hex::encode(&b), "973b403764ebf92f7ec89bc9d932ef4bb8d83d");
        c.open(0, false, &mut a).unwrap();
        assert_eq!(a, b"segment zero");

        let k = XChaCha20Poly1305::new((&[5u8; 32]).into())
            .encrypt(&XNonce::from([3u8; 24]), Payload { msg: b"wrapped", aad: b"aad" })
            .unwrap();
        assert_eq!(hex::encode(k), "ab400a03e013fd8afb7e5967538a9f3f25f97ed8d7d79c");
    }
}
