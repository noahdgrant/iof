//! A client for the operator API of an IoF server (IOF-157): flags and their owners, groups,
//! devices, keys and the people who sign in to the web UI with their roles, and teams
//! (`design/roles.md`), webhooks (`design/webhooks.md`), decision
//! hooks (`design/decision-hooks.md`), custom fields and the groups they define
//! (`design/fields/decisions/2026-12-10-fields-devices-report.md`), standing exclusions
//! (IOF-400), import and export (`design/import.md`), and the change log.
//! Each method is one route of the API, as
//! "Operator API" in `design/server.md` lists them, and answers with that route's
//! answer or the API's error as a Rust type. The `iof` command makes every call through it
//! (IOF-44).
//! [`Client::request`] calls a route by its path, for `iof mcp` (`design/mcp.md`).
//!
//! A call acts in the key's own project, or in the one [`Client::in_project`] names
//! (`design/projects.md`).
//!
//! ```no_run
//! # async fn example() -> Result<(), iof_client::Error> {
//! use std::time::Duration;
//! use iof_client::{Client, Scope, Setting};
//!
//! let client = Client::new(
//!     "https://iof.example.net",
//!     "operator-key",
//!     Duration::from_secs(1),
//!     Duration::from_secs(30),
//! )?;
//! client.set_flag("dark-mode", Scope::Group("beta"), Setting::On).await?;
//! # Ok(())
//! # }
//! ```

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use percent_encoding::percent_decode_str;
use reqwest::header::{CONTENT_TYPE, HeaderMap, HeaderValue, RETRY_AFTER};
use reqwest::{Method, StatusCode, Url};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// How many times a call that fails for a reason that can pass is made before giving up.
pub const ATTEMPTS: u32 = 3;

/// Why a call did not do what was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// 400: the server refused what was sent, such as an empty name or a bad version.
    BadRequest(String),
    /// 401: the key is missing, unknown or revoked.
    Unauthorized(String),
    /// 403: the key may not make this call: its role does not allow it, it is an editor and
    /// does not own the flag, or it is a connector key. The message says what the call
    /// needed.
    Forbidden(String),
    /// 404: nothing has the name or ID given.
    NotFound(String),
    /// 409: the name is in use, or the call does not fit the flag's state.
    Conflict(String),
    /// Any other error status, such as 408, 413, 429 or a 5xx, with the server's reason, or
    /// "no reason given" when the answer carried none (a proxy's, say).
    Status { status: u16, message: String },
    /// A call that changes something failed in a way that leaves it unknown whether the
    /// server applied it. Check before making it again.
    MaybeApplied(String),
    /// No answer, or an answer that broke off.
    Unreachable(String),
    /// The answer is not one the operator API gives: not JSON, or not the route's shape.
    InvalidAnswer(String),
    /// The call cannot be made: the server URL or a name cannot be used.
    InvalidRequest(String),
}

impl Error {
    /// The HTTP status of an error the server answered with, or `None` for any other.
    pub fn status(&self) -> Option<u16> {
        match self {
            Error::BadRequest(_) => Some(400),
            Error::Unauthorized(_) => Some(401),
            Error::Forbidden(_) => Some(403),
            Error::NotFound(_) => Some(404),
            Error::Conflict(_) => Some(409),
            Error::Status { status, .. } => Some(*status),
            _ => None,
        }
    }

    fn refused(status: u16, message: String) -> Self {
        match status {
            400 => Error::BadRequest(message),
            401 => Error::Unauthorized(message),
            403 => Error::Forbidden(message),
            404 => Error::NotFound(message),
            409 => Error::Conflict(message),
            status => Error::Status { status, message },
        }
    }

    /// The server's reason for a refusal, or the whole message for any other error.
    fn message(&self) -> &str {
        match self {
            Error::BadRequest(message)
            | Error::Unauthorized(message)
            | Error::Forbidden(message)
            | Error::NotFound(message)
            | Error::Conflict(message)
            | Error::Status { message, .. }
            | Error::MaybeApplied(message)
            | Error::Unreachable(message)
            | Error::InvalidAnswer(message)
            | Error::InvalidRequest(message) => message,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.status() {
            Some(status) => write!(
                formatter,
                "the server refused the request ({status}): {}",
                self.message()
            ),
            None => formatter.write_str(self.message()),
        }
    }
}

impl std::error::Error for Error {}

/// A flag's setting at one level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    On,
    Off,
    /// No setting at this level, so a lower-precedence level decides.
    Unset,
    /// On for this share, from 0 to 100, of the devices of all devices or a group. All
    /// devices' is off for the rest; a group's leaves the rest to their other groups, and
    /// is off for them only when none turns it on, so 0% is not off. The server refuses it
    /// for one device, and above 100.
    Percentage(u8),
}

/// The value the API takes: `on`, `off`, `unset` or a percentage such as `25%`.
impl Serialize for Setting {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Setting::On => serializer.serialize_str("on"),
            Setting::Off => serializer.serialize_str("off"),
            Setting::Unset => serializer.serialize_str("unset"),
            Setting::Percentage(share) => serializer.collect_str(&format_args!("{share}%")),
        }
    }
}

/// Whether a flag is active, or how it is closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlagState {
    Active,
    /// Closed with its behaviour left in: on for every device that declares it, so the
    /// firmware drops the check and keeps the behaviour.
    Kept,
    /// Closed with its behaviour taken out: off on every device, so the firmware drops both.
    Dropped,
}

impl FlagState {
    /// As the API names it.
    pub fn as_str(self) -> &'static str {
        match self {
            FlagState::Active => "active",
            FlagState::Kept => "kept",
            FlagState::Dropped => "dropped",
        }
    }
}

/// Which part of a list to answer, searched and sorted how. The default asks for the
/// whole list in its own order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Page {
    /// The most items to answer with. `None` answers the whole list.
    pub limit: Option<u64>,
    /// The `next_cursor` of the page before. It needs a `limit`, and the same `sort`.
    pub cursor: Option<String>,
    /// Text to search the list for.
    pub search: Option<String>,
    /// A sort the list takes, such as `name`, with a leading `-` for the other way round.
    pub sort: Option<String>,
}

impl Page {
    fn query(&self) -> Query {
        let mut query = Query::new();
        add(&mut query, "limit", self.limit);
        add(&mut query, "cursor", self.cursor.as_deref());
        add(&mut query, "q", self.search.as_deref());
        add(&mut query, "sort", self.sort.as_deref());
        query
    }
}

/// A call's query parameters.
type Query = Vec<(&'static str, String)>;

fn add(query: &mut Query, name: &'static str, value: Option<impl ToString>) {
    query.extend(value.map(|value| (name, value.to_string())));
}

/// Which flags [`Client::find_flags`] answers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FlagQuery {
    pub page: Page,
    pub state: Option<FlagState>,
    pub disabled: Option<bool>,
    pub frozen: Option<bool>,
    /// Flags this key, person, team or plugin is listed as an owner of.
    pub owner: Option<Party>,
    /// Flags with a setting for this group.
    pub group: Option<String>,
    /// Whether each flag has its `counts` and `rollouts`. They take the longer the larger
    /// the fleet.
    pub counts: bool,
}

/// The flags [`Client::narrow_limits`] and [`Client::set_flags`] choose: every flag with
/// `all`, or those that every criterion given holds for. Give `all` or at least one criterion.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FlagSelector {
    pub all: bool,
    /// These flags, each of which must exist.
    pub names: Option<Vec<String>>,
    /// A name pattern, in which `*` stands for any text and `?` for any one character.
    pub name: Option<String>,
    pub state: Option<FlagState>,
    /// The flag template a flag was made from.
    pub template: Option<String>,
    pub owner: Option<Party>,
    /// A flag field's name and value.
    pub field: Option<(String, String)>,
}

impl FlagSelector {
    fn body(&self) -> Value {
        let mut body = json!({});
        if self.all {
            body["all"] = json!(true);
        }
        if let Some(names) = &self.names {
            body["names"] = json!(names);
        }
        if let Some(name) = &self.name {
            body["name"] = json!(name);
        }
        if let Some(state) = self.state {
            body["state"] = json!(state.as_str());
        }
        if let Some(template) = &self.template {
            body["template"] = json!(template);
        }
        if let Some(owner) = self.owner {
            body["owner"] = json!(format!("{}:{}", owner.kind.as_str(), owner.id));
        }
        if let Some((name, value)) = &self.field {
            body["field"] = json!(format!("{name}={value}"));
        }
        body
    }
}

/// Which keys [`Client::find_keys`] answers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyQuery {
    pub page: Page,
    /// Keys that are revoked, or are not.
    pub revoked: Option<bool>,
    /// Only the key with this ID.
    pub id: Option<i64>,
}

/// Which people [`Client::find_people`] answers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PersonQuery {
    pub page: Page,
    /// Only the person with this ID.
    pub id: Option<i64>,
}

/// What is wrong with a device, as [`Client::find_devices`] filters by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Health {
    /// Neither of the others.
    Ok,
    /// It reports a flag it reverted.
    Reverted,
    /// It refused its latest flag set.
    Refused,
}

impl Health {
    fn as_str(self) -> &'static str {
        match self {
            Health::Ok => "ok",
            Health::Reverted => "reverted",
            Health::Refused => "refused",
        }
    }
}

/// Which devices [`Client::find_devices`] answers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeviceQuery {
    pub page: Page,
    pub health: Option<Health>,
    /// Devices on any of these firmware versions; on any version where it is empty.
    pub firmware: Vec<String>,
    /// Devices of any of these hardware revisions; of any revision where it is empty.
    pub hardware: Vec<String>,
    /// Devices that meet every one of these conditions, each as [`Condition::Line`] has it.
    pub conditions: Vec<String>,
    /// Devices whose last check-in is before this time, in Unix milliseconds.
    pub checked_in_before: Option<i64>,
    /// Devices whose last check-in is at this time, in Unix milliseconds, or later.
    pub checked_in_after: Option<i64>,
    pub group: Option<String>,
    /// Devices that keep this flag while it is frozen.
    pub keeps: Option<String>,
    /// Devices whose last report has this flag, in `state` when it is given.
    pub flag: Option<String>,
    /// Devices whose last report has `flag` in this state. It needs `flag`.
    pub state: Option<Reported>,
}

/// A state a device reports a flag in, as [`Client::find_devices`] filters by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reported {
    Off,
    OnTrial,
    Confirmed,
    Reverted,
}

impl Reported {
    fn as_str(self) -> &'static str {
        match self {
            Reported::Off => "off",
            Reported::OnTrial => "on_trial",
            Reported::Confirmed => "confirmed",
            Reported::Reverted => "reverted",
        }
    }
}

/// Which entries [`Client::find_change_log`] answers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChangeLogQuery {
    pub page: Page,
    /// Entries about this flag.
    pub flag: Option<String>,
    /// Entries of changes made under this name.
    pub by: Option<String>,
    /// Entries of changes made by the holder of this kind (`key`, `person` or `plugin`) and
    /// ID, which a name does not say. Both or neither.
    pub by_holder: Option<(String, i64)>,
    /// Entries of this action, such as `disable_flag`.
    pub action: Option<String>,
}

/// A list, or one page of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Paged<T> {
    #[serde(flatten)]
    pub list: T,
    /// With a limit, how many items the filters leave on every page together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
    /// With a limit, the next page's cursor. The last page has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

/// What counts as stale in [`Client::stale_flags`]. IoF sets no default, so with all
/// `None` no flag is stale.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StaleCriteria {
    /// Days in the state after which a flag in it is stale.
    pub active_days: Option<u32>,
    pub kept_days: Option<u32>,
    pub dropped_days: Option<u32>,
    /// Stale when at least this percentage of the devices declaring the flag have it on.
    pub on_at_least: Option<u8>,
    /// Stale when at most this percentage of the devices declaring the flag have it on.
    pub on_at_most: Option<u8>,
    /// Stale when no device on this version or later declares the flag.
    pub not_declared_from: Option<String>,
}

impl StaleCriteria {
    fn query(&self) -> Vec<(&'static str, String)> {
        let text = |value: Option<u32>| value.map(|value| value.to_string());
        [
            ("active_days", text(self.active_days)),
            ("kept_days", text(self.kept_days)),
            ("dropped_days", text(self.dropped_days)),
            ("on_at_least", text(self.on_at_least.map(u32::from))),
            ("on_at_most", text(self.on_at_most.map(u32::from))),
            ("not_declared_from", self.not_declared_from.clone()),
        ]
        .into_iter()
        .filter_map(|(name, value)| Some((name, value?)))
        .collect()
    }
}

/// The stale report: every flag, ordered by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StaleFlags {
    pub flags: Vec<StaleFlag>,
}

/// One flag of the stale report, counted over the devices the caller reaches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StaleFlag {
    pub name: String,
    pub state: FlagState,
    pub state_since: i64,
    pub age_days: u64,
    /// The devices that have checked in.
    pub devices: u64,
    /// Of those, the ones whose firmware declares the flag.
    pub declaring: u64,
    /// Of those declaring it, the ones that report it on.
    pub on: u64,
    /// `None` when no device declares the flag.
    pub on_percent: Option<u64>,
    pub versions: Vec<DeclaringVersion>,
    /// The criteria the flag meets: `age`, `on_at_least`, `on_at_most` and
    /// `not_declared_from`.
    pub stale: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeclaringVersion {
    /// `None` for a device that reported no version.
    pub firmware_version: Option<String>,
    pub devices: u64,
}

