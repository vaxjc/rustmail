---
title: Development
description: How to run RustMail locally with PostgreSQL, the repository layout, how to test inbound mail, run the tests, build the web app and the image, and the guidelines for contributing.
section: referencia
order: 3
---

# Development

This page is for people who want to change RustMail: how to run it locally with sample data, how the repository is organised, how to send it test mail, how to run the tests and build the web app and the image, and which guidelines to follow when contributing. The architecture is explained in [Architecture](architecture.md).

## Requirements

| Tool | Version |
| --- | --- |
| Rust | 2024 edition (1.85 or later; the image uses 1.94). |
| Node.js | 20 or later, with npm. |
| PostgreSQL | 16 or later (18 recommended), with ICU and the `unaccent` extension. The easiest option is Docker (below). |
| `pg_dump` / `pg_restore` | Only for the backup tests; same major version as the server or newer. |
| `psql` | Optional, to inspect the database. |
| swaks or nc | Optional, to send test mail. |

## Running locally

### 1. A local PostgreSQL

`scripts/dev.sh` uses `RUSTMAIL_DATABASE_URL` if it is set, and otherwise `postgres://rustmail@127.0.0.1:55432/rustmail_dev`. That database must already exist. A quick way to get one with Docker:

```sh
docker run -d --name rustmail-pg \
  -p 127.0.0.1:55432:5432 \
  -e POSTGRES_USER=rustmail -e POSTGRES_DB=rustmail_dev \
  -e POSTGRES_HOST_AUTH_METHOD=trust \
  postgres:18
```

