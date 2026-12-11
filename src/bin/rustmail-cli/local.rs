//! Local server commands (encryption at rest): they don't use the API or an API key, but the DB,
//! the blobs and the master key of the machine they run on (same variables as the server:
//! RUSTMAIL_DATABASE_URL, RUSTMAIL_BLOB_DIR, RUSTMAIL_MASTER_KEY, RUSTMAIL_MASTER_KEY_FILE).
//! The logic lives in `rustmail::crypto::cli` (also available as `rustmail keys …`).

use crate::error::{Result, other};
use clap::Subcommand;
use rustmail::crypto::cli;
use std::path::PathBuf;

pub const KEYS_EXAMPLES: &str = "\
Run on the server (with the server stopped to rotate or restore).

Examples:
  rustmail-cli keys init --out /etc/rustmail/rustmail-master.key
  rustmail-cli keys status
  rustmail-cli keys rotate --new-key-file /etc/rustmail/rustmail-master-2027.key
  rustmail-cli keys rotate --data
  rustmail-cli backup create --out /backups/rustmail-2026-12-11.obk
  rustmail-cli backup restore --in /backups/rustmail-2026-12-11.obk --force";

#[derive(Subcommand, Debug)]
pub enum KeysCmd {
    /// Generates a new master key (into a 0600 file with --out, or prints it).
    Init {
        /// File to save it to (not overwritten if it already exists).
        #[arg(long, value_name = "FILE")]
        out: Option<PathBuf>,
    },
    /// Shows where the master key comes from, the data keys and the progress (never the keys themselves).
    Status,
    /// Rotates the master key (--new-key-file: rewraps the data keys) or the data key (--data).
    Rotate {
        /// New master key (generated if the file doesn't exist).
        #[arg(long, value_name = "FILE", required_unless_present = "data", conflicts_with = "data")]
        new_key_file: Option<PathBuf>,
        /// New data key for new data; existing data is rewrapped in the background.
        #[arg(long)]
        data: bool,
    },
}

#[derive(Subcommand, Debug)]
pub enum BackupCmd {
    /// Creates an encrypted backup: DB snapshot (pg_dump), manifest and blobs (already encrypted).
    Create {
        /// Output file (.obk); must not exist.
        #[arg(long, value_name = "FILE")]
        out: PathBuf,
        /// Only the DB and the manifest (without the blobs on disk).
        #[arg(long = "no-blobs", alias = "sin-blobs")]
        sin_blobs: bool,
    },
    /// Restores a backup (with the server stopped).
    Restore {
        /// Backup to restore.
        #[arg(long = "in", value_name = "FILE")]
        input: PathBuf,
        /// Previous master key, if the backup was made before rotating it.
        #[arg(long, value_name = "FILE")]
        key_file: Option<PathBuf>,
        /// Replaces the data in the existing database.
        #[arg(long)]
        force: bool,
    },
}

fn local(r: anyhow::Result<()>) -> Result<()> {
    r.map_err(|e| other(e.to_string()))
}

pub async fn keys(c: KeysCmd) -> Result<()> {
    local(match c {
        KeysCmd::Init { out } => cli::keys_init(out),
        KeysCmd::Status => cli::keys_status().await,
        KeysCmd::Rotate { data: true, .. } => cli::keys_rotate_data().await,
        KeysCmd::Rotate { new_key_file, .. } => match new_key_file {
            Some(p) => cli::keys_rotate(p).await,
            None => Err(anyhow::anyhow!("specify --new-key-file FILE or --data")),
        },
    })
}

pub async fn backup(c: BackupCmd) -> Result<()> {
    local(match c {
        BackupCmd::Create { out, sin_blobs } => cli::backup_create(out, !sin_blobs).await,
        BackupCmd::Restore { input, key_file, force } => cli::backup_restore(input, key_file, force).await,
    })
}
