//! Permissions, roles and the two limits on a caller (IOF-68, IOF-158 to IOF-162, IOF-171
//! to IOF-175): what a caller may do, for which devices and on which flags. See
//! `design/roles.md`, "Permissions and roles", "Each route" and "Refusals".
//!
//! Each check returns the refusal sentence, which names what was needed and what the
//! caller has. A check of a permission or a group runs before the route reads what it
//! names, so such a refusal says nothing about whether a group or device exists. Flags are
//! readable by every role, so ownership is checked once the flag is found.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;

use sqlx::AnyConnection;

use crate::database;
use crate::keys::Caller;

macro_rules! permissions {
    ($($variant:ident => $name:literal),+ $(,)?) => {
        /// One kind of action. A role is a set of these.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
        pub enum Permission {
            $(#[serde(rename = $name)] $variant),+
        }

        impl Permission {
            /// Every permission, in the order a role lists them.
            pub const ALL: &'static [Permission] = &[$(Permission::$variant),+];

            /// The permission's name, as the API, the CLI and a refusal spell it.
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Permission::$variant => $name),+
                }
            }
        }
    };
}

permissions! {
    DevicesRead => "devices.read",
    ChangeLogRead => "change-log.read",
    FlagsCreate => "flags.create",
    FlagsClose => "flags.close",
    FlagsDelete => "flags.delete",
    FlagsLimits => "flags.limits",
    FlagsSet => "flags.set",
    FlagsSetAll => "flags.set-all",
    FlagsDisable => "flags.disable",
    FlagsRetry => "flags.retry",
    FlagsOwners => "flags.owners",
    GroupsManage => "groups.manage",
    DevicesRemove => "devices.remove",
    DevicesRequestReport => "devices.request-report",
    KeysManage => "keys.manage",
    PeopleManage => "people.manage",
    RolesManage => "roles.manage",
    TeamsManage => "teams.manage",
    FlagTemplatesManage => "flag-templates.manage",
    StandingExclusionsManage => "standing-exclusions.manage",
}

/// A role's name: one of the three built in, or a custom role an admin made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum Role {
    /// Reads, and revokes its own key.
    Viewer,
    /// A viewer that also changes flags, groups and devices.
    Operator,
    /// Every permission.
    Admin,
    Custom(String),
}

impl Role {
    /// The built-in roles, which can't be edited or deleted.
    pub const BUILT_IN: [Role; 3] = [Role::Viewer, Role::Operator, Role::Admin];

    /// The role's name, as the tables and the API spell it.
    pub fn as_str(&self) -> &str {
        match self {
            Role::Viewer => "viewer",
            Role::Operator => "operator",
            Role::Admin => "admin",
            Role::Custom(name) => name,
        }
    }

    /// A built-in role's permissions, or `None` for a custom role, whose permissions the
    /// database holds.
    pub fn built_in_permissions(&self) -> Option<Vec<Permission>> {
        use Permission::*;
        let viewer = [DevicesRead, ChangeLogRead];
        let operator = [
            FlagsCreate,
            FlagsClose,
            FlagsDelete,
            FlagsLimits,
            FlagsSet,
            FlagsSetAll,
            FlagsDisable,
            FlagsRetry,
            FlagsOwners,
            GroupsManage,
            DevicesRemove,
            DevicesRequestReport,
        ];
        match self {
            Role::Viewer => Some(viewer.to_vec()),
            Role::Operator => Some([&viewer[..], &operator[..]].concat()),
            Role::Admin => Some(Permission::ALL.to_vec()),
            Role::Custom(_) => None,
        }
    }
}

impl From<String> for Role {
    fn from(name: String) -> Self {
        match name.as_str() {
            "viewer" => Role::Viewer,
            "operator" => Role::Operator,
            "admin" => Role::Admin,
            _ => Role::Custom(name),
        }
    }
}

impl From<Role> for String {
    fn from(role: Role) -> Self {
        role.as_str().to_owned()
    }
}

