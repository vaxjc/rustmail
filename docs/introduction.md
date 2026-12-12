---
title: Introduction
description: What RustMail is, who it's for, what it can do, how it's built and the license it's distributed under.
section: empezar
order: 1
---

# Introduction

RustMail is a self-hosted suite for mail, calendar, video calls, tasks and documents for teams: you install it on a server you control, with your own domain, and your organization gets `@yourdomain` addresses, a shared calendar, meeting rooms with a waiting room, Drive and document editors, all in the same web app. It isn't a hosted service: there are no RustMail-hosted accounts, and every installation is independent. This page explains who it's for, summarizes what it can do, describes at a high level how it's built and clarifies the license. To get it running, continue with [Installation](installation.md).

## What RustMail is

RustMail is a single program (`rustmail`, written in Rust) that does three things at once:

- **Receives and sends mail**: it receives from the Internet over SMTP on port 25 (with STARTTLS) or through Cloudflare Email Routing, and sends by direct delivery signed with DKIM or through an SMTP provider.
- **Serves the web app** (React) with its apps: **Mail**, **Calendar**, **Meet**, **Tasks**, **Drive**, **Documents**, **Spreadsheets**, **Presentations** and **Vault** (PGP), plus **Admin** (`/admin`).
- **Exposes an HTTP JSON API**, the same one the web app uses, so you can automate from scripts, the [`rustmail-cli` CLI](cli.md) or an [AI assistant over MCP](mcp.md).

