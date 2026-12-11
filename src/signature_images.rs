//! Signature images.
//!
//! - Input: PNG, JPEG, GIF or WebP up to [`MAX_UPLOAD`] bytes. The type is decided by the magic
//!   numbers ([`crate::sniff`]), never by what the client says: SVG, HTML and anything else are rejected.
//! - PNG, JPEG and WebP are decoded and re-encoded (strips EXIF/GPS) and, if wider than
//!   [`MAX_WIDTH`] px, scaled down. GIF (it may be animated and the `image` crate is built without
//!   GIF support) is only validated: header, dimensions and size.
//! - The image goes to the blob store (encrypted at rest if enabled); in the DB, the key and its
//!   data (`signature_images`, migration 0026). The signature links it with [`url`]
//!   (`/api/mail/signature-images/{id}`), which only serves its owner.
//! - On send ([`embed`]) our own images are embedded in the message as inline parts of a
//!   `multipart/related` with `Content-ID` and the HTML switches to `cid:`: a remote URL never goes out (mail
//!   clients block remote images and they would tell the sender about every open).
//! - Cleanup ([`gc`]): when a signature is saved or deleted, images that signature stopped using
//!   and that nothing else uses (other signatures, drafts, templates) are deleted, as are uploads abandoned after [`GRACE`].

use crate::{blob::BlobStore, db::Db, sniff, util};
use base64::Engine;
use image::{DynamicImage, ImageFormat, ImageReader, Limits, codecs::jpeg::JpegEncoder, imageops::FilterType};
use std::{
    collections::{HashMap, HashSet},
    io::Cursor,
    sync::Arc,
};

/// Maximum per uploaded image (1 MiB).
pub const MAX_UPLOAD: usize = 1024 * 1024;
/// Maximum accepted image side.
pub const MAX_INPUT_SIDE: u32 = 4096;
/// Maximum stored width: a signature doesn't need more.
pub const MAX_WIDTH: u32 = 600;
/// Images per signature.
pub const MAX_PER_SIGNATURE: usize = 10;
/// Total size of a signature's images (they go in every message).
pub const MAX_SIGNATURE_BYTES: i64 = 2 * 1024 * 1024;
/// Stored images per user.
pub const MAX_PER_USER: i64 = 100;
/// An upload nothing uses is deleted after this time (the editor may be open without saving).
pub const GRACE: i64 = 3600;
/// Path the signature uses to link the image (relative to the RustMail web app).
pub const URL_PREFIX: &str = "/api/mail/signature-images/";
const JPEG_QUALITY: u8 = 88;

/// Rejected image: the text goes to the user as is. `unsupported` → 415; `too_large` → 413.
#[derive(Debug, thiserror::Error)]
#[error("{msg}")]
pub struct Invalid {
    pub msg: String,
    pub unsupported: bool,
    pub too_large: bool,
}

fn invalid(msg: impl Into<String>) -> Invalid {
    Invalid { msg: msg.into(), unsupported: false, too_large: false }
}

/// Image ready to store.
#[derive(Debug, Clone)]
pub struct Processed {
    pub data: Vec<u8>,
    pub content_type: &'static str,
    pub width: u32,
    pub height: u32,
}

/// GIF dimensions (logical screen, bytes 6..10, little-endian).
fn gif_size(data: &[u8]) -> Option<(u32, u32)> {
    (data.len() >= 10).then(|| (u16::from_le_bytes([data[6], data[7]]) as u32, u16::from_le_bytes([data[8], data[9]]) as u32))
}

