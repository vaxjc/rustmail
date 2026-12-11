#!/bin/sh
# Runs RustMail locally: SMTP on :2525, web and API on :8090, attachments in data/dev/blobs and the
# master key in data/dev/master.key (both created on first run). Loads demo data the first time (demo@rustmail.local / demo1234).
#
# Database: PostgreSQL. Uses RUSTMAIL_DATABASE_URL if it is set; otherwise the local development
# database postgres://rustmail@127.0.0.1:55432/rustmail_dev (it must already exist).
#
# Compatibility: if only the key from before the rename exists (./orbita-master.key), the server
# uses it and logs a warning. ORBITA_* and MAILCORE_* variables are still read as well.
set -e
cd "$(dirname "$0")/.."
export RUSTMAIL_HTTP_ADDR="${RUSTMAIL_HTTP_ADDR:-127.0.0.1:8090}"
export RUSTMAIL_SMTP_ADDR="${RUSTMAIL_SMTP_ADDR:-127.0.0.1:2525}"
export RUSTMAIL_BASE_URL="${RUSTMAIL_BASE_URL:-http://localhost:8090}"
export RUSTMAIL_VERIFY_AUTH="${RUSTMAIL_VERIFY_AUTH:-false}"
export RUSTMAIL_DATABASE_URL="${RUSTMAIL_DATABASE_URL:-postgres://rustmail@127.0.0.1:55432/rustmail_dev}"
export RUSTMAIL_BLOB_DIR="${RUSTMAIL_BLOB_DIR:-data/dev/blobs}"
export RUSTMAIL_MASTER_KEY_FILE="${RUSTMAIL_MASTER_KEY_FILE:-data/dev/master.key}"
mkdir -p "$RUSTMAIL_BLOB_DIR"
cargo build --quiet --bin rustmail
./target/debug/rustmail seed-demo
exec ./target/debug/rustmail serve
