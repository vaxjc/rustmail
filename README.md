<div align="center">

<a href="https://rustmail.co">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/readme/hero-en-dark.svg">
    <img alt="RustMail — Your mail. Your server. Your domain." src="assets/readme/hero-en-light.svg" width="100%">
  </picture>
</a>

<p>
  <a href="LICENSE"><img alt="License: AGPL-3.0" src="https://img.shields.io/badge/license-AGPL--3.0-E8572A?style=flat-square"></a>
  <a href="https://github.com/vaxjc/rustmail/actions"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/vaxjc/rustmail/ci.yml?branch=main&style=flat-square&label=CI"></a>
  <img alt="Rust 2024" src="https://img.shields.io/badge/rust-2024_edition-14161B?style=flat-square&logo=rust">
  <img alt="Self-hosted" src="https://img.shields.io/badge/self--hosted-yes-16A34A?style=flat-square">
  <img alt="Single binary" src="https://img.shields.io/badge/deploy-single_binary-2563EB?style=flat-square">
</p>

**An open-source, self-hosted workspace — mail, calendar, meetings, drive and office editors — in one Rust binary.**<br>
Install it on your own server, point your own domain at it, and own every byte.

[**Website**](https://rustmail.co) · [**Install**](#-install-in-5-minutes) · [**Docs**](docs/README.md) · [**API**](docs/api-http.md) · [**Security**](docs/seguridad.md) · [**Español**](README.es.md)

</div>

<br>

> [!NOTE]
> **RustMail is software, not a mail provider.** There are no `@rustmail.co` mailboxes. You run it on your server, with your domain (`you@yourcompany.com`), and your data never leaves your infrastructure. The interface is currently in **Spanish**; English is on the [roadmap](docs/hoja-de-ruta.md).

<br>

<p align="center">
  <img alt="RustMail inbox" src="assets/readme/screenshots/mail.png" width="100%">
</p>

## ✦ Why RustMail

<table>
<tr>
<td width="33%" valign="top">

### 🦀 One binary, zero sprawl
A single Rust process speaks SMTP, HTTP, WebSocket and WebRTC signalling. SQLite for data, local disk or S3/R2/MinIO for files. No Postfix + Dovecot + Nextcloud + Collabora stack to babysit.

</td>
<td width="33%" valign="top">

### 🔐 Private by construction
Encryption at rest with a key you hold, an optional zero-access PGP vault, tracker-blocking image proxy, MTA-STS + DANE, passkeys and 2FA. Hardened against the bug classes that hit mature webmail.

</td>
<td width="33%" valign="top">

### 🧩 A whole workspace
Mail, calendar, meetings, tasks, drive and collaborative documents, spreadsheets and presentations — real-time, with comments and version history, importing and exporting Office formats.

</td>
</tr>
</table>

## ✦ What's inside

<table>
<tr>
<td width="72" align="center"><img src="assets/readme/icons/mail.svg" width="48" alt=""></td>
<td><b>Mail</b> — conversations, Primary/Promotions, nested labels, snooze, search operators (<code>from:</code> <code>has:attachment</code> <code>after:</code>), keyboard shortcuts, templates, scheduled send and undo, filters, auto-reply, SPF/DKIM/DMARC verdicts, password-protected and expiring messages, hidden aliases.</td>
</tr>
<tr>
<td align="center"><img src="assets/readme/icons/calendar.svg" width="48" alt=""></td>
<td><b>Calendar</b> — day, week and month views, internal and external guests, email invitations with a meeting link, tasks shown alongside events.</td>
</tr>
<tr>
<td align="center"><img src="assets/readme/icons/meet.svg" width="48" alt=""></td>
<td><b>Meetings</b> — WebRTC in the browser, waiting room, breakout rooms, move guests between rooms, broadcast to every room. Bring your own TURN.</td>
</tr>
<tr>
<td align="center"><img src="assets/readme/icons/tasks.svg" width="48" alt=""></td>
<td><b>Tasks</b> — lists, due dates and reminders; turn any email into a task in one click.</td>
</tr>
<tr>
<td align="center"><img src="assets/readme/icons/drive.svg" width="48" alt=""></td>
<td><b>Drive</b> — folders, sharing with roles and public links, versions, quotas, previews; storage on disk or any S3-compatible bucket.</td>
</tr>
<tr>
<td align="center"><img src="assets/readme/icons/documents.svg" width="48" alt=""></td>
<td><b>Documents</b> — paged editor with live co-editing, cursors, comments with @mentions, suggestion mode, table of contents, footnotes. Import/export <code>.docx</code>, Markdown, HTML, PDF.</td>
</tr>
<tr>
<td align="center"><img src="assets/readme/icons/sheets.svg" width="48" alt=""></td>
<td><b>Spreadsheets</b> — canvas grid tested past one million rows, 213 functions (typed in Spanish or English), charts, conditional formatting, validation, filters. Import/export <code>.xlsx</code> and CSV.</td>
</tr>
<tr>
<td align="center"><img src="assets/readme/icons/slides.svg" width="48" alt=""></td>
<td><b>Presentations</b> — themes, layouts, shapes, tables, charts, transitions, presenter view with notes and timer. Import/export <code>.pptx</code>.</td>
</tr>
<tr>
<td align="center"><img src="assets/readme/icons/vault.svg" width="48" alt=""></td>
<td><b>PGP vault</b> — opt-in zero-access mailboxes: mail is encrypted to your key on arrival, decrypted only in your browser. 24-word recovery phrase, WKD key publishing, PGP/MIME interop with GnuPG.</td>
</tr>
<tr>
<td align="center"><img src="assets/readme/icons/ai.svg" width="48" alt=""></td>
<td><b>Optional AI</b> — writing help, triage and priority alerts, daily digest, follow-ups, natural-language search and an assistant that asks before acting. Claude, OpenAI, OpenRouter or local models with Ollama — off until you add a key.</td>
</tr>
<tr>
<td align="center"><img src="assets/readme/icons/api.svg" width="48" alt=""></td>
<td><b>Automation</b> — 343 documented REST endpoints (<a href="docs/openapi.json">OpenAPI 3.1</a>), scoped API keys, the <code>rustmail-cli</code> command line and a 74-tool <a href="docs/mcp.md">MCP server</a> for AI agents.</td>
</tr>
</table>

## ✦ Screenshots

<table>
<tr>
<td width="50%"><img alt="Calendar" src="assets/readme/screenshots/calendar.png"><p align="center"><sub><b>Calendar</b></sub></p></td>
<td width="50%"><img alt="Documents" src="assets/readme/screenshots/documents.png"><p align="center"><sub><b>Documents</b></sub></p></td>
</tr>
<tr>
<td width="50%"><img alt="Spreadsheets" src="assets/readme/screenshots/sheets.png"><p align="center"><sub><b>Spreadsheets</b></sub></p></td>
<td width="50%"><img alt="Presentations" src="assets/readme/screenshots/slides.png"><p align="center"><sub><b>Presentations</b></sub></p></td>
</tr>
<tr>
<td width="50%"><img alt="Drive" src="assets/readme/screenshots/drive.png"><p align="center"><sub><b>Drive</b></sub></p></td>
<td width="50%"><img alt="Administration" src="assets/readme/screenshots/admin.png"><p align="center"><sub><b>Administration</b></sub></p></td>
</tr>
</table>

## ✦ Install in 5 minutes

**You need:** a Linux server (1 vCPU / 1 GiB RAM to run, ~2 GiB to build), a domain whose DNS you control, and ports 80/443 open. Port 25 inbound only if you receive mail directly — otherwise use Cloudflare Email Routing.

```sh
# Ubuntu 22.04+ / Debian 12+, as root
apt-get update && apt-get install -y git
git clone https://github.com/vaxjc/rustmail /opt/rustmail
cd /opt/rustmail && bash deploy/install.sh
```

The installer checks your system, installs Docker if needed, asks for your domain and how mail should flow in and out, writes `deploy/.env`, gets TLS certificates through Caddy and prints the exact DNS records to create. It is idempotent — run it again any time.

<details>
<summary><b>Other ways to run it</b></summary>

<br>

| Method | When | Guide |
| --- | --- | --- |
| **Installer** (above) | A fresh VPS | [Install](docs/instalacion.md) |
| **Docker Compose** by hand | You already run Docker | [Install → Docker Compose](docs/instalacion.md) |
| **Binary + systemd** | No containers | [Deploy guide](docs/DEPLOY.md) |
| **Cloudflare** | Port 25 blocked, or you want Email Routing + Tunnel | [Mail reception](docs/recepcion-de-correo.md) |
| **Local dev** | Try it on your laptop | [Development](docs/desarrollo.md) |

</details>

<details>
<summary><b>How outgoing mail is delivered</b></summary>

<br>

Pick one during install and change it later in **Administración → Envío y recepción**:

- **Direct delivery** from your server, with DKIM signing and a built-in readiness check (port 25, PTR, SPF, DMARC).
- **Amazon SES**, **Cloudflare Email Service**, **ZeptoMail** or **any SMTP relay**.
- A **dedicated RustMail sending server** shared by several installs.

See [Sending mail](docs/envio-de-correo.md).

</details>

## ✦ Architecture

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/architecture-en-dark.svg">
  <img alt="RustMail architecture" src="assets/readme/architecture-en-light.svg" width="100%">
</picture>

| Layer | Technology |
| --- | --- |
| Server | Rust 2024 · axum · tokio · sqlx/SQLite · rustls · lettre · mail-auth · yrs |
| Web | React 18 · TypeScript · Vite · TipTap · Yjs · openpgp.js |
| Files | Local disk or S3 / Cloudflare R2 / MinIO (own SigV4 client), streamed and encrypted |
| Real time | WebSocket (y-sync for editors), WebRTC for meetings |
| Backups | Litestream for SQLite, encrypted `.obk` archives to S3/R2 |

More in [Architecture](docs/arquitectura.md).

## ✦ Security

<img align="right" src="assets/readme/icons/shield.svg" width="56" alt="">

Security is a first-class feature, not an add-on. Highlights:

- **Encryption at rest** — files and secrets sealed with XChaCha20-Poly1305 under a master key you hold (env, file or KMS); optional full-database SQLCipher; encrypted backups.
- **Zero-access PGP vault** — the server stores only ciphertext for vault users; keys are unlocked in the browser.
- **Transport** — STARTTLS with automatic ACME certificates, MTA-STS, TLS-RPT and DANE for inbound mail.
- **Accounts** — passkeys (WebAuthn), TOTP 2FA, recovery codes, trusted devices, org-wide 2FA policy, session management and security event log.
- **Mail hygiene** — sanitized HTML in a sandboxed iframe with a strict CSP, signed image proxy with SSRF protection, tracker and link-parameter stripping, lookalike-domain and display-name spoofing warnings, attachment type sniffing.
- **Hardening** — CSRF origin checks, trusted proxy/host lists, header-injection guards, per-user send limits, an 18-message hostile email corpus and a route audit in CI.

Read the full model, including what is **not** protected, in [Security](docs/seguridad.md). Found a vulnerability? Please follow [SECURITY.md](SECURITY.md).

## ✦ For developers

```sh
git clone https://github.com/vaxjc/rustmail && cd rustmail
cd web && npm ci && npm run build && cd ..
./scripts/dev.sh            # http://localhost:8090 · demo@rustmail.local / demo1234
cargo test                  # 300+ integration and unit tests
```

- [Development guide](docs/desarrollo.md) · [HTTP API](docs/api-http.md) · [OpenAPI](docs/openapi.json) · [CLI](docs/cli.md) · [MCP](docs/mcp.md)
- Office internals: [Drive](docs/drive-internals.md) · [Collaborative editors](docs/office-internals.md)

## ✦ Roadmap

English interface · IMAP/JMAP access for desktop clients · server-side formula engine for spreadsheets · `.odt/.ods/.odp` · mobile apps. See the full [roadmap](docs/hoja-de-ruta.md).

## ✦ Contributing

Issues and pull requests are welcome — start with [CONTRIBUTING.md](CONTRIBUTING.md) and our [Code of Conduct](CODE_OF_CONDUCT.md).
## ✦ License

RustMail is free software under the [GNU Affero General Public License v3.0 or later](LICENSE). If you run a modified version as a network service, you must offer its source to your users — the web app includes a "Source code" link for this. Third-party licences are listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

<br>

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/wordmark-dark.svg">
    <img alt="RustMail" src="assets/brand/wordmark-light.svg" width="220">
  </picture>
  <br>
  <sub>Built in Rust. Owned by you. · <a href="https://rustmail.co">rustmail.co</a></sub>
  <br><br>
  <sub>RustMail is an independent project and is not affiliated with or endorsed by the Rust Foundation.</sub>
</div>
