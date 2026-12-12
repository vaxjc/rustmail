//! MCP (Model Context Protocol) server at `POST /mcp`: stateless “streamable” HTTP, JSON-RPC 2.0,
//! JSON responses (no SSE). Authentication with the same API key (`Bearer obk_…`).
//!
//! Each tool internally calls the HTTP API (`/api/...`) with that key, so it validates,
//! authorizes and rate-limits exactly like the API: MCP has no permissions of its own.

use super::{ApiError, AppState, bearer};
use crate::apikeys::{self, KeyAuth, Scope};
use axum::{
    Json,
    body::{Body, to_bytes},
    extract::State,
    http::{HeaderMap, Method, Request, StatusCode, header},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone};
use serde_json::{Value, json};
use tower::ServiceExt;

/// Documents tools (docs_*).
mod docs;
/// RustMail Drive tools (drive_*).
mod drive;
/// Random aliases to hide your email (*_hidden_alias*).
mod hidden_aliases;
/// Spreadsheets tools (sheets_*).
mod sheets;
/// Presentations tools (slides_*).
mod slides;

const PROTOCOL_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;

pub async fn not_allowed() -> Response {
    (StatusCode::METHOD_NOT_ALLOWED, [(header::ALLOW, "POST")], "This MCP server only accepts POST (no sessions or SSE).").into_response()
}

// ---------- Herramientas ----------

struct Tool {
    name: &'static str,
    title: &'static str,
    description: &'static str,
    scope: Scope,
    /// Admins only.
    admin: bool,
    schema: fn() -> Value,
}

fn obj(props: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": props, "required": required, "additionalProperties": false})
}

fn none() -> Value {
    obj(json!({}), &[])
}

const MARK_ACTIONS: [&str; 16] = [
    "read",
    "unread",
    "star",
    "unstar",
    "archive",
    "inbox",
    "trash",
    "spam",
    "not_spam",
    "important",
    "unimportant",
    "unsnooze",
    "unmute",
    "add_label",
    "remove_label",
    "move_to",
];
/// Actions that go through `/mail/threads/state` (the rest through `/mail/threads/actions`).
const STATE_ACTIONS: [&str; 5] = ["important", "unimportant", "unsnooze", "unmute", "move_to"];
const FOLDERS: [&str; 9] = ["inbox", "starred", "sent", "archive", "spam", "trash", "all", "snoozed", "important"];

fn tools() -> Vec<Tool> {
    let mut t = base_tools();
    t.extend(drive::tools());
    t.extend(docs::tools());
    t.extend(slides::tools());
    t.extend(sheets::tools());
    t.extend(hidden_aliases::tools());
    t
}

