//! PostgreSQL connection pool and migrations.

use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{str::FromStr, time::Duration};

pub type Db = PgPool;

/// Default pool size. Overridable with `RUSTMAIL_DATABASE_MAX_CONNECTIONS`.
pub const DEFAULT_MAX_CONNECTIONS: u32 = 16;

/// Opens the pool (`postgres://user:password@host:port/database?...`) and runs the migrations.
pub async fn connect(url: &str) -> anyhow::Result<Db> {
    let max = crate::envvar::non_empty("RUSTMAIL_DATABASE_MAX_CONNECTIONS")
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(DEFAULT_MAX_CONNECTIONS);
    connect_with(url, max).await
}

async fn connect_with(url: &str, max_connections: u32) -> anyhow::Result<Db> {
    anyhow::ensure!(
        url.starts_with("postgres://") || url.starts_with("postgresql://"),
        "RUSTMAIL_DATABASE_URL must be a PostgreSQL URL (postgres://user:password@host:5432/database)"
    );
    let opts = PgConnectOptions::from_str(url)?.application_name("rustmail");
    let pool = PgPoolOptions::new().max_connections(max_connections).acquire_timeout(Duration::from_secs(10)).connect_with(opts).await?;
    sqlx::migrate!("./migrations").run(&pool).await?;
    Ok(pool)
}

/// Throwaway databases for tests (unit tests in `src/` and the integration tests in `tests/`).
///
/// Each [`TestDb`] is a fresh database with a random name on the server given by
/// `RUSTMAIL_TEST_DATABASE_URL` (default [`testing::DEFAULT_URL`]), with the migrations applied. It is
/// dropped (best effort) when the [`TestDb`] goes out of scope, so tests can run in parallel.
#[doc(hidden)]
pub mod testing {
    use super::Db;
    use sqlx::{Connection, PgConnection};

    pub const ENV_URL: &str = "RUSTMAIL_TEST_DATABASE_URL";
    pub const DEFAULT_URL: &str = "postgres://rustmail@127.0.0.1:55432/postgres";
    /// Leftover test databases older than this are removed when a new one is created.
    const STALE_SECS: i64 = 6 * 3600;

    /// A test database with the migrations applied and an open pool.
    pub struct TestDb {
        pub pool: Db,
        /// URL of the test database (for child processes such as the server binary).
        pub url: String,
        _guard: DbGuard,
    }

    /// An empty test database (no migrations): dropped when the guard goes out of scope.
    pub struct DbGuard {
        pub url: String,
        name: String,
        admin_url: String,
    }

    impl std::ops::Deref for TestDb {
        type Target = Db;
        fn deref(&self) -> &Db {
            &self.pool
        }
    }

    fn admin_url() -> String {
        std::env::var(ENV_URL).ok().filter(|v| !v.trim().is_empty()).unwrap_or_else(|| DEFAULT_URL.to_string())
    }

    /// Replaces the database name (the path) of a postgres URL, keeping the query string.
    pub fn with_database(url: &str, name: &str) -> String {
        let (base, query) = match url.split_once('?') {
            Some((b, q)) => (b, Some(q)),
            None => (url, None),
        };
        let scheme_end = base.find("://").map(|i| i + 3).unwrap_or(0);
        let host_end = base[scheme_end..].find('/').map(|i| scheme_end + i).unwrap_or(base.len());
        let mut out = format!("{}/{}", &base[..host_end], name);
        if let Some(q) = query {
            out.push('?');
            out.push_str(q);
        }
        out
    }

    /// Creates an empty database with a random name (no migrations).
    pub async fn empty() -> DbGuard {
        let admin = admin_url();
        let now = crate::util::now();
        let name = format!("rustmail_test_{now}_{}", ulid::Ulid::generate().to_string().to_lowercase());
        let mut conn = PgConnection::connect(&admin)
            .await
            .unwrap_or_else(|e| panic!("cannot connect to the test PostgreSQL server ({ENV_URL}={admin}): {e}"));
        drop_stale(&mut conn, now).await;
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!("CREATE DATABASE \"{name}\""))).execute(&mut conn).await.expect("CREATE DATABASE");
        let _ = conn.close().await;
        DbGuard { url: with_database(&admin, &name), name, admin_url: admin }
    }

    /// A fresh database with the migrations applied.
    pub async fn new() -> TestDb {
        let guard = empty().await;
        let pool = super::connect_with(&guard.url, 6).await.expect("migrations on the test database");
        TestDb { pool, url: guard.url.clone(), _guard: guard }
    }

    async fn drop_stale(conn: &mut PgConnection, now: i64) {
        let names: Vec<String> = sqlx::query_scalar("SELECT datname FROM pg_database WHERE datname LIKE 'rustmail\\_test\\_%'")
            .fetch_all(&mut *conn)
            .await
            .unwrap_or_default();
        for n in names {
            let ts = n.strip_prefix("rustmail_test_").and_then(|r| r.split('_').next()).and_then(|t| t.parse::<i64>().ok());
            if ts.is_some_and(|t| now - t > STALE_SECS) {
                let _ =
                    sqlx::raw_sql(sqlx::AssertSqlSafe(format!("DROP DATABASE IF EXISTS \"{n}\" WITH (FORCE)"))).execute(&mut *conn).await;
            }
        }
    }

    /// Drops a test database (best effort).
    fn drop_database(admin_url: &str, name: &str) {
        let (admin, name) = (admin_url.to_string(), name.to_string());
        // Drop may run inside a Tokio runtime: do the async work on a separate thread with its own runtime.
        let h = std::thread::spawn(move || {
            let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
            rt.block_on(async {
                let fut = async {
                    if let Ok(mut c) = PgConnection::connect(&admin).await {
                        let _ = sqlx::raw_sql(sqlx::AssertSqlSafe(format!("DROP DATABASE IF EXISTS \"{name}\" WITH (FORCE)")))
                            .execute(&mut c)
                            .await;
                        let _ = c.close().await;
                    }
                };
                let _ = tokio::time::timeout(std::time::Duration::from_secs(10), fut).await;
            });
        });
        let _ = h.join();
    }

    impl Drop for DbGuard {
        fn drop(&mut self) {
            drop_database(&self.admin_url, &self.name);
        }
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn replaces_database_name() {
            assert_eq!(super::with_database("postgres://u@h:1/postgres", "x"), "postgres://u@h:1/x");
            assert_eq!(super::with_database("postgres://u:p@h/db?sslmode=disable", "x"), "postgres://u:p@h/x?sslmode=disable");
            assert_eq!(super::with_database("postgres://h:5432", "x"), "postgres://h:5432/x");
        }
    }
}
