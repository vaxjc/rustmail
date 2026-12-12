---
title: Meetings
description: Video call rooms, roles and co-hosts, the waiting room, admitting, moving and blocking people, breakout rooms, the stored chat, recording to Drive, reconnection, privacy, and browser, HTTPS and TURN requirements.
section: usar
order: 3
---

# Meetings

The **Meet** app (`/meet`) provides video calls in the browser, designed for serving customers: each room can have a **waiting room**, the host decides who gets in, can **move** a person to a colleague's room, and can take someone into a private **breakout room** without ending the call. This page explains rooms and roles, the waiting room, moving people, breakout rooms and announcements, who sees what, and what the browser and network need.

## Rooms and roles

A **room** is permanent: it has a name, an owner and a code in the format `abc-defg-hij`. Its link is `https://mail.example.com/meet/abc-defg-hij`. You can reuse it as often as you like.

| Role | Who | What they can do |
| --- | --- | --- |
| **Owner** | Whoever created the room. | Everything a host can do, plus the room settings: who hosts, co-hosts, the waiting room, how long the chat is kept, unblocking people and deleting the room. Nobody can remove or block the owner. |
| **Host** | The owner and the room's **co-hosts**. In rooms created before co-hosts existed, and in rooms whose owner chose **Everyone in the organization**, every signed-in account is a host. | Admit, decline, move, mute, remove and block people; create, rename and close breakout rooms, move people between them and send announcements; transcribe and record. Joins directly, without waiting. |
| **Member** | Anyone else with a RustMail account who joins while signed in. | Joins directly, talks, shares their screen and chats; sees the room's stored chat. Can't manage people. |
| **Guest** | Anyone who joins with the link without signing in. They only have to type their name. | Talk, watch, share their screen and chat in their space. If the room has a waiting room, they wait until a host admits them. |

New rooms start with **Only the owner and co-hosts**. Roles change live: if the owner makes someone a co-host during the call (⋮ next to their name → **Make co-host**), they get the host controls at once.

In **Meet** you'll see **My rooms** (yours) and **Team rooms** (your colleagues'), with how many people are inside and how many are waiting. To join a room by its code, type it (or paste the link) into the field on the home page.

### Creating a room

**New meeting** → name (for example, "Product demo – Sales") and the **Waiting room** checkbox (ticked by default). Without a waiting room, anyone with the link joins directly. Only the owner can **delete** the room.

### Room settings

The owner opens them with the gear icon, in **My rooms** or in the call bar:

| Setting | What it does |
| --- | --- |
| **Who can host** | **Only the owner and co-hosts** (default) or **Everyone in the organization**. |
| **Waiting room for guests** | Same as when creating the room. |
| **Keep the chat** | How many days the main room's chat is kept: not at all, 1, 7, 30 (default), 90 or 365 days. **Delete the stored chat** empties it. |
| **Co-hosts** | Add an account of the organization by its address, or remove it. |
| **Blocked** | People removed or declined with **block**; **Unblock** lets them ask again. |

[Calendar](calendar.md) events with **Add a RustMail video call** create their own room, always with a waiting room.

> A good setup for a sales team: a **"Sales reception"** room with a waiting room, whose link is published on the website or in the email signature, plus one room per salesperson. Whoever staffs reception admits each customer or moves them to the right salesperson's room.

## Waiting room

When a guest opens the link of a room with a waiting room, they type their name and click **Ask to join**. While waiting:

- They **see and hear nothing** of the call and don't know who is inside. The server sends them no signalling until they're admitted.
- They see the message "Wait for someone to let you in"; they shouldn't close the page.

Hosts in the room get the **People** panel opened with an **In the waiting room** section, showing each name and how long they've been waiting. For each person:

| Action | Result |
| --- | --- |
| **Admit** (✓) | Joins the main room. |
| **Admit all** | Appears when two or more people are waiting. |
| **Decline** (✕) | They see "A host declined your request" and are disconnected. They can ask to join again with the same link. |
| **Decline and block** (⊘) | Same, and they can't ask again: see [Blocking](#removing-and-blocking). |
| **Move to another meeting** (⇄) | See below. |

If no host is inside, the guest keeps waiting until one joins.

## Moving someone to another room

**Move** sends a person, whether waiting or already inside, to **another room** in the organization. Click the ⇄ icon next to their name and choose the destination room.

- The person reconnects to the new room automatically and **joins directly**, skipping the destination's waiting room. To do so they receive a single-use pass that expires after **2 minutes**.
- People in the destination room see them arrive like any other participant.

This is the typical reception case: the customer waits, the receptionist sees their name and moves them to the room of the salesperson who handles their account.