/// What an operator key or a person may do: its role, the groups it is limited to, or
/// `None` for every device, and whether it changes only the flags it owns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Access {
    pub role: Role,
    pub groups: Option<Vec<String>>,
    pub own_flags: bool,
}

impl Access {
    /// The role for every device and every flag.
    pub fn unlimited(role: Role) -> Self {
        Self {
            role,
            groups: None,
            own_flags: false,
        }
    }

    /// The role limited to `groups`.
    pub fn limited(role: Role, groups: &[&str]) -> Self {
        Self {
            groups: Some(groups.iter().map(|group| (*group).to_owned()).collect()),
            ..Self::unlimited(role)
        }
    }
}

// Custom roles.

/// A role as the API lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Listed {
    pub name: String,
    pub built_in: bool,
    pub permissions: Vec<Permission>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    EmptyName,
    /// A custom role would be named `connector` or `install-admin`, which `iof key create`
    /// reads as a kind.
    ReservedName(String),
    NameInUse(String),
    BuiltIn(String),
    NotFound(String),
    /// A role in use can't be deleted: how many live keys, people, `[[oidc.map]]`
    /// entries and plugins' grants name it.
    InUse {
        name: String,
        keys: i64,
        people: i64,
        mappings: usize,
        plugins: i64,
    },
    Database(String),
}

fn counted(count: i64, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::EmptyName => f.write_str("a role needs a name"),
            Error::ReservedName(name) => write!(f, "\"{name}\" is a kind of key, not a role"),
            Error::NameInUse(name) => write!(f, "a role named \"{name}\" already exists"),
            Error::BuiltIn(name) => write!(
                f,
                "the role \"{name}\" is built in and can't be edited or deleted"
            ),
            Error::NotFound(name) => write!(f, "no role is named \"{name}\""),
            Error::InUse {
                name,
                keys,
                people,
                mappings,
                plugins,
            } => {
                write!(
                    f,
                    "the role \"{name}\" is in use by {}, {} and {}",
                    counted(*keys, "key", "keys"),
                    counted(*people, "person", "people"),
                    counted(
                        *mappings as i64,
                        "OIDC mapping entry",
                        "OIDC mapping entries"
                    ),
                )?;
                if *plugins > 0 {
                    write!(f, ", and {}", counted(*plugins, "plugin", "plugins"))?;
                }
                Ok(())
            }
            Error::Database(message) => write!(f, "database error: {message}"),
        }
    }
}

fn database(error: sqlx::Error) -> Error {
    Error::Database(error.to_string())
}

/// The permissions as a role stores them: sorted and without repeats.
fn stored(permissions: &[Permission]) -> Vec<Permission> {
    let mut permissions = permissions.to_vec();
    permissions.sort();
    permissions.dedup();
    permissions
}

fn parse_permissions(text: &str) -> Vec<Permission> {
    // A name this server does not know, such as one a later release wrote, grants nothing.
    serde_json::from_str::<Vec<String>>(text)
        .expect("the schema holds only JSON arrays")
        .iter()
        .filter_map(|name| {
            Permission::ALL
                .iter()
                .copied()
                .find(|permission| permission.as_str() == name)
        })
        .collect()
}

/// The role's permissions in `project`, or `None` when no role of it has the name.
pub async fn permissions_of(
    connection: &mut AnyConnection,
    project: &str,
    role: &Role,
) -> Result<Option<Vec<Permission>>, sqlx::Error> {
    if let Some(permissions) = role.built_in_permissions() {
        return Ok(Some(permissions));
    }
    let stored: Option<String> =
        sqlx::query_scalar("SELECT permissions FROM roles WHERE project = $1 AND name = $2")
            .bind(project)
            .bind(role.as_str())
            .fetch_optional(connection)
            .await?;
    Ok(stored.map(|text| parse_permissions(&text)))
}

