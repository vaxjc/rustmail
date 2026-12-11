# API contract (v1)

Product brand: **RustMail** (Mail · Calendar · Meet). Configurable; third-party brands, logos and product names are never used.

- HTTP server: `RUSTMAIL_HTTP_ADDR` (default `127.0.0.1:8080`). All JSON under `/api`.
- Session: `sid` cookie (HttpOnly, SameSite=Lax). Private routes answer `401 {"error":"..."}` without a session.
- Errors: `{"error": "human-readable message"}` with a 4xx/5xx status.
- Dates: Unix seconds (integers).
- The SPA is served from `web/dist` at `/` with a fallback to `index.html`.
- Development: Vite on `:5173` proxying `/api` (WebSockets included) to `127.0.0.1:8080`.

## Auth
| Method | Path | Body | Response |
| --- | --- | --- | --- |
| POST | `/api/auth/login` | `{email, password}` | `{user}` + cookie |
| POST | `/api/auth/logout` | — | `{ok:true}` |
| GET | `/api/auth/me` | — | `{user}` or 401 |

`user = {id, email, name}`. Users are created from the CLI: `rustmail add-user <email> <name> <password>`.

## Mail
`folder`: `inbox | starred | snoozed | important | sent | archive | spam | trash | all`. `category` (inbox only): `primary | promotions | notifications`. `sort` (inbox only, without `q`): `important_first | unread_first | starred_first`. `view=messages`: one row per message.

Compose (drafts, attachments, signatures, templates, "Undo", scheduled), nested labels, conversation state (snooze, mute, important), preferences, filters, blocking, forwarding and auto-reply: see `docs/openapi.json` (the *Compose*, *Labels and state* and *Mail settings* tags) and [API](api-http.md).

| Method | Path | Details |
| --- | --- | --- |
| GET | `/api/mail/threads?folder=&category=&label=&q=&cursor=&limit=&sort=&view=` | `{threads: Thread[], next_cursor: number\|null}` |
| GET | `/api/mail/threads/:id` | `{thread:{id,subject,labels:string[],important,muted,snoozed_until}, messages: Message[]}` |
| POST | `/api/mail/threads/actions` | `{thread_ids:string[], action, label_id?}` → `{ok:true}` |
| PATCH | `/api/mail/messages/:id` | `{is_read?, is_starred?}` → `{ok:true}` |
| GET | `/api/mail/messages/:id/attachments/:index` | attachment download |
| POST | `/api/mail/send` | `{to:string[], cc?:string[], bcc?:string[], subject, text, html?, reply_to_message_id?, from?, attachments?:string[]}` → `{message_id, thread_id, external}` |
| GET | `/api/mail/counts` | `{inbox_unread, primary_unread, promotions_unread, notifications_unread, spam_unread}` |
| GET | `/api/mail/labels` | `{labels: Label[]}` |
| POST | `/api/mail/labels` | `{name, color?, visibility?}` → `{label}` |
| PATCH | `/api/mail/labels/:id` | `{name?, color?, visibility?}` → `{label}` |
| DELETE | `/api/mail/labels/:id` | `{ok:true}` (its sublabels too) |

`action`: `read | unread | star | unstar | archive | inbox | trash | spam | not_spam | delete_forever | add_label | remove_label`.

```ts
type Person = { name: string | null; email: string };
type Thread = {
  id: string; subject: string | null; snippet: string | null;
  participants: Person[];          // distinct senders, most recent last
  message_count: number; unread: boolean; starred: boolean; has_attachments: boolean;
  last_message_at: number; labels: string[]; category: "primary" | "promotions" | "notifications";
  important: boolean; muted: boolean; snoozed_until: number | null;
  message_id: string | null;       // only with view=messages
};
type Message = {
  id: string; thread_id: string; from: Person; to: string[]; cc: string[];
  subject: string | null; sent_at: number | null; received_at: number;
  snippet: string | null; text_body: string | null;
  html_body: string | null;        // already sanitized by the server; render in <iframe sandbox srcdoc>
  is_read: boolean; is_starred: boolean; folder: string;
  spf: string | null; dkim: string | null; dmarc: string | null;
  attachments: { index: number; filename: string | null; content_type: string; size: number }[];
};
type Label = { id: string; name: string; color: string | null;   // name "Parent/Child" if nested
               visibility: "show" | "hide" | "unread"; unread: number; total: number };
```

