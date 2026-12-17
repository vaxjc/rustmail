//! S3-compatible object storage adapter (AWS S3, Cloudflare R2, MinIO…).
//!
//! AWS Signature Version 4 signing implemented right here (HMAC-SHA256 over `sha2`), no SDK.
//! Multipart uploads in `PART_SIZE` chunks: bounded memory whatever the
//! file size; streamed downloads with `Range`.

use super::{BlobStore, ByteStream, Stored, TooLarge, new_key, valid_key};
use async_trait::async_trait;
use axum::body::Bytes;
use futures_util::{StreamExt, TryStreamExt};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{sync::OnceLock, time::Duration};

/// Size of each part in multipart uploads (S3 requires ≥ 5 MiB except for the last one).
pub const PART_SIZE: usize = 8 * 1024 * 1024;
const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

/// Connection settings (`drive` setting, `s3` field).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct S3Config {
    /// `https://s3.eu-west-1.amazonaws.com`, `https://<account>.r2.cloudflarestorage.com`, `http://minio:9000`…
    /// Empty = AWS S3 in the given region.
    #[serde(default)]
    pub endpoint: String,
    /// `auto` for R2; `us-east-1` if the service doesn't use regions.
    #[serde(default)]
    pub region: String,
    pub bucket: String,
    pub access_key: String,
    pub secret_key: String,
    /// Prefix for all keys (e.g. `rustmail/`).
    #[serde(default)]
    pub prefix: String,
    /// `endpoint/bucket/key` addresses (MinIO, R2) instead of `bucket.endpoint/key`.
    #[serde(default = "yes")]
    pub path_style: bool,
}

fn yes() -> bool {
    true
}

impl S3Config {
    pub fn region(&self) -> &str {
        let r = self.region.trim();
        if r.is_empty() { "us-east-1" } else { r }
    }

    fn endpoint(&self) -> String {
        let e = self.endpoint.trim().trim_end_matches('/');
        if e.is_empty() { format!("https://s3.{}.amazonaws.com", self.region()) } else { e.to_string() }
    }

    /// Checks the bare minimum before trying to connect.
    pub fn validate(&self) -> Result<(), String> {
        let b = self.bucket.trim();
        if b.len() < 3 || b.len() > 63 || !b.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-' || c == b'.') {
            return Err("The bucket name isn't valid (3–63 characters: lowercase letters, numbers, hyphens and dots)".into());
        }
        if self.access_key.trim().is_empty() || self.secret_key.trim().is_empty() {
            return Err("The access key or the secret key is missing".into());
        }
        let e = self.endpoint.trim();
        if !e.is_empty() && !(e.starts_with("https://") || e.starts_with("http://")) {
            return Err("The endpoint must start with https:// (or http:// on a private network)".into());
        }
        if !self.prefix.is_empty() && !valid_key(&self.prefix) {
            return Err("The prefix only allows letters, numbers, \"/\", \"-\", \"_\" and \".\"".into());
        }
        Ok(())
    }
}

/// Shared HTTP client (reqwest is built without a crypto provider: *ring* is installed).
fn http() -> reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            #[allow(deprecated)]
            let _ = rustls::crypto::ring::default_provider().install_default();
            reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(15))
                .read_timeout(Duration::from_secs(120))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .expect("HTTP client")
        })
        .clone()
}

pub struct S3BlobStore {
    cfg: S3Config,
}

// ---------- SigV4 signing ----------

