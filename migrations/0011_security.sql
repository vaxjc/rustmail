-- Seguridad del inicio de sesión: verificación en dos pasos (app de autenticación, códigos de
-- recuperación y llaves de acceso), inicios de sesión pendientes del segundo paso, dispositivos de
-- confianza, límites de intentos, detalle de las sesiones y registro de eventos de seguridad.

-- Una fila por usuario que haya tocado algo de seguridad.
CREATE TABLE user_security (
    user_id                TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    -- Identificador estable (UUID) que ven los autenticadores WebAuthn («user handle»). No es el id interno.
    webauthn_id            TEXT NOT NULL UNIQUE,
    -- Secreto TOTP en base32 (NULL = sin app de autenticación). Se guarda sin cifrar: el proyecto no
    -- tiene todavía una clave maestra para cifrar secretos en reposo (ver docs/seguridad.md).
    totp_secret            TEXT,
    totp_enabled_at        INTEGER,
    -- Último paso de 30 s aceptado: un código no se puede reutilizar dentro de su ventana.
    totp_last_step         INTEGER,
    -- Secreto en alta (aún sin confirmar con un código).
    totp_pending           TEXT,
    totp_pending_at        INTEGER,
    recovery_generated_at  INTEGER
);

-- Códigos de recuperación de un solo uso. Solo se guarda su SHA-256 (con el id del usuario como sal).
CREATE TABLE recovery_codes (
    user_id    TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    code_hash  TEXT NOT NULL,
    used_at    INTEGER,
    PRIMARY KEY (user_id, code_hash)
);

-- Llaves de acceso (WebAuthn). `passkey` es el JSON de webauthn-rs: clave pública y contador.
CREATE TABLE passkeys (
    id             TEXT PRIMARY KEY,
    user_id        TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name           TEXT NOT NULL,
    credential_id  TEXT NOT NULL UNIQUE,
    passkey        TEXT NOT NULL,
    created_at     INTEGER NOT NULL,
    last_used_at   INTEGER
);
CREATE INDEX passkeys_user_idx ON passkeys(user_id);

-- Estado de una ceremonia WebAuthn en curso (alta de llave o inicio de sesión con llave).
-- Vive en el servidor; el cliente solo tiene un token aleatorio cuyo SHA-256 es `id`.
CREATE TABLE webauthn_ceremonies (
    id          TEXT PRIMARY KEY,
    kind        TEXT NOT NULL,
    user_id     TEXT REFERENCES users(id) ON DELETE CASCADE,
    state       TEXT NOT NULL,
    expires_at  INTEGER NOT NULL
);

-- Contraseña correcta, falta el segundo paso. No es una sesión: solo sirve para terminar el inicio de sesión.
CREATE TABLE pending_logins (
    token_hash      TEXT PRIMARY KEY,
    user_id         TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    attempts        INTEGER NOT NULL DEFAULT 0,
    webauthn_state  TEXT,
    created_at      INTEGER NOT NULL,
    expires_at      INTEGER NOT NULL
);

-- «No volver a preguntar en este dispositivo»: cookie aleatoria; aquí solo su SHA-256.
CREATE TABLE trusted_devices (
    token_hash  TEXT PRIMARY KEY,
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    user_agent  TEXT,
    created_at  INTEGER NOT NULL,
    expires_at  INTEGER NOT NULL
);
CREATE INDEX trusted_devices_user_idx ON trusted_devices(user_id);

-- Navegadores desde los que ya se ha entrado (para avisar de un inicio de sesión en uno nuevo).
CREATE TABLE known_devices (
    user_id      TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    device_hash  TEXT NOT NULL,
    first_seen   INTEGER NOT NULL,
    last_seen    INTEGER NOT NULL,
    PRIMARY KEY (user_id, device_hash)
);

-- Intentos fallidos por cuenta (`acct:<correo>`) y por IP (`ip:<dirección>`) en la ventana actual.
CREATE TABLE auth_throttle (
    key           TEXT PRIMARY KEY,
    failures      INTEGER NOT NULL,
    window_start  INTEGER NOT NULL
);

-- Sesiones: de dónde y cómo se abrieron y cuándo se usaron por última vez.
ALTER TABLE sessions ADD COLUMN ip TEXT;
ALTER TABLE sessions ADD COLUMN user_agent TEXT;
ALTER TABLE sessions ADD COLUMN last_seen_at INTEGER;
ALTER TABLE sessions ADD COLUMN method TEXT;

-- Registro de eventos de seguridad (inicios de sesión, cambios de la verificación en dos pasos…).
CREATE TABLE security_events (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    actor_id    TEXT,
    kind        TEXT NOT NULL,
    ip          TEXT,
    user_agent  TEXT,
    created_at  INTEGER NOT NULL
);
CREATE INDEX security_events_user_idx ON security_events(user_id, created_at);
