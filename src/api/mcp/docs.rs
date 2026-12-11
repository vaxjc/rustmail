//! Herramientas MCP de Documentos (docs_*). Llaman por dentro a `/office/...` con la identidad del
//! cliente: mismos permisos que la web. Los cambios llegan en vivo a quien tenga el documento abierto.

use super::{enc, obj, req, s, Api, Tool, ToolError};
use crate::apikeys::Scope;
use axum::http::Method;
use serde_json::{json, Value};

pub(super) fn tools() -> Vec<Tool> {
    use Scope::*;
    vec![
        Tool {
            name: "docs_create",
            title: "Crear documento",
            description: "Crea un documento de RustMail Documentos con título y contenido opcional en Markdown (títulos #, listas, listas de tareas - [ ], tablas, negrita, cursiva, enlaces, código, citas) o en texto plano. Sin parent_id va a la raíz de «Mi unidad». Devuelve el id y la URL para abrirlo.",
            scope: Write,
            admin: false,
            schema: || obj(json!({
                "title": {"type": "string"},
                "markdown": {"type": "string", "description": "Contenido en Markdown"},
                "text": {"type": "string", "description": "Contenido en texto plano (si no hay markdown)"},
                "parent_id": {"type": "string", "description": "Carpeta de Drive"}
            }), &["title"]),
        },
        Tool {
            name: "docs_get",
            title: "Leer documento",
            description: "Contenido de un documento de RustMail Documentos (id de drive_search con type=doc) en Markdown (por defecto) o texto plano.",
            scope: Read,
            admin: false,
            schema: || obj(json!({
                "id": {"type": "string"},
                "format": {"type": "string", "enum": ["markdown", "text"], "default": "markdown"}
            }), &["id"]),
        },
        Tool {
            name: "docs_append",
            title: "Añadir al documento",
            description: "Añade contenido al final de un documento (Markdown o texto plano). Hace falta ser editor.",
            scope: Write,
            admin: false,
            schema: || obj(json!({
                "id": {"type": "string"},
                "markdown": {"type": "string"},
                "text": {"type": "string"}
            }), &["id"]),
        },
        Tool {
            name: "docs_replace_text",
            title: "Reemplazar texto en el documento",
            description: "Sustituye todas las apariciones de un texto por otro en un documento (conserva el formato; no cruza párrafos). Devuelve cuántas se cambiaron. Hace falta ser editor.",
            scope: Write,
            admin: false,
            schema: || obj(json!({
                "id": {"type": "string"},
                "find": {"type": "string"},
                "replace": {"type": "string"},
                "match_case": {"type": "boolean", "default": false}
            }), &["id", "find", "replace"]),
        },
    ]
}

pub(super) async fn run(api: &Api, name: &str, args: &Value) -> Result<Value, ToolError> {
    match name {
        "docs_create" => {
            let mut body = json!({"kind": "doc", "name": req(args, "title")?, "parent_id": s(args, "parent_id")});
            if let Some(md) = args["markdown"].as_str() {
                body["markdown"] = json!(md);
            } else if let Some(t) = args["text"].as_str() {
                body["text"] = json!(t);
            }
            let v = api.call(Method::POST, "/office/items", Some(body)).await?;
            Ok(json!({"id": v["item"]["id"], "name": v["item"]["name"], "version": v["item"]["version"], "url": v["url"]}))
        }
        "docs_get" => {
            let id = enc(&req(args, "id")?);
            let fmt = if s(args, "format").as_deref() == Some("text") { "text" } else { "markdown" };
            let v = api.get(&format!("/office/items/{id}/doc?format={fmt}")).await?;
            Ok(json!({"id": v["item"]["id"], "name": v["item"]["name"], "version": v["item"]["version"], "format": fmt, "content": v["content"]}))
        }
        "docs_append" => {
            let id = enc(&req(args, "id")?);
            let body = match (args["markdown"].as_str(), args["text"].as_str()) {
                (Some(md), _) => json!({"markdown": md}),
                (None, Some(t)) => json!({"text": t}),
                _ => return Err(ToolError("Indica «markdown» o «text»".into())),
            };
            api.call(Method::POST, &format!("/office/items/{id}/doc/append"), Some(body)).await
        }
        "docs_replace_text" => {
            let id = enc(&req(args, "id")?);
            let body = json!({"find": req(args, "find")?, "replace": args["replace"].as_str().unwrap_or_default(), "match_case": args["match_case"].as_bool().unwrap_or(false)});
            api.call(Method::POST, &format!("/office/items/{id}/doc/replace"), Some(body)).await
        }
        other => Err(ToolError(format!("Herramienta desconocida «{other}»"))),
    }
}
