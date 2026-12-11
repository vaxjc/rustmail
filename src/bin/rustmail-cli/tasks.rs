//! `rustmail-cli tasks …`

use crate::{
    Ctx,
    cli::TasksCmd,
    error::{Result, usage},
    mail::seg,
    out,
};
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime};
use serde_json::{Value, json};

pub async fn run(ctx: &Ctx, cmd: TasksCmd) -> Result<()> {
    let api = ctx.api()?;
    match cmd {
        TasksCmd::List { list, all, starred } => {
            let lists = api.get("/tasks/lists", &[]).await?;
            let mut q: Vec<(&str, String)> = Vec::new();
            if let Some(l) = &list {
                q.push(("list_id", list_id(&lists, l)?));
            }
            if !all {
                q.push(("completed", "false".into()));
            }
            if starred {
                q.push(("starred", "true".into()));
            }
            let v = api.get("/tasks", &q).await?;
            ctx.show(&v, |v| print_list(v, &lists));
        }
        TasksCmd::Add { title, list, due, notes, starred, parent } => {
            let title = title.join(" ");
            if title.trim().is_empty() {
                return Err(usage("The task title is missing"));
            }
            let mut body = json!({"title": title.trim(), "starred": starred});
            if let Some(l) = &list {
                let lists = api.get("/tasks/lists", &[]).await?;
                body["list_id"] = json!(list_id(&lists, l)?);
            }
            if let Some(d) = &due {
                let (date, time) = parse_due(d)?;
                body["due_date"] = json!(date);
                body["due_time"] = json!(time);
            }
            if let Some(n) = notes {
                body["notes"] = json!(n);
            }
            if let Some(p) = parent {
                body["parent_id"] = json!(seg(&p)?);
            }
            let v = api.post("/tasks", body).await?;
            ctx.show(&v, |v| {
                let t = &v["task"];
                println!("Task created: {}", out::s(t, "id"));
                println!("  {}", out::s(t, "title"));
                let due = due_label(t);
                if !due.is_empty() {
                    println!("  Due: {due}");
                }
            });
        }
        TasksCmd::Done { id, undo } => {
            let action = if undo { "uncomplete" } else { "complete" };
            let v = api.post(&format!("/tasks/{}/{action}", seg(&id)?), json!({})).await?;
            ctx.show(&v, |v| {
                if undo {
                    println!("Task reopened: {}", out::s(&v["task"], "title"));
                } else {
                    println!("Task completed: {}", out::s(&v["task"], "title"));
                    if v["next"].is_object() {
                        let n = &v["next"];
                        println!("  Repeats: next on {} ({})", due_label(n), out::s(n, "id"));
                    }
                }
            });
        }
        TasksCmd::Rm { id } => {
            let v = api.delete(&format!("/tasks/{}", seg(&id)?)).await?;
            ctx.show(&v, |_| println!("Task deleted."));
        }
    }
    Ok(())
}

/// A list's id from its id or its name (case-insensitive).
fn list_id(lists: &Value, wanted: &str) -> Result<String> {
    let w = wanted.trim().to_lowercase();
    out::arr(lists, "lists")
        .iter()
        .find(|l| out::s(l, "id") == wanted.trim() || out::s(l, "name").to_lowercase() == w)
        .map(|l| out::s(l, "id").to_string())
        .ok_or_else(|| usage(format!("List \"{wanted}\" doesn't exist (see `rustmail-cli tasks list`)")))
}

/// "2026-12-11" (all day), "2026-12-11 10:00" (local time) or RFC 3339 → (date, time).
fn parse_due(raw: &str) -> Result<(String, Option<String>)> {
    let t = raw.trim();
    let today = Local::now().date_naive();
    match t.to_lowercase().as_str() {
        "hoy" | "today" => return Ok((today.format("%Y-%m-%d").to_string(), None)),
        "mañana" | "manana" | "tomorrow" => return Ok(((today + chrono::Duration::days(1)).format("%Y-%m-%d").to_string(), None)),
        _ => {}
    }
    if let Ok(d) = NaiveDate::parse_from_str(t, "%Y-%m-%d") {
        return Ok((d.format("%Y-%m-%d").to_string(), None));
    }
    let n = DateTime::parse_from_rfc3339(t).ok().map(|d| d.with_timezone(&Local).naive_local()).or_else(|| {
        ["%Y-%m-%d %H:%M", "%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M:%S"].iter().find_map(|f| NaiveDateTime::parse_from_str(t, f).ok())
    });
    match n {
        Some(n) => Ok((n.format("%Y-%m-%d").to_string(), Some(n.format("%H:%M").to_string()))),
        None => Err(usage(format!("Invalid date: \"{raw}\". Use YYYY-MM-DD, \"YYYY-MM-DD HH:MM\", today or tomorrow"))),
    }
}

fn due_label(t: &Value) -> String {
    let Some(d) = t["due_date"].as_str() else { return String::new() };
    let date = NaiveDate::parse_from_str(d, "%Y-%m-%d").map(|n| n.format("%Y-%m-%d").to_string()).unwrap_or_else(|_| d.to_string());
    match t["due_time"].as_str() {
        Some(h) => format!("{date} {h}"),
        None => date,
    }
}

fn print_list(v: &Value, lists: &Value) {
    let tasks = out::arr(v, "tasks");
    if tasks.is_empty() {
        println!("No tasks.");
        return;
    }
    let name = |id: &str| {
        out::arr(lists, "lists").iter().find(|l| out::s(l, "id") == id).map(|l| out::s(l, "name").to_string()).unwrap_or_default()
    };
    let mut rows: Vec<Vec<String>> = Vec::new();
    // Top-level tasks in order, each followed by its subtasks.
    for t in tasks.iter().filter(|t| t["parent_id"].is_null()) {
        rows.push(row(t, &name(out::s(t, "list_id")), false));
        for s in tasks.iter().filter(|s| s["parent_id"] == t["id"]) {
            rows.push(row(s, "", true));
        }
    }
    // Subtasks whose parent isn't in the result (e.g. when filtering by starred).
    for s in tasks.iter().filter(|s| !s["parent_id"].is_null() && !tasks.iter().any(|t| t["id"] == s["parent_id"])) {
        rows.push(row(s, &name(out::s(s, "list_id")), true));
    }
    out::table(&["ID", "", "DUE", "TITLE", "LIST"], &rows, Some(3));
}

fn row(t: &Value, list: &str, sub: bool) -> Vec<String> {
    let mark = if out::b(t, "completed") {
        "✓"
    } else if out::b(t, "starred") {
        "★"
    } else {
        ""
    };
    let mut title = out::s(t, "title").to_string();
    if t["repeat"].is_object() {
        title.push_str(" ↻");
    }
    if sub {
        title = format!("  ↳ {title}");
    }
    vec![out::s(t, "id").to_string(), mark.to_string(), due_label(t), title, list.to_string()]
}
