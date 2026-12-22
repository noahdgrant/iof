//! People who sign in to the web UI (IOF-163, IOF-164), their sessions, and sign-ins under
//! way. See "Sign-in" in `design/ui.md`.
//!
//! A person is known by the issuer and subject of their ID token. A person with a live
//! session is a caller like an operator key, with a role in each project, so the operator
//! API checks them the same way. Session tokens are returned once and only their SHA-256
//! fingerprints are stored, as with keys.

use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::AnyConnection;

use crate::config::Mapping;
use crate::database::{
    Bit, Pool, Turn, for_no_key_update, is_deadlock, is_out_of_time, is_postgres,
};
use crate::keys::{Caller, Holder, Kind};
use crate::oidc::Identity;
use crate::roles::Role;
use crate::teams;

/// A person as an admin lists them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Listed {
    pub id: i64,
    pub issuer: String,
    pub subject: String,
    pub name: String,
    pub role: Option<Role>,
    /// `provider` when each sign-in sets the role from the identity provider's groups,
    /// `iof` when a project admin sets it.
    pub access_from: &'static str,
    pub first_sign_in: i64,
    pub last_sign_in: i64,
    /// Left out of the JSON for a person who does not manage the server.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub system_admin: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// No person has this ID.
    NotFound(i64),
    /// The person manages the server, so no project's role of theirs can be set.
    SystemAdmin(i64),
    Database(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NotFound(id) => write!(f, "no person has the ID {id}"),
            Error::SystemAdmin(id) => write!(
                f,
                "the person {id} is a system admin, who is a project admin in every project"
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

/// What a sign-in gives: the person's ID, and the token of the session it opened for them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedIn {
    pub person: i64,
    pub token: String,
}

/// Records a sign-in at `now`, in Unix milliseconds, and opens a session for the person
/// until `session_ends`. A new person takes their access from the provider when `map` has
/// entries, and otherwise starts with no role until a project admin gives them one. In
/// each project where a person's access comes from the provider, they get it again from
/// `map` at each sign-in. Teams linked to a provider group take the person in or let them
/// go.
///
/// First the person's row and the session, in a transaction that holds no project's turn;
/// then each project in a transaction of its own, under that project's turn shared. A step
/// rolled back for a deadlock is tried again once. A project whose step runs out of time,
/// waiting for a lock or a statement, and every one after it, is skipped, with a line on
/// stderr: the person's access and teams there stay as they were until their next sign-in,
/// and the sign-in still succeeds, as its first step has committed. So does a project a
/// later sign-in of the person reaches first, which syncs it itself. Any other failure of
/// a step fails the sign-in.
pub async fn sign_in(
    pool: &Pool,
    issuer: &str,
    identity: &Identity,
    map: &[Mapping],
    now: i64,
    session_ends: i64,
) -> Result<SignedIn, Error> {
    let token = new_token()?;
    let (person, from, default, projects) =
        record_sign_in(pool, issuer, identity, map, now, &token, session_ends).await?;
    // Each project in the order of their names, in a transaction that shares its turn and
    // no other's, so a change of one project delays only its own step, and stops no
    // check-in of another. Every change of a project's teams or of a person's access in it
    // takes the project's turn alone, so none runs beside its step. An entry of the map for
    // a project not made yet grants its role once it is.
    let synced = Synced {
        person,
        identity,
        map,
        from: &from,
        default: &default,
        now,
    };
    for project in &projects {
        // A step PostgreSQL rolls back for a deadlock is tried again, once.
        let mut synced_now = sync(pool, &synced, project).await;
        if synced_now.as_ref().is_err_and(is_deadlock) {
            synced_now = sync(pool, &synced, project).await;
        }
        match synced_now {
            Ok(true) => {}
            Ok(false) => break,
            Err(error) if is_out_of_time(&error) => {
                eprintln!(
                    "iof-server: the sign-in of person {person} ran out of time in the \
                     project {project:?}, and left their access and teams there and in the \
                     projects after it as they were, to be synced at their next sign-in: \
                     {error}"
                );
                break;
            }
            Err(error) => return Err(database(error)),
        }
    }
    Ok(SignedIn { person, token })
}

/// What each project's step of a sign-in syncs.
struct Synced<'a> {
    person: i64,
    identity: &'a Identity,
    map: &'a [Mapping],
    /// Who sets the access of a person first seen in the default project.
    from: &'a str,
    default: &'a str,
    now: i64,
}

