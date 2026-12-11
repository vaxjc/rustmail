//! RustMail Presentations: reading and writing the Yjs model from the server (MCP and AI).
//!
//! `Y.Doc` structure (the same as `web/src/slides/model/ydoc.ts`):
//!
//! - `meta`: `Y.Map` `{format: "rustmail-slides", version: 1, size: "16:9"|"4:3", theme: {…}}`.
//! - `slides`: `Y.Array<Y.Map>`; each slide `{id, layout, skipped, section, background, transition,
//!   notes: Y.Text, elements: Y.Array<Y.Map>}`. Each element stores its fields as plain values except
//!   `text` (`Y.Text` in "delta" style: character attributes on the text and paragraph attributes
//!   —`align`, `list`, `indent`, `spacing`— on each line break; it always ends in "\n").
//!
//! Text positions are UTF-16 (`office::new_doc`).

use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use yrs::{
    Any, Array, ArrayPrelim, ArrayRef, Doc, GetString, Map, MapPrelim, MapRef, Out, ReadTxn, Text, TextPrelim, TextRef, Transact,
    TransactionMut, types::Attrs,
};

pub const FORMAT: &str = "rustmail-slides";
/// Format marker of presentations created before the RustMail rename: still accepted.
pub const LEGACY_FORMAT: &str = "orbita-slides";
pub const SLIDE_W: f64 = 960.0;
/// Maximum number of slides created at once (MCP, AI).
pub const MAX_SLIDES: usize = 100;

const SANS: &str = "'Segoe UI', 'Helvetica Neue', Arial, sans-serif";

/// Default theme ("RustMail"), same as the first one in `web/src/slides/model/themes.ts`.
pub fn default_theme() -> Value {
    json!({
        "id": "rustmail",
        "name": "RustMail",
        "colors": {"bg": "#ffffff", "surface": "#f1f3fb", "text": "#1f2433", "muted": "#5d6478", "title": "#1b1f3b", "accent1": "#4f5bd5", "accent2": "#14a38b", "accent3": "#f2994a", "accent4": "#e0556b"},
        "fonts": {"heading": SANS, "body": SANS},
        "titleWeight": 700,
        "accentBar": true
    })
}

/// An outline point: title, bullets, notes and optional layout.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct OutlineSlide {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub bullets: Vec<String>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub layout: Option<String>,
    #[serde(default)]
    pub subtitle: Option<String>,
}

const LAYOUTS: [&str; 7] = ["title", "title-body", "two-columns", "section", "title-only", "blank", "image-caption"];

pub fn valid_layout(l: &str) -> bool {
    LAYOUTS.contains(&l)
}

fn slide_h(size: &str) -> f64 {
    if size == "4:3" { 720.0 } else { 540.0 }
}

static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Short identifier, unique within the document.
fn uid(prefix: &str) -> String {
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let id = crate::util::new_id("x");
    format!("{prefix}{}{n:x}", &id[id.len() - 10..])
}

fn any(v: Value) -> Any {
    Any::from_json(&v.to_string()).unwrap_or(Any::Null)
}

fn out_json<T: ReadTxn>(txn: &T, v: &Out) -> Value {
    match v {
        Out::Any(a) => {
            let mut s = String::new();
            a.to_json(&mut s);
            serde_json::from_str(&s).unwrap_or(Value::Null)
        }
        Out::YText(t) => Value::String(t.get_string(txn)),
        Out::YMap(m) => Value::Object(m.iter(txn).map(|(k, v)| (k.to_string(), out_json(txn, &v))).collect()),
        Out::YArray(a) => Value::Array(a.iter(txn).map(|v| out_json(txn, &v)).collect()),
        _ => Value::Null,
    }
}

// ---------- Formatted text ----------

