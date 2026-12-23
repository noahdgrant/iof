//! Operator and connector keys (IOF-40, IOF-41, IOF-68, IOF-73, IOF-120).
//!
//! A key is a random token whose prefix names its kind. It is returned once, when it is
//! created, and only its SHA-256 fingerprint is stored. A request presents the token and
//! the kind of key the action needs; anything else is refused. An operator key has a role
//! in its project (`design/roles.md`); a connector key has none.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use sha2::{Digest, Sha256};
use sqlx::AnyConnection;

use crate::database::{Bit, Pool, Turn};
use crate::roles::Role;

/// Who a key belongs to, and so what it may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A person. Every operator action needs this kind.
    Operator,
    /// A connector. It reaches only the check-in call.
    Connector,
}

impl Kind {
    /// The kind's name, as the keys table, the API and the change log spell it.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Kind::Operator => "operator",
            Kind::Connector => "connector",
        }
    }

    fn prefix(self) -> &'static str {
        match self {
            Kind::Operator => "iof_operator_",
            Kind::Connector => "iof_connector_",
        }
    }
}

/// Whether a caller holds a key, is a person signed in to the web UI or is a plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holder {
    Key,
    Person,
    Plugin,
}

impl Holder {
    /// The holder's name, as the change log's `by_kind` spells it.
    pub fn as_str(self) -> &'static str {
        match self {
            Holder::Key => "key",
            Holder::Person => "person",
            Holder::Plugin => "plugin",
        }
    }
}

/// The name of the project an install has from the start, its default project. A request
/// that names no project acts in the default project, so an install with one product never
/// names one (IOF-191). The install records which project is the default, which keeps that
/// place when renamed: [`crate::projects::default_name`] says what it is called now.
pub const DEFAULT_PROJECT: &str = "default";

/// The holder of a key that was accepted, a person with a live session or a plugin that is
/// on, as it stands in one project. `id` is the key's, person's or plugin's ID, as `holder`
/// says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    pub id: i64,
    pub name: String,
    pub kind: Kind,
    /// `None` for a connector key and for a person no one has given a role.
    pub role: Option<Role>,
    pub holder: Holder,
    /// The project the caller acts in. Its role is the one it has there, and nothing it
    /// does reaches another (IOF-187).
    pub project: String,
    /// Whether the caller manages the server (IOF-239). It is then a project admin in every
    /// project (IOF-231).
    pub system_admin: bool,
}

impl Caller {
    /// The caller as a refusal names it: `the key "bob"` or `the person "Ann"`.
    pub fn called(&self) -> String {
        format!("the {} \"{}\"", self.holder.as_str(), self.name)
    }

    /// Whether the caller changes only the flags it owns: an editor does.
    pub fn own_flags(&self) -> bool {
        self.role.is_some_and(Role::own_flags)
    }

    /// Whether the caller is the key with this ID.
    pub fn is_key(&self, id: i64) -> bool {
        self.holder == Holder::Key && self.id == id
    }
}

/// A key as an admin lists it. The token is never stored, so it is not here.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Listed {
    pub id: i64,
    pub name: String,
    pub kind: &'static str,
    pub role: Option<Role>,
    pub created_by: String,
    pub created_at: i64,
    pub revoked_at: Option<i64>,
    /// When the key last made a call, to the minute, or `None` before its first.
    pub last_used_at: Option<i64>,
    /// Left out of the JSON for a key of one project.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub system_admin: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The key is missing, unknown or revoked. The three are not told apart, so a caller
    /// cannot learn which keys once existed.
    Refused,
    /// The key is valid but of the other kind.
    WrongKind,
    /// A key that is not revoked already has this name.
    NameInUse(String),
    EmptyName,
    /// An operator key is made without a role.
    RoleNeeded,
    /// A connector key is given a role, or its access is changed.
    ConnectorAccess,
    /// No key has this ID.
    NotFound(i64),
    /// A key of one project is used to reach another, named here with the key's own.
    OtherProject {
        asked: String,
        name: String,
        home: String,
    },
    /// No project has this name. Only a system admin is told so.
    UnknownProject(String),
    /// A system admin key's role is changed.
    SystemAccess,
    Database(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Refused => f.write_str("the key is missing, unknown or revoked"),
            Error::WrongKind => f.write_str("this key is not allowed to do that"),
            Error::NameInUse(name) => write!(f, "a key named \"{name}\" already exists"),
            Error::EmptyName => f.write_str("a key needs a name"),
            Error::RoleNeeded => {
                f.write_str("an operator key needs a role: viewer, editor or project_admin")
            }
            Error::ConnectorAccess => {
                f.write_str("a connector key has no role: it reaches only the check-in call")
            }
            Error::NotFound(id) => write!(f, "no key has the ID {id}"),
            Error::OtherProject { asked, name, home } => write!(
                f,
                "this needs access to the project \"{asked}\", and the key \"{name}\" belongs to \
                 the project \"{home}\""
            ),
            Error::UnknownProject(name) => write!(f, "no project is named \"{name}\""),
            Error::SystemAccess => f.write_str(
                "a system admin key is a project admin in every project: revoke it instead",
            ),
            Error::Database(message) => write!(f, "database error: {message}"),
        }
    }
}