/// Checks and normalizes the uploaded image (CPU work: call from `spawn_blocking`).
pub fn process(data: &[u8]) -> Result<Processed, Invalid> {
    if data.is_empty() {
        return Err(invalid("The image is empty"));
    }
    if data.len() > MAX_UPLOAD {
        return Err(Invalid { msg: "The image can't be larger than 1 MB".into(), unsupported: false, too_large: true });
    }
    let format = match sniff::sniff(data) {
        sniff::Kind::Png => ImageFormat::Png,
        sniff::Kind::Jpeg => ImageFormat::Jpeg,
        sniff::Kind::Webp => ImageFormat::WebP,
        sniff::Kind::Gif => {
            // Not decoded: stored as is (animations included) after validating the header.
            let (w, h) = gif_size(data).filter(|(w, h)| *w > 0 && *h > 0).ok_or_else(|| invalid("Couldn't read the image"))?;
            if w > MAX_INPUT_SIDE || h > MAX_INPUT_SIDE {
                return Err(invalid(format!("The image is too large ({w}×{h})")));
            }
            return Ok(Processed { data: data.to_vec(), content_type: "image/gif", width: w, height: h });
        }
        _ => {
            return Err(Invalid {
                msg: "Unsupported format: use a PNG, JPEG, GIF or WebP image".into(),
                unsupported: true,
                too_large: false,
            });
        }
    };
    let (w, h) = ImageReader::with_format(Cursor::new(data), format).into_dimensions().map_err(|_| invalid("Couldn't read the image"))?;
    if w == 0 || h == 0 {
        return Err(invalid("Couldn't read the image"));
    }
    if w > MAX_INPUT_SIDE || h > MAX_INPUT_SIDE {
        return Err(invalid(format!("The image is too large ({w}×{h}); at most {MAX_INPUT_SIDE}×{MAX_INPUT_SIDE} pixels")));
    }
    let mut reader = ImageReader::with_format(Cursor::new(data), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_INPUT_SIDE);
    limits.max_image_height = Some(MAX_INPUT_SIDE);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let mut img = reader.decode().map_err(|_| invalid("Couldn't read the image (damaged file?)"))?;
    if w > MAX_WIDTH {
        let nh = ((h as u64 * MAX_WIDTH as u64) / w as u64).max(1) as u32;
        img = img.resize_exact(MAX_WIDTH, nh, FilterType::Lanczos3);
    }
    let (ow, oh) = (img.width(), img.height());
    let mut buf = Vec::new();
    let content_type = match format {
        ImageFormat::Jpeg => {
            JpegEncoder::new_with_quality(&mut buf, JPEG_QUALITY)
                .encode_image(&DynamicImage::ImageRgb8(img.to_rgb8()))
                .map_err(|_| invalid("Couldn't process the image"))?;
            "image/jpeg"
        }
        // WebP: the crate's encoder is lossless; stored as WebP.
        ImageFormat::WebP => {
            DynamicImage::ImageRgba8(img.to_rgba8())
                .write_to(&mut Cursor::new(&mut buf), ImageFormat::WebP)
                .map_err(|_| invalid("Couldn't process the image"))?;
            "image/webp"
        }
        _ => {
            let out =
                if img.color().has_alpha() { DynamicImage::ImageRgba8(img.to_rgba8()) } else { DynamicImage::ImageRgb8(img.to_rgb8()) };
            out.write_to(&mut Cursor::new(&mut buf), ImageFormat::Png).map_err(|_| invalid("Couldn't process the image"))?;
            "image/png"
        }
    };
    Ok(Processed { data: buf, content_type, width: ow, height: oh })
}

/// Stored image.
#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize)]
pub struct Image {
    pub id: String,
    #[serde(skip)]
    pub blob_key: String,
    pub content_type: String,
    pub size: i64,
    pub width: i64,
    pub height: i64,
    pub created_at: i64,
}

impl Image {
    pub fn json(&self) -> serde_json::Value {
        let mut v = serde_json::to_value(self).unwrap_or_default();
        v["url"] = serde_json::Value::String(url(&self.id));
        v
    }
}

pub fn url(id: &str) -> String {
    format!("{URL_PREFIX}{id}")
}

const COLS: &str = "id, blob_key, content_type, size, width, height, created_at";

/// Image of `user_id` (another user's doesn't exist for them).
pub async fn get(db: &Db, user_id: &str, id: &str) -> anyhow::Result<Option<Image>> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {COLS} FROM signature_images WHERE id = $1 AND user_id = $2")))
        .bind(id)
        .bind(user_id)
        .fetch_optional(db)
        .await?)
}

