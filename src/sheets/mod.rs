//! Hojas de cálculo de RustMail: lectura y escritura del libro (Yjs) en el servidor, para la API y el MCP.
//!
//! El formato lo define el cliente (`web/src/sheets/model/types.ts`): raíz `sheetOrder` (lista de ids),
//! `sheets` (mapa id → hoja), `names`, `wbSettings` y `calc` (resultados de fórmulas que guarda el
//! navegador, clave `«hoja»!«fila»:«col»`). Cada hoja tiene `name`, `rows`/`cols` (listas de ids estables) y
//! `cells`/`styles` (clave `«fila»:«col»`). Un valor de celda es número, booleano o texto; las fórmulas son
//! texto que empieza por `=` en sintaxis inglesa (comas como separador, como en los .xlsx).
//!
//! El servidor no calcula fórmulas: devuelve el último resultado que guardó un navegador (o nada).

pub mod http;

use serde_json::{json, Value};
use yrs::{Any, Array, ArrayPrelim, ArrayRef, Doc, Map, MapPrelim, MapRef, Out, ReadTxn, Transact, TransactionMut};

/// Límite de celdas que se leen o escriben de una vez.
pub const MAX_CELLS: usize = 50_000;
/// Límite de filas y columnas de una hoja.
pub const MAX_ROWS: u32 = 1_000_000;
pub const MAX_COLS: u32 = 18_278;
const DEFAULT_ROWS: u32 = 1000;
const DEFAULT_COLS: u32 = 26;

// ---------- Direcciones A1 ----------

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
        if self.r1 == self.r2 && self.c1 == self.c2 {
            a
        } else {
            format!("{a}:{}{}", col_name(self.c2), self.r2 + 1)
        }
    }
    pub fn cells(&self) -> u64 {
        (self.r2 - self.r1 + 1) as u64 * (self.c2 - self.c1 + 1) as u64
    }
}

/// Un extremo: «B7», «B» (columna entera) o «7» (fila entera). `$` se ignora.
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

/// «'Mi hoja'!A1:C10», «Hoja1!B:B», «A1», «3:5»… Devuelve el nombre de la hoja (si lo lleva) y el rango;
/// en columnas o filas enteras el final abierto se recorta luego al área usada.
pub fn parse_range(input: &str) -> Option<(Option<String>, Rect, bool)> {
    let input = input.trim();
    let (sheet, rest) = match input.rfind('!') {
        Some(i) => {
            let name = input[..i].trim();
            let name = if name.len() >= 2 && name.starts_with('\'') && name.ends_with('\'') { name[1..name.len() - 1].replace("''", "'") } else { name.to_string() };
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
    // Un solo extremo de columna o fila sin el otro tipo (p. ej. «A1:B») no es válido.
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

// ---------- Acceso al Y.Doc ----------

fn uid(prefix: &str) -> String {
    // Ids cortos y únicos (los del navegador empiezan por «_»; estos por «x»).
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

/// Hoja resuelta: id, nombre, mapa e ids de filas y columnas.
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
        None => all.into_iter().next().ok_or_else(|| "El libro no tiene hojas".to_string()),
        Some(n) => {
            let low = n.to_lowercase();
            let names: Vec<String> = all.iter().map(|s| s.name.clone()).collect();
            all.into_iter().find(|s| s.name.to_lowercase() == low).ok_or_else(|| format!("No existe la hoja «{n}» (hojas: {})", names.join(", ")))
        }
    }
}

fn child_map<T: ReadTxn>(txn: &T, sheet: &MapRef, key: &str) -> Option<MapRef> {
    match sheet.get(txn, key) {
        Some(Out::YMap(m)) => Some(m),
        _ => None,
    }
}

/// Lista de hojas con su área usada.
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

/// Filas y columnas usadas (última celda con valor + 1).
fn used_size<T: ReadTxn>(txn: &T, s: &SheetRef) -> (u32, u32) {
    let Some(cells) = child_map(txn, &s.map, "cells") else { return (0, 0) };
    let row_idx: std::collections::HashMap<String, u32> = ids_of(txn, &s.rows).into_iter().enumerate().map(|(i, id)| (id, i as u32)).collect();
    let col_idx: std::collections::HashMap<String, u32> = ids_of(txn, &s.cols).into_iter().enumerate().map(|(i, id)| (id, i as u32)).collect();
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

// ---------- Leer ----------

/// Valores de un rango: `values` (resultado; las fórmulas, con el último resultado guardado) y `formulas`
/// (texto de la fórmula o `null`).
pub fn get_range(doc: &Doc, range: &str, max_cells: usize) -> Result<Value, String> {
    let (sheet_name, mut rect, open) = parse_range(range).ok_or_else(|| format!("Rango no válido: «{range}» (ejemplos: A1:C10, 'Hoja 1'!B2:D5, A:C)"))?;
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
                    // Celdas de desbordamiento (matrices): el valor está en la caché de cálculo.
                    let v = if raw.is_null() { calc.get(&txn, &format!("{}!{key}", s.id)).map(|o| out_json(&txn, &o)).filter(|v| !v.is_object()).unwrap_or(Value::Null) } else { raw };
                    vr.push(v);
                    fr.push(Value::Null);
                }
            }
        }
        values.push(Value::Array(vr));
        formulas.push(Value::Array(fr));
    }
    // Las filas vacías del final no aportan nada.
    while values.len() > 1 && values.last().and_then(|r| r.as_array()).is_some_and(|r| r.iter().all(|v| v.is_null() || v == "")) && formulas.last().and_then(|r| r.as_array()).is_some_and(|r| r.iter().all(Value::is_null)) {
        values.pop();
        formulas.pop();
        rect.r2 -= 1;
    }
    let mut out = json!({"sheet": s.name, "range": format!("{}!{}", quote_sheet(&s.name), rect.a1()), "values": values, "truncated": truncated});
    if any_formula {
        out["formulas"] = Value::Array(formulas);
    }
    Ok(out)
}

