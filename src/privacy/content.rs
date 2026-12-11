//! Segunda pasada sobre el HTML que ya limpió `ammonia` (ver `crate::sanitize`):
//!
//! - quita los rastreadores: imágenes de 1×1 u ocultas y las de dominios/rutas de la lista curada;
//! - las demás imágenes remotas (`src`, `srcset`, `url()` en `style`, atributo `background`) pasan
//!   por el proxy de RustMail o, si el usuario no quiere cargarlas, se quitan;
//! - los enlaces pierden los parámetros de seguimiento y siempre llevan `rel="noopener noreferrer"`;
//! - las URL relativas (que apuntarían a RustMail) se quitan de imágenes y enlaces.
//!
//! La salida de `ammonia` es HTML serializado por html5ever: comillas dobles en los atributos,
//! `<` escapado en el texto y sin comentarios ni `<style>`. Eso permite un recorrido sencillo por
//! etiquetas sin volver a construir el árbol.

use super::{links, trackers};
use serde::Serialize;
use std::collections::BTreeSet;

pub struct Options<'a> {
    /// Cargar las imágenes remotas (a través del proxy). Si es `false`, se quitan.
    pub load_images: bool,
    /// Convierte una URL remota absoluta en la URL del proxy.
    pub proxy: &'a dyn Fn(&str) -> String,
}

#[derive(Debug, Default, Clone, Serialize, PartialEq, Eq)]
pub struct Report {
    /// Rastreadores quitados (píxeles y recursos de la lista).
    pub trackers: usize,
    /// Dominios de esos rastreadores.
    pub tracker_domains: Vec<String>,
    /// Imágenes remotas legítimas (cargadas por el proxy o bloqueadas).
    pub remote_images: usize,
    /// Hay imágenes remotas que no se han cargado.
    pub images_blocked: bool,
    /// Enlaces a los que se quitaron parámetros de seguimiento.
    pub links_cleaned: usize,
}

struct Ctx<'a, 'b> {
    opts: &'a Options<'b>,
    trackers: usize,
    domains: BTreeSet<String>,
    remote: usize,
    links: usize,
}

pub fn process(html: &str, opts: &Options) -> (String, Report) {
    let mut cx = Ctx { opts, trackers: 0, domains: BTreeSet::new(), remote: 0, links: 0 };
    let mut out = String::with_capacity(html.len() + 64);
    let mut i = 0;
    while let Some(rel) = html[i..].find('<') {
        let start = i + rel;
        out.push_str(&html[i..start]);
        let Some(end) = tag_end(html, start) else {
            // Etiqueta sin cerrar: se trata como texto.
            out.push_str(&escape_text(&html[start..]));
            i = html.len();
            break;
        };
        let tag = &html[start..end];
        if tag.starts_with("</") || tag.starts_with("<!") {
            out.push_str(tag);
        } else if let Some(t) = parse_tag(tag) {
            if let Some(s) = rewrite(&mut cx, t) {
                out.push_str(&s);
            }
        } else {
            out.push_str(&escape_text(tag));
        }
        i = end;
    }
    out.push_str(&html[i..]);
    let report = Report {
        trackers: cx.trackers,
        tracker_domains: cx.domains.into_iter().collect(),
        remote_images: cx.remote,
        images_blocked: cx.remote > 0 && !opts.load_images,
        links_cleaned: cx.links,
    };
    (out, report)
}

/// Índice justo después del `>` que cierra la etiqueta que empieza en `start`, respetando comillas.
fn tag_end(html: &str, start: usize) -> Option<usize> {
    let b = html.as_bytes();
    let mut quote: Option<u8> = None;
    for (k, &c) in b.iter().enumerate().skip(start + 1) {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == b'"' || c == b'\'' => quote = Some(c),
            None if c == b'>' => return Some(k + 1),
            None => {}
        }
    }
    None
}

struct Tag {
    name: String,
    attrs: Vec<(String, String)>,
    self_closing: bool,
}

