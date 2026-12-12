---
title: Architecture
description: How RustMail is built inside, with its components, the path of incoming and outgoing mail, the queue, storage, real time, meetings and the PostgreSQL database schema.
section: referencia
order: 2
---

# Architecture

RustMail is **a single process** (`rustmail`, written in Rust) that contains the inbound SMTP server, the HTTP API and web app, the queue workers and the real-time channels, plus a React web app compiled to static files. It stores its data in **a PostgreSQL database** and **a blob store** (a directory on disk, and optionally S3/R2 for Drive). This page explains how the pieces fit together, the path a message takes, how the queue works, what is stored where and what each table holds. To contribute, see [Development](development.md).

## Overview

```mermaid
flowchart LR
  subgraph Internet
    MTA[Mail servers]
    CF[Cloudflare Email Routing + Worker]
    NAV[Browsers]
    CLI[CLI / scripts / MCP assistants]
    RELAY[Sending provider<br/>SES, Cloudflare Email Service…]
  end

  subgraph rustmail["rustmail (one process)"]
    SMTP[Inbound SMTP<br/>:2525]
    HTTP[API + web<br/>axum :8080]
    MCP[/mcp]
    WS[WebSocket<br/>/api/ws, /api/meet/ws]
    Q[(jobs queue)]
    W[Workers<br/>ingest / outbound]
    BUS[Event bus]
  end

  DB[(PostgreSQL)]
  BLOB[(blobs/YYYY/MM/DD)]

  MTA -->|SMTP| SMTP
  CF -->|POST /api/inbound| HTTP
  NAV --> HTTP
  NAV <--> WS
  CLI -->|Bearer obk_| HTTP
  CLI -->|Bearer obk_| MCP
  MCP --> HTTP
  SMTP --> BLOB
  SMTP --> Q
  HTTP --> BLOB
  HTTP --> Q
  HTTP --> DB
  Q --> W
  W --> DB
  W --> BLOB
  W -->|SMTP TLS| RELAY
  W --> BUS
  HTTP --> BUS
  BUS --> WS
```

In front there is usually Caddy (HTTPS, HTTP/3) or Cloudflare Tunnel; SMTP is published directly on port 25. Optionally, coturn for TURN. With Docker Compose, PostgreSQL runs as the `postgres` service, reachable only inside the Compose network.

## Components