/// Where a setting applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope<'a> {
    AllDevices,
    Group(&'a str),
    Device(&'a str),
}

/// A change to a flag, for [`Client::preview_flag`]. Each takes what the method that makes
/// the change takes.
#[derive(Debug, Clone, Copy)]
pub enum FlagChange<'a> {
    Set {
        scope: Scope<'a>,
        setting: Setting,
    },
    Disable,
    Enable,
    Limits(&'a Limits),
    Retry {
        device: Option<&'a str>,
    },
    /// Closes the flag as kept or dropped, or reopens it for [`FlagState::Active`].
    State(FlagState),
    Freeze,
    Unfreeze,
    Delete {
        force: bool,
    },
}

impl FlagChange<'_> {
    /// The body the preview route takes.
    fn body(&self) -> Value {
        match *self {
            FlagChange::Set { scope, setting } => {
                let mut body = json!({"change": "set", "value": setting});
                match scope {
                    Scope::AllDevices => {}
                    Scope::Group(group) => body["group"] = json!(group),
                    Scope::Device(device) => body["device"] = json!(device),
                }
                body
            }
            FlagChange::Disable => json!({"change": "disable"}),
            FlagChange::Enable => json!({"change": "enable"}),
            FlagChange::Limits(limits) => {
                let mut body = json!(limits);
                body["change"] = json!("limits");
                body
            }
            FlagChange::Retry { device: None } => json!({"change": "retry"}),
            FlagChange::Retry {
                device: Some(device),
            } => json!({"change": "retry", "device": device}),
            FlagChange::State(FlagState::Active) => json!({"change": "reopen"}),
            FlagChange::State(outcome) => json!({"change": "close", "outcome": outcome}),
            FlagChange::Freeze => json!({"change": "freeze"}),
            FlagChange::Unfreeze => json!({"change": "unfreeze"}),
            FlagChange::Delete { force } => json!({"change": "delete", "force": force}),
        }
    }
}

/// The kind of key to create.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyKind {
    Operator,
    Connector,
}

/// The answer of a route as `T`.
fn decode<T: DeserializeOwned>(status: StatusCode, answer: Option<Value>) -> Result<T, Error> {
    serde_json::from_value(answer.unwrap_or(Value::Null)).map_err(|error| {
        Error::InvalidAnswer(format!(
            "the server's answer ({status}) is not the one the operator API gives: {error}"
        ))
    })
}

/// What an operator key, a person or a plugin may do in a project (`design/roles.md`). A
/// system admin is a project admin in every project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Reads flags, devices, groups, fields and the change log.
    Viewer,
    /// A viewer that also creates flags and changes those they or one of their teams own.
    Editor,
    /// Everything in the project.
    ProjectAdmin,
}

impl Role {
    /// The role's name as the API spells it: `viewer`, `editor` or `project_admin`.
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Viewer => "viewer",
            Role::Editor => "editor",
            Role::ProjectAdmin => "project_admin",
        }
    }
}

/// What carries a custom field. Devices' and flags' fields are defined apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldTarget {
    Device,
    Flag,
}

impl FieldTarget {
    fn as_str(self) -> &'static str {
        match self {
            FieldTarget::Device => "device",
            FieldTarget::Flag => "flag",
        }
    }
}

/// Custom field values, by field name.
pub type Fields = std::collections::BTreeMap<String, String>;

/// The names of the fields defined for devices and for flags, each sorted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldDefinitions {
    pub device: Vec<String>,
    pub flag: Vec<String>,
    /// The device fields marked as versions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub versions: Vec<String>,
    /// The device fields devices report, which no operator sets.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reported: Vec<String>,
    /// The device fields the connector sets with a device's check-in, which no operator
    /// sets.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub connector: Vec<String>,
    /// The device fields the project's field source, a plugin, sets at a device's check-in,
    /// which no operator sets.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plugin: Vec<String>,
    /// The device fields that must be known.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub must_be_known: Vec<String>,
    /// The device fields that make a group of each of their values, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub makes_groups: BTreeMap<String, GroupLimit>,
    /// The values each field that lists them may take.
    #[serde(default, skip_serializing_if = "FieldChoices::is_empty")]
    pub choices: FieldChoices,
}

/// The values each field that lists them may take, by what carries it and its name, in the
/// order they are offered.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldChoices {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub device: BTreeMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub flag: BTreeMap<String, Vec<String>>,
}

impl FieldChoices {
    pub fn is_empty(&self) -> bool {
        self.device.is_empty() && self.flag.is_empty()
    }
}

/// How many groups a field that makes groups may make.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupLimit {
    /// None for no limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_groups: Option<u64>,
}

/// A field, as defined.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    /// `device` or `flag`.
    pub on: String,
    pub name: String,
    /// The field holds a version, so conditions may compare it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub version: bool,
    /// Devices report its values, and no operator sets them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reported: bool,
    /// The connector sets its values with a device's check-in, and no operator does.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub connector: bool,
    /// The project's field source, a plugin, sets its values at a device's check-in, and no
    /// operator does.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub plugin: bool,
    /// Whether a device with no value for it gets off a flag that a group using it sets
    /// off, or to a percentage under 100%. Always given for a field the connector or a
    /// plugin sets,
    /// and otherwise only when it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub must_be_known: Option<bool>,
    /// A check-in that brings a value of it with no group makes the group `name=value`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub makes_groups: bool,
    /// How many groups it may make; None for no limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_groups: Option<u64>,
    /// The values it may take; None for any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choices: Option<Vec<String>>,
}

/// The parts of a field to change, for [`Client::edit_field`]. What is `None` stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct FieldEdit {
    /// The field's new name, which its values, groups' conditions and flag templates follow.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Whether the device field holds a version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<bool>,
    /// `Some(true)` for one of these three makes it who sets the device field's values, and
    /// `Some(false)` for the one that does leaves them to operators. A field the connector or
    /// a plugin comes to set needs `must_be_known`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reported: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connector: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub must_be_known: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub makes_groups: Option<bool>,
    /// `Some(None)` for no limit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_groups: Option<Option<u64>>,
    /// The values it may take, in the order they are offered; empty for any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub choices: Option<Vec<String>>,
    /// The parts as they were read, in the same terms: the edit is refused, as a conflict, if
    /// any has changed since, so it writes over no one else's change.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub was: Option<Box<FieldEdit>>,
}

/// What an edit of a field does to devices.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldPreview {
    /// The devices that have checked in and have no value for the device field.
    pub devices_without_value: u64,
    /// How many devices it turns some flag on or off for, each counted once.
    pub devices: u64,
    /// Each flag it turns on or off for some device, by name.
    pub flags: Vec<FieldFlag>,
}

/// What an edit of a field does to one flag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldFlag {
    pub flag: String,
    pub effect: FlagEffect,
}

/// Where a device's value of a field came from, and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldSource {
    /// Who sets the field: `operator`, `device`, `connector` or `plugin`.
    pub source: String,
    /// Who gave this value, as in `source`, when the field had another source then and the
    /// one it has now has given none yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub given_by: Option<String>,
    /// Unix milliseconds. None for a value set before IoF kept the time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<i64>,
}

/// What an owner of a flag or a member of a team is. A team's members are keys and people;
/// a plugin owns flags only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PartyKind {
    Key,
    Person,
    Team,
    Plugin,
}

impl PartyKind {
    fn as_str(self) -> &'static str {
        match self {
            PartyKind::Key => "key",
            PartyKind::Person => "person",
            PartyKind::Team => "team",
            PartyKind::Plugin => "plugin",
        }
    }
}

/// A key, person, team or plugin by its ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Party {
    pub kind: PartyKind,
    pub id: i64,
}

/// What a new flag starts with beside its name, for [`Client::create_flag_with`].
#[derive(Debug, Clone, Copy)]
pub struct NewFlag<'a> {
    /// What the flag turns on. Left out, it is the template's, or empty with none.
    pub description: Option<&'a str>,
    /// The flag template the flag starts from.
    pub template: Option<&'a str>,
    /// The flag's limits, which narrow the template's. Empty lists add none.
    pub limits: &'a Limits,
    /// The flag's custom field values. Each takes the place of the template's value of that
    /// field, `None` leaves the flag with none, and the template's others stay.
    pub fields: &'a BTreeMap<String, Option<String>>,
}

/// A flag to create with others, for [`Client::create_flags`].
#[derive(Debug, Clone, Copy)]
pub struct NamedFlag<'a> {
    pub name: &'a str,
    /// What the flag turns on. Left out, it is the template's, or empty with none.
    pub description: Option<&'a str>,
}

/// A flag's firmware and hardware limits. Empty lists mean no limits.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Limits {
    pub firmware: Vec<FirmwareLimit>,
    /// The hardware revisions the flag may run on.
    pub hardware: Vec<String>,
}

/// A firmware version the flag may run on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FirmwareLimit {
    /// This version, exactly.
    Exact(String),
    /// The versions of dot-separated numbers from `min` to `max`, both included. A missing
    /// end is open; the server refuses a range with neither.
    #[serde(untagged)]
    Range {
        #[serde(skip_serializing_if = "Option::is_none")]
        min: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        max: Option<String>,
    },
}

/// What a new flag starts with, as a flag template is given. Every part is optional.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct TemplateParts {
    pub description: String,
    pub limits: Limits,
    /// Owners beside whoever creates the flag.
    pub owners: Vec<Party>,
    pub fields: Fields,
    pub settings: TemplateSettings,
    /// What plugins attach to each flag made from it, which it gets a copy of. Each is
    /// checked against its schema and by its plugin when the template is saved.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
}

/// One plugin's attachment of a flag or a flag template: the plugin, the attachment's name
/// as the plugin declares it, and the value, which the attachment's schema describes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub plugin: String,
    pub name: String,
    pub value: Value,
}

/// An attachment as a flag or a flag template shows it. A flag in a list has neither
/// `title` nor `plugin_on`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownAttachment {
    pub plugin: String,
    pub name: String,
    pub value: Value,
    /// What the plugin calls it, or `None` when it no longer declares it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Whether the plugin is on in the project. One that is not keeps its attachments,
    /// does not check them, and still has them copied from a template.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin_on: Option<bool>,
}

/// The settings a flag template gives: for all devices and for groups, never for one
/// device.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct TemplateSettings {
    pub all_devices: Option<Setting>,
    /// By group name.
    pub groups: BTreeMap<String, Setting>,
}

// The answers. Each is the route's JSON answer, as the server's OpenAPI document describes
// it. A value the API takes from a fixed list is a string, so a server that adds a value
// does not break a client built before it.

/// A flag, as created.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flag {
    pub name: String,
    pub description: String,
    /// Unix milliseconds.
    pub created_at: i64,
}

/// A group, as created.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub name: String,
    /// Unix milliseconds.
    pub created_at: i64,
}

/// Every flag, ordered by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flags {
    pub flags: Vec<FlagDetail>,
}

/// Reads a member that may be null and must be there: one a server left out or calls by
/// another name is refused, not taken for null.
fn stated<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::deserialize(deserializer)
}

/// A flag with its limits, its settings at each level and whether it is disabled or frozen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlagDetail {
    pub name: String,
    pub description: String,
    /// Unix milliseconds.
    pub created_at: i64,
    pub state: FlagState,
    /// When the flag moved to its state, in Unix milliseconds.
    pub state_since: i64,
    /// Who disabled the flag and when, or `None` when it is not disabled.
    #[serde(deserialize_with = "stated")]
    pub disabled: Option<Disabled>,
    /// Who froze the flag and when, or `None` when it is not frozen.
    #[serde(deserialize_with = "stated")]
    pub frozen: Option<Frozen>,
    pub limits: ListedLimits,
    pub settings: Settings,
    /// The flag's devices, as [`Client::flag_status`] counts them. `None` unless
    /// [`FlagQuery::counts`] asked for it and the caller may read devices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counts: Option<FlagStatus>,
    /// `None` when the flag has no percentage the caller may count, and in a list that was
    /// not asked for counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rollouts: Option<Rollouts>,
    /// How many devices each group with a setting of the flag holds. Only in
    /// [`Client::flag`], and for a caller that may read devices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_sizes: Option<BTreeMap<String, u64>>,
    /// The change log's last entry about the flag, other than one of a refused change. Of an
    /// import's detail it has only the flag. `None` for a caller who may not read the log.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_change: Option<Entry>,
    pub owners: Vec<Owner>,
    /// The caller owns the flag, itself or through a team.
    pub owned: bool,
    /// The flag's custom field values.
    #[serde(default, skip_serializing_if = "Fields::is_empty")]
    pub fields: Fields,
    /// The flag template the flag was made from, which may have changed or gone since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    /// What plugins attach to the flag.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<ShownAttachment>,
}

/// How many devices a flag is on for, and how many report it in each state, counted over
/// the devices the caller reaches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlagStatus {
    /// Devices the flag resolves to on for.
    pub on_for: u64,
    pub on_trial: u64,
    pub confirmed: u64,
    pub reverted: RevertedCounts,
    /// Devices it is on for that report it neither on nor reverted.
    pub not_yet_reported: u64,
    /// Devices it is off for that report it on trial or confirmed, and so run it until they
    /// check in.
    pub turning_off: u64,
    /// Of the devices that declare it, those each standing exclusion keeps it off for, by
    /// group, each with `by` `standing` (IOF-400). A device several hold counts under each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub standing: Vec<KeptOff>,
}

/// Devices that report a flag reverted. A report need not say why, so the reasons can add
/// up to less than `devices`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevertedCounts {
    pub devices: u64,
    pub reset: u64,
    pub failure: u64,
    pub lost_contact: u64,
}

/// What the devices that report a flag reverted have in common, counted over the devices
/// the caller reaches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlagReverts {
    pub devices: u64,
    pub reasons: RevertReasons,
    /// How many run each firmware version, the most first.
    pub firmware: Vec<RevertsOf>,
    /// How many are each hardware revision, the most first.
    pub hardware: Vec<RevertsOf>,
}

/// How many devices reverted a flag for each reason. They add up to all of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevertReasons {
    pub reset: u64,
    pub failure: u64,
    pub lost_contact: u64,
    /// Whose report gave no reason.
    pub not_given: u64,
}

/// How many of the devices that reverted a flag share a firmware version or hardware
/// revision. `None` is for those that never reported one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevertsOf {
    pub value: Option<String>,
    pub devices: u64,
}

/// An owner of a flag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Owner {
    /// `key`, `person`, `team` or `plugin`.
    pub kind: String,
    pub id: i64,
    pub name: String,
}

/// What [`Client::edit_team`] does to a team's link to a provider group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TeamLink<'a> {
    Keep,
    To(&'a str),
    Unlink,
}

/// Every team, ordered by ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Teams {
    pub teams: Vec<Team>,
}

