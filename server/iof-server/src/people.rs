//! People who sign in to the web UI (IOF-163, IOF-164), their sessions, and sign-ins under
//! way. See "Sign-in" in `design/ui.md`.
//!
//! A person is known by the issuer and subject of their ID token. A person with a live
//! session is a caller like an operator key, with a role and groups, so the operator API
//! checks them the same way. Session tokens are returned once and only their SHA-256
//! fingerprints are stored, as with keys.

use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::{AnyConnection, Connection};

use crate::config::Mapping;
use crate::database::Bit;
use crate::keys::{self, Caller, Holder, Kind};
use crate::oidc::Identity;
use crate::roles::{self, Access, Role};
use crate::teams;

/// A person as an admin lists them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Listed {
    pub id: i64,
    pub issuer: String,
    pub subject: String,
    pub name: String,
    pub role: Option<Role>,
    pub groups: Option<Vec<String>>,
    pub own_flags: bool,
    /// `provider` when each sign-in sets the role and limits from the identity provider's
    /// groups, `iof` when an admin sets them.
    pub access_from: &'static str,
    pub first_sign_in: i64,
    pub last_sign_in: i64,
    /// Left out of the JSON for a person who does not manage the install.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub install_admin: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// No person has this ID.
    NotFound(i64),
    /// The access refused, as a key's would be.
    Access(keys::Error),
    /// The person manages the install, so no project's role of theirs can be set.
    InstallAdmin(i64),
    Database(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NotFound(id) => write!(f, "no person has the ID {id}"),
            Error::Access(error) => error.fmt(f),
            Error::InstallAdmin(id) => write!(
                f,
                "the person {id} is an install admin, who has the admin role in every project"
            ),
            Error::Database(message) => write!(f, "database error: {message}"),
        }
    }
}

fn database(error: sqlx::Error) -> Error {
    Error::Database(error.to_string())
}

fn fingerprint(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

/// The access the first entry of `map` for `project` whose provider group the person is in
/// gives, or none when no entry matches.
fn mapped<'a>(
    map: &'a [Mapping],
    identity: &Identity,
    project: &str,
    default: &str,
) -> Option<&'a Mapping> {
    map.iter().find(|entry| {
        entry.project_or(default) == project && identity.groups.contains(&entry.provider_group)
    })
}

/// The role, groups and flag limit as the person_access table stores them. The configuration
/// can name a role that does not exist; it is stored, and grants nothing until it does.
fn stored(access: Option<&Mapping>) -> (Option<String>, Option<String>, bool) {
    match access {
        None => (None, None, false),
        Some(entry) => {
            let groups = entry.groups.as_ref().map(|groups| {
                let mut groups = groups.clone();
                groups.sort();
                groups.dedup();
                serde_json::to_string(&groups).expect("names are JSON")
            });
            (
                Some(entry.role.as_str().to_owned()),
                groups,
                entry.own_flags,
            )
        }
    }
}

