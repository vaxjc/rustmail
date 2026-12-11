-- IA para escribir: resultados guardados (resúmenes, respuestas rápidas, traducciones, acciones)
-- para no gastar tokens cada vez que se abre la misma conversación o el mismo mensaje.
-- `version` es el último mensaje del hilo cuando se generó: si cambia, el resultado está desfasado.
CREATE TABLE ai_write_cache (
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    kind        TEXT NOT NULL,          -- summary | quick | actions | translate:<idioma>
    ref_id      TEXT NOT NULL,          -- id del hilo o del mensaje
    version     TEXT NOT NULL,
    result      TEXT NOT NULL,          -- JSON
    model       TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    PRIMARY KEY (user_id, kind, ref_id)
);
