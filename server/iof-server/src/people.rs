//! People who sign in to the web UI (IOF-163, IOF-164), their sessions, and sign-ins under
//! way. See "Sign-in" in `design/ui/v1.md`.
//!
//! A person is known by the issuer and subject of their ID token. A person with a live
//! session is a caller like an operator key, with a role and groups, so the operator API
//! checks them the same way. Session tokens are returned once and only their SHA-256
//! fingerprints are stored, as with keys.

use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::{Connection, SqliteConnection};

use crate::config::Mapping;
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
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// No person has this ID.
    NotFound(i64),
    /// The access refused, as a key's would be.
    Access(keys::Error),
    Database(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NotFound(id) => write!(f, "no person has the ID {id}"),
            Error::Access(error) => error.fmt(f),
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

/// The access the first entry of `map` whose provider group the person is in gives, or
/// none when no entry matches.
fn mapped<'a>(map: &'a [Mapping], identity: &Identity) -> Option<&'a Mapping> {
    map.iter()
        .find(|entry| identity.groups.contains(&entry.provider_group))
}

/// The role, groups and flag limit as the people table stores them. The configuration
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
/// gives them one. A person whose access comes from the provider gets it again from
/// `map` at each sign-in. Teams linked to a provider group take the person in or let them
/// go. `now` is Unix milliseconds.
pub async fn sign_in(
    connection: &mut SqliteConnection,
    issuer: &str,
    identity: &Identity,
    map: &[Mapping],
    now: i64,
) -> Result<i64, Error> {
    let (role, groups, own_flags) = stored(mapped(map, identity));
    let from = if map.is_empty() { "iof" } else { "provider" };
    let mut transaction = connection.begin().await.map_err(database)?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO people (issuer, subject, name, role, groups, own_flags, access_from,
                             first_sign_in, last_sign_in)
         VALUES (?1, ?2, ?3, CASE WHEN ?6 = 'provider' THEN ?4 END,
                 CASE WHEN ?6 = 'provider' THEN ?5 END,
                 CASE WHEN ?6 = 'provider' THEN ?8 ELSE 0 END, ?6, ?7, ?7)
         ON CONFLICT (issuer, subject) DO UPDATE SET
             name = excluded.name,
             last_sign_in = excluded.last_sign_in,
             role = CASE WHEN people.access_from = 'provider' THEN ?4 ELSE people.role END,
             groups = CASE WHEN people.access_from = 'provider' THEN ?5 ELSE people.groups END,
             own_flags = CASE WHEN people.access_from = 'provider' THEN ?8
                              ELSE people.own_flags END
         RETURNING id",
    )
    .bind(issuer)
    .bind(&identity.subject)
    .bind(&identity.name)
    .bind(role)
    .bind(groups)
    .bind(from)
    .bind(now)
    .bind(own_flags)
    .fetch_one(&mut *transaction)
    .await
    .map_err(database)?;
    teams::sync_person(&mut transaction, id, &identity.groups)
        .await
        .map_err(database)?;
    transaction.commit().await.map_err(database)?;
    Ok(id)
}

/// Opens a session for the person until `expires_at`, in Unix milliseconds, and returns
/// its token.
pub async fn open_session(
    connection: &mut SqliteConnection,
    person: i64,
    expires_at: i64,
) -> Result<String, Error> {
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret)
        .map_err(|error| Error::Database(format!("cannot read random bytes: {error}")))?;
    let token = hex::encode(secret);
    sqlx::query("INSERT INTO sessions (fingerprint, person, expires_at) VALUES (?, ?, ?)")
        .bind(fingerprint(&token))
        .bind(person)
        .bind(expires_at)
        .execute(connection)
        .await
        .map_err(database)?;
    Ok(token)
}