/// The first step of a sign-in: the person's row, which holds them against a second
/// sign-in of theirs until this commits, the expired sessions deleted and the session
/// opened, with no project's turn. Gives the person's ID, who first set their access, the
/// default project, and the projects to sync.
async fn record_sign_in(
    pool: &Pool,
    issuer: &str,
    identity: &Identity,
    map: &[Mapping],
    now: i64,
    token: &str,
    session_ends: i64,
) -> Result<(i64, String, String, Vec<String>), Error> {
    let from = if map.is_empty() { "iof" } else { "provider" };
    let mut transaction = pool.begin(Turn::Work).await.map_err(database)?;
    // A sign-in that commits after a later one of the same person leaves its name and time.
    let (id, from): (i64, String) = sqlx::query_as(
        "INSERT INTO people (issuer, subject, name, access_from, first_sign_in, last_sign_in)
         VALUES ($1, $2, $3, $4, $5, $5)
         ON CONFLICT (issuer, subject) DO UPDATE SET
             name = CASE WHEN excluded.last_sign_in >= people.last_sign_in
                 THEN excluded.name ELSE people.name END,
             last_sign_in = CASE WHEN excluded.last_sign_in >= people.last_sign_in
                 THEN excluded.last_sign_in ELSE people.last_sign_in END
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
    // Expired sessions are never served, and go here, with a write this makes anyway. On
    // PostgreSQL those another sign-in is deleting are left to it, so two sign-ins never
    // wait for each other's in a circle.
    let expired = if is_postgres(&transaction) {
        "DELETE FROM sessions WHERE fingerprint IN
             (SELECT fingerprint FROM sessions WHERE expires_at <= $1 FOR UPDATE SKIP LOCKED)"
    } else {
        "DELETE FROM sessions WHERE expires_at <= $1"
    };
    sqlx::query(expired)
        .bind(now)
        .execute(&mut *transaction)
        .await
        .map_err(database)?;
    insert_session(&mut transaction, token, id, session_ends).await?;
    let default = crate::projects::default_name(&mut transaction)
        .await
        .map_err(database)?;
    // The projects the provider may speak for: those the map names, and those where it
    // gave the person access before, which it takes back once no entry matches. And those
    // of the teams the person is in, or whose provider group they are in.
    let groups = serde_json::to_string(&identity.groups).expect("names are JSON");
    let mut projects: Vec<String> = sqlx::query_scalar(
        "SELECT project FROM person_access WHERE person = $1
         UNION SELECT t.project FROM teams t JOIN team_members m ON m.team_id = t.id
             WHERE m.kind = 'person' AND m.member_id = $1
         UNION SELECT project FROM teams
             WHERE provider_group IN (SELECT value FROM json_each($2))",
    )
    .bind(id)
    .bind(&groups)
    .fetch_all(&mut *transaction)
    .await
    .map_err(database)?;
    projects.extend(
        map.iter()
            .map(|entry| entry.project_or(&default).to_owned()),
    );
    projects.sort_unstable();
    projects.dedup();
    transaction.commit().await.map_err(database)?;
    Ok((id, from, default, projects))
}

/// One project's step of a sign-in: the person's access there and the members of its
/// teams. Gives `false`, writing nothing, when a later sign-in of the person has begun,
/// which syncs this project and the rest itself.
async fn sync(pool: &Pool, synced: &Synced<'_>, project: &str) -> Result<bool, sqlx::Error> {
    let Synced {
        person: id,
        identity,
        map,
        from,
        default,
        now,
    } = *synced;
    let mut transaction = pool.begin(Turn::Shared(project)).await?;
    // The person's row first, held to the end, so two sign-ins of the person sync one
    // project at a time, and the later one's access stands.
    let sql = format!(
        "SELECT last_sign_in FROM people WHERE id = $1{}",
        for_no_key_update(&transaction)
    );
    let last: Option<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_optional(&mut *transaction)
        .await?;
    if last.is_none_or(|last| last > now) {
        return Ok(false);
    }
    let given: Option<String> = sqlx::query_scalar(
        "SELECT access_from FROM person_access WHERE person = $1 AND project = $2",
    )
    .bind(id)
    .bind(project)
    .fetch_optional(&mut *transaction)
    .await?;
    // Who set the person's access is each project's own. With none there yet it is the
    // provider's, except in the default project, where a person first seen with no map
    // is IoF's to set.
    let set_by = match &given {
        Some(from) => from.as_str(),
        None if project == default => from,
        None => "provider",
    };
    let mapped_here = map.iter().any(|entry| entry.project_or(default) == project);
    if set_by == "provider" && (given.is_some() || mapped_here) {
        let role = mapped(map, identity, project, default).map(|entry| entry.role);
        sqlx::query(
            "INSERT INTO person_access (person, project, role, access_from)
             VALUES ($1, $2, $3, 'provider')
             ON CONFLICT (person, project) DO UPDATE SET role = excluded.role",
        )
        .bind(id)
        .bind(project)
        .bind(role.map(Role::as_str))
        .execute(&mut *transaction)
        .await?;
    }
    teams::sync_person(&mut transaction, id, &identity.groups, project).await?;
    transaction.commit().await?;
    Ok(true)
}

/// A session's token: 32 random bytes in hex.
fn new_token() -> Result<String, Error> {
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret)
        .map_err(|error| Error::Database(format!("cannot read random bytes: {error}")))?;
    Ok(hex::encode(secret))
}

