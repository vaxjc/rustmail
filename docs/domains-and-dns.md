---
title: Domains and DNS
description: Adding domains, what MX, SPF, DKIM, DMARC and PTR are in plain language, the live DNS check, catch-all, and aliases and lists.
section: administrar
order: 2
---

# Domains and DNS

For an address such as `ana@example.com` to work, RustMail needs the domain to be added and its DNS to tell the rest of the Internet where to deliver mail and who may send on its behalf. This page explains how to add domains, what each DNS record (MX, SPF, DKIM, DMARC, PTR) does in plain language, how to read the live check in **Admin → Domains**, catch-all, and aliases and lists.

## Domains

An added domain is a domain RustMail **accepts** mail for. Any message to another domain is rejected on arrival (RustMail isn't an open relay).

| Action | Where | Notes |
| --- | --- | --- |
| Add | **Admin → Domains → Add domain** | Just the name: `example.com`, without `http://` or `@`. The first one is created by the setup wizard. |
| View DNS | Click the domain | Live check (below). |
| Catch-all | Click the domain | See [Catch-all](#catch-all). |
| Delete | The domain's menu | Only once it has no users or aliases left. |

You can have several domains (`example.com`, `example.org`, `brand.example`…) on the same server; each user or alias belongs to one.

## DNS records in plain language

| Record | What it's for | Analogy |
| --- | --- | --- |
| **MX** | Says which server mail for `@example.com` must be delivered to. Without a correct MX, you receive nothing. | The mailbox's postal address. |
| **A / AAAA** | Translates a name (`mail.example.com`, `webmail.example.com`) into the server's IP. | The street number. |
| **SPF** (TXT) | Lists who is authorized to send mail with your domain (your sending provider, Cloudflare, your own server's IP…). | The list of authorized couriers. |
| **DKIM** (CNAME or TXT) | Publishes the key your messages are signed with; the receiver checks the signature. Your sending provider signs, or RustMail itself with [direct delivery](sending-mail.md#direct-delivery-from-your-server). | The seal on the envelope. |
| **DMARC** (TXT at `_dmarc`) | Says what to do with mail that claims to be from you but fails SPF and DKIM (nothing, quarantine or reject) and where to send reports. | Instructions for the mail carrier if the seal is fake. |
| **PTR** (reverse DNS) | Translates your server's IP into its name. Many servers distrust an IP without a PTR. It's configured in your server provider's panel, not in your DNS. Only matters if you receive through direct SMTP or deliver directly. | The name on the doorbell. |

Without correct SPF, DKIM and DMARC, your mail will end up in spam or be rejected by the large mail providers.

## Live check

In **Admin → Domains →** *(your domain)*, the **DNS records** table lists what RustMail expects, looks it up at that moment and shows what's published:

| Status | Meaning | What to do |
| --- | --- | --- |
| **OK** | Published with the expected value. | Nothing. |
| **Missing** | Nothing was found (or the lookup didn't answer within 5 seconds). | Create the record. |
| **Different** | There's something, but it doesn't match. | Fix it; the published column shows what's there. |
| **Check manually** | RustMail can't check it (the DKIM keys come from your provider). | Copy the records from the provider's panel and verify them there. |

What's expected depends on the configured receiving mode and sending server:

### Direct SMTP mode

| Type | Name | Expected value |
| --- | --- | --- |
| MX | `example.com` | `10 mail.example.com` (the value of `RUSTMAIL_HOSTNAME`) |
| A | `mail.example.com` | The server's public IP (it's enough that it resolves to some IP) |
| TXT (SPF) | `example.com` | `v=spf1 include:<provider> ~all` |
| CNAME (DKIM) | `<selector>._domainkey.example.com` | Whatever your sending provider gives you (check manually) |
| TXT (DMARC) | `_dmarc.example.com` | `v=DMARC1; p=none; adkim=r; aspf=r` (any record starting with `v=DMARC1` is accepted) |

Also: the web app's `A` record (`webmail.example.com`) and the IP's **PTR** record with the name `mail.example.com`, set at your server provider, not in this DNS. This page doesn't check it, but **Sending mode → Can this server send email?** does: see [Reverse DNS](deliverability.md#reverse-dns-ptr).

With direct delivery, the check shows your RustMail DKIM key (TXT) and your server's IP in the SPF instead of the provider's: see [Sending mail](sending-mail.md#before-turning-it-on).

### Cloudflare mode

> If the domain is on Cloudflare, you can let RustMail publish these records: see [Automatic setup with Cloudflare](receiving-mail.md#automatic-setup-with-cloudflare).

| Type | Name | Expected value |
| --- | --- | --- |
| MX | `example.com` | `route1/2/3.mx.cloudflare.net` (Cloudflare creates them when Email Routing is turned on) |
| TXT (SPF) | `example.com` | `v=spf1 include:_spf.mx.cloudflare.net include:<provider> ~all` |
| DKIM and DMARC | | Same as above |

No PTR is needed for receiving: your server doesn't talk SMTP with anyone to receive mail.

### The SPF `include` for each provider

RustMail recognizes the provider from the sending server's name and suggests its `include`:

| Provider (sending server) | Expected `include` |
| --- | --- |
| Cloudflare Email Service (`smtp.mx.cloudflare.net`) | `include:_spf.mx.cloudflare.net` |
| Amazon SES (`*.amazonaws.com`) | `include:amazonses.com` |
| Postmark (`*.postmarkapp.com`) | `include:spf.mtasv.net` |
| Mailgun (`*.mailgun.org`) | `include:mailgun.org` |
| Brevo (`*.brevo.com`) | `include:spf.brevo.com` |
| SendGrid (`*.sendgrid.net`) | `include:sendgrid.net` |
| Zoho Mail (`smtp.zoho.com`) | `include:zohomail.com` (other regions: whatever the Zoho panel says) |
| Resend (`smtp.resend.com`) | `include:amazonses.com` (Resend sends through Amazon SES; the check also reminds you of the `send.<domain>` bounce subdomain, with its MX and `v=spf1 include:amazonses.com ~all`, from the Resend dashboard) |
| Others (Zoho ZeptoMail…) | RustMail doesn't know it: add the one your provider gives you. |

Golden rules of SPF:

- **Only one** `v=spf1` record per name. If there are two, both fail; the check marks it as **Different** and asks you to merge them.
- If you use Cloudflare to receive **and** another provider to send, everything goes in the same record: `v=spf1 include:_spf.mx.cloudflare.net include:amazonses.com ~all`.
- Some providers (Amazon SES with custom MAIL FROM, Resend, Postmark) also use a **bounce subdomain** with its own MX and SPF. Create it exactly as they tell you; RustMail doesn't check it.

### DMARC in stages

1. Start with `p=none` and an address for reports: `v=DMARC1; p=none; rua=mailto:dmarc@example.com`. Create a `dmarc@` alias pointing to whoever will review them.
2. After 2–4 weeks, once all your legitimate mail passes aligned SPF or DKIM, move up to `p=quarantine`.
3. Later, if you want, `p=reject`.

## Catch-all

A domain's **catch-all** collects mail sent to addresses that don't exist (`anything@example.com`) and delivers it to a user. It's configured on the domain page, under **Catch-all**: choose a user or **Nobody (reject)**.

Delivery order for an incoming message: exact mailbox → alias → domain catch-all → rejection (`550`).

Use it with care: with catch-all on, all the spam aimed at made-up addresses reaches that mailbox, and senders never get a bounce when they mistype an address.

## Aliases and lists

An **alias** is an address without its own mailbox that delivers mail to one or more users. With several recipients it works as a **distribution list**: each recipient gets their own copy in their inbox.

| Action | Where |
| --- | --- |
| Create | **Admin → Aliases and lists → New alias**: the part before the `@`, the domain and the target users. |
| Change recipients | **Edit alias**. |
| Delete | **Delete alias**. |

Rules:

- The address must be on an added domain and can't match a user or another alias.
- Targets are always RustMail **users** (not external addresses or other aliases).
- Members can reply from their own address or choose the alias in the **From** selector when composing: you can send as any alias that delivers to you (see [Mail](mail.md#compose-reply-and-forward)).

Examples for a sales team:

| Alias | Delivers to | What for |
| --- | --- | --- |
| `sales@example.com` | The whole sales team | Public address on the website. |
| `billing@example.com` | Accounting and the head of sales | Invoice questions. |
| `dmarc@example.com` | Whoever monitors deliverability | DMARC reports. |
| `postmaster@example.com`, `abuse@example.com` | An administrator | Addresses the RFCs expect to exist. |

## Related

- Which sending provider to use and how to set it up: [Sending mail](sending-mail.md).
- Direct SMTP vs. Cloudflare: [Receiving mail](receiving-mail.md).
- From the CLI: `rustmail-cli admin domains dns example.com` (see [CLI](cli.md)).