fn base_tools() -> Vec<Tool> {
    use Scope::*;
    vec![
        Tool {
            name: "whoami",
            title: "Who am I",
            description: "The user who owns the key (name, email, whether they're an admin).",
            scope: Read,
            admin: false,
            schema: none,
        },
        Tool {
            name: "list_threads",
            title: "List conversations",
            description: "Conversations in a folder, most recent first. Folders: inbox, starred, sent, archive, spam, trash, all, snoozed, important.",
            scope: Read,
            admin: false,
            schema: || {
                obj(
                    json!({
                        "folder": {"type": "string", "enum": FOLDERS, "default": "inbox"},
                        "category": {"type": "string", "enum": ["primary", "promotions", "notifications"], "description": "Inbox only"},
                        "label": {"type": "string", "description": "Label id (see list_labels); without folder, searches all folders"},
                        "limit": {"type": "integer", "minimum": 1, "maximum": 100, "default": 25}
                    }),
                    &[],
                )
            },
        },
        Tool {
            name: "search_mail",
            title: "Search mail",
            description: "Search across all mail (except spam and trash). Operators: from:, to:, subject:, is:unread, is:starred, has:attachment, in:<folder>, label:<name>, after:YYYY-MM-DD, before:YYYY-MM-DD and free text.",
            scope: Read,
            admin: false,
            schema: || {
                obj(json!({"q": {"type": "string"}, "limit": {"type": "integer", "minimum": 1, "maximum": 100, "default": 25}}), &["q"])
            },
        },
        Tool {
            name: "get_thread",
            title: "Read conversation",
            description: "A full conversation with its messages as text.",
            scope: Read,
            admin: false,
            schema: || obj(json!({"id": {"type": "string"}}), &["id"]),
        },
        Tool {
            name: "mail_counts",
            title: "Counters",
            description: "Unread messages per folder and category.",
            scope: Read,
            admin: false,
            schema: none,
        },
        // AI for organizing: what the AI has already triaged (without calling the model).
        Tool {
            name: "list_priority_mail",
            title: "Priority mail",
            description: "Mail the AI triaged as high priority or awaiting a reply in the last few days, with its one-line summary and deadline if any.",
            scope: Read,
            admin: false,
            schema: || {
                obj(
                    json!({
                        "days": {"type": "integer", "minimum": 1, "maximum": 60, "default": 7},
                        "limit": {"type": "integer", "minimum": 1, "maximum": 100, "default": 25}
                    }),
                    &[],
                )
            },
        },
        Tool {
            name: "get_digest",
            title: "Daily digest",
            description: "The last daily digest the AI prepared (date, status and text).",
            scope: Read,
            admin: false,
            schema: none,
        },
        Tool {
            name: "list_followups",
            title: "Follow-ups",
            description: "Sent mail that's waiting for a reply and hasn't received one after the configured days.",
            scope: Read,
            admin: false,
            schema: none,
        },
        Tool {
            name: "send_email",
            title: "Send email",
            description: "Sends an email on behalf of the key's owner, immediately (no “undo”). Supports an alternative sender (from: one of list_identities), HTML, base64 attachments and the user's default signature (signature, on by default). To reply in the same thread, pass reply_to_message_id (id of a message from get_thread).",
            scope: Write,
            admin: false,
            schema: || obj(draft_props(), &["to", "subject", "text"]),
        },
        Tool {
            name: "create_draft",
            title: "Create draft",
            description: "Saves a draft in Drafts without sending it (the user can review it and send it from the web app). For a reply in the same thread, pass reply_to_message_id.",
            scope: Write,
            admin: false,
            schema: || obj(draft_props(), &[]),
        },
        Tool {
            name: "list_drafts",
            title: "List drafts",
            description: "Saved drafts, most recent first, with recipients, subject and text.",
            scope: Read,
            admin: false,
            schema: || obj(json!({"limit": {"type": "integer", "minimum": 1, "maximum": 100, "default": 25}}), &[]),
        },
        Tool {
            name: "send_draft",
            title: "Send draft",
            description: "Sends an existing draft now (id from list_drafts or create_draft).",
            scope: Write,
            admin: false,
            schema: || obj(json!({"id": {"type": "string"}}), &["id"]),
        },
        Tool {
            name: "schedule_email",
            title: "Schedule send",
            description: "Schedules an email to be sent at a specific time. send_at accepts ISO 8601 (“2026-12-11T08:00:00-05:00”), “2026-12-11 08:00” (server time) or Unix seconds; at least one minute in the future. It can be cancelled with cancel_scheduled.",
            scope: Write,
            admin: false,
            schema: || {
                let mut p = draft_props();
                p["send_at"] = json!({"type": "string", "description": "When to send it"});
                obj(p, &["to", "subject", "text", "send_at"])
            },
        },
        Tool {
            name: "list_scheduled",
            title: "Scheduled sends",
            description: "Scheduled emails waiting to be sent, by send date.",
            scope: Read,
            admin: false,
            schema: || obj(json!({"limit": {"type": "integer", "minimum": 1, "maximum": 100, "default": 25}}), &[]),
        },
        Tool {
            name: "cancel_scheduled",
            title: "Cancel scheduled send",
            description: "Cancels a scheduled send; the message goes back to Drafts.",
            scope: Write,
            admin: false,
            schema: || obj(json!({"id": {"type": "string"}}), &["id"]),
        },
        Tool {
            name: "mark_thread",
            title: "Mark conversations",
            description: "Marks as read/unread, stars, archives, moves to trash or spam (or out of them), marks as important, removes the snooze or mute, and adds, removes or moves to a label (add_label, remove_label and move_to need a label_id from list_labels; move_to also archives).",
            scope: Write,
            admin: false,
            schema: || {
                obj(
                    json!({
                        "thread_ids": {"type": "array", "items": {"type": "string"}, "minItems": 1},
                        "action": {"type": "string", "enum": MARK_ACTIONS},
                        "label_id": {"type": "string", "description": "For add_label, remove_label and move_to"}
                    }),
                    &["thread_ids", "action"],
                )
            },
        },
        Tool {
            name: "list_identities",
            title: "Available senders",
            description: "Addresses the user can send from: their own and the aliases that deliver mail to them. Use them in the from field.",
            scope: Read,
            admin: false,
            schema: none,
        },
        Tool {
            name: "list_signatures",
            title: "Signatures",
            description: "The user's signatures and which ones are used by default in new messages and in replies.",
            scope: Read,
            admin: false,
            schema: none,
        },
        // Mailbox management (filters, blocks, auto-reply, snooze, mute).
        Tool {
            name: "list_labels",
            title: "List labels",
            description: "The user's labels with their id, color and unread conversations. Nested ones are named “Parent/Child”.",
            scope: Read,
            admin: false,
            schema: none,
        },
        Tool {
            name: "list_filters",
            title: "List filters",
            description: "Mail filters: criteria and actions applied to each incoming message.",
            scope: Read,
            admin: false,
            schema: none,
        },
        Tool {
            name: "create_filter",
            title: "Create filter",
            description: "Creates a filter for incoming mail. Criteria (at least one): from, to, subject, has_words, not_words (space-separated terms; OR between alternatives), has_attachment, larger_than_mb / smaller_than_mb. Actions (at least one). label is the name of an existing label. forward_to only accepts addresses in the organization or forwarding addresses already confirmed. With apply_existing it's also applied to conversations that already match the criteria.",
            scope: Write,
            admin: false,
            schema: || {
                obj(
                    json!({
                        "from": {"type": "string"}, "to": {"type": "string"}, "subject": {"type": "string"},
                        "has_words": {"type": "string"}, "not_words": {"type": "string"},
                        "has_attachment": {"type": "boolean"},
                        "larger_than_mb": {"type": "number", "exclusiveMinimum": 0}, "smaller_than_mb": {"type": "number", "exclusiveMinimum": 0},
                        "archive": {"type": "boolean", "description": "Skip the Inbox"},
                        "mark_read": {"type": "boolean"}, "star": {"type": "boolean"},
                        "label": {"type": "string", "description": "Label name"},
                        "forward_to": {"type": "string"},
                        "delete": {"type": "boolean", "description": "Send to trash"},
                        "never_spam": {"type": "boolean"}, "important": {"type": "boolean"},
                        "apply_existing": {"type": "boolean", "default": false}
                    }),
                    &[],
                )
            },
        },
        Tool {
            name: "delete_filter",
            title: "Delete filter",
            description: "Deletes a filter by its id (see list_filters).",
            scope: Write,
            admin: false,
            schema: || obj(json!({"id": {"type": "string"}}), &["id"]),
        },
        Tool {
            name: "get_vacation",
            title: "View auto-reply",
            description: "Auto-reply settings and whether it's active now.",
            scope: Read,
            admin: false,
            schema: none,
        },
        Tool {
            name: "set_vacation",
            title: "Set up auto-reply",
            description: "Turns the auto-reply on or off. It replies at most once every 4 days to each sender and never to lists, bulk mail or no-reply addresses. start and end are the first and last day (YYYY-MM-DD, inclusive).",
            scope: Write,
            admin: false,
            schema: || {
                obj(
                    json!({
                        "enabled": {"type": "boolean"},
                        "subject": {"type": "string"},
                        "message": {"type": "string", "description": "Reply text"},
                        "start": {"type": "string"}, "end": {"type": "string"},
                        "contacts_only": {"type": "boolean", "description": "Only to people I've written to"},
                        "internal_only": {"type": "boolean", "description": "Only to people in the organization"}
                    }),
                    &["enabled"],
                )
            },
        },
        Tool {
            name: "snooze_thread",
            title: "Snooze conversations",
            description: "Removes conversations from the Inbox until a date and time (ISO 8601, “YYYY-MM-DD HH:MM” or Unix); then they come back to the top of the Inbox. With an empty until, unsnoozes them.",
            scope: Write,
            admin: false,
            schema: || {
                obj(
                    json!({"thread_ids": {"type": "array", "items": {"type": "string"}, "minItems": 1}, "until": {"type": "string"}}),
                    &["thread_ids"],
                )
            },
        },
        Tool {
            name: "mute_thread",
            title: "Mute conversations",
            description: "Mutes (new replies don't reach the Inbox) or unmutes conversations.",
            scope: Write,
            admin: false,
            schema: || {
                obj(
                    json!({"thread_ids": {"type": "array", "items": {"type": "string"}, "minItems": 1}, "muted": {"type": "boolean", "default": true}}),
                    &["thread_ids"],
                )
            },
        },
        Tool {
            name: "block_sender",
            title: "Block sender",
            description: "Blocks an address (ana@example.com) or a domain (@example.com): their mail will go to Spam. With move_existing, also moves what's already there to Spam.",
            scope: Write,
            admin: false,
            schema: || obj(json!({"address": {"type": "string"}, "move_existing": {"type": "boolean", "default": true}}), &["address"]),
        },
        Tool {
            name: "list_events",
            title: "View calendar",
            description: "Events between two dates. Accepts ISO 8601 (“2026-12-11T10:00:00-05:00”), “2026-12-11”, “2026-12-11 10:00” (server time) or Unix seconds. By default, the next 7 days.",
            scope: Read,
            admin: false,
            schema: || obj(json!({"from": {"type": "string"}, "to": {"type": "string"}}), &[]),
        },
        Tool {
            name: "find_free_time",
            title: "Find free time",
            description: "Free slots in the user's calendar within working hours, to propose or schedule meetings. It takes into account their events and those they're invited to (except declined and all-day ones). With `with` (emails of people in the organization) the slots are free for them too; people outside it come back in unknown_people. Dates as in list_events; by default, the next 7 days. utc_offset_minutes sets the time zone for working hours (e.g. 60 for UTC+01:00; by default, the server's).",
            scope: Read,
            admin: false,
            schema: || {
                obj(
                    json!({
                        "from": {"type": "string"}, "to": {"type": "string"},
                        "with": {"type": "array", "items": {"type": "string"}, "description": "Emails of colleagues who must also be free"},
                        "duration_minutes": {"type": "integer", "minimum": 5, "maximum": 600, "default": 30},
                        "work_start_hour": {"type": "integer", "minimum": 0, "maximum": 23, "default": 9},
                        "work_end_hour": {"type": "integer", "minimum": 1, "maximum": 24, "default": 18},
                        "include_weekends": {"type": "boolean", "default": false},
                        "utc_offset_minutes": {"type": "integer", "minimum": -840, "maximum": 840},
                        "limit": {"type": "integer", "minimum": 1, "maximum": 50, "default": 10}
                    }),
                    &[],
                )
            },
        },
        Tool {
            name: "create_event",
            title: "Create event",
            description: "Creates an event. With with_meet: true it also creates a meeting room and adds the link. Guests receive the invitation by email.",
            scope: Write,
            admin: false,
            schema: || obj(event_props(), &["title", "start"]),
        },
        Tool {
            name: "update_event",
            title: "Change event",
            description: "Changes only the given fields of an event.",
            scope: Write,
            admin: false,
            schema: || {
                let mut p = event_props();
                p["id"] = json!({"type": "string"});
                obj(p, &["id"])
            },
        },
        Tool {
            name: "delete_event",
            title: "Delete event",
            description: "Deletes one of your own events.",
            scope: Write,
            admin: false,
            schema: || obj(json!({"id": {"type": "string"}}), &["id"]),
        },
        Tool {
            name: "list_rooms",
            title: "Meeting rooms",
            description: "Meeting rooms with their link.",
            scope: Read,
            admin: false,
            schema: none,
        },
        Tool {
            name: "create_room",
            title: "Create meeting room",
            description: "Creates a room and returns its link. With a waiting room (default) the host admits each guest; ideal for sales.",
            scope: Write,
            admin: false,
            schema: || obj(json!({"name": {"type": "string"}, "lobby_enabled": {"type": "boolean", "default": true}}), &[]),
        },
        // Tareas.
        Tool {
            name: "list_task_lists",
            title: "Task lists",
            description: "The user's task lists with their id and how many pending tasks each one has. One of them is the user's default list.",
            scope: Read,
            admin: false,
            schema: none,
        },
        Tool {
            name: "list_tasks",
            title: "View tasks",
            description: "The user's tasks in manual order, with subtasks (parent_id), date (due_date YYYY-MM-DD and optional due_time HH:MM, in the user's local time), starred, repeat and linked conversation or event. By default only pending ones from all lists. Filter by list (id or name), starred or date range (due_from/due_to, inclusive).",
            scope: Read,
            admin: false,
            schema: || {
                obj(
                    json!({
                        "list": {"type": "string", "description": "List id or name (see list_task_lists)"},
                        "starred": {"type": "boolean", "description": "Starred only"},
                        "include_completed": {"type": "boolean", "default": false},
                        "due_from": {"type": "string", "description": "YYYY-MM-DD"},
                        "due_to": {"type": "string", "description": "YYYY-MM-DD"},
                        "limit": {"type": "integer", "minimum": 1, "maximum": 500, "default": 100}
                    }),
                    &[],
                )
            },
        },
        Tool {
            name: "create_task",
            title: "Create task",
            description: "Creates a task (at the top of the list) or a subtask (with parent_id). due accepts “2026-12-11” (all day) or “2026-12-11 10:00” / ISO 8601 (with time). repeat repeats it when completed. thread_id links it to an email conversation.",
            scope: Write,
            admin: false,
            schema: || obj(task_props(), &["title"]),
        },
        Tool {
            name: "update_task",
            title: "Change task",
            description: "Changes only the given fields of a task. An empty due removes the date; repeat with freq “none” removes the repetition; list moves it to another list.",
            scope: Write,
            admin: false,
            schema: || {
                let mut p = task_props();
                p["id"] = json!({"type": "string"});
                if let Some(o) = p.as_object_mut() {
                    o.remove("parent_id");
                }
                obj(p, &["id"])
            },
        },
        Tool {
            name: "complete_task",
            title: "Complete task",
            description: "Marks a task as completed (and its subtasks); if it repeats, creates the next one. With completed: false it reopens it.",
            scope: Write,
            admin: false,
            schema: || obj(json!({"id": {"type": "string"}, "completed": {"type": "boolean", "default": true}}), &["id"]),
        },
        Tool {
            name: "delete_task",
            title: "Delete task",
            description: "Deletes a task and its subtasks.",
            scope: Write,
            admin: false,
            schema: || obj(json!({"id": {"type": "string"}}), &["id"]),
        },
        Tool {
            name: "admin_overview",
            title: "Server status",
            description: "Users, domains, outgoing queue and configuration.",
            scope: Read,
            admin: true,
            schema: none,
        },
        Tool {
            name: "list_users",
            title: "List users",
            description: "The organization's accounts.",
            scope: Read,
            admin: true,
            schema: none,
        },
        Tool {
            name: "create_user",
            title: "Create user",
            description: "Creates an account. The domain must exist. Share the password with the person through a secure channel.",
            scope: Admin,
            admin: true,
            schema: || {
                obj(
                    json!({
                        "email": {"type": "string"}, "name": {"type": "string"},
                        "password": {"type": "string", "minLength": 8}, "is_admin": {"type": "boolean", "default": false}
                    }),
                    &["email", "name", "password"],
                )
            },
        },
        Tool {
            name: "update_user",
            title: "Change user",
            description: "Changes the name, admin role or deactivates/activates an account (by email).",
            scope: Admin,
            admin: true,
            schema: || {
                obj(
                    json!({
                        "email": {"type": "string"}, "name": {"type": "string"},
                        "is_admin": {"type": "boolean"}, "disabled": {"type": "boolean"}
                    }),
                    &["email"],
                )
            },
        },
        Tool {
            name: "list_domains",
            title: "List domains",
            description: "Mail domains with their accounts, aliases and catch-all.",
            scope: Read,
            admin: true,
            schema: none,
        },
        Tool {
            name: "add_domain",
            title: "Add domain",
            description: "Registers a mail domain.",
            scope: Admin,
            admin: true,
            schema: || obj(json!({"name": {"type": "string"}}), &["name"]),
        },
        Tool {
            name: "check_domain_dns",
            title: "Check DNS",
            description: "Live-checks a domain's MX, SPF, DKIM and DMARC and says what's missing or doesn't match.",
            scope: Read,
            admin: true,
            schema: || obj(json!({"domain": {"type": "string"}}), &["domain"]),
        },
        Tool {
            name: "list_aliases",
            title: "List aliases",
            description: "Aliases and lists (e.g. sales@ → team).",
            scope: Read,
            admin: true,
            schema: none,
        },
        Tool {
            name: "create_alias",
            title: "Create alias or list",
            description: "Creates an address that delivers to one or more accounts.",
            scope: Admin,
            admin: true,
            schema: || {
                obj(
                    json!({"address": {"type": "string"}, "targets": {"type": "array", "items": {"type": "string"}, "minItems": 1}}),
                    &["address", "targets"],
                )
            },
        },
        Tool {
            name: "update_alias",
            title: "Change an alias's recipients",
            description: "Replaces an alias's recipients.",
            scope: Admin,
            admin: true,
            schema: || {
                obj(
                    json!({"address": {"type": "string"}, "targets": {"type": "array", "items": {"type": "string"}, "minItems": 1}}),
                    &["address", "targets"],
                )
            },
        },
        Tool {
            name: "queue_status",
            title: "Outgoing queue",
            description: "Pending and failed jobs with their last error.",
            scope: Read,
            admin: true,
            schema: none,
        },
        Tool {
            name: "retry_job",
            title: "Retry send",
            description: "Puts a failed job back in the queue.",
            scope: Admin,
            admin: true,
            schema: || obj(json!({"id": {"type": "string"}}), &["id"]),
        },
    ]
}

