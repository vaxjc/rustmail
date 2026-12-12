-- Accounts and security: single sign-on (OpenID Connect), password recovery by email, audit log
-- of administrative changes and a sliding-window sign-in attempt limit.

-- ---------- Single sign-on (OpenID Connect) ----------

-- Provider identities linked to an account (`iss` + `sub` of the ID token). The email is the one the
-- provider sent the last time, for the admin's information only: the link is by `sub`.
CREATE TABLE user_identities (
    issuer         TEXT NOT NULL,
    subject        TEXT NOT NULL,
    user_id        TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    email          TEXT,
    created_at     BIGINT NOT NULL,
    last_login_at  BIGINT,
    PRIMARY KEY (issuer, subject)
);
CREATE INDEX user_identities_user ON user_identities (user_id);

-- Sign-ins in progress at the provider: the browser holds the `state` (cookie and URL), the server
-- only its SHA-256, with the nonce and the PKCE verifier. They last 10 minutes and are single-use.
CREATE TABLE oidc_requests (
    state_hash  TEXT PRIMARY KEY,
    nonce       TEXT NOT NULL,
    verifier    TEXT NOT NULL,
    next_path   TEXT NOT NULL,
    created_at  BIGINT NOT NULL,
    expires_at  BIGINT NOT NULL
);
CREATE INDEX oidc_requests_expires ON oidc_requests (expires_at);

-- ---------- Password recovery by email ----------

-- Optional address outside RustMail where the reset link is sent.
ALTER TABLE users ADD COLUMN recovery_email TEXT;

-- Reset links: only the SHA-256 of the token, single-use and short-lived.
CREATE TABLE password_resets (
    token_hash  TEXT PRIMARY KEY,
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at  BIGINT NOT NULL,
    expires_at  BIGINT NOT NULL,
    used_at     BIGINT
);
CREATE INDEX password_resets_user ON password_resets (user_id);

-- ---------- Audit log of administrative changes ----------

-- No foreign key on the actor: the entry stays when the account is deleted.
CREATE TABLE audit_log (
    id           BIGSERIAL PRIMARY KEY,
    created_at   BIGINT NOT NULL,
    actor_id     TEXT,
    actor_email  TEXT NOT NULL,
    -- web, api_key, assistant or cli.
    via          TEXT NOT NULL,
    -- `METHOD /route/{param}` or `cli:<command>`.
    action       TEXT NOT NULL,
    target       TEXT,
    -- JSON object with the fields sent (never secrets).
    details      TEXT,
    ip           TEXT,
    status       INTEGER
);
CREATE INDEX audit_log_created ON audit_log (created_at DESC, id DESC);
CREATE INDEX audit_log_actor ON audit_log (actor_email);

-- ---------- Sign-in attempt limits (sliding window) ----------

-- One row per failed attempt (or per recovery request), keyed by `ip:<address>`, `acct:<email>`…
-- Replaces the fixed-window counters of `auth_throttle`.
CREATE TABLE auth_failures (
    id   BIGSERIAL PRIMARY KEY,
    key  TEXT NOT NULL,
    at   BIGINT NOT NULL
);
CREATE INDEX auth_failures_key_at ON auth_failures (key, at);
CREATE INDEX auth_failures_at ON auth_failures (at);

DROP TABLE auth_throttle;
