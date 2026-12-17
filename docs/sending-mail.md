---
title: Sending mail
description: How mail leaves RustMail (through a provider such as Amazon SES, Cloudflare Email Service or ZeptoMail, directly from your server, or through a dedicated sending server), how to test it and how the queue and retries work.
section: administrar
order: 3
---

# Sending mail

There are three ways to get your mail to addresses on other domains:

| Method | Pros | Cons |
| --- | --- | --- |
| **Sending provider** (SMTP relay): Amazon SES (recommended), Cloudflare Email Service, ZeptoMail or another | The provider takes care of reputation, retries with each destination and (usually) DKIM. Works even if your cloud blocks port 25. | A third party sees your mail; quotas and verification. |
| **Direct delivery** from this server | No third parties or quotas. RustMail signs DKIM, looks up MX records, retries for days and reports bounces. | Requires outbound port 25 open, a PTR record, a clean IP and **warming it up** gradually. |
| **Your own RustMail server** (dedicated sending server) | One machine with a good IP delivers mail for several RustMail installations, which send to it with a username and password. | You have to maintain that machine and its reputation. |

This page covers all three: how to configure them from the web app (or the installer), the Cloudflare Email Service and Amazon SES guides, [direct delivery](#direct-delivery-from-your-server), the [dedicated sending server](#dedicated-sending-server), test sending and the queues with their retries.

## Do I need a sending provider?

| To… | Do you need a provider? |
| --- | --- |
| **Receive** mail from the Internet | **No.** Through direct SMTP on port 25 or through Cloudflare Email Routing (free). See [Receiving mail](receiving-mail.md). |
| Mail **between users of the same RustMail server** | **No.** It's delivered inside the server itself. |
| **Send** to addresses on other domains | **Recommended**, but not required: RustMail can also [deliver directly](#direct-delivery-from-your-server). |

Direct delivery has requirements many installations don't meet: **outbound** port 25 open (blocked by almost every large cloud), an IP with a good reputation, a PTR record and weeks of warm-up. So if you're not sure what to choose, use a relay: it takes care of reputation and retries with each destination.

If you use Cloudflare in both directions, the whole mail path can live in Cloudflare: **Email Routing + Worker** for inbound and **Email Service** for outbound.

Without a configured provider, mail to external addresses stays in the queue, fails after a few minutes of retries and shows up as **Failed** in **Admin → Queue** (see [Queue and retries](#queue-and-retries)).

## Configuring it in RustMail

The method is chosen in the setup wizard (the **Sending email** step), in the installer (`RUSTMAIL_SEND`) or in **Admin → Sending mode**, which offers the same options with their credentials and a **Test** button. The relay details can also be edited in **Admin → Sending and receiving → Sending server (outbound SMTP)**:

| Field | What to enter |
| --- | --- |
| Provider | A template: Cloudflare Email Service, Amazon SES (with a region selector), Resend, Postmark, Mailgun, Brevo, SendGrid, ZeptoMail, **Your own RustMail server** or **Other**. It fills in server, port, security and, if fixed, the username. |
| Server (host) | For example `email-smtp.eu-west-1.amazonaws.com`. |
| Port | Usually 465 with TLS or 587 with STARTTLS. |
| Security | **TLS** (implicit TLS, usually 465), **STARTTLS** (required, usually 587) or **None** (not recommended; only for a relay on the same machine or a private network). |
| Username and password | The provider's **SMTP** credentials. The password isn't shown again; if you leave the field empty when saving, the current one is kept. |

**Remove sending server** deletes the saved configuration.

It can also be set with the `RUSTMAIL_RELAY_URL` variable (see [Configuration](configuration.md)). If both exist, **the web setting wins**; when you remove the web setting, the variable is used again. The page shows where the active configuration comes from.

```sh
RUSTMAIL_RELAY_URL='smtps://USERNAME:PASSWORD@host:465'              # implicit TLS
RUSTMAIL_RELAY_URL='smtp://USERNAME:PASSWORD@host:587?tls=required'   # STARTTLS
```

In the URL, special characters in the username and password must be percent-encoded (`/` → `%2F`, `+` → `%2B`, `=` → `%3D`, `@` → `%40`). The web app avoids this problem, which is why it's the recommended option.

Either way, the sender of each message is the address of the user sending it (`ana@example.com`): the domain must be verified with the provider.

## Automatic setup with a provider

In **Admin → Domains → (your domain) → Send with another service**, RustMail sets up **Resend**, **SendGrid**, **Mailgun**, **Postmark** or **Amazon SES** for you. It registers the domain with the service, takes care of the DNS records, waits for the service to verify them and then starts sending through it. Until that moment your current sending server doesn't change.

| Service | What you provide | What RustMail keeps |
| --- | --- | --- |
| Resend | Nothing (**Connect with Resend**, if RustMail is served over HTTPS) or a *Full access* API key. | A new key that can only send. |
| SendGrid | An API key with *Full Access*, or with Sender Authentication and API Keys. | A new key that can only send. |
| Mailgun | An account API key, and the region. | An SMTP user for the domain. |
| Postmark | The *Account API Token*. | The token of a Postmark server named *RustMail*. |
| Amazon SES | An IAM user's access key with SES permissions, and the region. | The access key ID and the SMTP password derived from the key. |

The key you paste is only used for the setup and isn't saved.

**DNS records.** If [Cloudflare is connected](receiving-mail.md#automatic-setup-with-cloudflare) and has the domain, the records are published on their own. Otherwise the page lists them so you can copy them to your DNS provider (some services also offer a link that adds them for you). Verification usually takes a few minutes: with the page open it's checked every 20 seconds for about 5 minutes, and pressing the button again later carries on from there.

**Several domains.** All of RustMail's domains use the same sending server. Set up each one with the same service. With Mailgun the credentials belong to one domain, so the others couldn't send: use another service if you have more than one.

**What it can't do for you.** New SES, SendGrid, Mailgun or Postmark accounts may be limited until the service approves them (in SES, the *sandbox*). RustMail warns you when the service reports it, but asking for approval is up to you. Brevo and ZeptoMail are configured by hand.

Via API: `GET` and `POST /api/admin/domains/{id}/sending-setup`; see [API](api-http.md#set-up-a-sending-service). There's no CLI command for this yet.

## Cloudflare Email Service

> **Shortcut:** once Cloudflare is connected, RustMail does these steps by itself from the domain page. See [Automatic setup with Cloudflare](receiving-mail.md#automatic-setup-with-cloudflare).

Cloudflare **Email Service** sends mail to any recipient from a domain you have on Cloudflare. It offers a Workers binding, a REST API and **authenticated SMTP**, which is what RustMail uses. It's in **public beta** (SMTP too), so its behavior and terms may change.

1. **Register the domain in Email Service** in the same Cloudflare account (Cloudflare dashboard → *Email* → *Email Service*, or the official guide: <https://developers.cloudflare.com/email-service/get-started/send-emails/>). Cloudflare publishes the required SPF and DKIM records in your zone.
2. **Create an API token** in *My Profile → API Tokens* with the **Email Sending: Edit** permission, limited to that account. Save it: it's shown only once.
3. **In RustMail**, the **Cloudflare Email Service** template:

   | Field | Value |
   | --- | --- |
   | Server | `smtp.mx.cloudflare.net` |
   | Port | `465` |
   | Security | TLS |
   | Username | `api_token` (literally) |
   | Password | The API token from step 2 |

4. **SPF**: the DNS check expects `include:_spf.mx.cloudflare.net` in the domain's SPF record. If you also receive with Email Routing, it's the same `include`: a single `v=spf1 include:_spf.mx.cloudflare.net ~all` record covers both.
5. **Test** with **Send test email** and then with a real message to an external account.

**Pricing and limits.** According to secondary sources (December 2026), sending is included in the **Workers Paid** plan (USD 5/month) with 3,000 emails per month, then costs about USD 0.35 per 1,000; on the **Free** plan you can only send to verified addresses in your own account. **Check Cloudflare's pricing page** before deciding: it may change, especially while the service is in beta.

## Amazon SES step by step

1. **Choose a region.** In the AWS console, open *Amazon Simple Email Service* in the region you want to send from (for example `eu-west-1`). Identities, credentials and quota are **per region**.
2. **Create the domain identity.** *Configuration → Identities → Create identity → Domain*: `example.com`. Leave **Easy DKIM** on (RSA 2048). SES gives you **three CNAME records** `xxxx._domainkey.example.com → xxxx.dkim.amazonses.com`: create them as is (on Cloudflare, unproxied). Within minutes the identity becomes *Verified*.
3. **(Recommended) Custom MAIL FROM.** In the identity → *Custom MAIL FROM domain*, for example `bounce.example.com`, with the records SES gives you:
   - `MX bounce.example.com → 10 feedback-smtp.<region>.amazonses.com`
   - `TXT bounce.example.com → "v=spf1 include:amazonses.com ~all"`

   This aligns SPF with your domain for DMARC. Without it, DMARC relies on DKIM alone, which is also enough.
4. **Create SMTP credentials.** *SMTP settings → Create SMTP credentials*. AWS creates an IAM user with sending permission and shows you an **SMTP username** and **SMTP password** (only once).

   | SES SMTP credentials | IAM access keys |
   | --- | --- |
   | The ones RustMail needs. | **Don't** work as SMTP username/password. |
   | The password is derived from an IAM key and is **region-specific**. | Valid for the AWS API in any region. |
   | The server is `email-smtp.<region>.amazonaws.com`. | — |

5. **Leave the sandbox.** New accounts can only send to verified addresses, with a low daily limit. *Account dashboard → Request production access*: describe your use (your organization's business mail, no bulk sending, how you handle bounces and complaints). It's usually resolved in a day or two. Meanwhile, verify your own address in *Identities* to test.
6. **Configure RustMail** with the **Amazon SES** template: choose the region (the server is filled in automatically), port 465 with TLS (or 587 with STARTTLS) and the SMTP credentials from step 4.
7. **Domain SPF.** Publish `v=spf1 include:amazonses.com ~all` on `example.com` (merged with `include:_spf.mx.cloudflare.net` if you receive through Cloudflare). That's what **Domains → DNS** suggests.
8. **Test**: a test send and a real message. On the received message, "Show original" should report `SPF: PASS`, `DKIM: PASS` with `d=example.com` and `DMARC: PASS`.

> RustMail doesn't process SES bounce and complaint notifications (SNS) yet. Check them in the SES console: if the complaint or bounce rate rises, AWS may pause sending. See the [Roadmap](roadmap.md).

## Other providers

| Provider | Server and port | Username | Password | What to verify in their dashboard |
| --- | --- | --- | --- | --- |
| **Resend** | `smtp.resend.com`, 465 TLS | `resend` | An API key with sending permission | Domain: DKIM records and bounce subdomain (MX + SPF). |
| **Postmark** | `smtp.postmarkapp.com`, 587 STARTTLS | *Server API token* | The same *Server API token* | Domain *Sender Signature*: DKIM (TXT) and *Return-Path* (CNAME). Meant for transactional mail: check that your use fits their terms. |
| **Mailgun** | `smtp.mailgun.org` (EU: `smtp.eu.mailgun.org`), 587 STARTTLS | The domain's SMTP credentials | — | Domain or subdomain: SPF (TXT), DKIM (TXT) and optionally MX. |
| **Brevo** | `smtp-relay.brevo.com`, 587 STARTTLS | SMTP login from *SMTP & API* | SMTP key (not the API key) | Domain authentication: DKIM and verification code. |
| **Zoho ZeptoMail** | `smtp.zeptomail.com` (EU: `smtp.zeptomail.eu`, India: `smtp.zeptomail.in`), 587 STARTTLS | `emailapikey` (literally) | Your *Mail Agent*'s SMTP token | Domain in the Mail Agent: DKIM (TXT) and the bounce CNAME it gives you; SPF is covered by that bounce domain. It's Zoho's service for sending from applications. |
| **Zoho Mail** | `smtp.zoho.com` (EU: `smtp.zoho.eu`), 465 TLS | Your full Zoho address | An app password | **Not recommended as a relay**: Zoho Mail is a mailbox and only lets you send as the authenticated account and its aliases, with low daily limits; with several RustMail users, the others' mail is rejected. Only use it if you're a single user. |
| **SendGrid** | `smtp.sendgrid.net`, 465 TLS (or 587 STARTTLS) | `apikey` (literally) | An API key with *Mail Send* permission | *Sender Authentication*: three CNAME records covering DKIM and SPF. |

DKIM is usually signed by the provider with a key for your domain: publish the records it gives you. If the domain also has a RustMail DKIM key (created when you use direct delivery or from **Sending mode → DKIM signing**), RustMail also signs before handing the message to the relay; useful with relays that don't sign. See [Domains and DNS](domains-and-dns.md).

## Direct delivery from your server

With the **From this server (direct delivery)** method (`RUSTMAIL_SEND=direct`), RustMail does the job of an outbound mail server:

1. Each external message enters the **direct delivery queue**, with one row per destination domain.
2. It looks up the domain's **MX** (if there is none, it uses its A/AAAA record, as the standard says; a null MX or a non-existent domain is an immediate bounce) and tries the servers in order of preference.
3. It introduces itself with `EHLO <mail server name>` and uses **STARTTLS** whenever the destination offers it. If the domain publishes **MTA-STS** in `enforce` mode, it only delivers to the policy's MX hosts and with a valid certificate; otherwise encryption is opportunistic.
4. It signs with **DKIM** (RSA-2048 and, once you publish its record, also Ed25519; selector `rustmail<yyyymm>`).
5. **2xx** response: delivered. **4xx**: retried with increasing delays (5, 10, 20, 40 min, 1 h, 2 h, 3 h and then every 4 h) for **5 days**. **5xx**: permanent failure.
6. If a recipient fails permanently or the 5 days run out, the sender receives a **non-delivery notice** (standard DSN format, with the original's headers). If it still hasn't been delivered after 4 hours, the sender receives a **delay** notice (once).

By default mail only goes out over **IPv4** (many VPS IPv6 addresses have no PTR and the large mailbox providers reject them). This can be changed, as can the source IP (if the server has several), in **Sending mode → Limits and warm-up → Network**.

### Before turning it on

**Sending mode → Can this server send email?** (as well as the installer and `rustmail direct-check`) checks the following and explains how to fix it:

| Check | Why it matters |
| --- | --- |
| **Outbound port 25** | Without it nothing can be delivered. Most large clouds block it: ask for it to be opened (support form) or use a provider. |
| **Reverse DNS (PTR)** | The IP must resolve to your server name (e.g. `mail.example.com`) and that name to the IP. You set it at your VPS provider, not in your DNS: [where, at each provider](deliverability.md#reverse-dns-ptr). Without it, the large mailbox providers reject your mail or send it to spam. |
| **Blocklists** | Spamhaus ZEN, Barracuda, SpamCop and Mailspike. An inherited IP may come "dirty": request delisting or change IP. Spamhaus doesn't answer public resolvers: if the server uses one, it shows as "Not checked". |
| **SPF** | The domain's TXT record must include `ip4:<your IP>` (RustMail suggests the full record, keeping what you already had). |
| **DKIM** | The TXT record `rustmail<yyyymm>._domainkey.<domain>` with the public key. Keys are created automatically and the private key never leaves the server (encrypted at rest if that's enabled). |
| **DMARC** | `_dmarc.<domain>`; start with `p=none` and tighten it once everything passes. |

The page shows how many things need fixing; **View details** opens the explanations. The exact records are there under **DNS records**, ready to copy, and also in **Admin → Domains** (which in direct mode shows your DKIM and your IP in the SPF instead of the provider's).

With direct delivery on, the web app runs these checks each time you open the page. Right after you turn it on, the details open by themselves if something needs fixing. To get your mail into the inbox, follow [Staying out of spam](deliverability.md).

### Limits, warm-up and pause

A new IP has no reputation: if it sends a lot at once, the large mailbox providers block it. RustMail applies the following, configurable in **Sending mode → Limits and warm-up**:

| Limit | Default |
| --- | --- |
| Recipients per sender | 100 per hour, 500 per day |
| Recipients per sender domain | 300 per hour, 2,000 per day |
| Warm-up (total daily cap) | 50, 100, 150, 250, 400, 600, 900, 1300, 1800, 2500, 3500, 5000, 7000, 10000 (day 1 → 14); after that, no global cap |
| Simultaneous connections | 2 per destination domain, 10 in total |
| Spike pause | If more than 300 recipients are queued within 10 minutes, **everything is paused** and administrators are notified by email |

Anything over a limit **waits in the queue** (it isn't lost and doesn't use up attempts). The pause is lifted with **Resume** and can also be turned on by hand.

### Direct delivery queue

In **Sending mode → Outgoing queue**: pending, retrying (with the last error and the MX), bounced and delivered. **Retry now** brings the next attempt forward (for a bounce, it retries the failed recipients with a fresh deadline); **Remove from the queue** discards it without notifying the sender.

### Your own IP vs. a shared IP

With a provider you share an IP with thousands of senders it looks after: good reputation from day one. With direct delivery **your reputation is yours alone**: one user sending spam (or a compromised account) can get the IP onto blocklists and affect everyone. Keep an eye on bounced messages, don't use direct delivery for bulk mail and protect passwords with a second factor.

## Dedicated sending server

If you install RustMail with the **Sending server** role (`RUSTMAIL_ROLE=relay`), that machine has no mailboxes: it only accepts mail from **other RustMail installations** over authenticated SMTP and delivers it directly.

- Ports **587** (STARTTLS) and **465** (TLS), with the mail server certificate (**Admin → Encryption**). Without TLS, AUTH is only accepted from the machine itself.
- **It's never an open relay**: without a valid username and password no `MAIL`/`RCPT` is accepted, whatever the destination. Each credential can be restricted to its sender domains (envelope and `From` header). Five failed passwords lock out the IP for 15 minutes.
- Administration is reduced to **Sending server** (status, checks, credentials, queue, limits and DKIM), Users and Encryption.
- Credentials are created in **Credentials → New** (the password is shown only once) or with `RUSTMAIL_SUBMISSION_USER`/`RUSTMAIL_SUBMISSION_PASSWORD` on first start.
- Publish, in the DNS of **each client domain**, the SPF record with the sending server's IP and its DKIM key (shown in **DKIM signing** and in the checks).

On each RustMail that uses it: **Sending mode → Your own RustMail server**, with server, port 587, username and password.

## Test sending

In **Sending and receiving → Test sending**, enter an address and press **Send test email**. RustMail sends a test message right away (without going through the queue), from your address.

- If it works, you'll see a confirmation and the message will arrive within seconds.
- If it fails, the SMTP server's response is shown: wrong credentials, wrong SES region, unverified sender, sandbox…
- If you changed something, **save before testing**: the test uses the saved configuration.

## Queue and retries

This section describes the queue with a **relay**. With direct delivery, messages go to the [direct delivery queue](#direct-delivery-queue), with the same 5-day window and notices.

When you send to external addresses, RustMail stores your copy in **Sent** and queues the delivery:

| Step | Details |
| --- | --- |
| Internal recipients | Delivered through the inbound queue, without going through the relay. |
| External recipients | One outbound job per message, with all the external recipients. |
| Temporary failure (relay down, no relay, network error, 4xx response) | Retried after 5, 10, 20 and 40 minutes, 1, 2 and 3 hours, and then every 4 hours, for up to **5 days** from the first failure. Past that, the job is marked **Failed** and the sender gets a non-delivery notice. |
| Permanent rejection (5xx response) | With several recipients, the job is split into one job per recipient so the rest are still delivered; a recipient the relay rejects is marked **Failed** at once and the sender gets a non-delivery notice saying why. |

The notice is a standard delivery status notification (`multipart/report`, RFC 3464) with the original headers attached, delivered to the sender's Inbox. Mail sent with an empty envelope sender (a bounce RustMail passes on) never produces a notice.

In **Admin → Queue** you'll see unfinished jobs (the 100 most recent, failed first) with their number of attempts, last error and next attempt. **Retry** puts a failed job back in the queue with its attempts reset to zero and a new 5-day window: use it after fixing the relay configuration. The **Overview** shows how many jobs are pending and how many have failed.

## Bounces, complaints and the suppression list

A destination server can accept a message and **bounce** it later, and a mailbox provider can send a **complaint** when a recipient marks a message as spam (feedback loops, FBL). Both arrive as mail at the address that sent it (or at the [bounce address](#forwarding-and-auto-replies-srs-and-the-bounce-address) of auto-replies). RustMail reads them:

- **Bounces**: delivery status notifications (`multipart/report; report-type=delivery-status`, RFC 3464). Only recipients with `Action: failed` count.
- **Complaints**: ARF feedback reports (`multipart/report; report-type=feedback-report`, RFC 5965) of type `abuse` (or unspecified).

Each report is recorded (**Admin → Operations → Latest bounces and complaints**) and the bounce still reaches the sender's Inbox as before. A report is **verified** when it refers to a message really sent from here to that address (its `Message-ID` is in the sender's **Sent** folder): anyone can write a fake bounce, so only verified reports change anything. A verified **hard bounce** (status `5.1.0`, `5.1.1`, `5.1.2`, `5.1.3`, `5.1.6` or `5.1.10`: the mailbox or the domain doesn't exist) or **complaint** adds the address to the organization's **suppression list**. Other failures (mailbox full, spam or policy blocks) don't suppress anything: they aren't the address's fault. The same report delivered twice counts once.

Nobody in the organization can send to a suppressed address: the web app, the API, MCP and scheduled drafts get an error that explains why (*"… is on the organization's suppression list (a previous message to it bounced)…"*), and forwards and auto-replies skip it. Addresses of your own domains are never suppressed. An administrator sees the list in **Admin → Operations** and can **remove** an address when it works again (another bounce or complaint will add it back).

With a sending provider, configure it to send bounces and complaints to your address (most do by default with their own bounce domain and a forwarding option or an FBL setting); RustMail processes whatever reaches its mailboxes.

## Forwarding and auto-replies: SRS and the bounce address

**Forwarding** (account-wide auto-forwarding and filters with **Forward to**) sends the original message intact, but the envelope sender (`MAIL FROM`) can't stay the original one: the destination would check the original sender's SPF against your server and fail. RustMail rewrites it with the **Sender Rewriting Scheme** (SRS) to an address of the forwarding user's domain that encodes the original one:

```text
SRS0=HHHH=TT=example.org=ana@your-domain.com
```

`HHHH` is a hash keyed with a secret of your installation and `TT` the day it was created. When the destination bounces the forwarded copy, the bounce comes back to that address: RustMail checks the hash and the age (21 days at most), and sends the bounce on to the original sender with an empty envelope sender, so it can never loop. It doesn't land in the forwarding user's mailbox. Forged or expired `SRS0=`/`SRS1=` addresses are refused at `RCPT TO`. Forwarding a message that was already forwarded with SRS produces an `SRS1=` address that goes back to the previous forwarder. Senders of your own domains aren't rewritten.

**Auto-replies** use `rustmail-bounces@<the user's domain>` as their envelope sender. A bounce of an auto-reply arrives there: it is recorded as a report (and can suppress the address) but never reaches a mailbox. You don't need to create that mailbox.

The header `From:` the recipient sees is unchanged in both cases. DMARC alignment still depends on DKIM: with direct delivery or a provider that signs, the original DKIM signature of a forwarded message usually survives, because the body and the signed headers aren't modified (RustMail only adds one trace header on top).

