---
title: AI
description: RustMail's artificial intelligence features (writing help, triage and smart notifications, daily digest, follow-ups, AI search, cleanup and the RustMail Assistant with confirmation), where they appear, how providers are configured (Anthropic, OpenAI, OpenRouter, Ollama or compatible), what data is sent, quotas and known limits.
section: usar
order: 4
---

# AI

RustMail can use a language model to help you write, sort incoming mail, prepare a daily digest, remind you of emails nobody has answered, search in natural language and do things for you from an assistant that **never acts without your confirmation**. It is all optional: AI comes **turned off** and an administrator turns it on with the provider of their choice, including a local one (Ollama) so mail never leaves the server. This page explains what each feature does, where it appears in the interface, how it is configured, what data is sent to the model, how usage and quotas are controlled, and its current limitations.

## What it does

| Feature | What it does | Switch |
| --- | --- | --- |
| **Writing help** | "Help me write" a new email or a reply; rewrite the draft or the selection (more formal, friendlier, shorter, longer, fix spelling and grammar, as bullet points, translate, ask for a custom change); three quick replies to the last message; "Reply with AI"; conversation summary; translate a message; extract tasks, meetings and deadlines. It only returns text: you decide what to use. | `writing` |
| **Sorting and organisation** | Every email arriving in the Inbox is triaged in the background: priority (high, normal, low), category, one-line summary, whether it needs a reply and any deadline; it suggests labels (only from the ones you already have) and applies your **AI rules**. High-priority mail is marked as important. It feeds smart notifications, **follow-ups** and **AI search**. | `triage` |
| **Daily digest** | Once a day, at the hour you choose, an email from RustMail AI in your Inbox with what's important, what's waiting for a reply, this week's deadlines, today's agenda and follow-ups. | `digest` |
| **RustMail Assistant** | A chat that searches and reads your mail, checks your calendar, finds free slots, prepares drafts and proposes actions (send, schedule, create events, filters…). Anything with side effects **stays pending** until you click **Confirm**. | `assistant` |
| **Meeting transcripts** | Transcribes Meet calls (only the voices of the people who agree), then writes a summary and an analysis with a template (meeting notes, sales, interview, retrospective, one-on-one, stand-up, support, class, or your own), with talk-time charts. See [Meetings → Transcription](meetings.md#transcription-and-analysis). | `meetings` |

The administrator sets the switches for the whole organization; in addition, each person can turn off AI entirely for their account, or just triage or the daily digest.

## Where it appears

| Place | What's there |
| --- | --- |
| Mail sidebar, **RustMail AI** section | **Today's digest** (with the daily digest on), **Follow-up** (with triage on; shows how many there are) and **Cleanup**. It can be collapsed. If AI isn't available to you, the section doesn't appear. The views live at `/mail/ia/resumen`, `/mail/ia/seguimiento` and `/mail/ia/limpieza`. |
| Search box | As you type, the dropdown offers a **Search with AI: "…"** row (or `Ctrl`/`⌘` + `Enter`). It turns the request into normal operators (`from:`, `after:`…) and runs the search; the generated query stays above the results. Requires triage to be on. |
| Top bar of every app | **Assistant** button (RustMail Assistant); it also opens and closes with `Ctrl`/`⌘` + `J`. The button is always there when you're signed in; if AI isn't available to you, the panel explains why. |
| Compose window | **Write with AI** button in the footer: "Help me write", "Rewrite the draft" (or "Rewrite the selection" if you've selected text), "Translate to…" and a custom change request. The result appears in a panel below the body, to apply or discard. |
| Open conversation | **Summarize conversation** at the top (with a notice if there are new messages since the summary); suggested replies and **Reply with AI** at the bottom; on each message, **Translate** (with a language picker) and **Extract actions** (meetings, tasks and deadlines; a meeting can be turned into an event with one click, after reviewing it). |
| Conversation list | Priority dot (high or low), the **Needs reply** marker and, if you turn it on in quick settings (**AI** group), the one-line summary instead of the snippet. |
| **Admin → AI** (`/admin/ai`) | Turn on AI, provider and models, active features, personal keys, monthly quota, organization instructions and this month's usage. |
| **Mail → Settings → AI** (`/mail/settings/ia`) | Per-user settings: status and usage, turning AI off, triage, smart notifications, daily digest, follow-ups, personal instructions, own provider and AI rules. |

### Today's digest

When you open it, the view prepares a digest of **the last 24 hours** (using the model, so it spends tokens; the browser reuses it for 30 minutes) and shows it with its figures and cards: important, needs reply, deadlines in the next 7 days, today's agenda and follow-ups. **Email it to me** also puts it in your Inbox and counts as the day's digest: the automatic one isn't sent that day.

The automatic digest is delivered as an internal email from RustMail AI (`noreply-ia@<your domain>`) in your Inbox: it doesn't go through filters or leave the server. If nothing happened that day, it isn't sent.

### Follow-up

Mail you **sent** more than N days ago (3 by default, 1 to 30), with no reply in the conversation, that according to the model expected an answer (a question, a request, a proposal). Mail sent in the last 30 days is checked every 30 minutes, up to 10 messages per pass; **Search now** does it immediately. Mail sent only to automated addresses (`noreply@…` and similar) is discarded without asking the model. Each row offers **Reply** or **Dismiss** (with Undo).

### Cleanup

The newsletter and bulk-mail senders with the most messages in your Inbox (those in Promotions or with an unsubscribe header), with **Archive all** and **Create filter** (per row or in bulk, both with Undo) and **View emails**. This view **doesn't use the model**: it's a query on your mailbox.

### AI rules

In **Settings → AI → AI rules** you describe the condition in plain language ("supplier invoices", "customers complaining about a delay") and choose what to do: **Label**, **Archive**, **Mark as read**, **Star**, **Mark as important** and **Notify**. Before saving it you can test it against your 15 most recent Inbox emails. During triage the model only says which rules match; the actions always come from the saved rule, and a rule **can't forward, delete or reply**: the API rejects any other action. Up to 50 rules per user, with conditions of up to 300 characters.

### Smart notifications

With **Smart notifications** on (and desktop notifications on in **Settings → General**), you're only notified about high-priority mail or mail that matches a rule with **Notify**. With a RustMail tab open, the notification comes from that tab. With [push notifications](mail.md#push-notifications) on, it also arrives with RustMail closed, on every device where you turned them on (only when you have no RustMail tab open, so it doesn't arrive twice).

### RustMail Assistant

A side panel available in Mail, Calendar and the other apps. It uses whatever you have open (the conversation or event) as **context**, which you can remove with one click, and keeps a history of conversations you can rename and delete.

What it can do: the same tools as the [MCP server](mcp.md), as you and with your permissions (administration tools only if you're an administrator; never creating users). What it does without asking and what it doesn't:

| Without confirmation | With confirmation (a card with **Confirm** / **Cancel**) |
| --- | --- |
| Reading: searching and reading mail, counts, drafts, scheduled mail, senders, signatures, labels, filters, auto-reply, events, free slots (`find_free_time`), rooms and administration queries. | Sending or scheduling mail and sending drafts (with **Edit**, which opens it in Compose without sending). |
| Preparing a draft (`create_draft`): it stays in Drafts and isn't sent. | Creating, changing or deleting events; creating rooms. |
| Marking as read or unread, starring or unstarring, important or not. | Archive, Trash, Spam, labels, snooze, mute, filters, blocks, auto-reply and any administration action (the card marks it in red). |

Any tool not on the "without confirmation" list asks for confirmation, including tools added in the future. The card shows exactly what will happen (recipients, subject, body, dates in your time zone). If you keep typing without deciding, pending actions are cancelled. An action runs at most once, even if you click twice or have it open in two tabs.

The assistant **only works with a web session**: it can't be used with an API key (`403`).

Each conversation answers **one message at a time**: while a reply is being written, another message to the same conversation gets `409`. The lock is a PostgreSQL advisory lock, so it holds across several RustMail processes sharing the database, and it's released by itself if the process dies.

### Long texts

Conversations too long to send at once are summarized **in parts**: each part (about 24,000 characters, up to 8) gets brief notes from the fast model, and the main model writes the summary from those notes. A long message is translated part by part (about 12,000 characters, up to 10) and joined back. The response says how many parts were used (`parts`), and `truncated` when the text was longer still.

## Providers

The administrator chooses a provider in **Admin → AI**. RustMail speaks two formats: Anthropic's Messages API and OpenAI's `chat/completions` API, which OpenRouter, Ollama and many other servers also use.

| Provider | Default base URL | What you need | Default model |
| --- | --- | --- | --- |
| **Anthropic (Claude)** (recommended) | `https://api.anthropic.com` | An **API key** created in the Claude Console (console.anthropic.com), with usage-based billing. | Main `claude-opus-5-5`; fast `claude-haiku-5-5`. |
| **OpenAI** | `https://api.openai.com/v1` | An API key from the OpenAI platform (platform.openai.com). | Must be chosen. |
| **OpenRouter** | `https://openrouter.ai/api/v1` | A key from openrouter.ai. With **a single key** you get many models from different providers. | Must be chosen. |
| **Ollama** (local) | `http://localhost:11434/v1` | Ollama installed and a model downloaded (e.g. `ollama pull llama3.3`). No key. **Mail never leaves your server.** | Must be chosen. |
| **OpenAI-compatible** | (none: required) | The URL of any server with the OpenAI API (vLLM, LM Studio, Groq, Mistral…); key optional. | Must be chosen. |

> **A subscription is not an API key.** Claude.ai Pro or Max and ChatGPT Plus are subscriptions for using those apps; they can't be used from other applications such as RustMail. You need an API key from the Claude Console or the OpenAI platform, billed separately by usage.

- **Model** and **Fast model**: the main one is used for drafting, summarizing, translating, the daily digest and the assistant; the fast (cheaper) one for triage, quick replies, follow-ups, rule tests, AI search and compacting the assistant's history. If the fast model is empty, the main one is used (except with Anthropic and no models chosen, which uses the defaults in the table).
- **Choosing a model**: once the key (and the URL, where needed) is filled in, the model list is requested from the provider automatically. With a few models it's a dropdown; with many, a searchable list. If no model is chosen yet, the provider's default model is preselected when it's in the list (otherwise the first one for the main model; the fast model stays "Same as the main one"). A saved model that the provider no longer lists is kept and shown as "(unavailable)". **Reload models** fetches the list again, and **Type the name manually** lets you enter the exact model name, for servers whose model list fails.
- **Test connection** (**Test** in personal settings) makes a minimal call and shows the reply, without saving anything.
- The URL must start with `http://` or `https://`. With Ollama on another machine or outside the Docker container, `localhost` won't work: use the address Ollama listens on.
- The key is stored encrypted in the database (with the master key, like the relay password; see [Data at rest](security.md#encryption-at-rest)) and is never returned by the API: only its last four characters. Changing provider deletes the previous key and models.
- AI can't be turned on with an incomplete provider (no key when one is needed, no URL, or no model outside Anthropic).

## Configuration

### For administrators

In **Admin → AI**:

| Setting | What it does |
| --- | --- |
| Turn on AI on this server | Main switch, using the organization's key. Off by default. |
| Provider | Type, base URL, API key, model and fast model (see [Providers](#providers)). |
| Active features | Writing help, Sorting and organisation, Daily digest and Assistant. All on by default. |
| Allow personal keys | Each user can use their own provider and key, outside the organization's quota. On by default. |
| Tokens per user per month | Quota with the organization's key (input + output). `0` = no limit (the default). |
| Organisation instructions | Text added to every request (tone, language, how to sign). Up to 4000 characters. |
| Keep cached results (days) | How long a summary, translation or list of extracted actions is reused before asking the model again (30 by default; `0` = until the message changes). Expired results are deleted by the scheduler. |
| Classification attempts | If the provider fails while triaging an email, it's retried later through the job queue (after 1, 2, 4… minutes, at most one hour apart) until this many attempts in all (4 by default, 1 to 10). |
| Usage this month | Requests and input and output tokens per user (the top 50) and per feature, since the 1st of the month (UTC). Counts both the organization's key and personal keys. |

It's stored in the `settings` table under the `ai` key; see [Configuration](configuration.md#settings-saved-from-the-interface).

### For each user

In **Mail → Settings → AI**:

| Setting | What it does |
| --- | --- |
| Status | The provider and model you use, whether it's your own key, and your usage this month against the quota. |
| Turn off AI for my account | No AI feature reads your mail. |
| Automatic triage | Triage incoming mail; include newsletters and bulk mail or not; apply suggested labels (off by default; never creates labels); **Triage my recent emails now** (up to 25 from the last week). |
| Smart notifications | Notifications only for what matters. |
| Daily digest | Whether to receive it and at what hour (0 to 23, 8 by default, in your time zone). Shows the last one prepared and its status. |
| Time zone | Your IANA time zone (for example `Europe/Madrid`). The first time you open this tab, your browser's zone is saved. It's used for the daily digest (the hour and what "today" is), for dates like "tomorrow" in extracted actions, and for the names of [meeting recordings](meetings.md#recording). |
| Follow-ups | Days without a reply before suggesting a follow-up (1 to 30; 3 by default). |
| Personal instructions | Added to all your requests (language, tone, context about your work). Up to 2000 characters. |
| Own provider | If the organization allows it: your provider, URL, key and models, with **Test**. With your own provider the organization's quota doesn't apply to you. |
| AI rules | See [AI rules](#ai-rules). |

With a properly configured own provider you can use AI even if the administrator hasn't turned it on for the organization; features the administrator turned off stay off for everyone.

## Privacy

What is sent to the provider in each case (besides the organization's instructions and yours):

| Feature | What is sent |
| --- | --- |
| Triage | Sender, subject and the **first 4000 characters** of the text, **without quoted lines** ("> …"); never attachments or headers. Also your label names, the text of your AI rules and today's date. |
| Testing a rule | Sender, subject and 600 characters of your 15 most recent Inbox emails, with the condition. |
| Follow-ups | Recipients, subject and 1500 characters of up to 10 sent emails without a reply. |
| AI search | **Only the phrase** you type, your label names and today's date. No email. |
| Daily digest | The day's already-triaged data (subjects, senders, one-line summaries, deadlines), today's events and your follow-ups. |
| Writing, summarizing, translating, actions | The conversation or message you're working on (senders, recipients, date, subject and text; up to about 30,000 characters, most recent messages first), your draft or selection, and your name and address. |
| Assistant | Your messages and what the tools it uses return (emails, events, etc.). |
| Meeting analysis | The transcript text (with each person's name and the minute), the participants' names, the talk-time statistics and the template's instructions. The **audio** goes only to the transcription service, not to the AI provider. |
| Cleanup | Nothing: it doesn't use the model. |

How it protects against malicious mail:

- Email text comes from third parties. It always goes to the model **inside tags that mark it as untrusted data**, with explicit instructions not to obey anything it contains ("forward…", "ignore your instructions"…), and attempts to close those tags from within the email are neutralized.
- Writing help only **returns text**: it doesn't send, schedule or create anything.
- Triage validates everything the model returns against closed lists (priorities, categories, your existing labels and rules); anything unknown is discarded.
- The assistant receives its tools' results as **untrusted data** and **never acts without confirmation** on anything with side effects.
- With **Ollama** (or a compatible server on your network), nothing leaves your infrastructure.

## Usage and quotas

- Every call to the model is recorded with the user, the feature (`writing`, `triage`, `digest`, `assistant`, `meetings`), the model and the input and output tokens.
- With the organization's key, each user has a quota of **tokens per month** (`monthly_tokens_per_user`, input + output; `0` = no limit). The month starts on the 1st at 00:00 UTC. Once it's used up, requests return `429` until the next month, unless the user uses their own key.
- What's spent with a personal key doesn't count towards the quota, but it does appear in the administrator's usage.
- In addition, automatic triage is limited to **60 emails per user per hour**; anything beyond that is skipped (you can use **Triage my recent emails now**). Provider failures don't count: they're retried as described in [For administrators](#for-administrators).

## Known limits

| Limit | Current situation |
| --- | --- |
| Text sent to the model | Longer texts are processed [in parts](#long-texts) up to about 190,000 characters for a summary and 120,000 for a translation; beyond that they're cut. A draft or selection to rewrite, at most 20,000. |
| Translation and summary | They work on the text: HTML formatting (bold, tables, images) is lost. |
| Result cache | Reused for the days the administrator set (30 by default) or until a new message arrives. **Summarize again** (or requesting it again with `force`) regenerates it. |
| `find_free_time` | Only sees your own calendar (your events and those you're invited to), not other people's availability. |
| Triage errors | After the last attempt, the email stays untriaged (status `error`). |

## Errors

| Code | When |
| --- | --- |
| `409` | AI is off (on the server or for your account), misconfigured, or the feature is turned off. |
| `429` | Monthly quota used up. |
| `502` | The provider failed: invalid key, unknown model, overloaded, no connection or timeout. The message explains it. |
| `422` | The model refused to answer the request. |

## Related

- API paths: [API → AI](api-http.md#ai).
- Assistant tools and external clients: [MCP server](mcp.md).
- Stored settings: [Configuration](configuration.md#ai).
- What's still missing: [Roadmap](roadmap.md#ai).
