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
| Forwarding with SRS | Auto-forwarding and filters with "Forward to" send the original message with its original sender, without rewriting it (SRS) or re-signing it. If the sender publishes DMARC `p=reject`, a strict destination may reject it. |
| Sender of auto-replies and forwards | The envelope sender (`MAIL FROM`) of auto-replies and forwards is the user's address, not a bounce address: bounces of those messages land in their mailbox. |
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
| Direct delivery: asynchronous bounces and complaints | Bounces that arrive **after** the message was accepted (a bounce email from the destination) reach the sender as normal mail; they aren't parsed and addresses aren't suppressed. There are no feedback loops (FBL) or suppression list. |
| Direct delivery: outbound DANE and TLS-RPT | MTA-STS is enforced; DANE (TLSA) isn't checked and no TLS-RPT reports are sent for encryption failures when delivering. |
| Direct delivery: checks | Spamhaus doesn't answer public resolvers: with one, the result is "not checked". The port 25 test only opens the connection and reads the greeting. |
| Dedicated sending server | Only AUTH PLAIN/LOGIN with username and password (no client certificates or OAuth); limits apply per sender and domain, not per credential. |
| Bounces and complaints (with a relay) | A rejection from the relay doesn't produce a notice to the sender, only an error in the queue; providers' bounce and complaint notifications aren't processed. (With direct delivery there are bounce and delay notices.) |
| Long retries (with a relay) | Through a relay, a message is marked as failed after 8 attempts (about 4 minutes) and has to be retried by hand. Direct delivery retries for 5 days. |
| SPF check for Resend | The DNS check doesn't know Resend's `include`. |

## Calendar

| Missing | Current situation |
| --- | --- |
| `.ics` invitations | The invitation is a plain-text email with the time in UTC; external calendars don't recognize it as an event. |
| Attendance replies (RSVP) | Each guest's status is shown but can't be changed: it always stays Pending. |
| Change and cancellation notices | Editing only notifies newly added guests; deleting notifies nobody. |
| Recurring events, reminders, shared or resource calendars | Don't exist. |
| Per-event time zones | Dates are stored in UTC and shown in the browser's time. |
| CalDAV / ICS subscription | Doesn't exist. |

## Meet

| Missing | Current situation |
| --- | --- |
| Media server (SFU) | Calls are a mesh: good up to about 6 to 8 people with cameras. |
| Recording and transcription | Don't exist. |
| Persistent chat | Chat is lost when the call ends. |
| Renaming breakout rooms from the web app | The server supports `rename_breakout`, but the interface doesn't offer it. |
| Banning someone who was removed | Removing someone doesn't stop them from rejoining with the link (with a waiting room, they wait again). |
| Per-room roles | Every user with an account is a host in every room. |
| State after a restart | Ongoing calls drop when the server restarts. |

## Accounts and security

| Missing | Current situation |
| --- | --- |
| Single sign-on (OIDC/SAML) | Not available. |
| Password recovery by email | An administrator has to reset it (see [Troubleshooting](troubleshooting.md#i-lost-the-administrator-password)). |
| Promoting to administrator without web access | `rustmail add-user` only creates an administrator if it's the first user. |
| Audit log | Who made which administrative change isn't recorded. |
| Per-IP, persistent attempt limit | The sign-in limit is per address and in memory. |
| Content-Security-Policy for the app | Only email HTML and attachments have a CSP. |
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
| Freeing space | Files in `blobs/` are never deleted (neither when deleting forever nor when deleting an account); neither are files uploaded as attachments that are never sent or discarded with their draft; finished jobs and expired sessions aren't purged. |
| Cloudflare Email Service | Automatic sending setup uses Cloudflare's Email Service API, which is in beta and may change. Two of the permissions preselected by the token-creation link (Email Routing rules and Email Sending) use unverified identifiers: if they don't appear checked, add them by hand. |
| Automatic backups | Scheduled encrypted backups only upload to S3/R2 (not to disk or SFTP) and don't include blobs that are already in S3/R2 (they stay in the bucket); restoring is CLI-only, with the server stopped (see [Backups and upgrades](backups-and-upgrades.md#encrypted-rustmail-backups)). |
| Metrics and health | No `/metrics` or monitoring dashboard; the container uses `/api/setup` as its health check. |
| S3 for mail | Original messages and attachments are always stored on local disk; only Drive can use S3-compatible storage (AWS S3, Cloudflare R2, MinIO). |
| Multiple servers | A single process; no high availability or secondary MX. |
| Importing from another provider | Mail can be imported from mbox files ([Storage and import](mail.md#storage-and-import)); there's no IMAP import or calendar import. |

## Interface

| Missing | Current situation |
| --- | --- |
| More languages and native review | Nine languages today (English, Spanish, German, French, Portuguese, Italian, Dutch, Polish, Chinese). The seven newest were machine-translated and need review by native speakers. Right-to-left languages (Arabic, Hebrew) need layout work. Spreadsheet function names are localized only in Spanish, and emails sent by the server are in English. |
| Mobile apps | The web app adapts to small screens, but there are no native apps or push notifications. |

## AI

AI features are already available (see [AI](ai.md)). What they don't do yet, or do with limitations:

| Missing | Current situation |
| --- | --- |
| Long texts | At most about 30,000 characters per conversation or message are sent to the model (12,000 per message; long conversations lose their oldest messages), and 20,000 for rewriting. There's no chunking or summarizing in parts. |
| Formatting in translations and summaries | They work on the text: HTML (bold, tables, images) is lost. |
| Cache expiry | A conversation summary is kept with no TTL until a new message arrives; translations and extracted actions, forever. |
| Time zone | Dates in extracted actions are resolved with the browser's time; the daily digest is sent according to the **server's** local time, not each user's. |
| Push notifications | Smart alerts only arrive with a RustMail tab open. |
| Assistant across several processes | The "one reply at a time per conversation" lock lives in memory: it isn't enforced across several RustMail processes. |
| Other people's availability | `find_free_time` only sees your own calendar. |
| Triage retries | If the provider fails while categorizing an email, it isn't retried automatically (there's a button to triage recent mail by hand); more than 60 emails per user per hour stay uncategorized. |

## Contributing

If you want to work on any of these, start with [Development](development.md) and [Architecture](architecture.md). The most valuable ones today: SRS for forwarding, `.ics` invitations with RSVP, cleaning up `blobs/` and unused uploads, and longer sending retries.
