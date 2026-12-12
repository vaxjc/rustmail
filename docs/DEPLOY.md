# RustMail deployment guide

RustMail is a self-hosted mail and office suite: a single binary (`rustmail`) that serves the web interface, the
API and an inbound SMTP server, with its data in PostgreSQL and original messages, attachments and files on disk
(encrypted).

This guide covers putting it into production. Files in the kit:

| Path | What it is |
|---|---|
| `Dockerfile` | Multi-stage image: web interface (Node 26) + binary (Rust 1.100) + Debian slim with `postgresql-client-19`. |
| `deploy/docker-compose.yml` | PostgreSQL 19 + RustMail + Caddy (HTTPS). Optional profiles `turn` (coturn) and `tunnel` (Cloudflare Tunnel). |
| `deploy/.env.example` | All the variables, with comments. Copy it to `deploy/.env`. |
| `deploy/Caddyfile` | Reverse proxy with automatic certificates. |
| `deploy/install.sh` | Installer for an Ubuntu 22.04+ / Debian 12+ VPS. |
| `deploy/turnserver.conf` | Base coturn configuration. |
| `deploy/systemd/rustmail.service` | systemd unit for running the binary without Docker. |
| `deploy/cloudflare/` | Email Worker, `wrangler.toml`, a `cloudflared` example and its guide. |

> RustMail is an independent project. This guide explains how to use third-party services (Amazon SES,
> Cloudflare, etc.), but RustMail is not affiliated with any of them.

---

## 1. Before you start

**You need:**

- A domain you own and whose DNS you can edit (e.g. `example.com`).
- A Linux server with persistent storage: a VPS, or a machine in the office or at home. 1 vCPU and 1 GiB of RAM
  are enough to run it; **building** the image needs ~2 GiB (or swap) and 5 GiB of free disk.
- PostgreSQL 16 or later (19 recommended) with ICU support and the `unaccent` extension. With Docker Compose
  (sections 3 and 4) it is included and configured automatically; without Docker see section 8.
