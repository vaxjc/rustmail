//! Documents (Kind::Doc) on the server: Markdown ↔ the editor's Yjs tree (y-prosemirror / TipTap).
//!
//! The editor stores the document in the "default" `Y.XmlFragment`: each ProseMirror node is a
//! `Y.XmlElement` with the node's name (`paragraph`, `heading`, `bulletList`…) and its attributes; inline
//! text is a `Y.XmlText` whose marks are formatting attributes (`bold: {}`, `link: {href}`).
//! Here that same tree is written (valid for the editor's schema) and read back as Markdown or
//! text, for MCP and the assistant.

use std::{collections::HashMap, sync::Arc};
use yrs::{
    Any, Doc, GetString, Out, ReadTxn, Text, Transact, TransactionMut, Xml, XmlElementPrelim, XmlElementRef, XmlFragment, XmlFragmentRef,
    XmlOut, XmlTextPrelim, XmlTextRef, types::text::YChange,
};

/// Name of the document's XML fragment (TipTap collaboration's default `field`).
pub const FIELD: &str = "default";

// ---------- Intermediate model ----------

#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub text: String,
    /// Marks: name → attributes (`{}` if it has none).
    pub marks: Vec<(String, Any)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Para(Vec<Run>),
    Heading(u8, Vec<Run>),
    Quote(Vec<Block>),
    Code(String, String),
    Rule,
    Image(String, String),
    List { ordered: bool, task: bool, start: u64, items: Vec<Item> },
    Table(Vec<Vec<Vec<Run>>>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub checked: Option<bool>,
    pub blocks: Vec<Block>,
}

fn empty_attrs() -> Any {
    Any::Map(Arc::new(HashMap::new()))
}

fn mark(name: &str) -> (String, Any) {
    (name.to_string(), empty_attrs())
}

// ---------- Markdown → blocks ----------

pub fn parse_markdown(md: &str) -> Vec<Block> {
    let normalized = md.replace("\r\n", "\n").replace('\t', "    ");
    let lines: Vec<&str> = normalized.lines().collect();
    parse_blocks(&lines)
}

/// Plain text → paragraphs (one line, one paragraph; Markdown isn't interpreted).
pub fn parse_text(text: &str) -> Vec<Block> {
    text.replace("\r\n", "\n")
        .split('\n')
        .map(|l| Block::Para(if l.is_empty() { vec![] } else { vec![Run { text: l.to_string(), marks: vec![] }] }))
        .collect()
}

fn indent_of(l: &str) -> usize {
    l.len() - l.trim_start_matches(' ').len()
}

/// `- `, `* `, `+ ` or `1. ` / `1) ` → (ordered, number, bytes of the marker with its space).
fn list_marker(s: &str) -> Option<(bool, u64, usize)> {
    let b = s.as_bytes();
    if b.len() >= 2 && matches!(b[0], b'-' | b'*' | b'+') && b[1] == b' ' {
        return Some((false, 1, 2));
    }
    let digits = s.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && digits <= 9 && b.len() > digits + 1 && matches!(b[digits], b'.' | b')') && b[digits + 1] == b' ' {
        return Some((true, s[..digits].parse().unwrap_or(1), digits + 2));
    }
    None
}

fn is_rule(s: &str) -> bool {
    let t: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    t.len() >= 3 && (t.chars().all(|c| c == '-') || t.chars().all(|c| c == '*') || t.chars().all(|c| c == '_'))
}

fn heading(s: &str) -> Option<(u8, &str)> {
    let n = s.bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&n) && (s.len() == n || s.as_bytes()[n] == b' ') {
        Some((n as u8, s[n..].trim().trim_end_matches('#').trim_end()))
    } else {
        None
    }
}

fn table_cells(s: &str) -> Vec<String> {
    let t = s.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let t = t.strip_suffix('|').unwrap_or(t);
    t.split('|').map(|c| c.trim().to_string()).collect()
}

