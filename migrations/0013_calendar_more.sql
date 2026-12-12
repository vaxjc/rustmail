-- Calendar, part 2: several calendars per person (shared with colleagues), rooms and equipment,
-- subscriptions to calendars elsewhere, recurring events with exceptions, a time zone per event,
-- reminders, a private feed for other calendar apps and team booking pages.

CREATE TABLE calendars (
    id             TEXT PRIMARY KEY,
    owner_user_id  TEXT REFERENCES users(id) ON DELETE CASCADE,  -- NULL for rooms and equipment
    kind           TEXT NOT NULL DEFAULT 'personal',             -- personal | subscription | resource
    name           TEXT NOT NULL,
    color          TEXT NOT NULL DEFAULT '#c2410c',
    is_default     BOOLEAN NOT NULL DEFAULT FALSE,               -- each person has one: new events go there
    -- Subscriptions: an iCalendar URL elsewhere, read-only and refreshed periodically.
    source_url     TEXT,
    fetched_at     BIGINT,
    fetch_error    TEXT,
    -- Rooms and equipment: the address they're invited with (they answer by themselves).
    resource_email TEXT COLLATE nocase UNIQUE,
    resource_type  TEXT,                                         -- room | equipment
    capacity       INTEGER,
    description    TEXT NOT NULL DEFAULT '',
    created_at     BIGINT NOT NULL,
    updated_at     BIGINT NOT NULL
);
CREATE INDEX calendars_owner_idx ON calendars(owner_user_id);
CREATE UNIQUE INDEX calendars_default_idx ON calendars(owner_user_id) WHERE is_default;

-- A calendar shared with a colleague: `freebusy` (only when they're busy), `read` (the details)
-- or `edit` (create, change and delete its events).
CREATE TABLE calendar_shares (
    calendar_id TEXT NOT NULL REFERENCES calendars(id) ON DELETE CASCADE,
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    permission  TEXT NOT NULL,
    created_at  BIGINT NOT NULL,
    PRIMARY KEY (calendar_id, user_id)
);
CREATE INDEX calendar_shares_user_idx ON calendar_shares(user_id);

-- Everyone's existing events go to their default calendar.
INSERT INTO calendars (id, owner_user_id, kind, name, is_default, created_at, updated_at)
    SELECT 'cal_' || md5(id), id, 'personal', 'Calendar', TRUE,
           extract(epoch FROM now())::BIGINT, extract(epoch FROM now())::BIGINT
    FROM users;

ALTER TABLE events ADD COLUMN calendar_id TEXT REFERENCES calendars(id) ON DELETE CASCADE;
UPDATE events e SET calendar_id = c.id FROM calendars c WHERE c.owner_user_id = e.owner_user_id AND c.is_default;
CREATE INDEX events_calendar_idx ON events(calendar_id, start_at);

-- IANA zone the event is written in: all-day dates and repeats follow it.
ALTER TABLE events ADD COLUMN timezone TEXT NOT NULL DEFAULT 'UTC';
-- A series: `rrule` (RFC 5545), the removed occurrences (their original start) and when the last
-- occurrence ends (NULL: never, or not a series). `start_at`/`end_at` are the first occurrence.
ALTER TABLE events ADD COLUMN rrule TEXT;
ALTER TABLE events ADD COLUMN exdates BIGINT[] NOT NULL DEFAULT '{}';
ALTER TABLE events ADD COLUMN until_at BIGINT;
-- A changed occurrence of a series: its series and the start it replaces (iCalendar RECURRENCE-ID).
-- Guests, answers and reminders are those of the series.
ALTER TABLE events ADD COLUMN parent_id TEXT REFERENCES events(id) ON DELETE CASCADE;
ALTER TABLE events ADD COLUMN recurrence_id BIGINT;
-- The iCalendar UID of events imported or read from a subscription (to update them instead of duplicating).
ALTER TABLE events ADD COLUMN uid TEXT;
CREATE INDEX events_parent_idx ON events(parent_id);
CREATE UNIQUE INDEX events_override_idx ON events(parent_id, recurrence_id) WHERE parent_id IS NOT NULL;
CREATE UNIQUE INDEX events_uid_idx ON events(calendar_id, uid) WHERE uid IS NOT NULL AND parent_id IS NULL;
CREATE INDEX events_series_idx ON events(start_at) WHERE rrule IS NOT NULL;

-- Each person's reminders for an event (the series, if it repeats): minutes before, in the app or by email.
CREATE TABLE event_reminders (
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    user_id  TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    minutes  INTEGER NOT NULL,
    method   TEXT NOT NULL DEFAULT 'notify',                    -- notify | email
    PRIMARY KEY (event_id, user_id, minutes, method)
);
CREATE INDEX event_reminders_user_idx ON event_reminders(user_id);

-- Reminders already delivered, so a restart or a second process never repeats one.
CREATE TABLE reminders_sent (
    event_id   TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    user_id    TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    occurrence BIGINT NOT NULL,                                 -- start of the occurrence
    minutes    INTEGER NOT NULL,
    method     TEXT NOT NULL,
    sent_at    BIGINT NOT NULL,
    PRIMARY KEY (event_id, user_id, occurrence, minutes, method)
);
CREATE INDEX reminders_sent_at_idx ON reminders_sent(sent_at);

-- Per-person calendar settings: default reminders and the private feed (`/ical/<token>.ics`).
CREATE TABLE calendar_prefs (
    user_id           TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    default_reminders TEXT NOT NULL DEFAULT '[{"minutes":10,"method":"notify"}]',
    feed_token        TEXT UNIQUE,
    updated_at        BIGINT NOT NULL
);

-- Team booking pages: more hosts, and how a booking is assigned. `single`: the owner;
-- `round_robin`: one free host, taking turns; `collective`: all hosts must be free and all attend.
ALTER TABLE booking_pages ADD COLUMN mode TEXT NOT NULL DEFAULT 'single';
CREATE TABLE booking_page_hosts (
    page_id TEXT NOT NULL REFERENCES booking_pages(id) ON DELETE CASCADE,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    PRIMARY KEY (page_id, user_id)
);
ALTER TABLE bookings ADD COLUMN host_user_id TEXT REFERENCES users(id) ON DELETE SET NULL;
