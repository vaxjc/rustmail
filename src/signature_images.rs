//! Imágenes de las firmas.
//!
//! - Entrada: PNG, JPEG, GIF o WebP de hasta [`MAX_UPLOAD`] bytes. El tipo se decide por los números
//!   mágicos ([`crate::sniff`]), nunca por lo que diga el cliente: SVG, HTML y lo demás se rechazan.
//! - PNG, JPEG y WebP se decodifican y se vuelven a codificar (quita EXIF/GPS) y, si pasan de
//!   [`MAX_WIDTH`] px de ancho, se reducen. El GIF (puede estar animado y el crate `image` está sin
//!   soporte de GIF) solo se valida: cabecera, dimensiones y tamaño.
//! - La imagen va al almacén de blobs (cifrado en reposo si está activado); en la BD, la clave y sus
//!   datos (`signature_images`, migración 0026). La firma la enlaza con [`url`]
//!   (`/api/mail/signature-images/{id}`), que solo sirve a su dueño.
//! - Al enviar ([`embed`]) las imágenes propias se incrustan en el mensaje como partes inline de un
//!   `multipart/related` con `Content-ID` y el HTML pasa a `cid:`: nunca sale una URL remota (los
//!   clientes bloquean las imágenes remotas y avisarían al remitente de cada apertura).
//! - Limpieza ([`gc`]): al guardar o borrar una firma se borran las imágenes que esa firma dejó de usar
//!   y no usa nada más (otras firmas, borradores, plantillas), y las subidas abandonadas tras [`GRACE`].

use crate::{blob::BlobStore, db::Db, sniff, util};
use base64::Engine;
use image::{codecs::jpeg::JpegEncoder, imageops::FilterType, DynamicImage, ImageFormat, ImageReader, Limits};
use std::{
    collections::{HashMap, HashSet},
    io::Cursor,
    sync::Arc,
};

/// Máximo de cada imagen subida (1 MiB).
pub const MAX_UPLOAD: usize = 1024 * 1024;
/// Lado máximo de la imagen que se acepta.
pub const MAX_INPUT_SIDE: u32 = 4096;
/// Ancho máximo de lo que se guarda: una firma no necesita más.
pub const MAX_WIDTH: u32 = 600;
/// Imágenes por firma.
pub const MAX_PER_SIGNATURE: usize = 10;
/// Suma de las imágenes de una firma (van en cada mensaje).
pub const MAX_SIGNATURE_BYTES: i64 = 2 * 1024 * 1024;
/// Imágenes guardadas por usuario.
pub const MAX_PER_USER: i64 = 100;
/// Una subida que nada usa se borra pasado este tiempo (el editor puede estar abierto sin guardar).
pub const GRACE: i64 = 3600;
/// Ruta con la que la firma enlaza la imagen (relativa a la web de RustMail).
pub const URL_PREFIX: &str = "/api/mail/signature-images/";
const JPEG_QUALITY: u8 = 88;

/// Imagen rechazada: el texto va tal cual al usuario. `unsupported` → 415; `too_large` → 413.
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

/// Imagen lista para guardar.
#[derive(Debug, Clone)]
pub struct Processed {
    pub data: Vec<u8>,
    pub content_type: &'static str,
    pub width: u32,
    pub height: u32,
}

/// Dimensiones de un GIF (pantalla lógica, bytes 6..10, little-endian).
fn gif_size(data: &[u8]) -> Option<(u32, u32)> {
    (data.len() >= 10).then(|| (u16::from_le_bytes([data[6], data[7]]) as u32, u16::from_le_bytes([data[8], data[9]]) as u32))
}

