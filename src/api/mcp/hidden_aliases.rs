//! MCP tools for “Hide my email” (random aliases). Internally they call `/mail/hidden-aliases`
//! with the client's identity: same permissions, scopes and limits as the API.
//! In the RustMail Assistant, creating and enabling/disabling ask for confirmation (they're not in `READ_ONLY`).

use super::{Api, Tool, ToolError, enc, obj, req, s};
use crate::apikeys::Scope;
use axum::http::Method;
use serde_json::{Value, json};

pub(super) fn tools() -> Vec<Tool> {
    use Scope::*;
    vec![
        Tool {
            name: "list_hidden_aliases",
            title: "List aliases for hiding your email",
            description: "The user's random aliases (“Hide my email”): address, note, whether it's active, what happens when it's disabled (reject/drop), messages received and blocked, and last use.",
            scope: Read,
            admin: false,
            schema: || obj(json!({}), &[]),
        },
        Tool {
            name: "create_hidden_alias",
            title: "Create an alias to hide your email",
            description: "Creates a random address (e.g. cloud.park.42@domain) that delivers to the user's mailbox, with an optional note to remember where it was used (e.g. “store X”).",
            scope: Write,
            admin: false,
            schema: || obj(json!({"note": {"type": "string", "maxLength": 200}}), &[]),
        },
        Tool {
            name: "toggle_hidden_alias",
            title: "Enable or disable an alias",
            description: "Enables or disables a random alias (by id or address). When disabled, incoming mail is rejected (on_disabled: reject) or silently discarded (drop).",
            scope: Write,
            admin: false,
            schema: || {
                obj(
                    json!({
                        "alias": {"type": "string", "description": "Alias id (hal_…) or address"},
                        "enabled": {"type": "boolean"},
                        "on_disabled": {"type": "string", "enum": ["reject", "drop"]}
                    }),
                    &["alias", "enabled"],
                )
            },
        },
    ]
}

fn slim(mut v: Value) -> Value {
    // The list is already compact; whatever doesn't help the model is removed.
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
        "create_hidden_alias" => {
            api.call(Method::POST, "/mail/hidden-aliases", Some(json!({"note": s(args, "note").unwrap_or_default()}))).await
        }
        "toggle_hidden_alias" => {
            let alias = req(args, "alias")?;
            let enabled = args["enabled"].as_bool().ok_or_else(|| ToolError("Missing “enabled” (true or false)".into()))?;
            let mut body = json!({"enabled": enabled});
            if let Some(m) = s(args, "on_disabled") {
                body["on_disabled"] = json!(m);
            }
            api.call(Method::PATCH, &format!("/mail/hidden-aliases/{}", enc(&alias)), Some(body)).await
        }
        other => Err(ToolError(format!("Unknown tool “{other}”"))),
    }
}

#[cfg(test)]
mod tests {
    use crate::apikeys::Scope;
    use serde_json::json;

    /// In the RustMail Assistant: listing runs directly; creating and enabling/disabling ask for confirmation.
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