## Breakout rooms

Within a call, hosts can open **breakout rooms**. Each admitted person is either in the **main room** or in a breakout room; audio, video and chat are only shared with people in the same space. There's a maximum of 50 breakout rooms per call.

In the **People** panel, hosts see the main room and each breakout room with its people. The available actions:

| Action | Where | What it does |
| --- | --- | --- |
| **Create breakout room** | Top of the panel | Creates an empty breakout room with the name you choose ("Breakout room 1" if you don't give one). |
| **Take them to a private breakout room** | Door icon next to a person | Creates a "Name – private" breakout room and moves both of you there. This is how you talk privately with a customer without leaving the main call. |
| **Go together to** | Same menu | Moves that person to an existing breakout room (or the main room) and you go with them. |
| **Send without me to** | Same menu | Moves that person to another breakout room (or the main room) and you stay where you are. |
| **Join** | Header of each space | Moves just you to that breakout room or the main room. |
| **Back to the main room** | Banner at the top inside a breakout room | Same as **Join** on the main room. |
| **Close** (✕) | Header of each breakout room | Closes that breakout room; anyone inside goes back to the main room. |
| **Close all** | Top of the panel | Closes all breakout rooms and brings everyone back to the main room. |

Guests can't move between breakout rooms on their own: a host moves them. Inside a breakout room, everyone sees a "Breakout room: …" banner at the top.

### Example: taking a customer aside to negotiate

1. Marta (the customer), Jorge (from her team) and you are on the call.
2. In **People**, next to Marta: **Take them to a private breakout room**. Marta and you move to "Marta – private"; Jorge stays in the main room and can no longer see or hear you.
3. When you're done, **Back to the main room** (or **Go together to → Main room** from Marta's menu).

> Bear in mind that if you take the customer aside and no host is left in the main room, nobody can admit people arriving in the waiting room until you're back.

Hosts can **rename** a breakout room with the pencil next to its name in the people panel; everyone inside sees the new name.

## Announcements to all breakout rooms

In the chat, hosts have a **Send as an announcement to all breakout rooms** checkbox. The announcement reaches **everyone** in the call, whatever space they're in (for example, "We'll be back in the main room in 2 minutes"). A normal chat message is only seen by people in your own space.

## During the call

