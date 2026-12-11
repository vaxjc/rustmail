//! Tipo real de un adjunto por sus primeros bytes («números mágicos») frente al que declara el remitente
//! (`Content-Type` y extensión del nombre). Un «factura.pdf» que en realidad es un ejecutable, o un
//! HTML disfrazado de imagen, se marca para avisar en la web y pedir confirmación antes de descargarlo.
//!
//! Tabla propia y pequeña (sin dependencias): PDF, ZIP (y documentos de Office/OpenDocument), OLE
//! (Office antiguo, MSI), PNG, JPEG, GIF, WebP, RAR, 7z, gzip, ejecutables (MZ/PE, ELF, Mach-O),
//! HTML, SVG/XML y scripts con `#!`.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Pdf,
    Zip,
    /// ZIP con estructura de documento de Office moderno u OpenDocument (docx, xlsx, odt…).
    OfficeZip,
    /// Contenedor OLE: .doc/.xls/.ppt antiguos, .msg, .msi.
    Ole,
    Png,
    Jpeg,
    Gif,
    Webp,
    Archive,
    Executable,
    Html,
    Svg,
    Script,
    /// TNEF de Outlook (`winmail.dat`).
    Tnef,
    Unknown,
}

impl Kind {
    /// «es …» en el aviso.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Pdf => "un PDF",
            Kind::Zip => "un archivo ZIP",
            Kind::OfficeZip => "un documento de Office",
            Kind::Ole => "un documento de Office antiguo o un instalador",
            Kind::Png => "una imagen PNG",
            Kind::Jpeg => "una imagen JPEG",
            Kind::Gif => "una imagen GIF",
            Kind::Webp => "una imagen WebP",
            Kind::Archive => "un archivo comprimido",
            Kind::Executable => "un ejecutable",
            Kind::Html => "una página web (HTML)",
            Kind::Svg => "una imagen SVG, que puede llevar código",
            Kind::Script => "un script",
            Kind::Tnef => "un archivo winmail.dat de Outlook",
            Kind::Unknown => "otro tipo de archivo",
        }
    }

    /// «dice …» en el aviso.
    pub fn short(self) -> &'static str {
        match self {
            Kind::Pdf => "PDF",
            Kind::Zip => "ZIP",
            Kind::OfficeZip | Kind::Ole => "documento de Office",
            Kind::Png => "imagen PNG",
            Kind::Jpeg => "imagen JPEG",
            Kind::Gif => "imagen GIF",
            Kind::Webp => "imagen WebP",
            Kind::Archive => "archivo comprimido",
            Kind::Executable => "ejecutable",
            Kind::Html => "página web",
            Kind::Svg => "imagen SVG",
            Kind::Script => "script",
            Kind::Tnef => "winmail.dat",
            Kind::Unknown => "archivo",
        }
    }

    /// Imágenes de mapa de bits: lo único que RustMail sirve en línea.
    pub fn is_safe_image(self) -> bool {
        matches!(self, Kind::Png | Kind::Jpeg | Kind::Gif | Kind::Webp)
    }

    /// Lo que puede ejecutar código al abrirlo (en el equipo o en el navegador).
    pub fn is_active(self) -> bool {
        matches!(self, Kind::Executable | Kind::Html | Kind::Svg | Kind::Script)
    }

    /// Dos tipos que pueden ser el mismo archivo: un .docx es un ZIP, etc.
    fn compatible(self, other: Kind) -> bool {
        self == other || matches!((self, other), (Kind::Zip, Kind::OfficeZip) | (Kind::OfficeZip, Kind::Zip) | (Kind::Svg, Kind::Html) | (Kind::Html, Kind::Svg))
    }
}

fn starts(b: &[u8], p: &[u8]) -> bool {
    b.len() >= p.len() && &b[..p.len()] == p
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w.eq_ignore_ascii_case(needle))
}

