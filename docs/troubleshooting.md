---
title: Troubleshooting
description: Diagnosing the most common RustMail problems, such as mail not arriving, mail going to spam, the sending queue, access, API keys, video calls, certificates, the database and disk space.
section: operar
order: 3
---

# Troubleshooting

This page collects the most common problems when installing and using RustMail, with the likely cause and how to check it. First of all, look at the server log: almost every error leaves a line there with the reason.

```sh
cd /opt/rustmail/deploy
docker compose logs -f rustmail          # RustMail
docker compose logs -f postgres          # the database
docker compose logs -f caddy             # certificates and HTTPS
journalctl -u rustmail -f                # without Docker
```

For more detail, set `RUST_LOG=info,rustmail=debug` in `deploy/.env` and run `docker compose up -d`.

## Incoming mail

### No mail arrives from the Internet (direct SMTP)

1. From **another** machine: `nc -vz mail.example.com 25`. It should answer `220 mail.example.com ESMTP rustmail`. If it doesn't connect, port 25 is blocked by the provider or the firewall. Many cloud providers block it by default: ask for it to be unblocked or switch to [Cloudflare Email Routing](receiving-mail.md#option-b-cloudflare-email-routing-manual).
2. `dig +short MX example.com` should return `mail.example.com.`, and `dig +short mail.example.com` the server's IP.
3. The address must exist as an account or alias, or there must be a catch-all. Otherwise RustMail answers `550 5.1.1` and the sender gets a bounce.
4. Look at the check in **Admin → Domains → DNS**.

### No mail arrives (Cloudflare)

Look at Email Routing → *Activity* in Cloudflare and `npx wrangler tail` in `deploy/cloudflare`:

| Symptom in the Worker | Cause |
| --- | --- |
| `401` | The Worker's secret doesn't match RustMail's. Copy it again from **Admin → Sending and receiving** with `npx wrangler secret put RUSTMAIL_INBOUND_SECRET`. |
| `403` | A Cloudflare WAF rule or *Bot Fight Mode* blocks the Worker before it reaches RustMail. |
| `413` | The message exceeds the maximum size. |
| Connection error or timeout | `RUSTMAIL_INBOUND_URL` isn't reachable from the Internet (tunnel down, DNS). |
| `404` | None of the addresses exist in RustMail: the Worker rejects the message and the sender gets a bounce. If only some don't exist, RustMail delivers to the others and answers `202`. |

The inbound mode chosen in **Admin → Sending and receiving** only changes which DNS records the check expects; `/api/inbound` accepts messages with the right secret in any mode.

### A legitimate message shows the DMARC warning

RustMail doesn't trust the message's headers: it computes SPF, DKIM and DMARC from DNS. Automatic forwarding from another server (for example, a forwarding rule at another provider) usually breaks SPF and sometimes DKIM. If the warning appears on mail arriving through Cloudflare Email Routing, check that the sender's own DNS is correct. See [Security](security.md#incoming-mail).

## Outgoing mail

### External mail doesn't go out or stays in the queue

- Configure the sending server in **Admin → Sending and receiving** and press **Send test email**. The error it shows is the provider's.
- Look at **Admin → Queue**. Each send is retried automatically with increasing waits, but after 8 attempts (about 4 minutes) it becomes **failed** and **is no longer retried on its own**, even if you configure the relay afterwards. Fix the cause and press **Retry** on each job (or `rustmail-cli admin queue --retry job_…`).
- If the error says no outbound relay is configured, there is no relay in the web app or in `RUSTMAIL_RELAY_URL`.

### Authentication error with the relay

- **Amazon SES**: use the **SMTP** credentials (not the IAM access keys) from the **same region** as `email-smtp.<region>.amazonaws.com`.
- **Cloudflare Email Service**: the username is literally `api_token` and the password is an API token with the *Email Sending: Edit* permission; the sender's domain must be set up in Email Service.
- In `RUSTMAIL_RELAY_URL`, percent-encode special characters in the password (`/`→`%2F`, `+`→`%2B`, `=`→`%3D`, `@`→`%40`). The web app doesn't have this problem.

### My emails go to spam

