//! Copying every row between a SQLite file and a PostgreSQL database: the move from one
//! to the other, and the backup and restore of PostgreSQL. A backup is a SQLite file, so
//! it can be restored to either.

use std::fs::{File, OpenOptions};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

use sqlx::any::AnyRow;
use sqlx::{AnyConnection, AssertSqlSafe, Connection, Row, TypeInfo, ValueRef};

use super::{Location, is_iof_database, migrate_sqlite, open, postgres, reason, vacuum_into};

/// Every table that holds state, each after those it references.
const TABLES: &[&str] = &[
    "projects",
    "flag_templates",
    "flags",
    "deleted_flags",
    "flag_limits",
    "settings",
    "disabled_flags",
    "groups",
    "group_devices",
    "standing_exclusions",
    "devices",
    "device_flags",
    "retries",
    "device_sets",
    "frozen_flags",
    "frozen_devices",
    "loose_freezes",
    "loose_devices",
    "api_keys",
    "change_log",
    "change_log_flags",
    "install_log",
    "meta",
    "people",
    "person_access",
    "sessions",
    "sign_ins",
    "teams",
    "team_members",
    "flag_owners",
    "webhooks",
    "webhook_deliveries",
    "decision_hooks",
    "field_definitions",
    "device_fields",
    "flag_fields",
    "group_conditions",
    "plugins",
    "flag_attachments",
    "plugin_storage",
    "plugin_events",
    "plugin_timers",
    "plugin_maximum",
    "plugin_entries",
    "publishers",
];

/// The tables whose `id` the database numbers, and whether SQLite keeps the highest one
/// given, so that a removed row's ID is never given again.
const NUMBERED: &[(&str, bool)] = &[
    ("flag_limits", false),
    ("api_keys", false),
    ("publishers", false),
    ("change_log", false),
    ("install_log", false),
    ("people", false),
    ("teams", true),
    ("webhooks", true),
    ("webhook_deliveries", true),
    ("decision_hooks", true),
    ("plugins", true),
    ("plugin_events", true),
    ("plugin_timers", true),
];

fn failed(error: sqlx::Error) -> String {
    reason(error)
}

/// A SQLite database as a copy reads it: a private copy of the file, whole, with this
/// version's schema. The file it was made from is only read.
struct Staged {
    connection: AnyConnection,
    _directory: tempfile::TempDir,
}

/// A temporary directory only its owner can enter, for files that hold secrets.
fn private_directory() -> Result<tempfile::TempDir, String> {
    tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .map_err(|error| error.to_string())
}

async fn staged(source: &Path) -> Result<Staged, String> {
    let directory = private_directory()?;
    let copy = directory.path().join("iof.db");
    let not_iof = |why: &str| format!("it is not a backup of an IoF database ({why})");
    vacuum_into(source, &copy)
        .await
        .map_err(|why| not_iof(&why))?;
    is_iof_database(&copy).await.map_err(|why| not_iof(&why))?;
    migrate_sqlite(&copy).await?;
    Ok(Staged {
        connection: open(&copy).await?,
        _directory: directory,
    })
}

/// Moves an install from the SQLite file at `source` into the PostgreSQL database, which
/// must hold no install. The caller holds the file's lock, so nothing is writing to it.
pub async fn move_to_postgres(location: &Location, source: &Path) -> Result<(), String> {
    let Location::Postgres(url) = location else {
        return Err("the configuration chooses no PostgreSQL database to move to".to_owned());
    };
    let outcome = async {
        let from = staged(source).await?;
        into_postgres(url, from, false).await
    }
    .await;
    outcome.map_err(|why| format!("cannot move {} to PostgreSQL: {why}", source.display()))
}

/// Puts the backup at `backup` in place of what the database holds.
pub(super) async fn restore(url: &str, backup: &Path) -> Result<(), String> {
    let from = staged(backup).await?;
    into_postgres(url, from, true).await
}

