-- Órbita Drive: archivos y carpetas, versiones, uso compartido y subidas reanudables.
-- Ajustes (almacenamiento, cuota por defecto, versiones) en `settings` con la clave `drive`.

-- Contenido guardado. `backend` dice dónde (local | s3) y `key` cómo encontrarlo allí:
-- el contenido nunca se direcciona por nombre ni ruta del usuario.
CREATE TABLE drive_blobs (
    id          TEXT PRIMARY KEY,
    backend     TEXT NOT NULL,
    key         TEXT NOT NULL,
    size        INTEGER NOT NULL,
    sha256      TEXT NOT NULL,
    created_at  INTEGER NOT NULL
);
CREATE INDEX drive_blobs_hash_idx ON drive_blobs(sha256, size, backend);

-- Archivo, carpeta o documento nativo (doc | sheet | slides). Todo el árbol de una carpeta es de su
-- propietario: lo que un editor crea dentro de una carpeta ajena es del dueño de esa carpeta (y cuenta en su cuota).
CREATE TABLE drive_items (
    id             TEXT PRIMARY KEY,
    owner_user_id  TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    parent_id      TEXT REFERENCES drive_items(id) ON DELETE CASCADE,   -- NULL = raíz de «Mi unidad»
    kind           TEXT NOT NULL,                                       -- folder | file | doc | sheet | slides
    name           TEXT NOT NULL,
    mime           TEXT NOT NULL DEFAULT '',
    size           INTEGER NOT NULL DEFAULT 0,
    blob_id        TEXT REFERENCES drive_blobs(id),                     -- versión actual (NULL en carpetas)
    version        INTEGER NOT NULL DEFAULT 0,
    description    TEXT NOT NULL DEFAULT '',
    created_by     TEXT NOT NULL,
    modified_by    TEXT NOT NULL,
    created_at     INTEGER NOT NULL,
    updated_at     INTEGER NOT NULL,
    -- Papelera: al tirar una carpeta se marca ella (trash_root = 1) y sus descendientes con la misma hora.
    trashed_at     INTEGER,
    trash_root     INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX drive_items_parent_idx ON drive_items(parent_id, name);
CREATE INDEX drive_items_owner_idx ON drive_items(owner_user_id, parent_id);
CREATE INDEX drive_items_trash_idx ON drive_items(owner_user_id, trash_root, trashed_at);

-- Versiones de un archivo (la actual incluida). Se conservan las últimas N (ajuste `max_versions`).
CREATE TABLE drive_versions (
    id          TEXT PRIMARY KEY,
    item_id     TEXT NOT NULL REFERENCES drive_items(id) ON DELETE CASCADE,
    version     INTEGER NOT NULL,
    blob_id     TEXT NOT NULL REFERENCES drive_blobs(id),
    size        INTEGER NOT NULL,
    mime        TEXT NOT NULL,
    created_by  TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    UNIQUE (item_id, version)
);

-- Destacados: por usuario (cada persona destaca lo suyo, también lo compartido con ella).
CREATE TABLE drive_stars (
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    item_id     TEXT NOT NULL REFERENCES drive_items(id) ON DELETE CASCADE,
    created_at  INTEGER NOT NULL,
    PRIMARY KEY (user_id, item_id)
);

-- Compartido con personas (user = users.id) o grupos (group = aliases.id: alias y listas de la organización).
-- Se hereda: compartir una carpeta da acceso a todo lo que contiene.
CREATE TABLE drive_shares (
    id            TEXT PRIMARY KEY,
    item_id       TEXT NOT NULL REFERENCES drive_items(id) ON DELETE CASCADE,
    grantee_kind  TEXT NOT NULL,      -- user | group
    grantee_id    TEXT NOT NULL,
    role          TEXT NOT NULL,      -- viewer | commenter | editor
    created_by    TEXT NOT NULL,
    created_at    INTEGER NOT NULL,
    UNIQUE (item_id, grantee_kind, grantee_id)
);
CREATE INDEX drive_shares_grantee_idx ON drive_shares(grantee_kind, grantee_id);

-- Enlace para compartir (uno por elemento). audience: off | org (cualquiera con sesión en la organización)
-- | anyone (cualquiera con el enlace, sin sesión).
CREATE TABLE drive_links (
    item_id         TEXT PRIMARY KEY REFERENCES drive_items(id) ON DELETE CASCADE,
    token           TEXT NOT NULL UNIQUE,
    audience        TEXT NOT NULL DEFAULT 'off',
    role            TEXT NOT NULL DEFAULT 'viewer',
    password_hash   TEXT,
    expires_at      INTEGER,
    allow_download  INTEGER NOT NULL DEFAULT 1,
    created_by      TEXT NOT NULL,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL
);

-- Actividad (panel de detalles y «Recientes»).
CREATE TABLE drive_activity (
    id        INTEGER PRIMARY KEY AUTOINCREMENT,
    item_id   TEXT NOT NULL REFERENCES drive_items(id) ON DELETE CASCADE,
    user_id   TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    action    TEXT NOT NULL,
    detail    TEXT NOT NULL DEFAULT '',
    at        INTEGER NOT NULL
);
CREATE INDEX drive_activity_item_idx ON drive_activity(item_id, at DESC);
CREATE INDEX drive_activity_user_idx ON drive_activity(user_id, at DESC);

-- Cuota por usuario (sin fila = la cuota por defecto de los ajustes).
CREATE TABLE drive_quotas (
    user_id      TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    quota_bytes  INTEGER            -- NULL = sin límite
);

-- Subidas reanudables: los trozos se guardan en el disco local hasta completar el archivo.
CREATE TABLE drive_uploads (
    id          TEXT PRIMARY KEY,
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    parent_id   TEXT,
    name        TEXT NOT NULL,
    mime        TEXT NOT NULL,
    size        INTEGER NOT NULL,
    received    INTEGER NOT NULL DEFAULT 0,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
);
CREATE TABLE drive_upload_parts (
    upload_id  TEXT NOT NULL REFERENCES drive_uploads(id) ON DELETE CASCADE,
    seq        INTEGER NOT NULL,
    size       INTEGER NOT NULL,
    blob_key   TEXT NOT NULL,
    PRIMARY KEY (upload_id, seq)
);