pub async fn list(db: &Db, user_id: &str) -> anyhow::Result<Vec<Image>> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {COLS} FROM signature_images WHERE user_id = $1 ORDER BY created_at DESC")))
        .bind(user_id)
        .fetch_all(db)
        .await?)
}

pub async fn count(db: &Db, user_id: &str) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar("SELECT COUNT(*) FROM signature_images WHERE user_id = $1").bind(user_id).fetch_one(db).await?)
}

/// Stores an already processed image.
pub async fn insert(db: &Db, blobs: &Arc<dyn BlobStore>, user_id: &str, img: Processed) -> anyhow::Result<Image> {
    let stored = blobs.put_stream("sigimg", crate::blob::once(img.data), MAX_UPLOAD as u64 * 4).await?;
    let image = Image {
        id: util::new_id("sgi"),
        blob_key: stored.key,
        content_type: img.content_type.to_string(),
        size: stored.size as i64,
        width: img.width as i64,
        height: img.height as i64,
        created_at: util::now(),
    };
    sqlx::query("INSERT INTO signature_images (id, user_id, blob_key, content_type, size, width, height, created_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)")
        .bind(&image.id)
        .bind(user_id)
        .bind(&image.blob_key)
        .bind(&image.content_type)
        .bind(image.size)
        .bind(image.width)
        .bind(image.height)
        .bind(image.created_at)
        .execute(db)
        .await?;
    Ok(image)
}

/// Deletes the image and its blob. `false` if it isn't this user's or doesn't exist.
pub async fn delete(db: &Db, blobs: &Arc<dyn BlobStore>, user_id: &str, id: &str) -> anyhow::Result<bool> {
    let Some(img) = get(db, user_id, id).await? else { return Ok(false) };
    sqlx::query("DELETE FROM signature_images WHERE id = $1 AND user_id = $2").bind(id).bind(user_id).execute(db).await?;
    if let Err(e) = blobs.delete(&img.blob_key).await {
        tracing::warn!(error = %e, "could not delete a signature image blob");
    }
    Ok(true)
}

