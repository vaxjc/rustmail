//! HTML de correo seguro para mostrar. Se limpia en el servidor y, además, el cliente lo pinta en un
//! iframe con `sandbox` (sin scripts). Dos capas: si una falla, la otra protege.

use std::sync::OnceLock;

fn cleaner() -> &'static ammonia::Builder<'static> {
    static B: OnceLock<ammonia::Builder<'static>> = OnceLock::new();
    B.get_or_init(|| {
        let mut b = ammonia::Builder::default();
        // Atributos de presentación habituales en correos (tablas de maquetación, colores).
        b.add_generic_attributes([
            "style", "align", "valign", "bgcolor", "width", "height", "border", "cellpadding", "cellspacing", "color", "dir",
        ]);
        b.add_tags(["font", "center"]);
        b.add_tag_attributes("font", ["face", "size", "color"]);
        b.set_tag_attribute_value("a", "target", "_blank");
        b.url_schemes(["http", "https", "mailto", "tel", "cid"].into_iter().collect());
        b
    })
}

pub fn clean_email_html(html: &str) -> String {
    cleaner().clean(html).to_string()
}

// ---------- Firmas ----------
//
// Perfil más estricto para el HTML de las firmas (se guarda una vez y va en cada mensaje, a menudo
// pegado de un generador de firmas): la misma lista de etiquetas de ammonia (tablas incluidas; nada de
// script, style, link, iframe, form, object…), sin manejadores de eventos, y además:
// - `style` filtrado por propiedad (colores, fuentes, texto, cajas, bordes, tamaños, alineación) y sin
//   `url()`, `expression()`, `@import`, escapes ni otras funciones que cargan recursos o ejecutan código;
// - `<img src>`: solo imágenes de firma propias (`/api/mail/signature-images/{id}`), `cid:` o http(s)
//   externas (que se avisan: ver [`external_images`]);
// - enlaces: solo http, https, mailto y tel (ni relativos ni `javascript:`).

/// Propiedades CSS permitidas en las firmas (además de las que empiezan por `font-`, `text-`,
/// `padding`, `margin` y `border`).
const SIG_CSS_PROPS: [&str; 20] = [
    "color", "background-color", "font", "width", "height", "max-width", "min-width", "max-height", "min-height", "vertical-align",
    "line-height", "display", "letter-spacing", "word-spacing", "white-space", "list-style-type", "direction", "table-layout", "caption-side", "empty-cells",
];
const SIG_CSS_PREFIXES: [&str; 5] = ["font-", "text-", "padding", "margin", "border"];
const SIG_DISPLAY: [&str; 9] = ["block", "inline", "inline-block", "table", "table-row", "table-cell", "table-row-group", "list-item", "inline-table"];

/// `style` de una firma: solo las declaraciones permitidas (vacío si no queda ninguna).
pub fn filter_signature_css(style: &str) -> String {
    use crate::privacy::content::{css_normalize, css_split, css_value_blocked};
    let norm = css_normalize(style);
    let mut out: Vec<String> = Vec::new();
    for decl in css_split(&norm, b';') {
        let Some((prop, value)) = decl.split_once(':') else { continue };
        let prop = prop.trim().to_ascii_lowercase();
        let value = value.trim();
        if value.is_empty() || !(SIG_CSS_PROPS.contains(&prop.as_str()) || SIG_CSS_PREFIXES.iter().any(|p| prop.starts_with(p))) {
            continue;
        }
        let compact: String = value.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_lowercase();
        if css_value_blocked(&prop, value) || compact.contains("url(") || value.contains(['<', '>', '{', '}', '@']) {
            continue;
        }
        if prop == "display" && !SIG_DISPLAY.contains(&compact.trim_end_matches("!important")) {
            continue;
        }
        out.push(format!("{prop}:{value}"));
    }
    out.join(";")
}

fn sig_img_src(value: &str) -> Option<std::borrow::Cow<'_, str>> {
    let v = value.trim();
    let l = v.to_ascii_lowercase();
    if l.starts_with("cid:") {
        return Some(v.into());
    }
    if crate::signature_images::src_id(v).is_some() {
        return Some(v.into());
    }
    if l.starts_with("https://") || l.starts_with("http://") {
        // Una imagen de firma de esta misma instalación con la URL absoluta: se guarda relativa.
        if let Some(id) = v.find(crate::signature_images::URL_PREFIX).and_then(|p| crate::signature_images::src_id(&v[p..])) {
            return Some(crate::signature_images::url(id).into());
        }
        return Some(v.into());
    }
    None
}

fn signature_cleaner() -> &'static ammonia::Builder<'static> {
    static B: OnceLock<ammonia::Builder<'static>> = OnceLock::new();
    B.get_or_init(|| {
        let mut b = ammonia::Builder::default();
        b.add_generic_attributes(["style", "align", "valign", "bgcolor", "width", "height", "border", "cellpadding", "cellspacing", "color", "dir"]);
        b.add_tags(["font", "center"]);
        b.add_tag_attributes("font", ["face", "size", "color"]);
        b.set_tag_attribute_value("a", "target", "_blank");
        b.url_schemes(["http", "https", "mailto", "tel", "cid"].into_iter().collect());
        b.attribute_filter(|el, attr, value| match (el, attr) {
            (_, "style") => {
                let s = filter_signature_css(value);
                (!s.is_empty()).then(|| s.into())
            }
            ("img", "src") => sig_img_src(value),
            ("a", "href") => {
                let l = value.trim().to_ascii_lowercase();
                ["http://", "https://", "mailto:", "tel:"].iter().any(|s| l.starts_with(s)).then(|| value.into())
            }
            // Otras URL (cite…): nunca relativas.
            (_, "cite") | (_, "longdesc") => {
                let l = value.trim().to_ascii_lowercase();
                (l.starts_with("http://") || l.starts_with("https://")).then(|| value.into())
            }
            _ => Some(value.into()),
        });
        b
    })
}