fn database(error: sqlx::Error) -> Error {
    Error::Database(error.to_string())
}

/// What is stored of a key's `token`, and what a request's is looked up by.
pub(crate) fn fingerprint(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

/// Creates a key of the default project, whatever it is named, and returns its ID and the
/// token. See [`create_in`].
pub async fn create(
    connection: &mut AnyConnection,
    name: &str,
    kind: Kind,
    role: Option<Role>,
    created_by: &str,
    now: i64,
) -> Result<(i64, String), Error> {
    let project = crate::projects::default_name(connection)
        .await
        .map_err(database)?;
    create_in(connection, &project, name, kind, role, created_by, now).await
}

/// Creates a key of `project` and returns its ID and the token. The token is not stored, so
/// this is the only time anyone sees it. `now` is Unix milliseconds.
/// An operator key needs a role, and a connector key takes none. The name of a live
/// system admin key is refused, since its changes are logged in every project.
pub async fn create_in(
    connection: &mut AnyConnection,
    project: &str,
    name: &str,
    kind: Kind,
    role: Option<Role>,
    created_by: &str,
    now: i64,
) -> Result<(i64, String), Error> {
    named(connection, name, "system_admin = 1").await?;
    let role = stored(kind, role)?;
    insert(
        connection,
        NewRow {
            project,
            name,
            kind,
            role,
            system_admin: false,
            created_by,
            now,
        },
    )
    .await
}

/// Creates a system admin key (IOF-239) and returns its ID and the token. No other live
/// key, of any project, may have its name.
pub async fn create_system_admin(
    connection: &mut AnyConnection,
    name: &str,
    created_by: &str,
    now: i64,
) -> Result<(i64, String), Error> {
    named(connection, name, "1 = 1").await?;
    // It acts in every project, and without IoF-Project in the default one.
    let project = crate::projects::default_name(connection)
        .await
        .map_err(database)?;
    insert(
        connection,
        NewRow {
            project: &project,
            name,
            kind: Kind::Operator,
            role: Some(Role::ProjectAdmin),
            system_admin: true,
            created_by,
            now,
        },
    )
    .await
}

/// Refuses an empty name, and one a live key matching `among` has.
async fn named(
    connection: &mut AnyConnection,
    name: &str,
    among: &'static str,
) -> Result<(), Error> {
    if name.trim().is_empty() {
        return Err(Error::EmptyName);
    }
    // `among` is one of this module's literals.
    let taken: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT count(*) FROM api_keys WHERE name = $1 AND revoked_at IS NULL AND {among}"
    )))
    .bind(name)
    .fetch_one(connection)
    .await
    .map_err(database)?;
    if taken > 0 {
        return Err(Error::NameInUse(name.to_owned()));
    }
    Ok(())
}

struct NewRow<'a> {
    project: &'a str,
    name: &'a str,
    kind: Kind,
    role: Option<Role>,
    system_admin: bool,
    created_by: &'a str,
    now: i64,
}

