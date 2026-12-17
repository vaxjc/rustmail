---
title: CLI
description: Reference for the rustmail-cli command-line tool, covering installation, sign-in, profiles, environment variables, every command, JSON output, exit codes and use in CI.
section: automatizar
order: 2
---

# RustMail CLI

`rustmail-cli` is the command-line tool for working with a RustMail server from a terminal or from CI. You can list and read mail, send messages from a script, create events and meeting rooms, manage tasks, Drive files and random aliases, and administer domains, users, aliases, the outgoing relay and the queue. It is a client of the [API](api-http.md) and authenticates with an **API key** (`obk_…`). Don't confuse it with `rustmail`, the server binary, whose subcommands are described in [Configuration](configuration.md#rustmail-subcommands).

Operations reserved for the web (creating keys, changing your password, signing out sessions) can't be done with the CLI. If a command hits a limit of the key, the server's message is shown:

```text
rustmail: <the server's error message>
```

## Installation

You need a recent Rust toolchain (edition 2024, i.e. 1.85 or later; the Docker image uses 1.100). From the repository root:

```sh
cargo install --path . --bin rustmail-cli
rustmail-cli version
```

The binary ends up in `~/.cargo/bin/rustmail-cli`. It is independent of the server: you can install it on your laptop or on a CI machine.

## Signing in

