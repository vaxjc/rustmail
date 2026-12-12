//! RustMail Spreadsheets: reading and writing the workbook (Yjs) on the server, for the API and MCP.
//!
//! The format is defined by the client (`web/src/sheets/model/types.ts`): root `sheetOrder` (list of ids),
//! `sheets` (id → sheet map), `names`, `wbSettings` and `calc` (formula results stored by the
//! browser, key `«sheet»!«row»:«col»`). Each sheet has `name`, `rows`/`cols` (lists of stable ids) and
//! `cells`/`styles` (key `«row»:«col»`). A cell value is a number, boolean or text; formulas are
//! text starting with `=` in English syntax (commas as separators, as in .xlsx files).
//!
//! The server doesn't calculate formulas: it returns the last result a browser stored (or nothing).

pub mod http;

use serde_json::{Value, json};
use yrs::{Any, Array, ArrayPrelim, ArrayRef, Doc, Map, MapPrelim, MapRef, Out, ReadTxn, Transact, TransactionMut};

/// Limit of cells read or written at once.
pub const MAX_CELLS: usize = 50_000;
/// Limit of rows and columns in a sheet.
pub const MAX_ROWS: u32 = 1_000_000;
pub const MAX_COLS: u32 = 18_278;
const DEFAULT_ROWS: u32 = 1000;
const DEFAULT_COLS: u32 = 26;

// ---------- A1 addresses ----------

pub fn col_name(mut c: u32) -> String {
    let mut s = Vec::new();
    c += 1;
    while c > 0 {
        let m = (c - 1) % 26;
        s.push(b'A' + m as u8);
        c = (c - 1) / 26;
    }
    s.reverse();
    String::from_utf8(s).unwrap_or_default()
}

fn col_index(s: &str) -> Option<u32> {
    if s.is_empty() || s.len() > 3 {
        return None;
    }
    let mut n: u32 = 0;
    for ch in s.chars() {
        if !ch.is_ascii_alphabetic() {
            return None;
        }
        n = n * 26 + (ch.to_ascii_uppercase() as u32 - 'A' as u32 + 1);
    }
    (n >= 1 && n <= MAX_COLS).then(|| n - 1)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub r1: u32,
    pub c1: u32,
    pub r2: u32,
    pub c2: u32,
}

impl Rect {
    pub fn a1(&self) -> String {
        let a = format!("{}{}", col_name(self.c1), self.r1 + 1);
        if self.r1 == self.r2 && self.c1 == self.c2 { a } else { format!("{a}:{}{}", col_name(self.c2), self.r2 + 1) }
    }
    pub fn cells(&self) -> u64 {
        (self.r2 - self.r1 + 1) as u64 * (self.c2 - self.c1 + 1) as u64
    }
}

/// One end: "B7", "B" (whole column) or "7" (whole row). `$` is ignored.
fn parse_end(s: &str) -> Option<(Option<u32>, Option<u32>)> {
    let s: String = s.trim().chars().filter(|c| *c != '$').collect();
    let split = s.find(|c: char| c.is_ascii_digit()).unwrap_or(s.len());
    let (letters, digits) = s.split_at(split);
    let c = if letters.is_empty() { None } else { Some(col_index(letters)?) };
    let r = if digits.is_empty() {
        None
    } else {
        let n: u32 = digits.parse().ok()?;
        if n == 0 || n > MAX_ROWS {
            return None;
        }
        Some(n - 1)
    };
    if c.is_none() && r.is_none() {
        return None;
    }
    Some((r, c))
}

