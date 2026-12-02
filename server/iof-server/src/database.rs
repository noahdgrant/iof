//! The SQLite file that holds all of the server's state, and its migrations.
//!
//! Migrations only go forward: a released file in `migrations/` is never edited, and a
//! change to the schema is a new file.

use std::path::Path;

use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{Connection, SqliteConnection};

/// Opens the database at `path`, creating the file if it is not there.
///
/// Foreign keys are on for the connection, so deleting a flag or a device deletes the
/// rows that hang off it.
pub async fn open(path: &Path) -> Result<SqliteConnection, String> {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .foreign_keys(true);
    SqliteConnection::connect_with(&options)
        .await
        .map_err(|error| format!("cannot open the database {}: {error}", path.display()))
}

/// Creates the database at `path` if it is not there and applies every migration it lacks.
pub async fn migrate(path: &Path) -> Result<(), String> {
    let mut connection = open(path).await?;
    sqlx::migrate!()
        .run(&mut connection)
        .await
        .map_err(|error| format!("cannot migrate the database {}: {error}", path.display()))?;
    connection
        .close()
        .await
        .map_err(|error| format!("cannot close the database {}: {error}", path.display()))
}
