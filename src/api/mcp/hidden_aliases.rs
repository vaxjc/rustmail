//! Herramientas MCP de «Ocultar mi correo» (alias aleatorios). Llaman por dentro a `/mail/hidden-aliases`
//! con la identidad del cliente: mismos permisos, alcances y límites que la API.
//! En el Asistente RustMail, crear y activar/desactivar piden confirmación (no están en `READ_ONLY`).

use super::{enc, obj, req, s, Api, Tool, ToolError};
use crate::apikeys::Scope;
use axum::http::Method;
use serde_json::{json, Value};

pub(super) fn tools() -> Vec<Tool> {
    use Scope::*;
    vec![
        Tool {
            name: "list_hidden_aliases",
            title: "Listar alias para ocultar el correo",
            description: "Alias aleatorios del usuario («Ocultar mi correo»): dirección, nota, si está activo, qué pasa al desactivarlo (reject/drop), mensajes recibidos y bloqueados y último uso.",
            scope: Read,
            admin: false,
            schema: || obj(json!({}), &[]),
        },
        Tool {
            name: "create_hidden_alias",
            title: "Crear alias para ocultar el correo",
            description: "Crea una dirección aleatoria (p. ej. nube.parque.42@dominio) que entrega en el buzón del usuario, con una nota opcional para recordar dónde se usó (p. ej. «tienda X»).",
            scope: Write,
            admin: false,
            schema: || obj(json!({"note": {"type": "string", "maxLength": 200}}), &[]),
        },
        Tool {
            name: "toggle_hidden_alias",
            title: "Activar o desactivar un alias",
            description: "Activa o desactiva un alias aleatorio (por id o dirección). Desactivado, el correo que llega se rechaza (on_disabled: reject) o se descarta sin avisar (drop).",
            scope: Write,
            admin: false,
            schema: || obj(json!({
                "alias": {"type": "string", "description": "Id (hal_…) o dirección del alias"},
                "enabled": {"type": "boolean"},
                "on_disabled": {"type": "string", "enum": ["reject", "drop"]}
            }), &["alias", "enabled"]),
        },
    ]
}

fn slim(mut v: Value) -> Value {
    // La lista ya es compacta; se quita lo que no aporta al modelo.
    if let Some(list) = v["aliases"].as_array_mut() {
        for a in list {
            if let Some(o) = a.as_object_mut() {
                o.remove("created_at");
            }
        }
    }
    v
}

pub(super) async fn run(api: &Api, name: &str, args: &Value) -> Result<Value, ToolError> {
    match name {
        "list_hidden_aliases" => Ok(slim(api.get("/mail/hidden-aliases").await?)),
        "create_hidden_alias" => api.call(Method::POST, "/mail/hidden-aliases", Some(json!({"note": s(args, "note").unwrap_or_default()}))).await,
        "toggle_hidden_alias" => {
            let alias = req(args, "alias")?;
            let enabled = args["enabled"].as_bool().ok_or_else(|| ToolError("Falta «enabled» (true o false)".into()))?;
            let mut body = json!({"enabled": enabled});
            if let Some(m) = s(args, "on_disabled") {
                body["on_disabled"] = json!(m);
            }
            api.call(Method::PATCH, &format!("/mail/hidden-aliases/{}", enc(&alias)), Some(body)).await
        }
        other => Err(ToolError(format!("Herramienta desconocida «{other}»"))),
    }
}

#[cfg(test)]
mod tests {
    use crate::apikeys::Scope;
    use serde_json::json;

    /// En el Asistente RustMail: listar va directo; crear y activar/desactivar piden confirmación.
    #[test]
    fn assistant_confirmation_policy() {
        let needs = crate::api::ai_agent::needs_confirmation;
        assert!(!needs("list_hidden_aliases", Scope::Read, &json!({})));
        assert!(needs("create_hidden_alias", Scope::Write, &json!({"note": "x"})));
        assert!(needs("toggle_hidden_alias", Scope::Write, &json!({"alias": "a@b.c", "enabled": false})));
        let names: Vec<&str> = super::tools().iter().map(|t| t.name).collect();
        assert_eq!(names, ["list_hidden_aliases", "create_hidden_alias", "toggle_hidden_alias"]);
    }
}
