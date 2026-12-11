//! Users' profile photos.
//!
//! - Input: PNG, JPEG or WebP up to [`MAX_UPLOAD`] bytes and [`MAX_INPUT_SIDE`] px per side. The type
//!   is decided by the magic numbers ([`crate::sniff`]), never by what the client says: SVG, GIF,
//!   HTML and anything else are rejected.
//! - It's decoded and re-encoded on the server (`image` crate, pure Rust): centered square crop,
//!   at most [`OUTPUT_SIDE`] px, and JPEG output (or PNG if the image has transparency).
//!   This strips metadata (EXIF with GPS, profiles, comments) and what's served is always a
//!   clean bitmap we generated ourselves.
//! - The result is stored in the blob store (`Ingestor::blobs`: the same as mail and Drive,
//!   encrypted at rest with `EncryptedBlobStore` if enabled). Only the key and version in the DB.
//! - Only signed-in users of the installation see them (one installation = one organization): never
//!   public pages (protected mail, Drive public links) or meeting guests.

use crate::{blob::BlobStore, db::Db, sniff, util};
use image::{DynamicImage, ImageFormat, ImageReader, Limits, codecs::jpeg::JpegEncoder, imageops::FilterType};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{collections::HashMap, io::Cursor, sync::Arc};

/// Maximum upload size (2 MiB).
pub const MAX_UPLOAD: usize = 2 * 1024 * 1024;
/// Maximum accepted image side.
pub const MAX_INPUT_SIDE: u32 = 2048;
/// Side of the stored image (if the original is larger).
pub const OUTPUT_SIDE: u32 = 512;
/// Output JPEG quality.
const JPEG_QUALITY: u8 = 88;

/// Rejected image: the text goes to the user as is. `unsupported` = the type isn't PNG/JPEG/WebP (415).
#[derive(Debug, thiserror::Error)]
#[error("{msg}")]
pub struct Invalid {
    pub msg: String,
    pub unsupported: bool,
}

fn invalid(msg: impl Into<String>) -> Invalid {
    Invalid { msg: msg.into(), unsupported: false }
}

/// Image ready to store.
#[derive(Debug, Clone)]
pub struct Processed {
    pub data: Vec<u8>,
    pub content_type: &'static str,
    pub width: u32,
    pub height: u32,
}

/// Checks and normalizes the uploaded image (CPU work: call from `spawn_blocking`).
pub fn process(data: &[u8]) -> Result<Processed, Invalid> {
    if data.is_empty() {
        return Err(invalid("The image is empty"));
    }
    if data.len() > MAX_UPLOAD {
        return Err(invalid("The image can't be larger than 2 MB"));
    }
    let format = match sniff::sniff(data) {
        sniff::Kind::Png => ImageFormat::Png,
        sniff::Kind::Jpeg => ImageFormat::Jpeg,
        sniff::Kind::Webp => ImageFormat::WebP,
        _ => return Err(Invalid { msg: "Unsupported format: use a PNG, JPEG or WebP image".into(), unsupported: true }),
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
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let img = reader.decode().map_err(|_| invalid("Couldn't read the image (damaged file?)"))?;
    // Centered square crop (the web app already sends it square; an API client might not).
    let side = w.min(h);
    let mut img = if w != h { img.crop_imm((w - side) / 2, (h - side) / 2, side, side) } else { img };
    if side > OUTPUT_SIDE {
        img = img.resize_exact(OUTPUT_SIDE, OUTPUT_SIDE, FilterType::Lanczos3);
    }
    let out_side = side.min(OUTPUT_SIDE);
    let transparent = img.color().has_alpha() && img.to_rgba8().pixels().any(|p| p.0[3] < 255);
    let mut buf = Vec::new();
    let content_type = if transparent {
        DynamicImage::ImageRgba8(img.to_rgba8())
            .write_to(&mut Cursor::new(&mut buf), ImageFormat::Png)
            .map_err(|_| invalid("Couldn't process the image"))?;
        "image/png"
    } else {
        JpegEncoder::new_with_quality(&mut buf, JPEG_QUALITY)
            .encode_image(&DynamicImage::ImageRgb8(img.to_rgb8()))
            .map_err(|_| invalid("Couldn't process the image"))?;
        "image/jpeg"
    };
    Ok(Processed { data: buf, content_type, width: out_side, height: out_side })
}

/// A user's stored photo.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Avatar {
    pub blob_key: String,
    pub content_type: String,
    pub version: String,
}

/// Photo URL (with the version to bust caches).
pub fn url(user_id: &str, version: &str) -> String {
    format!("/api/users/{user_id}/avatar?v={version}")
}

