//! A project's current state, and the route that writes it as a file an import reads
//! (IOF-275, IOF-278). See `design/import.md`.

use std::collections::{BTreeMap, BTreeSet};

use axum::Router;
use axum::extract::{Extension, State as Routed};
use axum::http::header;
use axum::response::IntoResponse;
use axum::routing::get;
use serde::Serialize;
use serde_json::{Map, Value};
use sqlx::AnyConnection;

use super::fields::{self, NewField, Target, Values};
use super::import_file::VERSION;
use super::templates::{self, Template};
use super::{Answer, Api, Error, Limits, StoredLimit, lifecycle, unlimited};
use crate::conditions::{self, Condition};
use crate::database::Bit;
use crate::keys::Caller;
use crate::roles::Permission;
use crate::teams::Party;

pub(super) fn routes() -> Router<Api> {
    Router::new().route("/v1/export", get(export))
}

/// What a project holds that a file can say, each thing by its name.
#[derive(Default)]
pub(super) struct State {
    pub fields: BTreeMap<(Target, String), NewField>,
    pub groups: BTreeMap<String, Group>,
    /// The groups that are standing exclusions, each with its note of why (IOF-400).
    pub standing: BTreeMap<String, String>,
    pub flags: BTreeMap<String, Flag>,
    /// The values operators set, by device. A field devices report or the connector sets
    /// is theirs to say.
    pub devices: BTreeMap<String, Values>,
    /// The names of deleted flags that stay taken, which the file leaves out.
    pub taken: BTreeSet<String>,
    /// The flag templates a flag in a file can start from.
    pub templates: BTreeMap<String, Template>,
    /// Whether every new flag must start from one (IOF-360).
    pub templates_required: bool,
    /// The plugins installed, whose attachments a flag or a template may carry, each with the
    /// attachments it declares and their schemas (IOF-403).
    pub plugins: BTreeMap<String, BTreeMap<String, serde_json::Value>>,
}

#[derive(Clone, Default)]
pub(super) struct Group {
    pub devices: BTreeSet<String>,
    pub conditions: Vec<Condition>,
    pub any: bool,
    /// The field that made the group of one of its values (IOF-366).
    pub made_by: Option<String>,
}

