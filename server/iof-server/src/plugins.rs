//! Plugins: WebAssembly components the server runs in a sandbox, installed and granted by
//! install admins (IOF-196 to IOF-208, IOF-231, IOF-234, IOF-239, IOF-241). See
//! `design/plugins.md`.
//!
//! This holds what is installed, in the database, and [`Plugins`] runs it: `sandbox` makes
//! each call and `host` answers what a call asks of the server. A plugin's operations are
//! the operator API's own routes, so who a plugin is to them is [`caller`].

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{AnyConnection, AnyPool};
use tokio::task::JoinSet;

use sqlx::postgres::PgConnection;

use crate::api::{Clock, PageCounts};
use crate::database::{Bit, Snapshots, postgres};
use crate::decision_hooks::{self, Rule, Verdict};
use crate::keys::{self, Caller, Holder, Kind};
use crate::projects;
use crate::roles::{self, Role};
use crate::signer::Signings;
use crate::webhooks::{self, Registration};

pub mod forge;
pub mod github;
mod host;
mod needs;
pub mod publishers;
mod sandbox;
pub mod schema;
pub mod source;

pub use needs::Needs;

/// The name the rollout schedules plugin is installed under, which `iof` and the web UI look
/// for. See `docs/plugins.md`.
pub const ROLLOUT_SCHEDULES: &str = "rollout-schedules";

/// How long the running dispatcher waits before it looks for work again.
const TICK: Duration = Duration::from_secs(1);

/// How much of why a plugin failed, and of what it says of itself, is kept.
const LONGEST: usize = 2000;
const MOST_STATUS_LINES: usize = 100;

/// `text` fit to show in a terminal or a page: no control character but a new line, and at
/// most `most` characters.
fn shown(text: &str, most: usize) -> String {
    text.chars()
        .map(|c| if c.is_control() && c != '\n' { ' ' } else { c })
        .take(most)
        .collect()
}

/// What a plugin is held to: what it declared, unless an install admin overrode it
/// (IOF-241). Both are above 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub memory_bytes: u64,
    /// How long one call may run, not counting what its operations wait for.
    pub call_timeout_ms: u64,
}

/// What an install admin gives in place of what a plugin declared. A limit left out is
/// the declared need.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Overrides {
    pub memory_bytes: Option<u64>,
    pub call_timeout_ms: Option<u64>,
}

impl Overrides {
    /// The limits: each override, or else the declared need.
    fn over(self, needs: Needs) -> Limits {
        Limits {
            memory_bytes: self.memory_bytes.unwrap_or(needs.memory_bytes),
            call_timeout_ms: self.call_timeout_ms.unwrap_or(needs.call_timeout_ms),
        }
    }
}

/// The most memory and call time an install admin allows any plugin, from the
/// configuration file. A limit left out has no maximum: IoF sets none (IOF-241).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Maximum {
    pub memory_bytes: Option<u64>,
    pub call_timeout_ms: Option<u64>,
}

/// What a plugin's calls used since it was last turned on or changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Used {
    /// The most memory a call held.
    pub peak_memory_bytes: u64,
    /// The longest a call ran in its own time, in milliseconds, rounded up.
    pub slowest_call_ms: u64,
}

/// A plugin granted as a decision hook.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HookGrant {
    /// What happens to a change while the plugin has failed (IOF-206). No default.
    pub on_no_answer: Rule,
}

/// A plugin granted as the field source of its projects (IOF-337, IOF-341). Both are
/// required: IoF sets no default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldSourceGrant {
    /// How long a check-in waits for the plugin's answer, the wait for a turn included.
    pub timeout_ms: u64,
    /// How many of these calls one server copy runs at once.
    pub max_concurrent: u64,
}

/// Everything a plugin may do (IOF-200). A new plugin is granted nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Grant {
    pub projects: Vec<String>,
    /// The role it has in each of them, or none to call no operation.
    pub role: Option<Role>,
    /// The groups it is limited to, in each project, or `None` for every device.
    pub groups: Option<Vec<String>>,
    pub own_flags: bool,
    /// The events it receives, of those webhooks offer.
    pub events: Vec<String>,
    /// The size of its storage, or `None` for none.
    pub storage_bytes: Option<u64>,
    /// A clock and timers.
    pub clock: bool,
    /// The hosts it may send HTTP requests to, as `host` or `host:port`.
    pub hosts: Vec<String>,
    pub decision_hook: Option<HookGrant>,
    /// Its projects' field source: asked for device field values at their check-ins.
    pub field_source: Option<FieldSourceGrant>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SettingKind {
    Text,
    Number,
    Boolean,
}

/// One setting a plugin describes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingField {
    pub name: String,
    pub description: String,
    pub kind: SettingKind,
}

/// What an operator must be allowed to do to call an action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    Reading,
    SettingAFlag,
    /// `groups.manage`, limited to no groups.
    ManagingGroups,
}

/// Where an action is offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    /// The project: the plugin's page.
    Project,
    /// One flag, which its input's `flag` names: a section of that flag's page.
    Flag,
}

/// Whether `name` can name a plugin or an action: ASCII letters, digits, `-` and `_`, with
/// no `_` at either end and no `__`, so that the MCP server's `<plugin>__<action>` names
/// one action of one plugin (IOF-393).
fn valid_name(name: &str) -> bool {
    projects::valid_name(name)
        && !name.starts_with('_')
        && !name.ends_with('_')
        && !name.contains("__")
}

/// What a name of a plugin or an action may be, for a refusal.
const NAMES: &str = "use ASCII letters, digits, \"-\" and \"_\", with no \"_\" at either end \
                     and no \"__\"";

/// Refuses an input whose property names `iof plugin act` can't take as options: each is a
/// name, none starts with `-` or `_`, which would make an option of `--` and more, none is
/// `help`, and no two are the same once `_` is `-` (IOF-393).
fn optional(input: &Value) -> Result<(), String> {
    let Some(properties) = input.get("properties").and_then(Value::as_object) else {
        return Ok(());
    };
    let mut options = HashSet::new();
    for name in properties.keys() {
        if !projects::valid_name(name) {
            return Err(format!(
                "the property {:?}, which is not a name: use ASCII letters, digits, \"-\" and \
                 \"_\"",
                shown(name, 100)
            ));
        }
        let option = name.replace('_', "-");
        if option.starts_with('-') {
            return Err(format!(
                "the property {name:?}, whose option starts with \"-\" once \"_\" is \"-\""
            ));
        }
        if ["help", "project", "server"].contains(&name.as_str()) {
            return Err(format!(
                "the property {name:?}, which iof keeps for its own option --{name}"
            ));
        }
        if !options.insert(option) {
            return Err(format!(
                "the property {name:?}, which is another's once \"_\" is \"-\", as iof's \
                 options are"
            ));
        }
    }
    Ok(())
}

/// The action a plugin described, once its input and result are seen to be in the subset
/// of [`schema`], and an action for one flag to take that flag (IOF-393).
fn described_action(action: sandbox::Action) -> Result<ActionField, Error> {
    let refused = |why: String| {
        Error::Component(format!(
            "it describes the action {:?} with {why}",
            shown(&action.name, 100)
        ))
    };
    let input = schema::checked(&action.input, true)
        .map_err(|why| refused(format!("an input that is not a schema IoF reads: {why}")))?;
    optional(&input).map_err(|why| refused(format!("an input with {why}")))?;
    let result = schema::checked(&action.result, false)
        .map_err(|why| refused(format!("a result that is not a schema IoF reads: {why}")))?;
    let applies_to = match action.applies_to {
        sandbox::Placement::Project => Placement::Project,
        sandbox::Placement::Flag => Placement::Flag,
    };
    let takes_a_flag = input["properties"]["flag"]["format"] == "iof-flag"
        && input["required"]
            .as_array()
            .is_some_and(|required| required.contains(&json!("flag")));
    if applies_to == Placement::Flag && !takes_a_flag {
        return Err(refused(
            "a place on a flag's page and an input whose required \"flag\" is not of the \
             format iof-flag"
                .to_owned(),
        ));
    }
    Ok(ActionField {
        description: shown(&action.description, LONGEST),
        needs: match action.needs {
            sandbox::Access::Reading => Access::Reading,
            sandbox::Access::SettingAFlag => Access::SettingAFlag,
            sandbox::Access::ManagingGroups => Access::ManagingGroups,
        },
        applies_to,
        input,
        result,
        changes: action.changes,
        name: action.name,
    })
}

/// Refuses actions whose input or result names, for a string's choices, an action of the
/// plugin that is missing, does not need only reading, says it changes something or needs
/// an input property, so that each surface can run it with no body to list the choices
/// (IOF-393).
fn choices_named(actions: &[ActionField], attachments: &[AttachmentField]) -> Result<(), Error> {
    let schemas = actions
        .iter()
        .flat_map(|action| {
            [&action.input, &action.result].map(|schema| ("action", &action.name, schema))
        })
        .chain(
            attachments
                .iter()
                .map(|attachment| ("attachment", &attachment.name, &attachment.schema)),
        );
    for (kind, of, schema) in schemas {
        for (path, name) in schema::choices(schema, "") {
            let refused = |why: &str| {
                Error::Component(format!(
                    "it describes the {kind} {:?}, whose {:?} takes its choices from {:?}, \
                     {why}",
                    shown(of, 100),
                    shown(&path, 100),
                    shown(name, 100)
                ))
            };
            let Some(listing) = actions.iter().find(|listing| listing.name == name) else {
                return Err(refused("which it does not describe"));
            };
            if listing.needs != Access::Reading {
                return Err(refused("which needs more than reading"));
            }
            if listing.changes {
                return Err(refused("which says it changes something"));
            }
            if listing.input["required"]
                .as_array()
                .is_some_and(|required| !required.is_empty())
            {
                return Err(refused("which needs an input property"));
            }
        }
    }
    Ok(())
}

/// The attachment a plugin described, once its name is seen to be one and its schema to be
/// in the subset of an action's input, with properties `iof` can take as options (IOF-403).
fn described_attachment(attachment: sandbox::Attachment) -> Result<AttachmentField, Error> {
    let refused = |why: String| {
        Error::Component(format!(
            "it describes the attachment {:?} with {why}",
            shown(&attachment.name, 100)
        ))
    };
    if !valid_name(&attachment.name) {
        return Err(Error::Component(format!(
            "it describes the attachment {:?}, which cannot name an attachment: {NAMES}",
            shown(&attachment.name, 100)
        )));
    }
    let schema = schema::checked(&attachment.schema, true)
        .map_err(|why| refused(format!("a schema that is not one IoF reads: {why}")))?;
    optional(&schema).map_err(|why| refused(format!("a schema with {why}")))?;
    let title = shown(&attachment.title, 100);
    if title.trim().is_empty() {
        return Err(refused("no title".to_owned()));
    }
    Ok(AttachmentField {
        name: attachment.name,
        title,
        schema,
    })
}

/// One action a plugin describes, which operators call. A plugin built for an interface
/// before 0.4.0 described no more than its name, description and needs: its action takes
/// any object and answers any JSON, and is said to change something, though such a plugin
/// does not run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionField {
    pub name: String,
    pub description: String,
    pub needs: Access,
    #[serde(default = "project")]
    pub applies_to: Placement,
    /// A JSON Schema of the request's body, in the subset of [`schema`].
    #[serde(default = "any_object")]
    pub input: Value,
    /// A JSON Schema of the answer, in the same subset.
    #[serde(default = "any")]
    pub result: Value,
    /// Whether it changes anything. One that does not is refused what would.
    #[serde(default = "changes")]
    pub changes: bool,
}

fn project() -> Placement {
    Placement::Project
}

fn any_object() -> Value {
    json!({"type": "object"})
}

fn any() -> Value {
    json!({})
}

fn changes() -> bool {
    true
}

/// Data a plugin attaches to flags and flag templates (IOF-403): its name, its title and
/// the JSON Schema of its value, in the subset of an action's input. See design/plugins.md,
/// "Attachments".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentField {
    pub name: String,
    pub title: String,
    pub schema: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Description {
    pub summary: String,
    pub settings: Vec<SettingField>,
    #[serde(default)]
    pub actions: Vec<ActionField>,
    /// Its guide, in Markdown (IOF-399).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guide: Option<String>,
    #[serde(default)]
    pub attachments: Vec<AttachmentField>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusLine {
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Off,
    Running,
    /// Stopped until an install admin turns it on again or changes it.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Failure {
    pub reason: String,
    pub at: i64,
}

/// An installed plugin as it is listed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Installed {
    pub id: i64,
    pub name: String,
    /// Of the component, in hex.
    pub sha256: String,
    pub summary: String,
    pub enabled: bool,
    pub state: State,
    pub failure: Option<Failure>,
    /// What it is held to.
    pub memory_bytes: u64,
    pub call_timeout_ms: u64,
    /// What the component says it needs.
    pub declared: Needs,
    /// What an install admin gave in place of that, which an update keeps.
    pub given: Overrides,
    pub used: Used,
    pub grant: Grant,
    /// The settings it describes, and those it was given.
    pub settings_schema: Vec<SettingField>,
    /// The actions it describes, which operators call.
    pub actions: Vec<ActionField>,
    /// What it attaches to flags and flag templates.
    pub attachments: Vec<AttachmentField>,
    pub settings: BTreeMap<String, String>,
    pub status: Vec<StatusLine>,
    pub installed_at: i64,
    /// The URL or release it was downloaded from, or `None` for a file.
    pub source: Option<String>,
    /// The version its publisher signed.
    pub version: Option<String>,
    /// Who signed it, or `None` for an unsigned file.
    pub signed_by: Option<SignedBy>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SignedBy {
    /// The publisher's name, which a removed one keeps.
    pub publisher: String,
    pub fingerprint: String,
    /// Whether the key is trusted now.
    pub trusted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    BadName(String),
    /// The name is an installed plugin's, whose component has this fingerprint.
    NameInUse {
        name: String,
        sha256: String,
    },
    NotFound(String),
    /// The file is not a plugin this server can run.
    Component(String),
    /// A limit is nothing.
    Limits,
    /// A plugin's limit passes the install's maximum.
    OverMaximum {
        limit: &'static str,
        wanted: String,
        maximum: String,
        declared: bool,
    },
    /// A decision hook's time limit is not under the server's request timeout.
    TooLong(Duration, u64),
    /// A field source's wait is not under the server's request timeout.
    WaitTooLong(Duration, u64),
    Grant(String),
    Setting(String),
    /// A component or a publisher the rules for sources and signatures turn away.
    Refused(String),
    NoPublisher(String),
    PublisherInUse(String),
    Database(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::BadName(name) => write!(f, "\"{name}\" cannot name a plugin: {NAMES}"),
            Error::NameInUse { name, sha256 } => write!(
                f,
                "a plugin named \"{name}\" is already installed, from the component with \
                 sha256 {sha256}. To install this one beside it, give it another name: \
                 --as <name> for iof, name in the configuration file, or the name field"
            ),
            Error::NotFound(name) => write!(f, "no plugin is named \"{name}\""),
            Error::Component(why) => write!(f, "the server can't run this plugin: {why}"),
            Error::Limits => f.write_str("memory_bytes and call_timeout_ms are above 0"),
            Error::OverMaximum {
                limit,
                wanted,
                maximum,
                declared,
            } => write!(
                f,
                "the plugin's {limit} of {wanted}, which {}, passes this install's maximum of \
                 {maximum}",
                if *declared {
                    "it declares"
                } else {
                    "was asked for"
                }
            ),
            Error::TooLong(limit, wanted) => write!(
                f,
                "a decision hook's call time limit is under the server's request timeout of {} \
                 ms, and this plugin's is {wanted} ms",
                limit.as_millis()
            ),
            Error::WaitTooLong(limit, wanted) => write!(
                f,
                "a field source's timeout_ms is under the server's request timeout of {} ms, \
                 and this grant's is {wanted} ms",
                limit.as_millis()
            ),
            Error::Grant(why)
            | Error::Setting(why)
            | Error::Refused(why)
            | Error::PublisherInUse(why) => f.write_str(why),
            Error::NoPublisher(name) => write!(f, "no publisher is named \"{name}\""),
            Error::Database(message) => write!(f, "database error: {message}"),
        }
    }
}