/// Tipo por el contenido. `Unknown` si no es nada de la tabla (texto, CSV…).
pub fn sniff(data: &[u8]) -> Kind {
    let head = &data[..data.len().min(4096)];
    if starts(head, b"%PDF-") || contains(&head[..head.len().min(1024)], b"%PDF-") {
        return Kind::Pdf;
    }
    if starts(head, b"PK\x03\x04") || starts(head, b"PK\x05\x06") || starts(head, b"PK\x07\x08") {
        let office = [&b"[Content_Types].xml"[..], b"word/", b"xl/", b"ppt/", b"mimetypeapplication/vnd.oasis"];
        return if office.iter().any(|n| contains(head, n)) { Kind::OfficeZip } else { Kind::Zip };
    }
    if starts(head, b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1") {
        return Kind::Ole;
    }
    if starts(head, b"\x89PNG\r\n\x1a\n") {
        return Kind::Png;
    }
    if starts(head, b"\xFF\xD8\xFF") {
        return Kind::Jpeg;
    }
    if starts(head, b"GIF87a") || starts(head, b"GIF89a") {
        return Kind::Gif;
    }
    if head.len() >= 12 && starts(head, b"RIFF") && &head[8..12] == b"WEBP" {
        return Kind::Webp;
    }
    if starts(head, b"Rar!\x1a\x07") || starts(head, b"7z\xBC\xAF\x27\x1C") || starts(head, b"\x1F\x8B") {
        return Kind::Archive;
    }
    if starts(head, b"\x78\x9F\x3E\x22") {
        return Kind::Tnef;
    }
    let macho: [&[u8]; 4] = [b"\xFE\xED\xFA\xCE", b"\xFE\xED\xFA\xCF", b"\xCE\xFA\xED\xFE", b"\xCF\xFA\xED\xFE"];
    if starts(head, b"MZ") || starts(head, b"\x7FELF") || macho.iter().any(|m| starts(head, m)) || starts(head, b"\xCA\xFE\xBA\xBE") {
        return Kind::Executable;
    }
    if starts(head, b"#!") {
        return Kind::Script;
    }
    // Marcado: tras BOM y espacios, como lo «olfatearía» un navegador.
    let text = head.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(head);
    let lead = text.iter().position(|b| !b.is_ascii_whitespace()).unwrap_or(text.len());
    let text = &text[lead..];
    let first = &text[..text.len().min(1024)];
    if starts(&first.to_ascii_lowercase(), b"<svg") || ((starts(first, b"<?xml") || starts(first, b"<!DOCTYPE svg")) && contains(first, b"<svg")) {
        return Kind::Svg;
    }
    let html_tags: [&[u8]; 8] = [b"<!doctype html", b"<html", b"<head", b"<body", b"<script", b"<iframe", b"<meta", b"<object"];
    let lower = first.to_ascii_lowercase();
    if html_tags.iter().any(|t| starts(&lower, t)) || (starts(first, b"<") && (contains(first, b"<script") || contains(first, b"<html"))) {
        return Kind::Html;
    }
    Kind::Unknown
}

/// Extensión del nombre en minúsculas (`Factura.PDF` → `pdf`).
fn extension(name: &str) -> Option<String> {
    let name = name.trim().trim_end_matches(['.', ' ']);
    let (stem, ext) = name.rsplit_once('.')?;
    (!stem.is_empty() && !ext.is_empty() && ext.len() <= 10).then(|| ext.to_ascii_lowercase())
}

/// Extensiones que ejecutan algo al abrirlas en Windows, macOS o Linux.
const DANGEROUS_EXT: &[&str] = &[
    "exe", "com", "scr", "pif", "bat", "cmd", "msi", "msp", "msix", "appx", "dll", "cpl", "jar", "js", "jse", "vbs", "vbe", "wsf", "wsh",
    "ps1", "psm1", "hta", "lnk", "reg", "inf", "scf", "url", "iso", "img", "vhd", "vhdx", "app", "dmg", "pkg", "command", "sh", "apk",
    "html", "htm", "xhtml", "svg", "shtml", "mht", "mhtml", "xll", "docm", "xlsm", "pptm", "chm", "application", "gadget", "ws",
];

fn kind_of_ext(ext: &str) -> Kind {
    match ext {
        "pdf" => Kind::Pdf,
        "zip" => Kind::Zip,
        "docx" | "xlsx" | "pptx" | "docm" | "xlsm" | "pptm" | "odt" | "ods" | "odp" => Kind::OfficeZip,
        "doc" | "xls" | "ppt" | "msg" | "msi" => Kind::Ole,
        "png" => Kind::Png,
        "jpg" | "jpeg" | "jpe" | "jfif" => Kind::Jpeg,
        "gif" => Kind::Gif,
        "webp" => Kind::Webp,
        "rar" | "7z" | "gz" | "tgz" => Kind::Archive,
        "exe" | "dll" | "scr" | "com" | "pif" | "cpl" => Kind::Executable,
        "html" | "htm" | "xhtml" | "shtml" | "hta" => Kind::Html,
        "svg" => Kind::Svg,
        "sh" | "bat" | "cmd" | "ps1" | "vbs" | "js" | "jse" | "wsf" => Kind::Script,
        "dat" => Kind::Unknown,
        _ => Kind::Unknown,
    }
}