/// A team and its members.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Team {
    pub id: i64,
    pub name: String,
    /// The identity provider's group whose people join as they sign in.
    pub provider_group: Option<String>,
    pub members: Vec<Member>,
}

/// A member of a team, and why it is one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    /// `key` or `person`.
    pub kind: String,
    pub id: i64,
    pub name: String,
    pub by_hand: bool,
    pub from_provider: bool,
}

/// Who disabled a flag, and when in Unix milliseconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Disabled {
    pub by: String,
    pub at: i64,
}

/// Who froze a flag, and when in Unix milliseconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frozen {
    pub by: String,
    pub at: i64,
}

/// Every flag template, ordered by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Templates {
    pub templates: Vec<FlagTemplate>,
}

/// Whether the project requires every new flag to be created from a flag template.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateRequirement {
    pub required: bool,
}

/// What a new flag of the project can start from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlagTemplate {
    pub name: String,
    /// Unix milliseconds.
    pub created_at: i64,
    pub description: String,
    pub limits: ListedLimits,
    pub owners: Vec<Owner>,
    pub fields: Fields,
    pub settings: ListedTemplateSettings,
    /// What plugins attach to each flag made from it.
    #[serde(default)]
    pub attachments: Vec<ShownAttachment>,
}

/// A flag template's settings, each `on`, `off` or a percentage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListedTemplateSettings {
    #[serde(deserialize_with = "stated")]
    pub all_devices: Option<String>,
    /// By group name, for the groups the caller reaches.
    pub groups: BTreeMap<String, String>,
}

/// A flag's limits, as the server lists them. Each firmware limit is `{"exact": version}`
/// or `{"min": version, "max": version}` with at least one end.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListedLimits {
    #[serde(default)]
    pub firmware: Vec<Value>,
    #[serde(default)]
    pub hardware: Vec<String>,
}

/// For each target set to a percentage, how many of its devices are in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rollouts {
    pub all_devices: Option<Rollout>,
    /// By group name.
    pub groups: std::collections::BTreeMap<String, Rollout>,
}

/// How many of a target's devices a percentage takes in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rollout {
    #[serde(rename = "in")]
    pub taken: u64,
    /// The devices the percentage decides for: for all devices, those that have checked in,
    /// that the caller reaches and that no group or device setting of the flag decides for;
    /// for a group, its members.
    pub devices: u64,
}

/// A flag's settings, each `on`, `off` or, but for a device, a percentage such as `25%`.
/// A level with no setting is left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    pub all_devices: Option<String>,
    /// By group name, for the groups the caller reaches.
    pub groups: std::collections::BTreeMap<String, String>,
    /// By device ID, for the devices the caller reaches.
    pub devices: std::collections::BTreeMap<String, String>,
}

/// Every group the caller reaches, ordered by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Groups {
    pub groups: Vec<GroupDetail>,
}

/// A group and its device IDs, sorted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupDetail {
    pub name: String,
    /// Unix milliseconds.
    pub created_at: i64,
    pub devices: Vec<String>,
    /// For a group defined by fields that each equal a value, all of which a device must
    /// have: the API's `match`. Empty for any other group.
    #[serde(rename = "match", default, skip_serializing_if = "Fields::is_empty")]
    pub terms: Fields,
    /// For a group defined by fields in any other way, its conditions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<Condition>,
    /// One of the conditions is enough to be in the group; otherwise all must hold.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub any: bool,
    /// The field IoF made the group from, while it makes groups. Its condition can't
    /// change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made_by: Option<String>,
}

/// A condition of a group defined by fields, on a field or on `firmware.version`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Condition {
    /// One line, which the server reads: `name=value`, `name!=value`, `name in a,b`,
    /// `name not in a,b`, `name^=a,b`, `name>=version`, `name<version` or
    /// `name range MIN..MAX`. The server answers with the parts.
    Line(String),
    /// What the line says: the `op` is `equals`, `not_equals`, `at_least` or `below` with
    /// a `value`, `in`, `not_in` or `starts_with` with `values`, or `range` with `min` and
    /// `max`. `starts_with` holds when the value starts with one of them, compared as
    /// text, case included.
    Parts {
        field: String,
        op: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        values: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max: Option<String>,
    },
}

/// Every person the caller manages, ordered by ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct People {
    pub people: Vec<Person>,
}

/// A person who has signed in to the web UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    pub id: i64,
    pub issuer: String,
    pub subject: String,
    pub name: String,
    /// The person's role in the project; `None` until one is given. A system admin's is
    /// `project_admin`.
    pub role: Option<Role>,
    /// The person manages the server, as a project admin in every project.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub system_admin: bool,
    /// `provider` when sign-in sets the role, `iof` when a project admin does.
    pub access_from: String,
    /// Unix milliseconds.
    pub first_sign_in: i64,
    /// Unix milliseconds.
    pub last_sign_in: i64,
}

/// What a change to a flag reaches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preview {
    /// `all_devices`, every one that has checked in; `group`; `device`; or `reverted`,
    /// those that reverted the flag.
    pub reach: String,
    /// How many devices that is, or `None` for a caller that may not read devices.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub devices: Option<u64>,
    /// For a percentage, how many devices it decides for and how many of them it picks: a
    /// group's members, or for all devices those no group or device setting decides for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picked: Option<Rollout>,
    /// How many devices the change turns the flag on and off for, or `None` for a retry and
    /// for a caller that may not read devices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<FlagEffect>,
    /// For a freeze or its end, how many devices keep the flag while it is frozen. `None`
    /// for a caller that may not read devices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keeps: Option<u64>,
    /// For a deletion, whether devices have declared the flag, so that its name is never
    /// used again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name_stays_taken: Option<bool>,
}

/// What a change to a flag does, by what each device last reported.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlagEffect {
    /// Devices that come to run the flag on.
    pub turns_on: u64,
    /// Devices that come to run it off.
    pub turns_off: u64,
    /// Devices that have reverted it.
    pub reverted: u64,
    /// Devices that report it on trial now.
    pub on_trial: u64,
    /// Devices it is on for now that report it neither on nor reverted.
    pub not_yet_reported: u64,
    /// Devices that declare it.
    pub declaring: u64,
    /// Those devices by firmware version.
    pub versions: Vec<DeclaringVersion>,
    /// Of the devices it turns on, what keeps each off now, the most devices first. A device
    /// several groups keep off is counted under each.
    pub kept_off_now: Vec<KeptOff>,
    /// Of the devices it turns off, what keeps each off after it.
    pub kept_off_after: Vec<KeptOff>,
}

/// What keeps a flag off on some devices: the first step of resolution that decides it off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptOff {
    /// `standing`, `dropped`, `not_offered`, `frozen`, `device`, `missing_field`, `group`,
    /// `all_devices` or `no_setting`.
    pub by: String,
    /// For a group, its name and its setting; for a standing exclusion, its group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setting: Option<String>,
    pub devices: u64,
}

/// The flags a narrowing of many flags' limits changed, or would change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Narrowing {
    /// For a dry run, how many devices have checked in that the caller reaches, or `None`
    /// for a narrowing made or a caller that may not read devices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub devices: Option<u64>,
    /// Each chosen flag, by name.
    pub flags: Vec<NarrowedFlag>,
}

/// One flag's limits before and after a narrowing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NarrowedFlag {
    pub flag: String,
    pub before: ListedLimits,
    pub after: ListedLimits,
    /// For a dry run, how many devices it turns the flag on and off for, or `None` for a
    /// narrowing made or a caller that may not read devices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<FlagEffect>,
}

/// One setting set on many flags, or what it would set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlagsSet {
    /// For a dry run, how many devices have checked in that the caller reaches, or `None`
    /// for a change made or a caller that may not read devices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub devices: Option<u64>,
    /// Each flag set, by name.
    pub flags: Vec<SetFlag>,
    /// Each chosen flag left as it is for having a setting of its own for the target.
    pub skipped: Vec<SkippedFlag>,
}

/// One flag's setting for the target before and after.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetFlag {
    pub flag: String,
    /// `on`, `off`, a percentage such as `25%`, or `unset`.
    pub before: String,
    pub after: String,
    /// For a dry run, how many devices it turns the flag on and off for, or `None` for a
    /// change made or a caller that may not read devices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<FlagEffect>,
}

/// A chosen flag left as it is, with its own setting for the target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkippedFlag {
    pub flag: String,
    pub setting: String,
}

/// One setting for many flags: [`Client::set_flags`] sets it on every flag `flags` chooses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManySetting<'a> {
    pub flags: FlagSelector,
    pub scope: Scope<'a>,
    pub setting: Setting,
    /// Leave each chosen flag that has a setting of its own for the scope as it is.
    pub skip_set: bool,
}

impl ManySetting<'_> {
    fn body(&self) -> Value {
        let mut body = json!({"flags": self.flags.body(), "value": self.setting});
        match self.scope {
            Scope::AllDevices => {}
            Scope::Group(group) => body["group"] = json!(group),
            Scope::Device(device) => body["device"] = json!(device),
        }
        if self.skip_set {
            body["skip_set"] = json!(true);
        }
        body
    }
}

/// What an import changed, or would change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Imported {
    pub summary: ImportSummary,
    /// Each change, in the order they are made. Empty when the project is as the file says.
    pub changes: Vec<ImportChange>,
    pub warnings: Vec<ImportWarning>,
    /// Names all this tells and what the changes do, whatever the file's lines and order.
    pub digest: String,
}

/// How many of what the file names is created, changed, or as the file says already.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportSummary {
    pub fields: ImportCounts,
    pub groups: ImportCounts,
    /// The groups the file makes standing exclusions.
    pub standing_exclusions: ImportCounts,
    /// The flag templates the file gives.
    pub templates: ImportCounts,
    pub flags: ImportCounts,
    /// The devices the file gives field values for.
    pub devices: ImportCounts,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportCounts {
    pub created: u64,
    pub changed: u64,
    pub unchanged: u64,
}

/// One change of an import.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportChange {
    /// The line of the file that asks for it, from 1.
    pub line: u64,
    /// As the change log names it, such as `create_flag`.
    pub action: String,
    /// What the change is to and what it sets, as the change log's detail has it, and what
    /// it replaces in `from`.
    #[serde(flatten)]
    pub detail: serde_json::Map<String, Value>,
}

/// What to know of an import before making it. It refuses nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportWarning {
    pub line: u64,
    pub flag: String,
    pub message: String,
}

/// What an import would do to devices, with all its changes made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportReach {
    /// Each flag it can turn on or off for a device, whether or not the file names it.
    pub flags: Vec<FlagReach>,
}

/// What an import would do to one flag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlagReach {
    pub flag: String,
    pub effect: FlagEffect,
}

/// How many devices keep a flag that was frozen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    pub devices: u64,
}

/// A group every flag of the project is off for, before a freeze, a closing as kept and
/// every setting (IOF-400).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StandingExclusion {
    pub group: String,
    /// Why the project holds the group off every flag.
    pub why: String,
    /// Who added it.
    pub added_by: String,
    /// Unix milliseconds.
    pub added_at: i64,
    /// The devices the group holds; listed to a caller that may read devices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub devices: Option<u64>,
    /// How many of the project's open flags a device it holds declares, which can't be
    /// closed as kept while it stands; given with `devices`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keeps_open: Option<u64>,
}

/// The project's standing exclusions, ordered by group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StandingExclusions {
    pub standing_exclusions: Vec<StandingExclusion>,
    /// The devices they hold in all, each once; given with each exclusion's counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub devices: Option<u64>,
}

/// A change to the standing exclusions, for [`Client::preview_standing_exclusion`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StandingChange {
    Add,
    Remove,
}

/// What adding or removing a standing exclusion does, flag by flag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StandingPreview {
    pub group: String,
    /// The devices the group holds, whether or not they have checked in.
    pub devices: u64,
    /// Each flag it turns on or off for some device, by name.
    pub flags: Vec<StandingFlag>,
    /// For an addition, the flags closed as kept that it reaches, and what that means.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed_as_kept: Option<ClosedAsKept>,
}

/// What adding or removing a standing exclusion does to one flag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StandingFlag {
    pub flag: String,
    pub effect: FlagEffect,
    /// The flag is closed as kept: it stays off on the group's devices only while their
    /// firmware still has the flag's check.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub closed_as_kept: bool,
}

/// The flags closed as kept that a new standing exclusion reaches, and the server's note
/// of what it means for them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClosedAsKept {
    pub flags: Vec<String>,
    pub note: String,
}

/// How many devices a retry reached.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Retried {
    pub retried: u64,
}

/// A group's devices, those that have not checked in yet among them, ordered by ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupDevices {
    pub devices: Vec<GroupMember>,
}

/// A device of a group, and what it reported: `None` for one that has not checked in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupMember {
    pub id: String,
    #[serde(deserialize_with = "stated")]
    pub device: Option<Device>,
}

/// How many devices joined a group's list and how many left it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberChanges {
    pub added: u64,
    pub removed: u64,
}

/// Every device that has checked in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Devices {
    pub devices: Vec<Device>,
}

/// A device: what it last reported, and each flag's state on it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    /// Unix milliseconds.
    pub first_check_in: i64,
    /// Unix milliseconds.
    pub last_check_in: i64,
    pub firmware_version: Option<String>,
    pub hardware_revision: Option<String>,
    /// Major and minor.
    pub protocol_version: Option<[u64; 2]>,
    pub key_ids: Option<Vec<u64>>,
    pub held_set: Option<u64>,
    pub full_report_requested: bool,
    pub refusal: Option<Refusal>,
    /// Every flag IoF has, ordered by name.
    pub flags: Vec<DeviceFlag>,
    /// Flags the firmware declares that IoF has no flag for.
    pub unknown_flags: Vec<String>,
    /// The device's custom field values.
    #[serde(default, skip_serializing_if = "Fields::is_empty")]
    pub fields: Fields,
    /// Where each of those values came from, by field name.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub field_sources: std::collections::BTreeMap<String, FieldSource>,
    /// The fields that must be known which the device has no value for, by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_fields: Vec<String>,
    /// The first group by name of the standing exclusions that hold the device, which keep
    /// it off every flag (IOF-400), or `None` when none does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standing_exclusion: Option<String>,
}

