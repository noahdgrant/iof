//! Custom fields on devices and flags, and groups defined by them (IOF-225, IOF-226,
//! IOF-237, IOF-238, IOF-240). See `design/fields/decisions/2026-12-10-fields-devices-report.md`.
//!
//! Which devices a field group holds is the database view `group_members`, so nothing here
//! updates a membership: it follows the values.

use std::collections::BTreeMap;

use axum::extract::rejection::PathRejection;
use axum::extract::{Extension, Path};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{Any, AnyConnection, Transaction};

use super::listing::{Key, Listing};
use super::{
    Answer, Api, Body, Changing, Error, Reading, allowed, group_exists, may_own, needs, no_content,
    read_device, unique,
};
use crate::conditions::{self, COLLATION, Condition, FIRMWARE_VERSION, Test};
use crate::database::{Bit, is_postgres};
use crate::keys::Caller;
use crate::roles::{self, Permission};

mod edit;

pub(super) use edit::{RELEASED, RELEASED_QUESTION};

/// The routes of fields and of the groups they define.
pub(super) fn routes() -> Router<Api> {
    Router::new()
        .route("/v1/fields", get(list_fields).post(create_field))
        .route(
            "/v1/fields/{on}/{name}",
            axum::routing::patch(edit::edit_field).delete(delete_field),
        )
        .route("/v1/fields/{on}/{name}/preview", post(edit::preview))
        .route("/v1/devices/{id}/fields", put(set_device_fields))
        .route("/v1/flags/{name}/fields", put(set_flag_fields))
        .route("/v1/groups/{group}/match", put(set_group_match))
}

/// What carries a field. Devices' and flags' fields are defined apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Target {
    Device,
    Flag,
}

impl Target {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Target::Device => "device",
            Target::Flag => "flag",
        }
    }
}

/// Values by field name: of a device or a flag.
pub(super) type Values = BTreeMap<String, String>;

/// The values of each device or flag of a project that has any, read by `sql`, which
/// takes the project and gives each row's owner, field name and value.
pub(super) async fn values(
    connection: &mut AnyConnection,
    project: &str,
    sql: &'static str,
) -> Result<BTreeMap<String, Values>, sqlx::Error> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(sql)
        .bind(project)
        .fetch_all(connection)
        .await?;
    let mut values: BTreeMap<String, Values> = BTreeMap::new();
    for (owner, name, value) in rows {
        values.entry(owner).or_default().insert(name, value);
    }
    Ok(values)
}

pub(super) const FLAG_VALUES: &str = "SELECT flag, name, value FROM flag_fields WHERE project = $1";

/// The conditions of each group of a project that has any, in the order they were given.
pub(super) async fn group_conditions(
    connection: &mut AnyConnection,
    project: &str,
) -> Result<BTreeMap<String, Vec<Condition>>, Error> {
    let rows: Vec<(String, Option<String>, String, String)> = sqlx::query_as(
        "SELECT group_name, name, op, operands FROM group_conditions WHERE project = $1 \
         ORDER BY group_name, position",
    )
    .bind(project)
    .fetch_all(connection)
    .await?;
    let mut groups: BTreeMap<String, Vec<Condition>> = BTreeMap::new();
    for (group, name, op, operands) in rows {
        // A row left out would widen or narrow the group, so it fails the read.
        let condition = Condition::stored(name, &op, &operands).ok_or_else(|| {
            sqlx::Error::Decode(format!("the group \"{group}\" has a condition no one gave").into())
        })?;
        groups.entry(group).or_default().push(condition);
    }
    Ok(groups)
}

/// The values of one device.
pub(super) async fn of_device(
    connection: &mut AnyConnection,
    project: &str,
    device: &str,
) -> Result<Values, sqlx::Error> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT name, value FROM device_fields WHERE project = $1 AND device_id = $2",
    )
    .bind(project)
    .bind(device)
    .fetch_all(connection)
    .await?;
    Ok(rows.into_iter().collect())
}

/// Who sets each field that one device has a value for, and when the value was given
/// (IOF-261, IOF-349), with `given_by` for one another source gave before the field's
/// source was changed.
pub(super) async fn sources_of_device(
    connection: &mut AnyConnection,
    project: &str,
    device: &str,
) -> Result<serde_json::Map<String, Value>, sqlx::Error> {
    type Row = (String, Bit, Bit, Bit, Option<i64>, Option<String>);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT f.name, d.reported, d.connector, d.plugin, f.set_at, f.given_by
         FROM device_fields f
         JOIN field_definitions d
             ON d.project = f.project AND d.target = f.target AND d.name = f.name
         WHERE f.project = $1 AND f.device_id = $2",
    )
    .bind(project)
    .bind(device)
    .fetch_all(connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(name, Bit(reported), Bit(connector), Bit(plugin), at, given_by)| {
                let mut from = json!({"source": source(reported, connector, plugin)});
                if let Some(at) = at {
                    from["at"] = json!(at);
                }
                // The field had another source when it was given (IOF-407).
                if let Some(given_by) = given_by {
                    from["given_by"] = json!(given_by);
                }
                (name, from)
            },
        )
        .collect())
}