fn database(error: sqlx::Error) -> Error {
    Error::Database(error.to_string())
}

/// Who changes a plugin, as the change logs name them.
#[derive(Debug, Clone, Copy)]
pub struct Actor<'a> {
    pub name: &'a str,
    pub kind: &'a str,
    pub id: i64,
}

/// The server's configuration file, which installs plugins and turns them on and off.
const CONFIGURATION: Actor<'static> = Actor {
    name: "configuration",
    kind: "configuration",
    id: 0,
};

/// Whether a plugin's `start` has run, its queued events and its due timers, each event
/// and timer with the ID it is removed by.
type Queued = (Bit, Vec<(i64, String)>, Vec<(i64, String)>);

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    name: String,
    sha256: String,
    description: String,
    memory_bytes: i64,
    call_timeout_ms: i64,
    declared_memory_bytes: i64,
    declared_call_timeout_ms: i64,
    given_memory_bytes: Option<i64>,
    given_call_timeout_ms: Option<i64>,
    peak_memory_bytes: i64,
    slowest_call_ms: i64,
    source: Option<String>,
    version: Option<String>,
    publisher_key: Option<String>,
    #[sqlx(try_from = "Bit")]
    enabled: bool,
    settings: String,
    grants: String,
    status: String,
    failure: Option<String>,
    failed_at: Option<i64>,
    generation: i64,
    installed_at: i64,
}

const ROWS: &str = "SELECT id, name, sha256, description, memory_bytes, call_timeout_ms,
    declared_memory_bytes, declared_call_timeout_ms, peak_memory_bytes, slowest_call_ms, enabled,
    settings, grants, status, failure, failed_at, generation, installed_at, source, version,
    publisher_key, given_memory_bytes, given_call_timeout_ms FROM plugins";

impl Row {
    fn grant(&self) -> Grant {
        // Only this module writes it. One that can't be read grants nothing.
        serde_json::from_str(&self.grants).unwrap_or_default()
    }

    fn description(&self) -> Description {
        serde_json::from_str(&self.description).unwrap_or(Description {
            summary: String::new(),
            settings: Vec::new(),
            actions: Vec::new(),
            guide: None,
            attachments: Vec::new(),
        })
    }

    fn settings(&self) -> BTreeMap<String, String> {
        serde_json::from_str(&self.settings).unwrap_or_default()
    }

    fn limits(&self) -> Limits {
        Limits {
            memory_bytes: u64::try_from(self.memory_bytes).unwrap_or_default(),
            call_timeout_ms: u64::try_from(self.call_timeout_ms).unwrap_or_default(),
        }
    }

    /// The limits an install admin gave.
    fn given(&self) -> Overrides {
        let stored = |value: Option<i64>| value.and_then(|value| u64::try_from(value).ok());
        Overrides {
            memory_bytes: stored(self.given_memory_bytes),
            call_timeout_ms: stored(self.given_call_timeout_ms),
        }
    }

    fn declared(&self) -> Needs {
        let stored = |value: i64| u64::try_from(value).unwrap_or_default();
        Needs {
            memory_bytes: stored(self.declared_memory_bytes),
            call_timeout_ms: stored(self.declared_call_timeout_ms),
        }
    }

    fn listed(self) -> Installed {
        let description = self.description();
        let limits = self.limits();
        let declared = self.declared();
        let given = self.given();
        let stored = |value: i64| u64::try_from(value).unwrap_or_default();
        let used = Used {
            peak_memory_bytes: stored(self.peak_memory_bytes),
            slowest_call_ms: stored(self.slowest_call_ms),
        };
        Installed {
            grant: self.grant(),
            settings: self.settings(),
            state: match (self.enabled, &self.failure) {
                (false, _) => State::Off,
                (true, None) => State::Running,
                (true, Some(_)) => State::Failed,
            },
            failure: self.failure.map(|reason| Failure {
                reason,
                at: self.failed_at.unwrap_or_default(),
            }),
            status: serde_json::from_str(&self.status).unwrap_or_default(),
            id: self.id,
            name: self.name,
            sha256: self.sha256,
            summary: description.summary,
            settings_schema: description.settings,
            actions: description.actions,
            attachments: description.attachments,
            enabled: self.enabled,
            memory_bytes: limits.memory_bytes,
            call_timeout_ms: limits.call_timeout_ms,
            declared,
            given,
            used,
            installed_at: self.installed_at,
            source: self.source,
            version: self.version,
            signed_by: self.publisher_key.map(|key| SignedBy {
                publisher: String::new(),
                fingerprint: source::fingerprint(&key).unwrap_or_default(),
                trusted: false,
            }),
        }
    }
}

async fn row(connection: &mut AnyConnection, name: &str) -> Result<Row, Error> {
    // The statement is this module's own text.
    sqlx::query_as(sqlx::AssertSqlSafe(format!("{ROWS} WHERE name = $1")))
        .bind(name)
        .fetch_optional(connection)
        .await
        .map_err(database)?
        .ok_or_else(|| Error::NotFound(name.to_owned()))
}

async fn by_id(connection: &mut AnyConnection, id: i64) -> Result<Option<Row>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!("{ROWS} WHERE id = $1")))
        .bind(id)
        .fetch_optional(connection)
        .await
}

/// Every installed plugin, by name.
pub async fn list(connection: &mut AnyConnection) -> Result<Vec<Installed>, Error> {
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!("{ROWS} ORDER BY name")))
        .fetch_all(connection)
        .await
        .map_err(database)?;
    Ok(rows.into_iter().map(Row::listed).collect())
}

/// The guide of each installed plugin that has one, by the plugin's name: of those granted
/// `project`, whether on or off there, or of every plugin for `None` (IOF-399).
pub async fn guides(
    connection: &mut AnyConnection,
    project: Option<&str>,
) -> Result<Vec<(String, String)>, Error> {
    // The statement is this module's own text.
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!("{ROWS} ORDER BY name")))
        .fetch_all(connection)
        .await
        .map_err(database)?;
    Ok(rows
        .into_iter()
        .filter(|row| {
            project.is_none_or(|project| row.grant().projects.iter().any(|p| p == project))
        })
        .filter_map(|row| Some((row.name.clone(), row.description().guide?)))
        .collect())
}

pub async fn show(connection: &mut AnyConnection, name: &str) -> Result<Installed, Error> {
    Ok(row(connection, name).await?.listed())
}

/// Names who signed each plugin, and says whether that key is trusted now.
pub async fn name_signers(
    connection: &mut AnyConnection,
    settings: &source::Settings,
    installed: &mut [Installed],
) -> Result<(), Error> {
    let trusted = publishers::list(connection, settings).await?;
    for signed in installed
        .iter_mut()
        .filter_map(|plugin| plugin.signed_by.as_mut())
    {
        if let Some(publisher) = trusted
            .iter()
            .find(|publisher| publisher.fingerprint == signed.fingerprint)
        {
            signed.publisher.clone_from(&publisher.name);
            signed.trusted = true;
        } else {
            signed.publisher =
                sqlx::query_scalar("SELECT name FROM publishers WHERE fingerprint = $1")
                    .bind(&signed.fingerprint)
                    .fetch_optional(&mut *connection)
                    .await
                    .map_err(database)?
                    // A key IoF itself had in an earlier release has no row.
                    .unwrap_or_else(|| source::IOF.to_owned());
        }
    }
    Ok(())
}

/// The plugin with this ID as a caller of the operator API in `project`, or `None` when it
/// is off, has failed or is not granted the project. Its role and limits are those of its
/// grant, and it never manages the install.
pub(crate) async fn caller(
    connection: &mut AnyConnection,
    id: i64,
    project: &str,
) -> Result<Option<Caller>, sqlx::Error> {
    let Some(row) = by_id(connection, id).await? else {
        return Ok(None);
    };
    let grant = row.grant();
    if !row.enabled || row.failure.is_some() || !grant.projects.iter().any(|name| name == project) {
        return Ok(None);
    }
    let permissions = match &grant.role {
        Some(role) => roles::permissions_of(connection, project, role).await?,
        None => None,
    };
    Ok(Some(Caller {
        id: row.id,
        name: row.name,
        kind: Kind::Operator,
        role: grant.role,
        permissions,
        groups: grant.groups,
        own_flags: grant.own_flags,
        holder: Holder::Plugin,
        project: project.to_owned(),
        install_admin: false,
    }))
}

/// Names `to` in place of `from` in each plugin's grant, at the same place, inside a
/// rename's transaction (IOF-386). What the plugin is granted is the same, so it is not
/// started again and its waiting events and timers are kept. A call that began before names
/// the project as it was, and the host finds it at the same place in the grant.
pub(crate) async fn rename_project(
    connection: &mut AnyConnection,
    from: &str,
    to: &str,
) -> Result<(), sqlx::Error> {
    let granted: Vec<(i64, String)> = sqlx::query_as("SELECT id, grants FROM plugins")
        .fetch_all(&mut *connection)
        .await?;
    for (id, grants) in granted {
        // Only this module writes it. One that can't be read grants nothing.
        let mut grant: Grant = serde_json::from_str(&grants).unwrap_or_default();
        let Some(at) = grant.projects.iter().position(|name| name == from) else {
            continue;
        };
        to.clone_into(&mut grant.projects[at]);
        sqlx::query("UPDATE plugins SET grants = $1 WHERE id = $2")
            .bind(json!(grant).to_string())
            .bind(id)
            .execute(&mut *connection)
            .await?;
    }
    Ok(())
}

/// The event `body` naming its project `project`: the name the project has now, which a
/// rename since it was queued has changed. Its other members are kept as they are.
fn naming(body: String, project: &str) -> String {
    use serde_json::value::RawValue;

    #[derive(Deserialize, Serialize)]
    #[serde(deny_unknown_fields)]
    struct Queued {
        id: Box<RawValue>,
        #[serde(rename = "type")]
        kind: Box<RawValue>,
        created_at: Box<RawValue>,
        project: String,
        data: Box<RawValue>,
    }

    match serde_json::from_str::<Queued>(&body) {
        Ok(mut event) if event.project != project => {
            project.clone_into(&mut event.project);
            serde_json::to_string(&event).unwrap_or(body)
        }
        _ => body,
    }
}

/// Whether the plugin `name` is installed, on, and granted `project`: whether anything of it
/// is to be shown there. A plugin that has failed is on, and says so when asked.
pub(crate) async fn is_on_in(
    connection: &mut AnyConnection,
    name: &str,
    project: &str,
) -> Result<bool, sqlx::Error> {
    let found: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM plugins
         WHERE name = $1 AND enabled = 1
           AND EXISTS (SELECT 1 FROM json_each(grants, '$.projects') WHERE value = $2)",
    )
    .bind(name)
    .bind(project)
    .fetch_optional(connection)
    .await?;
    Ok(found.is_some())
}

/// Queues `events` of `project`, a list as `webhooks::emit_all` makes it, for each plugin
/// that is on and receives them, but not for the one that caused an event.
pub(crate) async fn queue(
    connection: &mut AnyConnection,
    project: &str,
    events: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO plugin_events (plugin, body, project)
         SELECT p.id, json_extract(e.value, '$.body'), $2
         FROM json_each($1) e CROSS JOIN plugins p
         WHERE p.enabled = 1 AND p.failure IS NULL
           AND p.name IS DISTINCT FROM json_extract(e.value, '$.from')
           AND EXISTS (SELECT 1 FROM json_each(p.grants, '$.projects') g WHERE g.value = $2)
           AND EXISTS (SELECT 1 FROM json_each(p.grants, '$.events') g
               WHERE g.value = json_extract(e.value, '$.chosen'))",
    )
    .bind(events)
    .bind(project)
    .execute(connection)
    .await?;
    Ok(())
}

/// A plugin that is a decision hook of a project.
#[derive(Debug, Clone)]
pub(crate) struct Hook {
    pub id: i64,
    pub name: String,
    on_no_answer: Rule,
}

