-- Dominios que aceptamos. Un correo a un dominio que no está aquí se rechaza en RCPT TO.
CREATE TABLE domains (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL UNIQUE COLLATE NOCASE,
    created_at  INTEGER NOT NULL
);

-- Un buzón es una dirección que recibe correo. `address` siempre en minúsculas.
CREATE TABLE mailboxes (
    id          TEXT PRIMARY KEY,
    domain_id   TEXT NOT NULL REFERENCES domains(id) ON DELETE CASCADE,
    address     TEXT NOT NULL UNIQUE COLLATE NOCASE,
    created_at  INTEGER NOT NULL
);

-- Un hilo desnormalizado: la bandeja lista hilos, no mensajes, así que la lista es O(página).
CREATE TABLE threads (
    id               TEXT PRIMARY KEY,
    mailbox_id       TEXT NOT NULL REFERENCES mailboxes(id) ON DELETE CASCADE,
    subject_key      TEXT NOT NULL,          -- asunto normalizado (sin Re:/Fwd:/RV:...)
    subject          TEXT,
    snippet          TEXT,
    message_count    INTEGER NOT NULL DEFAULT 0,
    unread_count     INTEGER NOT NULL DEFAULT 0,
    last_message_at  INTEGER NOT NULL,
    created_at       INTEGER NOT NULL
);
CREATE INDEX threads_mailbox_last_idx ON threads(mailbox_id, last_message_at DESC);
CREATE INDEX threads_subject_idx ON threads(mailbox_id, subject_key, last_message_at);

-- Metadatos del mensaje. El MIME crudo vive en el almacén de blobs (`blob_key`), nunca en la BD.
CREATE TABLE messages (
    id               TEXT PRIMARY KEY,
    mailbox_id       TEXT NOT NULL REFERENCES mailboxes(id) ON DELETE CASCADE,
    thread_id        TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    blob_key         TEXT NOT NULL,
    size             INTEGER NOT NULL,
    message_id       TEXT,                   -- Message-ID normalizado, sin < >
    in_reply_to      TEXT,
    references_ids   TEXT,                   -- ids separados por espacio
    from_addr        TEXT NOT NULL,          -- dirección desnuda en minúsculas
    from_name        TEXT,
    to_addrs         TEXT NOT NULL,          -- lista de direcciones separadas por coma, minúsculas
    cc_addrs         TEXT,
    reply_to         TEXT,
    subject          TEXT,
    snippet          TEXT,
    text_body        TEXT,
    html_body        TEXT,
    has_attachments  INTEGER NOT NULL DEFAULT 0,
    category         TEXT NOT NULL DEFAULT 'primary',   -- primary | promotions
    has_unsubscribe  INTEGER NOT NULL DEFAULT 0,
    spf              TEXT,                   -- resultado calculado por nosotros, nunca por el remitente
    dkim             TEXT,
    dmarc            TEXT,
    envelope_from    TEXT,
    remote_ip        TEXT,
    is_read          INTEGER NOT NULL DEFAULT 0,
    sent_at          INTEGER,                -- cabecera Date
    received_at      INTEGER NOT NULL,
    modseq           INTEGER NOT NULL        -- se alimenta del log de cambios
);
CREATE INDEX messages_mailbox_received_idx ON messages(mailbox_id, received_at DESC);
CREATE INDEX messages_thread_idx ON messages(thread_id, received_at);
CREATE INDEX messages_msgid_idx ON messages(mailbox_id, message_id);

-- Participantes por hilo: permite comprobar "el remitente ya participa" con un índice, sin LIKE.
CREATE TABLE thread_participants (
    thread_id  TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    address    TEXT NOT NULL,
    PRIMARY KEY (thread_id, address)
);

-- Log único de cambios por buzón. Alimentará JMAP /changes, IMAP CONDSTORE y el tiempo real.
CREATE TABLE changes (
    modseq      INTEGER PRIMARY KEY AUTOINCREMENT,
    mailbox_id  TEXT NOT NULL,
    entity      TEXT NOT NULL,              -- message | thread
    entity_id   TEXT NOT NULL,
    op          TEXT NOT NULL,              -- created | updated | destroyed
    at          INTEGER NOT NULL
);
CREATE INDEX changes_mailbox_idx ON changes(mailbox_id, modseq);

-- Cola persistente. Un trabajo se reclama con un "lease"; si el worker muere, el lease caduca y otro lo retoma.
CREATE TABLE jobs (
    id            TEXT PRIMARY KEY,
    kind          TEXT NOT NULL,
    payload       TEXT NOT NULL,
    status        TEXT NOT NULL DEFAULT 'queued',   -- queued | done | dead
    attempts      INTEGER NOT NULL DEFAULT 0,
    max_attempts  INTEGER NOT NULL DEFAULT 8,
    run_at        INTEGER NOT NULL,
    locked_until  INTEGER,
    last_error    TEXT,
    created_at    INTEGER NOT NULL
);
CREATE INDEX jobs_ready_idx ON jobs(status, run_at);

-- Idempotencia del worker: reintentar un trabajo nunca duplica el mensaje en un buzón.
CREATE UNIQUE INDEX messages_blob_mailbox_idx ON messages(mailbox_id, blob_key);
