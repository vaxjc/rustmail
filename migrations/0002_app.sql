-- Usuarios de la organización. Cada uno tiene su buzón.
CREATE TABLE users (
    id             TEXT PRIMARY KEY,
    email          TEXT NOT NULL UNIQUE COLLATE NOCASE,
    name           TEXT NOT NULL,
    password_hash  TEXT NOT NULL,
    mailbox_id     TEXT NOT NULL REFERENCES mailboxes(id) ON DELETE CASCADE,
    created_at     INTEGER NOT NULL
);

-- Solo se guarda el hash del token: una copia de la BD no permite suplantar sesiones.
CREATE TABLE sessions (
    token_hash  TEXT PRIMARY KEY,
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at  INTEGER NOT NULL,
    expires_at  INTEGER NOT NULL
);
CREATE INDEX sessions_user_idx ON sessions(user_id);

-- Carpeta de sistema (inbox | archive | sent | spam | trash) y estrella, por mensaje.
ALTER TABLE messages ADD COLUMN folder TEXT NOT NULL DEFAULT 'inbox';
ALTER TABLE messages ADD COLUMN is_starred INTEGER NOT NULL DEFAULT 0;
CREATE INDEX messages_folder_idx ON messages(mailbox_id, folder, received_at DESC);

-- Etiquetas de usuario; como en el correo web habitual, se aplican a la conversación.
CREATE TABLE labels (
    id          TEXT PRIMARY KEY,
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    color       TEXT,
    created_at  INTEGER NOT NULL,
    UNIQUE (user_id, name)
);
CREATE TABLE thread_labels (
    thread_id  TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    label_id   TEXT NOT NULL REFERENCES labels(id) ON DELETE CASCADE,
    PRIMARY KEY (thread_id, label_id)
);

-- Búsqueda de texto completo. Índice de contenido externo: no duplica los cuerpos, los triggers lo mantienen.
CREATE VIRTUAL TABLE messages_fts USING fts5(
    subject, from_addr, from_name, to_addrs, text_body,
    content='messages', content_rowid='rowid', tokenize='unicode61 remove_diacritics 2'
);
CREATE TRIGGER messages_fts_ai AFTER INSERT ON messages BEGIN
    INSERT INTO messages_fts(rowid, subject, from_addr, from_name, to_addrs, text_body)
    VALUES (new.rowid, new.subject, new.from_addr, new.from_name, new.to_addrs, new.text_body);
END;
CREATE TRIGGER messages_fts_ad AFTER DELETE ON messages BEGIN
    INSERT INTO messages_fts(messages_fts, rowid, subject, from_addr, from_name, to_addrs, text_body)
    VALUES ('delete', old.rowid, old.subject, old.from_addr, old.from_name, old.to_addrs, old.text_body);
END;

-- Calendario.
CREATE TABLE events (
    id             TEXT PRIMARY KEY,
    owner_user_id  TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    title          TEXT NOT NULL,
    description    TEXT,
    location       TEXT,
    start_at       INTEGER NOT NULL,
    end_at         INTEGER NOT NULL,
    all_day        INTEGER NOT NULL DEFAULT 0,
    color          TEXT,
    meet_code      TEXT,
    created_at     INTEGER NOT NULL,
    updated_at     INTEGER NOT NULL
);
CREATE INDEX events_owner_range_idx ON events(owner_user_id, start_at);
CREATE TABLE event_attendees (
    event_id  TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    email     TEXT NOT NULL COLLATE NOCASE,
    status    TEXT NOT NULL DEFAULT 'needs_action',
    PRIMARY KEY (event_id, email)
);
CREATE INDEX event_attendees_email_idx ON event_attendees(email);

-- Salas de reunión permanentes (el estado en vivo está en memoria).
CREATE TABLE meet_rooms (
    code           TEXT PRIMARY KEY,
    name           TEXT NOT NULL,
    owner_user_id  TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    lobby_enabled  INTEGER NOT NULL DEFAULT 1,
    created_at     INTEGER NOT NULL
);