/// Records a sign-in and returns the person's ID. A new person takes their access from
/// the provider when `map` has entries, and otherwise starts with no role until an admin
/// gives them one. In each project where a person's access comes from the provider, they
/// get it again from `map` at each sign-in. Teams linked to a provider group take the
/// person in or let them go. `now` is Unix milliseconds.
pub async fn sign_in(
    connection: &mut AnyConnection,
    issuer: &str,
    identity: &Identity,
    map: &[Mapping],
    now: i64,
) -> Result<i64, Error> {
    let from = if map.is_empty() { "iof" } else { "provider" };
    let mut transaction = connection.begin().await.map_err(database)?;
    let (id, from): (i64, String) = sqlx::query_as(
        "INSERT INTO people (issuer, subject, name, access_from, first_sign_in, last_sign_in)
         VALUES ($1, $2, $3, $4, $5, $5)
         ON CONFLICT (issuer, subject) DO UPDATE SET
             name = excluded.name,
             last_sign_in = excluded.last_sign_in
         RETURNING id, access_from",
    )
    .bind(issuer)
    .bind(&identity.subject)
    .bind(&identity.name)
    .bind(from)
    .bind(now)
    .fetch_one(&mut *transaction)
    .await
    .map_err(database)?;
    // The projects the provider may speak for: those the map names, and those where it
    // gave the person access before, which it takes back once no entry matches.
    let given: Vec<(String, String)> =
        sqlx::query_as("SELECT project, access_from FROM person_access WHERE person = $1")
            .bind(id)
            .fetch_all(&mut *transaction)
            .await
            .map_err(database)?;
    let default = crate::projects::default_name(&mut transaction)
        .await
        .map_err(database)?;
    let mut projects: Vec<&str> = map.iter().map(|entry| entry.project_or(&default)).collect();
    projects.extend(given.iter().map(|(project, _)| project.as_str()));
    projects.sort_unstable();
    projects.dedup();
    for project in projects {
        // Who set the person's access is each project's own. With none there yet it is the
        // provider's, except in the default project, where a person first seen with no map
        // is IoF's to set.
        let set_by = match given.iter().find(|(own, _)| own == project) {
            Some((_, from)) => from.as_str(),
            None if project == default => from.as_str(),
            None => "provider",
        };
        if set_by != "provider" {
            continue;
        }
        let (role, groups, own_flags) = stored(mapped(map, identity, project, &default));
        sqlx::query(
            "INSERT INTO person_access (person, project, role, groups, own_flags, access_from)
             VALUES ($1, $2, $3, $4, $5, 'provider')
             ON CONFLICT (person, project) DO UPDATE SET
                 role = excluded.role, groups = excluded.groups, own_flags = excluded.own_flags",
        )
        .bind(id)
        .bind(project)
        .bind(role)
        .bind(groups)
        .bind(i64::from(own_flags))
        .execute(&mut *transaction)
        .await
        .map_err(database)?;
    }
    teams::sync_person(&mut transaction, id, &identity.groups)
        .await
        .map_err(database)?;
    transaction.commit().await.map_err(database)?;
    Ok(id)
}

/// Opens a session for the person until `expires_at`, in Unix milliseconds, and returns
/// its token.
pub async fn open_session(
    connection: &mut AnyConnection,
    person: i64,
    expires_at: i64,
) -> Result<String, Error> {
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret)
        .map_err(|error| Error::Database(format!("cannot read random bytes: {error}")))?;
    let token = hex::encode(secret);
    sqlx::query("INSERT INTO sessions (fingerprint, person, expires_at) VALUES ($1, $2, $3)")
        .bind(fingerprint(&token))
        .bind(person)
        .bind(expires_at)
        .execute(connection)
        .await
        .map_err(database)?;
    Ok(token)
}

/// The person whose session `token` is, as they stand in the default project. See
/// [`session_in`].
pub async fn session(
    connection: &mut AnyConnection,
    token: &str,
    now: i64,
) -> Result<Option<Caller>, Error> {
    let project = crate::projects::default_name(connection)
        .await
        .map_err(database)?;
    session_in(connection, token, &project, now).await
}

