-- Mail: address book, remote images blocked by default, manual inbox categories, filters with
-- ordering, header conditions and regular expressions, per-mailbox storage quotas and mbox import.

-- ---------- Address book ----------

-- Per-user contacts. `emails` are stored normalised (lowercase, no spaces); the first one is the
-- main address. `phones` are kept as typed.
CREATE TABLE contacts (
    id          TEXT PRIMARY KEY,
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name        TEXT NOT NULL DEFAULT '',
    emails      TEXT[] NOT NULL DEFAULT '{}',
    phones      TEXT[] NOT NULL DEFAULT '{}',
    company     TEXT NOT NULL DEFAULT '',
    notes       TEXT NOT NULL DEFAULT '',
    favorite    BOOLEAN NOT NULL DEFAULT FALSE,
    created_at  BIGINT NOT NULL,
    updated_at  BIGINT NOT NULL
);
CREATE INDEX contacts_user_idx ON contacts(user_id, name);
CREATE INDEX contacts_emails_idx ON contacts USING GIN (emails);

-- ---------- Remote images ----------

-- New users start with remote images blocked until they click "Show images" (users who already
-- chose an option keep it).
ALTER TABLE privacy_prefs ALTER COLUMN remote_images SET DEFAULT 'ask';

-- ---------- Manual categories ----------

-- "Always put mail from this sender in this tab": overrides the automatic classification on receipt.
CREATE TABLE sender_categories (
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    address     TEXT COLLATE nocase NOT NULL,
    category    TEXT NOT NULL CHECK (category IN ('primary', 'promotions', 'notifications')),
    created_at  BIGINT NOT NULL,
    PRIMARY KEY (user_id, address)
);

-- ---------- Filter order ----------

-- Filters now apply in this order (lowest first); existing ones keep their creation order.
ALTER TABLE mail_filters ADD COLUMN position INTEGER NOT NULL DEFAULT 0;
UPDATE mail_filters f SET position = o.n
FROM (SELECT id, ROW_NUMBER() OVER (PARTITION BY user_id ORDER BY created_at, id) AS n FROM mail_filters) o
WHERE o.id = f.id;
CREATE INDEX mail_filters_position_idx ON mail_filters(user_id, position);

-- ---------- Storage quotas ----------

-- Own mail quota per user (a row without a limit = `quota_bytes` NULL). Without a row, the
-- organisation's default (`mail_default_quota_bytes` setting) applies.
CREATE TABLE mail_quotas (
    user_id      TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    quota_bytes  BIGINT
);
-- Usage per mailbox (SUM of sizes) without reading the rows.
CREATE INDEX messages_mailbox_size_idx ON messages(mailbox_id) INCLUDE (size);

-- ---------- mbox import ----------

CREATE TABLE mail_imports (
    id              TEXT PRIMARY KEY,
    user_id         TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    filename        TEXT NOT NULL,
    blob_key        TEXT NOT NULL,
    -- inbox | archive: where received messages go (sent ones always go to Sent).
    folder          TEXT NOT NULL,
    label_id        TEXT REFERENCES labels(id) ON DELETE SET NULL,
    -- queued | running | done | failed | cancelled
    status          TEXT NOT NULL,
    total_bytes     BIGINT NOT NULL,
    -- Offset of the next message to process: a retried job resumes from here.
    processed_bytes BIGINT NOT NULL DEFAULT 0,
    imported        INTEGER NOT NULL DEFAULT 0,
    duplicates      INTEGER NOT NULL DEFAULT 0,
    failed          INTEGER NOT NULL DEFAULT 0,
    error           TEXT,
    created_at      BIGINT NOT NULL,
    finished_at     BIGINT
);
CREATE INDEX mail_imports_user_idx ON mail_imports(user_id, created_at DESC);