/// Paragraph: text (no line breaks) and paragraph attributes.
struct Para {
    text: String,
    attrs: Vec<(&'static str, Any)>,
}

fn para(text: &str) -> Para {
    Para { text: text.replace(['\n', '\r'], " "), attrs: vec![] }
}

fn write_paras(txn: &mut TransactionMut, t: &TextRef, paras: &[Para]) {
    let mut pos = t.len(txn);
    let list = if paras.is_empty() { vec![Para { text: String::new(), attrs: vec![] }] } else { vec![] };
    for p in paras.iter().chain(list.iter()) {
        if !p.text.is_empty() {
            // Explicit (empty) attributes: the text doesn't inherit the previous paragraph's.
            t.insert_with_attributes(txn, pos, &p.text, Attrs::new());
            pos += p.text.encode_utf16().count() as u32;
        }
        let attrs: Attrs = p.attrs.iter().map(|(k, v)| (Arc::<str>::from(*k), v.clone())).collect();
        t.insert_with_attributes(txn, pos, "\n", attrs);
        pos += 1;
    }
}

fn plain(text: &str, align: Option<&str>) -> Vec<Para> {
    text.replace("\r\n", "\n")
        .split('\n')
        .map(|l| {
            let mut p = para(l);
            if let Some(a) = align {
                p.attrs.push(("align", Any::from(a)));
            }
            p
        })
        .collect()
}

fn bullets(items: &[String]) -> Vec<Para> {
    items
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| {
            let mut p = para(s);
            p.attrs.push(("list", Any::from("bullet")));
            p
        })
        .collect()
}

// ---------- Elements ----------

struct TextBox {
    placeholder: &'static str,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    font_size: f64,
    title: bool,
    color: &'static str,
    valign: &'static str,
    paras: Vec<Para>,
}

fn write_element(txn: &mut TransactionMut, els: &ArrayRef, b: TextBox, z: u32) {
    let m: MapRef = els.push_back(txn, MapPrelim::default());
    m.insert(txn, "id", uid("e"));
    m.insert(txn, "type", "text");
    m.insert(txn, "placeholder", b.placeholder);
    m.insert(txn, "x", b.x);
    m.insert(txn, "y", b.y);
    m.insert(txn, "w", b.w);
    m.insert(txn, "h", b.h);
    m.insert(txn, "rot", 0.0);
    m.insert(txn, "z", z as f64);
    m.insert(txn, "fontSize", b.font_size);
    m.insert(txn, "font", if b.title { "heading" } else { "body" });
    m.insert(txn, "color", b.color);
    m.insert(txn, "valign", b.valign);
    if b.title {
        m.insert(txn, "bold", true);
    }
    let t: TextRef = m.insert(txn, "text", TextPrelim::new(""));
    write_paras(txn, &t, &b.paras);
}

/// Layout matching an outline point (like `slideFromOutline` in the web app).
fn pick_layout(o: &OutlineSlide, first: bool) -> &'static str {
    if let Some(l) = o.layout.as_deref() {
        if let Some(found) = LAYOUTS.iter().find(|x| **x == l) {
            return found;
        }
    }
    let n = o.bullets.iter().filter(|b| !b.trim().is_empty()).count();
    if first {
        "title"
    } else if n > 6 {
        "two-columns"
    } else if n > 0 {
        "title-body"
    } else {
        "section"
    }
}