/// The last flag set the device refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    pub set: u64,
    /// `signature`, `device`, `older`, `too_large`, `version` or `malformed`.
    pub reason: String,
}

/// One flag on one device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceFlag {
    pub name: String,
    /// What IoF wants the device to run, and why: `unsupported`, `dropped`, `disabled`,
    /// `outside_hardware_limits`, `reverted`, `outside_firmware_limits`, `on` or `off`.
    pub resolution: String,
    /// The level whose setting decided an `on`, `off` or `outside_firmware_limits`
    /// resolution: `device`, `group` or `all_devices`. `standing` for a flag a standing
    /// exclusion keeps off, `closed` for a flag closed as kept, `frozen` for a frozen one,
    /// and `missing_field` for a flag that is off because the device has no value for a
    /// field that must be known.
    pub level: Option<String>,
    /// The state the device last reported: `off`, `on_trial`, `confirmed` or `reverted`.
    pub state: Option<String>,
    pub waiting_for_restart: bool,
    /// The device's agent confirmed the flag by the firmware developer's condition, not
    /// on the firmware's word. A server that does not say gives false.
    #[serde(default)]
    pub confirmed_by_condition: bool,
    /// `reset`, `failure` or `lost_contact`.
    pub revert_reason: Option<String>,
    pub revert_number: Option<u64>,
    /// The revert number an operator's retry clears.
    pub retry: Option<u64>,
    /// The device runs the flag on and IoF wants it off, or the reverse.
    pub pending: bool,
}

/// A key, as created. `key` is shown this once and never again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreatedKey {
    pub id: i64,
    pub name: String,
    /// `operator` or `connector`.
    pub kind: String,
    /// The key's role; `None` for a connector key. A system admin key's is `project_admin`.
    pub role: Option<Role>,
    /// The key manages the server, as a project admin in every project.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub system_admin: bool,
    pub key: String,
}

/// Every key the caller manages, ordered by ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keys {
    pub keys: Vec<Key>,
}

/// A webhook endpoint, without its secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Webhook {
    pub id: i64,
    pub url: String,
    /// The events it gets, such as `flag.disabled`.
    pub events: Vec<String>,
    pub created_at: i64,
}

/// A new webhook endpoint with its secret, which the server never shows again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreatedWebhook {
    pub id: i64,
    pub url: String,
    pub events: Vec<String>,
    pub created_at: i64,
    /// What verifies each delivery's signature.
    pub secret: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Webhooks {
    pub webhooks: Vec<Webhook>,
}

/// What happens to a change when a decision hook gives no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnNoAnswer {
    Allow,
    Deny,
}

/// A decision hook, without its secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionHook {
    pub id: i64,
    pub url: String,
    /// How long a change waits for the hook's answer.
    pub timeout_ms: u64,
    pub on_no_answer: OnNoAnswer,
    pub created_at: i64,
}

/// A new decision hook with its secret, which the server never shows again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreatedDecisionHook {
    pub id: i64,
    pub url: String,
    pub timeout_ms: u64,
    pub on_no_answer: OnNoAnswer,
    pub created_at: i64,
    /// What verifies each question's signature.
    pub secret: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionHooks {
    pub hooks: Vec<DecisionHook>,
    /// The plugins turned on and granted as decision hooks of the project, asked beside the
    /// hooks (IOF-206).
    pub plugins: Vec<PluginDecisionHook>,
}

/// A plugin that is a decision hook of the project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginDecisionHook {
    pub plugin: String,
    /// The time limit of one of its calls, which is how long a change waits for it.
    pub timeout_ms: u64,
    /// What happens to a change while the plugin has failed.
    pub on_no_answer: OnNoAnswer,
}

/// Everything a plugin may do. What is left out is not granted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginGrant {
    /// The projects it acts in.
    pub projects: Vec<String>,
    /// Its role in each of them; without one it calls no operation.
    pub role: Option<Role>,
    /// The events it receives, such as `flag.disabled`.
    pub events: Vec<String>,
    /// The size of its storage, or `None` for none.
    pub storage_bytes: Option<u64>,
    /// A clock and timers.
    pub clock: bool,
    /// The hosts it may send HTTP requests to, as `host` or `host:port`.
    pub hosts: Vec<String>,
    /// Present when it is asked before a change that can turn a flag on.
    pub decision_hook: Option<PluginHook>,
    /// Present when it is its projects' field source, asked for the values of the device
    /// fields a plugin sets at each check-in.
    #[serde(default)]
    pub field_source: Option<PluginFieldSource>,
}

/// How a check-in waits for a field source. IoF sets no default for either.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginFieldSource {
    /// How long a check-in waits for its answer, the wait for a turn included.
    pub timeout_ms: u64,
    /// How many of its calls one server copy runs at once.
    pub max_concurrent: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginHook {
    /// What happens to a change while the plugin has failed.
    pub on_no_answer: OnNoAnswer,
}

/// An installed plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plugin {
    pub id: i64,
    pub name: String,
    /// Of the component, in hex.
    pub sha256: String,
    /// As the plugin describes itself.
    pub summary: String,
    pub enabled: bool,
    /// `off`, `running` or `failed`.
    pub state: String,
    pub failure: Option<PluginFailure>,
    /// What it is held to: what it declared, or what a system admin gave instead.
    pub memory_bytes: u64,
    pub call_timeout_ms: u64,
    /// What the component says it needs.
    pub declared: PluginNeeds,
    /// What its calls used since it was last turned on or changed.
    /// What a system admin gave in place of what it declares.
    #[serde(default)]
    pub given: PluginGivenLimits,
    pub used: PluginUsed,
    pub grant: PluginGrant,
    /// The settings it takes.
    pub settings_schema: Vec<PluginSetting>,
    /// What operators can ask it to do, through [`Client::plugin_action`].
    #[serde(default)]
    pub actions: Vec<PluginAction>,
    /// The settings it was given.
    pub settings: BTreeMap<String, String>,
    pub status: Vec<PluginStatusLine>,
    pub installed_at: i64,
    /// The URL or release it was downloaded from, or `None` for a file.
    #[serde(default)]
    pub source: Option<String>,
    /// The version its publisher signed.
    #[serde(default)]
    pub version: Option<String>,
    /// Who signed it, or `None` for an unsigned file.
    #[serde(default)]
    pub signed_by: Option<PluginSigner>,
}

/// Who signed an installed plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginSigner {
    pub publisher: String,
    pub fingerprint: String,
    /// Whether the key is trusted now.
    pub trusted: bool,
}

/// A publisher whose signature a plugin may carry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Publisher {
    pub name: String,
    /// The base64 line of its `minisign.pub`.
    pub key: String,
    pub fingerprint: String,
    /// IoF's own, which stays.
    pub built_in: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Publishers {
    pub publishers: Vec<Publisher>,
}

/// The installed plugins a removed publisher signed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemovedPublisher {
    pub plugins: Vec<String>,
}

/// The fingerprint of a publisher's minisign public key, the SHA-256 of its 32 key bytes in
/// hex, or `None` when `key` is not one.
pub fn publisher_fingerprint(key: &str) -> Option<String> {
    let bytes = BASE64.decode(key).ok()?;
    if bytes.len() != 42 || bytes[..2] != *b"Ed" {
        return None;
    }
    Some(
        Sha256::digest(&bytes[10..])
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    )
}

/// The memory and time of one call that a plugin declares it needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginNeeds {
    pub memory_bytes: u64,
    pub call_timeout_ms: u64,
}

/// The limits a system admin gave, which an update keeps. `None` is one nobody gave.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginGivenLimits {
    pub memory_bytes: Option<u64>,
    pub call_timeout_ms: Option<u64>,
}

/// What a plugin's calls used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginUsed {
    /// The most memory a call held.
    pub peak_memory_bytes: u64,
    /// The longest a call ran in its own time, in milliseconds, rounded up.
    pub slowest_call_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginFailure {
    pub reason: String,
    pub at: i64,
}

/// The name the rollout schedules plugin, which ships with the server, is installed under,
/// for the calls and commands that look for it.
pub const ROLLOUT_SCHEDULES: &str = "rollout-schedules";

/// One thing a plugin does when an operator asks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginAction {
    pub name: String,
    pub description: String,
    /// `reading`, `setting_a_flag` for an action whose body names a `flag` and perhaps a
    /// `group`, or `managing_groups`.
    pub needs: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginSetting {
    pub name: String,
    pub description: String,
    /// `text`, `number` or `boolean`.
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginStatusLine {
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plugins {
    pub plugins: Vec<Plugin>,
}

/// The guides a caller may read: IoF's and the project's plugins' (IOF-396, IOF-399).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Guides {
    /// IoF's group by group, then the plugins'.
    pub guides: Vec<ListedGuide>,
    /// The groups of IoF's guides, in the order every surface shows them.
    pub groups: Vec<GuideGroup>,
}

/// A group of IoF's guides, such as Add to firmware.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuideGroup {
    pub name: String,
    /// What the group's guides are for, in one line.
    pub summary: String,
    /// Who or what the group is for, where it is one of the places to start; `None` otherwise.
    #[serde(default)]
    pub goal: Option<String>,
    /// The name of the guide to read first in the group, or `None` where none is first.
    #[serde(default)]
    pub start: Option<String>,
}

/// One guide as a list or a search shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListedGuide {
    pub name: String,
    pub title: String,
    pub summary: String,
    /// The group one of IoF's guides is in, or `None` for a plugin's.
    pub group: Option<String>,
    /// The plugin whose guide it is, or `None` for one of IoF's.
    pub plugin: Option<String>,
    /// Where a search matched it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matches: Option<Vec<GuideExcerpt>>,
}

/// Lines of a guide that a search matched, from the line `line`, counted from 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuideExcerpt {
    pub line: u64,
    pub text: String,
}

/// One guide to read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Guide {
    pub name: String,
    pub title: String,
    pub summary: String,
    pub group: Option<String>,
    pub plugin: Option<String>,
    /// A link to another of IoF's guides is its name and `.md`.
    pub markdown: String,
    /// The guide as a tree for a page to show: nodes of `tag`, `children` and an `id`,
    /// `href` or `start`, and text.
    pub content: Vec<Value>,
}

/// One event's delivery to one endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delivery {
    pub event_id: String,
    #[serde(rename = "type")]
    pub event_type: String,
    /// `pending`, `delivered` or `failed`.
    pub state: String,
    pub attempts: i64,
    pub created_at: i64,
    pub last_attempt_at: Option<i64>,
    pub next_attempt_at: Option<i64>,
    /// The status the receiver last answered.
    pub response_status: Option<i64>,
    /// Why the last attempt failed.
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deliveries {
    pub deliveries: Vec<Delivery>,
}

/// A key, without its token, which the server does not keep.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key {
    pub id: i64,
    pub name: String,
    /// `operator` or `connector`.
    pub kind: String,
    /// The key's role; `None` for a connector key, and for an operator key no one has
    /// given one. A system admin key's is `project_admin`.
    pub role: Option<Role>,
    /// The name of the key that made it.
    pub created_by: String,
    /// Unix milliseconds.
    pub created_at: i64,
    /// Unix milliseconds, or `None` while the key is live.
    pub revoked_at: Option<i64>,
    /// Unix milliseconds of its last call, noted at most once a minute, or `None` before
    /// its first.
    #[serde(default)]
    pub last_used_at: Option<i64>,
    /// The key manages the server, as a project admin in every project.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub system_admin: bool,
}

/// The projects the caller can act in, ordered by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Projects {
    pub projects: Vec<Project>,
}

/// One of the independent products an install serves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub name: String,
    /// Unix milliseconds; 0 for the default project.
    pub created_at: i64,
    /// Whether it is the default project, which a call that names none acts in, whatever
    /// its name.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub default: bool,
}

/// The project of a call, and its signer as the server's configuration gives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectDetail {
    pub name: String,
    /// Unix milliseconds; 0 for the default project.
    pub created_at: i64,
    /// `None` where the configuration gives the project no signer.
    pub signer: Option<ProjectSigner>,
}

/// A project's signer: a key file and its key ID, or a signing service, which names its
/// keys itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSigner {
    /// `file` or `service`.
    pub kind: String,
    /// A key file's key ID; `None` for a signing service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_id: Option<u64>,
}

/// Every change, oldest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeLog {
    pub entries: Vec<Entry>,
}

/// One change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: i64,
    /// Unix milliseconds.
    pub at: i64,
    /// The name of the key or person that made the change.
    pub by: String,
    /// `key` or `person`.
    pub by_kind: String,
    /// The key's or person's ID; `None` in entries made before IDs were logged.
    pub by_id: Option<i64>,
    /// What was done, such as `create_flag` or `disable_flag`.
    pub action: String,
    /// What it was done to, which differs by action.
    pub detail: Value,
}

/// Whether a failed attempt can pass when it is made again.
#[derive(Clone, Copy, PartialEq)]
enum Retry {
    /// It would fail the same way.
    Never,
    /// The server can't have applied it: no connection, a 429 or a 503.
    Unapplied,
    /// The server may have applied it before the answer was lost or a proxy gave up, so
    /// made again it can get another answer.
    MaybeApplied,
    /// The same, and the time for an answer ran out, here or at a proxy.
    TimedOut,
}

/// What a call does, which says when it may be made again.
#[derive(Clone, Copy, PartialEq)]
enum Call {
    Changes,
    /// Nothing, so it can be made again after any failure that can pass.
    Reads,
    /// Nothing, but it reads the whole fleet each time. One that took too long would again.
    Counts,
}

/// Why one attempt at a call failed, and whether making it again can pass.
struct Failure {
    error: Error,
    retry: Retry,
    /// How long the answer's `Retry-After` said to wait before making it again.
    retry_after: Option<Duration>,
}

impl Failure {
    /// The caller's error. A call that changes something and that the server may have
    /// applied cannot be said to have failed, whatever the error, so it is `MaybeApplied`.
    fn into_error(self, call: Call) -> Error {
        if !matches!(self.retry, Retry::MaybeApplied | Retry::TimedOut) || call != Call::Changes {
            return self.error;
        }
        let what = match self.error.status() {
            Some(status) => format!("the server answered {status}: {}", self.error.message()),
            None => self.error.message().to_owned(),
        };
        Error::MaybeApplied(format!(
            "{what}; it may have been applied, so check before running it again"
        ))
    }
}