async fn insert_session(
    connection: &mut AnyConnection,
    token: &str,
    person: i64,
    expires_at: i64,
) -> Result<(), Error> {
    sqlx::query("INSERT INTO sessions (fingerprint, person, expires_at) VALUES ($1, $2, $3)")
        .bind(fingerprint(token))
        .bind(person)
        .bind(expires_at)
        .execute(connection)
        .await
        .map(drop)
        .map_err(database)
}

/// Opens another session for the person until `expires_at`, in Unix milliseconds, and
/// returns its token. A sign-in opens one itself.
pub async fn open_session(pool: &Pool, person: i64, expires_at: i64) -> Result<String, Error> {
    let token = new_token()?;
    let mut transaction = pool.begin(Turn::Work).await.map_err(database)?;
    insert_session(&mut transaction, &token, person, expires_at).await?;
    transaction.commit().await.map_err(database)?;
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

/// The person whose session `token` is, while it has not expired, with the role they have
/// in `project`. A system admin is a project admin there whatever it is. `now`
/// is Unix milliseconds. It only reads: an expired session is passed over, and the next
/// sign-in deletes it.
pub async fn session_in(
    connection: &mut AnyConnection,
    token: &str,
    project: &str,
    now: i64,
) -> Result<Option<Caller>, Error> {
    /// ID, name, system admin and role.
    type Row = (i64, String, Bit, Option<String>);
    let row: Option<Row> = sqlx::query_as(
        "SELECT p.id, p.name, p.system_admin, a.role
         FROM sessions s JOIN people p ON p.id = s.person
         LEFT JOIN person_access a ON a.person = p.id AND a.project = $2
             AND $2 IN (SELECT name FROM projects)
         WHERE s.fingerprint = $1 AND s.expires_at > $3",
    )
    .bind(fingerprint(token))
    .bind(project)
    .bind(now)
    .fetch_optional(&mut *connection)
    .await
    .map_err(database)?;
    let Some((id, name, Bit(system_admin), role)) = row else {
        return Ok(None);
    };
    let role = if system_admin {
        Some(Role::ProjectAdmin)
    } else {
        role.as_deref().and_then(Role::named)
    };
    Ok(Some(Caller {
        id,
        name,
        kind: Kind::Operator,
        role,
        holder: Holder::Person,
        project: project.to_owned(),
        system_admin,
    }))
}

/// Ends the session `token`, if there is one.
pub async fn close_session(pool: &Pool, token: &str) -> Result<(), Error> {
    let mut transaction = pool.begin(Turn::Work).await.map_err(database)?;
    sqlx::query("DELETE FROM sessions WHERE fingerprint = $1")
        .bind(fingerprint(token))
        .execute(&mut *transaction)
        .await
        .map_err(database)?;
    transaction.commit().await.map_err(database)
}

/// Records a sign-in sent to the provider, until `expires_at` in Unix milliseconds, and
/// deletes the sign-ins that expired by `now`, so abandoned ones cannot pile up.
pub async fn begin_sign_in(
    pool: &Pool,
    state: &str,
    nonce: &str,
    verifier: &str,
    expires_at: i64,
    now: i64,
) -> Result<(), Error> {
    let mut transaction = pool.begin(Turn::Work).await.map_err(database)?;
    delete_expired_sign_ins(&mut transaction, now).await?;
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

/// Deletes the sign-ins expired at `now`. On PostgreSQL those another sign-in is deleting
/// are left to it, so two sign-ins never wait for each other's, nor in a circle.
async fn delete_expired_sign_ins(connection: &mut AnyConnection, now: i64) -> Result<(), Error> {
    let expired = if is_postgres(connection) {
        "DELETE FROM sign_ins WHERE state IN
             (SELECT state FROM sign_ins WHERE expires_at <= $1 FOR UPDATE SKIP LOCKED)"
    } else {
        "DELETE FROM sign_ins WHERE expires_at <= $1"
    };
    sqlx::query(expired)
        .bind(now)
        .execute(connection)
        .await
        .map(drop)
        .map_err(database)
}

/// Takes the sign-in with this state, so it can be finished only once, and returns its
/// nonce and verifier, or `None` when there is none or it has expired. `now` is Unix
/// milliseconds; expired sign-ins are deleted as they are met.
pub async fn take_sign_in(
    pool: &Pool,
    state: &str,
    now: i64,
) -> Result<Option<(String, String)>, Error> {
    let mut transaction = pool.begin(Turn::Work).await.map_err(database)?;
    delete_expired_sign_ins(&mut transaction, now).await?;
    let taken = sqlx::query_as("DELETE FROM sign_ins WHERE state = $1 RETURNING nonce, verifier")
        .bind(state)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(database)?;
    transaction.commit().await.map_err(database)?;
    Ok(taken)
}

/// Every person, ordered by ID, with the role each has in `project`. A system admin is a
/// project admin there.
pub async fn list(connection: &mut AnyConnection, project: &str) -> Result<Vec<Listed>, Error> {
    type Row = (
        i64,
        String,
        String,
        String,
        Option<String>,
        String,
        i64,
        i64,
        Bit,
    );
    let default = crate::projects::default_name(&mut *connection)
        .await
        .map_err(database)?;
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT p.id, p.issuer, p.subject, p.name, a.role,
                coalesce(a.access_from, CASE WHEN $1 = $2 THEN p.access_from ELSE 'provider' END),
                p.first_sign_in, p.last_sign_in, p.system_admin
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
            |(id, issuer, subject, name, role, from, first, last, system)| {
                let system = bool::from(system);
                let role = if system {
                    Some(Role::ProjectAdmin)
                } else {
                    role.as_deref().and_then(Role::named)
                };
                Listed {
                    id,
                    issuer,
                    subject,
                    name,
                    role,
                    access_from: if from == "provider" {
                        "provider"
                    } else {
                        "iof"
                    },
                    first_sign_in: first,
                    last_sign_in: last,
                    system_admin: system,
                }
            },
        )
        .collect())
}

