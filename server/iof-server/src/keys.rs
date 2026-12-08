//! Operator and connector keys (IOF-40, IOF-41, IOF-68, IOF-73, IOF-120).
//!
//! A key is a random token whose prefix names its kind. It is returned once, when it is
//! created, and only its SHA-256 fingerprint is stored. A request presents the token and
//! the kind of key the action needs; anything else is refused. An operator key has a role
//! and may be limited to groups and to the flags it owns (`design/roles/v1.1.md`); a
//! connector key has none of the three.

use sha2::{Digest, Sha256};
use sqlx::SqliteConnection;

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

/// Whether a caller holds a key or is a person signed in to the web UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holder {
    Key,
    Person,
}

impl Holder {
    /// The holder's name, as the change log's `by_kind` spells it.
    pub fn as_str(self) -> &'static str {
        match self {
            Holder::Key => "key",
            Holder::Person => "person",
        }
    }
}

/// The holder of a key that was accepted, or a person with a live session. `id` is the
/// key's or the person's ID, as `holder` says.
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

/// Creates a key and returns its ID and the token. The token is not stored, so this is
/// the only time anyone sees it. `now` is Unix milliseconds.
/// An operator key needs `access`, and a connector key takes none.
pub async fn create(
    connection: &mut SqliteConnection,
    name: &str,
    kind: Kind,
    access: Option<&Access>,
    created_by: &str,
    now: i64,
) -> Result<(i64, String), Error> {
    if name.trim().is_empty() {
        return Err(Error::EmptyName);
    }
    let (role, groups, own_flags) = stored(connection, kind, access).await?;
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret)
        .map_err(|error| Error::Database(format!("cannot read random bytes: {error}")))?;
    let token = format!("{}{}", kind.prefix(), hex::encode(secret));
    let id = sqlx::query_scalar(
        "INSERT INTO api_keys \
         (name, kind, fingerprint, created_by, created_at, role, groups, own_flags) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(name)
    .bind(kind.as_str())
    .bind(fingerprint(&token))
    .bind(created_by)
    .bind(now)
    .bind(role)
    .bind(groups)
    .bind(own_flags)
    .fetch_one(connection)
    .await
    .map_err(|error| match error.as_database_error() {
        // The fingerprint is also unique, but two random 256-bit secrets do not collide.
        Some(e) if e.is_unique_violation() => Error::NameInUse(name.to_string()),
        _ => database(error),
    })?;
    Ok((id, token))
}

/// Accepts `token` if it is a live key of kind `needs`.
pub async fn authenticate(
    connection: &mut SqliteConnection,
    token: &str,
    needs: Kind,
) -> Result<Caller, Error> {
    /// ID, name, kind, role, groups and own flags.
    type Row = (i64, String, String, Option<String>, Option<String>, bool);
    let row: Option<Row> = sqlx::query_as(
        "SELECT id, name, kind, role, groups, own_flags FROM api_keys \
         WHERE fingerprint = ? AND revoked_at IS NULL",
    )
    .bind(fingerprint(token))
    .fetch_optional(&mut *connection)
    .await
    .map_err(database)?;
    let (id, name, kind, role, groups, own_flags) = row.ok_or(Error::Refused)?;
    if kind != needs.as_str() {
        return Err(Error::WrongKind);
    }
    let role = role.map(Role::from);
    let permissions = match &role {
        Some(role) => roles::permissions_of(connection, role)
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
    })
}

pub(crate) fn parse_groups(text: &str) -> Vec<String> {
    serde_json::from_str(text).expect("the schema holds only JSON arrays of names")
}

/// Checks `access` against the key's kind and the roles and groups IoF has, and returns
/// the role, groups and flag limit as the keys table stores them.
async fn stored(
    connection: &mut SqliteConnection,
    kind: Kind,
    access: Option<&Access>,
) -> Result<(Option<String>, Option<String>, bool), Error> {
    let access = match (kind, access) {
        (Kind::Connector, None) => return Ok((None, None, false)),
        (Kind::Connector, Some(_)) => return Err(Error::ConnectorAccess),
        (Kind::Operator, None) => return Err(Error::RoleNeeded),
        (Kind::Operator, Some(access)) => access,
    };
    known(connection, &access.role).await?;
    let groups = stored_groups(connection, access.groups.as_deref()).await?;
    Ok((
        Some(access.role.as_str().to_owned()),
        groups,
        access.own_flags,
    ))
}

