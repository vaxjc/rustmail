# RustMail documentation

RustMail is a self-hosted, open-source (AGPL-3.0-or-later) suite for mail, calendar, meetings, tasks, Drive, documents, spreadsheets, presentations and a PGP vault that you install on your own server with your own domain. Source code: <https://github.com/vaxjc/rustmail>. This documentation is for the people who use it, run it and develop it. If you're new, start with the [Introduction](introduction.md) and [Installation](installation.md).

## Get started

- [Introduction](introduction.md): what RustMail is, who it's for, what it does and what it doesn't.
- [Installation](installation.md): requirements and installing with the installer, Docker Compose or systemd, with or without Cloudflare.
- [Getting started](getting-started.md): setup wizard, DNS, sending server, users and your first meeting.

## Use

- [Mail](mail.md): folders, conversations, inbox tabs, labels, snooze, search, shortcuts, compose with attachments, signatures, templates and scheduled sending, filters, blocking, forwarding and auto-reply.
- [Calendar](calendar.md): views, events, guests and invitations with video calls.
- [Meetings](meetings.md): rooms, waiting room, moving people, breakout rooms and requirements.
- [AI](ai.md): writing help, triage and alerts, daily digest, follow-ups, AI search, cleanup, RustMail Assistant, providers, privacy and quotas.

## Administer

- [Administration](administration.md): the Admin panel, users and roles, passwords and the queue.
- [Domains and DNS](domains-and-dns.md): MX, SPF, DKIM, DMARC, live checks, catch-all and aliases.
- [Sending mail](sending-mail.md): direct delivery with DKIM from your server or through providers (Cloudflare Email Service, Amazon SES…), dedicated sending server, testing and retries.
- [Staying out of spam](deliverability.md): reverse DNS (PTR) at each server provider, a checklist for sending from your own server and how to find out why a message goes to spam.
- [Receiving mail](receiving-mail.md): direct SMTP (with STARTTLS, MTA-STS, TLS-RPT and DANE) or Cloudflare Email Routing, automatic setup with Cloudflare, limits and the inbound secret.

## Automate

- [API](api-http.md): API keys, scopes, errors, limits and curl examples.
- [CLI](cli.md): the `rustmail-cli` tool for the terminal and CI.
- [MCP server](mcp.md): connecting AI assistants to mail, calendar and meetings.

## Operate

- [Security](security.md): sessions, passwords, keys, inbound mail and a production checklist.
- [Backups and upgrades](backups-and-upgrades.md): encrypted backups, PostgreSQL dumps, restoring and upgrading.
- [Troubleshooting](troubleshooting.md): diagnosing the most common problems.

## Reference

- [Configuration](configuration.md): environment variables, settings in the web interface and `rustmail` subcommands.
- [Architecture](architecture.md): components, the path of a message, the queue and the database schema.
- [Development](development.md): running locally, tests, building and contribution guidelines.
- [Roadmap](roadmap.md): what RustMail doesn't do yet.

## Working contracts

Technical documents the team uses as a contract between the server, the web app and the tools. For reading, the pages above are more complete and up to date.

- [`API.md`](API.md): contract for the mail, calendar, meetings and WebSocket API.
- [`ADMIN_API.md`](ADMIN_API.md): contract for the setup, account and admin API.
- [`AUTOMATION_CONTRACT.md`](AUTOMATION_CONTRACT.md): API keys, MCP and CLI.
- [`drive-internals.md`](drive-internals.md): Drive's data model, permissions and internal Rust API.
- [`office-internals.md`](office-internals.md): the shared editor layer (real-time collaboration, versions, comments) behind Documents, Spreadsheets and Presentations.
- [`DEPLOY.md`](DEPLOY.md): the original single-document deployment guide.
- [`openapi.json`](openapi.json): OpenAPI 3.1 specification, served at `/api/openapi.json`.