Search `q` with operators: `from:` `to:` `subject:` `is:unread` `is:read` `is:starred` `has:attachment` `in:<folder>` `label:<name>` `after:YYYY-MM-DD` `before:YYYY-MM-DD` `"phrase"` `-exclude`, plus free text.

## Calendar
| Method | Path | Details |
| --- | --- | --- |
| GET | `/api/calendar/events?from=&to=` | `{events: Event[]}` (own events and those I'm invited to) |
| POST | `/api/calendar/events` | `{title, description?, location?, start_at, end_at, all_day?, color?, attendees?:string[], with_meet?:boolean}` → `{event}` |
| PATCH | `/api/calendar/events/:id` | partial fields → `{event}` |
| DELETE | `/api/calendar/events/:id` | `{ok:true}` |

```ts
type Event = {
  id: string; title: string; description: string | null; location: string | null;
  start_at: number; end_at: number; all_day: boolean; color: string | null;
  meet_code: string | null;        // link: /meet/<code>
  attendees: { email: string; status: "needs_action" | "accepted" | "declined" | "tentative" }[];
  owner: Person; is_owner: boolean;
};
```
Creating an event with guests sends them an invitation by email (with the meeting link, if any).

## Meet
Signed-in members are **hosts** (sales staff); whoever joins without a session is a **guest** and waits in the waiting room if `lobby_enabled`.

| Method | Path | Details |
| --- | --- | --- |
| GET | `/api/meet/rooms` | `{rooms: Room[]}` (all of the organization's rooms, so people can be moved) |
| POST | `/api/meet/rooms` | `{name, lobby_enabled?}` → `{room}` |
| GET | `/api/meet/rooms/:code` | public: `{room}` or 404 |
| DELETE | `/api/meet/rooms/:code` | owner only |
| GET | `/api/meet/ice` | `{ice_servers: RTCIceServer[]}` |

```ts
type Room = { code: string; name: string; owner: Person; lobby_enabled: boolean; live_count: number; waiting_count: number };
```
`code` has the format `abc-defg-hij`.

### WebSocket `/api/meet/ws/:code?name=<name>&transfer=<token>`
JSON messages `{type, ...}`. WebRTC mesh topology: **whoever just joined sends the offer to each existing participant**.

Server → client
- `welcome {self_id, role:"host"|"guest", state:"waiting"|"joined", room}`
- `participants {participants: {id,name,role,mic,cam,screen}[]}`: to those inside, on every change
- `lobby {waiting: {id,name,since}[]}`: hosts only, on every change
- `admitted {}`: to the guest; then `participants` arrives and WebRTC starts
- `denied {reason}`
- `moved {code, token}`: the client reconnects to `/api/meet/ws/<code>?transfer=<token>` and joins directly
- `peer_left {id}`
- `signal {from, data}`: `data = {sdp: RTCSessionDescriptionInit} | {candidate: RTCIceCandidateInit}`
- `chat {from, name, text, at}`
- `kicked {}`, `error {message}`

Client → server
- `signal {to, data}`, `chat {text}`, `media {mic, cam, screen}`
- Hosts only: `admit {id}`, `admit_all {}`, `deny {id}`, `move {id, code}` (waiting or joined participant → another room), `kick {id}`

## General real time
WebSocket `/api/ws` (with a session): the server sends `{type:"mail_changed"}` and `{type:"calendar_changed"}`; the client fetches the data again.

### Breakout rooms within a call

Every admitted person is in the main room or in a breakout room. Audio, video (signaling) and chat are only
shared within the same space. Guests never see who's in other breakout rooms.

Client → server (hosts only):
- `create_breakout {name, take?}`: creates a breakout room; with `take: <id>` the host takes that person to the new room.
- `rename_breakout {id, name}`, `close_breakout {id}` (those inside go back to the main room), `close_all_breakouts {}`.
- `assign {id, breakout: string|null, with_me?: boolean}`: moves a person (null = main room); with `with_me` the host goes too.
- `go {breakout: string|null}`: the host switches space alone.
- `announce {text}`: announcement to all breakout rooms.

Server → client:
- `space {breakout, name}`: your current space. When it changes, the client closes its connections and, with the next
  `participants`, sends offers to those in the new space (same as when joining).
- `participants`: now only includes people in your own space (each entry carries `breakout`).
- `breakouts {breakouts: [{id, name}], roster: Participant[]}`: hosts only, the full map.
- `announce {from, name, text, at}`.
