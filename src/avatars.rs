//! Fotos de perfil de los usuarios.
//!
//! - Entrada: PNG, JPEG o WebP de hasta [`MAX_UPLOAD`] bytes y [`MAX_INPUT_SIDE`] px por lado. El tipo
//!   se decide por los números mágicos ([`crate::sniff`]), nunca por lo que diga el cliente: SVG, GIF,
//!   HTML y cualquier otra cosa se rechazan.
//! - Se decodifica y se vuelve a codificar en el servidor (crate `image`, Rust puro): recorte cuadrado
//!   centrado, como mucho [`OUTPUT_SIDE`] px, y salida JPEG (o PNG si la imagen tiene transparencia).
//!   Así se quitan los metadatos (EXIF con GPS, perfiles, comentarios) y lo que se sirve es siempre un
//!   mapa de bits limpio que hemos generado nosotros.
//! - El resultado se guarda en el almacén de blobs (`Ingestor::blobs`: el mismo que el correo y Drive,
//!   cifrado en reposo con `EncryptedBlobStore` si está activado). En la BD solo la clave y la versión.
//! - Solo lo ven usuarios con sesión de la instalación (una instalación = una organización): nunca las
//!   páginas públicas (correo protegido, enlaces públicos de Drive) ni los invitados de las reuniones.

use crate::{blob::BlobStore, db::Db, sniff, util};
use image::{codecs::jpeg::JpegEncoder, imageops::FilterType, DynamicImage, ImageFormat, ImageReader, Limits};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{collections::HashMap, io::Cursor, sync::Arc};

/// Máximo de lo que se sube (2 MiB).
pub const MAX_UPLOAD: usize = 2 * 1024 * 1024;
/// Lado máximo de la imagen que se acepta.
pub const MAX_INPUT_SIDE: u32 = 2048;
/// Lado de la imagen que se guarda (si la original es mayor).
pub const OUTPUT_SIDE: u32 = 512;
/// Calidad JPEG de salida.
const JPEG_QUALITY: u8 = 88;

/// Imagen rechazada: el texto va tal cual al usuario. `unsupported` = el tipo no es PNG/JPEG/WebP (415).
#[derive(Debug, thiserror::Error)]
#[error("{msg}")]
pub struct Invalid {
    pub msg: String,
    pub unsupported: bool,
}

fn invalid(msg: impl Into<String>) -> Invalid {
    Invalid { msg: msg.into(), unsupported: false }
}

/// Imagen lista para guardar.
#[derive(Debug, Clone)]
pub struct Processed {
    pub data: Vec<u8>,
    pub content_type: &'static str,
    pub width: u32,
    pub height: u32,
}

/// Comprueba y normaliza la imagen subida (trabajo de CPU: llamar desde `spawn_blocking`).
pub fn process(data: &[u8]) -> Result<Processed, Invalid> {
    if data.is_empty() {
        return Err(invalid("La imagen está vacía"));
    }
    if data.len() > MAX_UPLOAD {
        return Err(invalid("La imagen no puede pasar de 2 MB"));
    }
    let format = match sniff::sniff(data) {
        sniff::Kind::Png => ImageFormat::Png,
        sniff::Kind::Jpeg => ImageFormat::Jpeg,
        sniff::Kind::Webp => ImageFormat::WebP,
        _ => return Err(Invalid { msg: "Formato no admitido: usa una imagen PNG, JPEG o WebP".into(), unsupported: true }),
    };
    let (w, h) = ImageReader::with_format(Cursor::new(data), format)
        .into_dimensions()
        .map_err(|_| invalid("No se pudo leer la imagen"))?;
    if w == 0 || h == 0 {
        return Err(invalid("No se pudo leer la imagen"));
    }
    if w > MAX_INPUT_SIDE || h > MAX_INPUT_SIDE {
        return Err(invalid(format!("La imagen es demasiado grande ({w}×{h}); como mucho {MAX_INPUT_SIDE}×{MAX_INPUT_SIDE} píxeles")));
    }
    let mut reader = ImageReader::with_format(Cursor::new(data), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_INPUT_SIDE);
    limits.max_image_height = Some(MAX_INPUT_SIDE);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let img = reader.decode().map_err(|_| invalid("No se pudo leer la imagen (¿archivo dañado?)"))?;
    // Recorte cuadrado centrado (la web ya lo manda cuadrado; un cliente de la API puede no hacerlo).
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
            .map_err(|_| invalid("No se pudo procesar la imagen"))?;
        "image/png"
    } else {
        JpegEncoder::new_with_quality(&mut buf, JPEG_QUALITY)
            .encode_image(&DynamicImage::ImageRgb8(img.to_rgb8()))
            .map_err(|_| invalid("No se pudo procesar la imagen"))?;
        "image/jpeg"
    };
    Ok(Processed { data: buf, content_type, width: out_side, height: out_side })
}

/// Foto guardada de un usuario.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Avatar {
    pub blob_key: String,
    pub content_type: String,
    pub version: String,
}

/// URL de la foto (con la versión para invalidar cachés).
pub fn url(user_id: &str, version: &str) -> String {
    format!("/api/users/{user_id}/avatar?v={version}")
}

pub async fn get(db: &Db, user_id: &str) -> anyhow::Result<Option<Avatar>> {
    Ok(sqlx::query_as("SELECT blob_key, content_type, version FROM user_avatars WHERE user_id = ?")
        .bind(user_id)
        .fetch_optional(db)
        .await?)
}

/// `avatar_url` de un usuario (o `None`).
pub async fn url_for(db: &Db, user_id: &str) -> anyhow::Result<Option<String>> {
    Ok(get(db, user_id).await?.map(|a| url(user_id, &a.version)))
}

/// Foto de cada usuario que la tiene (una fila por usuario: la tabla es pequeña).
#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    pub user_id: String,
    pub email: String,
    pub avatar_url: String,
}

pub async fn all(db: &Db) -> anyhow::Result<Vec<Entry>> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT a.user_id, u.email, a.version FROM user_avatars a JOIN users u ON u.id = a.user_id WHERE u.disabled = 0 ORDER BY u.email",
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|(user_id, email, v)| Entry { avatar_url: url(&user_id, &v), user_id, email }).collect())
}

/// Mapa `user_id → avatar_url` y `email (minúsculas) → avatar_url`, para añadirlo a listas.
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

/// Guarda (o sustituye) la foto ya procesada. Devuelve la nueva `avatar_url`.
pub async fn set(db: &Db, blobs: &Arc<dyn BlobStore>, user_id: &str, img: Processed) -> anyhow::Result<String> {
    let version = hex::encode(&Sha256::digest(&img.data)[..8]);
    let stored = blobs.put_stream("avatars", crate::blob::once(img.data), MAX_UPLOAD as u64 * 4).await?;
    let old = get(db, user_id).await?;
    sqlx::query(
        "INSERT INTO user_avatars (user_id, blob_key, content_type, version, size, width, height, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)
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
            tracing::warn!(error = %e, "no se pudo borrar la foto de perfil anterior");
        }
    }
    Ok(url(user_id, &version))
}

/// Quita la foto. `false` si no tenía.
pub async fn remove(db: &Db, blobs: &Arc<dyn BlobStore>, user_id: &str) -> anyhow::Result<bool> {
    let Some(old) = get(db, user_id).await? else {
        return Ok(false);
    };
    sqlx::query("DELETE FROM user_avatars WHERE user_id = ?").bind(user_id).execute(db).await?;
    if let Err(e) = blobs.delete(&old.blob_key).await {
        tracing::warn!(error = %e, "no se pudo borrar la foto de perfil");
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
