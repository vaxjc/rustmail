---
title: Configuration
description: Reference for every RustMail environment variable, the settings saved from the web interface (including AI), which takes priority, the deployment variables and the rustmail binary's subcommands.
section: referencia
order: 1
---

# Configuration

RustMail is configured with **environment variables** read at startup, plus a few **settings stored in the database** that an administrator changes from the web interface without a restart. This page lists every variable with its default, which interface settings take priority over them, the variables used by the installer, Docker Compose, the Cloudflare Worker and the CLI, and the subcommands of the `rustmail` binary.

## Where to configure it

| Installation | File | Apply changes |
| --- | --- | --- |
| Docker Compose | `deploy/.env` (copied from `deploy/.env.example`) | `docker compose up -d` |
| systemd | `/etc/rustmail/rustmail.env` | `sudo systemctl restart rustmail` |
| Development | Exported variables or `scripts/dev.sh` | Restart the process |

With Docker, paths, the database URL and listen addresses are already set in `docker-compose.yml` and in the image; `.env` only needs what is specific to your installation. In `.env`, wrap values containing `$`, quotes, spaces or JSON in **single** quotes.

## Server variables

| Variable | Default | Docker | Description |
| --- | --- | --- | --- |
| `RUSTMAIL_BASE_URL` | `http://localhost:8080` | — (required in `.env`) | Full public URL. Used in invitation and meeting links. If it starts with `https://`, the session cookie is marked `Secure`. |
| `RUSTMAIL_HOSTNAME` | `mx.localhost` | — (in `.env`) | Name the SMTP server announces (`220 <name> ESMTP rustmail`). It must be the MX target and, with direct SMTP, match the reverse DNS of the IP. |
| `RUSTMAIL_HTTP_ADDR` | `127.0.0.1:8080` | `0.0.0.0:8080` | Address for the web interface and the API. Behind a reverse proxy, keep `127.0.0.1`. |
| `RUSTMAIL_SMTP_ADDR` | `0.0.0.0:2525` | `0.0.0.0:2525` (published as `25`) | Address of the inbound SMTP server. |
| `RUSTMAIL_DATABASE_URL` | `postgres://rustmail@localhost:5432/rustmail` | `postgres://rustmail:${POSTGRES_PASSWORD}@postgres:5432/rustmail` (set in `docker-compose.yml`) | PostgreSQL connection URL: `postgres://user:password@host:5432/database` (`postgresql://` also works). Any other scheme is rejected at startup. The database must exist; migrations run automatically at startup. See [Database requirements](#database-requirements). systemd unit default: `postgres://rustmail@127.0.0.1:5432/rustmail`. |
| `RUSTMAIL_DATABASE_MAX_CONNECTIONS` | `16` | — | Size of the database connection pool. A value that isn't a positive integer is ignored (the default is used). |
| `RUSTMAIL_BLOB_DIR` | `data/blobs` | `/data/blobs` | Directory for original messages, attachments and Drive files. |
| `RUSTMAIL_WEB_DIR` | `web/dist` | `/app/web/dist` | Built web interface. If it's missing, the API still works but `/` doesn't serve the web app. |
| `RUSTMAIL_RELAY_URL` | (empty) | (in `.env`) | Sending server as a URL: `smtps://USER:PASSWORD@host:465` (TLS) or `smtp://USER:PASSWORD@host:587?tls=required` (STARTTLS). User and password must be URL-encoded. **The relay configured in the interface takes priority.** |
| `RUSTMAIL_ROLE` | `full` | (in `.env`) | `full`: the complete RustMail. `relay`: dedicated sending server (authenticated submission on 587/465, always direct delivery, minimal administration). Read on every startup. See [Sending mail](sending-mail.md#dedicated-sending-server). |
| `RUSTMAIL_SEND` (or `RUSTMAIL_SEND_MODE`) | (empty) | (in `.env`) | With `direct`, the **first** startup enables direct delivery. After that, the choice in **Admin → Sending mode** (setting `send_mode`) wins. The other values (`ses`, `cloudflare`, `zeptomail`, `smtp`) are only used by the installer. |
| `RUSTMAIL_DIRECT_IP_FAMILY` | `ipv4` | (in `.env`) | Direct delivery: `ipv4`, `ipv6` or `both`. |
| `RUSTMAIL_DIRECT_BIND_IPV4`, `RUSTMAIL_DIRECT_BIND_IPV6` | (empty) | (in `.env`; requires `network_mode: host`) | Source IP for direct delivery, if the server has several. |
| `RUSTMAIL_PUBLIC_IP` | (detected) | (in `.env`) | Public IP outgoing mail leaves from, if the server is behind NAT (Docker, clouds with private IPs). Used by the checks and the proposed SPF record. |
| `RUSTMAIL_SUBMISSION_ADDR` | `0.0.0.0:5587` with `RUSTMAIL_ROLE=relay`; otherwise disabled | `0.0.0.0:5587` (published as `587` on `RUSTMAIL_SUBMISSION_BIND`) | Authenticated submission with STARTTLS. `off` disables it. |
| `RUSTMAIL_SUBMISSIONS_ADDR` | `0.0.0.0:5465` with `RUSTMAIL_ROLE=relay` | `0.0.0.0:5465` (published as `465`) | Authenticated submission with implicit TLS. Both use the mail certificate (**Admin → Encryption**). |
| `RUSTMAIL_SUBMISSION_USER`, `RUSTMAIL_SUBMISSION_PASSWORD`, `RUSTMAIL_SUBMISSION_DOMAINS` | (empty) | (in `.env`) | First credential of the sending server (created at startup if it doesn't exist; password of 16 characters or more) and its allowed sender domains, comma-separated. |
| `RUSTMAIL_VERIFY_AUTH` | `true` | (in `.env`) | Check SPF, DKIM and DMARC on incoming mail. Any value other than `true` disables it (only for offline tests). |
| `RUSTMAIL_MAX_MESSAGE_BYTES` | `26214400` (25 MiB) | (in `.env`) | Maximum size of an incoming message, over SMTP and `/api/inbound`, and of a sent message with its attachments (and of each file uploaded as an attachment). |
| `RUSTMAIL_WORKERS` | `4` | (in `.env`) | Queue jobs run in parallel (parsing and delivery of received mail, sending). |
| `RUSTMAIL_ICE_SERVERS` | `[{"urls":["stun:stun.cloudflare.com:3478"]}]` | (in `.env`) | STUN/TURN servers handed to browsers, as JSON. **The interface setting takes priority.** |
| `RUSTMAIL_CLOUDFLARE_CLIENT_ID` | (empty) | — | ID of the OAuth client for **Connect with Cloudflare** (not a secret). **It takes priority over the interface setting.** See [Receiving mail](receiving-mail.md#connect-with-cloudflare). |
| `RUSTMAIL_CLOUDFLARE_API` | `https://api.cloudflare.com/client/v4` | — | Cloudflare API address for automatic setup. Only for tests (a mock server); don't change it in production. |
| `RUSTMAIL_PROVIDERS_API` | (empty) | — | Base address that replaces the Resend, SendGrid, Mailgun, Postmark and SES APIs. Only for tests (a mock server); don't set it in production. |
| `RUSTMAIL_MASTER_KEY` | (empty) | (optional, in `.env`) | Master key for encryption at rest: 32 bytes in base64 (`rustmail-cli keys init` generates one). Takes priority over the key file. See [Data at rest](security.md#encryption-at-rest). |
| `RUSTMAIL_MASTER_KEY_FILE` | `rustmail-master.key` next to the data directory (with `RUSTMAIL_BLOB_DIR=data/blobs`, `./rustmail-master.key`) | `/keys/rustmail-master.key` (volume `rustmail-keys`); systemd: `/var/lib/rustmail-keys/rustmail-master.key` | File holding the master key; permissions must be `0600`. If it doesn't exist and there is no encrypted data, it is generated on first startup with a warning. **If it's lost, the data cannot be recovered**: copy it off the server. |
| `RUSTMAIL_KMS_KEY_ID` | (empty) | — | Reserved for a KMS provider for the master key. Not implemented yet: if set, the server refuses to start. |
| `RUSTMAIL_PG_BIN_DIR` | (empty) | — (the image ships `postgresql-client-19`) | Directory containing `pg_dump` and `pg_restore`, used by `rustmail backup create|restore` and scheduled backups. If unset, they are looked up in `PATH`, then in `/usr/lib/postgresql/*/bin` and the Homebrew directories. Their major version must be the same as or newer than the server's. |
| `RUSTMAIL_BACKUP_DIR` | (empty) | (optional; mount a volume and point it there) | Directory for scheduled encrypted backups when their destination is **Local directory** (Admin → Encryption at rest). Created if missing; files are `0600`. Without it, that destination can't be chosen. See [Backups](backups-and-upgrades.md#encrypted-rustmail-backups). |
| `RUSTMAIL_METRICS_TOKEN` | (empty) | (in `.env`) | Token for `GET /metrics` (`Authorization: Bearer <token>`), for Prometheus. Without it, only an administrator's session can read the metrics. See [Administration](administration.md#health-checks-and-metrics). |
| `RUSTMAIL_CLEANUP` | `true` | — | `false`, `0`, `off` or `no` turns off the automatic storage cleanup (**Free space now** still works). See [Disk space](backups-and-upgrades.md#disk-space). |
| `RUSTMAIL_CLEANUP_INTERVAL_HOURS` | `6` | — | Hours between cleanup runs (at least 1). |
| `RUSTMAIL_JOB_RETENTION_DAYS` | `30` | — | Finished jobs and finished direct delivery rows older than this are deleted. |
| `RUSTMAIL_UPLOAD_RETENTION_DAYS` | `7` | — | Attachments uploaded in Compose that no draft or pending job uses are deleted after this many days. |
| `RUSTMAIL_BLOB_GRACE_HOURS` | `24` | — | Grace period before an unreferenced file in `blobs/` is deleted (files are written before the row that refers to them). |
| `RUSTMAIL_TRUSTED_PROXIES` | `loopback` (only `127.0.0.1` and `::1`) | `private` (set in `docker-compose.yml`) | Reverse proxies whose `X-Forwarded-For` is trusted, comma-separated: IPs (`203.0.113.5`), CIDR ranges (`172.18.0.0/16`, `2001:db8::/32`) or the keywords `loopback`, `private` (adds 10/8, 172.16/12, 192.168/16 and fc00::/7) and `none`. If the connection comes from one of them, the client IP is the first address in `X-Forwarded-For`, **starting from the right**, that isn't another trusted proxy; from any other IP the header is ignored. That IP is used for sign-in rate limits and in the session list. Only these proxies are also trusted for `X-Forwarded-Host` (the name used to serve the MTA-STS policy on `mta-sts.<domain>` and direct WKD on `openpgpkey.<domain>`); for any other connection the `Host` header is used. A value that can't be parsed prevents startup. |
| `RUSTMAIL_TRUSTED_HOSTS` | the host name of `RUSTMAIL_BASE_URL` | (in `.env`) | Names accepted in the `Host` header, comma-separated (`mail.example.com,webmail.example.com`; with `:port` only that port is accepted; `*` accepts anything, not recommended). `localhost`, `127.0.0.1` and `[::1]` are always accepted. A request with any other `Host` gets **400**, except `/.well-known/` paths (MTA-STS, ACME, WKD and `security.txt` are served for every domain) and `/healthz`, `/readyz` and `/metrics`. The same names are trusted as `Origin` for CSRF protection. Links generated by RustMail (invitations, Drive links, protected mail, `security.txt`) always come from `RUSTMAIL_BASE_URL`, never from `Host`. |
| `RUSTMAIL_UPDATE_CHECK` | `true` | — | `false`, `0`, `off` or `no` turns off the daily check for a new version; it then can't be turned on from the web app. See [New version notice](backups-and-upgrades.md#new-version-notice). |
| `RUSTMAIL_UPDATE_URL` | GitHub's API for the official repository | — | Where the latest release is looked up, in the format of GitHub's `releases/latest`. For forks. |
| `RUSTMAIL_SELF_UPDATE` | `true` | — | `false`, `0`, `off` or `no`: RustMail can't update itself from the web app, and any version it downloaded is ignored (the one in the image runs). See [Updating from the web app](backups-and-upgrades.md#updating-from-the-web-app). |
| `RUSTMAIL_SOURCE_URL` | `https://github.com/vaxjc/rustmail` | (in `.env`) | "Source code" link shown in the web app (sign-in page and account menu) and returned by `GET /api/setup`. RustMail is licensed under AGPL-3.0-or-later: if you run a **modified** version for other people, point this at the source code of your version (AGPL §13). |
| `RUSTMAIL_SECURITY_CONTACT` | (empty) | (in `.env`) | Contact for `/.well-known/security.txt` (email address or URL). |
| `RUSTMAIL_PUSH_ALLOW_PRIVATE` | (empty) | — | With `1`, Web Push may deliver to push services on private or local addresses (or over plain HTTP); for a self-hosted push service or tests. By default only public HTTPS push services are used. See [Mail → Push notifications](mail.md#push-notifications). |
| `RUST_LOG` | `info` | (in `.env`) | Log level: `error`, `warn`, `info`, `debug`, `trace`, or per module: `info,rustmail=debug`. |

An invalid value (a mistyped address, bad JSON in `RUSTMAIL_ICE_SERVERS`, a number that isn't one) prevents startup, and the error appears in the log.

**Old names.** Before it was called RustMail, the project was named "Órbita" (internally, `mailcore`). So that existing installations keep working, each `RUSTMAIL_X` that isn't set is also read as `ORBITA_X` and then `MAILCORE_X`; the log warns once per variable that the old name is deprecated. Likewise, if `rustmail-master.key` doesn't exist but `orbita-master.key` does **in the same directory**, the old file is used (with a warning) and a new key is never generated. Rename variables and files when you can; see [`CHANGELOG.md`](../CHANGELOG.md).

### Database requirements

PostgreSQL is RustMail's only database: version 16 or later, 19 recommended (Docker Compose ships `postgres:19`).

- The server needs **ICU** support (RustMail creates a nondeterministic ICU collation to compare addresses case-insensitively). Official PostgreSQL packages and Docker images include it.
- The **`unaccent`** extension must be available: the first migration runs `CREATE EXTENSION IF NOT EXISTS unaccent`, so the database role needs permission to create it, or it must be installed beforehand. It ships with the standard `postgres` images and the `postgresql-contrib` package (included in the server packages of recent distributions).
- Use a UTF-8 database. Docker Compose initialises the cluster with `--encoding=UTF8 --locale=C.UTF-8`.
- Migrations are embedded in the binary and run automatically on every startup.

Message text and metadata (subjects, addresses, bodies used for search, calendar data…) are stored in PostgreSQL in plain form so they can be searched; only original messages, attachments, Drive files and secrets are encrypted by RustMail. Encrypt the database volume or disk (LUKS, your provider's disk encryption) and keep database access restricted to the RustMail server. See [Data at rest](security.md#encryption-at-rest).

### Development and tests

| Variable | Default | Description |
| --- | --- | --- |
| `RUSTMAIL_DATABASE_URL` (in `scripts/dev.sh`) | `postgres://rustmail@127.0.0.1:55432/rustmail_dev` | Database used by `scripts/dev.sh`; it must already exist. |
| `RUSTMAIL_TEST_DATABASE_URL` | `postgres://rustmail@127.0.0.1:55432/postgres` | Server used by the tests: each test creates a throwaway database there and drops it afterwards, so the role needs `CREATEDB`. |
| `RUSTMAIL_PG_BIN_DIR` | (empty) | Also needed by the backup tests if `pg_dump`/`pg_restore` aren't in `PATH` (CI uses `/usr/lib/postgresql/19/bin`). |

See [Development](development.md).

## Settings saved from the interface

The settings in **Admin → Sending and receiving** are stored in the database's `settings` table. They apply immediately, without a restart, and take priority over environment variables:

| Setting | Key | Priority |
| --- | --- | --- |
| Sending server (host, port, security, user, password) | `relay` | Over `RUSTMAIL_RELAY_URL`. If you remove it in the interface, the variable is used again if set. |
| Sending mode (`relay` or `direct`; **Admin → Sending mode**) | `send_mode` | Over `RUSTMAIL_SEND=direct`, which only counts on first startup. |
| Direct delivery: EHLO, IP family and source IP, public IP, per-sender and per-domain limits, warm-up, spike pause, concurrency, retry window and delay notice | `direct_send` | Over `RUSTMAIL_DIRECT_*` and `RUSTMAIL_PUBLIC_IP` (applied only when nothing is saved or, for the IP family, on every startup). |
| Direct sending pause | `direct_pause` | Database only. |
| Server role | `server_role` | Copy of `RUSTMAIL_ROLE` on every startup (read-only). |
| Receiving mode (`smtp` or `cloudflare`) | `inbound_mode` | Database only. Changes which DNS records the domain check expects. |
| Inbound secret for Cloudflare | `inbound_secret` | Database only. Generated the first time it's needed; can be rotated. |
| STUN/TURN servers | `ice_servers` | Over `RUSTMAIL_ICE_SERVERS`. |
| Cloudflare connection (API token or OAuth permission) and Worker name (**Admin → Domains → Set up with Cloudflare**) | `cloudflare` | Database only. |
| OAuth client ID for Cloudflare | `cloudflare_oauth_client` | `RUSTMAIL_CLOUDFLARE_CLIENT_ID` wins if set. |
| Inbound URL used when setting up Cloudflare | `cloudflare_inbound_url` | Database only; defaults to `RUSTMAIL_BASE_URL` + `/api/inbound`. |
| AI: provider, key, models, features, quota and instructions (**Admin → AI**) | `ai` | Database only. See [AI](#ai). |
| Scheduled encrypted backups: enabled, interval in hours, how many to keep and whether they include blobs (**Admin → Encryption at rest**) | `backup_schedule` | Database only. Uploaded to Drive's S3/R2 storage. |

The relay password, the Cloudflare token and AI provider keys are never returned by the API: the interface only shows whether one is saved (for the token and AI keys, their last four characters). All of them are stored encrypted in the database with the master key (format `enc:v1:…`; see [Data at rest](security.md#encryption-at-rest)), as are the S3/R2 credentials, the inbound secret and two-factor secrets.

Each user's preferences (those in **Mail → Settings**: page size, density, reading pane, signatures, templates, filters, blocked senders, forwarding, auto-reply, AI) are stored in their own tables, not in `settings`, and only their owner can change them.

## AI

The AI features (see [AI](ai.md)) don't use environment variables: everything is configured from the interface and stored in the database.

### Organization (Admin → AI)

Stored in `settings` under the `ai` key. Administrators only, and only with a web session (`/api/admin/ai`).

| Field | Default | Description |
| --- | --- | --- |
| `enabled` | `false` | Enable AI with the organization's key. It can't be enabled with an incomplete provider. |
| `provider.kind` | `anthropic` | `anthropic`, `openai`, `openrouter`, `ollama` or `compatible`. |
| `provider.base_url` | (empty = the provider's) | `https://api.anthropic.com`, `https://api.openai.com/v1`, `https://openrouter.ai/api/v1`, `http://localhost:11434/v1`; required with `compatible`. |
| `provider.api_key` | (empty) | Required except with `ollama` and `compatible`. Stored encrypted and never returned (only its last 4 characters). A Claude.ai or ChatGPT subscription won't work: you need an API key. |
| `provider.model`, `provider.fast_model` | (empty) | Main and fast model. With Anthropic, empty means `claude-opus-5-5` and `claude-haiku-5-5`; with the others you must enter the main model. Empty fast model = the main one. |
| `features` | all `true` | `writing`, `triage`, `digest`, `assistant`. |
| `allow_user_keys` | `true` | Each user may use their own provider and key. |
| `monthly_tokens_per_user` | `0` | Monthly token quota (input + output) per user with the organization's key; `0` = unlimited. |
| `org_instructions` | (empty) | Instructions added to every request; up to 4000 characters. |

### Per user (Mail → Settings → AI)

Stored per user in the `ai_user_settings` and `ai_organize_prefs` tables; only the owner can change them. Settings with a personal provider (`/api/ai/settings*`) are web-only.

| Setting | Default | Description |
| --- | --- | --- |
| Turn off AI for my account (`disabled`) | No | No AI feature uses their mail. |
| Triage (`triage`) | Yes | If the organization has it enabled. |
| Triage newsletters and bulk mail (`triage_bulk`) | Yes | Turning it off saves tokens. |
| Apply suggested labels (`auto_label`) | No | Only labels that already exist. |
| Smart notifications (`notify_only_important`) | No | Desktop notifications only for important mail. |
| Daily digest (`digest`) and hour (`digest_hour`) | Yes, at 8 | **Server** local time, 0 to 23. |
| Follow-up days (`followup_days`) | 3 | 1 to 30. |
| Personal instructions (`instructions`) | (empty) | Up to 2000 characters. |
| Own provider (`own`) | None | If `allow_user_keys`; same format as the organization's. With it, the user can use AI even when `enabled` is `false`, and it doesn't count against the quota. |

### Fixed AI limits

| Limit | Value |
| --- | --- |
| Triage calls to the model | 60 per user per hour |
| Email text sent for triage | 4000 characters (without quoted text) |
| Text of a conversation or message for writing, summarizing, translating or extracting actions | About 30,000 characters (12,000 per message) |
| Text to rewrite | 20,000 characters |
| AI rules | 50 per user; condition up to 300 characters |
| AI search | 500 characters |
| Assistant | Messages up to 8000 characters; 12 tool steps per request; history summarized after 40 messages |
| Scheduler | Daily digests: checked every minute; follow-ups: every 30 minutes (up to 10 sent per user per run, from the last 30 days) |

## Fixed limits

These can't be changed without modifying the code:

| Limit | Value |
| --- | --- |
| Recipients per incoming message (SMTP) | 50 |
| Concurrent SMTP connections | 500 in total, 10 per IP |
| SMTP idle timeout | 60 s |
| Recipients per send | 100 by default; configurable (see [Sending limits](#sending-limits)) |
| Attachments per sent message | 50 (within `RUSTMAIL_MAX_MESSAGE_BYTES`) |
| Undo send | 0, 5, 10, 20 or 30 s in the web app (default 5); via the API, 0 to 60 s |
| Scheduled send and snooze | Up to 366 days |
| Per user: signatures, templates, labels | 20, 100, 500 (labels up to 5 levels deep and 80 characters) |
| Per user: filters, blocked senders, forwarding addresses | 200, 1000, 20 |
| Auto-reply | Once per sender every 4 days |
| Auto-forwarding | At most 3 hops per message; 6-digit confirmation code, valid for 7 days, 5 attempts |
| Web session lifetime | 30 days |
| Sign-in attempts | 10 per address every 15 minutes (the `/login` page asks for the email address and the password in two steps) |
| Requests per API key | 120 per minute |
| API keys per user | 50 |
| Send retries | 8 (waits of 2, 4, 8… seconds, at most 1 hour) |
| Breakout rooms per meeting | 50 |

## Sending limits

In **Admin → Users**, **Sending limits** card (setting `send_limits`, administrator web session only; `GET`/`PUT /api/admin/security/send-limits`). They apply to the whole organization and are enforced on the server for the web app, API keys, MCP, the CLI, calendar invitations and scheduled sends:

| Limit | Default | Range | When exceeded |
| --- | --- | --- | --- |
| Recipients per message (To + Cc + Bcc) | 100 | 1–1000 | The send is rejected with a message stating how many recipients were given and the maximum. A scheduled send is rejected when it's scheduled. |
| Minimum seconds between sends by the same user | 0 (no limit) | 0–3600 | The send is rejected, saying how many seconds to wait. |
| Recipients per user in 24 hours (sliding window) | 1000 | 0 (no limit)–100000 | The send is rejected, saying when the user can send again. |

A scheduled send that comes due when the user has no quota left goes back to **Drafts** with the reason. Each user can see their usage at `GET /api/mail/send-limits`. In the web app, the composer suggests switching to **Bcc** when there are more than 5 visible addresses in To and Cc.

## Deployment variables

### Docker Compose (`deploy/.env`)

| Variable | Use |
| --- | --- |
| `RUSTMAIL_DOMAIN` | Web host name; Caddy requests the certificate for it. |
| `POSTGRES_PASSWORD` | **Required.** Password of the `rustmail` role in the `postgres` service; Compose builds `RUSTMAIL_DATABASE_URL` from it. `install.sh` generates one (`openssl rand -hex 24`) if it's empty and never overwrites it. Use letters and digits only, because it goes inside the URL. It is only applied when the `postgres-data` volume is first created: changing it later means changing it inside PostgreSQL too. |
| `TURN_DOMAIN`, `TURN_USER`, `TURN_PASSWORD`, `TURN_EXTERNAL_IP` | coturn, with the `turn` profile. `TURN_EXTERNAL_IP` only if the server is behind NAT (`PUBLIC_IP` or `PUBLIC_IP/PRIVATE_IP`). |
| `CLOUDFLARE_TUNNEL_TOKEN` | Cloudflare Tunnel, with the `tunnel` profile. |
| `RUSTMAIL_BACKUP_DIR` | (empty) | (optional; mount a volume and point it there) | Directory for scheduled encrypted backups when their destination is **Local directory** (Admin → Encryption at rest). Created if missing; files are `0600`. Without it, that destination can't be chosen. See [Backups](backups-and-upgrades.md#encrypted-rustmail-backups). |
| `RUSTMAIL_METRICS_TOKEN` | (empty) | (in `.env`) | Token for `GET /metrics` (`Authorization: Bearer <token>`), for Prometheus. Without it, only an administrator's session can read the metrics. See [Administration](administration.md#health-checks-and-metrics). |
| `RUSTMAIL_CLEANUP` | `true` | — | `false`, `0`, `off` or `no` turns off the automatic storage cleanup (**Free space now** still works). See [Disk space](backups-and-upgrades.md#disk-space). |
| `RUSTMAIL_CLEANUP_INTERVAL_HOURS` | `6` | — | Hours between cleanup runs (at least 1). |
| `RUSTMAIL_JOB_RETENTION_DAYS` | `30` | — | Finished jobs and finished direct delivery rows older than this are deleted. |
| `RUSTMAIL_UPLOAD_RETENTION_DAYS` | `7` | — | Attachments uploaded in Compose that no draft or pending job uses are deleted after this many days. |
| `RUSTMAIL_BLOB_GRACE_HOURS` | `24` | — | Grace period before an unreferenced file in `blobs/` is deleted (files are written before the row that refers to them). |
| `RUSTMAIL_TRUSTED_PROXIES` | `private` by default in `docker-compose.yml`: Caddy and cloudflared connect from the Docker network. You can narrow it to the Compose network (`172.18.0.0/16`). |
| `RUSTMAIL_TRUSTED_HOSTS` | Optional: extra host names for the web app besides the one in `RUSTMAIL_BASE_URL`. |
| `RUSTMAIL_SUBMISSION_BIND` | Interface on which 587 and 465 are published (`127.0.0.1` by default = not exposed; the installer sets `0.0.0.0` for the `relay` role). |

### Installer (`deploy/install.sh`)

These can be passed as variables for an unattended installation:

| Variable | Values |
| --- | --- |
| `RUSTMAIL_DOMAIN` | Web host name, e.g. `mail.example.com`. |
| `RUSTMAIL_MAIL_HOSTNAME` | Mail server host name, e.g. `mx.example.com`. |
| `RUSTMAIL_INBOUND` | `smtp` (default) or `cloudflare`. |
| `RUSTMAIL_TURN` | `yes` or `no` (default). |
| `RUSTMAIL_ROLE` | `full` (default) or `relay` (dedicated sending server). |
| `RUSTMAIL_SEND` | `ses` (default), `cloudflare`, `zeptomail`, `smtp` or `direct`. |
| `RUSTMAIL_SES_REGION`, `RUSTMAIL_SMTP_HOST`, `RUSTMAIL_SMTP_PORT`, `RUSTMAIL_SMTP_USER`, `RUSTMAIL_SMTP_PASSWORD` | Provider credentials; stored URL-encoded in `RUSTMAIL_RELAY_URL`. |
| `RUSTMAIL_RELAY_USER`, `RUSTMAIL_RELAY_PASSWORD`, `RUSTMAIL_RELAY_DOMAINS` | `relay` role: first credential (becomes `RUSTMAIL_SUBMISSION_*`). |
| `RUSTMAIL_DRY_RUN`, `RUSTMAIL_DRY_RUN_DIR` | Dry run: nothing is installed or started. |
| `RUSTMAIL_REPO_URL`, `RUSTMAIL_DIR` | One-line install (`curl -fsSL "$RUSTMAIL_INSTALL_URL" \| sudo bash`). |
| `RUSTMAIL_NONINTERACTIVE` | `1` to ask nothing (also the case when input isn't a terminal). |
| `RUSTMAIL_SKIP_OS_CHECK` | `1` to try installing on a system other than Ubuntu 22.04+ or Debian 12+ (untested). |

The installer always generates `POSTGRES_PASSWORD` if `deploy/.env` doesn't have one.

### Cloudflare Worker (`deploy/cloudflare/wrangler.toml`)

| Variable | Use |
| --- | --- |
| `RUSTMAIL_INBOUND_URL` | `https://mail.example.com/api/inbound`. |
| `RUSTMAIL_INBOUND_SECRET` | The inbound secret; **only** via `npx wrangler secret put`. |
| `RUSTMAIL_MAX_BYTES` | Optional; maximum size the Worker accepts (25 MiB by default). |

### CLI

| Variable | Use |
| --- | --- |
| `RUSTMAIL_URL` | Server. |
| `RUSTMAIL_TOKEN` | API key; takes priority over the saved profile. |

See [CLI](cli.md#environment-variables-ci).

## rustmail subcommands

Besides `serve`, the server binary has some maintenance subcommands. They read the same environment variables, so they work on the same database:

| Subcommand | What it does |
| --- | --- |
| `rustmail` or `rustmail serve` | Starts the server (SMTP, web, API and jobs). Applies pending migrations. |
| `rustmail add-user <email> <name> <password>` | Creates a user with their mailbox, and the domain if it didn't exist. Only the **first** user of the installation is an administrator. |
| `rustmail promote <email>` / `rustmail demote <email>` | Gives or removes the administrator role of an existing user, without the web app. `demote` never removes the last active administrator. Both are recorded in the audit log. |
| `rustmail add-mailbox <email>` | Creates a mailbox (and its domain) without a user. Useful for tests: it can receive mail, but nobody can sign in to it. |
| `rustmail inbox <email>` | Lists the 50 most recent conversations of a mailbox. |
| `rustmail direct-check [--domain D]… [--hostname H] [--mx] [--no-probe] [--json]` | "Can this server send mail?": outbound port 25, PTR, blocklists, SPF, DKIM and DMARC, with the exact DNS records. Without `--domain`, all domains. Creates missing DKIM keys. The installer runs it when direct delivery is chosen. |
| `rustmail keys init [--out FILE] \| status \| rotate --new-key-file FILE \| rotate --data` | Manages the master key for encryption at rest. See [Data at rest](security.md#encryption-at-rest). |
| `rustmail backup create --out FILE.obk [--no-blobs]` | Encrypted backup: a `pg_dump` snapshot of the database plus, unless `--no-blobs`, the blobs. Runs with the server up. Needs `pg_dump`. |
| `rustmail backup restore --in FILE.obk [--key-file OLD_KEY] [--force]` | Restores a backup into `RUSTMAIL_DATABASE_URL` and `RUSTMAIL_BLOB_DIR`, with the server stopped. Needs `pg_restore`. See [Backups and upgrades](backups-and-upgrades.md). |
| `rustmail seed-demo` | Loads sample data: `demo@rustmail.local` and `laura@rustmail.local`, both with password `demo1234`, with emails, events and a meeting room. **Never in production.** |

With Docker, inside the container:

```sh
cd /opt/rustmail/deploy
docker compose exec rustmail rustmail add-user ana@example.com "Ana Smith" 'long-unique-password'
docker compose exec rustmail rustmail inbox ana@example.com
```

The password ends up in the shell history: to create users in production, prefer the web app (**Admin → Users**) or `rustmail-cli admin users add`, which prompt for it without echo. For the first administrator, use the `/setup` wizard.
