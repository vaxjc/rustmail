-- RustMail on PostgreSQL: core schema (domains, mailboxes, threads, messages, change log, job queue,
-- users, sessions, labels, calendar, meeting rooms, administration and API keys).
--
-- Conventions used by every migration:
-- - Timestamps are unix seconds in BIGINT columns (never timestamptz).
-- - Counters and sizes are BIGINT (Rust i64); yes/no flags are BOOLEAN (Rust bool).
-- - Case-insensitive text (addresses, emails, domain names) uses the `nocase` collation defined here,
--   an ICU nondeterministic collation that compares ignoring case (like SQLite's COLLATE NOCASE).

-- Case-insensitive comparisons for addresses (equality, uniqueness, ordering).
CREATE COLLATION IF NOT EXISTS nocase (provider = icu, locale = 'und-u-ks-level2', deterministic = false);

-- Full-text search: the built-in `simple` configuration (no stemming, mail is multilingual) plus
-- `unaccent`, so "cancion" finds "canción".
CREATE EXTENSION IF NOT EXISTS unaccent;
CREATE TEXT SEARCH CONFIGURATION rustmail_search (COPY = simple);
ALTER TEXT SEARCH CONFIGURATION rustmail_search
    ALTER MAPPING FOR hword, hword_part, word WITH unaccent, simple;

-- Accepted domains. Mail to a domain that is not here is rejected at RCPT TO.
CREATE TABLE domains (
    id          TEXT PRIMARY KEY,
    name        TEXT COLLATE nocase NOT NULL UNIQUE,
    created_at  BIGINT NOT NULL
    -- catch_all_user_id is added below, once `users` exists.
);

-- A mailbox is an address that receives mail. `address` is always lowercase.
CREATE TABLE mailboxes (
    id          TEXT PRIMARY KEY,
    domain_id   TEXT NOT NULL REFERENCES domains(id) ON DELETE CASCADE,
    address     TEXT COLLATE nocase NOT NULL UNIQUE,
    created_at  BIGINT NOT NULL
);

-- Denormalised thread: the inbox lists threads, not messages, so a page costs O(page).
CREATE TABLE threads (
    id               TEXT PRIMARY KEY,
    mailbox_id       TEXT NOT NULL REFERENCES mailboxes(id) ON DELETE CASCADE,
    subject_key      TEXT NOT NULL,          -- normalised subject (without Re:/Fwd:/RV:...)
    subject          TEXT,
    snippet          TEXT,
    message_count    BIGINT NOT NULL DEFAULT 0,
    unread_count     BIGINT NOT NULL DEFAULT 0,
    last_message_at  BIGINT NOT NULL,
    created_at       BIGINT NOT NULL,
    -- A snoozed conversation keeps its Inbox messages in the `snoozed` folder until `snoozed_until`;
    -- when it comes back, `resurfaced_at` moves it to the top of the list.
    snoozed_until    BIGINT,
    resurfaced_at    BIGINT,
    muted            BOOLEAN NOT NULL DEFAULT FALSE,
    important        BOOLEAN NOT NULL DEFAULT FALSE
);
CREATE INDEX threads_mailbox_last_idx ON threads(mailbox_id, last_message_at DESC);
CREATE INDEX threads_subject_idx ON threads(mailbox_id, subject_key, last_message_at);
CREATE INDEX threads_snoozed_idx ON threads(snoozed_until) WHERE snoozed_until IS NOT NULL;

-- Message metadata. The raw MIME lives in the blob store (`blob_key`), never in the database.
CREATE TABLE messages (
    id               TEXT PRIMARY KEY,
    -- Insertion order (tie-breaker when two messages share `received_at`).
    seq              BIGINT GENERATED ALWAYS AS IDENTITY,
    mailbox_id       TEXT NOT NULL REFERENCES mailboxes(id) ON DELETE CASCADE,
    thread_id        TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    blob_key         TEXT NOT NULL,
    size             BIGINT NOT NULL,
    message_id       TEXT,                   -- normalised Message-ID, without < >
    in_reply_to      TEXT,
    references_ids   TEXT,                   -- space-separated ids
    from_addr        TEXT NOT NULL,          -- bare lowercase address
    from_name        TEXT,
    to_addrs         TEXT NOT NULL,          -- comma-separated lowercase addresses
    cc_addrs         TEXT,
    reply_to         TEXT,
    subject          TEXT,
    snippet          TEXT,
    text_body        TEXT,
    html_body        TEXT,
    has_attachments  BOOLEAN NOT NULL DEFAULT FALSE,
    category         TEXT NOT NULL DEFAULT 'primary',   -- primary | promotions
    has_unsubscribe  BOOLEAN NOT NULL DEFAULT FALSE,
    spf              TEXT,                   -- computed by us, never by the sender
    dkim             TEXT,
    dmarc            TEXT,
    envelope_from    TEXT,
    remote_ip        TEXT,
    is_read          BOOLEAN NOT NULL DEFAULT FALSE,
    sent_at          BIGINT,                 -- Date header
    received_at      BIGINT NOT NULL,
    modseq           BIGINT NOT NULL,        -- fed by the change log
    -- System folder (inbox | archive | sent | spam | trash | snoozed) and star.
    folder           TEXT NOT NULL DEFAULT 'inbox',
    is_starred       BOOLEAN NOT NULL DEFAULT FALSE,
    -- TLS version and cipher the message arrived with over SMTP (NULL: plaintext or another path).
    tls_version      TEXT,
    tls_cipher       TEXT,
    -- Encrypted messages (Vault, or a Sent copy encrypted in the browser). vault = TRUE: `blob_key`
    -- points to an OpenPGP message with the whole MIME; `vault_meta` is another OpenPGP message (base64)
    -- with subject, snippet and attachments for the list. Subject, snippet and bodies stay NULL.
    vault            BOOLEAN NOT NULL DEFAULT FALSE,
    vault_meta       TEXT,
    -- Key of the plaintext MIME it arrived with (only an identifier: that blob is deleted). Queue idempotency.
    src_blob         TEXT,
    -- Full-text index (replaces the SQLite FTS5 table). ASCII punctuation is turned into spaces first so
    -- that "ana@example.com" or "foo.bar" are indexed as separate words, as FTS5's unicode61 did.
    search_vector    tsvector GENERATED ALWAYS AS (
        to_tsvector('rustmail_search'::regconfig, regexp_replace(
            coalesce(subject, '') || ' ' || coalesce(from_addr, '') || ' ' || coalesce(from_name, '') || ' ' ||
            coalesce(to_addrs, '') || ' ' || coalesce(text_body, ''),
            '[!-/:-@[-`{-~]+', ' ', 'g'))
    ) STORED
);
CREATE INDEX messages_mailbox_received_idx ON messages(mailbox_id, received_at DESC);
CREATE INDEX messages_thread_idx ON messages(thread_id, received_at);
CREATE INDEX messages_msgid_idx ON messages(mailbox_id, message_id);
CREATE INDEX messages_folder_idx ON messages(mailbox_id, folder, received_at DESC);
-- "First time you get mail from this address": look up earlier messages from the same sender.
CREATE INDEX messages_from_idx ON messages(mailbox_id, from_addr, received_at);
CREATE INDEX messages_blob_idx ON messages(blob_key);
CREATE INDEX messages_vault_idx ON messages(mailbox_id, vault);
CREATE INDEX messages_src_blob_idx ON messages(mailbox_id, src_blob);
CREATE INDEX messages_search_idx ON messages USING GIN (search_vector);
-- Worker idempotency: retrying a job never duplicates the message in a mailbox.
CREATE UNIQUE INDEX messages_blob_mailbox_idx ON messages(mailbox_id, blob_key);

-- Participants per thread: "the sender already takes part" is an index lookup, without LIKE.
CREATE TABLE thread_participants (
    thread_id  TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    address    TEXT NOT NULL,
    PRIMARY KEY (thread_id, address)
);

-- Single change log per mailbox. Feeds JMAP /changes, IMAP CONDSTORE and real-time updates.
CREATE TABLE changes (
    modseq      BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
    mailbox_id  TEXT NOT NULL,
    entity      TEXT NOT NULL,              -- message | thread
    entity_id   TEXT NOT NULL,
    op          TEXT NOT NULL,              -- created | updated | destroyed
    at          BIGINT NOT NULL
);
CREATE INDEX changes_mailbox_idx ON changes(mailbox_id, modseq);

-- Persistent queue. A job is claimed with a lease; if the worker dies the lease expires and another takes it.
CREATE TABLE jobs (
    id            TEXT PRIMARY KEY,
    seq           BIGINT GENERATED ALWAYS AS IDENTITY,
    kind          TEXT NOT NULL,
    payload       TEXT NOT NULL,
    status        TEXT NOT NULL DEFAULT 'queued',   -- queued | done | dead
    attempts      BIGINT NOT NULL DEFAULT 0,
    max_attempts  BIGINT NOT NULL DEFAULT 8,
    run_at        BIGINT NOT NULL,
    locked_until  BIGINT,
    last_error    TEXT,
    created_at    BIGINT NOT NULL
);
CREATE INDEX jobs_ready_idx ON jobs(status, run_at);

-- Organisation users. Each one has a mailbox.
CREATE TABLE users (
    id             TEXT PRIMARY KEY,
    email          TEXT COLLATE nocase NOT NULL UNIQUE,
    name           TEXT NOT NULL,
    password_hash  TEXT NOT NULL,
    mailbox_id     TEXT NOT NULL REFERENCES mailboxes(id) ON DELETE CASCADE,
    created_at     BIGINT NOT NULL,
    is_admin       BOOLEAN NOT NULL DEFAULT FALSE,
    disabled       BOOLEAN NOT NULL DEFAULT FALSE,
    last_login_at  BIGINT
);

ALTER TABLE domains ADD COLUMN catch_all_user_id TEXT REFERENCES users(id) ON DELETE SET NULL;

-- Only the token hash is stored: a copy of the database cannot impersonate sessions.
CREATE TABLE sessions (
    token_hash    TEXT PRIMARY KEY,
    user_id       TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at    BIGINT NOT NULL,
    expires_at    BIGINT NOT NULL,
    -- Where and how the session was opened and when it was last used.
    ip            TEXT,
    user_agent    TEXT,
    last_seen_at  BIGINT,
    method        TEXT
);
CREATE INDEX sessions_user_idx ON sessions(user_id);

-- User labels; as in common webmail, they apply to the conversation. Nested labels use "Parent/Child".
CREATE TABLE labels (
    id          TEXT PRIMARY KEY,
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    color       TEXT,
    created_at  BIGINT NOT NULL,
    -- Sidebar visibility: show | hide | unread.
    visibility  TEXT NOT NULL DEFAULT 'show',
    UNIQUE (user_id, name)
);
CREATE TABLE thread_labels (
    thread_id  TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    label_id   TEXT NOT NULL REFERENCES labels(id) ON DELETE CASCADE,
    PRIMARY KEY (thread_id, label_id)
);

-- Calendar.
CREATE TABLE events (
    id             TEXT PRIMARY KEY,
    owner_user_id  TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    title          TEXT NOT NULL,
    description    TEXT,
    location       TEXT,
    start_at       BIGINT NOT NULL,
    end_at         BIGINT NOT NULL,
    all_day        BOOLEAN NOT NULL DEFAULT FALSE,
    color          TEXT,
    meet_code      TEXT,
    created_at     BIGINT NOT NULL,
    updated_at     BIGINT NOT NULL
);
CREATE INDEX events_owner_range_idx ON events(owner_user_id, start_at);
CREATE TABLE event_attendees (
    event_id  TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    email     TEXT COLLATE nocase NOT NULL,
    status    TEXT NOT NULL DEFAULT 'needs_action',
    PRIMARY KEY (event_id, email)
);
CREATE INDEX event_attendees_email_idx ON event_attendees(email);

-- Permanent meeting rooms (live state is kept in memory).
CREATE TABLE meet_rooms (
    code           TEXT PRIMARY KEY,
    name           TEXT NOT NULL,
    owner_user_id  TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    lobby_enabled  BOOLEAN NOT NULL DEFAULT TRUE,
    created_at     BIGINT NOT NULL
);

-- An alias receives mail and delivers it to one or more users (e.g. sales@ -> the whole team).
CREATE TABLE aliases (
    id          TEXT PRIMARY KEY,
    domain_id   TEXT NOT NULL REFERENCES domains(id) ON DELETE CASCADE,
    address     TEXT COLLATE nocase NOT NULL UNIQUE,
    created_at  BIGINT NOT NULL
);
CREATE TABLE alias_targets (
    alias_id  TEXT NOT NULL REFERENCES aliases(id) ON DELETE CASCADE,
    user_id   TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    PRIMARY KEY (alias_id, user_id)
);

-- Key/value settings (JSON). They take precedence over environment variables.
CREATE TABLE settings (
    key    TEXT PRIMARY KEY,
    value  TEXT NOT NULL
);

-- Personal API keys for the CLI, MCP and automations. Only the SHA-256 of the token is stored.
CREATE TABLE api_keys (
    id            TEXT PRIMARY KEY,
    user_id       TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name          TEXT NOT NULL,
    prefix        TEXT NOT NULL,
    token_hash    TEXT NOT NULL UNIQUE,
    scope         TEXT NOT NULL,              -- read | write | admin
    created_at    BIGINT NOT NULL,
    last_used_at  BIGINT,
    expires_at    BIGINT
);
CREATE INDEX api_keys_user_idx ON api_keys(user_id, created_at DESC);