/// Who sets the values of a field with these marks, as the API names it.
fn source(reported: bool, connector: bool, plugin: bool) -> &'static str {
    match (reported, connector, plugin) {
        (true, _, _) => "device",
        (_, true, _) => "connector",
        (_, _, true) => "plugin",
        _ => "operator",
    }
}

/// Refuses a caller that does not manage field definitions: they are for the project's
/// admins (IOF-237), since removing one reaches every flag or every group.
pub(super) fn defines(caller: &Caller) -> Result<(), Error> {
    allowed(roles::admin(caller))
}

/// Every definition, by what carries it.
async fn list_fields(api: Reading, Extension(caller): Extension<Caller>) -> Answer {
    allowed(roles::any(&caller))?;
    let mut connection = api.read().await?;
    let names =
        "SELECT name FROM field_definitions WHERE project = $1 AND target = $2 ORDER BY name";
    let mut listed = serde_json::Map::new();
    for target in [Target::Device, Target::Flag] {
        let defined: Vec<String> = sqlx::query_scalar(names)
            .bind(&caller.project)
            .bind(target.as_str())
            .fetch_all(&mut *connection)
            .await?;
        listed.insert(target.as_str().to_owned(), json!(defined));
    }
    let versions: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM field_definitions WHERE project = $1 AND version = 1 ORDER BY name",
    )
    .bind(&caller.project)
    .fetch_all(&mut *connection)
    .await?;
    if !versions.is_empty() {
        listed.insert("versions".to_owned(), json!(versions));
    }
    let reported = reported_fields(&mut connection, &caller.project).await?;
    if !reported.is_empty() {
        listed.insert("reported".to_owned(), json!(reported));
    }
    let connector = connector_fields(&mut connection, &caller.project).await?;
    if !connector.is_empty() {
        listed.insert("connector".to_owned(), json!(connector));
    }
    let plugin = plugin_fields(&mut connection, &caller.project).await?;
    if !plugin.is_empty() {
        listed.insert("plugin".to_owned(), json!(plugin));
    }
    let known: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM field_definitions WHERE project = $1 AND must_be_known = 1 \
         ORDER BY name",
    )
    .bind(&caller.project)
    .fetch_all(&mut *connection)
    .await?;
    if !known.is_empty() {
        listed.insert("must_be_known".to_owned(), json!(known));
    }
    let making: Vec<(String, Option<i64>)> = sqlx::query_as(
        "SELECT name, max_groups FROM field_definitions WHERE project = $1 AND makes_groups = 1 \
         ORDER BY name",
    )
    .bind(&caller.project)
    .fetch_all(&mut *connection)
    .await?;
    if !making.is_empty() {
        let making: serde_json::Map<String, Value> = making
            .into_iter()
            .map(|(name, max)| (name, GroupMark::new(max).shown()))
            .collect();
        listed.insert("makes_groups".to_owned(), Value::Object(making));
    }
    let mut choosing = serde_json::Map::new();
    for ((target, name), choices) in choices(&mut connection, &caller.project).await? {
        let of_target = choosing.entry(target.as_str()).or_insert_with(|| json!({}));
        of_target[name] = json!(choices);
    }
    if !choosing.is_empty() {
        listed.insert("choices".to_owned(), Value::Object(choosing));
    }
    Ok(Json(listed).into_response())
}

/// The choices of each field of `project` that lists them (IOF-401), by what carries it and
/// its name.
pub(super) async fn choices(
    connection: &mut AnyConnection,
    project: &str,
) -> Result<BTreeMap<(Target, String), Vec<String>>, Error> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT target, name, choices FROM field_definitions \
         WHERE project = $1 AND choices IS NOT NULL",
    )
    .bind(project)
    .fetch_all(connection)
    .await?;
    rows.into_iter()
        .map(|(target, name, choices)| {
            let target = match target.as_str() {
                "device" => Target::Device,
                _ => Target::Flag,
            };
            Ok(((target, name), stored_choices(&choices)?))
        })
        .collect()
}

/// A definition's stored choices. A list that does not read would let any value in, so it
/// fails the read.
fn stored_choices(stored: &str) -> Result<Vec<String>, Error> {
    serde_json::from_str(stored).map_err(|_| {
        Error::Internal(format!(
            "a field's choices are not a list of text: {stored}"
        ))
    })
}

/// Why `choices` can't be given to a field with these marks, if they can't: each is text a
/// value can be, once (IOF-401). Only a field whose values operators set takes them.
fn refused_choices(field: &NewField, choices: &[String]) -> Option<String> {
    if field.reported || field.connector || field.plugin {
        return Some(
            "only a field whose values operators set takes choices: IoF does not choose \
             what devices report, the connector sends or a plugin supplies"
                .to_owned(),
        );
    }
    let mut seen = std::collections::BTreeSet::new();
    for choice in choices {
        if !conditions::is_value(choice) {
            return Some(
                "a choice is text that is not empty and has no control characters".to_owned(),
            );
        }
        if !seen.insert(choice) {
            return Some(format!("the choice \"{choice}\" is given twice"));
        }
    }
    None
}

/// Each value, quoted, joined by commas.
pub(super) fn quoted<'a>(values: impl IntoIterator<Item = &'a String>) -> String {
    let quoted: Vec<String> = values
        .into_iter()
        .map(|value| format!("\"{value}\""))
        .collect();
    quoted.join(", ")
}