fn task_props() -> Value {
    json!({
        "title": {"type": "string"},
        "notes": {"type": "string"},
        "list": {"type": "string", "description": "List id or name; by default, the user's default list"},
        "due": {"type": "string", "description": "Date “YYYY-MM-DD” or date and time “YYYY-MM-DD HH:MM” (user's local time)"},
        "starred": {"type": "boolean"},
        "repeat": obj(json!({
            "freq": {"type": "string", "enum": ["daily", "weekly", "monthly", "yearly", "none"]},
            "interval": {"type": "integer", "minimum": 1, "maximum": 999, "default": 1}
        }), &["freq"]),
        "parent_id": {"type": "string", "description": "To create a subtask of this task"},
        "thread_id": {"type": "string", "description": "Linked email conversation (id from list_threads or search_mail)"}
    })
}

/// “2026-12-11” → (date, no time); “2026-12-11 10:00” or ISO 8601 → (date, time) as written.
fn parse_due(v: &str) -> Option<(String, Option<String>)> {
    let v = v.trim();
    if let Ok(d) = NaiveDate::parse_from_str(v, "%Y-%m-%d") {
        return Some((d.format("%Y-%m-%d").to_string(), None));
    }
    let naive = DateTime::parse_from_rfc3339(v).ok().map(|d| d.naive_local()).or_else(|| {
        ["%Y-%m-%d %H:%M", "%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M:%S", "%Y-%m-%dT%H:%M:%S"]
            .iter()
            .find_map(|f| NaiveDateTime::parse_from_str(v, f).ok())
    })?;
    Some((naive.format("%Y-%m-%d").to_string(), Some(naive.format("%H:%M").to_string())))
}

