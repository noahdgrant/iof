//! `iof`, the operator's command-line tool (IOF-44). It has one command for each route of
//! the operator API, and makes each call through the `iof-client` crate, so the command,
//! the crate and the API can't drift: see "Operator API" in `design/server/v1.2.md` and
//! `design/rust/v1.md`. What a command prints is the route's answer, described by the
//! server's OpenAPI document (`iof api show`).

use clap::{Parser, Subcommand, ValueEnum};
use iof_client::{Access, Client, FirmwareLimit, Limits, Scope};
use serde::Serialize;
use serde_json::Value;

#[derive(Parser)]
#[command(
    name = "iof",
    version,
    about = "Turn flags on and off through an IoF server's operator API",
    after_help = "\
Settings:
  IOF_SERVER  The server's URL, such as https://iof.example.net (or --server)
  IOF_KEY     An operator key. It is read only from the environment, so it never shows in a
              process list

Output:
  A command prints the route's JSON answer on stdout, as the server's OpenAPI document
  (`iof api show`) describes it, and prints nothing when the route answers with no body.
  Errors go to stderr.

Exit codes:
  0  done
  1  the server refused the request
  2  iof could not run: a usage mistake, a missing setting, no answer from the
     server, or a change the server may have applied before its answer failed

Example:
  IOF_SERVER=https://iof.example.net IOF_KEY=... iof flag set dark-mode on --group beta"
)]
pub struct Cli {
    /// The server's URL
    #[arg(long, env = "IOF_SERVER", global = true, hide_env_values = true)]
    pub server: Option<String>,

    #[command(subcommand)]
    pub command: Noun,
}

#[derive(Subcommand)]
pub enum Noun {
    /// Create, set, kill and remove flags
    #[command(subcommand)]
    Flag(FlagVerb),
    /// Create groups and set their devices
    #[command(subcommand)]
    Group(GroupVerb),
    /// List, show and remove devices, and ask one for a full report
    #[command(subcommand)]
    Device(DeviceVerb),
    /// Create, list, change and revoke operator and connector keys
    #[command(subcommand)]
    Key(KeyVerb),
    /// List the people who sign in to the web UI, and set their access
    #[command(subcommand)]
    Person(PersonVerb),
    /// Read the change log
    #[command(subcommand, name = "change-log")]
    ChangeLog(ChangeLogVerb),
    /// Read the operator API's OpenAPI document
    #[command(subcommand)]
    Api(ApiVerb),
}