/// Every role of `project`: the built-in ones, then its custom ones by name.
pub async fn list(connection: &mut AnyConnection, project: &str) -> Result<Vec<Listed>, Error> {
    let custom: Vec<(String, String)> =
        sqlx::query_as("SELECT name, permissions FROM roles WHERE project = $1 ORDER BY name")
            .bind(project)
            .fetch_all(connection)
            .await
            .map_err(database)?;
    let built_in = Role::BUILT_IN.iter().map(|role| Listed {
        name: role.as_str().to_owned(),
        built_in: true,
        permissions: role.built_in_permissions().unwrap_or_default(),
    });
    let custom = custom.into_iter().map(|(name, permissions)| Listed {
        name,
        built_in: false,
        permissions: parse_permissions(&permissions),
    });
    Ok(built_in.chain(custom).collect())
}

/// Makes a custom role of `project` and returns it. `now` is Unix milliseconds.
pub async fn create(
    connection: &mut AnyConnection,
    project: &str,
    name: &str,
    permissions: &[Permission],
    now: i64,
) -> Result<Listed, Error> {
    if name.trim().is_empty() {
        return Err(Error::EmptyName);
    }
    if name == "connector" || name == "install-admin" {
        return Err(Error::ReservedName(name.to_owned()));
    }
    if Role::from(name.to_owned()).built_in_permissions().is_some() {
        return Err(Error::NameInUse(name.to_owned()));
    }
    let permissions = stored(permissions);
    sqlx::query(
        "INSERT INTO roles (name, permissions, created_at, project) VALUES ($1, $2, $3, $4)",
    )
    .bind(name)
    .bind(serde_json::to_string(&permissions).expect("names are JSON"))
    .bind(now)
    .bind(project)
    .execute(connection)
    .await
    .map_err(|error| match error.as_database_error() {
        Some(e) if e.is_unique_violation() => Error::NameInUse(name.to_owned()),
        _ => database(error),
    })?;
    Ok(Listed {
        name: name.to_owned(),
        built_in: false,
        permissions,
    })
}

/// Replaces a custom role's permissions and returns them as stored. Every key and person
/// with the role has them from its next request.
pub async fn set(
    connection: &mut AnyConnection,
    project: &str,
    name: &str,
    permissions: &[Permission],
) -> Result<Vec<Permission>, Error> {
    custom(name)?;
    let permissions = stored(permissions);
    let changed = sqlx::query("UPDATE roles SET permissions = $1 WHERE project = $2 AND name = $3")
        .bind(serde_json::to_string(&permissions).expect("names are JSON"))
        .bind(project)
        .bind(name)
        .execute(connection)
        .await
        .map_err(database)?;
    if changed.rows_affected() == 0 {
        return Err(Error::NotFound(name.to_owned()));
    }
    Ok(permissions)
}

fn custom(name: &str) -> Result<(), Error> {
    match Role::from(name.to_owned()) {
        Role::Custom(_) => Ok(()),
        _ => Err(Error::BuiltIn(name.to_owned())),
    }
}

/// Deletes a custom role of `project` that no live key, person or `[[oidc.map]]` entry
/// names there. A revoked key can't act again, so it does not count. `mapped` is the role of
/// each entry for the project.
pub async fn delete(
    connection: &mut AnyConnection,
    project: &str,
    name: &str,
    mapped: &[Role],
) -> Result<(), Error> {
    custom(name)?;
    let (keys, people, plugins): (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM api_keys
                 WHERE role = $1 AND project = $2 AND revoked_at IS NULL),
                (SELECT count(*) FROM person_access WHERE role = $1 AND project = $2),
                (SELECT count(*) FROM plugins WHERE json_extract(grants, '$.role') = $1
                 AND EXISTS (SELECT 1 FROM json_each(grants, '$.projects') WHERE value = $2))",
    )
    .bind(name)
    .bind(project)
    .fetch_one(&mut *connection)
    .await
    .map_err(database)?;
    let mappings = mapped.iter().filter(|role| role.as_str() == name).count();
    let found: Option<String> =
        sqlx::query_scalar("SELECT name FROM roles WHERE project = $1 AND name = $2")
            .bind(project)
            .bind(name)
            .fetch_optional(&mut *connection)
            .await
            .map_err(database)?;
    if found.is_none() {
        return Err(Error::NotFound(name.to_owned()));
    }
    if keys > 0 || people > 0 || mappings > 0 || plugins > 0 {
        return Err(Error::InUse {
            name: name.to_owned(),
            keys,
            people,
            mappings,
            plugins,
        });
    }
    sqlx::query("DELETE FROM roles WHERE project = $1 AND name = $2")
        .bind(project)
        .bind(name)
        .execute(connection)
        .await
        .map_err(database)?;
    Ok(())
}