/// "'My sheet'!A1:C10", "Sheet1!B:B", "A1", "3:5"… Returns the sheet name (if present) and the range;
/// for whole columns or rows the open end is later trimmed to the used area.
pub fn parse_range(input: &str) -> Option<(Option<String>, Rect, bool)> {
    let input = input.trim();
    let (sheet, rest) = match input.rfind('!') {
        Some(i) => {
            let name = input[..i].trim();
            let name = if name.len() >= 2 && name.starts_with('\'') && name.ends_with('\'') {
                name[1..name.len() - 1].replace("''", "'")
            } else {
                name.to_string()
            };
            (Some(name), &input[i + 1..])
        }
        None => (None, input),
    };
    let mut parts = rest.split(':');
    let a = parse_end(parts.next()?)?;
    let b = match parts.next() {
        Some(p) => parse_end(p)?,
        None => a,
    };
    if parts.next().is_some() {
        return None;
    }
    let open = a.0.is_none() || a.1.is_none() || b.0.is_none() || b.1.is_none();
    // A single column or row end without the other type (e.g. "A1:B") isn't valid.
    if (a.0.is_none()) != (b.0.is_none()) || (a.1.is_none()) != (b.1.is_none()) {
        return None;
    }
    let r1 = a.0.unwrap_or(0).min(b.0.unwrap_or(0));
    let r2 = a.0.unwrap_or(MAX_ROWS - 1).max(b.0.unwrap_or(MAX_ROWS - 1));
    let c1 = a.1.unwrap_or(0).min(b.1.unwrap_or(0));
    let c2 = a.1.unwrap_or(MAX_COLS - 1).max(b.1.unwrap_or(MAX_COLS - 1));
    Some((sheet.filter(|s| !s.is_empty()), Rect { r1, c1, r2, c2 }, open))
}

pub fn quote_sheet(name: &str) -> String {
    if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') && !name.chars().next().unwrap().is_ascii_digit() {
        name.to_string()
    } else {
        format!("'{}'", name.replace('\'', "''"))
    }
}

// ---------- Y.Doc access ----------

fn uid(prefix: &str) -> String {
    // Short, unique ids (the browser's start with "_"; these with "x").
    let u = ulid::Ulid::generate().to_string().to_lowercase();
    format!("x{prefix}{}", &u[u.len() - 12..])
}

fn any(v: &Value) -> Any {
    Any::from_json(&v.to_string()).unwrap_or(Any::Null)
}

fn any_json(a: &Any) -> Value {
    let mut s = String::new();
    a.to_json(&mut s);
    serde_json::from_str(&s).unwrap_or(Value::Null)
}

fn out_json<T: ReadTxn>(txn: &T, v: &Out) -> Value {
    match v {
        Out::Any(a) => any_json(a),
        Out::YMap(m) => Value::Object(m.iter(txn).map(|(k, v)| (k.to_string(), out_json(txn, &v))).collect()),
        Out::YArray(a) => Value::Array(a.iter(txn).map(|v| out_json(txn, &v)).collect()),
        _ => Value::Null,
    }
}

fn str_of(v: Option<Out>) -> Option<String> {
    match v {
        Some(Out::Any(Any::String(s))) => Some(s.to_string()),
        _ => None,
    }
}

fn ids_of<T: ReadTxn>(txn: &T, a: &ArrayRef) -> Vec<String> {
    a.iter(txn).filter_map(|v| if let Out::Any(Any::String(s)) = v { Some(s.to_string()) } else { None }).collect()
}

/// Resolved sheet: id, name, map and row and column ids.
struct SheetRef {
    id: String,
    name: String,
    map: MapRef,
    rows: ArrayRef,
    cols: ArrayRef,
}

fn sheet_maps<T: ReadTxn>(txn: &T, doc_sheets: &MapRef, order: &ArrayRef) -> Vec<SheetRef> {
    let mut out = Vec::new();
    for id in ids_of(txn, order) {
        let Some(Out::YMap(m)) = doc_sheets.get(txn, &id) else { continue };
        let (Some(Out::YArray(rows)), Some(Out::YArray(cols))) = (m.get(txn, "rows"), m.get(txn, "cols")) else { continue };
        let name = str_of(m.get(txn, "name")).unwrap_or_default();
        out.push(SheetRef { id, name, map: m, rows, cols });
    }
    out
}