/// The plugins that are decision hooks of `project`, those that have failed included.
pub(crate) async fn hooks(
    connection: &mut AnyConnection,
    project: &str,
) -> Result<Vec<Hook>, sqlx::Error> {
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{ROWS} WHERE enabled = 1 ORDER BY id"
    )))
    .fetch_all(connection)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let grant = row.grant();
            let hook = grant.decision_hook?;
            let hooks_it = grant.projects.iter().any(|name| name == project);
            hooks_it.then_some(Hook {
                id: row.id,
                name: row.name,
                on_no_answer: hook.on_no_answer,
            })
        })
        .collect())
}

// Changes. Each is made in the caller's transaction, with its entries in the change logs.

async fn log_install(
    connection: &mut AnyConnection,
    actor: Actor<'_>,
    action: &str,
    detail: Value,
    now: i64,
) -> Result<(), Error> {
    sqlx::query(
        "INSERT INTO install_log (at, by_name, by_kind, by_id, action, detail)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(now)
    .bind(actor.name)
    .bind(actor.kind)
    .bind(actor.id)
    .bind(action)
    .bind(detail.to_string())
    .execute(connection)
    .await
    .map_err(database)?;
    Ok(())
}

/// The projects the plugin is a decision hook of now, each with its rule.
fn hooked(row: &Row) -> Vec<(String, Rule)> {
    let grant = row.grant();
    match grant.decision_hook {
        Some(hook) if row.enabled => grant
            .projects
            .into_iter()
            .map(|project| (project, hook.on_no_answer))
            .collect(),
        _ => Vec::new(),
    }
}

/// Records, in each project's change log, that a plugin became or stopped being one of its
/// decision hooks (IOF-206).
async fn log_hooks(
    connection: &mut AnyConnection,
    actor: Actor<'_>,
    plugin: &str,
    before: &[(String, Rule)],
    after: &[(String, Rule)],
    now: i64,
) -> Result<(), Error> {
    let added = after
        .iter()
        .filter(|hook| !before.contains(hook))
        .map(|(project, rule)| {
            let detail = json!({"plugin": plugin, "on_no_answer": rule});
            (project, "add_plugin_hook", detail)
        });
    let removed = before
        .iter()
        .filter(|(project, _)| !after.iter().any(|(kept, _)| kept == project))
        .map(|(project, _)| (project, "remove_plugin_hook", json!({"plugin": plugin})));
    for (project, action, detail) in added.chain(removed) {
        sqlx::query(
            "INSERT INTO change_log (at, key_name, action, detail, by_kind, by_id, project)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(now)
        .bind(actor.name)
        .bind(action)
        .bind(detail.to_string())
        .bind(actor.kind)
        .bind(actor.id)
        .bind(project)
        .execute(&mut *connection)
        .await
        .map_err(database)?;
    }
    Ok(())
}

fn checked_limits(limits: Limits) -> Result<(i64, i64), Error> {
    if limits.memory_bytes == 0 || limits.call_timeout_ms == 0 {
        return Err(Error::Limits);
    }
    let stored = |value: u64| i64::try_from(value).unwrap_or(i64::MAX);
    Ok((stored(limits.memory_bytes), stored(limits.call_timeout_ms)))
}

/// A decision hook's time limit, and a field source's wait, must be under the request that
/// waits for it.
fn fits(grant: &Grant, limits: Limits, request_timeout: Option<Duration>) -> Result<(), Error> {
    if let (Some(most), Some(source)) = (request_timeout, grant.field_source)
        && Duration::from_millis(source.timeout_ms) >= most
    {
        return Err(Error::WaitTooLong(most, source.timeout_ms));
    }
    match request_timeout {
        Some(most)
            if grant.decision_hook.is_some()
                && Duration::from_millis(limits.call_timeout_ms) >= most =>
        {
            Err(Error::TooLong(most, limits.call_timeout_ms))
        }
        _ => Ok(()),
    }
}

/// The install's maximum.
pub async fn maximum(connection: &mut AnyConnection) -> Result<Maximum, Error> {
    let (memory, timeout): (Option<i64>, Option<i64>) =
        sqlx::query_as("SELECT memory_bytes, call_timeout_ms FROM plugin_maximum WHERE id = 1")
            .fetch_one(connection)
            .await
            .map_err(database)?;
    let stored = |value: Option<i64>| value.and_then(|value| u64::try_from(value).ok());
    Ok(Maximum {
        memory_bytes: stored(memory),
        call_timeout_ms: stored(timeout),
    })
}

/// Refuses limits that pass the install's maximum, naming the limit and both values.
/// `declared` says whether the plugin's own declaration is what passes it.
fn under(maximum: Maximum, limits: Limits, needs: Needs) -> Result<(), Error> {
    if let Some(most) = maximum.memory_bytes
        && limits.memory_bytes > most
    {
        return Err(Error::OverMaximum {
            limit: "memory limit",
            wanted: format!("{} bytes", limits.memory_bytes),
            maximum: format!("{most} bytes"),
            declared: limits.memory_bytes == needs.memory_bytes,
        });
    }
    if let Some(most) = maximum.call_timeout_ms
        && limits.call_timeout_ms > most
    {
        return Err(Error::OverMaximum {
            limit: "call time limit",
            wanted: format!("{} ms", limits.call_timeout_ms),
            maximum: format!("{most} ms"),
            declared: limits.call_timeout_ms == needs.call_timeout_ms,
        });
    }
    Ok(())
}

/// The host and, when it names one, the port of a granted host.
fn host_entry(entry: &str) -> Option<(String, Option<u16>)> {
    let (host, port) = match entry.rsplit_once(':') {
        // The colons of an IPv6 address are inside its brackets.
        Some((host, port)) if !port.contains(']') => (host, Some(port.parse().ok()?)),
        _ => (entry, None),
    };
    let url = reqwest::Url::parse(&format!("http://{host}/")).ok()?;
    let plain = url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none()
        && !host.contains(['/', '?', '#', '@']);
    let host = url.host_str()?;
    plain.then(|| (host.to_owned(), port))
}

/// The grant as it is stored, once everything in it is something the install has.
async fn checked_grant(connection: &mut AnyConnection, mut grant: Grant) -> Result<Grant, Error> {
    let refused = |why: String| Err(Error::Grant(why));
    grant.projects.sort();
    grant.projects.dedup();
    for project in &grant.projects {
        if !projects::exists(connection, project)
            .await
            .map_err(database)?
        {
            return refused(format!("no project is named \"{project}\""));
        }
    }
    if grant.role.is_none() && (grant.groups.is_some() || grant.own_flags) {
        return refused("a limit to groups or to owned flags needs a role".to_owned());
    }
    for project in &grant.projects {
        let in_project = |error: keys::Error| match error {
            keys::Error::Database(message) => Error::Database(message),
            other => Error::Grant(format!("in the project \"{project}\": {other}")),
        };
        if let Some(role) = &grant.role {
            keys::known(connection, project, role)
                .await
                .map_err(in_project)?;
        }
        keys::stored_groups(connection, project, grant.groups.as_deref())
            .await
            .map_err(in_project)?;
    }
    if let Some(groups) = &mut grant.groups {
        groups.sort();
        groups.dedup();
    }
    if let Some(unknown) = grant
        .events
        .iter()
        .find(|event| !webhooks::EVENT_TYPES.contains(&event.as_str()))
    {
        return refused(format!(
            "\"{unknown}\" is not an event; choose from {}",
            webhooks::EVENT_TYPES.join(", ")
        ));
    }
    grant.events = webhooks::EVENT_TYPES
        .iter()
        .filter(|known| grant.events.iter().any(|event| event == *known))
        .map(|known| (*known).to_owned())
        .collect();
    if grant.storage_bytes == Some(0) {
        return refused("storage is above 0 bytes; leave storage_bytes out for none".to_owned());
    }
    if let Some(wrong) = grant.hosts.iter().find(|host| host_entry(host).is_none()) {
        return refused(format!("\"{wrong}\" is not a host or a host:port"));
    }
    grant.hosts.sort();
    grant.hosts.dedup();
    if let Some(source) = grant.field_source
        && (source.timeout_ms == 0 || source.max_concurrent == 0)
    {
        return refused(
            "a field source's timeout_ms and max_concurrent are above 0; IoF sets no default"
                .to_owned(),
        );
    }
    Ok(grant)
}

/// Refuses a grant that makes the plugin `id` the field source of a project another plugin
/// is already the field source of: a project has one (IOF-337). The serving connection
/// holds the data lock, on PostgreSQL across every copy, so no other grant is written
/// between this read and the caller's write.
async fn one_field_source(
    connection: &mut AnyConnection,
    id: i64,
    grant: &Grant,
) -> Result<(), Error> {
    if grant.field_source.is_none() {
        return Ok(());
    }
    let others: Vec<(String, String)> =
        sqlx::query_as("SELECT name, grants FROM plugins WHERE id <> $1 ORDER BY name")
            .bind(id)
            .fetch_all(connection)
            .await
            .map_err(database)?;
    for (name, grants) in others {
        let other: Grant = serde_json::from_str(&grants).unwrap_or_default();
        if other.field_source.is_none() {
            continue;
        }
        if let Some(project) = grant.projects.iter().find(|p| other.projects.contains(p)) {
            return Err(Error::Grant(format!(
                "the plugin \"{name}\" is already the field source of the project \
                 \"{project}\", and a project has one"
            )));
        }
    }
    Ok(())
}

/// A component that compiles and says what it is.
pub struct Inspected {
    component: Vec<u8>,
    sha256: String,
    description: Description,
    /// The name the component declares, which it is installed under unless another is given.
    declared_name: String,
    needs: Needs,
    /// What the plugin is held to: its needs, or what an install admin gave instead.
    limits: Limits,
    /// What an install admin gave.
    given: Overrides,
    source: Option<String>,
    signed: Option<source::Signed>,
}

impl Inspected {
    /// The name the component declares.
    pub fn declared_name(&self) -> &str {
        &self.declared_name
    }
}

/// Where a component to be installed comes from.
pub enum Offered {
    /// Its bytes, and its `.minisig` file when it has one.
    File {
        component: Vec<u8>,
        signature: Option<String>,
    },
    /// An `https` URL, with its `.sha256` and `.minisig` files beside it, or a
    /// repository's release, written as [`forge::ReleaseSource`] reads it.
    Source(String),
}

fn fingerprint(component: &[u8]) -> String {
    hex::encode(Sha256::digest(component))
}

/// Marks that a PostgreSQL install holds its plugin settings.
pub(crate) const HOLD_SETTINGS: &str =
    "INSERT INTO plugin_settings_held (id) VALUES (1) ON CONFLICT (id) DO NOTHING";

/// A setting for the whole install that a configuration file has another value of.
pub(crate) struct Difference {
    pub setting: &'static str,
    pub here: String,
    pub install: String,
}

/// Whether a file install needs a publisher's signature.
async fn requires_signatures(connection: &mut AnyConnection) -> Result<bool, Error> {
    sqlx::query_scalar::<_, Bit>("SELECT require_signatures FROM plugin_maximum WHERE id = 1")
        .fetch_one(connection)
        .await
        .map(bool::from)
        .map_err(database)
}

/// Refuses what stopped being allowed between the checks of a component and its install.
async fn still_allowed(connection: &mut AnyConnection, inspected: &Inspected) -> Result<(), Error> {
    match &inspected.signed {
        Some(signed) => {
            let print = source::fingerprint(&signed.key).unwrap_or_default();
            if publishers::removed(connection, &print).await? {
                return Err(Error::Refused(format!(
                    "untrusted key: the publisher with the fingerprint {print} was just removed"
                )));
            }
        }
        None if requires_signatures(connection).await? => {
            return Err(Error::Refused(UNSIGNED.to_owned()));
        }
        None => {}
    }
    Ok(())
}

const UNSIGNED: &str = "missing signature: this install requires a publisher's signature, \
                        also for a file (require_plugin_signatures)";

/// The component's origin as the install's change log has it.
fn origin(inspected: &Inspected, detail: &mut Value) {
    if let Some(source) = &inspected.source {
        detail["source"] = json!(source);
    }
    if let Some(signed) = &inspected.signed {
        detail["version"] = json!(signed.version);
        detail["publisher_fingerprint"] = json!(source::fingerprint(&signed.key));
    }
}

/// Writes where a plugin's component came from and who signed it.
async fn keep_origin(
    connection: &mut AnyConnection,
    name: &str,
    inspected: &Inspected,
) -> Result<(), Error> {
    let signed = inspected.signed.as_ref();
    sqlx::query(
        "UPDATE plugins SET source = $1, version = $2, publisher_key = $3, signature = $4
         WHERE name = $5",
    )
    .bind(&inspected.source)
    .bind(signed.map(|signed| &signed.version))
    .bind(signed.map(|signed| &signed.key))
    .bind(signed.map(|signed| &signed.signature))
    .bind(name)
    .execute(connection)
    .await
    .map_err(database)?;
    Ok(())
}

/// Installs a plugin, off and granted nothing.
pub(crate) async fn install(
    connection: &mut AnyConnection,
    actor: Actor<'_>,
    name: &str,
    inspected: &Inspected,
    now: i64,
) -> Result<Installed, Error> {
    if !valid_name(name) {
        return Err(Error::BadName(name.to_owned()));
    }
    let taken: Option<String> = sqlx::query_scalar("SELECT sha256 FROM plugins WHERE name = $1")
        .bind(name)
        .fetch_optional(&mut *connection)
        .await
        .map_err(database)?;
    if let Some(sha256) = taken {
        return Err(Error::NameInUse {
            name: name.to_owned(),
            sha256,
        });
    }
    still_allowed(connection, inspected).await?;
    let limits = inspected.limits;
    let (memory, timeout) = checked_limits(limits)?;
    let (declared_memory, declared_timeout) = checked_limits(Limits {
        memory_bytes: inspected.needs.memory_bytes,
        call_timeout_ms: inspected.needs.call_timeout_ms,
    })?;
    sqlx::query(
        "INSERT INTO plugins (name, component, sha256, description, memory_bytes,
             call_timeout_ms, declared_memory_bytes, declared_call_timeout_ms, installed_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(name)
    .bind(&inspected.component)
    .bind(&inspected.sha256)
    .bind(json!(inspected.description).to_string())
    .bind(memory)
    .bind(timeout)
    .bind(declared_memory)
    .bind(declared_timeout)
    .bind(now)
    .execute(&mut *connection)
    .await
    .map_err(database)?;
    let id = row(connection, name).await?.id;
    keep_given(connection, id, inspected.given).await?;
    keep_origin(connection, name, inspected).await?;
    let mut detail = json!({
        "name": name,
        "declared_name": inspected.declared_name,
        "sha256": inspected.sha256,
        "memory_bytes": limits.memory_bytes,
        "call_timeout_ms": limits.call_timeout_ms,
        "declared": inspected.needs,
    });
    origin(inspected, &mut detail);
    log_install(connection, actor, "install_plugin", detail, now).await?;
    show(connection, name).await
}

/// Removes a plugin with its storage and its flags' ownership.
pub(crate) async fn remove(
    connection: &mut AnyConnection,
    actor: Actor<'_>,
    name: &str,
    now: i64,
) -> Result<(), Error> {
    let before = row(connection, name).await?;
    forget_attachments(connection, name)
        .await
        .map_err(database)?;
    sqlx::query("DELETE FROM flag_owners WHERE kind = 'plugin' AND owner_id = $1")
        .bind(before.id)
        .execute(&mut *connection)
        .await
        .map_err(database)?;
    sqlx::query("DELETE FROM plugins WHERE id = $1")
        .bind(before.id)
        .execute(&mut *connection)
        .await
        .map_err(database)?;
    log_install(
        connection,
        actor,
        "remove_plugin",
        json!({"name": name}),
        now,
    )
    .await?;
    log_hooks(connection, actor, name, &hooked(&before), &[], now).await
}

/// Takes what `plugin` attached off every flag and flag template, when it is removed
/// (IOF-403).
async fn forget_attachments(
    transaction: &mut AnyConnection,
    plugin: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM flag_attachments WHERE plugin = $1")
        .bind(plugin)
        .execute(&mut *transaction)
        .await?;
    let templates: Vec<(String, String, String)> =
        sqlx::query_as("SELECT project, name, body FROM flag_templates")
            .fetch_all(&mut *transaction)
            .await?;
    for (project, name, body) in templates {
        let Ok(mut template) = serde_json::from_str::<Value>(&body) else {
            continue;
        };
        let Some(attachments) = template
            .get_mut("attachments")
            .and_then(Value::as_array_mut)
        else {
            continue;
        };
        let before = attachments.len();
        attachments.retain(|attachment| attachment["plugin"] != plugin);
        if attachments.len() == before {
            continue;
        }
        sqlx::query("UPDATE flag_templates SET body = $1 WHERE project = $2 AND name = $3")
            .bind(template.to_string())
            .bind(&project)
            .bind(&name)
            .execute(&mut *transaction)
            .await?;
    }
    Ok(())
}

/// Forgets a failure and has `start` called again, as every change by an install admin does.
async fn restart(connection: &mut AnyConnection, id: i64) -> Result<(), Error> {
    sqlx::query(
        "UPDATE plugins SET failure = NULL, failed_at = NULL, started = 0, status = '[]',
             peak_memory_bytes = 0, slowest_call_ms = 0, generation = generation + 1
         WHERE id = $1",
    )
    .bind(id)
    .execute(connection)
    .await
    .map_err(database)?;
    Ok(())
}

async fn forget_work(connection: &mut AnyConnection, id: i64) -> Result<(), sqlx::Error> {
    for statement in [
        "DELETE FROM plugin_events WHERE plugin = $1",
        "DELETE FROM plugin_timers WHERE plugin = $1",
    ] {
        sqlx::query(statement)
            .bind(id)
            .execute(&mut *connection)
            .await?;
    }
    Ok(())
}

/// Turns a plugin on, from the start, or off.
pub(crate) async fn set_enabled(
    connection: &mut AnyConnection,
    actor: Actor<'_>,
    name: &str,
    enabled: bool,
    request_timeout: Option<Duration>,
    now: i64,
) -> Result<(), Error> {
    let before = row(connection, name).await?;
    if enabled {
        fits(&before.grant(), before.limits(), request_timeout)?;
    }
    sqlx::query("UPDATE plugins SET enabled = $1 WHERE id = $2")
        .bind(i64::from(enabled))
        .bind(before.id)
        .execute(&mut *connection)
        .await
        .map_err(database)?;
    restart(connection, before.id).await?;
    if !enabled {
        forget_work(connection, before.id).await.map_err(database)?;
    }
    let detail = json!({"name": name, "enabled": enabled});
    log_install(connection, actor, "set_plugin_enabled", detail, now).await?;
    let after = row(connection, name).await?;
    log_hooks(
        connection,
        actor,
        name,
        &hooked(&before),
        &hooked(&after),
        now,
    )
    .await
}

/// Replaces what a plugin is granted. Only an install admin calls this, who holds every
/// permission in every project, so no grant exceeds its giver (IOF-234).
pub(crate) async fn set_grant(
    connection: &mut AnyConnection,
    actor: Actor<'_>,
    name: &str,
    grant: Grant,
    request_timeout: Option<Duration>,
    now: i64,
) -> Result<(), Error> {
    let before = row(connection, name).await?;
    let grant = checked_grant(connection, grant).await?;
    fits(&grant, before.limits(), request_timeout)?;
    one_field_source(connection, before.id, &grant).await?;
    sqlx::query("UPDATE plugins SET grants = $1 WHERE id = $2")
        .bind(json!(grant).to_string())
        .bind(before.id)
        .execute(&mut *connection)
        .await
        .map_err(database)?;
    restart(connection, before.id).await?;
    // What was queued and set under the old grant is not acted on under the new one.
    forget_work(connection, before.id).await.map_err(database)?;
    let detail = json!({"name": name, "grant": grant});
    log_install(connection, actor, "set_plugin_grant", detail, now).await?;
    let after = row(connection, name).await?;
    log_hooks(
        connection,
        actor,
        name,
        &hooked(&before),
        &hooked(&after),
        now,
    )
    .await
}

pub(crate) async fn set_limits(
    connection: &mut AnyConnection,
    actor: Actor<'_>,
    name: &str,
    overrides: Overrides,
    request_timeout: Option<Duration>,
    now: i64,
) -> Result<(), Error> {
    let before = row(connection, name).await?;
    let limits = overrides.over(before.declared());
    let (memory, timeout) = checked_limits(limits)?;
    under(maximum(connection).await?, limits, before.declared())?;
    fits(&before.grant(), limits, request_timeout)?;
    sqlx::query("UPDATE plugins SET memory_bytes = $1, call_timeout_ms = $2 WHERE id = $3")
        .bind(memory)
        .bind(timeout)
        .bind(before.id)
        .execute(&mut *connection)
        .await
        .map_err(database)?;
    keep_given(connection, before.id, overrides).await?;
    restart(connection, before.id).await?;
    let detail = json!({
        "name": name,
        "memory_bytes": limits.memory_bytes,
        "call_timeout_ms": limits.call_timeout_ms,
    });
    log_install(connection, actor, "set_plugin_limits", detail, now).await
}

/// Records which limits an install admin gave.
async fn keep_given(
    connection: &mut AnyConnection,
    id: i64,
    given: Overrides,
) -> Result<(), Error> {
    let stored = |value: Option<u64>| value.map(|value| i64::try_from(value).unwrap_or(i64::MAX));
    sqlx::query(
        "UPDATE plugins SET given_memory_bytes = $1, given_call_timeout_ms = $2 WHERE id = $3",
    )
    .bind(stored(given.memory_bytes))
    .bind(stored(given.call_timeout_ms))
    .bind(id)
    .execute(connection)
    .await
    .map_err(database)?;
    Ok(())
}

/// Replaces a plugin's settings with `settings`, each one it describes.
pub(crate) async fn set_settings(
    connection: &mut AnyConnection,
    actor: Actor<'_>,
    name: &str,
    settings: &BTreeMap<String, String>,
    now: i64,
) -> Result<(), Error> {
    let before = row(connection, name).await?;
    let offered = before.description().settings;
    for (setting, value) in settings {
        let Some(field) = offered.iter().find(|field| &field.name == setting) else {
            return Err(Error::Setting(format!(
                "the plugin \"{name}\" has no setting \"{setting}\""
            )));
        };
        let (fits, wanted) = match field.kind {
            SettingKind::Text => (true, "text"),
            SettingKind::Number => (value.parse::<f64>().is_ok_and(f64::is_finite), "a number"),
            SettingKind::Boolean => (value == "true" || value == "false", "true or false"),
        };
        if !fits {
            return Err(Error::Setting(format!(
                "the setting \"{setting}\" is {wanted}, and \"{value}\" is not"
            )));
        }
    }
    sqlx::query("UPDATE plugins SET settings = $1 WHERE id = $2")
        .bind(json!(settings).to_string())
        .bind(before.id)
        .execute(&mut *connection)
        .await
        .map_err(database)?;
    restart(connection, before.id).await?;
    // The values may hold tokens, so the log names only which settings were given.
    let names: Vec<&String> = settings.keys().collect();
    let detail = json!({"name": name, "settings": names});
    log_install(connection, actor, "set_plugin_settings", detail, now).await
}

/// Puts another component under an installed plugin's name, keeping its grant and storage,
/// and the settings the new one still describes.
async fn replace(
    connection: &mut AnyConnection,
    actor: Actor<'_>,
    name: &str,
    inspected: &Inspected,
    now: i64,
) -> Result<(), Error> {
    still_allowed(connection, inspected).await?;
    let before = row(connection, name).await?;
    let mut settings = before.settings();
    settings.retain(|setting, _| {
        inspected
            .description
            .settings
            .iter()
            .any(|field| &field.name == setting)
    });
    // The limits are set after this, from the new needs and the entry's overrides.
    let stored = |value: u64| i64::try_from(value).unwrap_or(i64::MAX);
    sqlx::query(
        "UPDATE plugins SET component = $1, sha256 = $2, description = $3, settings = $4,
             declared_memory_bytes = $5, declared_call_timeout_ms = $6
         WHERE id = $7",
    )
    .bind(&inspected.component)
    .bind(&inspected.sha256)
    .bind(json!(inspected.description).to_string())
    .bind(json!(settings).to_string())
    .bind(stored(inspected.needs.memory_bytes))
    .bind(stored(inspected.needs.call_timeout_ms))
    .bind(before.id)
    .execute(&mut *connection)
    .await
    .map_err(database)?;
    restart(connection, before.id).await?;
    keep_origin(connection, name, inspected).await?;
    let mut detail = json!({"name": name, "sha256": inspected.sha256, "declared": inspected.needs});
    origin(inspected, &mut detail);
    log_install(connection, actor, "update_plugin", detail, now).await
}

/// A newer version of an installed plugin that has passed its checks.
pub struct Update {
    /// The plugin as it was when the checks were made.
    id: i64,
    sha256: String,
    source: Option<String>,
    inspected: Inspected,
}

/// Puts the newer component in the installed one's place, keeping its grant, whether it is
/// on, its storage, the settings the new one describes and the limits an install admin gave.
pub(crate) async fn update(
    connection: &mut AnyConnection,
    actor: Actor<'_>,
    name: &str,
    update: &Update,
    request_timeout: Option<Duration>,
    now: i64,
) -> Result<(), Error> {
    let before = row(connection, name).await?;
    if (before.id, &before.sha256, &before.source) != (update.id, &update.sha256, &update.source) {
        return Err(Error::Refused(format!(
            "the plugin \"{name}\" changed while it was being updated: try again"
        )));
    }
    let limits = before.given().over(update.inspected.needs);
    let (memory, timeout) = checked_limits(limits)?;
    under(maximum(connection).await?, limits, update.inspected.needs)?;
    fits(&before.grant(), limits, request_timeout)?;
    replace(connection, actor, name, &update.inspected, now).await?;
    sqlx::query("UPDATE plugins SET memory_bytes = $1, call_timeout_ms = $2 WHERE id = $3")
        .bind(memory)
        .bind(timeout)
        .bind(before.id)
        .execute(connection)
        .await
        .map_err(database)?;
    Ok(())
}

/// A `[[plugins]]` entry of the configuration file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Configured {
    /// What the plugin is installed under, when it is not the name the plugin declares.
    #[serde(default)]
    pub name: Option<String>,
    /// The component's file; an entry has this or `source`.
    #[serde(default)]
    pub file: Option<PathBuf>,
    /// The `https` URL or release the component is downloaded from.
    #[serde(default)]
    pub source: Option<String>,
    /// Holds what `source` serves to this component.
    #[serde(default)]
    pub sha256: Option<String>,
    /// The `.minisig` file of `file`.
    #[serde(default)]
    pub signature: Option<PathBuf>,
    /// In place of what the plugin declares, when given.
    #[serde(default)]
    pub memory_bytes: Option<u64>,
    #[serde(default)]
    pub call_timeout_ms: Option<u64>,
    /// On or off at each start; as it was last set when left out.
    #[serde(default)]
    pub enabled: Option<bool>,
}

impl Configured {
    /// Refuses an entry that does not say one thing to install.
    pub fn check(&self) -> Result<(), String> {
        match (&self.file, &self.source) {
            (Some(_), Some(_)) => Err("it has both file and source: choose one".to_owned()),
            (None, None) => Err("it has neither file nor source".to_owned()),
            (Some(_), None) if self.sha256.is_some() => {
                Err("sha256 goes with source, not with file".to_owned())
            }
            (None, Some(_)) if self.signature.is_some() => Err(
                "signature goes with file: a source's is the .minisig file beside it".to_owned(),
            ),
            _ => Ok(()),
        }
    }
}

/// What one entry names now, read from its files.
struct Named {
    /// What is kept to see whether the entry has changed since.
    applied: String,
    /// The component and signature of a `file` entry.
    file: Option<(Vec<u8>, Option<String>)>,
}

// Running them.

/// Reads the files an entry names.
fn read_entry(entry: &Configured) -> Result<Named, String> {
    let read = |path: &PathBuf| {
        std::fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))
    };
    let Some(file) = &entry.file else {
        let applied = json!({"source": entry.source, "sha256": entry.sha256, "name": entry.name});
        return Ok(Named {
            applied: applied.to_string(),
            file: None,
        });
    };
    let component = read(file)?;
    let signature = entry
        .signature
        .as_ref()
        .map(|path| {
            String::from_utf8(read(path)?)
                .map_err(|_| format!("{} is not a minisign signature", path.display()))
        })
        .transpose()?;
    let applied = json!({
        "file": fingerprint(&component),
        "signature": signature.as_ref().map(|text| fingerprint(text.as_bytes())),
    });
    Ok(Named {
        applied: applied.to_string(),
        file: Some((component, signature)),
    })
}