async fn insert(connection: &mut AnyConnection, row: NewRow<'_>) -> Result<(i64, String), Error> {
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret)
        .map_err(|error| Error::Database(format!("cannot read random bytes: {error}")))?;
    let token = format!("{}{}", row.kind.prefix(), hex::encode(secret));
    let id = sqlx::query_scalar(
        "INSERT INTO api_keys \
         (name, kind, fingerprint, created_by, created_at, role, project, system_admin) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING id",
    )
    .bind(row.name)
    .bind(row.kind.as_str())
    .bind(fingerprint(&token))
    .bind(row.created_by)
    .bind(row.now)
    .bind(row.role.map(Role::as_str))
    .bind(row.project)
    .bind(i64::from(row.system_admin))
    .fetch_one(connection)
    .await
    .map_err(|error| match error.as_database_error() {
        // The fingerprint is also unique, but two random 256-bit secrets do not collide.
        Some(e) if e.is_unique_violation() => Error::NameInUse(row.name.to_string()),
        _ => database(error),
    })?;
    Ok((id, token))
}

/// Accepts `token` if it is a live key of kind `needs`, in the key's own project, or the
/// default one for a system admin key.
pub async fn authenticate(
    connection: &mut AnyConnection,
    token: &str,
    needs: Kind,
) -> Result<Caller, Error> {
    authenticate_in(connection, token, needs, None).await
}

/// The operator key with this ID as it stands now in `project`, as [`authenticate_in`]
/// would accept it: for a change that waited, since the key may have been revoked or
/// narrowed meanwhile.
pub(crate) async fn current(
    connection: &mut AnyConnection,
    id: i64,
    project: &str,
) -> Result<Caller, Error> {
    let held: Option<Vec<u8>> =
        sqlx::query_scalar("SELECT fingerprint FROM api_keys WHERE id = $1")
            .bind(id)
            .fetch_optional(&mut *connection)
            .await
            .map_err(database)?;
    let held = held.ok_or(Error::Refused)?;
    accepted(connection, held, Kind::Operator, Some(project)).await
}

/// Accepts `token` if it is a live key of kind `needs` that may act in `project`, or with
/// `None` in its own. A key of one project is refused every other, whether or not it
/// exists; a system admin key acts in any that does (IOF-231).
pub async fn authenticate_in(
    connection: &mut AnyConnection,
    token: &str,
    needs: Kind,
    project: Option<&str>,
) -> Result<Caller, Error> {
    accepted(connection, fingerprint(token), needs, project).await
}

/// [`authenticate_in`], by the token's stored fingerprint.
async fn accepted(
    connection: &mut AnyConnection,
    fingerprint: Vec<u8>,
    needs: Kind,
    project: Option<&str>,
) -> Result<Caller, Error> {
    /// ID, name, kind, role, project and system admin.
    type Row = (i64, String, String, Option<String>, String, Bit);
    let row: Option<Row> = sqlx::query_as(
        "SELECT id, name, kind, role, project, system_admin FROM api_keys \
         WHERE fingerprint = $1 AND revoked_at IS NULL",
    )
    .bind(fingerprint)
    .fetch_optional(&mut *connection)
    .await
    .map_err(database)?;
    let (id, name, kind, role, home, Bit(system_admin)) = row.ok_or(Error::Refused)?;
    if kind != needs.as_str() {
        return Err(Error::WrongKind);
    }
    let project = match project {
        Some(asked) if asked != home => {
            if !system_admin {
                return Err(Error::OtherProject {
                    asked: asked.to_owned(),
                    name,
                    home,
                });
            }
            if !crate::projects::exists(connection, asked)
                .await
                .map_err(database)?
            {
                return Err(Error::UnknownProject(asked.to_owned()));
            }
            asked.to_owned()
        }
        _ => home,
    };
    Ok(Caller {
        id,
        name,
        kind: needs,
        // A system admin is a project admin in every project, as a person who is one is.
        role: if system_admin {
            Some(Role::ProjectAdmin)
        } else {
            role.as_deref().and_then(Role::named)
        },
        holder: Holder::Key,
        project,
        system_admin,
    })
}