/// The person whose session `token` is, while it has not expired. `now` is Unix
/// milliseconds. Expired sessions are deleted as they are met.
pub async fn session(
    connection: &mut SqliteConnection,
    token: &str,
    now: i64,
) -> Result<Option<Caller>, Error> {
    sqlx::query("DELETE FROM sessions WHERE expires_at <= ?")
        .bind(now)
        .execute(&mut *connection)
        .await
        .map_err(database)?;
    /// ID, name, role, groups and own flags.
    type Row = (i64, String, Option<String>, Option<String>, bool);
    let row: Option<Row> = sqlx::query_as(
        "SELECT people.id, people.name, people.role, people.groups, people.own_flags
         FROM sessions JOIN people ON people.id = sessions.person
         WHERE sessions.fingerprint = ?",
    )
    .bind(fingerprint(token))
    .fetch_optional(&mut *connection)
    .await
    .map_err(database)?;
    let Some((id, name, role, groups, own_flags)) = row else {
        return Ok(None);
    };
    let role = role.map(Role::from);
    let permissions = match &role {
        Some(role) => roles::permissions_of(connection, role)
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
        groups: groups.map(|text| keys::parse_groups(&text)),
        own_flags,
        holder: Holder::Person,
    }))
}

/// Ends the session `token`, if there is one.
pub async fn close_session(connection: &mut SqliteConnection, token: &str) -> Result<(), Error> {
    sqlx::query("DELETE FROM sessions WHERE fingerprint = ?")
        .bind(fingerprint(token))
        .execute(connection)
        .await
        .map_err(database)?;
    Ok(())
}

/// Records a sign-in sent to the provider, until `expires_at` in Unix milliseconds, and
/// deletes the sign-ins that expired by `now`, so abandoned ones cannot pile up.
pub async fn begin_sign_in(
    connection: &mut SqliteConnection,
    state: &str,
    nonce: &str,
    verifier: &str,
    expires_at: i64,
    now: i64,
) -> Result<(), Error> {
    let mut transaction = connection.begin().await.map_err(database)?;
    sqlx::query("DELETE FROM sign_ins WHERE expires_at <= ?")
        .bind(now)
        .execute(&mut *transaction)
        .await
        .map_err(database)?;
    sqlx::query("INSERT INTO sign_ins (state, nonce, verifier, expires_at) VALUES (?, ?, ?, ?)")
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
    connection: &mut SqliteConnection,
    state: &str,
    now: i64,
) -> Result<Option<(String, String)>, Error> {
    sqlx::query("DELETE FROM sign_ins WHERE expires_at <= ?")
        .bind(now)
        .execute(&mut *connection)
        .await
        .map_err(database)?;
    sqlx::query_as("DELETE FROM sign_ins WHERE state = ? RETURNING nonce, verifier")
        .bind(state)
        .fetch_optional(connection)
        .await
        .map_err(database)
}

/// Every person, ordered by ID.
pub async fn list(connection: &mut SqliteConnection) -> Result<Vec<Listed>, Error> {
    type Row = (
        i64,
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        bool,
        String,
        i64,
        i64,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, issuer, subject, name, role, groups, own_flags, access_from,
                first_sign_in, last_sign_in
         FROM people ORDER BY id",
    )
    .fetch_all(connection)
    .await
    .map_err(database)?;
    Ok(rows
        .into_iter()
        .map(
            |(id, issuer, subject, name, role, groups, own_flags, from, first, last)| Listed {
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
            },
        )
        .collect())
}

/// The groups the person with this ID reaches (`None` for every device), and whether they
/// change only their own flags.
pub async fn reach(
    connection: &mut SqliteConnection,
    id: i64,
) -> Result<(Option<Vec<String>>, bool), Error> {
    let row: Option<(Option<String>, bool)> =
        sqlx::query_as("SELECT groups, own_flags FROM people WHERE id = ?")
            .bind(id)
            .fetch_optional(connection)
            .await
            .map_err(database)?;
    let (groups, own_flags) = row.ok_or(Error::NotFound(id))?;
    Ok((groups.map(|text| keys::parse_groups(&text)), own_flags))
}

/// Sets the person's role and limits in IoF, so sign-in leaves them alone from now on.
pub async fn set_access(
    connection: &mut SqliteConnection,
    id: i64,
    access: &Access,
) -> Result<(), Error> {
    reach(connection, id).await?;
    keys::known(connection, &access.role)
        .await
        .map_err(Error::Access)?;
    let groups = keys::stored_groups(connection, access.groups.as_deref())
        .await
        .map_err(Error::Access)?;
    sqlx::query(
        "UPDATE people SET role = ?, groups = ?, own_flags = ?, access_from = 'iof' WHERE id = ?",
    )
    .bind(access.role.as_str())
    .bind(groups)
    .bind(access.own_flags)
    .bind(id)
    .execute(connection)
    .await
    .map_err(database)?;
    Ok(())
}