fn parse_tag(tag: &str) -> Option<Tag> {
    let inner = tag.strip_prefix('<')?.strip_suffix('>')?;
    let (inner, self_closing) = match inner.strip_suffix('/') {
        Some(s) => (s, true),
        None => (inner, false),
    };
    let name_end = inner.find(|c: char| c.is_whitespace() || c == '/').unwrap_or(inner.len());
    let name = inner[..name_end].to_ascii_lowercase();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    let mut attrs = Vec::new();
    let s = inner[name_end..].as_bytes();
    let rest = &inner[name_end..];
    let mut k = 0;
    while k < s.len() {
        while k < s.len() && (s[k].is_ascii_whitespace() || s[k] == b'/') {
            k += 1;
        }
        if k >= s.len() {
            break;
        }
        let n0 = k;
        while k < s.len() && !s[k].is_ascii_whitespace() && s[k] != b'=' && s[k] != b'/' {
            k += 1;
        }
        let aname = rest[n0..k].to_ascii_lowercase();
        while k < s.len() && s[k].is_ascii_whitespace() {
            k += 1;
        }
        let mut value = String::new();
        if k < s.len() && s[k] == b'=' {
            k += 1;
            while k < s.len() && s[k].is_ascii_whitespace() {
                k += 1;
            }
            if k < s.len() && (s[k] == b'"' || s[k] == b'\'') {
                let q = s[k];
                k += 1;
                let v0 = k;
                while k < s.len() && s[k] != q {
                    k += 1;
                }
                value = decode_entities(&rest[v0..k]);
                k += 1;
            } else {
                let v0 = k;
                while k < s.len() && !s[k].is_ascii_whitespace() {
                    k += 1;
                }
                value = decode_entities(&rest[v0..k]);
            }
        }
        if !aname.is_empty() {
            attrs.push((aname, value));
        }
    }
    Some(Tag { name, attrs, self_closing })
}

fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]);
        rest = &rest[p..];
        let end = rest[1..].find(';').map(|e| e + 1).filter(|e| *e <= 10);
        let decoded = end.and_then(|e| {
            let ent = &rest[1..e];
            let c = match ent {
                "amp" => Some('&'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "nbsp" => Some('\u{a0}'),
                _ => ent
                    .strip_prefix("#x")
                    .or_else(|| ent.strip_prefix("#X"))
                    .and_then(|h| u32::from_str_radix(h, 16).ok())
                    .or_else(|| ent.strip_prefix('#').and_then(|d| d.parse().ok()))
                    .and_then(char::from_u32),
            }?;
            Some((c, e + 1))
        });
        match decoded {
            Some((c, len)) => {
                out.push(c);
                rest = &rest[len..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn escape_attr(s: &str) -> String {
    s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
}

fn escape_text(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// `http(s)://` o `//`: se cargaría desde fuera.
fn is_remote(url: &str) -> bool {
    let l = url.trim_start().to_ascii_lowercase();
    l.starts_with("http://") || l.starts_with("https://") || l.starts_with("//")
}

/// URL absoluta: las de protocolo relativo (`//host/x`) se tratan como https.
fn absolute(url: &str) -> String {
    let u = url.trim();
    if u.starts_with("//") { format!("https:{u}") } else { u.to_string() }
}

/// Esquemas que no salen de RustMail ni del navegador.
fn is_inline(url: &str) -> bool {
    is_inline_image(url)
}

/// `cid:` (parte del propio correo) o `data:image/…`. Un `data:` de otro tipo (HTML, script) nunca.
fn is_inline_image(url: &str) -> bool {
    let l: String = url.trim_start().chars().filter(|c| !c.is_ascii_whitespace()).take(16).collect::<String>().to_ascii_lowercase();
    l.starts_with("data:image/") || l.starts_with("cid:")
}

/// CSS en línea tal como lo interpreta el navegador: sin comentarios `/* */` y con los escapes resueltos
/// (`\75 rl(` → `url(`, `\u` → `u`, `\` + salto de línea → nada). Lo que queda no lleva `\`
/// (si un escape produce otra barra, la declaración se descarta en `css_value_blocked`).
pub(crate) fn css_normalize(style: &str) -> String {
    let c: Vec<char> = style.chars().collect();
    let mut out = String::with_capacity(style.len());
    let mut quote: Option<char> = None;
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch == '\\' {
            i += 1;
            let hex: String = c[i..].iter().take(6).take_while(|h| h.is_ascii_hexdigit()).collect();
            if !hex.is_empty() {
                i += hex.len();
                let v = u32::from_str_radix(&hex, 16).unwrap_or(0xFFFD);
                out.push(char::from_u32(v).filter(|ch| *ch != '\0').unwrap_or('\u{FFFD}'));
                // Un espacio tras el escape hexadecimal forma parte de él.
                if i < c.len() && c[i].is_whitespace() {
                    i += 1;
                }
            } else if i < c.len() {
                if c[i] != '\n' && c[i] != '\r' && c[i] != '\u{c}' {
                    out.push(c[i]);
                }
                i += 1;
            }
            continue;
        }
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => {}
            None if ch == '"' || ch == '\'' => quote = Some(ch),
            None if ch == '/' && c.get(i + 1) == Some(&'*') => {
                // Comentario: fuera (el navegador lo trata como nada).
                let rest: String = c[i + 2..].iter().collect();
                let skip = rest.find("*/").map(|e| rest[..e].chars().count() + 4).unwrap_or(c.len() - i);
                i += skip;
                continue;
            }
            None => {}
        }
        out.push(ch);
        i += 1;
    }
    out
}

/// Parte por `sep` fuera de comillas y paréntesis (un `data:image/png;base64,…` lleva `;`).
pub(crate) fn css_split(s: &str, sep: u8) -> Vec<&str> {
    let b = s.as_bytes();
    let (mut depth, mut quote, mut last) = (0i32, None::<u8>, 0);
    let mut parts = Vec::new();
    for (k, &ch) in b.iter().enumerate() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => {}
            None => match ch {
                b'"' | b'\'' => quote = Some(ch),
                b'(' => depth += 1,
                b')' => depth = (depth - 1).max(0),
                c if c == sep && depth == 0 => {
                    parts.push(&s[last..k]);
                    last = k + 1;
                }
                _ => {}
            },
        }
    }
    parts.push(&s[last..]);
    parts.into_iter().filter(|p| !p.trim().is_empty()).collect()
}

/// Declaraciones que no se dejan pasar: cargan recursos sin `url()`, ejecutan código o esconden algo.
pub(crate) fn css_value_blocked(prop: &str, value: &str) -> bool {
    const FUNCS: [&str; 10] = ["expression(", "image-set(", "image(", "element(", "cross-fade(", "src(", "var(", "attr(", "paint(", "env("];
    const WORDS: [&str; 4] = ["javascript:", "vbscript:", "@import", "-moz-binding"];
    if matches!(prop, "behavior" | "-moz-binding" | "-ms-behavior") {
        return true;
    }
    let v: String = value.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_lowercase();
    value.contains('\\') || value.chars().any(|c| c.is_control() && c != '\t' && c != '\n' && c != '\r') || FUNCS.iter().any(|f| v.contains(f)) || WORDS.iter().any(|w| v.contains(w))
}

fn num(v: Option<&str>) -> Option<f64> {
    let v = v?.trim().trim_end_matches("px").trim();
    v.parse::<f64>().ok()
}

fn style_decls(style: &str) -> Vec<(String, String)> {
    style
        .split(';')
        .filter_map(|d| d.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_ascii_lowercase().replace("!important", "").trim().to_string()))
        .collect()
}