Your data stays on your servers: a PostgreSQL database and a directory with the original messages and files. To **send** mail to the Internet there are two options: **direct delivery** from your own server (RustMail signs with DKIM and delivers to the recipients' servers; you need port 25 open, a PTR record and an IP with a good reputation) or an external SMTP provider (Cloudflare Email Service, Amazon SES, Resend, Postmark, Mailgun, Brevo, SendGrid…) that takes care of IP reputation. See [Sending mail](sending-mail.md).

## Who it's for

- **Sales and customer support teams.** Meeting rooms have a **waiting room**: the customer joins with a link, without an account, and a salesperson decides whether to admit them, **move** them to a colleague's room or **take them to a private breakout room** to talk one-on-one. An alias like `sales@` delivers incoming mail to the whole team.
- **Small and medium organizations** that want their mail and calendar on their own infrastructure, without accounts on a third-party platform.
- **Technical teams** that want to automate mail and calendar with a simple API, a CLI or an AI assistant.

It isn't (yet) a full replacement for a commercial mail provider: there's no IMAP and no mobile apps, and direct delivery doesn't yet process asynchronous bounces or complaints. The interface is available in English (the default) and Spanish. The honest list is in the [Roadmap](roadmap.md).

## Main features

| Area | What it offers | More |
| --- | --- | --- |
| Mail | Inbox with conversations (threads), **Primary**, **Promotions** and **Notifications** tabs, colored labels, starred, archive, spam and trash; search with operators (`from:`, `is:unread`, `has:attachment`…); keyboard shortcuts; compose in multiple windows, reply, forward. | [Mail](mail.md) |
| Authenticity | SPF, DKIM and DMARC of incoming mail computed by RustMail (sender headers are never trusted). A visible warning when a message fails DMARC. | [Security](security.md) |
| Calendar | Day, week and month views; events with guests, location, color and video call; invitations by email. | [Calendar](calendar.md) |
| Meet | WebRTC video calls in the browser with a waiting room, admit or decline, move to another room, breakout rooms (take a customer to a private breakout room, send people without you, announcements to all rooms), chat and screen sharing. | [Meetings](meetings.md) |
| AI (optional) | Writing help, mail triage and alerts for what matters, daily digest, follow-ups, natural-language search and the RustMail Assistant, which asks for confirmation before any action. With Anthropic, OpenAI, OpenRouter or a local model through Ollama. | [AI](ai.md) |
| Domains and DNS | Multiple domains, live checks of MX, SPF, DKIM and DMARC, per-domain catch-all. | [Domains and DNS](domains-and-dns.md) |
| Users and aliases | Accounts with an admin role, disabling, password resets; aliases and distribution lists (`sales@` → several users). | [Administration](administration.md) |
| Sending and receiving | Direct delivery with DKIM (with IP warm-up, outbound MTA-STS and bounce notices) or an SMTP relay configured from the web app with provider templates; dedicated sending server; receiving over direct SMTP (STARTTLS, MTA-STS, TLS-RPT, DANE) or through Cloudflare; persistent queue with retries. | [Sending](sending-mail.md), [Receiving](receiving-mail.md) |
| Automation | HTTP API with API keys and scopes, OpenAPI specification, `rustmail-cli` CLI and MCP server. | [API](api-http.md), [CLI](cli.md), [MCP](mcp.md) |
| Tasks, Drive and documents | Task lists, Drive with sharing and versions, and real-time editors for Documents, Spreadsheets and Presentations. | [Architecture](architecture.md) |
| Languages | Web interface in English (default) and Spanish, with a per-user language selector. | [Getting started](getting-started.md) |
| Deployment | Installer for a VPS, Docker Compose with automatic HTTPS (Caddy), optional TURN (coturn), Cloudflare Tunnel, binary with systemd. | [Installation](installation.md) |

## How it's built

| Component | What it does |
| --- | --- |
| **SMTP server** | Listens on port 25 (2525 inside the container). Decides quickly: rejects foreign domains and nonexistent mailboxes at `RCPT TO`, stores the message on disk and queues it. It only answers `250` once the message is written and queued. |
| **Message store** | A directory on disk (`blobs/`) with the original MIME of each message, written with `fsync` and encrypted at rest. |
| **Queue and workers** | A persistent queue in the database. Workers verify SPF/DKIM/DMARC, parse the message, assign it to a thread, categorize it and store it; they also deliver outgoing mail (directly to the recipients' servers or to the relay), with retries. |
| **HTTP API and web app** | An HTTP server (axum) that serves the web app, the JSON API under `/api` and the WebSockets for real-time updates and meetings. |
| **Meetings** | The server only handles signaling; audio and video flow directly between browsers (WebRTC mesh), with STUN/TURN to traverse NAT. |
| **PostgreSQL** | Users, mailboxes, threads, messages, full-text search, calendar, rooms, settings and the queue. PostgreSQL 16 or later (19 recommended); migrations run automatically at startup. |

RustMail runs as a single process next to its PostgreSQL database. An HTTPS proxy sits in front (Caddy in the standard installation, or Cloudflare). The details are in [Architecture](architecture.md).

## License

RustMail is free software licensed under the **GNU Affero General Public License v3.0 or later** (`AGPL-3.0-or-later`); the full text is in the repository's [`LICENSE`](../LICENSE) file. If you modify RustMail and offer it to other people over a network, the AGPL (§13) requires you to offer them the source code of your version: the web app shows a "Source code" link (configurable with `RUSTMAIL_SOURCE_URL`, default <https://github.com/vaxjc/rustmail>). Third-party dependencies (Rust crates and npm packages) keep their own licenses; the most relevant ones are listed in [`THIRD_PARTY_NOTICES.md`](../THIRD_PARTY_NOTICES.md).

RustMail is an independent project. The guides explain how to use third-party services (Amazon SES, Cloudflare and others), but RustMail isn't affiliated with any of them.

## Where to go next

1. [Installation](installation.md): get RustMail running on a VPS with Docker, with Cloudflare or with systemd.
2. [Getting started](getting-started.md): setup wizard, DNS, sending server, users and your first meeting.
3. [Mail](mail.md), [Calendar](calendar.md) and [Meetings](meetings.md): everyday use.
4. [API](api-http.md), [CLI](cli.md) and [MCP](mcp.md): automation.
