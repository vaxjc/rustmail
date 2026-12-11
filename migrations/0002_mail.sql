-- Mail features: compose (drafts, uploads, signatures, templates), mailbox management (preferences,
-- filters, blocking, forwarding, vacation), reading privacy, incoming TLS (MTA-STS, TLS-RPT),
-- protected mail and expiry, hidden aliases, Vault/OpenPGP, send limits, avatars and signature images.

-- ---------- Compose ----------

-- Files uploaded to attach. The content lives in the blob store (like the MIME); here, the metadata.
CREATE TABLE compose_uploads (
    id            TEXT PRIMARY KEY,
    user_id       TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    filename      TEXT NOT NULL,
    content_type  TEXT NOT NULL,
    size          BIGINT NOT NULL,
    blob_key      TEXT NOT NULL,
    created_at    BIGINT NOT NULL
);
CREATE INDEX compose_uploads_user_idx ON compose_uploads(user_id, created_at);

-- Drafts. They are also the outbox: an undoable or scheduled send is a draft in state `scheduled`
-- with a queue job (`job_id`) that sends it at `send_at`.
CREATE TABLE drafts (
    id                   TEXT PRIMARY KEY,
    user_id              TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    from_addr            TEXT,                          -- NULL = primary address
    to_addrs             TEXT NOT NULL DEFAULT '[]',    -- JSON lists
    cc_addrs             TEXT NOT NULL DEFAULT '[]',
    bcc_addrs            TEXT NOT NULL DEFAULT '[]',
    subject              TEXT NOT NULL DEFAULT '',
    text_body            TEXT NOT NULL DEFAULT '',
    html_body            TEXT,
    reply_to_message_id  TEXT,                          -- reply: a message in my mailbox
    thread_id            TEXT,                          -- that reply's thread (to show the draft in the conversation)
    attachments          TEXT NOT NULL DEFAULT '[]',    -- compose_uploads ids, in order
    status               TEXT NOT NULL DEFAULT 'draft', -- draft | scheduled
    schedule_kind        TEXT,                          -- undo (undoable send) | later (scheduled)
    send_at              BIGINT,
    job_id               TEXT,
    last_error           TEXT,
    created_at           BIGINT NOT NULL,
    updated_at           BIGINT NOT NULL
);
CREATE INDEX drafts_user_idx ON drafts(user_id, status, updated_at DESC);
CREATE INDEX drafts_thread_idx ON drafts(user_id, thread_id);

-- Signatures: several per user, sanitised HTML and plain-text alternative.
CREATE TABLE signatures (
    id          TEXT PRIMARY KEY,
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    html        TEXT NOT NULL,
    text        TEXT NOT NULL,
    created_at  BIGINT NOT NULL,
    updated_at  BIGINT NOT NULL
);
CREATE INDEX signatures_user_idx ON signatures(user_id, name);

-- Canned responses (templates).
CREATE TABLE templates (
    id          TEXT PRIMARY KEY,
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    subject     TEXT NOT NULL DEFAULT '',
    html        TEXT NOT NULL,
    text        TEXT NOT NULL,
    created_at  BIGINT NOT NULL,
    updated_at  BIGINT NOT NULL,
    UNIQUE (user_id, name)
);

-- Per-user compose preferences.
CREATE TABLE compose_prefs (
    user_id                     TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    undo_seconds                BIGINT NOT NULL DEFAULT 5,   -- 0, 5, 10, 20 or 30
    default_signature_new       TEXT REFERENCES signatures(id) ON DELETE SET NULL,
    default_signature_reply     TEXT REFERENCES signatures(id) ON DELETE SET NULL
);

-- Signature images. Like avatars, the image lives in the blob store; here only its key and metadata.
-- Signatures link them as `/api/mail/signature-images/{id}` and, when sending, they are embedded as
-- `multipart/related` parts with a `Content-ID` (never as a remote URL).
CREATE TABLE signature_images (
    id            TEXT PRIMARY KEY,
    user_id       TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    blob_key      TEXT NOT NULL,
    content_type  TEXT NOT NULL,
    size          BIGINT NOT NULL,
    width         BIGINT NOT NULL,
    height        BIGINT NOT NULL,
    created_at    BIGINT NOT NULL
);
CREATE INDEX signature_images_user_idx ON signature_images(user_id, created_at);

-- Profile pictures. The image lives in the blob store; `version` (a content-hash prefix) goes into
-- `avatar_url` (`?v=`) to bust caches and is the ETag.
CREATE TABLE user_avatars (
    user_id       TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    blob_key      TEXT NOT NULL,
    content_type  TEXT NOT NULL,
    version       TEXT NOT NULL,
    size          BIGINT NOT NULL,
    width         BIGINT NOT NULL,
    height        BIGINT NOT NULL,
    updated_at    BIGINT NOT NULL
);