impl Group {
    /// Whether the group holds `device`, whose fields have the values `value` gives, as the
    /// view `group_members` has it: one lists devices or has conditions, and one with
    /// neither holds none.
    pub(super) fn holds<'v>(&self, device: &str, value: impl Fn(&str) -> Option<&'v str>) -> bool {
        let mut met = self.conditions.iter().map(|condition| {
            value(&condition.field).is_some_and(|value| condition.test.met_by(value))
        });
        match (self.conditions.is_empty(), self.any) {
            (true, _) => self.devices.contains(device),
            (false, true) => met.any(|met| met),
            (false, false) => met.all(|met| met),
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct Flag {
    pub description: String,
    pub state: String,
    pub disabled: bool,
    pub frozen: bool,
    /// Whether a device has ever declared it, which the file leaves out.
    pub declared: bool,
    pub limits: Limits,
    /// Settings by scope and its ID, which is empty for all devices.
    pub settings: BTreeMap<(String, String), String>,
    pub fields: Values,
    /// The flag template it was created from, which stays after the template changes or goes.
    pub template: Option<String>,
    /// What plugins attach to it, in the order of plugin and name (IOF-403).
    pub attachments: Vec<super::attachments::Attachment>,
}

impl State {
    pub(super) async fn read(connection: &mut AnyConnection, project: &str) -> Result<Self, Error> {
        let mut state = Self::default();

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
            "SELECT target, name, version, reported, connector, plugin, must_be_known, makes_groups, \
                    max_groups, choices \
             FROM field_definitions \
             WHERE project = $1",
        )
        .bind(project)
        .fetch_all(&mut *connection)
        .await?;
        for (
            target,
            name,
            Bit(version),
            Bit(reported),
            Bit(connector),
            Bit(plugin),
            Bit(must_be_known),
            Bit(makes_groups),
            max_groups,
            choices,
        ) in defined
        {
            let on = if target == "flag" {
                Target::Flag
            } else {
                Target::Device
            };
            let field = NewField::stored(
                on,
                name.clone(),
                version,
                reported,
                connector,
                plugin,
                must_be_known,
            )
            .marked(makes_groups, max_groups)
            .choosing(choices.as_deref().map(fields::stored_choices).transpose()?);
            state.fields.insert((on, name), field);
        }

        let groups: Vec<(String, Bit, Option<String>)> =
            sqlx::query_as("SELECT name, match_any, made_by FROM groups WHERE project = $1")
                .bind(project)
                .fetch_all(&mut *connection)
                .await?;
        let mut conditions = fields::group_conditions(connection, project).await?;
        for (name, Bit(any), made_by) in groups {
            let group = Group {
                conditions: conditions.remove(&name).unwrap_or_default(),
                any,
                made_by,
                ..Group::default()
            };
            state.groups.insert(name, group);
        }
        let listed: Vec<(String, String)> =
            sqlx::query_as("SELECT group_name, device_id FROM group_devices WHERE project = $1")
                .bind(project)
                .fetch_all(&mut *connection)
                .await?;
        for (group, device) in listed {
            if let Some(group) = state.groups.get_mut(&group) {
                group.devices.insert(device);
            }
        }

        let values: Vec<(String, String, String)> = sqlx::query_as(
            "SELECT f.device_id, f.name, f.value FROM device_fields f
             JOIN field_definitions d
                 ON d.project = f.project AND d.target = f.target AND d.name = f.name
             WHERE f.project = $1 AND d.reported = 0 AND d.connector = 0 AND d.plugin = 0",
        )
        .bind(project)
        .fetch_all(&mut *connection)
        .await?;
        for (device, name, value) in values {
            state.devices.entry(device).or_default().insert(name, value);
        }

        let found: Vec<(String, String)> =
            sqlx::query_as("SELECT name, body FROM flag_templates WHERE project = $1")
                .bind(project)
                .fetch_all(&mut *connection)
                .await?;
        for (name, body) in found {
            state.templates.insert(name, templates::parse(&body)?);
        }
        state.templates_required = templates::required(connection, project).await?;
        let installed = crate::plugins::list(connection)
            .await
            .map_err(|error| Error::Internal(error.to_string()))?;
        state.plugins = installed
            .into_iter()
            .map(|plugin| {
                let declared = plugin
                    .attachments
                    .into_iter()
                    .map(|attachment| (attachment.name().to_owned(), attachment.schema().clone()))
                    .collect();
                (plugin.name, declared)
            })
            .collect();
        for exclusion in crate::standing::list(connection, project).await? {
            state.standing.insert(exclusion.group, exclusion.why);
        }

        state.read_flags(connection, project).await?;
        state.taken = lifecycle::taken(connection, project)
            .await?
            .into_iter()
            .collect();
        Ok(state)
    }

    async fn read_flags(
        &mut self,
        connection: &mut AnyConnection,
        project: &str,
    ) -> Result<(), Error> {
        let flags: Vec<(String, String, String, Bit, Option<String>)> = sqlx::query_as(
            "SELECT name, description, state, declared, template FROM flags WHERE project = $1",
        )
        .bind(project)
        .fetch_all(&mut *connection)
        .await?;
        let mut values = fields::values(connection, project, fields::FLAG_VALUES).await?;
        let mut attached = super::attachments::of_flags(connection, project).await?;
        for (name, description, state, Bit(declared), template) in flags {
            let flag = Flag {
                template,
                description,
                state,
                declared,
                fields: values.remove(&name).unwrap_or_default(),
                attachments: attached.remove(&name).unwrap_or_default(),
                ..Flag::default()
            };
            self.flags.insert(name, flag);
        }
        let disabled: Vec<String> =
            sqlx::query_scalar("SELECT flag FROM disabled_flags WHERE project = $1")
                .bind(project)
                .fetch_all(&mut *connection)
                .await?;
        for flag in disabled {
            if let Some(flag) = self.flags.get_mut(&flag) {
                flag.disabled = true;
            }
        }
        let frozen: Vec<String> =
            sqlx::query_scalar("SELECT flag FROM frozen_flags WHERE project = $1")
                .bind(project)
                .fetch_all(&mut *connection)
                .await?;
        for flag in frozen {
            if let Some(flag) = self.flags.get_mut(&flag) {
                flag.frozen = true;
            }
        }
        let limits: Vec<StoredLimit> = sqlx::query_as(
            "SELECT flag, kind, value, range_min, range_max FROM flag_limits
             WHERE project = $1 ORDER BY id",
        )
        .bind(project)
        .fetch_all(&mut *connection)
        .await?;
        for limit in limits {
            if let Some(flag) = self.flags.get_mut(&limit.0) {
                flag.limits.add(limit);
            }
        }
        let settings: Vec<(String, String, String, String)> =
            sqlx::query_as("SELECT flag, scope, scope_id, value FROM settings WHERE project = $1")
                .bind(project)
                .fetch_all(&mut *connection)
                .await?;
        for (flag, scope, scope_id, value) in settings {
            if let Some(flag) = self.flags.get_mut(&flag) {
                flag.settings.insert((scope, scope_id), value);
            }
        }
        Ok(())
    }
}

// The file as it is written, in the order it reads best: what is defined before what uses it.

#[derive(Serialize)]
struct Written<'a> {
    version: u64,
    fields: Vec<&'a NewField>,
    groups: Vec<WrittenGroup<'a>>,
    /// After the groups they name. Left out when there is none, as in a file of a project
    /// from before them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    standing_exclusions: Vec<WrittenExclusion<'a>>,
    /// After the groups and fields a template names, before the flags that name one. Left
    /// out when there is none, as in a file of a project from before templates.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    templates: Vec<WrittenTemplate<'a>>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    templates_required: bool,
    flags: Vec<WrittenFlag<'a>>,
    devices: Vec<WrittenDevice<'a>>,
}

