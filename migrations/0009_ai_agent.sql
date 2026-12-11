-- Asistente Órbita: conversaciones, mensajes (partes en formato neutro) y acciones pendientes de confirmar.
CREATE TABLE ai_conversations (
    id               TEXT PRIMARY KEY,
    user_id          TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    title            TEXT NOT NULL,
    -- Resumen acumulado de los turnos antiguos (compactación del contexto).
    summary          TEXT NOT NULL DEFAULT '',
    -- Último mensaje (ai_messages.id) incluido en el resumen.
    summarized_upto  INTEGER NOT NULL DEFAULT 0,
    -- Contexto actual (JSON: {"kind": "thread"|"event", "id": "..."}), si se abrió desde un hilo o un evento.
    context          TEXT,
    timezone         TEXT,
    utc_offset       INTEGER,
    created_at       INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL
);
CREATE INDEX ai_conversations_user ON ai_conversations(user_id, updated_at);

CREATE TABLE ai_messages (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    conversation_id  TEXT NOT NULL REFERENCES ai_conversations(id) ON DELETE CASCADE,
    role             TEXT NOT NULL,
    -- Vec<Part> en JSON (texto, tool_use, tool_result).
    parts            TEXT NOT NULL,
    created_at       INTEGER NOT NULL
);
CREATE INDEX ai_messages_conv ON ai_messages(conversation_id, id);

CREATE TABLE ai_pending_actions (
    id               TEXT PRIMARY KEY,
    conversation_id  TEXT NOT NULL REFERENCES ai_conversations(id) ON DELETE CASCADE,
    user_id          TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    tool_use_id      TEXT NOT NULL,
    tool             TEXT NOT NULL,
    input            TEXT NOT NULL,
    -- Lo que verá el usuario en la tarjeta (JSON).
    preview          TEXT NOT NULL,
    -- pending | running | done | failed | cancelled | edited
    status           TEXT NOT NULL,
    result           TEXT,
    created_at       INTEGER NOT NULL,
    decided_at       INTEGER
);
CREATE INDEX ai_pending_conv ON ai_pending_actions(conversation_id, status);
