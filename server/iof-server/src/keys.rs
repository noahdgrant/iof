//! Operator and connector keys (IOF-40, IOF-41, IOF-68, IOF-73, IOF-120).
//!
//! A key is a random token whose prefix names its kind. It is returned once, when it is
//! created, and only its SHA-256 fingerprint is stored. A request presents the token and
//! the kind of key the action needs; anything else is refused. An operator key has a role
//! and may be limited to groups and to the flags it owns (`design/roles.md`); a
//! connector key has none of the three.

use sha2::{Digest, Sha256};
use sqlx::AnyConnection;

use crate::database::Bit;
use crate::roles::{self, Access, Permission, Role};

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
/// role when renamed: [`crate::projects::default_name`] says what it is called now.
pub const DEFAULT_PROJECT: &str = "default";

/// The holder of a key that was accepted, a person with a live session or a plugin that is
/// on, as it stands in one project. `id` is the key's, person's or plugin's ID, as `holder`
/// says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    pub id: i64,
    pub name: String,
    pub kind: Kind,
    /// `None` for a connector key, for an operator key made before roles, and for a person
    /// no one has given a role.
    pub role: Option<Role>,
    /// What the role lets the caller do, as it is now. `None` when the caller has no role,
    /// or one no role is named by, such as an `[[oidc.map]]` entry's.
    pub permissions: Option<Vec<Permission>>,
    /// The groups the caller is limited to, or `None` for every device.
    pub groups: Option<Vec<String>>,
    /// The caller changes only the flags it owns.
    pub own_flags: bool,
    pub holder: Holder,
    /// The project the caller acts in. Its role and limits are those it has there, and
    /// nothing it does reaches another (IOF-187).
    pub project: String,
    /// Whether the caller manages the install (IOF-239). It then has the admin role, with
    /// no limits, in every project (IOF-231).
    pub install_admin: bool,
}