/// How long a key's last use stands before a call writes a new one, in milliseconds. A key
/// that checks devices in makes a call a second or more, and the write must not follow it.
const USE_GRAIN: i64 = 60_000;

/// When each key's last use stands noted, by the key's ID, as this server last wrote or
/// read it, so that a call within the minute after takes no query, nor the write lock SQLite
/// holds for one. Where another copy of the server noted the use first, the time it wrote is
/// remembered, so the note is never more than a minute old however many copies run.
#[derive(Clone, Default)]
pub struct Uses(Arc<Mutex<HashMap<i64, i64>>>);

/// Whether a note of the key with this ID in `noted` stands at `now`.
fn stands(noted: &HashMap<i64, i64>, id: i64, now: i64) -> bool {
    noted
        .get(&id)
        .is_some_and(|at| (now - at).abs() < USE_GRAIN)
}

impl Uses {
    /// Whether the use of the key with this ID at `now` needs no note, as one stands from
    /// the minute before.
    pub(crate) fn noted(&self, id: i64, now: i64) -> bool {
        stands(
            &self.0.lock().unwrap_or_else(PoisonError::into_inner),
            id,
            now,
        )
    }

    /// Notes that the key with this ID made a call at `now`, unless its use was noted in the
    /// last minute. The time is taken before the write, so that calls at once write it once
    /// between them, and a write that fails is tried again only after the minute: a call is
    /// not refused for want of a note, and a locked database is not asked again at every
    /// call. Where another copy wrote within the minute, its time is kept, but never one
    /// after `now`, so a copy whose clock runs ahead can't make every call here write.
    ///
    /// The note is written in a transaction of its own, beside the check-ins of the key's
    /// own project, which for a system admin key acting elsewhere is not the caller's: the
    /// read that authenticated the call is let go first.
    pub async fn note(&self, pool: &Pool, id: i64, now: i64) {
        {
            let mut noted = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            if stands(&noted, id, now) {
                return;
            }
            noted.insert(id, now);
        }
        let project = match pool.reading().await {
            Ok(mut connection) => {
                sqlx::query_scalar::<_, String>("SELECT project FROM api_keys WHERE id = $1")
                    .bind(id)
                    .fetch_optional(&mut *connection)
                    .await
            }
            Err(error) => Err(error),
        };
        let Ok(Some(project)) = project else {
            return;
        };
        let Ok(mut transaction) = pool.begin(Turn::Shared(&project)).await else {
            return;
        };
        let written = sqlx::query(
            "UPDATE api_keys SET last_used_at = $2 \
             WHERE id = $1 AND (last_used_at IS NULL OR last_used_at <= $3)",
        )
        .bind(id)
        .bind(now)
        .bind(now - USE_GRAIN)
        .execute(&mut *transaction)
        .await;
        if !matches!(written, Ok(done) if done.rows_affected() == 0) {
            let _ = transaction.commit().await;
            return;
        }
        // Noted within the minute by another copy of the server, whose time stands.
        let theirs =
            sqlx::query_scalar::<_, Option<i64>>("SELECT last_used_at FROM api_keys WHERE id = $1")
                .bind(id)
                .fetch_optional(&mut *transaction)
                .await;
        let _ = transaction.commit().await;
        if let Ok(Some(Some(at))) = theirs {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(id, at.min(now));
        }
    }
}

/// Checks `role` against the key's kind: an operator key needs one, and a connector key
/// takes none.
fn stored(kind: Kind, role: Option<Role>) -> Result<Option<Role>, Error> {
    match (kind, role) {
        (Kind::Connector, None) => Ok(None),
        (Kind::Connector, Some(_)) => Err(Error::ConnectorAccess),
        (Kind::Operator, None) => Err(Error::RoleNeeded),
        (Kind::Operator, Some(role)) => Ok(Some(role)),
    }
}

