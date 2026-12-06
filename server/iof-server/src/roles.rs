//! Roles and group scope (IOF-68, IOF-158 to IOF-162): what a caller may do, and for which
//! devices. See `design/roles/v1.md`, "Each route" and "Refusals".
//!
//! Each check returns the refusal sentence, which names what was needed and what the
//! caller has. A check runs before the route reads what it names, so a refusal says
//! nothing about whether a flag, group or device exists.

use serde::{Deserialize, Serialize};
use sqlx::SqliteConnection;

use crate::keys::Caller;

/// A role. Each holds the power of the ones before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Reads what it reaches, and revokes its own key.
    Viewer,
    /// Changes flags and their settings.
    Operator,
    /// Manages keys, and does everything an operator does.
    Admin,
}

impl Role {
    /// The role's name, as the keys table and the API spell it.
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Viewer => "viewer",
            Role::Operator => "operator",
            Role::Admin => "admin",
        }
    }

    pub(crate) fn parse(text: &str) -> Option<Self> {
        match text {
            "viewer" => Some(Role::Viewer),
            "operator" => Some(Role::Operator),
            "admin" => Some(Role::Admin),
            _ => None,
        }
    }
}

/// What an operator key may do: its role, and the groups it is limited to, or `None` for
/// every device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Access {
    pub role: Role,
    pub groups: Option<Vec<String>>,
}

impl Access {
    /// The role for every device.
    pub fn unlimited(role: Role) -> Self {
        Self { role, groups: None }
    }

    /// The role limited to `groups`.
    pub fn limited(role: Role, groups: &[&str]) -> Self {
        Self {
            role,
            groups: Some(groups.iter().map(|group| (*group).to_owned()).collect()),
        }
    }
}

/// The groups as a refusal names them: `"a", "b"`.
fn listed(groups: &[String]) -> String {
    groups
        .iter()
        .map(|group| format!("\"{group}\""))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Refuses a caller whose role is below `needs`.
pub fn role(caller: &Caller, needs: Role) -> Result<(), String> {
    match caller.role {
        Some(has) if has >= needs => Ok(()),
        Some(has) => Err(format!(
            "this needs the {} role, and the key \"{}\" has the {} role",
            needs.as_str(),
            caller.name,
            has.as_str()
        )),
        None => Err(format!(
            "this needs the {} role, and the key \"{}\" has no role: an admin gives it one",
            needs.as_str(),
            caller.name
        )),
    }
}

/// Refuses a caller limited to groups.
pub fn unlimited(caller: &Caller) -> Result<(), String> {
    match &caller.groups {
        None => Ok(()),
        Some(groups) => Err(format!(
            "this needs a role not limited to groups, and the key \"{}\" is limited to {}",
            caller.name,
            listed(groups)
        )),
    }
}

/// Refuses a caller limited to groups that leave out `group`.
pub fn group(caller: &Caller, group: &str) -> Result<(), String> {
    match &caller.groups {
        Some(groups) if !groups.iter().any(|own| own == group) => Err(format!(
            "this needs the group \"{group}\", and the key \"{}\" is limited to {}",
            caller.name,
            listed(groups)
        )),
        _ => Ok(()),
    }
}

/// Whether the caller reaches `device`: it is unlimited, or one of its groups holds it.
pub async fn reaches(
    connection: &mut SqliteConnection,
    caller: &Caller,
    device: &str,
) -> Result<bool, sqlx::Error> {
    let Some(groups) = &caller.groups else {
        return Ok(true);
    };
    let held: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM group_devices
         WHERE device_id = ? AND group_name IN (SELECT value FROM json_each(?))",
    )
    .bind(device)
    .bind(serde_json::to_string(groups).expect("names are JSON"))
    .fetch_one(connection)
    .await?;
    Ok(held > 0)
}

/// Refuses a caller that does not reach `device`. The outer error is the database's.
pub async fn device(
    connection: &mut SqliteConnection,
    caller: &Caller,
    device: &str,
) -> Result<Result<(), String>, sqlx::Error> {
    if reaches(connection, caller, device).await? {
        return Ok(Ok(()));
    }
    let groups = caller.groups.as_deref().unwrap_or_default();
    Ok(Err(format!(
        "this needs a group that holds the device \"{device}\", and the key \"{}\" is limited to {}",
        caller.name,
        listed(groups)
    )))
}

/// Whether something that reaches `groups` (`None` for every device) stays within the
/// caller's reach: the caller is unlimited, or `groups` is a list of its own groups.
pub fn within(caller: &Caller, groups: Option<&[String]>) -> bool {
    match (&caller.groups, groups) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(own), Some(groups)) => groups.iter().all(|group| own.contains(group)),
    }
}

/// Refuses a caller that would make or manage a key reaching beyond its own groups.
/// `key` names the key in the sentence, such as `the key 4` or `a key for every device`.
pub fn key_within(caller: &Caller, key: &str, groups: Option<&[String]>) -> Result<(), String> {
    if within(caller, groups) {
        return Ok(());
    }
    let own = caller.groups.as_deref().unwrap_or_default();
    Err(format!(
        "this needs {key} to be within the groups {} that the key \"{}\" is limited to",
        listed(own),
        caller.name
    ))
}