/// The device fields of `project` that devices report, by name.
async fn reported_fields(
    connection: &mut AnyConnection,
    project: &str,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT name FROM field_definitions WHERE project = $1 AND reported = 1 ORDER BY name",
    )
    .bind(project)
    .fetch_all(connection)
    .await
}

/// The device fields of `project` that the connector sets, by name.
async fn connector_fields(
    connection: &mut AnyConnection,
    project: &str,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT name FROM field_definitions WHERE project = $1 AND connector = 1 ORDER BY name",
    )
    .bind(project)
    .fetch_all(connection)
    .await
}

/// The device fields of `project` that its field source sets, by name.
async fn plugin_fields(
    connection: &mut AnyConnection,
    project: &str,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT name FROM field_definitions WHERE project = $1 AND plugin = 1 ORDER BY name",
    )
    .bind(project)
    .fetch_all(connection)
    .await
}

/// A field's definition, as the API takes it and a file of a project's state has it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NewField {
    pub(super) on: Target,
    pub(super) name: String,
    /// The field holds a version, so conditions may compare it (IOF-258).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) version: bool,
    /// Devices report its values, and no operator sets them (IOF-260, IOF-261).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) reported: bool,
    /// The connector's check-in sets its values, and nothing else does (IOF-348, IOF-349).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) connector: bool,
    /// The project's field source sets its values at check-ins, and nothing else does
    /// (IOF-338).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) plugin: bool,
    /// A device with no value for it gets off a flag that a group of it sets off for some
    /// (IOF-343). A field the connector or a plugin sets says which; for another, none means false
    /// and is how a false one is held, so two definitions that mean the same are equal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) must_be_known: Option<bool>,
    /// A device field the connector or a plugin sets makes a group of each of its values
    /// (IOF-363).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) makes_groups: bool,
    /// How many groups it may make, with `makes_groups`: `None` for no cap (IOF-365).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) max_groups: Option<i64>,
    /// The values the field may take, in the order given, or `None` for any (IOF-401). Only
    /// a field whose values operators set takes them; an empty list is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) choices: Option<Vec<String>>,
}

impl NewField {
    /// The definition as it is held, or why the field can't be defined, whatever the
    /// project holds.
    pub(super) fn checked(mut self) -> Result<Self, String> {
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_';
        let refused = if self.name.is_empty() || !self.name.bytes().all(plain) {
            "a field's name is one or more ASCII letters, digits, \"-\" and \"_\""
        } else if self.version && self.on == Target::Flag {
            "only a device field is marked as a version"
        } else if self.reported && self.on == Target::Flag {
            "only a device field is reported by devices"
        } else if self.connector && self.on == Target::Flag {
            "only a device field is set by the connector"
        } else if self.plugin && self.on == Target::Flag {
            "only a device field is set by a plugin"
        } else if [self.reported, self.connector, self.plugin]
            .into_iter()
            .filter(|source| *source)
            .count()
            > 1
        {
            "a field has one source: reported by devices, set by the connector or set by a \
             plugin"
        } else if self.must_be_known() && self.on == Target::Flag {
            "only a device field must be known"
        } else if self.connector && self.must_be_known.is_none() {
            // Either answer is wrong for some fields, and one of them is unsafe.
            "a field the connector sets must say whether it must be known"
        } else if self.plugin && self.must_be_known.is_none() {
            "a field a plugin sets must say whether it must be known"
        } else if let Err(refused) = GroupMark::asked(&self, self.makes_groups, self.max_groups) {
            return Err(refused);
        } else if let Some(refused) = self
            .choices
            .as_deref()
            .and_then(|choices| refused_choices(&self, choices))
        {
            return Err(refused);
        } else {
            if self.choices.as_ref().is_some_and(Vec::is_empty) {
                self.choices = None;
            }
            if !self.connector && !self.plugin && self.must_be_known == Some(false) {
                self.must_be_known = None;
            }
            return Ok(self);
        };
        Err(refused.to_owned())
    }

    /// Whether a device with no value for the field is held off (IOF-343).
    pub(super) fn must_be_known(&self) -> bool {
        self.must_be_known == Some(true)
    }

    /// The definition read from the database's marks, with no group mark.
    fn stored(
        on: Target,
        name: String,
        version: bool,
        reported: bool,
        connector: bool,
        plugin: bool,
        must_be_known: bool,
    ) -> Self {
        Self {
            on,
            name,
            version,
            reported,
            connector,
            plugin,
            must_be_known: (connector || plugin || must_be_known).then_some(must_be_known),
            makes_groups: false,
            max_groups: None,
            choices: None,
        }
    }

    /// The definition with these choices, or none.
    fn choosing(mut self, choices: Option<Vec<String>>) -> Self {
        self.choices = choices.filter(|choices| !choices.is_empty());
        self
    }

    /// The definition with a group mark, or none when `makes_groups` is false.
    fn marked(mut self, makes_groups: bool, max_groups: Option<i64>) -> Self {
        self.makes_groups = makes_groups;
        self.max_groups = max_groups.filter(|_| makes_groups);
        self
    }

    /// The definition without its group mark and its choices: what an import never changes.
    pub(super) fn unmarked(&self) -> Self {
        self.clone().marked(false, None).choosing(None)
    }