-- ---------- Mailbox management ----------

-- General mail preferences (JSON validated by the server; missing values take the default).
CREATE TABLE mail_prefs (
    user_id     TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    prefs       TEXT NOT NULL,
    updated_at  BIGINT NOT NULL
);

-- Filters: criteria and actions in JSON, applied in creation order to every incoming message.
CREATE TABLE mail_filters (
    id          TEXT PRIMARY KEY,
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    criteria    TEXT NOT NULL,
    actions     TEXT NOT NULL,
    created_at  BIGINT NOT NULL,
    updated_at  BIGINT NOT NULL
);
CREATE INDEX mail_filters_user_idx ON mail_filters(user_id, created_at);

-- Blocked senders: their mail goes to Spam. `address` is an address or "@domain".
CREATE TABLE blocked_senders (
    id          TEXT PRIMARY KEY,
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    address     TEXT COLLATE nocase NOT NULL,
    created_at  BIGINT NOT NULL,
    UNIQUE (user_id, address)
);

-- Forwarding addresses. Mail is only forwarded to an address confirmed with the code sent to it.
CREATE TABLE forwarding_addresses (
    id               TEXT PRIMARY KEY,
    user_id          TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    address          TEXT COLLATE nocase NOT NULL,
    status           TEXT NOT NULL DEFAULT 'pending',   -- pending | verified
    code_hash        TEXT,
    code_expires_at  BIGINT,
    attempts         BIGINT NOT NULL DEFAULT 0,
    last_sent_at     BIGINT,
    created_at       BIGINT NOT NULL,
    verified_at      BIGINT,
    UNIQUE (user_id, address)
);

-- Automatic forwarding of all incoming mail (to a confirmed address).
CREATE TABLE mail_forwarding (
    user_id      TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    enabled      BOOLEAN NOT NULL DEFAULT FALSE,
    address      TEXT,
    disposition  TEXT NOT NULL DEFAULT 'keep',          -- keep | read | archive | trash
    updated_at   BIGINT NOT NULL
);

-- Automatic reply (vacation).
CREATE TABLE mail_vacation (
    user_id        TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    enabled        BOOLEAN NOT NULL DEFAULT FALSE,
    starts_at      BIGINT,
    ends_at        BIGINT,                               -- exclusive: first instant it stops replying
    subject        TEXT NOT NULL DEFAULT '',
    html           TEXT NOT NULL DEFAULT '',
    text           TEXT NOT NULL DEFAULT '',
    contacts_only  BOOLEAN NOT NULL DEFAULT FALSE,
    internal_only  BOOLEAN NOT NULL DEFAULT FALSE,
    updated_at     BIGINT NOT NULL
);

-- Who has already been answered: at most one reply per sender every 4 days.
CREATE TABLE vacation_replies (
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    sender      TEXT COLLATE nocase NOT NULL,
    replied_at  BIGINT NOT NULL,
    PRIMARY KEY (user_id, sender)
);

-- ---------- Reading privacy ----------
-- Organisation settings (IP retention, security.txt contact, image proxy secret) live in `settings`.

-- Per-user privacy preferences (Settings -> Privacy). No row = defaults.
CREATE TABLE privacy_prefs (
    user_id        TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    -- proxy (always through the image proxy) | ask | never
    remote_images  TEXT NOT NULL DEFAULT 'proxy',
    -- Ask before opening any external link (not only suspicious ones).
    confirm_links  BOOLEAN NOT NULL DEFAULT FALSE,
    updated_at     BIGINT NOT NULL
);

-- "Always show images from this sender" (for the "ask" and "never" modes).
CREATE TABLE image_allowed_senders (
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    address     TEXT NOT NULL,
    created_at  BIGINT NOT NULL,
    PRIMARY KEY (user_id, address)
);

-- ---------- Incoming TLS ----------

-- MTA-STS policy per domain: off | testing | enforce. When it is switched off "mode: none" is served
-- for max_age from retired_at, as RFC 8461 asks.
CREATE TABLE mta_sts_policies (
    domain_id   TEXT PRIMARY KEY REFERENCES domains(id) ON DELETE CASCADE,
    mode        TEXT NOT NULL DEFAULT 'off',
    max_age     BIGINT NOT NULL DEFAULT 86400,
    retired_at  BIGINT,
    updated_at  BIGINT NOT NULL
);

-- TLS-RPT reports (RFC 8460) received at tlsrpt@<domain>: one row per report and policy.
CREATE TABLE tls_reports (
    id             TEXT PRIMARY KEY,
    domain         TEXT NOT NULL,
    org_name       TEXT NOT NULL,
    report_id      TEXT NOT NULL,
    contact        TEXT,
    start_at       BIGINT NOT NULL,
    end_at         BIGINT NOT NULL,
    policy_type    TEXT NOT NULL,
    success_count  BIGINT NOT NULL,
    failure_count  BIGINT NOT NULL,
    failures       TEXT NOT NULL,          -- JSON: [{result_type, sending_mta_ip, receiving_mx, count}]
    received_at    BIGINT NOT NULL,
    UNIQUE (org_name, report_id, domain, policy_type)
);
CREATE INDEX tls_reports_end_idx ON tls_reports(end_at DESC);