/// What a plugin's operations are served with, as the server's operator API is.
#[derive(Clone)]
pub struct Options {
    pub restore_on_enable: bool,
    /// The project and role of each `[[oidc.map]]` entry; `None` for the default project.
    pub mapped_roles: Vec<(Option<String>, Role)>,
    pub webhooks: Option<Registration>,
    pub decision_hooks: decision_hooks::Settings,
    /// How a component is downloaded and whom IoF itself trusts.
    pub sources: source::Settings,
    /// What `GET /v1/project` says of each project's signer.
    pub signing: Signings,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            restore_on_enable: false,
            mapped_roles: Vec::new(),
            webhooks: Some(Registration { allow_http: false }),
            decision_hooks: decision_hooks::Settings::default(),
            sources: source::Settings::default(),
            signing: Signings::default(),
        }
    }
}

/// A plugin's turn, held until dropped.
struct Turn {
    _here: tokio::sync::OwnedMutexGuard<()>,
    _everywhere: Option<PgConnection>,
}

/// The plugin host. Clones share what has been compiled.
#[derive(Clone)]
pub struct Plugins(Arc<Inner>);

struct Inner {
    pool: AnyPool,
    /// Opened by the first read that asks for it.
    snapshots: OnceLock<Snapshots>,
    page_counts: PageCounts,
    clock: Clock,
    options: Options,
    /// Each component compiled so far, by its fingerprint.
    compiled: Mutex<HashMap<String, sandbox::Compiled>>,
    /// One for each plugin, held while its `start`, events, timers and actions run, so
    /// that none of them reads what another is writing.
    turns: Mutex<HashMap<i64, Arc<tokio::sync::Mutex<()>>>>,
    /// A permit for each question to a decision hook the server has out.
    questions: Arc<tokio::sync::Semaphore>,
    /// For each field source, its permits for the calls it may have under way at once, and
    /// how many it was granted.
    supplies: Mutex<HashMap<i64, (u64, Arc<tokio::sync::Semaphore>)>>,
}

