---
title: Mail
description: Everyday use of mail in RustMail, with folders, conversations, inbox tabs, nested labels, snooze and mute, search, rich-text compose, attachments, signatures, templates, undo and schedule send, filters, blocking, forwarding and the vacation responder.
section: usar
order: 1
---

# Mail

The **Mail** app (`/mail`) is RustMail's inbox. This page explains how mail is organized (folders, conversations, tabs, labels), how to snooze, mute or mark a conversation as important, how to search, the keyboard shortcuts, how to compose (formatting, attachments, signatures, templates, drafts, **Undo** and scheduled send) and everything you can adjust in **Settings**: preferences, filters, blocked senders, forwarding and the vacation responder. Changes arrive in real time: new mail shows up without reloading the page.

## Folders

| Folder | What it contains |
| --- | --- |
| **Inbox** | Incoming mail, split into the **Primary**, **Promotions** and **Notifications** tabs (if enabled). See [Inbox tabs](#inbox-tabs). |
| **Starred** | Conversations with at least one starred message, except those in spam or trash. |
| **Snoozed** | Conversations you have [snoozed](#snooze-mute-and-important), sorted by the time they come back. |
| **Important** | Conversations marked as important, except spam and trash. |
| **Sent** | What you have sent (including vacation replies). |
| **Drafts** | Unfinished messages, saved on the server. See [Drafts](#drafts). |
| **Scheduled** | Messages with a send date and time that haven't gone out yet. See [Schedule send](#schedule-send). |
| **Archive** | What you have archived: it leaves the Inbox but isn't deleted. |
| **Spam** | What you have marked as spam and mail from [blocked senders](#blocked-senders). |
| **Trash** | What you have deleted. From here (or from Spam) you can **Delete forever**. |
| **All mail** | Everything except spam and trash. |

Your **labels** appear below the folders.

> RustMail doesn't have a spam filter yet: only what you mark yourself and mail from senders you block goes to Spam. It does check SPF, DKIM and DMARC for every message and warns you when they don't match (see [Verified senders and warnings](#verified-senders-and-warnings)). See the [Roadmap](roadmap.md).

## Conversations

With **Conversation view** (on by default) the list shows **conversations** (threads), not individual messages. A message joins a conversation:

1. if it replies to another message in the mailbox (`In-Reply-To` or `References` headers), or
2. if those headers are missing, it has the same subject (ignoring `Re:`, `Fwd:`, `RV:`…), arrives within the following 7 days **and** its sender already takes part in the conversation.

The second condition stops a stranger from slipping into someone else's conversation by copying the subject. The list goes from newest to oldest, 50 conversations per page (25, 50 or 100 depending on your [settings](#general)). If you turn conversation view off, each message gets its own row (except in Snoozed, which always groups them).

### Reading pane

With the **Reading pane** on (*Right of the list* or *Below the list*), the conversation opens next to the list instead of replacing it. It's only used in windows **1100 pixels wide or more**; on narrower screens the conversation takes up the whole screen as usual.

## Inbox tabs

In the **Inbox**, mail is split into three tabs:

| Tab | What goes there |
| --- | --- |
| **Primary** | Mail written by people, including discussion lists. |
| **Promotions** | Newsletters and marketing: bulk mail with an unsubscribe link (`List-Unsubscribe`) or campaign headers from mailing platforms. |
| **Notifications** | Automated, transactional mail meant for you: receipts, order confirmations, security alerts, sign-in codes and service notifications. |

Mail is classified when it arrives, from its headers and sender address. To fix it, select one or more conversations (or open one) and use **More actions → Move to tab…**: choose the tab and, optionally, **Always put mail from these senders in this tab**, so future mail from those senders skips the automatic classification. The senders with a fixed tab are listed in **Settings → Inbox**, where **Classify automatically** removes the rule (what's already in a tab stays there). Search results don't show tabs: search covers all your mail. In **Settings → Inbox** you can turn off the Notifications tab (that mail then shows up in Primary) or hide the tabs altogether (the Inbox then shows everything together).

## Labels

Labels are personal (each user has their own) and apply to the whole **conversation**, not to a single message.

- **Create**: the **+** button next to "Labels" in the sidebar, or **Settings → Labels**. Choose a name, a color and, optionally, **Nest under** another label.
- **Nested**: a label inside another is stored as `Parent/Child` and appears indented under its parent in the sidebar, with an arrow to collapse and expand it (the web app remembers what you collapsed). Up to 5 levels. The name can't contain `/`: to nest, use **Nest under**.
- **Color**: used for the label in the sidebar and on conversations.
- **In the sidebar**: *Show*, *Hide* or *Show if it has unread messages*. A parent is shown if any of its children should be. If some are hidden, **Manage labels (N hidden)** appears at the end.
- **Counters**: each label shows how many unread conversations it has (not counting spam or trash).
- **Apply or remove**: select conversations (or open one) and use **Label** in the action bar; it has a search box.
- **Move to**: applies the label **and** takes the conversation out of the Inbox (archives it).
- **View**: click the label in the sidebar, or search for `label:name`.
- **Edit or delete**: the pencil next to the label in the sidebar, or **Settings → Labels**. Renaming a parent also renames its children. **Deleting a label also deletes its sublabels**; conversations aren't deleted, they just lose the label.

Limits: 500 labels per user and 80 characters per full name (including `Parent/Child`).

## Conversation actions

Select one or more conversations (checkbox or the `x` key) and use the action bar: mark as read or unread, star, archive, move to inbox, delete (to Trash), mark as spam or not spam, **Label**, **Move to**, **Snooze**, and delete forever (only in Trash and Spam). Up to 500 conversations can be processed at once. Inside a conversation, the **More actions** menu (⋮) adds *Mark as important*, *Mute*, *Unsnooze*, **Filter messages like this** and **Block "sender"**.

Marking as spam never moves your own sent messages in that conversation. When you move a conversation back to the Inbox, your messages go back to Sent.

## Snooze, mute and important

| Action | What it does |
| --- | --- |
| **Snooze** | Takes the conversation out of the Inbox until the time you choose: *Later today* (18:00), *Tomorrow* (8:00), *This weekend* (Saturday 8:00), *Next week* (Monday 8:00) or **Choose date and time** (up to one year ahead). Meanwhile it's in **Snoozed**. At the chosen time it comes back **to the top of the Inbox** and its last message is marked as unread (RustMail checks every 20 seconds). If a reply arrives earlier, it comes back then. If it was archived, its last message is snoozed. The notice offers **Undo**. |
| **Unsnooze** | Moves it back to the Inbox right away. |
| **Mute** | Archives it, and new replies go straight to the **Archive** without passing through the Inbox. It still shows up in searches, All mail and its labels. **Unmute** reverses this for whatever arrives afterwards. |
| **Mark as important** | Adds it to **Important**. With *Important first* as the inbox type, it moves to the top of the Inbox. If **Importance markers** are on, the list shows a marker next to it. Filters can mark it too. |

## Search

Type in the search bar (or press `/`). Free text is matched against the subject, the sender (address and name), the **To** recipients and the message text, using PostgreSQL full-text search:

- **Accent- and case-insensitive**: `cancion` finds "canción", `INVOICE` finds "invoice".
- **Prefix matching on the last word**: `invo` finds "invoice" and "invoices", so results show up while you type.
- **No stemming** (mail is multilingual): apart from that prefix match, words are matched as written. `invoices` doesn't find "invoice".
- **Punctuation splits words**: `ana.ruiz@example.com` is searched as the words `ana ruiz example com`, in that order.
- Several terms must **all** appear (in any order); the words inside quotes must appear **consecutively and in that order**.

You can combine free text with operators:

| Operator | Example | Finds |
| --- | --- | --- |
| `from:` | `from:marta` | Sender (address or name) containing "marta". |
| `to:` | `to:sales@example.com` | Recipient in To or Cc containing that text. |
| `subject:` | `subject:invoice` | Subject containing "invoice". |
| `is:unread` / `is:read` | `is:unread` | Unread / read. |
| `is:starred` | `is:starred` | Starred. |
| `has:attachment` | `has:attachment` | With attachments. |
| `in:` | `in:sent`, `in:snoozed` | One folder: `inbox`, `starred`, `snoozed`, `important`, `sent`, `archive`, `spam`, `trash`, `all`. |
| `label:` | `label:customers` | Conversations with that label (name, case-insensitive). |
| `after:` / `before:` | `after:2026-11-01 before:2026-12-01` | Received on or after / before a date (`YYYY-MM-DD` or `YYYY/MM/DD`, in UTC). |
| `"…"` | `"annual plan"` | Words next to each other, in that order. |
| `-` | `-newsletter` | Exclude messages containing a word (or a word starting with it). |

`from:`, `to:` and `subject:` look for the text anywhere in the field, ignoring case. Values with spaces go in quotes: `from:"ana ruiz"`. Without `in:`, search covers all mail **except spam and trash**. Above the results, **Create filter from this search** opens a new filter with those criteria.

With AI enabled, the search drop-down also offers **Search with AI** (or `Ctrl`/`⌘` + `Enter`): describe what you're looking for in your own words ("supplier invoices from last month with an attachment") and RustMail turns it into these operators. See [AI](ai.md).

Useful examples for a sales team:

```text
from:customer.example has:attachment after:2026-12-01
is:unread label:leads
subject:quote -draft
in:sent to:marta@customer.example
```

## Keyboard shortcuts

Press `?` to see the list on screen. Shortcuts don't fire while you're typing in a text field, and they can be turned off in **Settings → General**.

| Key | Action |
| --- | --- |
| `j` / `k` | Older / newer conversation (in the list it moves the selection; inside a conversation it opens the next or previous one). |
| `o` / `Enter` | Open conversation. |
| `u` | Back to list. |
| `/` | Search. |
| `?` | Show shortcuts. |
| `c` | Compose. |
| `r` | Reply. |
| `a` | Reply all. |
| `f` | Forward. |
| `e` | Archive. |
| `#` | Delete. |
| `s` | Star. |
| `x` | Select conversation. |
| `Shift` + `i` | Mark as read. |
| `Shift` + `u` | Mark as unread. |
| `Ctrl` / `⌘` + `Enter` | Send (in the compose window); in search, **Search with AI**. |
| `Ctrl` / `⌘` + `J` | Open or close RustMail Assistant (in any app). |
| `Esc` | Save the draft and close the compose window. |

In the editor: `Ctrl`/`⌘` + `B`, `I` and `U` (bold, italic, underline), `Ctrl`/`⌘` + `K` (link), `Ctrl`/`⌘` + `Shift` + `7` / `8` (numbered / bulleted list) and `Ctrl`/`⌘` + `Shift` + `9` (quote).

## Compose, reply and forward

- **Compose** (`c` or the **Compose** button) opens a floating window. You can have up to three at once, minimize them or view them full screen; a fourth replaces the oldest one (which stays in Drafts).
- **Reply**, **Reply all** and **Forward** open at the bottom of the conversation; **Open in a window** moves them to a floating window. The reply stays in the same thread for you and for the recipient.
- **From**: if an organization alias delivers mail to you (for example `sales@example.com`), a selector appears so you can send **as that alias**. You can only send from your own address or from an alias that includes you.
- **To**, **Cc** and **Bcc**: **suggestions** appear as you type (people in the organization, aliases and lists, people who write to you and whom you write to, sorted by frequency). `Enter`, `Tab`, comma, semicolon or space (after a complete address) turn what you typed into a chip; a mistyped address is flagged. Bcc recipients don't appear in the message headers.
- **Formatting**: the **Formatting options** button shows the toolbar: bold, italic, underline, lists, quote, link and remove formatting. The message is sent as HTML along with a plain-text version.
- At most 100 recipients per message (To + Cc + Bcc).

What happens when the message goes out:

| Recipient | Delivery |
| --- | --- |
| Another user or alias in your organization | Immediately, inside the server itself. |
| An address on another domain | Through the configured outbound server, with automatic retries. If none is configured, the message stays in the queue and ends up failed. See [Sending mail](sending-mail.md#queue-and-retries). |
| An address on your domain that doesn't exist | The send is rejected with an error saying the address doesn't exist in the organization. |

### Drafts

Everything you write is **saved automatically on the server** (a little over a second after you stop typing, and when you close the window), with recipients, subject, formatting and attachments. So you can close the window, reload the page or continue on another device:

- **Drafts** (sidebar) lists unfinished messages; click one to pick it up again or discard it with the trash icon.
- An unfinished **reply** reopens on its own when you open the conversation. (An unfinished **forward** only appears in Drafts, not in the conversation.)
- **Discard draft** (trash icon in the window) deletes it together with its attachments.

### Attachments

- **Attach**: the paperclip button, or drag files onto the compose window. They upload while you keep writing; **Send** waits for them to finish.
- **Forward** includes the original message's attachments; you can remove the ones you don't want before sending.
- Up to **50 attachments** per message, and the whole message (attachments plus their encoding, which adds about a third) can't exceed the **maximum message size**: 25 MiB by default (`RUSTMAIL_MAX_MESSAGE_BYTES`).
- **Received**: they appear at the bottom of the message and download with one click. For safety, HTML, SVG, XML or JavaScript files are always downloaded as a generic file, never opened in the browser inside RustMail.

### Signatures

Create them in **Settings → Compose → Signature**: you can have up to 20, with formatting (bold, links, lists…). Under **Default signature** you choose which one is added **For new messages** and which **For replies and forwards** (or *No signature*). The first signature you create becomes the default for both.

While composing, the window's **Signature** button changes or removes the signature for that message; the signature goes at the end of the text, before the quoted message.

**Images and HTML in the signature.** The editor's **Insert image** button (or pasting or dropping an image) adds a logo or photo: PNG, JPEG, GIF or WebP up to 1 MB (scaled down to 600 px wide). Click the image to change its size (small, medium, large or original), its alt text or to add a link. With **HTML** you edit the signature's code, and with **Import HTML** you paste one from a signature generator (with tables and styles). If the signature uses tables or other structures the visual editor can't edit, it stays in HTML mode with a preview so the formatting isn't lost. Scripts, forms and dangerous styles are removed when saving. Uploaded images travel **inside** the message (not as links), so they show even if the recipient blocks remote images, and they don't reveal when the message is opened; an external image (`https://…`) is kept, but you're warned it may not show.

### Templates

Canned responses for things you write often (price lists, meeting confirmations…). In the compose window, the **Templates** button offers:

- **Insert template**: adds its text at the cursor and, if the subject is empty, uses the template's subject.
- **Save message as template**: saves the current subject and text (without the signature or the quoted message) under a name.

In **Settings → Compose → Templates** you create, edit, rename and delete them. Up to 100 templates, with distinct names.

### Undo send

After you press **Send**, the message waits a few seconds before going out and the "Sending…" notice offers **Undo**: the message returns to the compose window as a draft, untouched. Choose the delay in **Settings → Compose → Undo send**: 5 seconds by default, or 10, 20, 30 or *Off*. If you close the page during that delay, the message is sent anyway: the server does the sending.

### Schedule send

The arrow next to **Send** → **Schedule send** offers *This evening* (18:00), *Tomorrow morning* (8:00), *Monday morning* (8:00) or **Choose date and time** (from one minute to one year ahead, in your browser's time zone). The message moves to **Scheduled**, where you can see when it will go out.

- **Cancel sending** (in Scheduled, or **Undo** in the notice) moves it back to Drafts. To change a scheduled message, edit it: sending is cancelled and it goes back to Drafts.
- The server sends it at the chosen time, even if you don't have RustMail open.
- If it can't be sent at that time (for example, an internal recipient no longer exists), it goes back to **Drafts** with the reason.

## Expiring messages

In Compose, the clock button (**Expires in…**) sets an expiry date on a message: 1 hour, 12 hours, 1 day, 3 days, 1 week or 4 weeks. When it expires, RustMail erases the content of **every copy it stores** (your Sent copy and the mailboxes of recipients in the organization): body, attachments, search index and AI summaries. A placeholder remains with the subject and a note that the message has expired. In the conversation, a chip shows how much time is left.

Mail already delivered to **external** recipients' servers can't be deleted. To make it expire for them too, send it **password protected**: they only get a link, and the content is deleted when the link expires.

## Password-protected mail

The padlock button (**Protect with password**) asks for a password (at least 8 characters), an optional hint and when the link expires (from 1 hour to 28 days; 7 days by default). When you send:

- Recipients **in the organization** get the mail as usual.
- Each **external** recipient only gets a notice saying "<Name> sent you a protected message", with a personal link `https://your-server/p/…` and the hint. The notice contains neither the subject nor the content.
- They open the link without an account, type the password and read the message and its attachments. They can **reply securely**: the reply is encrypted with the same password and reaches your Inbox as "Protected reply from …", in the same conversation; you open it with **Read reply** and the password.

You must give the password some other way (phone, in person…). In your sent message you'll see, per recipient, whether it has been **opened** (and when) or not, failed attempts and the **Revoke** button, which deletes the protected copy immediately. Secure replies are also deleted when the link expires or is revoked.

**Encryption.** The protected copy is encrypted in your browser with AES-256-GCM; the key is derived from the password with PBKDF2-SHA-256 (600,000 iterations, 16-byte random salt) and HKDF. The server only stores the ciphertext and a verifier (SHA-256 of a derived access key, separate from the encryption key), which it uses to limit attempts: after 5 consecutive failures the link is locked for 15 minutes, after 20 in total it's locked for good, and a single IP can't fail more than 30 times per hour across all links. Your copy in Sent and those of internal recipients are regular RustMail mail (not end-to-end encrypted).

## Hide my email (random aliases)

To sign up for shops, newsletters or forums without giving out your address, create a **random alias** such as `nube.parque.42@your-domain`: from **Settings → Aliases** or with **Create alias** next to the "From" selector in Compose. Each alias has a note, counters of received and blocked messages and the date it was last used.

- Mail sent to an alias lands in your mailbox with a badge showing the alias.
- When you reply, RustMail picks the alias as the sender and doesn't include your real name.
- **Turn it off** when spam starts arriving: depending on what you choose, mail is **rejected** (the sender gets a "no such address" error) or **discarded silently**.
- Deleting an alias releases it for good; what you already received stays.

The administrator decides whether aliases can be created, how many per user (20 by default) and on which domain (in **Admin → Aliases and lists**). Also available from the [CLI](cli.md) (`rustmail-cli alias`) and the [MCP server](mcp.md).

## Vault and OpenPGP encryption

In **Settings → Encryption** each person can create their OpenPGP key (generated in the browser) and a 24-word recovery phrase. With the key you can:

- **Read encrypted or signed mail** from any OpenPGP program: it's decrypted in the browser and marked as "Encrypted", "Signed and verified", "Invalid signature" or "Unknown key".
- **Send encrypted**: when composing, if every recipient has a known key, "End-to-end encrypted" appears. It's sent immediately (no undo or scheduling).
- **Publish your key** (WKD) and attach it to what you send (Autocrypt), so others can write to you encrypted.
- **Contacts' keys**: found automatically (colleagues, WKD, Autocrypt) or imported; verify them by comparing the fingerprint over another channel.

The **Vault** stores your mail encrypted with your key as soon as it arrives: the server only keeps sender, recipients, date, size, folder and flags. In exchange, content search runs in your browser, filters only use sender, recipient, attachments and size, AI doesn't read your mail and notifications don't show the subject. You can move your existing mail into the Vault and leave it whenever you want. What you send without the padlock goes out in the clear like any mail; only your Sent copy is encrypted. Details and limits: [Security → Vault and PGP](security.md#vault-and-pgp).

## Contacts

Your **address book** has its own page, **Contacts** (`/contacts`), opened from the apps grid in the header or from the link under the folders in the mail sidebar (the old **Settings → Contacts** address takes you there). Each contact has a name, addresses (up to 10), phones, company, notes and favorite. Search them, filter by **All contacts** or **Favorites** in the sidebar, and create or edit them in a dialog (a sheet from the bottom on a phone); the star marks a favorite. You can also use **More actions → Save contact** in a conversation to save its sender. When you type a recipient, saved contacts (favorites first) are suggested before people in your organization and before addresses you've written to.

- **Import**: a vCard file (`.vcf`, versions 2.1, 3.0 and 4.0, several cards per file) or CSV with a header line (columns such as *Name*, *First Name*/*Last Name*, *E-mail Address*, *Phone*, *Company*, *Notes*, as exported by most address books). A contact whose address is already saved is skipped; cards without a name or a valid address are counted as skipped. Up to 5 MB per file and 10,000 contacts.
- **Export**: the whole address book as vCard 3.0 (or 4.0 through the API) or CSV.

## Mail settings

The gear icon in the mail header opens **Quick settings** (density, inbox type, reading pane and conversation view) and the **See all settings** link (`/mail/settings`). Preferences are saved to your account and apply in any browser. Tabs:

### General

| Setting | Options |
| --- | --- |
| Maximum page size | 25, 50 (default) or 100 conversations. |
| Conversation view | On (default) or off (one message per row). |
| Density | Default, Comfortable or Compact. |
| Snippets | Show a bit of the message next to the subject, or the subject only. |
| Keyboard shortcuts | On (default) or off. |
| Desktop notifications | A browser notification when new mail arrives in the Inbox and RustMail is in the background. The browser asks for permission the first time. |
| Push notifications | On or off **for this device**, with the list of your subscribed devices (remove any of them) and **Send a test**. See [Push notifications](#push-notifications). |
| Time format | Automatic (default: 12-hour in English, 24-hour in Spanish), 24-hour or 12-hour. |
| Language | English or Spanish. It's changed in **Account settings** (see below). |

The web interface is in English by default, with Spanish as a second language. Each user picks the language in **Account settings**; it can also be chosen on the sign-in page and in the setup wizard. On the first visit, a browser language starting with "es" selects Spanish and anything else selects English. The choice is saved in the browser (per device and per signed-in user).

### Push notifications

Push notifications reach your device **even with RustMail closed**, as long as the browser is running (on a phone, the browser or the app installed from it). Turn them on in **Settings → General → Push notifications**: the browser asks for permission and the device is subscribed. They notify you of:

- **Important mail**: what [smart notifications](ai.md#smart-notifications) would show (high priority or an AI rule with **Notify**), only when you have no RustMail tab open.
- **Someone waiting to join** one of your meeting rooms (owner and co-hosts), when you aren't in the call.

Clicking the notification opens the conversation or the room. Texts are in the language you used when subscribing that device. Up to 10 devices per account are kept; a device the push service no longer accepts is removed by itself.

It uses the standard Web Push protocol: the server signs with its own **VAPID** key (created on first use and stored encrypted in the `settings` table) and encrypts each notification for the device (RFC 8291), so the browser vendor's push service only relays an encrypted message. The server must reach the push service over HTTPS on the internet; a self-hosted push service on a private network is refused unless `RUSTMAIL_PUSH_ALLOW_PRIVATE=1` is set.

### Labels

List of labels with their sidebar visibility (*Show*, *Hide*, *If unread*), and buttons to create, edit and delete. See [Labels](#labels).

### Inbox

| Setting | Options |
| --- | --- |
| Inbox type | **Default** (newest first), **Important first**, **Unread first** or **Starred first**. Only changes the order of the Inbox (without a search). |
| Tabs | Show or hide the inbox tabs, and whether automated mail gets its own **Notifications** tab (otherwise it stays in Primary). See [Inbox tabs](#inbox-tabs). |
| Importance markers | Show or hide the marker on important conversations. |
| Reading pane | None (default), right of the list or below the list. See [Reading pane](#reading-pane). |
| Senders with a fixed tab | Senders whose mail always arrives in a chosen tab (see [Inbox tabs](#inbox-tabs)). |

### Filters

A **filter** applies actions to each incoming message that meets some criteria. Create them in **Settings → Filters and blocked addresses → Create filter**, from a search (**Create filter from this search**) or from a message (**Filter messages like this**, which fills in the sender).

| Criterion | Details |
| --- | --- |
| From / To | Address or name. To covers To and Cc. Separate alternatives with commas or `OR`. |
| Subject | Subject text. |
| Has the words / Doesn't have | Looks in subject, body, sender and recipients. Space-separated terms (all must appear), `OR` for alternatives and quotes for phrases. |
| Has attachments | Only messages with attachments. |
| Size | Larger or smaller than N MB. |

**Advanced conditions** add any number (up to 20) of rows *field · comparison · value*, all of which must hold together with the criteria above:

| Field | Comparisons |
| --- | --- |
| **Header** (any, by name: `List-Id`, `X-Mailer`, `Reply-To`…) | contains, doesn't contain, is exactly, matches / doesn't match a regular expression, exists, doesn't exist |
| From (`Name <address>`), To or Cc, Subject, Body | contains, doesn't contain, is exactly, matches / doesn't match a regular expression |

Header values are compared unfolded and with encoded words (`=?utf-8?…?=`) decoded; if a header appears several times, any occurrence counts (and for the negative comparisons, none may match, so an absent header satisfies them). Regular expressions use the syntax of the Rust [`regex`](https://docs.rs/regex) crate, ignore case and always run in linear time; at most 500 characters, and too complex an expression is refused when saving. In the [Vault](#vault-and-openpgp-encryption) only conditions on From and To apply.

Matching ignores case and accents. When you press **Continue** you see how many current conversations match the criteria (with an example) and choose the actions (at least one):

| Action | Effect |
| --- | --- |
| Skip the inbox (archive) | Goes straight to the Archive. |
| Mark as read | Arrives already read. |
| Star | Arrives starred. |
| Apply the label | An existing label (or create a new one from there). |
| Forward to | Only to addresses in your organization or to confirmed [forwarding addresses](#forwarding). |
| Delete (move to trash) | Goes to Trash. |
| Never send to spam | Overrides a [block](#blocked-senders). |
| Always mark as important | Goes to Important. |
| Don't apply the filters below this one | Stops here: later filters aren't checked for this message. |

Check **Also apply to the N matching conversations** to apply it to what you already have as well (every action except forwarding; the 5,000 most recent messages are checked, excluding Sent and Trash, and Spam only with *Never send to spam*; with header conditions, the 1,000 most recent, because the original message has to be read).

How they combine: filters are applied **from top to bottom** in the list (new ones go last; move them with the arrows) and, if several match, their actions add up until one says *Don't apply the filters below this one*. If one archives and another deletes, delete wins; if the sender is blocked, the message goes to Spam unless a filter says *Never send to spam*. Up to 200 filters per user.

### Blocked senders

On the same tab, **Blocked addresses**: new mail from those addresses, or from whole domains written as `@example.com`, goes **straight to Spam**. You can also block from a message with **More actions → Block "sender"**, which offers *Also move the messages you already have from this sender to spam* (those in Inbox, Archive and Snoozed). **Unblock** only affects what arrives afterwards. Up to 1,000 blocked entries.

Blocking doesn't notify the sender or reject the message: it just files it in Spam.

### Forwarding

**Settings → Forwarding** automatically forwards a copy of **all incoming mail** (except Spam and Trash) to another address:

1. **Add forwarding address**: RustMail sends it a **6-digit code** (expires in 7 days; **Resend code** requests another, at most one per minute).
2. Whoever reads that mailbox gives you the code and you type it with **Enter code** (5 attempts per code). Without the code nothing is forwarded: that way nobody can divert your mail to an address they don't control.
3. Choose **Forward a copy of incoming mail** to that address and what to do **with the RustMail copy**: keep it in the inbox, mark it as read, archive it or delete it (move to trash).

Details:

- The original message is forwarded untouched, with its original sender. If the destination server enforces DMARC strictly, it may reject messages from domains that publish `p=reject` (see the [Roadmap](roadmap.md#mail)).
- To forward only some mail, use a filter with **Forward to**. Filters can forward to addresses in the organization without confirmation.
- RustMail breaks forwarding loops: a message isn't forwarded more than three times, nor twice to the same destination.
- If forwarding fails, the message stays in your mailbox anyway and isn't retried.
- Removing the address turns off forwarding to it.
- Forwarding **can only be configured from the web app**: an API key can't see or change it.

### Vacation responder

**Settings → Vacation responder** replies automatically while you're away:

- **First day** and, optionally, **Last day** (inclusive). Outside those dates it doesn't reply, even if it's on.
- **Subject** (if left empty, "Re: original subject") and **Message** with basic formatting (bold, italic, underline, lists and links).
- **Only reply to people I've written to before** and **Only reply to people in my organization**.

While it's active, a banner above the inbox reminds you, with **End now**. How it behaves (following RFC 3834, the standard for automatic replies):

- It replies **at most once every 4 days** to each sender. Saving changes resets that count: people who got the previous reply will get the new one.
- It **never** replies to bounces, automated mail (`Auto-Submitted`), bulk mail (`Precedence: bulk`, `list` or `junk`), mailing lists (`List-*`), mail classified as Promotions or Notifications, addresses such as `no-reply@…`, `mailer-daemon@…` or `postmaster@…`, or anything that goes to Spam or Trash.
- The reply carries `Auto-Submitted: auto-replied` (so other responders don't answer it) and is saved in **Sent**, in the same conversation.

### Compose

Signatures and default signature, **Undo send** delay and templates. See [Signatures](#signatures), [Undo send](#undo-send) and [Templates](#templates).

### Storage and import

Your mailbox's usage and limit (if the administrator set one). It counts every message, including Trash and Spam; Drive files count separately. From 90 % a notice appears above the mail list, and when the mailbox is full new mail is refused until you free space (see [Storage quotas](administration.md#mail-storage-quotas)).

**Import mail (mbox)**: upload an `.mbox` file exported from another provider or mail client (up to 4 GB). It's processed in the background with its progress shown on this page, and you can keep working or leave. Received messages go to the Archive or the Inbox (your choice), with an optional label; those sent from your address go to Sent; all arrive read, keep their original date and don't trigger filters, forwarding or auto-replies. Messages whose `Message-ID` is already in your mailbox are skipped, so importing the same file twice doesn't duplicate anything. One import at a time; **Cancel** stops it (what's already imported stays). If the mailbox fills up, the import stops there.

### Aliases

Your random aliases: create, note, turn on/off, what to do with mail while they're off, and delete. See [Hide my email](#hide-my-email-random-aliases).

### AI

If the administrator has enabled AI: status and usage, turning it off for your account, automatic triage, smart notifications, daily digest and its time, days before follow-ups, personal instructions, your own provider and AI rules. See [AI](ai.md#for-each-user).

## Verified senders and warnings

RustMail evaluates SPF, DKIM and DMARC for every message arriving from the Internet:

- A **shield** next to the sender means the message passes DMARC: the sender's domain authorizes it.
- A **warning** above the body means the message **fails DMARC**: it may not have been sent by who it claims. Be wary of links, attachments and payment requests.

If the sender doesn't publish DMARC, neither is shown. Email HTML is sanitized on the server (no scripts or forms) and displayed isolated in a frame with no permissions. Remote images are **blocked by default** until you press **Show images** (or **Always show from this sender**); you can change this in **Settings → Privacy**. See [Security](security.md#incoming-mail).

## Limits

| Limit | Value |
| --- | --- |
| Recipients per message | 100 (To + Cc + Bcc) |
| Attachments per message | 50, within the maximum message size (25 MiB by default) |
| Scheduled send / snooze | From one minute to one year ahead |
| Signatures / templates | 20 / 100 |
| Labels | 500, up to 5 levels, 80 characters |
| Filters / blocked senders | 200 / 1,000 |
| Filter conditions / regular expression | 20 per filter / 500 characters |
| Contacts | 10,000, 10 addresses and 10 phones each; import file up to 5 MB |
| mbox import | 4 GB per file, 50 MB per message, one import at a time |
| Forwarding addresses | 20 |
| Vacation responder | One per sender every 4 days |
| Message expiry | From 5 minutes to one year (in the web app: from 1 hour to 4 weeks) |
| Protected link | From 1 hour to 28 days; 20 secure replies per recipient, 1 MiB each |
| Password attempts | 5 in a row (15-minute lock), 20 in total per link, 30 failures per IP per hour |
| Random aliases | 20 per user (configurable) |

## Related

- Writing help, triage, daily digest, follow-ups, cleanup and RustMail Assistant: [AI](ai.md).
- [Calendar](calendar.md) and [Meetings](meetings.md).
- Aliases, lists and catch-all: [Domains and DNS](domains-and-dns.md#aliases-and-lists).
- Reading, sending, filtering and scheduling from scripts or assistants: [API](api-http.md), [CLI](cli.md), [MCP](mcp.md).
