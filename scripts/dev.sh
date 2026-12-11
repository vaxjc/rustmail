#!/bin/sh
# Arranque local de RustMail: SMTP en :2525, web y API en :8090, datos en ./data (BD data/rustmail.db,
# adjuntos en data/blobs, clave maestra en ./rustmail-master.key). Carga datos de ejemplo la primera vez
# (demo@rustmail.local / demo1234).
#
# Compatibilidad: si solo existen los archivos de antes del cambio de nombre (data/mailcore.db,
# ./orbita-master.key), el servidor los usa y lo avisa en el registro. Las variables ORBITA_* y
# MAILCORE_* también se siguen leyendo.
set -e
cd "$(dirname "$0")/.."
export RUSTMAIL_HTTP_ADDR="${RUSTMAIL_HTTP_ADDR:-127.0.0.1:8090}"
export RUSTMAIL_SMTP_ADDR="${RUSTMAIL_SMTP_ADDR:-127.0.0.1:2525}"
export RUSTMAIL_BASE_URL="${RUSTMAIL_BASE_URL:-http://localhost:8090}"
export RUSTMAIL_VERIFY_AUTH="${RUSTMAIL_VERIFY_AUTH:-false}"
export RUSTMAIL_DATABASE_URL="${RUSTMAIL_DATABASE_URL:-sqlite://data/rustmail.db?mode=rwc}"
export RUSTMAIL_BLOB_DIR="${RUSTMAIL_BLOB_DIR:-data/blobs}"
cargo build --quiet --bin rustmail
./target/debug/rustmail seed-demo
exec ./target/debug/rustmail serve