/// Refuses a role no role is named by.
pub(crate) async fn known(connection: &mut SqliteConnection, role: &Role) -> Result<(), Error> {
    roles::permissions_of(connection, role)
        .await
        .map_err(database)?
        .map(|_| ())
        .ok_or_else(|| Error::UnknownRole(role.as_str().to_owned()))
}

/// Checks that each of `groups` exists and returns them as a table stores them: a JSON
/// array, sorted and without repeats, or `None` for every device.
pub(crate) async fn stored_groups(
    connection: &mut SqliteConnection,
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
        let found: Option<String> = sqlx::query_scalar("SELECT name FROM groups WHERE name = ?")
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

/// Every key, revoked ones included, ordered by ID.
pub async fn list(connection: &mut SqliteConnection) -> Result<Vec<Listed>, Error> {
    type Row = (
        i64,
        String,
        String,
        Option<String>,
        Option<String>,
        bool,
        String,
        i64,
        Option<i64>,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, name, kind, role, groups, own_flags, created_by, created_at, revoked_at \
         FROM api_keys ORDER BY id",
    )
    .fetch_all(connection)
    .await
    .map_err(database)?;
    Ok(rows
        .into_iter()
        .map(
            |(id, name, kind, role, groups, own_flags, created_by, created_at, revoked_at)| {
                Listed {
                    id,
                    name,
                    kind: if kind == "connector" {
                        Kind::Connector.as_str()
                    } else {
                        Kind::Operator.as_str()
                    },
                    role: role.map(Role::from),
                    groups: groups.map(|text| parse_groups(&text)),
                    own_flags,
                    created_by,
                    created_at,
                    revoked_at,
                }
            },
        )
        .collect())
}

/// The kind of the key with this ID, the groups it reaches (`None` for every device), and
/// whether it changes only its own flags.
pub async fn reach(
    connection: &mut SqliteConnection,
    id: i64,
) -> Result<(Kind, Option<Vec<String>>, bool), Error> {
    let row: Option<(String, Option<String>, bool)> =
        sqlx::query_as("SELECT kind, groups, own_flags FROM api_keys WHERE id = ?")
            .bind(id)
            .fetch_optional(connection)
            .await
            .map_err(database)?;
    let (kind, groups, own_flags) = row.ok_or(Error::NotFound(id))?;
    let kind = if kind == "connector" {
        Kind::Connector
    } else {
        Kind::Operator
    };
    Ok((kind, groups.map(|text| parse_groups(&text)), own_flags))
}

/// Replaces the role and limits of the operator key with this ID. A connector key is
/// refused, since it has no role.
pub async fn set_access(
    connection: &mut SqliteConnection,
    id: i64,
    access: &Access,
) -> Result<(), Error> {
    let (kind, ..) = reach(connection, id).await?;
    let (role, groups, own_flags) = stored(connection, kind, Some(access)).await?;
    sqlx::query("UPDATE api_keys SET role = ?, groups = ?, own_flags = ? WHERE id = ?")
        .bind(role)
        .bind(groups)
        .bind(own_flags)
        .bind(id)
        .execute(connection)
        .await
        .map_err(database)?;
    Ok(())
}

/// Revokes the key with this ID, after which it is refused. Revoking a revoked key
/// changes nothing. `now` is Unix milliseconds.
pub async fn revoke(connection: &mut SqliteConnection, id: i64, now: i64) -> Result<(), Error> {
    let found: Option<i64> = sqlx::query_scalar(
        "UPDATE api_keys SET revoked_at = coalesce(revoked_at, ?) WHERE id = ? RETURNING id",
    )
    .bind(now)
    .bind(id)
    .fetch_optional(connection)
    .await
    .map_err(database)?;
    found.map(|_| ()).ok_or(Error::NotFound(id))
}

/// Creates the first admin key, named `name`, for every device and flag, and returns its
/// token. It refuses while a live admin key for every device and flag exists, so it works
/// again once none is left, such as after the last one is revoked or limited.
pub async fn create_first_admin(
    connection: &mut SqliteConnection,
    name: &str,
    now: i64,
) -> Result<String, String> {
    use sqlx::Connection;

    let mut transaction = connection
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|error| error.to_string())?;
    let live: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM api_keys \
         WHERE role = 'admin' AND groups IS NULL AND own_flags = 0 AND revoked_at IS NULL",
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
    let (_, token) = create(
        &mut transaction,
        name,
        Kind::Operator,
        Some(&Access::unlimited(Role::Admin)),
        "iof-server init",
        now,
    )
    .await
    .map_err(|error| error.to_string())?;
    transaction
        .commit()
        .await
        .map_err(|error| error.to_string())?;
    Ok(token)
}
