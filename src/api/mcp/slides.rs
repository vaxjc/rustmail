//! Herramientas MCP de Presentaciones (slides_*). Llaman por dentro a `/slides/...` con la identidad del
//! cliente: mismos permisos que la web. Los cambios llegan en vivo a quien tenga la presentación abierta.

use super::{enc, obj, req, s, Api, Tool, ToolError};
use crate::apikeys::Scope;
use axum::http::Method;
use serde_json::{json, Value};

fn slide_props() -> Value {
    json!({
        "title": {"type": "string"},
        "bullets": {"type": "array", "items": {"type": "string"}, "description": "Viñetas (vacío en diapositivas de sección)"},
        "notes": {"type": "string", "description": "Notas del orador"},
        "layout": {"type": "string", "enum": ["title", "title-body", "two-columns", "section", "title-only", "blank", "image-caption"], "description": "Diseño; por defecto se elige según el contenido"}
    })
}

pub(super) fn tools() -> Vec<Tool> {
    use Scope::*;
    vec![
        Tool {
            name: "slides_create",
            title: "Crear presentación",
            description: "Crea una presentación de RustMail Presentaciones con un título y un esbozo: cada diapositiva con título, viñetas y notas del orador. Si la primera no es una portada se añade una con el título y el subtítulo. Sin parent_id va a la raíz de «Mi unidad». Devuelve el id y la URL para abrirla.",
            scope: Write,
            admin: false,
            schema: || obj(json!({
                "title": {"type": "string"},
                "subtitle": {"type": "string", "description": "Subtítulo de la portada"},
                "slides": {"type": "array", "items": {"type": "object", "properties": slide_props(), "required": ["title"], "additionalProperties": false}},
                "parent_id": {"type": "string", "description": "Carpeta de Drive"}
            }), &["title", "slides"]),
        },
        Tool {
            name: "slides_get",
            title: "Leer presentación",
            description: "Esquema en texto de una presentación de RustMail (id de drive_search con type=slides): por diapositiva, título, textos y notas del orador.",
            scope: Read,
            admin: false,
            schema: || obj(json!({
                "id": {"type": "string"},
                "include_notes": {"type": "boolean", "default": true}
            }), &["id"]),
        },
        Tool {
            name: "slides_add_slide",
            title: "Añadir diapositiva",
            description: "Añade una diapositiva (título, viñetas, notas y diseño opcional) a una presentación, al final o en la posición indicada (1 = primera). Hace falta ser editor.",
            scope: Write,
            admin: false,
            schema: || {
                let mut p = slide_props();
                p["id"] = json!({"type": "string", "description": "Id de la presentación"});
                p["position"] = json!({"type": "integer", "minimum": 1, "description": "Posición (1 = primera); por defecto, al final"});
                obj(p, &["id", "title"])
            },
        },
    ]
}

pub(super) async fn run(api: &Api, name: &str, args: &Value) -> Result<Value, ToolError> {
    match name {
        "slides_create" => {
            let body = json!({"title": req(args, "title")?, "subtitle": s(args, "subtitle").unwrap_or_default(), "slides": args["slides"], "parent_id": s(args, "parent_id")});
            let v = api.call(Method::POST, "/slides/items", Some(body)).await?;
            Ok(json!({"id": v["item"]["id"], "name": v["item"]["name"], "slides": v["slides"], "url": v["url"]}))
        }
        "slides_get" => {
            let id = enc(&req(args, "id")?);
            let notes = if args["include_notes"].as_bool() == Some(false) { "0" } else { "1" };
            let v = api.get(&format!("/slides/items/{id}/outline?notes={notes}")).await?;
            Ok(json!({"id": v["item"]["id"], "name": v["item"]["name"], "version": v["item"]["version"], "url": v["url"], "slides": v["outline"]["slides"].as_array().map(|a| a.len()).unwrap_or(0), "outline": v["text"]}))
        }
        "slides_add_slide" => {
            let id = enc(&req(args, "id")?);
            let mut body = json!({"title": req(args, "title")?, "bullets": args["bullets"].as_array().cloned().unwrap_or_default(), "notes": s(args, "notes").unwrap_or_default()});
            if let Some(l) = s(args, "layout") {
                body["layout"] = json!(l);
            }
            if let Some(p) = args["position"].as_u64() {
                body["position"] = json!(p);
            }
            api.call(Method::POST, &format!("/slides/items/{id}/slides"), Some(body)).await
        }
        other => Err(ToolError(format!("Herramienta desconocida «{other}»"))),
    }
}
