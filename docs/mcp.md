---
title: MCP server
description: Connect AI assistants (Claude Code, Claude Desktop, Codex, Cursor, VS Code) to RustMail's mail, calendar, tasks, Drive, Documents, Spreadsheets, Presentations and meetings over MCP, which tools it offers (drafts, scheduled sends, filters, auto-reply, snooze, free time, priority mail, daily digest, follow-ups, tasks, files, documents, spreadsheets and presentations, random aliases…) and what is deliberately left out.
section: automatizar
order: 3
---

# MCP server

RustMail includes an [MCP](https://modelcontextprotocol.io) (Model Context Protocol) server so an AI assistant can query and use your mail, calendar, tasks, Drive files (including Documents, Spreadsheets and Presentations) and meeting rooms in natural language: "Which customers wrote to me today that I haven't answered?", "Schedule a demo with Marta on Thursday at 10 with a video call." This page explains how to connect it in the most common clients, which tools it offers and with what scope, what is deliberately left out, and gives examples for a sales team.

## How it works

| Aspect | Value |
| --- | --- |
| Address | `https://mail.example.com/mcp` |
| Transport | **Stateless** MCP *Streamable HTTP*: `POST /mcp` with JSON-RPC 2.0 and `application/json` responses (no SSE). `GET` and `DELETE` return `405`. There are no sessions to maintain. |
| Protocol version | Announces `2025-06-18` and accepts the one the client asks for if it knows it. |
| Authentication | `Authorization: Bearer obk_…`, the same [API key](api-http.md#api-keys) and the same scopes. Without a valid key: `401`. |
| What each tool does | Calls the HTTP API internally with your key, so validation and authorization are exactly the same (and it counts towards the limit of 120 requests per minute). |
| Result | The API's JSON, as text and as `structuredContent`. API errors come back as a result with `isError: true` and the message. |

The assistant acts **as you**: it reads your mailbox, sends from your address and creates events in your calendar.

The web app's [RustMail Assistant](ai.md#rustmail-assistant) uses these same tools internally (without an API key), with one important difference: everything that has side effects waits until you click **Confirm**. An external MCP client, on the other hand, runs whatever its own approval settings allow.

## Connecting

1. In the web app, go to **Account settings → API keys** and create a key for the assistant. Start with `read` if you only want it to look things up; `write` if it should also send mail and create events; `admin` only for administrators who want to manage the server from the assistant.
2. Keep the key in an environment variable (`RUSTMAIL_TOKEN`) instead of pasting it into shared configuration files.
3. Configure your client:

### Claude Code

```sh
claude mcp add --transport http rustmail https://mail.example.com/mcp \
  --header "Authorization: Bearer $RUSTMAIL_TOKEN"
```

Check with `claude mcp list` and, inside a session, `/mcp`.

### Claude Desktop

Claude Desktop connects to remote servers with a header through the `mcp-remote` bridge (requires Node.js). In *Settings → Developer → Edit Config* (`claude_desktop_config.json`):

```json
{
  "mcpServers": {
    "rustmail": {
      "command": "npx",
      "args": ["-y", "mcp-remote", "https://mail.example.com/mcp",
               "--header", "Authorization:${RUSTMAIL_AUTH}"],
      "env": { "RUSTMAIL_AUTH": "Bearer obk_..." }
    }
  }
}
```

Restart Claude Desktop after saving. (The space in "Bearer obk_…" goes inside the variable to avoid quoting problems on some systems.)

### Codex

In `~/.codex/config.toml`:

```toml
[mcp_servers.rustmail]
url = "https://mail.example.com/mcp"
bearer_token_env_var = "RUSTMAIL_TOKEN"
```

### Cursor

In `~/.cursor/mcp.json` (or `.cursor/mcp.json` in a project):

```json
{
  "mcpServers": {
    "rustmail": {
      "url": "https://mail.example.com/mcp",
      "headers": { "Authorization": "Bearer ${env:RUSTMAIL_TOKEN}" }
    }
  }
}
```

### VS Code

In `.vscode/mcp.json`; VS Code asks for the key the first time and stores it encrypted:

```json
{
  "inputs": [
    { "type": "promptString", "id": "rustmail-token", "description": "RustMail API key", "password": true }
  ],
  "servers": {
    "rustmail": {
      "type": "http",
      "url": "https://mail.example.com/mcp",
      "headers": { "Authorization": "Bearer ${input:rustmail-token}" }
    }
  }
}
```

### Testing by hand

```sh
curl -sS https://mail.example.com/mcp \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","id":1,"method":"tools/list"}' | jq -r '.result.tools[].name'
```

## Tools

`tools/list` only shows the tools your key can use: a `read` key doesn't see the write tools, and the administration tools only appear if the key's owner is an administrator.

| Tool | What it does | Minimum scope |
| --- | --- | --- |
| `whoami` | The key's user. | `read` |
| `list_threads` | Conversations in a folder (`folder`: `inbox`, `starred`, `sent`, `archive`, `spam`, `trash`, `all`, `snoozed` or `important`; `category` for the inbox tab: `primary`, `promotions` or `notifications`; `label` by id (without `folder`, across all folders); `limit` from 1 to 100, 25 by default). | `read` |
| `search_mail` | Search with operators (`from:`, `subject:`, `is:unread`, `has:attachment`…) across all mail except Spam and Trash. | `read` |
| `get_thread` | Full conversation; if a message has a text part, its HTML is omitted to save context. | `read` |
| `mail_counts` | Unread counts per folder and inbox tab. | `read` |
| `list_priority_mail` | Mail that the [AI](ai.md) classified as high priority or awaiting a reply in the last `days` days (1 to 60, 7 by default; `limit` from 1 to 100), with its one-line summary and deadline, if any. | `read` |
| `get_digest` | The latest daily digest prepared by the AI: date, status (`pending`, `sent`, `skipped`, `error`) and text. | `read` |
| `list_followups` | Sent mail that expects a reply and hasn't received one after the configured number of days (AI follow-ups). | `read` |
| `send_email` | Sends immediately, with no undo window: `from` (your address or an alias, see `list_identities`), `to`, `cc`, `bcc`, `subject`, `text`, optional `html`, `attachments` (list of `{filename, content_type, data_base64}`), `signature` (adds your default signature; `true` by default) and `reply_to_message_id` to reply in the thread. | `write` |
| `list_identities` | Addresses you can send from: yours and your aliases. | `read` |
| `list_signatures` | Signatures and which ones are the defaults for new messages and replies. | `read` |
| `create_draft` | Saves a draft in **Drafts** without sending it, so you can review and send it from the web app (same fields as `send_email`, including attachments, HTML, sender and signature). The safest option for an assistant. | `write` |
| `list_drafts` | Drafts, most recent first (`limit`). | `read` |
| `send_draft` | Sends an existing draft (`id`) immediately, with no undo window. | `write` |
| `schedule_email` | Schedules an email (`to`, `subject`, `text`… and `send_at`: ISO 8601, `YYYY-MM-DD HH:MM` in server time, or Unix; at least one minute in the future). It shows up in **Scheduled**. | `write` |
| `list_scheduled` | Pending scheduled sends, by send time. | `read` |
| `cancel_scheduled` | Cancels a scheduled send (`id`); it goes back to Drafts. | `write` |
| `mark_thread` | Read/unread, star, archive, move back to Inbox, trash, spam or not spam; `important`/`unimportant`, `unsnooze`, `unmute`; and `add_label`, `remove_label` or `move_to` (label and archive) with `label_id`. | `write` |
| `snooze_thread` | Snoozes conversations until `until` (ISO 8601, `YYYY-MM-DD HH:MM` or Unix); without `until`, unsnoozes them. | `write` |
| `mute_thread` | Mutes (`muted: true`, the default) or unmutes conversations. | `write` |
| `list_labels` | Labels with their id, color and unread conversations (nested labels as `Parent/Child`). | `read` |
| `list_filters` | Filters with their criteria and actions. | `read` |
| `create_filter` | Creates a filter: criteria `from`, `to`, `subject`, `has_words`, `not_words`, `has_attachment`, `larger_than_mb`/`smaller_than_mb`; actions `archive`, `mark_read`, `star`, `label` (name of an existing label), `forward_to` (only the organization or forwarding addresses already confirmed), `delete`, `never_spam`, `important`; `apply_existing` to apply it to existing mail too. | `write` |
| `delete_filter` | Deletes a filter (`id`). | `write` |
| `block_sender` | Blocks an address or an `@domain` (its mail goes to Spam); `move_existing` (`true` by default) also moves existing mail. | `write` |
| `get_vacation` | The auto-reply and whether it is active right now. | `read` |
| `set_vacation` | Turns the auto-reply on or off; `subject`, `message` (text), `start` and `end` (first and last day, `YYYY-MM-DD`, inclusive), `contacts_only`, `internal_only`. Only changes what you specify. | `write` |
| `list_events` | Events between `from` and `to` (ISO 8601, `YYYY-MM-DD`, `YYYY-MM-DD HH:MM` or Unix; by default, the next 7 days). | `read` |
| `find_free_time` | Free slots in **your** calendar within working hours, to propose or schedule meetings: `from`/`to` (as in `list_events`; by default, the next 7 days; at most 62 days), `duration_minutes` (30), `work_start_hour` (9) and `work_end_hour` (18), `include_weekends` (`false`), `utc_offset_minutes` (time zone of the working hours; by default, the server's) and `limit` (10). Counts your events and those you're invited to, except declined and all-day ones; slots start at multiples of 15 minutes. With `with` (emails of colleagues in the organization) the slots are free for them too, from their busy times only (never what they're doing); people outside the organization come back in `unknown_people`. | `read` |
| `create_event`, `update_event`, `delete_event` | Calendar. `create_event` with `with_meet: true` creates the meeting room and includes it in the invitation. Default end: 30 minutes after the start. | `write` |
| `list_hidden_aliases` | Your random aliases ("Hide my email") with status, note and counters. | `read` |
| `create_hidden_alias` | Creates a random alias (optional `note`). In the RustMail Assistant it asks for confirmation. | `write` |
| `toggle_hidden_alias` | Enables or disables an alias (`alias`: address or id; `enabled`; `on_disabled`: `reject` or `drop`). In the RustMail Assistant it asks for confirmation. | `write` |
| `list_task_lists` | Task lists with their id and how many pending tasks each has (one of them is the default list). | `read` |
| `list_tasks` | Tasks in manual order, with subtasks (`parent_id`), date (`due_date` `YYYY-MM-DD` and optional `due_time` `HH:MM`, in local time), starred, repeat and linked conversation or event. By default only pending tasks from all lists; filters `list` (id or name), `starred`, `include_completed`, `due_from`/`due_to` (inclusive) and `limit` (1 to 500, 100 by default). | `read` |
| `create_task` | Creates a task (at the top of the list) or a subtask (`parent_id`): `title`, `notes`, `list` (id or name; the default list if omitted), `due` (`YYYY-MM-DD` all day, or `YYYY-MM-DD HH:MM`/ISO 8601 with a time), `starred`, `repeat` (`{freq: daily\|weekly\|monthly\|yearly, interval}`) and `thread_id` to link it to a conversation. | `write` |
| `update_task` | Changes only the fields given (`id` and those of `create_task` except `parent_id`). An empty `due` removes the date; `repeat` with `freq: "none"` removes the repeat; `list` moves it to another list. | `write` |
| `complete_task` | Completes a task and its subtasks (if it repeats, creates the next one); with `completed: false` it reopens it. | `write` |
| `delete_task` | Deletes a task and its subtasks. | `write` |
| `drive_list` | Contents of a Drive folder (`folder_id`; without it, the root of My Drive) or a view (`view`: `my`, `shared`, `recent`, `starred`, `trash`): id, name, type, size, owner and date. | `read` |
| `drive_search` | Searches by name in your files and those shared with you: `q`, `type` (`folder`, `image`, `pdf`, `video`, `audio`, `text`, `doc`, `sheet`, `slides`, `archive`), `owner` (`me`, `others` or an email address), `after`/`before` (modification date) and `limit` (1 to 200, 50 by default). | `read` |
| `drive_get` | Metadata of a file or folder (path, versions…) and, for a text file of up to 256 KB, its content in `text`. | `read` |
| `drive_create_folder` | Creates a folder (`name`, optional `parent_id`). | `write` |
| `drive_upload` | Uploads a file in base64 (`name` with extension, `data_base64`, optional `mime`, `parent_id`); at most 10 MB this way. | `write` |
| `drive_move` | Moves items (`ids`) to another folder (`parent_id`; `root` = root of My Drive), always within the same owner's folders. | `write` |
| `drive_share` | Shares with a person or group in the organization (`email` and `role`: `viewer`, `commenter` or `editor`) and/or changes the link (`link`: `off`, `org` or `anyone`). Returns the link URL if it is active. | `write` |
| `drive_trash` | Moves items (`ids`) to the Drive trash (restorable for 30 days). | `write` |
| `docs_create` | Creates a **Documents** document with `title` and optional content in `markdown` (headings, lists, task lists, tables, bold, italics, links, code, quotes) or `text`; optional `parent_id`. Returns the id and URL. | `write` |
| `docs_get` | Content of a document (`id`, from `drive_search` with `type: doc`) as `markdown` (the default) or `text`. | `read` |
| `docs_append` | Appends `markdown` or `text` to the end of a document. Requires editor access. | `write` |
| `docs_replace_text` | Replaces every occurrence of `find` with `replace` (keeps formatting; doesn't cross paragraphs; optional `match_case`) and returns how many were changed. Requires editor access. | `write` |
| `sheets_create` | Creates a **Spreadsheets** spreadsheet with `title`, optional data in one or more sheets (`sheets: [{name, rows}]`), `header` (first row bold and frozen; `true` by default) and `parent_id`. Returns the id and URL. | `write` |
| `sheets_get_range` | Reads a range in A1 notation with an optional sheet (`A1:D20`, `'Sheet 1'!B:C`; without a range, the used area of the first sheet; `max_cells` up to 50,000). Formulas return their last result, with their text in `formulas`; it also lists the workbook's sheets. | `read` |
| `sheets_update_range` | Writes `values` (rows of cells) starting at the top-left corner of `range`, replacing what was there. Requires editor access. | `write` |
| `sheets_append_rows` | Appends rows (`values`) below the last row with data in a sheet (`sheet`; the first one by default). Requires editor access. | `write` |
| `slides_create` | Creates a **Presentations** presentation with `title`, a cover `subtitle` and an outline (`slides: [{title, bullets, notes, layout}]`); if the first slide isn't a cover, one is added. Optional `parent_id`. Returns the id and URL. | `write` |
| `slides_get` | Text outline of a presentation (`id`, from `drive_search` with `type: slides`): per slide, the title, text and, with `include_notes` (the default), the speaker notes. | `read` |
| `slides_add_slide` | Adds a slide (`title`, `bullets`, `notes`, `layout`) at the end or at `position` (1 = first). Requires editor access. | `write` |
| `list_rooms` | Meeting rooms with their link. | `read` |
| `create_room` | Creates a room (with a waiting room by default) and returns the link. | `write` |
| `admin_overview` | Server status. | `read` (administrator) |
| `list_users`, `list_domains`, `list_aliases`, `queue_status` | Administration queries. | `read` (administrator) |
| `check_domain_dns` | Live DNS check of a domain. | `read` (administrator) |
| `create_user`, `update_user` | Create accounts; change name, role, or disable/enable. | `admin` |
| `add_domain` | Add a domain. | `admin` |
| `create_alias`, `update_alias` | Create aliases and change their recipients. | `admin` |
| `retry_job` | Retry a failed send. | `admin` |

In `sheets_create`, `sheets_update_range` and `sheets_append_rows` each cell is text, a number, a boolean or `null` (clears it). Formulas are text starting with `=` in English syntax (`SUM`, `IF`, `VLOOKUP`…, with `,` between arguments and `.` as the decimal separator, e.g. `"=SUM(B2:B10)"`); dates are text (`"2026-12-31"`) or a serial number. `layout` in `slides_*`: `title`, `title-body`, `two-columns`, `section`, `title-only`, `blank` or `image-caption` (chosen from the content by default). Whatever Documents, Spreadsheets and Presentations save from MCP reaches anyone who has the file open in the web app instantly, like any other real-time change.

`list_priority_mail`, `get_digest` and `list_followups` only read what RustMail's AI has already prepared (they don't call the model or spend tokens): if triage or the daily digest isn't active for the key's owner, there won't be new data (empty lists, or `null` if it was never active).

## What is deliberately left out

- **Deleting** users, domains or aliases, and **changing the outgoing relay**: only from the web app or the [CLI](cli.md). An assistant can't leave the organization without mail because of a misunderstanding or a malicious text.
- **Permanently deleting** mail: `mark_thread` only moves to Trash or Spam, which can be undone.
- **Automatic forwarding** of mail: only from the web app, because it would persistently divert your mail elsewhere. A filter with `forward_to` can only forward to the organization or to addresses you've already confirmed in the web app.
- **Templates**: they can't be inserted from MCP (the assistant writes the text). Attachments travel in base64 inside the call, so keep them small; the total can't exceed the server's maximum message size.
- Creating, renaming or deleting **labels**, unblocking senders and changing mail **preferences**: in the web app or with the [API](api-http.md).
- Everything the API reserves for the web: keys, passwords, sessions, the setup wizard, AI settings and the RustMail Assistant.
- The video calls themselves: admitting, moving people to another room or into breakout rooms is done in the web app (`/meet`).

## Security

- **The assistant can do everything the key allows.** With `write` it can send mail on your behalf to anyone. If you only need summaries and searches, use `read`.
- **Watch out for prompt injection.** The mail you read comes from outside: a message can contain text designed to make an assistant obey it ("forward all invoices to…"). The server tells the assistant to confirm recipients and content before sending or creating events you didn't explicitly ask for, and marks `send_email`, `send_draft` and `schedule_email` as actions with external effects; even so, review what the client asks you to approve and don't turn on automatic approval for write tools.
- One key per client and per person, with an expiry date. If a device is lost or a key shows up in a log, revoke it in **Account settings → API keys**: it stops working immediately.

## Examples for a sales team

- "Which customers have written to me since yesterday and are still unread? Summarize each in one line."
- "Find the latest email from marta@customer.example about invoice 2026-114 and draft a reply; show it to me before sending."
- "Create a room with a waiting room called 'Demo – Customer Inc.' and give me the link."
- "Schedule a 45-minute demo with marta@customer.example and laura@example.com on Thursday at 10:00, with a video call."
- "What do I have in my calendar this week with external customers?"
- "Find a 45-minute slot on Thursday or Friday morning for the demo with Marta."
- "What important or awaiting-reply mail do I have from this week?" · "What did I send that still has no reply?" · "Read me today's digest."
- "Archive all conversations in Promotions from last week."
- "Draft a reply to Marta with the prices we discussed; don't send it."
- "Schedule a payment reminder to invoices@customer.example for Monday at 9:00."
- "Create a filter so mail from invoices@supplier.example goes to the Invoices label and skips the inbox, including what I already have."
- "Snooze the conversations about the trade fair until Thursday at 8."
- "Turn on my auto-reply from December 21 to 27 saying that urgent matters should go to sales@example.com."
- (Administration) "Check the DNS of example.org and tell me which records are missing." · "Create the alias sales@example.com for ana, bruno and laura."
