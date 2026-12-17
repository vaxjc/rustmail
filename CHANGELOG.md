# Changelog

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project
follows [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.4.0] — 2026-12-17

### Added

- **Install new versions automatically**, in Admin → Overview (off by default).

### Changed

- **Update now** works on its own, with nothing to set up: RustMail backs up the database, downloads the
  release, checks it and restarts with it in a few seconds, whatever runs the container. If the new
  version doesn't start, the previous one runs again. See
  [Updating from the web app](docs/backups-and-upgrades.md#updating-from-the-web-app).

### Removed

- The deploy address and the server's update service that 0.3.0 needed for **Update now**.

## [0.3.0] — 2026-12-17

### Added

- **Update now** in Admin → Overview: backs up the database, installs the latest version and reloads
  the page when it's back. With `deploy/install.sh`, run the installer once more to set it up; with
  Forja, Portainer or another panel, paste its deploy address. RustMail gets no access to Docker. See
  [Updating from the web app](docs/backups-and-upgrades.md#updating-from-the-web-app).

## [0.2.1] — 2026-12-17

### Changed

- "Can this server send email?" takes one line with how many things need fixing; the explanations and
  the DNS records open in a dialog. With direct delivery on, it checks when the page opens.
- The direct delivery warning is no longer shown once direct delivery is in use.

### Fixed

- That check said "Not checked" instead of "Missing" when a domain's DKIM record didn't exist.

## [0.2.0] — 2026-12-16

Upgrading from 0.1.0: the database migrates by itself at startup and can't go back, so make a backup
first. See [Upgrading](docs/backups-and-upgrades.md#upgrading).

### Added

- **Connect with Cloudflare**: give permission on Cloudflare's page and RustMail sets up receiving
  and sending for the domain, with no tokens to copy. Needs an OAuth client in your Cloudflare
  account and an empty `rustmail-email` Worker, created once. The API token still works.
- **One-key setup of sending services** on the domain page: Resend (also with a *Connect* button),
  SendGrid, Mailgun, Postmark and Amazon SES. RustMail registers the domain, publishes the DNS
  records if Cloudflare is connected (or lists them), waits for verification and only then starts
  sending through the service. The pasted key isn't saved.
- The domain page says whether the domain's DNS is at Cloudflare.
- **New version notice** in **Admin → Overview**: once a day the server asks GitHub for the latest
  release and tells administrators if there's a newer one, with its release notes. It sends nothing
  about the installation and installs nothing. Turn it off there or with
  `RUSTMAIL_UPDATE_CHECK=false`.
- **Reverse DNS help**: the "Can this server send email?" check recognizes the server provider
  (Contabo, Hetzner, OVHcloud, Vultr, Linode, Hostinger, AWS) and says where its panel sets the PTR.
  It runs by itself when direct delivery is turned on, and its results are shown in the user's
  language (they were always in English). New guide:
  [Staying out of spam](docs/deliverability.md).
- **Meeting transcription and analysis** in Meet. A host starts it from the call bar with an
  analysis template; every participant, guests included, is asked for consent and only the voices
  of those who agree are transcribed, with a visible banner for everyone. Each browser uploads
  only its own microphone (cut at pauses, nothing while silent), so speakers and talk time are
  exact. The audio goes to any OpenAI-compatible speech-to-text service (OpenAI, Groq or a
  self-hosted Whisper server), configured in **Admin → AI → Meeting transcription**, and is
  deleted once transcribed.
- **Transcripts** page (`/meet/transcripts`): summary, sections, decisions, action items,
  highlights and tone written by the configured AI with a template (eight built in, plus custom
  ones per user or shared with the organization), and after the call it can be analysed again with
  other templates, each one kept so you can switch between them; the text with search; and analytics: talk time
  per person, share, who spoke when with topics, talking over time, and a per-person table with
  turns, words per minute, questions and interruptions. Action items become Tasks, the summary
  can be emailed from Mail, and it downloads as Markdown or text.
- New AI feature switch `meetings` and a monthly minutes limit per person.
- **Calendar invitations with answers.** Invitations carry an iCalendar file, so any calendar adds
  them as an event, and a personal link to answer Yes, Maybe or No without an account. Guests in
  the organization answer from the event; answers sent by other calendars (`METHOD:REPLY`) are
  applied when they pass DMARC. Changing an event sends an update to the guests, removing a guest
  or deleting the event sends a cancellation.
- **Find a time**: the event dialog shows when the guests from the organization are busy and the
  times free for everyone (`GET /api/calendar/freebusy`, only start and end).
- **Booking pages**: public links where anyone books a free time with you, with weekly hours in a
  time zone, duration, margins, minimum notice, how far ahead, a daily limit and a video call per
  booking. The person gets the invitation and a link to cancel; you get the event and a notice.
- **Contacts**, a page of its own (`/contacts`, from the apps grid and the mail sidebar): a
  personal address book with names, several addresses and phones, company, notes and favorites; **Save contact** from a conversation; import
  vCard (2.1, 3.0, 4.0) and CSV, export vCard or CSV. Saved contacts come first in the recipient
  autocomplete. API under `/api/contacts`.
- **Move conversations between Inbox tabs** (Primary, Promotions, Notifications) from **More
  actions**, optionally for every future message from the same senders; the list of senders with a
  fixed tab is in **Settings → Inbox**.
- **Advanced filter conditions**: any header by name, *is exactly*, regular expressions (linear
  time, size-limited) and *exists / doesn't exist*; filters now apply in a **manual order** (arrows
  in the list, `PUT /api/mail/filters/order`) and can stop the ones below.
- **Mail storage quotas**: a default limit for everyone and per-user limits in **Admin → Users**;
  a full mailbox answers `452 4.2.2` at `RCPT TO` (`552 5.2.2` if the message could never fit),
  and users see their usage and a notice from 90 %.
- **mbox import** (**Settings → Storage and import**): upload a mailbox file and it's imported in
  the background with progress, skipping messages already present; sent mail goes to Sent.
- **SRS for forwarding**: auto-forwarding and filters with "Forward to" rewrite the envelope sender
  with SRS0/SRS1 at the user's domain, so SPF passes at the destination; bounces of forwarded mail
  are checked (hash and age) and sent on to the original sender with an empty sender instead of
  landing in the forwarding user's mailbox. Auto-replies use `rustmail-bounces@<domain>` as their
  envelope sender.
- **Bounces, complaints and a suppression list**: delivery status notifications (RFC 3464) and ARF
  spam complaints (RFC 5965) are parsed; verified hard bounces and complaints add the address to the
  organization's suppression list, which sending checks first (web app, API, MCP, drafts, forwards
  and auto-replies). **Admin → Operations** shows the list and the latest reports and can remove
  addresses.
- **Relay retries for up to 5 days** (5 min up to every 4 h), and a non-delivery notice to the sender
  when the relay rejects a recipient (the rest of the recipients are still delivered) or the 5 days
  run out.
- **Storage cleanup**: a periodic task deletes unreferenced files in `blobs/` after a grace period,
  attachments uploaded but never sent, finished jobs and expired sessions; **Admin → Operations →
  Free space now** runs it on demand. Tunable with `RUSTMAIL_CLEANUP*`, `RUSTMAIL_JOB_RETENTION_DAYS`,
  `RUSTMAIL_UPLOAD_RETENTION_DAYS` and `RUSTMAIL_BLOB_GRACE_HOURS`.
- **`/healthz`, `/readyz` and Prometheus `/metrics`** (with `RUSTMAIL_METRICS_TOKEN` or an
  administrator's session). The Docker image's health check now uses `/healthz`.
- **Scheduled encrypted backups to a local directory** (`RUSTMAIL_BACKUP_DIR`), as an alternative
  to S3/R2.
- The DNS check knows Resend's SPF include (`include:amazonses.com`).
- **Single sign-on with OpenID Connect** (**Admin → Sign-in**): authorization code with PKCE,
  discovery and JWKS, `state` and `nonce`, the client secret encrypted at rest; accounts are linked
  by verified email in allowed domains or created on the first sign-in if the admin allows it.
  The sign-in page shows **Sign in with <provider>**, and two-step verification still applies.
- **Password recovery by email**: a recovery email in **Account settings → Security** and
  **Forgot your password?** on the sign-in page. Single-use links that last 30 minutes (only their
  hash is stored), the same answer whether or not the account exists, and resetting signs out every
  session.
- `rustmail promote <email>` and `rustmail demote <email>` to give or remove the administrator role
  from the server (never the last active administrator).
- **Audit log** (**Admin → Audit log**): every change made as an admin from the web app, API keys,
  the assistant or the command line, with filters, CSV export and configurable retention.
- **Paused sign-ins** in **Admin → Sign-in**: the IPs and accounts with recent failed attempts, when
  they resume, and **Unblock**.
- **Repeating events**: every day, week (on chosen weekdays), month (on a day number or an
  "n-th weekday") or year, with an interval, an end date or a number of occurrences, worked out by
  the server in the event's time zone so they keep their local time across daylight-saving
  changes. Changing or deleting one occurrence asks for *this event*, *this and following* or
  *all events*; invitations carry the rule, the days left out and the days changed. Find a time
  and booking pages count every occurrence.
- **Time zone per event** (IANA), sent in invitations with `TZID` and its `VTIMEZONE`.
- **Reminders** per person, by notification in the app (and the system, if allowed) or by email,
  with default reminders in the calendar settings. They're recorded before delivery, so each one
  arrives once even across restarts.
- **Several calendars**: create calendars, share them with people in the organization to see
  free/busy, see details or make changes, and hide them from the view.
- **Subscriptions** to calendars published elsewhere (`https://` or `webcal://`), read-only and
  refreshed every hour, fetched with the image proxy's protections against reaching internal
  addresses.
- **Import `.ics` files** into a calendar, updating events already imported (by `UID`).
- **Private iCal address** (`/ical/<token>.ics`) to see your calendar in other apps, which you
  can reset or turn off.
- **Rooms and equipment** that administrators add and people invite like a guest; they accept by
  themselves when free and decline when taken.
- **Team booking pages**: round robin (one free host, taking turns) or collective (every host
  free, all attend).
- **Meet: roles per room.** Each room has an owner, co-hosts (added by address or from the call)
  and members; the owner can let everyone in the organization host. Hosts can mute, remove and
  **remove and block** (also from the waiting room): blocked accounts and guest browsers can't
  come back until the owner unblocks them. Breakout rooms can be renamed from the people panel.
- **Meet: the chat stays.** The main room's chat and announcements are kept with the room for
  the days the owner chooses (30 by default, or not at all); latecomers and later calls see them.
  Breakout room chat is never stored.
- **Meet: reconnection.** A dropped connection, or a server restart, puts everyone back in the
  same place (admitted, same breakout room, same recording) without the waiting room.
- **Meet: recording to Drive.** A host records the call in their browser (everyone's video in a
  grid plus mixed audio); everyone is told and asked for consent, and whoever declines is left
  out of picture and sound. When it stops, the file is saved to the host's Drive; failed saves
  can be retried or discarded from the Meet home page.
- **Web Push notifications** (VAPID, RFC 8291) for important mail and for people waiting to join
  your rooms, even with RustMail closed. Turned on per device in **Settings → General**.
- **AI: long texts in parts.** Long conversations are summarized from per-part notes and long
  messages translated part by part, instead of being cut.
- **AI: per-user time zone** for the daily digest and dates in extracted actions, set in
  **Settings → AI** (the browser's zone is saved the first time).
- **AI: administrator settings** for how long summaries, translations and actions are cached
  (30 days by default) and how many times a failed triage is retried through the job queue.

### Changed

- Remote images in emails are now **blocked by default** until you press **Show images** or
  **Always show from this sender** (users who already chose an option keep it).
- Filters apply in their list order instead of creation order (existing filters keep their order).
- The sign-in attempt limit is now a sliding window stored in PostgreSQL, one row per failure
  (10 per account and 50 per IP in 15 minutes), shared by every server process.
- Stricter security headers: `Cross-Origin-Opener-Policy: same-origin` on the app's pages,
  `X-Permitted-Cross-Domain-Policies: none`, `Origin-Agent-Cluster` and, over HTTPS,
  `upgrade-insecure-requests` in the app's CSP.
- Single sign-on settings, the recovery email and the audit log retention are web only: API keys
  can't change them.
- The assistant's "one reply at a time per conversation" lock is a PostgreSQL advisory lock, so it
  holds across several RustMail processes.
- Triage failures caused by the AI provider are retried with backoff instead of being left
  untriaged at once.
- Signed-in users who aren't the owner or a co-host join existing rooms as hosts (rooms created
  before this version keep "everyone in the organization hosts"); new rooms only make the owner
  and co-hosts hosts.

### Fixed

- Cloudflare setup for a mail domain below its zone (`mail.example.com` in `example.com`): it set
  the catch-all rule of the whole zone, which doesn't cover subdomains. It now creates one rule per
  address, keeps them up to date and leaves the zone's own mail alone.
- Cloudflare setup extends an existing SPF record instead of only warning about it.

## [0.1.0] — 2026-12-11

First public release of **RustMail**: a self-hosted suite with Mail, Calendar, Meet, Tasks, Drive,
Documents, Spreadsheets, Presentations and Vault (PGP), which each organization installs on its own
server with its own domain.

### Added

- **PostgreSQL** (16+, 19 recommended) as the database. Configure it with `RUSTMAIL_DATABASE_URL`
  (`postgres://…`) and `RUSTMAIL_DATABASE_MAX_CONNECTIONS` (default 16); migrations run at startup.
  Docker Compose ships a `postgres:19` service (`POSTGRES_PASSWORD`, generated by `deploy/install.sh`).
- Full-text search on PostgreSQL (`tsvector` with the `simple` configuration plus `unaccent`):
  accent- and case-insensitive, prefix match on the last word, no stemming. Chinese and Japanese
  text is indexed character by character, so a word inside a sentence is found too.
- **Web interface in nine languages:** English (default), Spanish, German, French, Portuguese
  (Brazil), Italian, Dutch, Polish and Simplified Chinese. Each user picks one in Account settings
  or on the sign-in page, and the browser's language is used on the first visit. English and
  Spanish are built in; the others are downloaded only when chosen. Dates, numbers, currencies and
  the templates of Documents, Spreadsheets and Presentations follow the language. The seven new
  languages are machine translations: corrections from native speakers are welcome.
- **One-command install:** `curl -fsSL https://raw.githubusercontent.com/vaxjc/rustmail/main/deploy/install.sh | sudo bash`.
  The installer downloads a prebuilt image (`ghcr.io/vaxjc/rustmail`, published by the "Release
  image" workflow for amd64 and arm64) instead of compiling on the server, so 1 GiB of RAM is
  enough; it falls back to building, with temporary swap, when the image isn't available. Running
  it again updates RustMail and keeps the answers and the data.
- Installer option to publish the web interface through **Cloudflare Tunnel** (`RUSTMAIL_WEB=tunnel`),
  for servers without a public IP; receiving mode is chosen from a menu and remembered.
- **Notifications** inbox tab next to Primary and Promotions, for automated and transactional mail
  (receipts, order confirmations, security alerts, sign-in codes, service notifications).
- "Automatic" time format (the new default): 12-hour clock in English, 24-hour in Spanish.
- Profile photos for users (set by the user or by an admin), re-encoded on the server to strip metadata.
- Signature images and HTML signatures: paste or import HTML (sanitized on save); images are
  embedded in the sent message instead of being linked.
- AI model picker that lists the models available from the configured provider, with manual entry
  as a fallback.
- License **AGPL-3.0-or-later** (`LICENSE`), `THIRD_PARTY_NOTICES.md` and a "Source code" link in
  the web app (configurable with `RUSTMAIL_SOURCE_URL`), as required by AGPL §13.
- GitHub CI (with a PostgreSQL service), issue and pull request templates, Dependabot,
  `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md` and `SECURITY.md`.

### Changed

- Built on current releases (December 2026): Rust 1.100, Node.js 26 LTS for the web build, Debian 13
  (trixie) for the image, PostgreSQL 19 in Docker Compose (16 or later still supported), React 19,
  React Router 7, TypeScript 7 and Vite 8. Encrypted data keeps the same format; a test pins it.
- Encrypted backups (`rustmail backup create|restore`, scheduled backups to S3/R2) now embed a
  `pg_dump` custom-format dump and restore it with `pg_restore`. The PostgreSQL client tools are
  found through `RUSTMAIL_PG_BIN_DIR` or `PATH`; the Docker image includes them.
- Documentation translated to English, with English file names under `docs/`.
- Server messages, emails sent by the server, the CLI, the API reference and code comments are in
  English. The backup flag is now `--no-blobs` (`--sin-blobs` still works).
- The AI features answer in the language of the email or the request instead of always in Spanish.
- New spreadsheets and templates use the interface language's number, currency and date formats.

- **New name: RustMail** (formerly "Órbita"; internally the `mailcore` crate). Code at
  <https://github.com/vaxjc/rustmail>.
  - Binaries: server `rustmail` (formerly `mailcore`) and CLI `rustmail-cli` (formerly `orbita`).
  - Environment variables `RUSTMAIL_*` (formerly `ORBITA_*` and `MAILCORE_*`).
  - Default master key file `rustmail-master.key` (formerly `orbita-master.key`).
  - Deployment: systemd unit `rustmail.service`; Docker Compose service and volumes `rustmail`,
    `rustmail-data`, `rustmail-keys`; paths `/opt/rustmail`, `/etc/rustmail`, `/var/lib/rustmail`;
    Cloudflare Worker `rustmail-email`.
  - Custom headers `X-RustMail-*` (formerly `X-Orbita-*`), OpenAPI extension `x-rustmail-scope`,
    MIME types `application/vnd.rustmail.*` and snapshot format `rustmail.office/1`.
  - Visual identity: hexagonal logo and rust/ember palette.
  - AI: "RustMail Assistant".

### Fixed

- The job queue could hand the same job to two workers at once; claiming now uses
  `FOR UPDATE SKIP LOCKED`.
- The installer no longer warns that inbound STARTTLS is missing (it is supported).
- On narrow phones the search button overlapped the assistant button in the top bar; the logo now
  shows only its mark below 440 px.

### Removed

- SQLite, including optional whole-database encryption with SQLCipher (`rustmail-cli db encrypt`)
  and the Litestream setup. Encryption at rest of messages, attachments, Drive files and secrets is
  unchanged; put the PostgreSQL data on an encrypted volume. Backups made by SQLite-based
  versions cannot be restored by this version.

### Compatibility with "Órbita" installs

The following is still accepted (with a notice in the log):

- `ORBITA_X` and `MAILCORE_X` variables when `RUSTMAIL_X` is not set (server, CLI, installer and
  Cloudflare Worker).
- `orbita-master.key` when `rustmail-master.key` doesn't exist in the same folder. **A new master key
  is never generated if the old one exists.**
- CLI configuration in `~/.config/orbita/config.json` when the `rustmail` one doesn't exist.
- `orbita.office/1` snapshots, presentations marked `orbita-slides`, the `orbita` theme, `orbita:`
  markers in exported `.pptx`, `data-orbita-*` markers in drafts and the `X-Orbita-Forwarded-For`
  header used to stop forwarding loops.
- `orbita.*` browser preferences (copied to `rustmail.*` when the web app opens).
- **Unchanged encryption formats**: the `ORBENC01` header, `enc:v1` values, internal derivation
  labels (`orbita-dek-v1`, `orbita-blob-v1`, `orbita-protegido-*-v1`, `orbita-boveda-*-v1`…) and the
  Vault's local store (`orbita-boveda`) keep their names: they are part of the on-disk format and
  renaming them would make existing data unreadable.

[0.4.0]: https://github.com/vaxjc/rustmail/releases/tag/v0.4.0
[0.3.0]: https://github.com/vaxjc/rustmail/releases/tag/v0.3.0
[0.2.1]: https://github.com/vaxjc/rustmail/releases/tag/v0.2.1
[0.2.0]: https://github.com/vaxjc/rustmail/releases/tag/v0.2.0
[0.1.0]: https://github.com/vaxjc/rustmail/releases/tag/v0.1.0
