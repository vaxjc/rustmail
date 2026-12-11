-- Gestión del buzón: preferencias, etiquetas anidadas, filtros, bloqueos, reenvío, respuesta automática,
-- posponer, silenciar e «Importante».

-- Preferencias generales del correo (JSON validado por el servidor; lo que falte toma el valor por defecto).
CREATE TABLE mail_prefs (
    user_id     TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    prefs       TEXT NOT NULL,
    updated_at  INTEGER NOT NULL
);

-- Etiquetas: visibilidad en la barra lateral (show | hide | unread). Las anidadas usan «Padre/Hijo» en el nombre.
ALTER TABLE labels ADD COLUMN visibility TEXT NOT NULL DEFAULT 'show';

-- Estado por conversación. Una conversación pospuesta tiene sus mensajes de Recibidos en la carpeta `snoozed`
-- hasta `snoozed_until`; al volver, `resurfaced_at` la sube al principio de la lista.
ALTER TABLE threads ADD COLUMN snoozed_until INTEGER;
ALTER TABLE threads ADD COLUMN resurfaced_at INTEGER;
ALTER TABLE threads ADD COLUMN muted INTEGER NOT NULL DEFAULT 0;
ALTER TABLE threads ADD COLUMN important INTEGER NOT NULL DEFAULT 0;
CREATE INDEX threads_snoozed_idx ON threads(snoozed_until) WHERE snoozed_until IS NOT NULL;

-- Filtros: criterios y acciones en JSON. Se aplican, en orden de creación, a cada mensaje que entra.
CREATE TABLE mail_filters (
    id          TEXT PRIMARY KEY,
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    criteria    TEXT NOT NULL,
    actions     TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
);
CREATE INDEX mail_filters_user_idx ON mail_filters(user_id, created_at);

-- Remitentes bloqueados: su correo va a Spam. `address` es una dirección o «@dominio».
CREATE TABLE blocked_senders (
    id          TEXT PRIMARY KEY,
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    address     TEXT NOT NULL COLLATE NOCASE,
    created_at  INTEGER NOT NULL,
    UNIQUE (user_id, address)
);

-- Direcciones de reenvío. Solo se reenvía a una dirección confirmada con el código que se le envía.
CREATE TABLE forwarding_addresses (
    id               TEXT PRIMARY KEY,
    user_id          TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    address          TEXT NOT NULL COLLATE NOCASE,
    status           TEXT NOT NULL DEFAULT 'pending',   -- pending | verified
    code_hash        TEXT,
    code_expires_at  INTEGER,
    attempts         INTEGER NOT NULL DEFAULT 0,
    last_sent_at     INTEGER,
    created_at       INTEGER NOT NULL,
    verified_at      INTEGER,
    UNIQUE (user_id, address)
);

-- Reenvío automático de todo el correo entrante (a una dirección confirmada).
CREATE TABLE mail_forwarding (
    user_id      TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    enabled      INTEGER NOT NULL DEFAULT 0,
    address      TEXT,
    disposition  TEXT NOT NULL DEFAULT 'keep',          -- keep | read | archive | trash
    updated_at   INTEGER NOT NULL
);

-- Respuesta automática (vacaciones).
CREATE TABLE mail_vacation (
    user_id        TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    enabled        INTEGER NOT NULL DEFAULT 0,
    starts_at      INTEGER,
    ends_at        INTEGER,                              -- exclusivo: primer instante en que deja de responder (0:00 del día siguiente al último)
    subject        TEXT NOT NULL DEFAULT '',
    html           TEXT NOT NULL DEFAULT '',
    text           TEXT NOT NULL DEFAULT '',
    contacts_only  INTEGER NOT NULL DEFAULT 0,
    internal_only  INTEGER NOT NULL DEFAULT 0,
    updated_at     INTEGER NOT NULL
);

-- A quién se ha respondido ya: como mucho una respuesta por remitente cada 4 días.
CREATE TABLE vacation_replies (
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    sender      TEXT NOT NULL COLLATE NOCASE,
    replied_at  INTEGER NOT NULL,
    PRIMARY KEY (user_id, sender)
);
