-- Cifrado del correo entrante (ver src/mail_tls/): TLS de cada mensaje, MTA-STS por dominio e informes TLS-RPT.

-- Versión y cifra TLS con la que llegó el mensaje por SMTP (NULL: sin cifrar o por otra vía).
ALTER TABLE messages ADD COLUMN tls_version TEXT;
ALTER TABLE messages ADD COLUMN tls_cipher TEXT;
CREATE INDEX IF NOT EXISTS messages_blob_idx ON messages(blob_key);

-- Política MTA-STS de cada dominio: off | testing | enforce. Al apagarla se sirve «mode: none»
-- durante max_age desde retired_at, como pide el RFC 8461.
CREATE TABLE mta_sts_policies (
    domain_id   TEXT PRIMARY KEY REFERENCES domains(id) ON DELETE CASCADE,
    mode        TEXT NOT NULL DEFAULT 'off',
    max_age     INTEGER NOT NULL DEFAULT 86400,
    retired_at  INTEGER,
    updated_at  INTEGER NOT NULL
);

-- Informes TLS-RPT (RFC 8460) recibidos en tlsrpt@<dominio>: una fila por informe y política.
CREATE TABLE tls_reports (
    id             TEXT PRIMARY KEY,
    domain         TEXT NOT NULL,
    org_name       TEXT NOT NULL,
    report_id      TEXT NOT NULL,
    contact        TEXT,
    start_at       INTEGER NOT NULL,
    end_at         INTEGER NOT NULL,
    policy_type    TEXT NOT NULL,
    success_count  INTEGER NOT NULL,
    failure_count  INTEGER NOT NULL,
    failures       TEXT NOT NULL,          -- JSON: [{result_type, sending_mta_ip, receiving_mx, count}]
    received_at    INTEGER NOT NULL,
    UNIQUE (org_name, report_id, domain, policy_type)
);
CREATE INDEX tls_reports_end_idx ON tls_reports(end_at DESC);
