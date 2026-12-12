-- Calendar: real invitations (iCalendar) with answers, and booking pages.
--
-- Invitations go as iCalendar (`METHOD:REQUEST`), so any calendar adds the event; `sequence` grows with
-- each change the guests are told about. Each guest has a private `token` for the answer link in the
-- email (the link is the only credential: whoever has the email can answer for that guest).

ALTER TABLE events ADD COLUMN sequence INTEGER NOT NULL DEFAULT 0;
ALTER TABLE events ADD COLUMN booking_id TEXT;

ALTER TABLE event_attendees ADD COLUMN name TEXT;
ALTER TABLE event_attendees ADD COLUMN token TEXT;
ALTER TABLE event_attendees ADD COLUMN responded_at BIGINT;
CREATE UNIQUE INDEX event_attendees_token_idx ON event_attendees(token) WHERE token IS NOT NULL;

-- A public page where anyone books a time with a user, among the free slots of their availability.
CREATE TABLE booking_pages (
    id                TEXT PRIMARY KEY,
    user_id           TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    slug              TEXT NOT NULL UNIQUE,              -- /book/<slug>
    title             TEXT NOT NULL,
    description       TEXT NOT NULL DEFAULT '',
    duration_min      INTEGER NOT NULL,
    buffer_before_min INTEGER NOT NULL DEFAULT 0,        -- free time required before ...
    buffer_after_min  INTEGER NOT NULL DEFAULT 0,        -- ... and after each meeting
    min_notice_min    INTEGER NOT NULL DEFAULT 240,      -- nobody books less than this ahead
    max_days_ahead    INTEGER NOT NULL DEFAULT 60,
    max_per_day       INTEGER NOT NULL DEFAULT 0,        -- 0 = no limit
    timezone          TEXT NOT NULL,                     -- IANA zone the availability is written in
    availability      TEXT NOT NULL,                     -- JSON: {"mon": [[540, 1020]], ...} minutes from midnight
    location          TEXT,
    with_meet         BOOLEAN NOT NULL DEFAULT TRUE,     -- each booking gets a video call
    color             TEXT,
    active            BOOLEAN NOT NULL DEFAULT TRUE,
    created_at        BIGINT NOT NULL,
    updated_at        BIGINT NOT NULL
);
CREATE INDEX booking_pages_user_idx ON booking_pages(user_id);

CREATE TABLE bookings (
    id           TEXT PRIMARY KEY,
    page_id      TEXT NOT NULL REFERENCES booking_pages(id) ON DELETE CASCADE,
    event_id     TEXT REFERENCES events(id) ON DELETE SET NULL,
    name         TEXT NOT NULL,
    email        TEXT COLLATE nocase NOT NULL,
    notes        TEXT NOT NULL DEFAULT '',
    start_at     BIGINT NOT NULL,                        -- epoch seconds
    end_at       BIGINT NOT NULL,
    token        TEXT NOT NULL UNIQUE,                   -- link to see or cancel it, sent to whoever booked
    status       TEXT NOT NULL DEFAULT 'confirmed',      -- confirmed | cancelled
    created_at   BIGINT NOT NULL,
    cancelled_at BIGINT
);
CREATE INDEX bookings_page_idx ON bookings(page_id, start_at);