/// How long an answer's `Retry-After` says to wait, when it gives a whole number of
/// seconds, as the server does. An HTTP date, which the server never sends, is ignored.
fn retry_after(headers: &HeaderMap) -> Option<Duration> {
    let seconds = headers.get(RETRY_AFTER)?.to_str().ok()?;
    seconds.trim().parse().ok().map(Duration::from_secs)
}

/// Called before each retry with the error of the attempt that failed and its number.
type OnRetry = Box<dyn Fn(&Error, u32) + Send + Sync>;

/// The `IoF-Project` header's value for the project `name`.
fn project_header(name: &str) -> Result<HeaderValue, Error> {
    HeaderValue::from_str(name)
        .map_err(|_| Error::InvalidRequest(format!("\"{name}\" cannot be sent as a project name")))
}

impl Call {
    /// What the route `method` `path`, the segments after `/v1`, does. The preview of a
    /// change to a flag, of a flag from a template, of an edit of a field, of narrowing or setting many flags, of a
    /// change to the standing exclusions or of an import, and the count of its devices, is a
    /// POST for the body it takes, and changes nothing.
    fn of(method: &Method, path: &[&str]) -> Self {
        match (method, path) {
            (&Method::GET, _)
            | (
                &Method::POST,
                [
                    "flags" | "flag-templates" | "standing-exclusions",
                    _,
                    "preview",
                ]
                | ["fields", _, _, "preview"]
                | ["import", "preview"]
                | ["flag-limits", "narrowing", "preview"]
                | ["flag-settings", "preview"],
            ) => Self::Reads,
            (&Method::POST, ["import", "preview", "counts"]) => Self::Counts,
            _ => Self::Changes,
        }
    }
}

/// The operator API of one server, called with one operator key.
pub struct Client {
    http: reqwest::Client,
    base: Url,
    key: String,
    project: Option<HeaderValue>,
    first_wait: Duration,
    on_retry: Option<OnRetry>,
}

impl Client {
    /// `server` is the server's URL, such as `https://iof.example.net`; a path in it is
    /// kept. `first_wait` is the wait before the first retry; each later wait doubles it.
    /// `timeout` is how long one attempt waits for the whole answer.
    pub fn new(
        server: &str,
        key: &str,
        first_wait: Duration,
        timeout: Duration,
    ) -> Result<Self, Error> {
        let base = Url::parse(server)
            .ok()
            .filter(|url| matches!(url.scheme(), "http" | "https") && url.has_host())
            .ok_or_else(|| {
                Error::InvalidRequest(format!(
                    "the server URL \"{server}\" is not an http or https URL"
                ))
            })?;
        let http = reqwest::Client::builder()
            .timeout(timeout)
            .build()
            .map_err(|error| Error::InvalidRequest(format!("cannot set up calls: {error}")))?;
        Ok(Self {
            http,
            base,
            key: key.to_owned(),
            project: None,
            first_wait,
            on_retry: None,
        })
    }

    /// Makes every call act in the project `name`, in place of the key's own. A server
    /// from before projects ignores it.
    pub fn in_project(mut self, name: &str) -> Result<Self, Error> {
        self.project = Some(project_header(name)?);
        Ok(self)
    }

    /// Calls `notice` before each retry, with the failed attempt's error and its number,
    /// from 1. A call is made at most [`ATTEMPTS`] times.
    pub fn on_retry(mut self, notice: impl Fn(&Error, u32) + Send + Sync + 'static) -> Self {
        self.on_retry = Some(Box::new(notice));
        self
    }

    /// Creates a flag. A name already used is refused with [`Error::Conflict`].
    pub async fn create_flag(&self, name: &str, description: &str) -> Result<Flag, Error> {
        let body = json!({"name": name, "description": description});
        self.answer(Method::POST, &["flags"], Some(body)).await
    }

    /// Creates a flag from the flag template `template`, which gives it everything from the
    /// start, and answers the flag as [`Client::flag`] has it. `description` takes the
    /// place of the template's.
    pub async fn create_flag_from(
        &self,
        name: &str,
        template: &str,
        description: Option<&str>,
    ) -> Result<FlagDetail, Error> {
        let new = NewFlag {
            description,
            template: Some(template),
            limits: &Limits::default(),
            fields: &BTreeMap::new(),
        };
        self.create_flag_with(name, &new).await
    }

    /// Creates a flag with its limits and field values from the start, written in the same
    /// change, and answers the flag as [`Client::flag`] has it. With a template, the limits narrow the
    /// template's; one that would leave the flag no firmware version or no hardware revision
    /// is refused with [`Error::Conflict`].
    pub async fn create_flag_with(
        &self,
        name: &str,
        new: &NewFlag<'_>,
    ) -> Result<FlagDetail, Error> {
        let mut body = json!({"name": name, "limits": new.limits, "fields": new.fields});
        if let Some(description) = new.description {
            body["description"] = json!(description);
        }
        if let Some(template) = new.template {
            body["template"] = json!(template);
        }
        self.answer(Method::POST, &["flags"], Some(body)).await
    }