/// The person whose session `token` is, while it has not expired, with the role and limits
/// they have in `project`. An install admin has the admin role there whatever it is. `now`
/// is Unix milliseconds. Expired sessions are deleted as they are met.
pub async fn session_in(
    connection: &mut AnyConnection,
    token: &str,
    project: &str,
    now: i64,
) -> Result<Option<Caller>, Error> {
    sqlx::query("DELETE FROM sessions WHERE expires_at <= $1")
        .bind(now)
        .execute(&mut *connection)
        .await
        .map_err(database)?;
    /// ID, name, install admin, role, groups and own flags.
    type Row = (
        i64,
        String,
        Bit,
        Option<String>,
        Option<String>,
        Option<Bit>,
    );
    let row: Option<Row> = sqlx::query_as(
        "SELECT p.id, p.name, p.install_admin, a.role, a.groups, a.own_flags
         FROM sessions s JOIN people p ON p.id = s.person
         LEFT JOIN person_access a ON a.person = p.id AND a.project = $2
             AND $2 IN (SELECT name FROM projects)
         WHERE s.fingerprint = $1",
    )
    .bind(fingerprint(token))
    .bind(project)
    .fetch_optional(&mut *connection)
    .await
    .map_err(database)?;
    let Some((id, name, Bit(install_admin), role, groups, own_flags)) = row else {
        return Ok(None);
    };
    let (role, groups, own_flags) = if install_admin {
        (Some(Role::Admin), None, false)
    } else {
        (
            role.map(Role::from),
            groups.map(|text| keys::parse_groups(&text)),
            own_flags.is_some_and(bool::from),
        )
    };
    let permissions = match &role {
        Some(role) => roles::permissions_of(connection, project, role)
            .await
            .map_err(database)?,
        None => None,
    };
    Ok(Some(Caller {
        id,
        name,
        kind: Kind::Operator,
        role,
        permissions,
        groups,
        own_flags,
        holder: Holder::Person,
        project: project.to_owned(),
        install_admin,
    }))
}

/// Ends the session `token`, if there is one.
pub async fn close_session(connection: &mut AnyConnection, token: &str) -> Result<(), Error> {
    sqlx::query("DELETE FROM sessions WHERE fingerprint = $1")
        .bind(fingerprint(token))
        .execute(connection)
        .await
        .map_err(database)?;
    Ok(())
}

/// Records a sign-in sent to the provider, until `expires_at` in Unix milliseconds, and
/// deletes the sign-ins that expired by `now`, so abandoned ones cannot pile up.
pub async fn begin_sign_in(
    connection: &mut AnyConnection,
    state: &str,
    nonce: &str,
    verifier: &str,
    expires_at: i64,
    now: i64,
) -> Result<(), Error> {
    let mut transaction = connection.begin().await.map_err(database)?;
    sqlx::query("DELETE FROM sign_ins WHERE expires_at <= $1")
        .bind(now)
        .execute(&mut *transaction)
        .await
        .map_err(database)?;
    sqlx::query(
        "INSERT INTO sign_ins (state, nonce, verifier, expires_at) VALUES ($1, $2, $3, $4)",
    )
    .bind(state)
    .bind(nonce)
    .bind(verifier)
    .bind(expires_at)
    .execute(&mut *transaction)
    .await
    .map_err(database)?;
    transaction.commit().await.map_err(database)?;
    Ok(())
}

/// Takes the sign-in with this state, so it can be finished only once, and returns its
/// nonce and verifier, or `None` when there is none or it has expired. `now` is Unix
/// milliseconds; expired sign-ins are deleted as they are met.
pub async fn take_sign_in(
    connection: &mut AnyConnection,
    state: &str,
    now: i64,
) -> Result<Option<(String, String)>, Error> {
    sqlx::query("DELETE FROM sign_ins WHERE expires_at <= $1")
        .bind(now)
        .execute(&mut *connection)
        .await
        .map_err(database)?;
    sqlx::query_as("DELETE FROM sign_ins WHERE state = $1 RETURNING nonce, verifier")
        .bind(state)
        .fetch_optional(connection)
        .await
        .map_err(database)
}