/// Every key of `project`, revoked ones included, ordered by ID. The system admin keys
/// belong to the server, so they are listed only when `system_admins` is asked for.
pub async fn list(
    connection: &mut AnyConnection,
    project: &str,
    system_admins: bool,
) -> Result<Vec<Listed>, Error> {
    type Row = (
        i64,
        String,
        String,
        Option<String>,
        String,
        i64,
        Option<i64>,
        Option<i64>,
        Bit,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, name, kind, role, created_by, created_at, revoked_at, last_used_at, \
         system_admin \
         FROM api_keys \
         WHERE (system_admin = 0 AND project = $1) OR (system_admin = 1 AND $2) ORDER BY id",
    )
    .bind(project)
    .bind(system_admins)
    .fetch_all(connection)
    .await
    .map_err(database)?;
    Ok(rows
        .into_iter()
        .map(
            |(
                id,
                name,
                kind,
                role,
                created_by,
                created_at,
                revoked_at,
                last_used_at,
                system_admin,
            )| Listed {
                system_admin: system_admin.0,
                id,
                name,
                kind: if kind == "connector" {
                    Kind::Connector.as_str()
                } else {
                    Kind::Operator.as_str()
                },
                role: role.as_deref().and_then(Role::named),
                created_by,
                created_at,
                revoked_at,
                last_used_at,
            },
        )
        .collect())
}

/// A key as the routes that manage it see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reach {
    pub kind: Kind,
    pub project: String,
    pub system_admin: bool,
}

/// The key with this ID, whatever its project.
pub async fn reach(connection: &mut AnyConnection, id: i64) -> Result<Reach, Error> {
    let row: Option<(String, String, Bit)> =
        sqlx::query_as("SELECT kind, project, system_admin FROM api_keys WHERE id = $1")
            .bind(id)
            .fetch_optional(connection)
            .await
            .map_err(database)?;
    let (kind, project, Bit(system_admin)) = row.ok_or(Error::NotFound(id))?;
    let kind = if kind == "connector" {
        Kind::Connector
    } else {
        Kind::Operator
    };
    Ok(Reach {
        kind,
        project,
        system_admin,
    })
}

/// Replaces the role of the operator key with this ID, in its own project. A connector
/// key is refused, since it has no role. A system admin key given a role this way becomes
/// a key of the default project, which the operator API does not allow: it is how the
/// server host narrows one.
pub async fn set_access(connection: &mut AnyConnection, id: i64, role: Role) -> Result<(), Error> {
    let key = reach(connection, id).await?;
    let role = stored(key.kind, Some(role))?;
    sqlx::query("UPDATE api_keys SET role = $1, system_admin = 0 WHERE id = $2")
        .bind(role.map(Role::as_str))
        .bind(id)
        .execute(connection)
        .await
        .map_err(database)?;
    Ok(())
}

/// Revokes the key with this ID, after which it is refused. Revoking a revoked key
/// changes nothing. `now` is Unix milliseconds.
pub async fn revoke(connection: &mut AnyConnection, id: i64, now: i64) -> Result<(), Error> {
    let found: Option<i64> = sqlx::query_scalar(
        "UPDATE api_keys SET revoked_at = coalesce(revoked_at, $1) WHERE id = $2 RETURNING id",
    )
    .bind(now)
    .bind(id)
    .fetch_optional(connection)
    .await
    .map_err(database)?;
    found.map(|_| ()).ok_or(Error::NotFound(id))
}

/// Creates the first system admin key, named `name`, and returns its token. It refuses
/// while a live system admin key exists, so it works again once none is left, such as
/// after the last one is revoked or limited.
pub async fn create_first_admin(
    pool: &crate::database::Pool,
    name: &str,
    now: i64,
) -> Result<String, String> {
    let mut transaction = pool
        .begin(crate::database::Turn::Install)
        .await
        .map_err(|error| error.to_string())?;
    let live: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM api_keys WHERE system_admin = 1 AND revoked_at IS NULL",
    )
    .fetch_one(&mut *transaction)
    .await
    .map_err(|error| error.to_string())?;
    if live > 0 {
        return Err("a system admin key already exists, so init created none. \
             A system admin creates more keys with the operator API."
            .to_string());
    }
    let (_, token) = create_system_admin(&mut transaction, name, "iof-server init", now)
        .await
        .map_err(|error| error.to_string())?;
    transaction
        .commit()
        .await
        .map_err(|error| error.to_string())?;
    Ok(token)
}