    /// Creates every flag of `flags` in one change, refused whole with the first refusal of
    /// any, such as [`Error::Conflict`] for a name already used, and answers each as
    /// [`Client::flag`] has it, in the order given. Each starts from `template` when one is
    /// named, and has `limits`, which narrow the template's.
    pub async fn create_flags(
        &self,
        flags: &[NamedFlag<'_>],
        template: Option<&str>,
        limits: &Limits,
    ) -> Result<Flags, Error> {
        let flags: Vec<Value> = flags
            .iter()
            .map(|flag| {
                let mut one = json!({"name": flag.name});
                if let Some(description) = flag.description {
                    one["description"] = json!(description);
                }
                one
            })
            .collect();
        let mut body = json!({"flags": flags, "limits": limits});
        if let Some(template) = template {
            body["template"] = json!(template);
        }
        self.answer(Method::POST, &["flag-batches"], Some(body))
            .await
    }

    /// Every flag template of the project, ordered by name.
    pub async fn templates(&self) -> Result<Templates, Error> {
        self.answer(Method::GET, &["flag-templates"], None).await
    }

    /// One flag template.
    pub async fn template(&self, name: &str) -> Result<FlagTemplate, Error> {
        self.answer(Method::GET, &["flag-templates", name], None)
            .await
    }

    /// Makes a flag template. A name already used is refused with [`Error::Conflict`].
    pub async fn create_template(
        &self,
        name: &str,
        parts: &TemplateParts,
    ) -> Result<FlagTemplate, Error> {
        let mut body = json!(parts);
        body["name"] = json!(name);
        self.answer(Method::POST, &["flag-templates"], Some(body))
            .await
    }

    /// Replaces the whole template. No flag made from it changes.
    pub async fn edit_template(
        &self,
        name: &str,
        parts: &TemplateParts,
    ) -> Result<FlagTemplate, Error> {
        let body = json!(parts);
        self.answer(Method::PUT, &["flag-templates", name], Some(body))
            .await
    }

    /// Deletes a flag template. The flags made from it keep what they were given. The last
    /// one of a project that requires a template is refused with [`Error::Conflict`].
    pub async fn delete_template(&self, name: &str) -> Result<(), Error> {
        self.done(Method::DELETE, &["flag-templates", name], None)
            .await
    }

    /// Whether every new flag of the project must be created from a flag template.
    pub async fn template_requirement(&self) -> Result<TemplateRequirement, Error> {
        self.answer(Method::GET, &["flag-template-requirement"], None)
            .await
    }

    /// Requires a flag template for every new flag, or stops. It can't be required while the
    /// project has no template: that is refused with [`Error::Conflict`].
    pub async fn require_templates(&self, required: bool) -> Result<TemplateRequirement, Error> {
        let body = json!({"required": required});
        self.answer(Method::PUT, &["flag-template-requirement"], Some(body))
            .await
    }

    /// One flag with its limits, settings and whether it is disabled or frozen, as [`Client::flags`]
    /// has it.
    pub async fn flag(&self, name: &str) -> Result<FlagDetail, Error> {
        self.answer(Method::GET, &["flags", name], None).await
    }

    /// How many devices the flag is on for, and how many report it in each state.
    pub async fn flag_status(&self, name: &str) -> Result<FlagStatus, Error> {
        self.answer(Method::GET, &["flags", name, "status"], None)
            .await
    }

    /// How many devices report the flag reverted, by the reason reported, by firmware
    /// version and by hardware revision. [`DeviceQuery::flag`] lists them.
    pub async fn flag_reverts(&self, name: &str) -> Result<FlagReverts, Error> {
        self.answer(Method::GET, &["flags", name, "reverts"], None)
            .await
    }

    /// Deletes a flag made by mistake, with its settings, limits and retries; closing one
    /// with [`Client::set_flag_state`] keeps its record. Refused with [`Error::Conflict`]
    /// while any device still declares the flag, unless `force` is set. Once a device has
    /// declared the flag, its name is never used again.
    pub async fn delete_flag(&self, name: &str, force: bool) -> Result<(), Error> {
        let mut url = self.url(&["flags", name])?;
        if force {
            url.query_pairs_mut().append_pair("force", "true");
        }
        self.send(Call::Changes, Method::DELETE, url, None, None)
            .await?;
        Ok(())
    }

    /// Closes the flag as kept or dropped, or reopens it. A closed flag is reopened before
    /// it is closed the other way, or it is refused with [`Error::Conflict`].
    pub async fn set_flag_state(&self, name: &str, state: FlagState) -> Result<(), Error> {
        let body = json!({"state": state});
        self.done(Method::PUT, &["flags", name, "state"], Some(body))
            .await
    }

    /// Reports each flag's age, share of devices on and declaring versions, and which of
    /// `criteria` it meets.
    pub async fn stale_flags(&self, criteria: &StaleCriteria) -> Result<StaleFlags, Error> {
        let mut url = self.url(&["stale-flags"])?;
        let query = criteria.query();
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        let (status, answer) = self.send(Call::Reads, Method::GET, url, None, None).await?;
        decode(status, answer)
    }

    /// Replaces the flag's firmware and hardware limits.
    pub async fn set_limits(&self, name: &str, limits: &Limits) -> Result<(), Error> {
        let body = json!(limits);
        self.done(Method::PUT, &["flags", name, "limits"], Some(body))
            .await
    }

    /// Narrows the limits of every flag `flags` chooses by `by`, in one change: each may then
    /// run only where both its limits and `by` allow. When any chosen flag would be left no
    /// firmware version or no hardware revision to run on, nothing is narrowed and it is
    /// refused with [`Error::Conflict`] naming each. It needs a project admin, or it is
    /// refused with [`Error::Forbidden`].
    pub async fn narrow_limits(
        &self,
        flags: &FlagSelector,
        by: &Limits,
    ) -> Result<Narrowing, Error> {
        let body = json!({"flags": flags.body(), "limits": by});
        self.answer(Method::POST, &["flag-limits", "narrowing"], Some(body))
            .await
    }

    /// Says what [`Client::narrow_limits`] would do to each flag and how many devices it
    /// would turn each on and off for, without making it. It is refused where the narrowing
    /// would be.
    pub async fn preview_narrowing(
        &self,
        flags: &FlagSelector,
        by: &Limits,
    ) -> Result<Narrowing, Error> {
        let body = json!({"flags": flags.body(), "limits": by});
        let path = ["flag-limits", "narrowing", "preview"];
        self.answer(Method::POST, &path, Some(body)).await
    }

    /// Sets one setting on every flag `many` chooses, in one change. A change that can turn
    /// devices on is put to the decision hooks flag by flag, and one denial refuses it with
    /// [`Error::Forbidden`]. A chosen flag that is closed refuses it with [`Error::Conflict`],
    /// and an editor that chooses one they do not own is refused with [`Error::Forbidden`]. It answers each flag set and each `skip_set` left.
    pub async fn set_flags(&self, many: &ManySetting<'_>) -> Result<FlagsSet, Error> {
        self.answer(Method::POST, &["flag-settings"], Some(many.body()))
            .await
    }

    /// Says what [`Client::set_flags`] would do to each flag and how many devices it would
    /// turn each on and off for, without making it or asking a decision hook. It is refused
    /// where the change would be, but for a hook's denial.
    pub async fn preview_set_flags(&self, many: &ManySetting<'_>) -> Result<FlagsSet, Error> {
        let path = ["flag-settings", "preview"];
        self.answer(Method::POST, &path, Some(many.body())).await
    }

    /// Sets the flag on, off or unset, for all devices, a group or one device.
    pub async fn set_flag(
        &self,
        name: &str,
        scope: Scope<'_>,
        setting: Setting,
    ) -> Result<(), Error> {
        let (level, id) = match scope {
            Scope::AllDevices => ("all", None),
            Scope::Group(group) => ("groups", Some(group)),
            Scope::Device(device) => ("devices", Some(device)),
        };
        let mut path = vec!["flags", name, "settings", level];
        path.extend(id);
        let body = json!({"value": setting});
        self.done(Method::PUT, &path, Some(body)).await
    }

    /// Disables the flag: off on every device, whatever its settings say.
    pub async fn disable_flag(&self, name: &str) -> Result<(), Error> {
        self.done(Method::PUT, &["flags", name, "disable"], None)
            .await
    }

    /// Enables a disabled flag. By default this clears its settings and ends its freeze, so it
    /// stays off until an operator chooses who gets it. If the server has `restore_on_enable`,
    /// both stay and the devices they turn on get it again.
    pub async fn enable_flag(&self, name: &str) -> Result<(), Error> {
        self.done(Method::DELETE, &["flags", name, "disable"], None)
            .await
    }

    /// Freezes the flag: the devices whose latest flag set has it on keep it, and no other
    /// device gets it. Answers how many keep it. Freezing a frozen flag changes nothing.
    pub async fn freeze_flag(&self, name: &str) -> Result<Kept, Error> {
        self.answer(Method::PUT, &["flags", name, "freeze"], None)
            .await
    }

    /// Unfreezes the flag, which its settings then decide again.
    pub async fn unfreeze_flag(&self, name: &str) -> Result<(), Error> {
        self.done(Method::DELETE, &["flags", name, "freeze"], None)
            .await
    }

    /// Retries the flag on one device, or with `None` on every device that reverted it.
    pub async fn retry_flag(&self, name: &str, device: Option<&str>) -> Result<Retried, Error> {
        let body = match device {
            Some(device) => json!({"device": device}),
            None => json!({}),
        };
        self.answer(Method::POST, &["flags", name, "retries"], Some(body))
            .await
    }

    /// Says what a change to the flag reaches, without making it. It needs what the
    /// change needs, and is refused where the change would be.
    pub async fn preview_flag(
        &self,
        name: &str,
        change: &FlagChange<'_>,
    ) -> Result<Preview, Error> {
        let path = ["flags", name, "preview"];
        self.answer(Method::POST, &path, Some(change.body())).await
    }

    /// Lists every flag with its limits, settings, last change and whether it is disabled or
    /// frozen, and no counts.
    pub async fn flags(&self) -> Result<Flags, Error> {
        self.answer(Method::GET, &["flags"], None).await
    }

    /// Lists the flags `query` asks for, or one page of them.
    pub async fn find_flags(&self, query: &FlagQuery) -> Result<Paged<Flags>, Error> {
        let mut parameters = query.page.query();
        let state = query.state.map(FlagState::as_str);
        add(&mut parameters, "state", state);
        add(&mut parameters, "disabled", query.disabled);
        add(&mut parameters, "frozen", query.frozen);
        let owner = query
            .owner
            .map(|owner| format!("{}:{}", owner.kind.as_str(), owner.id));
        add(&mut parameters, "owner", owner);
        add(&mut parameters, "group", query.group.as_deref());
        add(&mut parameters, "counts", query.counts.then_some(true));
        self.list(&["flags"], &parameters).await
    }

    /// Lists every group the caller reaches, with its devices.
    pub async fn groups(&self) -> Result<Groups, Error> {
        self.answer(Method::GET, &["groups"], None).await
    }

    /// Lists the groups `page` asks for.
    pub async fn find_groups(&self, page: &Page) -> Result<Paged<Groups>, Error> {
        self.list(&["groups"], &page.query()).await
    }

    /// Creates a group.
    pub async fn create_group(&self, name: &str) -> Result<Group, Error> {
        let body = json!({"name": name});
        self.answer(Method::POST, &["groups"], Some(body)).await
    }

    /// Removes a group. Refused while a flag has a setting for it.
    pub async fn delete_group(&self, name: &str) -> Result<(), Error> {
        self.done(Method::DELETE, &["groups", name], None).await
    }

    /// Replaces the group's devices. With none, the group is emptied.
    pub async fn set_group_devices(&self, name: &str, devices: &[String]) -> Result<(), Error> {
        let body = json!({"devices": devices});
        self.done(Method::PUT, &["groups", name, "devices"], Some(body))
            .await
    }

    /// Adds `devices` to the group's list. A device need not have checked in, and one the
    /// group lists already is left as it is.
    pub async fn add_group_devices(
        &self,
        name: &str,
        devices: &[String],
    ) -> Result<MemberChanges, Error> {
        let body = json!({"add": devices});
        self.answer(Method::PATCH, &["groups", name, "devices"], Some(body))
            .await
    }

    /// Removes `devices` from the group's list. One it does not list is left as it is.
    pub async fn remove_group_devices(
        &self,
        name: &str,
        devices: &[String],
    ) -> Result<MemberChanges, Error> {
        let body = json!({"remove": devices});
        self.answer(Method::PATCH, &["groups", name, "devices"], Some(body))
            .await
    }

    /// Lists the group's devices `page` asks for, those that have not checked in among them.
    pub async fn group_devices(
        &self,
        name: &str,
        page: &Page,
    ) -> Result<Paged<GroupDevices>, Error> {
        self.list(&["groups", name, "devices"], &page.query()).await
    }

    /// Replaces the match that defines the group: it holds the devices that have every
    /// value of `terms`. With none, the match is removed and the group is empty.
    pub async fn set_group_match(&self, name: &str, terms: &Fields) -> Result<(), Error> {
        let body = json!({"match": terms});
        self.done(Method::PUT, &["groups", name, "match"], Some(body))
            .await
    }

    /// Replaces the conditions that define the group: it holds the devices that meet all
    /// of them, or any one with `any`. With none, they are removed and the group is empty.
    pub async fn set_group_conditions(
        &self,
        name: &str,
        conditions: &[Condition],
        any: bool,
    ) -> Result<(), Error> {
        let body = json!({"conditions": conditions, "any": any});
        self.done(Method::PUT, &["groups", name, "match"], Some(body))
            .await
    }

    /// Lists the project's standing exclusions (IOF-400).
    pub async fn standing_exclusions(&self) -> Result<StandingExclusions, Error> {
        self.answer(Method::GET, &["standing-exclusions"], None)
            .await
    }

    /// Makes the group a standing exclusion, or gives one a new note of `why`: every flag
    /// of the project is off on each device it holds. It only turns devices off, so no
    /// decision hook is asked. It needs a project admin, or it is refused with
    /// [`Error::Forbidden`].
    pub async fn add_standing_exclusion(
        &self,
        group: &str,
        why: &str,
    ) -> Result<StandingExclusion, Error> {
        let body = json!({"why": why});
        self.answer(Method::PUT, &["standing-exclusions", group], Some(body))
            .await
    }

    /// Removes the standing exclusion of the group. Each flag that turns on for some device
    /// is put to the decision hooks, and one denial refuses it with [`Error::Forbidden`].
    pub async fn remove_standing_exclusion(&self, group: &str) -> Result<(), Error> {
        self.done(Method::DELETE, &["standing-exclusions", group], None)
            .await
    }

    /// Says what adding or removing the standing exclusion of the group does to each flag,
    /// without doing it or asking a decision hook. It is refused where the change would be,
    /// but for a hook's denial.
    pub async fn preview_standing_exclusion(
        &self,
        group: &str,
        change: StandingChange,
    ) -> Result<StandingPreview, Error> {
        let change = match change {
            StandingChange::Add => "add",
            StandingChange::Remove => "remove",
        };
        let path = ["standing-exclusions", group, "preview"];
        self.answer(Method::POST, &path, Some(json!({"change": change})))
            .await
    }

    /// Lists the custom fields defined for devices and for flags.
    pub async fn fields(&self) -> Result<FieldDefinitions, Error> {
        self.answer(Method::GET, &["fields"], None).await
    }

    /// Defines a custom field, as a project's admin.
    pub async fn create_field(&self, on: FieldTarget, name: &str) -> Result<Field, Error> {
        let body = json!({"on": on, "name": name});
        self.answer(Method::POST, &["fields"], Some(body)).await
    }

    /// Defines a custom field whose values operators set and that takes only `choices`, as a
    /// project's admin. With `version`, a device field's conditions may compare it, and with
    /// `must_be_known`, a device with no value for it is held off. With no choices, it takes
    /// any value.
    pub async fn create_field_with_choices(
        &self,
        on: FieldTarget,
        name: &str,
        version: bool,
        must_be_known: bool,
        choices: &[String],
    ) -> Result<Field, Error> {
        let body = json!({"on": on, "name": name, "version": version,
                          "must_be_known": must_be_known, "choices": choices});
        self.answer(Method::POST, &["fields"], Some(body)).await
    }

    /// Defines a device field that holds a version, so conditions may compare it, as a
    /// project's admin.
    pub async fn create_version_field(&self, name: &str) -> Result<Field, Error> {
        let body = json!({"on": FieldTarget::Device, "name": name, "version": true});
        self.answer(Method::POST, &["fields"], Some(body)).await
    }

    /// Defines a device field that devices report and no operator sets, as a project's
    /// admin. With `version`, conditions may compare it.
    pub async fn create_reported_field(&self, name: &str, version: bool) -> Result<Field, Error> {
        let body = json!({"on": FieldTarget::Device, "name": name, "version": version,
                          "reported": true});
        self.answer(Method::POST, &["fields"], Some(body)).await
    }

    /// Defines a device field that must be known, as a project's admin. With `version`,
    /// conditions may compare it, and with `reported`, devices report its values.
    pub async fn create_must_be_known_field(
        &self,
        name: &str,
        version: bool,
        reported: bool,
    ) -> Result<Field, Error> {
        let body = json!({"on": FieldTarget::Device, "name": name, "version": version,
                          "reported": reported, "must_be_known": true});
        self.answer(Method::POST, &["fields"], Some(body)).await
    }

    /// Defines a device field that the connector sets with a device's check-in, and no
    /// operator does, as a project's admin. With `version`, conditions may compare it.
    /// `must_be_known` has no default: either answer is wrong for some fields.
    pub async fn create_connector_field(
        &self,
        name: &str,
        version: bool,
        must_be_known: bool,
    ) -> Result<Field, Error> {
        let body = json!({"on": FieldTarget::Device, "name": name, "version": version,
                          "connector": true, "must_be_known": must_be_known});
        self.answer(Method::POST, &["fields"], Some(body)).await
    }

    /// Defines a device field that the connector sets and that makes a group of each of its
    /// values, at most `max_groups` of them, as a project's admin.
    pub async fn create_connector_field_making_groups(
        &self,
        name: &str,
        version: bool,
        must_be_known: bool,
        max_groups: Option<u64>,
    ) -> Result<Field, Error> {
        let mut body = json!({"on": FieldTarget::Device, "name": name, "version": version,
                              "connector": true, "must_be_known": must_be_known,
                              "makes_groups": true});
        if let Some(max) = max_groups {
            body["max_groups"] = json!(max);
        }
        self.answer(Method::POST, &["fields"], Some(body)).await
    }

    /// Defines a device field that the project's field source, a plugin, sets at a device's
    /// check-in, and no operator does, as a project's admin. `must_be_known` has no default.
    /// With `makes_groups`, it makes a group of each of its values, at most `max_groups`.
    pub async fn create_plugin_field(
        &self,
        name: &str,
        version: bool,
        must_be_known: bool,
        makes_groups: bool,
        max_groups: Option<u64>,
    ) -> Result<Field, Error> {
        let mut body = json!({"on": FieldTarget::Device, "name": name, "version": version,
                              "plugin": true, "must_be_known": must_be_known});
        if makes_groups {
            body["makes_groups"] = json!(true);
        }
        if let Some(max) = max_groups {
            body["max_groups"] = json!(max);
        }
        self.answer(Method::POST, &["fields"], Some(body)).await
    }

    /// Edits any part of a field, as a project's admin. What `edit` leaves out stays as it
    /// is, and so does every value. An edit after which a field need no longer be known can
    /// turn flags on, which is put to the decision hooks; [`Client::preview_field`] counts it.
    pub async fn edit_field(
        &self,
        on: FieldTarget,
        name: &str,
        edit: &FieldEdit,
    ) -> Result<(), Error> {
        let path = ["fields", on.as_str(), name];
        self.done(Method::PATCH, &path, Some(json!(edit))).await
    }

    /// What [`Client::edit_field`] would do to devices, without doing it. It is refused as the
    /// edit would be, but for a decision hook's denial.
    pub async fn preview_field(
        &self,
        on: FieldTarget,
        name: &str,
        edit: &FieldEdit,
    ) -> Result<FieldPreview, Error> {
        let path = ["fields", on.as_str(), name, "preview"];
        self.answer(Method::POST, &path, Some(json!(edit))).await
    }

    /// Removes a custom field and its values, as a project's admin.
    pub async fn delete_field(&self, on: FieldTarget, name: &str) -> Result<(), Error> {
        self.done(Method::DELETE, &["fields", on.as_str(), name], None)
            .await
    }

    /// Replaces the device's custom field values. With none, they are removed.
    pub async fn set_device_fields(&self, id: &str, fields: &Fields) -> Result<(), Error> {
        let body = json!({"fields": fields});
        self.done(Method::PUT, &["devices", id, "fields"], Some(body))
            .await
    }

    /// Replaces the flag's custom field values. With none, they are removed.
    pub async fn set_flag_fields(&self, name: &str, fields: &Fields) -> Result<(), Error> {
        let body = json!({"fields": fields});
        self.done(Method::PUT, &["flags", name, "fields"], Some(body))
            .await
    }

    /// Sets one of `plugin`'s attachments of the flag to `value`. A value that its schema or
    /// its plugin refuses is refused with [`Error::BadRequest`], in the plugin's words.
    pub async fn set_flag_attachment(
        &self,
        flag: &str,
        plugin: &str,
        attachment: &str,
        value: &Value,
    ) -> Result<(), Error> {
        self.done(
            Method::PUT,
            &["flags", flag, "attachments", plugin, attachment],
            Some(value.clone()),
        )
        .await
    }

    /// Takes one of `plugin`'s attachments off the flag.
    pub async fn remove_flag_attachment(
        &self,
        flag: &str,
        plugin: &str,
        attachment: &str,
    ) -> Result<(), Error> {
        self.done(
            Method::DELETE,
            &["flags", flag, "attachments", plugin, attachment],
            None,
        )
        .await
    }

    /// Sets one of `plugin`'s attachments of the flag template to `value`, refused as a
    /// flag's is, and answers the template as it then is. No flag made from it changes.
    pub async fn set_template_attachment(
        &self,
        template: &str,
        plugin: &str,
        attachment: &str,
        value: &Value,
    ) -> Result<FlagTemplate, Error> {
        self.answer(
            Method::PUT,
            &[
                "flag-templates",
                template,
                "attachments",
                plugin,
                attachment,
            ],
            Some(value.clone()),
        )
        .await
    }

    /// Takes one of `plugin`'s attachments off the flag template, and answers the template as
    /// it then is.
    pub async fn remove_template_attachment(
        &self,
        template: &str,
        plugin: &str,
        attachment: &str,
    ) -> Result<FlagTemplate, Error> {
        self.answer(
            Method::DELETE,
            &[
                "flag-templates",
                template,
                "attachments",
                plugin,
                attachment,
            ],
            None,
        )
        .await
    }

    /// Each attachment the plugins granted the project declare, with its title, its schema
    /// and whether its plugin is on, as the server describes them.
    pub async fn plugin_attachments(&self) -> Result<Value, Error> {
        self.answer(Method::GET, &["plugin-attachments"], None)
            .await
    }

    /// Lists every device that has checked in, ordered by ID.
    pub async fn devices(&self) -> Result<Devices, Error> {
        self.answer(Method::GET, &["devices"], None).await
    }

    /// Lists the devices `query` asks for, or one page of them.
    pub async fn find_devices(&self, query: &DeviceQuery) -> Result<Paged<Devices>, Error> {
        let mut parameters = query.page.query();
        add(&mut parameters, "health", query.health.map(Health::as_str));
        for (name, values) in [
            ("firmware", &query.firmware),
            ("hardware", &query.hardware),
            ("where", &query.conditions),
        ] {
            parameters.extend(values.iter().map(|value| (name, value.clone())));
        }
        for (name, time) in [
            ("checked_in_before", query.checked_in_before),
            ("checked_in_after", query.checked_in_after),
        ] {
            add(&mut parameters, name, time.map(|time| time.to_string()));
        }
        add(&mut parameters, "group", query.group.as_deref());
        add(&mut parameters, "keeps", query.keeps.as_deref());
        add(&mut parameters, "flag", query.flag.as_deref());
        add(&mut parameters, "state", query.state.map(Reported::as_str));
        self.list(&["devices"], &parameters).await
    }

    /// Shows one device.
    pub async fn device(&self, id: &str) -> Result<Device, Error> {
        self.answer(Method::GET, &["devices", id], None).await
    }

    /// Removes a device with its settings and group membership.
    pub async fn delete_device(&self, id: &str) -> Result<(), Error> {
        self.done(Method::DELETE, &["devices", id], None).await
    }

    /// Asks the device for a full report at its next check-in.
    pub async fn request_report(&self, id: &str) -> Result<(), Error> {
        self.done(Method::POST, &["devices", id, "report-requests"], None)
            .await
    }

    /// Creates a key. An operator key needs a `role`, and a connector key takes none; the
    /// server refuses either mistake with [`Error::BadRequest`]. The answer holds the key,
    /// which the server never shows again.
    pub async fn create_key(
        &self,
        name: &str,
        kind: KeyKind,
        role: Option<Role>,
    ) -> Result<CreatedKey, Error> {
        let mut body = json!({"name": name, "kind": kind});
        if let Some(role) = role {
            body["role"] = json!(role);
        }
        self.answer(Method::POST, &["keys"], Some(body)).await
    }

    /// Lists every key the caller manages, revoked ones included.
    pub async fn keys(&self) -> Result<Keys, Error> {
        self.answer(Method::GET, &["keys"], None).await
    }

    /// Lists the keys `query` asks for, or one page of them.
    pub async fn find_keys(&self, query: &KeyQuery) -> Result<Paged<Keys>, Error> {
        let mut parameters = query.page.query();
        add(&mut parameters, "revoked", query.revoked);
        add(&mut parameters, "id", query.id);
        self.list(&["keys"], &parameters).await
    }

    /// Replaces an operator key's role.
    pub async fn set_key_access(&self, id: i64, role: Role) -> Result<(), Error> {
        let body = json!({"role": role});
        self.done(
            Method::PUT,
            &["keys", &id.to_string(), "access"],
            Some(body),
        )
        .await
    }

    /// Revokes a key, after which it is refused.
    pub async fn revoke_key(&self, id: i64) -> Result<(), Error> {
        self.done(Method::DELETE, &["keys", &id.to_string()], None)
            .await
    }

    /// Lists every person who has signed in to the web UI that the caller manages.
    pub async fn people(&self) -> Result<People, Error> {
        self.answer(Method::GET, &["people"], None).await
    }

    /// Lists the people `query` asks for, or one page of them.
    pub async fn find_people(&self, query: &PersonQuery) -> Result<Paged<People>, Error> {
        let mut parameters = query.page.query();
        add(&mut parameters, "id", query.id);
        self.list(&["people"], &parameters).await
    }

    /// Sets a person's role in IoF, so sign-in no longer takes it from the identity
    /// provider.
    pub async fn set_person_access(&self, id: i64, role: Role) -> Result<(), Error> {
        let body = json!({"role": role});
        self.done(
            Method::PUT,
            &["people", &id.to_string(), "access"],
            Some(body),
        )
        .await
    }

    /// Makes a key, person or team an owner of the flag.
    pub async fn add_owner(&self, flag: &str, owner: Party) -> Result<(), Error> {
        let (kind, id) = (owner.kind.as_str(), owner.id.to_string());
        self.done(Method::PUT, &["flags", flag, "owners", kind, &id], None)
            .await
    }

    /// Takes an owner off the flag.
    pub async fn remove_owner(&self, flag: &str, owner: Party) -> Result<(), Error> {
        let (kind, id) = (owner.kind.as_str(), owner.id.to_string());
        self.done(Method::DELETE, &["flags", flag, "owners", kind, &id], None)
            .await
    }

    /// Lists every team with its members.
    pub async fn teams(&self) -> Result<Teams, Error> {
        self.answer(Method::GET, &["teams"], None).await
    }

    /// Makes a team, linked to the identity provider's group `provider_group` if given.
    pub async fn create_team(
        &self,
        name: &str,
        provider_group: Option<&str>,
    ) -> Result<Team, Error> {
        let body = json!({"name": name, "provider_group": provider_group});
        self.answer(Method::POST, &["teams"], Some(body)).await
    }

    /// Renames the team, and keeps, sets or removes its link.
    pub async fn edit_team(&self, id: i64, name: &str, link: TeamLink<'_>) -> Result<(), Error> {
        let body = match link {
            TeamLink::Keep => json!({"name": name}),
            TeamLink::To(group) => json!({"name": name, "provider_group": group}),
            TeamLink::Unlink => json!({"name": name, "provider_group": null}),
        };
        self.done(Method::PUT, &["teams", &id.to_string()], Some(body))
            .await
    }

    /// Deletes a team that is no flag's only owner.
    pub async fn delete_team(&self, id: i64) -> Result<(), Error> {
        self.done(Method::DELETE, &["teams", &id.to_string()], None)
            .await
    }

    /// Replaces the team's members added by hand.
    pub async fn set_team_members(&self, id: i64, members: &[Party]) -> Result<(), Error> {
        let body = json!({"members": members});
        self.done(
            Method::PUT,
            &["teams", &id.to_string(), "members"],
            Some(body),
        )
        .await
    }

    /// Lists the project's webhook endpoints, as an admin.
    pub async fn webhooks(&self) -> Result<Webhooks, Error> {
        self.answer(Method::GET, &["webhooks"], None).await
    }

    /// Registers an endpoint for these events. The answer holds its secret, which the
    /// server never shows again.
    pub async fn create_webhook(
        &self,
        url: &str,
        events: &[String],
    ) -> Result<CreatedWebhook, Error> {
        let body = json!({"url": url, "events": events});
        self.answer(Method::POST, &["webhooks"], Some(body)).await
    }

    /// Replaces an endpoint's URL and events, keeping its secret.
    pub async fn edit_webhook(&self, id: i64, url: &str, events: &[String]) -> Result<(), Error> {
        let body = json!({"url": url, "events": events});
        self.done(Method::PUT, &["webhooks", &id.to_string()], Some(body))
            .await
    }

    /// Removes an endpoint with its deliveries.
    pub async fn delete_webhook(&self, id: i64) -> Result<(), Error> {
        self.done(Method::DELETE, &["webhooks", &id.to_string()], None)
            .await
    }

    /// Lists an endpoint's latest deliveries, newest first.
    pub async fn webhook_deliveries(&self, id: i64) -> Result<Deliveries, Error> {
        self.answer(
            Method::GET,
            &["webhooks", &id.to_string(), "deliveries"],
            None,
        )
        .await
    }

    /// Lists the project's decision hooks, as an admin.
    pub async fn decision_hooks(&self) -> Result<DecisionHooks, Error> {
        self.answer(Method::GET, &["decision-hooks"], None).await
    }

    /// Registers a hook that is asked before a change that can turn a flag on takes
    /// effect. The answer holds its secret, which the server never shows again.
    pub async fn create_decision_hook(
        &self,
        url: &str,
        timeout_ms: u64,
        on_no_answer: OnNoAnswer,
    ) -> Result<CreatedDecisionHook, Error> {
        let body = json!({"url": url, "timeout_ms": timeout_ms, "on_no_answer": on_no_answer});
        self.answer(Method::POST, &["decision-hooks"], Some(body))
            .await
    }

    /// Replaces a hook's URL, timeout and rule, keeping its secret.
    pub async fn edit_decision_hook(
        &self,
        id: i64,
        url: &str,
        timeout_ms: u64,
        on_no_answer: OnNoAnswer,
    ) -> Result<(), Error> {
        let body = json!({"url": url, "timeout_ms": timeout_ms, "on_no_answer": on_no_answer});
        self.done(
            Method::PUT,
            &["decision-hooks", &id.to_string()],
            Some(body),
        )
        .await
    }

    /// Removes a hook, which is then asked about nothing.
    pub async fn delete_decision_hook(&self, id: i64) -> Result<(), Error> {
        self.done(Method::DELETE, &["decision-hooks", &id.to_string()], None)
            .await
    }

    /// Lists IoF's guides and the project's plugins' guides, or with `search` those that
    /// hold each of its words.
    pub async fn guides(&self, search: Option<&str>) -> Result<Guides, Error> {
        let query = search.map(|words| vec![("q", words.to_owned())]);
        self.list(&["guides"], &query.unwrap_or_default()).await
    }

    /// Reads one of IoF's guides.
    pub async fn guide(&self, name: &str) -> Result<Guide, Error> {
        self.answer(Method::GET, &["guides", name], None).await
    }

    /// Reads the guide of a plugin the project is granted.
    pub async fn plugin_guide(&self, plugin: &str) -> Result<Guide, Error> {
        self.answer(Method::GET, &["plugin-guides", plugin], None)
            .await
    }

    /// Lists the installed plugins, as a system admin, as are all the calls about them.
    pub async fn plugins(&self) -> Result<Plugins, Error> {
        self.answer(Method::GET, &["plugins"], None).await
    }

    /// Reads one plugin with its grant, settings and status.
    pub async fn plugin(&self, name: &str) -> Result<Plugin, Error> {
        self.answer(Method::GET, &["plugins", name], None).await
    }

    /// Installs the WebAssembly component `component`, off and granted nothing, under the
    /// name it declares or `name` when given. It is held to the memory and time it
    /// declares, except a limit given here.
    pub async fn install_plugin(
        &self,
        name: Option<&str>,
        component: &[u8],
        memory_bytes: Option<u64>,
        call_timeout_ms: Option<u64>,
    ) -> Result<Plugin, Error> {
        let body = json!({
            "name": name,
            "component": BASE64.encode(component),
            "memory_bytes": memory_bytes,
            "call_timeout_ms": call_timeout_ms,
        });
        self.answer(Method::POST, &["plugins"], Some(body)).await
    }

    /// As [`Client::install_plugin`], with the `.minisig` file of the component.
    pub async fn install_signed_plugin(
        &self,
        name: Option<&str>,
        component: &[u8],
        signature: &str,
        memory_bytes: Option<u64>,
        call_timeout_ms: Option<u64>,
    ) -> Result<Plugin, Error> {
        let body = json!({
            "name": name,
            "component": BASE64.encode(component),
            "signature": signature,
            "memory_bytes": memory_bytes,
            "call_timeout_ms": call_timeout_ms,
        });
        self.answer(Method::POST, &["plugins"], Some(body)).await
    }

    /// Has the server download the component of `source`, an `https` URL or a
    /// `github:<owner>/<repo>@<version>` release, and install it once its checksum and
    /// publisher signature pass. `sha256` holds it to one component.
    pub async fn install_plugin_from(
        &self,
        name: Option<&str>,
        source: &str,
        sha256: Option<&str>,
        memory_bytes: Option<u64>,
        call_timeout_ms: Option<u64>,
    ) -> Result<Plugin, Error> {
        let body = json!({
            "name": name,
            "source": source,
            "sha256": sha256,
            "memory_bytes": memory_bytes,
            "call_timeout_ms": call_timeout_ms,
        });
        self.answer(Method::POST, &["plugins"], Some(body)).await
    }

    /// Upgrades a plugin installed from a repository to its newest release. `publisher` is
    /// the fingerprint of another trusted publisher the new version may be signed by.
    pub async fn upgrade_plugin(
        &self,
        name: &str,
        publisher: Option<&str>,
    ) -> Result<Plugin, Error> {
        let body = json!({"publisher": publisher});
        self.answer(Method::POST, &["plugins", name, "upgrade"], Some(body))
            .await
    }

    /// Lists the publishers this install trusts, as a system admin, as are both calls
    /// that change them.
    pub async fn publishers(&self) -> Result<Publishers, Error> {
        self.answer(Method::GET, &["publishers"], None).await
    }

    /// Trusts a publisher. `fingerprint` is the one seen for `key`.
    pub async fn add_publisher(
        &self,
        name: &str,
        key: &str,
        fingerprint: &str,
    ) -> Result<Publisher, Error> {
        let body = json!({"name": name, "key": key, "fingerprint": fingerprint});
        self.answer(Method::POST, &["publishers"], Some(body)).await
    }

    /// Stops trusting a publisher. The plugins it signed stay.
    pub async fn remove_publisher(&self, name: &str) -> Result<RemovedPublisher, Error> {
        self.answer(Method::DELETE, &["publishers", name], None)
            .await
    }

    /// Removes a plugin with its storage.
    pub async fn delete_plugin(&self, name: &str) -> Result<(), Error> {
        self.done(Method::DELETE, &["plugins", name], None).await
    }

    /// Turns a plugin on or off. Turning it on forgets a failure.
    pub async fn set_plugin_enabled(&self, name: &str, enabled: bool) -> Result<(), Error> {
        let body = json!({"enabled": enabled});
        self.done(Method::PUT, &["plugins", name, "enabled"], Some(body))
            .await
    }

    /// Replaces what a plugin is granted.
    pub async fn set_plugin_grant(&self, name: &str, grant: &PluginGrant) -> Result<(), Error> {
        let body = json!(grant);
        self.done(Method::PUT, &["plugins", name, "grant"], Some(body))
            .await
    }

    /// Sets a plugin's memory limit and the time limit of each of its calls. A limit left
    /// out is what the plugin declares.
    pub async fn set_plugin_limits(
        &self,
        name: &str,
        memory_bytes: Option<u64>,
        call_timeout_ms: Option<u64>,
    ) -> Result<(), Error> {
        let body = json!({"memory_bytes": memory_bytes, "call_timeout_ms": call_timeout_ms});
        self.done(Method::PUT, &["plugins", name, "limits"], Some(body))
            .await
    }

    /// Replaces a plugin's settings, each one it describes.
    pub async fn set_plugin_settings(
        &self,
        name: &str,
        settings: &BTreeMap<String, String>,
    ) -> Result<(), Error> {
        let body = json!({"settings": settings});
        self.done(Method::PUT, &["plugins", name, "settings"], Some(body))
            .await
    }

    /// Asks the plugin `plugin`, which is on in the client's project, to do `action`, as
    /// the caller, who needs what the action needs. `body` is the action's own JSON, and so
    /// is the answer. Unlike the calls about plugins above it is not for system admins
    /// alone.
    pub async fn plugin_action(
        &self,
        plugin: &str,
        action: &str,
        body: &Value,
    ) -> Result<Value, Error> {
        self.answer(
            Method::POST,
            &["plugins", plugin, "actions", action],
            Some(body.clone()),
        )
        .await
    }

    /// Each action of each plugin on in the project, with what it takes, where it is offered
    /// and what it answers, as the server describes them.
    pub async fn plugin_actions(&self) -> Result<Value, Error> {
        self.answer(Method::GET, &["plugin-actions"], None).await
    }

    /// Reads every change, oldest first.
    pub async fn change_log(&self) -> Result<ChangeLog, Error> {
        self.answer(Method::GET, &["change-log"], None).await
    }

    /// Reads the entries `query` asks for, or one page of them.
    pub async fn find_change_log(&self, query: &ChangeLogQuery) -> Result<Paged<ChangeLog>, Error> {
        let mut parameters = query.page.query();
        add(&mut parameters, "flag", query.flag.as_deref());
        add(&mut parameters, "by", query.by.as_deref());
        if let Some((kind, id)) = &query.by_holder {
            add(&mut parameters, "by_kind", Some(kind));
            add(&mut parameters, "by_id", Some(&id.to_string()));
        }
        add(&mut parameters, "action", query.action.as_deref());
        self.list(&["change-log"], &parameters).await
    }

    /// Lists the projects the caller can act in.
    pub async fn projects(&self) -> Result<Projects, Error> {
        self.answer(Method::GET, &["projects"], None).await
    }

    /// The project the client acts in: its name, when it was created and its signer.
    pub async fn project(&self) -> Result<ProjectDetail, Error> {
        self.answer(Method::GET, &["project"], None).await
    }

    /// Creates a project, as a system admin.
    pub async fn create_project(&self, name: &str) -> Result<Project, Error> {
        let body = json!({"name": name});
        self.answer(Method::POST, &["projects"], Some(body)).await
    }

    /// Renames the project `from` to `to`, as a system admin. Everything it holds goes
    /// with it, and a client that names the old project is refused from then on.
    pub async fn rename_project(&self, from: &str, to: &str) -> Result<Project, Error> {
        let body = json!({"name": to});
        self.answer(Method::PUT, &["projects", from, "name"], Some(body))
            .await
    }

    /// Reads every change to the install, oldest first, as a system admin.
    pub async fn install_change_log(&self) -> Result<ChangeLog, Error> {
        self.answer(Method::GET, &["install", "change-log"], None)
            .await
    }

    /// Makes a person a system admin, or stops them being one, as a system admin.
    pub async fn set_system_admin(&self, id: i64, system_admin: bool) -> Result<(), Error> {
        let body = json!({"system_admin": system_admin});
        self.done(
            Method::PUT,
            &["people", &id.to_string(), "system-admin"],
            Some(body),
        )
        .await
    }

    /// Makes the project match `file`, the text of a file in the import format
    /// (`docs/import.md`), or changes nothing and says which line is refused and why. The
    /// text is sent as it is, so that line is the file's.
    pub async fn import(&self, file: &str) -> Result<Imported, Error> {
        self.send_file(&["import"], file, None).await
    }

    /// Says what [`Client::import`] of `file` would change, without making it.
    pub async fn preview_import(&self, file: &str) -> Result<Imported, Error> {
        self.send_file(&["import", "preview"], file, None).await
    }

    /// Counts the devices [`Client::import`] of `file` would turn each flag on and off for,
    /// which reads the whole fleet. Refused with [`Error::Conflict`] when the import would no
    /// longer do what the preview with the digest `expected` showed. It is not made again
    /// when the time for its answer runs out, since it would take as long.
    pub async fn count_import(
        &self,
        file: &str,
        expected: Option<&str>,
    ) -> Result<ImportReach, Error> {
        let path = ["import", "preview", "counts"];
        self.send_file(&path, file, expected).await
    }

    async fn send_file<T: DeserializeOwned>(
        &self,
        path: &[&str],
        file: &str,
        expected: Option<&str>,
    ) -> Result<T, Error> {
        let (method, mut url) = (Method::POST, self.url(path)?);
        if let Some(expected) = expected {
            url.query_pairs_mut().append_pair("expected", expected);
        }
        let call = Call::of(&method, path);
        let (status, text) = self.exchange(call, method, url, None, Some(file)).await?;
        decode(status, self.json(status, &text)?)
    }

    /// Reads the project's current state as a file in the import format. The text is the
    /// server's own: the same state always gives the same.
    pub async fn export(&self) -> Result<String, Error> {
        let url = self.url(&["export"])?;
        let (status, text) = self
            .exchange(Call::Reads, Method::GET, url, None, None)
            .await?;
        self.json(status, &text)?;
        Ok(text)
    }

    /// Reads the operator API's OpenAPI document.
    pub async fn openapi(&self) -> Result<Value, Error> {
        self.answer(Method::GET, &["openapi.json"], None).await
    }

    /// Calls the route whose path after `/v1` is `path`, for a caller that learns the
    /// routes from the OpenAPI document, such as `iof mcp`. `project` names the project
    /// in place of the client's. Answers the status and body, a refusal's included, with
    /// `{"error": "<sentence>"}`; it is retried as every other call is.
    pub async fn request(
        &self,
        method: &str,
        path: &[&str],
        query: &[(String, String)],
        project: Option<&str>,
        body: Option<Value>,
    ) -> Result<(u16, Option<Value>), Error> {
        let method = Method::from_bytes(method.as_bytes())
            .map_err(|_| Error::InvalidRequest(format!("\"{method}\" is not an HTTP method")))?;
        let project = project.map(project_header).transpose()?;
        let mut url = self.url(path)?;
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        let call = Call::of(&method, path);
        match self.send(call, method, url, project.as_ref(), body).await {
            Ok((status, body)) => Ok((status.as_u16(), body)),
            Err(error) => match error.status() {
                Some(status) => Ok((status, Some(json!({"error": error.message()})))),
                None => Err(error),
            },
        }
    }

    /// Makes a call whose route answers with a body, and decodes it.
    async fn answer<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &[&str],
        body: Option<Value>,
    ) -> Result<T, Error> {
        let (status, answer) = self.call(method, path, body).await?;
        decode(status, answer)
    }

