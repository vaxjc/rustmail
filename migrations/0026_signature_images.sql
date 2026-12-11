-- Imágenes de las firmas (ver src/signature_images.rs). Como las fotos de perfil, la imagen vive en el
-- almacén de blobs (cifrada en reposo si el cifrado está activado); aquí solo la clave y sus datos.
-- La firma las enlaza con `/api/mail/signature-images/{id}` y, al enviar, se incrustan en el mensaje
-- como partes `multipart/related` con `Content-ID` (nunca como URL remota).
CREATE TABLE signature_images (
    id            TEXT PRIMARY KEY,
    user_id       TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    blob_key      TEXT NOT NULL,
    content_type  TEXT NOT NULL,
    size          INTEGER NOT NULL,
    width         INTEGER NOT NULL,
    height        INTEGER NOT NULL,
    created_at    INTEGER NOT NULL
);

CREATE INDEX signature_images_user_idx ON signature_images(user_id, created_at);
