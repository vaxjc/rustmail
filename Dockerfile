# syntax=docker/dockerfile:1
#
# Imagen de RustMail (crate `rustmail`): servidor de correo, calendario y reuniones.
#
#   docker build -t rustmail .
#   docker run -d -p 8080:8080 -p 25:2525 -v rustmail-data:/data \
#     -e RUSTMAIL_BASE_URL=https://correo.empresa.com rustmail
#
# Para producción usa deploy/docker-compose.yml (incluye HTTPS con Caddy). Guía: docs/DEPLOY.md

############################
# 1) Interfaz web (Vite/React) → web/dist
############################
FROM node:20-bookworm-slim AS web
WORKDIR /src/web
# Primero solo los manifiestos: la capa de `npm ci` se reutiliza mientras no cambien las dependencias.
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web/ ./
RUN npm run build

############################
# 2) Binario Rust en modo release
############################
FROM rust:1.100-bookworm AS build
WORKDIR /src

# Caché de dependencias: compilamos un proyecto ficticio con los mismos Cargo.toml/Cargo.lock.
# Mientras no cambien, esta capa (la más lenta) se reutiliza aunque cambie el código.
COPY Cargo.toml Cargo.lock ./
RUN mkdir src \
 && echo 'fn main() {}' > src/main.rs \
 && echo '' > src/lib.rs \
 && cargo build --release --locked \
 && rm -rf src

# `sqlx::migrate!("./migrations")` incrusta las migraciones al compilar: deben estar antes del build real.
COPY migrations ./migrations
COPY src ./src
# `touch` fuerza a cargo a recompilar nuestro crate (las fechas copiadas pueden ser más antiguas que el build ficticio).
RUN touch src/main.rs src/lib.rs \
 && cargo build --release --locked \
 && strip target/release/rustmail \
 && cp target/release/rustmail /usr/local/bin/rustmail

############################
# 3) Imagen final mínima
############################
FROM debian:bookworm-slim AS runtime

# ca-certificates: verificación TLS del relay SMTP (rustls-native-certs lee el almacén del sistema).
# tini: PID 1 que reenvía señales y recoge procesos huérfanos. curl: para el HEALTHCHECK.
# sqlite3: copias de seguridad en caliente (`sqlite3 /data/rustmail.db ".backup ..."`).
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates tini curl sqlite3 \
 && rm -rf /var/lib/apt/lists/*

# Usuario sin privilegios. UID/GID fijos para que los permisos del volumen sean predecibles.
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
    RUSTMAIL_DATABASE_URL=sqlite:///data/rustmail.db?mode=rwc \
    RUSTMAIL_BLOB_DIR=/data/blobs \
    RUSTMAIL_WEB_DIR=/app/web/dist \
    RUSTMAIL_MASTER_KEY_FILE=/keys/rustmail-master.key \
    RUST_LOG=info

# /keys guarda la clave maestra del cifrado en reposo (se genera en el primer arranque).
# Va en un volumen aparte para que una copia de /data no lleve la clave. SI SE PIERDE, NO SE
# PUEDEN RECUPERAR LOS DATOS: cópiala fuera del servidor (docs/seguridad.md).
VOLUME ["/data", "/keys"]
# 5587/5465: envío autenticado del servidor de envío dedicado (RUSTMAIL_ROLE=relay).
EXPOSE 8080 2525 5587 5465
USER rustmail

# /api/setup es público y barato (solo consulta si existe algún usuario).
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
  CMD curl -fsS -o /dev/null http://127.0.0.1:8080/api/setup || exit 1

# El servidor hace un apagado ordenado (termina los trabajos en curso) al recibir SIGINT.
STOPSIGNAL SIGINT
ENTRYPOINT ["/usr/bin/tini", "--"]
CMD ["rustmail", "serve"]