/// Comprueba y normaliza la imagen subida (trabajo de CPU: llamar desde `spawn_blocking`).
pub fn process(data: &[u8]) -> Result<Processed, Invalid> {
    if data.is_empty() {
        return Err(invalid("La imagen está vacía"));
    }
    if data.len() > MAX_UPLOAD {
        return Err(Invalid { msg: "La imagen no puede pasar de 1 MB".into(), unsupported: false, too_large: true });
    }
    let format = match sniff::sniff(data) {
        sniff::Kind::Png => ImageFormat::Png,
        sniff::Kind::Jpeg => ImageFormat::Jpeg,
        sniff::Kind::Webp => ImageFormat::WebP,
        sniff::Kind::Gif => {
            // Sin decodificar: se guarda tal cual (animaciones incluidas) tras validar la cabecera.
            let (w, h) = gif_size(data).filter(|(w, h)| *w > 0 && *h > 0).ok_or_else(|| invalid("No se pudo leer la imagen"))?;
            if w > MAX_INPUT_SIDE || h > MAX_INPUT_SIDE {
                return Err(invalid(format!("La imagen es demasiado grande ({w}×{h})")));
            }
            return Ok(Processed { data: data.to_vec(), content_type: "image/gif", width: w, height: h });
        }
        _ => return Err(Invalid { msg: "Formato no admitido: usa una imagen PNG, JPEG, GIF o WebP".into(), unsupported: true, too_large: false }),
    };
    let (w, h) = ImageReader::with_format(Cursor::new(data), format).into_dimensions().map_err(|_| invalid("No se pudo leer la imagen"))?;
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
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let mut img = reader.decode().map_err(|_| invalid("No se pudo leer la imagen (¿archivo dañado?)"))?;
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
                .map_err(|_| invalid("No se pudo procesar la imagen"))?;
            "image/jpeg"
        }
        // WebP: el codificador del crate es sin pérdida; se guarda en WebP.
        ImageFormat::WebP => {
            DynamicImage::ImageRgba8(img.to_rgba8()).write_to(&mut Cursor::new(&mut buf), ImageFormat::WebP).map_err(|_| invalid("No se pudo procesar la imagen"))?;
            "image/webp"
        }
        _ => {
            let out = if img.color().has_alpha() { DynamicImage::ImageRgba8(img.to_rgba8()) } else { DynamicImage::ImageRgb8(img.to_rgb8()) };
            out.write_to(&mut Cursor::new(&mut buf), ImageFormat::Png).map_err(|_| invalid("No se pudo procesar la imagen"))?;
            "image/png"
        }
    };
    Ok(Processed { data: buf, content_type, width: ow, height: oh })
}

/// Imagen guardada.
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

/// Imagen de `user_id` (la de otro usuario no existe para él).
pub async fn get(db: &Db, user_id: &str, id: &str) -> anyhow::Result<Option<Image>> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {COLS} FROM signature_images WHERE id = ? AND user_id = ?")))
        .bind(id)
        .bind(user_id)
        .fetch_optional(db)
        .await?)
}

pub async fn list(db: &Db, user_id: &str) -> anyhow::Result<Vec<Image>> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {COLS} FROM signature_images WHERE user_id = ? ORDER BY created_at DESC")))
        .bind(user_id)
        .fetch_all(db)
        .await?)
}

pub async fn count(db: &Db, user_id: &str) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar("SELECT COUNT(*) FROM signature_images WHERE user_id = ?").bind(user_id).fetch_one(db).await?)
}

/// Guarda una imagen ya procesada.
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
    sqlx::query("INSERT INTO signature_images (id, user_id, blob_key, content_type, size, width, height, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)")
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

/// Borra la imagen y su blob. `false` si no es de este usuario o no existe.
pub async fn delete(db: &Db, blobs: &Arc<dyn BlobStore>, user_id: &str, id: &str) -> anyhow::Result<bool> {
    let Some(img) = get(db, user_id, id).await? else { return Ok(false) };
    sqlx::query("DELETE FROM signature_images WHERE id = ? AND user_id = ?").bind(id).bind(user_id).execute(db).await?;
    if let Err(e) = blobs.delete(&img.blob_key).await {
        tracing::warn!(error = %e, "no se pudo borrar el blob de una imagen de firma");
    }
    Ok(true)
}

fn is_id_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// Ids de las imágenes de firma que enlaza un HTML (en orden y sin repetir).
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

/// ¿Es `src` exactamente una imagen de firma (`/api/mail/signature-images/{id}`, quizá con `?…`)?
/// Devuelve el id.
pub fn src_id(src: &str) -> Option<&str> {
    let rest = src.trim().strip_prefix(URL_PREFIX)?;
    let end = rest.find(|c: char| !is_id_char(c)).unwrap_or(rest.len());
    let (id, tail) = rest.split_at(end);
    (!id.is_empty() && (tail.is_empty() || tail.starts_with('?') || tail.starts_with('#'))).then_some(id)
}