fn find_sheet(all: Vec<SheetRef>, name: Option<&str>) -> Result<SheetRef, String> {
    match name {
        None => all.into_iter().next().ok_or_else(|| "The workbook has no sheets".to_string()),
        Some(n) => {
            let low = n.to_lowercase();
            let names: Vec<String> = all.iter().map(|s| s.name.clone()).collect();
            all.into_iter()
                .find(|s| s.name.to_lowercase() == low)
                .ok_or_else(|| format!("Sheet \"{n}\" doesn't exist (sheets: {})", names.join(", ")))
        }
    }
}

fn child_map<T: ReadTxn>(txn: &T, sheet: &MapRef, key: &str) -> Option<MapRef> {
    match sheet.get(txn, key) {
        Some(Out::YMap(m)) => Some(m),
        _ => None,
    }
}

/// List of sheets with their used area.
pub fn sheets_info(doc: &Doc) -> Value {
    let order = doc.get_or_insert_array("sheetOrder");
    let sheets = doc.get_or_insert_map("sheets");
    let txn = doc.transact();
    let list: Vec<Value> = sheet_maps(&txn, &sheets, &order)
        .iter()
        .map(|s| {
            let (rows, cols) = used_size(&txn, s);
            json!({"id": s.id, "name": s.name, "rows": rows, "cols": cols})
        })
        .collect();
    Value::Array(list)
}

/// Used rows and columns (last cell with a value + 1).
fn used_size<T: ReadTxn>(txn: &T, s: &SheetRef) -> (u32, u32) {
    let Some(cells) = child_map(txn, &s.map, "cells") else { return (0, 0) };
    let row_idx: std::collections::HashMap<String, u32> =
        ids_of(txn, &s.rows).into_iter().enumerate().map(|(i, id)| (id, i as u32)).collect();
    let col_idx: std::collections::HashMap<String, u32> =
        ids_of(txn, &s.cols).into_iter().enumerate().map(|(i, id)| (id, i as u32)).collect();
    let (mut mr, mut mc) = (0u32, 0u32);
    for (k, _) in cells.iter(txn) {
        let Some((r, c)) = k.split_once(':') else { continue };
        if let (Some(r), Some(c)) = (row_idx.get(r), col_idx.get(c)) {
            mr = mr.max(r + 1);
            mc = mc.max(c + 1);
        }
    }
    (mr, mc)
}

// ---------- Reading ----------

