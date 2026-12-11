//! Real type of an attachment from its first bytes ("magic numbers") versus the one the sender declares
//! (`Content-Type` and name extension). An "invoice.pdf" that's actually an executable, or
//! HTML disguised as an image, is flagged to warn in the web app and ask for confirmation before downloading it.
//!
//! Small table of our own (no dependencies): PDF, ZIP (and Office/OpenDocument documents), OLE
//! (old Office, MSI), PNG, JPEG, GIF, WebP, RAR, 7z, gzip, executables (MZ/PE, ELF, Mach-O),
//! HTML, SVG/XML and `#!` scripts.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Pdf,
    Zip,
    /// ZIP with the structure of a modern Office or OpenDocument document (docx, xlsx, odt…).
    OfficeZip,
    /// OLE container: old .doc/.xls/.ppt, .msg, .msi.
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
    /// Outlook TNEF (`winmail.dat`).
    Tnef,
    Unknown,
}

impl Kind {
    /// "it's …" in the warning.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Pdf => "a PDF",
            Kind::Zip => "a ZIP file",
            Kind::OfficeZip => "an Office document",
            Kind::Ole => "an old Office document or an installer",
            Kind::Png => "a PNG image",
            Kind::Jpeg => "a JPEG image",
            Kind::Gif => "a GIF image",
            Kind::Webp => "a WebP image",
            Kind::Archive => "a compressed archive",
            Kind::Executable => "an executable",
            Kind::Html => "a web page (HTML)",
            Kind::Svg => "an SVG image, which can contain code",
            Kind::Script => "a script",
            Kind::Tnef => "a winmail.dat (TNEF) file",
            Kind::Unknown => "another type of file",
        }
    }

    /// "says …" in the warning.
    pub fn short(self) -> &'static str {
        match self {
            Kind::Pdf => "PDF",
            Kind::Zip => "ZIP",
            Kind::OfficeZip | Kind::Ole => "Office document",
            Kind::Png => "PNG image",
            Kind::Jpeg => "JPEG image",
            Kind::Gif => "GIF image",
            Kind::Webp => "WebP image",
            Kind::Archive => "compressed archive",
            Kind::Executable => "executable",
            Kind::Html => "web page",
            Kind::Svg => "SVG image",
            Kind::Script => "script",
            Kind::Tnef => "winmail.dat",
            Kind::Unknown => "file",
        }
    }

    /// Bitmap images: the only thing RustMail serves inline.
    pub fn is_safe_image(self) -> bool {
        matches!(self, Kind::Png | Kind::Jpeg | Kind::Gif | Kind::Webp)
    }

    /// What can run code when opened (on the computer or in the browser).
    pub fn is_active(self) -> bool {
        matches!(self, Kind::Executable | Kind::Html | Kind::Svg | Kind::Script)
    }

    /// Two types that can be the same file: a .docx is a ZIP, etc.
    fn compatible(self, other: Kind) -> bool {
        self == other
            || matches!(
                (self, other),
                (Kind::Zip, Kind::OfficeZip) | (Kind::OfficeZip, Kind::Zip) | (Kind::Svg, Kind::Html) | (Kind::Html, Kind::Svg)
            )
    }
}

fn starts(b: &[u8], p: &[u8]) -> bool {
    b.len() >= p.len() && &b[..p.len()] == p
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w.eq_ignore_ascii_case(needle))
}

/// Type by content. `Unknown` if it's nothing in the table (text, CSV…).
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
    // Markup: after BOM and whitespace, as a browser would "sniff" it.
    let text = head.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(head);
    let lead = text.iter().position(|b| !b.is_ascii_whitespace()).unwrap_or(text.len());
    let text = &text[lead..];
    let first = &text[..text.len().min(1024)];
    if starts(&first.to_ascii_lowercase(), b"<svg")
        || ((starts(first, b"<?xml") || starts(first, b"<!DOCTYPE svg")) && contains(first, b"<svg"))
    {
        return Kind::Svg;
    }
    let html_tags: [&[u8]; 8] = [b"<!doctype html", b"<html", b"<head", b"<body", b"<script", b"<iframe", b"<meta", b"<object"];
    let lower = first.to_ascii_lowercase();
    if html_tags.iter().any(|t| starts(&lower, t)) || (starts(first, b"<") && (contains(first, b"<script") || contains(first, b"<html"))) {
        return Kind::Html;
    }
    Kind::Unknown
}

/// Lowercase name extension (`Factura.PDF` → `pdf`).
fn extension(name: &str) -> Option<String> {
    let name = name.trim().trim_end_matches(['.', ' ']);
    let (stem, ext) = name.rsplit_once('.')?;
    (!stem.is_empty() && !ext.is_empty() && ext.len() <= 10).then(|| ext.to_ascii_lowercase())
}

