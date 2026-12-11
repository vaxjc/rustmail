-- Envío desde el propio servidor (entrega directa a los MX de destino, sin relay), firma DKIM,
-- límites de envío y credenciales del modo «servidor de envío dedicado» (ver src/direct/).

-- Cola de salida directa: una fila por mensaje y dominio de destino.
CREATE TABLE direct_queue (
    id              TEXT PRIMARY KEY,
    -- Idempotencia: reintentar el trabajo de la cola general no duplica la entrega.
    idem_key        TEXT NOT NULL,
    blob_key        TEXT NOT NULL,
    -- Remitente del sobre; '' es el remitente nulo (<>) de los avisos de no entrega.
    env_from        TEXT NOT NULL,
    sender_domain   TEXT NOT NULL,
    rcpt_domain     TEXT NOT NULL,
    -- JSON: [{"address","status":"pending|sent|failed","code","message"}]
    recipients      TEXT NOT NULL,
    -- queued | deferred | sending | sent | bounced | expired
    status          TEXT NOT NULL DEFAULT 'queued',
    attempts        INTEGER NOT NULL DEFAULT 0,
    next_attempt_at INTEGER NOT NULL,
    locked_until    INTEGER,
    last_error      TEXT,
    last_mx         TEXT,
    delay_notified  INTEGER NOT NULL DEFAULT 0,
    is_dsn          INTEGER NOT NULL DEFAULT 0,
    -- local (usuarios de este servidor) o relay:<usuario> (otra instalación de Órbita).
    source          TEXT NOT NULL DEFAULT 'local',
    size            INTEGER NOT NULL DEFAULT 0,
    rcpt_count      INTEGER NOT NULL DEFAULT 0,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL,
    expires_at      INTEGER NOT NULL
);
CREATE UNIQUE INDEX direct_queue_idem_idx ON direct_queue(idem_key, rcpt_domain);
CREATE INDEX direct_queue_ready_idx ON direct_queue(status, next_attempt_at);
CREATE INDEX direct_queue_created_idx ON direct_queue(created_at);

-- Lo que ya salió, para los límites por hora y por día y el plan de calentamiento de la IP.
CREATE TABLE direct_send_log (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    at            INTEGER NOT NULL,
    sender        TEXT NOT NULL,
    sender_domain TEXT NOT NULL,
    rcpt_domain   TEXT NOT NULL,
    rcpts         INTEGER NOT NULL
);
CREATE INDEX direct_send_log_at_idx ON direct_send_log(at);
CREATE INDEX direct_send_log_sender_idx ON direct_send_log(sender, at);
CREATE INDEX direct_send_log_domain_idx ON direct_send_log(sender_domain, at);

-- Claves DKIM por dominio. La privada (DER en base64) nunca sale por la API.
CREATE TABLE dkim_keys (
    id          TEXT PRIMARY KEY,
    domain      TEXT NOT NULL,
    selector    TEXT NOT NULL,
    algorithm   TEXT NOT NULL,           -- rsa | ed25519
    private_key TEXT NOT NULL,
    public_key  TEXT NOT NULL,
    active      INTEGER NOT NULL DEFAULT 1,
    created_at  INTEGER NOT NULL
);
CREATE UNIQUE INDEX dkim_keys_sel_idx ON dkim_keys(domain, selector, algorithm);

-- Políticas MTA-STS de los dominios de destino (RFC 8461), en caché hasta su max_age.
CREATE TABLE mta_sts_cache (
    domain     TEXT PRIMARY KEY,
    policy_id  TEXT NOT NULL,
    mode       TEXT NOT NULL,             -- enforce | testing | none
    mx         TEXT NOT NULL,             -- JSON con los patrones
    max_age    INTEGER NOT NULL,
    fetched_at INTEGER NOT NULL
);

-- Credenciales SMTP (587/465) con las que otras instalaciones de Órbita envían a través de esta.
CREATE TABLE relay_credentials (
    id              TEXT PRIMARY KEY,
    username        TEXT NOT NULL UNIQUE,
    password_hash   TEXT NOT NULL,
    -- JSON: dominios de remitente permitidos ([] = cualquiera).
    allowed_domains TEXT NOT NULL DEFAULT '[]',
    note            TEXT,
    disabled        INTEGER NOT NULL DEFAULT 0,
    created_at      INTEGER NOT NULL,
    last_used_at    INTEGER
);
