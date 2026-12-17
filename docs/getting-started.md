---
title: Getting started
description: From a freshly installed server to a working team, with the setup wizard, DNS, the sending server, users, aliases and your first meeting.
section: empezar
order: 3
---

# Getting started

This guide takes you from a freshly installed RustMail to a team that sends and receives mail and holds video calls with customers. Everything is done from the web app, in this order: the setup wizard, DNS records, the sending server, users and aliases, a mail test and your first meeting. If you haven't installed RustMail yet, start with [Installation](installation.md).

## 1. Setup wizard (`/setup`)

Open `https://webmail.example.com/setup`. As long as no user exists, every RustMail page sends you there.

| Field | What to enter |
| --- | --- |
| Your mail domain | The domain of the addresses, without `http://` or `@`: `example.com`. |
| Name | Your display name. |
| Email | Your address, which must belong to that domain: `ana@example.com`. |
| Password | At least 8 characters. Use a long, unique one: this account administers the whole server. |

When you click **Create account and install**, RustMail adds the domain, creates your mailbox, makes you an **administrator** and signs you in. The wizard can't be used again: from then on it answers `409` (already installed).

> Do this right after the first start. Until you complete it, anyone who reaches `/setup` could take over the installation.

You can also create the first user from the command line, without the wizard. The first user created, by any route, is an administrator:

```sh
docker compose exec rustmail rustmail add-user ana@example.com "Ana Pérez" 'a-long-password'
```

## 2. Language

The web interface is in English by default, with Spanish as a second language. On the first visit, a browser whose language starts with `es` gets Spanish; everything else gets English. You can switch at any time from the language selector on the sign-in page and in the setup wizard, and each user can pick theirs in **Account settings → Language**. The choice is saved in the browser (per device and per signed-in user).

## 3. DNS records

Go to **Admin → Domains** and open your domain. The **DNS records** section shows what RustMail expects and compares it **live** with what's published:

| Status | Meaning |
| --- | --- |
| **OK** | Published with the expected value. |
| **Missing** | Nothing is published. |
| **Different** | Something is there, but it doesn't match (for example, the MX points to another server or there are two SPF records). |
| **Check manually** | RustMail can't check it, such as the DKIM keys your sending provider gives you. |

Create the missing records in your DNS provider's panel. The minimum, in direct SMTP mode:

| Type | Name | Value |
| --- | --- | --- |
| A | `webmail.example.com` | Server IP (web) |
| A | `mail.example.com` | Server IP (mail) |
| MX | `example.com` | `10 mail.example.com` |
| TXT | `example.com` | `v=spf1 include:<provider> ~all` |
| TXT | `_dmarc.example.com` | `v=DMARC1; p=none; adkim=r; aspf=r` |
| CNAME/TXT | whatever your provider specifies | DKIM records |

Also ask your VPS provider to set the reverse DNS record (PTR) of the IP to `mail.example.com`. [Where to do it at each provider](deliverability.md#reverse-dns-ptr). What each record does, and how the table changes with Cloudflare, is in [Domains and DNS](domains-and-dns.md). DNS changes can take from minutes to hours to show up; reload the page to check again.

## 4. Connect a sending server

Without a sending server, RustMail only delivers mail between users on the same server. To write to outside addresses:

1. Create an account with an SMTP provider and verify your domain there (it will give you the DKIM records from the previous step). The step-by-step guide for Cloudflare Email Service, Amazon SES and the other providers is in [Sending mail](sending-mail.md).
2. In **Admin → Sending and receiving → Sending server**, choose the provider. The template fills in the server, port and security; you enter the SMTP username and password.
3. Click **Save** and, under **Test sending**, send a test message to an outside address of yours. If it fails, the message shows the SMTP server's exact response.

## 5. Create users and aliases

In **Admin → Users → New user**: address (on a domain you've already added), name, initial password and, optionally, the admin role. Share the password with the person over a secure channel and ask them to change it in **Account settings** (their user menu, `/settings`). To sign in at `/login`, they first enter their email, click **Next** and then the password; **Use another account** goes back to the first step.

In **Admin → Aliases and lists** you can create addresses that deliver mail to several people. A typical example for a sales team:

| Alias | Delivers to |
| --- | --- |
| `sales@example.com` | The whole sales team |
| `info@example.com` | Reception and management |
| `dmarc@example.com` | The person who reviews DMARC reports |

More options (disabling accounts, resetting passwords, catch-all) in [Administration](administration.md).

## 6. Test mail

1. From an outside account (for example, your personal email), write to `ana@example.com`. It should appear in the **Inbox** within seconds, without reloading.
2. Reply from RustMail. In the message received outside, "Show original" or the equivalent should show `SPF: PASS`, `DKIM: PASS` and `DMARC: PASS`.
3. If something doesn't arrive, check **Admin → Queue** and [Troubleshooting](troubleshooting.md).

## 7. Your first meeting

1. Go to **Meet** and click **New meeting**. Give it a name ("Product demo – Sales") and leave **Waiting room** checked so guests without an account have to wait until you admit them.
2. Copy the link (`https://webmail.example.com/meet/abc-defg-hij`) and send it to the customer.
3. Join the room. When the customer arrives, the **People** panel opens by itself and shows who's waiting: **admit** them, **decline** them or **move** them to a colleague's room.

If you'd rather schedule it, create an event in **Calendar**, add the customer as a guest and check **Add a RustMail video call**: the customer gets an email invitation with the link. Everything about rooms, breakout rooms and announcements is in [Meetings](meetings.md).

> If video calls connect but some people get no audio or video, a TURN server is usually missing. See [Meetings](meetings.md#requirements-browser-https-and-turn).

## Next steps

- Automatic backups: [Backups and upgrades](backups-and-upgrades.md).
- Harden the installation: [Security](security.md).
- Turn on AI (writing help, triage, daily digest and RustMail Assistant) in **Admin → AI**: [AI](ai.md).
- Automate with the [API](api-http.md), the [CLI](cli.md) or an [assistant over MCP](mcp.md).