/// Inserts a slide at `index` (or at the end).
fn write_slide(txn: &mut TransactionMut, slides: &ArrayRef, index: Option<u32>, o: &OutlineSlide, size: &str, first: bool) -> String {
    let layout = pick_layout(o, first);
    let h = slide_h(size);
    let w = SLIDE_W;
    let id = uid("s");
    let at = index.unwrap_or(slides.len(txn)).min(slides.len(txn));
    let s: MapRef = slides.insert(txn, at, MapPrelim::default());
    s.insert(txn, "id", id.clone());
    s.insert(txn, "layout", layout);
    s.insert(txn, "skipped", false);
    s.insert(txn, "section", Any::Null);
    s.insert(txn, "background", Any::Null);
    s.insert(txn, "transition", Any::Null);
    s.insert(txn, "notes", TextPrelim::new(o.notes.trim()));
    let els: ArrayRef = s.insert(txn, "elements", ArrayPrelim::default());

    let items: Vec<String> = o.bullets.iter().map(|b| b.trim().to_string()).filter(|b| !b.is_empty()).collect();
    let title_top = (60.0, 30.0, w - 120.0, 86.0);
    let body = (60.0, 136.0, w - 120.0, h - 176.0);
    let tb = |placeholder, (x, y, bw, bh): (f64, f64, f64, f64), font_size, title, paras| TextBox {
        placeholder,
        x,
        y,
        w: bw,
        h: bh,
        font_size,
        title,
        color: if title { "$title" } else { "$text" },
        valign: if title { "bottom" } else { "top" },
        paras,
    };
    match layout {
        "title" => {
            let sub = o.subtitle.clone().unwrap_or_else(|| items.join(" · "));
            write_element(
                txn,
                &els,
                tb("title", (80.0, (h * 0.28).round(), w - 160.0, (h * 0.24).round()), 44.0, true, plain(&o.title, Some("center"))),
                1,
            );
            let mut b = tb("subtitle", (80.0, (h * 0.54).round(), w - 160.0, 72.0), 22.0, false, plain(&sub, Some("center")));
            b.color = "$muted";
            write_element(txn, &els, b, 2);
        }
        "section" => {
            let mut t = tb("title", (80.0, (h * 0.34).round(), w - 160.0, 100.0), 40.0, true, plain(&o.title, None));
            t.valign = "bottom";
            write_element(txn, &els, t, 1);
            let sub = o.subtitle.clone().unwrap_or_else(|| items.join(" · "));
            let mut b = tb("subtitle", (80.0, (h * 0.34).round() + 108.0, w - 160.0, 56.0), 20.0, false, plain(&sub, None));
            b.color = "$muted";
            write_element(txn, &els, b, 2);
        }
        "two-columns" => {
            let col = (w - 120.0 - 30.0) / 2.0;
            let half = items.len().div_ceil(2);
            write_element(txn, &els, tb("title", title_top, 32.0, true, plain(&o.title, None)), 1);
            write_element(txn, &els, tb("body", (body.0, body.1, col, body.3), 20.0, false, bullets(&items[..half])), 2);
            write_element(txn, &els, tb("body2", (60.0 + col + 30.0, body.1, col, body.3), 20.0, false, bullets(&items[half..])), 3);
        }
        "title-only" => {
            write_element(txn, &els, tb("title", title_top, 32.0, true, plain(&o.title, None)), 1);
        }
        "blank" => {}
        "image-caption" => {
            let img: MapRef = els.push_back(txn, MapPrelim::default());
            for (k, v) in [
                ("id", json!(uid("e"))),
                ("type", json!("image")),
                ("placeholder", json!("image")),
                ("x", json!(60.0)),
                ("y", json!(36.0)),
                ("w", json!(w - 120.0)),
                ("h", json!(h - 150.0)),
                ("rot", json!(0.0)),
                ("z", json!(1.0)),
                ("src", json!("")),
                ("fit", json!("contain")),
            ] {
                img.insert(txn, k, any(v));
            }
            let cap = o
                .subtitle
                .clone()
                .unwrap_or_else(|| if o.title.is_empty() { items.first().cloned().unwrap_or_default() } else { o.title.clone() });
            let mut b = tb("caption", (60.0, h - 104.0, w - 120.0, 64.0), 18.0, false, plain(&cap, Some("center")));
            b.valign = "middle";
            write_element(txn, &els, b, 2);
        }
        _ => {
            write_element(txn, &els, tb("title", title_top, 32.0, true, plain(&o.title, None)), 1);
            write_element(txn, &els, tb("body", body, 20.0, false, bullets(&items)), 2);
        }
    }
    id
}

fn is_seeded<T: ReadTxn>(txn: &T, meta: &MapRef) -> bool {
    matches!(meta.get(txn, "format"), Some(Out::Any(Any::String(s))) if &*s == FORMAT || &*s == LEGACY_FORMAT)
}

fn seed_meta(txn: &mut TransactionMut, meta: &MapRef, size: &str, theme: Value) {
    meta.insert(txn, "format", FORMAT);
    meta.insert(txn, "version", 1.0);
    meta.insert(txn, "size", if size == "4:3" { "4:3" } else { "16:9" });
    meta.insert(txn, "theme", any(theme));
}