    /// Every definition of a project.
    pub(super) async fn all(
        connection: &mut AnyConnection,
        project: &str,
    ) -> Result<Vec<Self>, Error> {
        type Defined = (
            String,
            String,
            Bit,
            Bit,
            Bit,
            Bit,
            Bit,
            Bit,
            Option<i64>,
            Option<String>,
        );
        let defined: Vec<Defined> = sqlx::query_as(
            "SELECT target, name, version, reported, connector, plugin, must_be_known, \
                    makes_groups, max_groups, choices \
             FROM field_definitions WHERE project = $1",
        )
        .bind(project)
        .fetch_all(connection)
        .await?;
        defined
            .into_iter()
            .map(|row| {
                let (target, name, Bit(version), Bit(reported), Bit(connector), Bit(plugin), ..) =
                    row;
                let (.., Bit(must_be_known), Bit(makes_groups), max_groups, choices) = row;
                Ok(Self::stored(
                    match target.as_str() {
                        "flag" => Target::Flag,
                        _ => Target::Device,
                    },
                    name,
                    version,
                    reported,
                    connector,
                    plugin,
                    must_be_known,
                )
                .marked(makes_groups, max_groups)
                .choosing(choices.as_deref().map(stored_choices).transpose()?))
            })
            .collect()
    }

    /// Defines the field.
    pub(super) async fn write(
        &self,
        transaction: &mut Transaction<'static, Any>,
        project: &str,
        now: i64,
    ) -> Result<(), Error> {
        let on = self.on.as_str();
        sqlx::query(
            "INSERT INTO field_definitions \
             (project, target, name, created_at, version, reported, connector, plugin, \
              must_be_known, makes_groups, max_groups, choices) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
        )
        .bind(project)
        .bind(on)
        .bind(&self.name)
        .bind(now)
        .bind(i64::from(self.version))
        .bind(i64::from(self.reported))
        .bind(i64::from(self.connector))
        .bind(i64::from(self.plugin))
        .bind(i64::from(self.must_be_known()))
        .bind(i64::from(self.makes_groups))
        .bind(self.max_groups)
        .bind(
            self.choices
                .as_ref()
                .map(|choices| json!(choices).to_string()),
        )
        .execute(&mut **transaction)
        .await
        .map_err(|error| {
            unique(
                error,
                format!("a {on} field named \"{}\" already exists", self.name),
            )
        })?;
        Ok(())
    }
}

/// Whether a device field makes a group of each of its values, and how many it may make
/// (IOF-363, IOF-365).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct GroupMark {
    /// `None` for no cap: IoF sets no default.
    max: Option<i64>,
}

impl GroupMark {
    pub(super) fn new(max: Option<i64>) -> Self {
        Self { max }
    }

    /// The mark of `field`, as asked, or why it can't carry it.
    fn asked(
        field: &NewField,
        makes_groups: bool,
        max: Option<i64>,
    ) -> Result<Option<Self>, String> {
        let refused = if !makes_groups {
            if max.is_some() {
                "max_groups is given only with makes_groups"
            } else {
                return Ok(None);
            }
        } else if field.on != Target::Device || !(field.connector || field.plugin) {
            // A device makes no group by reporting values, and an operator makes their own.
            "only a field the connector or a plugin sets makes groups"
        } else if max.is_some_and(|max| max < 1) {
            "max_groups is 1 or more, or left out for no cap"
        } else {
            return Ok(Some(Self::new(max)));
        };
        Err(refused.to_owned())
    }

    /// The mark as the API shows it.
    fn shown(self) -> Value {
        match self.max {
            Some(max) => json!({"max_groups": max}),
            None => json!({}),
        }
    }

    /// Stores the mark of `name`, or takes it off with `None`.
    pub(super) async fn write(
        mark: Option<Self>,
        transaction: &mut Transaction<'static, Any>,
        project: &str,
        name: &str,
    ) -> Result<(), Error> {
        sqlx::query(
            "UPDATE field_definitions SET makes_groups = $1, max_groups = $2 \
             WHERE project = $3 AND target = 'device' AND name = $4",
        )
        .bind(i64::from(mark.is_some()))
        .bind(mark.and_then(|mark| mark.max))
        .bind(project)
        .bind(name)
        .execute(&mut **transaction)
        .await?;
        if mark.is_none() {
            // Its groups stay, as ordinary groups defined by fields.
            sqlx::query("UPDATE groups SET made_by = NULL WHERE project = $1 AND made_by = $2")
                .bind(project)
                .bind(name)
                .execute(&mut **transaction)
                .await?;
        }
        Ok(())
    }
}

async fn create_field(
    api: Changing,
    Extension(caller): Extension<Caller>,
    Body(body): Body<NewField>,
) -> Answer {
    defines(&caller)?;
    let field = body.checked().map_err(Error::BadRequest)?;
    let mut transaction = api.begin().await?;
    field
        .write(&mut transaction, &caller.project, (api.clock)())
        .await?;
    let created = json!(field);
    api.log(&mut transaction, &caller, "create_field", created.clone())
        .await?;
    transaction.commit().await?;
    Ok((StatusCode::CREATED, Json(created)).into_response())
}

