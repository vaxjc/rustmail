---
title: Security
description: RustMail's security model (sessions, cookies, CSRF, passwords, API keys, inbound secret, incoming mail, meetings, encryption at rest) and recommendations for production.
section: operar
order: 1
---

# Security

This page describes how RustMail protects accounts, sessions, API keys, mail intake and meetings; what it does with mail that comes from outside; what limits it has today; and how to harden a production installation. The deployment checklist is also in [`docs/DEPLOY.md`](DEPLOY.md).

## Accounts and passwords

| Measure | Details |
| --- | --- |
| Password hashing | **Argon2id** with the default parameters of the `argon2` library. The password itself is never stored. |
| Length | At least 8 characters (at most 1024 bytes). No other complexity rules: use long passphrases. |
| Two-step sign-in | The `/login` page asks for the email first and then the password. The first step doesn't contact the server (it only checks the format), so it doesn't reveal which accounts exist; the browser remembers the last address used. After signing in, only internal paths are accepted as redirects (`?next=`). |
| Indistinguishable responses | If the email doesn't exist, RustMail computes a hash anyway so the response time doesn't reveal which accounts exist. A disabled account answers the same as a wrong password. |
| Attempt limit | 10 failed attempts per account and 50 per IP in the last 15 minutes (sliding window); after that, `429` until the oldest failures age out. Each failure is a row in PostgreSQL (`auth_failures`), so a restart doesn't reset them and every server process shares them. **Admin → Sign-in → Paused sign-ins** lists the IPs and accounts with recent failures, when they resume, and unblocks them by hand. |
| Password recovery | Optional, by email to an address outside the account (see [Password recovery by email](#password-recovery-by-email)). Without it, an administrator resets the password. |
| Single sign-on | Optional, with the organization's OpenID Connect provider (see [Single sign-on](#single-sign-on-openid-connect)). |
| First administrator | While there are no users, `/setup` is open to anyone. Complete it right after the first start. Once the administrator exists, it answers `409`. |

## Sessions and cookies

| Measure | Details |
| --- | --- |
| Token | 32 random bytes. The database only stores its **SHA-256**: a copy of the database can't be used to impersonate sessions. |
| `sid` cookie | `HttpOnly`, `SameSite=Lax`, `Path=/`, and `Secure` when `RUSTMAIL_BASE_URL` starts with `https://`. |
| Lifetime | 30 days. |
| Sign-out | Signing out deletes the token. Changing the password signs out the other sessions; an administrator who resets someone else's password, or disables them, signs out all of theirs. Each user can sign out their other sessions in **Account settings**. |

## CSRF and headers

- Any request to `/api` that changes data (everything except `GET`, `HEAD` and `OPTIONS`) is rejected with `403` if it carries an `Origin` header whose host matches neither `Host` nor a trusted name (`RUSTMAIL_TRUSTED_HOSTS`), if `Origin` is `null`, or if it has no `Origin` but the browser declares `Sec-Fetch-Site: cross-site` or `same-site`. Requests with `Authorization: Bearer` (API keys) carry no cookies and aren't affected. Together with `SameSite=Lax` and JSON bodies, this stops another website from acting with your session. `tests/route_audit.rs` walks every API route and checks that none changes data via `GET` and that all others reject a cross-site request.
- That's why the proxy in front must **keep the `Host` header** (Caddy and `cloudflared` do). A `Host` that is neither the one in `RUSTMAIL_BASE_URL` nor listed in `RUSTMAIL_TRUSTED_HOSTS` gets `400` (except `/.well-known/`, `/healthz`, `/readyz` and `/metrics`): a foreign name pointed at your IP doesn't serve the web app, and the links RustMail generates always come from `RUSTMAIL_BASE_URL`.
- `X-Forwarded-For` is only trusted if the connection comes from a trusted proxy (`RUSTMAIL_TRUSTED_PROXIES`, by default only the machine itself), and it is read from the right: a client can't invent an IP to get around the sign-in attempt limit.
- Responses without an administrator session don't reveal the server version (`/api/openapi.json` shows `-`).
- API responses carry `X-Content-Type-Options: nosniff` and `Referrer-Policy: same-origin`. Caddy adds `Strict-Transport-Security` (one-year HSTS) and removes the `Server` header.
- All responses also carry `X-Content-Type-Options: nosniff`, `Permissions-Policy` (camera, microphone, screen sharing and fullscreen only for the same origin; geolocation, payments, USB, MIDI and sensors disabled), `Referrer-Policy: strict-origin-when-cross-origin` (unless the route sets another, such as `same-origin` on the API or `no-referrer` on the image proxy) and `X-Frame-Options: DENY` (`SAMEORIGIN` only on responses that may be framed by the same origin, such as the Drive PDF preview).
- The web app is served with a strict `Content-Security-Policy`: scripts only from the same origin (no `eval` or inline scripts), connections and frames only from the same origin, `object-src 'none'`, `base-uri 'self'`, `form-action 'self'` and `frame-ancestors 'none'`. Inline styles are allowed because the interface uses them and email HTML is rendered in an `iframe srcdoc`, which inherits the policy. The API uses `default-src 'none'`.
- The app's pages also carry `Cross-Origin-Opener-Policy: same-origin` (another site that opens RustMail in a window can't keep a handle on it), and every response `X-Permitted-Cross-Domain-Policies: none` and `Origin-Agent-Cluster: ?1`.
- What the policy allows on purpose, so nothing in the suite breaks: Meet's signalling WebSocket (`connect-src 'self'` covers `wss://` to the same host; STUN/TURN traffic isn't subject to CSP) and camera, microphone and screen sharing (`Permissions-Policy`); Drive previews in same-origin frames; `blob:` images, media and workers for the editors, Drive and recordings; and the Vault, which uses WebCrypto and PBKDF2 in JavaScript (no WebAssembly, so no `wasm-unsafe-eval`). `tests/accounts_security.rs` checks the headers on the app's pages and on the API.
- With `RUSTMAIL_BASE_URL` on `https://`, RustMail sends `Strict-Transport-Security` (one year by default; `RUSTMAIL_HSTS_MAX_AGE` in seconds changes it and `0` turns it off) and the app's CSP adds `upgrade-insecure-requests`.
- `/.well-known/security.txt` publishes the contact for security reports (`Contact`, `Expires`, `Canonical`). It is set in **Admin → Privacy**, with `RUSTMAIL_SECURITY_CONTACT` or, by default, `security@` the first domain added.

