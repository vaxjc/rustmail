# RustMail with Cloudflare (Email Routing + Worker + Tunnel/proxy)

This folder contains what you need to receive mail through **Cloudflare Email Routing** instead of
opening port 25 on your server.

> **What Cloudflare does and doesn't do.** The RustMail server (Rust, PostgreSQL, attachments on disk)
> **does not run on Cloudflare Workers**. It needs a machine of its own: a VPS, a server at home or in
> the office, or any container platform with persistent storage. Cloudflare provides DNS, mail
> reception (Email Routing + this Worker) and the HTTPS edge (proxy or Tunnel).
> RustMail is an independent project and is not affiliated with Cloudflare.

| File | Purpose |
|---|---|
| `worker.js` | Email Worker: receives each message and sends it to `POST /api/inbound` on your server. |
| `wrangler.toml` | Worker configuration for `wrangler deploy`. |
| `cloudflared-config.yml` | Example of a locally managed tunnel (server without a public IP, without Docker). |

## When to choose this mode

- Your provider blocks port 25 (very common with cloud providers and home networks).
- Your server has no public IP (Cloudflare Tunnel).
- You want inbound mail to arrive encrypted: Cloudflare accepts TLS from senders and the Worker delivers to
  RustMail over HTTPS. For now, RustMail **does not offer STARTTLS** on its direct SMTP.

Requirements: the mail domain must use Cloudflare DNS (the free plan is enough) and cannot have another
inbound mail service active at the same time (Email Routing replaces the MX records).

## 1. Expose RustMail over HTTPS

The Worker needs to reach `https://YOUR_DOMAIN/api/inbound`. Two ways:

### a) VPS with a public IP behind the Cloudflare proxy (orange cloud)

1. Deploy RustMail with Docker Compose (`deploy/install.sh` or `docs/DEPLOY.md`, option A).
2. In Cloudflare → DNS, create `A mail.example.com → SERVER_IP`. Leave it as **DNS only** (grey cloud)
   at first, until Caddy has obtained the certificate (`docker compose logs caddy`).
3. Turn on the proxy (orange cloud) and in **SSL/TLS → Overview** choose **Full (strict)**.
   Cloudflare lets `/.well-known/acme-challenge/` through over HTTP, so Caddy can renew.
4. WebSockets (real-time mail and meeting signalling) work through the proxy.

### b) Server without a public IP: Cloudflare Tunnel

`cloudflared` opens an outbound connection to Cloudflare; no open ports and no Caddy needed.

With Docker Compose (recommended):

1. Cloudflare Zero Trust → **Networks → Tunnels → Create a tunnel** (type *Cloudflared*), name it `rustmail`.
2. Copy the token shown and save it in `deploy/.env` as `CLOUDFLARE_TUNNEL_TOKEN=...`.
3. Under **Public hostnames** add `mail.example.com` → service `HTTP` → `rustmail:8080`.
4. Start only RustMail and the tunnel:
   ```bash
   cd deploy
   docker compose --profile tunnel up -d rustmail cloudflared
   ```

Without Docker (binary + systemd): use `cloudflared-config.yml` from this folder, which points to `http://127.0.0.1:8080`.

> With Tunnel, meetings work (signalling goes over WebSocket), but **you cannot host TURN on that same
> machine** because it receives no inbound UDP traffic. If you need it, use a TURN server on another
> machine with a public IP or a managed TURN service, and put it in `RUSTMAIL_ICE_SERVERS`.

In both cases `RUSTMAIL_BASE_URL` must be `https://mail.example.com`.

## 2. Enable Email Routing

1. Cloudflare → your domain (e.g. `example.com`) → **Email → Email Routing → Get started / Enable**.
2. Let Cloudflare add its **MX** records and the **SPF TXT** record (`include:_spf.mx.cloudflare.net`).
   If you already had MX records from another provider, Cloudflare will ask you to remove them.
3. If you send through a relay (Amazon SES, Resend…), **merge** the SPF entries into a single TXT record.
   A domain can only have one `v=spf1` record, for example:
   `v=spf1 include:_spf.mx.cloudflare.net include:amazonses.com ~all`

## 3. Deploy the Worker

You need Node.js 22.19 or later.

```bash
cd deploy/cloudflare
# Edit wrangler.toml: RUSTMAIL_INBOUND_URL = "https://mail.example.com/api/inbound"
npx wrangler login
npx wrangler deploy
```

## 4. Copy the RustMail secret to the Worker

1. In RustMail: **Admin → Sending and receiving**, choose **Cloudflare** as the receiving mode.
   There you see the inbound URL and the **secret** (you can rotate it whenever you want).
2. Store it in the Worker:
   ```bash
   npx wrangler secret put RUSTMAIL_INBOUND_SECRET
   # paste the secret and press Enter
   ```
   If you rotate the secret in RustMail, repeat this step right away: until they match, mail is
   rejected temporarily (senders will retry).

## 5. Send all mail to the Worker

Cloudflare → **Email → Email Routing → Routing rules**:

- **Catch-all address** → *Action:* **Send to a Worker** → *Destination:* `rustmail-email` → enable.

That way any `@example.com` address reaches RustMail, and RustMail decides: if the mailbox (or alias) does
not exist, it responds 404 and the Worker rejects the message with "Mailbox does not exist".
If you prefer, create per-address rules instead of the catch-all.

## 6. Test

1. Send a message from an external account to a RustMail user.
2. Watch the Worker live: `npx wrangler tail`.
3. In Cloudflare → Email Routing → **Activity** you'll see whether it was delivered, rejected or failed.
4. On the server: `docker compose logs -f rustmail`.

## Error handling

| RustMail responds | The Worker… | Result for the sender |
|---|---|---|
| `202` | finishes | delivered |
| `404` (mailbox does not exist) | `setReject("Mailbox does not exist")` | permanent bounce |
| `413` (too large) | `setReject("Message too large")` | permanent bounce |
| `401` (wrong secret) | throws an exception | failure; the message is not treated as delivered |
| `5xx`, timeout or network down | throws an exception | failure; the message is not treated as delivered |

When the Worker throws, Cloudflare does not accept the message and the sending server gets an error.
Well-configured mail servers treat that as temporary and retry for hours or days, but the exact behaviour
depends on the sender and on Cloudflare: if your server will be down for a long time, keep an eye on the
**Activity** tab.

Limits to keep in mind: Email Routing accepts messages up to 25 MiB, and the Worker reads the whole message
into memory (well within a Worker's memory limit).

## Security

- The secret is the only protection of `/api/inbound`: store it only with `wrangler secret`, never in `wrangler.toml`.
- If you use the Cloudflare proxy with WAF rules or *Bot Fight Mode*, make sure they don't block the Worker's
  requests to `/api/inbound` (check the security events if messages fail with 403).