/// Stores `choices` as the field's, already checked; an empty list takes them off.
pub(super) async fn write_choices(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    target: Target,
    name: &str,
    choices: &[String],
) -> Result<(), Error> {
    let stored = (!choices.is_empty()).then(|| json!(choices).to_string());
    sqlx::query(
        "UPDATE field_definitions SET choices = $1 \
         WHERE project = $2 AND target = $3 AND name = $4",
    )
    .bind(stored)
    .bind(project)
    .bind(target.as_str())
    .bind(name)
    .execute(&mut **transaction)
    .await?;
    Ok(())
}

/// Why the field may not take only `choices` while these of its values are outside them.
pub(super) fn values_outside(target: Target, name: &str, outside: &[String]) -> String {
    format!(
        "the {} field \"{name}\" has values outside these choices: {}; change them first",
        target.as_str(),
        quoted(outside)
    )
}

/// The values of the field `name` that are not among `choices`, each once and sorted: those
/// of devices, or of flags and of flag templates.
async fn outside(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    target: Target,
    name: &str,
    choices: &[String],
) -> Result<Vec<String>, Error> {
    let stored = match target {
        Target::Device => "SELECT value FROM device_fields WHERE project = $1 AND name = $2",
        Target::Flag => "SELECT value FROM flag_fields WHERE project = $1 AND name = $2",
    };
    let mut values: std::collections::BTreeSet<String> = sqlx::query_scalar(stored)
        .bind(project)
        .bind(name)
        .fetch_all(&mut **transaction)
        .await?
        .into_iter()
        .collect();
    if target == Target::Flag {
        let bodies: Vec<String> =
            sqlx::query_scalar("SELECT body FROM flag_templates WHERE project = $1")
                .bind(project)
                .fetch_all(&mut **transaction)
                .await?;
        for body in bodies {
            // A body that does not read could hold any value, so it fails the read.
            let body: Value = serde_json::from_str(&body).map_err(|_| {
                Error::Internal(format!("a flag template's body is not JSON: {body}"))
            })?;
            if let Some(value) = body["fields"][name].as_str() {
                values.insert(value.to_owned());
            }
        }
    }
    values.retain(|value| !choices.contains(value));
    Ok(values.into_iter().collect())
}

/// Refuses a name with no definition for `target`.
pub(super) async fn defined(
    connection: &mut AnyConnection,
    project: &str,
    target: Target,
    name: &str,
) -> Result<(), Error> {
    let found: Option<String> = sqlx::query_scalar(
        "SELECT name FROM field_definitions WHERE project = $1 AND target = $2 AND name = $3",
    )
    .bind(project)
    .bind(target.as_str())
    .bind(name)
    .fetch_optional(connection)
    .await?;
    found
        .map(|_| ())
        .ok_or_else(|| Error::NotFound(format!("no {} field is named \"{name}\"", target.as_str())))
}

/// Removes a definition and its values. One that defines a group stays: a group with one
/// condition fewer would hold devices nobody chose.
async fn delete_field(
    api: Changing,
    Extension(caller): Extension<Caller>,
    path: Result<Path<(Target, String)>, PathRejection>,
) -> Answer {
    let Path((target, name)) = path?;
    defines(&caller)?;
    let on = target.as_str();
    let mut transaction = api.begin().await?;
    defined(&mut transaction, &caller.project, target, &name).await?;
    let (values, groups): (&str, Vec<String>) = match target {
        Target::Device => (
            "SELECT count(*) FROM device_fields WHERE project = $1 AND name = $2",
            sqlx::query_scalar(
                "SELECT DISTINCT group_name FROM group_conditions WHERE project = $1 AND name = $2 \
                 ORDER BY group_name",
            )
            .bind(&caller.project)
            .bind(&name)
            .fetch_all(&mut *transaction)
            .await?,
        ),
        Target::Flag => (
            "SELECT count(*) FROM flag_fields WHERE project = $1 AND name = $2",
            Vec::new(),
        ),
    };
    if !groups.is_empty() {
        let named: Vec<String> = groups.iter().map(|group| format!("\"{group}\"")).collect();
        return Err(Error::Conflict(format!(
            "the device field \"{name}\" defines the groups {}: change their match first",
            named.join(", ")
        )));
    }
    let removed: i64 = sqlx::query_scalar(values)
        .bind(&caller.project)
        .bind(&name)
        .fetch_one(&mut *transaction)
        .await?;
    sqlx::query("DELETE FROM field_definitions WHERE project = $1 AND target = $2 AND name = $3")
        .bind(&caller.project)
        .bind(on)
        .bind(&name)
        .execute(&mut *transaction)
        .await?;
    let detail = json!({"on": on, "name": name, "values_removed": removed});
    api.log(&mut transaction, &caller, "delete_field", detail)
        .await?;
    transaction.commit().await?;
    no_content()
}

/// Refuses a value that is empty or holds a control character, a name with no definition
/// for `target`, and a value that is not one of its field's choices (IOF-401).
pub(super) async fn fitting(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    target: Target,
    values: &Values,
) -> Result<(), Error> {
    for (name, value) in values {
        if !conditions::is_value(value) {
            return Err(Error::BadRequest(format!(
                "the value of the field \"{name}\" must be text with no control characters"
            )));
        }
        defined(transaction, project, target, name).await?;
        let stored: Option<String> = sqlx::query_scalar(
            "SELECT choices FROM field_definitions \
             WHERE project = $1 AND target = $2 AND name = $3",
        )
        .bind(project)
        .bind(target.as_str())
        .bind(name)
        .fetch_one(&mut **transaction)
        .await?;
        if let Some(stored) = stored {
            let choices = stored_choices(&stored)?;
            if let Some(refused) = not_a_choice(name, value, &choices) {
                return Err(Error::BadRequest(refused));
            }
        }
    }
    Ok(())
}