- A way to send mail to the Internet: an **SMTP sending provider** (Amazon SES, Cloudflare Email Service,
  Resend, Postmark, Mailgun, Brevo, SendGrid…), which signs with DKIM and looks after IP reputation, or **direct
  delivery** from your own server (outbound port 25 open, reverse DNS and IP warm-up; see
  [Sending mail](sending-mail.md#direct-delivery-from-your-server)). This guide focuses on the provider route.
- To choose how mail from the Internet **comes in** (section 2).

**Names used in the examples:**

| Name | Purpose |
|---|---|
| `example.com` | Domain of the email addresses (`ana@example.com`). |
| `mail.example.com` | Web interface (`RUSTMAIL_DOMAIN`, `RUSTMAIL_BASE_URL`). |
| `mx.example.com` | Mail server: MX target and SMTP name (`RUSTMAIL_HOSTNAME`). |
| `turn.example.com` | Optional TURN server for meetings. |

---

## 2. Which mode should I choose?

| | **A. VPS + direct SMTP** | **B. Cloudflare (Email Routing + Worker)** |
|---|---|---|
| Inbound mail | Senders connect to port 25 on your server | Cloudflare receives the mail and the Worker sends it to `POST /api/inbound` over HTTPS |
| Inbound port 25 | Required | Not needed |
| Public IP | Required | Optional (with Cloudflare Tunnel) |
| Inbound encryption | Yes: STARTTLS with an automatic Let's Encrypt certificate (or your own PEM files), MTA-STS and TLS-RPT; see [Inbound encryption](receiving-mail.md#inbound-encryption) | Yes (TLS to Cloudflare and HTTPS to RustMail) |
| DNS | Any provider | The domain must use Cloudflare's DNS |
| External dependencies | Only the sending relay (if you use one) | Sending relay + Cloudflare |

**Choose A** if your provider allows inbound port 25 and you want the fewest dependencies. **Choose B** if your
provider blocks port 25 (many cloud providers and most home connections do), or if the
server has no public IP.

In both cases the RustMail server runs on **your** machine. Cloudflare Workers can't run RustMail: it only
provides DNS, mail reception and the HTTPS edge.

You can change the mode later in **Admin → Sending and receiving**.

---

## 3. Option A: VPS with Docker

### 3.1 Automatic installation

On a freshly created server with Ubuntu 22.04+ or Debian 12+:

```bash
curl -fsSL https://raw.githubusercontent.com/vaxjc/rustmail/main/deploy/install.sh | sudo bash
```

(or `git clone https://github.com/vaxjc/rustmail.git /opt/rustmail && cd /opt/rustmail && sudo bash deploy/install.sh`).

The installer:

1. Checks the system, architecture and memory.
2. Installs Docker Engine and the Compose plugin from Docker's official repository (if missing).
3. Asks for the web domain, the mail server name, the receiving mode (and, with Cloudflare, whether to use a
   tunnel instead of a public IP), what you're installing, how mail will be sent and whether you want TURN.
4. Creates `deploy/.env` from `deploy/.env.example` (only if it doesn't exist; it never overwrites it) and
   generates a random `POSTGRES_PASSWORD` (`openssl rand -hex 24`) if it's empty.
5. Opens the ports in `ufw` if it's installed (22, 80, 443 and, depending on the case, 25 and the TURN ports).
6. Warns if port 25 seems blocked and if the DNS doesn't point to the server yet.
7. Downloads the prebuilt image (or builds it if that isn't possible) and starts the containers, PostgreSQL
   included.
8. Shows the DNS records you need to create and the next steps.

It can run unattended:

```bash
RUSTMAIL_DOMAIN=mail.example.com RUSTMAIL_MAIL_HOSTNAME=mx.example.com \
RUSTMAIL_INBOUND=smtp RUSTMAIL_TURN=no RUSTMAIL_NONINTERACTIVE=1 bash deploy/install.sh
```

All installer variables are listed in [Installation](installation.md#option-1-vps-installer-recommended).

### 3.2 Manual installation

```bash
# 1. Docker: https://docs.docker.com/engine/install/  (Engine + compose plugin)
git clone https://github.com/vaxjc/rustmail.git /opt/rustmail
cd /opt/rustmail/deploy
cp .env.example .env && chmod 600 .env
openssl rand -hex 24            # use the output as POSTGRES_PASSWORD
nano .env                       # at least RUSTMAIL_DOMAIN, RUSTMAIL_BASE_URL, RUSTMAIL_HOSTNAME, POSTGRES_PASSWORD
docker compose pull && docker compose up -d   # prebuilt image; `up -d --build` compiles it instead (10-20 min)
docker compose ps
```

`POSTGRES_PASSWORD` is required: Compose refuses to start without it. Use letters and digits only (it goes inside
the connection URL). It is applied only when the `postgres-data` volume is first created; changing it in `.env`
afterwards also requires changing it inside PostgreSQL (`ALTER ROLE rustmail PASSWORD '…'`).

What starts:

- **postgres**: PostgreSQL 19, initialised with UTF-8 (`--encoding=UTF8 --locale=C.UTF-8`). Data in the
  `rustmail_postgres-data` volume. Not published outside the Compose network. It has a healthcheck, and RustMail
  only starts once it's healthy. The image includes ICU and `unaccent`, so nothing else needs configuring.
- **rustmail**: web and API on *internal* port 8080 (not published) and SMTP on container port 2525, published as
  host port **25**. It connects to `postgres` with a `RUSTMAIL_DATABASE_URL` built from `POSTGRES_PASSWORD` and
  applies the migrations at startup. Blobs (original messages, attachments, Drive files) in the
  `rustmail_rustmail-data` volume (`/data` inside the container). The master key for encryption at rest is in the
  `rustmail_rustmail-keys` volume (`/keys/rustmail-master.key`): **copy it off the server**; without it the data
  can't be read.
- **caddy**: ports 80 and 443; obtains and renews the HTTPS certificate for `RUSTMAIL_DOMAIN` and forwards
  everything to RustMail, WebSockets included.

### 3.3 First access

1. Create the DNS record `A mail.example.com → server IP` (and `AAAA` if you have IPv6). Caddy requests the
   certificate as soon as it resolves; watch it with `docker compose logs -f caddy`.
2. Open `https://mail.example.com/setup`. The wizard only appears while there are no users: it creates the mail
   domain (`example.com`) and the administrator account. Do it right after starting: until then, anyone who
   reaches that URL could complete the wizard.
3. Go to **Admin → Sending and receiving** and configure the sending server (section 6).
4. Go to **Admin → Domains** and create any missing DNS records (section 5).

There is also a command-line route (optional):

```bash
docker compose exec rustmail rustmail add-user ana@example.com "Ana Smith" 'a-long-password'
```

---

## 4. Option B: Cloudflare (Email Routing + Worker + Tunnel or proxy)

Summary (the detailed steps are in [`deploy/cloudflare/README.md`](../deploy/cloudflare/README.md)):

1. **Get RustMail running** on your own server:
   - *With a public IP*: same as option A (installer with `RUSTMAIL_INBOUND=cloudflare`). In Cloudflare's DNS,
     create `A mail.example.com` first without the proxy (grey cloud) until Caddy has its certificate, then
     enable it (orange cloud) with SSL/TLS set to **Full (strict)**.
   - *Without a public IP*: Cloudflare Tunnel. Create a tunnel in Zero Trust → Networks → Tunnels and publish
     `mail.example.com → http://rustmail:8080`. The installer asks for its token when you choose Cloudflare
     receiving and "Cloudflare Tunnel" (unattended: `RUSTMAIL_WEB=tunnel CLOUDFLARE_TUNNEL_TOKEN=…`). By hand,
     put the token in `CLOUDFLARE_TUNNEL_TOKEN` in `deploy/.env` and start (PostgreSQL starts as a dependency):
     ```bash
     cd deploy && docker compose --profile tunnel up -d rustmail cloudflared
     ```
     In this mode Caddy isn't used (Cloudflare terminates HTTPS). For an installation without Docker there's an
     example in `deploy/cloudflare/cloudflared-config.yml`.
2. **Enable Email Routing** on the `example.com` domain (Cloudflare adds its MX and SPF records).
3. **Deploy the Worker** (`deploy/cloudflare/worker.js`) with `npx wrangler deploy`, after putting your URL in
   `RUSTMAIL_INBOUND_URL` in `wrangler.toml`.
4. In RustMail, **Admin → Sending and receiving**: receiving mode **Cloudflare**. Copy the secret and store it in
   the Worker with `npx wrangler secret put RUSTMAIL_INBOUND_SECRET`.
5. In Email Routing → Routing rules: **Catch-all → Send to a Worker → rustmail-email**.

In this mode you don't need port 25: you can comment out the `"25:2525"` line in `deploy/docker-compose.yml`.

---

## 5. DNS records

**Admin → Domains** shows, for each domain, the records RustMail expects and compares them live with what's
published (`ok`, `missing`, `mismatch`; `manual` for what can't be checked, such as the provider's DKIM). Use it
as the final checklist. The tables below assume a sending provider; with direct delivery the SPF and DKIM
records are RustMail's own (see [Sending mail](sending-mail.md#direct-delivery-from-your-server)).

### Mode A (direct SMTP)

| Type | Name | Value | Notes |
|---|---|---|---|
| A / AAAA | `mail.example.com` | Server IP | Web interface. |
| A / AAAA | `mx.example.com` | Server IP | MX target. |
| MX | `example.com` | `10 mx.example.com` | Inbound mail. |
| TXT (SPF) | `example.com` | `v=spf1 include:<provider> ~all` | Depends on the relay (see section 6). Only one `v=spf1` record per name. |
| CNAME / TXT (DKIM) | whatever the provider says | | DKIM signing: done by the relay. |
| TXT (DMARC) | `_dmarc.example.com` | `v=DMARC1; p=none; rua=mailto:dmarc@example.com` | Start with `p=none`. |
| PTR (rDNS) | Server IP | `mx.example.com` | Set in your VPS provider's panel, not in your DNS. Must match `RUSTMAIL_HOSTNAME`. |

### Mode B (Cloudflare)

| Type | Name | Value | Notes |
|---|---|---|---|
| A / AAAA or tunnel | `mail.example.com` | Server IP (proxied) or the CNAME created by the tunnel | Web interface and `/api/inbound`. |
| MX (x3) | `example.com` | `route1/2/3.mx.cloudflare.net` | Created by Cloudflare when you enable Email Routing. |
| TXT (SPF) | `example.com` | `v=spf1 include:_spf.mx.cloudflare.net include:<provider> ~all` | Merge Cloudflare's and your relay's into **a single** record. |
| CNAME / TXT (DKIM) | whatever the provider says | | The relay's DKIM signature. |
| TXT (DMARC) | `_dmarc.example.com` | `v=DMARC1; p=none; rua=mailto:dmarc@example.com` | |

No PTR is needed in mode B when you send through a provider: your server doesn't talk SMTP to anyone.

### DMARC in stages

1. `p=none` for 2–4 weeks. Review the reports that arrive at the `rua` address (create an alias for it).
2. Once all your legitimate mail passes aligned SPF or DKIM: `p=quarantine; pct=100`.
3. Optionally, later on: `p=reject`.

### TURN (optional)

| Type | Name | Value | Notes |
|---|---|---|---|
| A | `turn.example.com` | Server IP | **Without** the Cloudflare proxy (grey cloud): the proxy doesn't carry UDP/TURN. |

---

## 6. Sending: configure the SMTP relay

Without a relay (and without direct delivery enabled), RustMail only delivers mail between users of the same
server; mail to the Internet stays in the queue (visible in **Admin → Queue**) until you configure one.

Configure it in **Admin → Sending and receiving** (recommended: the password doesn't end up in files) or with
`RUSTMAIL_RELAY_URL` in `deploy/.env`:

```
RUSTMAIL_RELAY_URL='smtps://USER:PASSWORD@host:465'              # implicit TLS
RUSTMAIL_RELAY_URL='smtp://USER:PASSWORD@host:587?tls=required'   # STARTTLS
```

In the URL, special characters in the user and password must be encoded (`/`→`%2F`, `+`→`%2B`, `=`→`%3D`,
`@`→`%40`). The interface avoids this problem.

### 6.1 Amazon SES step by step

1. **Choose a region.** In the AWS console, open *Amazon Simple Email Service* in the region you want to send from
   (e.g. `eu-west-1`). Everything below (identity, credentials, quota) is **per region**.
2. **Create the domain identity.** *Configuration → Identities → Create identity → Domain*: `example.com`.
   - Leave **Easy DKIM** enabled, with RSA 2048-bit.
   - SES shows **three CNAME records** like
     `xxxxxxxx._domainkey.example.com → xxxxxxxx.dkim.amazonses.com`. Create them as-is in your DNS (on
     Cloudflare, **without the proxy**). Within minutes the identity becomes *Verified*.
3. **(Optional, recommended) Custom MAIL FROM.** In the identity → *Custom MAIL FROM domain* → for example
   `bounce.example.com`. Create the records SES shows:
   - `MX bounce.example.com → 10 feedback-smtp.<region>.amazonses.com`
   - `TXT bounce.example.com → "v=spf1 include:amazonses.com ~all"`

   That way SPF is **aligned** with your domain for DMARC. Without a custom MAIL FROM, the envelope sender is
   `amazonses.com` and DMARC relies on DKIM alone (which is also enough). In that case you don't need to add
   `include:amazonses.com` to the SPF of `example.com`.
4. **Create SMTP credentials.** *SMTP settings → Create SMTP credentials*. AWS creates an IAM user with sending
   permission and shows an **SMTP user name** and **SMTP password**. Save them: the password is shown only once.
   Note:
   - They are **not** your IAM *Access key ID / Secret access key*: the SMTP password is derived from them and is
     **region-specific**.
   - The server is `email-smtp.<region>.amazonaws.com` (shown on the same page).
5. **Leave the sandbox.** New accounts can only send to verified addresses and have a low daily limit.
   *Account dashboard → Request production access*: describe your use (your organization's business mail, no
   bulk sending, how you handle bounces and complaints). It's usually resolved in a day or two. Meanwhile you can
   test by verifying your own address under *Identities*.
6. **Configure RustMail.** *Admin → Sending and receiving → Sending server*, Amazon SES template:
   - Server: `email-smtp.<region>.amazonaws.com`
   - Port: `465`, security **TLS** (or `587` with **STARTTLS**)
   - User and password: the SMTP credentials from step 4.
7. **Test.** Use *Send test email* on that same page, then send a real message to an external account. In the
   received message, the "show original" view should report `SPF: PASS`, `DKIM: PASS` (with `d=example.com`) and
   `DMARC: PASS`.
8. **Domain SPF.** With a custom MAIL FROM, the SPF that recipients evaluate is the one for `bounce.example.com`
   (step 3). It's still worth publishing an SPF record on `example.com` that authorizes SES
   (`v=spf1 include:amazonses.com ~all`, merged with `include:_spf.mx.cloudflare.net` in mode B): it does no harm
   and it's what **Admin → Domains** proposes.

### 6.2 Other providers

- **Resend**: verify the domain in its dashboard (DKIM records and a bounce subdomain with MX + SPF). SMTP
  `smtp.resend.com`, port 465 TLS, user `resend`, password = an API key with sending permission.
- **Postmark**: add a domain *Sender Signature* (DKIM via TXT and a *Return-Path* CNAME to align SPF).
  SMTP `smtp.postmarkapp.com`, 587 STARTTLS; user and password = the *Server API token*. Postmark is designed for
  transactional mail: make sure your use fits its terms.
- **Mailgun**: add the domain (or a subdomain) and publish its SPF (TXT), DKIM (TXT) and optionally tracking MX
  records. SMTP `smtp.mailgun.org` (or `smtp.eu.mailgun.org` in the EU region), 587 STARTTLS, with the domain's
  SMTP credentials.
- **Brevo**: authenticate the domain (DKIM records and a verification code). SMTP `smtp-relay.brevo.com`, 587
  STARTTLS, with the SMTP user and key shown in the *SMTP & API* section (not the API key).
- **SendGrid**: *Sender Authentication → Authenticate your domain* (three CNAMEs covering DKIM and SPF). SMTP
  `smtp.sendgrid.net`, 465 TLS (or 587 STARTTLS), literal user `apikey`, password = an API key with *Mail Send*
  permission.

In every case the provider does the DKIM signing with its key for your domain: you only need to publish the
records it gives you.

---

## 7. HTTPS and meetings

- The interface must be served over **HTTPS**: browsers only allow camera and microphone in secure contexts
  (`https://` or `localhost`). Over `http://`, meetings can't access devices.
- `RUSTMAIL_BASE_URL` must start with `https://`: besides building invitation links, it enables `Secure` cookies.
- Caddy obtains and renews the certificate by itself. It needs ports 80 and 443 open and the DNS pointing at the
  server. Certificates are stored in the `rustmail_caddy-data` volume: don't delete it.
- RustMail checks that the `Origin` header matches `Host` on every request that changes data. Caddy and
  `cloudflared` preserve `Host`; if you put another proxy in front, make sure it does too.

### TURN with coturn

Meetings use WebRTC. With the default STUN server they work on most home networks, but corporate networks,
mobile networks with CGNAT or strict firewalls need a **TURN** server to relay audio and video.

1. Create `A turn.example.com → server IP` (without the proxy).
2. In `deploy/.env`: `TURN_DOMAIN`, `TURN_PASSWORD` (`openssl rand -hex 24`) and, if the server is behind NAT
   (common on cloud providers), `TURN_EXTERNAL_IP` with the public IP. `install.sh` does this for you if you answer
   yes to TURN.
3. Open `3478/udp`, `3478/tcp` and `49160-49200/udp` in the firewall.
4. Start with the profile: `docker compose --profile turn up -d`.
5. Give RustMail the ICE servers, in **Admin → Sending and receiving** or in `RUSTMAIL_ICE_SERVERS`
   (if you ever saved them in the interface, that configuration takes priority over the variable):
   ```json
   [{"urls":["stun:turn.example.com:3478"]},
    {"urls":["turn:turn.example.com:3478?transport=udp","turn:turn.example.com:3478?transport=tcp"],
     "username":"rustmail","credential":"YOUR_TURN_PASSWORD"}]
   ```
6. Test from a mobile network. In Chromium-based browsers, `chrome://webrtc-internals` shows whether `relay`
   candidates are used.

TURN credentials are handed to every participant's browser (including guests without an account). That's why
`deploy/turnserver.conf` forbids relaying to private networks and limits sessions. Change the password if you
suspect abuse.

---

## 8. Without Docker: binary + systemd

For servers where you'd rather not use containers.

### 8.1 PostgreSQL

Install PostgreSQL 16 or later (19 recommended) on this machine or one reachable from it. On Debian and Ubuntu,
the distribution packages (`postgresql`) or the PostgreSQL project's apt repository (`postgresql-19`) include ICU
and the `unaccent` extension. Create the role and the database once:

```bash
sudo -u postgres createuser -P rustmail          # prompts for the password
sudo -u postgres createdb -O rustmail rustmail
```

The first migration runs `CREATE EXTENSION IF NOT EXISTS unaccent`. If the `rustmail` role isn't allowed to create
it, do it beforehand as a superuser:

```bash
sudo -u postgres psql -d rustmail -c 'CREATE EXTENSION IF NOT EXISTS unaccent'
```

If PostgreSQL runs on another machine, allow only the RustMail server in `pg_hba.conf` and use TLS
(`?sslmode=require` in the URL).

For backups (section 9) you also need `pg_dump` and `pg_restore` (package `postgresql-client`, or
`postgresql-client-19` from the PostgreSQL apt repository) with the **same or a newer major version** than the
server. If they aren't in `PATH` or `/usr/lib/postgresql/*/bin`, set `RUSTMAIL_PG_BIN_DIR` in `rustmail.env`.

### 8.2 RustMail

```bash
# Build (Rust 1.100+ and Node.js 24+ installed)
cargo build --release
(cd web && npm ci && npm run build)

# User and directories
sudo useradd --system --home-dir /opt/rustmail --shell /usr/sbin/nologin rustmail
sudo install -D -m 755 target/release/rustmail /opt/rustmail/bin/rustmail
sudo mkdir -p /opt/rustmail/web && sudo cp -r web/dist /opt/rustmail/web/
sudo install -d -m 750 -o root -g rustmail /etc/rustmail
sudo install -m 640 -o root -g rustmail /dev/null /etc/rustmail/rustmail.env
sudoedit /etc/rustmail/rustmail.env
```

Minimal contents of `/etc/rustmail/rustmail.env`:

```
RUSTMAIL_DATABASE_URL=postgres://rustmail:PASSWORD@127.0.0.1:5432/rustmail
RUSTMAIL_HTTP_ADDR=127.0.0.1:8080
RUSTMAIL_SMTP_ADDR=0.0.0.0:25
RUSTMAIL_HOSTNAME=mx.example.com
RUSTMAIL_BASE_URL=https://mail.example.com
RUSTMAIL_VERIFY_AUTH=true
```

The unit starts after `postgresql.service` and already sets the blob directory to `/var/lib/rustmail/blobs`, the
master key to `/var/lib/rustmail-keys/rustmail-master.key` and the interface to `/opt/rustmail/web/dist`; values in
`rustmail.env` take priority. Thanks to `AmbientCapabilities=CAP_NET_BIND_SERVICE`, RustMail can listen on port 25
directly without being root. The rest of the system is read-only for the service (`ProtectSystem=strict`, with
`ReadWritePaths=/var/lib/rustmail /var/lib/rustmail-keys`).

```bash
sudo cp deploy/systemd/rustmail.service /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable --now rustmail
journalctl -u rustmail -f
```

Migrations run automatically on startup. In front you need an HTTPS proxy. With Caddy installed from its official
package, `/etc/caddy/Caddyfile`:

```
mail.example.com {
	reverse_proxy 127.0.0.1:8080
}
```

---

## 9. Backups and restore

There are **three things** to protect: the PostgreSQL database, the blob directory (original messages,
attachments and Drive files, already encrypted) and the **master key**, which is needed to read both the blobs and
RustMail's encrypted backups. Keep a copy of the key off the server, separate from the backups.

More details in [Backups and upgrades](backups-and-upgrades.md).

### Encrypted backups with `rustmail backup` (recommended)

`rustmail backup create` writes a single encrypted `.obk` archive (XChaCha20-Poly1305, with the file key wrapped
by the master key) containing the database (a `pg_dump --format=custom` snapshot taken in one consistent
transaction) and, unless you pass `--no-blobs`, the blobs as stored. It runs **while the server is up**.

```bash
# Docker (the image includes pg_dump 19)
cd /opt/rustmail/deploy
docker compose exec rustmail rustmail backup create --out /data/rustmail-$(date +%F).obk
docker compose cp rustmail:/data/rustmail-$(date +%F).obk ./backups/
docker compose exec rustmail rm /data/rustmail-$(date +%F).obk

# systemd
sudo -u rustmail sh -c 'set -a; . /etc/rustmail/rustmail.env; set +a; \
  /opt/rustmail/bin/rustmail backup create --out /var/lib/rustmail/rustmail-$(date +%F).obk'
```

`rustmail-cli backup create` is the same local command. Schedule it with `cron` or a systemd timer and copy the
`.obk` files off the server. You can also schedule encrypted backups uploaded to S3/R2 in **Admin → Encryption at
rest**; they use the same format.

`pg_dump` and `pg_restore` must have a major version equal to or newer than the server's. They are looked up in
`RUSTMAIL_PG_BIN_DIR`, then `PATH`, then `/usr/lib/postgresql/*/bin` and the Homebrew directories. The database
password is passed through `PGPASSWORD`, never on the command line.

### Restore

With the server **stopped**:

```bash
# Docker
cd /opt/rustmail/deploy
docker compose stop rustmail
docker compose cp backups/rustmail-YYYY-MM-DD.obk rustmail:/data/restore.obk
# --force: the Compose database already has RustMail's schema (it is replaced)
docker compose run --rm rustmail rustmail backup restore --in /data/restore.obk --force
docker compose run --rm rustmail rm /data/restore.obk
docker compose start rustmail
```

`rustmail backup restore --in FILE.obk [--key-file OLD_KEY] [--force]` restores the database into
`RUSTMAIL_DATABASE_URL` with `pg_restore --clean --if-exists --single-transaction` and the blobs into
`RUSTMAIL_BLOB_DIR`. Without `--force`, the target database must not already contain RustMail's schema (use an
empty database, or add `--force` to overwrite). `--key-file` lets you restore a backup made with a previous master
key.

### Plain `pg_dump` (alternative)

```bash
docker compose exec -T postgres pg_dump -U rustmail -Fc rustmail > rustmail.pgdump
```

This dump is **not encrypted**: it contains message text and metadata in clear. Encrypt it before taking it off
the server (for example `gpg --symmetric --cipher-algo AES256 rustmail.pgdump`), and back up the
`rustmail_rustmail-data` volume (blobs) and the master key separately. Check from time to time that backups can be
restored.

---

## 10. Upgrades

```bash
cd /opt/rustmail
# (take a backup first)
git pull
bash deploy/install.sh    # downloads the new image and restarts; keeps deploy/.env and the data
docker image prune -f     # optional: frees old images
```

By hand: `cd deploy && docker compose pull && docker compose up -d` (add your profiles, e.g.
`--profile turn`; use `up -d --build` if you compile the image yourself). Database migrations are applied
automatically at startup. Read the release notes before upgrading.

---

## 11. Logs

```bash
cd /opt/rustmail/deploy
docker compose logs -f rustmail        # RustMail
docker compose logs -f postgres        # database
docker compose logs -f caddy           # certificates and HTTPS requests
docker compose logs -f coturn          # TURN (if you use it)
```

The level of detail is controlled with `RUST_LOG` in `deploy/.env` (`info` by default; `debug` to investigate,
or `info,rustmail=debug` for RustMail's detail only). Then: `docker compose up -d`.
Without Docker: `journalctl -u rustmail -f`.

---

## 12. Security checklist

- [ ] Complete `/setup` right after the first startup and use a **long, unique password** for the administrator.
- [ ] Copy the master key off the server and keep it separate from the backups.
- [ ] Firewall: only 22, 80, 443 (and 25 in mode A; 3478 and 49160-49200/udp with TURN). Keep in mind that Docker
      publishes its ports bypassing `ufw`: use your provider's firewall as well.
- [ ] PostgreSQL not reachable from the Internet (Compose doesn't publish it; without Docker, listen on localhost
      or restrict `pg_hba.conf`).
- [ ] Encrypt the disk or volume that holds the database (LUKS or your provider's disk encryption): message text
      and metadata are stored in PostgreSQL unencrypted so they can be searched.
- [ ] SSH with public keys only; disable password login.
- [ ] `deploy/.env` with permissions `600`; never in a repository.
- [ ] SMTP relay credentials: store them only in RustMail (or `.env`); create credentials just for RustMail and
      revoke them if they leak. In SES, the IAM user created for SMTP should only have sending permission.
- [ ] Cloudflare inbound secret: only in `wrangler secret`. Rotate it from RustMail if you suspect it has leaked
      (and update the Worker right away).
- [ ] Automatic, **encrypted** backups stored off the server; test restoring them.
- [ ] Keep the system (`unattended-upgrades`) and RustMail up to date.
- [ ] DMARC at `p=quarantine` once the reports are clean.

---

## 13. Troubleshooting

**RustMail doesn't start: database errors.**
- `docker compose ps`: `postgres` must be `healthy`. Look at `docker compose logs postgres` and
  `docker compose logs rustmail`.
- `POSTGRES_PASSWORD` must be the one the volume was created with; changing it in `.env` alone doesn't change the
  role's password.
- Without Docker: check `RUSTMAIL_DATABASE_URL`, that the database exists and is owned by the role, and that the
  `unaccent` extension can be created (section 8.1).

**No mail arrives from the Internet (mode A).**
- From *another* machine: `nc -vz mx.example.com 25`. If it doesn't connect, port 25 is blocked by the provider or
  the firewall. Many cloud providers block it by default: request unblocking or switch to
  mode B.
- `dig MX example.com` must return `mx.example.com`, and that name, the server's IP.
- The mailbox must exist: RustMail rejects unknown addresses at `RCPT TO` (`550`).

**No mail arrives (mode B).** Check Email Routing → *Activity* and `npx wrangler tail`. A `401` means the Worker's
secret doesn't match RustMail's; a `403` is usually a Cloudflare WAF rule or *Bot Fight Mode* blocking the Worker;
connection errors mean `RUSTMAIL_INBOUND_URL` isn't reachable.

**My mail lands in spam.**
- Check in **Admin → Domains** that SPF, DKIM and DMARC are `ok`.
- In the received message, the "show original" view: `SPF`, `DKIM` and `DMARC` must be `PASS`. DKIM must sign
  with `d=example.com`, not the provider's domain.
- Only one `v=spf1` record per name. Two SPF records make both fail.
- New SES accounts stay in the sandbox until you request production access.
- A newly created domain needs a few days of moderate sending to build reputation.

**"No outgoing relay configured" / external mail stays in the queue.**
Configure the sending server in **Admin → Sending and receiving** and use *Send test email*. Pending messages are
retried automatically; those that ran out of retries appear as failed in **Admin → Queue** and can be retried by
hand.

**Authentication error with the relay.** In SES, use the **SMTP** credentials (not the IAM keys) from the **same
region** as the `email-smtp.<region>` server. In `RUSTMAIL_RELAY_URL`, encode `/` and `+` in the password.

**Camera or microphone don't work.**
- Open the web app over `https://`. Over `http://` the browser blocks devices.
- Check the site permissions in the browser and that no other application is using the camera.

**The video call connects but some participants get no audio or video.** Usually NAT or a corporate firewall:
configure TURN (section 7) and check that `3478` and `49160-49200/udp` are open and that `TURN_EXTERNAL_IP` is
correct if the server is behind NAT.

**Caddy can't get the certificate.** The DNS for `RUSTMAIL_DOMAIN` must point at the server and ports 80/443 must
be open. With Cloudflare, keep the record grey-clouded until the certificate exists. `docker compose logs caddy`.

**403 "origin not allowed" when saving changes.** A proxy in front of RustMail is changing the `Host` header. The
same name the browser sees must reach RustMail.

**The image build is interrupted (killed).** Not enough memory: add 2 GiB of swap, or build the image on another
machine and push it to a registry.
