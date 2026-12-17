---
title: Administration
description: RustMail's Admin panel, with the overview, users and roles, disabling and deleting accounts, passwords, the queue and each user's own account.
section: administrar
order: 1
---

# Administration

**Admin** (`/admin`) is the part of RustMail that manages the server: domains, users, aliases, sending and receiving, and the job queue. Only administrators see it; everyone else gets "You don't have permission to see this page". This page describes its sections, how accounts are managed (roles, disabling, deleting, passwords) and what each user can do in their own account. Domains and aliases have their own page in [Domains and DNS](domains-and-dns.md); sending and receiving are in [Sending mail](sending-mail.md) and [Receiving mail](receiving-mail.md).

## Sections

| Section | What's there | More |
| --- | --- | --- |
| **Overview** | Version, server name, public URL, incoming SMTP address, number of users, domains, aliases and stored messages; pending and failed jobs in the queue; whether a sending server is configured; receiving mode; whether there's a [new version](backups-and-upgrades.md#new-version-notice), with a button to [install it](backups-and-upgrades.md#updating-from-the-web-app). | — |
| **Domains** | Added domains, live DNS check, catch-all and **Set up with Cloudflare** (automatic receiving and sending with an API token). | [Domains and DNS](domains-and-dns.md), [Receiving](receiving-mail.md#automatic-setup-with-cloudflare) |
| **Users** | Accounts, roles, disabling, passwords, deleting. | Below |
| **Aliases and lists** | Addresses that deliver mail to one or more users. | [Domains and DNS](domains-and-dns.md#aliases-and-lists) |
| **Sending and receiving** | Sending server (SMTP relay) and test; receiving mode and Cloudflare secret; ICE servers for meetings; server details (read-only). | [Sending](sending-mail.md), [Receiving](receiving-mail.md), [Meetings](meetings.md#setting-up-turn) |
| **Queue** | Outgoing mail and background jobs that haven't finished, with their error and a button to retry failed ones. | [Sending mail](sending-mail.md#queue-and-retries) |
| **Operations** | The suppression list (search, remove an address), the latest bounces and complaints received, freeing space (last cleanup runs and **Free space now**) and the monitoring addresses. | [Bounces and suppression](sending-mail.md#bounces-complaints-and-the-suppression-list), [Disk space](backups-and-upgrades.md#disk-space), [Health checks](#health-checks-and-metrics) |
| **Sign-in** | Single sign-on with the organization's OpenID Connect provider; IPs and accounts paused after failed sign-ins, with **Unblock**. | [Security](security.md#single-sign-on-openid-connect) |
| **Audit log** | Every change made as an administrator (who, when, from where, what), with filters, CSV export and retention. | [Security](security.md#audit-log) |

## Roles

RustMail has two roles:

| Role | Can |
| --- | --- |
| **User** | Use Mail, Calendar and Meet (in Meet they're a host in any room) and manage their own account. |
| **Administrator** | All of the above, plus all of Admin. |

The installation's **first user** (the one from the `/setup` wizard or the first one created with `rustmail add-user`) is an administrator. After that, an administrator can grant or remove the role with **Make admin** / **Remove admin**. Nobody can remove their own role, so there's always at least one administrator. From the server, without the web app: `rustmail promote <email>` and `rustmail demote <email>` (which never removes the last active administrator); both are recorded in the audit log.

There are no finer-grained roles (for example, "administrator of one domain") and no groups.

## Users

### Create

**Users → New user**:

| Field | Rules |
| --- | --- |
| Email address | On a domain you've already added. Letters, numbers, dot, hyphen or `+`. It can't match another user or an alias. |
| Name | The one recipients will see. Up to 100 characters. |
| Initial password | At least 8 characters. Copy it before saving and share it over a secure channel. |
| Admin | Optional. |

Each user has their own mailbox, calendar and labels. You can also create users from the server:

```sh
docker compose exec rustmail rustmail add-user laura@example.com "Laura Gómez" 'long-initial-password'
```

`rustmail add-user` adds the domain if it didn't exist and doesn't make the user an administrator unless it's the first user. Or with the [CLI](cli.md): `rustmail-cli admin users add laura@example.com --name "Laura Gómez"`.

### Disable and enable

**Disable** stops the person from signing in and immediately closes all their open sessions. Their mailbox **keeps receiving mail** and their data is kept; their API keys stop working while the account is disabled. **Enable** reverses it. Useful for temporary leaves, or when someone leaves the company and you still want to keep and review their mail.

When a disabled account tries to sign in, it gets the same message as a wrong password.

### Reset a password

**Reset password** in the user's row: enter a new one (at least 8 characters) and share it over a secure channel. People who added a **recovery email** in Account settings can also reset it themselves with **Forgot your password?** on the sign-in page (see [Security](security.md#password-recovery-by-email)). If the one who forgot is the only administrator, use `rustmail promote` on another account or see [Troubleshooting](troubleshooting.md#i-lost-the-administrator-password).

Resetting someone else's password closes all their open sessions. Their API keys, however, keep working: if you suspect the account is compromised, disable it (keys stop working while it's disabled) and ask the person to review and revoke their keys.

### Profile photo

In the user's row, the photo menu lets you **Change photo** or **Remove photo** for someone else (for example, if they uploaded an inappropriate image). PNG, JPEG and WebP up to 2 MB are accepted; the server crops it to a 512 px square and strips metadata (EXIF, location).

### Delete

**Delete** (with a "Delete forever" confirmation) removes the account, its mailbox and **all its mail**, its labels, drafts, signatures, templates, filters and other mail settings, its sessions, the events it organized and the rooms it owned. It can't be undone except by restoring a backup, and nobody can delete themselves.

If you want to keep their mail, disable the account instead of deleting it, or redirect the address: delete the account and create an alias with the same address that delivers to someone else.

> Original messages stay in the `blobs/` directory on disk even after the account is deleted: RustMail doesn't free that space yet. See the [Roadmap](roadmap.md).

### Mail storage quotas

Usage counts every folder of a mailbox, Trash and Spam included; Drive counts separately.

- **Default limit for everyone**: the **Mail storage** card at the bottom of **Users**, in GB. It applies to every user without their own limit; empty means no limit (the default after installing). The card also shows the total used, how many people have their own limit and how many mailboxes are full.
- **One person's limit**: in their row's **⋮** menu, **Mail storage…** opens a dialog with their usage and messages, and the choice **Use the default limit**, **Own limit** (in GB) or **No limit**.

A full mailbox refuses new mail at `RCPT TO` with `452 4.2.2` (temporary: the sending server keeps retrying for days while the user frees space); a message whose declared size (`SIZE`) is larger than the whole limit gets `552 5.2.2` (permanent). In a list or alias with several members, only the full mailboxes are skipped. Inbound mail through Cloudflare gets `507` when every recipient is full. Since the check happens before the message is received, a mailbox can go over its limit by a few messages. Users see a notice from 90 % and their usage in **Settings → Storage and import**; an mbox import stops when the mailbox fills up.

The API: `GET /api/admin/mail/quotas`, `PUT /api/admin/mail/quotas` (`{"default_quota_bytes": n | null}`) and `PUT /api/admin/mail/quotas/{user_id}` (`{"quota_bytes": n | null}` or `{"default": true}`).

## Each user's account

Every user manages their own account in **Account settings** (`/settings`, in their user menu):

| Section | What it allows |
| --- | --- |
| **Profile** | Change the display name and profile photo (**Change photo**: choose, drag or paste an image, crop it and save; **Remove photo** goes back to the initials). The photo is only visible to signed-in people in the organization. Only an administrator can change the email address (in practice, by creating a new account or an alias). |
| **Language** | Choose the interface language (English or Spanish). It changes right away and is saved in the browser. |
| **Password** | Change it by entering the current one. Changing it signs you out on your other devices. |
| **Open sessions** | **Sign out of other sessions**: closes every session except the current one. |
| **API keys** | Create, view and revoke keys for the [API](api-http.md), the [CLI](cli.md) and [MCP](mcp.md). Web only. |

In **Security** each person can also add a **recovery email**, where password reset links are sent.

Sessions last 30 days. After 10 failed sign-in attempts for the same account (or 50 from the same IP) within 15 minutes, RustMail pauses sign-in for it until the failures age out; an administrator can unblock it in **Admin → Sign-in**. See [Security](security.md).

## Administering without the web app

| Tool | What it covers |
| --- | --- |
| `rustmail` (on the server) | `add-user`, `add-mailbox`, `promote`, `demote`, `inbox` (lists a mailbox's threads), `seed-demo`. See [Configuration](configuration.md#rustmail-subcommands). |
| [`rustmail-cli` CLI](cli.md) | Domains, DNS, users, aliases, relay and queue with an `admin`-scoped key. |
| [API](api-http.md) | All of `/api/admin/*`. |
| [MCP](mcp.md) | Query and create users, domains and aliases; view the queue. It doesn't delete anything or change the sending server. |

## Health checks and metrics

Three addresses outside `/api`, answered under any host name (`RUSTMAIL_TRUSTED_HOSTS` doesn't apply to them) and never cached:

| Path | Answers | Use |
| --- | --- | --- |
| `GET /healthz` | `200 ok` while the process answers HTTP. Doesn't touch the database. | Liveness: the Docker `HEALTHCHECK` uses it. |
| `GET /readyz` | `200 ready` if the database answers within 3 seconds; `503` otherwise. | Readiness: a load balancer or an orchestrator. |
| `GET /metrics` | Prometheus text format. `401` without `Authorization: Bearer <RUSTMAIL_METRICS_TOKEN>` or an administrator's session. | Monitoring. |

Metrics:

| Metric | Type | Meaning |
| --- | --- | --- |
| `rustmail_uptime_seconds` | gauge | Seconds since the process started. |
| `rustmail_jobs{kind,status}` | gauge | Jobs in the work queue. A growing `outbound`/`queued` means the relay is failing; `dead` ones need attention. |
| `rustmail_direct_queue{status}` | gauge | Rows of the direct delivery queue. |
| `rustmail_messages_received_total{via="smtp"\|"http"}` | counter | Messages accepted from the Internet (SMTP or the Cloudflare Worker). |
| `rustmail_messages_sent_total{via="relay"\|"direct"}` | counter | Recipients handed to the relay or accepted by the destination server. |
| `rustmail_delivery_failures_total{via,kind="temporary"\|"permanent"}` | counter | Failed delivery attempts. |
| `rustmail_sessions_active` | gauge | Web sessions that haven't expired. |
| `rustmail_suppressions` | gauge | Addresses on the suppression list. |
| `rustmail_storage_freed_bytes` | gauge | Bytes freed by the cleanup runs kept. |
| `rustmail_db_pool_connections{state}`, `rustmail_db_pool_max_connections` | gauge | Database connection pool. |

Counters start at zero when the process starts (Prometheus handles the reset). Example scrape configuration:

```yaml
scrape_configs:
  - job_name: rustmail
    scheme: https
    authorization:
      credentials: "<RUSTMAIL_METRICS_TOKEN>"
    static_configs:
      - targets: ["mail.example.com"]
```