fn is_table_sep(s: &str) -> bool {
    let t = s.trim();
    t.contains('-') && t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

fn starts_block(s: &str) -> bool {
    s.starts_with("```") || heading(s).is_some() || s.starts_with('>') || list_marker(s).is_some() || is_rule(s)
}

fn parse_blocks(lines: &[&str]) -> Vec<Block> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim_end();
        let s = line.trim_start();
        if s.is_empty() {
            i += 1;
            continue;
        }
        if let Some(rest) = s.strip_prefix("```") {
            let lang = rest.trim().to_string();
            let mut code = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].trim_start().starts_with("```") {
                code.push(lines[i]);
                i += 1;
            }
            i += 1;
            out.push(Block::Code(lang, code.join("\n")));
        } else if let Some((level, text)) = heading(s) {
            out.push(Block::Heading(level, parse_inline(text)));
            i += 1;
        } else if is_rule(s) {
            out.push(Block::Rule);
            i += 1;
        } else if s.starts_with('>') {
            let mut inner = Vec::new();
            while i < lines.len() && lines[i].trim_start().starts_with('>') {
                let t = lines[i].trim_start()[1..].strip_prefix(' ').unwrap_or(&lines[i].trim_start()[1..]);
                inner.push(t);
                i += 1;
            }
            out.push(Block::Quote(parse_blocks(&inner)));
        } else if list_marker(s).is_some() {
            out.push(parse_list(lines, &mut i));
        } else if s.starts_with('|') && i + 1 < lines.len() && is_table_sep(lines[i + 1]) {
            let mut rows = vec![table_cells(s).iter().map(|c| parse_inline(c)).collect::<Vec<_>>()];
            i += 2;
            while i < lines.len() && lines[i].trim_start().starts_with('|') {
                rows.push(table_cells(lines[i]).iter().map(|c| parse_inline(c)).collect());
                i += 1;
            }
            let width = rows.iter().map(Vec::len).max().unwrap_or(1);
            for r in &mut rows {
                r.resize(width, vec![]);
            }
            out.push(Block::Table(rows));
        } else if let Some(img) = image_only(s) {
            out.push(img);
            i += 1;
        } else {
            let mut para = vec![s.to_string()];
            i += 1;
            while i < lines.len() {
                let n = lines[i].trim();
                if n.is_empty() || starts_block(n) || (n.starts_with('|') && i + 1 < lines.len() && is_table_sep(lines[i + 1])) {
                    break;
                }
                para.push(n.to_string());
                i += 1;
            }
            out.push(Block::Para(parse_inline(&para.join(" "))));
        }
    }
    out
}

fn image_only(s: &str) -> Option<Block> {
    let rest = s.strip_prefix("![")?;
    let close = rest.find("](")?;
    let alt = &rest[..close];
    let tail = &rest[close + 2..];
    let end = tail.find(')')?;
    if !tail[end + 1..].trim().is_empty() {
        return None;
    }
    Some(Block::Image(tail[..end].trim().to_string(), alt.to_string()))
}

