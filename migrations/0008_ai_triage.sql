-- IA para organizar y avisar: clasificación del correo entrante, reglas en lenguaje natural,
-- resumen diario, seguimientos y preferencias propias de estas funciones.

-- Clasificación de cada mensaje que llega a Recibidos (una fila por mensaje, también si se omitió o falló).
CREATE TABLE ai_triage (
    message_id   TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
    user_id      TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    thread_id    TEXT NOT NULL,
    status       TEXT NOT NULL,                 -- done | skipped | error
    reason       TEXT,                          -- por qué se omitió o falló
    priority     TEXT,                          -- alta | normal | baja
    category     TEXT,
    summary      TEXT,
    needs_reply  INTEGER NOT NULL DEFAULT 0,
    deadline     TEXT,                          -- AAAA-MM-DD
    labels       TEXT NOT NULL DEFAULT '[]',    -- ids de etiquetas sugeridas (solo existentes)
    rules        TEXT NOT NULL DEFAULT '[]',    -- ids de reglas con IA que coinciden
    applied      TEXT NOT NULL DEFAULT '[]',    -- acciones aplicadas
    notify       INTEGER NOT NULL DEFAULT 0,    -- merece aviso de escritorio
    created_at   INTEGER NOT NULL
);
CREATE INDEX ai_triage_user_idx ON ai_triage(user_id, created_at);
CREATE INDEX ai_triage_thread_idx ON ai_triage(thread_id, created_at);

-- Reglas con IA: una condición en lenguaje natural y acciones seguras (JSON validado por el servidor).
CREATE TABLE ai_rules (
    id          TEXT PRIMARY KEY,
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    condition   TEXT NOT NULL,
    actions     TEXT NOT NULL,
    enabled     INTEGER NOT NULL DEFAULT 1,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
);
CREATE INDEX ai_rules_user_idx ON ai_rules(user_id, created_at);

-- Resumen diario: como mucho uno por usuario y día (hora local del servidor).
CREATE TABLE ai_digests (
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    day         TEXT NOT NULL,                  -- AAAA-MM-DD
    status      TEXT NOT NULL,                  -- pending | sent | skipped | error
    reason      TEXT,
    content     TEXT,                           -- texto del resumen
    message_id  TEXT,
    created_at  INTEGER NOT NULL,
    PRIMARY KEY (user_id, day)
);

-- Seguimientos: correo enviado que el modelo cree que espera respuesta.
CREATE TABLE ai_followups (
    message_id     TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
    user_id        TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    thread_id      TEXT NOT NULL,
    expects_reply  INTEGER NOT NULL DEFAULT 0,
    reason         TEXT,
    dismissed      INTEGER NOT NULL DEFAULT 0,
    checked_at     INTEGER NOT NULL
);
CREATE INDEX ai_followups_user_idx ON ai_followups(user_id, expects_reply, dismissed);

-- Preferencias de organización que no están en `ai_user_settings` (JSON).
CREATE TABLE ai_organize_prefs (
    user_id     TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    prefs       TEXT NOT NULL,
    updated_at  INTEGER NOT NULL
);