fn size_of<T: ReadTxn>(txn: &T, meta: &MapRef) -> String {
    match meta.get(txn, "size") {
        Some(Out::Any(Any::String(s))) => s.to_string(),
        _ => "16:9".into(),
    }
}

/// Writes a new presentation into an empty `Doc`: title slide (if the outline doesn't start with one) and the
/// outline's slides.
pub fn build(doc: &Doc, title: &str, subtitle: &str, slides: &[OutlineSlide], size: &str) {
    let meta = doc.get_or_insert_map("meta");
    let arr = doc.get_or_insert_array("slides");
    let mut txn = doc.transact_mut();
    seed_meta(&mut txn, &meta, size, default_theme());
    let first = slides.first();
    let needs_cover = match first {
        None => true,
        Some(f) => {
            !f.bullets.iter().all(|b| b.trim().is_empty()) || (f.title.trim() != title.trim() && f.layout.as_deref() != Some("title"))
        }
    };
    let mut is_first = true;
    if needs_cover {
        let cover = OutlineSlide {
            title: title.to_string(),
            subtitle: Some(subtitle.to_string()),
            layout: Some("title".into()),
            ..Default::default()
        };
        write_slide(&mut txn, &arr, None, &cover, size, true);
        is_first = false;
    }
    for o in slides.iter().take(MAX_SLIDES) {
        write_slide(&mut txn, &arr, None, o, size, is_first);
        is_first = false;
    }
}

/// Adds a slide at `position` (1 = first; at the end by default). Returns (1-based index, id).
pub fn add_slide(doc: &Doc, o: &OutlineSlide, position: Option<u32>) -> (u32, String) {
    let meta = doc.get_or_insert_map("meta");
    let arr = doc.get_or_insert_array("slides");
    let mut txn = doc.transact_mut();
    if !is_seeded(&txn, &meta) {
        seed_meta(&mut txn, &meta, "16:9", default_theme());
    }
    let size = size_of(&txn, &meta);
    let len = arr.len(&txn);
    let at = position.map(|p| p.saturating_sub(1).min(len)).unwrap_or(len);
    let first = len == 0;
    let id = write_slide(&mut txn, &arr, Some(at), o, &size, first && o.layout.is_none() && o.bullets.is_empty());
    (at + 1, id)
}

// ---------- Reading ----------