- **Microphone** and **camera**: buttons in the bottom bar.
- **Present screen**: shares a screen, window or tab; it's shown prominently to everyone else.
- **Chat**: see [The chat that stays](#the-chat-that-stays).
- **Copy meeting link**: to invite someone else.
- **Mute** (hosts only, ⋮ next to a name): turns that person's microphone off; they can turn it on again.
- **Remove** (hosts only, ⋮): takes a person out of the call. It doesn't block them: if the room has no waiting room, they can rejoin with the link.
- **Leave call**: the red button. You can **Rejoin** from the exit screen.

### Removing and blocking

**Remove and block** (⋮ next to a name) and **Decline and block** (waiting room) stop that person from coming back to the room: a signed-in account is recognised by its account; a guest, by a random token their browser keeps for meetings and, as a fallback, by their name together with their network address. They see "You can't join this meeting". The owner can lift the block in the room settings. The owner can't be removed or blocked.

### The chat that stays

Messages and announcements in the **main room** are kept with the room for as many days as the owner chose (30 by default): whoever joins later sees what was said, and members (not guests) also see the messages of earlier calls in the same room. Guests only see the messages of the call they're in. Messages in **breakout rooms** are never stored: they're private conversations. With **Don't keep it**, the chat behaves as before and disappears when the call ends.

### Reconnection

If the connection drops (a network change, the laptop sleeping, or the server restarting for an update), the call shows **Reconnecting…** and the browser tries again for about two minutes, keeping camera and microphone. Whoever comes back returns **to the same place**: admitted (without going through the waiting room again), in the same breakout room and with the same breakout rooms, recording and chat. This works across a restart because the call's state (who is in, breakout rooms, the recording in progress) is also kept in the database for a few minutes. A transcription in progress is closed by a restart and has to be started again.

## Transcription and analysis

With transcription set up by an administrator (**Admin → AI → Meeting transcription**) and the AI feature `meetings` on, a host can click **Transcribe the call** in the call bar, choose an **analysis template** and the language, and start.

- **Consent, person by person.** Everyone in the call, guests included, is asked whether their voice can be included; people who arrive later are asked when they join. Only the voices of those who agree are transcribed. Anyone can change their mind during the call (**Stop including my voice** / **Include my voice** in the banner).
- **Always visible.** While it runs, everyone sees a red banner with who started it and how many voices are included, and the people panel marks whose voice is being transcribed.
- **How it works.** Each browser records **only its own microphone** and uploads it in short pieces, cut at pauses, and only when the person actually spoke (nothing is uploaded while muted or silent). So every sentence already knows who said it, and talk time is exact even when people talk over each other. Breakout rooms aren't transcribed.
- **The service.** The audio goes to the speech-to-text service the administrator chose: any service compatible with OpenAI's `/audio/transcriptions` (OpenAI, Groq, or a Whisper server you run yourself). It's deleted from RustMail as soon as it's transcribed; the text stays in RustMail.
- **When it ends.** A host clicks **Stop transcribing**, or the last person leaves. A few minutes later the transcript is ready under **Meet → Transcripts** (`/meet/transcripts`) for everyone who took part (members, not guests) and the room owner.

Each transcript has three tabs:

| Tab | What's there |
| --- | --- |
| **Summary** | Written by the configured AI with the chosen template: a summary, the template's sections, decisions, **action items** (with owner and due date when they were said; tick them and click **Create tasks** to add them to RustMail Tasks), highlights with the minute, and the tone of each person. Once the call has ended, **Analyse with another template** at any time: each template keeps its own analysis, shown as tabs above the summary, so switching between them costs nothing; analysing again with the same template replaces only that one. Email and downloads use the analysis on screen. |
| **Transcript** | The text with who said what and when, with search. |
| **Analytics** | Duration, talk time, silence, talking over, turns and balance; talk time per person (bars) and share (donut); **who spoke when** (one lane per person, with the topics the AI found); talking over time; and a table per person with turns, longest turn, words per minute, questions and interruptions. |

From the transcript you can also **email the summary** (it opens a message in Mail addressed to the members who took part), download it as **Markdown** or **text**, rename it, and delete it (whoever started it or the room owner).

**Templates.** Eight come built in (meeting notes, sales call, job interview, retrospective, one-on-one, stand-up, customer support, class or talk). Anyone can create their own under **Meet → Transcripts → Analysis templates**: a description of the kind of call and up to 12 sections; administrators can share a template with the whole organization.

**Limits.** The administrator can set the minutes per person per month (`0` = no limit). Each call can be transcribed for as long as it lasts; an uploaded piece can't be longer than 2 minutes or 8 MB.

## Recording

A host with an account can click **Record** (●) in the call bar. The call is recorded **in that host's browser**: a grid with everyone's video and the mixed audio, uploaded in pieces every few seconds while it records. When it stops (the host clicks **Stop recording**, or leaves), RustMail joins the pieces into a WebM file in the host's **Drive** named "Recording – room – date", using their [time zone](ai.md#for-each-user).

- **Notice and consent.** Everyone in the call, guests included, sees a red banner "… is recording this call" and is asked whether they agree to appear. Whoever declines, or hasn't answered yet, is **left out**: their tile shows only their name and their audio isn't mixed in. Anyone can change their mind during the call (**Leave me out** / **Appear in it** in the banner), and the people panel marks who isn't in the recording.
- **Keep the tab open.** If the browser closes, what was uploaded until then is saved after a couple of minutes. After a server restart, the same host's browser keeps recording.
- **Recordings** on the Meet home page lists your recordings: **Watch** the saved file, or, if saving failed (for example, the Drive is full), **Try again** or **Discard**. Failed recordings are deleted after 7 days.
- Only the host's current space is recorded (the main room or the breakout room they're in). It needs a browser that records WebM (Chrome, Edge, Firefox; not Safari). Each piece can't exceed 16 MB, and a recording 4 GB.

## Push notifications

With **Settings → General → Push notifications** on, the room owner and co-hosts who aren't in the call get a notification when someone **asks to join** their room, even with RustMail closed. See [Mail → Push notifications](mail.md#push-notifications).

## Privacy: who sees what

| Person | What they see |
| --- | --- |
| Guest in the waiting room | Nothing of the call. They only know they're waiting. |
| Admitted guest | The people in **their own space** (main room or breakout room), with their names and whether their microphone, camera or screen share is on. They don't see who is in other breakout rooms or who is waiting. |
| Host | Everyone in every space, the waiting room and the breakout room layout. |
| Transcript readers | Members who took part in a transcribed call (and the room owner) can read its transcript and analysis afterwards. Guests can't. |
| Recording | Only the host who recorded it, in their Drive (they can share it like any file). |
| Stored chat | Members and hosts of the room; guests only that of their own call. |

