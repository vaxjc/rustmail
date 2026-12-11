-- IA: ajustes por usuario y registro de consumo.
CREATE TABLE ai_user_settings (
    user_id    TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    config     TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE ai_usage (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id       TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    feature       TEXT NOT NULL,
    model         TEXT NOT NULL,
    input_tokens  INTEGER NOT NULL,
    output_tokens INTEGER NOT NULL,
    org_key       INTEGER NOT NULL,
    created_at    INTEGER NOT NULL
);
CREATE INDEX ai_usage_user_time ON ai_usage(user_id, created_at);