impl Caller {
    /// The caller as a refusal names it: `the key "bob"` or `the person "Ann"`.
    pub fn called(&self) -> String {
        format!("the {} \"{}\"", self.holder.as_str(), self.name)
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
    pub groups: Option<Vec<String>>,
    pub own_flags: bool,
    pub created_by: String,
    pub created_at: i64,
    pub revoked_at: Option<i64>,
    /// Left out of the JSON for a key of one project.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub install_admin: bool,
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
    /// A connector key is given a role or limits, or its access is changed.
    ConnectorAccess,
    /// A key is limited to an empty list of groups.
    NoGroups,
    /// No group has this name.
    UnknownGroup(String),
    /// No role has this name.
    UnknownRole(String),
    /// No key has this ID.
    NotFound(i64),
    /// A key of one project is used to reach another, named here with the key's own.
    OtherProject {
        asked: String,
        name: String,
        home: String,
    },
    /// No project has this name. Only an install admin is told so.
    UnknownProject(String),
    /// An install admin key's role or limits are changed.
    InstallAccess,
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
                f.write_str("an operator key needs a role: viewer, operator, admin or a custom one")
            }
            Error::ConnectorAccess => f.write_str(
                "a connector key has no role and no limits: it reaches only the check-in call",
            ),
            Error::NoGroups => f.write_str(
                "a key limited to groups needs at least one; leave groups out for every device",
            ),
            Error::UnknownGroup(name) => write!(f, "no group is named \"{name}\""),
            Error::UnknownRole(name) => write!(f, "no role is named \"{name}\""),
            Error::NotFound(id) => write!(f, "no key has the ID {id}"),
            Error::OtherProject { asked, name, home } => write!(
                f,
                "this needs access to the project \"{asked}\", and the key \"{name}\" belongs to \
                 the project \"{home}\""
            ),
            Error::UnknownProject(name) => write!(f, "no project is named \"{name}\""),
            Error::InstallAccess => f.write_str(
                "an install admin key has the admin role in every project: revoke it instead",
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

/// Creates a key of the default project, whatever it is named, and returns its ID and the
/// token. See [`create_in`].
pub async fn create(
    connection: &mut AnyConnection,
    name: &str,
    kind: Kind,
    access: Option<&Access>,
    created_by: &str,
    now: i64,
) -> Result<(i64, String), Error> {
    let project = crate::projects::default_name(connection)
        .await
        .map_err(database)?;
    create_in(connection, &project, name, kind, access, created_by, now).await
}

/// Creates a key of `project` and returns its ID and the token. The token is not stored, so
/// this is the only time anyone sees it. `now` is Unix milliseconds.
/// An operator key needs `access`, and a connector key takes none. The name of a live
/// install admin key is refused, since its changes are logged in every project.
pub async fn create_in(
    connection: &mut AnyConnection,
    project: &str,
    name: &str,
    kind: Kind,
    access: Option<&Access>,
    created_by: &str,
    now: i64,
) -> Result<(i64, String), Error> {
    named(connection, name, "install_admin = 1").await?;
    let (role, groups, own_flags) = stored(connection, project, kind, access).await?;
    insert(
        connection,
        NewRow {
            project,
            name,
            kind,
            role,
            groups,
            own_flags,
            install_admin: false,
            created_by,
            now,
        },
    )
    .await
}

/// Creates an install admin key (IOF-239) and returns its ID and the token. No other live
/// key, of any project, may have its name.
pub async fn create_install_admin(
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
            role: Some(Role::Admin.as_str().to_owned()),
            groups: None,
            own_flags: false,
            install_admin: true,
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
    role: Option<String>,
    groups: Option<String>,
    own_flags: bool,
    install_admin: bool,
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
         (name, kind, fingerprint, created_by, created_at, role, groups, own_flags, project, \
          install_admin) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) RETURNING id",
    )
    .bind(row.name)
    .bind(row.kind.as_str())
    .bind(fingerprint(&token))
    .bind(row.created_by)
    .bind(row.now)
    .bind(row.role)
    .bind(row.groups)
    .bind(i64::from(row.own_flags))
    .bind(row.project)
    .bind(i64::from(row.install_admin))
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
/// default one for an install admin key.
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
/// exists; an install admin key acts in any that does (IOF-231).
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
    /// ID, name, kind, role, groups, own flags, project and install admin.
    type Row = (
        i64,
        String,
        String,
        Option<String>,
        Option<String>,
        Bit,
        String,
        Bit,
    );
    let row: Option<Row> = sqlx::query_as(
        "SELECT id, name, kind, role, groups, own_flags, project, install_admin FROM api_keys \
         WHERE fingerprint = $1 AND revoked_at IS NULL",
    )
    .bind(fingerprint)
    .fetch_optional(&mut *connection)
    .await
    .map_err(database)?;
    let (id, name, kind, role, groups, Bit(own_flags), home, Bit(install_admin)) =
        row.ok_or(Error::Refused)?;
    if kind != needs.as_str() {
        return Err(Error::WrongKind);
    }
    let project = match project {
        Some(asked) if asked != home => {
            if !install_admin {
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
    let role = role.map(Role::from);
    let permissions = match &role {
        Some(role) => roles::permissions_of(connection, &project, role)
            .await
            .map_err(database)?,
        None => None,
    };
    Ok(Caller {
        id,
        name,
        kind: needs,
        role,
        permissions,
        groups: groups.map(|text| parse_groups(&text)),
        own_flags,
        holder: Holder::Key,
        project,
        install_admin,
    })
}

pub(crate) fn parse_groups(text: &str) -> Vec<String> {
    serde_json::from_str(text).expect("the schema holds only JSON arrays of names")
}

/// Checks `access` against the key's kind and the roles and groups IoF has, and returns
/// the role, groups and flag limit as the keys table stores them.
async fn stored(
    connection: &mut AnyConnection,
    project: &str,
    kind: Kind,
    access: Option<&Access>,
) -> Result<(Option<String>, Option<String>, bool), Error> {
    let access = match (kind, access) {
        (Kind::Connector, None) => return Ok((None, None, false)),
        (Kind::Connector, Some(_)) => return Err(Error::ConnectorAccess),
        (Kind::Operator, None) => return Err(Error::RoleNeeded),
        (Kind::Operator, Some(access)) => access,
    };
    known(connection, project, &access.role).await?;
    let groups = stored_groups(connection, project, access.groups.as_deref()).await?;
    Ok((
        Some(access.role.as_str().to_owned()),
        groups,
        access.own_flags,
    ))
}

/// Refuses a role no role of `project` is named by.
pub(crate) async fn known(
    connection: &mut AnyConnection,
    project: &str,
    role: &Role,
) -> Result<(), Error> {
    roles::permissions_of(connection, project, role)
        .await
        .map_err(database)?
        .map(|_| ())
        .ok_or_else(|| Error::UnknownRole(role.as_str().to_owned()))
}

/// Checks that each of `groups` exists in `project` and returns them as a table stores them: a JSON
/// array, sorted and without repeats, or `None` for every device.
pub(crate) async fn stored_groups(
    connection: &mut AnyConnection,
    project: &str,
    groups: Option<&[String]>,
) -> Result<Option<String>, Error> {
    let Some(groups) = groups else {
        return Ok(None);
    };
    let mut groups = groups.to_vec();
    groups.sort();
    groups.dedup();
    if groups.is_empty() {
        return Err(Error::NoGroups);
    }
    for group in &groups {
        let found: Option<String> =
            sqlx::query_scalar("SELECT name FROM groups WHERE project = $1 AND name = $2")
                .bind(project)
                .bind(group)
                .fetch_optional(&mut *connection)
                .await
                .map_err(database)?;
        if found.is_none() {
            return Err(Error::UnknownGroup(group.clone()));
        }
    }
    Ok(Some(
        serde_json::to_string(&groups).expect("names are JSON"),
    ))
}

/// Every key of `project`, revoked ones included, ordered by ID. The install admin keys
/// belong to the install, so they are listed only when `install_admins` is asked for.
pub async fn list(
    connection: &mut AnyConnection,
    project: &str,
    install_admins: bool,
) -> Result<Vec<Listed>, Error> {
    type Row = (
        i64,
        String,
        String,
        Option<String>,
        Option<String>,
        Bit,
        String,
        i64,
        Option<i64>,
        Bit,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, name, kind, role, groups, own_flags, created_by, created_at, revoked_at, \
             install_admin \
         FROM api_keys \
         WHERE (install_admin = 0 AND project = $1) OR (install_admin = 1 AND $2) ORDER BY id",
    )
    .bind(project)
    .bind(install_admins)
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
                groups,
                own_flags,
                created_by,
                created_at,
                revoked_at,
                install_admin,
            )| {
                Listed {
                    install_admin: install_admin.0,
                    id,
                    name,
                    kind: if kind == "connector" {
                        Kind::Connector.as_str()
                    } else {
                        Kind::Operator.as_str()
                    },
                    role: role.map(Role::from),
                    groups: groups.map(|text| parse_groups(&text)),
                    own_flags: own_flags.0,
                    created_by,
                    created_at,
                    revoked_at,
                }
            },
        )
        .collect())
}