/// Extensions that run something when opened on Windows, macOS or Linux.
const DANGEROUS_EXT: &[&str] = &[
    "exe",
    "com",
    "scr",
    "pif",
    "bat",
    "cmd",
    "msi",
    "msp",
    "msix",
    "appx",
    "dll",
    "cpl",
    "jar",
    "js",
    "jse",
    "vbs",
    "vbe",
    "wsf",
    "wsh",
    "ps1",
    "psm1",
    "hta",
    "lnk",
    "reg",
    "inf",
    "scf",
    "url",
    "iso",
    "img",
    "vhd",
    "vhdx",
    "app",
    "dmg",
    "pkg",
    "command",
    "sh",
    "apk",
    "html",
    "htm",
    "xhtml",
    "svg",
    "shtml",
    "mht",
    "mhtml",
    "xll",
    "docm",
    "xlsm",
    "pptm",
    "chm",
    "application",
    "gadget",
    "ws",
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
        m if m.starts_with("application/vnd.openxmlformats-officedocument") || m.starts_with("application/vnd.oasis.opendocument") => {
            Kind::OfficeZip
        }
        "application/msword"
        | "application/vnd.ms-excel"
        | "application/vnd.ms-powerpoint"
        | "application/vnd.ms-outlook"
        | "application/x-msi" => Kind::Ole,
        "image/png" => Kind::Png,
        "image/jpeg" | "image/jpg" | "image/pjpeg" => Kind::Jpeg,
        "image/gif" => Kind::Gif,
        "image/webp" => Kind::Webp,
        "application/x-rar-compressed"
        | "application/vnd.rar"
        | "application/x-7z-compressed"
        | "application/gzip"
        | "application/x-gzip" => Kind::Archive,
        "application/x-msdownload"
        | "application/x-dosexec"
        | "application/x-executable"
        | "application/vnd.microsoft.portable-executable" => Kind::Executable,
        "text/html" | "application/xhtml+xml" => Kind::Html,
        "image/svg+xml" => Kind::Svg,
        "application/ms-tnef" | "application/vnd.ms-tnef" => Kind::Tnef,
        "application/javascript" | "text/javascript" | "application/x-sh" | "application/x-shellscript" => Kind::Script,
        _ => Kind::Unknown,
    }
}

/// Result for the web app (`attachments[].check` in the conversation JSON).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Check {
    /// Real type by content.
    pub actual: Kind,
    /// Type the sender claims (by `Content-Type` or, if it doesn't say, by the extension).
    pub declared: Kind,
    /// The content doesn't match the declared type or extension.
    pub type_mismatch: bool,
    /// Can run code or hides something: the web app asks for confirmation before downloading it.
    pub danger: bool,
    /// Warning ready to show (`None` if there's nothing to say).
    pub warning: Option<String>,
}

/// Compares an attachment's content, `Content-Type` and name.
pub fn check(data: &[u8], content_type: &str, filename: Option<&str>) -> Check {
    let actual = sniff(data);
    let by_mime = kind_of_mime(content_type);
    let ext = filename.and_then(extension);
    let by_ext = ext.as_deref().map(kind_of_ext).unwrap_or(Kind::Unknown);
    let declared = if by_mime != Kind::Unknown { by_mime } else { by_ext };
    let wrong = |d: Kind| d != Kind::Unknown && actual != Kind::Unknown && !d.compatible(actual) && actual != Kind::Tnef;
    let type_mismatch = wrong(by_mime) || wrong(by_ext);
    let dangerous_ext = ext.as_deref().is_some_and(|e| DANGEROUS_EXT.contains(&e)) || declared.is_active();
    // An executable or an archive posing as something else is a trap; a PNG image
    // labelled as JPEG isn't.
    let hiding = type_mismatch && !(actual.is_safe_image() && declared.is_safe_image());
    let danger = actual.is_active() || dangerous_ext || hiding;
    let shown = if wrong(by_ext) {
        by_ext
    } else if wrong(by_mime) {
        by_mime
    } else {
        declared
    };
    let warning = if type_mismatch {
        Some(format!("This file's content doesn't match its type (it says {}, it's {})", shown.short(), actual.label()))
    } else if danger {
        Some("This type of file can run programs or code when opened. Only open it if you trust the sender.".to_string())
    } else if actual == Kind::Tnef || by_mime == Kind::Tnef {
        Some("winmail.dat (TNEF) file: RustMail doesn't open it; ask the sender to resend it as a normal attachment.".to_string())
    } else {
        None
    };
    Check { actual, declared, type_mismatch, danger, warning }
}

/// `Content-Type` an attachment can be served with without the browser interpreting it as something
/// active: the declared one only if the content is harmless and matches; otherwise `application/octet-stream`.
pub fn safe_content_type(declared: &str, c: &Check) -> String {
    let ct = declared.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let active = ["html", "svg", "xml", "javascript", "ecmascript", "x-sh", "msdownload"].iter().any(|t| ct.contains(t));
    if ct.is_empty() || active || c.danger || c.type_mismatch || c.actual.is_active() { "application/octet-stream".into() } else { ct }
}

/// Can it be served inline (`Content-Disposition: inline`)? Only bitmap images whose
/// content matches the declared type. SVG never.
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
        assert_eq!(c.warning.as_deref(), Some("This file's content doesn't match its type (it says PDF, it's an executable)"));
        let c = check(b"%PDF-1.4", "application/pdf", Some("factura.pdf"));
        assert!(!c.type_mismatch && !c.danger && c.warning.is_none());
        // Modern Office is a ZIP: not a mismatch.
        let c = check(
            b"PK\x03\x04[Content_Types].xml",
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            Some("a.docx"),
        );
        assert!(!c.type_mismatch && !c.danger);
        // Extension that lies even though the type is generic.
        let c = check(b"PK\x03\x04x", "application/octet-stream", Some("foto.jpg"));
        assert!(c.type_mismatch && c.danger);
        // PNG labelled as JPEG: warned but not dangerous.
        let c = check(b"\x89PNG\r\n\x1a\n", "image/jpeg", Some("foto.jpg"));
        assert!(c.type_mismatch && !c.danger);
        // Double extension.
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