/// Replaces what the database holds with what `from` does, in one transaction, with no
/// server serving it.
async fn into_postgres(url: &str, mut from: Staged, replace: bool) -> Result<(), String> {
    let mut guard = postgres::connect(url).await?;
    postgres::lock(&mut guard, postgres::JOINING).await?;
    if !postgres::try_lock(&mut guard, postgres::SERVING).await? {
        return Err("copies of iof-server are serving the database. Stop every copy first".into());
    }
    postgres::apply_migrations(&mut guard).await?;
    let mut to = open(Location::Postgres(url.to_owned())).await?;
    let mut transaction = to.begin().await.map_err(failed)?;
    if !replace && holds_an_install(&mut transaction).await? {
        return Err("the PostgreSQL database already holds an install".to_owned());
    }
    copy(&mut from.connection, &mut transaction).await?;
    for (table, kept) in NUMBERED {
        number_from(&mut from.connection, &mut transaction, table, *kept).await?;
    }
    let last = numbers_into_postgres(&mut from.connection, &mut transaction).await?;
    // The signing choice is the running install's, which the next copy to start records.
    sqlx::query("DELETE FROM signers")
        .execute(&mut *transaction)
        .await
        .map_err(failed)?;
    // What was copied in is the install's, so a copy has to share its plugin settings.
    sqlx::query(crate::plugins::HOLD_SETTINGS)
        .execute(&mut *transaction)
        .await
        .map_err(failed)?;
    // Last: a sequence is not rolled back with the transaction, so it is set only once
    // everything else is in.
    sqlx::query("SELECT setval('set_numbers', $1)")
        .bind(last)
        .execute(&mut *transaction)
        .await
        .map_err(failed)?;
    transaction.commit().await.map_err(failed)?;
    let _ = to.close().await;
    let _ = guard.close().await;
    Ok(())
}

async fn holds_an_install(connection: &mut AnyConnection) -> Result<bool, String> {
    let rows: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM api_keys) + (SELECT count(*) FROM devices)
             + (SELECT count(*) FROM flags) + (SELECT count(*) FROM groups)
             + (SELECT count(*) FROM change_log) + (SELECT count(*) FROM install_log)
             + (SELECT count(*) FROM people) + (SELECT count(*) FROM plugins)
             + (SELECT count(*) FROM projects WHERE is_default = 0)",
    )
    .fetch_one(connection)
    .await
    .map_err(failed)?;
    Ok(rows > 0)
}

/// Writes a copy of the database to a new SQLite file at `target`, as it was at one
/// moment. Nothing waits for it.
pub(super) async fn backup(url: &str, target: &Path) -> Result<(), String> {
    if std::fs::metadata(target).is_ok_and(|file| file.len() > 0) {
        return Err("output file already exists".to_owned());
    }
    let partial = super::beside(target, ".partial");
    let result = write_backup(url, &partial)
        .await
        .and_then(|()| std::fs::rename(&partial, target).map_err(|error| error.to_string()));
    if result.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    result
}

async fn write_backup(url: &str, path: &Path) -> Result<(), String> {
    // It holds secrets, so only its owner reads it.
    let file: File = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(|error| error.to_string())?;
    drop(file);
    migrate_sqlite(path).await?;
    let mut to = open(path).await?;
    let mut from = open(Location::Postgres(url.to_owned())).await?;
    let mut snapshot = from
        .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .await
        .map_err(failed)?;
    let mut transaction = to.begin().await.map_err(failed)?;
    copy(&mut snapshot, &mut transaction).await?;
    numbers_into_sqlite(&mut snapshot, &mut transaction).await?;
    for (table, kept) in NUMBERED {
        if !kept {
            continue;
        }
        let given: Option<i64> = sqlx::query_scalar(
            "SELECT pg_sequence_last_value(pg_get_serial_sequence($1, 'id')::regclass)",
        )
        .bind(*table)
        .fetch_one(&mut *snapshot)
        .await
        .map_err(failed)?;
        if let Some(given) = given {
            sqlx::query("DELETE FROM sqlite_sequence WHERE name = $1")
                .bind(*table)
                .execute(&mut *transaction)
                .await
                .map_err(failed)?;
            sqlx::query("INSERT INTO sqlite_sequence (name, seq) VALUES ($1, $2)")
                .bind(*table)
                .bind(given)
                .execute(&mut *transaction)
                .await
                .map_err(failed)?;
        }
    }
    transaction.commit().await.map_err(failed)?;
    to.close().await.map_err(failed)
}

