//! MCP tools for Presentations (slides_*). Internally they call `/slides/...` with the client's
//! identity: same permissions as the web app. Changes reach anyone with the presentation open live.

use super::{Api, Tool, ToolError, enc, obj, req, s};
use crate::apikeys::Scope;
use axum::http::Method;
use serde_json::{Value, json};

fn slide_props() -> Value {
    json!({
        "title": {"type": "string"},
        "bullets": {"type": "array", "items": {"type": "string"}, "description": "Bullet points (empty on section slides)"},
        "notes": {"type": "string", "description": "Speaker notes"},
        "layout": {"type": "string", "enum": ["title", "title-body", "two-columns", "section", "title-only", "blank", "image-caption"], "description": "Layout; by default it's chosen based on the content"}
    })
}

pub(super) fn tools() -> Vec<Tool> {
    use Scope::*;
    vec![
        Tool {
            name: "slides_create",
            title: "Create presentation",
            description: "Creates a RustMail Presentations presentation with a title and an outline: each slide with a title, bullet points and speaker notes. If the first one isn't a cover slide, one is added with the title and subtitle. Without parent_id it goes to the root of “My Drive”. Returns the id and the URL to open it.",
            scope: Write,
            admin: false,
            schema: || {
                obj(
                    json!({
                        "title": {"type": "string"},
                        "subtitle": {"type": "string", "description": "Cover slide subtitle"},
                        "slides": {"type": "array", "items": {"type": "object", "properties": slide_props(), "required": ["title"], "additionalProperties": false}},
                        "parent_id": {"type": "string", "description": "Drive folder"}
                    }),
                    &["title", "slides"],
                )
            },
        },
        Tool {
            name: "slides_get",
            title: "Read presentation",
            description: "Text outline of a RustMail presentation (id from drive_search with type=slides): per slide, title, texts and speaker notes.",
            scope: Read,
            admin: false,
            schema: || {
                obj(
                    json!({
                        "id": {"type": "string"},
                        "include_notes": {"type": "boolean", "default": true}
                    }),
                    &["id"],
                )
            },
        },
        Tool {
            name: "slides_add_slide",
            title: "Add slide",
            description: "Adds a slide (title, bullet points, notes and optional layout) to a presentation, at the end or at the given position (1 = first). Requires editor access.",
            scope: Write,
            admin: false,
            schema: || {
                let mut p = slide_props();
                p["id"] = json!({"type": "string", "description": "Presentation id"});
                p["position"] = json!({"type": "integer", "minimum": 1, "description": "Position (1 = first); at the end by default"});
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
            Ok(
                json!({"id": v["item"]["id"], "name": v["item"]["name"], "version": v["item"]["version"], "url": v["url"], "slides": v["outline"]["slides"].as_array().map(|a| a.len()).unwrap_or(0), "outline": v["text"]}),
            )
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
        other => Err(ToolError(format!("Unknown tool “{other}”"))),
    }
}
