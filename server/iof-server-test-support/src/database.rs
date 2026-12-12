//! The database a test runs against: a SQLite file in its directory, or, when
//! `IOF_TEST_POSTGRES` is set, a PostgreSQL database of its own on that server. The
//! variable holds a connection URL with no database name, for a user that may create one.

use std::path::Path;

use iof_server::database::Location;
use sqlx::Connection;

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

/// The database `name` on `server`, created if it is not there.
fn created(server: String, name: String) -> Location {
    let admin = format!("{server}/postgres");
    let create = format!("CREATE DATABASE {name}");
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
            });
    })
    .join()
    .unwrap();
    Location::Postgres(format!("{server}/{name}"))
}
