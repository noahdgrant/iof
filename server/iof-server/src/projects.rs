//! Projects (IOF-186 to IOF-194): the independent products one install serves. Everything a
//! project owns names it in the database, and every read and change is made in one project.
//! See `design/projects/v1.md`.

use serde::Serialize;
use sqlx::SqliteConnection;

/// A project as the API lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Project {
    pub name: String,
    /// Unix milliseconds; 0 for the default project, which every install has.
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The name can't go in a header, a URL and a configuration file as written.
    BadName(String),
    NameInUse(String),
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
pub async fn exists(connection: &mut SqliteConnection, name: &str) -> Result<bool, sqlx::Error> {
    let found: Option<String> = sqlx::query_scalar("SELECT name FROM projects WHERE name = ?")
        .bind(name)
        .fetch_optional(connection)
        .await?;
    Ok(found.is_some())
}

/// Makes a project with nothing in it. `now` is Unix milliseconds.
pub async fn create(
    connection: &mut SqliteConnection,
    name: &str,
    now: i64,
) -> Result<Project, Error> {
    if !valid_name(name) {
        return Err(Error::BadName(name.to_owned()));
    }
    sqlx::query("INSERT INTO projects (name, created_at) VALUES (?, ?)")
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
    })
}

/// Every project, ordered by name.
pub async fn list(connection: &mut SqliteConnection) -> Result<Vec<Project>, sqlx::Error> {
    let rows: Vec<(String, i64)> =
        sqlx::query_as("SELECT name, created_at FROM projects ORDER BY name")
            .fetch_all(connection)
            .await?;
    Ok(rows
        .into_iter()
        .map(|(name, created_at)| Project { name, created_at })
        .collect())
}

/// The projects the person with this ID has a role in, ordered by name.
pub async fn of_person(
    connection: &mut SqliteConnection,
    person: i64,
) -> Result<Vec<Project>, sqlx::Error> {
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT p.name, p.created_at FROM projects p
         JOIN person_access a ON a.project = p.name
         WHERE a.person = ? AND a.role IS NOT NULL ORDER BY p.name",
    )
    .bind(person)
    .fetch_all(connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(name, created_at)| Project { name, created_at })
        .collect())
}
