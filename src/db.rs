use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};
use std::{str::FromStr, time::Duration};

pub type Db = SqlitePool;

/// Abre la BD en modo WAL (lecturas concurrentes con una escritura) y aplica migraciones.
pub async fn connect(url: &str) -> anyhow::Result<Db> {
    connect_with_key(url, None).await
}

/// Como [`connect`], con la clave de SQLCipher (`x'…'`) si la BD está cifrada entera (característica
/// `sqlcipher`; ver `crate::crypto::sqlcipher`). sqlx envía `PRAGMA key` antes que cualquier otra cosa.
pub async fn connect_with_key(url: &str, key: Option<&str>) -> anyhow::Result<Db> {
    let mut opts = SqliteConnectOptions::from_str(url)?;
    if let Some(k) = key {
        opts = opts.pragma("key", format!("\"{k}\""));
    }
    let opts = opts
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .foreign_keys(true)
        // Lo borrado o sustituido se sobrescribe con ceros (p. ej. un secreto antes de cifrarlo).
        .pragma("secure_delete", "on")
        .busy_timeout(Duration::from_secs(5));
    // En memoria cada conexión sería una BD distinta: ahí se usa una sola.
    let max = if url.contains(":memory:") { 1 } else { 8 };
    let pool = SqlitePoolOptions::new()
        .max_connections(max)
        .connect_with(opts)
        .await?;
    sqlx::migrate!("./migrations").run(&pool).await?;
    Ok(pool)
}
