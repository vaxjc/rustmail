-- Bóveda (correo que el servidor no puede leer) y OpenPGP (ver src/vault/ y docs/seguridad.md).
--
-- La clave privada NUNCA llega en claro al servidor: el navegador la cifra con una clave aleatoria K
-- (AES-256-GCM) y guarda K envuelta dos veces: con la contraseña (Argon2id) y con la frase de
-- recuperación de 24 palabras. Para el servidor son tres textos opacos.

-- Clave OpenPGP de cada usuario. Puede existir sin Bóveda (solo para PGP con otras personas).
CREATE TABLE user_pgp_keys (
    user_id          TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    fingerprint      TEXT NOT NULL,           -- hexadecimal en mayúsculas (40 = v4, 64 = v6)
    public_key       TEXT NOT NULL,           -- armadura ASCII
    public_key_bin   BLOB NOT NULL,           -- binario sin armadura (WKD)
    key_created_at   INTEGER NOT NULL,
    expires_at       INTEGER,                 -- NULL = no caduca
    secret_blob      TEXT NOT NULL,           -- JSON: privada cifrada con K (opaco)
    password_wrap    TEXT NOT NULL,           -- JSON: K cifrada con la contraseña (opaco)
    recovery_wrap    TEXT,                    -- JSON: K cifrada con la frase de recuperación (opaco)
    -- Un administrador restableció la contraseña: `password_wrap` ya no abre con la actual.
    password_stale   INTEGER NOT NULL DEFAULT 0,
    publish_wkd      INTEGER NOT NULL DEFAULT 1,
    attach_key       INTEGER NOT NULL DEFAULT 0, -- cabecera Autocrypt en el correo saliente
    vault_enabled    INTEGER NOT NULL DEFAULT 0,
    vault_since      INTEGER,
    created_at       INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL
);
CREATE INDEX user_pgp_keys_fpr_idx ON user_pgp_keys(fingerprint);

-- Mensajes cifrados (Bóveda o copia de Enviados cifrada en el navegador).
-- vault = 1: `blob_key` apunta a un mensaje OpenPGP con el MIME completo; `vault_meta` es otro mensaje
-- OpenPGP (base64) con asunto, fragmento y adjuntos para la lista. Asunto, fragmento y cuerpos quedan NULL.
ALTER TABLE messages ADD COLUMN vault INTEGER NOT NULL DEFAULT 0;
ALTER TABLE messages ADD COLUMN vault_meta TEXT;
-- Clave del MIME en claro con que llegó (solo un identificador: ese blob se borra). Idempotencia de la cola.
ALTER TABLE messages ADD COLUMN src_blob TEXT;
CREATE INDEX messages_vault_idx ON messages(mailbox_id, vault);
CREATE INDEX messages_src_blob_idx ON messages(mailbox_id, src_blob);

-- MIME en claro que hay que borrar en cuanto nada lo use (cola de entrada o salida, otras copias).
CREATE TABLE vault_plain_blobs (
    blob_key    TEXT PRIMARY KEY,
    created_at  INTEGER NOT NULL
);

-- Claves públicas de otras personas (contactos), por usuario.
CREATE TABLE pgp_contact_keys (
    user_id      TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    email        TEXT NOT NULL COLLATE NOCASE,
    fingerprint  TEXT NOT NULL,
    public_key   TEXT NOT NULL,               -- armadura ASCII
    source       TEXT NOT NULL,               -- manual | wkd | autocrypt | org
    verified     INTEGER NOT NULL DEFAULT 0,  -- huella comprobada por el usuario
    expires_at   INTEGER,
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL,
    PRIMARY KEY (user_id, email)
);