/// What a field source answered at a check-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Supply {
    /// Every value of the project's fields a plugin sets, by name.
    Values(Vec<(String, String)>),
    Unchanged,
    /// None in time, or none at all: the device keeps its values (IOF-342).
    NoAnswer,
}

/// A project's field source as it is granted now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FieldSource {
    pub id: i64,
    /// The plugin's generation, which every change by an install admin moves on, so an
    /// answer given under another grant is told apart.
    pub generation: i64,
    pub grant: FieldSourceGrant,
}

/// The field source of `project`: a plugin that is on, has not failed and is granted the
/// project and `field_source`.
pub(crate) async fn field_source(
    connection: &mut AnyConnection,
    project: &str,
) -> Result<Option<FieldSource>, sqlx::Error> {
    // A grant with none stores `"field_source":null`, so most plugins are not read.
    let sources: Vec<(i64, i64, String)> = sqlx::query_as(
        "SELECT id, generation, grants FROM plugins
         WHERE enabled = 1 AND failure IS NULL AND grants LIKE '%\"field_source\":{%'
         ORDER BY id",
    )
    .fetch_all(connection)
    .await?;
    Ok(sources.into_iter().find_map(|(id, generation, grants)| {
        let grant: Grant = serde_json::from_str(&grants).ok()?;
        let source = grant.field_source?;
        grant
            .projects
            .iter()
            .any(|granted| granted == project)
            .then_some(FieldSource {
                id,
                generation,
                grant: source,
            })
    }))
}

/// Why a plugin's component could not be made ready to run.
enum NotReady {
    /// The database did not give it, which says nothing of the plugin.
    Unread(String),
    Broken(String),
}

async fn compile(component: Vec<u8>) -> Result<(sandbox::Compiled, Vec<u8>), String> {
    tokio::task::spawn_blocking(move || Ok((sandbox::compile(&component)?, component)))
        .await
        .map_err(|error| format!("cannot compile it: {error}"))?
}

impl Plugins {
    pub fn new(pool: AnyPool, clock: Clock, options: Options) -> Self {
        Self(Arc::new(Inner {
            pool,
            snapshots: OnceLock::new(),
            page_counts: PageCounts::default(),
            clock,
            options,
            compiled: Mutex::default(),
            turns: Mutex::default(),
            questions: Arc::new(tokio::sync::Semaphore::new(decision_hooks::AT_ONCE)),
            supplies: Mutex::default(),
        }))
    }

    pub(crate) fn pool(&self) -> &AnyPool {
        &self.0.pool
    }

    /// The database for reads too long to take a turn of `pool`.
    pub(crate) fn snapshots(&self) -> &Snapshots {
        self.0
            .snapshots
            .get_or_init(|| Snapshots::of(self.pool().connect_options().as_ref().clone()))
    }

    /// A permit for each question to a decision hook the server may have out.
    pub(crate) fn questions(&self) -> Arc<tokio::sync::Semaphore> {
        self.0.questions.clone()
    }

    /// The device counts of the flag list, shared between those who read it.
    pub(crate) fn page_counts(&self) -> &PageCounts {
        &self.0.page_counts
    }

    pub(crate) fn clock(&self) -> &Clock {
        &self.0.clock
    }

    pub(crate) fn options(&self) -> &Options {
        &self.0.options
    }

    fn compiled(&self) -> MutexGuard<'_, HashMap<String, sandbox::Compiled>> {
        // Each use is one call on the map, so a panic leaves it whole.
        self.0
            .compiled
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for the plugin's turn, in this copy and, on PostgreSQL, among all of them.
    async fn turn(&self, id: i64) -> Result<Turn, String> {
        let here = {
            // Each use is one call on the map, so a panic leaves it whole.
            let mut turns = self.0.turns.lock().unwrap_or_else(PoisonError::into_inner);
            turns.entry(id).or_default().clone()
        };
        let here = here.lock_owned().await;
        let url = &self.pool().connect_options().database_url;
        let everywhere = match url.scheme() {
            "sqlite" => None,
            // A connection of its own, so the turn is held while the data lock is not.
            // PostgreSQL frees it when the connection is dropped.
            _ => Some(postgres::plugin_turn(url.as_str(), id).await?),
        };
        Ok(Turn {
            _here: here,
            _everywhere: everywhere,
        })
    }

    /// How sources are read.
    pub(crate) fn sources(&self) -> &source::Settings {
        &self.0.options.sources
    }

    /// Gets what is offered and checks its checksum and signature, then reads and compiles
    /// it as [`Plugins::inspect`] does. `sha256` holds it to a known component. Nothing is
    /// read from the component before the checks pass.
    pub async fn take(
        &self,
        offered: Offered,
        sha256: Option<&str>,
        overrides: Overrides,
    ) -> Result<Inspected, Error> {
        match offered {
            Offered::File {
                component,
                signature,
            } => {
                if let Some(wanted) = sha256 {
                    source::check_sum(&fingerprint(&component), wanted)
                        .map_err(|why| Error::Refused(format!("the file: {why}")))?;
                }
                self.checked(None, component, signature, None, overrides)
                    .await
            }
            Offered::Source(source) => {
                let downloaded = source::download(self.sources(), &source, sha256)
                    .await
                    .map_err(|why| Error::Refused(format!("{}: {why}", shown(&source, LONGEST))))?;
                self.checked(
                    Some(source),
                    downloaded.component,
                    Some(downloaded.signature),
                    downloaded.version.as_deref(),
                    overrides,
                )
                .await
            }
        }
    }

    /// Checks the signature of a component from `source`, or of a file, and inspects it.
    /// `version` is the one the signature has to state, where the source names one.
    async fn checked(
        &self,
        source: Option<String>,
        component: Vec<u8>,
        signature: Option<String>,
        version: Option<&str>,
        overrides: Overrides,
    ) -> Result<Inspected, Error> {
        let from = source
            .as_deref()
            .map_or_else(|| "the file".to_owned(), |source| shown(source, LONGEST));
        let refused = |why: String| Error::Refused(format!("{from}: {why}"));
        let signed = {
            let mut connection = self.pool().acquire().await.map_err(database)?;
            match &signature {
                Some(signature) => {
                    let keys: Vec<String> = publishers::list(&mut connection, self.sources())
                        .await?
                        .into_iter()
                        .map(|publisher| publisher.key)
                        .collect();
                    Some(source::verify(&component, signature, &keys).map_err(refused)?)
                }
                None if requires_signatures(&mut connection).await? => {
                    return Err(refused(UNSIGNED.to_owned()));
                }
                None => None,
            }
        };
        if let (Some(signed), Some(version)) = (&signed, version)
            && signed.version != version
        {
            return Err(refused(format!(
                "bad signature: it is for version {}, and the release is {version}",
                shown(&signed.version, 100)
            )));
        }
        let mut inspected = self.inspect(component, overrides).await?;
        if let Some(signed) = &signed
            && signed.name != inspected.declared_name
        {
            return Err(refused(format!(
                "bad signature: it is for the plugin \"{}\", and the component declares \"{}\"",
                shown(&signed.name, 100),
                inspected.declared_name
            )));
        }
        inspected.source = source;
        inspected.signed = signed;
        Ok(inspected)
    }

    /// Downloads the newest version of an installed plugin's repository and checks it as an
    /// install does, and also that it is a higher version of the same plugin by the same
    /// publisher, or by the one with the fingerprint `publisher` (IOF-305). It changes
    /// nothing: [`update`] does.
    pub async fn fetch_update(&self, name: &str, publisher: Option<&str>) -> Result<Update, Error> {
        let (before, component, trusted) = {
            let mut connection = self.pool().acquire().await.map_err(database)?;
            let before = row(&mut connection, name).await?;
            let component: Vec<u8> =
                sqlx::query_scalar("SELECT component FROM plugins WHERE id = $1")
                    .bind(before.id)
                    .fetch_one(&mut *connection)
                    .await
                    .map_err(database)?;
            let trusted = publishers::list(&mut connection, self.sources()).await?;
            (before, component, trusted)
        };
        let refused = |why: String| Error::Refused(format!("the plugin \"{name}\": {why}"));
        let publisher = publisher.map(str::to_ascii_lowercase);
        if let Some(wanted) = &publisher
            && !trusted.iter().any(|has| &has.fingerprint == wanted)
        {
            return Err(refused(format!(
                "untrusted key: no trusted publisher has the fingerprint {}",
                shown(wanted, 100)
            )));
        }
        let declared = needs::declared(&component)
            .map_err(Error::Component)?
            .ok_or_else(|| Error::Component("it declares no name".to_owned()))?
            .name;
        let (source, downloaded) = source::newest(
            self.sources(),
            before.source.as_deref().unwrap_or_default(),
            &declared,
            before.version.as_deref().unwrap_or_default(),
        )
        .await
        .map_err(refused)?;
        let inspected = self
            .checked(
                Some(source),
                downloaded.component,
                Some(downloaded.signature),
                downloaded.version.as_deref(),
                before.given(),
            )
            .await?;
        if inspected.declared_name != declared {
            return Err(refused(format!(
                "the newer component declares the name \"{}\", and the installed one \
                 \"{declared}\"",
                inspected.declared_name
            )));
        }
        let wanted = publisher.or_else(|| {
            before
                .publisher_key
                .as_deref()
                .and_then(source::fingerprint)
        });
        let signer = inspected
            .signed
            .as_ref()
            .and_then(|signed| source::fingerprint(&signed.key));
        if signer != wanted {
            return Err(refused(format!(
                "the newer version is signed by another publisher, with the fingerprint {}. To \
                 accept it, name that trusted publisher: --publisher <fingerprint> for iof, or \
                 the publisher field",
                signer.unwrap_or_default()
            )));
        }
        Ok(Update {
            id: before.id,
            sha256: before.sha256,
            source: before.source,
            inspected,
        })
    }