// The checks.

/// The groups as a refusal names them: `"a", "b"`.
fn listed(groups: &[String]) -> String {
    groups
        .iter()
        .map(|group| format!("\"{group}\""))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Why a caller without `needs` does not have it.
fn lacking(caller: &Caller, needs: &str) -> String {
    let has = match (&caller.role, &caller.permissions) {
        (None, _) => "has no role: an admin gives it one".to_owned(),
        (Some(role), None) => format!(
            "has the role \"{}\", which does not exist: an admin makes it or gives another",
            role.as_str()
        ),
        (Some(role), Some(_)) => format!("has the role \"{}\"", role.as_str()),
    };
    format!("this needs {needs}, and {} {has}", caller.called())
}

/// Refuses a caller with no role: what every role may read needs no permission.
pub fn any(caller: &Caller) -> Result<(), String> {
    match caller.permissions {
        Some(_) => Ok(()),
        None => Err(lacking(caller, "a role")),
    }
}

/// Whether the caller's role holds `permission`.
pub fn has(caller: &Caller, permission: Permission) -> bool {
    caller
        .permissions
        .as_ref()
        .is_some_and(|held| held.contains(&permission))
}

/// Refuses a caller whose role lacks `permission`.
pub fn permission(caller: &Caller, permission: Permission) -> Result<(), String> {
    if has(caller, permission) {
        return Ok(());
    }
    Err(lacking(
        caller,
        &format!("the permission {}", permission.as_str()),
    ))
}

/// Refuses a caller that would give away one of `permissions` without holding it itself.
/// `to` says what for, such as `to give the role "x"`.
pub fn holds(caller: &Caller, permissions: &[Permission], to: &str) -> Result<(), String> {
    match permissions.iter().find(|needed| !has(caller, **needed)) {
        None => Ok(()),
        Some(missing) => Err(format!(
            "this needs the permission {} {to}, and {} does not hold it",
            missing.as_str(),
            caller.called()
        )),
    }
}

/// Refuses a caller that does not manage the install (IOF-239).
pub fn install_admin(caller: &Caller) -> Result<(), String> {
    if caller.install_admin {
        return Ok(());
    }
    Err(format!(
        "this needs an install admin, and {} is not one",
        caller.called()
    ))
}

/// Refuses a caller whose role is not the built-in admin role, which install admins have
/// in every project, for what only a project's admins do and no permission grants
/// (IOF-216, IOF-237).
pub fn admin(caller: &Caller) -> Result<(), String> {
    if caller.role == Some(Role::Admin) {
        return Ok(());
    }
    Err(lacking(caller, "the admin role"))
}

/// Refuses a caller limited to groups.
pub fn unlimited(caller: &Caller) -> Result<(), String> {
    match &caller.groups {
        None => Ok(()),
        Some(groups) => Err(format!(
            "this needs a role not limited to groups, and {} is limited to {}",
            caller.called(),
            listed(groups)
        )),
    }
}

/// Refuses a caller limited to the flags it owns, for what reaches every flag.
pub fn every_flag(caller: &Caller) -> Result<(), String> {
    if !caller.own_flags {
        return Ok(());
    }
    Err(format!(
        "this needs access to every flag, and {} is limited to the flags it owns",
        caller.called()
    ))
}

/// The refusal of a change to a flag the caller is limited from because it does not own it.
pub fn ownership(caller: &Caller, flag: &str) -> String {
    format!(
        "this needs ownership of the flag \"{flag}\", and {} is limited to the flags it owns",
        caller.called()
    )
}

/// Refuses a caller limited to groups that leave out `group`.
pub fn group(caller: &Caller, group: &str) -> Result<(), String> {
    match &caller.groups {
        Some(groups) if !groups.iter().any(|own| own == group) => Err(format!(
            "this needs the group \"{group}\", and {} is limited to {}",
            caller.called(),
            listed(groups)
        )),
        _ => Ok(()),
    }
}

/// Whether the caller reaches `device`: it is unlimited, or one of its groups holds it.
pub async fn reaches(
    connection: &mut AnyConnection,
    caller: &Caller,
    device: &str,
) -> Result<bool, sqlx::Error> {
    let Some(groups) = &caller.groups else {
        return Ok(true);
    };
    let held: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM group_members
         WHERE project = $1 AND device_id = $2 AND group_name IN (SELECT value FROM json_each($3))",
    )
    .bind(&caller.project)
    .bind(device)
    .bind(serde_json::to_string(groups).expect("names are JSON"))
    .fetch_one(connection)
    .await?;
    Ok(held > 0)
}