#[derive(Subcommand)]
pub enum FlagVerb {
    /// List every flag with its kill, limits and settings
    #[command(after_help = "Example:\n  iof flag list")]
    List,
    /// Create a flag. A name already used is refused
    #[command(after_help = "Example:\n  iof flag new dark-mode --description \"A darker screen\"")]
    New {
        name: String,
        /// What the flag turns on
        #[arg(long, default_value = "")]
        description: String,
    },
    /// Remove a flag with its settings, limits, kill and retries
    #[command(after_help = "Example:\n  iof flag remove dark-mode --yes")]
    Remove {
        name: String,
        /// Confirm the removal
        #[arg(long)]
        yes: bool,
    },
    /// Replace the flag's firmware and hardware limits. With none, the flag has no limits
    #[command(
        after_help = "Example:\n  iof flag limit dark-mode --firmware 2.0.0-rc1 --firmware-range 2.1.0.. --hardware B"
    )]
    Limit {
        name: String,
        /// A firmware version the flag may run on, exactly
        #[arg(long = "firmware", value_name = "VERSION")]
        firmware: Vec<String>,
        /// A range of major.minor.patch versions the flag may run on: MIN..MAX, MIN.. or ..MAX
        #[arg(long = "firmware-range", value_name = "RANGE")]
        firmware_range: Vec<String>,
        /// A hardware revision the flag may run on
        #[arg(long = "hardware", value_name = "REVISION")]
        hardware: Vec<String>,
    },
    /// Set the flag on, off or unset, for all devices, a group or one device
    #[command(after_help = "Example:\n  iof flag set dark-mode on --group beta")]
    Set {
        name: String,
        value: Setting,
        /// Set it for this group instead of all devices
        #[arg(long, conflicts_with = "device")]
        group: Option<String>,
        /// Set it for this device instead of all devices
        #[arg(long)]
        device: Option<String>,
    },
    /// Kill the flag: off on every device, whatever its settings say
    #[command(after_help = "Example:\n  iof flag kill dark-mode")]
    Kill { name: String },
    /// Lift the kill. Unless the server keeps settings on lift, this clears the flag's settings
    #[command(after_help = "Example:\n  iof flag lift dark-mode --yes")]
    Lift {
        name: String,
        /// Confirm the lift
        #[arg(long)]
        yes: bool,
    },
    /// Retry the flag on one device, or on every device that reverted it
    #[command(after_help = "Example:\n  iof flag retry dark-mode --device sensor-17")]
    Retry {
        name: String,
        /// Retry on this device only
        #[arg(long)]
        device: Option<String>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Setting {
    On,
    Off,
    Unset,
}

#[derive(Subcommand)]
pub enum GroupVerb {
    /// List every group you reach, with its devices
    #[command(after_help = "Example:\n  iof group list")]
    List,
    /// Create a group
    #[command(after_help = "Example:\n  iof group new beta")]
    New { name: String },
    /// Replace the group's devices. With none, the group is emptied
    #[command(after_help = "Example:\n  iof group set beta sensor-17 sensor-18")]
    Set { name: String, devices: Vec<String> },
}

#[derive(Subcommand)]
pub enum DeviceVerb {
    /// List every device that has checked in
    #[command(after_help = "Example:\n  iof device list")]
    List,
    /// Show one device: versions, key IDs, each flag's state and pending changes
    #[command(after_help = "Example:\n  iof device show sensor-17")]
    Show { id: String },
    /// Remove a device with its settings and group membership
    #[command(after_help = "Example:\n  iof device remove sensor-17 --yes")]
    Remove {
        id: String,
        /// Confirm the removal
        #[arg(long)]
        yes: bool,
    },
    /// Ask the device for a full report at its next check-in
    #[command(after_help = "Example:\n  iof device report sensor-17")]
    Report { id: String },
}

/// What a new key is: an operator key with one of the roles, or a connector key.
#[derive(Clone, Copy, ValueEnum)]
pub enum KeyKind {
    /// Reads what it reaches, and revokes its own key
    Viewer,
    /// Changes flags and their settings
    Operator,
    /// Manages keys, and does everything an operator does
    Admin,
    /// Reaches only the check-in call
    Connector,
}

/// A role an operator key can have.
#[derive(Clone, Copy, ValueEnum)]
pub enum Role {
    /// Reads what it reaches, and revokes its own key
    Viewer,
    /// Changes flags and their settings
    Operator,
    /// Manages keys, and does everything an operator does
    Admin,
}

impl From<Role> for iof_client::Role {
    fn from(role: Role) -> Self {
        match role {
            Role::Viewer => iof_client::Role::Viewer,
            Role::Operator => iof_client::Role::Operator,
            Role::Admin => iof_client::Role::Admin,
        }
    }
}

#[derive(Subcommand)]
pub enum KeyVerb {
    /// Create an operator key with a role, or a connector key. The key is printed once and
    /// never again
    #[command(after_help = "Example:\n  iof key new bob operator --group beta")]
    New {
        name: String,
        /// The role of an operator key, or connector
        kind: KeyKind,
        /// Limit the key to this group's devices. Repeat for more; with none, the key
        /// reaches every device
        #[arg(long = "group", value_name = "GROUP")]
        groups: Vec<String>,
    },
    /// List every key you manage, revoked ones included
    #[command(after_help = "Example:\n  iof key list")]
    List,
    /// Replace an operator key's role and groups
    #[command(after_help = "Example:\n  iof key set 3 viewer --group beta")]
    Set {
        id: i64,
        role: Role,
        /// Limit the key to this group's devices. Repeat for more; with none, the key
        /// reaches every device
        #[arg(long = "group", value_name = "GROUP")]
        groups: Vec<String>,
    },
    /// Revoke a key, after which it is refused
    #[command(after_help = "Example:\n  iof key revoke 3 --yes")]
    Revoke {
        id: i64,
        /// Confirm the revocation
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
pub enum PersonVerb {
    /// List every person who has signed in to the web UI that you manage
    #[command(after_help = "Example:\n  iof person list")]
    List,
    /// Set a person's role and groups in IoF, so sign-in no longer takes them from the
    /// identity provider
    #[command(after_help = "Example:\n  iof person set 2 operator --group beta")]
    Set {
        id: i64,
        role: Role,
        /// Limit the person to this group's devices. Repeat for more; with none, the person
        /// reaches every device
        #[arg(long = "group", value_name = "GROUP")]
        groups: Vec<String>,
    },
}

#[derive(Subcommand)]
pub enum ChangeLogVerb {
    /// Show every change, oldest first
    #[command(after_help = "Example:\n  iof change-log show")]
    Show,
}

#[derive(Subcommand)]
pub enum ApiVerb {
    /// Show the operator API's OpenAPI document
    #[command(after_help = "Example:\n  iof api show")]
    Show,
}

/// Why a command did not do what was asked.
#[derive(Debug, PartialEq)]
pub enum Error {
    /// The call failed. Exit 1 when the server refused it, otherwise 2.
    Client(iof_client::Error),
    /// The command could not run: a usage mistake or a missing setting. Exit 2.
    CannotRun(String),
}

impl Error {
    pub fn exit_code(&self) -> u8 {
        match self {
            Error::Client(error) if error.status().is_some() => 1,
            _ => 2,
        }
    }
}

impl From<iof_client::Error> for Error {
    fn from(error: iof_client::Error) -> Self {
        Error::Client(error)
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Client(error) => error.fmt(formatter),
            Error::CannotRun(message) => formatter.write_str(message),
        }
    }
}

/// Refuses a destructive command run without `--yes`, saying what it would destroy.
fn confirmed(yes: bool, what: String) -> Result<(), Error> {
    if yes {
        Ok(())
    } else {
        Err(Error::CannotRun(format!(
            "this {what}; run it again with --yes to do it"
        )))
    }
}

/// The role with the groups given by `--group`, none meaning every device.
fn access(role: Role, groups: &[String]) -> Access {
    Access {
        role: role.into(),
        groups: (!groups.is_empty()).then(|| groups.to_vec()),
    }
}

/// `MIN..MAX`, `MIN..` or `..MAX` as a firmware limit. The server checks the versions.
fn range(text: &str) -> Result<FirmwareLimit, Error> {
    let bad = || {
        Error::CannotRun(format!(
            "the firmware range \"{text}\" is not MIN..MAX, MIN.. or ..MAX"
        ))
    };
    let (min, max) = text.split_once("..").ok_or_else(bad)?;
    let end = |end: &str| (!end.is_empty()).then(|| end.to_owned());
    let (min, max) = (end(min), end(max));
    if min.is_none() && max.is_none() {
        return Err(bad());
    }
    Ok(FirmwareLimit::Range { min, max })
}

/// The route's answer as JSON, or `None` for a route that answers with no body.
fn printed(answer: impl Serialize) -> Result<Option<Value>, Error> {
    serde_json::to_value(answer)
        .map(Some)
        .map_err(|error| Error::CannotRun(format!("cannot print the answer: {error}")))
}

/// Runs the command through `client` and returns the route's answer, or `None` when it
/// has no body.
pub async fn run(client: &Client, command: &Noun) -> Result<Option<Value>, Error> {
    match command {
        Noun::Flag(verb) => match verb {
            FlagVerb::List => printed(client.flags().await?),
            FlagVerb::New { name, description } => {
                printed(client.create_flag(name, description).await?)
            }
            FlagVerb::Remove { name, yes } => {
                confirmed(
                    *yes,
                    format!("removes flag \"{name}\" with its settings, limits, kill and retries"),
                )?;
                client.remove_flag(name).await?;
                Ok(None)
            }
            FlagVerb::Limit {
                name,
                firmware,
                firmware_range,
                hardware,
            } => {
                let mut limits = Limits {
                    firmware: firmware.iter().cloned().map(FirmwareLimit::Exact).collect(),
                    hardware: hardware.clone(),
                };
                for text in firmware_range {
                    limits.firmware.push(range(text)?);
                }
                client.set_limits(name, &limits).await?;
                Ok(None)
            }
            FlagVerb::Set {
                name,
                value,
                group,
                device,
            } => {
                let value = match value {
                    Setting::On => iof_client::Setting::On,
                    Setting::Off => iof_client::Setting::Off,
                    Setting::Unset => iof_client::Setting::Unset,
                };
                let scope = match (group, device) {
                    (Some(group), _) => Scope::Group(group),
                    (None, Some(device)) => Scope::Device(device),
                    (None, None) => Scope::AllDevices,
                };
                client.set_flag(name, scope, value).await?;
                Ok(None)
            }
            FlagVerb::Kill { name } => {
                client.kill_flag(name).await?;
                Ok(None)
            }
            FlagVerb::Lift { name, yes } => {
                confirmed(
                    *yes,
                    format!(
                        "lifts the kill on flag \"{name}\" and, unless the server keeps \
                         settings on lift, clears its settings"
                    ),
                )?;
                client.lift_kill(name).await?;
                Ok(None)
            }
            FlagVerb::Retry { name, device } => {
                printed(client.retry_flag(name, device.as_deref()).await?)
            }
        },
        Noun::Group(verb) => match verb {
            GroupVerb::List => printed(client.groups().await?),
            GroupVerb::New { name } => printed(client.create_group(name).await?),
            GroupVerb::Set { name, devices } => {
                client.set_group_devices(name, devices).await?;
                Ok(None)
            }
        },
        Noun::Device(verb) => match verb {
            DeviceVerb::List => printed(client.devices().await?),
            DeviceVerb::Show { id } => printed(client.device(id).await?),
            DeviceVerb::Remove { id, yes } => {
                confirmed(
                    *yes,
                    format!("removes device \"{id}\" with its settings and group membership"),
                )?;
                client.remove_device(id).await?;
                Ok(None)
            }
            DeviceVerb::Report { id } => {
                client.request_report(id).await?;
                Ok(None)
            }
        },
        Noun::Key(verb) => match verb {
            KeyVerb::New { name, kind, groups } => {
                let role = match kind {
                    KeyKind::Viewer => Role::Viewer,
                    KeyKind::Operator => Role::Operator,
                    KeyKind::Admin => Role::Admin,
                    KeyKind::Connector if groups.is_empty() => {
                        return printed(
                            client
                                .create_key(name, iof_client::KeyKind::Connector, None)
                                .await?,
                        );
                    }
                    KeyKind::Connector => {
                        return Err(Error::CannotRun(
                            "a connector key has no role and no groups, so it takes no --group"
                                .to_owned(),
                        ));
                    }
                };
                let access = access(role, groups);
                printed(
                    client
                        .create_key(name, iof_client::KeyKind::Operator, Some(&access))
                        .await?,
                )
            }
            KeyVerb::List => printed(client.keys().await?),
            KeyVerb::Set { id, role, groups } => {
                client.set_key_access(*id, &access(*role, groups)).await?;
                Ok(None)
            }
            KeyVerb::Revoke { id, yes } => {
                confirmed(*yes, format!("revokes key {id}, after which it is refused"))?;
                client.revoke_key(*id).await?;
                Ok(None)
            }
        },
        Noun::Person(verb) => match verb {
            PersonVerb::List => printed(client.people().await?),
            PersonVerb::Set { id, role, groups } => {
                client
                    .set_person_access(*id, &access(*role, groups))
                    .await?;
                Ok(None)
            }
        },
        Noun::ChangeLog(ChangeLogVerb::Show) => printed(client.change_log().await?),
        Noun::Api(ApiVerb::Show) => printed(client.openapi().await?),
    }
}