    /// Reads a list with these query parameters.
    async fn list<T: DeserializeOwned>(&self, path: &[&str], query: &Query) -> Result<T, Error> {
        let mut url = self.url(path)?;
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        let (status, answer) = self.send(Call::Reads, Method::GET, url, None, None).await?;
        decode(status, answer)
    }

    /// Makes a call whose route answers with no body. A body, if any, is ignored.
    async fn done(&self, method: Method, path: &[&str], body: Option<Value>) -> Result<(), Error> {
        self.call(method, path, body).await.map(|_| ())
    }

    /// Calls the route at `path` in the client's project.
    async fn call(
        &self,
        method: Method,
        path: &[&str],
        body: Option<Value>,
    ) -> Result<(StatusCode, Option<Value>), Error> {
        let call = Call::of(&method, path);
        self.send(call, method, self.url(path)?, None, body).await
    }

    /// Makes the call with a JSON body, and returns the answer's status and body, or
    /// `None` when it has none.
    async fn send(
        &self,
        call: Call,
        method: Method,
        url: Url,
        project: Option<&HeaderValue>,
        body: Option<Value>,
    ) -> Result<(StatusCode, Option<Value>), Error> {
        let body = body.map(|body| body.to_string());
        let sent = self.exchange(call, method, url, project, body.as_deref());
        let (status, text) = sent.await?;
        Ok((status, self.json(status, &text)?))
    }