/// HTML de una firma, saneado con el perfil de firmas (ver arriba).
pub fn clean_signature_html(html: &str) -> String {
    signature_cleaner().clean(html).to_string()
}

/// Imágenes externas (http/https) de un HTML ya saneado: pueden no mostrarse y avisan al remitente.
pub fn external_images(html: &str) -> usize {
    let l = html.to_ascii_lowercase();
    l.match_indices("<img").filter(|(i, _)| {
        let tag = &l[*i..l[*i..].find('>').map(|e| i + e).unwrap_or(l.len())];
        tag.contains("src=\"http://") || tag.contains("src=\"https://")
    })
    .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_dangerous_content() {
        let out = clean_email_html(r#"<p style="color:red" onclick="x()">Hola<script>alert(1)</script></p><a href="javascript:alert(1)">x</a><img src="https://a.test/p.png">"#);
        assert!(out.contains("color:red"));
        assert!(!out.contains("onclick") && !out.contains("<script") && !out.contains("javascript:"));
        assert!(out.contains("https://a.test/p.png"));
    }

    #[test]
    fn signature_profile_strips_dangerous() {
        let dirty = concat!(
            r#"<script>alert(1)</script><style>body{background:url(https://t.test/x)}</style>"#,
            r#"<link rel="stylesheet" href="https://t.test/a.css"><iframe src="https://t.test"></iframe>"#,
            r#"<form action="https://t.test"><input name="p"></form>"#,
            r#"<img src="x" onerror="alert(1)"><img src="javascript:alert(1)"><img src="/api/mail/other">"#,
            r#"<a href="javascript:alert(1)">a</a><a href="/relative">b</a><a href="vbscript:x">c</a>"#,
            r#"<div style="background-image:url(https://t.test/p.png);color:red;width:expression(alert(1));position:fixed;behavior:url(x.htc)">d</div>"#,
            r#"<p style="color:\72 ed;font-family:Arial">e</p><span style="display:none">f</span>"#,
        );
        let out = clean_signature_html(dirty);
        for bad in ["<script", "alert", "<style", "<link", "<iframe", "<form", "<input", "onerror", "javascript:", "vbscript:", "url(", "expression", "position", "behavior", "/relative", "/api/mail/other", "display:none", "t.test"] {
            assert!(!out.contains(bad), "{bad} en {out}");
        }
        assert!(out.contains(r#"<div style="color:red">d</div>"#), "{out}");
        // El escape se resuelve antes de filtrar: color:red sigue siendo válido.
        assert!(out.contains("font-family:Arial"), "{out}");
    }

    #[test]
    fn signature_profile_keeps_tables_styles_and_images() {
        let html = concat!(
            r#"<table cellpadding="0" cellspacing="0" border="0" style="border-collapse:collapse;font-family:Arial,sans-serif"><tbody><tr>"#,
            r#"<td valign="top" style="padding:0 12px 0 0;vertical-align:top;border-right:2px solid #0a7"><img src="/api/mail/signature-images/sgi_01abc" width="80" alt="Logo"></td>"#,
            r#"<td style="padding-left:12px;color:#333;font-size:13px;line-height:1.4;text-align:left;display:table-cell"><strong>Ana Ruiz</strong><br>"#,
            r#"<a href="https://empresa.test" style="color:#0a7;text-decoration:none"><img src="https://cdn.empresa.test/b.png" alt="web"></a> "#,
            r#"<a href="mailto:ana@empresa.test">correo</a> <a href="tel:+34600000000">tel</a><img src="cid:logo@x"></td></tr></tbody></table>"#,
        );
        let out = clean_signature_html(html);
        for good in [
            "<table", "cellpadding=\"0\"", "border-collapse:collapse", "font-family:Arial,sans-serif", "padding:0 12px 0 0", "vertical-align:top",
            "border-right:2px solid #0a7", r#"src="/api/mail/signature-images/sgi_01abc""#, "width=\"80\"", "alt=\"Logo\"", "color:#333", "font-size:13px",
            "line-height:1.4", "display:table-cell", "https://empresa.test", "text-decoration:none", "https://cdn.empresa.test/b.png", "mailto:ana@empresa.test",
            "tel:+34600000000", "cid:logo@x",
        ] {
            assert!(out.contains(good), "falta {good} en {out}");
        }
        assert_eq!(external_images(&out), 1);
        // Imagen propia con URL absoluta → relativa.
        let abs = clean_signature_html(r#"<img src="https://mail.empresa.test/api/mail/signature-images/sgi_9">"#);
        assert_eq!(abs, r#"<img src="/api/mail/signature-images/sgi_9">"#);
    }
}