/// Text of a `Y.Text` as paragraphs, with the bullet in front if the paragraph is a list item.
fn text_lines<T: ReadTxn>(txn: &T, t: &TextRef) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    for d in t.diff(txn, yrs::types::text::YChange::identity) {
        let s = match &d.insert {
            Out::Any(Any::String(s)) => s.to_string(),
            _ => continue,
        };
        for (i, part) in s.split('\n').enumerate() {
            if i > 0 {
                let list = d.attributes.as_ref().and_then(|a| a.get("list").cloned());
                let line = std::mem::take(&mut cur);
                out.push(match list {
                    Some(Any::String(k)) if &*k == "ordered" => format!("# {line}"),
                    Some(Any::String(_)) => format!("- {line}"),
                    _ => line,
                });
            }
            cur.push_str(part);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    while out.last().is_some_and(|l| l.trim().is_empty() || l.trim() == "-") {
        out.pop();
    }
    out
}

/// Presentation outline: per slide, title, rest of the text, notes and whether it's hidden.
pub fn outline(doc: &Doc) -> Value {
    let meta = doc.get_or_insert_map("meta");
    let arr = doc.get_or_insert_array("slides");
    let txn = doc.transact();
    let mut slides = vec![];
    for (i, s) in arr.iter(&txn).enumerate() {
        let Out::YMap(s) = s else { continue };
        let get_s = |k: &str| match s.get(&txn, k) {
            Some(Out::Any(Any::String(v))) => v.to_string(),
            _ => String::new(),
        };
        let mut title = String::new();
        let mut body: Vec<(f64, f64, Vec<String>)> = vec![];
        let mut tables = vec![];
        if let Some(Out::YArray(els)) = s.get(&txn, "elements") {
            for e in els.iter(&txn) {
                let Out::YMap(e) = e else { continue };
                let num = |k: &str| match e.get(&txn, k) {
                    Some(Out::Any(Any::Number(n))) => n,
                    Some(Out::Any(Any::BigInt(n))) => n as f64,
                    _ => 0.0,
                };
                let ph = match e.get(&txn, "placeholder") {
                    Some(Out::Any(Any::String(p))) => p.to_string(),
                    _ => String::new(),
                };
                if let Some(Out::YText(t)) = e.get(&txn, "text") {
                    let lines = text_lines(&txn, &t);
                    if lines.iter().all(|l| l.trim().is_empty()) {
                        continue;
                    }
                    if ph == "title" && title.is_empty() {
                        title = lines.join(" ");
                    } else {
                        body.push((num("y"), num("x"), lines));
                    }
                } else if let Some(Out::Any(Any::Map(cells))) = e.get(&txn, "cells") {
                    let vals: Vec<String> =
                        cells.values().filter_map(|v| if let Any::String(s) = v { Some(s.to_string()) } else { None }).collect();
                    if !vals.is_empty() {
                        tables.push(vals.join(" | "));
                    }
                }
            }
        }
        body.sort_by(|a, b| {
            a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
        });
        let mut lines: Vec<String> = body.into_iter().flat_map(|(_, _, l)| l).collect();
        lines.extend(tables.into_iter().map(|t| format!("[tabla] {t}")));
        let notes = match s.get(&txn, "notes") {
            Some(Out::YText(t)) => t.get_string(&txn),
            _ => String::new(),
        };
        slides.push(json!({
            "index": i + 1,
            "id": get_s("id"),
            "layout": get_s("layout"),
            "section": get_s("section"),
            "skipped": matches!(s.get(&txn, "skipped"), Some(Out::Any(Any::Bool(true)))),
            "title": title,
            "text": lines,
            "notes": notes.trim(),
        }));
    }
    let size = size_of(&txn, &meta);
    let theme = match meta.get(&txn, "theme") {
        Some(v) => out_json(&txn, &v)["name"].as_str().unwrap_or("").to_string(),
        None => String::new(),
    };
    json!({"size": size, "theme": theme, "slides": slides})
}

/// The outline as readable text (MCP, AI, preview).
pub fn outline_text(o: &Value, with_notes: bool) -> String {
    let mut out = vec![];
    for s in o["slides"].as_array().into_iter().flatten() {
        let mut block = vec![];
        if let Some(sec) = s["section"].as_str().filter(|x| !x.is_empty()) {
            block.push(format!("== Section: {sec} =="));
        }
        let hidden = if s["skipped"].as_bool() == Some(true) { " (oculta)" } else { "" };
        let title = s["title"].as_str().unwrap_or("");
        block.push(format!("{}. {}{hidden}", s["index"], if title.is_empty() { "(untitled)" } else { title }));
        for l in s["text"].as_array().into_iter().flatten() {
            block.push(format!("   {}", l.as_str().unwrap_or("")));
        }
        if with_notes {
            if let Some(n) = s["notes"].as_str().filter(|n| !n.is_empty()) {
                block.push(format!("   Notas: {}", n.replace('\n', " ")));
            }
        }
        out.push(block.join("\n"));
    }
    out.join("\n\n")
}

/// Preview (like `deckText` in the web app).
pub fn preview(doc: &Doc) -> String {
    let o = outline(doc);
    let mut out = vec![];
    for s in o["slides"].as_array().into_iter().flatten() {
        let mut parts = vec![s["title"].as_str().unwrap_or("").to_string()];
        parts.extend(
            s["text"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|l| l.as_str())
                .map(|l| l.trim_start_matches("- ").trim_start_matches("# ").to_string()),
        );
        let joined = parts.into_iter().filter(|p| !p.trim().is_empty()).collect::<Vec<_>>().join("\n");
        out.push(format!("{}. {joined}", s["index"]));
    }
    out.join("\n\n").chars().take(crate::office::PREVIEW_CHARS).collect()
}