    /// Reads what a component declares it needs, compiles it and asks it what it is, with
    /// nothing granted and under its needs or `overrides`, which may not pass the install's
    /// maximum. It changes nothing.
    pub async fn inspect(
        &self,
        component: Vec<u8>,
        overrides: Overrides,
    ) -> Result<Inspected, Error> {
        let needs::Declaration {
            name: declared_name,
            needs,
        } = needs::declared(&component)
            .map_err(Error::Component)?
            .ok_or_else(|| {
                Error::Component(format!(
                    "it declares no name and no needs. {}",
                    needs::HOW_TO
                ))
            })?;
        if !valid_name(&declared_name) {
            return Err(Error::Component(format!(
                "it declares the name {:?}, which cannot name a plugin: {NAMES}",
                shown(&declared_name, 100)
            )));
        }
        let limits = overrides.over(needs);
        checked_limits(limits)?;
        let most = {
            let mut connection = self.pool().acquire().await.map_err(database)?;
            maximum(&mut connection).await?
        };
        under(most, limits, needs)?;
        let (compiled, component) = compile(component).await.map_err(Error::Component)?;
        let (described, _) = sandbox::call(
            compiled.clone(),
            sandbox_limits(limits),
            host::Context::describing(),
            sandbox::Export::Describe,
        )
        .await;
        let described = described.map_err(Error::Component)?;
        let sandbox::Output::Description(described) = described else {
            return Err(Error::Component("it did not describe itself".to_owned()));
        };
        let mut names = HashSet::new();
        let settings = described
            .settings
            .into_iter()
            .map(|setting| {
                if !projects::valid_name(&setting.name) || !names.insert(setting.name.clone()) {
                    return Err(Error::Component(format!(
                        "it describes the setting {:?}, which is not a name of its own",
                        shown(&setting.name, 100)
                    )));
                }
                Ok(SettingField {
                    name: setting.name,
                    description: shown(&setting.description, LONGEST),
                    kind: match setting.kind {
                        sandbox::SettingKind::Text => SettingKind::Text,
                        sandbox::SettingKind::Number => SettingKind::Number,
                        sandbox::SettingKind::Boolean => SettingKind::Boolean,
                    },
                })
            })
            .collect::<Result<_, _>>()?;
        let mut named = HashSet::new();
        let actions = described
            .actions
            .into_iter()
            .map(|action| {
                if !valid_name(&action.name) {
                    return Err(Error::Component(format!(
                        "it describes the action {:?}, which cannot name an action: {NAMES}",
                        shown(&action.name, 100)
                    )));
                }
                if !named.insert(action.name.clone()) {
                    return Err(Error::Component(format!(
                        "it describes the action {:?}, which is not a name of its own",
                        shown(&action.name, 100)
                    )));
                }
                described_action(action)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut attached = HashSet::new();
        let attachments = described
            .attachments
            .into_iter()
            .map(|attachment| {
                if !attached.insert(attachment.name.clone()) {
                    return Err(Error::Component(format!(
                        "it describes the attachment {:?}, which is not a name of its own",
                        shown(&attachment.name, 100)
                    )));
                }
                described_attachment(attachment)
            })
            .collect::<Result<Vec<_>, _>>()?;
        choices_named(&actions, &attachments)?;
        let sha256 = fingerprint(&component);
        self.compiled().insert(sha256.clone(), compiled);
        Ok(Inspected {
            component,
            sha256,
            description: Description {
                summary: shown(&described.summary, LONGEST),
                settings,
                actions,
                guide: described
                    .guide
                    .map(|guide| iof_guides::printable(&guide))
                    .filter(|guide| !guide.trim().is_empty()),
                attachments,
            },
            declared_name,
            needs,
            limits,
            given: overrides,
            source: None,
            signed: None,
        })
    }

    /// Installs the plugins the configuration file names, or brings them up to it. A
    /// source is contacted only for an entry that names something not yet applied.
    pub async fn configure(&self, configured: &[Configured]) -> Result<(), String> {
        let mut seen = HashSet::new();
        for entry in configured {
            let of_file = |why: &dyn std::fmt::Display| match &entry.name {
                Some(name) => format!("the plugin \"{name}\": {why}"),
                None => {
                    let named = entry.file.as_ref().map_or_else(
                        || entry.source.clone().unwrap_or_default(),
                        |file| file.display().to_string(),
                    );
                    format!("the plugin in {named}: {why}")
                }
            };
            entry.check().map_err(|why| of_file(&why))?;
            let named = read_entry(entry).map_err(|why| of_file(&why))?;
            let installed = self
                .installed_by(entry, &named)
                .await
                .map_err(|why| of_file(&why))?;
            let overrides = Overrides {
                memory_bytes: entry.memory_bytes,
                call_timeout_ms: entry.call_timeout_ms,
            };
            // Whether the entry's component is to be taken up.
            let changed = match &installed {
                None => true,
                Some((plugin, applied)) => match (applied, &named.file) {
                    (Some(applied), _) if *applied == named.applied => false,
                    // Installed before its entry was recorded, or by another way.
                    (None, Some((component, None))) => plugin.sha256 != fingerprint(component),
                    (_, Some((component, signature))) => {
                        signature.is_some() || plugin.sha256 != fingerprint(component)
                    }
                    (_, None) => {
                        plugin.source != entry.source
                            || entry
                                .sha256
                                .as_ref()
                                .is_some_and(|wanted| !wanted.eq_ignore_ascii_case(&plugin.sha256))
                    }
                },
            };
            let inspected = if changed {
                let offered = match named.file {
                    Some((component, signature)) => Offered::File {
                        component,
                        signature,
                    },
                    None => Offered::Source(entry.source.clone().unwrap_or_default()),
                };
                Some(
                    self.take(offered, entry.sha256.as_deref(), overrides)
                        .await
                        .map_err(|error| of_file(&error))?,
                )
            } else {
                None
            };
            // A component that is taken up brings its own name, so that one of another
            // name never gets the grant of the plugin the entry installed before.
            let name = match (&entry.name, &inspected, &installed) {
                (Some(name), ..) => name.clone(),
                (None, Some(inspected), _) => inspected.declared_name.clone(),
                (None, None, Some((plugin, _))) => plugin.name.clone(),
                // An entry that nothing is installed by is always taken up.
                (None, None, None) => return Err(of_file(&"it names nothing to install")),
            };
            if !seen.insert(name.clone()) {
                return Err(of_file(&format!(
                    "it is installed under \"{name}\", which another [[plugins]] entry has. \
                     Give one a name of its own"
                )));
            }
            let name = &name;
            let of_entry = |why: &dyn std::fmt::Display| format!("the plugin \"{name}\": {why}");
            let now = (self.clock())();
            let timeout = self.options().decision_hooks.request_timeout;
            let applied: Result<(), Error> = async {
                let mut transaction = self.pool().begin().await.map_err(database)?;
                if let Some(inspected) = &inspected {
                    match show(&mut transaction, name).await {
                        Ok(_) => {
                            replace(&mut transaction, CONFIGURATION, name, inspected, now).await?;
                        }
                        Err(Error::NotFound(_)) => {
                            install(&mut transaction, CONFIGURATION, name, inspected, now).await?;
                        }
                        Err(error) => return Err(error),
                    }
                }
                sqlx::query(
                    "INSERT INTO plugin_entries (name, applied) VALUES ($1, $2)
                     ON CONFLICT (name) DO UPDATE SET applied = excluded.applied",
                )
                .bind(name)
                .bind(&named.applied)
                .execute(&mut *transaction)
                .await
                .map_err(database)?;
                let current = show(&mut transaction, name).await?;
                let wanted = overrides.over(current.declared);
                // A limit the entry gives is recorded as given even when it changes
                // nothing, and a new component takes the entry's as the only ones.
                let unrecorded = (overrides.memory_bytes.is_some()
                    && overrides.memory_bytes != current.given.memory_bytes)
                    || (overrides.call_timeout_ms.is_some()
                        && overrides.call_timeout_ms != current.given.call_timeout_ms)
                    || (inspected.is_some() && overrides != current.given);
                if unrecorded
                    || (current.memory_bytes, current.call_timeout_ms)
                        != (wanted.memory_bytes, wanted.call_timeout_ms)
                {
                    set_limits(
                        &mut transaction,
                        CONFIGURATION,
                        name,
                        overrides,
                        timeout,
                        now,
                    )
                    .await?;
                }
                if let Some(enabled) = entry.enabled
                    && enabled != current.enabled
                {
                    set_enabled(&mut transaction, CONFIGURATION, name, enabled, timeout, now)
                        .await?;
                }
                transaction.commit().await.map_err(database)
            }
            .await;
            applied.map_err(|error| of_entry(&error))?;
        }
        Ok(())
    }

    /// The plugin an entry is about, if one is installed, with what the entry last applied
    /// to it.
    async fn installed_by(
        &self,
        entry: &Configured,
        named: &Named,
    ) -> Result<Option<(Installed, Option<String>)>, String> {
        let mut connection = self.pool().acquire().await.map_err(|e| e.to_string())?;
        let name = match (&entry.name, &named.file) {
            (Some(name), _) => Some(name.clone()),
            (None, Some((component, _))) => Some(
                needs::declared(component)?
                    .ok_or_else(|| format!("it declares no name and no needs. {}", needs::HOW_TO))?
                    .name,
            ),
            // The name is inside a component that is not to be downloaded again, so the
            // plugin is found by what the entry applied, or by where it came from.
            // An entry that has changed, such as one that now pins the checksum it holds,
            // is still about what came from its source, unless an entry with a name has it.
            // The newest such plugin is the one it installed last.
            (None, None) => sqlx::query_scalar(
                "SELECT plugins.name FROM plugins LEFT JOIN plugin_entries USING (name)
                 WHERE applied = $1 OR (source = $2 AND json_extract(applied, '$.name') IS NULL)
                 ORDER BY applied IS NOT DISTINCT FROM $1 DESC, id DESC LIMIT 1",
            )
            .bind(&named.applied)
            .bind(&entry.source)
            .fetch_optional(&mut *connection)
            .await
            .map_err(|e| e.to_string())?,
        };
        let Some(name) = name else { return Ok(None) };
        let plugin = match show(&mut connection, &name).await {
            Ok(plugin) => plugin,
            Err(Error::NotFound(_)) => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        let applied: Option<String> =
            sqlx::query_scalar("SELECT applied FROM plugin_entries WHERE name = $1")
                .bind(&name)
                .fetch_optional(&mut *connection)
                .await
                .map_err(|e| e.to_string())?;
        Ok(Some((plugin, applied)))
    }

    /// Applies the `[[publishers]]` entries. A key an install admin removed stays removed.
    pub async fn trust(&self, entries: &[publishers::Entry]) -> Result<(), String> {
        for entry in entries {
            let of_entry =
                |why: &dyn std::fmt::Display| format!("the publisher \"{}\": {why}", entry.name);
            let mut transaction = self.pool().begin().await.map_err(|e| of_entry(&e))?;
            let said = entry.fingerprint.to_ascii_lowercase();
            if source::fingerprint(&entry.key) == Some(said.clone()) {
                if publishers::removed(&mut transaction, &said)
                    .await
                    .map_err(|e| of_entry(&e))?
                {
                    eprintln!(
                        "iof-server: the [[publishers]] entry \"{}\" is skipped: an install \
                         admin removed its key",
                        entry.name
                    );
                    continue;
                }
                let trusted = publishers::list(&mut transaction, self.sources())
                    .await
                    .map_err(|e| of_entry(&e))?;
                if trusted.iter().any(|has| has.fingerprint == said) {
                    continue;
                }
            }
            publishers::add(
                &mut transaction,
                self.sources(),
                CONFIGURATION,
                entry,
                (self.clock())(),
            )
            .await
            .map_err(|e| of_entry(&e))?;
            transaction.commit().await.map_err(|e| of_entry(&e))?;
        }
        Ok(())
    }

    /// Sets whether a file install needs a signature, as the configuration file says. What
    /// is installed stays.
    pub async fn require_signatures(&self, wanted: bool) -> Result<(), String> {
        let applied: Result<(), Error> = async {
            let mut transaction = self.pool().begin().await.map_err(database)?;
            if requires_signatures(&mut transaction).await? == wanted {
                return Ok(());
            }
            sqlx::query("UPDATE plugin_maximum SET require_signatures = $1 WHERE id = 1")
                .bind(i64::from(wanted))
                .execute(&mut *transaction)
                .await
                .map_err(database)?;
            log_install(
                &mut transaction,
                CONFIGURATION,
                "set_require_plugin_signatures",
                json!({"require_plugin_signatures": wanted}),
                (self.clock())(),
            )
            .await?;
            transaction.commit().await.map_err(database)
        }
        .await;
        applied.map_err(|error| error.to_string())
    }

    /// Holds a copy joining a PostgreSQL install to the plugin settings the install has:
    /// the first copy to join sets them, and one with another value is refused, with
    /// nothing changed.
    pub(crate) async fn join_settings(
        &self,
        require_signatures: bool,
        maximum: Maximum,
    ) -> Result<(), String> {
        let held: i64 = sqlx::query_scalar("SELECT count(*) FROM plugin_settings_held")
            .fetch_one(self.pool())
            .await
            .map_err(|error| format!("cannot read the plugin settings: {error}"))?;
        if held == 0 {
            self.require_signatures(require_signatures).await?;
            self.set_maximum(maximum).await?;
            return self.hold_settings().await;
        }
        let differences = self
            .settings_differences(require_signatures, maximum)
            .await?;
        if differences.is_empty() {
            return Ok(());
        }
        let said: Vec<String> = differences
            .iter()
            .map(|d| {
                format!(
                    "{} is {} here and {} for the install",
                    d.setting, d.here, d.install
                )
            })
            .collect();
        Err(format!(
            "{}: give every copy the install's value, or change it for the whole install with \
             iof-server apply-plugin-settings",
            said.join(", and ")
        ))
    }

    /// Makes the plugin settings of a PostgreSQL install the ones its copies must share.
    pub(crate) async fn hold_settings(&self) -> Result<(), String> {
        sqlx::query(HOLD_SETTINGS)
            .execute(self.pool())
            .await
            .map(drop)
            .map_err(|error| format!("cannot keep the plugin settings: {error}"))
    }

    /// The plugin settings of which the install has another value than these.
    pub(crate) async fn settings_differences(
        &self,
        require_signatures: bool,
        wanted: Maximum,
    ) -> Result<Vec<Difference>, String> {
        let failed = |error: Error| format!("cannot read the plugin settings: {error}");
        let mut connection = self
            .pool()
            .acquire()
            .await
            .map_err(|error| failed(database(error)))?;
        let required = requires_signatures(&mut connection).await.map_err(failed)?;
        let held = maximum(&mut connection).await.map_err(failed)?;
        let shown = |value: Option<u64>| value.map_or("none".to_owned(), |v| v.to_string());
        let settings = [
            (
                "require_plugin_signatures",
                require_signatures.to_string(),
                required.to_string(),
            ),
            (
                "[plugin_maximum] memory_bytes",
                shown(wanted.memory_bytes),
                shown(held.memory_bytes),
            ),
            (
                "[plugin_maximum] call_timeout_ms",
                shown(wanted.call_timeout_ms),
                shown(held.call_timeout_ms),
            ),
        ];
        Ok(settings
            .into_iter()
            .filter(|(_, here, install)| here != install)
            .map(|(setting, here, install)| Difference {
                setting,
                here,
                install,
            })
            .collect())
    }

    /// The plugin's compiled component, compiling it the first time.
    async fn ready(&self, row: &Row) -> Result<sandbox::Compiled, NotReady> {
        if let Some(compiled) = self.compiled().get(&row.sha256) {
            return Ok(compiled.clone());
        }
        let component: Vec<u8> = sqlx::query_scalar("SELECT component FROM plugins WHERE id = $1")
            .bind(row.id)
            .fetch_one(self.pool())
            .await
            .map_err(|error| NotReady::Unread(format!("cannot read it: {error}")))?;
        let (compiled, _) = compile(component).await.map_err(NotReady::Broken)?;
        self.compiled().insert(row.sha256.clone(), compiled.clone());
        Ok(compiled)
    }

    /// Calls one export of the plugin of `row`. A decision may only read.
    async fn call(&self, row: &Row, export: sandbox::Export) -> Result<sandbox::Output, String> {
        let reading_only =
            matches!(export, sandbox::Export::Decide(_)).then_some(host::OnlyReads::Decision);
        self.call_as(row, export, reading_only, Arc::default())
            .await
    }

    /// Calls one export of the plugin of `row`, which may only read when `reading_only`
    /// says why, and then sets `tried_to_change` if it tried.
    async fn call_as(
        &self,
        row: &Row,
        export: sandbox::Export,
        reading_only: Option<host::OnlyReads>,
        tried_to_change: Arc<AtomicBool>,
    ) -> Result<sandbox::Output, String> {
        let supplying = matches!(export, sandbox::Export::Supply(_));
        let limits = row.limits();
        let context = host::Context::running(host::Running {
            plugins: self.clone(),
            id: row.id,
            generation: row.generation,
            name: row.name.clone(),
            grant: row.grant(),
            settings: row.settings().into_iter().collect(),
            reading_only,
            tried_to_change,
            supplying,
            memory_bytes: limits.memory_bytes,
        });
        let compiled = self.ready(row).await.map_err(|error| match error {
            NotReady::Unread(why) | NotReady::Broken(why) => why,
        })?;
        let (result, used) = sandbox::call(compiled, sandbox_limits(limits), context, export).await;
        self.keep_usage(row, used).await;
        result
    }

    /// Keeps the most memory and the longest time a plugin's calls have used, unless an
    /// install admin changed it since the call began.
    async fn keep_usage(&self, row: &Row, used: sandbox::Usage) {
        let stored = |value: u64| i64::try_from(value).unwrap_or(i64::MAX);
        let kept = sqlx::query(
            "UPDATE plugins SET peak_memory_bytes = CASE WHEN peak_memory_bytes < $1 THEN $1 ELSE peak_memory_bytes END,
                 slowest_call_ms = CASE WHEN slowest_call_ms < $2 THEN $2 ELSE slowest_call_ms END
             WHERE id = $3 AND generation = $4",
        )
        .bind(stored(used.peak_memory_bytes))
        .bind(stored(used.call_ms))
        .bind(row.id)
        .bind(row.generation)
        .execute(self.pool())
        .await;
        if let Err(error) = kept {
            eprintln!(
                "iof-server: plugin {}: cannot keep what its call used: {error}",
                row.name
            );
        }
    }

    /// Sets the install's maximum from the configuration file, and records a change to it
    /// in the install's change log (IOF-241).
    pub async fn set_maximum(&self, wanted: Maximum) -> Result<(), String> {
        let failed =
            |error: &dyn std::fmt::Display| format!("cannot set the plugin maximum: {error}");
        let mut transaction = self.pool().begin().await.map_err(|e| failed(&e))?;
        let before = maximum(&mut transaction).await.map_err(|e| failed(&e))?;
        if before != wanted {
            let stored = |value: Option<u64>| value.map(|v| i64::try_from(v).unwrap_or(i64::MAX));
            sqlx::query(
                "UPDATE plugin_maximum SET memory_bytes = $1, call_timeout_ms = $2 WHERE id = 1",
            )
            .bind(stored(wanted.memory_bytes))
            .bind(stored(wanted.call_timeout_ms))
            .execute(&mut *transaction)
            .await
            .map_err(|e| failed(&e))?;
            let detail = json!({"before": before, "after": wanted});
            log_install(
                &mut transaction,
                CONFIGURATION,
                "set_plugin_maximum",
                detail,
                (self.clock())(),
            )
            .await
            .map_err(|e| failed(&e))?;
        }
        transaction.commit().await.map_err(|e| failed(&e))
    }

    /// Stops a plugin that failed, unless an install admin changed it since the call began.
    async fn fail(&self, row: &Row, why: &str) {
        let why = shown(why, LONGEST);
        eprintln!("iof-server: plugin {}: stopped: {why}", row.name);
        let stopped: Result<(), sqlx::Error> = async {
            let mut transaction = self.pool().begin().await?;
            let stopped = sqlx::query(
                "UPDATE plugins SET failure = $1, failed_at = $2, status = '[]'
                 WHERE id = $3 AND generation = $4 AND enabled = 1 AND failure IS NULL",
            )
            .bind(&why)
            .bind((self.clock())())
            .bind(row.id)
            .bind(row.generation)
            .execute(&mut *transaction)
            .await?;
            if stopped.rows_affected() > 0 {
                forget_work(&mut transaction, row.id).await?;
            }
            transaction.commit().await
        }
        .await;
        if let Err(error) = stopped {
            eprintln!(
                "iof-server: plugin {}: cannot record that it failed: {error}",
                row.name
            );
        }
    }

    /// Keeps what a plugin says of itself after a call. Returns whether it was kept.
    async fn keep_status(&self, row: &Row, status: Vec<sandbox::StatusLine>) -> bool {
        let status: Vec<StatusLine> = status
            .into_iter()
            .take(MOST_STATUS_LINES)
            .map(|line| StatusLine {
                label: shown(&line.label, 100),
                value: shown(&line.value, LONGEST),
            })
            .collect();
        let kept = sqlx::query(
            "UPDATE plugins SET status = $1, started = 1 WHERE id = $2 AND generation = $3",
        )
        .bind(json!(status).to_string())
        .bind(row.id)
        .bind(row.generation)
        .execute(self.pool())
        .await;
        if let Err(error) = &kept {
            eprintln!(
                "iof-server: plugin {}: cannot keep its status: {error}",
                row.name
            );
        }
        kept.is_ok()
    }

    /// Runs an action of the plugin `id` for an operator, whose access the caller has
    /// checked. `Ok` is the plugin's answer or its refusal; `Err` says the plugin could not
    /// answer, which includes a plugin that has failed and one that this call has stopped.
    /// An action that says it does not `change` anything is refused what would, and is
    /// refused itself when it tries.
    pub(crate) async fn act(
        &self,
        id: i64,
        request: String,
        changes: bool,
    ) -> Result<Result<Value, String>, String> {
        let _turn = self.turn(id).await?;
        let row = match self.pool().acquire().await {
            Ok(mut connection) => by_id(&mut connection, id).await,
            Err(error) => Err(error),
        };
        let row = match row {
            Ok(Some(row)) if row.enabled && row.failure.is_none() => row,
            Ok(Some(row)) if row.enabled => {
                return Err(format!(
                    "the plugin has failed: {}",
                    row.failure.unwrap_or_default()
                ));
            }
            Ok(_) => return Err("the plugin is off".to_owned()),
            Err(error) => return Err(format!("cannot read the plugin: {error}")),
        };
        let reading_only = (!changes).then_some(host::OnlyReads::Action);
        let tried = Arc::new(AtomicBool::new(false));
        let called = self
            .call_as(
                &row,
                sandbox::Export::Act(request),
                reading_only,
                tried.clone(),
            )
            .await;
        match called {
            Ok(sandbox::Output::Acted(answer, status)) => {
                // An action that says it changes nothing does not change what the plugin
                // says of itself either.
                if changes {
                    self.keep_status(&row, status).await;
                }
                if tried.load(Ordering::Relaxed) {
                    return Ok(Err(
                        "the action says it changes nothing, and it tried to change something, \
                         which was refused"
                            .to_owned(),
                    ));
                }
                match answer {
                    Ok(answer) => match serde_json::from_str(&answer) {
                        Ok(answer) => Ok(Ok(answer)),
                        Err(error) => {
                            let why = format!("its answer is not JSON: {error}");
                            self.fail(&row, &why).await;
                            Err(format!("the plugin has failed: {why}"))
                        }
                    },
                    Err(refusal) => Ok(Err(shown(&refusal, LONGEST))),
                }
            }
            Ok(_) => Err("it gave no answer".to_owned()),
            Err(why) => {
                self.fail(&row, &why).await;
                Err(format!("the plugin has failed: {why}"))
            }
        }
    }

    /// Asks the plugin `id` whether it takes a value of one of its attachments, as the JSON
    /// `request` gives it (IOF-403). `Ok(None)` is a plugin that is off or has failed, which
    /// is not asked; `Ok(Some(Err))` is its refusal; `Err` says the call failed, which stops
    /// the plugin. The check may only read.
    pub(crate) async fn check_attachment(
        &self,
        id: i64,
        request: String,
    ) -> Result<Option<Result<(), String>>, String> {
        let _turn = self.turn(id).await?;
        let row = match self.pool().acquire().await {
            Ok(mut connection) => by_id(&mut connection, id).await,
            Err(error) => Err(error),
        };
        let row = match row {
            Ok(Some(row)) if row.enabled && row.failure.is_none() => row,
            Ok(_) => return Ok(None),
            Err(error) => return Err(format!("cannot read the plugin: {error}")),
        };
        let tried = Arc::new(AtomicBool::new(false));
        let called = self
            .call_as(
                &row,
                sandbox::Export::CheckAttachment(request),
                Some(host::OnlyReads::Check),
                tried.clone(),
            )
            .await;
        match called {
            Ok(sandbox::Output::Checked(_)) if tried.load(Ordering::Relaxed) => Ok(Some(Err(
                "the plugin's check tried to change something, which a check may not".to_owned(),
            ))),
            Ok(sandbox::Output::Checked(checked)) => {
                Ok(Some(checked.map_err(|refusal| shown(&refusal, LONGEST))))
            }
            Ok(_) => Err("it gave no answer".to_owned()),
            Err(why) => {
                self.fail(&row, &why).await;
                Err(format!("the plugin has failed: {why}"))
            }
        }
    }

    /// Runs `start`, `on-event` or `on-timer` of the plugin, if it is on and has not
    /// failed, and keeps what it then says of itself. Returns whether it ran well.
    async fn step(&self, id: i64, export: sandbox::Export) -> bool {
        self.step_with(id, export, None).await
    }

    /// As `step`, for the queued event of the row `event`, whose body names its project by
    /// the name it has now: read with the grant, so the two agree (IOF-386).
    async fn step_with(&self, id: i64, mut export: sandbox::Export, event: Option<i64>) -> bool {
        let row = async {
            let mut transaction = self.pool().begin().await?;
            let row = by_id(&mut transaction, id).await?;
            if let (Some(event), sandbox::Export::Event(body)) = (event, &mut export) {
                let project: Option<Option<String>> =
                    sqlx::query_scalar("SELECT project FROM plugin_events WHERE id = $1")
                        .bind(event)
                        .fetch_optional(&mut *transaction)
                        .await?;
                if let Some(Some(project)) = project {
                    *body = naming(std::mem::take(body), &project);
                }
            }
            transaction.commit().await?;
            Ok::<_, sqlx::Error>(row)
        }
        .await;
        let row = match row {
            Ok(Some(row)) if row.enabled && row.failure.is_none() => row,
            Ok(_) => return false,
            Err(error) => {
                eprintln!("iof-server: cannot read a plugin: {error}");
                return false;
            }
        };
        match self.call(&row, export).await {
            Ok(sandbox::Output::Ran(status)) => self.keep_status(&row, status).await,
            Ok(_) => false,
            Err(why) => {
                self.fail(&row, &why).await;
                false
            }
        }
    }

    /// The plugins with something to do now.
    async fn due(&self) -> Vec<i64> {
        let found = sqlx::query_scalar(
            "SELECT id FROM plugins p WHERE enabled = 1 AND failure IS NULL AND (started = 0
                 OR EXISTS (SELECT 1 FROM plugin_events e WHERE e.plugin = p.id)
                 OR EXISTS (SELECT 1 FROM plugin_timers t WHERE t.plugin = p.id AND t.due_at <= $1))
             ORDER BY id",
        )
        .bind((self.clock())())
        .fetch_all(self.pool())
        .await;
        found.unwrap_or_else(|error| {
            eprintln!("iof-server: cannot read the plugins' work: {error}");
            Vec::new()
        })
    }

    /// Does what one plugin has to do now, one call at a time: `start`, then each queued
    /// event in order, then each due timer. What a call queues waits for the next time.
    async fn work(&self, id: i64) {
        let _turn = match self.turn(id).await {
            Ok(turn) => turn,
            Err(error) => {
                eprintln!("iof-server: cannot take a plugin's turn: {error}");
                return;
            }
        };
        let queued: Result<Queued, sqlx::Error> = async {
            let mut connection = self.pool().acquire().await?;
            let started: Bit = sqlx::query_scalar("SELECT started FROM plugins WHERE id = $1")
                .bind(id)
                .fetch_one(&mut *connection)
                .await?;
            let events =
                sqlx::query_as("SELECT id, body FROM plugin_events WHERE plugin = $1 ORDER BY id")
                    .bind(id)
                    .fetch_all(&mut *connection)
                    .await?;
            let timers = sqlx::query_as(
                "SELECT id, name FROM plugin_timers WHERE plugin = $1 AND due_at <= $2
                 ORDER BY due_at, id",
            )
            .bind(id)
            .bind((self.clock())())
            .fetch_all(&mut *connection)
            .await?;
            Ok((started, events, timers))
        }
        .await;
        let (started, events, timers) = match queued {
            Ok(queued) => queued,
            Err(error) => {
                eprintln!("iof-server: cannot read a plugin's work: {error}");
                return;
            }
        };
        if !started.0 && !self.step(id, sandbox::Export::Start).await {
            return;
        }
        // Each is removed once it has run, so a server that stops meanwhile runs it again.
        let work = events
            .into_iter()
            .map(|(row, body)| {
                let done = "DELETE FROM plugin_events WHERE id = $1";
                (done, row, sandbox::Export::Event(body))
            })
            .chain(timers.into_iter().map(|(row, name)| {
                let done = "DELETE FROM plugin_timers WHERE id = $1";
                (done, row, sandbox::Export::Timer(name))
            }));
        for (done, row, export) in work {
            let event = matches!(export, sandbox::Export::Event(_)).then_some(row);
            if !self.step_with(id, export, event).await {
                return;
            }
            if let Err(error) = sqlx::query(done).bind(row).execute(self.pool()).await {
                eprintln!("iof-server: cannot record a plugin's work: {error}");
                return;
            }
        }
    }

    /// Does what every plugin has to do now, and returns when it is done.
    pub async fn run_due(&self) {
        let mut working = JoinSet::new();
        for id in self.due().await {
            let plugins = self.clone();
            working.spawn(async move { plugins.work(id).await });
        }
        working.join_all().await;
    }

    /// Does the plugins' work until the task is dropped. No plugin waits for another.
    pub async fn run(self) {
        let mut working = JoinSet::new();
        let mut busy = HashMap::new();
        loop {
            for id in self.due().await {
                if !busy.values().any(|under_way| *under_way == id) {
                    let plugins = self.clone();
                    let task = working.spawn(async move { plugins.work(id).await });
                    busy.insert(task.id(), id);
                }
            }
            tokio::select! {
                Some(done) = working.join_next_with_id() => {
                    let task = match done {
                        Ok((task, ())) => task,
                        Err(error) => {
                            eprintln!("iof-server: a plugin's work stopped: {error}");
                            error.id()
                        }
                    };
                    busy.remove(&task);
                }
                () = tokio::time::sleep(TICK) => {}
            }
        }
    }

    /// The permits for the calls the field source `id` may have under way at once, as many
    /// as `most`: made again when the grant gives another number.
    fn supplies(&self, id: i64, most: u64) -> Arc<tokio::sync::Semaphore> {
        // Each use is one call on the map, so a panic leaves it whole.
        let mut supplies = self
            .0
            .supplies
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let permits = usize::try_from(most)
            .unwrap_or(usize::MAX)
            .min(tokio::sync::Semaphore::MAX_PERMITS);
        let entry = supplies
            .entry(id)
            .or_insert_with(|| (most, Arc::new(tokio::sync::Semaphore::new(permits))));
        if entry.0 != most {
            *entry = (most, Arc::new(tokio::sync::Semaphore::new(permits)));
        }
        entry.1.clone()
    }

    /// What the field source `id` answers `question` (IOF-339), waiting at most the grant's
    /// `timeout_ms`, the wait for one of its `max_concurrent` turns included (IOF-341). A call
    /// still running then goes on without the check-in, and does not stop the plugin, which
    /// still fails if the call traps, errs or passes its own limits (IOF-342). Calls for
    /// different devices run side by side, each in an instance of its own, and beside the
    /// plugin's other work.
    pub(crate) async fn supply(
        &self,
        source: FieldSource,
        project: String,
        question: String,
    ) -> Supply {
        let FieldSource { id, grant, .. } = source;
        let permits = self.supplies(id, grant.max_concurrent);
        let plugins = self.clone();
        let asked = async move {
            let permit = permits.acquire_owned().await.ok()?;
            let call = tokio::spawn(async move {
                let answer = plugins.supplied(source, &project, question).await;
                drop(permit);
                answer
            });
            call.await.ok()
        };
        let wait = Duration::from_millis(grant.timeout_ms);
        match tokio::time::timeout(wait, asked).await {
            Ok(Some(supply)) => supply,
            Ok(None) => Supply::NoAnswer,
            Err(_) => {
                eprintln!(
                    "iof-server: plugin {id}: the field source gave no answer within {} ms",
                    grant.timeout_ms
                );
                Supply::NoAnswer
            }
        }
    }

    /// Calls `supply` of the field source, if it is on, has not failed and is still the
    /// field source of `project` under the same grant, and stops it if the call fails.
    async fn supplied(&self, source: FieldSource, project: &str, question: String) -> Supply {
        let row = match self.pool().acquire().await {
            Ok(mut connection) => by_id(&mut connection, source.id).await,
            Err(error) => Err(error),
        };
        let row = match row {
            Ok(Some(row))
                if row.enabled
                    && row.failure.is_none()
                    && row.generation == source.generation
                    && row.grant().field_source.is_some()
                    && row
                        .grant()
                        .projects
                        .iter()
                        .any(|granted| granted == project) =>
            {
                row
            }
            Ok(_) => return Supply::NoAnswer,
            Err(error) => {
                eprintln!("iof-server: cannot read a field source: {error}");
                return Supply::NoAnswer;
            }
        };
        match self.call(&row, sandbox::Export::Supply(question)).await {
            Ok(sandbox::Output::Supplied(sandbox::Supplied::Values(values))) => {
                Supply::Values(values)
            }
            Ok(sandbox::Output::Supplied(sandbox::Supplied::Unchanged)) => Supply::Unchanged,
            Ok(_) => Supply::NoAnswer,
            Err(why) => {
                self.fail(&row, &why).await;
                Supply::NoAnswer
            }
        }
    }

    /// What the plugin of `hook` says of the change `question` describes. A plugin that has
    /// failed, or fails now, gives no answer, so its rule applies (IOF-206). One the
    /// database does not give was never asked.
    pub(crate) async fn decide(&self, hook: Hook, question: String) -> Verdict {
        // It is never closed.
        let _turn = self.questions().acquire_owned().await;
        let unanswered = |why: String| Verdict::Unanswered(why, hook.on_no_answer);
        let row = match self.pool().acquire().await {
            Ok(mut connection) => by_id(&mut connection, hook.id).await,
            Err(error) => Err(error),
        };
        let row = match row {
            Ok(Some(row)) if row.enabled => row,
            // Turned off or removed since the hooks were listed, so it is a hook no more.
            Ok(_) => return Verdict::Allowed,
            Err(error) => return Verdict::Unasked(format!("cannot read the plugin: {error}")),
        };
        if let Some(why) = &row.failure {
            return unanswered(format!("the plugin has failed: {why}"));
        }
        if let Err(NotReady::Unread(why)) = self.ready(&row).await {
            return Verdict::Unasked(why);
        }
        match self.call(&row, sandbox::Export::Decide(question)).await {
            Ok(sandbox::Output::Decided(sandbox::Decision::Allow)) => Verdict::Allowed,
            Ok(sandbox::Output::Decided(sandbox::Decision::Deny(reason))) => {
                Verdict::Denied(decision_hooks::reason(&reason))
            }
            Ok(_) => unanswered("it gave no decision".to_owned()),
            Err(why) => {
                self.fail(&row, &why).await;
                unanswered(format!("the plugin has failed: {why}"))
            }
        }
    }
}

fn sandbox_limits(limits: Limits) -> sandbox::Limits {
    sandbox::Limits {
        memory_bytes: limits.memory_bytes,
        call_timeout: Duration::from_millis(limits.call_timeout_ms),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn described(applies_to: sandbox::Placement, input: Value, result: &str) -> sandbox::Action {
        sandbox::Action {
            name: "tune".to_owned(),
            description: "Tunes".to_owned(),
            needs: sandbox::Access::SettingAFlag,
            applies_to,
            input: input.to_string(),
            result: result.to_owned(),
            changes: false,
        }
    }

    /// An action is installed only with an input and a result IoF reads, and one for a flag
    /// only when it takes that flag (IOF-393).
    #[test]
    fn an_action_is_described_in_the_subset_and_one_for_a_flag_takes_it() {
        let flag = json!({"type": "object", "required": ["flag"],
                          "properties": {"flag": {"type": "string", "format": "iof-flag"}}});
        let kept =
            described_action(described(sandbox::Placement::Flag, flag.clone(), "{}")).unwrap();
        assert_eq!(kept.applies_to, Placement::Flag);
        assert_eq!(kept.input, flag);
        assert!(!kept.changes);
        for (applies_to, input, result, said) in [
            (
                sandbox::Placement::Project,
                json!({"type": "string"}),
                "{}",
                "an input",
            ),
            (
                sandbox::Placement::Project,
                json!({"type": "object"}),
                "{\"$ref\":\"x\"}",
                "a result",
            ),
            (
                sandbox::Placement::Flag,
                json!({"type": "object"}),
                "{}",
                "a flag's page",
            ),
            (
                sandbox::Placement::Flag,
                json!({"type": "object", "properties": {"flag": {"type": "string",
                       "format": "iof-flag"}}}),
                "{}",
                "a flag's page",
            ),
        ] {
            let refused = described_action(described(applies_to, input, result)).unwrap_err();
            assert!(refused.to_string().contains(said), "{refused}");
        }
    }

    /// A string's choices come from a reading action of the same plugin that changes
    /// nothing and needs no input property (IOF-393).
    #[test]
    fn a_strings_choices_come_from_a_reading_action_that_needs_no_input() {
        let lister = |needs, changes, input: Value| ActionField {
            name: "kinds".to_owned(),
            description: String::new(),
            needs,
            applies_to: Placement::Project,
            input,
            result: json!({}),
            changes,
        };
        let naming = |name: &str| ActionField {
            name: "pick".to_owned(),
            description: String::new(),
            needs: Access::SettingAFlag,
            applies_to: Placement::Project,
            input: json!({"type": "object", "properties": {"kind": {"type": "string",
                "iof-choices": {"action": name, "list": "kinds", "value": "id",
                                "label": "name"}}}}),
            result: json!({}),
            changes: true,
        };
        let any = json!({"type": "object"});
        let reads = lister(Access::Reading, false, any.clone());
        assert!(choices_named(&[naming("kinds"), reads.clone()], &[]).is_ok());
        let optional = json!({"type": "object", "properties": {"n": {"type": "integer"}}});
        assert!(
            choices_named(
                &[naming("kinds"), lister(Access::Reading, false, optional)],
                &[]
            )
            .is_ok()
        );
        let flag = json!({"type": "object", "required": ["flag"],
                          "properties": {"flag": {"type": "string", "format": "iof-flag"}}});
        for (actions, said) in [
            (
                vec![naming("other"), reads.clone()],
                "which it does not describe",
            ),
            (
                vec![
                    naming("kinds"),
                    lister(Access::SettingAFlag, false, any.clone()),
                ],
                "which needs more than reading",
            ),
            (
                vec![naming("kinds"), lister(Access::Reading, true, any.clone())],
                "which says it changes something",
            ),
            (
                vec![naming("kinds"), lister(Access::Reading, false, flag)],
                "which needs an input property",
            ),
            (vec![naming("pick")], "which needs more than reading"),
        ] {
            let refused = choices_named(&actions, &[]).unwrap_err().to_string();
            assert!(refused.contains(said), "{refused}");
            assert!(refused.contains("\"kind\""), "{refused}");
        }
    }

    /// A plugin's and an action's names have no `_` at an end and no `__`, so that
    /// `<plugin>__<action>` names one action of one plugin (IOF-393).
    #[test]
    fn a_name_joined_to_another_by_two_underscores_names_one_pair() {
        for name in ["watch", "rollout-schedules", "a_b", "a-", "-a", "A1"] {
            assert!(valid_name(name), "{name}");
        }
        for name in ["", "a_", "_a", "a__b", "_", "a b", "a.b"] {
            assert!(!valid_name(name), "{name}");
        }
    }

    /// An input's properties are each an option of `iof plugin act`: a name, not `help`,
    /// `project` or `server`, and
    /// no two the same once `_` is `-` (IOF-393).
    #[test]
    fn an_input_whose_properties_iof_cannot_take_as_options_is_refused() {
        let input = |properties: Value| json!({"type": "object", "properties": properties});
        let kept = described_action(described(
            sandbox::Placement::Project,
            input(json!({"note": {"type": "string"}, "wait_seconds": {"type": "integer"}})),
            "{}",
        ));
        assert!(kept.is_ok());
        for (properties, said) in [
            (json!({"help": {"type": "string"}}), "\"help\""),
            (json!({"project": {"type": "string"}}), "--project"),
            (json!({"server": {"type": "string"}}), "--server"),
            (
                json!({"a_b": {"type": "string"}, "a-b": {"type": "string"}}),
                "once \"_\" is \"-\"",
            ),
            (json!({"a b": {"type": "string"}}), "not a name"),
            (json!({"": {"type": "string"}}), "not a name"),
            (json!({"_x": {"type": "string"}}), "starts with \"-\""),
            (json!({"-x": {"type": "string"}}), "starts with \"-\""),
        ] {
            let refused = described_action(described(
                sandbox::Placement::Project,
                input(properties),
                "{}",
            ))
            .unwrap_err();
            assert!(refused.to_string().contains(said), "{refused}");
        }
    }

    /// A database that does not give the plugin says nothing of it, so its rule is not used.
    #[tokio::test]
    async fn a_hook_plugin_that_cannot_be_read_was_not_asked() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("iof.db");
        crate::database::migrate(path.as_path()).await.unwrap();
        let pool = crate::database::pool(path.as_path()).await.unwrap();
        pool.close().await;
        let plugins = Plugins::new(pool, Arc::new(|| 0), Options::default());
        let hook = Hook {
            id: 1,
            name: "gate".to_owned(),
            on_no_answer: Rule::Allow,
        };
        let verdict = plugins.decide(hook, "{}".to_owned()).await;
        assert!(matches!(verdict, Verdict::Unasked(_)), "{verdict:?}");
    }

    #[test]
    fn a_granted_host_is_a_name_or_a_name_and_a_port() {
        let entry = |name: &str, port| Some((name.to_owned(), port));
        for (text, parsed) in [
            ("example.net", entry("example.net", None)),
            ("Example.NET:8443", entry("example.net", Some(8443))),
            ("192.0.2.1:80", entry("192.0.2.1", Some(80))),
            ("[2001:db8::1]", entry("[2001:db8::1]", None)),
            ("[2001:db8::1]:443", entry("[2001:db8::1]", Some(443))),
            ("", None),
            ("example.net:", None),
            ("example.net:70000", None),
            ("https://example.net", None),
            ("example.net/path", None),
            ("user@example.net", None),
            ("example.net?q=1", None),
        ] {
            assert_eq!(host_entry(text), parsed, "{text:?}");
        }
    }

    #[test]
    fn what_a_plugin_says_is_cut_short_and_keeps_no_control_character() {
        assert_eq!(shown("a\u{1b}[2Jb\nc\td", 100), "a [2Jb\nc d");
        assert_eq!(shown(&"é".repeat(10), 4), "éééé");
    }
}