/// Imagen invisible o de 1×1: típico píxel de seguimiento.
fn is_pixel(attrs: &[(String, String)]) -> bool {
    let get = |n: &str| attrs.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str());
    let (w, h) = (num(get("width")), num(get("height")));
    if matches!(w, Some(x) if x <= 0.0) || matches!(h, Some(x) if x <= 0.0) {
        return true;
    }
    if matches!((w, h), (Some(a), Some(b)) if a <= 1.0 && b <= 1.0) {
        return true;
    }
    let decls = style_decls(get("style").unwrap_or(""));
    let sv = |n: &str| decls.iter().rev().find(|(k, _)| k == n).map(|(_, v)| v.as_str());
    if sv("display") == Some("none") || sv("visibility") == Some("hidden") || matches!(num(sv("opacity")), Some(o) if o <= 0.01) {
        return true;
    }
    let (sw, sh) = (num(sv("width")).or(num(sv("max-width"))), num(sv("height")).or(num(sv("max-height"))));
    matches!(sw, Some(x) if x <= 0.0) || matches!(sh, Some(x) if x <= 0.0) || matches!((sw, sh), (Some(a), Some(b)) if a <= 1.0 && b <= 1.0)
}

impl Ctx<'_, '_> {
    fn tracker(&mut self, url: &str) {
        self.trackers += 1;
        if let Some((host, _)) = trackers::split_url(&absolute(url)) {
            self.domains.insert(host);
        }
    }

    /// Recurso remoto legítimo: URL del proxy, o `None` si no se cargan imágenes.
    fn resource(&mut self, url: &str) -> Option<String> {
        self.remote += 1;
        self.opts.load_images.then(|| (self.opts.proxy)(&absolute(url)))
    }

