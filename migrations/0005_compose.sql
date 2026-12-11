-- Redactar: borradores en el servidor, adjuntos subidos, firmas, plantillas, envío diferido y preferencias.

-- Archivos subidos para adjuntar. El contenido vive en blobs/ (como el MIME); aquí, los metadatos.
CREATE TABLE compose_uploads (
    id            TEXT PRIMARY KEY,
    user_id       TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    filename      TEXT NOT NULL,
    content_type  TEXT NOT NULL,
    size          INTEGER NOT NULL,
    blob_key      TEXT NOT NULL,
    created_at    INTEGER NOT NULL
);
CREATE INDEX compose_uploads_user_idx ON compose_uploads(user_id, created_at);

-- Borradores. También son la «bandeja de salida»: un envío con deshacer o programado es un borrador
-- en estado `scheduled` con un trabajo de la cola (`job_id`) que lo envía a la hora `send_at`.
CREATE TABLE drafts (
    id                   TEXT PRIMARY KEY,
    user_id              TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    from_addr            TEXT,                          -- NULL = dirección principal
    to_addrs             TEXT NOT NULL DEFAULT '[]',    -- listas JSON
    cc_addrs             TEXT NOT NULL DEFAULT '[]',
    bcc_addrs            TEXT NOT NULL DEFAULT '[]',
    subject              TEXT NOT NULL DEFAULT '',
    text_body            TEXT NOT NULL DEFAULT '',
    html_body            TEXT,
    reply_to_message_id  TEXT,                          -- respuesta: mensaje de mi buzón
    thread_id            TEXT,                          -- hilo de esa respuesta (para mostrar el borrador en la conversación)
    attachments          TEXT NOT NULL DEFAULT '[]',    -- ids de compose_uploads, en orden
    status               TEXT NOT NULL DEFAULT 'draft', -- draft | scheduled
    schedule_kind        TEXT,                          -- undo (envío con deshacer) | later (programado)
    send_at              INTEGER,
    job_id               TEXT,
    last_error           TEXT,
    created_at           INTEGER NOT NULL,
    updated_at           INTEGER NOT NULL
);
CREATE INDEX drafts_user_idx ON drafts(user_id, status, updated_at DESC);
CREATE INDEX drafts_thread_idx ON drafts(user_id, thread_id);

-- Firmas: varias por usuario, HTML saneado y texto plano alternativo.
CREATE TABLE signatures (
    id          TEXT PRIMARY KEY,
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    html        TEXT NOT NULL,
    text        TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
);
CREATE INDEX signatures_user_idx ON signatures(user_id, name);

-- Respuestas prediseñadas (plantillas).
CREATE TABLE templates (
    id          TEXT PRIMARY KEY,
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    subject     TEXT NOT NULL DEFAULT '',
    html        TEXT NOT NULL,
    text        TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL,
    UNIQUE (user_id, name)
);

-- Preferencias de redacción por usuario.
CREATE TABLE compose_prefs (
    user_id                     TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    undo_seconds                INTEGER NOT NULL DEFAULT 5,   -- 0, 5, 10, 20 o 30
    default_signature_new       TEXT REFERENCES signatures(id) ON DELETE SET NULL,
    default_signature_reply     TEXT REFERENCES signatures(id) ON DELETE SET NULL
);
