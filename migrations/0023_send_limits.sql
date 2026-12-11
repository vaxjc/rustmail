-- Límites de envío (ver src/send_limits.rs): registro de envíos por usuario para el ritmo mínimo entre
-- envíos y el cupo diario (destinatarios en 24 h). Las filas de más de 48 h se borran al enviar.
CREATE TABLE send_log (
    id          INTEGER PRIMARY KEY,
    user_id     TEXT NOT NULL,
    sent_at     INTEGER NOT NULL,
    recipients  INTEGER NOT NULL
);
CREATE INDEX send_log_user_idx ON send_log(user_id, sent_at);
