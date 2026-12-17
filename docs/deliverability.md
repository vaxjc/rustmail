---
title: Staying out of spam
description: How to set the reverse DNS (PTR) of your server at each provider, and what to do so the mail you send from your own server reaches the inbox.
section: administrar
order: 5
---

# Staying out of spam

This page is for mail that leaves **straight from your server** ([direct delivery](sending-mail.md#direct-delivery-from-your-server)). It explains the step people miss most often, the [reverse DNS](#reverse-dns-ptr), and then [everything else that decides](#checklist) whether a message reaches the inbox or the spam folder.

If you send through a provider (Amazon SES, Resend…), the provider looks after the IP and its reverse DNS. You still need SPF, DKIM and DMARC, and the advice on [what you send](#what-you-send) applies too.

> Nobody can guarantee the inbox: the receiving side always decides. What you can do is remove every reason to distrust your mail.

## Reverse DNS (PTR)

### What it is

Normal DNS turns a name into an IP: `mail.example.com` → `203.0.113.5`. Reverse DNS does the opposite: `203.0.113.5` → `mail.example.com`. When your server connects to deliver a message, the other side looks up the name of its IP. If it finds a generic one such as `vmi123.provider.net`, your server looks like any rented machine, or a hacked one, and the mail is rejected or goes to spam.

Both directions must match:

| Record | From | To | Where it's set |
| --- | --- | --- | --- |
| **A** | `mail.example.com` | `203.0.113.5` | In your domain's DNS (Cloudflare, your registrar…) |
| **PTR** | `203.0.113.5` | `mail.example.com` | In the panel of the company that gave you the **server** |

The name is the one your server introduces itself with: `RUSTMAIL_HOSTNAME`, or the EHLO name if you changed it in **Sending mode → Limits and warm-up**.

### Why it can't be done in Cloudflare

Your domain is yours, so you decide its DNS. The IP isn't: it belongs to your server provider, which only lends it to you, and reverse DNS goes with the IP. A PTR record created in your domain's zone has no effect, even if the panel lets you create it.

If your `A` record is on Cloudflare, leave it as **DNS only** (grey cloud) for the mail server name. With the proxy on, the name points to Cloudflare's IPs and no longer matches yours.

### Where to set it

RustMail recognizes many providers from the generic name of the IP and shows the path in **Sending mode → Can this server send email?**. Create the `A` record first: several providers refuse the PTR without it.

| Provider | Where | Outbound port 25 |
| --- | --- | --- |
| **Contabo** | *Network → DNS Management → Reverse DNS Management* | Check with the provider |
| **Hetzner Cloud** | The server → *Networking*, next to the IP ([guide](https://docs.hetzner.com/cloud/servers/cloud-server-rdns/)) | [Blocked by default](https://docs.hetzner.com/cloud/servers/faq/); request it from the console |
| **OVHcloud** | The IP's page → *Reverse DNS → Configure*; in older panels, *Network → Public IP Addresses → ⋯ → Modify the reverse path* ([guide](https://docs.ovhcloud.com/en/guides/bare-metal-cloud/virtual-private-servers/configuring-reverse-dns)) | Check with the provider |
| **Vultr** | The instance → *Settings → IPv4 → Reverse DNS* ([guide](https://docs.vultr.com/products/compute/cloud-compute/networking/ipv4)) | [Blocked by default](https://docs.vultr.com/support/products/compute/why-is-smtp-blocked); request it with a ticket |
| **Akamai (Linode)** | The Linode → *Network → ⋯ → Edit RDNS* ([guide](https://techdocs.akamai.com/cloud-computing/docs/configure-rdns-reverse-dns-on-a-compute-instance)) | [Restricted on some accounts](https://techdocs.akamai.com/cloud-computing/docs/send-email); request it with a ticket |
| **Hostinger** | *VPS → Settings → IP address → Set PTR record* ([guide](https://www.hostinger.com/support/4805528-how-to-setup-reverse-dns-on-vps/)) | Check with the provider |
| **AWS EC2** | *Elastic IPs → Actions → Update reverse DNS* ([guide](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/Using_Elastic_Addressing_Reverse_DNS.html)) | [Blocked by default](https://repost.aws/knowledge-center/ec2-port-25-throttle); request it with a form |
| **DigitalOcean** | There's no field: the PTR is the **name of the Droplet**, which must be the full name (`mail.example.com`). Reserved IPs can't have one ([guide](https://docs.digitalocean.com/products/networking/dns/how-to/manage-records/)) | [Blocked](https://docs.digitalocean.com/support/why-is-smtp-blocked/): use a [sending provider](sending-mail.md) |

Panels change. If you don't find it, search your provider's help for "reverse DNS" or "rDNS", or open a ticket: *"Please set the reverse DNS of 203.0.113.5 to mail.example.com"*.

### If the IP isn't in your panel

The server is in another account, or someone else rented it. Find out who owns the IP and what it's called now:

```bash
dig +short -x 203.0.113.5
whois 203.0.113.5
```

The name and the owner tell you the provider. Look for its sign-up email to find the account, or ask whoever rented the server to make the change. If nobody has access, move RustMail to a server you control or use a [sending provider](sending-mail.md).

### Check it

```bash
dig +short -x 203.0.113.5        # must answer mail.example.com.
dig +short mail.example.com      # must answer 203.0.113.5
```

It can take from minutes to a day or two to be seen everywhere. Then press **Check** in **Sending mode**, or run `rustmail direct-check`.

## Checklist

### Before sending

1. **Reverse DNS** and the `A` record match, as above.
2. **SPF, DKIM and DMARC** pass for the domain **you send from**. If you have several domains, or your account's main address is on another one (such as `mail.example.com`), choose the right sender in **From**: each domain needs its own records.
3. **The IP isn't on blocklists.** RustMail checks four. A new server can inherit the bad name of its previous owner: request removal, or ask for another IP.
4. **Outbound port 25 is open.**
5. **IPv4 only**, unless your IPv6 also has reverse DNS and is in the SPF.

Gmail, Yahoo and Outlook.com publish what they require: [Gmail](https://support.google.com/mail/answer/81126), [Yahoo](https://senders.yahooinc.com/best-practices/) and [Outlook.com](https://techcommunity.microsoft.com/blog/microsoftthreatprotectionblog/strengthening-email-ecosystem-outlook%E2%80%99s-new-requirements-for-high%E2%80%90volume-senders/4399730). Gmail and Yahoo ask everyone for SPF or DKIM and valid reverse DNS. All three ask those who send a lot (5,000 messages a day at Gmail and Outlook.com) for SPF, DKIM **and** DMARC. Set up all of them from the first day.

### The first weeks

A new IP and a new domain have no history, and that alone can send mail to spam even when everything is correct.

- **Start small.** RustMail limits the total to 50 recipients on the first day and raises it over 14 days. Don't turn the warm-up off.
- **Write first to people who will reply.** A reply is the best sign that your mail is wanted.
- **If it lands in spam, ask them to mark it as "Not spam"** and add you to their contacts. That helps with that recipient's later messages.
- **Send regularly**, without sudden peaks.
- **After a few weeks with everything passing**, raise DMARC from `p=none` to `p=quarantine`.

### What you send

- Write a clear subject and some text. A message with only a link, only an image or only "test" looks like spam: don't judge by those.
- Avoid link shorteners and links to domains that have nothing to do with yours.
- Send large or unusual files as a Drive link instead of attaching them.
- **Don't send newsletters or bulk mail** from your server: use a dedicated service and, better, another subdomain. Gmail and Yahoo require one-click unsubscribe for that mail, which RustMail doesn't add, and the complaints would hurt your everyday mail.
- Don't write to bought or old lists. Gmail recommends keeping spam complaints below 0.1% and never reaching 0.3%.
- Protect accounts with a second factor: one stolen password that sends spam ruins the IP for everyone.

## Find out why it goes to spam

1. **Look at the original message** where it arrived (*Show original* in Gmail, *View message source* or similar elsewhere). In `Authentication-Results`, `spf`, `dkim` and `dmarc` must say `pass`. If one fails, fix that first.
2. **Test with an outside service** such as [mail-tester.com](https://www.mail-tester.com/): send a normal message to the address it gives you and it lists what it would improve. That address and the message go to a third party, so don't include anything private.
3. **See what Gmail thinks of you** in [Google Postmaster Tools](https://postmaster.google.com/): spam rate, authentication and errors. With little volume it may show no data.
4. **Read the errors** in **Sending mode → Outgoing queue**: many servers say the reason and how to appeal.

| What you see | Likely cause |
| --- | --- |
| `spf=fail` | The server's IP isn't in the SPF, or there are two SPF records. |
| `dkim=fail` or `dkim=none` | The TXT record isn't published, or was cut when pasted. |
| `dmarc=fail` with SPF and DKIM passing | They pass for a domain other than the one in **From**. |
| Everything passes and it still goes to spam | Reverse DNS, or an IP or domain that is still new. Go back to [the first weeks](#the-first-weeks). |
| `550` with "blocked" or "blacklisted" | The IP is on a list. The message usually includes the link to get off it. |

## If it isn't enough

Some IP ranges have such a bad reputation that mail goes to spam however well it's configured. You can ask for another IP, or keep RustMail on your server and send through a [provider](sending-mail.md), which changes nothing else: receiving, mailboxes and data stay with you. You can switch between the two at any time in **Sending mode**.