/// Every person, ordered by ID, with the role and limits each has in `project`. An install
/// admin has the admin role there, with no limits.
pub async fn list(connection: &mut AnyConnection, project: &str) -> Result<Vec<Listed>, Error> {
    type Row = (
        i64,
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        Bit,
        String,
        i64,
        i64,
        Bit,
    );
    let default = crate::projects::default_name(&mut *connection)
        .await
        .map_err(database)?;
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT p.id, p.issuer, p.subject, p.name, a.role, a.groups, coalesce(a.own_flags, 0),
                coalesce(a.access_from, CASE WHEN $1 = $2 THEN p.access_from ELSE 'provider' END),
                p.first_sign_in, p.last_sign_in, p.install_admin
         FROM people p LEFT JOIN person_access a ON a.person = p.id AND a.project = $1
         ORDER BY p.id",
    )
    .bind(project)
    .bind(&default)
    .fetch_all(connection)
    .await
    .map_err(database)?;
    Ok(rows
        .into_iter()
        .map(
            |(id, issuer, subject, name, role, groups, own_flags, from, first, last, install)| {
                let (own_flags, install) = (bool::from(own_flags), bool::from(install));
                let (role, groups, own_flags) = if install {
                    (Some(Role::Admin.as_str().to_owned()), None, false)
                } else {
                    (role, groups, own_flags)
                };
                Listed {
                    id,
                    issuer,
                    subject,
                    name,
                    role: role.map(Role::from),
                    groups: groups.map(|text| keys::parse_groups(&text)),
                    own_flags,
                    access_from: if from == "provider" {
                        "provider"
                    } else {
                        "iof"
                    },
                    first_sign_in: first,
                    last_sign_in: last,
                    install_admin: install,
                }
            },
        )
        .collect())
}

/// The groups the person with this ID reaches in `project` (`None` for every device), and
/// whether they change only their own flags there.
pub async fn reach(
    connection: &mut AnyConnection,
    project: &str,
    id: i64,
) -> Result<(Option<Vec<String>>, bool), Error> {
    let row: Option<(Option<String>, Bit)> = sqlx::query_as(
        "SELECT a.groups, coalesce(a.own_flags, 0)
         FROM people p LEFT JOIN person_access a ON a.person = p.id AND a.project = $1
         WHERE p.id = $2",
    )
    .bind(project)
    .bind(id)
    .fetch_optional(connection)
    .await
    .map_err(database)?;
    let (groups, own_flags) = row.ok_or(Error::NotFound(id))?;
    Ok((groups.map(|text| keys::parse_groups(&text)), own_flags.0))
}

/// Sets the person's role and limits in `project`, so sign-in leaves them alone there from
/// now on.
pub async fn set_access(
    connection: &mut AnyConnection,
    project: &str,
    id: i64,
    access: &Access,
) -> Result<(), Error> {
    reach(connection, project, id).await?;
    let Bit(install_admin) = sqlx::query_scalar("SELECT install_admin FROM people WHERE id = $1")
        .bind(id)
        .fetch_one(&mut *connection)
        .await
        .map_err(database)?;
    if install_admin {
        return Err(Error::InstallAdmin(id));
    }
    keys::known(connection, project, &access.role)
        .await
        .map_err(Error::Access)?;
    let groups = keys::stored_groups(connection, project, access.groups.as_deref())
        .await
        .map_err(Error::Access)?;
    sqlx::query(
        "INSERT INTO person_access (person, project, role, groups, own_flags, access_from)
         VALUES ($1, $2, $3, $4, $5, 'iof')
         ON CONFLICT (person, project) DO UPDATE SET role = excluded.role,
             groups = excluded.groups, own_flags = excluded.own_flags, access_from = 'iof'",
    )
    .bind(id)
    .bind(project)
    .bind(access.role.as_str())
    .bind(groups)
    .bind(i64::from(access.own_flags))
    .execute(connection)
    .await
    .map_err(database)?;
    Ok(())
}

/// Makes the person an install admin, or no longer one (IOF-239).
pub async fn set_install_admin(
    connection: &mut AnyConnection,
    id: i64,
    install_admin: bool,
) -> Result<(), Error> {
    let found = sqlx::query("UPDATE people SET install_admin = $1 WHERE id = $2")
        .bind(i64::from(install_admin))
        .bind(id)
        .execute(connection)
        .await
        .map_err(database)?;
    if found.rows_affected() == 0 {
        return Err(Error::NotFound(id));
    }
    Ok(())
}
