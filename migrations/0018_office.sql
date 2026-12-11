-- Documentos, hojas de cálculo y presentaciones en tiempo real (ver src/office/ y docs/office-internals.md).
--
-- El contenido de cada documento vive en Drive (documento nativo, JSON con el estado Yjs). Aquí solo
-- está lo que cambia muy a menudo o no es contenido: el diario de cambios aún sin compactar, los
-- comentarios y los nombres de versiones.

-- Diario de cambios Yjs recibidos y aún no compactados en una versión de Drive. `epoch` es la época del
-- documento (cambia al restaurar una versión: los cambios de otra época no se vuelven a aplicar).
CREATE TABLE office_updates (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    item_id     TEXT NOT NULL REFERENCES drive_items(id) ON DELETE CASCADE,
    epoch       TEXT NOT NULL,
    user_id     TEXT NOT NULL,
    data        BLOB NOT NULL,
    created_at  INTEGER NOT NULL
);
CREATE INDEX office_updates_item_idx ON office_updates(item_id, id);

-- Comentarios anclados. Un hilo es un comentario raíz (parent_id NULL) con sus respuestas. `anchor` es
-- opaco para el servidor (lo define cada editor, p. ej. posiciones relativas Yjs) y `quote` el texto citado.
CREATE TABLE office_comments (
    id           TEXT PRIMARY KEY,
    item_id      TEXT NOT NULL REFERENCES drive_items(id) ON DELETE CASCADE,
    parent_id    TEXT REFERENCES office_comments(id) ON DELETE CASCADE,
    author_id    TEXT NOT NULL,
    body         TEXT NOT NULL,
    anchor       TEXT NOT NULL DEFAULT '',
    quote        TEXT NOT NULL DEFAULT '',
    resolved_at  INTEGER,
    resolved_by  TEXT,
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL
);
CREATE INDEX office_comments_item_idx ON office_comments(item_id, created_at);

-- Nombres puestos a versiones de Drive («Borrador enviado al cliente»).
CREATE TABLE office_version_names (
    item_id     TEXT NOT NULL REFERENCES drive_items(id) ON DELETE CASCADE,
    version     INTEGER NOT NULL,
    name        TEXT NOT NULL,
    user_id     TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    PRIMARY KEY (item_id, version)
);
