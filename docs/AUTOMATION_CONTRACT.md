# Automation contract: API keys, CLI and MCP

Source of truth for the backend, the `rustmail-cli` CLI, the developers page and the documentation.
The API is the same one the web app uses (see `docs/API.md` and `docs/ADMIN_API.md`); this document adds how
to use it without a browser.

## API keys

- Format: `obk_` + 64 hex characters (32 random bytes). Only its SHA-256 is stored in the database.
- Shown **only once** when created. Afterwards they're identified by their visible prefix (`obk_` + first 8 hex).
- Sent on every request: `Authorization: Bearer obk_…`. Valid for any route under `/api` and for `/mcp`.
- A key acts as its owner, limited by its **scope**:

| Scope | Allows |
|---|---|
| `read` | Reads only (`GET`): mail, calendar, meetings; and `GET /api/admin/*` if the owner is an administrator. |
| `write` | `read` + any other method outside `/api/admin/*`: send mail, drafts, attachments, labels, filters, blocking, auto-reply, preferences, events and rooms. |
| `admin` | `write` + all of `/api/admin/*`. Only an administrator can create one; if the owner stops being an administrator, the key loses the admin part. |

- **Never** with a key (web session only): creating/listing/deleting keys (`/api/account/api-keys*`), changing
  the password (`/api/account/password`), closing sessions (`/api/account/sessions/*`), the `/api/setup` wizard,
  the WebSockets (`/api/ws`, `/api/meet/ws/*`), mail auto-forwarding (`/api/mail/forwarding*`), AI settings
  (`/api/ai/settings*`, `/api/admin/ai*`: they may contain provider keys), sign-in security
  (`/api/auth/mfa/*`, `/api/auth/passkey/*`, `/api/account/security*`, `/api/admin/security*`; except `GET
  /api/admin/security/send-limits`, which can be read with a key if the owner is an administrator), Drive storage
  (`/api/admin/drive/storage*`), encryption at rest (`/api/admin/encryption*`), the Vault key (`/api/vault/key`,
  `/api/vault/key/{secret,public,recovery,password-wrap,options}`, `/api/vault/enable`, `/api/vault/disable`) and real-time
  editing `/api/office/{id}/ws`. Response: `403 {"error": "…"}` (this can only be done from the web app, not with an API key),
  decided in `apikeys::check` before reaching the route and without using up the key's request quota (the Vault and
  WebSocket handlers check it again, as defense in depth).
  The RustMail Assistant (`/api/ai/assistant/*`) doesn't accept keys either (its own extractor checks it):
  `403 {"error": "…"}` (the assistant can only be used from the web app).
- With a key, comments on Documents/Spreadsheets/Presentations are saved, but `@email` mentions do **not**
  send email (`mention_emails: "skipped"`); with a web session they do (`"sent"`).
- Insufficient scope: `403 {"error": "…"}` (the API key isn't allowed to do this; the message names the key's scope, e.g. `read`).
- Invalid, expired or revoked key, or disabled owner: `401 {"error": "…"}` (invalid or expired API key).
- Requests with a key skip the `Origin` check (there's no cookie to steal).
- Limit: 120 requests per minute per key → `429`. The organization's sending limits (time between sends,
  daily quota) also answer `429`, with `Retry-After` in seconds; the maximum number of recipients per message is `400`.
- Errors: always `{"error": "human-readable message"}`, including the HTTP server's rejections (`400` malformed JSON, `415` without
  `Content-Type: application/json`, `422` missing fields or fields of the wrong type, `405`, `413`). `409` only for conflicts
  with the current state (duplicates, preconditions); `403` also for policy limits (e.g. maximum number of aliases).
- `PUT`/`PATCH` on `/api/admin/*` are partial updates: whatever isn't sent is kept; explicit `null` where it
  makes sense (quota `null` = unlimited, domain `null` = none).

### Endpoints (web session only)

```ts
type ApiKey = { id: string; name: string; prefix: string; scope: "read" | "write" | "admin";
                created_at: number; last_used_at: number | null; expires_at: number | null };
```
| Method | Path | Body → response |
|---|---|---|
| GET | `/api/account/api-keys` | `{keys: ApiKey[]}` (only yours, most recent first) |
| POST | `/api/account/api-keys` | `{name, scope, expires_in_days?: number \| null}` → `{key: ApiKey, token: "obk_…"}`. `expires_in_days` 1–365; `null` = no expiry; omitted = 90. At most 50 keys per user. `scope: "admin"` requires being an administrator (`403`). |
| DELETE | `/api/account/api-keys/:id` | `{ok: true}` — revokes immediately |

## OpenAPI

- `GET /api/openapi.json` (public): OpenAPI 3.1 for the whole API. The source file is `docs/openapi.json`
  (embedded in the binary at build time). It documents every route in the routers (including the public ones outside `/api`:
  `/.well-known/openpgpkey/*`, `/.well-known/mta-sts.txt`, `/.well-known/acme-challenge/*`, `/.well-known/security.txt`) and, in
  `x-rustmail-scope`, the minimum scope, `web-only` or `public`. WebSocket routes (`/api/ws`, `/api/meet/ws/{code}`,
  `/api/office/{id}/ws`) only appear with their `101`; their protocol is in `docs/api-http.md`.