Audio and video travel encrypted (WebRTC uses DTLS-SRTP) **directly between browsers**, or through the TURN server when needed; they never pass through the RustMail server, which only relays the signalling. The server doesn't record calls by itself: a [recording](#recording) is made in a host's browser, with everyone notified and asked, and a **transcription** uploads only the microphone of each person who agrees (the audio is deleted once it's transcribed).

The live state of calls is kept in memory and copied to the database (`meet_live`, `meet_seats`) so that people can [reconnect](#reconnection) after a restart. That copy is deleted a few minutes after a call ends.

## Requirements: browser, HTTPS and TURN

| Requirement | Why |
| --- | --- |
| A current browser (Chrome, Edge, Firefox, Safari), on desktop or mobile. | It uses standard WebRTC. Nothing needs to be installed. |
| **HTTPS** | Browsers only allow camera and microphone access on secure pages (`https://` or `localhost`). Over `http://`, meetings can't use the devices. |
| Camera and microphone permission | The browser asks the first time. If you deny it, change it in the site permissions. |
| Network | By default Cloudflare's public STUN server is used, which is enough for most home networks. On corporate networks, mobile networks with CGNAT or behind strict firewalls you need a **TURN** server. |

### How many people

Calls use a **mesh**: each browser sends its audio and video to every other participant. It works well up to **about 6–8 people** per space; beyond that, each participant's upload bandwidth and CPU become the limit. Breakout rooms help, because each one is a separate mesh. A media server (SFU) for large meetings is on the [Roadmap](roadmap.md).

### Setting up TURN

If the call connects but some people can't see or hear each other, set up TURN. With the Docker installation:

1. Create `A turn.example.com → server IP` (if you use Cloudflare, **DNS only**: grey cloud, not proxied).
2. In `deploy/.env`: `TURN_DOMAIN`, `TURN_PASSWORD` (`openssl rand -hex 24`) and, if the server is behind NAT (common on cloud providers), `TURN_EXTERNAL_IP`.
3. Open `3478/udp`, `3478/tcp` and `49160-49200/udp`.
4. Start it: `docker compose --profile turn up -d`.
5. In **Admin → Sending and receiving**, set the meeting servers (**ICE servers (JSON)**), or use `RUSTMAIL_ICE_SERVERS`:

```json
[{"urls":["stun:turn.example.com:3478"]},
 {"urls":["turn:turn.example.com:3478?transport=udp","turn:turn.example.com:3478?transport=tcp"],
  "username":"rustmail","credential":"YOUR_TURN_PASSWORD"}]
```

TURN credentials are handed to every participant's browser, including guests without an account; that's why the bundled coturn configuration forbids relaying to private networks. With Cloudflare Tunnel you can't host TURN on the same machine (it doesn't receive UDP): use another machine with a public IP or a managed TURN service. More detail in [`docs/DEPLOY.md`](DEPLOY.md#7-https-and-meetings).

## From the API, the CLI or MCP

Creating and listing rooms can be automated (`POST /api/meet/rooms`, `rustmail-cli meet create`, the MCP tool `create_room`). The call itself (waiting room, breakout rooms) is only handled from the web app: the meetings WebSocket doesn't accept API keys. See [API](api-http.md).

| Endpoint | What it does |
| --- | --- |
| `PATCH /api/meet/rooms/{code}` | (Owner) name, `lobby_enabled`, `members_are_hosts`, `chat_retention_days` (0–3650). |
| `GET /api/meet/rooms/{code}/people` | (Hosts) co-hosts and blocked people. |
| `POST /api/meet/rooms/{code}/cohosts` · `DELETE …/cohosts/{user_id}` | (Owner) add a co-host by `email` / remove one. |
| `DELETE /api/meet/rooms/{code}/bans/{id}` | (Owner) unblock. |
| `GET /api/meet/rooms/{code}/chat?before=` · `DELETE …/chat` | The stored chat, newest page first (`before` = id for older pages) / (owner) delete it. |
| `GET /api/meet/recordings` | Your recordings. |
| `POST /api/meet/recordings/{id}/chunks?seq=N` | (Browser) a piece of the recording, raw bytes. |
| `POST /api/meet/recordings/{id}/finish` · `/discard` · `/retry` | Save to Drive / delete what was uploaded / retry a failed save. |

WebSocket messages added for these features: `set_cohost`, `mute`, `kick`/`deny` with `"ban": true`, `rename_breakout`, `chat_history`, `start_recording`, `stop_recording`, `recording_consent`, `leave`; the server sends `role`, `muted`, `recording` and `chat_history`, and `welcome` carries a `resume_token` the browser passes back as `?resume=` to reconnect.