/// Imágenes de firma que usa un HTML: las de este usuario. Error (texto para el usuario) si alguna no es
/// suya o no existe, o si se pasan los límites por firma.
pub async fn check_signature(db: &Db, user_id: &str, html: &str) -> anyhow::Result<Result<Vec<Image>, String>> {
    let ids = referenced_ids(html);
    if ids.len() > MAX_PER_SIGNATURE {
        return Ok(Err(format!("Una firma puede llevar como mucho {MAX_PER_SIGNATURE} imágenes")));
    }
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        match get(db, user_id, &id).await? {
            Some(img) => out.push(img),
            None => return Ok(Err("La firma usa una imagen que no existe o no es tuya. Vuelve a insertarla.".into())),
        }
    }
    let total: i64 = out.iter().map(|i| i.size).sum();
    if total > MAX_SIGNATURE_BYTES {
        return Ok(Err(format!("Las imágenes de la firma ocupan {:.1} MB; como mucho 2 MB en total", total as f64 / 1048576.0)));
    }
    Ok(Ok(out))
}

/// Convierte las imágenes `data:image/…;base64,…` de un HTML pegado en imágenes guardadas y las
/// sustituye por su URL. Las de otros tipos (SVG, HTML…) se dejan: el saneado las quita.
/// Devuelve el HTML y los ids creados (para limpiarlos si luego falla el guardado).
pub async fn import_data_uris(db: &Db, blobs: &Arc<dyn BlobStore>, user_id: &str, html: &str) -> anyhow::Result<Result<(String, Vec<String>), Invalid>> {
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
        let len = html[data_start..].find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=') || c.is_ascii_whitespace())).unwrap_or(html.len() - data_start);
        let b64: String = html[data_start..data_start + len].chars().filter(|c| !c.is_ascii_whitespace()).collect();
        let new_url = match seen.get(&b64) {
            Some(u) => u.clone(),
            None => {
                if created.len() >= MAX_PER_SIGNATURE {
                    return Ok(Err(invalid(format!("Una firma puede llevar como mucho {MAX_PER_SIGNATURE} imágenes"))));
                }
                if b64.len() > MAX_UPLOAD * 4 / 3 + 8 {
                    return Ok(Err(Invalid { msg: "Una imagen de la firma pasa de 1 MB".into(), unsupported: false, too_large: true }));
                }
                let Ok(bytes) = base64::engine::general_purpose::STANDARD
                    .decode(&b64)
                    .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(b64.trim_end_matches('=')))
                else {
                    return Ok(Err(invalid("Una imagen incrustada en el HTML está dañada")));
                };
                let processed = tokio::task::spawn_blocking(move || process(&bytes)).await?;
                let img = match processed {
                    Ok(p) => p,
                    Err(e) => return Ok(Err(e)),
                };
                if count(db, user_id).await? >= MAX_PER_USER {
                    return Ok(Err(invalid(format!("Tienes demasiadas imágenes de firma (máximo {MAX_PER_USER})"))));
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

/// Imagen incrustada en un mensaje saliente.
#[derive(Debug, Clone)]
pub struct Inline {
    /// Sin `<>`.
    pub content_id: String,
    pub content_type: String,
    pub data: Vec<u8>,
}

/// Cambia en el HTML (ya saneado: atributos entre comillas dobles) cada `src` que apunta a una imagen de
/// firma de `user_id` por `cid:…` y devuelve las partes a incrustar. Las de otro usuario o borradas
/// pierden el `src`: nunca sale una ruta interna de RustMail en un correo.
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
        // Relativa o absoluta a esta misma instalación (`https://host/api/mail/signature-images/…`).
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

/// Borra las imágenes de `user_id` que no usa ninguna firma, borrador ni plantilla y que, o bien están
/// en `removed` (las que acaba de dejar de usar una firma), o bien se subieron hace más de [`GRACE`].
/// Devuelve cuántas se borraron.
pub async fn gc(db: &Db, blobs: &Arc<dyn BlobStore>, user_id: &str, removed: &[String]) -> anyhow::Result<usize> {
    let all: Vec<(String, i64)> = sqlx::query_as("SELECT id, created_at FROM signature_images WHERE user_id = ?").bind(user_id).fetch_all(db).await?;
    if all.is_empty() {
        return Ok(0);
    }
    let mut used: HashSet<String> = HashSet::new();
    let htmls: Vec<String> = sqlx::query_scalar(
        "SELECT html FROM signatures WHERE user_id = ?1
         UNION ALL SELECT COALESCE(html_body, '') FROM drafts WHERE user_id = ?1
         UNION ALL SELECT html FROM templates WHERE user_id = ?1",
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
