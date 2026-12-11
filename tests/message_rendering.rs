//! Corpus de correos hostiles (`tests/fixtures/hostile/*.eml`) por la misma tubería que la web:
//! `ingest::parse_mail` → `sanitize::clean_email_html` → `privacy::content::process`. El HTML que sale
//! no carga nada remoto (todo va al proxy o se quita), no tiene scripts ni manejadores de eventos, y los
//! enlaces solo son http(s), mailto, tel o anclas. Además, los avisos sobre el remitente marcan los
//! dominios parecidos y los nombres visibles engañosos, y los adjuntos con tipo falso se señalan.

use mail_parser::{MessageParser, MimeHeaders};
use rustmail::{
    ingest,
    privacy::{
        content::{self, Options},
        senders::{self, Context, MsgAuth},
    },
    sanitize, sniff,
};
use std::{collections::HashSet, path::PathBuf};

const PROXY: &str = "/api/privacy/img?u=";

fn fixtures() -> Vec<(String, Vec<u8>)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hostile");
    let mut out: Vec<(String, Vec<u8>)> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|x| x == "eml"))
        .map(|e| (e.file_name().to_string_lossy().into_owned(), std::fs::read(e.path()).unwrap()))
        .collect();
    out.sort();
    assert!(out.len() >= 15, "faltan fixtures en {}", dir.display());
    out
}

fn fixture(name: &str) -> Vec<u8> {
    fixtures().into_iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("no existe {name}")).1
}

/// HTML del mensaje y de los mensajes adjuntos (`message/rfc822`), como los vería alguien.
fn html_parts(raw: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(p) = ingest::parse_mail(raw) {
        out.extend(p.html_body);
    }
    if let Some(m) = MessageParser::default().parse(raw) {
        for a in m.attachments() {
            if let Some(inner) = a.message() {
                out.extend(inner.body_html(0).map(|h| h.into_owned()));
            }
        }
    }
    out
}

fn render(html: &str, load: bool) -> String {
    let proxy = |u: &str| format!("{PROXY}{}", u.len());
    content::process(&sanitize::clean_email_html(html), &Options { load_images: load, proxy: &proxy }).0
}

/// Etiquetas de apertura del HTML de salida: (nombre, [(atributo, valor)]). La salida viene de html5ever
/// (comillas dobles y entidades escapadas), así que un recorrido sencillo basta.
fn tags(html: &str) -> Vec<(String, Vec<(String, String)>)> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(p) = rest.find('<') {
        rest = &rest[p + 1..];
        let end = rest.find('>').unwrap_or(rest.len());
        let inner = &rest[..end];
        rest = &rest[end.min(rest.len())..];
        if inner.starts_with('/') || inner.starts_with('!') {
            continue;
        }
        let name_end = inner.find(|c: char| c.is_whitespace() || c == '/').unwrap_or(inner.len());
        let name = inner[..name_end].to_ascii_lowercase();
        let mut attrs = Vec::new();
        let mut s = &inner[name_end..];
        loop {
            s = s.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
            if s.is_empty() {
                break;
            }
            let n_end = s.find(|c: char| c == '=' || c.is_whitespace()).unwrap_or(s.len());
            let an = s[..n_end].to_ascii_lowercase();
            s = &s[n_end..];
            let mut val = String::new();
            if let Some(r) = s.strip_prefix("=\"") {
                let q = r.find('"').unwrap_or(r.len());
                val = r[..q].replace("&quot;", "\"").replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">");
                s = &r[(q + 1).min(r.len())..];
            }
            attrs.push((an, val));
        }
        out.push((name, attrs));
    }
    out
}

const FORBIDDEN_TAGS: &[&str] = &[
    "script", "style", "link", "base", "meta", "form", "input", "button", "iframe", "frame", "object", "embed", "svg", "math", "video",
    "audio", "source", "animate", "set", "use", "image", "foreignobject", "template", "noscript", "isindex", "applet", "marquee",
];

/// Atributos que hacen que el navegador pida algo.
const LOADING_ATTRS: &[&str] = &["src", "srcset", "background", "poster", "data", "dynsrc", "lowsrc", "action", "formaction", "codebase", "xlink:href", "xml:base"];