/// Why `value` can't be a value of the field `name`, which takes only `choices`, if it can't.
pub(super) fn not_a_choice(name: &str, value: &str, choices: &[String]) -> Option<String> {
    (!choices.iter().any(|choice| choice == value)).then(|| {
        format!(
            "\"{value}\" is not one of the choices of the field \"{name}\": {}",
            quoted(choices)
        )
    })
}

/// Stores these values of `flag` and leaves its others.
pub(super) async fn write_flag_values(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    flag: &str,
    values: &Values,
) -> Result<(), Error> {
    for (name, value) in values {
        sqlx::query(
            "INSERT INTO flag_fields (project, flag, name, value) VALUES ($1, $2, $3, $4)
             ON CONFLICT (project, flag, name) DO UPDATE SET value = excluded.value",
        )
        .bind(project)
        .bind(flag)
        .bind(name)
        .bind(value)
        .execute(&mut **transaction)
        .await?;
    }
    Ok(())
}

/// Replaces the values an operator set on `device` with `values`. One that stays as it
/// was keeps its time.
async fn replace_operator_values(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    device: &str,
    values: &Values,
    now: i64,
) -> Result<(), Error> {
    let names: Vec<&String> = values.keys().collect();
    sqlx::query(
        "DELETE FROM device_fields
         WHERE project = $1 AND device_id = $2
           AND name NOT IN (SELECT value FROM json_each($3))
           AND name NOT IN (SELECT name FROM field_definitions
                            WHERE project = $1 AND target = 'device'
                              AND (reported = 1 OR connector = 1 OR plugin = 1))",
    )
    .bind(project)
    .bind(device)
    .bind(json!(names).to_string())
    .execute(&mut **transaction)
    .await?;
    write_device_values(transaction, project, &[(device, values)], now).await
}

