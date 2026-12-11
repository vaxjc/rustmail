-- Cifrado en reposo (ver src/crypto/ y docs/seguridad.md).
--
-- Jerarquía: clave maestra (KEK, fuera de la BD: variable ORBITA_MASTER_KEY o archivo de clave)
--   → claves de datos (DEK) guardadas aquí envueltas por la KEK
--   → una clave por blob (envuelta por la DEK, en la cabecera del propio blob) y los secretos `enc:v1:`.
-- Ninguna clave se guarda en claro: `wrapped` = nonce (24) || XChaCha20-Poly1305(clave) con AAD ligada
-- al propósito, al ámbito y al id.

CREATE TABLE enc_keys (
    id           TEXT PRIMARY KEY,                 -- 32 hex (16 bytes aleatorios); va en `enc:v1:<id>:` y en la cabecera de cada blob
    purpose      TEXT NOT NULL,                    -- data (secretos y blobs) | hash (HMAC de deduplicación de Drive)
    scope        TEXT NOT NULL DEFAULT 'instance', -- organización o instancia
    wrapped      BLOB NOT NULL,
    kek_id       TEXT NOT NULL,                    -- huella de la clave maestra que la envuelve (no es secreta)
    status       TEXT NOT NULL,                    -- active | retired
    created_at   INTEGER NOT NULL,
    retired_at   INTEGER
);
CREATE INDEX enc_keys_active_idx ON enc_keys(purpose, scope, status);

-- Estado del cifrado: huella de la clave maestra, fechas de rotación, progreso de la migración de
-- blobs (JSON) y ajustes de las copias programadas. Nada secreto.
CREATE TABLE enc_meta (
    key    TEXT PRIMARY KEY,
    value  TEXT NOT NULL
);

-- Copias de seguridad programadas subidas al almacenamiento S3/R2 (para aplicar la retención).
CREATE TABLE enc_backups (
    id          TEXT PRIMARY KEY,
    location    TEXT NOT NULL,                     -- s3
    key         TEXT NOT NULL,
    size        INTEGER NOT NULL,
    created_at  INTEGER NOT NULL
);
CREATE INDEX enc_backups_created_idx ON enc_backups(created_at);
