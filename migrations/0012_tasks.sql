-- Tareas: listas por usuario y tareas con subtareas (un nivel), repetición y enlaces a correo o calendario.

CREATE TABLE task_lists (
    id          TEXT PRIMARY KEY,
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    position    INTEGER NOT NULL DEFAULT 0,
    -- La lista «Mis tareas»: se crea sola y no se puede borrar.
    is_default  INTEGER NOT NULL DEFAULT 0,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
);
CREATE INDEX task_lists_user_idx ON task_lists(user_id, position);
-- Una sola lista predeterminada por usuario (evita duplicados si llegan dos peticiones a la vez).
CREATE UNIQUE INDEX task_lists_default_idx ON task_lists(user_id) WHERE is_default = 1;

CREATE TABLE tasks (
    id               TEXT PRIMARY KEY,
    user_id          TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    list_id          TEXT NOT NULL REFERENCES task_lists(id) ON DELETE CASCADE,
    -- Subtarea de (un solo nivel).
    parent_id        TEXT REFERENCES tasks(id) ON DELETE CASCADE,
    title            TEXT NOT NULL,
    notes            TEXT NOT NULL DEFAULT '',
    -- Fecha «flotante» (AAAA-MM-DD) y hora opcional (HH:MM) en la hora local del usuario.
    due_date         TEXT,
    due_time         TEXT,
    starred          INTEGER NOT NULL DEFAULT 0,
    completed        INTEGER NOT NULL DEFAULT 0,
    completed_at     INTEGER,
    -- Orden manual entre hermanas (misma lista y misma tarea madre).
    position         INTEGER NOT NULL DEFAULT 0,
    -- daily | weekly | monthly | yearly; al completarla se crea la siguiente.
    repeat_freq      TEXT,
    repeat_interval  INTEGER NOT NULL DEFAULT 1,
    -- Enlaces opcionales: conversación de correo y evento de calendario.
    thread_id        TEXT,
    event_id         TEXT,
    created_at       INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL
);
CREATE INDEX tasks_list_idx ON tasks(list_id, parent_id, position);
CREATE INDEX tasks_user_due_idx ON tasks(user_id, due_date);
CREATE INDEX tasks_parent_idx ON tasks(parent_id);
CREATE INDEX tasks_thread_idx ON tasks(user_id, thread_id);