## Single sign-on (OpenID Connect)

**Admin → Sign-in** connects RustMail to the organization's identity provider (any OpenID Connect provider: Keycloak, Authentik, Microsoft Entra ID, Okta, Zitadel…). Register RustMail at the provider as a confidential web client with the redirect URI the page shows (`https://<your RustMail>/api/auth/oidc/callback`), then enter the issuer URL, the client ID and the client secret. **Test** fetches the discovery document and the signing keys; turning it on does the same and refuses a provider that can't be used. The sign-in page then shows **Sign in with <name>**.

| Measure | Details |
| --- | --- |
| Flow | Authorization code with **PKCE** (`S256`), as a confidential client (`client_secret_basic`, or `client_secret_post` if that's the only one the provider supports). |
| `state` and `nonce` | 32 random bytes each. The browser gets the `state` in an `HttpOnly` cookie (`SameSite=Lax`, path `/api/auth/oidc`) and in the provider's URL; the server keeps only its SHA-256 with the nonce and the verifier, for 10 minutes and **single use**. A callback whose `state` doesn't match this browser's cookie is refused (login CSRF). |
| ID token | Signature checked with the provider's **JWKS** (RS256/384/512, PS256/384/512, ES256/384 or EdDSA; never `none` or HMAC), and `iss`, `aud`/`azp`, `exp`, `iat` and `nonce`. Discovery and keys are cached for an hour; an unknown `kid` fetches the keys again once (rotation). |
| URLs | Issuer and endpoints must be `https://` (`http://` only towards the same machine, for development). Redirects aren't followed and answers are limited to 1 MB. |
| Secret | Stored encrypted at rest like every other secret (`oidc` setting), never returned by the API; leaving the field empty keeps it. Changing the issuer or client ID without a new secret forgets it. |
| Which account | The one already linked to that provider identity (`iss` + `sub`). Otherwise the account with the same email, **only if the provider says it's verified** and its domain is allowed (by default the organization's domains, or the list you set). Otherwise, if **Create the account on the first sign-in** is on, a new account (never in a domain the organization doesn't have). Deactivated accounts can't sign in. |
| Two-step verification | Still applies: after the provider, an account with two-step verification is asked for its code, passkey or recovery code (trusted devices are respected). |
| Errors | The person sees a short reason on the sign-in page (`/login?sso_error=…`); the details go to the server log. Failed exchanges count toward the IP's attempt limit. |
| What isn't there | SAML; single logout at the provider; provisioning (SCIM). Signing out of RustMail doesn't sign out of the provider. |

Configuring single sign-on is web only: an API key can't read or change it.

## Password recovery by email

Each person can add a **recovery email** in **Account settings → Security** (an address outside the account; it asks for the current password and leaves a notice in the mailbox when it changes). On the sign-in page, **Forgot your password?** asks for the account's email:

- The answer is always the same, whether or not the account exists, is deactivated or has a recovery email, and the email is sent in the background so the response time doesn't reveal it either.
- The link (`/reset-password#<token>`) carries 32 random bytes in the fragment (it never reaches server logs or a `Referer`); the database stores only its **SHA-256**. It lasts **30 minutes**, works **once**, and a new request or a change of recovery email cancels the previous one.
- Resetting the password **closes every session**, forgets trusted devices and pending sign-ins and leaves a notice in the mailbox. Two-step verification still applies on the next sign-in. As with a reset by an administrator, a Vault key wrapped with the old password needs the Vault's recovery key.
- Requests are limited to 3 an hour per account (silently) and 10 an hour per IP (`429`); wrong links count toward the IP's attempt limit.

## Audit log

**Admin → Audit log** records every change made as an administrator: any request other than `GET` authorised as an admin that succeeded, from the web app, an API key or the assistant, plus the `rustmail promote` and `demote` commands. Each entry has who, how, when, from which IP, the route (`PATCH /admin/users/{id}`), the target (the user's email or the domain when the route names one) and the names of the fields sent, with their values only when they're flags, numbers or harmless identifiers: passwords, keys, tokens and secrets are recorded as `[hidden]`, free text as `…`.

It can be filtered by who, action, target, IP and dates, and exported as CSV (spreadsheet formulas are neutralised). Entries are kept for 365 days by default (7–3,650, set on the same page; changing it is web only) and an hourly task deletes older ones; their IPs follow the IP retention below.

## Administrators from the command line

`rustmail promote <email>` and `rustmail demote <email>` give or remove the administrator role from the server, without the web app (for example, if the only administrator lost access). `demote` never leaves the installation without an active administrator. Both are recorded in the audit log as the server's command line (with the system user).

## API keys

| Measure | Details |
| --- | --- |
| Format | `obk_` + 32 random bytes in hexadecimal. Shown only when created. |
| Storage | Only the **SHA-256** of the key, plus a visible prefix to recognise it. |
| Scope | `read`, `write` or `admin`; a key never exceeds its owner's permissions. Only an administrator can create an `admin` key, and it stops working if the owner is no longer an administrator. |
| Web only | Creating or revoking keys, changing the password, signing out sessions, the setup wizard, automatic forwarding, AI settings, RustMail Assistant and the WebSockets don't accept keys. A stolen key can't create others or lock its owner out. |
| Invalidation | Immediate revocation, expiry (90 days by default, at most 365, or none) and disabled owner. |
| Limit | 120 requests per minute per key. |

See [API](api-http.md#api-keys).

## Inbound mail over HTTP (Cloudflare)

- `/api/inbound` only accepts requests with the **inbound secret** in `Authorization: Bearer`. It's a random 32-byte string (64 hex characters) generated by RustMail and compared in constant time.
- Rotate it from **Admin → Sending and receiving** if you suspect it has leaked, and update the Worker right away.
- Messages that arrive this way follow the same path as SMTP ones: recipients are checked, SPF/DKIM/DMARC is verified and the same size limits apply. See [Receiving mail](receiving-mail.md#the-inbound-secret).

## Incoming mail

| Measure | Details |
| --- | --- |
| No open relay | Mail is only accepted for domains that have been added; the rest is rejected at `RCPT TO` (`550`). |
| Own authentication | SPF, DKIM and DMARC are computed by querying DNS and stored in their own columns. `Authentication-Results` headers carried by the message are ignored. DMARC uses relaxed alignment with the organisational domain (Public Suffix List). |
| Sender warnings | A red warning if the message fails DMARC or if SPF and DKIM both fail; a **possible impersonation** warning if it claims to come from an organisation domain without authenticating; a warning if the domain **looks like** one of the organisation's or one you usually write to (confusable characters such as `0rbita` or Cyrillic `оrbita`, `xn--` punycode, one or two letters different, another suffix, or the domain embedded in another); a note if the *Reply-To* is on another domain, and "First time you've received an email from this address" (except for users of the organisation and people you have written to). The message is delivered anyway: there is no automatic filtering. |
| No thread hijacking | A message only joins a conversation by subject if its sender already takes part in it. |
| Sanitised HTML | HTML is cleaned on the server (`ammonia` library: no scripts, forms, event handlers or `javascript:` links) and also rendered in an `<iframe sandbox>` without permission to run scripts, with a CSP that blocks everything except inline styles and images from the same origin or `data:`. Links open in a new tab with `rel="noopener noreferrer"`. |
| Attachments | Always downloaded as a file (`Content-Disposition: attachment`) with `Content-Security-Policy: sandbox`; HTML, SVG, XML and JavaScript types are served as `application/octet-stream` so they never run on RustMail's domain. The **actual content** is also inspected (first bytes: Windows, Mach-O and ELF executables, PDF, ZIP and Office documents, OLE, images, HTML, SVG, scripts, `winmail.dat`) and compared with the declared type and extension: if they don't match (for example, a file that claims to be a PDF but is an executable) or the file can run code, the web app flags it and asks for confirmation before downloading. Only PNG, JPEG, GIF and WebP images whose content confirms it are shown inline; SVG is always downloaded. |
| Encryption (STARTTLS) | With a certificate, SMTP offers STARTTLS (TLS 1.2 and 1.3, rustls) and, optionally, a port with implicit TLS. After `STARTTLS` the session state is forgotten and anything the client sent in plain text after the command is discarded (command injection, CVE-2011-0411). The version and cipher are recorded in the `Received` header and in the message. Per-domain MTA-STS (*Testing* or *Enforce*; *Enforce* only with a valid public certificate for the MX), TLS-RPT reports and TLSA for DANE: see [Inbound encryption](receiving-mail.md#inbound-encryption). |
| Certificates | The private key of the automatic certificate is stored in `RUSTMAIL_TLS_DIR/acme/` with `0600` permissions; the ACME account, in the database. Configured PEM files are reloaded on the fly and, if the new ones are broken, the previous ones stay in use. Include them in backups if you use DANE (the key pins the TLSA record). |
| SMTP limits | Size, recipients, total and per-IP connections, line length, idle time and errors per session (see [Receiving mail](receiving-mail.md#how-the-smtp-server-responds)). |

Known limits: SMTP encryption is **opportunistic** unless you set MTA-STS to *Enforce* (or publish DANE with DNSSEC), so a sender without support can still deliver in plain text; there is no spam filter beyond SPF/DKIM/DMARC; and a tracker list, however carefully maintained, is never complete.

## Mail privacy

| Measure | Details |
| --- | --- |
| Image proxy | Remote images (`src`, `srcset`, `background` and CSS `url()`) are rewritten to `/api/mail/proxy?u=…&sig=…`. The signature is an HMAC-SHA256 of the mailbox and the URL, so it only works for someone who can read the message, and it requires a session. RustMail fetches the image without cookies or `Referer`, with a generic user agent (`ImageProxy/1.0`): the sender doesn't see the user's IP or browser. |
| Proxy limits | Only `http`/`https`, no username or password in the URL; 10 MB at most; timeouts of 5 s (connect), 10 s (response) and 20 s (total); up to 4 redirects, each one validated again; image types only (PNG, JPEG, GIF, WebP, AVIF, BMP, ICO; not SVG). The response carries `Cache-Control: private`, `nosniff`, `Content-Security-Policy: default-src 'none'; sandbox` and `Referrer-Policy: no-referrer`. In-memory cache of 32 MB (2 MB per image, 6 h). |
| Anti-SSRF | Private, loopback, link-local (including the `169.254.169.254` metadata address), CGNAT, documentation, multicast and reserved addresses are rejected, in IPv4 and IPv6 (including IPv4 embedded in IPv6). The check happens **after DNS resolution** and the connection uses the same checked IPs, so a name that resolves to an internal IP (*DNS rebinding*) doesn't get through. For testing, `RUSTMAIL_PROXY_ALLOW_PRIVATE` (comma-separated IPs or CIDRs) opens an exception; **don't use it in production**: **Admin → Privacy** warns when it is active. |
| Trackers | Tracking pixels are removed: 1×1 or 0×0 images, hidden ones, and those from a built-in list of known tracking services and paths (`src/privacy/trackers.txt`). The web app shows how many trackers were blocked and their domains. |
| Remote images | **Settings → Privacy**: *Ask* (default: blocked until you press **Show images**, so nothing remote is requested, not even through the proxy, before the user agrees), *Always, through the RustMail proxy* or *Never*. "Always show from this sender" keeps a per-user list; even then, images go through the proxy. Users who had already chosen an option keep it. |
| Links | Tracking parameters are removed (`utm_*`, `fbclid`, `gclid`, `msclkid`, `mc_eid`, `_hsenc`… see the list). If the visible text looks like a different address from the real destination, the domain uses punycode or non-Latin characters, is an IP, or imitates an organisation domain, "You're about to open: <real domain>" appears before opening it. There is an option to always confirm. |

## Logs and IP addresses

RustMail stores these IP addresses:

| Where | What for |
| --- | --- |
| Open sessions | Showing in **Account settings** where each session is open from. |
| Security events | Sign-ins, two-step verification, passkeys and new-device alerts. |
| Received mail | The IP of the server that delivered the message, to check SPF. |
| Failed-attempt records | Only during the window of the attempt limit (15 minutes; one hour for password recovery requests). |
| Audit log | Which IP each administrative change came from; it follows the IP retention below. |

**Admin → Privacy → IP retention**: 7, 30 (default) or 90 days; an hourly task deletes older IPs from sessions, security events, received mail and finished inbound jobs. **Don't log IPs** (0) stores none (SPF is still checked with the IP in memory) and deletes those already stored. In that mode, the "new device" alert only distinguishes by browser. The server log may include the IP of an SMTP connection in exceptional warnings (for example, plain-text data after `STARTTLS`) and, with `RUST_LOG=debug`, in the details of each connection; how long it is kept depends on where the log is stored (journald, Docker).

## Outgoing mail

- RustMail only sends as the authenticated user's address; there is no sending on behalf of other addresses.
- Headers built from user data or from a received message (display name, subject, `In-Reply-To`, `References`, rule and forwarding headers) go through a filter that removes line breaks, `NUL` and other control characters, and message IDs are validated (`<part@domain>`); an invalid one is dropped. A subject or name containing `\r\nBcc: …` can't add recipients or headers (`tests/header_injection.rs`).
- **Sending limits** per organisation (recipients per message, minimum time between sends and recipients in 24 hours) in **Admin → Users**; enforced on the server for the web app, the API, MCP and the CLI. See [Configuration](configuration.md#sending-limits).
- The connection to the relay is encrypted with TLS or STARTTLS (rustls, system certificates). The **None** option should only be used with a relay on the same machine or private network.
- The relay password is stored in RustMail's database, encrypted with the master key (see [Encryption at rest](#encryption-at-rest)), and is never returned by the API. Use credentials exclusive to RustMail with send-only permission.

## Meetings

- Guests need the room **code** (10 random letters). With a waiting room, they receive no signalling and can't see who is inside until a host admits them.
- Every user with an account is a host in every room of the organisation.
- Audio and video are encrypted browser to browser (DTLS-SRTP); the server only relays signalling and never sees the content. Chat is not stored.
- Guests in a breakout room can't see who is in other breakout rooms.
- Moving someone to another room uses a single-use permission valid for 2 minutes and limited to that room.
- TURN credentials are handed to all participants; the included coturn configuration prevents relaying to private networks.

See [Meetings](meetings.md#privacy-who-sees-what).

## AI

AI features are off by default. When enabled, RustMail sends the chosen provider only what each feature needs (for example, for classification: sender, subject and the first 4000 characters of the text, without quotes or attachments), treats email text as untrusted data, and RustMail Assistant doesn't do anything with side effects until the user presses **Confirm**. With Ollama, mail never leaves the server. Provider keys are stored encrypted in the database (see [Encryption at rest](#encryption-at-rest)) and are never returned by the API. Details in [AI](ai.md#privacy).

## Encryption at rest

RustMail encrypts mail, attachments, Drive files, documents and the secrets stored in the database. It is always on, with nothing to configure: a new installation generates a master key on first start, and an existing one encrypts everything stored earlier in the background.

> **If the master key is lost, the data can't be recovered.** Not with the database, not with the blobs, not with the backups. Nobody (including the RustMail project) has another copy. Store it **off the server** (the organisation's password manager, a safe, another machine) as soon as it is created, and again every time you rotate it.

### Key hierarchy

| Key | Where it lives | What it encrypts |
| --- | --- | --- |
| **Master key** (KEK, 32 bytes) | Outside the database: the `RUSTMAIL_MASTER_KEY` variable (base64), the file in `RUSTMAIL_MASTER_KEY_FILE` (`0600` permissions required) or, if neither is set, the file `rustmail-master.key` next to the data directory. It is never written to the database or the log. | Only wraps the data keys. |
| **Data keys** (DEK) | Table `enc_keys`, wrapped with the master key (XChaCha20-Poly1305, random nonce, AAD with purpose, scope and id). One active key for encryption and one for the deduplication HMAC; earlier ones are retired and only used for reading. | Secrets and the per-blob keys. |
| **Per-blob key** | In the header of the blob itself, wrapped with the data key. | The content of that blob. |

Rotating the master key only rewraps the data keys (seconds); rotating the data key only rewraps the per-blob keys (the 128-byte header is read and rewritten, not the content).

The master key provider is pluggable (`KekProvider`): today there are the environment variable and the file. A KMS provider (`RUSTMAIL_KMS_KEY_ID`, for AWS KMS, Vault or similar, where the key never leaves the service) is planned but **not implemented**: if it is set, RustMail refuses to start with a clear message instead of running without a key.

### What is encrypted

- **Secrets** (format `enc:v1:<key-id>:<base64>`, XChaCha20-Poly1305 with the purpose as AAD, so a value copied elsewhere doesn't decrypt): relay password, Cloudflare inbound secret, Cloudflare API token, the organisation's and each user's AI keys (with their settings), S3/R2 credentials for Drive and backups, the privacy proxy secret, ACME accounts for the mail certificate, two-step TOTP secrets (active and pending) and the DKIM private keys for direct delivery. Passwords for the dedicated sending server's credentials aren't stored: only their Argon2id hash. Any new setting whose name contains `secret`, `token`, `password`, `credential` or `api_key` is encrypted too. Old plain-text values are still read and get encrypted on the next start (idempotent). No secret is ever written to the log.
- **Blobs** (original mail with attachments, Drive files and versions, documents, multipart uploads, protected mail): the `ORBENC01` stream format with 64 KiB segments (STREAM construction, XChaCha20-Poly1305 per segment, with the segment number and the last-segment flag authenticated). Any range can be read (video, partial downloads, `Range`) by decrypting only the segments that cover it. A modified byte, swapped segments or a truncated file give an error, never wrong data. It works the same on disk and on S3/R2: **the storage provider only sees ciphertext**.
- **Drive deduplication**: the hash that identifies identical content is an HMAC-SHA256 with a key specific to the installation, not the SHA-256 of the content (which would let someone confirm whether a user has a known file).
- **Protected mail**: its content is already encrypted with the sender's password; it is left as is and wrapped like any other blob.
- **Backups** (`rustmail backup create` and scheduled backups): encrypted as a whole (see [Backups and upgrades](backups-and-upgrades.md#encrypted-rustmail-backups)).

### What is not encrypted

Message text and metadata live in PostgreSQL in plain form so they can be searched and listed. Anyone who can read the database (its data files, a dump, or a connection with enough privileges) can see:

- Mail metadata and text: senders, recipients, subjects, dates, folders and labels, the text body and snippets used for search and the list preview, and the full-text search index.
- Calendar, contacts, meeting rooms, Drive folder names and structure, Drive share-link tokens, and the content of collaborative documents while they are being edited (updates stored in the database).
- Users, password hashes (Argon2id), hashes of API keys and sessions, audit logs and IP addresses.
- The private key of the mail TLS certificate, if it is in files on disk (not in the database).
- Leftovers on the file system: old blobs are overwritten in place when encrypted, and PostgreSQL may keep old row versions on disk until they are vacuumed, but an SSD or a file system with snapshots may keep older plain-text copies.
- The process memory and swap (data is decrypted in memory to serve it).

To protect this:

- **Encrypt the volume or disk** where PostgreSQL stores its data (LUKS, or your provider's disk encryption), and the storage where you keep backups.
- **Keep PostgreSQL off the public network.** Docker Compose doesn't publish the `postgres` service outside the Compose network; with systemd, have PostgreSQL listen only on `127.0.0.1` or a private network.
- **Use a strong database password** (`deploy/install.sh` generates `POSTGRES_PASSWORD` with `openssl rand -hex 24`).
- Encrypt plain `pg_dump` backups yourself; RustMail's own backups already are.

### Safe startup

- If there is encrypted data and **the master key is missing**, RustMail **doesn't start** and explains where it looked (it never creates a new one in that case: the data would become unreadable).
- If the key **isn't the one that encrypted the data** (checked against a stored fingerprint and by unwrapping the data keys), it doesn't start.
- If the key file has permissions wider than `0600`, it doesn't start (`chmod 600 <file>`).
- On a new installation without a key, it generates one (`0600`) next to the data directory (with Docker, in the `rustmail-keys` volume; with systemd, in `/var/lib/rustmail-keys/`) and shows a very visible warning in the log and in **Admin → Encryption at rest** so you copy it.

### Commands

They run on the server, with the same variables as the service (`rustmail-cli …` or `rustmail …`):

| Command | What it does |
| --- | --- |
| `rustmail-cli keys init --out FILE` | Generates a new master key in a `0600` file (without `--out`, prints it so you can put it in `RUSTMAIL_MASTER_KEY`). |
| `rustmail-cli keys status` | Where the key comes from, fingerprint, data keys, rotations and progress of blob encryption. Never shows keys. |
| `rustmail-cli keys rotate --new-key-file FILE` | **With the server stopped.** Rewraps the data keys with a new master key (generated if the file doesn't exist) and checks they can be opened. Then point `RUSTMAIL_MASTER_KEY_FILE` (or `RUSTMAIL_MASTER_KEY`) at the new one and start. Keep the old one as long as you have backups made with it. |
| `rustmail-cli keys rotate --data` | New data key (also from **Admin → Encryption at rest**, while running). New data is encrypted with it, secrets are re-encrypted immediately and the blob keys are rewrapped in the background. |
| `rustmail-cli backup create --out FILE [--no-blobs]` | Encrypted backup (consistent database dump + blobs). |
| `rustmail-cli backup restore --in FILE [--key-file K] [--force]` | Restores a backup (server stopped). `--key-file` if it was made with an earlier master key. |

### Encrypting an existing installation

On the first start with encryption at rest: the key is generated (or the configured one is used), secrets are encrypted right away, and a background pass starts that encrypts each blob in place (same path or same S3/R2 object key, written to a temporary file and renamed atomically), updates the deduplication hash and records its progress: if the server stops, it continues where it left off. Both formats are readable meanwhile. Progress is shown in **Admin → Encryption at rest** and in `rustmail-cli keys status`.

### Performance

Software XChaCha20-Poly1305 encrypts at more than 1 GB/s per core on a typical VPS: the cost when delivering and downloading mail is negligible compared with network and disk. Each blob takes 128 extra bytes of header and 16 bytes per 64 KiB (0.02 %). A range read decrypts at most one extra segment at each end. The initial pass reads and rewrites each blob once (limited by the disk, or the network with S3/R2) and doesn't block the service.

### Process isolation

With Docker, the container runs as an unprivileged user (UID 10001). With systemd, the included unit applies `NoNewPrivileges`, `ProtectSystem=strict` and system call filters, and only allows writing to `/var/lib/rustmail` and `/var/lib/rustmail-keys`.

## Vault and PGP

Optional end-to-end encryption for each person (**Settings → Encryption**), with OpenPGP. The organisation can allow or disallow OpenPGP keys and the Vault (**Admin → Vault and PGP**).

### Keys

- The key is generated **in the browser** with OpenPGP.js (Curve25519 "legacy": EdDSA for signing, ECDH for encryption, v4 format; the one read by almost every OpenPGP client). It expires after 2 years and is renewed without changing its fingerprint.
- The private key is encrypted in the browser with a random key **K** (AES-256-GCM). K is stored wrapped twice: with the password (PBKDF2-HMAC-SHA256, 600,000 iterations, 16-byte salt) and with the **recovery phrase** (24 words from the Spanish BIP39 wordlist, 256 bits; HKDF-SHA256). The server only stores those three blobs and the public key. There is no Argon2id because WebCrypto doesn't offer it and the app's CSP doesn't allow WebAssembly.
- The phrase is shown only once and confirmed by typing three random words. It can be regenerated while the key is unlocked (the previous one stops working).
- On sign-in, the password just typed unlocks the key in the browser (in memory only). **Remember on this device** stores K in IndexedDB wrapped with a non-exportable WebCrypto AES key: RustMail's JavaScript can use it, but it can't be copied out of the browser.
- **Changing the password** rewraps K in the browser; the server rejects the change if the new wrapping is missing.
- **Reset by an administrator**: the password wrapping is marked as stale. The person needs their phrase (**Recover my account with the phrase**) and then links the new password. Without the phrase or the previous password, Vault mail can't be recovered.
- The routes that hand out or change the encrypted key (`/api/vault/key*`) only work with a web session, never with API keys.

### Vault

With the Vault turned on, incoming mail is encrypted **on arrival** with the person's public key (rPGP on the server: SEIPD, AES-256) and the server keeps only:

- The full encrypted message (also encrypted at rest, see [Encryption at rest](#encryption-at-rest)).
- An encrypted envelope with the subject, snippet, beginning of the text (for local search) and the attachment list.
- Metadata needed to deliver and sort: sender, recipients, date, size, folder, labels, read/starred, conversation (by `In-Reply-To`/`References`; never by subject), whether it has attachments, `Message-ID` and the SPF/DKIM/DMARC result.

The plain-text MIME left by SMTP is deleted as soon as no other recipient without the Vault and no pending send uses it (at delivery or in a sweep every minute). Server search only indexes addresses; content search uses a local index in IndexedDB, encrypted with the device key. Filters only apply sender, recipient, attachment and size criteria; subject and keyword criteria are ignored. AI doesn't see that mail (classification, daily summary, writing help and the assistant's mail tools are turned off; calendar and tasks keep working). Notifications don't show the subject or text. The API, the CLI and MCP only see the metadata and the encrypted message (`GET /api/vault/messages/{id}/raw`).

**Move my existing mail to the Vault** downloads each message, encrypts it in the browser and uploads it in batches (it can be paused and resumed); the server deletes the original and clears its subject, snippet and text from the database, which also removes it from the search index. PostgreSQL may keep the old row versions on disk until they are vacuumed. **Leave the Vault** does the reverse after turning it off. Backups made before the move still contain the mail in plain form.

### OpenPGP with others

- **WKD**: with **Publish my public key (WKD)**, RustMail serves the key at `/.well-known/openpgpkey/<domain>/hu/<hash>` (advanced method, with an `openpgpkey.<domain>` CNAME shown in **Admin → Domains**) and at `/.well-known/openpgpkey/hu/<hash>` (direct method). The hash is z-base32(SHA-1(lower-cased local part)).
- **Finding keys**: colleagues in the organisation, saved contacts, WKD of external domains (a request from the server with the same SSRF protections as the image proxy: no redirects, 64 KiB, 8 s) and the **Autocrypt** header of messages that pass DMARC. Discovered keys are stored unverified; nothing discovered replaces a key imported by hand or verified. Verifying requires typing the fingerprint checked through another channel.
- **Sending encrypted**: the **End-to-end encryption** lock appears when every recipient has a key. The browser builds the PGP/MIME message (RFC 3156; signing and encryption in a single OpenPGP message; protected headers: outside, the subject is "...") and sends it; the copy in Sent is encrypted with your own key.
- **Receiving**: encrypted or signed PGP/MIME and inline PGP are decrypted and verified in the browser, with the badges "Encrypted", **Signed and verified**, **Invalid signature** or **Unknown key**. Decrypted HTML goes through DOMPurify and is shown in the same isolated iframe without scripts or remote resources.

### Threat model

It protects against:

- Someone who gets the database, the blobs or a backup: Vault mail and private keys only open with each person's password or phrase.
- RustMail and server administrators looking at stored data: they can't read Vault mail or restore access to it.
- AI providers and server-side search: they receive no Vault content.

It doesn't protect against:

- **A compromised server or a malicious operator while it is in use**: the server delivers the JavaScript that handles the keys and sees the password at sign-in, so it could steal K. This is the limit of any end-to-end encryption in a web app served by the same provider.
- **Mail in transit through the server**: what arrives from outside is in plain form in memory and on disk for a few moments before being encrypted; what is sent without the lock leaves in plain form (only the copy in Sent is encrypted, by the server).
- **Drafts**: stored in plain form on the server while being written (they are deleted when sent with the lock). Attachments of an encrypted message are uploaded to the server before being encrypted and remain as uploaded files until cleaned up.
- **Metadata**: who writes to whom, when and how much, the conversation and labels remain visible.
- **Bcc in encrypted messages**: the encrypted message carries the key IDs of all recipients, including Bcc.
- **The person's device**: with **Remember on this device**, anyone using that browser can read the mail; the local index also lives there.
- Signatures: **Signed and verified** means the signature matches a known key; only a key marked as verified guarantees who it belongs to.

## Lessons from other mail clients

Web mail clients with years of history (open-source and commercial) have suffered the same kinds of flaws again and again. RustMail has been reviewed against each one; the tests cited run with `cargo test`.

| Kind of flaw seen in other clients | What RustMail does | Test |
| --- | --- | --- |
| **XSS through message HTML**: namespaced attributes, animated SVG (`<animate>`, `<set>`), `<math>`, `srcset`/`poster`/`background`, `javascript:` links with entities or line breaks | Allow-list sanitising on the server (`ammonia`) + `iframe` with `sandbox` and no scripts + strict CSP. SVG, MathML, forms, `base` and `meta` are removed entirely. | `tests/message_rendering.rs` with the corpus in `tests/fixtures/hostile/` |
| **XSS and leaks through CSS**: escapes (`\75 rl(`), comments inside words, `expression()`, `-moz-binding`, `behavior`, `@import`, `image-set()`, `var()` | Inline CSS is normalised (comments removed, escapes decoded) before filtering; declarations with dangerous functions or backslashes are dropped, and every remote `url()` goes through the image proxy. | same |
| **Tracking and IP leaks** through remote images, fonts or CSS `url()` | Signed, anti-SSRF image proxy; remote resources are never loaded directly. | same |
| **Disguised attachments**: an executable named `invoice.pdf`, SVG or HTML served inline on the webmail domain | Content-based detection, warning and confirmation; HTML/SVG never inline; `Content-Disposition: attachment` and `sandbox`. | `tests/message_rendering.rs`, `src/sniff.rs` |
| **Sender impersonation**: display name with another address (`"boss@company" <x@other>`), well-known brands, look-alike domains (homographs, punycode, one letter changed) | Warnings in the message header: misleading name, look-alike domain, unauthenticated impersonation of the organisation, `Reply-To` on another domain. | `spoofed_senders_are_flagged` |
| **Header injection** when replying or forwarding (hostile subject, name or `Message-ID` copied into the reply) | Header filter and ID validation on every outgoing path. | `tests/header_injection.rs` |
| **CSRF** on actions that change data (including those done via `GET`, such as emptying the trash from a link) | No route changes data via `GET`; `Origin`/`Sec-Fetch-Site` check on all others. | `tests/route_audit.rs` |
| **Forged `Host` and `X-Forwarded-For` headers** (poisoned reset links, attempt limit bypassed) | Allow-list of names, links only from `RUSTMAIL_BASE_URL`, explicit trusted proxies. | `tests/route_audit.rs`, `src/trust.rs` |
| **Mass sending from a compromised account** | Per-organisation sending limits and a warning in the composer when many addresses are visible to everyone. | `tests/send_limits.rs` |
| **Exposed version** that makes it easier to look for known flaws | The version is only shown to administrators. | `tests/route_audit.rs` |

What it **doesn't** cover: an Office attachment with macros or a malicious PDF is still the type it claims to be, so it isn't flagged; the final protection is not opening what you don't expect.

## Recommendations for production

- [ ] Complete `/setup` right after the first start, with a long, unique password.
- [ ] Serve the web app only over HTTPS, with `RUSTMAIL_BASE_URL` on `https://`.
- [ ] Firewall: only 22, 80, 443, and 25 if you receive over direct SMTP (3478 and 49160-49200/udp with TURN). Docker publishes its ports bypassing `ufw`: use your provider's firewall too.
- [ ] Keep PostgreSQL unreachable from the Internet, with a strong password (in Compose it isn't published outside the Compose network).
- [ ] Encrypt the disk or volume that holds the PostgreSQL data and the backups.
- [ ] SSH with public keys only.
- [ ] `deploy/.env` with `600` permissions, outside any repository.
- [ ] Relay credentials exclusive to RustMail; revoke them if they leak.
- [ ] The Cloudflare inbound secret only in `wrangler secret`.
- [ ] Few administrators; API keys with the minimum scope and an expiry date.
- [ ] `RUSTMAIL_TRUSTED_PROXIES` limited to your proxy (Docker: the Compose network) and, if you serve the web app under several names, all of them in `RUSTMAIL_TRUSTED_HOSTS`.
- [ ] Sending limits adjusted to the organisation's real usage (**Admin → Users**).
- [ ] Disable the accounts of people who leave the organisation promptly.
- [ ] **A copy of the master key off the server**, with a note of where it is; without it there is no data and no backups.
- [ ] Automatic, encrypted, off-server backups; test restoring them.
- [ ] Keep the operating system, PostgreSQL and RustMail up to date.
- [ ] DMARC at `p=quarantine` once the reports are clean.
- [ ] Review **Admin → Queue** and the server log regularly.