fn is_id_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// Ids of the signature images an HTML links (in order and without repeats).
pub fn referenced_ids(html: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = html;
    while let Some(p) = rest.find(URL_PREFIX) {
        rest = &rest[p + URL_PREFIX.len()..];
        let id: String = rest.chars().take_while(|c| is_id_char(*c)).collect();
        if !id.is_empty() && !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

/// Is `src` exactly a signature image (`/api/mail/signature-images/{id}`, maybe with `?…`)?
/// Returns the id.
pub fn src_id(src: &str) -> Option<&str> {
    let rest = src.trim().strip_prefix(URL_PREFIX)?;
    let end = rest.find(|c: char| !is_id_char(c)).unwrap_or(rest.len());
    let (id, tail) = rest.split_at(end);
    (!id.is_empty() && (tail.is_empty() || tail.starts_with('?') || tail.starts_with('#'))).then_some(id)
}

/// Signature images an HTML uses: this user's. Error (text for the user) if any isn't
/// theirs or doesn't exist, or if the per-signature limits are exceeded.
pub async fn check_signature(db: &Db, user_id: &str, html: &str) -> anyhow::Result<Result<Vec<Image>, String>> {
    let ids = referenced_ids(html);
    if ids.len() > MAX_PER_SIGNATURE {
        return Ok(Err(format!("A signature can have at most {MAX_PER_SIGNATURE} images")));
    }
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        match get(db, user_id, &id).await? {
            Some(img) => out.push(img),
            None => return Ok(Err("The signature uses an image that doesn't exist or isn't yours. Insert it again.".into())),
        }
    }
    let total: i64 = out.iter().map(|i| i.size).sum();
    if total > MAX_SIGNATURE_BYTES {
        return Ok(Err(format!("The signature's images take up {:.1} MB; at most 2 MB in total", total as f64 / 1048576.0)));
    }
    Ok(Ok(out))
}

/// Turns the `data:image/…;base64,…` images of pasted HTML into stored images and
/// replaces them with their URL. Other types (SVG, HTML…) are left alone: sanitization removes them.
/// Returns the HTML and the created ids (to clean them up if saving fails later).
pub async fn import_data_uris(
    db: &Db,
    blobs: &Arc<dyn BlobStore>,
    user_id: &str,
    html: &str,
) -> anyhow::Result<Result<(String, Vec<String>), Invalid>> {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len().min(256 * 1024));
    let mut created: Vec<String> = Vec::new();
    let mut seen: HashMap<String, String> = HashMap::new();
    let mut i = 0;
    while let Some(rel) = lower[i..].find("data:image/") {
        let start = i + rel;
        let after = &lower[start + "data:image/".len()..];
        let Some(semi) = after.find(";base64,") else {
            out.push_str(&html[i..start + 1]);
            i = start + 1;
            continue;
        };
        let kind = &after[..semi];
        if !matches!(kind, "png" | "jpeg" | "jpg" | "gif" | "webp") {
            out.push_str(&html[i..start + 1]);
            i = start + 1;
            continue;
        }
        let data_start = start + "data:image/".len() + semi + ";base64,".len();
        let len = html[data_start..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=') || c.is_ascii_whitespace()))
            .unwrap_or(html.len() - data_start);
        let b64: String = html[data_start..data_start + len].chars().filter(|c| !c.is_ascii_whitespace()).collect();
        let new_url = match seen.get(&b64) {
            Some(u) => u.clone(),
            None => {
                if created.len() >= MAX_PER_SIGNATURE {
                    return Ok(Err(invalid(format!("A signature can have at most {MAX_PER_SIGNATURE} images"))));
                }
                if b64.len() > MAX_UPLOAD * 4 / 3 + 8 {
                    return Ok(Err(Invalid { msg: "A signature image is larger than 1 MB".into(), unsupported: false, too_large: true }));
                }
                let Ok(bytes) = base64::engine::general_purpose::STANDARD
                    .decode(&b64)
                    .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(b64.trim_end_matches('=')))
                else {
                    return Ok(Err(invalid("An image embedded in the HTML is damaged")));
                };
                let processed = tokio::task::spawn_blocking(move || process(&bytes)).await?;
                let img = match processed {
                    Ok(p) => p,
                    Err(e) => return Ok(Err(e)),
                };
                if count(db, user_id).await? >= MAX_PER_USER {
                    return Ok(Err(invalid(format!("You have too many signature images (at most {MAX_PER_USER})"))));
                }
                let saved = insert(db, blobs, user_id, img).await?;
                created.push(saved.id.clone());
                let u = url(&saved.id);
                seen.insert(b64, u.clone());
                u
            }
        };
        out.push_str(&html[i..start]);
        out.push_str(&new_url);
        i = data_start + len;
    }
    out.push_str(&html[i..]);
    Ok(Ok((out, created)))
}

/// Image embedded in an outgoing message.
#[derive(Debug, Clone)]
pub struct Inline {
    /// Without `<>`.
    pub content_id: String,
    pub content_type: String,
    pub data: Vec<u8>,
}

/// Replaces in the HTML (already sanitized: attributes in double quotes) each `src` pointing to a
/// signature image of `user_id` with `cid:…` and returns the parts to embed. Another user's or deleted ones
/// lose their `src`: an internal RustMail path never goes out in an email.
pub async fn embed(db: &Db, blobs: &Arc<dyn BlobStore>, user_id: &str, html: &str, domain: &str) -> anyhow::Result<(String, Vec<Inline>)> {
    if !html.contains(URL_PREFIX) {
        return Ok((html.to_string(), Vec::new()));
    }
    let mut parts: Vec<Inline> = Vec::new();
    let mut by_id: HashMap<String, Option<String>> = HashMap::new();
    let mut out = String::with_capacity(html.len());
    let mut i = 0;
    while let Some(rel) = html[i..].find("src=\"") {
        let vstart = i + rel + 5;
        let Some(vlen) = html[vstart..].find('"') else { break };
        let value = &html[vstart..vstart + vlen];
        out.push_str(&html[i..vstart]);
        // Relative or absolute to this same installation (`https://host/api/mail/signature-images/…`).
        let id = src_id(value).or_else(|| value.find(URL_PREFIX).and_then(|p| src_id(&value[p..])).filter(|_| value.starts_with("http")));
        match id {
            Some(id) => {
                let cid = match by_id.get(id) {
                    Some(c) => c.clone(),
                    None => {
                        let c = match get(db, user_id, id).await? {
                            Some(img) => {
                                let data = blobs.get(&img.blob_key).await?;
                                let cid = format!("{}.{}@{}", id, ulid::Ulid::generate().to_string().to_lowercase(), domain);
                                parts.push(Inline { content_id: cid.clone(), content_type: img.content_type.clone(), data });
                                Some(cid)
                            }
                            None => None,
                        };
                        by_id.insert(id.to_string(), c.clone());
                        c
                    }
                };
                if let Some(c) = cid {
                    out.push_str("cid:");
                    out.push_str(&c);
                }
            }
            None => out.push_str(value),
        }
        i = vstart + vlen;
    }
    out.push_str(&html[i..]);
    Ok((out, parts))
}