fn parse_list(lines: &[&str], i: &mut usize) -> Block {
    let base = indent_of(lines[*i]);
    let (ordered, start, _) = list_marker(lines[*i].trim_start()).unwrap_or((false, 1, 2));
    let mut items = Vec::new();
    while *i < lines.len() {
        let line = lines[*i].trim_end();
        if line.trim().is_empty() {
            // A blank line continues the list only if another item or a continuation comes after it.
            let next = lines[*i + 1..].iter().find(|l| !l.trim().is_empty());
            match next {
                Some(n) if indent_of(n) > base || (indent_of(n) == base && list_marker(n.trim_start()).is_some_and(|m| m.0 == ordered)) => {
                    *i += 1;
                    continue;
                }
                _ => break,
            }
        }
        let ind = indent_of(line);
        let s = line.trim_start();
        let Some((o, _, mlen)) = list_marker(s) else { break };
        if ind < base || o != ordered || ind >= base + 2 {
            break;
        }
        let mut content = &s[mlen..];
        let mut checked = None;
        for (p, c) in [("[ ] ", false), ("[x] ", true), ("[X] ", true)] {
            if let Some(r) = content.strip_prefix(p) {
                content = r;
                checked = Some(c);
            }
        }
        if checked.is_none() && matches!(content, "[ ]" | "[x]" | "[X]") {
            checked = Some(content != "[ ]");
            content = "";
        }
        let offset = ind + mlen;
        *i += 1;
        let mut sub: Vec<&str> = Vec::new();
        while *i < lines.len() {
            let l = lines[*i];
            if l.trim().is_empty() {
                sub.push("");
                *i += 1;
                continue;
            }
            let li = indent_of(l);
            if li <= base {
                break;
            }
            sub.push(&l[li.min(offset).min(l.len())..]);
            *i += 1;
        }
        // Trailing blank lines belong to what follows.
        while sub.last().is_some_and(|l| l.is_empty()) {
            sub.pop();
            *i -= 1;
        }
        let mut blocks = vec![Block::Para(parse_inline(content))];
        blocks.extend(parse_blocks(&sub));
        items.push(Item { checked, blocks });
    }
    let task = !items.is_empty() && items.iter().all(|it| it.checked.is_some());
    Block::List { ordered: ordered && !task, task, start, items }
}

/// Inline Markdown text → runs with marks (bold, italic, strikethrough, code, links).
pub fn parse_inline(s: &str) -> Vec<Run> {
    let mut runs = Vec::new();
    inline_into(s, &[], &mut runs);
    merge_runs(runs)
}

fn push_text(runs: &mut Vec<Run>, text: &str, marks: &[(String, Any)]) {
    if !text.is_empty() {
        runs.push(Run { text: text.to_string(), marks: marks.to_vec() });
    }
}

fn inline_into(s: &str, base: &[(String, Any)], runs: &mut Vec<Run>) {
    let mut marks: Vec<(String, Any)> = base.to_vec();
    let mut buf = String::new();
    let mut i = 0;
    let b = s.as_bytes();
    let toggle = |marks: &mut Vec<(String, Any)>, name: &str| {
        if let Some(p) = marks.iter().position(|(n, _)| n == name) {
            marks.remove(p);
        } else {
            marks.push(mark(name));
        }
    };
    while i < s.len() {
        let rest = &s[i..];
        let has = |m: &Vec<(String, Any)>, n: &str| m.iter().any(|(x, _)| x == n);
        if b[i] == b'\\' && i + 1 < s.len() && s[i + 1..].chars().next().is_some_and(|c| c.is_ascii_punctuation()) {
            let c = s[i + 1..].chars().next().unwrap_or('\\');
            buf.push(c);
            i += 1 + c.len_utf8();
            continue;
        }
        if b[i] == b'`' {
            if let Some(end) = rest[1..].find('`') {
                push_text(runs, &buf, &marks);
                buf.clear();
                let mut m = marks.clone();
                m.push(mark("code"));
                push_text(runs, &rest[1..1 + end], &m);
                i += end + 2;
                continue;
            }
        }
        if b[i] == b'[' {
            if let Some(close) = rest.find("](") {
                if let Some(end) = rest[close + 2..].find(')') {
                    let label = &rest[1..close];
                    let href = rest[close + 2..close + 2 + end].trim();
                    if !label.is_empty() && !href.is_empty() && !label.contains('[') {
                        push_text(runs, &buf, &marks);
                        buf.clear();
                        let mut m = marks.clone();
                        m.push(("link".to_string(), Any::Map(Arc::new(HashMap::from([("href".to_string(), Any::from(href))])))));
                        inline_into(label, &m, runs);
                        i += close + 3 + end;
                        continue;
                    }
                }
            }
        }
        let pairs: [(&str, &str); 5] = [("**", "bold"), ("__", "bold"), ("~~", "strike"), ("*", "italic"), ("_", "italic")];
        let mut matched = false;
        for (tok, name) in pairs {
            if !rest.starts_with(tok) {
                continue;
            }
            // `_` only counts at the start or end of a word (not in "file_name").
            if tok == "_" || tok == "__" {
                let prev = s[..i].chars().last();
                let next = s[i + tok.len()..].chars().next();
                let opening = !has(&marks, name);
                let ok = if opening { prev.is_none_or(|c| !c.is_alphanumeric()) } else { next.is_none_or(|c| !c.is_alphanumeric()) };
                if !ok {
                    continue;
                }
            }
            let opening = !has(&marks, name);
            // Only opened if there's something to close it with.
            if opening && !rest[tok.len()..].contains(tok) {
                continue;
            }
            if opening && rest[tok.len()..].starts_with(' ') {
                continue;
            }
            push_text(runs, &buf, &marks);
            buf.clear();
            toggle(&mut marks, name);
            i += tok.len();
            matched = true;
            break;
        }
        if matched {
            continue;
        }
        let c = rest.chars().next().unwrap_or(' ');
        buf.push(c);
        i += c.len_utf8();
    }
    push_text(runs, &buf, &marks);
}

