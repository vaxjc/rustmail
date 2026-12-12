-- Sending and operations: bounces and complaints, the suppression list, long relay retries and
-- storage cleanup.

-- Delivery reports received after a message was accepted: bounces (DSN, RFC 3464) and complaints
-- (ARF feedback reports, RFC 5965), addressed to one of our senders or to the bounce address.
-- `verified`: the report refers to a message that was really sent from here (its Message-ID is in
-- the sender's Sent folder); only verified reports add addresses to the suppression list.
CREATE TABLE mail_reports (
    id               TEXT PRIMARY KEY,
    kind             TEXT NOT NULL,                  -- bounce | complaint
    address          TEXT COLLATE nocase NOT NULL,   -- recipient that bounced or complained
    sender           TEXT COLLATE nocase,            -- our sender the report is about (if known)
    status           TEXT,                           -- enhanced status code (5.1.1) or feedback type (abuse)
    diagnostic       TEXT,
    hard             BOOLEAN NOT NULL DEFAULT FALSE, -- permanent: the address is suppressed
    verified         BOOLEAN NOT NULL DEFAULT FALSE,
    original_message_id TEXT,
    -- Only to make processing idempotent: `mid:<the report's own Message-ID>` or, without one, the blob
    -- key of its MIME (deliberately not named like a blob column: it doesn't keep the blob alive, see
    -- src/cleanup.rs).
    source_ref       TEXT NOT NULL,
    received_at      BIGINT NOT NULL,
    UNIQUE (source_ref, address, kind)
);
CREATE INDEX mail_reports_received_idx ON mail_reports(received_at DESC);

-- Suppression list: external addresses that hard-bounced or complained. Sending to them is refused
-- with a clear message until an administrator removes them (Admin → Operations).
CREATE TABLE suppressions (
    id           TEXT PRIMARY KEY,
    address      TEXT COLLATE nocase NOT NULL UNIQUE,
    reason       TEXT NOT NULL,                      -- bounce | complaint
    detail       TEXT,                               -- status code and diagnostic of the last report
    sender       TEXT COLLATE nocase,                -- our sender that got the last report
    hits         BIGINT NOT NULL DEFAULT 1,
    created_at   BIGINT NOT NULL,
    updated_at   BIGINT NOT NULL
);
CREATE INDEX suppressions_updated_idx ON suppressions(updated_at DESC);

-- Relay retries: deadline of an `outbound` job (set on its first failure; NULL again when an
-- administrator retries it by hand, which starts a new window).
ALTER TABLE jobs ADD COLUMN expires_at BIGINT;

-- Storage cleanup runs (see src/cleanup.rs): what each run deleted and how much space it freed.
CREATE TABLE cleanup_runs (
    id               TEXT PRIMARY KEY,
    started_at       BIGINT NOT NULL,
    finished_at      BIGINT,
    blobs_deleted    BIGINT NOT NULL DEFAULT 0,
    bytes_freed      BIGINT NOT NULL DEFAULT 0,
    uploads_deleted  BIGINT NOT NULL DEFAULT 0,
    jobs_deleted     BIGINT NOT NULL DEFAULT 0,
    deliveries_deleted BIGINT NOT NULL DEFAULT 0,
    sessions_deleted BIGINT NOT NULL DEFAULT 0,
    error            TEXT
);
CREATE INDEX cleanup_runs_started_idx ON cleanup_runs(started_at DESC);
CREATE INDEX jobs_finished_idx ON jobs(status, created_at);