| Module | File | Responsibility |
| --- | --- | --- |
| Database | `src/db.rs` | PostgreSQL connection pool (`RUSTMAIL_DATABASE_MAX_CONNECTIONS`, 16 by default) and migrations at startup. |
| SMTP | `src/smtp/` | RustMail's own inbound SMTP server on tokio: checks recipients at `RCPT TO`, applies limits, stores the message and queues it. STARTTLS and implicit TLS with `tokio-rustls`; no AUTH on port 25. |
| Inbound encryption | `src/mail_tls/` | MX certificate (reloadable PEM files or ACME with `instant-acme`), per-domain MTA-STS policy, TLS-RPT reports and TLSA for DANE. |
| Directory | `src/directory.rs` | Domains, mailboxes, aliases and catch-all; decides whether an address is accepted and in which mailboxes. |
| Blob store | `src/blob.rs`, `src/blob/s3.rs` | `BlobStore` with two adapters: local disk (MIME written with `fsync` to `blobs/YYYY/MM/DD/<id>`) and S3-compatible object storage (used by Drive). |
| Encryption at rest | `src/crypto/` | Master key, data keys, encrypted secrets and blobs, encrypted backups (see [Security](security.md#encryption-at-rest)). |
| Queue | `src/queue.rs` | Persistent queue in the `jobs` table, claimed with a lease, with retries and a `dead` state. |
| Ingest | `src/ingest.rs` | Parses the MIME (`mail-parser`), computes SPF/DKIM/DMARC (`mail-auth`), groups into conversations, classifies and delivers to each mailbox. |
| Threading | `src/threading.rs` | `In-Reply-To`/`References`, or normalised subject within 7 days if the sender already takes part. |
| Classification | `src/category.rs` | Primary, Promotions or Notifications from headers and the sender address (unsubscribe and campaign headers for Promotions; automated, transactional mail such as receipts, security alerts and sign-in codes for Notifications). |
| Sanitising | `src/sanitize.rs` | HTML cleaning with `ammonia`. |
| Search | `src/search.rs` | Turns search operators into SQL predicates plus a full-text query on `messages.search_vector`. |
| Sending | `src/send.rs`, `src/direct_send/` | Builds the message (`lettre`), stores it in Sent, delivers locally to the organisation's mailboxes and queues external recipients for the relay or for direct delivery. |
| Calendar | `src/calendar.rs` | Events, guests and email invitations. |
| Meetings | `src/meet.rs`, `src/api/meet.rs` | Rooms, in-memory live state, waiting room, breakout rooms and WebRTC signalling. |
| Drive and office | `src/drive/`, `src/office/`, `src/sheets/`, `src/slides/` | Files, sharing and versions; collaborative Documents, Spreadsheets and Presentations. |
| Vault | `src/vault/` | End-to-end encrypted mailbox and OpenPGP (WKD, key discovery). |
| Users and sessions | `src/users.rs`, `src/auth.rs`, `src/security.rs` | Argon2id, sessions with a hashed token, two-step verification and passkeys. |
| API keys | `src/apikeys.rs` | Creation, hashing, scopes, expiry and request limit. |
| DNS | `src/dns.rs` | Live check of MX, SPF, DKIM and DMARC. |
| Settings | `src/settings.rs` | Relay, inbound mode, inbound secret, ICE servers and other settings saved from the web app. |
| API | `src/api/` | axum routes, one file per area (`auth`, `account`, `mail`, `calendar`, `meet`, `drive`, `admin`, `inbound`, `ws`, `mcp`…). |
| CLI | `src/bin/rustmail-cli/` | Command-line client over the API, plus local commands (`keys`, `backup`). |
| Web | `web/src/` | React 19 + TypeScript 7 + Vite 8: one folder per app (`mail`, `calendar`, `meet`, `tasks`, `drive`, `admin`, `account`, `setup`, `developers`…). |

## Path of an incoming message

1. **SMTP** (or `POST /api/inbound` from the Cloudflare Worker) receives the message. At `RCPT TO` it checks the directory: exact mailbox → alias → catch-all → `550` rejection.
2. After `DATA`, the whole message is written to `blobs/` with `fsync` and an `inbound` job is created in the queue **before** answering `250`. If the process dies afterwards, the job is still in the database.
3. A **worker** claims the job and processes it: parses the MIME, verifies SPF/DKIM/DMARC against DNS (if `RUSTMAIL_VERIFY_AUTH=true`), and for each destination mailbox finds or creates the conversation, inserts the message (idempotent: a retry never duplicates it; the full-text index is a generated column, so it is updated in the same insert), classifies it and records the change.
4. It publishes `mail_changed` on the **event bus**; the WebSockets of the affected users notify the browser, which fetches the data again.

HTML is not stored sanitised: it is sanitised every time it is served, so an improvement to the sanitiser also applies to old mail.

## Path of an outgoing message

1. `POST /api/mail/send` validates the recipients (100 at most) and builds the message.
2. It stores it in `blobs/` and in the sender's **Sent** folder.
3. Recipients on **the organisation's own domains** are delivered locally through an ingest job, without going over the Internet. If any of them doesn't exist, the whole send fails.
4. **External** recipients are grouped into an `outbound` job. A worker hands it to the configured **relay** over SMTP with TLS or STARTTLS, or, with direct delivery, to the direct delivery queue, which signs with DKIM and delivers to the recipients' MX servers. See [Sending mail](sending-mail.md).

## The queue

| Aspect | Value |
| --- | --- |
| Storage | The `jobs` table in PostgreSQL. |
| Guarantee | At least once; jobs are idempotent. |
| Claiming | A single atomic `UPDATE … RETURNING` sets `locked_until` (a 5-minute lease). If the worker dies, another one picks the job up when the lease expires. |
| Retries | Up to 8 attempts with a `2^n`-second wait (1 hour at most). After that, the `dead` state, visible in **Admin → Queue** and retryable by hand. |
| Parallelism | `RUSTMAIL_WORKERS` workers (4 by default). |
| Cleanup | Finished (`done`) jobs stay in the table. |

## Storage

- **PostgreSQL** (16 or later, 19 recommended), through a connection pool. The migrations in `migrations/` are embedded in the binary and applied at startup (`sqlx migrate`); they only go forward. The database needs ICU support and the `unaccent` extension (see [Database schema](#database-schema)).
- **Blobs**: one file per message, with the exact MIME received or sent, encrypted at rest. Attachments are extracted from it when downloaded. A periodic cleanup deletes the ones nothing refers to anymore (see [Disk space](backups-and-upgrades.md#disk-space)).
- **Memory**: the state of meetings in progress (participants, waiting room, breakout rooms, move permissions) and the per-key request counters. Lost on restart.

## Real time

- `/api/ws` (with a session): the server sends `mail_changed` and `calendar_changed`; the web app fetches the data again. There is no incremental sync: the `changes` table records every change per mailbox, intended for a future JMAP or IMAP.
- `/api/meet/ws/<code>`: meeting signalling (see [`docs/API.md`](API.md) for the messages).

## Meetings

Calls are **mesh WebRTC**: each browser opens a connection with every other participant in its space (main room or breakout room). The server only does **signalling**: it forwards offers, answers and ICE candidates, and decides who is in which space and who waits in the waiting room. Audio and video never go through it (except, encrypted, through TURN if needed). That's why quality depends on the participants' devices and connections, and the practical size of a call is about 6 to 8 people with cameras on.

## Request authentication

```mermaid
flowchart TD
  R[Request to /api] --> O{Changes data and carries an Origin<br/>different from Host?}
  O -->|yes| F403[403 origin not allowed]
  O -->|no| B{Authorization: Bearer obk_?}
  B -->|yes| K[Key: valid, not expired,<br/>owner active, 120/min limit]
  K --> S{Web-only route?}
  S -->|yes| W403[403 web only]
  S -->|no| A{Enough scope?}
  A -->|no| A403[403 scope]
  A -->|yes| H[Handler as the owner]
  B -->|no| C{Valid sid cookie?}
  C -->|yes| H
  C -->|no| U401[401]
```

## Database schema

Conventions: timestamps are Unix seconds in `BIGINT` columns, flags are `BOOLEAN`, and identifiers are prefixed text (`usr_…`, `msg_…`). Case-insensitive text (addresses, emails, domain names) uses the `nocase` collation, a nondeterministic ICU collation created by the first migration, so the PostgreSQL server must be built with ICU (the official images and distribution packages are).

**Full-text search.** `messages.search_vector` is a generated, stored `tsvector` column over the subject, sender, recipients and text body, with a GIN index. It uses the `rustmail_search` text search configuration: PostgreSQL's `simple` configuration plus the `unaccent` extension, so search ignores accents and case and doesn't stem words (mail is multilingual). Punctuation splits words, so `ana@example.com` is indexed as separate words. In a query, the words of a term must appear in order and the last word matches as a prefix. The first migration runs `CREATE EXTENSION IF NOT EXISTS unaccent`, so the database role needs permission to create it, or it must be installed beforehand.

The main tables:

| Table | Contents |
| --- | --- |
| `domains` | Accepted domains, with an optional catch-all. |
| `mailboxes` | Addresses that receive mail, one per user (or standalone ones created with `add-mailbox`). |
| `threads` | Conversations per mailbox, denormalised (normalised subject, snippet, counters, last date) so they can be listed without scanning messages. |
| `messages` | Each message: main headers, text and HTML body, folder, category, read, starred, SPF/DKIM/DMARC results, `blob_key` and the `search_vector` index. The MIME lives in the blob store. |
| `thread_participants` | Addresses taking part in each conversation (for grouping by subject). |
| `changes` | Change log per mailbox (`modseq`), the basis for a future sync protocol. |
| `jobs` | Persistent job queue with leases (`locked_until`), attempts and status. |
| `users` | Accounts: email, name, Argon2id hash, mailbox, role, status and last sign-in. |
| `sessions` | SHA-256 of the token, user, expiry. |
| `labels`, `thread_labels` | Per-user labels and their assignment to conversations. |
| `events`, `event_attendees` | Calendar events and their guests with status. |
| `meet_rooms` | Rooms: code, name, owner, waiting room. |
| `aliases`, `alias_targets` | Aliases and lists with their recipients. |
| `settings` | Key-value settings from the web app (relay, inbound mode, secret, ICE). |
| `api_keys` | API keys: user, name, visible prefix, SHA-256 of the key, scope, creation, last use and expiry. |
| `drafts`, `signatures`, `templates`, `mail_filters`, … | Compose, mailbox preferences, filters, forwarding and vacation replies. |
| `user_security`, `passkeys`, `security_events`, … | Two-step verification, passkeys, trusted devices and security events. |
| `task_lists`, `tasks` | Tasks. |
| `drive_items`, `drive_blobs`, `drive_versions`, `drive_shares`, … | Drive files, versions, sharing and quotas. |
| `office_updates`, `office_comments` | Collaborative editing of Documents, Spreadsheets and Presentations. |
| `ai_*` | AI settings, usage, triage, conversations with RustMail Assistant and pending actions. |
| `enc_keys`, `enc_meta`, `enc_backups` | Wrapped data keys, encryption state and scheduled backup records. |
| `direct_queue`, `dkim_keys`, … | Direct delivery queue and DKIM keys. |

Deleting a user cascades to their mailbox, conversations and messages, sessions, keys, labels, events and rooms; the files in `blobs/` remain.

## Design decisions and limits

- **One process and one database**: simple installation and backups, and a single small server is enough for an organisation of dozens of people.
- **No IMAP, POP or SMTP submission for mail clients**: access is through the web app, the API, the CLI and MCP.
- **Sending through a provider by default**: delivering directly from a VPS IP often has poor deliverability; a provider handles reputation and bounces. Direct delivery is available for those who want it.
- **The `BlobStore` is an interface**: disk and S3-compatible adapters sit behind the same interface.