/// Deletes `user_id`'s images that no signature, draft or template uses and that are either
/// in `removed` (those a signature just stopped using) or were uploaded more than [`GRACE`] ago.
/// Returns how many were deleted.
pub async fn gc(db: &Db, blobs: &Arc<dyn BlobStore>, user_id: &str, removed: &[String]) -> anyhow::Result<usize> {
    let all: Vec<(String, i64)> =
        sqlx::query_as("SELECT id, created_at FROM signature_images WHERE user_id = $1").bind(user_id).fetch_all(db).await?;
    if all.is_empty() {
        return Ok(0);
    }
    let mut used: HashSet<String> = HashSet::new();
    let htmls: Vec<String> = sqlx::query_scalar(
        "SELECT html FROM signatures WHERE user_id = $1
         UNION ALL SELECT COALESCE(html_body, '') FROM drafts WHERE user_id = $1
         UNION ALL SELECT html FROM templates WHERE user_id = $1",
    )
    .bind(user_id)
    .fetch_all(db)
    .await?;
    for h in &htmls {
        used.extend(referenced_ids(h));
    }
    let cutoff = util::now() - GRACE;
    let mut n = 0;
    for (id, created) in all {
        if used.contains(&id) || !(removed.contains(&id) || created < cutoff) {
            continue;
        }
        if delete(db, blobs, user_id, &id).await? {
            n += 1;
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([10, 120, 200, 255]));
        let mut out = Vec::new();
        DynamicImage::ImageRgba8(img).write_to(&mut Cursor::new(&mut out), ImageFormat::Png).unwrap();
        out
    }

    #[test]
    fn validates_and_downscales() {
        let p = process(&png(1200, 300)).unwrap();
        assert_eq!((p.width, p.height, p.content_type), (600, 150, "image/png"));
        let p = process(&png(80, 40)).unwrap();
        assert_eq!((p.width, p.height), (80, 40));
        let gif = b"GIF89a\x10\x00\x08\x00\x80\x00\x00\xff\xff\xff\x00\x00\x00!\xf9\x04\x00\x00\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;";
        let p = process(gif).unwrap();
        assert_eq!((p.width, p.height, p.content_type), (16, 8, "image/gif"));
        assert!(process(b"<svg xmlns='http://www.w3.org/2000/svg'/>").unwrap_err().unsupported);
        assert!(process(b"<html><script>x</script></html>").unwrap_err().unsupported);
        let mut big = png(10, 10);
        big.resize(MAX_UPLOAD + 1, 0);
        assert!(process(&big).unwrap_err().too_large);
    }

    #[test]
    fn ids_in_html() {
        let h = r#"<img src="/api/mail/signature-images/sgi_01a"><a href="x"><img src="/api/mail/signature-images/sgi_02b?v=1"></a><img src="/api/mail/signature-images/sgi_01a">"#;
        assert_eq!(referenced_ids(h), vec!["sgi_01a", "sgi_02b"]);
        assert_eq!(src_id("/api/mail/signature-images/sgi_9"), Some("sgi_9"));
        assert_eq!(src_id("/api/mail/signature-images/sgi_9/../x"), None);
        assert_eq!(src_id("/api/mail/other"), None);
    }
}