/// A key as the routes that manage it see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reach {
    pub kind: Kind,
    /// The groups it reaches, or `None` for every device.
    pub groups: Option<Vec<String>>,
    /// It changes only its own flags.
    pub own_flags: bool,
    pub project: String,
    pub install_admin: bool,
}

/// The key with this ID, whatever its project.
pub async fn reach(connection: &mut AnyConnection, id: i64) -> Result<Reach, Error> {
    let row: Option<(String, Option<String>, Bit, String, Bit)> = sqlx::query_as(
        "SELECT kind, groups, own_flags, project, install_admin FROM api_keys WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(connection)
    .await
    .map_err(database)?;
    let (kind, groups, Bit(own_flags), project, Bit(install_admin)) =
        row.ok_or(Error::NotFound(id))?;
    let kind = if kind == "connector" {
        Kind::Connector
    } else {
        Kind::Operator
    };
    Ok(Reach {
        kind,
        groups: groups.map(|text| parse_groups(&text)),
        own_flags,
        project,
        install_admin,
    })
}

/// Replaces the role and limits of the operator key with this ID, in its own project. A
/// connector key is refused, since it has no role. An install admin key given a role this
/// way becomes a key of the default project, which the operator API does not allow: it is
/// how the server host narrows one.
pub async fn set_access(
    connection: &mut AnyConnection,
    id: i64,
    access: &Access,
) -> Result<(), Error> {
    let key = reach(connection, id).await?;
    let (role, groups, own_flags) =
        stored(connection, &key.project, key.kind, Some(access)).await?;
    sqlx::query(
        "UPDATE api_keys SET role = $1, groups = $2, own_flags = $3, install_admin = 0 WHERE id = $4",
    )
    .bind(role)
    .bind(groups)
    .bind(i64::from(own_flags))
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

/// Creates the first install admin key, named `name`, and returns its token. It refuses
/// while a live install admin key exists, so it works again once none is left, such as
/// after the last one is revoked or limited.
pub async fn create_first_admin(
    connection: &mut AnyConnection,
    name: &str,
    now: i64,
) -> Result<String, String> {
    let mut transaction = crate::database::begin_write(connection)
        .await
        .map_err(|error| error.to_string())?;
    let live: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM api_keys WHERE install_admin = 1 AND revoked_at IS NULL",
    )
    .fetch_one(&mut *transaction)
    .await
    .map_err(|error| error.to_string())?;
    if live > 0 {
        return Err(
            "an admin key for every device already exists, so init created none. \
                    An admin creates more keys with the operator API."
                .to_string(),
        );
    }
    let (_, token) = create_install_admin(&mut transaction, name, "iof-server init", now)
        .await
        .map_err(|error| error.to_string())?;
    transaction
        .commit()
        .await
        .map_err(|error| error.to_string())?;
    Ok(token)
}
