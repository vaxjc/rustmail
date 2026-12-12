---
title: Meetings
description: Video call rooms, the waiting room, admitting and moving people, breakout rooms for talking privately with a customer, announcements, privacy, and browser, HTTPS and TURN requirements.
section: usar
order: 3
---

# Meetings

The **Meet** app (`/meet`) provides video calls in the browser, designed for serving customers: each room can have a **waiting room**, the host decides who gets in, can **move** a person to a colleague's room, and can take someone into a private **breakout room** without ending the call. This page explains rooms and roles, the waiting room, moving people, breakout rooms and announcements, who sees what, and what the browser and network need.

## Rooms and roles

A **room** is permanent: it has a name, an owner and a code in the format `abc-defg-hij`. Its link is `https://mail.example.com/meet/abc-defg-hij`. You can reuse it as often as you like.

| Role | Who | What they can do |
| --- | --- | --- |
| **Host** | Anyone with a RustMail account who joins while signed in, in **any** room of the organization. | Admit, decline, move and remove people; create and close breakout rooms, move people between them and send announcements. Joins directly, without waiting. |
| **Guest** | Anyone who joins with the link without signing in. They only have to type their name. | Talk, watch, share their screen and chat in their space. If the room has a waiting room, they wait until a host admits them. |

In **Meet** you'll see **My rooms** (yours) and **Team rooms** (your colleagues'), with how many people are inside and how many are waiting. To join a room by its code, type it (or paste the link) into the field on the home page.

### Creating a room

**New meeting** → name (for example, "Product demo – Sales") and the **Waiting room** checkbox (ticked by default). Without a waiting room, anyone with the link joins directly. Only the owner can **delete** the room.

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

## Announcements to all breakout rooms

In the chat, hosts have a **Send as an announcement to all breakout rooms** checkbox. The announcement reaches **everyone** in the call, whatever space they're in (for example, "We'll be back in the main room in 2 minutes"). A normal chat message is only seen by people in your own space.

## During the call

- **Microphone** and **camera**: buttons in the bottom bar.
- **Present screen**: shares a screen, window or tab; it's shown prominently to everyone else.
- **Chat**: messages are only visible to people in the call and are deleted when it ends. They aren't stored on the server.
- **Copy meeting link**: to invite someone else.
- **Remove** (hosts only): takes a person out of the call. It doesn't block them: if the room has no waiting room, they can rejoin with the link.
- **Leave call**: the red button. You can **Rejoin** from the exit screen.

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

## Privacy: who sees what

| Person | What they see |
| --- | --- |
| Guest in the waiting room | Nothing of the call. They only know they're waiting. |
| Admitted guest | The people in **their own space** (main room or breakout room), with their names and whether their microphone, camera or screen share is on. They don't see who is in other breakout rooms or who is waiting. |
| Host | Everyone in every space, the waiting room and the breakout room layout. |
| Transcript readers | Members who took part in a transcribed call (and the room owner) can read its transcript and analysis afterwards. Guests can't. |

Audio and video travel encrypted (WebRTC uses DTLS-SRTP) **directly between browsers**, or through the TURN server when needed; they never pass through the RustMail server, which only relays the signalling. RustMail doesn't record calls. If someone starts a **transcription** (below), each person who agrees uploads only their own microphone, and the audio is deleted once it's transcribed.

The live state of calls (who's in, breakout rooms, waiting room) is kept in memory: if the server restarts, ongoing calls are cut off and people have to rejoin. The rooms themselves aren't lost.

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
