# RustMail — setup, account and admin API

Complements `docs/API.md`. Same rules: JSON, `sid` session cookie, errors `{error: string}` with 4xx/5xx,
mutations only from the same origin. Dates in Unix seconds.

`GET /api/auth/me` now returns `{user: {id, email, name, is_admin: boolean}}`.

## First-run setup (wizard)

| Method | Path | Body → response |
|---|---|---|
| GET | `/api/setup` | `{needed: boolean, hostname: string}`. `needed` is true only if no user exists. Public. |
| POST | `/api/setup` | `{domain, name, email, password}` → `{user}` and signs in (cookie). Creates the domain and the first user as administrator. `409` if already installed. `email` must belong to `domain`. Password ≥ 8. |

## My account (any signed-in user)

| Method | Path | Body → response |
|---|---|---|
| PATCH | `/api/account` | `{name}` → `{user}` |
| POST | `/api/account/password` | `{current_password, new_password}` → `{ok: true}`. Signs out the other sessions. `400` if the current one doesn't match. |
| POST | `/api/account/sessions/revoke-others` | → `{ok: true, revoked: number}` |

## Administration (only `is_admin`; otherwise `403`)

### Overview
`GET /api/admin/overview` →
```ts
{
  version: string; hostname: string; base_url: string; smtp_addr: string;
  counts: { users: number; domains: number; aliases: number; messages: number };
  queue: { pending: number; dead: number };
  relay_configured: boolean;
  inbound_mode: "smtp" | "cloudflare";
}
```

### New version notice
`GET /api/admin/updates`, `PUT /api/admin/updates` `{enabled}` and `POST /api/admin/updates/check` →
```ts
{
  current: string; enabled: boolean; available: boolean;
  locked: boolean;          // turned off with RUSTMAIL_UPDATE_CHECK
  checked_at: number | null;
  latest: { version: string; url: string; published_at: string | null } | null;
  can_install: boolean;     // RustMail can update itself on this system
  auto: boolean;            // new versions are installed without asking
  run: {                               // last update asked for from the web app
    from: string; to: string; stage: "backup" | "downloading" | "restarting" | "done" | "failed";
    started_at: number; updated_at: number;
    reason: "backup" | "interrupted" | "download" | "start" | null;
    detail: string | null; backup: string | null;
  } | null;
  error: string | null;     // last check
}
```

Web session only (no API keys): `POST /api/admin/updates/install` backs up the database, installs the
latest version and restarts; `PUT /api/admin/updates/auto` `{enabled}` turns automatic updates on or off. Both return the same.

