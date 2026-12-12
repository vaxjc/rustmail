---
title: Installation
description: Requirements and the three ways to install RustMail in production (VPS installer, Docker Compose by hand, binary with systemd), with or without Cloudflare.
section: empezar
order: 2
---

# Installation

RustMail is installed on a Linux server you control. This page summarizes the requirements, helps you choose how mail will be received (direct SMTP or Cloudflare) and describes the three installation paths: the automatic installer for a VPS, Docker Compose by hand, and the binary with systemd. The long guide, with every detail and special case, is [`docs/DEPLOY.md`](DEPLOY.md); this page is the quick start. To try RustMail on your own computer without a server, see [Development](development.md#running-locally).

## Requirements

| Requirement | Details |
| --- | --- |
| Domain | One you own and whose DNS you can edit, for example `example.com`. |
| Server | Linux with persistent storage (VPS, a machine at home or in the office…). 1 vCPU and 1 GiB of RAM are enough: the installer downloads a prebuilt image. Only **building** the image yourself needs about 2 GiB (the installer adds temporary swap on smaller servers) and 5 GiB of free disk. The installer targets Ubuntu 22.04+ and Debian 12+. |
| Database | PostgreSQL 16 or later (19 recommended) with ICU support and the `unaccent` extension. Docker Compose (options 1 and 2) runs it for you; for option 3 you install it yourself. See [Database requirements](configuration.md#database-requirements). |
| Ports | 80 and 443 (web and certificates). Inbound 25 if you receive by direct SMTP. 3478 and 49160-49200/udp if you host TURN. |
| Sending to the Internet | Two options: **direct delivery** from your server (RustMail signs with DKIM and delivers to the destination servers; requires outbound port 25 open, reverse DNS (PTR) and warming up the IP, see [Direct delivery](sending-mail.md#direct-delivery-from-your-server)) or an account with an SMTP provider (Cloudflare Email Service, Amazon SES, Resend, Postmark, Mailgun, Brevo, SendGrid…), which is easier to start with. **Receiving** needs neither, and neither does mail between users of the same server. See [Do I need a sending provider?](sending-mail.md#do-i-need-a-sending-provider). |
| HTTPS | Required in production: browsers only allow camera and microphone access on secure pages. The standard installation handles it with Caddy. |

The examples use these names:

| Name | Purpose |
| --- | --- |
| `example.com` | Domain of the addresses (`ana@example.com`). |
| `mail.example.com` | Web interface (`RUSTMAIL_DOMAIN`, `RUSTMAIL_BASE_URL`). |
| `mx.example.com` | Mail server: MX target and SMTP name (`RUSTMAIL_HOSTNAME`). |
| `turn.example.com` | Optional TURN server for meetings. |

## Choose how mail comes in

| | **A. Direct SMTP** | **B. Cloudflare Email Routing** |
| --- | --- | --- |
| How it arrives | Sending servers connect to port 25 on your machine. | Cloudflare receives the mail and a Worker forwards it to RustMail over HTTPS. |
| Inbound port 25 | Required. | Not needed. |
| Public IP | Required. | Optional (with Cloudflare Tunnel). |
| Inbound encryption | Yes: STARTTLS with an automatic (Let's Encrypt) or your own certificate, plus MTA-STS. See [Inbound encryption](receiving-mail.md#inbound-encryption). | Yes: TLS to Cloudflare and HTTPS to RustMail. |
| DNS | Any provider. | The domain must use Cloudflare's DNS. |

Many providers (most large clouds and almost all home connections) block port 25: in that case, choose B. With B the server doesn't even need a public IP: the installer can publish the web interface through **Cloudflare Tunnel**, so a machine at home behind NAT works without opening any port. You can change the receiving mode later in **Admin → Sending and receiving**. The details of each mode are in [Receiving mail](receiving-mail.md).

| Your server | Receiving | Web interface |
| --- | --- | --- |
| A VPS with a public IP and port 25 open | A. Direct SMTP | Public IP: Caddy gets the certificates (default) |
| A cloud that blocks port 25 | B. Cloudflare Email Routing | Public IP |
| A machine at home or behind NAT | B. Cloudflare Email Routing | Cloudflare Tunnel (no open ports) |

In every case RustMail and its PostgreSQL run on your server; Cloudflare only provides DNS, mail reception and, with the tunnel, the HTTPS edge.

## Option 1: VPS installer (recommended)

On a freshly created server with Ubuntu 22.04+ or Debian 12+:

```sh
curl -fsSL https://raw.githubusercontent.com/vaxjc/rustmail/main/deploy/install.sh | sudo bash
```

It clones the repository into `/opt/rustmail` (`RUSTMAIL_DIR` to change it) and continues from there. The same from a clone:

```sh
git clone https://github.com/vaxjc/rustmail.git /opt/rustmail
cd /opt/rustmail && sudo bash deploy/install.sh
```

The installer checks the system, installs Docker Engine and the Compose plugin if missing, and asks for the web domain, the mail server name, **how mail reaches the server** (and, with Cloudflare, whether to use a tunnel), **what you are installing**, **how mail will be sent** and whether you want TURN. It then creates `deploy/.env` (never overwriting an existing one) and generates a random `POSTGRES_PASSWORD` in it if there isn't one, opens the ports in `ufw` if it's installed, warns if port 25 seems blocked or the DNS doesn't point to the server yet, downloads the prebuilt image `ghcr.io/vaxjc/rustmail` (or builds it if it can't be downloaded, or with `RUSTMAIL_BUILD=1`), starts the containers (PostgreSQL included) and shows the DNS records you need to create.

It is idempotent: running the same command again **updates** RustMail (new code and image) and keeps `deploy/.env`, your answers and your data.

The two sending questions are, roughly:

```text
What are you installing?
  1) Full RustMail — mail, calendar, documents and meetings for your team
  2) Dedicated sending server — only delivers outgoing mail from other RustMail installations

How will mail be sent to the Internet?
  1) Amazon SES (recommended) — the best deliverability for very little money; you must verify the domain and request to leave the "sandbox".
  2) Cloudflare Email Service — convenient if your DNS is already on Cloudflare; a recent service with volume limits.
  3) ZeptoMail — good deliverability for transactional mail; prepaid credits.
  4) Another SMTP server — any provider or your own RustMail sending server; you enter host and credentials.
  5) From this server (direct delivery) — no third parties or fees; requires port 25 open, reverse DNS (PTR) and warming up the IP.
```

For a provider it asks for the credentials (you can leave them empty and enter them later in the web app) and stores them, already encoded, in `RUSTMAIL_RELAY_URL`. With **direct delivery** (and always for the dedicated sending server role) it warns if outbound port 25 is blocked and, once started, runs the checks from [Sending mail](sending-mail.md#before-turning-it-on) and prints the exact records: A, MX, SPF with `ip4:`, DKIM, DMARC and the PTR you must request from your provider. For the dedicated sending server role it also creates the first credential for the other RustMail installations, opens 587 and 465 and shows you how to use it.

To test the unattended path without installing anything, `RUSTMAIL_DRY_RUN=1` validates the answers and writes the resulting `.env` to a temporary directory (or to `RUSTMAIL_DRY_RUN_DIR`) without touching packages, the firewall or Docker.

Unattended (for example, from cloud-init):

```sh
RUSTMAIL_DOMAIN=mail.example.com \
RUSTMAIL_MAIL_HOSTNAME=mx.example.com \
RUSTMAIL_INBOUND=smtp \
RUSTMAIL_TURN=no \
RUSTMAIL_NONINTERACTIVE=1 \
bash deploy/install.sh
```

| Variable | Values | Purpose |
| --- | --- | --- |
| `RUSTMAIL_DOMAIN` | e.g. `mail.example.com` | Web interface host name. Required when unattended. |
| `RUSTMAIL_MAIL_HOSTNAME` | e.g. `mx.example.com` | Mail server name (MX and SMTP greeting). |
| `RUSTMAIL_INBOUND` | `smtp` (default) or `cloudflare` | How mail from the Internet arrives. |
| `RUSTMAIL_WEB`, `CLOUDFLARE_TUNNEL_TOKEN` | `direct` (default) or `tunnel`, token | With `cloudflare` receiving: publish the web interface through Cloudflare Tunnel (no public IP needed) instead of Caddy on 80/443. |
| `RUSTMAIL_TURN` | `yes` or `no` (default) | Start coturn for meetings. |
| `RUSTMAIL_ROLE` | `full` (default) or `relay` | Full RustMail or dedicated sending server. |
| `RUSTMAIL_SEND` | `ses` (default), `cloudflare`, `zeptomail`, `smtp` or `direct` | How mail goes out. Always `direct` for the `relay` role. |
| `RUSTMAIL_SES_REGION` | e.g. `eu-west-1` | Amazon SES region. |
| `RUSTMAIL_SMTP_HOST`, `RUSTMAIL_SMTP_PORT` | e.g. `smtp.example.net`, `587` | Server and port (465 = TLS, 587 = STARTTLS) for `smtp`. |
| `RUSTMAIL_SMTP_USER`, `RUSTMAIL_SMTP_PASSWORD` | | SMTP credentials (for Cloudflare and ZeptoMail the token in `RUSTMAIL_SMTP_PASSWORD` is enough). Without them, configure them later in the web app. |
| `RUSTMAIL_RELAY_USER`, `RUSTMAIL_RELAY_PASSWORD`, `RUSTMAIL_RELAY_DOMAINS` | | `relay` role: first credential for the other RustMail installations and their sender domains (the password is generated if you don't provide one). |
| `RUSTMAIL_NONINTERACTIVE` | `1` | Ask nothing. |
| `RUSTMAIL_SKIP_OS_CHECK` | `1` | Try on an unsupported distribution. |
| `RUSTMAIL_DRY_RUN`, `RUSTMAIL_DRY_RUN_DIR` | `1`, path | Dry run: nothing is installed or started. |
| `RUSTMAIL_REPO_URL`, `RUSTMAIL_DIR` | git URL, path | One-line install: where to clone from (default: the official repository) and to (default `/opt/rustmail`). |
| `RUSTMAIL_IMAGE` | image | Prebuilt image to run (default `ghcr.io/vaxjc/rustmail:latest`); saved in `deploy/.env`. |
| `RUSTMAIL_BUILD` | `1` | Build the image on the server from the cloned code instead of downloading it. |

## Option 2: Docker Compose by hand

```sh
# Docker Engine + compose plugin: https://docs.docker.com/engine/install/
git clone https://github.com/vaxjc/rustmail.git /opt/rustmail
cd /opt/rustmail/deploy
cp .env.example .env && chmod 600 .env
openssl rand -hex 24            # use the output as POSTGRES_PASSWORD
nano .env                       # at least RUSTMAIL_DOMAIN, RUSTMAIL_BASE_URL, RUSTMAIL_HOSTNAME and POSTGRES_PASSWORD
docker compose pull && docker compose up -d   # prebuilt image; `up -d --build` compiles it instead (10-20 min)
docker compose ps
```

`POSTGRES_PASSWORD` is required (Compose refuses to start without it). Use letters and digits only, because it goes inside the database URL. It is only applied when the PostgreSQL volume is first created: changing it in `.env` later isn't enough, you'd also have to change it inside PostgreSQL.

What starts:

| Service | Ports | Notes |
| --- | --- | --- |
| `postgres` | None (only reachable inside the Compose network) | PostgreSQL 19, initialised with UTF-8. Data in the `rustmail_postgres-data` volume. RustMail waits for its healthcheck before starting and builds `RUSTMAIL_DATABASE_URL` from `POSTGRES_PASSWORD`. |
| `rustmail` | Host port 25 → container port 2525 (SMTP). The web app (8080) is **not** published. | Blobs (original messages, attachments, Drive files) in the `rustmail_rustmail-data` volume (`/data`); master key in `rustmail_rustmail-keys` (`/keys`). Runs as an unprivileged user (UID 10001). |
| `caddy` | 80, 443 and 443/udp | Obtains and renews the certificate for `RUSTMAIL_DOMAIN` and forwards everything to RustMail, WebSockets included. Certificates in the `rustmail_caddy-data` volume: don't delete it. |
| `coturn` | Host network (3478, 49160-49200/udp) | Only with the `turn` profile: `docker compose --profile turn up -d`. |
| `cloudflared` | None (outbound connection) | Only with the `tunnel` profile. |

All `deploy/.env` variables are in [Configuration](configuration.md).

## With Cloudflare

If you choose to receive through Cloudflare:

1. Get RustMail running with option 1 or 2 (`RUSTMAIL_INBOUND=cloudflare`). Without a public IP, use Cloudflare Tunnel: create a tunnel in the Cloudflare dashboard (Zero Trust → Networks → Tunnels) and publish `mail.example.com → http://rustmail:8080`. The installer asks for the tunnel token when you pick it (unattended: `RUSTMAIL_WEB=tunnel CLOUDFLARE_TUNNEL_TOKEN=…`) and starts only RustMail and the tunnel. By hand, save the token in `CLOUDFLARE_TUNNEL_TOKEN` and run (Caddy isn't needed; `postgres` starts automatically as a dependency):

   ```sh
   cd /opt/rustmail/deploy
   docker compose --profile tunnel up -d rustmail cloudflared
   ```

2. With a public IP and the Cloudflare proxy (orange cloud), first create the `A` record as **DNS only** (grey cloud) until Caddy has its certificate, then enable the proxy with SSL/TLS set to **Full (strict)**.
3. Enable Email Routing and deploy the Worker in `deploy/cloudflare/`. The steps are in [Receiving mail](receiving-mail.md#option-b-cloudflare-email-routing-manual) and in [`deploy/cloudflare/README.md`](../deploy/cloudflare/README.md).
4. If you want the **whole** mail path to go through Cloudflare, also use **Cloudflare Email Service** as the sending server (in beta): see [Sending mail](sending-mail.md#cloudflare-email-service).

In this mode you can comment out the `"25:2525"` line in `deploy/docker-compose.yml`. Cloudflare Workers doesn't run RustMail: the server is still yours; Cloudflare provides DNS, mail reception and the HTTPS edge.

## Option 3: binary with systemd (without Docker)

You need Rust 1.100+ and Node.js 24+ to build.

### PostgreSQL

Install PostgreSQL 16 or later (19 recommended) on the same machine or one reachable from it. On Debian and Ubuntu, the distribution packages (`postgresql`) or the PostgreSQL project's apt repository (`postgresql-19`) include ICU and the `unaccent` extension. Then create the role and the database once:

```sh
sudo -u postgres createuser -P rustmail          # prompts for the password
sudo -u postgres createdb -O rustmail rustmail
```

RustMail creates the `unaccent` extension in the first migration; if the `rustmail` role isn't allowed to, create it beforehand as a superuser: `sudo -u postgres psql -d rustmail -c 'CREATE EXTENSION IF NOT EXISTS unaccent'`.

For backups (`rustmail backup create|restore` and scheduled backups) the machine running RustMail also needs `pg_dump` and `pg_restore` (`postgresql-client`) with the **same or a newer major version** than the server. If they aren't in `PATH` or `/usr/lib/postgresql/*/bin`, set `RUSTMAIL_PG_BIN_DIR`.

### RustMail

```sh
cargo build --release
(cd web && npm ci && npm run build)

sudo useradd --system --home-dir /opt/rustmail --shell /usr/sbin/nologin rustmail
sudo install -D -m 755 target/release/rustmail /opt/rustmail/bin/rustmail
sudo mkdir -p /opt/rustmail/web && sudo cp -r web/dist /opt/rustmail/web/
sudo install -d -m 750 -o root -g rustmail /etc/rustmail
sudo install -m 640 -o root -g rustmail /dev/null /etc/rustmail/rustmail.env
sudoedit /etc/rustmail/rustmail.env
```

Minimal contents of `/etc/rustmail/rustmail.env`:

```sh
RUSTMAIL_DATABASE_URL=postgres://rustmail:PASSWORD@127.0.0.1:5432/rustmail
RUSTMAIL_HTTP_ADDR=127.0.0.1:8080
RUSTMAIL_SMTP_ADDR=0.0.0.0:25
RUSTMAIL_HOSTNAME=mx.example.com
RUSTMAIL_BASE_URL=https://mail.example.com
RUSTMAIL_VERIFY_AUTH=true
```

```sh
sudo cp deploy/systemd/rustmail.service /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable --now rustmail
journalctl -u rustmail -f
```

The unit starts after `postgresql.service`, stores blobs in `/var/lib/rustmail` and the master key for encryption at rest in `/var/lib/rustmail-keys/rustmail-master.key`, allows listening on port 25 without root (`CAP_NET_BIND_SERVICE`) and makes the rest of the system read-only. Migrations run automatically on startup. In front you need an HTTPS proxy that preserves the `Host` header; with Caddy, `/etc/caddy/Caddyfile`:

```text
mail.example.com {
	reverse_proxy 127.0.0.1:8080
}
```

## The master key (all options)

RustMail encrypts mail, files and secrets at rest ([Data at rest](security.md#encryption-at-rest)). On first startup it generates a **master key** and announces it in the log with a highlighted warning box:

| Installation | Where it is |
| --- | --- |
| Installer and Docker Compose | `rustmail-keys` volume, file `/keys/rustmail-master.key` inside the container |
| systemd | `/var/lib/rustmail-keys/rustmail-master.key` |
| Development | `rustmail-master.key` next to the `data/` directory |

**Copy it off the server now** (your organization's password manager, another machine): if the server or the volume is lost, backups are useless without it.

```sh
# Docker: print it so you can store it somewhere safe
docker compose exec rustmail cat /keys/rustmail-master.key
# systemd
sudo cat /var/lib/rustmail-keys/rustmail-master.key
```

If you'd rather create it yourself before the first startup (for example, in a secrets manager), generate one with `rustmail keys init` and pass it in `RUSTMAIL_MASTER_KEY` (base64) or as a `0600` file in `RUSTMAIL_MASTER_KEY_FILE`. If on any startup the key is missing or wrong, RustMail refuses to start and explains why: it never creates a new one over already encrypted data.

Message text and metadata live in PostgreSQL unencrypted so they can be searched: encrypt the disk or volume holding the database and keep it off the public network.

## Check that it works

```sh
# The web app responds (from the server itself, with Docker)
docker compose exec rustmail curl -fsS http://127.0.0.1:8080/api/setup
# {"needed":true,"hostname":"mx.example.com",...}

# SMTP responds (from ANOTHER machine, in mode A)
nc -v mx.example.com 25
# 220 mx.example.com ...
```

The Docker image includes a `HEALTHCHECK` that queries `/healthz` every 30 seconds; `docker compose ps` shows `healthy` when the server is up. `/readyz` also checks the database (see [Health checks and metrics](administration.md#health-checks-and-metrics)). If RustMail can't reach the database or a migration fails, it exits and the reason is in `docker compose logs rustmail` (or `journalctl -u rustmail`).

## Next step

Open `https://mail.example.com/setup` **as soon as it starts**: while no user exists, anyone who reaches that URL can complete the wizard and become the administrator. Continue with [Getting started](getting-started.md).
