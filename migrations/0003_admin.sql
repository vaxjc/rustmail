-- Administración: roles, alias/listas, catch-all y ajustes editables desde la web.
ALTER TABLE users ADD COLUMN is_admin INTEGER NOT NULL DEFAULT 0;
ALTER TABLE users ADD COLUMN disabled INTEGER NOT NULL DEFAULT 0;
ALTER TABLE users ADD COLUMN last_login_at INTEGER;
ALTER TABLE domains ADD COLUMN catch_all_user_id TEXT REFERENCES users(id) ON DELETE SET NULL;

-- Instalaciones anteriores: el primer usuario pasa a ser administrador.
UPDATE users SET is_admin = 1 WHERE id = (SELECT id FROM users ORDER BY created_at LIMIT 1);

-- Un alias recibe correo y lo entrega a uno o varios usuarios (p. ej. ventas@ → todo el equipo).
CREATE TABLE aliases (
    id          TEXT PRIMARY KEY,
    domain_id   TEXT NOT NULL REFERENCES domains(id) ON DELETE CASCADE,
    address     TEXT NOT NULL UNIQUE COLLATE NOCASE,
    created_at  INTEGER NOT NULL
);
CREATE TABLE alias_targets (
    alias_id  TEXT NOT NULL REFERENCES aliases(id) ON DELETE CASCADE,
    user_id   TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    PRIMARY KEY (alias_id, user_id)
);

-- Ajustes clave/valor (JSON). Tienen prioridad sobre las variables de entorno.
CREATE TABLE settings (
    key    TEXT PRIMARY KEY,
    value  TEXT NOT NULL
);