pub(crate) fn hmac(key: &[u8], data: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut k = [0u8; BLOCK];
    if key.len() > BLOCK {
        k[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    inner.update(k.iter().map(|b| b ^ 0x36).collect::<Vec<u8>>());
    inner.update(data);
    let mut outer = Sha256::new();
    outer.update(k.iter().map(|b| b ^ 0x5c).collect::<Vec<u8>>());
    outer.update(inner.finalize());
    outer.finalize().into()
}

/// AWS URI encoding: everything except `A-Za-z0-9-_.~` (and `/` if `keep_slash`).
fn uri_encode(s: &str, keep_slash: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) || (keep_slash && b == b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Signed request ready to send: URL and headers (including `Authorization`).
#[derive(Debug)]
pub struct Signed {
    pub url: String,
    pub headers: Vec<(String, String)>,
}

/// Signs a request. `path` already encoded (starts with `/`), `query` unencoded,
/// `extra` = additional headers that get signed (e.g. `range`). `amz_date` = `YYYYMMDDTHHMMSSZ`.
#[allow(clippy::too_many_arguments)]
pub fn sign(
    method: &str,
    scheme_host: &str,
    host: &str,
    path: &str,
    query: &[(&str, &str)],
    extra: &[(&str, &str)],
    payload_sha256: &str,
    region: &str,
    access_key: &str,
    secret_key: &str,
    amz_date: &str,
) -> Signed {
    sign_for("s3", method, scheme_host, host, path, query, extra, payload_sha256, region, access_key, secret_key, amz_date)
}

/// Like [`sign`], for any AWS service (`ses`…).
#[allow(clippy::too_many_arguments)]
pub fn sign_for(
    service: &str,
    method: &str,
    scheme_host: &str,
    host: &str,
    path: &str,
    query: &[(&str, &str)],
    extra: &[(&str, &str)],
    payload_sha256: &str,
    region: &str,
    access_key: &str,
    secret_key: &str,
    amz_date: &str,
) -> Signed {
    let date = &amz_date[..8];
    let mut q: Vec<(String, String)> = query.iter().map(|(k, v)| (uri_encode(k, false), uri_encode(v, false))).collect();
    q.sort();
    let canonical_query = q.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&");
    let mut headers: Vec<(String, String)> = vec![
        ("host".into(), host.to_string()),
        ("x-amz-content-sha256".into(), payload_sha256.to_string()),
        ("x-amz-date".into(), amz_date.to_string()),
    ];
    headers.extend(extra.iter().map(|(k, v)| (k.to_ascii_lowercase(), v.trim().to_string())));
    headers.sort();
    let canonical_headers: String = headers.iter().map(|(k, v)| format!("{k}:{v}\n")).collect();
    let signed_headers = headers.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>().join(";");
    let canonical = format!("{method}\n{path}\n{canonical_query}\n{canonical_headers}\n{signed_headers}\n{payload_sha256}");
    let scope = format!("{date}/{region}/{service}/aws4_request");
    let to_sign = format!("AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}", hex::encode(Sha256::digest(canonical.as_bytes())));
    let k_date = hmac(format!("AWS4{secret_key}").as_bytes(), date.as_bytes());
    let k_region = hmac(&k_date, region.as_bytes());
    let k_service = hmac(&k_region, service.as_bytes());
    let k_signing = hmac(&k_service, b"aws4_request");
    let signature = hex::encode(hmac(&k_signing, to_sign.as_bytes()));
    let auth = format!("AWS4-HMAC-SHA256 Credential={access_key}/{scope}, SignedHeaders={signed_headers}, Signature={signature}");
    let url = if canonical_query.is_empty() { format!("{scheme_host}{path}") } else { format!("{scheme_host}{path}?{canonical_query}") };
    let mut out: Vec<(String, String)> = headers.into_iter().filter(|(k, _)| k != "host").collect();
    out.push(("authorization".into(), auth));
    Signed { url, headers: out }
}

/// Text of a simple XML element (`<Code>…</Code>`).
fn xml_tag<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let a = xml.find(&open)? + open.len();
    let b = xml[a..].find(&close)? + a;
    Some(&xml[a..b])
}

impl S3BlobStore {
    pub fn new(cfg: S3Config) -> Self {
        Self { cfg }
    }

    pub fn config(&self) -> &S3Config {
        &self.cfg
    }

    /// (scheme://host[:port], host[:port], encoded path) of the `key` object.
    fn locate(&self, key: &str) -> anyhow::Result<(String, String, String)> {
        let ep = reqwest::Url::parse(&self.cfg.endpoint())?;
        let scheme = ep.scheme();
        let host = ep.host_str().ok_or_else(|| anyhow::anyhow!("endpoint without host"))?;
        let host = match ep.port() {
            Some(p) => format!("{host}:{p}"),
            None => host.to_string(),
        };
        let full_key = format!("{}{key}", self.cfg.prefix);
        let base_path = ep.path().trim_end_matches('/');
        if self.cfg.path_style {
            Ok((format!("{scheme}://{host}"), host, format!("{base_path}/{}/{}", self.cfg.bucket, uri_encode(&full_key, true))))
        } else {
            let vhost = format!("{}.{host}", self.cfg.bucket);
            Ok((format!("{scheme}://{vhost}"), vhost, format!("{base_path}/{}", uri_encode(&full_key, true))))
        }
    }

    async fn send(
        &self,
        method: reqwest::Method,
        key: &str,
        query: &[(&str, &str)],
        extra: &[(&str, &str)],
        body: Option<Bytes>,
    ) -> anyhow::Result<reqwest::Response> {
        let (scheme_host, host, path) = self.locate(key)?;
        let payload = match &body {
            Some(b) => hex::encode(Sha256::digest(b)),
            None => EMPTY_SHA256.to_string(),
        };
        let amz_date = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
        let s = sign(
            method.as_str(),
            &scheme_host,
            &host,
            &path,
            query,
            extra,
            &payload,
            self.cfg.region(),
            self.cfg.access_key.trim(),
            self.cfg.secret_key.trim(),
            &amz_date,
        );
        let mut req = http().request(method, &s.url);
        for (k, v) in &s.headers {
            req = req.header(k, v);
        }
        if let Some(b) = body {
            req = req.header(reqwest::header::CONTENT_LENGTH, b.len()).body(b);
        }
        let res = req.send().await.map_err(|e| anyhow::anyhow!("could not connect to the storage: {e}"))?;
        if res.status().is_success() {
            return Ok(res);
        }
        let status = res.status();
        let text = res.text().await.unwrap_or_default();
        let code = xml_tag(&text, "Code").unwrap_or("");
        let msg = xml_tag(&text, "Message").unwrap_or("");
        anyhow::bail!(
            "the storage answered {status}{}{}",
            if code.is_empty() { String::new() } else { format!(": {code}") },
            if msg.is_empty() { String::new() } else { format!(" — {msg}") }
        )
    }

    async fn put_object(&self, key: &str, data: Bytes) -> anyhow::Result<()> {
        self.send(reqwest::Method::PUT, key, &[], &[], Some(data)).await?;
        Ok(())
    }

    /// Uploads a stream to a specific key (new or existing), in parts if it's large.
    async fn put_stream_at(&self, key: String, mut stream: ByteStream, max: u64) -> anyhow::Result<Stored> {
        let mut hasher = Sha256::new();
        let mut size = 0u64;
        let mut buf: Vec<u8> = Vec::with_capacity(PART_SIZE);
        let mut upload_id: Option<String> = None;
        let mut parts: Vec<(usize, String)> = Vec::new();
        let result: anyhow::Result<()> = async {
            loop {
                let next = stream.next().await;
                let done = next.is_none();
                if let Some(chunk) = next {
                    let chunk = chunk?;
                    size += chunk.len() as u64;
                    if size > max {
                        return Err(TooLarge { max }.into());
                    }
                    hasher.update(&chunk);
                    buf.extend_from_slice(&chunk);
                }
                // Full part (or end with a multipart upload already started): it's sent.
                if buf.len() >= PART_SIZE || (done && upload_id.is_some() && !buf.is_empty()) {
                    if upload_id.is_none() {
                        let res = self.send(reqwest::Method::POST, &key, &[("uploads", "")], &[], None).await?;
                        let xml = res.text().await?;
                        upload_id =
                            Some(xml_tag(&xml, "UploadId").ok_or_else(|| anyhow::anyhow!("response without UploadId"))?.to_string());
                    }
                    let id = upload_id.clone().expect("upload started");
                    let n = parts.len() + 1;
                    let part = Bytes::from(std::mem::replace(&mut buf, Vec::with_capacity(PART_SIZE)));
                    let res = self
                        .send(reqwest::Method::PUT, &key, &[("partNumber", &n.to_string()), ("uploadId", &id)], &[], Some(part))
                        .await?;
                    let etag = res.headers().get("etag").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
                    parts.push((n, etag));
                }
                if done {
                    break;
                }
            }
            match &upload_id {
                None => self.put_object(&key, Bytes::from(std::mem::take(&mut buf))).await,
                Some(id) => {
                    let mut xml = String::from("<CompleteMultipartUpload>");
                    for (n, etag) in &parts {
                        xml.push_str(&format!("<Part><PartNumber>{n}</PartNumber><ETag>{etag}</ETag></Part>"));
                    }
                    xml.push_str("</CompleteMultipartUpload>");
                    let res = self.send(reqwest::Method::POST, &key, &[("uploadId", id)], &[], Some(Bytes::from(xml))).await?;
                    // S3 can answer 200 with an error in the body.
                    let body = res.text().await.unwrap_or_default();
                    if body.contains("<Error>") {
                        anyhow::bail!("could not complete the upload: {}", xml_tag(&body, "Message").unwrap_or("error"));
                    }
                    Ok(())
                }
            }
        }
        .await;
        if let Err(e) = result {
            if let Some(id) = &upload_id {
                let _ = self.send(reqwest::Method::DELETE, &key, &[("uploadId", id)], &[], None).await;
            }
            return Err(e);
        }
        Ok(Stored { key, size, sha256: hex::encode(hasher.finalize()) })
    }

    /// Writes, reads and deletes a test object. Returns a readable message if something fails.
    pub async fn test(&self) -> Result<(), String> {
        self.cfg.validate()?;
        let key = format!("rustmail-probe/{}", ulid::Ulid::generate().to_string().to_lowercase());
        let probe = Bytes::from_static(b"RustMail Drive connection test");
        self.put_object(&key, probe.clone()).await.map_err(|e| format!("Couldn't write: {e}"))?;
        let got = self.get(&key).await.map_err(|e| format!("Wrote it but couldn't read it: {e}"))?;
        if got != probe {
            return Err("An object was written but its content doesn't match when read back".into());
        }
        self.delete(&key).await.map_err(|e| format!("Wrote and read it, but couldn't delete it: {e}"))?;
        Ok(())
    }
}

#[async_trait]
impl BlobStore for S3BlobStore {
    async fn put(&self, data: &[u8]) -> anyhow::Result<String> {
        let key = new_key("raw");
        self.put_object(&key, Bytes::copy_from_slice(data)).await?;
        Ok(key)
    }

    async fn get(&self, key: &str) -> anyhow::Result<Vec<u8>> {
        anyhow::ensure!(valid_key(key), "invalid blob key");
        let res = self.send(reqwest::Method::GET, key, &[], &[], None).await?;
        Ok(res.bytes().await?.to_vec())
    }

    async fn put_stream(&self, ns: &str, stream: ByteStream, max: u64) -> anyhow::Result<Stored> {
        self.put_stream_at(new_key(ns), stream, max).await
    }

    async fn replace(&self, key: &str, stream: ByteStream) -> anyhow::Result<()> {
        anyhow::ensure!(valid_key(key), "invalid blob key");
        // A PUT (or a completed multipart upload) replaces the object in one go.
        self.put_stream_at(key.to_string(), stream, u64::MAX).await.map(|_| ())
    }

    async fn open(&self, key: &str, range: Option<(u64, u64)>) -> anyhow::Result<ByteStream> {
        anyhow::ensure!(valid_key(key), "invalid blob key");
        let r = range.map(|(a, b)| format!("bytes={a}-{b}"));
        let extra: Vec<(&str, &str)> = r.as_deref().map(|r| vec![("range", r)]).unwrap_or_default();
        let res = self.send(reqwest::Method::GET, key, &[], &extra, None).await?;
        Ok(Box::pin(res.bytes_stream().map_err(std::io::Error::other)))
    }

    async fn delete(&self, key: &str) -> anyhow::Result<()> {
        anyhow::ensure!(valid_key(key), "invalid blob key");
        match self.send(reqwest::Method::DELETE, key, &[], &[], None).await {
            Ok(_) => Ok(()),
            Err(e) if e.to_string().contains("404") => Ok(()),
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "GET Object" example from the AWS documentation (Signature Version 4, Authorization header).
    #[test]
    fn sigv4_matches_aws_example() {
        let s = sign(
            "GET",
            "https://examplebucket.s3.amazonaws.com",
            "examplebucket.s3.amazonaws.com",
            "/test.txt",
            &[],
            &[("range", "bytes=0-9")],
            EMPTY_SHA256,
            "us-east-1",
            "AKIAIOSFODNN7EXAMPLE",
            "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            "20130524T000000Z",
        );
        let auth = &s.headers.iter().find(|(k, _)| k == "authorization").unwrap().1;
        assert_eq!(
            auth,
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request, \
             SignedHeaders=host;range;x-amz-content-sha256;x-amz-date, \
             Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
        );
        assert_eq!(s.url, "https://examplebucket.s3.amazonaws.com/test.txt");
    }

    #[test]
    fn hmac_rfc4231_case2() {
        assert_eq!(
            hex::encode(hmac(b"Jefe", b"what do ya want for nothing?")),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn config_validation_and_urls() {
        let mut c = S3Config {
            bucket: "rustmail-drive".into(),
            access_key: "a".into(),
            secret_key: "b".into(),
            path_style: true,
            ..Default::default()
        };
        assert!(c.validate().is_ok());
        let st = S3BlobStore::new(c.clone());
        assert_eq!(st.locate("drive/x").unwrap().2, "/rustmail-drive/drive/x");
        assert_eq!(st.locate("drive/x").unwrap().1, "s3.us-east-1.amazonaws.com");
        c.path_style = false;
        c.endpoint = "http://127.0.0.1:9000".into();
        let st = S3BlobStore::new(c.clone());
        assert_eq!(st.locate("k").unwrap().1, "rustmail-drive.127.0.0.1:9000");
        c.bucket = "Mal_Bucket".into();
        assert!(c.validate().is_err());
    }
}
