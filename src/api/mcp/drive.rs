//! MCP tools for RustMail Drive. Like the rest, internally they call the API (`/drive/...`) with the
//! client's identity: same permissions, scopes and limits.

use super::{Api, Tool, ToolError, enc, obj, query, req, s, time_arg};
use crate::apikeys::Scope;
use axum::http::Method;
use serde_json::{Value, json};

const VIEWS: [&str; 5] = ["my", "shared", "recent", "starred", "trash"];
const TYPES: [&str; 10] = ["folder", "image", "pdf", "video", "audio", "text", "doc", "sheet", "slides", "archive"];

pub(super) fn tools() -> Vec<Tool> {
    use Scope::*;
    vec![
        Tool {
            name: "drive_list",
            title: "List Drive files",
            description: "Contents of a Drive folder (without folder_id: the root of “My Drive”) or a view: shared (shared with me), recent, starred, trash. Returns the id, name, type, size, owner and date of each item.",
            scope: Read,
            admin: false,
            schema: || {
                obj(
                    json!({
                        "folder_id": {"type": "string", "description": "Folder id (from drive_list or drive_search)"},
                        "view": {"type": "string", "enum": VIEWS, "default": "my"}
                    }),
                    &[],
                )
            },
        },
        Tool {
            name: "drive_search",
            title: "Search Drive",
            description: "Searches files and folders by name across everything the user can see (their own and what's shared with them). Optional filters: type (folder, image, pdf, video, audio, text, doc, sheet, slides, archive), owner (me, others or the owner's email) and modification dates after/before (ISO 8601, YYYY-MM-DD or Unix).",
            scope: Read,
            admin: false,
            schema: || {
                obj(
                    json!({
                        "q": {"type": "string", "description": "Text in the name"},
                        "type": {"type": "string", "enum": TYPES},
                        "owner": {"type": "string"},
                        "after": {"type": "string"},
                        "before": {"type": "string"},
                        "limit": {"type": "integer", "minimum": 1, "maximum": 200, "default": 50}
                    }),
                    &[],
                )
            },
        },
        Tool {
            name: "drive_get",
            title: "View a Drive file",
            description: "Metadata of a file or folder (name, type, size, owner, path, versions) and, if it's a text file up to 256 KB, its content in “text”.",
            scope: Read,
            admin: false,
            schema: || obj(json!({"id": {"type": "string"}}), &["id"]),
        },
        Tool {
            name: "drive_create_folder",
            title: "Create Drive folder",
            description: "Creates a folder in Drive (without parent_id, at the root of “My Drive”).",
            scope: Write,
            admin: false,
            schema: || obj(json!({"name": {"type": "string"}, "parent_id": {"type": "string"}}), &["name"]),
        },
        Tool {
            name: "drive_upload",
            title: "Upload file to Drive",
            description: "Uploads a file to Drive with the content in base64 (maximum 10 MB this way). Without parent_id it goes to the root of “My Drive”. For text, encode the UTF-8 text in base64.",
            scope: Write,
            admin: false,
            schema: || {
                obj(
                    json!({
                        "name": {"type": "string", "description": "Name with extension, e.g. “report.txt”"},
                        "data_base64": {"type": "string"},
                        "mime": {"type": "string", "description": "MIME type (otherwise inferred from the extension)"},
                        "parent_id": {"type": "string"}
                    }),
                    &["name", "data_base64"],
                )
            },
        },
        Tool {
            name: "drive_move",
            title: "Move in Drive",
            description: "Moves files or folders to another folder (parent_id; “root” = root of “My Drive”). Only within folders of the same owner.",
            scope: Write,
            admin: false,
            schema: || {
                obj(
                    json!({
                        "ids": {"type": "array", "items": {"type": "string"}, "minItems": 1},
                        "parent_id": {"type": "string"}
                    }),
                    &["ids", "parent_id"],
                )
            },
        },
        Tool {
            name: "drive_share",
            title: "Share in Drive",
            description: "Shares a file or folder with a person or group in the organization (email + role: viewer, commenter, editor) and/or changes the link (link: off, org = anyone in the organization, anyone = anyone with the link). Returns the link URL if it's active.",
            scope: Write,
            admin: false,
            schema: || {
                obj(
                    json!({
                        "id": {"type": "string"},
                        "email": {"type": "string"},
                        "role": {"type": "string", "enum": ["viewer", "commenter", "editor"], "default": "viewer"},
                        "link": {"type": "string", "enum": ["off", "org", "anyone"]}
                    }),
                    &["id"],
                )
            },
        },
        Tool {
            name: "drive_trash",
            title: "Move to Drive trash",
            description: "Moves files or folders to the Drive trash (they can be restored for 30 days).",
            scope: Write,
            admin: false,
            schema: || obj(json!({"ids": {"type": "array", "items": {"type": "string"}, "minItems": 1}}), &["ids"]),
        },
    ]
}

