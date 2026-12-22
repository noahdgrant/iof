//! Projects (IOF-186 to IOF-194): the independent products one install serves. Everything a
//! project owns names it in the database, and every read and change is made in one project.
//! See `design/projects.md`.

use serde::Serialize;
use sqlx::{AnyConnection, AssertSqlSafe};

use crate::database::Bit;

/// A project as the API lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Project {
    pub name: String,
    /// Unix milliseconds; 0 for the default project, which every install has.
    pub created_at: i64,
    /// Whether it is the default project, which a call that names none acts in. Only the
    /// default project carries the field.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub default: bool,
}

/// Each project's row, as `list` and `of_person` read it.
const COLUMNS: &str = "p.name, p.created_at, p.is_default";

fn listed(rows: Vec<(String, i64, Bit)>) -> Vec<Project> {
    rows.into_iter()
        .map(|(name, created_at, Bit(default))| Project {
            name,
            created_at,
            default,
        })
        .collect()
}

/// The name of the default project now: the one a call, key or page that names no project
/// acts in. The install records which project it is, so it may be renamed (IOF-386).
pub async fn default_name(connection: &mut AnyConnection) -> Result<String, sqlx::Error> {
    sqlx::query_scalar("SELECT name FROM projects WHERE is_default = 1")
        .fetch_one(connection)
        .await
}

/// Whether the project named `name` is the default one.
pub async fn is_default(connection: &mut AnyConnection, name: &str) -> Result<bool, sqlx::Error> {
    let found: Option<Bit> = sqlx::query_scalar("SELECT is_default FROM projects WHERE name = $1")
        .bind(name)
        .fetch_optional(connection)
        .await?;
    Ok(found.is_some_and(bool::from))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The name can't go in a header, a URL and a configuration file as written.
    BadName(String),
    NameInUse(String),
    NotFound(String),
    Database(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::BadName(name) => write!(
                f,
                "\"{name}\" cannot name a project: use ASCII letters, digits, \"-\" and \"_\""
            ),
            Error::NameInUse(name) => write!(f, "a project named \"{name}\" already exists"),
            Error::NotFound(name) => write!(f, "there is no project \"{name}\""),
            Error::Database(message) => write!(f, "database error: {message}"),
        }
    }
}

/// Whether `name` can name a project: not empty, and only ASCII letters, digits, `-` and
/// `_`, so it is the same text in a header, a URL, a TOML table and a shell.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// Whether a project has this name.
pub async fn exists(connection: &mut AnyConnection, name: &str) -> Result<bool, sqlx::Error> {
    let found: Option<String> = sqlx::query_scalar("SELECT name FROM projects WHERE name = $1")
        .bind(name)
        .fetch_optional(connection)
        .await?;
    Ok(found.is_some())
}

/// Makes a project with nothing in it. `now` is Unix milliseconds.
pub async fn create(
    connection: &mut AnyConnection,
    name: &str,
    now: i64,
) -> Result<Project, Error> {
    if !valid_name(name) {
        return Err(Error::BadName(name.to_owned()));
    }
    sqlx::query("INSERT INTO projects (name, created_at) VALUES ($1, $2)")
        .bind(name)
        .bind(now)
        .execute(connection)
        .await
        .map_err(|error| match error.as_database_error() {
            Some(e) if e.is_unique_violation() => Error::NameInUse(name.to_owned()),
            _ => Error::Database(error.to_string()),
        })?;
    Ok(Project {
        name: name.to_owned(),
        created_at: now,
        default: false,
    })
}

impl From<sqlx::Error> for Error {
    fn from(error: sqlx::Error) -> Self {
        Error::Database(error.to_string())
    }
}

/// Renames the project `from` to `to`, moving every row that names it, inside the caller's
/// transaction (IOF-386). The tables are those of the schema with a `project` column, so
/// one added later moves too, but for PostgreSQL's `signers`, which holds the signers each
/// copy's configuration names, and so the names the configuration gives. Each key's reference waits for the end of the transaction,
/// since a row and the rows that hang off it can't move in one statement. The default
/// project stays the default under its new name.
pub async fn rename(connection: &mut AnyConnection, from: &str, to: &str) -> Result<(), Error> {
    if !valid_name(to) {
        return Err(Error::BadName(to.to_owned()));
    }
    if !exists(connection, from).await? {
        return Err(Error::NotFound(from.to_owned()));
    }
    if exists(connection, to).await? {
        return Err(Error::NameInUse(to.to_owned()));
    }
    let sqlite = !crate::database::is_postgres(connection);
    let (defer, tables) = if sqlite {
        (
            "PRAGMA defer_foreign_keys = ON",
            "SELECT m.name FROM sqlite_master m JOIN pragma_table_info(m.name) c
             WHERE m.type = 'table' AND c.name = 'project' AND m.name <> 'signers'
             ORDER BY m.name",
        )
    } else {
        (
            "SET CONSTRAINTS ALL DEFERRED",
            "SELECT c.table_name::text FROM information_schema.columns c
             JOIN information_schema.tables t
               ON t.table_schema = c.table_schema AND t.table_name = c.table_name
             WHERE c.table_schema = current_schema() AND c.column_name = 'project'
               AND t.table_type = 'BASE TABLE' AND c.table_name <> 'signers'
             ORDER BY c.table_name",
        )
    };
    sqlx::query(defer).execute(&mut *connection).await?;
    let tables: Vec<String> = sqlx::query_scalar(tables)
        .fetch_all(&mut *connection)
        .await?;
    sqlx::query("UPDATE projects SET name = $1 WHERE name = $2")
        .bind(to)
        .bind(from)
        .execute(&mut *connection)
        .await?;
    for table in tables {
        // The names are the schema's own, quoted as identifiers.
        let table = table.replace('"', "\"\"");
        sqlx::query(AssertSqlSafe(format!(
            "UPDATE \"{table}\" SET project = $1 WHERE project = $2"
        )))
        .bind(to)
        .bind(from)
        .execute(&mut *connection)
        .await?;
    }
    Ok(())
}

/// Every project, ordered by name.
pub async fn list(connection: &mut AnyConnection) -> Result<Vec<Project>, sqlx::Error> {
    let rows = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM projects p ORDER BY p.name"
    )))
    .fetch_all(connection)
    .await?;
    Ok(listed(rows))
}

/// The projects the person with this ID has a role in, ordered by name.
pub async fn of_person(
    connection: &mut AnyConnection,
    person: i64,
) -> Result<Vec<Project>, sqlx::Error> {
    let rows = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM projects p
         JOIN person_access a ON a.project = p.name
         WHERE a.person = $1 AND a.role IS NOT NULL ORDER BY p.name"
    )))
    .bind(person)
    .fetch_all(connection)
    .await?;
    Ok(listed(rows))
}
