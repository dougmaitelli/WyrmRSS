#[macro_use]
mod connection;
// `macro_use` re-exports the test fixture macros (`test_feed!`/`test_post!`)
// declared inside `models` so the `views` tests can use them too.
#[macro_use]
pub mod models;
pub mod newtypes;
// The shared schema uses portable enum and filter mappings. PostgreSQL's
// native table is also needed for its multi-row INSERT ... RETURNING.
#[cfg(feature = "postgres")]
#[path = "schema.rs"]
mod pg_schema;
#[path = "schema_sqlite.rs"]
pub mod schema;
pub mod utils;
pub mod views;

pub use connection::{DatabaseConn, MultiBackend as Backend};
use diesel::{Connection, SqliteConnection, connection::SimpleConnection};
use diesel_async::{
    AsyncConnection,
    SimpleAsyncConnection,
    pooled_connection::{AsyncDieselConnectionManager, ManagerConfig, deadpool::Pool},
};
use diesel_migrations::{EmbeddedMigrations, MigrationHarness, embed_migrations};
use std::{error::Error, path::Path};
use wyrm_utils::{
    config::{DatabaseKind, WyrmStartupConfig},
    error::{DatabaseError, ServerError, WyrmError},
    result::WyrmResult,
};

pub type DatabasePool = Pool<DatabaseConn>;

pub enum SyncConnection {
    #[cfg(feature = "postgres")]
    Postgres(diesel::PgConnection),
    Sqlite(SqliteConnection),
}

pub fn establish_sync_connection(conf: &WyrmStartupConfig) -> WyrmResult<SyncConnection> {
    let url = &conf.database_connection;
    match conf.database_kind()? {
        #[cfg(feature = "postgres")]
        DatabaseKind::Postgres => Ok(SyncConnection::Postgres(diesel::PgConnection::establish(
            url,
        )?)),
        #[cfg(not(feature = "postgres"))]
        DatabaseKind::Postgres => {
            Err(ServerError::Config("PostgreSQL is not enabled".into()).into())
        }
        DatabaseKind::Sqlite => {
            if let Some(dir) = Path::new(url)
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
            {
                std::fs::create_dir_all(dir).map_err(|e| {
                    ServerError::Config(format!("cannot create SQLite data directory: {e}"))
                })?;
            }
            Ok(SyncConnection::Sqlite(SqliteConnection::establish(url)?))
        }
    }
}

pub fn run_migrations(
    connection: &mut SyncConnection,
) -> Result<(), Box<dyn Error + Send + Sync + 'static>> {
    match connection {
        #[cfg(feature = "postgres")]
        SyncConnection::Postgres(conn) => {
            const MIGRATIONS: EmbeddedMigrations = embed_migrations!("../../migrations/");
            conn.run_pending_migrations(MIGRATIONS)?;
        }
        SyncConnection::Sqlite(conn) => {
            // Table rebuilds must not cascade to dependent rows. This connection
            // only runs migrations; every application connection enables FKs.
            conn.batch_execute("PRAGMA foreign_keys = OFF")?;
            const MIGRATIONS: EmbeddedMigrations = embed_migrations!("../../migrations_sqlite/");
            conn.run_pending_migrations(MIGRATIONS)?;
        }
    }
    Ok(())
}

/// The desktop has an implicit owner; a server must complete setup before use.
pub fn run_server_migrations(
    connection: &mut SyncConnection,
) -> Result<(), Box<dyn Error + Send + Sync + 'static>> {
    run_migrations(connection)?;
    match connection {
        SyncConnection::Sqlite(conn) => {
            const DEFAULTS: EmbeddedMigrations =
                embed_migrations!("../../migrations_sqlite_server/");
            conn.run_pending_migrations(DEFAULTS)?;
        }
        #[cfg(feature = "postgres")]
        SyncConnection::Postgres(_) => {}
    }
    Ok(())
}

pub async fn create_pool(conf: &WyrmStartupConfig) -> WyrmResult<DatabasePool> {
    let kind = conf.database_kind()?;
    // Never use MultiConnection::establish: it tries the next backend on error.
    // A failed PostgreSQL connection must never be treated as a SQLite path.
    let mut config = ManagerConfig::default();
    config.custom_setup = Box::new(move |url| {
        Box::pin(async move {
            match kind {
                #[cfg(feature = "postgres")]
                DatabaseKind::Postgres => diesel_async::AsyncPgConnection::establish(url)
                    .await
                    .map(DatabaseConn::Postgres),
                #[cfg(not(feature = "postgres"))]
                DatabaseKind::Postgres => Err(diesel::ConnectionError::BadConnection(
                    "PostgreSQL is not enabled".into(),
                )),
                DatabaseKind::Sqlite => {
                    let mut conn = connection::AsyncSqlite::establish(url).await?;
                    conn.batch_execute(
                        "PRAGMA foreign_keys = ON; \
                         PRAGMA journal_mode = WAL; \
                         PRAGMA busy_timeout = 5000; \
                         PRAGMA synchronous = NORMAL;",
                    )
                    .await
                    .map_err(diesel::ConnectionError::CouldntSetupConfiguration)?;
                    Ok(DatabaseConn::Sqlite(conn))
                }
            }
        })
    });
    let manager = AsyncDieselConnectionManager::new_with_config(&conf.database_connection, config);
    Pool::builder(manager)
        .max_size(conf.database_pool_size)
        .build()
        .map_err(|e| WyrmError::Database(DatabaseError::PoolBuildError(e)))
}

/// Builds a connection pool against the configured test database, migrating it
/// first. Migrations run at most once per test process (via [`Once`]), so
/// every database test can call this cheaply.
///
/// Postgres only: the sqlite backend is covered by `tests/sqlite_smoke.rs`,
/// which builds its own temp-file database instead.
#[cfg(all(test, feature = "postgres"))]
pub(crate) async fn setup_test_db() -> DatabasePool {
    static INIT: std::sync::Once = std::sync::Once::new();

    INIT.call_once(|| {
        // `load()` resolves config/wyrm.toml relative to the cwd, but tests run
        // from the crate dir — point at the workspace root so we read the same
        // config the server uses. Done once, before any `load()` below.
        std::env::set_current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
            .expect("should cd to workspace root");

        let conf = WyrmStartupConfig::load().expect("should load test config");
        assert_eq!(
            conf.database_kind().unwrap(),
            DatabaseKind::Postgres,
            "configure a PostgreSQL test database instead of using the local SQLite file"
        );
        let mut conn = establish_sync_connection(&conf).expect("should connect for migrations");
        run_migrations(&mut conn).expect("should run migrations");
    });

    let conf = WyrmStartupConfig::load().expect("should load test config");
    create_pool(&conf)
        .await
        .expect("should build pool against the test database")
}