fn merge_runs(runs: Vec<Run>) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    for r in runs {
        match out.last_mut() {
            Some(last) if last.marks == r.marks => last.text.push_str(&r.text),
            _ => out.push(r),
        }
    }
    out
}

// ---------- Blocks → Yjs ----------

fn attrs_of(marks: &[(String, Any)]) -> HashMap<Arc<str>, Any> {
    marks.iter().map(|(k, v)| (Arc::<str>::from(k.as_str()), v.clone())).collect()
}

fn write_runs(txn: &mut TransactionMut, el: &XmlElementRef, runs: &[Run]) {
    if runs.iter().all(|r| r.text.is_empty()) {
        return;
    }
    let text: XmlTextRef = el.push_back(txn, XmlTextPrelim::new(""));
    let mut pos = 0u32;
    for r in runs {
        if r.text.is_empty() {
            continue;
        }
        text.insert_with_attributes(txn, pos, &r.text, attrs_of(&r.marks));
        pos += r.text.encode_utf16().count() as u32;
    }
}

fn element<P: XmlFragment>(txn: &mut TransactionMut, parent: &P, index: u32, tag: &str) -> XmlElementRef {
    parent.insert(txn, index, XmlElementPrelim::empty(tag))
}

fn write_block<P: XmlFragment>(txn: &mut TransactionMut, parent: &P, index: u32, block: &Block) {
    match block {
        Block::Para(runs) => {
            let el = element(txn, parent, index, "paragraph");
            write_runs(txn, &el, runs);
        }
        Block::Heading(level, runs) => {
            let el = element(txn, parent, index, "heading");
            el.insert_attribute(txn, "level", Any::from(*level as i64));
            write_runs(txn, &el, runs);
        }
        Block::Quote(blocks) => {
            let el = element(txn, parent, index, "blockquote");
            let empty = [Block::Para(vec![])];
            write_children(txn, &el, if blocks.is_empty() { &empty } else { blocks });
        }
        Block::Code(lang, code) => {
            let el = element(txn, parent, index, "codeBlock");
            if !lang.is_empty() {
                el.insert_attribute(txn, "language", Any::from(lang.as_str()));
            }
            if !code.is_empty() {
                let t: XmlTextRef = el.push_back(txn, XmlTextPrelim::new(""));
                t.insert(txn, 0, code);
            }
        }
        Block::Rule => {
            element(txn, parent, index, "horizontalRule");
        }
        Block::Image(src, alt) => {
            let el = element(txn, parent, index, "image");
            el.insert_attribute(txn, "src", Any::from(src.as_str()));
            if !alt.is_empty() {
                el.insert_attribute(txn, "alt", Any::from(alt.as_str()));
            }
        }
        Block::List { ordered, task, start, items } => {
            let tag = if *task {
                "taskList"
            } else if *ordered {
                "orderedList"
            } else {
                "bulletList"
            };
            let el = element(txn, parent, index, tag);
            if *ordered && *start != 1 {
                el.insert_attribute(txn, "start", Any::from(*start as i64));
            }
            for (n, it) in items.iter().enumerate() {
                let li = element(txn, &el, n as u32, if *task { "taskItem" } else { "listItem" });
                if *task {
                    li.insert_attribute(txn, "checked", Any::Bool(it.checked.unwrap_or(false)));
                }
                // A list item always starts with a paragraph.
                let mut blocks = it.blocks.clone();
                if !matches!(blocks.first(), Some(Block::Para(_))) {
                    blocks.insert(0, Block::Para(vec![]));
                }
                write_children(txn, &li, &blocks);
            }
        }
        Block::Table(rows) => {
            let el = element(txn, parent, index, "table");
            for (r, row) in rows.iter().enumerate() {
                let tr = element(txn, &el, r as u32, "tableRow");
                for (c, cell) in row.iter().enumerate() {
                    let td = element(txn, &tr, c as u32, if r == 0 { "tableHeader" } else { "tableCell" });
                    let p = element(txn, &td, 0, "paragraph");
                    write_runs(txn, &p, cell);
                }
            }
        }
    }
}