/// Values of a range: `values` (result; formulas with the last stored result) and `formulas`
/// (formula text or `null`).
pub fn get_range(doc: &Doc, range: &str, max_cells: usize) -> Result<Value, String> {
    let (sheet_name, mut rect, open) =
        parse_range(range).ok_or_else(|| format!("Invalid range: \"{range}\" (examples: A1:C10, 'Sheet 1'!B2:D5, A:C)"))?;
    let order = doc.get_or_insert_array("sheetOrder");
    let sheets = doc.get_or_insert_map("sheets");
    let calc = doc.get_or_insert_map("calc");
    let txn = doc.transact();
    let all = sheet_maps(&txn, &sheets, &order);
    let s = find_sheet(all, sheet_name.as_deref())?;
    let row_ids = ids_of(&txn, &s.rows);
    let col_ids = ids_of(&txn, &s.cols);
    if open {
        let (ur, uc) = used_size(&txn, &s);
        rect.r2 = rect.r2.min(ur.max(1) - 1).max(rect.r1);
        rect.c2 = rect.c2.min(uc.max(1) - 1).max(rect.c1);
    }
    rect.r2 = rect.r2.min(row_ids.len().max(1) as u32 - 1).max(rect.r1);
    rect.c2 = rect.c2.min(col_ids.len().max(1) as u32 - 1).max(rect.c1);
    let mut truncated = false;
    let width = (rect.c2 - rect.c1 + 1) as usize;
    if rect.cells() as usize > max_cells {
        let rows = (max_cells / width).max(1) as u32;
        rect.r2 = rect.r1 + rows - 1;
        truncated = true;
        if width > max_cells {
            rect.c2 = rect.c1 + max_cells as u32 - 1;
        }
    }
    let cells = child_map(&txn, &s.map, "cells");
    let mut values = Vec::new();
    let mut formulas = Vec::new();
    let mut any_formula = false;
    for r in rect.r1..=rect.r2 {
        let mut vr = Vec::new();
        let mut fr = Vec::new();
        for c in rect.c1..=rect.c2 {
            let (Some(rid), Some(cid)) = (row_ids.get(r as usize), col_ids.get(c as usize)) else {
                vr.push(Value::Null);
                fr.push(Value::Null);
                continue;
            };
            let key = format!("{rid}:{cid}");
            let raw = cells.as_ref().and_then(|m| m.get(&txn, &key)).map(|o| out_json(&txn, &o)).unwrap_or(Value::Null);
            match &raw {
                Value::String(t) if t.starts_with('=') && t.len() > 1 => {
                    any_formula = true;
                    let cached = calc.get(&txn, &format!("{}!{key}", s.id)).map(|o| out_json(&txn, &o)).unwrap_or(Value::Null);
                    let v = match cached {
                        Value::Object(o) => o.get("e").cloned().unwrap_or(Value::Null),
                        other => other,
                    };
                    vr.push(v);
                    fr.push(raw.clone());
                }
                Value::String(t) if t.starts_with('\'') => {
                    vr.push(Value::String(t[1..].to_string()));
                    fr.push(Value::Null);
                }
                _ => {
                    // Spill cells (arrays): the value is in the calculation cache.
                    let v = if raw.is_null() {
                        calc.get(&txn, &format!("{}!{key}", s.id))
                            .map(|o| out_json(&txn, &o))
                            .filter(|v| !v.is_object())
                            .unwrap_or(Value::Null)
                    } else {
                        raw
                    };
                    vr.push(v);
                    fr.push(Value::Null);
                }
            }
        }
        values.push(Value::Array(vr));
        formulas.push(Value::Array(fr));
    }
    // Trailing empty rows add nothing.
    while values.len() > 1
        && values.last().and_then(|r| r.as_array()).is_some_and(|r| r.iter().all(|v| v.is_null() || v == ""))
        && formulas.last().and_then(|r| r.as_array()).is_some_and(|r| r.iter().all(Value::is_null))
    {
        values.pop();
        formulas.pop();
        rect.r2 -= 1;
    }
    let mut out =
        json!({"sheet": s.name, "range": format!("{}!{}", quote_sheet(&s.name), rect.a1()), "values": values, "truncated": truncated});
    if any_formula {
        out["formulas"] = Value::Array(formulas);
    }
    Ok(out)
}

// ---------- Writing ----------

/// Input value → stored value. `null` or "" clear the cell.
fn raw_of(v: &Value) -> Result<Option<Any>, String> {
    Ok(match v {
        Value::Null => None,
        Value::Bool(b) => Some(Any::Bool(*b)),
        Value::Number(n) => {
            let f = n.as_f64().ok_or("Invalid number")?;
            if !f.is_finite() {
                return Err("Invalid number".into());
            }
            Some(Any::Number(f.into()))
        }
        Value::String(s) if s.is_empty() => None,
        Value::String(s) => {
            if s.chars().count() > 50_000 {
                return Err("Text too long (at most 50,000 characters per cell)".into());
            }
            Some(Any::from(s.as_str()))
        }
        _ => return Err("Each cell must be text, number, boolean or null".into()),
    })
}

fn ensure_len(txn: &mut TransactionMut, arr: &ArrayRef, want: u32, prefix: &str) {
    let have = arr.len(txn);
    if want > have {
        let ids: Vec<String> = (have..want).map(|_| uid(prefix)).collect();
        arr.insert_range(txn, have, ids);
    }
}

