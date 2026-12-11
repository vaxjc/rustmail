-- Fotos de perfil (ver src/avatars.rs). La imagen vive en el almacén de blobs (cifrado en reposo como
-- el resto de archivos), nunca en la BD: aquí solo la clave del blob y lo necesario para servirla.
-- `version` = primeros caracteres del hash del contenido: va en `avatar_url` (`?v=`) para invalidar
-- cachés y sirve de ETag.
CREATE TABLE user_avatars (
    user_id       TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    blob_key      TEXT NOT NULL,
    content_type  TEXT NOT NULL,
    version       TEXT NOT NULL,
    size          INTEGER NOT NULL,
    width         INTEGER NOT NULL,
    height        INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL
);