/// Columns PostgreSQL alone has, which a backup leaves out: it keeps where set numbers stand
/// in a sequence, what a freeze made outdated by project, and when a loose freeze began
/// apart from its number (IOF-408).
const POSTGRES_ALONE: &[(&str, &str)] = &[
    ("loose_freezes", "began_at"),
    ("projects", "outdated_through"),
];

/// Makes `to` hold the rows `from` does, in every table, and no others. `meta` is left as
/// each backend's migrations made it, and where set numbers stand is copied apart.
async fn copy(from: &mut AnyConnection, to: &mut AnyConnection) -> Result<(), String> {
    let tables = || TABLES.iter().filter(|table| **table != "meta");
    for table in tables().rev() {
        sqlx::query(AssertSqlSafe(format!("DELETE FROM {table}")))
            .execute(&mut *to)
            .await
            .map_err(failed)?;
    }
    for table in tables() {
        let rows = sqlx::query(AssertSqlSafe(format!("SELECT * FROM {table}")))
            .fetch_all(&mut *from)
            .await
            .map_err(|error| format!("cannot read {table}: {}", reason(error)))?;
        for row in rows {
            insert(to, table, &row)
                .await
                .map_err(|why| format!("cannot write {table}: {why}"))?;
        }
    }
    Ok(())
}

/// How far ahead of the clock a backup's last set number may be, in milliseconds. A SQLite
/// server floors each number by the clock and runs ahead of it only by building more than
/// one set a millisecond, and a PostgreSQL install starts its sequence at the clock when it
/// is made and again at each move or restore, so 30 days ahead is billions of sets past it: a backup that far ahead holds a clock or a file
/// that went wrong. Restoring it would put every later number past it for good, as a device
/// takes only a higher number than the one it holds, so it is refused.
const AHEAD: i64 = 30 * 24 * 60 * 60 * 1000;

/// What a freeze made outdated in each project and when each loose freeze began, from
/// `from`, a SQLite file, put in the PostgreSQL database `to`, and the number its sequence
/// is to be set to: the greater of the backup's last number and the clock, so numbers keep
/// rising whatever the backup's age. A last number more than [`AHEAD`] of the clock is
/// refused.
///
/// A freeze that never took effect is taken to have begun at its number. A SQLite server
/// numbers it at least the time it began; one from a backup of PostgreSQL, whose numbers
/// come from its sequence, can be far earlier, so the freeze may be cleared at once, which
/// is harmless: with every copy stopped, nobody is writing it any more.
async fn numbers_into_postgres(
    from: &mut AnyConnection,
    to: &mut AnyConnection,
) -> Result<i64, String> {
    let (last, outdated): (i64, i64) =
        sqlx::query_as("SELECT last_set_number, outdated_through FROM meta")
            .fetch_one(&mut *from)
            .await
            .map_err(failed)?;
    let now = crate::api::system_time();
    if last > now.saturating_add(AHEAD) {
        return Err(format!(
            "its last set number, {last}, is more than 30 days of milliseconds ahead of this \
             machine's clock, {now}, and every later set would be numbered past it for good. \
             Check this machine's clock first and set it right if it is behind. If it is \
             right, the clock of the server the backup was taken from ran fast: restore an \
             earlier backup taken before it did, or wait until this clock passes {last}"
        ));
    }
    sqlx::query("UPDATE projects SET outdated_through = $1")
        .bind(outdated)
        .execute(&mut *to)
        .await
        .map_err(failed)?;
    sqlx::query("UPDATE loose_freezes SET began_at = number")
        .execute(&mut *to)
        .await
        .map_err(failed)?;
    Ok(last.max(now).max(1))
}

/// Where the set numbers of `from`, a PostgreSQL snapshot, stand, put in the SQLite file
/// `to`: its sequence's last number, and the most any project's freeze made outdated.
async fn numbers_into_sqlite(
    from: &mut AnyConnection,
    to: &mut AnyConnection,
) -> Result<(), String> {
    let (last, outdated): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT last_value FROM set_numbers),
             (SELECT coalesce(max(outdated_through), 0) FROM projects)",
    )
    .fetch_one(&mut *from)
    .await
    .map_err(failed)?;
    sqlx::query("UPDATE meta SET last_set_number = $1, outdated_through = $2")
        .bind(last)
        .bind(outdated)
        .execute(to)
        .await
        .map_err(failed)?;
    Ok(())
}