-- ---------- Protected mail, expiry and hidden aliases ----------
-- The browser derives the key from the password (PBKDF2-SHA256 -> HKDF) and encrypts with AES-256-GCM.
-- Only salt, iterations, IV and the SHA-256 of a derived access key are stored here.

-- Security options of a draft, saved when "Send" is pressed. No FK to `drafts`: if the draft disappears
-- without being sent, the sweeper deletes the row and its encrypted blob.
CREATE TABLE draft_security (
    draft_id        TEXT PRIMARY KEY,
    user_id         TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    expires_in      BIGINT,                 -- expiry of every copy (seconds) or NULL
    protected       BOOLEAN NOT NULL DEFAULT FALSE,
    salt            TEXT,                   -- base64
    iterations      BIGINT,
    iv              TEXT,                   -- base64 (12 bytes)
    verifier        TEXT,                   -- hex(SHA-256(access key))
    hint            TEXT,
    link_expires_in BIGINT,                 -- lifetime of the protected link (1 h - 28 days)
    blob_key        TEXT,                   -- encrypted copy (body and attachments)
    size            BIGINT,
    link_base       TEXT NOT NULL DEFAULT '', -- public URL for the /p/{token} links
    updated_at      BIGINT NOT NULL
);

-- A protected message that was sent: one encrypted copy shared by all its external recipients.
CREATE TABLE protected_messages (
    id               TEXT PRIMARY KEY,
    user_id          TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    sent_message_id  TEXT NOT NULL,         -- `messages` row of the Sent copy
    rfc_message_id   TEXT,                  -- Message-ID of that copy (to thread the replies)
    from_addr        TEXT NOT NULL,
    from_name        TEXT,
    salt             TEXT NOT NULL,
    iterations       BIGINT NOT NULL,
    iv               TEXT NOT NULL,
    verifier         TEXT NOT NULL,
    hint             TEXT,
    blob_key         TEXT,                  -- NULL after expiring or revoking
    size             BIGINT NOT NULL DEFAULT 0,
    status           TEXT NOT NULL DEFAULT 'active',   -- active | expired | revoked
    expires_at       BIGINT NOT NULL,
    created_at       BIGINT NOT NULL,
    purged_at        BIGINT
);
CREATE INDEX protected_messages_user_idx ON protected_messages(user_id, sent_message_id);
CREATE INDEX protected_messages_expiry_idx ON protected_messages(status, expires_at);

-- One link per external recipient. Only the SHA-256 of the token is stored.
CREATE TABLE protected_recipients (
    id              TEXT PRIMARY KEY,
    protected_id    TEXT NOT NULL REFERENCES protected_messages(id) ON DELETE CASCADE,
    token_hash      TEXT NOT NULL UNIQUE,
    address         TEXT NOT NULL,
    opened_at       BIGINT,
    open_count      BIGINT NOT NULL DEFAULT 0,
    failures        BIGINT NOT NULL DEFAULT 0,   -- consecutive failures (temporary lock every 5)
    total_failures  BIGINT NOT NULL DEFAULT 0,   -- total failures (permanent lock at 20)
    locked_until    BIGINT,
    created_at      BIGINT NOT NULL
);
CREATE INDEX protected_recipients_msg_idx ON protected_recipients(protected_id);

-- Secure replies from the recipient (encrypted with the same password). The notice goes to the sender.
CREATE TABLE protected_replies (
    id              TEXT PRIMARY KEY,
    protected_id    TEXT NOT NULL REFERENCES protected_messages(id) ON DELETE CASCADE,
    recipient_id    TEXT NOT NULL REFERENCES protected_recipients(id) ON DELETE CASCADE,
    iv              TEXT NOT NULL,
    blob_key        TEXT,                  -- NULL after expiring or revoking
    size            BIGINT NOT NULL,
    notice_blob_key TEXT,                  -- MIME of the notice delivered to the sender's mailbox
    created_at      BIGINT NOT NULL
);
CREATE INDEX protected_replies_msg_idx ON protected_replies(protected_id, created_at);
CREATE INDEX protected_replies_notice_idx ON protected_replies(notice_blob_key);

-- Attempt limit per IP on the public page (one-hour window).
CREATE TABLE protected_throttle (
    key           TEXT PRIMARY KEY,
    failures      BIGINT NOT NULL,
    window_start  BIGINT NOT NULL
);

