---
title: Receiving mail
description: The two ways RustMail receives mail from the Internet (direct SMTP on port 25 or Cloudflare Email Routing with a Worker), inbound encryption (STARTTLS, Let's Encrypt certificates, MTA-STS, TLS-RPT and DANE), the inbound secret, limits and what's still missing.
section: administrar
order: 4
---

# Receiving mail

RustMail receives mail from the Internet in one of two ways: sending servers connect directly to its port 25 (**direct SMTP**), or Cloudflare receives it and a Worker delivers it over HTTPS (**Cloudflare Email Routing**). Neither needs a paid provider. This page compares the two modes and explains how to set up each one, how to encrypt inbound mail (STARTTLS, MTA-STS, TLS-RPT and DANE), the inbound secret that protects Cloudflare mode, what RustMail checks on arrival and its current limitations.

## Comparison

| | **Direct SMTP** | **Cloudflare Email Routing** |
| --- | --- | --- |
| Inbound port 25 | Required. | Not needed. |
| Public IP | Required. | Optional (Cloudflare Tunnel). |
| Encryption from senders to you | Yes, with [STARTTLS](#inbound-encryption) as soon as there's a certificate (automatic Let's Encrypt or PEM files); mandatory for MTA-STS-capable senders in *Enforce* mode. | Yes: TLS to Cloudflare and HTTPS to RustMail. |
| DNS | Any provider. | The domain must use Cloudflare DNS. |
| PTR | Recommended. | Not needed. |
| Dependencies | None. | Cloudflare account (Email Routing is free). |
| Sender IP for SPF | The connecting IP. | The one the Worker sends in `X-Remote-IP`, if any. |

The active mode is chosen in **Admin → Sending and receiving → Receiving** (**Direct SMTP** or **Cloudflare Email Routing**) and changes what the DNS check expects. The SMTP server keeps listening in both modes; if you don't use it, close port 25 (with Docker, comment out the `"25:2525"` line).

## Option A: direct SMTP

1. Open inbound port 25 in your provider's and your server's firewall. Many cloud providers block it by default: ask for it to be unblocked or use option B.
2. DNS: `A mail.example.com → IP` and `MX example.com → 10 mail.example.com`.
3. Ask your server provider to set the IP's **PTR** to `mail.example.com`, which must match `RUSTMAIL_HOSTNAME`.
4. Check from **another** machine:

```sh
nc -v mail.example.com 25
# 220 mail.example.com ESMTP rustmail
```

5. Turn on encryption: **Admin → Encryption → Automatic certificate** (see [Inbound encryption](#inbound-encryption)).

### How the SMTP server responds

| Situation | Response |
| --- | --- |
| Message written to disk and queued | `250` |
| Recipient domain not managed by RustMail (relay attempt) | `550` at `RCPT TO`, without receiving the body |
| Address doesn't exist and there's no catch-all | `550` at `RCPT TO` |
| Message larger than the limit (declared with `SIZE` or actual) | `552` |
| More recipients than allowed | `452` (the sender sends the rest in another transaction) |
| Too many connections, idle timeout or too many errors | `421` and the connection is closed |
| Internal error on our side (disk, database) | `451`: the sender will retry later |
| `STARTTLS` with a certificate | `220` and the TLS handshake; then the client repeats `EHLO` (everything before is forgotten) |
| `STARTTLS` without a certificate | `454 4.7.0` (and it isn't advertised in `EHLO`) |
| `STARTTLS` inside an already encrypted session | `503 5.5.1` |
| `AUTH` | `502`: the MX doesn't accept authenticated submission |

Default limits:

| Limit | Value | Configurable |
| --- | --- | --- |
| Message size | 25 MiB | `RUSTMAIL_MAX_MESSAGE_BYTES` |
| Recipients per message | 50 | No |
| Simultaneous connections | 500 | No |
| Connections per IP | 10 | No |
| Idle timeout | 60 s | No |
| Bad commands per session | 10 | No |

Key guarantee: RustMail only answers `250` once the message is written to disk (with `fsync`) and queued. If anything fails before that, it answers `451` and the sender retries: no mail is lost.

## Inbound encryption

In direct SMTP mode, RustMail offers **STARTTLS** (RFC 3207) as soon as it has a certificate for the server name (`RUSTMAIL_HOSTNAME`). It's **opportunistic encryption**, as on any MX on the Internet: senders that can encrypt do; those that can't can still deliver in plain text. **MTA-STS** lets you make senders *require* encryption with a valid certificate; **TLS-RPT** has them report how it's going; and if your DNS has DNSSEC, there's **DANE**. All of it is managed in **Admin → Encryption** and on each domain's page.

### The mail server certificate

Two options; if you configure files, they take precedence over the automatic one:

1. **Automatic with Let's Encrypt (ACME).** In **Admin → Encryption → Automatic certificate (Let's Encrypt)**, check *Request and renew the certificate automatically* (by doing so you accept the Let's Encrypt terms of use) and optionally a contact email. RustMail requests the certificate for `RUSTMAIL_HOSTNAME`, installs it without restarting and **renews it 30 days before it expires**. If an attempt fails, it retries with increasing intervals (1 h, 2 h, 4 h… up to 24 h) and shows the error. **Renew now** forces an attempt. How it proves the name is its own:
   - **HTTP (HTTP-01):** Let's Encrypt visits `http://<server>/.well-known/acme-challenge/<token>` and RustMail answers. The MX name must resolve to your server and **port 80** must reach RustMail. With the bundled Caddy, if the MX has the same name as the web app there's nothing to do (Caddy redirects to HTTPS and passes that path to RustMail); if it's a different name, add to the `Caddyfile`:

     ```caddy
     http://mail.example.com {
     	reverse_proxy rustmail:8080
     }
     ```

   - **DNS (DNS-01) via Cloudflare:** if you connected Cloudflare (see below) and it manages the MX's zone, RustMail publishes a temporary TXT record `_acme-challenge.<server>`, waits a few seconds and deletes it when done. Port 80 isn't needed. The token needs *Zone · DNS · Edit*.
   - **Automatic** (default): DNS if Cloudflare is connected and sees the MX's zone; otherwise HTTP.

   With *Use the Let's Encrypt test environment (staging)*, Let's Encrypt's staging directory is used: no issuance limits, but nobody accepts its certificates (useful for testing the flow). The ACME account is stored in the database; the certificate and its key in `RUSTMAIL_TLS_DIR/acme/` (by default `data/tls/acme/`, the key with `0600` permissions). The server name must be public: with names such as `mx.localhost` or `*.test`, RustMail doesn't try and explains why.

2. **PEM files** you already have (from Caddy, certbot, your CA…): `RUSTMAIL_TLS_CERT` (full chain) and `RUSTMAIL_TLS_KEY` (private key, PKCS#8, PKCS#1 or SEC1). RustMail checks that the key matches the certificate, looks every `RUSTMAIL_TLS_RELOAD_SECS` (30 s) for changes to the files and **hot-reloads them**; if the new ones are broken, it keeps the previous ones and shows the error in Admin.

| Variable | Default | What it does |
| --- | --- | --- |
| `RUSTMAIL_TLS_CERT`, `RUSTMAIL_TLS_KEY` | (empty) | Certificate and key in PEM. Set both. If present, ACME isn't used. |
| `RUSTMAIL_TLS_RELOAD_SECS` | `30` | How often the PEM files are checked for changes. |
| `RUSTMAIL_TLS_DIR` | `data/tls` | Where RustMail stores the ACME certificate and keys. |
| `RUSTMAIL_SMTPS_ADDR` | (empty) | Extra listener with **implicit TLS** (port 465 style), e.g. `0.0.0.0:4650`. Without a certificate, it drops connections. |
| `RUSTMAIL_ACME` | `false` | Initial value of *Request the certificate automatically* (what's saved in Admin takes precedence). |
| `RUSTMAIL_ACME_EMAIL` | (empty) | Initial value of the contact email. |
| `RUSTMAIL_ACME_STAGING` | `false` | Initial value of *test environment*. |
| `RUSTMAIL_ACME_CHALLENGE` | `auto` | Initial challenge: `auto`, `http-01` or `dns-01`. |
| `RUSTMAIL_ACME_DIRECTORY` | (empty) | Custom ACME directory (e.g. a test Pebble); takes precedence over *staging*. |
| `RUSTMAIL_ACME_CA_ROOT` | (empty) | PEM root certificate to trust that custom directory. |

### STARTTLS in SMTP

- `EHLO` advertises `STARTTLS` only if there's a certificate and the session isn't encrypted yet. A newly issued certificate is used on the next connection (and on the next `EHLO` of open ones), without restarting.
- After the `220` reply and the TLS handshake (TLS 1.2 or 1.3), RustMail **forgets everything** from before (`EHLO` domain, sender, recipients), as RFC 3207 requires; the client must send `EHLO` again. Anything the client sent in plain text after `STARTTLS` is **discarded** (this prevents command injection into the encrypted connection).
- A second `STARTTLS` inside TLS gets `503`.
- Each message received over TLS gets `with ESMTPS` plus the version and cipher (`(using TLSv1.3 with cipher TLS13_AES_256_GCM_SHA384)`) in our `Received` header, and these are stored with the message (`tls_version` and `tls_cipher` columns).
- **Requiring TLS for username/password submission** doesn't apply: the MX doesn't accept `AUTH` (there's no authenticated SMTP submission). Plain-text mail from other servers is still accepted; to ask senders to encrypt, use MTA-STS.

To check from another machine:

```sh
openssl s_client -starttls smtp -connect mail.example.com:25 -servername mail.example.com -brief </dev/null
# Protocol version: TLSv1.3 … Verification: OK
```

### MTA-STS (per domain)

In **Admin → Domains → (domain) → Inbound encryption (MTA-STS)**, choose:

| Mode | What compatible senders do |
| --- | --- |
| **Off** | Nothing special (they encrypt if they can). |
| **Testing** (`testing`) | They check TLS and the MX certificate and report failures through TLS-RPT, but deliver anyway. |
| **Enforce** (`enforce`) | They only deliver over TLS with a valid certificate for the listed MX; otherwise they retry and eventually bounce the mail. |

**Enforce** can only be turned on if the MX certificate is valid for its name, current and issued by a public CA (not self-signed or staging); otherwise RustMail refuses and says why. With Cloudflare Email Routing receiving, the policy lists `*.mx.cloudflare.net`, whose certificates are public, and *Enforce* doesn't depend on RustMail's certificate. Recommendation: one or two weeks in *Testing* with no failures in the reports before switching to *Enforce*.

RustMail serves the policy at `https://mta-sts.<domain>/.well-known/mta-sts.txt`, choosing the domain from the `Host` header; HTTPS for that name is provided by your proxy or Cloudflare. Records to publish (the domain page shows them with a copy button and the DNS check tells you whether they're right):

| Type | Name | Value |
| --- | --- | --- |
| `CNAME` | `mta-sts.example.com` | RustMail's public name (the one in `RUSTMAIL_BASE_URL`). |
| `TXT` | `_mta-sts.example.com` | `v=STSv1; id=<id>`. The `id` is a digest of the policy and **changes every time you change it** (mode, `max_age`, MX): update it so senders fetch it again. |
| `TXT` | `_smtp._tls.example.com` | `v=TLSRPTv1; rua=mailto:tlsrpt@example.com` |

With the bundled Caddy, add the name to RustMail's site so Caddy gets its certificate (Caddy preserves `Host`):

```caddy
{$RUSTMAIL_DOMAIN}, mta-sts.example.com {
	reverse_proxy rustmail:8080
}
```

`max_age` (how long senders remember the policy) is chosen on the domain page: 1 day by default in *Testing* and 1 week in *Enforce*. When you **turn off** MTA-STS, RustMail keeps serving `mode: none` (with a new `id`) for the previous `max_age`, as RFC 8461 requires, and tells you until when to keep the records; after that, delete them.

**With Cloudflare connected**, **Publish to Cloudflare** creates the `mta-sts` CNAME behind Cloudflare's proxy (which provides HTTPS), creates or updates the `_mta-sts` TXT record with the current `id`, and the `_smtp._tls` TXT record. If `mta-sts.<domain>` already exists, it leaves it alone. If you use Cloudflare Tunnel, also add `mta-sts.<domain>` to the tunnel configuration.

### TLS-RPT: reports from senders

With the `_smtp._tls` TXT record published, senders that apply MTA-STS or DANE send a daily JSON report (usually gzip-compressed) to `tlsrpt@<domain>`. **You don't need to create that mailbox**: RustMail accepts that address on all its domains (unless a user or alias with that name exists), extracts the `application/tlsrpt+gzip` or `+json` attachments, stores the policies for your domains (ignoring the rest and duplicate reports) and summarizes them in **Admin → Encryption → Encryption reports (TLS-RPT)**: encrypted and failed sessions per sending organization and the most common failure types (`certificate-expired`, `starttls-not-supported`, `certificate-host-mismatch`…), for the last 30 days. Reports don't show up in any mailbox.

### DANE (TLSA)

If your MX's zone has **DNSSEC**, you can publish a TLSA record so DANE-capable senders check the certificate's key:

```
_25._tcp.mail.example.com. TLSA 3 1 1 <SHA-256 of the public key>
```

**Admin → Encryption → DANE** shows it ready to copy. The domain's DNS check includes it when it detects DNSSEC (DS record) or when a TLSA record is already published, and warns if none matches the current key. Without DNSSEC, DANE is useless: senders ignore it.

Key handling:

- With the automatic certificate, RustMail **keeps the same key** on every renewal, so the TLSA record doesn't change every 60 days.
- It always has a **next key** ready and shows its TLSA record: **publish it now, alongside the current one**. To switch keys, wait at least twice the TTL of those records and press **Rotate to the next key**: RustMail requests a certificate with it and prepares another one. Once the new key is in use, delete the old TLSA record and publish the one for the new next key.
- If you rotate the key (or change certificate files) **without** first publishing its TLSA record, DANE-capable senders will stop delivering to you until you publish it.
- With file-based certificates, rotation is up to you: publish the new key's TLSA record before changing the files.

RustMail doesn't publish TLSA records on its own, except with **Publish to Cloudflare** when Cloudflare has DNSSEC enabled on the MX's zone (it publishes the current key's and the next key's).

### Via the API

| Route | What it does |
| --- | --- |
| `GET /api/admin/mail-tls` | Certificate (names, issuer, expiry), STARTTLS, ACME status and current and next TLSA. |
| `PUT /api/admin/mail-tls/acme` `{enabled, email, staging, challenge}` | ACME settings (`challenge`: `auto`, `http-01`, `dns-01`). |
| `POST /api/admin/mail-tls/acme/renew` | Requests the certificate now. |
| `POST /api/admin/mail-tls/acme/rotate-key` | The next (immediate) issuance uses the next key. |
| `GET /api/admin/mail-tls/reports` | TLS-RPT summary for the last 30 days. |
| `GET /api/admin/domains/{id}/mail-tls` | The domain's MTA-STS: mode, served policy, `id` and records. |
| `PUT /api/admin/domains/{id}/mail-tls` `{mode, max_age}` | `off`, `testing` or `enforce` (`409` if it can't be enforced). |
| `POST /api/admin/domains/{id}/mail-tls/cloudflare` | Publishes the records to Cloudflare (list of steps, like the Cloudflare setup). |
| `GET /.well-known/mta-sts.txt` | The policy for the `Host` domain (`mta-sts.<domain>`), no session. |
| `GET /.well-known/acme-challenge/{token}` | Answer to the HTTP-01 challenge, no session. |

## Automatic setup with Cloudflare

If the domain uses Cloudflare DNS, RustMail can do the steps of option B (receiving) and of [Cloudflare Email Service](sending-mail.md#cloudflare-email-service) (sending) by itself. It's in **Admin → Domains → (your domain) → Set up with Cloudflare**, and also in the CLI (`rustmail-cli admin cloudflare …`) and the API. The page says whether the domain's DNS is at Cloudflare. There are two ways to connect:

- **Connect with Cloudflare** (one click): you give permission on Cloudflare's page and, when you come back, RustMail sets up receiving and sending on its own. It needs an OAuth client in your Cloudflare account, which you create once.
- **With an API token**: you create it from a link and paste it.

### Connect with Cloudflare

Cloudflare has no OAuth client shared by every RustMail server: each server uses its own, because the address Cloudflare sends you back to is your server's. To prepare it, once:

1. In the Cloudflare dashboard, **Manage Account → OAuth clients**, create a client. It can stay private: it's only for your own account.
2. As the redirect URL, paste the one shown on the domain page: `https://<your server>/api/admin/cloudflare/oauth/callback`.
3. Response type **Code**, grant types **Authorization Code** and **Refresh Token**, and token authentication method **None (PKCE)**: there's no secret to keep.
4. Add these permissions: `zone.read` (*Zone: Read*), `dns.write` (*DNS: Edit*), `zone-settings.write` (*Zone Settings: Edit*), `email-routing-rule.write` (*Email Routing Rules: Edit*), `workers-scripts.edit` (*Workers: Edit*) and `email-sending.write` (*Email Sending: Edit*). `offline_access` comes with *Refresh Token*.
5. In **Workers & Pages → Create → Hello World**, create an empty Worker named `rustmail-email`. *Workers: Edit* lets RustMail update that Worker but not create it; *Workers: Admin* could create it, and also delete any other Worker in your account.
6. Paste the **client ID** into RustMail and save, or set it with `RUSTMAIL_CLOUDFLARE_CLIENT_ID`.

From then on, **Connect with Cloudflare** is one click. The setup that runs when you come back never replaces anything of yours without asking: if the domain has another provider's MX records it stops and shows them, and if another sending server is in use it leaves it in place. RustMail renews the permission by itself, and **Disconnect** gives it back to Cloudflare.

With this connection, mail is sent through Cloudflare's HTTP API instead of SMTP. If you disconnect, RustMail stops using Cloudflare for sending and you'll need another sending server.

### With an API token

**In three steps:** (1) press **Create the token in Cloudflare**: Cloudflare's form opens with the permissions already checked (Cloudflare's official URL template); press *Continue to summary* and *Create Token*; (2) paste the secret into RustMail and press **Connect**; (3) press **Set up everything**, which does receiving and sending in one go.

The link preselects all your accounts and zones: if you want, restrict it to your domains before creating the token. If Cloudflare doesn't recognize one of the permissions in the link, it silently omits it; in that case RustMail will tell you which one is missing when setting up.

**1. The token** (if you'd rather create it by hand: *My Profile → API Tokens → Create Token → Custom token*) needs these permissions:

| Permission | Access | What for |
| --- | --- | --- |
| Zone · DNS | Edit | Publish records and remove another provider's MX records (only if you confirm). |
| Zone · Zone | Read | Find the domain's zone. |
| Zone · Zone Settings | Edit | Turn on Email Routing. |
| Zone · Email Routing Rules | Edit | Route mail to the Worker (catch-all rule). |
| Account · Workers Scripts | Edit | Deploy RustMail's Email Worker. |
| Account · Email Sending | Edit | Sending only: register the domain in Email Service and SMTP. |

Under *Zone Resources* choose your domains and under *Account Resources* your account. Paste the token's **secret** (not its ID) into RustMail; it's verified before saving, stored in the server's database and **never shown again**.

**2. Receive.** When you press **Set up receiving**, RustMail:

1. Deploys the `rustmail-email` Worker with the **public URL** of `/api/inbound` (must be HTTPS) and the **inbound secret** as a Worker secret.
2. If the domain has MX records from **another provider**, it stops and shows them to you; it only deletes them if you check *Replace those MX records* (`--replace-mx` in the CLI). That service will stop receiving the domain's mail.
3. Turns on Email Routing: Cloudflare publishes its MX and SPF records. If the domain already has an SPF record, RustMail adds Cloudflare to it.
4. Sets the zone's **catch-all** rule to the Worker (for a subdomain, [one rule per address](#subdomains-in-cloudflare) instead). All the domain's mail reaches RustMail and RustMail rejects mailboxes that don't exist, so you don't need a rule per user or alias. Any custom rules you already had in Cloudflare still take priority.
5. Switches RustMail's receiving mode to **Cloudflare**.

**3. Send.** **Set up sending** registers the domain in Email Service, publishes the records Cloudflare asks for (DKIM, SPF, DMARC…) and, if you check it, sets Cloudflare as the sending server with the same token. If the domain already has an SPF record, RustMail adds Cloudflare to it and keeps what was there; it never creates a second one (two SPF records invalidate both). If they can't be merged safely, it warns you so you can do it by hand.

Each step is listed (done, already there, warning or error); if something fails halfway, you'll know exactly what changed. Running it again is safe: whatever is already right is skipped. With a token, **Disconnect** only forgets it; what's set up in Cloudflare keeps working.

### Subdomains in Cloudflare

Cloudflare's catch-all rule only covers the zone's own name. If your mail domain is **below** its zone (`mail.example.com` in the zone `example.com`), RustMail creates one Email Routing rule for each address (mailboxes and aliases) and keeps them up to date: a new address gets its rule in about 15 seconds. Rules you created yourself are left alone. The mail and the catch-all rule of `example.com` aren't touched.

This has limits that come from Cloudflare:

- At most 200 rules per zone, and addresses of up to 90 characters.
- Only addresses that exist in RustMail arrive. Variants such as `ana+shop@mail.example.com`, a catch-all configured in RustMail and the return addresses of forwarded mail have no rule, so Cloudflare rejects them.

If you need any of that, use the zone's own name as the mail domain, or [direct SMTP](#option-a-direct-smtp).

**Via API or CLI.** The same operations, for administrators:

| Route | CLI | What it does |
| --- | --- | --- |
| `GET /api/admin/cloudflare` | `rustmail-cli admin cloudflare status` | Whether there's a token and which zones it sees. |
| `PUT /api/admin/cloudflare` `{token, worker_name?}` | `rustmail-cli admin cloudflare connect [--worker NAME]` | Verifies and saves the token. |
| `DELETE /api/admin/cloudflare` | `rustmail-cli admin cloudflare disconnect` | Forgets the token, or gives the OAuth permission back. |
| `PUT /api/admin/cloudflare/oauth` `{client_id}`, `POST /api/admin/cloudflare/oauth/start` `{next?}` | — | Saves the OAuth client ID and starts **Connect with Cloudflare** (it needs a browser). |
| `GET /api/admin/domains/{id}/cloudflare` | `rustmail-cli admin cloudflare check DOMAIN` | Receiving and sending status for the domain. |
| `POST /api/admin/domains/{id}/cloudflare/receive` `{inbound_url?, replace_mx?}` | `rustmail-cli admin cloudflare receive DOMAIN [--url URL] [--replace-mx]` | Step 2 (receive). Without `replace_mx`, if there are MX records from another provider it answers `409` and changes nothing. |
| `POST /api/admin/domains/{id}/cloudflare/send` `{set_relay?}` | `rustmail-cli admin cloudflare send DOMAIN [--set-relay]` | Step 3 (send). |

Both `POST` routes return the list of steps (`steps`); if one fails, the response is `200` with `ok: false` and what was done up to that point (the CLI exits with an error). Cloudflare errors come back as `502` with Cloudflare's message. `curl` examples in [API](api-http.md#set-up-cloudflare) and full schemas in `/api/openapi.json`.

**Caveats.** The Email Service (sending) routes of Cloudflare's API are in **beta** and may change. Of the permissions preselected by the **Create the token in Cloudflare** link, two (*Email Routing Rules* and *Email Sending*) use identifiers we haven't been able to verify against Cloudflare's documentation: if they don't appear checked when you create the token, add them by hand following the table above.

How it works: RustMail uses a single catch-all rule (one rule per address only for subdomains) and doesn't need D1, R2 or queues in Cloudflare: the Worker only forwards the message to your server.

## Option B: Cloudflare Email Routing (manual)

If you'd rather not give RustMail a token, these are the same steps done by hand. Cloudflare receives your domain's mail and an **Email Worker** forwards it to `POST /api/inbound` on your server. The files are in `deploy/cloudflare/` and the detailed guide in [`deploy/cloudflare/README.md`](../deploy/cloudflare/README.md).

1. **Expose RustMail over HTTPS**: with a public IP behind Cloudflare's proxy (SSL/TLS set to **Full (strict)**) or with **Cloudflare Tunnel** if you don't have a public IP. See [Installation](installation.md#with-cloudflare).
2. **Turn on Email Routing** for the domain (*Email → Email Routing*). Cloudflare adds its MX records and the SPF `include:_spf.mx.cloudflare.net`. If you already had another SPF record, merge them into one.
3. **In RustMail**, **Admin → Sending and receiving → Receiving**: choose **Cloudflare Email Routing** and save. Under **Details for the Cloudflare Worker** you'll see the **Inbound URL** (`https://mail.example.com/api/inbound`) and the **Shared secret**.
4. **Deploy the Worker** (you need Node.js 22.19 or later):

```sh
cd deploy/cloudflare
# In wrangler.toml: RUSTMAIL_INBOUND_URL = "https://mail.example.com/api/inbound"
npx wrangler login
npx wrangler deploy
npx wrangler secret put RUSTMAIL_INBOUND_SECRET   # paste RustMail's secret
```

5. In *Email Routing → Routing rules*: **Catch-all → Send to a Worker → rustmail-email**.
6. Send a test message from outside and check *Email Routing → Activity* and `npx wrangler tail` if it doesn't arrive.

The Worker rejects, at Cloudflare itself, messages that are too large (25 MiB by default, `RUSTMAIL_MAX_BYTES`) and addresses RustMail doesn't know, so the sender gets the bounce just as with direct SMTP.

To also send **outgoing** mail through Cloudflare, set up **Cloudflare Email Service** as the sending server: see [Sending mail](sending-mail.md#cloudflare-email-service).

### The inbound secret

`/api/inbound` doesn't use sessions or API keys: it's protected by a **shared secret** between RustMail and the Worker.

- It's a random string of 64 hexadecimal characters that RustMail generates the first time it's needed and stores in its database.
- The Worker sends it in `Authorization: Bearer <secret>`. RustMail compares it in constant time; if it doesn't match it answers `401` and the message isn't accepted.
- **Generate new secret** rotates it immediately: the previous secret stops working, so update the Worker's right away (`npx wrangler secret put RUSTMAIL_INBOUND_SECRET`). Until you do, Cloudflare can't deliver.
- Store it only in `wrangler secret`, never in `wrangler.toml` or in a repository.

The Worker's request:

| Header | Content |
| --- | --- |
| `Authorization` | `Bearer <secret>` |
| `X-Envelope-From` | Envelope sender (empty for bounces). |
| `X-Envelope-To` | Comma-separated recipients (at most 100). |
| `X-Remote-IP` | IP of the sending server, for SPF (optional). |
| Body | Raw RFC 5322 message, `Content-Type: message/rfc822`. |

| Response | Meaning |
| --- | --- |
| `202 {"ok": true, "rejected": [...]}` | Accepted for the existing recipients; `rejected` lists those that don't exist. |
| `401` | Wrong secret. |
| `404` | No recipient exists. |
| `413` | Larger than the maximum size. |

## What RustMail does with each message

Whichever way it arrives, the path is the same: check recipients → store the original message on disk → queue it → a worker processes it:

1. **SPF, DKIM and DMARC** evaluated by RustMail by querying DNS (with `RUSTMAIL_VERIFY_AUTH=true`). Whatever the sender writes in `Authentication-Results` is ignored.
2. MIME parsing: sender, recipients, subject, text and HTML body (up to 2 MiB of each is stored for display and search), attachments.
3. **Thread**: it joins an existing conversation or starts a new one (see [Mail](mail.md#conversations)).
4. **Category**: Primary, Promotions or Notifications (see [Inbox tabs](mail.md#inbox-tabs)).
5. It's stored in the **Inbox** of each recipient mailbox (for an alias, in that of each target user) and the web app is notified in real time.

If the message can't be parsed, the job is marked as failed without retries; if the error is temporary (disk, database), it's retried. Reprocessing never duplicates a message.

## Current limitations

- **Opportunistic encryption**: without MTA-STS in *Enforce* (or DANE), a sender can still deliver in plain text and a network attacker could force that. MTA-STS is only honored by senders that implement it.
- **MTA-STS needs HTTPS on `mta-sts.<domain>`**: RustMail serves the policy, but the certificate for that name comes from your proxy (Caddy) or Cloudflare.
- **A single certificate** for the MX name (`RUSTMAIL_HOSTNAME`): no SNI with several certificates and no separate MX per domain.
- **DANE** isn't published automatically (except with Cloudflare and DNSSEC enabled) and key rotation is manual.
- **No spam filter** beyond SPF/DKIM/DMARC: no blocklists (DNSBL), greylisting or Bayesian filters. A message that fails DMARC is still delivered to the Inbox, with a visible warning.
- **No authenticated submission** on ports 587/465: desktop and mobile clients can't send through RustMail, nor read over IMAP or POP3.
- With a single server, if it's down, senders keep retrying for days (standard SMTP behavior); there's no secondary MX.

All of this is on the [Roadmap](roadmap.md).
