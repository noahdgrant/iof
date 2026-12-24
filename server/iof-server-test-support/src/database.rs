//! The database a test runs against: a SQLite file in its directory, or, when
//! `IOF_TEST_POSTGRES` is set, a PostgreSQL database of its own on that server. The
//! variable holds a connection URL with no database name, for a user that may create one.
//!
//! A PostgreSQL database checks that every write of the server's takes its turn
//! (`turns.sql`), so a path that forgot to, or took another than its rows', fails its test.

use std::path::Path;

use iof_server::database::locks::{APPLICATION, INSTALL, LOCKS, PROJECTS};
use iof_server::database::{Location, Pool};
use sqlx::Connection as _;

/// The database of the test whose directory is `dir`. The same directory gives the same
/// database, as a path gives the same file.
pub fn database(dir: &Path) -> Location {
    let Ok(server) = std::env::var("IOF_TEST_POSTGRES") else {
        return Location::Sqlite(dir.join("iof.db"));
    };
    let name = dir.file_name().unwrap().to_str().unwrap();
    let hex: String = name.bytes().map(|byte| format!("{byte:02x}")).collect();
    let server = server.trim_end_matches('/').to_owned();
    created(server, format!("iof_{hex}"))
}

/// A copy of the database `source`, which the database of `dir` holds on SQLite. On
/// PostgreSQL it is the one database that takes each copy of `source` in turn, cloned from
/// `source` as a template: a backup and a restore copy it a row at a time, and a test may
/// copy it hundreds of times.
pub async fn copy_of(source: &Location, dir: &Path) -> Location {
    let Location::Postgres(url) = source else {
        let copy = database(dir);
        let file = dir.join("copy.db");
        iof_server::database::backup(source, &file).await.unwrap();
        iof_server::database::restore(&copy, &file).await.unwrap();
        return copy;
    };
    let (server, name) = url.rsplit_once('/').unwrap();
    let copy = format!("{name}_c");
    sqlx::any::install_default_drivers();
    let mut admin = sqlx::AnyConnection::connect(&format!("{server}/postgres"))
        .await
        .unwrap();
    // A template must have no connection to it: a pool of the source opens another.
    for statement in [
        format!("DROP DATABASE IF EXISTS {copy} WITH (FORCE)"),
        format!("SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = '{name}'"),
        format!("CREATE DATABASE {copy} TEMPLATE {name}"),
    ] {
        sqlx::raw_sql(sqlx::AssertSqlSafe(statement))
            .execute(&mut admin)
            .await
            .unwrap();
    }
    Location::Postgres(format!("{server}/{copy}"))
}

/// The check of each write's turn, which a PostgreSQL database of the tests holds, with the
/// server's own keys written in.
fn turns() -> String {
    include_str!("turns.sql")
        .replace("@LOCKS@", &LOCKS.to_string())
        .replace("@INSTALL@", &INSTALL.to_string())
        .replace("@PROJECTS@", &PROJECTS.to_string())
        .replace("@APPLICATION@", APPLICATION)
}

/// The database `name` on `server`, created if it is not there, with the check of turns.
fn created(server: String, name: String) -> Location {
    let admin = format!("{server}/postgres");
    let create = format!("CREATE DATABASE {name}");
    let database = format!("{server}/{name}");
    let checked = database.clone();
    // A thread of its own, so a test may call this from inside its runtime or outside one.
    std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                sqlx::any::install_default_drivers();
                let mut connection = sqlx::AnyConnection::connect(&admin).await.unwrap();
                let made = sqlx::raw_sql(sqlx::AssertSqlSafe(create))
                    .execute(&mut connection)
                    .await;
                if let Err(error) = made {
                    assert!(error.to_string().contains("already exists"), "{error}");
                }
                let mut connection = sqlx::AnyConnection::connect(&checked).await.unwrap();
                sqlx::raw_sql(sqlx::AssertSqlSafe(turns()))
                    .execute(&mut connection)
                    .await
                    .unwrap();
            });
    })
    .join()
    .unwrap();
    Location::Postgres(database)
}

/// A transaction on the server's `pool` for what a test writes to start from, under the
/// install's turn alone, which the check of turns passes, as no change of the server's runs
/// beside it.
pub async fn fixture(pool: &Pool) -> sqlx::Transaction<'static, sqlx::Any> {
    let pool = pool.raw();
    let postgres = pool
        .connect_options()
        .database_url
        .scheme()
        .starts_with("postgres");
    if postgres {
        let beginning =
            format!("BEGIN READ WRITE; SELECT pg_advisory_xact_lock({LOCKS}, {INSTALL})");
        pool.begin_with(sqlx::AssertSqlSafe(beginning))
            .await
            .unwrap()
    } else {
        pool.begin().await.unwrap()
    }
}