- In **Domains → DNS**, SPF, DKIM and DMARC must all be correct.
- In the received email (with your mail client's "show original" or "view source" option), `SPF`, `DKIM` and `DMARC` must show `PASS`, and DKIM must sign with `d=example.com`, not with the provider's domain.
- Only one `v=spf1` record per name: with two, both fail.
- New SES accounts are in the *sandbox* until you request production access; on Cloudflare's free plan you can only send to verified addresses.
- If mail leaves straight from your server, the IP's **reverse DNS (PTR)** must be your mail server's name. It's set at your server provider, not in Cloudflare.
- A new domain needs a few days of moderate sending to build reputation.

The full checklist, with the steps at each provider, is in [Staying out of spam](deliverability.md). See also [Sending mail](sending-mail.md) and [Domains and DNS](domains-and-dns.md).

### Sending fails because an address doesn't exist in the organisation

If you write to an address on **your own domain** that doesn't exist as an account or alias, the whole send fails. Check the address or create the alias.

## Access

### I lost the administrator password

Depending on the case:

- **You added a recovery email** in Account settings: use **Forgot your password?** on the sign-in page.
- **There is another administrator**: they can reset the password in **Admin → Users**. This signs out every session of that account.
- **You are the only administrator but still have an open session** (for example, in another browser): change the password in **Account settings**.
- **You have an `admin` API key and the CLI**: create another administrator account with `rustmail-cli admin users add rescue@example.com --name "Rescue" --admin` and, from it, reset your own password.
- **None of the above**: you need access to the server. Create an account and make it an administrator with `rustmail promote`:

```sh
cd /opt/rustmail/deploy
docker compose exec rustmail rustmail add-user rescue@example.com "Rescue" 'a-long-password'
docker compose exec rustmail rustmail promote rescue@example.com
```

Without Docker:

```sh
sudo -u rustmail env \
  RUSTMAIL_DATABASE_URL='postgres://rustmail:PASSWORD@127.0.0.1:5432/rustmail' \
  RUSTMAIL_BLOB_DIR=/var/lib/rustmail/blobs \
  RUSTMAIL_MASTER_KEY_FILE=/var/lib/rustmail-keys/rustmail-master.key \
  sh -c '/opt/rustmail/bin/rustmail add-user rescue@example.com "Rescue" "a-long-password" &&
         /opt/rustmail/bin/rustmail promote rescue@example.com'
```

Sign in with that account, reset your own password and disable or delete the rescue account (or `rustmail demote` it). Both commands are recorded in the audit log.

### "Too many attempts"

After 10 wrong passwords for the same account (or 50 from the same IP) within 15 minutes, RustMail answers `429` until the oldest failures age out. The failures are stored in the database, so restarting the server doesn't reset them. An administrator can unblock the account or IP right away in **Admin → Sign-in → Paused sign-ins**.

### `403` "origin not allowed" when saving changes

A proxy in front of RustMail is changing the `Host` header. RustMail must receive the same name the browser sees. It also happens if you open the web app under one name and `RUSTMAIL_BASE_URL` or another proxy redirects to a different one.

### The session ends by itself or doesn't stick

- If `RUSTMAIL_BASE_URL` starts with `https://`, the cookie is only sent over HTTPS: signing in through `http://` doesn't keep the session.
- Sessions last 30 days. Changing the password signs out the other sessions; disabling an account or resetting its password signs out all of them.

### `/setup` says it is already configured

The setup wizard only works while there are no users. If `seed-demo` or `rustmail add-user` already created one, sign in with that account (the first user created is an administrator).

## API, CLI and MCP

| Error | Cause |
| --- | --- |
| `401` (invalid or expired API key) | The key doesn't exist, has been revoked or has expired, or its owner is disabled. |
| `403` mentioning the key's scope | You need a key with a broader scope (`write` or `admin`). |
| `403` saying it can only be done from the web app | Keys, password, sessions and the assistant are web-only. |
| `403` "origin not allowed" from a script | The script sends an `Origin` header from another site. Remove it. |
| `429` (too many requests with this key) | More than 120 requests per minute with the same key. |
| The CLI complains about permissions | The configuration file is readable by other users: `chmod 600 ~/.config/rustmail/config.json`. |
| `Only https:// is supported` | The CLI doesn't send keys over `http://` except to `localhost`. |
| The assistant doesn't see admin tools | The key's owner isn't an administrator, or the key is `read` and only sees the queries. |

See [API](api-http.md), [CLI](cli.md) and [MCP](mcp.md).

## Meetings

### The camera or microphone doesn't work

- Open the web app over `https://`: with `http://` the browser blocks devices (except on `localhost`).
- Check the site's permissions in the browser and that no other application is using the camera.

### It connects, but some participants get no audio or video

This is usually NAT or a corporate firewall blocking the direct connection. Set up TURN (see [Meetings](meetings.md#setting-up-turn)) and check that `3478` and `49160-49200/udp` are open and that `TURN_EXTERNAL_IP` is correct if the server is behind NAT.

### The call degrades with many people

Calls are mesh: each browser sends its video to every participant. From about 6 to 8 people with cameras on, each device's bandwidth and CPU suffer. Ask those who aren't speaking to turn off their camera, or split the meeting into breakout rooms.

### A guest waits forever

The room has a waiting room and no host is inside to admit them. A host must join the room, or create the demo rooms without a waiting room.

## Database

### RustMail doesn't start: invalid database URL

If the log says `RUSTMAIL_DATABASE_URL must be a PostgreSQL URL (postgres://user:password@host:5432/database)`, the variable has another format. Only `postgres://` and `postgresql://` URLs are accepted. With Docker Compose the URL is built from `POSTGRES_PASSWORD` in `deploy/.env`; with systemd it goes in `/etc/rustmail/rustmail.env`.

### RustMail can't connect to PostgreSQL

The error in the log comes from the PostgreSQL driver (connection refused, timeout, authentication failed, database doesn't exist). Check:

- **Docker**: `docker compose ps` shows `postgres` as *healthy*; RustMail waits for it to be healthy before starting. `docker compose logs postgres` shows why it fails.
- **Password**: `POSTGRES_PASSWORD` is only applied when the `postgres-data` volume is created for the first time. If you change it in `deploy/.env` afterwards, the database still has the old one and authentication fails: put the old value back, or change the password inside PostgreSQL (`ALTER ROLE rustmail PASSWORD '…'`) to match. Use letters and digits only, because the password goes inside the URL.
- **systemd**: PostgreSQL is running (`systemctl status postgresql`), listens on the host and port in the URL, and the role and database exist (`sudo -u postgres createuser -P rustmail && sudo -u postgres createdb -O rustmail rustmail`). Special characters in the password must be percent-encoded in the URL.
- **Pool size**: if the log shows timeouts acquiring connections under load, raise `RUSTMAIL_DATABASE_MAX_CONNECTIONS` (16 by default) within PostgreSQL's `max_connections`.

### The first start fails creating `unaccent` or the `nocase` collation

The first migration runs `CREATE EXTENSION IF NOT EXISTS unaccent` and creates an ICU collation. If the error mentions permission to create the extension, the RustMail role isn't allowed to create it: install it beforehand as a superuser (`sudo -u postgres psql -d rustmail -c 'CREATE EXTENSION unaccent;'`), or give the role the privileges it needs. If the extension isn't available at all, install your distribution's PostgreSQL contrib package (the official `postgres` images already include it). An error about the ICU provider means the PostgreSQL server was built without ICU support; use a build with ICU (the official images and the usual distribution packages have it).

### `backup create` can't find `pg_dump`

Backups need `pg_dump` and `pg_restore` with a major version equal to or newer than the server's. If the error says they can't be found for your server version, install the matching PostgreSQL client (for example `postgresql-client-18`) or point `RUSTMAIL_PG_BIN_DIR` at the directory that contains them. The Docker image already ships the PostgreSQL 18 client; if you run a newer PostgreSQL server, the image's client is too old. See [Backups and upgrades](backups-and-upgrades.md#encrypted-rustmail-backups).

### `backup restore` refuses to overwrite the database

Without `--force`, the restore stops if the target database already contains RustMail's schema. Stop RustMail and repeat with `--force`, or restore into an empty database.

## Server

### Caddy doesn't get the certificate

The DNS for `RUSTMAIL_DOMAIN` must point at the server and ports 80 and 443 must be open. With Cloudflare in proxy mode, leave the record grey-clouded (DNS only) until the certificate exists. `docker compose logs caddy` shows the reason.

### The image build is interrupted (killed)

Not enough memory. Add 2 GiB of swap, or build the image on another machine and push it to a registry.

### The disk fills up

RustMail never deletes the original messages in `blobs/` (not when deleting forever nor when removing an account) and doesn't purge finished jobs. Check usage with `du -sh` on the data volumes (`rustmail_rustmail-data` and `rustmail_postgres-data`) and grow the disk. See [Backups and upgrades](backups-and-upgrades.md#disk-space).

## If none of this helps

Collect the version (`rustmail-cli version` or the repository's), the installation method, the server log around the error with `RUST_LOG=info,rustmail=debug` (without passwords or keys) and the steps to reproduce it, and open an issue in the project's repository.