// ---------- Escribir ----------

/// Valor de entrada → valor guardado. `null` o "" borran la celda.
fn raw_of(v: &Value) -> Result<Option<Any>, String> {
    Ok(match v {
        Value::Null => None,
        Value::Bool(b) => Some(Any::Bool(*b)),
        Value::Number(n) => {
            let f = n.as_f64().ok_or("Número no válido")?;
            if !f.is_finite() {
                return Err("Número no válido".into());
            }
            Some(Any::Number(f))
        }
        Value::String(s) if s.is_empty() => None,
        Value::String(s) => {
            if s.chars().count() > 50_000 {
                return Err("Texto demasiado largo (máximo 50 000 caracteres por celda)".into());
            }
            Some(Any::from(s.as_str()))
        }
        _ => return Err("Cada celda debe ser texto, número, booleano o null".into()),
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
        .map(|(i, row)| row.iter().map(|v| raw_of(v).map(|x| x.unwrap_or(Any::Null))).collect::<Result<Vec<_>, _>>().map_err(|e| format!("Fila {}: {e}", i + 1)))
        .collect()
}

fn check_size(values: &[Vec<Value>]) -> Result<(), String> {
    let n: usize = values.iter().map(|r| r.len()).sum();
    if n == 0 {
        return Err("No hay valores que escribir".into());
    }
    if n > MAX_CELLS {
        return Err(format!("Demasiadas celdas de una vez (máximo {MAX_CELLS})"));
    }
    Ok(())
}

/// Escribe `values` (filas) empezando en la esquina superior izquierda de `range`. Devuelve el rango escrito.
pub fn update_range(doc: &Doc, range: &str, values: &[Vec<Value>]) -> Result<Value, String> {
    check_size(values)?;
    let (sheet_name, rect, _) = parse_range(range).ok_or_else(|| format!("Rango no válido: «{range}»"))?;
    let rows = convert(values)?;
    let width = rows.iter().map(|r| r.len()).max().unwrap_or(0) as u32;
    if rect.r1 + rows.len() as u32 > MAX_ROWS || rect.c1 + width > MAX_COLS {
        return Err("El rango se sale de la hoja".into());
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

/// Añade filas debajo de la última fila con datos de la hoja (desde la columna A).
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
        return Err("La hoja no admite más filas".into());
    }
    write_rows(&mut txn, &s, used, 0, &rows);
    let width = rows.iter().map(|r| r.len()).max().unwrap_or(1).max(1) as u32;
    let written = Rect { r1: used, c1: 0, r2: used + rows.len() as u32 - 1, c2: width - 1 };
    Ok(json!({"sheet": s.name, "range": format!("{}!{}", quote_sheet(&s.name), written.a1()), "rows": rows.len()}))
}

// ---------- Crear ----------

pub struct NewSheet {
    pub name: String,
    pub rows: Vec<Vec<Value>>,
}

fn clean_name(n: &str, i: usize, used: &mut Vec<String>) -> String {
    let mut name: String = n.chars().filter(|c| !"[]*?/\\:".contains(*c)).collect::<String>().trim().chars().take(100).collect();
    if name.is_empty() {
        name = format!("Hoja {}", i + 1);
    }
    while used.contains(&name.to_lowercase()) {
        name.push_str(" (2)");
    }
    used.push(name.to_lowercase());
    name
}

/// Escribe un libro nuevo en un `Doc` vacío (como `initBlankWorkbook` del cliente, con datos).
pub fn build(doc: &Doc, sheets_in: &[NewSheet], header_bold: bool) -> Result<(), String> {
    let mut converted = Vec::new();
    let total: usize = sheets_in.iter().map(|s| s.rows.iter().map(|r| r.len()).sum::<usize>()).sum();
    if total > MAX_CELLS {
        return Err(format!("Demasiadas celdas de una vez (máximo {MAX_CELLS})"));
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
    let list: Vec<(&str, Vec<Vec<Any>>)> = if sheets_in.is_empty() { vec![("Hoja 1", Vec::new())] } else { sheets_in.iter().zip(converted).map(|(s, c)| (s.name.as_str(), c)).collect() };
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

/// Texto de vista previa (primeras filas de la primera hoja, separadas por tabuladores).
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
        build(&doc, &[NewSheet { name: "Ventas".into(), rows: vec![vec![json!("Producto"), json!("Importe")], vec![json!("Lápiz"), json!(1.5)], vec![json!("Total"), json!("=SUM(B2:B2)")]] }], true).unwrap();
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
        // Escribir fuera del tamaño actual amplía la hoja.
        update_range(&doc, "AD2000", &[vec![json!(1)]]).unwrap();
        assert_eq!(get_range(&doc, "AD2000", 10).unwrap()["values"], json!([[1]]));
    }
}