    /// The answer's JSON, or `None` for an empty answer.
    fn json(&self, status: StatusCode, text: &str) -> Result<Option<Value>, Error> {
        if text.is_empty() {
            return Ok(None);
        }
        serde_json::from_str(text).map(Some).map_err(|_| {
            Error::InvalidAnswer(format!(
                "the server's answer ({status}) is not JSON; is {} an IoF server?",
                self.base
            ))
        })
    }

    /// Makes the call, again after a failure that can pass when making it again is safe,
    /// and returns the answer's status and text. `body` is the text of a JSON body.
    async fn exchange(
        &self,
        call: Call,
        method: Method,
        url: Url,
        project: Option<&HeaderValue>,
        body: Option<&str>,
    ) -> Result<(StatusCode, String), Error> {
        // A read changes nothing, so it is made again after any failure that can pass. A
        // PUT or DELETE the server may have applied would get another answer made again (a
        // flag enabled already is refused, a removed flag is not found), so it is made again only
        // when it can't have been applied. Another POST creates or asks for something, so
        // it is made once.
        let retries = |retry: Retry| match (call, &method) {
            (Call::Reads, _) => retry != Retry::Never,
            (Call::Counts, _) => !matches!(retry, Retry::Never | Retry::TimedOut),
            (Call::Changes, &Method::POST) => false,
            (Call::Changes, _) => retry == Retry::Unapplied,
        };
        let mut wait = self.first_wait;
        let mut attempt = 1;
        loop {
            let attempted = self.attempt(&method, url.clone(), project, body);
            match attempted.await {
                Err(failure) if retries(failure.retry) && attempt < ATTEMPTS => {
                    if let Some(notice) = &self.on_retry {
                        notice(&failure.error, attempt);
                    }
                    // A server past what it serves answers 503 with Retry-After, so making
                    // the call sooner would only add to that.
                    let after = failure.retry_after.unwrap_or_default();
                    tokio::time::sleep(wait.max(after)).await;
                    wait *= 2;
                    attempt += 1;
                }
                result => return result.map_err(|failure| failure.into_error(call)),
            }
        }
    }

    async fn attempt(
        &self,
        method: &Method,
        url: Url,
        project: Option<&HeaderValue>,
        body: Option<&str>,
    ) -> Result<(StatusCode, String), Failure> {
        let mut request = self
            .http
            .request(method.clone(), url)
            .bearer_auth(&self.key);
        if let Some(project) = project.or(self.project.as_ref()) {
            request = request.header("IoF-Project", project.clone());
        }
        if let Some(body) = body {
            request = request
                .header(CONTENT_TYPE, "application/json")
                .body(body.to_owned());
        }
        let response = request.send().await.map_err(|error| Failure {
            retry: if error.is_connect() {
                Retry::Unapplied
            } else if error.is_timeout() {
                Retry::TimedOut
            } else {
                Retry::Never
            },
            error: Error::Unreachable(format!("no answer from the server: {error}")),
            retry_after: None,
        })?;
        let status = response.status();
        let retry_after = retry_after(response.headers());
        let text = response.text().await.map_err(|error| Failure {
            retry: if error.is_timeout() {
                Retry::TimedOut
            } else {
                Retry::MaybeApplied
            },
            error: Error::Unreachable(format!("the server's answer broke off: {error}")),
            retry_after: None,
        })?;
        if !status.is_success() {
            // A proxy in front of the server may answer with HTML or text, not JSON.
            let message = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|body| body["error"].as_str().map(str::to_owned))
                .unwrap_or_else(|| "no reason given".to_owned());
            return Err(Failure {
                retry: if matches!(
                    status,
                    StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE
                ) {
                    Retry::Unapplied
                } else if status == StatusCode::GATEWAY_TIMEOUT {
                    Retry::TimedOut
                } else if status.is_server_error() {
                    Retry::MaybeApplied
                } else {
                    Retry::Never
                },
                error: Error::refused(status.as_u16(), message),
                retry_after,
            });
        }
        Ok((status, text))
    }

    /// The URL of the route whose path after `/v1` is `path`. A URL changes some names as
    /// it takes them: it drops a segment of `.`, climbs out of one of `..`, and strips a
    /// tab, line feed or carriage return. Such a name is refused, because the call would
    /// reach another name or route. Each segment is checked in the URL as built, so the
    /// check holds whatever the URL does to a name.
    fn url(&self, path: &[&str]) -> Result<Url, Error> {
        let base = &self.base;
        let pathless =
            || Error::InvalidRequest(format!("the server URL \"{base}\" cannot take a path"));
        let mut url = base.clone();
        url.path_segments_mut()
            .map_err(|()| pathless())?
            .pop_if_empty()
            .push("v1");
        for name in path {
            let before = url.path_segments().ok_or_else(pathless)?.count();
            url.path_segments_mut().map_err(|()| pathless())?.push(name);
            let segments = url.path_segments().ok_or_else(pathless)?;
            let (count, last) = segments.fold((0, ""), |(count, _), segment| (count + 1, segment));
            let sent = percent_decode_str(last).decode_utf8();
            if count != before + 1 || sent.ok().as_deref() != Some(*name) {
                return Err(Error::InvalidRequest(format!(
                    "the name {name:?} cannot be sent in a URL path"
                )));
            }
        }
        Ok(url)
    }
}