/// Sets the person's role in `project`, so sign-in leaves it alone there from now on.
pub async fn set_access(
    connection: &mut AnyConnection,
    project: &str,
    id: i64,
    role: Role,
) -> Result<(), Error> {
    let system_admin: Option<Bit> =
        sqlx::query_scalar("SELECT system_admin FROM people WHERE id = $1")
            .bind(id)
            .fetch_optional(&mut *connection)
            .await
            .map_err(database)?;
    let Bit(system_admin) = system_admin.ok_or(Error::NotFound(id))?;
    if system_admin {
        return Err(Error::SystemAdmin(id));
    }
    sqlx::query(
        "INSERT INTO person_access (person, project, role, access_from)
         VALUES ($1, $2, $3, 'iof')
         ON CONFLICT (person, project) DO UPDATE SET role = excluded.role, access_from = 'iof'",
    )
    .bind(id)
    .bind(project)
    .bind(role.as_str())
    .execute(connection)
    .await
    .map_err(database)?;
    Ok(())
}

/// Makes the person a system admin, or no longer one (IOF-239).
pub async fn set_system_admin(
    connection: &mut AnyConnection,
    id: i64,
    system_admin: bool,
) -> Result<(), Error> {
    let found = sqlx::query("UPDATE people SET system_admin = $1 WHERE id = $2")
        .bind(i64::from(system_admin))
        .bind(id)
        .execute(connection)
        .await
        .map_err(database)?;
    if found.rows_affected() == 0 {
        return Err(Error::NotFound(id));
    }
    Ok(())
}
