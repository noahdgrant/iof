//! Permissions and the four access levels (IOF-68, IOF-158 to IOF-162, IOF-171 to
//! IOF-175): what a caller may do in a project. See `design/roles.md`, "Levels", "Each
//! route" and "Refusals".
//!
//! A level grants a fixed set of permissions, which stay inside the server: a route checks
//! one and a refusal names it. A member changes only the flags they or one of their teams
//! own. Each check returns the refusal sentence, which names what was needed and what the
//! caller has. Flags are readable at every level, so ownership is checked once the flag is
//! found.

use serde::{Deserialize, Serialize};

use crate::keys::{Caller, Holder};

macro_rules! permissions {
    ($($variant:ident => $name:literal),+ $(,)?) => {
        /// One kind of action. A level grants a set of these.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
        pub enum Permission {
            $(#[serde(rename = $name)] $variant),+
        }

        impl Permission {
            /// Every permission, in the order a level lists them.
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
    TeamsManage => "teams.manage",
    FlagTemplatesManage => "flag-templates.manage",
    StandingExclusionsManage => "standing-exclusions.manage",
}

/// What a key, a person or a plugin may do in one project. A system admin is a project
/// admin in every project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Reads flags, devices, groups, fields and the change log.
    Viewer,
    /// A viewer that also creates flags and changes those they or one of their teams own.
    Member,
    /// Everything in the project.
    ProjectAdmin,
}

impl Level {
    /// Every level, from the least to the most.
    pub const ALL: [Level; 3] = [Level::Viewer, Level::Member, Level::ProjectAdmin];

    /// The level's name, as the tables and the API spell it.
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Viewer => "viewer",
            Level::Member => "member",
            Level::ProjectAdmin => "project_admin",
        }
    }

    /// The level with this name, or `None`: a name this server does not know grants
    /// nothing.
    pub fn named(name: &str) -> Option<Level> {
        Level::ALL.into_iter().find(|level| level.as_str() == name)
    }

    /// The level as a refusal names who has it: `a member`.
    fn called(self) -> &'static str {
        match self {
            Level::Viewer => "a viewer",
            Level::Member => "a member",
            Level::ProjectAdmin => "a project admin",
        }
    }

    /// What the level lets a caller do. A member does the flags' part only on the flags
    /// they own.
    pub fn permissions(self) -> &'static [Permission] {
        use Permission::*;
        const VIEWER: &[Permission] = &[DevicesRead, ChangeLogRead];
        const MEMBER: &[Permission] = &[
            DevicesRead,
            ChangeLogRead,
            FlagsCreate,
            FlagsClose,
            FlagsDelete,
            FlagsLimits,
            FlagsSet,
            FlagsSetAll,
            FlagsDisable,
            FlagsRetry,
            FlagsOwners,
        ];
        match self {
            Level::Viewer => VIEWER,
            Level::Member => MEMBER,
            Level::ProjectAdmin => Permission::ALL,
        }
    }

    /// Whether a caller of the level changes only the flags it owns.
    pub fn own_flags(self) -> bool {
        self == Level::Member
    }
}

// The checks.

/// Why a caller without `needs` does not have it.
fn lacking(caller: &Caller, needs: &str) -> String {
    let has = match caller.level {
        None => "has no level: a project admin gives it one".to_owned(),
        Some(level) => format!("is {}", level.called()),
    };
    format!("this needs {needs}, and {} {has}", caller.called())
}

/// Refuses a caller with no level: what every level may read needs no permission.
pub fn any(caller: &Caller) -> Result<(), String> {
    match caller.level {
        Some(_) => Ok(()),
        None => Err(lacking(caller, "a level")),
    }
}

/// What a plugin never does, whatever its level: who may act and what is told of changes
/// are for people and their keys, so a plugin can't hand itself a key that outlives its grant.
const NOT_FOR_PLUGINS: &[Permission] = &[
    Permission::KeysManage,
    Permission::PeopleManage,
    Permission::TeamsManage,
];

/// Whether the caller's level grants `permission`.
pub fn has(caller: &Caller, permission: Permission) -> bool {
    let plugin = caller.holder == Holder::Plugin && NOT_FOR_PLUGINS.contains(&permission);
    !plugin
        && caller
            .level
            .is_some_and(|level| level.permissions().contains(&permission))
}

/// Refuses a caller whose level does not grant `permission`.
pub fn permission(caller: &Caller, permission: Permission) -> Result<(), String> {
    if has(caller, permission) {
        return Ok(());
    }
    if caller.holder == Holder::Plugin && NOT_FOR_PLUGINS.contains(&permission) {
        return Err(not_for_plugins(caller));
    }
    Err(lacking(
        caller,
        &format!("the permission {}", permission.as_str()),
    ))
}

fn not_for_plugins(caller: &Caller) -> String {
    format!(
        "{} can't manage keys, people, teams, webhooks or decision hooks: no plugin does, \
         whatever its level",
        caller.called()
    )
}

/// Refuses a plugin, for managing webhooks and decision hooks, which a plugin never does
/// whatever its level.
pub fn not_a_plugin(caller: &Caller) -> Result<(), String> {
    if caller.holder == Holder::Plugin {
        return Err(not_for_plugins(caller));
    }
    Ok(())
}

/// Refuses a caller that does not manage the server (IOF-239).
pub fn system_admin(caller: &Caller) -> Result<(), String> {
    if caller.system_admin {
        return Ok(());
    }
    Err(format!(
        "this needs a system admin, and {} is not one",
        caller.called()
    ))
}

/// Refuses a caller who is not a project admin, which system admins are in every project,
/// for what reaches every flag or device of the project (IOF-216, IOF-237).
pub fn admin(caller: &Caller) -> Result<(), String> {
    if caller.level == Some(Level::ProjectAdmin) {
        return Ok(());
    }
    Err(lacking(caller, "a project admin"))
}

/// The refusal of a change to a flag a member does not own.
pub fn ownership(caller: &Caller, flag: &str) -> String {
    format!(
        "this needs ownership of the flag \"{flag}\", and {} is a member, who changes only \
         the flags they or their teams own",
        caller.called()
    )
}