/// Inserts `row` into `table`, column by column. The table name is this program's own;
/// every value is bound.
async fn insert(to: &mut AnyConnection, table: &str, row: &AnyRow) -> Result<(), String> {
    enum Value {
        Number(i64),
        Text(String),
        Bytes(Vec<u8>),
    }
    let mut names = Vec::new();
    let mut places = Vec::new();
    let mut values = Vec::new();
    for (index, column) in row.columns().iter().enumerate() {
        use sqlx::Column;
        if POSTGRES_ALONE.contains(&(table, column.name())) {
            continue;
        }
        // The name is the source file's, so it is quoted: it is only ever read as a name.
        names.push(format!("\"{}\"", column.name().replace('"', "\"\"")));
        let raw = row.try_get_raw(index).map_err(failed)?;
        if raw.is_null() {
            // A bound null would need the column's type.
            places.push("NULL".to_owned());
            continue;
        }
        let value = match raw.type_info().name() {
            "TEXT" => Value::Text(row.try_get(index).map_err(failed)?),
            "BLOB" => Value::Bytes(row.try_get(index).map_err(failed)?),
            _ => Value::Number(row.try_get(index).map_err(failed)?),
        };
        values.push(value);
        places.push(format!("${}", values.len()));
    }
    let statement = format!(
        "INSERT INTO {table} ({}) VALUES ({})",
        names.join(", "),
        places.join(", ")
    );
    let mut query = sqlx::query(AssertSqlSafe(statement));
    for value in values {
        query = match value {
            Value::Number(value) => query.bind(value),
            Value::Text(value) => query.bind(value),
            Value::Bytes(value) => query.bind(value),
        };
    }
    query.execute(to).await.map(drop).map_err(failed)
}

/// Makes PostgreSQL number the table's next row after every ID the SQLite file has given.
async fn number_from(
    from: &mut AnyConnection,
    to: &mut AnyConnection,
    table: &str,
    kept: bool,
) -> Result<(), String> {
    let mut highest: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT coalesce(max(id), 0) FROM {table}"
    )))
    .fetch_one(&mut *from)
    .await
    .map_err(failed)?;
    if kept {
        let given: Option<i64> =
            sqlx::query_scalar("SELECT seq FROM sqlite_sequence WHERE name = $1")
                .bind(table)
                .fetch_optional(&mut *from)
                .await
                .map_err(failed)?;
        highest = highest.max(given.unwrap_or(0));
    }
    // A sequence cannot be set to 0: it starts again, giving 1 next.
    sqlx::query(
        "SELECT setval(pg_get_serial_sequence($1, 'id'),
             CASE WHEN $2 > 0 THEN $2 ELSE 1 END, $2 > 0)",
    )
    .bind(table)
    .bind(highest)
    .execute(to)
    .await
    .map(drop)
    .map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The staged copy holds every secret the install has.
    #[tokio::test]
    async fn only_its_owner_can_reach_a_staged_copy() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("iof.db");
        migrate_sqlite(&path).await.unwrap();

        let staged = staged(&path).await.unwrap();

        let mode = std::fs::metadata(staged._directory.path())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    #[tokio::test]
    async fn every_table_of_the_schema_is_copied_and_every_numbered_one_is_numbered() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("iof.db");
        migrate_sqlite(&path).await.unwrap();
        let mut connection = open(&path).await.unwrap();

        let mut tables: Vec<String> = sqlx::query_scalar(
            "SELECT name FROM sqlite_schema WHERE type = 'table'
                 AND name NOT LIKE 'sqlite_%' AND name <> '_sqlx_migrations'",
        )
        .fetch_all(&mut connection)
        .await
        .unwrap();
        tables.sort();
        let mut copied: Vec<&str> = TABLES.to_vec();
        copied.sort();
        let kept: Vec<String> = sqlx::query_scalar(
            "SELECT name FROM sqlite_schema WHERE sql LIKE '%AUTOINCREMENT%' ORDER BY name",
        )
        .fetch_all(&mut connection)
        .await
        .unwrap();
        let mut listed: Vec<&str> = NUMBERED
            .iter()
            .filter(|(_, kept)| *kept)
            .map(|n| n.0)
            .collect();
        listed.sort();

        assert_eq!(tables, copied);
        assert_eq!(kept, listed);
    }
}
