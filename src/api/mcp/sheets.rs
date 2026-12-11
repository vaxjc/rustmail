//! Herramientas MCP de Hojas de cálculo (sheets_*). Llaman por dentro a `/sheets/...` con la identidad del
//! cliente: mismos permisos que la web. Los cambios llegan en vivo a quien tenga el libro abierto.

use super::{enc, obj, req, s, Api, Tool, ToolError};
use crate::apikeys::Scope;
use axum::http::Method;
use serde_json::{json, Value};

fn rows_schema(desc: &str) -> Value {
    json!({
        "type": "array",
        "description": desc,
        "items": {"type": "array", "items": {"type": ["string", "number", "boolean", "null"]}}
    })
}

const CELLS: &str = "Filas de celdas. Cada celda es texto, número, booleano o null (borra). Las fórmulas son texto que empieza por «=» en sintaxis inglesa: SUM, IF, VLOOKUP… con «,» entre argumentos y «.» decimal (p. ej. \"=SUM(B2:B10)\"). Fechas: texto (\"2026-12-31\") o número de serie.";

pub(super) fn tools() -> Vec<Tool> {
    use Scope::*;
    vec![
        Tool {
            name: "sheets_create",
            title: "Crear hoja de cálculo",
            description: "Crea una hoja de cálculo de RustMail con datos opcionales en una o varias hojas. Con header (por defecto true) la primera fila va en negrita e inmovilizada. Sin parent_id va a la raíz de «Mi unidad». Devuelve el id y la URL para abrirla.",
            scope: Write,
            admin: false,
            schema: || obj(json!({
                "title": {"type": "string"},
                "sheets": {"type": "array", "items": {"type": "object", "properties": {
                    "name": {"type": "string"},
                    "rows": rows_schema(CELLS)
                }, "additionalProperties": false}},
                "header": {"type": "boolean", "default": true},
                "parent_id": {"type": "string", "description": "Carpeta de Drive"}
            }), &["title"]),
        },
        Tool {
            name: "sheets_get_range",
            title: "Leer rango de hoja de cálculo",
            description: "Lee los valores de un rango de una hoja de cálculo de RustMail (id de drive_search con type=sheets). Rango en notación A1 con hoja opcional: \"A1:D20\", \"'Hoja 1'!B:C\". Sin rango, toda el área usada de la primera hoja. Las fórmulas devuelven su último resultado calculado y su texto en «formulas». También lista las hojas del libro.",
            scope: Read,
            admin: false,
            schema: || obj(json!({
                "id": {"type": "string"},
                "range": {"type": "string"},
                "max_cells": {"type": "integer", "minimum": 1, "maximum": 50000, "default": 5000}
            }), &["id"]),
        },
        Tool {
            name: "sheets_update_range",
            title: "Escribir en hoja de cálculo",
            description: "Escribe valores en una hoja de cálculo de RustMail empezando en la esquina superior izquierda del rango (p. ej. \"Hoja 1!B2\"); reemplaza lo que hubiera. Hace falta ser editor.",
            scope: Write,
            admin: false,
            schema: || obj(json!({
                "id": {"type": "string"},
                "range": {"type": "string", "description": "Celda o rango de inicio en notación A1, con hoja opcional"},
                "values": rows_schema(CELLS)
            }), &["id", "range", "values"]),
        },
        Tool {
            name: "sheets_append_rows",
            title: "Añadir filas a hoja de cálculo",
            description: "Añade filas al final de una hoja (debajo de la última fila con datos, desde la columna A). Sin sheet, en la primera hoja. Hace falta ser editor.",
            scope: Write,
            admin: false,
            schema: || obj(json!({
                "id": {"type": "string"},
                "sheet": {"type": "string", "description": "Nombre de la hoja"},
                "values": rows_schema(CELLS)
            }), &["id", "values"]),
        },
    ]
}

pub(super) async fn run(api: &Api, name: &str, args: &Value) -> Result<Value, ToolError> {
    match name {
        "sheets_create" => {
            let mut body = json!({"title": req(args, "title")?, "sheets": args["sheets"].as_array().cloned().unwrap_or_default(), "parent_id": s(args, "parent_id")});
            if let Some(h) = args["header"].as_bool() {
                body["header"] = json!(h);
            }
            let v = api.call(Method::POST, "/sheets/items", Some(body)).await?;
            Ok(json!({"id": v["item"]["id"], "name": v["item"]["name"], "sheets": v["sheets"], "url": v["url"]}))
        }
        "sheets_get_range" => {
            let id = enc(&req(args, "id")?);
            let mut path = format!("/sheets/items/{id}/range");
            let mut q = Vec::new();
            if let Some(r) = s(args, "range") {
                q.push(format!("range={}", enc(&r)));
            }
            if let Some(m) = args["max_cells"].as_u64() {
                q.push(format!("max_cells={m}"));
            }
            if !q.is_empty() {
                path = format!("{path}?{}", q.join("&"));
            }
            api.get(&path).await
        }
        "sheets_update_range" => {
            let id = enc(&req(args, "id")?);
            let body = json!({"range": req(args, "range")?, "values": args["values"]});
            api.call(Method::PUT, &format!("/sheets/items/{id}/range"), Some(body)).await
        }
        "sheets_append_rows" => {
            let id = enc(&req(args, "id")?);
            let body = json!({"sheet": s(args, "sheet"), "values": args["values"]});
            api.call(Method::POST, &format!("/sheets/items/{id}/append"), Some(body)).await
        }
        other => Err(ToolError(format!("Herramienta desconocida «{other}»"))),
    }
}