pub async fn get(db: &Db, user_id: &str) -> anyhow::Result<Option<Avatar>> {
    Ok(sqlx::query_as("SELECT blob_key, content_type, version FROM user_avatars WHERE user_id = $1")
        .bind(user_id)
        .fetch_optional(db)
        .await?)
}

/// A user's `avatar_url` (or `None`).
pub async fn url_for(db: &Db, user_id: &str) -> anyhow::Result<Option<String>> {
    Ok(get(db, user_id).await?.map(|a| url(user_id, &a.version)))
}

/// Photo of each user who has one (one row per user: the table is small).
#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    pub user_id: String,
    pub email: String,
    pub avatar_url: String,
}

pub async fn all(db: &Db) -> anyhow::Result<Vec<Entry>> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT a.user_id, u.email, a.version FROM user_avatars a JOIN users u ON u.id = a.user_id WHERE u.disabled = FALSE ORDER BY u.email",
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|(user_id, email, v)| Entry { avatar_url: url(&user_id, &v), user_id, email }).collect())
}

/// `user_id → avatar_url` and `email (lowercase) → avatar_url` map, to add to lists.
#[derive(Debug, Default, Clone)]
pub struct Lookup {
    by_id: HashMap<String, String>,
    by_email: HashMap<String, String>,
}

impl Lookup {
    pub async fn load(db: &Db) -> anyhow::Result<Self> {
        let mut l = Self::default();
        for e in all(db).await? {
            l.by_email.insert(e.email.to_ascii_lowercase(), e.avatar_url.clone());
            l.by_id.insert(e.user_id, e.avatar_url);
        }
        Ok(l)
    }

    pub fn by_id(&self, id: &str) -> Option<String> {
        self.by_id.get(id).cloned()
    }

    pub fn by_email(&self, email: &str) -> Option<String> {
        self.by_email.get(&email.trim().to_ascii_lowercase()).cloned()
    }
}

/// Stores (or replaces) the already processed photo. Returns the new `avatar_url`.
pub async fn set(db: &Db, blobs: &Arc<dyn BlobStore>, user_id: &str, img: Processed) -> anyhow::Result<String> {
    let version = hex::encode(&Sha256::digest(&img.data)[..8]);
    let stored = blobs.put_stream("avatars", crate::blob::once(img.data), MAX_UPLOAD as u64 * 4).await?;
    let old = get(db, user_id).await?;
    sqlx::query(
        "INSERT INTO user_avatars (user_id, blob_key, content_type, version, size, width, height, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         ON CONFLICT(user_id) DO UPDATE SET blob_key = excluded.blob_key, content_type = excluded.content_type,
            version = excluded.version, size = excluded.size, width = excluded.width, height = excluded.height,
            updated_at = excluded.updated_at",
    )
    .bind(user_id)
    .bind(&stored.key)
    .bind(img.content_type)
    .bind(&version)
    .bind(stored.size as i64)
    .bind(img.width as i64)
    .bind(img.height as i64)
    .bind(util::now())
    .execute(db)
    .await?;
    if let Some(old) = old.filter(|o| o.blob_key != stored.key) {
        if let Err(e) = blobs.delete(&old.blob_key).await {
            tracing::warn!(error = %e, "could not delete the previous profile photo");
        }
    }
    Ok(url(user_id, &version))
}

/// Removes the photo. `false` if there was none.
pub async fn remove(db: &Db, blobs: &Arc<dyn BlobStore>, user_id: &str) -> anyhow::Result<bool> {
    let Some(old) = get(db, user_id).await? else {
        return Ok(false);
    };
    sqlx::query("DELETE FROM user_avatars WHERE user_id = $1").bind(user_id).execute(db).await?;
    if let Err(e) = blobs.delete(&old.blob_key).await {
        tracing::warn!(error = %e, "could not delete the profile photo");
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32, alpha: u8) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([10, 120, 200, alpha]));
        let mut out = Vec::new();
        DynamicImage::ImageRgba8(img).write_to(&mut Cursor::new(&mut out), ImageFormat::Png).unwrap();
        out
    }

    #[test]
    fn crops_resizes_and_picks_format() {
        let p = process(&png(900, 600, 255)).unwrap();
        assert_eq!((p.width, p.height, p.content_type), (512, 512, "image/jpeg"));
        let p = process(&png(100, 100, 100)).unwrap();
        assert_eq!((p.width, p.content_type), (100, "image/png"));
        assert!(process(&png(2049, 10, 255)).is_err());
        assert!(process(b"<svg xmlns='http://www.w3.org/2000/svg'/>").unwrap_err().unsupported);
        assert!(process(b"GIF89a\x01\x00\x01\x00").unwrap_err().unsupported);
    }
}