/// Just enough of each item for a model.
fn slim(v: &Value) -> Value {
    json!({
        "id": v["id"], "name": v["name"], "kind": v["kind"], "mime": v["mime"], "size": v["size"],
        "owner": v["owner_email"], "updated_at": v["updated_at"], "starred": v["starred"], "shared": v["shared"],
        "role": v["role"], "parent_id": v["parent_id"],
    })
}

fn slim_list(v: Value) -> Value {
    let items: Vec<Value> = v["items"].as_array().map(|a| a.iter().map(slim).collect()).unwrap_or_default();
    let mut out = json!({"items": items});
    if !v["folder"].is_null() {
        out["folder"] = slim(&v["folder"]);
        out["path"] = v["path"].clone();
    }
    out
}

fn ids(args: &Value) -> Result<Vec<String>, ToolError> {
    let ids: Vec<String> =
        args["ids"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
    if ids.is_empty() {
        return Err(ToolError("At least one id is missing in “ids”".into()));
    }
    Ok(ids)
}

pub(super) async fn run(api: &Api, name: &str, args: &Value) -> Result<Value, ToolError> {
    match name {
        "drive_list" => {
            let view = s(args, "view").unwrap_or_else(|| "my".into());
            let v = match view.as_str() {
                "my" => api.get(&format!("/drive/items{}", query(&[("parent", s(args, "folder_id"))]))).await?,
                "shared" | "recent" | "starred" | "trash" => api.get(&format!("/drive/{view}")).await?,
                other => return Err(ToolError(format!("Unknown view “{other}”"))),
            };
            Ok(slim_list(v))
        }
        "drive_search" => {
            let limit = Some(args["limit"].as_i64().unwrap_or(50).clamp(1, 200).to_string());
            let after = time_arg(args, "after")?.map(|t| t.to_string());
            let before = time_arg(args, "before")?.map(|t| t.to_string());
            let q = query(&[
                ("q", s(args, "q")),
                ("type", s(args, "type")),
                ("owner", s(args, "owner")),
                ("after", after),
                ("before", before),
                ("limit", limit),
            ]);
            Ok(slim_list(api.get(&format!("/drive/search{q}")).await?))
        }
        "drive_get" => {
            let id = enc(&req(args, "id")?);
            let mut v = api.get(&format!("/drive/items/{id}?text=1")).await?;
            let mut out = json!({"item": slim(&v["item"]), "path": v["path"].take(), "description": v["item"]["description"], "version": v["item"]["version"]});
            if let Some(t) = v.get("text") {
                out["text"] = t.clone();
            }
            if v.get("text_truncated").is_some() {
                out["text_truncated"] = json!(true);
            }
            Ok(out)
        }
        "drive_create_folder" => {
            let v = api
                .call(Method::POST, "/drive/folders", Some(json!({"name": req(args, "name")?, "parent_id": s(args, "parent_id")})))
                .await?;
            Ok(json!({"item": slim(&v["item"])}))
        }
        "drive_upload" => {
            let body = json!({"name": req(args, "name")?, "data": req(args, "data_base64")?, "mime": s(args, "mime"), "parent_id": s(args, "parent_id")});
            let v = api.call(Method::POST, "/drive/files/base64", Some(body)).await?;
            Ok(json!({"item": slim(&v["item"])}))
        }
        "drive_move" => {
            let body = json!({"ids": ids(args)?, "action": "move", "parent_id": req(args, "parent_id")?});
            api.call(Method::POST, "/drive/items/actions", Some(body)).await
        }
        "drive_trash" => api.call(Method::POST, "/drive/items/actions", Some(json!({"ids": ids(args)?, "action": "trash"}))).await,
        "drive_share" => {
            let id = enc(&req(args, "id")?);
            let mut out = json!({});
            if let Some(email) = s(args, "email") {
                let role = s(args, "role").unwrap_or_else(|| "viewer".into());
                let v = api.call(Method::POST, &format!("/drive/items/{id}/shares"), Some(json!({"email": email, "role": role}))).await?;
                out["share"] = v["share"].clone();
            }
            if let Some(link) = s(args, "link") {
                let v = api.call(Method::PUT, &format!("/drive/items/{id}/link"), Some(json!({"audience": link}))).await?;
                out["link"] =
                    json!({"audience": v["link"]["audience"], "url": if link == "off" { Value::Null } else { v["link_url"].clone() }});
            }
            if out.as_object().is_some_and(|o| o.is_empty()) {
                return Err(ToolError("Provide “email” (and “role”) to share with someone, or “link” for the link".into()));
            }
            Ok(out)
        }
        other => Err(ToolError(format!("Unknown tool “{other}”"))),
    }
}