1. In the web app, go to **Account settings → API keys** and create a key with the scope you need (`read`, `write` or `admin`; see [API](api-http.md#scopes)).
2. Save it:

```sh
rustmail-cli login --url https://mail.example.com
```

The CLI asks for the key and checks it before saving it.

- The key is typed **without echo**. If standard input is not a terminal, it is read from there: `rustmail-cli login --url … < key.txt`. It is **never** accepted as an argument, so it doesn't end up in your shell history.
- `login` checks the key against the server (`GET /api/auth/me`) before saving it.
- It is saved in `$XDG_CONFIG_HOME/rustmail/config.json` (or `~/.config/rustmail/config.json`) with mode `0600`, in a `0700` directory. If the file is readable by other users, the CLI refuses to use it: run `chmod 600` and, if someone may have read it, revoke the key in the web app.
- Only `https://` URLs are accepted; `http://` only for `localhost`, `127.0.0.1` or `[::1]` (development).

`rustmail-cli logout` deletes the profile's key **on this machine**. The key remains valid on the server until you revoke it in the web app.

### Profiles

For several instances or accounts, use `--profile` (`default` if omitted):

```sh
rustmail-cli --profile staging login --url https://mail.staging.example.com
rustmail-cli --profile staging mail counts
```

### Environment variables (CI)

| Variable | Use |
| --- | --- |
| `RUSTMAIL_TOKEN` | API key. Takes precedence over the profile's key. |
| `RUSTMAIL_URL` | Server URL. With `RUSTMAIL_TOKEN`, no configuration file is needed. Without `RUSTMAIL_TOKEN`, it must match the profile's URL, so a variable can't redirect a saved key to another server. |

```sh
export RUSTMAIL_URL=https://mail.example.com
export RUSTMAIL_TOKEN=obk_...
rustmail-cli whoami
```

## Common options

| Option | Effect |
| --- | --- |
| `--json` | Prints the API's JSON response as is, for `jq`. Without it, readable tables and text. |
| `--profile NAME` | Profile from the configuration file. |
| `-h`, `--help` | Help (at every level: `rustmail-cli mail send --help`), with examples. |

Dates accept `YYYY-MM-DD`, `"YYYY-MM-DD HH:MM"` (your machine's local time) or RFC 3339 (`2026-12-11T10:00:00+01:00`). Durations: `30m`, `1h`, `1h30m`.

## Commands

### Session

| Command | What it does |
| --- | --- |
| `rustmail-cli login [--url URL]` | Saves the URL and key in the profile. |
| `rustmail-cli logout` | Deletes the profile's key on this machine. |
| `rustmail-cli whoami` | The key's user, the server and whether the user is an administrator. |
| `rustmail-cli version` | CLI version. |

### Mail

| Command | What it does | Scope |
| --- | --- | --- |
| `rustmail-cli mail list [--folder FOLDER] [-q QUERY] [-n N]` | Conversations (`inbox` by default; also `starred`, `sent`, `archive`, `spam`, `trash`, `all`, `snoozed` and `important`). `-q` supports the [search operators](mail.md#search). `-n` from 1 to 100. | `read` |
| `rustmail-cli mail read ID` | Full conversation as text (`ID` from the ID column of `mail list`). | `read` |
| `rustmail-cli mail send --to … [--cc …] [--bcc …] -s SUBJECT (--text T \| --file F \| --html F \| stdin) [options]` | Sends an email now. Recipients can be repeated or comma-separated; `--file -` reads standard input. Options: `--from` (your address or one of your aliases), `--attach`/`-a FILE` (repeatable), `--html FILE` (HTML body; the text becomes the plain-text alternative), `--reply-to MESSAGE-ID` (reply in the thread), `--no-signature` (without your default signature, which is added by default as in the web app), `--at WHEN` (schedule: `YYYY-MM-DD HH:MM`, RFC 3339 or `+2h`) and `--draft` (save to Drafts without sending). | `write` |
| `rustmail-cli mail drafts [-n N]` | Drafts, most recent first. | `read` |
| `rustmail-cli mail scheduled [-n N]` | Pending scheduled sends, by send time. | `read` |
| `rustmail-cli mail send-draft ID [--at WHEN]` | Sends a draft now (or schedules it). | `write` |
| `rustmail-cli mail cancel ID` | Cancels a scheduled send; it goes back to Drafts. | `write` |
| `rustmail-cli mail delete-draft ID` | Deletes a draft (cancelling it if it was scheduled). | `write` |
| `rustmail-cli mail identities` | Addresses you can send from (yours and your aliases). | `read` |
| `rustmail-cli mail counts` | Unread counts per folder and inbox tab. | `read` |

```sh
rustmail-cli mail list -q "is:unread from:customer.example" -n 20
rustmail-cli mail read thr_01jf3k...
rustmail-cli mail send --to marta@customer.example --cc laura@example.com \
  -s "Annual plan proposal" --file proposal.txt
generate-report | rustmail-cli mail send --to sales@example.com -s "Daily report"
rustmail-cli mail send --to marta@customer.example -s "Contract" --text "Please find the contract attached." \
  --from sales@example.com -a contract.pdf --at "2026-12-11 08:00"
rustmail-cli mail scheduled
rustmail-cli mail cancel drf_01jf3k...
```

### Calendar

| Command | What it does | Scope |
| --- | --- | --- |
| `rustmail-cli cal list [--from DATE] [--to DATE]` | Events in the range (by default, today to 30 days ahead; at most 400 days). | `read` |
| `rustmail-cli cal create --title T --start START [--end END \| --duration D] [--attendees a,b] [--meet]` | Creates an event (1 h by default). Guests receive the invitation by email; `--meet` adds a meeting room with a waiting room. | `write` |
| `rustmail-cli cal delete ID` | Deletes an event (organizer only). | `write` |

```sh
rustmail-cli cal list --from 2026-12-01 --to 2026-12-31
rustmail-cli cal create --title "Demo with Marta" --start "2026-12-11 10:00" --duration 45m \
  --attendees marta@customer.example,laura@example.com --meet
```

### Meet

| Command | What it does | Scope |
| --- | --- | --- |
| `rustmail-cli meet list` | The organization's meeting rooms. | `read` |
| `rustmail-cli meet create --name N [--no-lobby]` | Creates a room and shows its link. With `--no-lobby`, guests join without waiting. | `write` |
| `rustmail-cli meet delete CODE` | Deletes a room (owner only). | `write` |

### Tasks

| Command | What it does | Scope |
| --- | --- | --- |
| `rustmail-cli tasks list [--list LIST] [--all] [--starred]` | Pending tasks from all lists (with `--all`, completed ones too; `--list` by name or id; `--starred`, starred only). | `read` |
| `rustmail-cli tasks add TITLE… [--list LIST] [--due DATE] [--notes TEXT] [--starred] [--parent TASK-ID]` | Adds a task at the top of the list (the default list if `--list` is omitted). `--due`: `YYYY-MM-DD`, `"YYYY-MM-DD HH:MM"` (local time), `today` or `tomorrow` (`hoy` and `mañana` also work). With `--parent`, creates a subtask. The title doesn't need quotes. | `write` |
| `rustmail-cli tasks done TASK-ID [--undo]` | Completes a task (and its subtasks; if it repeats, creates the next one). With `--undo`, reopens it. | `write` |
| `rustmail-cli tasks rm TASK-ID` | Deletes a task and its subtasks. | `write` |

```sh
rustmail-cli tasks add Send the proposal --due "2026-12-11 10:00" --list Work
rustmail-cli tasks add Buy bread --due tomorrow --starred
rustmail-cli tasks list --list Work --all
rustmail-cli tasks done tsk_01jf3k...
```

The API paths are in [API → Tasks](api-http.md#tasks).

### Drive

| Command | What it does | Scope |
| --- | --- | --- |
| `rustmail-cli drive ls [FOLDER] [--shared \| --recent \| --starred \| --trash]` | Contents of a folder (without an id, the root of My Drive) or a view: shared with you, recent, starred or trash. | `read` |
| `rustmail-cli drive upload FILE… [--to FOLDER]` | Uploads one or more files (in 8 MiB chunks with resumable upload; no size limit other than your quota). | `write` |
| `rustmail-cli drive download ID [-o PATH]` | Downloads a file (by default, with its own name in the current directory; `-o -` = standard output). | `read` |
| `rustmail-cli drive mkdir NAME [--in FOLDER]` | Creates a folder. | `write` |
| `rustmail-cli drive share ID [--with EMAIL] [--role viewer\|commenter\|editor] [--link off\|org\|anyone]` | Shares with a person or group in the organization (viewer by default) and/or changes the link: off, anyone in the organization, or anyone with the link. | `write` |
| `rustmail-cli drive rm ID… [--forever --yes]` | Moves to the trash (restorable for 30 days). With `--forever --yes`, deletes permanently (irreversible; without `--yes` it does nothing and exits with code 2). | `write` |

```sh
rustmail-cli drive mkdir "Invoices 2026"
rustmail-cli drive upload report.pdf photos/*.jpg --to drv_01jf3k...
rustmail-cli drive download drv_01jf3k... -o copy.pdf
rustmail-cli drive share drv_01jf3k... --with ana@example.com --role editor
rustmail-cli drive share drv_01jf3k... --link anyone
```

Documents, Spreadsheets and Presentations are Drive items (`rustmail-cli drive ls` lists them), but they are edited in the web app, through the [API](api-http.md#documents-rustmail-editors) or with [MCP](mcp.md#tools). The Drive paths are in [API → Drive](api-http.md#drive).

### Random aliases

| Command | What it does | Scope |
| --- | --- | --- |
| `rustmail-cli alias ls` | Your random aliases with their status, counters and last use. | `read` |
| `rustmail-cli alias new [--note TEXT]` | Creates a random alias (e.g. `cloud.park.42@your-domain`). | `write` |
| `rustmail-cli alias off ALIAS [--drop]` | Disables it: mail is rejected or, with `--drop`, silently discarded. | `write` |
| `rustmail-cli alias on ALIAS` | Enables it again. | `write` |

`ALIAS` is the address or the id (`hal_…`). See [Hide my email](mail.md#hide-my-email-random-aliases).

### Administration

The key's owner must be an administrator. Queries work with `read`; changes need `admin`.

| Command | What it does |
| --- | --- |
| `rustmail-cli admin overview` | Server status. |
| `rustmail-cli admin domains list` | Domains. |
| `rustmail-cli admin domains add DOMAIN` | Adds a domain. |
| `rustmail-cli admin domains dns DOMAIN` | Live DNS check (see [Domains and DNS](domains-and-dns.md#live-check)). |
| `rustmail-cli admin domains delete DOMAIN` | Deletes a domain with no users or aliases. |
| `rustmail-cli admin domains catch-all DOMAIN EMAIL\|none` | Turns the catch-all on or off. |
| `rustmail-cli admin users list` | Users. |
| `rustmail-cli admin users add EMAIL --name N [--admin]` | Creates a user. The password is prompted without echo (twice) or read from standard input. |
| `rustmail-cli admin users disable EMAIL` / `enable EMAIL` | Disables (signs out their sessions; they keep receiving mail) or re-enables. |
| `rustmail-cli admin users reset-password EMAIL` | New password, from a prompt or standard input. |
| `rustmail-cli admin users delete EMAIL --yes` | Deletes the user, their mailbox and all their mail. Without `--yes` it does nothing and exits with code 2. |
| `rustmail-cli admin aliases list` | Aliases. |
| `rustmail-cli admin aliases add ADDRESS --to a,b` | Creates an alias that delivers to users. |
| `rustmail-cli admin aliases set ADDRESS --to a,b` | Replaces the destinations. |
| `rustmail-cli admin aliases delete ADDRESS` | Deletes an alias. |
| `rustmail-cli admin relay show` | The configured outgoing relay. |
| `rustmail-cli admin relay set --host H --port P --security tls\|starttls\|none --user U` | Configures the outgoing relay. The password is prompted without echo or read from standard input; empty = keep the current one. |
| `rustmail-cli admin relay test EMAIL` | Test send. |
| `rustmail-cli admin relay remove` | Removes the outgoing relay. |
| `rustmail-cli admin cloudflare connect [--worker NAME]` | Saves a Cloudflare API token (prompted without echo or read from standard input) and shows the zones it can see. |
| `rustmail-cli admin cloudflare status` | Whether a token is connected, and its zones. |
| `rustmail-cli admin cloudflare check DOMAIN` | Receiving and sending status of the domain in Cloudflare. |
| `rustmail-cli admin cloudflare receive DOMAIN [--url URL] [--replace-mx]` | Deploys the Worker and turns on Email Routing and the catch-all rule. Without `--replace-mx` it doesn't touch another provider's MX records. |
| `rustmail-cli admin cloudflare send DOMAIN [--set-relay]` | Enrolls the domain in Email Service, adds the sending DNS records and, with `--set-relay`, sets Cloudflare as the outgoing relay. |
| `rustmail-cli admin cloudflare disconnect` | Forgets the token (or gives back the permission of **Connect with Cloudflare**, which is done from the web app). |
| `rustmail-cli admin queue [--retry ID]` | Pending and failed jobs; with `--retry`, retries one. |

```sh
rustmail-cli admin domains add example.org
rustmail-cli admin domains dns example.org
echo "$INITIAL_PASSWORD" | rustmail-cli admin users add bruno@example.com --name "Bruno Díaz"
rustmail-cli admin aliases add sales@example.com --to ana@example.com,bruno@example.com
printf '%s\n' "$CF_API_TOKEN" | rustmail-cli admin relay set --host smtp.mx.cloudflare.net \
  --port 465 --security tls --user api_token
rustmail-cli admin relay test ana@other.example

# Or everything with Cloudflare, without opening its dashboard:
printf '%s\n' "$CF_API_TOKEN" | rustmail-cli admin cloudflare connect
rustmail-cli admin cloudflare receive example.com --url https://mail.example.com/api/inbound --replace-mx
rustmail-cli admin cloudflare send example.com --set-relay
rustmail-cli admin cloudflare check example.com
```

### Administrators (on the server)

Giving or removing the administrator role doesn't need a key: on the server, `rustmail promote EMAIL` and `rustmail demote EMAIL` (the latter never removes the last active administrator). Both are recorded in the audit log (see [Configuration](configuration.md#rustmail-subcommands)). The audit log itself can be read with an admin key: `GET /api/admin/audit` and `GET /api/admin/audit/export` (CSV).

### Encryption at rest and backups (on the server)

These commands don't use the API or an API key: they work directly with the database, the blobs and the master key of the machine they run on, using the same variables as the server (`RUSTMAIL_DATABASE_URL`, `RUSTMAIL_BLOB_DIR`, `RUSTMAIL_MASTER_KEY`, `RUSTMAIL_MASTER_KEY_FILE`). They also exist as `rustmail keys …` and `rustmail backup …`. With Docker: `docker compose exec rustmail rustmail keys status`.

| Command | What it does |
| --- | --- |
| `rustmail-cli keys init [--out FILE]` | Generates a master key (in a `0600` file that is never overwritten, or printed in base64). |
| `rustmail-cli keys status` | Where the master key comes from and its fingerprint, the data keys, rotations and encryption progress (never the keys themselves). |
| `rustmail-cli keys rotate --new-key-file FILE` | Rotates the master key, re-wrapping the data keys (**server stopped**). The file is generated if it doesn't exist. |
| `rustmail-cli keys rotate --data` | New data key for new data; existing blobs are re-wrapped in the background. |
| `rustmail-cli backup create --out FILE [--no-blobs]` | Encrypted `.obk` backup taken while the server keeps running: a PostgreSQL snapshot made with `pg_dump`, a manifest and, unless `--no-blobs`, the blobs (already encrypted). The output file must not exist. |
| `rustmail-cli backup restore --in FILE [--key-file K] [--force]` | Restores a backup with `pg_restore` (**server stopped**). `--key-file` is the old master key, if the backup was made before rotating it; `--force` replaces the data in a database that already contains RustMail's schema. |

`backup create` and `backup restore` need the PostgreSQL client tools `pg_dump` and `pg_restore`, with a major version equal to or newer than the server's. They are looked up in `RUSTMAIL_PG_BIN_DIR`, then in `PATH`, then in `/usr/lib/postgresql/*/bin` and the Homebrew directories. The Docker image already includes them.

Details in [Security → Data at rest](security.md#encryption-at-rest) and [Encrypted backups](backups-and-upgrades.md#encrypted-rustmail-backups).

## JSON output and jq

With `--json`, each command prints the API response, with the same fields described in the [API](api-http.md):

```sh
# Addresses of all disabled users
rustmail-cli admin users list --json | jq -r '.users[] | select(.disabled) | .email'

# Subjects of unread conversations
rustmail-cli mail list -q is:unread --json | jq -r '.threads[].subject'

# DNS records that aren't right
rustmail-cli admin domains dns example.com --json | jq '.records[] | select(.status != "ok")'
```

## Exit codes

| Code | Meaning |
| --- | --- |
| `0` | Success. |
| `1` | API error (4xx/5xx other than authentication), network error or local error (configuration file…). |
| `2` | Incorrect usage: missing or invalid arguments, forgotten `--yes`, unsupported URL. |
| `3` | Not authenticated: no key, or the server rejects it (invalid, expired, revoked). |

Error messages go to standard error, prefixed with `rustmail:`.

## Use in CI

A GitHub Actions example that emails the team after a deployment (a key with `write` scope, stored as a repository secret):

```yaml
- name: Notify by email
  env:
    RUSTMAIL_URL: https://mail.example.com
    RUSTMAIL_TOKEN: ${{ secrets.RUSTMAIL_TOKEN }}
  run: |
    cargo install --git https://github.com/vaxjc/rustmail --bin rustmail-cli
    echo "Version ${GITHUB_SHA::7} deployed to production." \
      | rustmail-cli mail send --to team@example.com -s "Deployment complete"
```

And a periodic queue check:

```sh
#!/bin/sh
set -e
dead=$(rustmail-cli admin overview --json | jq '.queue.dead')
if [ "$dead" -gt 0 ]; then
  echo "RustMail has $dead failed sends" >&2
  exit 1
fi
```

Good practice: one key per use, with the minimum scope and an expiry date; never in the repository; revoke it if it shows up in a log.
