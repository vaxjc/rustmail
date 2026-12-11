---
title: Calendar
description: Views, events, guests, video calls and email invitations in the RustMail calendar, and its current limits.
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

When you save an event with new guests, RustMail sends **an email invitation** to each of them, from your address, with the title, date and time (in UTC), location, description and, if there is one, the video call link.

| Guest | What they receive |
| --- | --- |
| User in your organization | The invitation in their inbox **and** the event in their calendar, marked as invited. |
| Someone outside | Only the invitation email, sent through the outgoing relay. |

Current limits, so they don't catch you by surprise:

- The invitation is a **plain-text** email; it has no `.ics` file, so other calendar apps won't add it automatically with an accept button.
- **There are no RSVPs**: each guest's status (Pending, Going, Not going, Maybe) is shown, but for now it always stays **Pending** because there's no way to respond from RustMail.
- If you edit an event, only **newly added** guests receive an invitation; existing guests aren't notified of the change. If you delete it, nobody is notified by email (the event disappears from colleagues' calendars).
- There are no recurring events (repeat every week…), reminders, or shared or resource calendars.

All of this is on the [Roadmap](roadmap.md).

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
4. Marta receives an email with the link; Laura sees the event in her calendar. At the scheduled time, join the room and admit Marta when she appears in the waiting room.

The same via the API or the CLI:

```sh
rustmail-cli cal create --title "Demo with Marta (Customer Inc.)" \
  --start "2026-12-11 10:00" --duration 45m \
  --attendees marta@customer.example,laura@example.com --meet
```

See [CLI](cli.md) and [API](api-http.md#create-a-meeting-and-an-event).