/// Stores these values of each device and leaves its others. One that stays as it was keeps
/// its time. One statement writes them all, since they can be a fleet's.
pub(super) async fn write_device_values(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    devices: &[(&str, &Values)],
    now: i64,
) -> Result<(), Error> {
    let values: Vec<Value> = devices
        .iter()
        .flat_map(|(device, values)| {
            let values = values.iter();
            values.map(move |(name, value)| json!({"device": device, "name": name, "value": value}))
        })
        .collect();
    // SQLite needs the WHERE to tell the conflict clause from a join's.
    sqlx::query(
        "INSERT INTO device_fields (project, device_id, name, value, set_at)
         SELECT $1, json_extract(value, '$.device'), json_extract(value, '$.name'),
             json_extract(value, '$.value'), $2
         FROM json_each($3) WHERE true
         ON CONFLICT (project, device_id, name) DO UPDATE SET
             value = excluded.value, set_at = excluded.set_at, given_by = NULL
         WHERE device_fields.value IS DISTINCT FROM excluded.value
             OR device_fields.given_by IS NOT NULL",
    )
    .bind(project)
    .bind(now)
    .bind(json!(values).to_string())
    .execute(&mut **transaction)
    .await?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewValues {
    fields: Values,
}

/// Replaces the values an operator set on a device; those it reported and those the
/// connector set stay (IOF-349). They decide which devices a field group holds, so this
/// needs what setting a group's devices needs (IOF-238). Values that let the device out of a
/// standing exclusion's group need `standing-exclusions.manage` and the decision hooks'
/// allowing (IOF-400).
async fn set_device_fields(
    api: Changing,
    Extension(caller): Extension<Caller>,
    id: Result<Path<String>, PathRejection>,
    Body(new): Body<NewValues>,
) -> Answer {
    let Path(id) = id?;
    needs(&caller, Permission::GroupsManage)?;
    let project = caller.project.as_str();
    let now = (api.clock)();
    let mut regrouping = super::standing::Regrouping::new(&api, &caller, "set_device_fields");
    let (mut transaction, caller) = loop {
        let mut written = regrouping.begin().await?;
        let transaction = &mut written;
        read_device(transaction, project, &id).await?;
        fitting(transaction, project, Target::Device, &new.fields).await?;
        let reported = reported_fields(transaction, project).await?;
        if let Some(name) = new.fields.keys().find(|name| reported.contains(name)) {
            return Err(Error::Conflict(format!(
                "the device field \"{name}\" is reported by devices, so no operator sets it"
            )));
        }
        let connector = connector_fields(transaction, project).await?;
        if let Some(name) = new.fields.keys().find(|name| connector.contains(name)) {
            return Err(Error::Conflict(format!(
                "the device field \"{name}\" is set by the connector, so no operator sets it"
            )));
        }
        let plugin = plugin_fields(transaction, project).await?;
        if let Some(name) = new.fields.keys().find(|name| plugin.contains(name)) {
            return Err(Error::Conflict(format!(
                "the device field \"{name}\" is set by a plugin, so no operator sets it"
            )));
        }
        replace_operator_values(transaction, project, &id, &new.fields, now).await?;
        if let Some(done) = regrouping.written(written).await? {
            break done;
        }
    };
    let detail = json!({"device": id, "fields": new.fields});
    api.log(&mut transaction, &caller, "set_device_fields", detail)
        .await?;
    transaction.commit().await?;
    no_content()
}

/// Replaces a flag's values, which describe it and change nothing on a device. Whoever may
/// describe a new flag may, on the flags it may change.
async fn set_flag_fields(
    api: Changing,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
    Body(new): Body<NewValues>,
) -> Answer {
    let Path(name) = name?;
    needs(&caller, Permission::FlagsCreate)?;
    let mut transaction = api.begin().await?;
    may_own(&mut transaction, &caller, &name).await?;
    fitting(&mut transaction, &caller.project, Target::Flag, &new.fields).await?;
    sqlx::query("DELETE FROM flag_fields WHERE project = $1 AND flag = $2")
        .bind(&caller.project)
        .bind(&name)
        .execute(&mut *transaction)
        .await?;
    write_flag_values(&mut transaction, &caller.project, &name, &new.fields).await?;
    let detail = json!({"flag": name, "fields": new.fields});
    api.log(&mut transaction, &caller, "set_flag_fields", detail)
        .await?;
    transaction.commit().await?;
    no_content()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewMatch {
    /// The values by field, each a condition that the field equals it.
    #[serde(rename = "match")]
    terms: Option<Values>,
    /// The conditions, each a line or an object: see `Condition::given`.
    conditions: Option<Vec<Value>>,
    /// One condition is enough; otherwise all must hold.
    #[serde(default)]
    any: bool,
}

impl NewMatch {
    fn conditions(self) -> Result<(Vec<Condition>, bool), Error> {
        let conditions = match (self.terms, self.conditions) {
            (Some(terms), None) => terms
                .into_iter()
                .map(|(field, value)| {
                    let object = json!({"field": field, "op": "equals", "value": value});
                    Condition::given(object)
                })
                .collect::<Result<Vec<_>, _>>(),
            (None, Some(given)) => given.into_iter().map(Condition::given).collect(),
            _ => Err("give match or conditions, and not both".to_owned()),
        }
        .map_err(Error::BadRequest)?;
        // With no condition there is nothing for any of them to mean.
        let any = self.any && !conditions.is_empty();
        Ok((conditions, any))
    }
}

/// Refuses a condition on a field no one defined, and a comparison of versions of a field
/// not marked as one.
async fn asks_a_field(
    connection: &mut AnyConnection,
    project: &str,
    condition: &Condition,
) -> Result<(), Error> {
    let field = &condition.field;
    if field == FIRMWARE_VERSION {
        return Ok(());
    }
    defined(connection, project, Target::Device, field).await?;
    if condition.compares_versions() {
        let Bit(version) = sqlx::query_scalar(
            "SELECT version FROM field_definitions \
             WHERE project = $1 AND target = 'device' AND name = $2",
        )
        .bind(project)
        .bind(field)
        .fetch_one(connection)
        .await?;
        if !version {
            return Err(Error::BadRequest(format!(
                "the field \"{field}\" is not marked as a version"
            )));
        }
    }
    Ok(())
}

/// Holds the list, of devices, to those that meet the condition `line` says: the devices a
/// group defined by it holds, by the view `group_members` (IOF-419).
pub(super) async fn only_meeting(
    list: &mut Listing,
    connection: &mut AnyConnection,
    project: &str,
    line: &str,
) -> Result<(), Error> {
    let condition = Condition::parse(line).map_err(Error::BadRequest)?;
    asks_a_field(connection, project, &condition)
        .await
        .map_err(|error| match error {
            // What is not found is the field, not the list.
            Error::NotFound(sentence) => Error::BadRequest(sentence),
            error => error,
        })?;
    let postgres = is_postgres(connection);
    let test = match &condition.test {
        Test::Equals(value) => format!("f.value = {}", list.bind(value.as_str())),
        Test::NotEquals(value) => format!("f.value <> {}", list.bind(value.as_str())),
        Test::In(values) => format!("f.value IN {}", list.bind_all(values)),
        Test::NotIn(values) => format!("f.value NOT IN {}", list.bind_all(values)),
        Test::StartsWith(prefixes) => {
            let prefixes = list.bind(Key::Text(json!(prefixes).to_string()));
            format!(
                "EXISTS (SELECT 1 FROM json_each({prefixes}) p \
                 WHERE substr(f.value, 1, length(p.value)) = p.value)"
            )
        }
        Test::AtLeast(least) => compared(list, postgres, ">=", least),
        // What is no version sorts below every one in SQLite, and '0-0' is the lowest.
        Test::Below(end) => format!(
            "{} AND {}",
            compared(list, postgres, ">=", "0-0"),
            compared(list, postgres, "<", end)
        ),
        Test::Range(min, max) => format!(
            "{} AND {}",
            compared(list, postgres, ">=", min),
            compared(list, postgres, "<=", max)
        ),
    };
    // Many devices share a version, and comparing one costs far more than reading it, so each
    // is compared once. MATERIALIZED keeps PostgreSQL from comparing before DISTINCT.
    let versions = |column: &str, rows: &str| {
        format!(
            "(WITH held AS MATERIALIZED (SELECT DISTINCT {column} AS value FROM {rows}) \
             SELECT f.value FROM held f WHERE {test})"
        )
    };
    let project = list.bind(project);
    if condition.field == FIRMWARE_VERSION {
        let rows = format!("devices WHERE project = {project} AND firmware_version IS NOT NULL");
        let held = versions("firmware_version", &rows);
        list.only(format!("t.firmware_version IN {held}"));
        return Ok(());
    }
    let name = list.bind(condition.field.as_str());
    let rows = format!("device_fields f WHERE f.project = {project} AND f.name = {name}");
    let test = if condition.compares_versions() {
        format!("f.value IN {}", versions("f.value", &rows))
    } else {
        test
    };
    list.only(format!(
        "t.id IN (SELECT f.device_id FROM {rows} AND {test})"
    ));
    Ok(())
}

/// SQL that compares `f.value` with `version` in the order of versions.
fn compared(list: &mut Listing, postgres: bool, operator: &str, version: &str) -> String {
    let version = list.bind(version);
    if postgres {
        format!("iof_version_key(f.value) COLLATE \"C\" {operator} iof_version_key({version})")
    } else {
        format!("f.value COLLATE {COLLATION} {operator} {version}")
    }
}

/// Stores the conditions that define the group, already checked, in place of those it has.
pub(super) async fn write_match(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    group: &str,
    conditions: &[Condition],
    any: bool,
) -> Result<(), Error> {
    sqlx::query("DELETE FROM group_conditions WHERE project = $1 AND group_name = $2")
        .bind(project)
        .bind(group)
        .execute(&mut **transaction)
        .await?;
    for (position, condition) in (1_i64..).zip(conditions) {
        let field = Some(&condition.field).filter(|field| *field != FIRMWARE_VERSION);
        sqlx::query(
            "INSERT INTO group_conditions (project, group_name, position, name, op, operands) \
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(project)
        .bind(group)
        .bind(position)
        .bind(field)
        .bind(condition.op())
        .bind(json!(condition.operands()).to_string())
        .execute(&mut **transaction)
        .await?;
    }
    sqlx::query("UPDATE groups SET match_any = $1 WHERE project = $2 AND name = $3")
        .bind(i64::from(any))
        .bind(project)
        .bind(group)
        .execute(&mut **transaction)
        .await?;
    Ok(())
}

/// Replaces the conditions that define a group (IOF-226, IOF-256 to IOF-258). None removes
/// them. A group that lists devices is refused them, so no list is dropped unasked. A match
/// that lets devices out of a standing exclusion's group is the admin's and the decision
/// hooks' (IOF-400).
async fn set_group_match(
    api: Changing,
    Extension(caller): Extension<Caller>,
    group: Result<Path<String>, PathRejection>,
    Body(new): Body<NewMatch>,
) -> Answer {
    let Path(group) = group?;
    needs(&caller, Permission::GroupsManage)?;
    let (conditions, any) = new.conditions()?;
    let project = caller.project.as_str();
    let mut regrouping = super::standing::Regrouping::new(&api, &caller, "set_group_match");
    let (mut transaction, caller) = loop {
        let mut written = regrouping.begin().await?;
        let transaction = &mut written;
        group_exists(transaction, project, &group).await?;
        made_by_a_field(transaction, project, &group).await?;
        let listed: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM group_devices WHERE project = $1 AND group_name = $2",
        )
        .bind(project)
        .bind(&group)
        .fetch_one(&mut **transaction)
        .await?;
        if listed > 0 && !conditions.is_empty() {
            return Err(Error::Conflict(format!(
                "the group \"{group}\" lists devices: empty it before defining it by fields"
            )));
        }
        for condition in &conditions {
            asks_a_field(transaction, project, condition).await?;
        }
        write_match(transaction, project, &group, &conditions, any).await?;
        if let Some(done) = regrouping.written(written).await? {
            break done;
        }
    };
    let mut detail = conditions::shown(&conditions, any);
    detail.insert("group".to_owned(), json!(group));
    api.log(
        &mut transaction,
        &caller,
        "set_group_match",
        Value::Object(detail),
    )
    .await?;
    transaction.commit().await?;
    no_content()
}

/// Refuses to change the condition of a group a field made (IOF-366): its name says it.
async fn made_by_a_field(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    group: &str,
) -> Result<(), Error> {
    let made_by: Option<String> =
        sqlx::query_scalar("SELECT made_by FROM groups WHERE project = $1 AND name = $2")
            .bind(project)
            .bind(group)
            .fetch_one(&mut **transaction)
            .await?;
    match made_by {
        Some(field) => Err(Error::Conflict(format!(
            "the field \"{field}\" made the group \"{group}\", so its condition can't change"
        ))),
        None => Ok(()),
    }
}

/// Refuses to list devices in a group a match defines.
pub(super) async fn lists_devices(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    group: &str,
) -> Result<(), Error> {
    let terms: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM group_conditions WHERE project = $1 AND group_name = $2",
    )
    .bind(project)
    .bind(group)
    .fetch_one(&mut **transaction)
    .await?;
    if terms > 0 {
        return Err(Error::Conflict(format!(
            "the group \"{group}\" is defined by fields: remove its match before listing devices"
        )));
    }
    Ok(())
}
