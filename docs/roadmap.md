---
title: Roadmap
description: What RustMail doesn't do yet, checked against the current code and grouped by area, and what's being considered for future versions.
section: referencia
order: 4
---

# Roadmap

This page lists, honestly, what RustMail **doesn't do yet**. Everything here has been checked against the current code; don't assume any of it when deciding whether RustMail fits your organization. It isn't a commitment to dates: it's the list of known gaps, grouped by area, so you can plan around them and so contributors know where to help.

## Mail

| Missing | Current situation |
| --- | --- |
| Address book: groups and sync | Personal contacts exist ([Contacts](mail.md#contacts)), but there are no contact groups, no address book shared across the organization and no CardDAV sync. |
| Spam filter | Only SPF, DKIM and DMARC with a visible warning, plus blocked senders. No DNSBL, greylisting or Bayesian filter; nothing else goes to Spam automatically. |
| Inline images | The editor doesn't insert images into the body; images are sent as attachments. |
| Forwards in the conversation | A forward being written only appears in Drafts: it isn't linked to the conversation it comes from (replies are). |
| Reading pane on narrow screens | Only works with the window at 1100 pixels wide or more; below that, the conversation takes the whole screen. |
| Custom tabs | Conversations can be moved between Primary, Promotions and Notifications (also per sender), but you can't add your own tabs. |
| Alternatives between filter conditions | A filter's advanced conditions must all hold: there's no OR between them (use several filters). |
| IMAP, POP3, JMAP and SMTP submission for users | Only web, API, CLI and MCP. No desktop or mobile clients (authenticated sending on the dedicated sending server is only for other RustMail installations). The `changes` table already records changes with JMAP or IMAP in mind. |
| Quota notices by email | A mailbox near or over its storage limit only shows a notice in the web app; no email warning is sent, and Drive has its own separate limits. |

## Receiving and sending

| Missing | Current situation |
| --- | --- |
| Inbound encryption beyond one MX | STARTTLS, automatic Let's Encrypt certificate, MTA-STS, TLS-RPT and TLSA for DANE already exist ([Receiving](receiving-mail.md#inbound-encryption)). Missing: one certificate per domain (SNI) for different MX hosts, RustMail's own HTTPS on `mta-sts.<domain>` (today the proxy or Cloudflare provides it), publishing the TLSA record with DNS providers other than Cloudflare, and automatic, staged rotation of the DANE key. |
| Direct delivery: shared IP and rotation | A single outbound IP per address family (no IP pools or per-destination rotation). A configurable source IP requires `network_mode: host` in Docker. |
| Direct delivery: outbound DANE and TLS-RPT | MTA-STS is enforced; DANE (TLSA) isn't checked and no TLS-RPT reports are sent for encryption failures when delivering. |
| Direct delivery: checks | Spamhaus doesn't answer public resolvers: with one, the result is "not checked". The port 25 test only opens the connection and reads the greeting. |
| Dedicated sending server | Only AUTH PLAIN/LOGIN with username and password (no client certificates or OAuth); limits apply per sender and domain, not per credential. |

## Calendar

| Missing | Current situation |
| --- | --- |
| CalDAV | Other apps read the calendar through the private iCal address and subscriptions are read-only; nothing can change events from outside the web app, the API, the CLI or MCP. |
| Reminders for outside guests | Only people in the organization get RustMail reminders; outside guests rely on their own calendar. |
| Push notifications | In-app reminders reach open tabs (and system notifications from an open tab); there are no push notifications to a closed browser or a phone. |

## Meet

| Missing | Current situation |
| --- | --- |
| Media server (SFU) | Calls are a mesh: good up to about 6 to 8 people with cameras. |
| Server-side recording | Recordings are made in the host's browser (see [Meetings](meetings.md#recording)): the tab must stay open, only the host's current space is recorded, and it needs a browser that records WebM (not Safari). |
| Transcription after a restart | Calls, chat, breakout rooms and recordings come back after a restart, but a transcription in progress is closed and has to be started again. |

## Accounts and security

Available: single sign-on with OpenID Connect, password recovery by email, `rustmail promote`/`demote`, the admin audit log, persistent attempt limits per IP and per account with manual unblocking, and a strict CSP with security headers (see [Security](security.md#single-sign-on-openid-connect)). Pending:

| Missing | Current situation |
| --- | --- |
| SAML | Only OpenID Connect. |
| Single logout and provisioning (SCIM) | Signing out of RustMail doesn't sign out of the provider; accounts are linked or created on sign-in, not synchronised. |
| Several identity providers | One provider per installation. |
| Encryption at rest | Blobs (mail, attachments, Drive, documents), secrets and backups are encrypted ([Data at rest](security.md#encryption-at-rest)). Missing: a real KMS provider for the master key (today only an environment variable or a file), per-organization data keys (today one per installation), encrypting the search index and metadata, which are stored in plain form in PostgreSQL (encrypt the database disk instead), and purging retired data keys once nothing uses them. |

## Vault and PGP

Available (see [Security → Vault and PGP](security.md#vault-and-pgp)). Pending:

| Missing | Current situation |
| --- | --- |
| Encrypted drafts | Stored in plain form on the server while being written. |
| Attachments of encrypted messages | Uploaded to the server before being encrypted (they're deleted by the upload cleanup). |
| Bcc in encrypted messages | All recipients see the others' key IDs; encrypting separately for each Bcc recipient is missing. |
| Argon2id | PBKDF2 (600,000 iterations) is used because the CSP doesn't allow WebAssembly. |
| Threading of encrypted replies | Encrypted replies don't carry `In-Reply-To` to the outside; external clients may not group them. |
| Delayed encrypted sending | With the padlock on there's no undo or scheduling. |
| Key revocation | The key can be deleted (with no mail in the Vault), but a revocation certificate can't be published. |
| Key rotation with the Vault | Changing keys requires leaving the Vault first. |
| Local search | Only subject, sender, attachment names and the first 4,000 characters of the text; indexed when unlocking. |
| API, CLI and MCP | Only see metadata and the encrypted message; they don't decrypt (the key never leaves the browser). |

## Operations

| Missing | Current situation |
| --- | --- |
| Cloudflare Email Service | Automatic sending setup uses Cloudflare's Email Service API, which is in beta and may change. Two of the permissions preselected by the token-creation link (Email Routing rules and Email Sending) use unverified identifiers: if they don't appear checked, add them by hand. |
| Mail subdomains in Cloudflare | Cloudflare needs one rule per address (200 per zone): `+tag` variants, a RustMail catch-all and the return addresses of forwarded mail don't arrive on a subdomain. |
| Automatic setup of sending services | Resend, SendGrid, Mailgun, Postmark and Amazon SES. Brevo and ZeptoMail are configured by hand, and there's no CLI command for it yet. |
| Automatic backups | Scheduled encrypted backups go to S3/R2 or to a local directory (`RUSTMAIL_BACKUP_DIR`), not to SFTP or other remote targets directly, and don't include blobs that are already in S3/R2 (they stay in the bucket); restoring is CLI-only, with the server stopped (see [Backups and upgrades](backups-and-upgrades.md#encrypted-rustmail-backups)). |
| S3 for mail | Original messages and attachments are always stored on local disk; only Drive can use S3-compatible storage (AWS S3, Cloudflare R2, MinIO). |
| Multiple servers | A single process; no high availability or secondary MX. |
| Monitoring dashboard | `/healthz`, `/readyz` and Prometheus `/metrics` exist ([Administration](administration.md#health-checks-and-metrics)), but there's no built-in dashboard or alerting; metrics counters are per process. |
| Suppression list per sender | The suppression list is shared by the whole installation; bounces and complaints that a sending provider reports only through its own API or webhooks (not by mail) aren't processed. |
| Importing from another provider | Mail can be imported from mbox files ([Storage and import](mail.md#storage-and-import)) and calendars from `.ics` files or subscriptions; there's no IMAP import. |

## Interface

| Missing | Current situation |
| --- | --- |
| More languages and native review | Nine languages today (English, Spanish, German, French, Portuguese, Italian, Dutch, Polish, Chinese). The seven newest were machine-translated and need review by native speakers. Right-to-left languages (Arabic, Hebrew) need layout work. Spreadsheet function names are localized only in Spanish, and emails sent by the server are in English. |
| Mobile apps | The web app adapts to small screens and sends Web Push notifications, but there are no native apps. |

## AI

AI features are already available (see [AI](ai.md)). What they don't do yet, or do with limitations:

| Missing | Current situation |
| --- | --- |
| Very long texts | Long conversations are summarized in parts (up to 8 parts of about 24,000 characters) and long messages are translated in parts (up to 10 of about 12,000); beyond that the text is cut. Rewriting still takes at most 20,000 characters. |
| Formatting in translations and summaries | They work on the text: HTML (bold, tables, images) is lost. |
| Push notifications for other events | Web Push covers important mail and people waiting to join a meeting; calendar reminders and task due dates don't use it yet. |
| Triage volume | Failures are retried through the job queue, but more than 60 emails per user per hour stay uncategorized (there's a button to triage recent mail by hand). |

## Contributing

If you want to work on any of these, start with [Development](development.md) and [Architecture](architecture.md). The most valuable ones today: `.ics` invitations with RSVP, an address book, IMAP and per-mailbox quotas.