-- Expiry of a sent message: all its copies share the MIME (`blob_key`). When it expires the content is
-- deleted and a tombstone remains ("This message has expired").
CREATE TABLE message_expiry (
    blob_key       TEXT PRIMARY KEY,
    user_id        TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    expires_at     BIGINT NOT NULL,
    expired_at     BIGINT,
    tombstone_key  TEXT
);
CREATE INDEX message_expiry_due_idx ON message_expiry(expired_at, expires_at);
CREATE INDEX message_expiry_tomb_idx ON message_expiry(tombstone_key);

-- Random aliases ("Hide my email"): they deliver to their owner's mailbox and can be disabled.
CREATE TABLE hidden_aliases (
    id            TEXT PRIMARY KEY,
    user_id       TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    address       TEXT COLLATE nocase NOT NULL UNIQUE,
    note          TEXT NOT NULL DEFAULT '',
    enabled       BOOLEAN NOT NULL DEFAULT TRUE,
    on_disabled   TEXT NOT NULL DEFAULT 'reject',   -- reject (550) | drop (accepted and silently discarded)
    received      BIGINT NOT NULL DEFAULT 0,
    blocked       BIGINT NOT NULL DEFAULT 0,
    last_used_at  BIGINT,
    created_at    BIGINT NOT NULL
);
CREATE INDEX hidden_aliases_user_idx ON hidden_aliases(user_id, created_at DESC);

-- Which alias received each message (for the conversation badge). The address is copied so the badge
-- survives the alias being deleted.
CREATE TABLE hidden_alias_messages (
    message_id  TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
    alias_id    TEXT NOT NULL,
    address     TEXT NOT NULL
);
CREATE INDEX hidden_alias_messages_alias_idx ON hidden_alias_messages(alias_id);

-- ---------- Vault and OpenPGP ----------
-- The private key NEVER reaches the server in plaintext: the browser encrypts it with a random key K
-- (AES-256-GCM) and stores K wrapped twice (password via Argon2id, and a 24-word recovery phrase).

-- Each user's OpenPGP key. It can exist without the Vault (only for PGP with other people).
CREATE TABLE user_pgp_keys (
    user_id          TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    fingerprint      TEXT NOT NULL,           -- uppercase hex (40 = v4, 64 = v6)
    public_key       TEXT NOT NULL,           -- ASCII armour
    public_key_bin   BYTEA NOT NULL,          -- binary without armour (WKD)
    key_created_at   BIGINT NOT NULL,
    expires_at       BIGINT,                  -- NULL = never expires
    secret_blob      TEXT NOT NULL,           -- JSON: private key encrypted with K (opaque)
    password_wrap    TEXT NOT NULL,           -- JSON: K encrypted with the password (opaque)
    recovery_wrap    TEXT,                    -- JSON: K encrypted with the recovery phrase (opaque)
    -- An administrator reset the password: `password_wrap` no longer opens with the current one.
    password_stale   BOOLEAN NOT NULL DEFAULT FALSE,
    publish_wkd      BOOLEAN NOT NULL DEFAULT TRUE,
    attach_key       BOOLEAN NOT NULL DEFAULT FALSE, -- Autocrypt header on outgoing mail
    vault_enabled    BOOLEAN NOT NULL DEFAULT FALSE,
    vault_since      BIGINT,
    created_at       BIGINT NOT NULL,
    updated_at       BIGINT NOT NULL
);
CREATE INDEX user_pgp_keys_fpr_idx ON user_pgp_keys(fingerprint);

-- Plaintext MIME to delete as soon as nothing uses it (inbound or outbound queue, other copies).
CREATE TABLE vault_plain_blobs (
    blob_key    TEXT PRIMARY KEY,
    created_at  BIGINT NOT NULL
);

-- Other people's public keys (contacts), per user.
CREATE TABLE pgp_contact_keys (
    user_id      TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    email        TEXT COLLATE nocase NOT NULL,
    fingerprint  TEXT NOT NULL,
    public_key   TEXT NOT NULL,               -- ASCII armour
    source       TEXT NOT NULL,               -- manual | wkd | autocrypt | org
    verified     BOOLEAN NOT NULL DEFAULT FALSE, -- fingerprint checked by the user
    expires_at   BIGINT,
    created_at   BIGINT NOT NULL,
    updated_at   BIGINT NOT NULL,
    PRIMARY KEY (user_id, email)
);

-- ---------- Send limits ----------
-- Sends per user, for the minimum pace between sends and the daily quota (recipients in 24 h).
-- Rows older than 48 h are deleted when sending.
CREATE TABLE send_log (
    id          BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
    user_id     TEXT NOT NULL,
    sent_at     BIGINT NOT NULL,
    recipients  BIGINT NOT NULL
);
CREATE INDEX send_log_user_idx ON send_log(user_id, sent_at);
