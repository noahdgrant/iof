//! The SQLite file that holds all of the server's state, and its migrations.
//!
//! Migrations only go forward: a released file in `migrations/` is never edited, and a
//! change to the schema is a new file.

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};

use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::{Connection, SqliteConnection, SqlitePool};

use crate::conditions;

/// How a connection that reads or writes the database opens it: with foreign keys on, and
/// the collation that the view of each group's members compares versions with.
fn options(path: &Path) -> SqliteConnectOptions {
    SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .foreign_keys(true)
        .collation(conditions::COLLATION, conditions::version_order)
}

/// Opens the database at `path`, creating the file if it is not there.
///
/// Foreign keys are on for the connection, so deleting a flag or a device deletes the
/// rows that hang off it.
pub async fn open(path: &Path) -> Result<SqliteConnection, String> {
    SqliteConnection::connect_with(&options(path))
        .await
        .map_err(|error| format!("cannot open the database {}: {error}", path.display()))
}

/// Opens the database at `path` for serving: one connection, with foreign keys on, that
/// every request takes in turn. SQLite has one writer at a time, so a second connection
/// would only wait for the first or fail as busy.
pub async fn pool(path: &Path) -> Result<SqlitePool, String> {
    SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options(path))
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

/// Takes the lock on the file next to the database at `path` (its name with `.lock`
/// added), so a second copy of the server on the same data is refused. The lock lasts
/// as long as the returned file is open, and the operating system releases it when the
/// process ends, however it ends.
pub fn lock(path: &Path) -> Result<File, String> {
    let lock_path = beside(path, ".lock");
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .map_err(|error| format!("cannot open the lock file {}: {error}", lock_path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(format!(
            "another iof-server is using {}: {} is locked",
            path.display(),
            lock_path.display()
        )),
        Err(TryLockError::Error(error)) => {
            Err(format!("cannot lock {}: {error}", lock_path.display()))
        }
    }
}

/// Writes a consistent copy of the database at `path` to `target`, using SQLite's
/// `VACUUM INTO`. It needs no lock, so it runs while the server serves. It refuses a
/// `target` that already holds data, and does not create a database that is not there.
pub async fn backup(path: &Path, target: &Path) -> Result<(), String> {
    let failed = |error: &dyn std::fmt::Display| {
        format!(
            "cannot back up {} to {}: {error}",
            path.display(),
            target.display()
        )
    };
    let target_text = target
        .to_str()
        .ok_or_else(|| failed(&"the path is not UTF-8"))?;
    let options = SqliteConnectOptions::new().filename(path).read_only(true);
    let mut connection = SqliteConnection::connect_with(&options)
        .await
        .map_err(|error| format!("cannot open the database {}: {error}", path.display()))?;
    sqlx::query("VACUUM INTO ?")
        .bind(target_text)
        .execute(&mut connection)
        .await
        .map_err(|error| failed(&error))?;
    connection.close().await.map_err(|error| failed(&error))
}

/// Puts the backup at `backup` in place of the database at `path`. The caller holds the
/// lock, so no server is using the database.
///
/// It refuses while a `-journal` or `-wal` file is left beside the database by a server
/// that stopped during a write: SQLite would roll those pages into the restored file and
/// damage it. The backup is copied beside the database, checked, and renamed over it, so
/// the database is either the old file or the whole backup. The check is on the copy, so
/// what is checked is what goes in place: it must be an SQLite file that passes
/// `PRAGMA quick_check` and holds IoF's migration record. Anything else, such as the
/// configuration file or a cut-short download, is refused and the database is untouched.
pub async fn restore(path: &Path, backup: &Path) -> Result<(), String> {
    for suffix in ["-journal", "-wal"] {
        let side = beside(path, suffix);
        if side.exists() {
            return Err(format!(
                "cannot restore over {}: {} is left from a server that stopped during a \
                 write. Run iof-server migrate once to roll it back, then restore",
                path.display(),
                side.display()
            ));
        }
    }
    let failed = |error: &dyn std::fmt::Display| {
        format!(
            "cannot restore {} over {}: {error}",
            backup.display(),
            path.display()
        )
    };
    let staged = beside(path, ".restoring");
    let result = match std::fs::copy(backup, &staged) {
        Err(error) => Err(failed(&error)),
        Ok(_) => match is_iof_database(&staged).await {
            Err(reason) => Err(failed(&format_args!(
                "it is not a backup of an IoF database ({reason})"
            ))),
            Ok(()) => std::fs::rename(&staged, path).map_err(|error| failed(&error)),
        },
    };
    if result.is_err() {
        let _ = std::fs::remove_file(&staged);
    }
    result
}

/// Whether the file at `path` is a whole SQLite database whose migration record holds
/// IoF's first migration, with the same checksum.
/// The reason it is not is a phrase for the operator.
async fn is_iof_database(path: &Path) -> Result<(), String> {
    let reason = |error: sqlx::Error| match error.as_database_error() {
        Some(error) => error.message().to_owned(),
        None => error.to_string(),
    };
    let options = SqliteConnectOptions::new().filename(path).read_only(true);
    let mut connection = SqliteConnection::connect_with(&options)
        .await
        .map_err(reason)?;
    let checked: Result<(), String> = async {
        let problems: Vec<String> = sqlx::query_scalar("PRAGMA quick_check")
            .fetch_all(&mut connection)
            .await
            .map_err(reason)?;
        if problems != ["ok"] {
            return Err(problems.join("; "));
        }
        let table: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM sqlite_schema WHERE type = 'table' AND name = '_sqlx_migrations'",
        )
        .fetch_one(&mut connection)
        .await
        .map_err(reason)?;
        let no_migrations = || "it has no IoF migrations".to_owned();
        if table == 0 {
            return Err(no_migrations());
        }
        // Any program built with sqlx has this table, so the record must hold IoF's
        // first migration, with the checksum of IoF's own file.
        let first = sqlx::migrate!()
            .iter()
            .next()
            .expect("IoF has at least one migration");
        let checksum: Option<Vec<u8>> =
            sqlx::query_scalar("SELECT checksum FROM _sqlx_migrations WHERE version = ?")
                .bind(first.version)
                .fetch_optional(&mut connection)
                .await
                .map_err(reason)?;
        if checksum.as_deref() != Some(&*first.checksum) {
            return Err(no_migrations());
        }
        Ok(())
    }
    .await;
    let _ = connection.close().await;
    checked
}

/// The path of the file beside the database at `path`: its name with `suffix` added.
fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}