    /// Reescribe el CSS en línea. Antes se normaliza como lo leería el navegador (sin comentarios y con
    /// los escapes `\75 rl(` resueltos) para que nada se cuele sin pasar por aquí; se quitan las
    /// declaraciones con funciones que cargan recursos sin `url()` (`image-set("…")`, `src()`…) o que
    /// ejecutan algo (`expression()`, `-moz-binding`, `behavior`), y cada `url()` remoto va al proxy.
    fn css(&mut self, style: &str) -> String {
        let norm = css_normalize(style);
        let mut out: Vec<String> = Vec::new();
        for decl in css_split(&norm, b';') {
            let Some((prop, value)) = decl.split_once(':') else { continue };
            let p = prop.trim().to_ascii_lowercase();
            let valid_prop = !p.is_empty() && !p.starts_with("--") && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
            if !valid_prop || css_value_blocked(&p, value) {
                continue;
            }
            out.push(format!("{prop}:{}", self.css_urls(value)));
        }
        out.join(";")
    }

    /// Reescribe los `url(...)` de un valor CSS ya normalizado.
    fn css_urls(&mut self, style: &str) -> String {
        let lower = style.to_ascii_lowercase();
        let mut out = String::with_capacity(style.len());
        let mut i = 0;
        while let Some(rel) = lower[i..].find("url(") {
            let start = i + rel;
            out.push_str(&style[i..start]);
            let body_start = start + 4;
            // Cierre: el primer `)` fuera de comillas.
            let b = style.as_bytes();
            let mut k = body_start;
            let mut quote: Option<u8> = None;
            while k < b.len() {
                match (quote, b[k]) {
                    (Some(q), c) if c == q => quote = None,
                    (None, b'"') | (None, b'\'') => quote = Some(b[k]),
                    (None, b')') => break,
                    _ => {}
                }
                k += 1;
            }
            let raw = &style[body_start..k.min(style.len())];
            let url = raw.trim().trim_matches(|c| c == '"' || c == '\'').trim().to_string();
            let replacement = if is_inline_image(&url) {
                format!("url({raw})")
            } else if !is_remote(&url) {
                // Relativa (apuntaría a RustMail), `data:` que no es imagen o un esquema raro: fuera.
                "none".to_string()
            } else if trackers::list().match_url(&absolute(&url)).is_some() {
                self.tracker(&url);
                "none".to_string()
            } else {
                match self.resource(&url) {
                    Some(p) => format!("url({p})"),
                    None => "none".to_string(),
                }
            };
            out.push_str(&replacement);
            i = (k + 1).min(style.len());
        }
        out.push_str(&style[i..]);
        out
    }

    fn srcset(&mut self, v: &str) -> Option<String> {
        let mut parts = Vec::new();
        for cand in v.split(',') {
            let cand = cand.trim();
            let (url, desc) = cand.split_once(char::is_whitespace).unwrap_or((cand, ""));
            if url.is_empty() {
                continue;
            }
            if is_inline(url) {
                parts.push(cand.to_string());
            } else if is_remote(url) {
                if trackers::list().match_url(&absolute(url)).is_some() {
                    self.tracker(url);
                } else if self.opts.load_images {
                    parts.push(format!("{} {}", (self.opts.proxy)(&absolute(url)), desc.trim()).trim().to_string());
                }
            }
        }
        (!parts.is_empty()).then(|| parts.join(", "))
    }
}