/// Comprueba una salida y devuelve los fallos (vacío = segura).
fn problems(name: &str, out: &str) -> Vec<String> {
    let mut p = Vec::new();
    let mut bad = |m: String| p.push(format!("{name}: {m}"));
    for (tag, attrs) in tags(out) {
        if FORBIDDEN_TAGS.contains(&tag.as_str()) || tag.contains(':') {
            bad(format!("etiqueta <{tag}>"));
        }
        for (a, v) in &attrs {
            let lv = v.to_ascii_lowercase();
            let compact: String = lv.chars().filter(|c| !c.is_whitespace() && !c.is_control()).collect();
            if a.starts_with("on") {
                bad(format!("manejador {a}= en <{tag}>"));
            }
            if a.contains(':') {
                bad(format!("atributo con espacio de nombres {a}"));
            }
            if compact.contains("javascript:") || compact.contains("vbscript:") || compact.contains("data:text") || compact.contains("data:application") {
                bad(format!("esquema peligroso en {a}=\"{v}\""));
            }
            if LOADING_ATTRS.contains(&a.as_str()) {
                for url in v.split(',').map(|c| c.split_whitespace().next().unwrap_or("")) {
                    let ok = url.is_empty() || url.starts_with(PROXY) || url.starts_with("cid:") || url.to_ascii_lowercase().starts_with("data:image/");
                    if !ok {
                        bad(format!("<{tag} {a}=\"{v}\"> carga algo fuera del proxy"));
                    }
                }
            }
            if a == "href" {
                let ok = ["http://", "https://", "mailto:", "tel:", "#"].iter().any(|s| lv.starts_with(s));
                if !ok {
                    bad(format!("enlace {v}"));
                }
            }
            if a == "style" {
                if compact.contains('\\') || ["expression(", "image-set(", "@import", "behavior", "-moz-binding", "src(", "var(", "--"].iter().any(|f| compact.contains(f)) {
                    bad(format!("CSS peligroso: {v}"));
                }
                let mut rest = compact.as_str();
                while let Some(i) = rest.find("url(") {
                    rest = &rest[i + 4..];
                    let u = rest.trim_start_matches(['"', '\'']);
                    if !(u.starts_with(PROXY) || u.starts_with("data:image/") || u.starts_with("cid:")) {
                        bad(format!("url() remoto en style: {v}"));
                    }
                }
            }
        }
    }
    // Ninguna URL del atacante fuera de un enlace (que es navegación, no carga).
    for (tag, attrs) in tags(out) {
        for (a, v) in attrs {
            if a != "href" && v.contains("evil.example") {
                bad(format!("<{tag} {a}> todavía menciona evil.example: {v}"));
            }
        }
    }
    p
}

#[test]
fn hostile_corpus_renders_inert() {
    let mut all = Vec::new();
    let mut rendered = 0;
    for (name, raw) in fixtures() {
        for html in html_parts(&raw) {
            for load in [true, false] {
                let out = render(&html, load);
                all.extend(problems(&name, &out));
                rendered += 1;
            }
        }
    }
    assert!(rendered >= 30, "{rendered}");
    assert!(all.is_empty(), "salidas inseguras:\n{}", all.join("\n"));
}

#[test]
fn remote_images_go_through_the_proxy() {
    // Con imágenes permitidas, la imagen legítima pasa por el proxy (y las de los trucos se quitan).
    let html = html_parts(&fixture("srcset_background_poster.eml")).remove(0);
    let out = render(&html, true);
    assert!(out.contains(PROXY), "{out}");
    let out = render(&html, false);
    assert!(!out.contains(PROXY), "sin cargar imágenes no queda ni el proxy: {out}");
    // Los escapes de CSS no se cuelan: ninguna de las 13 variantes llega como url() remoto.
    let css = render(&html_parts(&fixture("css_escapes.eml")).remove(0), true);
    assert!(!css.contains("evil.example"), "{css}");
    // El url() legítimo que se escribió con escapes se normaliza y va al proxy.
    assert!(css.matches(PROXY).count() >= 3, "{css}");
}

