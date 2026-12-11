//! MCP tools for Spreadsheets (sheets_*). Internally they call `/sheets/...` with the client's
//! identity: same permissions as the web app. Changes reach anyone with the workbook open live.

use super::{Api, Tool, ToolError, enc, obj, req, s};
use crate::apikeys::Scope;
use axum::http::Method;
use serde_json::{Value, json};

fn rows_schema(desc: &str) -> Value {
    json!({
        "type": "array",
        "description": desc,
        "items": {"type": "array", "items": {"type": ["string", "number", "boolean", "null"]}}
    })
}

const CELLS: &str = "Rows of cells. Each cell is text, a number, a boolean or null (clears it). Formulas are text starting with “=” in English syntax: SUM, IF, VLOOKUP… with “,” between arguments and “.” as decimal separator (e.g. \"=SUM(B2:B10)\"). Dates: text (\"2026-12-31\") or a serial number.";

pub(super) fn tools() -> Vec<Tool> {
    use Scope::*;
    vec![
        Tool {
            name: "sheets_create",
            title: "Create spreadsheet",
            description: "Creates a RustMail spreadsheet with optional data on one or more sheets. With header (default true) the first row is bold and frozen. Without parent_id it goes to the root of “My Drive”. Returns the id and the URL to open it.",
            scope: Write,
            admin: false,
            schema: || {
                obj(
                    json!({
                        "title": {"type": "string"},
                        "sheets": {"type": "array", "items": {"type": "object", "properties": {
                            "name": {"type": "string"},
                            "rows": rows_schema(CELLS)
                        }, "additionalProperties": false}},
                        "header": {"type": "boolean", "default": true},
                        "parent_id": {"type": "string", "description": "Drive folder"}
                    }),
                    &["title"],
                )
            },
        },
        Tool {
            name: "sheets_get_range",
            title: "Read spreadsheet range",
            description: "Reads the values of a range in a RustMail spreadsheet (id from drive_search with type=sheets). Range in A1 notation with optional sheet: \"A1:D20\", \"'Sheet 1'!B:C\". Without a range, the whole used area of the first sheet. Formulas return their last calculated result and their text in “formulas”. Also lists the workbook's sheets.",
            scope: Read,
            admin: false,
            schema: || {
                obj(
                    json!({
                        "id": {"type": "string"},
                        "range": {"type": "string"},
                        "max_cells": {"type": "integer", "minimum": 1, "maximum": 50000, "default": 5000}
                    }),
                    &["id"],
                )
            },
        },
        Tool {
            name: "sheets_update_range",
            title: "Write to spreadsheet",
            description: "Writes values to a RustMail spreadsheet starting at the top-left corner of the range (e.g. \"Sheet 1!B2\"); replaces whatever was there. Requires editor access.",
            scope: Write,
            admin: false,
            schema: || {
                obj(
                    json!({
                        "id": {"type": "string"},
                        "range": {"type": "string", "description": "Start cell or range in A1 notation, with optional sheet"},
                        "values": rows_schema(CELLS)
                    }),
                    &["id", "range", "values"],
                )
            },
        },
        Tool {
            name: "sheets_append_rows",
            title: "Append rows to spreadsheet",
            description: "Appends rows to the end of a sheet (below the last row with data, from column A). Without sheet, on the first sheet. Requires editor access.",
            scope: Write,
            admin: false,
            schema: || {
                obj(
                    json!({
                        "id": {"type": "string"},
                        "sheet": {"type": "string", "description": "Sheet name"},
                        "values": rows_schema(CELLS)
                    }),
                    &["id", "values"],
                )
            },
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
        other => Err(ToolError(format!("Unknown tool “{other}”"))),
    }
}