#[derive(Serialize)]
struct WrittenExclusion<'a> {
    group: &'a str,
    why: &'a str,
}

/// A flag template, each part left out when it gives nothing.
#[derive(Serialize)]
struct WrittenTemplate<'a> {
    name: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    description: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    limits: Option<&'a Limits>,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    owners: &'a [Party],
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    fields: &'a Values,
    #[serde(skip_serializing_if = "Option::is_none")]
    settings: Option<WrittenSettings<'a>>,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    attachments: &'a [super::attachments::Attachment],
}

#[derive(Serialize)]
struct WrittenGroup<'a> {
    name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    devices: Option<&'a BTreeSet<String>>,
    /// `match`, or `conditions` with `any`.
    #[serde(flatten)]
    conditions: Map<String, Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    made_by: Option<&'a str>,
}

#[derive(Serialize)]
struct WrittenFlag<'a> {
    name: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    description: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    template: Option<&'a str>,
    state: &'a str,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    disabled: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    frozen: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    limits: Option<&'a Limits>,
    #[serde(skip_serializing_if = "Option::is_none")]
    settings: Option<WrittenSettings<'a>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    fields: &'a Values,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    attachments: &'a [super::attachments::Attachment],
}

#[derive(Serialize)]
struct WrittenSettings<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    all_devices: Option<&'a str>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    groups: BTreeMap<&'a str, &'a str>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    devices: BTreeMap<&'a str, &'a str>,
}

#[derive(Serialize)]
struct WrittenDevice<'a> {
    id: &'a str,
    fields: &'a Values,
}

impl State {
    fn written(&self) -> Written<'_> {
        Written {
            version: VERSION,
            fields: self.fields.values().collect(),
            groups: self
                .groups
                .iter()
                .map(|(name, group)| {
                    // A group with no condition is one that lists devices, if only none.
                    let listed = group.conditions.is_empty();
                    WrittenGroup {
                        name,
                        devices: listed.then_some(&group.devices),
                        conditions: if listed {
                            Map::new()
                        } else {
                            conditions::shown(&group.conditions, group.any)
                        },
                        made_by: group.made_by.as_deref(),
                    }
                })
                .collect(),
            standing_exclusions: self
                .standing
                .iter()
                .map(|(group, why)| WrittenExclusion { group, why })
                .collect(),
            templates: self
                .templates
                .iter()
                .map(|(name, template)| {
                    let settings = &template.settings;
                    let given = settings.all_devices.is_some() || !settings.groups.is_empty();
                    WrittenTemplate {
                        name,
                        description: &template.description,
                        limits: (template.limits != Limits::default()).then_some(&template.limits),
                        owners: &template.owners,
                        fields: &template.fields,
                        settings: given.then(|| WrittenSettings {
                            all_devices: settings.all_devices.as_deref(),
                            groups: settings
                                .groups
                                .iter()
                                .map(|(group, value)| (group.as_str(), value.as_str()))
                                .collect(),
                            devices: BTreeMap::new(),
                        }),
                        attachments: &template.attachments,
                    }
                })
                .collect(),
            templates_required: self.templates_required,
            flags: self
                .flags
                .iter()
                .map(|(name, flag)| {
                    let at = |level: &str| -> BTreeMap<&str, &str> {
                        flag.settings
                            .iter()
                            .filter(|((scope, _), _)| scope == level)
                            .map(|((_, id), value)| (id.as_str(), value.as_str()))
                            .collect()
                    };
                    WrittenFlag {
                        name,
                        description: &flag.description,
                        template: flag.template.as_deref(),
                        state: &flag.state,
                        disabled: flag.disabled,
                        frozen: flag.frozen,
                        limits: (flag.limits != Limits::default()).then_some(&flag.limits),
                        settings: (!flag.settings.is_empty()).then(|| WrittenSettings {
                            all_devices: at("all").remove(""),
                            groups: at("group"),
                            devices: at("device"),
                        }),
                        fields: &flag.fields,
                        attachments: &flag.attachments,
                    }
                })
                .collect(),
            devices: self
                .devices
                .iter()
                .map(|(id, fields)| WrittenDevice { id, fields })
                .collect(),
        }
    }
}

/// Writes the project's state as a file, a value to a line, so that a refusal's line and
/// the difference between two files are easy to find.
async fn export(Routed(api): Routed<Api>, Extension(caller): Extension<Caller>) -> Answer {
    unlimited(&caller, Permission::DevicesRead)?;
    let mut transaction = api.begin().await?;
    let state = State::read(&mut transaction, &caller.project).await?;
    transaction.rollback().await?;
    let mut text = serde_json::to_string_pretty(&state.written())
        .map_err(|error| Error::Internal(format!("cannot write the state: {error}")))?;
    text.push('\n');
    Ok(([(header::CONTENT_TYPE, "application/json")], text).into_response())
}
