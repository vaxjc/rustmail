//! Herramientas MCP de RustMail Drive. Como el resto, llaman por dentro a la API (`/drive/...`) con la
//! identidad del cliente: mismos permisos, alcances y límites.

use super::{enc, obj, query, req, s, time_arg, Api, Tool, ToolError};
use crate::apikeys::Scope;
use axum::http::Method;
use serde_json::{json, Value};

const VIEWS: [&str; 5] = ["my", "shared", "recent", "starred", "trash"];
const TYPES: [&str; 10] = ["folder", "image", "pdf", "video", "audio", "text", "doc", "sheet", "slides", "archive"];

pub(super) fn tools() -> Vec<Tool> {
    use Scope::*;
    vec![
        Tool {
            name: "drive_list",
            title: "Listar archivos de Drive",
            description: "Contenido de una carpeta de Drive (sin folder_id: la raíz de «Mi unidad») o una vista: shared (compartido conmigo), recent (recientes), starred (destacados), trash (papelera). Devuelve id, nombre, tipo, tamaño, propietario y fecha de cada elemento.",
            scope: Read,
            admin: false,
            schema: || obj(json!({
                "folder_id": {"type": "string", "description": "Id de carpeta (de drive_list o drive_search)"},
                "view": {"type": "string", "enum": VIEWS, "default": "my"}
            }), &[]),
        },
        Tool {
            name: "drive_search",
            title: "Buscar en Drive",
            description: "Busca archivos y carpetas por nombre en todo lo que el usuario puede ver (lo suyo y lo compartido con él). Filtros opcionales: type (folder, image, pdf, video, audio, text, doc, sheet, slides, archive), owner (me, others o el correo del propietario) y fechas de modificación after/before (ISO 8601, AAAA-MM-DD o Unix).",
            scope: Read,
            admin: false,
            schema: || obj(json!({
                "q": {"type": "string", "description": "Texto del nombre"},
                "type": {"type": "string", "enum": TYPES},
                "owner": {"type": "string"},
                "after": {"type": "string"},
                "before": {"type": "string"},
                "limit": {"type": "integer", "minimum": 1, "maximum": 200, "default": 50}
            }), &[]),
        },
        Tool {
            name: "drive_get",
            title: "Ver un archivo de Drive",
            description: "Metadatos de un archivo o carpeta (nombre, tipo, tamaño, propietario, ruta, versiones) y, si es un archivo de texto de hasta 256 KB, su contenido en «text».",
            scope: Read,
            admin: false,
            schema: || obj(json!({"id": {"type": "string"}}), &["id"]),
        },
        Tool {
            name: "drive_create_folder",
            title: "Crear carpeta en Drive",
            description: "Crea una carpeta en Drive (sin parent_id, en la raíz de «Mi unidad»).",
            scope: Write,
            admin: false,
            schema: || obj(json!({"name": {"type": "string"}, "parent_id": {"type": "string"}}), &["name"]),
        },
        Tool {
            name: "drive_upload",
            title: "Subir archivo a Drive",
            description: "Sube un archivo a Drive con el contenido en base64 (máximo 10 MB por esta vía). Sin parent_id va a la raíz de «Mi unidad». Para texto, codifica el texto UTF-8 en base64.",
            scope: Write,
            admin: false,
            schema: || obj(json!({
                "name": {"type": "string", "description": "Nombre con extensión, p. ej. «informe.txt»"},
                "data_base64": {"type": "string"},
                "mime": {"type": "string", "description": "Tipo MIME (si no, se deduce de la extensión)"},
                "parent_id": {"type": "string"}
            }), &["name", "data_base64"]),
        },
        Tool {
            name: "drive_move",
            title: "Mover en Drive",
            description: "Mueve archivos o carpetas a otra carpeta (parent_id; «root» = raíz de «Mi unidad»). Solo dentro de las carpetas del mismo propietario.",
            scope: Write,
            admin: false,
            schema: || obj(json!({
                "ids": {"type": "array", "items": {"type": "string"}, "minItems": 1},
                "parent_id": {"type": "string"}
            }), &["ids", "parent_id"]),
        },
        Tool {
            name: "drive_share",
            title: "Compartir en Drive",
            description: "Comparte un archivo o carpeta con una persona o grupo de la organización (email + role: viewer = lector, commenter = comentarista, editor) y/o cambia el enlace (link: off, org = cualquiera de la organización, anyone = cualquiera con el enlace). Devuelve la URL del enlace si está activo.",
            scope: Write,
            admin: false,
            schema: || obj(json!({
                "id": {"type": "string"},
                "email": {"type": "string"},
                "role": {"type": "string", "enum": ["viewer", "commenter", "editor"], "default": "viewer"},
                "link": {"type": "string", "enum": ["off", "org", "anyone"]}
            }), &["id"]),
        },
        Tool {
            name: "drive_trash",
            title: "Mover a la papelera de Drive",
            description: "Mueve archivos o carpetas a la papelera de Drive (se pueden restaurar durante 30 días).",
            scope: Write,
            admin: false,
            schema: || obj(json!({"ids": {"type": "array", "items": {"type": "string"}, "minItems": 1}}), &["ids"]),
        },
    ]
}

/// Lo justo de cada elemento para un modelo.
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
    let ids: Vec<String> = args["ids"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
    if ids.is_empty() {
        return Err(ToolError("Falta al menos un id en «ids»".into()));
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
                other => return Err(ToolError(format!("Vista desconocida «{other}»"))),
            };
            Ok(slim_list(v))
        }
        "drive_search" => {
            let limit = Some(args["limit"].as_i64().unwrap_or(50).clamp(1, 200).to_string());
            let after = time_arg(args, "after")?.map(|t| t.to_string());
            let before = time_arg(args, "before")?.map(|t| t.to_string());
            let q = query(&[("q", s(args, "q")), ("type", s(args, "type")), ("owner", s(args, "owner")), ("after", after), ("before", before), ("limit", limit)]);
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
            let v = api.call(Method::POST, "/drive/folders", Some(json!({"name": req(args, "name")?, "parent_id": s(args, "parent_id")}))).await?;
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
                out["link"] = json!({"audience": v["link"]["audience"], "url": if link == "off" { Value::Null } else { v["link_url"].clone() }});
            }
            if out.as_object().is_some_and(|o| o.is_empty()) {
                return Err(ToolError("Indica «email» (y «role») para compartir con alguien, o «link» para el enlace".into()));
            }
            Ok(out)
        }
        other => Err(ToolError(format!("Herramienta desconocida «{other}»"))),
    }
}