fn kind_of_mime(mime: &str) -> Kind {
    let m = mime.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    match m.as_str() {
        "application/pdf" => Kind::Pdf,
        "application/zip" | "application/x-zip-compressed" => Kind::Zip,
        m if m.starts_with("application/vnd.openxmlformats-officedocument") || m.starts_with("application/vnd.oasis.opendocument") => Kind::OfficeZip,
        "application/msword" | "application/vnd.ms-excel" | "application/vnd.ms-powerpoint" | "application/vnd.ms-outlook" | "application/x-msi" => Kind::Ole,
        "image/png" => Kind::Png,
        "image/jpeg" | "image/jpg" | "image/pjpeg" => Kind::Jpeg,
        "image/gif" => Kind::Gif,
        "image/webp" => Kind::Webp,
        "application/x-rar-compressed" | "application/vnd.rar" | "application/x-7z-compressed" | "application/gzip" | "application/x-gzip" => Kind::Archive,
        "application/x-msdownload" | "application/x-dosexec" | "application/x-executable" | "application/vnd.microsoft.portable-executable" => Kind::Executable,
        "text/html" | "application/xhtml+xml" => Kind::Html,
        "image/svg+xml" => Kind::Svg,
        "application/ms-tnef" | "application/vnd.ms-tnef" => Kind::Tnef,
        "application/javascript" | "text/javascript" | "application/x-sh" | "application/x-shellscript" => Kind::Script,
        _ => Kind::Unknown,
    }
}

/// Resultado para la web (`attachments[].check` en el JSON de la conversación).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Check {
    /// Tipo real por el contenido.
    pub actual: Kind,
    /// Tipo que dice el remitente (por `Content-Type` o, si no lo dice, por la extensión).
    pub declared: Kind,
    /// El contenido no coincide con el tipo o la extensión declarados.
    pub type_mismatch: bool,
    /// Puede ejecutar código o esconde algo: la web pide confirmación antes de descargarlo.
    pub danger: bool,
    /// Aviso listo para mostrar (`None` si no hay nada que decir).
    pub warning: Option<String>,
}

/// Compara contenido, `Content-Type` y nombre de un adjunto.
pub fn check(data: &[u8], content_type: &str, filename: Option<&str>) -> Check {
    let actual = sniff(data);
    let by_mime = kind_of_mime(content_type);
    let ext = filename.and_then(extension);
    let by_ext = ext.as_deref().map(kind_of_ext).unwrap_or(Kind::Unknown);
    let declared = if by_mime != Kind::Unknown { by_mime } else { by_ext };
    let wrong = |d: Kind| d != Kind::Unknown && actual != Kind::Unknown && !d.compatible(actual) && actual != Kind::Tnef;
    let type_mismatch = wrong(by_mime) || wrong(by_ext);
    let dangerous_ext = ext.as_deref().is_some_and(|e| DANGEROUS_EXT.contains(&e)) || declared.is_active();
    // Un ejecutable o un comprimido que se hace pasar por otra cosa es una trampa; una imagen PNG
    // etiquetada como JPEG, no.
    let hiding = type_mismatch && !(actual.is_safe_image() && declared.is_safe_image());
    let danger = actual.is_active() || dangerous_ext || hiding;
    let shown = if wrong(by_ext) { by_ext } else if wrong(by_mime) { by_mime } else { declared };
    let warning = if type_mismatch {
        Some(format!("El contenido de este archivo no coincide con su tipo (dice {}, es {})", shown.short(), actual.label()))
    } else if danger {
        Some("Este tipo de archivo puede ejecutar programas o código al abrirlo. Ábrelo solo si confías en quien te lo envía.".to_string())
    } else if actual == Kind::Tnef || by_mime == Kind::Tnef {
        Some("Archivo winmail.dat de Outlook: RustMail no lo abre; pide al remitente que lo reenvíe como adjunto normal.".to_string())
    } else {
        None
    };
    Check { actual, declared, type_mismatch, danger, warning }
}

