---
title: API
description: How to use the RustMail HTTP API with an API key, covering scopes, web-only operations, errors, limits, pagination and complete curl workflows for reading, sending with attachments, scheduling, filtering, snoozing, setting up Cloudflare, AI, Tasks, Drive, Documents, Spreadsheets, Presentations, Vault and PGP, account security, privacy, protected mail, direct sending and encryption.
section: automatizar
order: 1
---

# API

RustMail exposes all of its functionality through a JSON HTTP API under `/api`: the same one used by the web app, the [CLI](cli.md) and the [MCP server](mcp.md). This page explains how to authenticate with an API key, what each scope allows, what can only be done from the web app, and how errors, limits and pagination work. It then walks through the common workflows with `curl`: reading unread mail, sending a message (with attachments, from an alias, with Undo or scheduled), organizing the mailbox (labels, snooze, filters, blocked senders, auto-reply), creating a meeting with its event, setting up Cloudflare and using the AI features. After that there is one section per area with its routes: [Tasks](#tasks), [Drive](#drive), [Documents](#documents-rustmail-editors), [Spreadsheets](#spreadsheets), [Presentations](#presentations), [Vault and PGP](#vault-and-pgp), [Account security](#account-security) (two-step verification, passkeys and sessions), [Sending limits](#sending-limits), [Privacy](#privacy), [Protected mail and aliases](#protected-mail-and-aliases), [Direct sending](#direct-sending), [TLS encryption](#tls-encryption-for-incoming-mail) and [Encryption at rest](#encryption-at-rest). The complete reference of routes and schemas is on your server's **`/developers`** page and in the **OpenAPI 3.1** specification at `/api/openapi.json`.

## Basics

| Aspect | Value |
| --- | --- |
| Base URL | Your server's URL plus `/api`, for example `https://mail.example.com/api`. |
| Format | JSON (`Content-Type: application/json`) in requests and responses. Attachment downloads return the file. |
| Authentication | `Authorization: Bearer obk_…` (API key). The web app uses the `sid` session cookie instead. |
| Dates | Unix seconds (integers), in UTC. |
| Identifiers | Prefixed strings: `thr_…` (conversation), `msg_…` (message), `drf_…` (draft), `upl_…` (uploaded file), `sig_…` (signature), `tpl_…` (template), `lbl_…` (label), `flt_…` (filter), `blk_…` (block), `fwd_…` (forwarding address), `evt_…` (event), `usr_…` (user), `dom_…` (domain), `job_…` (job), `air_…` (AI rule), `conv_…` (Assistant conversation), `act_…` (pending Assistant action), `tl_…` (task list), `tsk_…` (task), `drv_…` (Drive item: folder, file, document, spreadsheet or presentation), `drvu_…` (resumable upload), `shr_…` (share), `cmt_…` (comment), `pk_…` (passkey), `hal_…` (random alias), `pm_…` (protected message). Meeting rooms are identified by their code `abc-defg-hij`. |
| Errors | `{"error": "human-readable message"}` with a 4xx or 5xx status code. |
| Specification | `GET /api/openapi.json` (public), generated from `docs/openapi.json`. It documents every route, including the public ones outside `/api` (`/.well-known/…`). |
| Browsable reference | `https://mail.example.com/developers` (public), with `curl` examples and links to the CLI and MCP. |

## API keys

1. Sign in to the web app and go to **Account settings → API keys** (`/settings`). Create a key with a name, a **scope** and an expiry (1 to 365 days; 90 by default; or no expiry).
2. The key looks like `obk_` + 64 hexadecimal characters and is **shown only once, when created**. After that it is identified by its visible prefix (`obk_` + 8 characters), along with its creation date, last use and expiry.
3. Send it with every request:

```sh
export RUSTMAIL_URL=https://mail.example.com
export RUSTMAIL_TOKEN=obk_...

curl -sS "$RUSTMAIL_URL/api/auth/me" -H "Authorization: Bearer $RUSTMAIL_TOKEN"
# {"user":{"id":"usr_…","email":"ana@example.com","name":"Ana Smith","is_admin":false}}
```

Rules:

- A key **acts as its owner**, restricted by its scope: it sees that person's mailbox, calendar and meeting rooms, nothing else.
- Each user can have up to 50 keys. **Revoking** a key invalidates it immediately.
- A key stops working if it expires, is revoked, or its owner is deactivated.
- Only the SHA-256 of the key is stored in the database: a copy of the database cannot be used to authenticate.

### Scopes

| Scope | Allows |
| --- | --- |
| `read` | Reads only (`GET`): mail, calendar, meeting rooms. If the owner is an administrator, also `GET /api/admin/*` (status, users, domains, DNS, aliases, queue, settings). |
| `write` | Everything in `read` plus any other method outside `/api/admin/*`: sending mail, drafts and attachments, changing messages, labels, filters, blocked senders, auto-reply and preferences, creating, editing and deleting events and rooms, and changing the account name. Note: some queries are `POST` (such as `POST /api/mail/filters/preview`) and require `write`. |
| `admin` | Everything in `write` plus all of `/api/admin/*`. Only an administrator can create one; if the owner stops being an administrator, the key loses the admin part. |

For a script that only reads mail, or an assistant that should only look things up, use `read`.

### Web only

These operations can **never** be performed with a key; the response is `403 {"error": "…"}` (web only, not with an API key):

| Operation | Routes |
| --- | --- |
| Create, list and revoke keys | `/api/account/api-keys*` |
| Change the password | `/api/account/password` |
| Sign out sessions | `/api/account/sessions/*` |
| Setup wizard | `/api/setup` |
| Sign in and sign out | `/api/auth/login`, `/api/auth/logout` |
| Real time and meetings (WebSocket) | `/api/ws`, `/api/meet/ws/*` |
| Automatic mail forwarding (view, enable, add and confirm addresses) | `/api/mail/forwarding*` |
| User AI settings (may include the user's own provider key) | `/api/ai/settings*` |
| Organization AI settings | `/api/admin/ai*` |
| Two-step verification, passkeys, trusted devices and organization policy | `/api/auth/mfa/*`, `/api/auth/passkey/*`, `/api/account/security*`, `/api/admin/security*` (including changing the sending limits, `PUT /api/admin/security/send-limits`; reading them with `GET` does accept a key, see [Sending limits](#sending-limits)) |
| Drive storage (S3 credentials) | `/api/admin/drive/storage*` |
| Encryption at rest (data key rotation and backups) | `/api/admin/encryption*` |
| Vault key (save, read the secret part, renew, recovery, publish to WKD and Autocrypt, enable and disable) | `/api/vault/key`, `/api/vault/key/secret`, `/api/vault/key/public`, `/api/vault/key/recovery`, `/api/vault/key/password-wrap`, `/api/vault/key/options`, `/api/vault/enable`, `/api/vault/disable` |
| Real-time editing of Documents, Spreadsheets and Presentations (WebSocket) | `/api/office/{id}/ws` |
| RustMail Assistant | `/api/ai/assistant/*` (responds `403 {"error": "…"}`: the Assistant can only be used from the web app) |

These routes are rejected with `403` before reaching the handler and **do not count** towards the key's limit of 120 requests per minute.

This way, a leaked key cannot create more keys, change its owner's password, sign them out of their sessions, divert their mail to another address, read or change AI provider keys, talk to the Assistant on their behalf, remove their two-step verification, read their Vault private key, or change the server's storage or encryption. (A filter with `forward_to` can be created with a key, but only towards addresses in the organization or forwarding addresses already confirmed from the web app.)

## Main routes

| Area | Method and route | What it does | Scope |
| --- | --- | --- | --- |
| Account | `GET /api/auth/me` | The key's user. | `read` |
| | `PATCH /api/account` | Change the display name: `{name}`. | `write` |
| | `PUT`/`DELETE /api/account/avatar` | Set or remove your profile photo (see [Profile photos](#profile-photos)). | `write` |
| | `GET /api/users/{id}/avatar` | Photo of a user in the organization (`404` if they have none). | `read` |
| | `GET /api/users/avatars` | Who has a photo: `[{user_id, email, avatar_url}]`. | `read` |
| Mail | `GET /api/mail/threads` | Conversations: `folder`, `category`, `label`, `q`, `cursor`, `limit`, `sort`, `view`. | `read` |
| | `GET /api/mail/threads/{id}` | A conversation with its messages. | `read` |
| | `POST /api/mail/threads/actions` | `{thread_ids, action, label_id?}` (see below). | `write` |
| | `PATCH /api/mail/messages/{id}` | `{is_read?, is_starred?}`. | `write` |
| | `GET /api/mail/messages/{id}/attachments/{index}` | Download an attachment. | `read` |
| | `GET /api/mail/messages/{id}/inline/{cid}` | Inline image (`Content-ID`) of a message, e.g. one in a signature. PNG/JPEG/GIF/WebP only. | `read` |
| | `POST /api/mail/send` | Send now: `{to, cc?, bcc?, subject, text, html?, reply_to_message_id?, from?, attachments?}`. | `write` |
| | `GET /api/mail/counts` | Unread counts: `inbox_unread`, `primary_unread`, `promotions_unread`, `notifications_unread`, `spam_unread`. | `read` |
| Labels and state | `GET`/`POST /api/mail/labels`, `PATCH`/`DELETE /api/mail/labels/{id}` | Nested labels (`Parent/Child`), color and visibility. | `read` / `write` |
| | `POST /api/mail/threads/state` | `{thread_ids, action, until?, label_id?}`: snooze, mute, important, move to. | `write` |
| Compose | `GET`/`POST /api/mail/drafts`, `GET`/`PUT`/`DELETE /api/mail/drafts/{id}`, `GET /api/mail/drafts/counts` | Drafts and scheduled messages. | `read` / `write` |
| | `POST /api/mail/drafts/{id}/send`, `POST /api/mail/drafts/{id}/cancel` | Send with Undo or at a set time; cancel. | `write` |
| | `POST /api/mail/uploads`, `POST /api/mail/uploads/from-message`, `GET`/`DELETE /api/mail/uploads/{id}` | Files to attach. | `write` / `read` |
| | `GET`/`POST /api/mail/signatures`, `PATCH`/`DELETE /api/mail/signatures/{id}` | Signatures (HTML sanitized with the signature profile; `warnings` with notices). | `read` / `write` |
| | `GET`/`POST /api/mail/signature-images`, `GET`/`DELETE /api/mail/signature-images/{id}` | Signature images (visible only to their owner). | `read` / `write` |
| | `GET`/`POST /api/mail/templates`, `PATCH`/`DELETE /api/mail/templates/{id}` | Templates. | `read` / `write` |
| | `GET`/`PUT /api/mail/compose/settings` | `undo_seconds` and default signatures. | `read` / `write` |
| | `GET /api/mail/identities`, `GET /api/mail/contacts?q=` | Addresses you can send from; recipient autocomplete. | `read` |
| Protection and expiry | `GET`/`PUT /api/mail/drafts/{id}/security` | `{expires_in?, protection?: {salt, iterations, iv, verifier, hint?, expires_in?, ciphertext}}`: expiry and protected copy (encrypted in the client) applied when the draft is sent. See [Protected mail](mail.md#password-protected-mail). | `read` / `write` |
| | `GET /api/mail/threads/{id}/security` | Per message: the alias that received it, expiry and the status of the protected message (opened, attempts, replies). | `read` |
| | `POST /api/mail/protected/{id}/revoke`, `GET /api/mail/protected/{id}/replies` | Revoke the link (deletes the encrypted copy); encrypted secure replies. | `write` / `read` |
| | `GET /api/protected/{token}`, `POST /api/protected/{token}/unlock`, `POST /api/protected/{token}/reply` | Public page `/p/{token}` (no session): data to ask for the password, open with `{auth}`, and reply. | public |
| Random aliases | `GET`/`POST /api/mail/hidden-aliases`, `PATCH`/`DELETE /api/mail/hidden-aliases/{id}`, `GET /api/mail/hidden-aliases/for-message/{id}` | Hide my email: create (`{note}`), enable/disable (`{enabled, on_disabled: reject\|drop, note}`), delete. | `read` / `write` |
| | `GET`/`PUT /api/admin/hidden-aliases` | Organization-wide `{enabled?, max_per_user?, domain?}` (partial update). | `admin` |
| Mail settings | `GET`/`PUT /api/mail/prefs` | Preferences (page size, density, reading pane, inbox type…). | `read` / `write` |
| | `GET`/`POST /api/mail/filters`, `PATCH`/`DELETE /api/mail/filters/{id}`, `POST /api/mail/filters/preview` | Filters. | `read` / `write` |
| | `GET`/`POST /api/mail/blocked`, `DELETE /api/mail/blocked/{id}` | Blocked senders. | `read` / `write` |
| | `GET`/`PUT /api/mail/vacation` | Auto-reply. | `read` / `write` |
| | `/api/mail/forwarding*` | Automatic forwarding and confirmed addresses. | web only |
| Calendar | `GET /api/calendar/events?from=&to=` | Your own events, those in calendars shared with you and those you are invited to (maximum range 400 days; `from` and `to` are required). Repeating events come as one entry per occurrence, with `series_id` and `recurrence_id`. | `read` |
| | `POST /api/calendar/events` | `{title, start_at, end_at, all_day?, description?, location?, color?, attendees?, with_meet?, calendar_id?, timezone?, rrule?, reminders?}`. | `write` |
| | `PATCH`/`DELETE /api/calendar/events/{id}?scope=&occurrence=` | The organizer, or someone the calendar is shared with to edit. For a repeating event, `scope` is `this`, `following` or `all` and `occurrence` is the occurrence's `recurrence_id`. | `write` |
| | `PUT /api/calendar/events/{id}/reminders`, `GET`/`PUT /api/calendar/settings`, `GET /api/calendar/reminders/recent` | Your own reminders and default reminders. | `read` / `write` |
| | `GET`/`POST /api/calendar/calendars`, `PATCH`/`DELETE …/{id}`, `PUT …/{id}/shares`, `POST …/{id}/refresh` | Your calendars, sharing, and subscriptions. | `read` / `write` |
| | `POST /api/calendar/subscriptions`, `POST /api/calendar/import` | Subscribe to an `https://`/`webcal://` address; import iCalendar text (`{ics, calendar_id?}`). | `write` |
| | `POST`/`DELETE /api/calendar/feed`, `GET /ical/{token}.ics` | Your private iCal address (the address itself needs no session). | `write` / — |
| | `POST /api/admin/calendar/resources`, `PATCH`/`DELETE …/{id}` | Rooms and equipment. | `admin` |
| Meetings | `GET /api/meet/rooms` | Rooms across the whole organization (up to 500). | `read` |
| | `POST /api/meet/rooms` | `{name, lobby_enabled?}` (waiting room enabled by default). | `write` |
| | `GET /api/meet/rooms/{code}` | Public data of a room (no authentication required). | — |
| | `DELETE /api/meet/rooms/{code}` | Owner only. | `write` |
| Tasks | `GET`/`POST /api/tasks/lists`, `GET`/`POST /api/tasks`, `GET`/`PATCH`/`DELETE /api/tasks/{id}`, `POST /api/tasks/{id}/move`, `…/complete`, `…/uncomplete` | Lists and tasks with subtasks, dates, recurrence and links to an email or event. See [Tasks](#tasks). | `read` / `write` |
| Drive | `GET /api/drive/items?parent_id=`, `GET`/`PATCH`/`DELETE /api/drive/items/{id}`, `GET`/`PUT …/content`, `POST /api/drive/files`, `/api/drive/uploads*`, `…/shares`, `…/link` | Files and folders, resumable uploads, versions, sharing and public links. See [Drive](#drive). | `read` / `write` |
| Documents, Spreadsheets and Presentations | `/api/office/items*`, `/api/sheets/*`, `/api/slides/*` | Create, read and write in Markdown, cell ranges, slide outlines, comments, versions and AI. See [Documents](#documents-rustmail-editors). | `read` / `write` |
| Vault and PGP | `GET /api/vault/status`, `/api/vault/contacts*`, `POST /api/vault/lookup`, `POST /api/vault/send` | OpenPGP keys, end-to-end encryption and contact keys. See [Vault and PGP](#vault-and-pgp). | `read` / `write` (the key itself, web only) |
| Account security | `/api/account/security*`, `/api/account/sessions*`, `/api/auth/mfa/*`, `/api/auth/passkey/*` | Two-step verification, passkeys and sessions. See [Account security](#account-security). | web only |
| Privacy | `GET`/`PUT /api/mail/privacy`, `/api/mail/privacy/senders*`, `GET /api/mail/messages/{id}/body` | Remote images, trackers and trusted senders. See [Privacy](#privacy). | `read` / `write` |
| Sending limits | `GET /api/mail/send-limits` | Your organization's limits (recipients per message, interval, 24-hour quota) and how much you have used in the last 24 hours. | `read` |
| Administration | `GET /api/admin/overview`, `/users`, `/domains`, `/domains/{id}/dns`, `/aliases`, `/settings`, `/queue` | Queries (owner must be an administrator). | `read` |
| | `POST`/`PATCH`/`PUT`/`DELETE` on `/api/admin/*` | Users, domains, aliases, sending server, test send, inbound secret, retrying jobs. | `admin` |
| | `GET`/`PUT /api/admin/updates`, `POST /api/admin/updates/check` | New version notice: running and latest version, turning the daily check on or off, checking now. | `read` / `admin` |
| | `POST /api/admin/updates/install`, `PUT /api/admin/updates/webhook` | Back up and install the latest version; `{url}` of the panel's deploy address (`null` removes it, never returned). | web session |
| | `/api/admin/mail-tls*`, `/api/admin/domains/{id}/mail-tls*` | MX certificate, ACME, MTA-STS, TLS-RPT and DANE. See [TLS encryption](#tls-encryption-for-incoming-mail). | `read` / `admin` |
| | `/api/admin/privacy*`, `/api/admin/hidden-aliases`, `/api/admin/vault*`, `/api/admin/drive/usage`, `/api/admin/drive/quotas/{user_id}` | Privacy and IP retention, random aliases, Vault policy, Drive usage and quotas. | `read` / `admin` |
| | `GET /api/admin/suppressions?q=&limit=`, `DELETE /api/admin/suppressions/{id}`, `GET /api/admin/mail-reports?limit=`, `GET`/`POST /api/admin/storage/cleanup` | Suppression list, bounces and complaints received, storage cleanup status and "free space now". See [Bounces and suppression](sending-mail.md#bounces-complaints-and-the-suppression-list). | `read` / `admin` |
| | `/api/admin/security*`, `/api/admin/drive/storage*`, `/api/admin/encryption*` | Security policy and sending limits, Drive storage, encryption at rest. | web only (except `GET /api/admin/security/send-limits`: `read`, administrators) |
| Direct sending | `GET /api/admin/sending`, `GET /api/admin/sending/readiness?probe=&domain=`, `GET /api/admin/sending/queue?filter=pending\|deferred\|bounced\|sent`, `GET /api/admin/sending/dkim`, `GET /api/admin/sending/credentials` | Sending mode and settings, "Can this server send mail?", direct delivery queue, DKIM keys and credentials for the dedicated sending server. See [Sending mail](sending-mail.md#direct-delivery-from-your-server). | `read` |
| | `PUT /api/admin/sending` (`{mode?, settings?}`), `POST …/pause`, `POST …/resume`, `POST …/test` (`{to}`), `POST …/queue/{id}/retry`, `DELETE …/queue/{id}`, `POST`/`PATCH`/`DELETE …/dkim[/{id}]`, `POST`/`PATCH`/`DELETE …/credentials[/{id}]` | Change the mode, pause, test, retry or delete, generate and activate DKIM keys, create credentials (the password is returned only when created). | `admin` |
| | `GET /api/admin/cloudflare`, `GET /api/admin/domains/{id}/cloudflare` | Cloudflare connection and a domain's status (owner must be an administrator). | `read` |
| | `PUT`/`DELETE /api/admin/cloudflare`, `POST /api/admin/domains/{id}/cloudflare/receive`, `…/send` | Connect the token and set up receiving and sending. See [Cloudflare](#set-up-cloudflare). | `admin` |
| | `GET /api/admin/domains/{id}/sending-setup` | Sending services RustMail can set up (owner must be an administrator). | `read` |
| | `POST /api/admin/domains/{id}/sending-setup` | Set up Resend, SendGrid, Mailgun, Postmark or SES. See [Sending service](#set-up-a-sending-service). | `admin` |
| AI | `GET /api/ai/status` | Whether you can use AI, with what, and how much you have spent. | `read` |
| | `POST /api/ai/write/*` | Compose, rewrite, quick replies, summary, translation and actions. See [AI](#ai). | `write` (the summary `GET`, `read`) |
| | `/api/ai/organize/*` | Triage, priority, notifications, AI rules, daily digest, follow-ups, AI search and cleanup. | `read` / `write` |
| | `/api/ai/settings*`, `/api/admin/ai*`, `/api/ai/assistant/*` | AI settings and the Assistant. | web only |

Actions for `POST /api/mail/threads/actions`: `read`, `unread`, `star`, `unstar`, `archive`, `inbox`, `trash`, `spam`, `not_spam`, `delete_forever` (only from Trash or Spam), `add_label` and `remove_label` (with `label_id`). Up to 500 conversations per call.

The `q` search accepts the same operators as the web app (`from:`, `to:`, `subject:`, `is:unread`, `is:read`, `is:starred`, `has:attachment`, `in:`, `label:`, `after:`, `before:`, `"phrase"`, `-exclude`); see [Mail](mail.md#search). Search runs on PostgreSQL full-text search: it ignores case and accents, does not stem words, and the last word of each term matches as a prefix. With `q`, the search covers all mail except Spam and Trash, whatever the `folder`, unless you use `in:`.

Folders (`folder`): `inbox`, `starred`, `snoozed` (Snoozed, ordered by return time), `important`, `sent`, `archive`, `spam`, `trash`, `all`. Drafts and Scheduled are not folders: they live under `/api/mail/drafts`. Inbox tabs (`category`): `primary`, `promotions` and `notifications` (automated, transactional mail: receipts, order confirmations, security alerts, sign-in codes, service notifications). With `folder=inbox` and no `q`, `sort=important_first|unread_first|starred_first` changes the order (like the web app's inbox type). `view=messages` returns one item per message, with `message_id`. Each conversation also includes `important`, `muted` and `snoozed_until`.

The preferences in `/api/mail/prefs` (page size, density, reading pane…) are applied by the web app; the API does not use them when responding: pass `limit` and `sort` explicitly.

The working contracts with the types of each response are in [`docs/API.md`](API.md), [`docs/ADMIN_API.md`](ADMIN_API.md) and [`docs/AUTOMATION_CONTRACT.md`](AUTOMATION_CONTRACT.md); `/developers` and `/api/openapi.json` are the public reference.

### Profile photos

`PUT /api/account/avatar` accepts the raw image (`Content-Type: image/png`, `image/jpeg`, `image/webp` or `application/octet-stream`) or a `multipart/form-data` form with a `file` field:

```bash
curl -sS -X PUT "$RUSTMAIL_URL/api/account/avatar" -H "Authorization: Bearer $RUSTMAIL_TOKEN" \
  -H "Content-Type: image/jpeg" --data-binary @photo.jpg
# {"avatar_url":"/api/users/usr_…/avatar?v=3f9a1c0b7d2e4a61"}
```

- PNG, JPEG or WebP only, up to 2 MiB and 2048×2048 px. The type is determined by the content (magic numbers), not by the header: SVG, GIF, HTML or anything else → `415`; corrupt image or too many pixels → `400`; more than 2 MiB → `413`.
- The server re-encodes it: centered square crop, at most 512×512, JPEG (PNG if it has transparency). This strips metadata (EXIF, GPS). It is stored in the blob store, encrypted at rest if encryption is enabled.
- `avatar_url` (or `null`) appears in `GET /api/auth/me`, the admin user list, `GET /api/mail/contacts`, `GET /api/drive/people`, Drive shares, document comments and presence, meeting participants (only for signed-in users) and the sender of each message if it is someone in the organization and the message passes DMARC. The `?v=` changes with every new photo.
- Viewing the image requires a session or a key from this installation. Public pages (protected mail, Drive links) and meeting guests see initials.
- Scope: your own, `write` (not web only); another user's, `PUT`/`DELETE /api/admin/users/{id}/avatar` with `admin`.

## Pagination

`GET /api/mail/threads` paginates with a cursor:

| Parameter | Value |
| --- | --- |
| `limit` | 1 to 100; 50 by default. |
| `cursor` | The `next_cursor` from the previous response (a numeric offset). |
| `next_cursor` | `null` when there are no more results. |

```sh
cursor=0
while [ "$cursor" != "null" ]; do
  page=$(curl -sS "$RUSTMAIL_URL/api/mail/threads?folder=archive&limit=100&cursor=$cursor" \
    -H "Authorization: Bearer $RUSTMAIL_TOKEN")
  echo "$page" | jq -r '.threads[] | "\(.id)\t\(.subject)"'
  cursor=$(echo "$page" | jq '.next_cursor')
done
```

The other lists return everything at once: drafts (`limit` from 1 to 500, 100 by default, no cursor), rooms (up to 500), queue (the 100 most recent unfinished jobs), events (within the requested range), and labels, filters, blocked senders, signatures and templates (all of them, bounded by their maximums).

## Errors

| Code | When | Example `error` |
| --- | --- | --- |
| `400` | Invalid data. | "Add at least one recipient" |
| `401` | No key, or an invalid, expired or revoked key, or a deactivated owner. | "Invalid or expired API key" |
| `403` | Insufficient scope, web-only operation, not an administrator, not the owner, or the organization's policy does not allow it (e.g. maximum number of random aliases reached). | "The API key is not allowed to do this (scope: read)" |
| `404` | Does not exist or is not yours. | "Conversation not found" |
| `409` | Conflict with the current state: already exists, the domain still has users, the draft is already on its way or it is too late to undo; AI or that AI feature is off or not configured; a server precondition (rotating the certificate key without ACME). | "ana@example.com already exists (as an account or an alias)" |
| `410` | The protected mail link has expired or been revoked. | "This message has expired" |
| `413` | File too large on upload, or Drive quota exhausted. | "The file exceeds the 25 MB per-message maximum" |
| `416` | Invalid `Range` when downloading from Drive. | — |
| `415` | The body is not JSON (`Content-Type` other than `application/json`). | "Send the body as JSON, with the header Content-Type: application/json" |
| `422` | The JSON parses but does not fit (a missing field or a field of the wrong type), or the AI model refused to answer. | "Invalid data: missing field name" |
| `429` | Rate limit (or forwarding-code attempts), monthly AI quota exhausted, or the organization's sending rate limit (with `Retry-After`). | "Too many requests with this key. Wait a minute." |
| `502` | Cloudflare rejected the request (Cloudflare routes; the message is Cloudflare's) or the AI provider failed. | "Authentication error" |
| `500` | Internal error; the details are in the server log. | "Internal server error" |

The example messages are illustrative; match on the status code, not on the text.

Format errors detected by the HTTP server itself before reaching the handler (malformed JSON → `400`, missing `Content-Type: application/json` → `415`, missing fields or fields of the wrong type → `422`, invalid query parameters → `400`, method not allowed → `405`, body too large → `413`) also respond with `{"error": "…"}`.

### Partial updates

Admin `PUT`/`PATCH` requests are **partial updates**: a field that is not sent keeps its current value (`{}` changes nothing). An explicit `null` has the meaning stated for each route: for example, `default_quota_bytes: null` or `quota_bytes: null` = no limit, `domain: null` = no fixed domain, `catch_all: null` = no catch-all. This applies to `PUT /api/admin/hidden-aliases`, `/api/admin/vault/policy`, `/api/admin/drive/storage`, `/api/admin/drive/quotas/{user_id}`, `/api/admin/security/send-limits`, `/api/admin/security/policy`, `/api/admin/encryption/backups`, `/api/admin/mail-tls/acme`, `/api/admin/domains/{id}/mail-tls`, `/api/admin/sending` (`settings`) and `PATCH /api/admin/domains/{id}`; `/api/admin/ai`, `/api/admin/settings` and `/api/admin/privacy` already worked this way.

## Limits

| Limit | Value |
| --- | --- |
| Requests per key | 120 per minute (fixed window). After that, `429` until the next minute. |
| JSON body | 2 MB, except `POST /api/mail/uploads` (the maximum message size plus base64 overhead) and signatures (`POST`/`PATCH /api/mail/signatures…`, 6 MiB). |
| Recipients per message | Whatever the organization sets: 100 by default (To + Cc + Bcc), up to 1000, with a quota of 1000 per 24 hours by default. See [Sending limits](#sending-limits). |
| Attachments per message | 50; the whole message, at most the maximum message size (25 MiB by default). |
| Scheduled send / snooze | From 1 minute (30 s for snooze) to 366 days. |
| Signatures, templates, labels | 20, 100, 500 per user. |
| Signature images | 1 MiB each (PNG, JPEG, GIF or WebP; stored at most 600 px wide), 10 and 2 MiB in total per signature, 100 per user. Signature HTML: 6 MiB as received, 100,000 bytes once sanitized. |
| Filters, blocked senders, forwarding addresses | 200, 1000, 20 per user. |
| Conversations per action | 500. |
| `GET /api/calendar/events` range | 400 days. |
| Drive | `POST /api/drive/files` and `PUT …/content` have no body limit (only the quota); `POST /api/drive/files/base64`, 10 MB; resumable upload chunks, 64 MiB (8 MiB recommended); an unfinished upload expires after 24 h. |

## Read unread mail

```sh
# 1. How many there are
curl -sS "$RUSTMAIL_URL/api/mail/counts" -H "Authorization: Bearer $RUSTMAIL_TOKEN"
# {"inbox_unread":4,"primary_unread":2,"promotions_unread":1,"notifications_unread":1,"spam_unread":0}

# 2. Unread conversations in Primary
curl -sS "$RUSTMAIL_URL/api/mail/threads?folder=inbox&category=primary&q=is:unread&limit=20" \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" \
  | jq -r '.threads[] | "\(.id)  \(.participants[-1].email)  \(.subject)"'
# thr_01jf3k…  marta@client.example  Question about the invoice

# 3. Read a whole conversation
curl -sS "$RUSTMAIL_URL/api/mail/threads/thr_01jf3k..." -H "Authorization: Bearer $RUSTMAIL_TOKEN" \
  | jq -r '.messages[] | "From: \(.from.email)\n\(.text_body)\n---"'

# 4. Mark it as read (write scope)
curl -sS -X POST "$RUSTMAIL_URL/api/mail/threads/actions" \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json" \
  -d '{"thread_ids":["thr_01jf3k..."],"action":"read"}'
# {"ok":true}
```

Each message includes `spf`, `dkim` and `dmarc` as computed by RustMail, and an already sanitized `html_body`. To display it on a page of your own, do so inside an `<iframe sandbox>`.

## Send an email

```sh
curl -sS -X POST "$RUSTMAIL_URL/api/mail/send" \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json" \
  -d '{
    "to": ["marta@client.example"],
    "cc": ["laura@example.com"],
    "subject": "Annual plan proposal",
    "text": "Hi Marta,\n\nHere is a summary of the proposal we discussed...\n\nAna"
  }'
# {"message_id":"msg_…","thread_id":"thr_…","external":1}
```

- The sender is the key's owner, or an alias that delivers to them if you pass `"from": "sales@example.com"` (list in `GET /api/mail/identities`).
- `external` counts the external recipients that went into the outbound queue. A successful API response means the message is saved in Sent and queued, not that it has been delivered: check the queue if it doesn't arrive (see [Sending mail](sending-mail.md#queue-and-retries)).
- To **reply in the same thread**, pass `"reply_to_message_id": "msg_…"` (a message in your mailbox) and RustMail sets `In-Reply-To` and `References`.
- `html` is optional: if you send it, the message carries both text and HTML.
- `POST /api/mail/send` sends **immediately**, with no undo window. For attachments, Undo and scheduled sending, see the next section.

## Attachments, drafts, undo and scheduling

Attachments are **uploaded first** and then referenced by id. One file, as `multipart/form-data` (or as JSON with `{"filename", "content_type", "data"}` in base64):

```sh
curl -sS -X POST "$RUSTMAIL_URL/api/mail/uploads" -H "Authorization: Bearer $RUSTMAIL_TOKEN" \
  -F "file=@proposal.pdf;type=application/pdf"
# {"uploads":[{"id":"upl_…","filename":"proposal.pdf","content_type":"application/pdf","size":182344,"created_at":…}]}
```

With those ids you can send directly (`POST /api/mail/send` with `"attachments": ["upl_…"]`) or go through a **draft**, which is what the web app does and which allows undo and scheduling:

```sh
# 1. Create the draft (from an alias, with the attachment)
draft=$(curl -sS -X POST "$RUSTMAIL_URL/api/mail/drafts" \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json" \
  -d '{"from":"sales@example.com","to":["marta@client.example"],"subject":"Proposal",
       "text":"Hi Marta,\n\nPlease find the proposal attached.","html":"<p>Hi Marta,</p><p>Please find the proposal attached.</p>",
       "attachments":["upl_…"]}' | jq -r .draft.id)

# 2a. Schedule it for tomorrow at 9:00 (UTC in this example)
curl -sS -X POST "$RUSTMAIL_URL/api/mail/drafts/$draft/send" \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json" \
  -d "{\"send_at\": $(date -u -d 'tomorrow 09:00' +%s)}"
# {"status":"scheduled","draft_id":"drf_…","schedule_kind":"later","send_at":…}

# 2b. …or send it with 10 s to undo (no body: your preference; {"delay_seconds":0}: right away)
curl -sS -X POST "$RUSTMAIL_URL/api/mail/drafts/$draft/send" \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json" -d '{"delay_seconds":10}'

# 3. Undo, or cancel the scheduled send: it goes back to Drafts
curl -sS -X POST "$RUSTMAIL_URL/api/mail/drafts/$draft/cancel" -H "Authorization: Bearer $RUSTMAIL_TOKEN"
```

- `PUT /api/mail/drafts/{id}` **replaces** the whole draft (always send every field). A draft that is on its way (`status: "scheduled"`) cannot be edited or sent again: `409`. Cancel it first.
- Once it goes out, the draft and its uploaded files are deleted. If it cannot be sent at the scheduled time, it goes back to Drafts with `last_error`.
- `GET /api/mail/drafts?status=scheduled` lists scheduled messages by time; `GET /api/mail/drafts/counts` returns `{drafts, scheduled}`.
- To **forward** a received attachment: `POST /api/mail/uploads/from-message` with `{"message_id":"msg_…","index":0}` returns an `upl_…`.
- `GET /api/mail/contacts?q=mar` suggests recipients; `GET /api/mail/identities` lists the valid addresses for `from`.
- Signatures (`/api/mail/signatures`) and templates (`/api/mail/templates`) store sanitized HTML and its text; the API does not add them to a message on its own: insert their `html` or `text` into the body yourself.
- **Signatures with images and HTML.** Upload the image with `POST /api/mail/signature-images` (the raw image or `multipart/form-data` with `file`; the type is determined by the content: SVG, HTML or fake magic numbers → `415`, more than 1 MiB → `413`) and use its `url` (`/api/mail/signature-images/sgi_…`) in the signature's `<img>`. PNG, JPEG and WebP are re-encoded (without EXIF) and scaled down to 600 px wide; GIF is stored as is. When the signature is saved, its HTML is sanitized with a dedicated profile: tables and filtered inline styles (colors, fonts, text, margins, borders, sizes, alignment; no `url()`, `expression()` or escapes), no script, style, link, iframe, form or event handlers; links only http, https, mailto and tel; images only your own, `cid:` or external http(s). A `data:image/…;base64` image pasted into the HTML is converted into a signature image; external images are kept, but the response includes a notice in `warnings` that external images may not display and notify the sender when opened, so it is better to upload them (RustMail never downloads them).
- **When sending** (`POST /api/mail/send`, drafts, Undo and scheduled sends) your own signature images in the HTML are embedded in the message as inline parts of a `multipart/related` with a `Content-ID`, and the `src` becomes `cid:…`: no RustMail or remote URL goes out, and the DKIM signature covers the whole message. In `GET /api/mail/threads/{id}` the `cid:` references come back rewritten to `/api/mail/messages/{id}/inline/{cid}`, and those parts are not listed in `attachments`.
- When a signature is edited or deleted, the images it no longer uses are deleted if no other signature, draft or template uses them; an upload that nothing uses is deleted after an hour. `DELETE /api/mail/signature-images/{id}` returns `409` if a signature uses it.

Sending or discarding a **draft** deletes its uploaded files. Files you attach with `POST /api/mail/send` and files you never use stay on the server until you delete them with `DELETE /api/mail/uploads/{id}`.

## Organize the mailbox

```sh
H=(-H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json")

# Nested label (also creates "Clients" if it doesn't exist), shown only when it has unread mail
curl -sS -X POST "$RUSTMAIL_URL/api/mail/labels" "${H[@]}" \
  -d '{"name":"Clients/Active","color":"#0d9488","visibility":"unread"}'

# Snooze until tomorrow at 8:00 UTC; mute; mark as important; move to a label
curl -sS -X POST "$RUSTMAIL_URL/api/mail/threads/state" "${H[@]}" \
  -d "{\"thread_ids\":[\"thr_…\"],\"action\":\"snooze\",\"until\":$(date -u -d 'tomorrow 08:00' +%s)}"
curl -sS -X POST "$RUSTMAIL_URL/api/mail/threads/state" "${H[@]}" -d '{"thread_ids":["thr_…"],"action":"mute"}'
curl -sS -X POST "$RUSTMAIL_URL/api/mail/threads/state" "${H[@]}" -d '{"thread_ids":["thr_…"],"action":"move_to","label_id":"lbl_…"}'
# {"ok":true,"updated":1}

# Filter: supplier invoices → label and skip the Inbox, including mail already received
curl -sS -X POST "$RUSTMAIL_URL/api/mail/filters/preview" "${H[@]}" \
  -d '{"criteria":{"from":"invoices@supplier.example","has_attachment":true}}'
# {"count":12,"threads":[{"id":"thr_…","subject":"Invoice 2026-114"},…]}
curl -sS -X POST "$RUSTMAIL_URL/api/mail/filters" "${H[@]}" \
  -d '{"criteria":{"from":"invoices@supplier.example","has_attachment":true},
       "actions":{"label_id":"lbl_…","archive":true},"apply_existing":true}'
# {"filter":{"id":"flt_…",…},"applied":12}

# Block a domain and move what is already there to Spam
curl -sS -X POST "$RUSTMAIL_URL/api/mail/blocked" "${H[@]}" -d '{"address":"@spam.example","move_existing":true}'
# {"blocked":{"id":"blk_…","address":"@spam.example","created_at":…},"moved":3}

# Auto-reply from December 21 to 27 (ends_at = 0:00 on the day after the last one)
curl -sS -X PUT "$RUSTMAIL_URL/api/mail/vacation" "${H[@]}" \
  -d "{\"enabled\":true,\"starts_at\":$(date -u -d 2026-12-21 +%s),\"ends_at\":$(date -u -d 2026-12-28 +%s),
       \"subject\":\"Out of office\",\"text\":\"I'm back on the 28th. For urgent matters: sales@example.com\"}"
# {"vacation":{…},"active":false}
```

- **Filters**: criteria `from`, `to`, `subject`, `has_words`, `not_words` (text; `OR` and commas for alternatives, quotes for phrases), `has_attachment`, `size_op` (`larger`/`smaller`) with `size_bytes`. Actions `archive`, `mark_read`, `star`, `label_id`, `forward_to`, `delete`, `never_spam`, `important`. `PATCH /api/mail/filters/{id}` replaces criteria and actions.
- `PUT /api/mail/vacation` **replaces** the whole configuration; `PUT /api/mail/prefs` and `PUT /api/mail/compose/settings` are partial updates.
- **Automatic forwarding** (`/api/mail/forwarding*`) cannot be used with a key: it is configured in the web app. See [Mail](mail.md#forwarding).

## Create a meeting and an event

A room with a waiting room, for a demo:

```sh
curl -sS -X POST "$RUSTMAIL_URL/api/meet/rooms" \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json" \
  -d '{"name":"Demo with Client Inc.","lobby_enabled":true}' \
  | jq -r '"\(env.RUSTMAIL_URL)/meet/\(.room.code)"'
# https://mail.example.com/meet/kmp-wqrt-zhe
```

Or, directly, an event with a video call: with `with_meet: true` RustMail creates the room (with a waiting room) and sends each guest the invitation with the link.

```sh
start=$(date -u -d '2026-12-11 09:00' +%s)     # on macOS: date -u -j -f '%Y-%m-%d %H:%M' '2026-12-11 09:00' +%s
end=$((start + 45*60))

curl -sS -X POST "$RUSTMAIL_URL/api/calendar/events" \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json" \
  -d "{
    \"title\": \"Demo with Marta (Client Inc.)\",
    \"start_at\": $start, \"end_at\": $end,
    \"attendees\": [\"marta@client.example\", \"laura@example.com\"],
    \"with_meet\": true
  }" | jq '{id: .event.id, room: .event.meet_code}'
# {"id":"evt_…","room":"abc-defg-hij"}
```

The meeting link is `https://mail.example.com/meet/<meet_code>`. The same thing in one line with the CLI: `rustmail-cli cal create --title … --start "2026-12-11 10:00" --duration 45m --attendees … --meet`.

## Set up Cloudflare

Administrators only (`admin` key; queries, `read` with an administrator owner). This is the same as **Admin → Domains → Set up with Cloudflare** and `rustmail-cli admin cloudflare`; what each step does and which permissions the token needs is in [Receiving mail](receiving-mail.md#automatic-setup-with-cloudflare).

```sh
H=(-H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json")

# 1. Connect the token (it is verified and never shown again)
jq -n --arg t "$CF_API_TOKEN" '{token: $t}' \
  | curl -sS -X PUT "$RUSTMAIL_URL/api/admin/cloudflare" "${H[@]}" -d @-
# {"connected":true,"token_hint":"…x9Qa","worker_name":"rustmail-email","zones":[{"id":"…","name":"example.com",…}],"error":null}

# 2. Domain status (dom_… from GET /api/admin/domains)
curl -sS "$RUSTMAIL_URL/api/admin/domains/dom_…/cloudflare" "${H[@]}" | jq '{receive: .receive.ready, send: .send.ready}'

# 3. Receiving: Worker, Email Routing, catch-all and "cloudflare" mode
curl -sS -X POST "$RUSTMAIL_URL/api/admin/domains/dom_…/cloudflare/receive" "${H[@]}" \
  -d '{"inbound_url":"https://mail.example.com/api/inbound","replace_mx":false}'
# {"ok":true,"steps":[{"step":"worker","status":"ok","detail":"…"},…]}

# 4. Sending: Email Service onboarding, DNS, and Cloudflare as the sending server
curl -sS -X POST "$RUSTMAIL_URL/api/admin/domains/dom_…/cloudflare/send" "${H[@]}" -d '{"set_relay":true}'
```

| Route | What it does |
| --- | --- |
| `GET /api/admin/cloudflare` | `{connected, method: "oauth" \| "token", oauth: {client_id, from_env, redirect_uri}, token_hint, worker_name, zones, error}`; when not connected, only `connected: false` and `oauth`. |
| `PUT /api/admin/cloudflare` | `{token, worker_name?}`. `400` if the token cannot see any zone; `502` if Cloudflare rejects it. |
| `DELETE /api/admin/cloudflare` | Forgets the token; what is already configured in Cloudflare keeps working. With OAuth it gives the permission back and, if you were sending through it, removes that sending server. |
| `PUT /api/admin/cloudflare/oauth` | `{client_id}`: the ID of your OAuth client (empty = forget it). `400` if it's set with `RUSTMAIL_CLOUDFLARE_CLIENT_ID`. |
| `POST /api/admin/cloudflare/oauth/start` | `{next?}` → `{url}`: the page where permission is given. It must be opened in the same browser that made the request; on return, `next` gets `?cloudflare=connected`, `expired`, `denied`, `no_zones` or `failed`. |
| `GET /api/admin/domains/{id}/cloudflare` | Live status: `receive` (Email Routing, DNS, third-party MX records, catch-all, Worker, mode; for a domain below its zone, `below_zone: true`, `catch_all_to_worker: null` and `address_rules: {total, missing}`) and `send` (subdomain, records, relay, and `other_relay`: another sending server in use). Each check carries its `ok` or its `error`. `zone: null` if the token cannot see the zone. |
| `POST /api/admin/domains/{id}/cloudflare/receive` | `{inbound_url?, replace_mx?}`. If there are MX records from another provider and you don't pass `replace_mx: true`, it responds `409` without touching anything. |
| `POST /api/admin/domains/{id}/cloudflare/send` | `{set_relay?}`. An existing SPF record is extended, never duplicated; if it can't be merged, it warns with `status: "warn"`. |

Both `POST`s always return the `steps` list (`ok`, `skip` = already in place, `warn`, `error`). If a step fails, the response is `200` with `ok: false`, the `error` and the steps already applied: check `ok`, not just the HTTP status. Repeating them is safe. The sending part uses the Cloudflare Email Service API, which is in beta.

## Set up a sending service

Administrators only. The same as **Admin → Domains → Send with another service**: Resend, SendGrid, Mailgun, Postmark or Amazon SES. See [Sending mail](sending-mail.md#automatic-setup-with-a-provider).

```sh
# Services, regions and whether the domain's DNS is at Cloudflare
curl -sS "$RUSTMAIL_URL/api/admin/domains/dom_…/sending-setup" "${H[@]}"

# Set it up. Repeat the same call while it answers "pending": true
jq -n --arg k "$SENDGRID_KEY" '{provider: "sendgrid", key: $k}' \
  | curl -sS -X POST "$RUSTMAIL_URL/api/admin/domains/dom_…/sending-setup" "${H[@]}" -d @- \
  | jq '{ok, pending, error, records}'
```

| Route | What it does |
| --- | --- |
| `GET /api/admin/domains/{id}/sending-setup` | `{domain, nameservers, dns_at_cloudflare, cloudflare_connected, resend_connected, providers: [{id, name, regions, per_domain, connect, active}]}`. |
| `POST /api/admin/domains/{id}/sending-setup` | `{provider, key?, secret?, region?}` (`secret` only for SES) → `{ok, pending, error, steps, records: [{type, name, content, priority, published}], dns_link}`. `pending: true` means the service hasn't verified the DNS yet: nothing has changed in how RustMail sends. The key isn't saved. |
| `POST /api/admin/providers/resend/start` | `{next?}` → `{url}` to connect Resend without a key. On return, `next` gets `?resend=connected`, `expired`, `denied` or `failed`; then call the route above with `{"provider": "resend"}`. |

## AI

The AI features (see [AI](ai.md)) have their routes under `/api/ai` and `/api/admin/ai`. The writing and organizing routes can be used with an API key (`GET` with `read`; the rest, `write`) and spend the key owner's quota; settings and the Assistant are **web only**. Specific errors: `409` if AI or the feature is off or misconfigured, `429` if the monthly quota is exhausted, `502` if the provider fails and `422` if the model refuses to answer.

### Status and settings

| Route | Body → response | Scope |
| --- | --- | --- |
| `GET /api/ai/status` | `{available: true, features: {writing, triage, digest, assistant}, provider, model, own_key, month_tokens, monthly_limit}` or `{available: false, reason, month_tokens, features}` (all `false`). | `read` |
| `GET /api/ai/settings` | `{disabled, own, triage, digest, digest_hour, instructions, allow_user_keys, org_enabled, org_features, providers}`. `own` is the user's own provider (`{kind, base_url, default_base_url, model, fast_model, effective_model, effective_fast_model, has_key, key_hint, problem}`) or `null`. | web only |
| `PUT /api/ai/settings` | Partial update: `{disabled?, own?, triage?, digest?, digest_hour? (0–23), instructions? (≤ 2000)}`. `own: {kind?, base_url?, api_key?, clear_key?, model?, fast_model?}` changes the user's own provider (`403` if the organization doesn't allow it); `own: null` removes it. The key is only replaced if a new one is sent. | web only |
| `POST /api/ai/settings/test` | Tests the saved own provider, or the one in the body (same fields as `own`) without saving it → `{ok, reply?, model?, models, usage?, error?}`. | web only |
| `POST /api/ai/settings/models` | Models of the saved own provider or of the one in the body (same fields as `own`, without saving it) → `{models: [{id, name?}]}` (`name`, if the provider gives a readable name). The saved key is only used if no other is sent and neither the provider nor the URL changes. Anthropic: all pages of `/v1/models`, newest first; OpenAI: chat models only (no embeddings, speech, images or moderation); OpenRouter: with names; Ollama: `/v1/models` if the URL ends in `/v1`, otherwise `/api/tags`; compatible: `/models` as is. `400` without a key or with a URL that is not `http(s)://`, `403` if the organization doesn't allow user keys, `502` if the provider fails (invalid key, unreachable server). | web only |
| `GET /api/ai/organize/settings` | `{auto_label, notify_only_important, followup_days, triage_bulk}`. | `read` |
| `PUT /api/ai/organize/settings` | Partial update of those four fields (`followup_days` from 1 to 30). An unknown field is `400`. | `write` |

### Administration (web only, administrators)

| Route | Body → response |
| --- | --- |
| `GET /api/admin/ai` | `{enabled, provider, features, allow_user_keys, monthly_tokens_per_user, org_instructions, providers, usage}`. `providers` is the catalog (`kind`, `label`, `default_base_url`, `needs_key`, `default_model`, `default_fast_model`); `usage` = `{since, users: [{email, name, input_tokens, output_tokens, requests}], features: [{feature, tokens, requests}]}` for the current month. |
| `PUT /api/admin/ai` | Partial update: `{enabled?, provider?: {kind?, base_url?, api_key?, clear_key?, model?, fast_model?}, features?: {writing?, triage?, digest?, assistant?}, allow_user_keys?, monthly_tokens_per_user? (0 = no limit), org_instructions? (≤ 4000)}`. `enabled: true` with an incomplete provider is `400`. Changing `kind` clears the key and the models. Responds like the `GET`. |
| `POST /api/admin/ai/test` | Tests the saved provider, or the one in the body without saving it → `{ok, reply?, model?, models, usage?, error?}`. |
| `POST /api/admin/ai/models` | `{models: [{id, name?}]}` of the saved provider or of the one in the body, like `POST /api/ai/settings/models`. |

`kind`: `anthropic` (default), `openai`, `openrouter`, `ollama` or `compatible`. The key is never returned: only `has_key` and `key_hint` (`…abcd`).

### Writing

| Route | Body → response |
| --- | --- |
| `POST /api/ai/write/compose` | `{instruction, draft?, to?, cc?, subject?, thread_id?, reply_to_message_id?}` → **SSE**. Without `instruction` but with a conversation, it writes a reply to the last message. Without a subject or conversation, it suggests one (`subject` event). Instruction ≤ 2000 characters. |
| `POST /api/ai/write/rewrite` | `{text, mode, language?, instruction?}` → **SSE**. `mode`: `formal`, `friendly`, `shorter`, `longer`, `proofread`, `bullets`, `translate` (target in `language`) or `custom` (with `instruction`). Text ≤ 20,000 characters. |
| `POST /api/ai/write/threads/{id}/quick-replies` | `{force?}` → `{suggestions: ["…", "…", "…"], message_id, cached}`. Stored per conversation until another message arrives. |
| `GET /api/ai/write/threads/{id}/summary` | The stored summary, without spending tokens: `{summary \| null, fresh, message_id, created_at}`. `fresh: false` if there are new messages since then. |
| `POST /api/ai/write/threads/{id}/summary` | `{force?}` → `{summary: {overview, key_points, decisions, open_questions: [{question, asked_by}]}, fresh, cached, message_id, created_at}`. |
| `POST /api/ai/write/messages/{id}/translate` | `{language?, force?}` → `{language, detected_language, same_language, text, truncated, cached}`. |
| `POST /api/ai/write/messages/{id}/actions` | `{now?: "2026-12-10T15:30", timezone?: "Europe/Madrid", force?}` → `{tasks: [{text, due}], meetings: [{title, start, end, location, attendees}], deadlines: [{text, date}], cached}`. Dates are `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM` in local time, or empty. It does not create anything. |

**SSE** routes (`text/event-stream`) emit `delta` (`{text}`, each chunk), `subject` (`{subject}`), and at the end `done` (`{text, subject, model}`) or `error` (`{error}`). Errors that happen before the first chunk (AI off, quota, provider down) arrive as a normal HTTP response with their status code.

```sh
curl -sSN -X POST "$RUSTMAIL_URL/api/ai/write/rewrite" \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json" \
  -d '{"text":"hey, send me the quote when you can","mode":"formal"}'
# event: delta
# data: {"text":"Dear Marta,"}
# …
# event: done
# data: {"text":"Dear Marta, …","subject":null,"model":"claude-opus-5-5"}

curl -sS -X POST "$RUSTMAIL_URL/api/ai/write/threads/thr_…/summary" \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json" -d '{}' | jq .summary.overview
```

### Organizing

| Route | Body → response | Scope |
| --- | --- | --- |
| `GET /api/ai/organize/threads?ids=thr_a,thr_b` | Triage of up to 100 conversations: `{threads: {"thr_…": {priority, category, summary, needs_reply, deadline}}}`. | `read` |
| `GET /api/ai/organize/priority?days=7&limit=25` | High-priority mail or mail awaiting a reply (`days` 1–60, `limit` 1–100): `{items: [{message_id, thread_id, subject, from: {name, email}, summary, priority, needs_reply, deadline, received_at}]}`. | `read` |
| `GET /api/ai/organize/notify?since=` | Mail worth a notification since `since`: `{now, items: [{thread_id, subject, from, summary, priority}]}`. Without `since`, only `now`, to start counting from. | `read` |
| `POST /api/ai/organize/triage/backfill` | `{limit?}` (1–50, 25 by default) → `{queued}`. Queues triage of untriaged Inbox mail from the last 7 days. | `write` |
| `GET /api/ai/organize/rules` | `{rules: [{id, condition, actions, enabled, created_at}]}`. | `read` |
| `POST /api/ai/organize/rules` | `{condition, actions, enabled?}` → `{rule}`. `actions`: `{label_id?, archive?, mark_read?, star?, important?, notify?}`; any other field is `400`. Up to 50 rules. | `write` |
| `PATCH`/`DELETE /api/ai/organize/rules/{id}` | Change (`{condition?, actions?, enabled?}`) or delete. | `write` |
| `POST /api/ai/organize/rules/preview` | `{condition}` → `{results: [{message_id, thread_id, from, subject, matches}]}` with the 15 most recent Inbox messages. Applies nothing. | `write` |
| `GET /api/ai/organize/digest` | `{digest: {day, status, reason, content, created_at} \| null, hour}`. `status`: `pending`, `sent`, `skipped` or `error`. | `read` |
| `POST /api/ai/organize/digest/now` | `{deliver?}` → `{content, data, delivered}`. Digest of the last 24 h; with `deliver: true` it is also delivered to the Inbox and counts as the day's digest. | `write` |
| `GET /api/ai/organize/followups` | `{followups: [{message_id, thread_id, subject, to, sent_at, days, reason}], days}`. | `read` |
| `POST /api/ai/organize/followups/scan` | Checks sent mail without a reply now → `{checked, found, followups}`. | `write` |
| `POST /api/ai/organize/followups/{message_id}/dismiss` | Dismisses a follow-up. | `write` |
| `POST /api/ai/organize/search` | `{q}` (≤ 500 characters) → `{query, explanation}`: the query with operators, ready for `GET /api/mail/threads?q=`. | `write` |
| `GET /api/ai/organize/cleanup` | `{senders: [{address, name, count, unread, last_at}]}` (the 20 bulk senders with the most mail in the Inbox; no model involved). | `read` |
| `POST /api/ai/organize/cleanup/archive` | `{address}` → `{archived, threads}`: archives everything from that sender in the Inbox. | `write` |

```sh
H=(-H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json")

# Natural-language search → operators → results
q=$(curl -sS -X POST "$RUSTMAIL_URL/api/ai/organize/search" "${H[@]}" \
  -d '{"q":"supplier invoices from last month with an attachment"}' | jq -r .query)
curl -sS -G "$RUSTMAIL_URL/api/mail/threads" --data-urlencode "q=$q" -H "Authorization: Bearer $RUSTMAIL_TOKEN"

# AI rule: label and archive
curl -sS -X POST "$RUSTMAIL_URL/api/ai/organize/rules" "${H[@]}" \
  -d '{"condition":"invoices or receipts from suppliers","actions":{"label_id":"lbl_…","archive":true}}'
```

### Assistant (web only)

| Route | Body → response |
| --- | --- |
| `GET /api/ai/assistant/conversations` | `{conversations: [{id, title, created_at, updated_at, context, pending_actions}]}` (up to 200, most recent first). |
| `POST /api/ai/assistant/conversations` | `{title?, context?: {kind: "thread" \| "event", id}}` → `{conversation}`. |
| `GET /api/ai/assistant/conversations/{id}` | `{conversation, messages: [{id, role, text, tools?}], actions: [{id, tool_use_id, tool, status, preview, result}]}`. |
| `PATCH`/`DELETE /api/ai/assistant/conversations/{id}` | Rename (`{title}`) or delete along with its messages and actions (`409` if it is responding). |
| `POST /api/ai/assistant/conversations/{id}/messages` | `{text (≤ 8000), context? (null removes it), timezone?, utc_offset? (minutes)}` → **SSE**. `409` if it is already responding in that conversation. |
| `POST /api/ai/assistant/actions/{id}` | `{decision: "confirm" \| "cancel" \| "edit"}` → **SSE** with the result and the continuation. `edit` only for `send_email`, `schedule_email` and `send_draft`: it creates a draft and sends nothing. `409` if the action was already resolved. |

Assistant SSE events: `start` (`{conversation_id}`), `text` (`{delta}`), `tool` (`{id, name, label, title}`) and `tool_done` (`{id, name, ok, summary}`) for tools that run on their own, `pending` (`{action: {id, tool_use_id, tool, status, preview}}`) for what awaits confirmation, `action` (`{id, tool_use_id, status, message}`), `draft` (`{draft_id}`), `notice` (`{kind, text}`), `error` (`{message}`) and finally `done` with `status`: `complete`, `paused` (waiting for a decision), `refused`, `round_limit` (12 steps per request) or `error`. `preview` = `{title, fields: [{label, value}], body, notes, danger, can_edit}`.

## Tasks

Each user's lists and tasks (see `/api/tasks*`). The default list (`is_default: true`) is created automatically and cannot be deleted. Task dates are "floating": `due_date` is `YYYY-MM-DD` and `due_time` is `HH:MM`, with no time zone (a task due on the 18th is due on the 18th in any time zone). Subtasks have a single level. Someone else's task or list responds `404`. Ids: `tl_…` (list) and `tsk_…` (task).

| Route | Body → response | Scope |
| --- | --- | --- |
| `GET /api/tasks/lists` | `{lists: [{id, name, position, is_default, count, completed_count, created_at, updated_at}]}`. `count` = pending top-level tasks. | `read` |
| `POST /api/tasks/lists` | `{name}` (≤ 100) → `{list}`. Up to 100 lists. | `write` |
| `PATCH`/`DELETE /api/tasks/lists/{id}` | Rename (`{name}`) → `{list}`, or delete with all its tasks (`400` for the default list). | `write` |
| `POST /api/tasks/lists/{id}/clear-completed` | Deletes completed tasks (and their subtasks) → `{ok, deleted}`. | `write` |
| `GET /api/tasks?list_id=&starred=&completed=&due_from=&due_to=&thread_id=&limit=` | `{tasks: [{id, list_id, parent_id, title, notes, due_date, due_time, starred, completed, completed_at, position, repeat, thread_id, thread_subject, event_id, event_title, event_start_at, created_at, updated_at}]}`. `due_from`/`due_to` are inclusive; `limit` 1–10,000. | `read` |
| `POST /api/tasks` | `{title, notes?, list_id?, parent_id?, due_date?, due_time?, starred?, repeat?: {freq, interval?}, thread_id?, event_id?, after_id?}` → `{task}`. `freq`: `daily`, `weekly`, `monthly`, `yearly`; `interval` 1–999. A time requires a date. | `write` |
| `GET /api/tasks/{id}` | `{task}`. | `read` |
| `PATCH /api/tasks/{id}` | Partial update; for `due_date`, `due_time`, `repeat`, `thread_id` and `event_id`, `null` clears the value. Shortcuts: `completed` and `list_id`. → `{task}`. | `write` |
| `DELETE /api/tasks/{id}` | Deletes the task and its subtasks. | `write` |
| `POST /api/tasks/{id}/move` | `{list_id?, parent_id? (null = top level), after_id? (null = first)}` → `{task}`. | `write` |
| `POST /api/tasks/{id}/complete` | → `{task, next}`. Also completes subtasks; if it repeats, `next` is the next occurrence. | `write` |
| `POST /api/tasks/{id}/uncomplete` | → `{task}`. Also reopens the parent if it was completed. | `write` |

```sh
H=(-H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json")

# Weekly task linked to a conversation
curl -sS -X POST "$RUSTMAIL_URL/api/tasks" "${H[@]}" \
  -d '{"title":"Review Marta'"'"'s orders","due_date":"2026-12-18","due_time":"09:30","repeat":{"freq":"weekly"},"thread_id":"thr_…"}'
# {"task":{"id":"tsk_…","list_id":"tl_…","title":"Review Marta's orders",…}}

# This week's pending tasks, then complete one
curl -sS "$RUSTMAIL_URL/api/tasks?completed=false&due_from=2026-12-14&due_to=2026-12-20" -H "Authorization: Bearer $RUSTMAIL_TOKEN" | jq -r '.tasks[] | "\(.due_date)\t\(.title)"'
curl -sS -X POST "$RUSTMAIL_URL/api/tasks/tsk_…/complete" -H "Authorization: Bearer $RUSTMAIL_TOKEN"
# {"task":{…,"completed":true},"next":{…,"due_date":"2026-12-25"}}
```

## Drive

RustMail Drive stores files, folders, and RustMail's Documents, Spreadsheets and Presentations. Each item has an id `drv_…` and a `kind`: `folder`, `file`, `doc`, `sheet` or `slides`. Its size counts towards the owner's quota (`GET /api/drive/usage`); once it is exceeded, uploads respond `413`. Deleted items spend 30 days in the trash. A link (`/d/{token}`) shares an item with the organization or with anyone, with an optional password, expiry and download permission. For large files, **resumable upload** (`/api/drive/uploads`) sends the file in chunks and picks up again after an interruption.

Permissions: your role on each item (`viewer`, `commenter`, `editor`, `owner`) is combined with the key's scope. What you cannot see responds `404`; what you can see but not change, `403`.

| Route | Body → response | Scope |
| --- | --- | --- |
| `GET /api/drive/items?parent=` | `{folder, path, items}`. Without `parent`, the root of My Drive. | `read` |
| `GET /api/drive/shared`, `/recent`, `/starred`, `/trash` | `{items}`: shared with you, recent (100), starred and trash. | `read` |
| `GET /api/drive/search?q=&type=&owner=&after=&before=&limit=` | `{items}`. `type`: `folder`, `image`, `pdf`, `video`, `audio`, `text`, `doc`, `sheet`, `slides`, `archive`; `owner`: `me`, `others` or an address; `limit` from 1 to 500 (100 by default). | `read` |
| `GET /api/drive/usage` | `{usage: {used, quota, trash, files}}` (`quota: null` = no limit). | `read` |
| `GET /api/drive/people?q=` | `{people: [{kind: "user" \| "group", name, email}]}` for autocomplete when sharing. | `read` |
| `GET /api/drive/items/{id}?text=1` | `{item, path, text?, text_truncated?, link?}`. `text` only for text files up to 256 KB; `link` only if you can edit. | `read` |
| `PATCH /api/drive/items/{id}` | `{name?, parent_id? ("root" = root), starred?, description?}` → `{item}`. | `write` |
| `POST /api/drive/items/{id}/trash`, `…/restore` | Move to trash; restore (owner only) → `{item}`. | `write` |
| `DELETE /api/drive/items/{id}` | Delete forever (owner only). | `write` |
| `POST /api/drive/trash/empty` | Empty the trash → `{ok, deleted}`. | `write` |
| `POST /api/drive/items/{id}/copy` | `{parent_id?, name?}` (optional body: no body, empty or `{}` uses the defaults) → `{item}`. | `write` |
| `POST /api/drive/items/actions` | `{ids (1–500), action, parent_id?}` → `{ok, done, errors: [{id, error}]}`. `action`: `star`, `unstar`, `trash`, `restore`, `delete_forever`, `move`, `copy`. | `write` |
| `POST /api/drive/folders` | `{name, parent_id?}` → `{item}`. | `write` |
| `GET /api/drive/items/{id}/versions`, `…/activity` | `{versions: [{version, size, mime, created_at, created_by_name}]}`; `{activity: [{action, detail, at, user_name, user_email}]}` (the last 50). | `read` |
| `GET /api/drive/items/{id}/content?download=1&version=` | The file. Supports `Range` (`206`, `416`) and `If-None-Match` (`304`). Without `download`, an inline preview for safe types. | `read` |
| `PUT /api/drive/items/{id}/content?expected_version=` | Body = file bytes, `Content-Type` = its type → `{item}` with a new version. `409` if `expected_version` is no longer the current one. | `write` |
| `POST /api/drive/files?parent_id=` | `multipart/form-data` with one or more files → `{items}`. | `write` |
| `POST /api/drive/files/base64` | `{name, data, mime?, parent_id?}` (at most 10 MB) → `{item}`. | `write` |
| `POST /api/drive/uploads` | `{name, size, mime?, parent_id?}` → `{upload: {id, received, …}, chunk_size}`. | `write` |
| `PUT /api/drive/uploads/{id}?offset=N` | Chunk bytes (≤ 64 MiB); `offset` = `received` (otherwise `409`) → `{upload}`. | `write` |
| `GET /api/drive/uploads/{id}`, `DELETE …`, `POST …/complete` | Progress; cancel; finish → `{item}` (`409` if bytes are missing). Expires after 24 h. | `read` / `write` |
| `GET /api/drive/items/{id}/shares` | `{item, owner, shares, link, link_url, can_manage}`. | `read` |
| `POST /api/drive/items/{id}/shares` | `{email, role}` (`viewer`, `commenter`, `editor`; a person or an alias/list) → `{share}`. | `write` |
| `PATCH`/`DELETE /api/drive/items/{id}/shares/{share_id}` | Change the role (`{role}`) or remove access. | `write` |
| `PUT /api/drive/items/{id}/link` | `{audience?: off \| org \| anyone, role?, password? ("" removes it), expires_at? (null removes it), allow_download?}` → `{link, link_url}`. | `write` |
| `POST /api/drive/items/{id}/mail-upload` | Copies it as a Compose attachment → `{upload: {id: "upl_…", …}}` (`413` if it exceeds the per-message maximum). | `write` |
| `POST /api/drive/from-mail` | `{message_id, index, parent_id?}`: saves a received attachment → `{item}`. | `write` |
| `GET /api/drive/public/{token}?item=`, `…/content`, `POST …/unlock` | What the `/d/{token}` page uses: data, content and password (`{password}`, sets a cookie). Errors with `code`: `need_login`, `need_password`, `not_found`, `forbidden`. | public |
| `GET /api/admin/drive/usage`, `PUT /api/admin/drive/quotas/{user_id}` | Usage per user; a custom quota (`{quota_bytes}`, `null` = no limit) or the default one (`{default: true}`; cannot be combined with `quota_bytes`). `{}` changes nothing. | `read` / `admin` |
| `GET`/`PUT /api/admin/drive/storage`, `POST …/storage/test` | Where files are stored (`local` or S3), default quota, versions and deduplication; test the S3 connection. The `PUT` is partial: a missing `default_quota_bytes` keeps the default quota; `null` = no limit. | web only |

```sh
H=(-H "Authorization: Bearer $RUSTMAIL_TOKEN")

# Upload a file to a folder
curl -sS -X POST "$RUSTMAIL_URL/api/drive/files?parent_id=drv_…" "${H[@]}" -F "file=@proposal.pdf"
# {"items":[{"id":"drv_…","kind":"file","name":"proposal.pdf","size":182344,…}]}

# Resumable upload in 8 MiB chunks
up=$(curl -sS -X POST "$RUSTMAIL_URL/api/drive/uploads" "${H[@]}" -H "Content-Type: application/json" \
  -d "{\"name\":\"demo.mp4\",\"size\":$(stat -f%z demo.mp4),\"mime\":\"video/mp4\"}" | jq -r .upload.id)
split -b 8m demo.mp4 chunk_
offset=0
for f in chunk_*; do
  curl -sS -X PUT "$RUSTMAIL_URL/api/drive/uploads/$up?offset=$offset" "${H[@]}" \
    -H "Content-Type: application/octet-stream" --data-binary "@$f" > /dev/null
  offset=$((offset + $(stat -f%z "$f")))
done
curl -sS -X POST "$RUSTMAIL_URL/api/drive/uploads/$up/complete" "${H[@]}" | jq .item.id
# After an interruption: GET /api/drive/uploads/$up → upload.received is the offset to resume from.

# Share with a person and create a read-only link, password-protected and without download
curl -sS -X POST "$RUSTMAIL_URL/api/drive/items/drv_…/shares" "${H[@]}" -H "Content-Type: application/json" \
  -d '{"email":"marta@example.com","role":"editor"}'
curl -sS -X PUT "$RUSTMAIL_URL/api/drive/items/drv_…/link" "${H[@]}" -H "Content-Type: application/json" \
  -d '{"audience":"anyone","role":"viewer","password":"orange-42","allow_download":false}' | jq -r .link_url
# https://mail.example.com/d/9f2c4e7a…
```

## Documents (RustMail editors)

The RustMail editors (Documents, Spreadsheets and Presentations) store each file as a Drive item (`drv_…`) and share a common layer under `/api/office`: create, info, previews, versions, comments and, for Documents only, reading and editing the text as Markdown. Permissions are Drive's on the file: **viewer** to read, **commenter** to comment, **editor** to change content or versions. If you have no access at all, the response is `404` (indistinguishable from "does not exist"); if your role is not enough, `403`. Changes made through the API show up immediately for anyone who has the file open and create a new version in Drive.

| Route | Body → response | Scope |
| --- | --- | --- |
| `POST /api/office/items` | `{kind: "doc" \| "sheet" \| "slides", name?, parent_id?, ydoc?, markdown?, text?, preview?}` → `{item, url}`. `markdown`/`text` (initial content) only apply to `doc`; `ydoc` is an initial Yjs state in base64. Up to 30 MB. | `write` |
| `GET /api/office/items/{id}/info` | `{item, path: [{id, name}], present: [{id, name, email}], url}`. Marks it as viewed. | `read` |
| `GET /api/office/previews?ids=a,b` | `{previews: {"drv_…": "text"}}` (up to 60 ids and 400 characters; items you cannot see are omitted). | `read` |
| `POST /api/office/items/{id}/flush` | Saves pending changes now → `{version, item}`. Editor. | `write` |
| `GET /api/office/items/{id}/versions` | `{versions: [{version, size, mime, created_at, created_by_name, name, current}], current, pending}`. | `read` |
| `POST /api/office/items/{id}/versions/name` | `{version?, name}` → `{ok, version}`. Without `version`, it saves and names the current one; an empty `name` removes the name (≤ 120). Editor. | `write` |
| `POST /api/office/items/{id}/restore` | `{version}` → `{item, version}`. Restores as a new version; anyone who has it open reloads. Editor. | `write` |
| `GET /api/office/items/{id}/comments` | `{comments: [{id, item_id, parent_id, author_id, author_name, author_email, body, anchor, quote, resolved_at, resolved_by_name, created_at, updated_at}]}`. | `read` |
| `POST /api/office/items/{id}/comments` | `{body (≤ 10,000), anchor?, quote?, parent_id?}` → `{comment, notified, mentioned_without_access}`. Commenter. | `write` |
| `PATCH`/`DELETE /api/office/items/{id}/comments/{cid}` | `{body?, resolved?, anchor?}` → `{comment}`. Only the author can change the text; the author or an editor can delete (deleting the root comment deletes the thread). | `write` |
| `GET /api/office/items/{id}/doc?format=markdown\|text` | Documents only: `{item, format, content}`. | `read` |
| `POST /api/office/items/{id}/doc/append` | Documents only: `{markdown}` or `{text}` → `{ok, blocks, version}`. Editor. | `write` |
| `POST /api/office/items/{id}/doc/replace` | Documents only: `{find, replace?, match_case?}` → `{ok, replaced, version}`. Editor. | `write` |
| `GET /api/office/{id}/ws?epoch=` | Collaboration WebSocket (see below). | web only |

With a web session, `@user@domain` mentions in a comment notify the people who have access to the document **by email, sent on behalf of the commenter** (`mention_emails: "sent"`, `notified: [...]`); those without access are returned in `mentioned_without_access`. **With an API key the comment is saved but mentions send no email** (`mention_emails: "skipped"`, `notified: []`), so that an automation or a leaked key cannot send mail on its owner's behalf; `mentioned_without_access` is computed the same way.

```sh
H=(-H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json")

# Create a document from Markdown and append a section
id=$(curl -sS -X POST "$RUSTMAIL_URL/api/office/items" "${H[@]}" \
  -d '{"kind":"doc","name":"Meeting minutes","markdown":"# Minutes\n\n- Attendees: Marta, Luis"}' | jq -r .item.id)
curl -sS -X POST "$RUSTMAIL_URL/api/office/items/$id/doc/append" "${H[@]}" \
  -d '{"markdown":"## Decisions\n\n1. Send the quote on Monday"}'
# {"ok":true,"blocks":2,"version":3}

# Read it as Markdown
curl -sS "$RUSTMAIL_URL/api/office/items/$id/doc?format=markdown" -H "Authorization: Bearer $RUSTMAIL_TOKEN" | jq -r .content
```

### Real time (WebSocket)

`GET /api/office/{id}/ws?epoch=…` opens live editing of a document, spreadsheet or presentation. It is **web only**: with an API key the server responds `403` before opening anything. Viewer access is enough; changes sent by a viewer are discarded and the viewer is notified once.

- **Format**: lib0 binary messages compatible with `y-protocols`: `0` sync (`0` step 1, `1` step 2, `2` update), `1` awareness (cursors and presence), `2` permission denied, `3` query awareness and `100` control (a JSON string). Up to 16 MB per message.
- **On connect**, the server sends the `hello` control (`{t, epoch, version, role, user: {id, name, email}}`), its sync step 1 and the other users' awareness.
- **Server controls**: `saved {at}` (your change is in the journal), `version {version}` (a version was saved), `reset {epoch, version}` (a version was restored: discard your copy and reload), `comments` (comments changed), `meta` (name, star… changed), `role {role}` (your permission changed), `pong`.
- **Client controls**: `preview {text}` (thumbnail text, editors), `meta` and `ping`.
- **`epoch`**: pass the epoch of your local copy. If it doesn't match (a version was restored while you were away), the server sends `reset` and closes.
- Access is rechecked every 20 s: if your permission is removed, you receive a permission-denied message and the connection is closed.

## Spreadsheets

Spreadsheet workbooks (`kind: "sheet"`). Ranges use A1 notation with an optional sheet (`A1:C10`, `'Q4 data'!B2:D5`, `A:C`). A cell starting with `=` is a formula in English syntax (`=SUM(B2:B9)`); `null` or `""` clear the cell. Up to 50,000 cells per read or write. The AI routes do not write to the workbook: they return the proposal and spend the AI quota (errors `409`, `422`, `429`, `502` as in [AI](#ai)).

| Route | Body → response | Scope |
| --- | --- | --- |
| `POST /api/sheets/items` | `{title, sheets?: [{name, rows}], rows?, parent_id?, header? (true)}` → `{item, url, sheets: [{id, name, rows, cols}]}`. `rows` is a shortcut for a single sheet; up to 50 sheets. | `write` |
| `GET /api/sheets/items/{id}` | `{item, url, sheets}`. | `read` |
| `GET /api/sheets/items/{id}/range?range=&max_cells=` | `{sheet, range, values, formulas?, truncated, item: {id, name, version}, url, sheets}`. Without `range`, the used area of the first sheet; `max_cells` 1–50,000 (5000). `formulas` only if there are any. | `read` |
| `PUT /api/sheets/items/{id}/range` | `{range, values: [[…]]}` → `{ok, updated: {sheet, range, cells}, url}`. Writes from the range's top-left corner. Editor. | `write` |
| `POST /api/sheets/items/{id}/append` | `{sheet?, values}` → `{ok, appended: {sheet, range, rows}, url}`. After the last row with data. Editor. | `write` |
| `POST /api/sheets/ai/formula` | `{request, table?, cell?, sheet?}` → `{formula, explanation}`. | `write` |
| `POST /api/sheets/ai/analyze` | `{table, request?, sheet?}` → `{summary}`. | `write` |
| `POST /api/sheets/ai/fill` | `{table, column, rows: [3, 4…] (≤ 200), instructions?}` → `{values: [{row, value}]}`. `502` if it proposes nothing. | `write` |

```sh
# Create a workbook with data and append a row
id=$(curl -sS -X POST "$RUSTMAIL_URL/api/sheets/items" "${H[@]}" \
  -d '{"title":"December sales","sheets":[{"name":"December","rows":[["Product","Amount"],["Pencil",1.5],["Total","=SUM(B2:B2)"]]}]}' | jq -r .item.id)
curl -sS -X POST "$RUSTMAIL_URL/api/sheets/items/$id/append" "${H[@]}" -d '{"values":[["Eraser",0.8]]}'
# {"ok":true,"appended":{"sheet":"December","range":"December!A4:B4","rows":1},"url":"/sheets/drv_…"}

curl -sS -G "$RUSTMAIL_URL/api/sheets/items/$id/range" --data-urlencode "range=A1:B10" \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" | jq .values
```

## Presentations

Presentations (`kind: "slides"`): create from an outline, read the outline, add slides, use Drive images and AI helpers. Layouts (`layout`): `title`, `title-body`, `two-columns`, `section`, `title-only`, `blank`, `image-caption`.

| Route | Body → response | Scope |
| --- | --- | --- |
| `POST /api/slides/items` | `{title, subtitle?, slides?: [{title?, bullets?, notes?, layout?, subtitle?}], parent_id?, size?: "16:9" \| "4:3"}` → `{item, url, slides}` (number of slides, including the title slide). Up to 100 slides. | `write` |
| `GET /api/slides/items/{id}/outline?notes=0` | `{item, url, outline: {size, theme, slides: [{index, id, layout, section, skipped, title, text, notes}]}, text}`. `notes=0` removes the notes from the text. | `read` |
| `POST /api/slides/items/{id}/slides` | One outline entry plus `position?` (1 = first; at the end by default) → `{ok, index, slide_id, version, url}`. Editor. | `write` |
| `POST /api/slides/{deck}/assets` | `{item_id}` (a Drive image you can see) → `{src: "asset:drv_…", item}`. Editor of the presentation. | `write` |
| `GET /api/slides/{deck}/assets/{item}` | The image (binary, with `ETag`; `304` with `If-None-Match`), for anyone who can see the presentation. | `read` |
| `POST /api/slides/ai/outline` | `{topic?, document_id?, text?, slides? (3–20, 8), audience?}` → `{outline: {title, subtitle, slides: [{title, bullets, notes, layout}]}}`. With `document_id` it uses a document, presentation or text file from Drive. Creates nothing. | `write` |
| `POST /api/slides/ai/improve` | `{blocks: [{role?, text}] (1–20), instruction?, deck_title?}` → `{blocks: ["…"]}` (same blocks, same order). | `write` |
| `POST /api/slides/ai/notes` | `{slide_text, deck_title?, context?}` → `{notes}`. | `write` |

```sh
# AI outline → presentation
outline=$(curl -sS -X POST "$RUSTMAIL_URL/api/slides/ai/outline" "${H[@]}" \
  -d '{"topic":"2027 sales plan","slides":6,"audience":"Leadership team"}' | jq .outline)
curl -sS -X POST "$RUSTMAIL_URL/api/slides/items" "${H[@]}" -d "$outline" | jq -r .url
# /slides/drv_…
```

## Vault and PGP

The **Vault** stores your mail encrypted with your own OpenPGP key. The key is generated and unlocked **in the browser**: the server only receives the public key and already-encrypted material (the private key encrypted with a random key K, and K wrapped with your password and with the recovery phrase). It never sees the private key, K or the phrase. With the Vault enabled, new mail is stored encrypted; existing mail is **migrated** in batches (the browser downloads it, encrypts it and uploads it). With the same key you can send end-to-end encrypted mail (PGP/MIME) to anyone who has a key, and publish yours in your domain's **Web Key Directory** (WKD).

The routes that create, read or change the key (including the WKD and Autocrypt publishing options), and those that enable or disable the Vault, are **web only**: the server rejects them with an API key (`403`) before reaching the handler. The routes for migrating, sending and managing contact keys do accept API keys, although in practice they need the unlocked private key, so the web app is what uses them.

| Route | Body → response | Scope |
| --- | --- | --- |
| `GET /api/vault/status` | `{policy: {allow_vault, allow_pgp}, key: {fingerprint, public_key, created_at, expires_at, has_recovery, password_stale, publish_wkd, attach_key} \| null, vault: {enabled, since}, counts: {plain, vault}, wkd: {hash, domain}}`. | `read` |
| `PUT /api/vault/key` | `{public_key, secret_blob, password_wrap, recovery_wrap?, current_password}` → `{fingerprint, expires_at}`. The public key must include your address. Switching to a different fingerprint while mail is already encrypted is `409`. | web only |
| `DELETE /api/vault/key` | `{current_password}`. `409` if the Vault is enabled or encrypted mail remains. | web only |
| `GET /api/vault/key/secret` | `{secret_blob, password_wrap, recovery_wrap, password_stale}` (opaque), to unlock in the browser. | web only |
| `PUT /api/vault/key/public` | `{public_key, secret_blob}` → `{fingerprint, expires_at}`: renew the expiry (same fingerprint). | web only |
| `PUT /api/vault/key/recovery` | `{recovery_wrap}`: new recovery phrase. | web only |
| `PUT /api/vault/key/password-wrap` | `{password_wrap, current_password}`: after recovering with the phrase (e.g. if an administrator reset your password). | web only |
| `PATCH /api/vault/key/options` | `{publish_wkd?, attach_key?}`: publish to WKD and attach the key (Autocrypt) when sending. | web only |
| `POST /api/vault/enable`, `POST /api/vault/disable` | Enable (requires a key and a saved phrase; deletes what AI inferred from the mail) or disable the Vault. | web only |
| `GET /api/vault/migration?direction=to\|from&limit=20` | `{messages: [{id, size, thread_id, folder}], remaining}`: next batch to encrypt (`to`) or decrypt (`from`), 1–100. | `read` |
| `GET /api/vault/messages/{id}/raw` | The stored MIME: `application/pgp-encrypted` (encrypted) or `message/rfc822` (plaintext); header `X-RustMail-Vault: 1\|0`. | `read` |
| `POST /api/vault/messages/{id}/encrypt` | `{data, meta}` (base64 of the OpenPGP message and of the encrypted envelope) → `{ok, already?}`. Deletes the plaintext, the index entry and inferred data. Requires the Vault to be enabled. | `write` |
| `POST /api/vault/messages/{id}/decrypt` | `{raw}` (base64 of the plaintext MIME) → `{ok, already?}`. Requires the Vault to be disabled. | `write` |
| `POST /api/vault/migration/finish` | Once no plaintext mail is left, asks the database to reclaim the space of the old message rows in the background (`409` if some remains). | `write` |
| `POST /api/vault/send` | `{raw, bcc?, sent_copy, sent_meta, reply_to_message_id?}` (base64; already-encrypted PGP/MIME, without a `Bcc` header, with a `Message-ID`; a Sent copy encrypted with your key) → `{message_id, thread_id, external}`. | `write` |
| `GET /api/vault/contacts` | `{contacts: [{email, fingerprint, public_key, source, verified, expires_at, updated_at}]}`. `source`: `manual`, `wkd` or `autocrypt`. | `read` |
| `PUT /api/vault/contacts` | `{email, public_key, verified?}` → `{email, fingerprint, expires_at}`. The key must include the address. | `write` |
| `PATCH`/`DELETE /api/vault/contacts/{email}` | Verify (`{verified, fingerprint?}`: the checked fingerprint must match) or forget a key. | `write` |
| `POST /api/vault/lookup` | `{emails (≤ 100), wkd?}` → `{keys: {"<address>": {fingerprint, public_key, source, verified, expires_at}}}`: contacts, users in the organization (`org`) and, with `wkd: true`, the WKD of external domains. | `write` |
| `GET /api/admin/vault` | `{policy, users: [{id, email, name, disabled, has_key, fingerprint, expires_at, vault_enabled, vault_since, password_stale, has_recovery, publish_wkd}], dns: [{domain, records, check_url}]}`. | `read` (administrator) |
| `PUT /api/admin/vault/policy` | `{allow_vault?, allow_pgp?}` → `{policy}`. Partial update: a missing field keeps its value. | `admin` |

Specific errors: `403` if the organization does not allow the Vault or OpenPGP, `404` if you don't have an encryption key yet, `400` if the password is wrong or the content is not valid OpenPGP. The bodies of `encrypt`, `decrypt` and `send` accept up to twice the maximum message size in base64.

```sh
# Status of your key and the Vault
curl -sS "$RUSTMAIL_URL/api/vault/status" -H "Authorization: Bearer $RUSTMAIL_TOKEN" | jq '{key: .key.fingerprint, vault: .vault, counts: .counts}'

# Which of these recipients have a key? (also looks up WKD outside the organization)
curl -sS -X POST "$RUSTMAIL_URL/api/vault/lookup" \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json" \
  -d '{"emails":["marta@client.example","luis@example.com"],"wkd":true}' | jq '.keys | keys'
```

### Web Key Directory (WKD)

RustMail publishes the keys of users who enable `publish_wkd` (if they have not expired and the organization allows OpenPGP) so that any OpenPGP client can find them from the address. These are **public** routes, outside `/api`, with `Access-Control-Allow-Origin: *` and a one-hour cache. `<hash>` is the z-base-32 of the SHA-1 of the lowercased local part (returned by `GET /api/vault/status` in `wkd.hash`); `?l=` (local part) is optional and, if present, must match the hash.

| Route | Response |
| --- | --- |
| `GET /.well-known/openpgpkey/hu/{hash}?l=` | Direct method (the domain comes from `Host`; `X-Forwarded-Host` only counts if it comes from a trusted proxy, `RUSTMAIL_TRUSTED_PROXIES`): the binary key (`application/octet-stream`) or `404` in plain text. |
| `GET /.well-known/openpgpkey/policy` | Policy file for the `Host` domain (`404` if it is not a domain on this server). |
| `GET /.well-known/openpgpkey/{domain}/hu/{hash}?l=` | Advanced method, served at `https://openpgpkey.<domain>/…`. Requires the `openpgpkey.<domain>` CNAME listed by `GET /api/admin/vault`. |
| `GET /.well-known/openpgpkey/{domain}/policy` | Policy for the advanced method. |

```sh
# Check that ana@example.com's key is published (advanced method)
curl -sS -o ana.pgp -w '%{http_code}\n' \
  "https://openpgpkey.example.com/.well-known/openpgpkey/example.com/hu/$(curl -sS "$RUSTMAIL_URL/api/vault/status" -H "Authorization: Bearer $RUSTMAIL_TOKEN" | jq -r .wkd.hash)?l=ana"
gpg --show-keys ana.pgp
```

## Account security

Two-step verification (authenticator app, passkeys and recovery codes), open sessions and the organization's policy live under `/api/auth/mfa/*`, `/api/auth/passkey/*`, `/api/account/security*`, `/api/account/sessions*` and `/api/admin/security*`. All of it is **web only**: with an API key the response is `403`. This way, a leaked key cannot remove its owner's second factor, register a passkey of its own, sign them out of their sessions or relax the organization's policy. See [Security](security.md).

If the organization requires two-step verification and a user's grace period has run out, their session can only use `/api/auth/*`, `/api/account/security*` and `/api/account/sessions*`; everything else responds `403` with a message asking them to turn it on in **Account settings → Security**. API keys are not affected.

### Signing in with a second step

With verification enabled (and from a browser that is not trusted), `POST /api/auth/login` does not open the session: it responds `200` with `{"mfa_required": true, "methods": ["totp", "passkey", "recovery"], "expires_in": 300}` and sets the `opl` cookie (HttpOnly, path `/api/auth`) that identifies the pending sign-in. When the session opens, the response is `{"user": {…}, "security": {"mfa_enabled", "enrolment": {"required", "deadline", "blocked"}}}` with `Set-Cookie: sid=…`.

| Route | Body → response | Scope |
| --- | --- | --- |
| `POST /api/auth/mfa/totp` | `{code, remember?}` → `{user, security}` and `sid` cookie. `remember: true` = "Don't ask again on this device" for 30 days (`otd` cookie). | public (`opl` cookie) |
| `POST /api/auth/mfa/recovery` | `{code, remember?}` → `{user, security, recovery_remaining}`. Uses up the code. | public (`opl` cookie) |
| `POST /api/auth/mfa/passkey/start` | → `{options}` for `navigator.credentials.get()`. | public (`opl` cookie) |
| `POST /api/auth/mfa/passkey/finish` | `{credential, remember?}` → `{user, security}`. | public (`opl` cookie) |
| `POST /api/auth/passkey/start` | Sign in with a passkey only: → `{token, options}` (the browser discovers the passkey). | public |
| `POST /api/auth/passkey/finish` | `{token, credential}` → `{user, security}`. No second step: the passkey already is one. | public |

The pending sign-in expires after 5 minutes or 5 attempts (`401`, asking you to enter your password again); a wrong code is `401`, and 10 failures per account or 50 per IP within 15 minutes return `429`. `credential` and `options` are the browser's WebAuthn objects serialized as JSON (binary values in base64url). Passkeys require the server's public URL to have a domain name; otherwise `400`.

```sh
# Password and second step with the authenticator app, keeping the cookies
curl -sS -c cookies.txt -b cookies.txt -X POST "$RUSTMAIL_URL/api/auth/login" \
  -H "Content-Type: application/json" -d '{"email":"ana@example.com","password":"…"}'
# {"mfa_required":true,"methods":["totp","recovery"],"expires_in":300}
curl -sS -c cookies.txt -b cookies.txt -X POST "$RUSTMAIL_URL/api/auth/mfa/totp" \
  -H "Content-Type: application/json" -d '{"code":"492871"}'
# {"user":{"id":"usr_…","email":"ana@example.com",…},"security":{"mfa_enabled":true,"enrolment":{…}}}
```

For scripts, an API key is better: it skips both the password and the second step.

### Account settings → Security

| Route | Body → response | Scope |
| --- | --- | --- |
| `GET /api/account/security` | `{mfa_enabled, totp: {enabled, enabled_at}, recovery: {remaining, generated_at}, passkeys: [{id, name, created_at, last_used_at}], trusted_devices, enrolment, passkeys_supported, events}`. `events`: the last 15 `{kind, ip, user_agent, created_at, by_admin}`. | web only |
| `POST /api/account/security/totp/start` | → `{secret, uri, qr_svg}` (secret pending for 15 minutes). `409` if already enabled. | web only |
| `POST /api/account/security/totp/confirm` | `{code}` → `{ok, recovery_codes}`. The 10 codes are only returned if this is the first factor (otherwise `null`). Wrong code: `400`. | web only |
| `POST /api/account/security/totp/disable` | `{password}` → `{ok}`. If no other factor is left, verification is turned off and the user is notified by email. | web only |
| `POST /api/account/security/recovery-codes` | `{password}` → `{recovery_codes}`: 10 new ones (`xxxxx-xxxxx`), which invalidate the previous ones and are only shown this once. | web only |
| `POST /api/account/security/passkeys/register/start` | → `{token, options}` for `navigator.credentials.create()`. Up to 20 passkeys. | web only |
| `POST /api/account/security/passkeys/register/finish` | `{token, name (1–60), credential}` → `{passkey, recovery_codes}`. `409` if the passkey was already registered. | web only |
| `PATCH`/`DELETE /api/account/security/passkeys/{id}` | Rename (`{name}`) or remove (`pk_…`). | web only |
| `DELETE /api/account/security/trusted-devices` | → `{ok, revoked}`: all browsers ask for the second step again. | web only |
| `GET /api/account/sessions` | `{sessions: [{id, current, created_at, last_seen_at, ip, browser, os, method}]}`. `method`: `password`, `password+trusted`, `totp`, `recovery`, `password+passkey` or `passkey`. | web only |
| `DELETE /api/account/sessions/{id}` | Signs out one session (`id` of 16 hexadecimal characters). To sign out all except the current one, `POST /api/account/sessions/revoke-others`. | web only |

### Administration (web only, administrators)

| Route | Body → response |
| --- | --- |
| `GET /api/admin/security` | `{policy: {require_mfa, grace_days, enabled_at}, users: [{id, mfa_enabled, totp, passkeys, recovery_remaining}]}`. |
| `PUT /api/admin/security/policy` | `{require_mfa?, grace_days? (0–90)}` → `{policy}`. Partial update: a missing field keeps its value. |
| `POST /api/admin/security/users/{id}/reset` | Removes all of a user's factors (e.g. they lost their phone) and notifies them by email. `404` if they don't exist or are deactivated. |

```sh
# With an API key, none of this works:
curl -sS "$RUSTMAIL_URL/api/account/security" -H "Authorization: Bearer $RUSTMAIL_TOKEN"
# 403 {"error":"…"}
```

## Sending limits

The organization limits recipients per message (To + Cc + Bcc), the minimum time between two sends by the same user, and recipients per user in 24 hours (sliding window). They apply to everything that leaves an account: web app, API, MCP, CLI, calendar invitations and scheduled sends. More recipients than the per-message maximum is `400` (the message has to change). The minimum interval and the daily quota are rate limits: `429 Too Many Requests` with a `Retry-After` header (seconds until you can send again) and a message saying when sending will be possible again (for example, that the organization's daily limit of 1000 recipients in 24 hours has been reached, with 998 used, and sending resumes in 3 h 5 min). If a single message has more recipients than the whole daily quota, the `429` comes without `Retry-After` (waiting won't help). The same happens in `POST /api/mail/send` and in `POST /api/mail/drafts/{id}/send` with delay 0; a delayed or scheduled send that hits the limit when it goes out returns to Drafts with `last_error`.

| Route | Body → response | Scope |
| --- | --- | --- |
| `GET /api/mail/send-limits` | `{limits: {max_recipients, min_interval_secs, daily_recipients}, used_24h}`. | `read` |
| `GET /api/admin/security/send-limits` | `{limits, defaults, caps}`. Defaults: 100 per message, no interval and 1000 per day; caps 1000, 3600 s and 100,000. It is the only route in `/api/admin/security` that accepts an API key (read only; the limits are not secret and each user sees their own in `/api/mail/send-limits`). | `read` (administrators) |
| `PUT /api/admin/security/send-limits` | `{max_recipients? (1–1000), min_interval_secs? (0–3600; 0 = no limit), daily_recipients? (0–100,000; 0 = no limit)}` → `{limits}`. Partial update: a missing field keeps its value; the daily quota cannot be lower than the recipients per message (`400`). Web only, like the rest of the security policy: a leaked key must not be able to relax the anti-abuse defenses. | web only (administrators) |

```sh
# How much do I have left today before launching a bulk send?
curl -sS "$RUSTMAIL_URL/api/mail/send-limits" -H "Authorization: Bearer $RUSTMAIL_TOKEN" \
  | jq '.limits.daily_recipients - .used_24h'
```

## Privacy

RustMail strips trackers from mail, cleans links and loads remote images through its own proxy, so the sender cannot see your IP or when you open the message. The proxy URLs (`/api/mail/proxy?u=…&sig=…`) are generated by RustMail inside each message's HTML and are signed for your mailbox: they cannot be forged and do not work for another user.

| Route | Body → response | Scope |
| --- | --- | --- |
| `GET /api/mail/messages/{id}/body?images=show` | `{html_body, privacy: {trackers, tracker_domains, remote_images, images_blocked, links_cleaned, mode, sender_allowed, can_show}}`. `images=show` loads images in `ask` mode. `html_body` and `privacy` are `null` if the message is text only. | `read` |
| `GET /api/mail/proxy?u=&sig=` | The image (only http/https to public IPs, up to 10 MB, no SVG). `400` if `u` or `sig` is missing, `403` with an invalid signature, `413` too large, `415` not an image, `502` could not be downloaded. | `read` |
| `GET /api/mail/privacy` | `{remote_images, confirm_links, allowed_senders}`. `remote_images`: `proxy` (default), `ask` or `never`. | `read` |
| `PUT /api/mail/privacy` | Partial update `{remote_images?, confirm_links?}` → same as the `GET`. | `write` |
| `POST /api/mail/privacy/senders` | `{address}`: their images always load → preferences. | `write` |
| `DELETE /api/mail/privacy/senders/{address}` | Remove a trusted sender (`404` if not present) → preferences. | `write` |
| `GET /api/admin/privacy` | `{ip_retention_days, allowed_days, security_contact, security_contact_default, hsts, proxy_private_allowed}`. | `read` (administrators) |
| `PUT /api/admin/privacy` | `{ip_retention_days? (0, 7, 30 or 90), security_contact? ("" = the default)}`. A new retention period applies immediately. | `admin` |
| `POST /api/admin/privacy/cleanup` | Deletes IPs older than the retention period now → `{cleaned: {messages, sessions, security_events, jobs}}`. | `admin` |
| `GET /.well-known/security.txt` | Plain text (RFC 9116) with `Contact`, `Expires`, `Preferred-Languages` and `Canonical`. | public |

```sh
H=(-H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json")

# Block remote images until "Show images" is clicked, except for a trusted sender
curl -sS -X PUT "$RUSTMAIL_URL/api/mail/privacy" "${H[@]}" -d '{"remote_images":"ask"}'
curl -sS -X POST "$RUSTMAIL_URL/api/mail/privacy/senders" "${H[@]}" -d '{"address":"newsletter@shop.example"}'
# {"remote_images":"ask","confirm_links":false,"allowed_senders":["newsletter@shop.example"]}

# How many trackers a message contained
curl -sS "$RUSTMAIL_URL/api/mail/messages/msg_…/body" -H "Authorization: Bearer $RUSTMAIL_TOKEN" | jq .privacy
```

## Protected mail and aliases

**Protected mail.** A draft can have an expiry (all copies inside RustMail are emptied when it expires) and a password-protected copy for external recipients, who receive a notice with a `/p/{token}` link. Encryption happens in the browser (PBKDF2-HMAC-SHA256 with at least 600,000 iterations, HKDF and AES-256-GCM): the server never sees the password or the content. The three `/api/protected/{token}*` routes are the ones that public page uses: they take no session or key, respond with `Cache-Control: no-store` and limit attempts (5 consecutive failures lock the link for 15 minutes, 20 lock it permanently, and an IP cannot fail more than 30 times per hour). See [Protected mail](mail.md#password-protected-mail).

**Random aliases** (Hide my email): addresses like `cloud.park.42@example.com` that deliver to your mailbox, with a note, counters and the option to disable them (`reject` responds "does not exist"; `drop` accepts and discards). You can reply and write from them. In `{id}` routes, either the id (`hal_…`) or the address works.

| Route | Body → response | Scope |
| --- | --- | --- |
| `GET /api/mail/drafts/{id}/security` | `{expires_in, protected, hint, link_expires_in, external}`. `external` = recipients who would receive the notice. | `read` |
| `PUT /api/mail/drafts/{id}/security` | `{expires_in? (300 s – 366 days), protection?: {salt, iterations, iv, verifier, hint?, expires_in? (1 h – 28 days; 7 days by default), ciphertext}}` → same as the `GET`. Replaces what was there; with neither of the two, removes it. `400` if the draft is already on its way. | `write` |
| `GET /api/mail/threads/{id}/security` | `{messages: {"msg_…": {alias?, expires_at?, expired?, protected?: {id, status, expires_at, hint, created_at, recipients: [{address, opened_at, open_count, failures, locked}], replies}, protected_reply?}}}`. | `read` |
| `POST /api/mail/protected/{id}/revoke` | Deletes the encrypted copy and the replies → `{ok, status: "revoked"}`. | `write` |
| `GET /api/mail/protected/{id}/replies` | `{salt, iterations, replies: [{id, from, iv, ciphertext, created_at}]}` to decrypt them with the password. | `read` |
| `GET /api/protected/{token}` | `{status, locked_until, sender: {name, email}, recipient, hint, expires_at, salt, iterations}`. `status`: `active`, `locked`, `expired` or `revoked`. | public |
| `POST /api/protected/{token}/unlock` | `{auth}` (access key, base64 of 32 bytes) → `{iv, ciphertext, expires_at, sender, recipient, owner, replies}`. `403 {error, remaining}` wrong password, `410 {error, status}` expired or revoked, `429 {error, locked_until}` locked. | public |
| `POST /api/protected/{token}/reply` | `{auth, iv, ciphertext}` (≤ 1 MB, 20 per link) → `{id, created_at}`. | public |
| `GET /api/mail/hidden-aliases` | `{aliases: [{id, address, note, enabled, on_disabled, received, blocked, last_used_at, created_at}], settings: {enabled, max_per_user, domain}}`. | `read` |
| `POST /api/mail/hidden-aliases` | `{note?}` (optional body) → `{alias}`. `403` if the organization doesn't allow it or you have reached the maximum; `400`/`422` if the body is invalid. | `write` |
| `PATCH`/`DELETE /api/mail/hidden-aliases/{id}` | `{note?, enabled?, on_disabled?: "reject" \| "drop"}` → `{alias}`, or delete. | `write` |
| `GET /api/mail/hidden-aliases/for-message/{id}` | `{alias: {id, address, note, enabled, deleted} \| null}`: the alias a message arrived through. | `read` |
| `GET /api/admin/hidden-aliases` | `{settings: {enabled, max_per_user, domain}, domains, total}`. | `read` (administrators) |
| `PUT /api/admin/hidden-aliases` | `{enabled?, max_per_user? (0–1000), domain?}`: partial update (whatever is missing is kept); `domain: null` goes back to each user's own domain. | `admin` |

```sh
H=(-H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json")

# An alias for a shop and, later, disable it, discarding whatever arrives
curl -sS -X POST "$RUSTMAIL_URL/api/mail/hidden-aliases" "${H[@]}" -d '{"note":"furniture shop"}' | jq -r .alias.address
# cloud.park.42@example.com
curl -sS -X PATCH "$RUSTMAIL_URL/api/mail/hidden-aliases/cloud.park.42@example.com" "${H[@]}" \
  -d '{"enabled":false,"on_disabled":"drop"}'

# Did Marta open the protected message? Then revoke it
curl -sS "$RUSTMAIL_URL/api/mail/threads/thr_…/security" -H "Authorization: Bearer $RUSTMAIL_TOKEN" \
  | jq '.messages[] | .protected? | select(.) | {id, status, recipients}'
curl -sS -X POST "$RUSTMAIL_URL/api/mail/protected/pm_…/revoke" -H "Authorization: Bearer $RUSTMAIL_TOKEN"
# {"ok":true,"status":"revoked"}
```

## Direct sending

With direct sending, RustMail delivers outgoing mail from your own server (port 25, with its own DKIM keys) instead of handing it to an external sending server. Everything is under `/api/admin/sending` and is **for administrators only**: queries (`GET`) accept a `read` key whose owner is an administrator; changes, an `admin` key. See [Sending mail](sending-mail.md#direct-delivery-from-your-server).

| Route | Body → response | Scope |
| --- | --- | --- |
| `GET /api/admin/sending` | `{role, mode, settings, pause, counts: {pending, deferred, sent_24h, bounced_7d}, hostname, warmup, submission}`. `mode`: `relay` (external sending server) or `direct`. | `read` |
| `PUT /api/admin/sending` | `{mode?, settings?}` → the same status. `settings` is partial: only the fields sent change. Switching to `direct` creates any missing DKIM keys and starts the warm-up. `settings`: `ehlo_name`, `ip_family`, `bind_ipv4`, `bind_ipv6`, `public_ip`, `per_destination`, `concurrency`, per-sender and per-domain limits (`sender_hour`, `sender_day`, `domain_hour`, `domain_day`), `warmup`, `spike_10min`, `max_age_hours`, `delay_notice_hours`. | `admin` |
| `POST /api/admin/sending/pause`, `POST /api/admin/sending/resume` | `{reason?}` → pauses or resumes direct delivery (new mail waits in the queue). | `admin` |
| `GET /api/admin/sending/readiness?probe=0&domain=` | "Can this server send mail?": outbound port 25, IP, A, PTR, blocklists, SPF, DKIM and DMARC per domain, with the exact DNS records → `{ip, hostname, ready, checked_at, checks, records}`. Takes a few seconds; `probe=0` skips the port 25 test. | `read` |
| `POST /api/admin/sending/test` | `{to}` → `{id}`: queues a test email from your address. | `admin` |
| `GET /api/admin/sending/queue?filter=pending\|deferred\|bounced\|sent` | Direct delivery queue. | `read` |
| `POST /api/admin/sending/queue/{id}/retry`, `DELETE /api/admin/sending/queue/{id}` | Retry now or remove from the queue. | `admin` |
| `GET`/`POST /api/admin/sending/dkim`, `PATCH`/`DELETE /api/admin/sending/dkim/{id}` | DKIM keys (`{domain}` to generate; `{active}` to activate). Each key includes `dns_host` and `dns_value` for publishing it. | `read` / `admin` |
| `GET`/`POST /api/admin/sending/credentials`, `PATCH`/`DELETE /api/admin/sending/credentials/{id}` | SMTP credentials for the dedicated sending server: `{username, password?, allowed_domains?, note?}`; without `password` one is generated and returned **only** when created. `{disabled}` to disable it. | `read` / `admin` |

```sh
# Is the server ready to send directly? Only the DNS records that are missing
curl -sS "$RUSTMAIL_URL/api/admin/sending/readiness?domain=example.com" -H "Authorization: Bearer $RUSTMAIL_TOKEN" \
  | jq '.records[] | select(.status != "ok")'

# Switch to direct sending and send a test
curl -sS -X PUT "$RUSTMAIL_URL/api/admin/sending" -H "Authorization: Bearer $RUSTMAIL_TOKEN" \
  -H "Content-Type: application/json" -d '{"mode":"direct"}' | jq '{mode, warmup}'
curl -sS -X POST "$RUSTMAIL_URL/api/admin/sending/test" -H "Authorization: Bearer $RUSTMAIL_TOKEN" \
  -H "Content-Type: application/json" -d '{"to":"tests@example.org"}'
```

## TLS encryption for incoming mail

When RustMail receives mail with its own SMTP server, these routes manage the MX certificate (from files with `RUSTMAIL_TLS_CERT`/`RUSTMAIL_TLS_KEY`, or automatically with ACME/Let's Encrypt), STARTTLS, DANE (TLSA records), per-domain MTA-STS and TLS-RPT reports. They are admin routes: `GET`s require `read` (with an administrator owner) and the rest `admin`. See [Receiving mail](receiving-mail.md).

| Route | Body → response | Scope |
| --- | --- | --- |
| `GET /api/admin/mail-tls` | `{hostname, starttls, implicit_tls_addr, smtp_addr, files, cert, acme: {settings, directory, available, name_problem, status, rotation_pending, renew_before_days}, dane: {name, current, next}, cloudflare_connected, inbound_mode}`. `cert` = `{source: "files" \| "acme", subject, names, issuer, not_before, not_after, days_left, covers_hostname, self_signed, staging, trusted_problem}` or `null`. | `read` |
| `PUT /api/admin/mail-tls/acme` | `{enabled?, email?, staging?, challenge?: "auto" \| "http-01" \| "dns-01"}` → the full status. Partial update (`email: ""` removes the contact). `400` if enabling it is requested while using a file-based certificate, or the email is invalid. | `admin` |
| `POST /api/admin/mail-tls/acme/renew` | Requests the certificate now → the status. `400` if ACME is off; `409` if a request is already in progress. | `admin` |
| `POST /api/admin/mail-tls/acme/rotate-key` | The next issuance uses the next key (`dane.next`) and is requested now → the status. Publish the next TLSA record first. `409` (precondition) if the automatic (ACME) certificate is not enabled and in use. | `admin` |
| `GET /api/admin/mail-tls/reports` | TLS-RPT reports from the last 30 days: `{since, orgs: [{org, reports, success, failure, last_end, failure_types: [["type", n]]}], recent: [{id, domain, org, policy_type, start, end, success, failure, failures}]}`. | `read` |
| `GET /api/admin/domains/{id}/mail-tls` | `{domain, mode, max_age, served, policy_url, records: [{kind, host, value}], tlsa, enforce_problem, tlsrpt_address, cloudflare_connected, inbound_mode}`. | `read` |
| `PUT /api/admin/domains/{id}/mail-tls` | `{mode?: "off" \| "testing" \| "enforce", max_age?}` (seconds, from 1 hour to 1 year) → like the `GET`. Partial update: without `mode` it is kept; without `max_age` it is kept if the mode doesn't change and, if it does, the new mode's default is used (1 day for testing, 1 week for enforce). `409` if `enforce` is requested and the MX does not have a publicly trusted certificate. | `admin` |
| `POST /api/admin/domains/{id}/mail-tls/cloudflare` | Publishes to Cloudflare the `mta-sts.` CNAME, the `_mta-sts.` and `_smtp._tls.` TXT records and, if the MX zone has DNSSEC, the TLSA records → `{ok, error?, steps: [{step, status, detail}]}`. As in [Set up Cloudflare](#set-up-cloudflare), check `ok`: a failed step responds `200` with `ok: false`. | `admin` |
| `GET /.well-known/mta-sts.txt` | MTA-STS policy in plain text (RFC 8461, CRLF line endings). The domain comes from the `Host` header: it is requested as `https://mta-sts.<domain>/.well-known/mta-sts.txt`. `X-Forwarded-Host` only counts if the connection comes from a trusted proxy (`RUSTMAIL_TRUSTED_PROXIES`); the name must be `mta-sts.<registered mail domain>`. `404` if it is not, or if the domain has no policy. | public |
| `GET /.well-known/acme-challenge/{token}` | Response to the CA's HTTP-01 challenge during issuance (plain text). | public |

When MTA-STS is turned off (`mode: "off"`) RustMail keeps serving `mode: none` for `max_age`, as the RFC requires; `served.retire_until` says until when to keep the records.

```sh
# Automatic certificate with Let's Encrypt and issuance status
curl -sS -X PUT "$RUSTMAIL_URL/api/admin/mail-tls/acme" \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json" \
  -d '{"enabled":true,"email":"admin@example.com","challenge":"auto"}' | jq '.acme.status, .cert.days_left'

# MTA-STS in testing mode for a domain, published to Cloudflare
curl -sS -X PUT "$RUSTMAIL_URL/api/admin/domains/dom_…/mail-tls" \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json" -d '{"mode":"testing"}' | jq .records
curl -sS -X POST "$RUSTMAIL_URL/api/admin/domains/dom_…/mail-tls/cloudflare" -H "Authorization: Bearer $RUSTMAIL_TOKEN"

# The policy as senders see it
curl -sS https://mta-sts.example.com/.well-known/mta-sts.txt
# version: STSv1
# mode: testing
# mx: mx.example.com
# max_age: 86400
```

## Encryption at rest

Status and operations of encryption at rest (**Admin → Encryption**). **Administrator web session only**: with an API key they respond `403`. They never return any key, only its source and fingerprint. See [Security](security.md).

| Route | Body → response | Scope |
| --- | --- | --- |
| `GET /api/admin/encryption` | `{enabled: false}` if it is not active; otherwise `{enabled: true, master_key: {source: "env" \| "file" \| "generated" \| "kms", description, fingerprint, generated_path}, algorithm, blob_format, data_key: {id, created_at}, retired_data_keys, created_at, last_kek_rotation, last_dek_rotation, blobs: {state, reason, phase, total, processed, encrypted, rewrapped, current, missing, errors, last_error, started_at, finished_at, percent}, secrets: {plaintext}, backups: {schedule, last, s3_configured, items: [{key, size, created_at}]}}`. | web only |
| `POST /api/admin/encryption/rotate-data-key` | New data key; secrets are re-encrypted immediately and blobs are re-wrapped in the background → `{ok: true, secrets}`. | web only |
| `POST /api/admin/encryption/blobs/resume` | Walks the blobs again (after fixing a storage error) → `{ok: true}`. | web only |
| `PUT /api/admin/encryption/backups` | `{enabled?, interval_hours? (1–168), retention? (1–365), include_blobs?}` → `{schedule}`. Partial update: a missing field keeps its value. Enabling them requires S3/R2 storage. | web only |
| `POST /api/admin/encryption/backups/run` | Requests an encrypted backup now → `{ok: true}`; the result appears later in `backups.last` (`{at, ok, detail?: {key, size, blobs}, error?}`). | web only |

All of them respond `400` if encryption at rest is not active on the server. Scheduled backups use the same encrypted `.obk` format as `rustmail backup create` (a PostgreSQL dump plus, if `include_blobs`, the blobs). Rotating the **master key** or restoring a backup is not done through the API: these are [CLI](cli.md#encryption-at-rest-and-backups-on-the-server) commands run on the server itself (`rustmail-cli keys rotate --new-key-file …`, `rustmail-cli backup restore --in FILE.obk …`); `rustmail-cli keys status` and `rustmail-cli keys rotate --data` are equivalent to the status and to data key rotation. Encryption at rest covers original messages, attachments, Drive files and secrets; message text and metadata are stored in PostgreSQL in plain form so they can be searched, so encrypt the database disk and restrict network access to it (see [Security](security.md)).

```sh
# From the browser console or a script with the session cookie (not with an API key)
curl -sS "$RUSTMAIL_URL/api/admin/encryption" -b "sid=$RUSTMAIL_SID" | jq '.blobs.percent, .backups.last'
curl -sS -X PUT "$RUSTMAIL_URL/api/admin/encryption/backups" -b "sid=$RUSTMAIL_SID" \
  -H "Content-Type: application/json" -H "Origin: $RUSTMAIL_URL" \
  -d '{"enabled":true,"interval_hours":24,"retention":14}'
```

## Security

- Treat a key like a password: keep it in a secrets manager or in your CI's protected variables, never in a repository. If it leaks, revoke it in **Account settings → API keys**.
- Give each script its own key with the minimum scope and an expiry, so you can revoke it without affecting the rest.
- Always use `https://`. Over `http://` the key travels in the clear.
- Don't send key-authenticated requests from a browser to a RustMail on another origin: CSRF protection rejects (`403`) requests that modify data when the `Origin` header doesn't match the server.

More in [Security](security.md).
