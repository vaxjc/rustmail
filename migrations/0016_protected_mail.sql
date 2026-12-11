-- Correo protegido con contraseña, caducidad de mensajes y alias aleatorios («Ocultar mi correo»).
--
-- Cifrado (ver src/protected.rs y web/src/mail/protected/crypto.ts): el navegador deriva la clave de la
-- contraseña (PBKDF2-SHA256, 600 000 iteraciones → HKDF) y cifra con AES-256-GCM. Aquí solo se guardan la
-- sal, las iteraciones, el vector de inicio y el SHA-256 de una clave de acceso derivada (no la contraseña
-- ni la clave de cifrado). El contenido cifrado vive en el almacén de blobs.

-- Opciones de seguridad de un borrador, guardadas al pulsar «Enviar». Sin FK a `drafts`: si el borrador
-- desaparece sin enviarse, el barrido borra la fila y su blob cifrado.
CREATE TABLE draft_security (
    draft_id      TEXT PRIMARY KEY,
    user_id       TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    expires_in    INTEGER,                 -- caducidad de todas las copias en Órbita (segundos) o NULL
    protected     INTEGER NOT NULL DEFAULT 0,
    salt          TEXT,                    -- base64
    iterations    INTEGER,
    iv            TEXT,                    -- base64 (12 bytes)
    verifier      TEXT,                    -- hex(SHA-256(clave de acceso))
    hint          TEXT,
    link_expires_in INTEGER,               -- vida del enlace protegido (1 h – 28 días)
    blob_key      TEXT,                    -- copia cifrada (cuerpo y adjuntos)
    size          INTEGER,
    link_base     TEXT NOT NULL DEFAULT '',-- URL pública para los enlaces /p/{token}
    updated_at    INTEGER NOT NULL
);

-- Un mensaje protegido enviado: una copia cifrada compartida por todos sus destinatarios externos.
CREATE TABLE protected_messages (
    id               TEXT PRIMARY KEY,
    user_id          TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    sent_message_id  TEXT NOT NULL,         -- fila de `messages` de la copia en Enviados
    rfc_message_id   TEXT,                  -- Message-ID de esa copia (para enhebrar las respuestas)
    from_addr        TEXT NOT NULL,
    from_name        TEXT,
    salt             TEXT NOT NULL,
    iterations       INTEGER NOT NULL,
    iv               TEXT NOT NULL,
    verifier         TEXT NOT NULL,
    hint             TEXT,
    blob_key         TEXT,                  -- NULL tras caducar o revocar
    size             INTEGER NOT NULL DEFAULT 0,
    status           TEXT NOT NULL DEFAULT 'active',   -- active | expired | revoked
    expires_at       INTEGER NOT NULL,
    created_at       INTEGER NOT NULL,
    purged_at        INTEGER
);
CREATE INDEX protected_messages_user_idx ON protected_messages(user_id, sent_message_id);
CREATE INDEX protected_messages_expiry_idx ON protected_messages(status, expires_at);

-- Un enlace por destinatario externo. Solo se guarda el SHA-256 del token.
CREATE TABLE protected_recipients (
    id              TEXT PRIMARY KEY,
    protected_id    TEXT NOT NULL REFERENCES protected_messages(id) ON DELETE CASCADE,
    token_hash      TEXT NOT NULL UNIQUE,
    address         TEXT NOT NULL,
    opened_at       INTEGER,
    open_count      INTEGER NOT NULL DEFAULT 0,
    failures        INTEGER NOT NULL DEFAULT 0,   -- fallos seguidos (bloqueo temporal cada 5)
    total_failures  INTEGER NOT NULL DEFAULT 0,   -- fallos en total (bloqueo definitivo al llegar a 20)
    locked_until    INTEGER,
    created_at      INTEGER NOT NULL
);
CREATE INDEX protected_recipients_msg_idx ON protected_recipients(protected_id);

-- Respuestas seguras del destinatario (cifradas con la misma contraseña). El aviso llega al remitente.
CREATE TABLE protected_replies (
    id              TEXT PRIMARY KEY,
    protected_id    TEXT NOT NULL REFERENCES protected_messages(id) ON DELETE CASCADE,
    recipient_id    TEXT NOT NULL REFERENCES protected_recipients(id) ON DELETE CASCADE,
    iv              TEXT NOT NULL,
    blob_key        TEXT,                  -- NULL tras caducar o revocar
    size            INTEGER NOT NULL,
    notice_blob_key TEXT,                  -- MIME del aviso entregado en el buzón del remitente
    created_at      INTEGER NOT NULL
);
CREATE INDEX protected_replies_msg_idx ON protected_replies(protected_id, created_at);
CREATE INDEX protected_replies_notice_idx ON protected_replies(notice_blob_key);

-- Límite de intentos por IP en la página pública (ventana de una hora).
CREATE TABLE protected_throttle (
    key           TEXT PRIMARY KEY,
    failures      INTEGER NOT NULL,
    window_start  INTEGER NOT NULL
);

-- Caducidad de un mensaje enviado: todas sus copias en Órbita comparten el MIME (`blob_key`).
-- Al vencer, el contenido se borra y queda una lápida («Este mensaje ha caducado»).
CREATE TABLE message_expiry (
    blob_key       TEXT PRIMARY KEY,
    user_id        TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    expires_at     INTEGER NOT NULL,
    expired_at     INTEGER,
    tombstone_key  TEXT
);
CREATE INDEX message_expiry_due_idx ON message_expiry(expired_at, expires_at);
CREATE INDEX message_expiry_tomb_idx ON message_expiry(tombstone_key);

-- Alias aleatorios («Ocultar mi correo»): entregan en el buzón de su dueño y se pueden desactivar.
CREATE TABLE hidden_aliases (
    id            TEXT PRIMARY KEY,
    user_id       TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    address       TEXT NOT NULL UNIQUE COLLATE NOCASE,
    note          TEXT NOT NULL DEFAULT '',
    enabled       INTEGER NOT NULL DEFAULT 1,
    on_disabled   TEXT NOT NULL DEFAULT 'reject',   -- reject (550) | drop (se acepta y se descarta sin avisar)
    received      INTEGER NOT NULL DEFAULT 0,
    blocked       INTEGER NOT NULL DEFAULT 0,
    last_used_at  INTEGER,
    created_at    INTEGER NOT NULL
);
CREATE INDEX hidden_aliases_user_idx ON hidden_aliases(user_id, created_at DESC);

-- Qué alias recibió cada mensaje (para la insignia de la conversación). La dirección se copia: la
-- insignia sigue aunque el alias se borre.
CREATE TABLE hidden_alias_messages (
    message_id  TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
    alias_id    TEXT NOT NULL,
    address     TEXT NOT NULL
);
CREATE INDEX hidden_alias_messages_alias_idx ON hidden_alias_messages(alias_id);