/// Writes `sql`, one statement or several, on the server's `pool`, as [`fixture`] does.
pub async fn write(pool: &Pool, sql: &str) {
    let mut transaction = fixture(pool).await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(&mut *transaction)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
}

/// A connection for what a test writes to start from and reads to check, beside the server
/// on its `pool`. On PostgreSQL it is a connection of its own, which the check of turns leaves
/// alone, as it is no connection of the server's; on SQLite it is the pool's.
pub async fn connection(pool: &Pool) -> Connection {
    let pool = pool.raw();
    let options = pool.connect_options();
    if options.database_url.scheme().starts_with("postgres") {
        let url = options.database_url.to_string();
        Connection::Own(sqlx::AnyConnection::connect(&url).await.unwrap())
    } else {
        Connection::Pool(pool.acquire().await.unwrap())
    }
}

/// What [`connection`] gives: a connection to the database, as the pool's is.
pub enum Connection {
    Own(sqlx::AnyConnection),
    Pool(sqlx::pool::PoolConnection<sqlx::Any>),
}

impl std::ops::Deref for Connection {
    type Target = sqlx::AnyConnection;

    fn deref(&self) -> &sqlx::AnyConnection {
        match self {
            Connection::Own(connection) => connection,
            Connection::Pool(connection) => connection,
        }
    }
}

impl std::ops::DerefMut for Connection {
    fn deref_mut(&mut self) -> &mut sqlx::AnyConnection {
        match self {
            Connection::Own(connection) => connection,
            Connection::Pool(connection) => connection,
        }
    }
}

/// How long a test waits for the server to reach a point it holds, however loaded the
/// machine.
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(60);

/// A connection of the test's own to the PostgreSQL database of `pool`, from which it holds
/// locks the server's transactions wait for, or `None` on SQLite. Its deadlock check waits
/// an hour, so in a deadlock with the server it is the server's transaction that is rolled
/// back.
pub async fn holder(pool: &Pool) -> Option<sqlx::AnyConnection> {
    let url = pool.raw().connect_options().database_url.to_string();
    if !url.starts_with("postgres") {
        return None;
    }
    let mut connection = sqlx::AnyConnection::connect(&url).await.unwrap();
    sqlx::raw_sql("SET deadlock_timeout = '1h'")
        .execute(&mut connection)
        .await
        .unwrap();
    Some(connection)
}

/// Runs `sql`, one statement or several, on `connection`.
pub async fn run(connection: &mut sqlx::AnyConnection, sql: &str) {
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(connection)
        .await
        .unwrap();
}

/// Waits until `count` of the server's connections to the database of `holder` wait for a
/// lock.
pub async fn waiting(holder: &mut sqlx::AnyConnection, count: i64) {
    waiting_in(holder, "", count).await;
}

/// Waits until `count` of the server's connections to the database of `holder` wait for a
/// row of `table`, or for any lock when `table` is empty. PostgreSQL gives a connection
/// that waits for a row the lock of that row's tuple, granted to the first and asked for by
/// the next.
pub async fn waiting_in(holder: &mut sqlx::AnyConnection, table: &str, count: i64) {
    let started = std::time::Instant::now();
    loop {
        let waiting: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pg_stat_activity a
             WHERE a.application_name = $2 AND a.wait_event_type = 'Lock'
                 AND a.datname = current_database()
                 AND ($1 = '' OR EXISTS (SELECT 1 FROM pg_locks l
                     WHERE l.pid = a.pid AND l.locktype = 'tuple'
                         AND l.relation = to_regclass($1)))",
        )
        .bind(table)
        .bind(APPLICATION)
        .fetch_one(&mut *holder)
        .await
        .unwrap();
        if waiting == count {
            return;
        }
        if started.elapsed() > PATIENCE {
            let activity: Vec<String> = sqlx::query_scalar(
                "SELECT concat_ws(' | ', application_name, state, wait_event_type, wait_event,
                     left(query, 120))
                 FROM pg_stat_activity WHERE datname = current_database()",
            )
            .fetch_all(&mut *holder)
            .await
            .unwrap();
            panic!("{waiting} wait for {table:?}, not {count}: {activity:#?}");
        }
        // pause: PostgreSQL tells nobody who comes to wait.
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}