/// A list's id from its id or its name.
async fn task_list_id(api: &Api, v: &str) -> Result<String, ToolError> {
    let lists = api.get("/tasks/lists").await?;
    let items = lists["lists"].as_array().cloned().unwrap_or_default();
    if let Some(l) = items.iter().find(|l| l["id"] == v) {
        return Ok(l["id"].as_str().unwrap_or_default().to_string());
    }
    api.find_id("/tasks/lists", "lists", "name", v, "the list").await
}

/// Body to create or change a task from the tool's arguments.
async fn task_body(api: &Api, args: &Value, creating: bool) -> Result<Value, ToolError> {
    let mut b = json!({});
    if let Some(t) = s(args, "title") {
        b["title"] = json!(t);
    }
    if let Some(n) = args["notes"].as_str() {
        b["notes"] = json!(n);
    }
    if let Some(l) = s(args, "list") {
        b["list_id"] = json!(task_list_id(api, &l).await?);
    }
    match args.get("due") {
        Some(Value::String(d)) if !d.trim().is_empty() => {
            let (date, time) = parse_due(d).ok_or_else(|| ToolError(format!("I don't understand the date “{d}” in “due”")))?;
            b["due_date"] = json!(date);
            b["due_time"] = json!(time);
        }
        Some(Value::String(_)) | Some(Value::Null) if !creating => {
            b["due_date"] = Value::Null;
            b["due_time"] = Value::Null;
        }
        _ => {}
    }
    if let Some(v) = args["starred"].as_bool() {
        b["starred"] = json!(v);
    }
    if let Some(r) = args.get("repeat").filter(|r| r.is_object()) {
        match r["freq"].as_str() {
            Some("none") | None => {
                if !creating {
                    b["repeat"] = Value::Null;
                }
            }
            Some(f) => b["repeat"] = json!({"freq": f, "interval": r["interval"].as_i64().unwrap_or(1)}),
        }
    }
    for k in ["parent_id", "thread_id"] {
        if let Some(v) = s(args, k) {
            b[k] = json!(v);
        }
    }
    Ok(b)
}

/// Tasks without internal fields (saves tokens).
fn slim_tasks(mut v: Value) -> Value {
    if let Some(list) = v["tasks"].as_array_mut() {
        for t in list {
            if let Some(o) = t.as_object_mut() {
                for k in ["created_at", "updated_at", "position"] {
                    o.remove(k);
                }
                o.retain(|_, x| !x.is_null() && x != "");
            }
        }
    }
    v
}

fn event_props() -> Value {
    json!({
        "title": {"type": "string"},
        "start": {"type": "string", "description": "Start (ISO 8601, “YYYY-MM-DD HH:MM” or Unix)"},
        "end": {"type": "string", "description": "End; by default, 30 minutes after the start"},
        "all_day": {"type": "boolean"},
        "description": {"type": "string"},
        "location": {"type": "string"},
        "attendees": {"type": "array", "items": {"type": "string"}},
        "with_meet": {"type": "boolean", "description": "Create a meeting room and add the link"}
    })
}

fn draft_props() -> Value {
    json!({
        "from": {"type": "string", "description": "Sender: the user's address or one of their aliases (see list_identities). By default, their own."},
        "to": {"type": "array", "items": {"type": "string"}},
        "cc": {"type": "array", "items": {"type": "string"}},
        "bcc": {"type": "array", "items": {"type": "string"}},
        "subject": {"type": "string"},
        "text": {"type": "string", "description": "Body in plain text (always; it's the alternative to the HTML)"},
        "html": {"type": "string", "description": "Optional HTML body; it's sanitized before sending"},
        "attachments": {
            "type": "array",
            "description": "Base64 attachments (the total can't exceed the server's maximum message size)",
            "items": obj(json!({
                "filename": {"type": "string"},
                "content_type": {"type": "string"},
                "data_base64": {"type": "string"}
            }), &["filename", "data_base64"])
        },
        "signature": {"type": "boolean", "default": true, "description": "Add the user's default signature (the reply one if there's a reply_to_message_id)"},
        "reply_to_message_id": {"type": "string", "description": "To reply in the same thread (id of a message from get_thread)"}
    })
}