This accepts connections without a password, so it only listens on `127.0.0.1`; use it for development only. The `rustmail` role it creates is a superuser, so it can also create the throwaway databases the tests need (see [Tests](#tests)).

If you already have PostgreSQL installed, create a role and a database and point `RUSTMAIL_DATABASE_URL` at them, for example `postgres://rustmail:PASSWORD@127.0.0.1:5432/rustmail_dev`.

### 2. Web app and server

```sh
# Build the web app once (the server serves it from web/dist)
cd web && npm install && npm run build && cd ..

# Server with sample data
sh scripts/dev.sh
```

`scripts/dev.sh` builds in debug mode, loads the sample data (`rustmail seed-demo`, which does nothing if it is already there) and starts the server with:

| Variable | Value in `dev.sh` |
| --- | --- |
| `RUSTMAIL_HTTP_ADDR` | `127.0.0.1:8090` |
| `RUSTMAIL_SMTP_ADDR` | `127.0.0.1:2525` |
| `RUSTMAIL_BASE_URL` | `http://localhost:8090` |
| `RUSTMAIL_VERIFY_AUTH` | `false` (no DNS lookups) |
| `RUSTMAIL_DATABASE_URL` | `postgres://rustmail@127.0.0.1:55432/rustmail_dev` |
| `RUSTMAIL_BLOB_DIR` | `data/dev/blobs` |
| `RUSTMAIL_MASTER_KEY_FILE` | `data/dev/master.key` |

Any of them can be changed by exporting it first. Blobs go to `./data/dev/blobs` and the master key to `./data/dev/master.key`. To start from scratch, drop and recreate the database (`docker exec rustmail-pg dropdb -U rustmail rustmail_dev && docker exec rustmail-pg createdb -U rustmail rustmail_dev`) and delete `./data/dev` together with it.

Open **http://localhost:8090** and sign in with `demo@rustmail.local` / `demo1234` or `laura@rustmail.local` / `demo1234`. The first one is an administrator. There are sample emails (one of them in Promotions, with a `<script>` that sanitising removes), events and meeting rooms.

### Hot reload for the web app

With the `dev.sh` server running, in another terminal:

```sh
cd web
npm run dev
```

Open **http://localhost:5173**. Vite proxies `/api` (including WebSockets) to `127.0.0.1:8090`.

### Testing meetings

Open the room in two different browsers (or a normal window and a private one): one signed in (host) and one not (guest). `localhost` counts as a secure context, so the camera works without HTTPS.

## Sending test mail

The development SMTP server listens on `127.0.0.1:2525`. With [swaks](https://jetmore.org/john/code/swaks/):

```sh
swaks --server 127.0.0.1:2525 \
  --from customer@example.test --to demo@rustmail.local \
  --header "Subject: Hello from swaks" --body "Test message"
```

Or by hand with `nc`:

```sh
printf 'EHLO test\r\nMAIL FROM:<customer@example.test>\r\nRCPT TO:<demo@rustmail.local>\r\nDATA\r\nSubject: Test\r\n\r\nHello\r\n.\r\nQUIT\r\n' \
  | nc 127.0.0.1 2525
```

The message shows up in the demo user's inbox right away. To simulate the Cloudflare Worker, post the MIME to `/api/inbound` with the secret from **Admin → Sending and receiving**:

```sh
curl -sS http://localhost:8090/api/inbound \
  -H "Authorization: Bearer $SECRET" -H "X-Envelope-To: demo@rustmail.local" \
  --data-binary @message.eml
```

Locally, mail to external addresses stays in the queue unless you configure a relay (for example, a test SMTP server such as Mailpit on `127.0.0.1:1025` with security set to **None**).

## Repository layout

| Path | Contents |
| --- | --- |
| `src/main.rs` | The `rustmail` binary: subcommands and startup. |
| `src/lib.rs` and `src/*.rs` | Core: database, SMTP, queue, ingest, sending, calendar, meetings, users, keys, DNS… |
| `src/smtp/` | SMTP server (`server.rs`) and protocol (`protocol.rs`). |
| `src/api/` | axum HTTP API, one area per file, and the MCP server (`mcp.rs`). |
| `src/crypto/` | Encryption at rest and encrypted backups. |
| `src/bin/rustmail-cli/` | The `rustmail-cli` CLI. |
| `migrations/` | PostgreSQL migrations, embedded in the binary, forward only. |
| `tests/` | End-to-end tests: `e2e.rs` (SMTP → queue → database), `api.rs` (HTTP, cookies, WebSocket), `cli.rs` (the `rustmail-cli` binary against a real server), plus one file per area (`drive.rs`, `vault.rs`, `route_audit.rs`…). |
| `web/` | React + TypeScript + Vite app. |
| `deploy/` | Docker Compose, Caddy, coturn, installer, systemd and the Cloudflare Worker. |
| `docs/` | This documentation, the working contracts (`API.md`, `ADMIN_API.md`, `AUTOMATION_CONTRACT.md`, `DEPLOY.md`) and `openapi.json`. |
| `scripts/dev.sh` | Local startup. |

## Tests

```sh
cargo test                     # everything: unit tests + tests/
cargo test --test e2e          # end-to-end SMTP only
cargo test --test api          # API only
cargo test --test cli          # CLI only
cargo test category            # those with "category" in their name
```

The tests need a PostgreSQL server. Each test creates its own throwaway database (with a random name) on the server given by `RUSTMAIL_TEST_DATABASE_URL`, applies the migrations and drops it afterwards, so tests run in parallel. The default is `postgres://rustmail@127.0.0.1:55432/postgres`, which matches the Docker container above. The role in that URL needs the `CREATEDB` privilege. For example, against another server:

```sh
RUSTMAIL_TEST_DATABASE_URL=postgres://rustmail:PASSWORD@127.0.0.1:5432/postgres cargo test
```

The backup tests call `pg_dump` and `pg_restore`, which must be at least as new as the server. If the right version isn't first in `PATH`, set `RUSTMAIL_PG_BIN_DIR` to its directory (CI uses `RUSTMAIL_PG_BIN_DIR=/usr/lib/postgresql/18/bin`).

The end-to-end tests start the real server on a free port with a test database and don't need network access (SPF/DKIM verification is replaced by a test stub). Unit tests live next to the code, in `#[cfg(test)]` modules.

The web app has its own tests with vitest: `cd web && npm test`. `npm run build` runs `tsc -b`, so it also checks types.

## Building

```sh
cargo build --release                       # target/release/rustmail and target/release/rustmail-cli
(cd web && npm ci && npm run build)         # web/dist
docker build -t rustmail .                  # image: builds Rust and the web app in stages
```

The final image is `debian:bookworm-slim` with `rustmail`, `web/dist`, `tini`, `curl` and the PostgreSQL 18 client (`pg_dump`/`pg_restore`, used by backups), running as the `rustmail` user (UID 10001).

## Changing the API

1. Implement the route in `src/api/` and register it in `src/api/mod.rs`.
2. Follow the conventions: JSON, errors as `{"error": "human-readable message"}`, dates in Unix seconds, prefixed identifiers.
3. Decide its scope for API keys: reads are `read`, writes `write`, anything under `/api/admin` `admin`. If an operation must not be possible with a key, add it to the web-only routes.
4. Update the matching contract (`docs/API.md`, `docs/ADMIN_API.md` or `docs/AUTOMATION_CONTRACT.md`) and `docs/openapi.json`, which is what `/api/openapi.json` and `/developers` serve.
5. If it makes sense for an assistant, add the tool in `src/api/mcp.rs`, and the command in the CLI.
6. Add a test in `tests/`.

## Changing the database

Add a new file in `migrations/` with the next number. **Never** edit a migration that has already been released: `sqlx` stores its checksum and an existing installation would refuse to start. Migrations are plain PostgreSQL SQL; follow the conventions in the first migration (Unix seconds in `BIGINT`, `BOOLEAN` flags, the `nocase` collation for addresses).

## Translating the web app

The web app is in English with Spanish as a second language. All UI text goes through the per-module translation catalogues (`en` and `es`): never hard-code visible text in a component. Each module has its own `i18n.ts` (or `<area>.i18n.ts`) catalogue, shared words live in a common catalogue, and a test fails if the Spanish catalogue is missing any key. The conventions, the API (`useT`, `t`, plurals, rich text, date and number formatting) and the style rules are in [`web/src/lib/i18n/README.md`](../web/src/lib/i18n/README.md).

## Guidelines

- Interface text and error messages: short sentences, no jargon, in both catalogues.
- No third-party brands, logos or product names in the interface.
- No change may be able to lose mail: `250` is only answered once the message is on disk and in the queue.
- Queue jobs must be idempotent.
- Format with `cargo fmt` and check with `cargo clippy` before proposing changes.
- If you change visible behaviour, update the matching page in `docs/`.
