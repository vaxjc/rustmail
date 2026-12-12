# syntax=docker/dockerfile:1
#
# RustMail image (crate `rustmail`): mail, calendar and meetings server.
#
#   docker build -t rustmail .
#   docker run -d -p 8080:8080 -p 25:2525 -v rustmail-data:/data \
#     -e RUSTMAIL_DATABASE_URL=postgres://rustmail:PASSWORD@db-host:5432/rustmail \
#     -e RUSTMAIL_BASE_URL=https://mail.example.com rustmail
#
# Needs a PostgreSQL server (19 recommended): point RUSTMAIL_DATABASE_URL at it.
#
# For production use deploy/docker-compose.yml (includes HTTPS with Caddy). Guide: docs/DEPLOY.md

############################
# 1) Web interface (Vite/React) → web/dist
############################
FROM node:26-trixie-slim AS web
WORKDIR /src/web
# Manifests first: the `npm ci` layer is reused as long as the dependencies don't change.
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web/ ./
RUN npm run build

############################
# 2) Rust binary in release mode
############################
FROM rust:1.100-trixie AS build
WORKDIR /src

# Dependency cache: build a dummy project with the same Cargo.toml/Cargo.lock.
# As long as they don't change, this layer (the slowest one) is reused even if the code changes.
COPY Cargo.toml Cargo.lock ./
# Every target in Cargo.toml needs a placeholder (the server, the library and the CLI).
RUN mkdir -p src/bin/rustmail-cli \
 && echo 'fn main() {}' > src/main.rs \
 && echo 'fn main() {}' > src/bin/rustmail-cli/main.rs \
 && echo '' > src/lib.rs \
 && cargo build --release --locked --bin rustmail \
 && rm -rf src

# `sqlx::migrate!("./migrations")` embeds the migrations at compile time: they must be present before the real build.
COPY migrations ./migrations
# Embedded with include_str!: the API spec and the Cloudflare Worker that the admin panel deploys.
COPY docs/openapi.json ./docs/openapi.json
COPY deploy/cloudflare/worker.js ./deploy/cloudflare/worker.js
COPY src ./src
# `touch` forces cargo to rebuild our crate (copied timestamps may be older than the dummy build).
RUN touch src/main.rs src/lib.rs \
 && cargo build --release --locked --bin rustmail \
 && strip target/release/rustmail \
 && cp target/release/rustmail /usr/local/bin/rustmail

############################
# 3) Minimal final image
############################
FROM debian:trixie-slim AS runtime
# Links the published image (ghcr.io/vaxjc/rustmail) to the repository.
LABEL org.opencontainers.image.source="https://github.com/vaxjc/rustmail" \
      org.opencontainers.image.description="RustMail: self-hosted mail and office suite" \
      org.opencontainers.image.licenses="AGPL-3.0-or-later"

# ca-certificates: TLS verification for the SMTP relay (rustls-native-certs reads the system store).
# tini: PID 1 that forwards signals and reaps orphaned processes. curl: for the HEALTHCHECK.
# postgresql-client-19 (pg_dump/pg_restore from the PostgreSQL apt repository, same major version as the
# server): used by `rustmail backup create|restore` and the scheduled encrypted backups.
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates tini curl \
 && install -d /usr/share/postgresql-common/pgdg \
 && curl -fsSL -o /usr/share/postgresql-common/pgdg/apt.postgresql.org.asc https://www.postgresql.org/media/keys/ACCC4CF8.asc \
 && echo "deb [signed-by=/usr/share/postgresql-common/pgdg/apt.postgresql.org.asc] https://apt.postgresql.org/pub/repos/apt trixie-pgdg main" > /etc/apt/sources.list.d/pgdg.list \
 && apt-get update \
 && apt-get install -y --no-install-recommends postgresql-client-19 \
 && rm -rf /var/lib/apt/lists/*

# Unprivileged user. Fixed UID/GID so that volume permissions are predictable.
RUN groupadd --system --gid 10001 rustmail \
 && useradd --system --uid 10001 --gid rustmail --home-dir /app --shell /usr/sbin/nologin rustmail \
 && mkdir -p /data/blobs /keys \
 && chown -R rustmail:rustmail /data /keys \
 && chmod 700 /keys

WORKDIR /app
COPY --from=build /usr/local/bin/rustmail /usr/local/bin/rustmail
COPY --from=web /src/web/dist /app/web/dist

ENV RUSTMAIL_HTTP_ADDR=0.0.0.0:8080 \
    RUSTMAIL_SMTP_ADDR=0.0.0.0:2525 \
    RUSTMAIL_BLOB_DIR=/data/blobs \
    RUSTMAIL_WEB_DIR=/app/web/dist \
    RUSTMAIL_MASTER_KEY_FILE=/keys/rustmail-master.key \
    RUST_LOG=info

# /keys holds the master key for encryption at rest (generated on first start).
# It lives in a separate volume so that a copy of /data does not include the key. IF IT IS LOST,
# THE DATA CANNOT BE RECOVERED: copy it off the server (docs/security.md).
VOLUME ["/data", "/keys"]
# 5587/5465: authenticated submission for the dedicated sending server (RUSTMAIL_ROLE=relay).
EXPOSE 8080 2525 5587 5465
USER rustmail

# /healthz: liveness, answered without touching the database (/readyz also checks the database).
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
  CMD curl -fsS -o /dev/null http://127.0.0.1:8080/healthz || exit 1

# The server shuts down gracefully (finishing in-flight work) when it receives SIGINT.
STOPSIGNAL SIGINT
ENTRYPOINT ["/usr/bin/tini", "--"]
CMD ["rustmail", "serve"]