/// The devices a caller limited to groups reaches, as [`reaches`] says of one, or `None`
/// for a caller that reaches every device.
pub async fn reached(
    connection: &mut AnyConnection,
    caller: &Caller,
) -> Result<Option<HashSet<String>>, sqlx::Error> {
    let Some(groups) = &caller.groups else {
        return Ok(None);
    };
    let held: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT device_id FROM group_members WHERE project = $1 AND {}",
        database::of_groups(connection, "$2")
    )))
    .bind(&caller.project)
    .bind(serde_json::to_string(groups).expect("names are JSON"))
    .fetch_all(connection)
    .await?;
    Ok(Some(held.into_iter().collect()))
}

/// Refuses a caller that does not reach `device`. The outer error is the database's.
pub async fn device(
    connection: &mut AnyConnection,
    caller: &Caller,
    device: &str,
) -> Result<Result<(), String>, sqlx::Error> {
    if reaches(connection, caller, device).await? {
        return Ok(Ok(()));
    }
    let groups = caller.groups.as_deref().unwrap_or_default();
    Ok(Err(format!(
        "this needs a group that holds the device \"{device}\", and {} is limited to {}",
        caller.called(),
        listed(groups)
    )))
}

/// Whether something that reaches `groups` (`None` for every device) and changes only its
/// own flags or every flag stays within the caller's two limits.
pub fn within(caller: &Caller, groups: Option<&[String]>, own_flags: bool) -> bool {
    let devices = match (&caller.groups, groups) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(own), Some(groups)) => groups.iter().all(|group| own.contains(group)),
    };
    devices && (own_flags || !caller.own_flags)
}

/// Refuses a caller that would make or manage a key or person reaching beyond its own
/// limits. `key` names it in the sentence, such as `the key 4` or `the new access`.
pub fn key_within(
    caller: &Caller,
    key: &str,
    groups: Option<&[String]>,
    own_flags: bool,
) -> Result<(), String> {
    if within(caller, groups, own_flags) {
        return Ok(());
    }
    // The group limit is named first, and the flag limit once the groups are within.
    if !within(caller, groups, true) {
        let own = caller.groups.as_deref().unwrap_or_default();
        return Err(format!(
            "this needs {key} to be within the groups {} that {} is limited to",
            listed(own),
            caller.called()
        ));
    }
    Err(format!(
        "this needs {key} to be limited to its own flags, as {} is",
        caller.called()
    ))
}