fn write_rows(txn: &mut TransactionMut, s: &SheetRef, r0: u32, c0: u32, rows: &[Vec<Any>]) {
    let max_w = rows.iter().map(|r| r.len()).max().unwrap_or(0) as u32;
    ensure_len(txn, &s.rows, r0 + rows.len() as u32, "r");
    ensure_len(txn, &s.cols, c0 + max_w, "c");
    let row_ids = ids_of(txn, &s.rows);
    let col_ids = ids_of(txn, &s.cols);
    let cells = match s.map.get(txn, "cells") {
        Some(Out::YMap(m)) => m,
        _ => s.map.insert(txn, "cells", MapPrelim::default()),
    };
    for (i, row) in rows.iter().enumerate() {
        let rid = &row_ids[(r0 as usize) + i];
        for (j, v) in row.iter().enumerate() {
            let key = format!("{rid}:{}", col_ids[(c0 as usize) + j]);
            if matches!(v, Any::Null) {
                cells.remove(txn, &key);
            } else {
                cells.insert(txn, key, v.clone());
            }
        }
    }
}

fn convert(values: &[Vec<Value>]) -> Result<Vec<Vec<Any>>, String> {
    values
        .iter()
        .enumerate()
        .map(|(i, row)| {
            row.iter()
                .map(|v| raw_of(v).map(|x| x.unwrap_or(Any::Null)))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| format!("Fila {}: {e}", i + 1))
        })
        .collect()
}

fn check_size(values: &[Vec<Value>]) -> Result<(), String> {
    let n: usize = values.iter().map(|r| r.len()).sum();
    if n == 0 {
        return Err("No values to write".into());
    }
    if n > MAX_CELLS {
        return Err(format!("Too many cells at once (at most {MAX_CELLS})"));
    }
    Ok(())
}

/// Writes `values` (rows) starting at the top-left corner of `range`. Returns the written range.
pub fn update_range(doc: &Doc, range: &str, values: &[Vec<Value>]) -> Result<Value, String> {
    check_size(values)?;
    let (sheet_name, rect, _) = parse_range(range).ok_or_else(|| format!("Invalid range: \"{range}\""))?;
    let rows = convert(values)?;
    let width = rows.iter().map(|r| r.len()).max().unwrap_or(0) as u32;
    if rect.r1 + rows.len() as u32 > MAX_ROWS || rect.c1 + width > MAX_COLS {
        return Err("The range goes outside the sheet".into());
    }
    let order = doc.get_or_insert_array("sheetOrder");
    let sheets = doc.get_or_insert_map("sheets");
    let mut txn = doc.transact_mut();
    let all = sheet_maps(&txn, &sheets, &order);
    let s = find_sheet(all, sheet_name.as_deref())?;
    write_rows(&mut txn, &s, rect.r1, rect.c1, &rows);
    let written = Rect { r1: rect.r1, c1: rect.c1, r2: rect.r1 + rows.len() as u32 - 1, c2: rect.c1 + width.max(1) - 1 };
    let n: usize = rows.iter().map(|r| r.len()).sum();
    Ok(json!({"sheet": s.name, "range": format!("{}!{}", quote_sheet(&s.name), written.a1()), "cells": n}))
}

/// Appends rows below the sheet's last row with data (from column A).
pub fn append_rows(doc: &Doc, sheet: Option<&str>, values: &[Vec<Value>]) -> Result<Value, String> {
    check_size(values)?;
    let rows = convert(values)?;
    let order = doc.get_or_insert_array("sheetOrder");
    let sheets = doc.get_or_insert_map("sheets");
    let mut txn = doc.transact_mut();
    let all = sheet_maps(&txn, &sheets, &order);
    let s = find_sheet(all, sheet.filter(|s| !s.trim().is_empty()))?;
    let (used, _) = used_size(&txn, &s);
    if used + rows.len() as u32 > MAX_ROWS {
        return Err("The sheet doesn't allow more rows".into());
    }
    write_rows(&mut txn, &s, used, 0, &rows);
    let width = rows.iter().map(|r| r.len()).max().unwrap_or(1).max(1) as u32;
    let written = Rect { r1: used, c1: 0, r2: used + rows.len() as u32 - 1, c2: width - 1 };
    Ok(json!({"sheet": s.name, "range": format!("{}!{}", quote_sheet(&s.name), written.a1()), "rows": rows.len()}))
}