fn write_children<P: XmlFragment>(txn: &mut TransactionMut, parent: &P, blocks: &[Block]) {
    let start = parent.len(txn);
    for (n, b) in blocks.iter().enumerate() {
        write_block(txn, parent, start + n as u32, b);
    }
}

/// Appends blocks at the end of the document. If the document is just an empty paragraph, replaces it.
pub fn append_blocks(doc: &Doc, blocks: &[Block]) {
    let frag = doc.get_or_insert_xml_fragment(FIELD);
    let mut txn = doc.transact_mut();
    let only_empty =
        frag.len(&txn) == 1 && matches!(frag.get(&txn, 0), Some(XmlOut::Element(e)) if e.tag().as_ref() == "paragraph" && e.len(&txn) == 0);
    if only_empty {
        frag.remove(&mut txn, 0);
    }
    write_children(&mut txn, &frag, blocks);
}

// ---------- Yjs → Markdown / text ----------

fn attr_str<T: ReadTxn>(txn: &T, el: &XmlElementRef, name: &str) -> Option<String> {
    match el.get_attribute(txn, name)? {
        Out::Any(Any::String(s)) => Some(s.to_string()),
        Out::Any(Any::Number(yrs::any::Number::Int(i))) => Some(i.to_string()),
        Out::Any(Any::Number(yrs::any::Number::Float(n))) => Some(if n.fract() == 0.0 { format!("{}", n as i64) } else { n.to_string() }),
        Out::Any(Any::Bool(b)) => Some(b.to_string()),
        _ => None,
    }
}

fn attr_num<T: ReadTxn>(txn: &T, el: &XmlElementRef, name: &str) -> Option<i64> {
    attr_str(txn, el, name).and_then(|s| s.parse::<f64>().ok()).map(|f| f as i64)
}

fn escape_md(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '*' | '_' | '`' | '[' | ']' | '\\' | '~') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Formatted text of a `Y.XmlText` → Markdown.
fn text_md<T: ReadTxn>(txn: &T, t: &XmlTextRef, plain: bool) -> String {
    let mut out = String::new();
    for d in t.diff(txn, YChange::identity) {
        let Out::Any(Any::String(s)) = &d.insert else { continue };
        if plain {
            out.push_str(s);
            continue;
        }
        let attrs = d.attributes.as_deref();
        let has = |k: &str| attrs.is_some_and(|a| a.contains_key(k));
        if has("code") {
            out.push('`');
            out.push_str(s);
            out.push('`');
            continue;
        }
        let mut piece = escape_md(s);
        if has("strike") {
            piece = format!("~~{piece}~~");
        }
        if has("italic") {
            piece = format!("*{piece}*");
        }
        if has("bold") {
            piece = format!("**{piece}**");
        }
        if let Some(Any::Map(m)) = attrs.and_then(|a| a.get("link")) {
            if let Some(Any::String(href)) = m.get("href") {
                piece = format!("[{piece}]({href})");
            }
        }
        out.push_str(&piece);
    }
    out
}