/// `Content-Type` con el que se puede servir un adjunto sin que el navegador lo interprete como algo
/// activo: el declarado solo si el contenido es inocuo y coincide; si no, `application/octet-stream`.
pub fn safe_content_type(declared: &str, c: &Check) -> String {
    let ct = declared.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let active = ["html", "svg", "xml", "javascript", "ecmascript", "x-sh", "msdownload"].iter().any(|t| ct.contains(t));
    if ct.is_empty() || active || c.danger || c.type_mismatch || c.actual.is_active() {
        "application/octet-stream".into()
    } else {
        ct
    }
}

/// ¿Se puede servir en línea (`Content-Disposition: inline`)? Solo imágenes de mapa de bits cuyo
/// contenido coincide con el tipo declarado. SVG nunca.
pub fn inline_ok(declared: &str, data: &[u8]) -> bool {
    let d = kind_of_mime(declared);
    d.is_safe_image() && sniff(data) == d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magic_numbers() {
        assert_eq!(sniff(b"%PDF-1.7\n"), Kind::Pdf);
        assert_eq!(sniff(b"PK\x03\x04\x14\0\0\0[Content_Types].xml"), Kind::OfficeZip);
        assert_eq!(sniff(b"PK\x03\x04\x14\0\0\0hola.txt"), Kind::Zip);
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n...."), Kind::Png);
        assert_eq!(sniff(b"\xFF\xD8\xFF\xE0"), Kind::Jpeg);
        assert_eq!(sniff(b"GIF89a"), Kind::Gif);
        assert_eq!(sniff(b"RIFF\0\0\0\0WEBPVP8 "), Kind::Webp);
        assert_eq!(sniff(b"MZ\x90\0"), Kind::Executable);
        assert_eq!(sniff(b"\x7FELF\x02"), Kind::Executable);
        assert_eq!(sniff(b"\xEF\xBB\xBF  <!DOCTYPE html><p>"), Kind::Html);
        assert_eq!(sniff(b"<?xml version=\"1.0\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\"/>"), Kind::Svg);
        assert_eq!(sniff(b"#!/bin/sh\nrm -rf"), Kind::Script);
        assert_eq!(sniff(b"x\x9f>\"\x01"), Kind::Tnef);
        assert_eq!(sniff(b"hola, esto es texto"), Kind::Unknown);
    }

    #[test]
    fn mismatch_and_danger() {
        let c = check(b"MZ\x90\0", "application/pdf", Some("factura.pdf"));
        assert!(c.type_mismatch && c.danger);
        assert_eq!(c.warning.as_deref(), Some("El contenido de este archivo no coincide con su tipo (dice PDF, es un ejecutable)"));
        let c = check(b"%PDF-1.4", "application/pdf", Some("factura.pdf"));
        assert!(!c.type_mismatch && !c.danger && c.warning.is_none());
        // Office moderno es un ZIP: no es una discrepancia.
        let c = check(b"PK\x03\x04[Content_Types].xml", "application/vnd.openxmlformats-officedocument.wordprocessingml.document", Some("a.docx"));
        assert!(!c.type_mismatch && !c.danger);
        // Extensión que miente aunque el tipo sea genérico.
        let c = check(b"PK\x03\x04x", "application/octet-stream", Some("foto.jpg"));
        assert!(c.type_mismatch && c.danger);
        // PNG etiquetado como JPEG: se avisa pero no es peligroso.
        let c = check(b"\x89PNG\r\n\x1a\n", "image/jpeg", Some("foto.jpg"));
        assert!(c.type_mismatch && !c.danger);
        // Doble extensión.
        assert!(check(b"MZ", "application/octet-stream", Some("factura.pdf.exe")).danger);
        assert!(check(b"<svg onload=alert(1)>", "image/svg+xml", Some("logo.svg")).danger);
        assert!(check(b"<html><script>", "image/png", Some("x.png")).type_mismatch);
        assert!(!check(b"x\x9f>\"\x01", "application/ms-tnef", Some("winmail.dat")).danger);
    }

    #[test]
    fn serving() {
        let svg = check(b"<svg/>", "image/svg+xml", Some("a.svg"));
        assert_eq!(safe_content_type("image/svg+xml", &svg), "application/octet-stream");
        let png = check(b"\x89PNG\r\n\x1a\n", "image/png", Some("a.png"));
        assert_eq!(safe_content_type("image/png", &png), "image/png");
        assert!(inline_ok("image/png", b"\x89PNG\r\n\x1a\n"));
        assert!(!inline_ok("image/png", b"<html>"));
        assert!(!inline_ok("image/svg+xml", b"<svg/>"));
    }
}