// ---------- Creating ----------

pub struct NewSheet {
    pub name: String,
    pub rows: Vec<Vec<Value>>,
}

fn clean_name(n: &str, i: usize, used: &mut Vec<String>) -> String {
    let mut name: String = n.chars().filter(|c| !"[]*?/\\:".contains(*c)).collect::<String>().trim().chars().take(100).collect();
    if name.is_empty() {
        name = format!("Sheet {}", i + 1);
    }
    while used.contains(&name.to_lowercase()) {
        name.push_str(" (2)");
    }
    used.push(name.to_lowercase());
    name
}

/// Writes a new workbook into an empty `Doc` (like the client's `initBlankWorkbook`, with data).
pub fn build(doc: &Doc, sheets_in: &[NewSheet], header_bold: bool) -> Result<(), String> {
    let mut converted = Vec::new();
    let total: usize = sheets_in.iter().map(|s| s.rows.iter().map(|r| r.len()).sum::<usize>()).sum();
    if total > MAX_CELLS {
        return Err(format!("Too many cells at once (at most {MAX_CELLS})"));
    }
    for s in sheets_in {
        converted.push(convert(&s.rows)?);
    }
    let order = doc.get_or_insert_array("sheetOrder");
    let sheets = doc.get_or_insert_map("sheets");
    let settings = doc.get_or_insert_map("wbSettings");
    let mut txn = doc.transact_mut();
    settings.insert(&mut txn, "lang", "es");
    settings.insert(&mut txn, "decimal", ",");
    let mut used = Vec::new();
    let list: Vec<(&str, Vec<Vec<Any>>)> = if sheets_in.is_empty() {
        vec![("Sheet 1", Vec::new())]
    } else {
        sheets_in.iter().zip(converted).map(|(s, c)| (s.name.as_str(), c)).collect()
    };
    for (i, (name, rows)) in list.into_iter().enumerate() {
        let name = clean_name(name, i, &mut used);
        let id = if i == 0 { "s1".to_string() } else { uid("s") };
        let n_rows = DEFAULT_ROWS.max(rows.len() as u32 + 100);
        let n_cols = DEFAULT_COLS.max(rows.iter().map(|r| r.len()).max().unwrap_or(0) as u32);
        let m: MapRef = sheets.insert(&mut txn, id.as_str(), MapPrelim::default());
        m.insert(&mut txn, "name", name.as_str());
        let row_ids: Vec<String> = (0..n_rows).map(|r| format!("r{r}")).collect();
        let col_ids: Vec<String> = (0..n_cols).map(|c| format!("c{c}")).collect();
        let ra: ArrayRef = m.insert(&mut txn, "rows", ArrayPrelim::default());
        ra.insert_range(&mut txn, 0, row_ids);
        let ca: ArrayRef = m.insert(&mut txn, "cols", ArrayPrelim::default());
        ca.insert_range(&mut txn, 0, col_ids);
        for k in ["cells", "styles", "rowMeta", "colMeta", "merges", "validations", "condFormats", "charts"] {
            m.insert(&mut txn, k, MapPrelim::default());
        }
        order.push_back(&mut txn, id.as_str());
        let sref = SheetRef { id: id.clone(), name: name.clone(), map: m.clone(), rows: ra, cols: ca };
        write_rows(&mut txn, &sref, 0, 0, &rows);
        if header_bold && rows.len() > 1 {
            if let Some(Out::YMap(styles)) = m.get(&txn, "styles") {
                for (j, v) in rows[0].iter().enumerate() {
                    if !matches!(v, Any::Null) {
                        styles.insert(&mut txn, format!("r0:c{j}"), any(&json!({"b": true})));
                    }
                }
            }
            m.insert(&mut txn, "frozenRows", 1.0);
        }
    }
    Ok(())
}