fn inline_md<T: ReadTxn>(txn: &T, el: &XmlElementRef, plain: bool) -> String {
    let mut out = String::new();
    for c in el.children(txn) {
        match c {
            XmlOut::Text(t) => out.push_str(&text_md(txn, &t, plain)),
            XmlOut::Element(e) => match e.tag().as_ref() {
                "hardBreak" => out.push_str(if plain { "\n" } else { "  \n" }),
                "image" if !plain => out.push_str(&format!(
                    "![{}]({})",
                    attr_str(txn, &e, "alt").unwrap_or_default(),
                    attr_str(txn, &e, "src").unwrap_or_default()
                )),
                "footnote" | "footnoteRef" => {
                    let n = inline_md(txn, &e, true);
                    if !n.is_empty() {
                        out.push_str(&format!(" ({n})"));
                    }
                }
                _ => out.push_str(&inline_md(txn, &e, plain)),
            },
            XmlOut::Fragment(_) => {}
        }
    }
    out
}

fn prefix_lines(s: &str, first: &str, rest: &str) -> String {
    s.lines()
        .enumerate()
        .map(|(i, l)| {
            if i == 0 {
                format!("{first}{l}")
            } else if l.is_empty() {
                String::new()
            } else {
                format!("{rest}{l}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn blocks_md<T: ReadTxn>(txn: &T, parent: &impl XmlFragment, plain: bool) -> Vec<String> {
    let mut out = Vec::new();
    for c in parent.children(txn) {
        let s = match c {
            XmlOut::Element(e) => block_md(txn, &e, plain),
            XmlOut::Text(t) => text_md(txn, &t, plain),
            XmlOut::Fragment(_) => String::new(),
        };
        if !s.is_empty() || !plain {
            out.push(s);
        }
    }
    out
}

fn block_md<T: ReadTxn>(txn: &T, e: &XmlElementRef, plain: bool) -> String {
    let tag = e.tag().to_string();
    match tag.as_str() {
        "paragraph" => inline_md(txn, e, plain),
        "heading" => {
            let level = attr_num(txn, e, "level").unwrap_or(1).clamp(1, 6) as usize;
            let t = inline_md(txn, e, plain);
            if plain { t } else { format!("{} {t}", "#".repeat(level)) }
        }
        "blockquote" => {
            let inner = blocks_md(txn, e, plain).join("\n\n");
            if plain { inner } else { prefix_lines(&inner, "> ", "> ") }
        }
        "codeBlock" => {
            let code: String =
                e.children(txn).filter_map(|c| if let XmlOut::Text(t) = c { Some(t.get_string(txn)) } else { None }).collect();
            if plain { code } else { format!("```{}\n{code}\n```", attr_str(txn, e, "language").unwrap_or_default()) }
        }
        "horizontalRule" => {
            if plain {
                String::new()
            } else {
                "---".into()
            }
        }
        "pageBreak" => String::new(),
        "image" => {
            if plain {
                String::new()
            } else {
                format!("![{}]({})", attr_str(txn, e, "alt").unwrap_or_default(), attr_str(txn, e, "src").unwrap_or_default())
            }
        }
        "bulletList" | "orderedList" | "taskList" => {
            let mut n = attr_num(txn, e, "start").unwrap_or(1);
            let mut items = Vec::new();
            for c in e.children(txn) {
                let XmlOut::Element(li) = c else { continue };
                let marker = match tag.as_str() {
                    "orderedList" => format!("{n}. "),
                    "taskList" => format!("- [{}] ", if attr_str(txn, &li, "checked").as_deref() == Some("true") { "x" } else { " " }),
                    _ => "- ".into(),
                };
                n += 1;
                // A sublist sticks to its paragraph (compact list); other blocks, separated by a blank line.
                let mut body = String::new();
                for c in li.children(txn) {
                    let (s, nested) = match c {
                        XmlOut::Element(b) => {
                            let t = b.tag().to_string();
                            (block_md(txn, &b, plain), matches!(t.as_str(), "bulletList" | "orderedList" | "taskList"))
                        }
                        XmlOut::Text(t) => (text_md(txn, &t, plain), false),
                        XmlOut::Fragment(_) => continue,
                    };
                    if !body.is_empty() {
                        body.push_str(if plain || nested { "\n" } else { "\n\n" });
                    }
                    body.push_str(&s);
                }
                let pad = " ".repeat(marker.len());
                items.push(if plain {
                    prefix_lines(&body, &marker.replace("- ", "• "), "  ")
                } else {
                    prefix_lines(&body, &marker, &pad)
                });
            }
            items.join("\n")
        }
        "table" => {
            let mut rows: Vec<Vec<String>> = Vec::new();
            for r in e.children(txn) {
                let XmlOut::Element(tr) = r else { continue };
                let cells = tr
                    .children(txn)
                    .filter_map(|c| {
                        if let XmlOut::Element(td) = c {
                            Some(blocks_md(txn, &td, plain).join(" ").replace('|', "\\|").replace('\n', " "))
                        } else {
                            None
                        }
                    })
                    .collect();
                rows.push(cells);
            }
            if plain {
                return rows.iter().map(|r| r.join("\t")).collect::<Vec<_>>().join("\n");
            }
            let width = rows.iter().map(Vec::len).max().unwrap_or(0);
            if width == 0 {
                return String::new();
            }
            let mut lines = Vec::new();
            for (i, r) in rows.iter().enumerate() {
                let mut r = r.clone();
                r.resize(width, String::new());
                lines.push(format!("| {} |", r.join(" | ")));
                if i == 0 {
                    lines.push(format!("|{}|", vec![" --- "; width].join("|")));
                }
            }
            lines.join("\n")
        }
        "tableOfContents" => {
            if plain {
                String::new()
            } else {
                "[[table of contents]]".into()
            }
        }
        _ => blocks_md(txn, e, plain).join("\n\n"),
    }
}

fn fragment(doc: &Doc) -> XmlFragmentRef {
    doc.get_or_insert_xml_fragment(FIELD)
}

/// The document in Markdown.
pub fn to_markdown(doc: &Doc) -> String {
    let frag = fragment(doc);
    let txn = doc.transact();
    let parts = blocks_md(&txn, &frag, false);
    let mut s = parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\n\n");
    s.push('\n');
    s
}

/// The document in plain text (paragraphs separated by blank lines).
pub fn to_text(doc: &Doc) -> String {
    let frag = fragment(doc);
    let txn = doc.transact();
    blocks_md(&txn, &frag, true).join("\n\n").trim().to_string()
}

/// Replaces `find` with `replace` throughout the text. Returns how many times. Doesn't cross paragraph boundaries.
pub fn replace_text(doc: &Doc, find: &str, replace: &str, match_case: bool) -> usize {
    if find.is_empty() {
        return 0;
    }
    let frag = fragment(doc);
    let texts: Vec<XmlTextRef> = {
        let txn = doc.transact();
        frag.successors(&txn).filter_map(|n| if let XmlOut::Text(t) = n { Some(t) } else { None }).collect()
    };
    let needle: Vec<char> = if match_case { find.chars().collect() } else { find.to_lowercase().chars().collect() };
    let mut count = 0;
    let mut txn = doc.transact_mut();
    for t in texts {
        // Runs with their formatting, and the full text as characters.
        let chunks: Vec<(String, HashMap<Arc<str>, Any>)> = t
            .diff(&txn, YChange::identity)
            .into_iter()
            .filter_map(|d| {
                if let Out::Any(Any::String(s)) = d.insert {
                    Some((s.to_string(), d.attributes.map(|a| *a).unwrap_or_default()))
                } else {
                    None
                }
            })
            .collect();
        let chars: Vec<char> = chunks.iter().flat_map(|(s, _)| s.chars()).collect();
        let cmp: Vec<char> = if match_case { chars.clone() } else { chars.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect() };
        let mut hits = Vec::new();
        let mut i = 0;
        while needle.len() <= cmp.len() && i + needle.len() <= cmp.len() {
            if cmp[i..i + needle.len()] == needle[..] {
                hits.push(i);
                i += needle.len();
            } else {
                i += 1;
            }
        }
        // Attributes of character i.
        let attrs_at = |i: usize| {
            let mut n = 0;
            for (s, a) in &chunks {
                let len = s.chars().count();
                if i < n + len {
                    return a.clone();
                }
                n += len;
            }
            HashMap::new()
        };
        let u16_at = |i: usize| chars[..i].iter().map(|c| c.len_utf16()).sum::<usize>() as u32;
        for &h in hits.iter().rev() {
            let start = u16_at(h);
            let len = u16_at(h + needle.len()) - start;
            let attrs = attrs_at(h);
            t.remove_range(&mut txn, start, len);
            t.insert_with_attributes(&mut txn, start, replace, attrs);
            count += 1;
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc_from(md: &str) -> Doc {
        let d = crate::office::new_doc();
        append_blocks(&d, &parse_markdown(md));
        d
    }

    #[test]
    fn markdown_roundtrip() {
        let md = "# Título\n\nHola **mundo** y *cursiva* con `código` y [enlace](https://ejemplo.org).\n\n- uno\n- dos\n  - anidado\n\n1. primero\n2. segundo\n\n- [x] hecho\n- [ ] pendiente\n\n> cita\n\n```rust\nfn main() {}\n```\n\n---\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n";
        let d = doc_from(md);
        let out = to_markdown(&d);
        assert!(out.contains("# Título"), "{out}");
        assert!(out.contains("Hola **mundo** y *cursiva* con `código` y [enlace](https://ejemplo.org)."), "{out}");
        assert!(out.contains("- uno\n- dos\n  - anidado"), "{out}");
        assert!(out.contains("1. primero\n2. segundo"), "{out}");
        assert!(out.contains("- [x] hecho\n- [ ] pendiente"), "{out}");
        assert!(out.contains("> cita"), "{out}");
        assert!(out.contains("```rust\nfn main() {}\n```"), "{out}");
        assert!(out.contains("---"), "{out}");
        assert!(out.contains("| A | B |\n| --- | --- |\n| 1 | 2 |"), "{out}");
        let text = to_text(&d);
        assert!(text.starts_with("Título\n\nHola mundo"), "{text}");
    }

    #[test]
    fn replace_keeps_format() {
        let d = doc_from("Hola **Mundo** feliz, mundo.");
        assert_eq!(replace_text(&d, "mundo", "planeta", false), 2);
        assert_eq!(to_markdown(&d).trim(), "Hola **planeta** feliz, planeta.");
        assert_eq!(replace_text(&d, "PLANETA", "x", true), 0);
    }

    #[test]
    fn inline_edge_cases() {
        assert_eq!(parse_inline("archivo_con_guiones y 2 * 3"), vec![Run { text: "archivo_con_guiones y 2 * 3".into(), marks: vec![] }]);
        let runs = parse_inline("a **b** c");
        assert_eq!(runs.len(), 3);
        assert_eq!(runs[1].marks[0].0, "bold");
    }
}