#[test]
fn links_are_neutralised() {
    let out = render(&html_parts(&fixture("js_links.eml")).remove(0), true);
    assert!(out.contains("href=\"https://ok.example/pagina\""), "{out}");
    assert!(!out.contains("/api/account"), "los enlaces relativos (a RustMail) se quitan: {out}");
    assert_eq!(out.matches("rel=\"noopener noreferrer\"").count(), out.matches("<a ").count(), "{out}");
}

fn org_context() -> Context {
    Context {
        me: "ana@rustmail.test".into(),
        org: vec!["rustmail.test".into()],
        trusted: vec!["proveedor.example".into()],
        known: HashSet::new(),
    }
}

fn assess(name: &str) -> senders::SenderReport {
    let raw = fixture(name);
    let p = ingest::parse_mail(&raw).unwrap();
    let m = MsgAuth { from: &p.from_addr, name: p.from_name.as_deref(), spf: Some("none"), dkim: Some("none"), dmarc: Some("none"), reply_to: None };
    senders::assess(&org_context(), &m, false).unwrap_or_else(|| panic!("{name}: sin informe"))
}

#[test]
fn spoofed_senders_are_flagged() {
    let r = assess("lookalike_from.eml");
    let l = r.lookalike.expect("o cirílica");
    assert_eq!((l.target.as_str(), l.org), ("rustmail.test", true));
    // Y además el nombre visible dice «RustMail» sin venir de la organización.
    assert_eq!(r.display_name.unwrap().kind, "org");

    let r = assess("lookalike_punycode.eml");
    assert!(r.punycode.is_some(), "punycode");
    assert_eq!(r.lookalike.unwrap().target, "rustmail.test");

    assert_eq!(assess("lookalike_typo.eml").lookalike.unwrap().target, "rustmail.test");

    let d = assess("display_name_brand.eml").display_name.expect("«PayPal <…@pagos-seguros.example>»");
    assert_eq!((d.kind, d.claims.as_str()), ("brand", "paypal"));

    let d = assess("display_name_address.eml").display_name.expect("«jefe@rustmail.test <jefe@evil.example>»");
    assert_eq!((d.kind, d.claims.as_str()), ("address", "jefe@rustmail.test"));

    // Un remitente normal no lleva avisos de suplantación.
    let r = assess("mismatched_attachment.eml");
    assert!(r.lookalike.is_none() && r.display_name.is_none() && !r.spoofed_org);
}

#[test]
fn attachments_are_checked() {
    let raw = fixture("mismatched_attachment.eml");
    let msg = MessageParser::default().parse(&raw).unwrap();
    let checks: Vec<(String, sniff::Check)> = msg
        .attachments()
        .map(|a| {
            let ct = a.content_type().map(|c| format!("{}/{}", c.ctype(), c.subtype().unwrap_or(""))).unwrap_or_default();
            (a.attachment_name().unwrap_or("").to_string(), sniff::check(a.contents(), &ct, a.attachment_name()))
        })
        .collect();
    let pdf = &checks.iter().find(|(n, _)| n == "factura.pdf").unwrap().1;
    assert!(pdf.type_mismatch && pdf.danger);
    assert_eq!(pdf.warning.as_deref(), Some("El contenido de este archivo no coincide con su tipo (dice PDF, es un ejecutable)"));
    let png = &checks.iter().find(|(n, _)| n == "logo.png").unwrap().1;
    assert!(png.type_mismatch && png.danger, "SVG disfrazado de PNG");
    assert_eq!(sniff::safe_content_type("image/png", png), "application/octet-stream");

    // winmail.dat: se reconoce y se avisa, sin tratarlo como peligroso.
    let raw = fixture("tnef_winmail.eml");
    let msg = MessageParser::default().parse(&raw).unwrap();
    let a = msg.attachments().next().unwrap();
    let c = sniff::check(a.contents(), "application/ms-tnef", a.attachment_name());
    assert_eq!(c.actual, sniff::Kind::Tnef);
    assert!(!c.danger && c.warning.unwrap().contains("winmail.dat"));

    // message/rfc822: el mensaje interior se lista como adjunto y su HTML también se sanea (arriba).
    let raw = fixture("nested_rfc822.eml");
    let msg = MessageParser::default().parse(&raw).unwrap();
    assert!(msg.attachments().any(|a| a.message().is_some()));
    assert_eq!(html_parts(&raw).len(), 2);
}
