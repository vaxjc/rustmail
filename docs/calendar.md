---
title: Calendar
description: Views, events, invitations with answers, finding a time, booking pages and video calls in the RustMail calendar, and its current limits.
section: usar
order: 2
---

# Calendar

The **Calendar** app (`/calendar`) is each user's schedule. This page explains the views and shortcuts, how to create and edit events, what happens when you invite colleagues and people outside the organization, how to add a video call, and what the calendar doesn't do yet. As in Mail, changes arrive in real time: if a colleague invites you, the event appears without reloading.

## Views and navigation

| View | Key | What it shows |
| --- | --- | --- |
| Day | `d` | One day, by hour. |
| Week | `w` | Seven days, by hour. |
| Month | `m` | A month grid; clicking a day in the mini calendar in the sidebar opens that day. |

| Key | Action |
| --- | --- |
| `t` | Go to today (also the **Today** button). |
| `j` or `n` | Next period. |
| `k` or `p` | Previous period. |
| `c` | Create an event (at the next full hour). |

Times are shown in your browser's time zone.

## Creating an event

Click **Create event** (or press `c`), or click an empty slot in the day or week view. Fields:

| Field | Notes |
| --- | --- |
| Title | If left empty, it's saved as "(untitled)". |
| Start and end | The end time must be after the start time. An event can't last more than a year. |
| All day | Takes up whole days, with no time. |
| Location and description | Free text. |
| Color | To tell it apart in the view. |
| Guests | Email addresses, inside or outside the organization. |
| Add a RustMail video call | Creates a meeting room for the event (see below). |

## Guests and invitations

When you save an event with guests, each one receives **an invitation email** from your address, with an iCalendar file (`invite.ics`, `METHOD:REQUEST`). Outlook, Apple Calendar, Thunderbird and any calendar that reads iCalendar show it as an event with accept buttons, in each person's own time zone. The email also carries the title, date, location, description, the video call link and **a personal answer link** with three buttons: Yes, Maybe and No.

| Guest | What they receive | How they answer |
| --- | --- | --- |
| User in your organization | The invitation in their inbox **and** the event in their calendar. | From the event in their calendar (**Going? Yes / Maybe / No**), or from the email. |
| Someone outside | The invitation email, sent through the outgoing relay. | From the link in the email (a page with no account needed), or with the accept button of their own calendar. |

The answer link only opens a page: the answer is given with a click there, never just by opening the link (mail scanners follow links). Whoever has the email can answer for that guest, as with any calendar invitation.

An answer sent by another calendar (an iCalendar `METHOD:REPLY`, what Outlook or Apple send when you press Accept) is applied when it reaches your mailbox, as long as it passes DMARC and comes from that guest's own address.

Invitations aren't kept in your Sent folder: the event is the record.

### Changes and cancellations

| What you do | Who is told |
| --- | --- |
| Change the time, title, place, description or video call | Every guest gets an **update** (same event, higher `SEQUENCE`). A change of time asks everyone to answer again. |
| Change only the color | Nobody. |
| Add guests | The new ones get the invitation. |
| Remove a guest | That guest gets a **cancellation** (`METHOD:CANCEL`). |
| Delete the event | Every guest who hadn't declined gets a cancellation. |

### Finding a time

In the event dialog, **Find a time** shows, for the chosen day, when you and the guests from your organization are busy (from 7:00 to 21:00; only start and end, never what the event is), and suggests the times free for everyone between 8:00 and 19:00. Click one to move the event there. People outside the organization are listed as "availability unknown". The same information is in the API: `GET /api/calendar/freebusy?emails=a@x,b@x&from=…&to=…`.

## Booking pages

A booking page is a public link (`https://mail.example.com/book/your-name-30`) where anyone, with no account, books a free time with you, like a scheduling service. Open **Booking pages** in the calendar sidebar to create and manage them.

| Setting | What it does |
| --- | --- |
| Title, description, link | What the page shows. The link is made from the title if you leave it empty. |
| Duration | From 5 minutes to 8 hours. Starts are offered every half hour for a 30-minute meeting (every 15 to 60 minutes depending on the duration). |
| Time zone and available hours | Ranges per weekday (several per day, e.g. 9:00–14:00 and 16:00–18:00), in the zone you choose. Daylight-saving changes are taken into account. |
| Minimum notice | Nobody books less than this ahead (4 hours by default). |
| Bookable up to | How many days ahead (60 by default). |
| Free time before / after | A margin required around each booking. |
| Bookings per day | A daily limit (0 = none). |
| Location, video call | Each booking can get its own RustMail video call. |
| Taking bookings | Pause the page without deleting it. |

What the visitor sees: the days with free times and, for each day, the free starts **in their own time zone**. Your calendar is never shown: a time is offered only if it falls inside your available hours and you have no event then (events you declined and all-day events don't count).

When someone books:

1. The time is checked again (if someone else just took it, they're asked to choose another).
2. The event is created in your calendar with the person as a guest who has already accepted, their notes in the description and, if the page has it, a video call.
3. The person receives the invitation (with the `.ics`) and a link to see or **cancel** the booking.
4. You receive a short notice email, and the event appears in your calendar in real time.

If the person cancels, the event is removed from your calendar and both of you are told. If you delete the event, the booking is cancelled and the person gets a cancellation. A page accepts at most 20 bookings per hour, so a link can't be used to flood your calendar.

### Limits

- There are no recurring events (repeat every week…), reminders, or shared or resource calendars.
- Times are stored in UTC and shown in each person's browser time zone; an event has no time zone of its own.
- A booking page belongs to one person; there are no round-robin or team pages yet.

These are on the [Roadmap](roadmap.md).

## Who can edit

Only the **organizer** (whoever created the event) can edit or delete it. Guests see it in their calendar with the organizer shown, but can't change it.

## Events with a video call

If you tick **Add a RustMail video call**, the event gets its own meeting room:

- The room has the event's name, you're its owner and it has the **waiting room turned on**: guests without an account wait for a host to admit them.
- The link (`https://mail.example.com/meet/abc-defg-hij`) goes in the invitation and in the event itself, with a button to copy it.
- The room also appears in **Meet → My rooms** and remains even if you delete the event; delete it from there if you no longer need it.

Everything about meetings is in [Meetings](meetings.md).

## Example: scheduling a demo with a customer

1. **Create event** → title "Demo with Marta (Customer Inc.)", tomorrow from 10:00 to 10:45.
2. Guests: `marta@customer.example` and `laura@example.com` (the salesperson joining you).
3. Tick **Add a RustMail video call** and save.
4. Marta receives the invitation and adds it to her calendar with one click; Laura sees the event in her calendar and answers **Yes**. At the scheduled time, join the room and admit Marta when she appears in the waiting room.

The same via the API or the CLI:

```sh
rustmail-cli cal create --title "Demo with Marta (Customer Inc.)" \
  --start "2026-12-11 10:00" --duration 45m \
  --attendees marta@customer.example,laura@example.com --meet
```

See [CLI](cli.md) and [API](api-http.md#create-a-meeting-and-an-event).
