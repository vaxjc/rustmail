//! MCP tools for Documents (docs_*). Internally they call `/office/...` with the client's
//! identity: same permissions as the web app. Changes reach anyone with the document open live.

use super::{Api, Tool, ToolError, enc, obj, req, s};
use crate::apikeys::Scope;
use axum::http::Method;
use serde_json::{Value, json};

pub(super) fn tools() -> Vec<Tool> {
    use Scope::*;
    vec![
        Tool {
            name: "docs_create",
            title: "Create document",
            description: "Creates a RustMail Documents document with a title and optional content in Markdown (# headings, lists, task lists - [ ], tables, bold, italics, links, code, quotes) or plain text. Without parent_id it goes to the root of “My Drive”. Returns the id and the URL to open it.",
            scope: Write,
            admin: false,
            schema: || {
                obj(
                    json!({
                        "title": {"type": "string"},
                        "markdown": {"type": "string", "description": "Content in Markdown"},
                        "text": {"type": "string", "description": "Content in plain text (if there's no markdown)"},
                        "parent_id": {"type": "string", "description": "Drive folder"}
                    }),
                    &["title"],
                )
            },
        },
        Tool {
            name: "docs_get",
            title: "Read document",
            description: "Content of a RustMail Documents document (id from drive_search with type=doc) in Markdown (default) or plain text.",
            scope: Read,
            admin: false,
            schema: || {
                obj(
                    json!({
                        "id": {"type": "string"},
                        "format": {"type": "string", "enum": ["markdown", "text"], "default": "markdown"}
                    }),
                    &["id"],
                )
            },
        },
        Tool {
            name: "docs_append",
            title: "Append to document",
            description: "Appends content to the end of a document (Markdown or plain text). Requires editor access.",
            scope: Write,
            admin: false,
            schema: || {
                obj(
                    json!({
                        "id": {"type": "string"},
                        "markdown": {"type": "string"},
                        "text": {"type": "string"}
                    }),
                    &["id"],
                )
            },
        },
        Tool {
            name: "docs_replace_text",
            title: "Replace text in document",
            description: "Replaces every occurrence of a text with another in a document (keeps formatting; doesn't span paragraphs). Returns how many were changed. Requires editor access.",
            scope: Write,
            admin: false,
            schema: || {
                obj(
                    json!({
                        "id": {"type": "string"},
                        "find": {"type": "string"},
                        "replace": {"type": "string"},
                        "match_case": {"type": "boolean", "default": false}
                    }),
                    &["id", "find", "replace"],
                )
            },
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
            Ok(
                json!({"id": v["item"]["id"], "name": v["item"]["name"], "version": v["item"]["version"], "format": fmt, "content": v["content"]}),
            )
        }
        "docs_append" => {
            let id = enc(&req(args, "id")?);
            let body = match (args["markdown"].as_str(), args["text"].as_str()) {
                (Some(md), _) => json!({"markdown": md}),
                (None, Some(t)) => json!({"text": t}),
                _ => return Err(ToolError("Provide “markdown” or “text”".into())),
            };
            api.call(Method::POST, &format!("/office/items/{id}/doc/append"), Some(body)).await
        }
        "docs_replace_text" => {
            let id = enc(&req(args, "id")?);
            let body = json!({"find": req(args, "find")?, "replace": args["replace"].as_str().unwrap_or_default(), "match_case": args["match_case"].as_bool().unwrap_or(false)});
            api.call(Method::POST, &format!("/office/items/{id}/doc/replace"), Some(body)).await
        }
        other => Err(ToolError(format!("Unknown tool “{other}”"))),
    }
}