/// Preview text (first rows of the first sheet, separated by tabs).
pub fn preview(doc: &Doc) -> String {
    match get_range(doc, "A1:J40", 400) {
        Ok(v) => {
            let rows = v["values"].as_array().cloned().unwrap_or_default();
            let text: Vec<String> = rows
                .iter()
                .map(|r| {
                    r.as_array()
                        .into_iter()
                        .flatten()
                        .map(|x| match x {
                            Value::Null => String::new(),
                            Value::String(s) => s.replace(['\t', '\n'], " "),
                            other => other.to_string(),
                        })
                        .collect::<Vec<_>>()
                        .join("\t")
                        .trim_end()
                        .to_string()
                })
                .collect();
            crate::util::truncate_chars(text.join("\n").trim_end(), 1200)
        }
        Err(_) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rangos() {
        assert_eq!(parse_range("A1").unwrap().1, Rect { r1: 0, c1: 0, r2: 0, c2: 0 });
        assert_eq!(parse_range("$B$2:c10").unwrap().1, Rect { r1: 1, c1: 1, r2: 9, c2: 2 });
        let (s, r, open) = parse_range("'Mi hoja'!AA3:B1").unwrap();
        assert_eq!(s.as_deref(), Some("Mi hoja"));
        assert_eq!(r, Rect { r1: 0, c1: 1, r2: 2, c2: 26 });
        assert!(!open);
        let (_, r, open) = parse_range("Hoja1!B:C").unwrap();
        assert!(open);
        assert_eq!((r.c1, r.c2, r.r1), (1, 2, 0));
        assert!(parse_range("A1:B").is_none());
        assert!(parse_range("ZZZZ1").is_none());
        assert!(parse_range("A0").is_none());
        assert_eq!(col_name(0), "A");
        assert_eq!(col_name(26), "AA");
        assert_eq!(col_name(701), "ZZ");
        assert_eq!(quote_sheet("Hoja 1"), "'Hoja 1'");
        assert_eq!(quote_sheet("Datos"), "Datos");
    }

    #[test]
    fn crear_leer_escribir() {
        let doc = Doc::new();
        build(
            &doc,
            &[NewSheet {
                name: "Ventas".into(),
                rows: vec![
                    vec![json!("Producto"), json!("Importe")],
                    vec![json!("Lápiz"), json!(1.5)],
                    vec![json!("Total"), json!("=SUM(B2:B2)")],
                ],
            }],
            true,
        )
        .unwrap();
        let v = get_range(&doc, "A1:B3", 1000).unwrap();
        assert_eq!(v["values"][1], json!(["Lápiz", 1.5]));
        assert_eq!(v["formulas"][2][1], json!("=SUM(B2:B2)"));
        assert_eq!(v["range"], json!("Ventas!A1:B3"));
        let a = append_rows(&doc, None, &[vec![json!("Goma"), json!(0.8)]]).unwrap();
        assert_eq!(a["range"], json!("Ventas!A4:B4"));
        let u = update_range(&doc, "Ventas!D1", &[vec![json!(true), Value::Null]]).unwrap();
        assert_eq!(u["range"], json!("Ventas!D1:E1"));
        let all = get_range(&doc, "A:D", 1000).unwrap();
        assert_eq!(all["values"].as_array().unwrap().len(), 4);
        assert_eq!(all["values"][0][3], json!(true));
        assert!(get_range(&doc, "Nada!A1", 10).is_err());
        assert!(preview(&doc).starts_with("Producto\tImporte"));
        let info = sheets_info(&doc);
        assert_eq!(info[0]["rows"], json!(4));
        // Writing outside the current size expands the sheet.
        update_range(&doc, "AD2000", &[vec![json!(1)]]).unwrap();
        assert_eq!(get_range(&doc, "AD2000", 10).unwrap()["values"], json!([[1]]));
    }
}