/// Reescribe una etiqueta de apertura. `None` = se elimina (rastreador).
fn rewrite(cx: &mut Ctx, mut t: Tag) -> Option<String> {
    if t.name == "img" {
        let src = t.attrs.iter().find(|(k, _)| k == "src").map(|(_, v)| v.clone());
        if let Some(src) = &src {
            if is_remote(src) && (is_pixel(&t.attrs) || trackers::list().match_url(&absolute(src)).is_some()) {
                cx.tracker(src);
                return None;
            }
        }
    }
    let mut attrs = Vec::with_capacity(t.attrs.len());
    for (k, v) in std::mem::take(&mut t.attrs) {
        let nv = match (t.name.as_str(), k.as_str()) {
            ("img", "src") => {
                if is_inline(&v) {
                    Some(v)
                } else if is_remote(&v) {
                    cx.resource(&v)
                } else {
                    None
                }
            }
            (_, "srcset") => cx.srcset(&v),
            (_, "background") => {
                if is_inline(&v) {
                    Some(v)
                } else if !is_remote(&v) {
                    None
                } else if trackers::list().match_url(&absolute(&v)).is_some() {
                    cx.tracker(&v);
                    None
                } else {
                    cx.resource(&v)
                }
            }
            (_, "style") => Some(cx.css(&v)),
            ("a", "href") => {
                let l = v.trim_start().to_ascii_lowercase();
                if l.starts_with("http://") || l.starts_with("https://") {
                    let (clean, n) = links::strip_tracking_params(&v);
                    if n > 0 {
                        cx.links += 1;
                    }
                    Some(clean)
                } else if l.starts_with("mailto:") || l.starts_with("tel:") || l.starts_with('#') {
                    Some(v)
                } else {
                    // Relativos u otros esquemas: un enlace de un correo no debe llevar a RustMail.
                    None
                }
            }
            ("a", "rel") => None,
            _ => Some(v),
        };
        if let Some(nv) = nv {
            attrs.push((k, nv));
        }
    }
    if t.name == "a" {
        attrs.push(("rel".into(), "noopener noreferrer".into()));
    }
    let mut s = format!("<{}", t.name);
    for (k, v) in &attrs {
        s.push(' ');
        s.push_str(k);
        s.push_str("=\"");
        s.push_str(&escape_attr(v));
        s.push('"');
    }
    if t.self_closing {
        s.push_str(" /");
    }
    s.push('>');
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sanitize::clean_email_html;

    fn run(html: &str, load: bool) -> (String, Report) {
        let proxy = |u: &str| format!("/p?u={}", u.len());
        process(&clean_email_html(html), &Options { load_images: load, proxy: &proxy })
    }

    #[test]
    fn trackers_removed_and_counted() {
        let (out, r) = run(
            r#"<p>Hola</p>
            <img src="https://tienda.example/logo.png" alt="Logo" width="120">
            <img src="https://tienda.example/o.gif" width="1" height="1">
            <img src="https://cdn.example/x.gif" style="display:none">
            <img src="https://mailtrack.io/trace/mail/123.png">
            <img src="https://tienda.example/track/open?id=9" width="600">
            <img src="data:image/png;base64,AAAA" width="1" height="1">"#,
            true,
        );
        assert_eq!(r.trackers, 4, "{out}");
        assert_eq!(r.tracker_domains, vec!["cdn.example", "mailtrack.io", "tienda.example"]);
        assert_eq!(r.remote_images, 1);
        assert!(!r.images_blocked);
        assert!(!out.contains("mailtrack") && !out.contains("o.gif") && !out.contains("track/open") && !out.contains("cdn.example"));
        assert!(out.contains(r#"src="/p?u=31""#), "{out}");
        assert!(!out.contains("https://tienda.example/logo.png"));
    }

    #[test]
    fn blocked_mode_and_css() {
        let (out, r) = run(
            r#"<table style="background:url('https://tienda.example/fondo.jpg') #fff"><tr><td style="background-image: url(https://mailtrack.io/a.png)">x</td></tr></table><img src="https://tienda.example/a.png" alt="A">"#,
            false,
        );
        assert_eq!((r.trackers, r.remote_images, r.images_blocked), (1, 2, true), "{out}");
        assert!(!out.contains("https://"), "{out}");
        assert!(out.contains("background:none #fff"), "{out}");
        assert!(out.contains(r#"alt="A""#));
        let (out, _) = run(r#"<div style="background: url(&quot;https://tienda.example/f.jpg&quot;)">x</div>"#, true);
        assert!(out.contains("url(/p?u=28)"), "{out}");
    }

    #[test]
    fn links_cleaned() {
        let (out, r) = run(
            r#"<a href="https://tienda.example/oferta?id=3&amp;utm_source=boletin&amp;fbclid=x">Ver</a> <a href="/api/mail/threads">rel</a> <a href="mailto:a@b.example">m</a>"#,
            true,
        );
        assert_eq!(r.links_cleaned, 1);
        assert!(out.contains(r#"href="https://tienda.example/oferta?id=3""#), "{out}");
        assert!(!out.contains("/api/mail"), "{out}");
        assert!(out.contains("mailto:a@b.example"));
        assert_eq!(out.matches(r#"rel="noopener noreferrer""#).count(), 3, "{out}");
    }

    #[test]
    fn text_is_preserved() {
        let src = "<p>a &lt; b &amp;&amp; c &gt; d — «ñ»</p>";
        let (out, r) = run(src, true);
        assert_eq!(out, clean_email_html(src));
        assert_eq!(r, Report::default());
    }

    #[test]
    fn pixel_rules() {
        let a = |s: &str| parse_tag(s).unwrap().attrs;
        assert!(is_pixel(&a(r#"<img width="1" height="1">"#)));
        assert!(is_pixel(&a(r#"<img width="0">"#)));
        assert!(is_pixel(&a(r#"<img style="width:1px;height:1px">"#)));
        assert!(is_pixel(&a(r#"<img style="visibility: hidden">"#)));
        assert!(is_pixel(&a(r#"<img style="opacity:0">"#)));
        assert!(!is_pixel(&a(r#"<img width="1" height="40">"#)));
        assert!(!is_pixel(&a(r#"<img width="600">"#)));
    }
}