- `/developers` web page (public): a browsable reference generated from that JSON, with `curl` examples
  and links to the CLI and MCP.

## MCP server

- `POST /mcp` — **stateless** MCP *Streamable HTTP*, JSON-RPC 2.0, `application/json` responses (no SSE).
  `GET /mcp` and `DELETE /mcp` → `405`. Announced protocol version: `2025-06-18` (accepts the one the client asks for if it's known).
- Authentication: `Authorization: Bearer obk_…` (same key and scopes as the API). Without a key: HTTP `401`.
- Methods: `initialize`, `ping`, `tools/list`, `tools/call`, `notifications/*` (→ `202` with no body).
  A batch (array) of requests is also accepted.
- Each tool internally calls the HTTP API with the same key, so it validates and authorizes the same way.
  The result is `content: [{type:"text", text:<pretty JSON>}]` plus `structuredContent` with the JSON;
  API errors return `isError: true` with the message.
- Tools (minimum scope):

| Tool | What it does | Scope |
|---|---|---|
| `whoami` | The key's user | read |
| `list_threads` | Threads in a folder (`folder` includes `snoozed` and `important`; `category`, `label`, `limit`) | read |
| `get_thread` | Full thread with messages as text | read |
| `search_mail` | Search (`q` with `from:` `subject:` `is:unread` `has:attachment`…) | read |
| `mail_counts` | Unread per folder | read |
| `list_priority_mail` | High-priority mail or mail awaiting a reply according to the AI (`days` 1–60, `limit`); `GET /api/ai/organize/priority` | read |
| `get_digest` | Latest AI daily digest; `GET /api/ai/organize/digest` | read |
| `list_followups` | Sent messages awaiting a reply; `GET /api/ai/organize/followups` | read |
| `send_email` | Send (`from`, `to`, `cc`, `bcc`, `subject`, `text`, `html`, `attachments` in base64, `signature`, `reply_to_message_id`) | write |
| `list_identities` / `list_signatures` | Possible senders (your address and aliases) and signatures | read |
| `create_draft` / `list_drafts` / `send_draft` | Drafts: save without sending, list, send now | write / read / write |
| `schedule_email` / `list_scheduled` / `cancel_scheduled` | Scheduled sends (`send_at` ISO 8601, `YYYY-MM-DD HH:MM` or Unix) | write / read / write |
| `mark_thread` | Read/unread, star, archive, trash, spam, important, remove snooze or mute, label (`label_id`) | write |
| `snooze_thread` / `mute_thread` | Snooze (`until`) and mute conversations | write |
| `list_labels` | Labels (nested as `Parent/Child`) with unread counts | read |
| `list_filters` / `create_filter` / `delete_filter` | Incoming mail filters (`apply_existing` for mail already received) | read / write |
| `block_sender` | Block an address or `@domain` (to Spam) | write |
| `get_vacation` / `set_vacation` | Auto-reply | read / write |
| `list_events` | Events between `from` and `to` (ISO 8601 or Unix) | read |
| `find_free_time` | Free slots in your calendar, and with `with` also free for those colleagues (`from`, `to` ≤ 62 days, `with`, `duration_minutes`, `work_start_hour`, `work_end_hour`, `include_weekends`, `utc_offset_minutes`, `limit`) → `{free_slots: [{start, end}], duration_minutes, working_hours, utc_offset, busy_events, with, unknown_people}` | read |
| `create_event` / `update_event` / `delete_event` | Calendar | write |
| `list_task_lists` / `list_tasks` | Lists and tasks (`list`, `starred`, `include_completed`, `due_from`, `due_to`, `limit`); `GET /api/tasks/lists`, `GET /api/tasks` | read |
| `create_task` / `update_task` / `complete_task` / `delete_task` | Tasks and subtasks (`title`, `notes`, `list`, `due`, `starred`, `repeat`, `parent_id`, `thread_id`); `POST /api/tasks`, `PATCH`/`DELETE /api/tasks/{id}`, `POST …/complete`/`…/uncomplete` | write |
| `drive_list` / `drive_search` / `drive_get` | Drive: folder or view (`my`, `shared`, `recent`, `starred`, `trash`), search by name with filters, metadata (and text ≤ 256 KB) | read |
| `drive_create_folder` / `drive_upload` / `drive_move` / `drive_share` / `drive_trash` | Create a folder, upload in base64 (≤ 10 MB), move, share (`email` + `role`, `link`: `off`/`org`/`anyone`) and trash | write |
| `docs_get` | Document as Markdown or text; `GET /api/office/items/{id}/doc` | read |
| `docs_create` / `docs_append` / `docs_replace_text` | Create from Markdown, append at the end, replace text; `POST /api/office/items`, `…/doc/append`, `…/doc/replace` | write |
| `sheets_get_range` | Read an A1 range (values and formulas); `GET /api/sheets/items/{id}/range` | read |
| `sheets_create` / `sheets_update_range` / `sheets_append_rows` | Create a workbook with data, write a range, append rows; `POST /api/sheets/items`, `PUT …/range`, `POST …/append` | write |
| `slides_get` | Outline of a presentation; `GET /api/slides/items/{id}/outline` | read |
| `slides_create` / `slides_add_slide` | Create from an outline, add a slide; `POST /api/slides/items`, `POST …/slides` | write |
| `list_hidden_aliases` | Random aliases ("Hide my email"); `GET /api/mail/hidden-aliases` | read |
| `create_hidden_alias` / `toggle_hidden_alias` | Create (`note`) and turn on or off (`alias`, `enabled`, `on_disabled`) | write |
| `list_rooms` / `create_room` | Meeting rooms (with or without a waiting room); returns the link | read / write |
| `admin_overview` | Server status | admin (read if it only reads) |
| `list_users` / `create_user` / `update_user` | Accounts | read / admin |
| `list_domains` / `add_domain` / `check_domain_dns` | Domains and live DNS | read / admin |
| `list_aliases` / `create_alias` / `update_alias` | Aliases and lists | read / admin |
| `queue_status` / `retry_job` | Sending queue | read / admin |

Admin tools only appear in `tools/list` if the key's owner is an administrator.
Deleting users, domains or aliases, and changing the sending server, are **not** in MCP: only in the web app or the CLI. Auto-forwarding (`/api/mail/forwarding*`) is web-only.

The RustMail Assistant (`src/api/ai_agent.rs`) uses this same tool registry internally (`mcp::execute_as_user`, without a key;
scope `write`, or `admin` if the user is one) except `create_user`. It only runs without confirmation the tools in its
`READ_ONLY` list, `create_draft`, and `mark_thread` with `read`/`unread`/`star`/`unstar`/`important`/`unimportant`; everything else becomes
a pending action (`POST /api/ai/assistant/actions/{id}` with `confirm`, `cancel` or `edit`).

Client configuration:
```sh
claude mcp add --transport http rustmail https://mail.example.com/mcp --header "Authorization: Bearer $RUSTMAIL_TOKEN"
```

## `rustmail-cli` CLI

A separate binary (`cargo install --path . --bin rustmail-cli`), a client of the HTTP API.

- `rustmail-cli login --url https://mail.example.com` → asks for the key without echo (or reads it from stdin if it isn't a TTY),
  verifies it with `GET /api/auth/me` and saves it in `$XDG_CONFIG_HOME/rustmail/config.json` (or `~/.config/rustmail/config.json`)
  with `0600` permissions. It refuses to read a config file with more open permissions. It never accepts the key as an argument.
  Only `https://`, except `http://localhost`/`127.0.0.1`.
- The `RUSTMAIL_URL` and `RUSTMAIL_TOKEN` variables take precedence over the config file (for CI). `--profile <name>` for multiple instances.
- `--json` on any command: raw JSON output from the API (for `jq`). Without it, readable tables.
- Exit codes: 0 success, 1 API error, 2 incorrect usage, 3 not authenticated.

Commands:
```
rustmail-cli login | logout | whoami | version
rustmail-cli mail list [--folder inbox] [--query Q] [--limit N]
rustmail-cli mail read <thread-id>
rustmail-cli mail send --to a@b.com [--cc …] [--bcc …] --subject S (--text T | --file body.txt | stdin)
rustmail-cli mail counts
rustmail-cli cal list [--from 2026-12-01] [--to 2026-12-31]
rustmail-cli cal create --title T --start "2026-12-11 10:00" [--end …|--duration 30m] [--attendees a@b,c@d] [--meet]
rustmail-cli cal delete <event-id>
rustmail-cli meet list | create --name N [--no-lobby] | delete <code>
rustmail-cli tasks list [--list L] [--all] [--starred] | add <title…> [--list L] [--due D] [--notes T] [--starred] [--parent ID] | done <id> [--undo] | rm <id>
rustmail-cli drive ls [folder] [--shared|--recent|--starred|--trash] | upload <file…> [--to F] | download <id> [-o PATH] | mkdir <name> [--in F]
rustmail-cli drive share <id> [--with EMAIL] [--role viewer|commenter|editor] [--link off|org|anyone] | rm <id…> [--forever --yes]
rustmail-cli alias ls | new [--note T] | off <alias> [--drop] | on <alias>
rustmail-cli admin overview
rustmail-cli admin domains list | add <domain> | dns <domain> | delete <domain> | catch-all <domain> <email|none>
rustmail-cli admin users list | add <email> --name N [--admin] (password via prompt or stdin) | disable <email> | enable <email> | delete <email> --yes | reset-password <email>
rustmail-cli admin aliases list | add <address> --to a@x,b@x | set <address> --to … | delete <address>
rustmail-cli admin relay show | set --host H --port P --security tls|starttls|none --user U (password via prompt/stdin) | test <to> | remove
rustmail-cli admin queue [--retry <job-id>]
```
