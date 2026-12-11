//! Comandos locales del servidor (cifrado en reposo): no usan la API ni una clave de API, sino la BD,
//! los blobs y la clave maestra de la máquina donde se ejecutan (mismas variables que el servidor:
//! RUSTMAIL_DATABASE_URL, RUSTMAIL_BLOB_DIR, RUSTMAIL_MASTER_KEY, RUSTMAIL_MASTER_KEY_FILE).
//! La lógica vive en `rustmail::crypto::cli` (también disponible como `rustmail keys …`).

use crate::error::{other, Result};
use clap::Subcommand;
use rustmail::crypto::cli;
use std::path::PathBuf;

pub const KEYS_EXAMPLES: &str = "\
Se ejecutan en el servidor (con el servidor parado para rotar o restaurar).

Ejemplos:
  rustmail-cli keys init --out /etc/rustmail/rustmail-master.key
  rustmail-cli keys status
  rustmail-cli keys rotate --new-key-file /etc/rustmail/rustmail-master-2027.key
  rustmail-cli keys rotate --data
  rustmail-cli db encrypt
  rustmail-cli backup create --out /copias/rustmail-2026-12-11.obk
  rustmail-cli backup restore --in /copias/rustmail-2026-12-11.obk --force";

#[derive(Subcommand, Debug)]
pub enum KeysCmd {
    /// Genera una clave maestra nueva (en un archivo 0600 con --out, o la imprime).
    Init {
        /// Archivo donde guardarla (no se sobrescribe si ya existe).
        #[arg(long, value_name = "ARCHIVO")]
        out: Option<PathBuf>,
    },
    /// Muestra de dónde sale la clave maestra, las claves de datos y el progreso (nunca las claves).
    Status,
    /// Rota la clave maestra (--new-key-file: reenvuelve las claves de datos) o la clave de datos (--data).
    Rotate {
        /// Clave maestra nueva (se genera si el archivo no existe).
        #[arg(long, value_name = "ARCHIVO", required_unless_present = "data", conflicts_with = "data")]
        new_key_file: Option<PathBuf>,
        /// Clave de datos nueva para lo nuevo; lo anterior se reenvuelve en segundo plano.
        #[arg(long)]
        data: bool,
    },
}

#[derive(Subcommand, Debug)]
pub enum DbCmd {
    /// Cifra la base de datos entera con SQLCipher (binario compilado con --features sqlcipher).
    Encrypt {
        /// Conserva la copia en claro (`.sin-cifrar.bak`) para borrarla a mano después.
        #[arg(long)]
        keep_plain: bool,
    },
}

#[derive(Subcommand, Debug)]
pub enum BackupCmd {
    /// Crea una copia cifrada: instantánea de la BD, manifiesto y blobs (ya cifrados).
    Create {
        /// Archivo de salida (.obk); no debe existir.
        #[arg(long, value_name = "ARCHIVO")]
        out: PathBuf,
        /// Solo la BD y el manifiesto (sin los blobs del disco).
        #[arg(long)]
        sin_blobs: bool,
    },
    /// Restaura una copia (con el servidor parado).
    Restore {
        /// Copia a restaurar.
        #[arg(long = "in", value_name = "ARCHIVO")]
        input: PathBuf,
        /// Clave maestra anterior, si la copia se hizo antes de rotarla.
        #[arg(long, value_name = "ARCHIVO")]
        key_file: Option<PathBuf>,
        /// Sustituye la base de datos existente.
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
            None => Err(anyhow::anyhow!("indica --new-key-file ARCHIVO o --data")),
        },
    })
}

pub async fn db(c: DbCmd) -> Result<()> {
    local(match c {
        DbCmd::Encrypt { keep_plain } => cli::db_encrypt(keep_plain).await,
    })
}

pub async fn backup(c: BackupCmd) -> Result<()> {
    local(match c {
        BackupCmd::Create { out, sin_blobs } => cli::backup_create(out, !sin_blobs).await,
        BackupCmd::Restore { input, key_file, force } => cli::backup_restore(input, key_file, force).await,
    })
}
