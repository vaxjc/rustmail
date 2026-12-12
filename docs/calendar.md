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

Times are shown in your browser's time zone. Each event also keeps the time zone it was written in (see [Time zones](#time-zones)).

## Creating an event

Click **Create event** (or press `c`), or click an empty slot in the day or week view. Fields:

| Field | Notes |
| --- | --- |
| Title | If left empty, it's saved as "(untitled)". |
| Start and end | The end time must be after the start time. An event can't last more than a year. |
| All day | Takes up whole days, with no time. |
| Location and description | Free text. |
| Color | To tell it apart in the view. Without one, the event takes its calendar's color. |
| Repeat | Does not repeat, every day, every week, every weekday, every month, every year, or a custom repeat (see [Repeating events](#repeating-events)). |
| Time zone | The zone the event is written in; by default, your browser's. |
| Guests | Email addresses, inside or outside the organization. |
| Add a room or equipment | Invites a room or a piece of equipment of the organization (see [Rooms and equipment](#rooms-and-equipment)). |
| Calendar | Which of your calendars it goes in (or one shared with you to edit). |
| Reminders | Up to five, each by notification or by email (see [Reminders](#reminders)). |
| Add a RustMail video call | Creates a meeting room for the event (see below). |

## Repeating events

The **Repeat** menu offers the common repeats for the event's start: every day, every week on that weekday, every weekday (Monday to Friday), every month on that day number or on that weekday ("the last Friday"), and every year. **Custom…** opens the rest:

| Option | What it does |
| --- | --- |
| Repeat every | 1 to 999 days, weeks, months or years. |
| On (weekly) | One or more weekdays. |
| Monthly on | The same day number, or the same "n-th weekday" (first to fourth, or last). |
| Ends | Never, on a date (that day included) or after a number of occurrences (up to 5,000). |

A month without the day (the 31st in April, February 29th outside leap years) is skipped, as other calendars do. Repeats are worked out by the server in the event's time zone, so a meeting at 9:00 in Madrid stays at 9:00 across daylight-saving changes; a time that doesn't exist on the day the clocks go forward moves to the first time that does. Other repeat rules that arrive in an imported file or a subscription (iCalendar `RRULE`, for example with `BYMONTHDAY` or `BYSETPOS`) are kept and shown as "Repeats (custom rule)".

When you change or delete one occurrence, RustMail asks which ones:

| Choice | Changing | Deleting |
| --- | --- | --- |
| This event | Only that day changes (an iCalendar `RECURRENCE-ID`); the rest of the series stays as it was. | That day is left out (an `EXDATE`). |
| This and following events | The series is cut: the old one ends the day before and a new one starts with the change. Changed days and days left out after that point go with the new series, and a "after N occurrences" end carries over what's left. | The series ends before that day. |
| All events | The whole series; moving the time moves every occurrence by as much. | The whole series. |

Changing the repeat itself only offers *This and following* or *All*; changing the repeat of all of them discards the days changed one by one. Guests belong to the whole series: invitations carry the rule, the days left out and the days changed, so other calendars show the same thing.

## Time zones

Every event keeps an IANA time zone (`Europe/Madrid`, `America/New_York`…), shown under the times in the form. The view always shows times in the browser's zone; the event's zone decides how its repeats follow daylight-saving changes and goes in the invitations and the feed (`DTSTART;TZID=Europe/Madrid` with its `VTIMEZONE`), and the invitation email gives the time in that zone. All-day events have no zone.

## Reminders

Each person has their own reminders for an event, up to five, from the moment it starts up to four weeks before:

| How | What arrives |
| --- | --- |
| Notification | A notice in RustMail with a sound in every open tab and, if you allowed it in **Calendar settings → Notifications on this device** and the tab isn't in front, a system notification. If no tab was open, the notices from the last hour of events that haven't ended appear when you open RustMail. |
| Email | A short email to your mailbox, from `noreply-calendar@` your domain. |

New events start with your **default reminders** (10 minutes before, by notification, until you change them in **Calendar settings**). People from the organization you invite get their own default reminders; guests outside get nothing from RustMail. In a repeating event, reminders apply to every occurrence.

The server checks every 30 seconds. Each reminder is recorded before it's delivered, so it arrives **once**, even if the server restarts or several processes run; if the server was stopped at that moment, it's still sent up to 10 minutes after the event starts, and skipped after that.

## Several calendars

The sidebar lists **My calendars** (yours) and **Other calendars** (shared with you and subscriptions). Untick one to hide its events (this is kept on each device). The **⋮** button next to one of yours opens its settings.

| Action | How |
| --- | --- |
| Create a calendar | **+** next to *Other calendars* → **Create a calendar**: a name and a color. Every account has a default calendar, which can't be deleted. |
| Share a calendar | In its settings, add people from your organization and choose for each one: **See only free/busy** (their events appear as "Busy", without details), **See all event details**, or **Make changes to events** (they can create, change and delete events there, with you as organizer). |
| Delete a calendar | In its settings; its events are deleted with it and their guests get a cancellation. |

### Subscribing to a calendar

**+** → **Subscribe by address** adds a calendar published by someone else (a holiday calendar, a sports schedule, another app's private address) from its `https://` or `webcal://` address. It's read-only, refreshed every hour (or with **Refresh now** in its settings), and events removed at the source disappear. Its events count as busy for **Find a time** and booking pages, and they aren't in your private address.

The server fetches the address itself, with the same protections as the image proxy: only `http`/`https`, no private, local or metadata addresses (checked after DNS resolution and on each redirect, at most four), 20 seconds, and at most 5 MB and 5,000 events. Up to 30 subscriptions per person.

### Importing an .ics file

**+** → **Import an .ics file** reads a file exported from another calendar (up to 5 MB) into the calendar you choose. Events keep their identifier (`UID`): importing the same file again updates them instead of repeating them. Repeats, days left out, changed days and time zones (also Windows names such as "Romance Standard Time") are kept; guests and the file's own alarms aren't imported, and nobody gets an invitation.

### Your private address (iCal)

In **Calendar settings → Private address in iCal format**, **Create address** gives a link (`https://mail.example.com/ical/<token>.ics`) to see your calendar in other apps that subscribe to calendars. It includes your own calendars and the invitations you haven't declined, from a year ago onwards, with repeats and time zones. Anyone with the link can read it, so keep it to yourself: **Reset address** makes a new one and the old one stops working at once; **Turn off** removes it.

## Rooms and equipment

Administrators add the organization's rooms and equipment in **Calendar settings → Rooms and equipment** (name, type and capacity). Each one gets an address such as `meeting-room-1-room@example.com`.

People invite them from **Add a room or equipment** in the event form, like a guest. A room **answers by itself**: it accepts if it's free during the event (for a repeating event, every occurrence in the next year) and declines if it's already taken. Rooms don't receive emails, and their answer is shown with the other guests. Find a time also shows when a room is busy.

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

### Team pages

A page can also have other hosts from your organization (up to 20), in **Who hosts**:

| Mode | Times offered | Who gets the booking |
| --- | --- | --- |
| Only me | Free times in your calendar. | You. |
| Round robin | Times when at least one host is free. | One free host, taking turns: the one with fewest bookings on that page. The event goes in their calendar. |
| Collective | Only times when **every** host is free. | All of them: the event goes in your calendar and the other hosts attend as guests who have already accepted (they get the invitation). |

The available hours, notice and margins of the page apply to every host, and each host's own calendar decides when they're busy. The public page shows the hosts' names. A host can't book their own page.

### Limits

- CalDAV isn't supported: other apps can read your calendar from the private address, but can't change it.
- Guests outside the organization don't get reminders from RustMail (their own calendar handles that from the invitation).

These are on the [Roadmap](roadmap.md).

## Who can edit

The **organizer** (whoever owns the calendar the event is in) can edit or delete it, and so can people the calendar is shared with to **make changes to events**. Guests see it in their calendar with the organizer shown, but can't change it (they can answer and set their own reminders). Events from subscriptions are read-only.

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