fn escape_html(t: &str) -> String {
    t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Body ready for `/mail/send` or `/mail/drafts`: uploads the attachments and adds the signature.
async fn message_body(api: &Api, args: &Value) -> Result<Value, ToolError> {
    let mut b = draft_body(args);
    if let Some(f) = s(args, "from") {
        b["from"] = json!(f);
    }
    if let Some(h) = s(args, "html") {
        b["html"] = json!(h);
    }
    if args["signature"].as_bool().unwrap_or(true) {
        let sigs = api.get("/mail/signatures").await?;
        let key = if b.get("reply_to_message_id").is_some() { "default_signature_reply" } else { "default_signature_new" };
        if let Some(id) = sigs[key].as_str() {
            if let Some(sig) = sigs["signatures"].as_array().and_then(|l| l.iter().find(|x| x["id"] == id)) {
                let text = b["text"].as_str().unwrap_or("").to_string();
                let sig_text = sig["text"].as_str().unwrap_or("");
                if !sig_text.is_empty() {
                    b["text"] = json!(format!("{text}\n\n-- \n{sig_text}"));
                }
                if let Some(sig_html) = sig["html"].as_str().filter(|h| !h.is_empty()) {
                    // If there's only text, a minimal HTML is built to keep the signature's formatting.
                    let body = match b["html"].as_str() {
                        Some(h) => h.to_string(),
                        None => format!("<div>{}</div>", escape_html(&text).replace('\n', "<br>")),
                    };
                    b["html"] = json!(format!("{body}<br><div data-rustmail-signature=\"1\">-- <br>{sig_html}</div>"));
                }
            }
        }
    }
    if let Some(list) = args["attachments"].as_array().filter(|l| !l.is_empty()) {
        let mut ids = Vec::new();
        for a in list {
            let filename = a["filename"]
                .as_str()
                .filter(|f| !f.trim().is_empty())
                .ok_or_else(|| ToolError("Each attachment needs “filename”".into()))?;
            let data = a["data_base64"].as_str().ok_or_else(|| ToolError(format!("Missing “data_base64” in {filename}")))?;
            let mut body = json!({"filename": filename, "data": data});
            if let Some(ct) = a["content_type"].as_str() {
                body["content_type"] = json!(ct);
            }
            let up = api.call(Method::POST, "/mail/uploads", Some(body)).await?;
            if let Some(id) = up["uploads"][0]["id"].as_str() {
                ids.push(json!(id));
            }
        }
        b["attachments"] = json!(ids);
    }
    Ok(b)
}

/// Draft body from a tool's arguments.
fn draft_body(args: &Value) -> Value {
    let mut b = json!({"subject": s(args, "subject").unwrap_or_default(), "text": args["text"].as_str().unwrap_or("")});
    for k in ["to", "cc", "bcc"] {
        if args[k].is_array() {
            b[k] = args[k].clone();
        }
    }
    if let Some(r) = s(args, "reply_to_message_id") {
        b["reply_to_message_id"] = json!(r);
    }
    b
}

/// Drafts without the HTML (saves tokens).
fn slim_drafts(mut v: Value) -> Value {
    if let Some(list) = v["drafts"].as_array_mut() {
        for d in list {
            if let Some(o) = d.as_object_mut() {
                o.remove("html");
            }
        }
    }
    v
}

fn visible(t: &Tool, k: &KeyAuth) -> bool {
    k.scope >= t.scope && (!t.admin || k.user.is_admin)
}

// ---------- Internal API calls ----------

struct Api {
    router: axum::Router,
    auth: Auth,
}

/// How the internal call is identified.
enum Auth {
    /// The MCP client's API key (goes through the key middleware like any request).
    Bearer(String),
    /// User with a web session (RustMail Assistant): the identity travels as an extension of the request, which
    /// can only be set from inside the process; an outside HTTP request has no way to set it.
    /// The same scope rules as for a key apply (`apikeys::check`).
    Internal(KeyAuth),
}

/// Tool error: it's returned as a result with `isError: true`.
struct ToolError(String);

impl From<String> for ToolError {
    fn from(s: String) -> Self {
        ToolError(s)
    }
}

impl Api {
    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> Result<Value, ToolError> {
        let mut req = Request::builder().method(method.clone()).uri(path);
        match &self.auth {
            Auth::Bearer(token) => req = req.header(header::AUTHORIZATION, format!("Bearer {token}")),
            Auth::Internal(k) => {
                let p = path.split('?').next().unwrap_or(path);
                if apikeys::check(method.as_str(), p, k.scope).is_err() {
                    return Err(ToolError("The assistant can't use this part of the API".into()));
                }
                req = req.extension(k.clone());
            }
        }
        let body = match body {
            Some(v) => {
                req = req.header(header::CONTENT_TYPE, "application/json");
                Body::from(v.to_string())
            }
            None => Body::empty(),
        };
        let req = req.body(body).map_err(|e| ToolError(e.to_string()))?;
        let Ok(res) = self.router.clone().oneshot(req).await;
        let status = res.status();
        let bytes = to_bytes(res.into_body(), MAX_RESPONSE_BYTES).await.map_err(|e| ToolError(e.to_string()))?;
        let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        if status.is_success() {
            Ok(v)
        } else {
            let msg = v.get("error").and_then(Value::as_str).unwrap_or("API error").to_string();
            Err(ToolError(format!("{msg} (HTTP {})", status.as_u16())))
        }
    }

    async fn get(&self, path: &str) -> Result<Value, ToolError> {
        self.call(Method::GET, path, None).await
    }

    async fn find_id(&self, list_path: &str, list_key: &str, field: &str, value: &str, what: &str) -> Result<String, ToolError> {
        let v = self.get(list_path).await?;
        let wanted = value.trim().to_lowercase();
        v[list_key]
            .as_array()
            .and_then(|items| items.iter().find(|i| i[field].as_str().is_some_and(|s| s.to_lowercase() == wanted)))
            .and_then(|i| i["id"].as_str().map(str::to_string))
            .ok_or_else(|| ToolError(format!("Can't find {what} “{value}”")))
    }
}

fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn query(pairs: &[(&str, Option<String>)]) -> String {
    let parts: Vec<String> = pairs.iter().filter_map(|(k, v)| v.as_ref().map(|v| format!("{k}={}", enc(v)))).collect();
    if parts.is_empty() { String::new() } else { format!("?{}", parts.join("&")) }
}

fn s(args: &Value, k: &str) -> Option<String> {
    match &args[k] {
        Value::String(v) if !v.trim().is_empty() => Some(v.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn req(args: &Value, k: &str) -> Result<String, ToolError> {
    s(args, k).ok_or_else(|| ToolError(format!("Missing the “{k}” parameter")))
}

/// Flexible date → Unix seconds.
pub(crate) fn parse_time(v: &str) -> Option<i64> {
    let v = v.trim();
    if let Ok(n) = v.parse::<i64>() {
        return Some(n);
    }
    if let Ok(d) = DateTime::parse_from_rfc3339(v) {
        return Some(d.timestamp());
    }
    for f in ["%Y-%m-%d %H:%M", "%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M:%S", "%Y-%m-%dT%H:%M:%S"] {
        if let Ok(n) = NaiveDateTime::parse_from_str(v, f) {
            return Local.from_local_datetime(&n).earliest().map(|d| d.timestamp());
        }
    }
    let d = NaiveDate::parse_from_str(v, "%Y-%m-%d").ok()?;
    Local.from_local_datetime(&d.and_hms_opt(0, 0, 0)?).earliest().map(|d| d.timestamp())
}

fn time_arg(args: &Value, k: &str) -> Result<Option<i64>, ToolError> {
    match s(args, k) {
        None => Ok(None),
        Some(v) => parse_time(&v).map(Some).ok_or_else(|| ToolError(format!("I don't understand the date “{v}” in “{k}”"))),
    }
}

fn event_body(args: &Value, creating: bool) -> Result<Value, ToolError> {
    let mut b = serde_json::Map::new();
    for k in ["title", "description", "location"] {
        if let Some(v) = s(args, k) {
            b.insert(k.into(), json!(v));
        }
    }
    let start = time_arg(args, "start")?;
    let mut end = time_arg(args, "end")?;
    if creating && end.is_none() {
        end = start.map(|t| t + 30 * 60);
    }
    if let Some(t) = start {
        b.insert("start_at".into(), json!(t));
    }
    if let Some(t) = end {
        b.insert("end_at".into(), json!(t));
    }
    for k in ["all_day", "with_meet"] {
        if let Some(v) = args[k].as_bool() {
            b.insert(k.into(), json!(v));
        }
    }
    if let Some(a) = args["attendees"].as_array() {
        b.insert("attendees".into(), json!(a));
    }
    Ok(Value::Object(b))
}

/// Removes the HTML from messages if there's text: saves the assistant tokens.
fn slim_thread(mut v: Value) -> Value {
    if let Some(msgs) = v["messages"].as_array_mut() {
        for m in msgs {
            if m["text_body"].as_str().is_some_and(|t| !t.trim().is_empty()) {
                if let Some(o) = m.as_object_mut() {
                    o.remove("html_body");
                }
            }
        }
    }
    v
}

async fn run(api: &Api, name: &str, args: &Value) -> Result<Value, ToolError> {
    let limit = || Some(args["limit"].as_i64().unwrap_or(25).clamp(1, 100).to_string());
    match name {
        "whoami" => api.get("/auth/me").await,
        "list_threads" => {
            let label = s(args, "label");
            // With a label and no folder, as in the web app: all conversations with that label.
            let folder = s(args, "folder").or_else(|| label.as_ref().map(|_| "all".to_string()));
            let q = query(&[("folder", folder), ("category", s(args, "category")), ("label", label), ("limit", limit())]);
            api.get(&format!("/mail/threads{q}")).await
        }
        "search_mail" => api.get(&format!("/mail/threads{}", query(&[("q", Some(req(args, "q")?)), ("limit", limit())]))).await,
        "get_thread" => Ok(slim_thread(api.get(&format!("/mail/threads/{}", enc(&req(args, "id")?))).await?)),
        "mail_counts" => api.get("/mail/counts").await,
        "list_priority_mail" => {
            let days = Some(args["days"].as_i64().unwrap_or(7).clamp(1, 60).to_string());
            api.get(&format!("/ai/organize/priority{}", query(&[("days", days), ("limit", limit())]))).await
        }
        "get_digest" => api.get("/ai/organize/digest").await,
        "list_followups" => api.get("/ai/organize/followups").await,
        "send_email" => {
            req(args, "subject")?;
            if !args["to"].as_array().is_some_and(|t| !t.is_empty()) {
                return Err(ToolError("At least one recipient is missing in “to”".into()));
            }
            let b = message_body(api, args).await?;
            api.call(Method::POST, "/mail/send", Some(b)).await
        }
        "create_draft" => {
            let b = message_body(api, args).await?;
            api.call(Method::POST, "/mail/drafts", Some(b)).await
        }
        "list_identities" => api.get("/mail/identities").await,
        "list_signatures" => api.get("/mail/signatures").await,
        "list_drafts" => Ok(slim_drafts(api.get(&format!("/mail/drafts{}", query(&[("limit", limit())]))).await?)),
        "send_draft" => {
            api.call(Method::POST, &format!("/mail/drafts/{}/send", enc(&req(args, "id")?)), Some(json!({"delay_seconds": 0}))).await
        }
        "schedule_email" => {
            let at = time_arg(args, "send_at")?.ok_or_else(|| ToolError("Missing the “send_at” parameter".into()))?;
            req(args, "subject")?;
            let b = message_body(api, args).await?;
            let d = api.call(Method::POST, "/mail/drafts", Some(b)).await?;
            let id = d["draft"]["id"].as_str().unwrap_or_default().to_string();
            match api.call(Method::POST, &format!("/mail/drafts/{}/send", enc(&id)), Some(json!({"send_at": at}))).await {
                Ok(v) => Ok(v),
                Err(ToolError(e)) => {
                    // Don't leave an orphan draft if it couldn't be scheduled.
                    let _ = api.call(Method::DELETE, &format!("/mail/drafts/{}", enc(&id)), None).await;
                    Err(ToolError(e))
                }
            }
        }
        "list_scheduled" => {
            Ok(slim_drafts(api.get(&format!("/mail/drafts{}", query(&[("status", Some("scheduled".into())), ("limit", limit())]))).await?))
        }
        "cancel_scheduled" => api.call(Method::POST, &format!("/mail/drafts/{}/cancel", enc(&req(args, "id")?)), None).await,
        "mark_thread" => {
            let action = req(args, "action")?;
            if !MARK_ACTIONS.contains(&action.as_str()) {
                return Err(ToolError(format!("Unknown action “{action}”")));
            }
            let mut body = json!({"thread_ids": args["thread_ids"], "action": action});
            if let Some(l) = s(args, "label_id") {
                body["label_id"] = json!(l);
            } else if matches!(action.as_str(), "add_label" | "remove_label" | "move_to") {
                return Err(ToolError(format!("The action “{action}” needs label_id (see list_labels)")));
            }
            let path = if STATE_ACTIONS.contains(&action.as_str()) { "/mail/threads/state" } else { "/mail/threads/actions" };
            api.call(Method::POST, path, Some(body)).await
        }
        "list_labels" => api.get("/mail/labels").await,
        "list_filters" => api.get("/mail/filters").await,
        "create_filter" => {
            let mut criteria = json!({});
            for k in ["from", "to", "subject", "has_words", "not_words"] {
                if let Some(v) = s(args, k) {
                    criteria[k] = json!(v);
                }
            }
            if let Some(b) = args["has_attachment"].as_bool() {
                criteria["has_attachment"] = json!(b);
            }
            for (k, op) in [("larger_than_mb", "larger"), ("smaller_than_mb", "smaller")] {
                if let Some(mb) = args[k].as_f64() {
                    criteria["size_op"] = json!(op);
                    criteria["size_bytes"] = json!((mb * 1024.0 * 1024.0).round() as i64);
                }
            }
            let mut actions = json!({});
            for k in ["archive", "mark_read", "star", "delete", "never_spam", "important"] {
                if let Some(b) = args[k].as_bool() {
                    actions[k] = json!(b);
                }
            }
            if let Some(f) = s(args, "forward_to") {
                actions["forward_to"] = json!(f);
            }
            if let Some(l) = s(args, "label") {
                actions["label_id"] = json!(api.find_id("/mail/labels", "labels", "name", &l, "the label").await?);
            }
            let body =
                json!({"criteria": criteria, "actions": actions, "apply_existing": args["apply_existing"].as_bool().unwrap_or(false)});
            api.call(Method::POST, "/mail/filters", Some(body)).await
        }
        "delete_filter" => api.call(Method::DELETE, &format!("/mail/filters/{}", enc(&req(args, "id")?)), None).await,
        "get_vacation" => api.get("/mail/vacation").await,
        "set_vacation" => {
            let enabled = args["enabled"].as_bool().ok_or_else(|| ToolError("Missing the “enabled” parameter".into()))?;
            // We start from what's saved: only what's given changes.
            let cur = api.get("/mail/vacation").await?["vacation"].clone();
            let mut b = json!({
                "enabled": enabled, "starts_at": cur["starts_at"], "ends_at": cur["ends_at"], "subject": cur["subject"],
                "html": cur["html"], "text": cur["text"], "contacts_only": cur["contacts_only"], "internal_only": cur["internal_only"]
            });
            if let Some(v) = s(args, "subject") {
                b["subject"] = json!(v);
            }
            if let Some(m) = args["message"].as_str() {
                b["text"] = json!(m);
                b["html"] = json!("");
            }
            if let Some(t) = time_arg(args, "start")? {
                b["starts_at"] = json!(t);
            }
            if let Some(v) = s(args, "end") {
                let t = parse_time(&v).ok_or_else(|| ToolError(format!("I don't understand the date “{v}” in “end”")))?;
                // A day without a time is the last day included: it ends at 0:00 of the next one.
                b["ends_at"] = json!(if v.len() == 10 { t + 86400 } else { t });
            }
            for k in ["contacts_only", "internal_only"] {
                if let Some(v) = args[k].as_bool() {
                    b[k] = json!(v);
                }
            }
            api.call(Method::PUT, "/mail/vacation", Some(b)).await
        }
        "snooze_thread" => {
            let b = match time_arg(args, "until")? {
                Some(t) => json!({"thread_ids": args["thread_ids"], "action": "snooze", "until": t}),
                None => json!({"thread_ids": args["thread_ids"], "action": "unsnooze"}),
            };
            api.call(Method::POST, "/mail/threads/state", Some(b)).await
        }
        "mute_thread" => {
            let action = if args["muted"].as_bool().unwrap_or(true) { "mute" } else { "unmute" };
            api.call(Method::POST, "/mail/threads/state", Some(json!({"thread_ids": args["thread_ids"], "action": action}))).await
        }
        "block_sender" => {
            let b = json!({"address": req(args, "address")?, "move_existing": args["move_existing"].as_bool().unwrap_or(true)});
            api.call(Method::POST, "/mail/blocked", Some(b)).await
        }
        "list_events" => {
            let from = time_arg(args, "from")?.unwrap_or_else(crate::util::now);
            let to = time_arg(args, "to")?.unwrap_or(from + 7 * 86400);
            api.get(&format!("/calendar/events?from={from}&to={to}")).await
        }
        "find_free_time" => find_free_time(api, args).await,
        "create_event" => {
            req(args, "title")?;
            req(args, "start")?;
            api.call(Method::POST, "/calendar/events", Some(event_body(args, true)?)).await
        }
        "update_event" => {
            let id = req(args, "id")?;
            api.call(Method::PATCH, &format!("/calendar/events/{}", enc(&id)), Some(event_body(args, false)?)).await
        }
        "delete_event" => api.call(Method::DELETE, &format!("/calendar/events/{}", enc(&req(args, "id")?)), None).await,
        "list_rooms" => api.get("/meet/rooms").await,
        "create_room" => {
            let mut b = json!({});
            if let Some(n) = s(args, "name") {
                b["name"] = json!(n);
            }
            if let Some(l) = args["lobby_enabled"].as_bool() {
                b["lobby_enabled"] = json!(l);
            }
            api.call(Method::POST, "/meet/rooms", Some(b)).await
        }
        "list_task_lists" => api.get("/tasks/lists").await,
        "list_tasks" => {
            let list_id = match s(args, "list") {
                Some(l) => Some(task_list_id(api, &l).await?),
                None => None,
            };
            for k in ["due_from", "due_to"] {
                if let Some(d) = s(args, k) {
                    if NaiveDate::parse_from_str(&d, "%Y-%m-%d").is_err() {
                        return Err(ToolError(format!("“{k}” must be a YYYY-MM-DD date")));
                    }
                }
            }
            let completed = if args["include_completed"].as_bool().unwrap_or(false) { None } else { Some("false".to_string()) };
            let starred = args["starred"].as_bool().filter(|b| *b).map(|_| "true".to_string());
            let lim = Some(args["limit"].as_i64().unwrap_or(100).clamp(1, 500).to_string());
            let q = query(&[
                ("list_id", list_id),
                ("starred", starred),
                ("completed", completed),
                ("due_from", s(args, "due_from")),
                ("due_to", s(args, "due_to")),
                ("limit", lim),
            ]);
            Ok(slim_tasks(api.get(&format!("/tasks{q}")).await?))
        }
        "create_task" => {
            req(args, "title")?;
            let b = task_body(api, args, true).await?;
            api.call(Method::POST, "/tasks", Some(b)).await
        }
        "update_task" => {
            let id = req(args, "id")?;
            let b = task_body(api, args, false).await?;
            api.call(Method::PATCH, &format!("/tasks/{}", enc(&id)), Some(b)).await
        }
        "complete_task" => {
            let id = req(args, "id")?;
            let action = if args["completed"].as_bool().unwrap_or(true) { "complete" } else { "uncomplete" };
            api.call(Method::POST, &format!("/tasks/{}/{action}", enc(&id)), None).await
        }
        "delete_task" => api.call(Method::DELETE, &format!("/tasks/{}", enc(&req(args, "id")?)), None).await,
        "admin_overview" => api.get("/admin/overview").await,
        "list_users" => api.get("/admin/users").await,
        "create_user" => {
            let b = json!({"email": req(args, "email")?, "name": req(args, "name")?, "password": req(args, "password")?, "is_admin": args["is_admin"].as_bool().unwrap_or(false)});
            api.call(Method::POST, "/admin/users", Some(b)).await
        }
        "update_user" => {
            let id = api.find_id("/admin/users", "users", "email", &req(args, "email")?, "the user").await?;
            let mut b = json!({});
            if let Some(n) = s(args, "name") {
                b["name"] = json!(n);
            }
            for k in ["is_admin", "disabled"] {
                if let Some(v) = args[k].as_bool() {
                    b[k] = json!(v);
                }
            }
            api.call(Method::PATCH, &format!("/admin/users/{id}"), Some(b)).await
        }
        "list_domains" => api.get("/admin/domains").await,
        "add_domain" => api.call(Method::POST, "/admin/domains", Some(json!({"name": req(args, "name")?}))).await,
        "check_domain_dns" => {
            let id = api.find_id("/admin/domains", "domains", "name", &req(args, "domain")?, "the domain").await?;
            api.get(&format!("/admin/domains/{id}/dns")).await
        }
        "list_aliases" => api.get("/admin/aliases").await,
        "create_alias" => {
            api.call(Method::POST, "/admin/aliases", Some(json!({"address": req(args, "address")?, "targets": args["targets"]}))).await
        }
        "update_alias" => {
            let id = api.find_id("/admin/aliases", "aliases", "address", &req(args, "address")?, "the alias").await?;
            api.call(Method::PATCH, &format!("/admin/aliases/{id}"), Some(json!({"targets": args["targets"]}))).await
        }
        "queue_status" => api.get("/admin/queue").await,
        "retry_job" => api.call(Method::POST, &format!("/admin/queue/{}/retry", enc(&req(args, "id")?)), None).await,
        other if other.starts_with("drive_") => drive::run(api, other, args).await,
        other if other.starts_with("docs_") => docs::run(api, other, args).await,
        other if other.starts_with("slides_") => slides::run(api, other, args).await,
        other if other.starts_with("sheets_") => sheets::run(api, other, args).await,
        "list_hidden_aliases" | "create_hidden_alias" | "toggle_hidden_alias" => hidden_aliases::run(api, name, args).await,
        other => Err(ToolError(format!("Unknown tool “{other}”"))),
    }
}

/// Free slots: each day's working hours minus the busy events.
async fn find_free_time(api: &Api, args: &Value) -> Result<Value, ToolError> {
    use chrono::{Datelike, Duration, FixedOffset, Utc, Weekday};
    let now = crate::util::now();
    let from = time_arg(args, "from")?.unwrap_or(now).max(now);
    let to = time_arg(args, "to")?.unwrap_or(from + 7 * 86400);
    if to <= from || to - from > 62 * 86400 {
        return Err(ToolError("Invalid date range (maximum 62 days)".into()));
    }
    let dur = args["duration_minutes"].as_i64().unwrap_or(30).clamp(5, 600) * 60;
    let ws = args["work_start_hour"].as_i64().unwrap_or(9).clamp(0, 23);
    let we = args["work_end_hour"].as_i64().unwrap_or(18).clamp(ws + 1, 24);
    let weekends = args["include_weekends"].as_bool().unwrap_or(false);
    let limit = args["limit"].as_i64().unwrap_or(10).clamp(1, 50) as usize;
    let offset_secs = match args["utc_offset_minutes"].as_i64() {
        Some(m) => (m.clamp(-840, 840) * 60) as i32,
        None => Local::now().offset().local_minus_utc(),
    };
    let tz = FixedOffset::east_opt(offset_secs).ok_or_else(|| ToolError("Invalid UTC offset".into()))?;
    let me = api.get("/auth/me").await?;
    let my_email = me["user"]["email"].as_str().or_else(|| me["email"].as_str()).unwrap_or("").to_lowercase();
    let evs = api.get(&format!("/calendar/events?from={from}&to={to}")).await?;
    let mut busy: Vec<(i64, i64)> = evs["events"]
        .as_array()
        .map(|l| {
            l.iter()
                .filter(|e| !e["all_day"].as_bool().unwrap_or(false))
                .filter(|e| {
                    // Events I've declined don't take up my time.
                    !e["attendees"].as_array().is_some_and(|a| {
                        a.iter().any(|x| x["email"].as_str().is_some_and(|m| m.to_lowercase() == my_email) && x["status"] == "declined")
                    })
                })
                .filter_map(|e| Some((e["start_at"].as_i64()?, e["end_at"].as_i64()?)))
                .collect()
        })
        .unwrap_or_default();
    // Colleagues: when they're busy (never what), so the slot suits everyone.
    let with: Vec<String> = match &args["with"] {
        Value::Array(l) => l.iter().filter_map(|v| v.as_str()).map(str::to_string).collect(),
        Value::String(s) => s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect(),
        _ => Vec::new(),
    };
    let mut unknown = Vec::new();
    if !with.is_empty() {
        let fb = api.get(&format!("/calendar/freebusy?emails={}&from={from}&to={to}", enc(&with.join(",")))).await?;
        for p in fb["people"].as_array().into_iter().flatten() {
            if p["email"].as_str().is_some_and(|e| e.to_lowercase() == my_email) {
                continue;
            }
            busy.extend(p["busy"].as_array().into_iter().flatten().filter_map(|b| Some((b[0].as_i64()?, b[1].as_i64()?))));
        }
        unknown = fb["unknown"].as_array().cloned().unwrap_or_default();
    }
    busy.sort();
    let fmt = |t: i64| chrono::DateTime::from_timestamp(t, 0).map(|d| d.with_timezone(&tz).to_rfc3339()).unwrap_or_default();
    let mut slots = Vec::new();
    let mut day =
        Utc.timestamp_opt(from, 0).single().map(|d| d.with_timezone(&tz).date_naive()).ok_or_else(|| ToolError("Invalid date".into()))?;
    let last =
        Utc.timestamp_opt(to, 0).single().map(|d| d.with_timezone(&tz).date_naive()).ok_or_else(|| ToolError("Invalid date".into()))?;
    while day <= last && slots.len() < limit {
        let skip = !weekends && matches!(day.weekday(), Weekday::Sat | Weekday::Sun);
        let start_of_day = day.and_hms_opt(0, 0, 0).and_then(|n| tz.from_local_datetime(&n).single()).map(|d| d.timestamp());
        if let (false, Some(sod)) = (skip, start_of_day) {
            let w0 = (sod + ws * 3600).max(from);
            let w1 = (sod + we * 3600).min(to);
            // Starts on multiples of 15 minutes.
            let mut cur = (w0 + 899) / 900 * 900;
            for &(b0, b1) in busy.iter().filter(|(b0, b1)| *b1 > w0 && *b0 < w1) {
                if b0 - cur >= dur && slots.len() < limit {
                    slots.push(json!({"start": fmt(cur), "end": fmt(b0)}));
                }
                cur = cur.max((b1 + 899) / 900 * 900);
            }
            if w1 - cur >= dur && slots.len() < limit {
                slots.push(json!({"start": fmt(cur), "end": fmt(w1)}));
            }
        }
        day += Duration::days(1);
    }
    Ok(json!({
        "free_slots": slots,
        "duration_minutes": dur / 60,
        "working_hours": format!("{ws:02}:00–{we:02}:00"),
        "utc_offset": tz.to_string(),
        "busy_events": busy.len(),
        "with": with,
        "unknown_people": unknown,
    }))
}

// ---------- Internal use (RustMail Assistant) ----------

/// Registry tool as the assistant sees it.
pub(crate) struct ToolInfo {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub scope: Scope,
    pub schema: Value,
}

/// Tools excluded from the assistant: they handle secrets that must not go through the chat or stay in its history.
const NOT_FOR_ASSISTANT: [&str; 1] = ["create_user"];

/// Scope the assistant acts with: that of a write key, or admin if the user is one.
fn internal_auth(user: &crate::users::User) -> KeyAuth {
    KeyAuth { key_id: "asistente".into(), scope: if user.is_admin { Scope::Admin } else { Scope::Write }, user: user.clone() }
}

/// Tools visible to the user (admin ones only if they're an admin).
pub(crate) fn tools_for_user(user: &crate::users::User) -> Vec<ToolInfo> {
    let k = internal_auth(user);
    tools()
        .into_iter()
        .filter(|t| visible(t, &k) && !NOT_FOR_ASSISTANT.contains(&t.name))
        .map(|t| ToolInfo { name: t.name, title: t.title, description: t.description, scope: t.scope, schema: (t.schema)() })
        .collect()
}

/// Runs the tool `name` as `user`, internally through the API (same validations and permissions as the web app).
/// It doesn't create any key or credential: the identity goes in an extension of the internal request.
pub(crate) async fn execute_as_user(st: &AppState, user: &crate::users::User, name: &str, args: &Value) -> Result<Value, String> {
    let k = internal_auth(user);
    let all = tools();
    let Some(tool) = all.iter().find(|t| t.name == name) else {
        return Err(format!("Unknown tool “{name}”"));
    };
    if !visible(tool, &k) || NOT_FOR_ASSISTANT.contains(&name) {
        return Err(format!("You don't have permission to use “{name}”"));
    }
    let Some(router) = st.internal.get().cloned() else {
        return Err("Server not ready".into());
    };
    let api = Api { router, auth: Auth::Internal(k) };
    run(&api, name, args).await.map_err(|ToolError(e)| e)
}

// ---------- JSON-RPC ----------

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

fn rpc_ok(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

async fn dispatch(st: &AppState, key: &KeyAuth, token: &str, msg: &Value) -> Option<Value> {
    let id = msg.get("id").cloned();
    let Some(method) = msg.get("method").and_then(Value::as_str) else {
        // Client responses to our requests: we don't send any, they're ignored.
        return id.map(|id| rpc_error(id, -32600, "Invalid request"));
    };
    // Without an id it's a notification: it gets no response.
    let id = id?;
    let params = msg.get("params").cloned().unwrap_or(json!({}));
    Some(match method {
        "initialize" => {
            let asked = params["protocolVersion"].as_str().unwrap_or("");
            let version = PROTOCOL_VERSIONS.iter().find(|v| **v == asked).copied().unwrap_or(PROTOCOL_VERSIONS[0]);
            rpc_ok(
                id,
                json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {"name": "rustmail", "title": "RustMail", "version": env!("CARGO_PKG_VERSION")},
                    "instructions": format!(
                        "RustMail mail, calendar and meetings for {} ({}). API dates are Unix seconds; \
                         the tools also accept ISO 8601. Before sending an email or creating an event on the user's \
                         behalf, confirm recipients and content if they didn't give them to you explicitly.",
                        key.user.name, key.user.email
                    ),
                }),
            )
        }
        "ping" => rpc_ok(id, json!({})),
        "tools/list" => {
            let list: Vec<Value> = tools()
                .iter()
                .filter(|t| visible(t, key))
                .map(|t| {
                    json!({
                        "name": t.name,
                        "title": t.title,
                        "description": t.description,
                        "inputSchema": (t.schema)(),
                        "annotations": {"readOnlyHint": t.scope == Scope::Read, "openWorldHint": matches!(t.name, "send_email" | "send_draft" | "schedule_email")},
                    })
                })
                .collect();
            rpc_ok(id, json!({"tools": list}))
        }
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            let all = tools();
            let Some(tool) = all.iter().find(|t| t.name == name) else {
                return Some(rpc_error(id, -32602, &format!("Unknown tool: {name}")));
            };
            if !visible(tool, key) {
                return Some(rpc_ok(
                    id,
                    json!({
                        "content": [{"type": "text", "text": format!("The key (scope {}) doesn't allow using “{name}”.", key.scope.as_str())}],
                        "isError": true
                    }),
                ));
            }
            let Some(router) = st.internal.get().cloned() else {
                return Some(rpc_error(id, -32603, "Server not ready"));
            };
            let api = Api { router, auth: Auth::Bearer(token.to_string()) };
            match run(&api, name, &args).await {
                Ok(v) => rpc_ok(
                    id,
                    json!({
                        "content": [{"type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default()}],
                        "structuredContent": v,
                        "isError": false
                    }),
                ),
                Err(ToolError(e)) => rpc_ok(id, json!({"content": [{"type": "text", "text": e}], "isError": true})),
            }
        }
        "resources/list" => rpc_ok(id, json!({"resources": []})),
        "prompts/list" => rpc_ok(id, json!({"prompts": []})),
        _ => rpc_error(id, -32601, &format!("Method not supported: {method}")),
    })
}

pub async fn handle(State(st): State<AppState>, headers: HeaderMap, body: axum::body::Bytes) -> Response {
    let unauthorized = || {
        let mut r = ApiError(StatusCode::UNAUTHORIZED, "Missing a valid API key: Authorization: Bearer obk_…".into()).into_response();
        r.headers_mut().insert(header::WWW_AUTHENTICATE, "Bearer".parse().expect("valid header"));
        r
    };
    let Some(token) = bearer(&headers).filter(|t| apikeys::looks_like_key(t)).map(str::to_string) else {
        return unauthorized();
    };
    let key = match apikeys::authenticate(&st.db, &token).await {
        Ok(Some(k)) => k,
        Ok(None) => return unauthorized(),
        Err(e) => return ApiError::from(e).into_response(),
    };
    let msg: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(_) => return (StatusCode::BAD_REQUEST, Json(rpc_error(Value::Null, -32700, "Invalid JSON"))).into_response(),
    };
    let out = match &msg {
        Value::Array(batch) => {
            let mut res = Vec::new();
            for m in batch.iter().take(50) {
                res.extend(dispatch(&st, &key, &token, m).await);
            }
            if res.is_empty() { None } else { Some(Value::Array(res)) }
        }
        m => dispatch(&st, &key, &token, m).await,
    };
    match out {
        Some(v) => Json(v).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_names_unique_and_schemas_valid() {
        let t = tools();
        let mut names: Vec<&str> = t.iter().map(|t| t.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), t.len());
        for tool in &t {
            let s = (tool.schema)();
            assert_eq!(s["type"], "object", "{}", tool.name);
            for r in s["required"].as_array().unwrap() {
                assert!(s["properties"].get(r.as_str().unwrap()).is_some(), "{}: {r}", tool.name);
            }
        }
    }

    #[test]
    fn dates() {
        assert_eq!(parse_time("1765400000"), Some(1765400000));
        assert_eq!(parse_time("2026-12-11T10:00:00Z"), Some(1796983200));
        assert!(parse_time("2026-12-11 10:00").is_some());
        assert!(parse_time("2026-12-11").is_some());
        assert!(parse_time("tomorrow").is_none());
        assert_eq!(query(&[("q", Some("from:ana is:unread".into())), ("x", None)]), "?q=from%3Aana%20is%3Aunread");
    }
}