### Domains
```ts
type Domain = { id: string; name: string; created_at: number; users: number; aliases: number; catch_all: string | null /* user email */ };
type DnsRecord = {
  purpose: "receive" | "spf" | "dmarc" | "dkim" | "host";
  kind: "MX" | "TXT" | "CNAME" | "A";
  host: string;            // full name, e.g. "_dmarc.example.com"
  value: string;           // what has to be published
  priority?: number;       // MX only
  status: "ok" | "missing" | "mismatch" | "manual";  // "manual": can't be checked (e.g. the provider's DKIM)
  found: string[];         // what's published right now
  note?: string;           // short human-readable explanation
};
```
| Method | Path | Body → response |
|---|---|---|
| GET | `/api/admin/domains` | `{domains: Domain[]}` |
| POST | `/api/admin/domains` | `{name}` → `{domain}` (`409` if it exists; `400` if it isn't a valid domain) |
| PATCH | `/api/admin/domains/:id` | `{catch_all: string \| null}` → `{domain}` (email of an existing user, or null) |
| DELETE | `/api/admin/domains/:id` | `{ok}`; `409` if it still has users or aliases |
| GET | `/api/admin/domains/:id/dns` | `{records: DnsRecord[], mode: "smtp" \| "cloudflare"}` — checks DNS live |

### Users
```ts
type AdminUser = { id: string; email: string; name: string; is_admin: boolean; disabled: boolean;
                   created_at: number; last_login_at: number | null; message_count: number };
```
| Method | Path | Body → response |
|---|---|---|
| GET | `/api/admin/users` | `{users: AdminUser[]}` |
| POST | `/api/admin/users` | `{email, name, password, is_admin?}` → `{user: AdminUser}`. The domain must exist (`400` otherwise). `409` if the address already exists (user or alias). |
| PATCH | `/api/admin/users/:id` | `{name?, is_admin?, disabled?, password?}` → `{user}`. You can't remove your own admin role or disable yourself. Disabling closes their sessions; the mailbox keeps receiving mail. |
| DELETE | `/api/admin/users/:id` | `{ok}`. Deletes the user, mailbox and all their mail. You can't delete yourself. |

### Aliases and lists
An alias receives mail and delivers it to one or more users (e.g. `sales@` → the whole team).
| Method | Path | Body → response |
|---|---|---|
| GET | `/api/admin/aliases` | `{aliases: {id, address, targets: string[], created_at}[]}` |
| POST | `/api/admin/aliases` | `{address, targets: string[]}` → `{alias}`. Targets = user emails. |
| PATCH | `/api/admin/aliases/:id` | `{targets: string[]}` → `{alias}` |
| DELETE | `/api/admin/aliases/:id` | `{ok}` |

### Sending and receiving
```ts
type Relay = { host: string; port: number; username: string; security: "tls" | "starttls" | "none"; has_password: boolean };
type Settings = {
  relay: Relay | null;                 // null = no sending server (internal mail only)
  relay_source: "settings" | "env" | "none";
  inbound_mode: "smtp" | "cloudflare"; // how mail from the Internet arrives
  inbound_secret: string;              // for the Cloudflare Worker
  inbound_url: string;                 // base_url + "/api/inbound"
  hostname: string; base_url: string; smtp_addr: string; max_message_mb: number;
  ice_servers: object[];               // STUN/TURN for meetings
};
```
| Method | Path | Body → response |
|---|---|---|
| GET | `/api/admin/settings` | `Settings` |
| PUT | `/api/admin/settings` | `{relay?: {host, port, username, password?, security} \| null, inbound_mode?, ice_servers?}` → `Settings`. Empty or omitted `password` = keep the current one. |
| POST | `/api/admin/settings/relay-test` | `{to}` → `{ok: true}` or `400 {error}` with the SMTP server's reason |
| POST | `/api/admin/settings/inbound-secret` | → `{inbound_secret}` (generates a new one) |

Typical providers (the interface offers templates; they only fill in host/port/security):
- Amazon SES: `email-smtp.<region>.amazonaws.com`, 465 tls (SES SMTP username/password, not IAM keys).
- Resend: `smtp.resend.com`, 465 tls, username `resend`, password = API key.
- Postmark: `smtp.postmarkapp.com`, 587 starttls. Mailgun: `smtp.mailgun.org`, 587 starttls.
- Brevo: `smtp-relay.brevo.com`, 587 starttls. SendGrid: `smtp.sendgrid.net`, 465 tls, username `apikey`.

### Cloudflare (automatic setup)
| Method | Path | Body → response |
|---|---|---|
| GET | `/api/admin/cloudflare` | `{connected: false, oauth}` or `{connected: true, method: "oauth" \| "token", oauth: {client_id, from_env, redirect_uri}, token_hint, worker_name, zones: Zone[], error: string \| null}` (the token is never returned) |
| PUT | `/api/admin/cloudflare` | `{token, worker_name?}` → same as GET. `400` if the token can't see any zone; `502 {error}` if Cloudflare rejects it |
| DELETE | `/api/admin/cloudflare` | `{connected: false, oauth}` (forgets the token; with OAuth, gives the permission back) |
| PUT | `/api/admin/cloudflare/oauth` | `{client_id}` → same as GET (empty = forget) |
| POST | `/api/admin/cloudflare/oauth/start` | `{next?}` → `{url}`; the browser returns to `next?cloudflare=connected\|expired\|denied\|no_zones\|failed` |
| GET | `/api/admin/domains/:id/cloudflare` | `{domain, zone, worker_name, inbound_url, receive: {ready, routing, dns, conflicting_mx, below_zone, catch_all_to_worker (null when `below_zone`), address_rules, worker_deployed, inbound_mode}, send: {ready, subdomain, records, relay_is_cloudflare, other_relay}}`; each check is `{ok, value}` or `{ok: false, error}`; `zone: null` if the token can't see it |
| POST | `/api/admin/domains/:id/cloudflare/receive` | `{inbound_url?, replace_mx?}` → `{ok, error?, steps: {step, status: "ok"\|"skip"\|"warn"\|"error", detail}[]}`. `409` if there's an MX from another provider and `replace_mx` isn't set |
| POST | `/api/admin/domains/:id/cloudflare/send` | `{set_relay?}` → `{ok, error?, steps}` |
| GET | `/api/admin/domains/:id/sending-setup` | `{domain, nameservers, dns_at_cloudflare, cloudflare_connected, resend_connected, providers: {id, name, regions, per_domain, connect, active}[]}` |
| POST | `/api/admin/domains/:id/sending-setup` | `{provider, key?, secret?, region?}` → `{ok, pending, error, steps, records, dns_link}` |
| POST | `/api/admin/providers/resend/start` | `{next?}` → `{url}`; the browser returns to `next?resend=connected\|expired\|denied\|failed` |

A step that fails midway answers `200` with `ok: false` and the steps already applied. Details in [Receiving mail](receiving-mail.md#automatic-setup-with-cloudflare) and `docs/openapi.json` (*Cloudflare* tag).

### Job queue
| Method | Path | Body → response |
|---|---|---|
| GET | `/api/admin/queue` | `{pending, dead, jobs: {id, kind, status, attempts, last_error, run_at, created_at, updated_at}[]}` (the 100 most recent unfinished ones; failed first) |
| POST | `/api/admin/queue/:id/retry` | `{ok}` — puts a dead job back in the queue |

## Inbound over HTTP (Cloudflare Email Routing)

`POST /api/inbound` — no cookie. Headers:
- `Authorization: Bearer <inbound_secret>`
- `X-Envelope-From: sender@domain` (may be empty for bounces)
- `X-Envelope-To: a@yourdomain, b@yourdomain`
- `X-Remote-IP: 203.0.113.5` (optional; IP of the sending server, for SPF)

Body: the raw RFC 5322 message (`Content-Type: message/rfc822`). Responses: `202 {ok}`, `401`,
`404 {error}` if no recipient exists, `413` if it exceeds the maximum size.
