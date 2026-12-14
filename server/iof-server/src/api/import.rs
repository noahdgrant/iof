//! An import: a file that says what a project holds, applied in one transaction, and the
//! dry run that says what it would change (IOF-275 to IOF-277). See `design/import.md`.
//!
//! The file is read whole first (`import_file`), then compared with the project's state
//! (`export::State`), which gives the changes. Nothing is written until every change is
//! known, allowed and put to the decision hooks.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{DefaultBodyLimit, Extension, State as Routed};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{Map, Value, json};
use sqlx::{Any, Transaction};

use super::export::State;
use super::fields::{self, NewField, Target, Values};
use super::hooks::{self, Needs, Proposed, Reach};
use super::import_file::{FieldValue, File, Flag, Group, Holds, Lined, undefined};
use super::lifecycle::{self, Lifecycle};
use super::{
    Answer, Api, Error, Limits, allowed, write_flag, write_group, write_group_devices, write_kill,
    write_limits, write_setting,
};
use crate::conditions::{self, Condition, FIRMWARE_VERSION};
use crate::keys::Caller;
use crate::lined::{Refusal, Text};
use crate::roles::{self, Permission};
use iof_protocol::flag_set::flag_id;

/// The action of an import in the change log, whose detail holds the changes it made and
/// the names of the `flags` it changed.
pub(super) const LOGGED: &str = "import";

pub(super) fn routes() -> Router<Api> {
    // A fleet's file is larger than what the framework takes by itself: the server's own
    // `max_body_bytes` bounds it.
    let unbounded = DefaultBodyLimit::disable;
    Router::new()
        .route("/v1/import", post(import).layer(unbounded()))
        .route("/v1/import/preview", post(preview).layer(unbounded()))
}

type Given = Result<Bytes, BytesRejection>;

/// Says what the file would change, and changes nothing. It refuses what the import would,
/// but for a decision hook's denial, since none is asked.
async fn preview(
    Routed(api): Routed<Api>,
    Extension(caller): Extension<Caller>,
    given: Given,
) -> Answer {
    may_import(&caller)?;
    let (file, refusals) = read(given)?;
    let mut transaction = api.begin().await?;
    let plan = Plan::of(&mut transaction, &caller, &file, refusals).await?;
    transaction.rollback().await?;
    Ok(Json(plan.shown(&caller)).into_response())
}

/// Makes every change the file asks for, or none.
async fn import(
    Routed(api): Routed<Api>,
    Extension(caller): Extension<Caller>,
    given: Given,
) -> Answer {
    may_import(&caller)?;
    let (file, refusals) = read(given)?;
    let mut transaction = api.begin().await?;
    let plan = Plan::of(&mut transaction, &caller, &file, refusals).await?;
    if plan.changes.is_empty() {
        return Ok(Json(plan.shown(&caller)).into_response());
    }
    let (asked, permission) = plan.asked(&mut transaction, &caller.project).await?;
    let (mut transaction, caller) = match permission {
        None => (transaction, caller),
        Some(permission) => {
            let needs = Needs {
                permission,
                reach: Reach::Unlimited,
                flag: None,
            };
            let (mut transaction, caller) = api.decided(transaction, &caller, needs, asked).await?;
            // The hooks decided on what the file changed when they were asked.
            may_import(&caller)?;
            let now = Plan::of(&mut transaction, &caller, &file, Vec::new()).await?;
            if now.changes != plan.changes {
                return Err(Error::Conflict(
                    "the project changed while its decision hooks were deciding; try again"
                        .to_owned(),
                ));
            }
            (transaction, caller)
        }
    };
    let now = (api.clock)();
    for change in &plan.changes {
        change.make(&mut transaction, &caller, now).await?;
        // Each change to a flag is told to webhooks and plugins as if made by itself.
        let mut detail = change.detail.clone();
        if matches!(change.write, Write::Flag { .. }) {
            detail["created_at"] = json!(now);
        }
        api.tell(&mut transaction, &caller, change.action, &detail)
            .await?;
    }
    api.log(&mut transaction, &caller, LOGGED, plan.logged())
        .await?;
    transaction.commit().await?;
    Ok(Json(plan.shown(&caller)).into_response())
}

/// What an import can need. A caller with none of these could import nothing.
const CHANGES: [Permission; 7] = [
    Permission::FlagsCreate,
    Permission::FlagsDelete,
    Permission::FlagsLimits,
    Permission::FlagsSet,
    Permission::FlagsSetAll,
    Permission::FlagsKill,
    Permission::GroupsManage,
];

/// Refuses a caller that may import no file, whatever is in it (IOF-277). What the changes
/// of a file need is checked once they are known.
fn may_import(caller: &Caller) -> Result<(), Error> {
    if !CHANGES.iter().any(|needed| roles::has(caller, *needed)) {
        allowed(roles::any(caller))?;
        return allowed(roles::permission(caller, Permission::FlagsCreate));
    }
    allowed(roles::unlimited(caller))?;
    allowed(roles::every_flag(caller))
}

/// The file, and what is wrong in it. A file that is no JSON is refused at once.
fn read(given: Given) -> Result<(File, Vec<Refusal>), Error> {
    let bytes = given.map_err(|rejection| Error::BadRequest(rejection.body_text()))?;
    let text = Text::of(&bytes).map_err(refused)?;
    text.value().map_err(refused)?;
    let mut refusals = Vec::new();
    let file = File::read(&text, &mut refusals);
    Ok((file, refusals))
}

fn refused(refusal: Refusal) -> Error {
    Error::Line(StatusCode::BAD_REQUEST, refusal)
}

/// What a change needs of its caller.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Needed {
    /// What only a project's admins do, whatever their permissions (IOF-237).
    Admin,
    Permission(Permission),
}

/// What a change writes.
#[derive(Debug, Clone, PartialEq)]
enum Write {
    Field(NewField),
    Group,
    GroupDevices(Vec<String>),
    GroupMatch(Vec<Condition>, bool),
    Flag { description: String },
    Description(String),
    FlagValues(Values),
    Limits(Limits),
    Setting(&'static str, String, String),
    Kill,
    State(Lifecycle),
    DeviceValues(Values),
}

/// One change the file asks for, which a route of its own could make too.
#[derive(Debug, PartialEq)]
struct Change {
    /// The line of the file that asks for it.
    line: usize,
    /// As the change log names it.
    action: &'static str,
    /// What the change is to: a field, group, flag or device.
    subject: String,
    detail: Value,
    /// What the change replaces, when it replaces something.
    from: Option<Value>,
    needs: Needed,
    write: Write,
    /// Whether the flag is off everywhere after the import, whatever its settings say.
    stays_off: bool,
}

/// What the person who imports should know of a change, which refuses nothing.
struct Warning {
    line: usize,
    flag: String,
    message: String,
    /// The devices declaring a flag that is turned off on them, by firmware version.
    declaring: Option<BTreeMap<Option<String>, u64>>,
}

#[derive(Default)]
struct Plan {
    changes: Vec<Change>,
    warnings: Vec<Warning>,
    summary: Map<String, Value>,
}

impl Plan {
    /// What `file` changes in the caller's project. It refuses the file for the first line
    /// that is wrong, those in `refusals` included, and then for the first that asks for
    /// what the caller may not do.
    async fn of(
        transaction: &mut Transaction<'static, Any>,
        caller: &Caller,
        file: &File,
        refusals: Vec<Refusal>,
    ) -> Result<Self, Error> {
        let project = &caller.project;
        let state = State::read(transaction, project).await?;
        let retires = |flag: &Flag| {
            let asked = flag.state.as_ref().map(|state| state.value);
            asked == Some(Lifecycle::Retired)
                && state
                    .flags
                    .get(&flag.name.value)
                    .is_none_or(|flag| flag.state != lifecycle::RETIRED)
        };
        let devices = if file.flags.iter().any(retires) {
            lifecycle::declarations(transaction, project).await?
        } else {
            Vec::new()
        };
        let mut planner = Planner {
            file,
            state: &state,
            devices,
            refusals,
            plan: Self::default(),
        };
        planner.fields();
        planner.groups();
        planner.flags();
        planner.device_values();
        let Planner {
            refusals, mut plan, ..
        } = planner;
        if let Some(first) = refusals.into_iter().min_by_key(|refusal| refusal.line) {
            return Err(refused(first));
        }
        let mut by_line: Vec<&Change> = plan.changes.iter().collect();
        by_line.sort_by_key(|change| change.line);
        for change in by_line {
            let check = match change.needs {
                Needed::Admin => roles::admin(caller),
                Needed::Permission(permission) => roles::permission(caller, permission),
            };
            check.map_err(|message| {
                Error::Line(StatusCode::FORBIDDEN, Refusal::new(change.line, message))
            })?;
        }
        plan.summarise(file);
        Ok(plan)
    }

    /// Counts what the file names: what is created, what is changed and what is as it says.
    fn summarise(&mut self, file: &File) {
        type Section = fn(&Write) -> bool;
        let sections: [(&str, usize, Section); 4] = [
            ("fields", file.fields.len(), |write| {
                matches!(write, Write::Field(_))
            }),
            ("groups", file.groups.len(), |write| {
                matches!(
                    write,
                    Write::Group | Write::GroupDevices(_) | Write::GroupMatch(..)
                )
            }),
            ("flags", file.flags.len(), Write::is_to_a_flag),
            ("devices", file.devices.len(), |write| {
                matches!(write, Write::DeviceValues(_))
            }),
        ];
        for (name, named, of_section) in sections {
            let of_section = || {
                self.changes
                    .iter()
                    .filter(|change| of_section(&change.write))
            };
            let touched: BTreeSet<&str> =
                of_section().map(|change| change.subject.as_str()).collect();
            let created = of_section()
                .filter(|change| {
                    matches!(
                        change.write,
                        Write::Field(_) | Write::Group | Write::Flag { .. }
                    )
                })
                .count();
            let count = json!({
                "created": created,
                "changed": touched.len() - created,
                "unchanged": named - touched.len(),
            });
            self.summary.insert(name.to_owned(), count);
        }
    }

    /// The changes to put to the decision hooks, and what the first of them needs.
    async fn asked(
        &self,
        transaction: &mut Transaction<'static, Any>,
        project: &str,
    ) -> Result<(Vec<Proposed>, Option<Permission>), Error> {
        let mut asked = Vec::new();
        let mut permission = None;
        for change in self.changes.iter().filter(|change| !change.stays_off) {
            let flag = change.subject.as_str();
            let does = match &change.write {
                Write::Setting(scope, id, value) => {
                    let target = (*scope, id.as_str());
                    hooks::setting_change(transaction, project, flag, target, Some(value)).await?
                }
                Write::Limits(limits) => {
                    hooks::limits_change(transaction, project, flag, limits).await?
                }
                _ => continue,
            };
            let proposed = Proposed::new(flag, change.action, change.detail.clone(), does)
                .on_line(change.line);
            if !proposed.can_turn_on() {
                continue;
            }
            if let (None, Needed::Permission(needed)) = (permission, change.needs) {
                permission = Some(needed);
            }
            asked.push(proposed);
        }
        Ok((asked, permission))
    }

    /// The plan as the route answers it. A caller that may not read devices is told what
    /// the file says of devices and groups, and not what the project holds.
    fn shown(&self, caller: &Caller) -> Value {
        let reads = roles::has(caller, Permission::DevicesRead);
        let changes: Vec<Value> = self
            .changes
            .iter()
            .map(|change| {
                let mut shown = change.shown(reads);
                shown["line"] = json!(change.line);
                shown
            })
            .collect();
        let warnings: Vec<Value> = self
            .warnings
            .iter()
            .map(|warning| {
                let mut shown = json!({
                    "line": warning.line,
                    "flag": warning.flag,
                    "message": warning.message,
                });
                if let Some(versions) = &warning.declaring {
                    let listed: Vec<Value> = versions
                        .iter()
                        .map(|(version, devices)| {
                            json!({"firmware_version": version, "devices": devices})
                        })
                        .collect();
                    shown["devices"] = json!(versions.values().sum::<u64>());
                    shown["versions"] = json!(listed);
                }
                shown
            })
            .collect();
        json!({"summary": self.summary, "changes": changes, "warnings": warnings})
    }

    /// The change log's detail of the import.
    fn logged(&self) -> Value {
        let flags: BTreeSet<&str> = self
            .changes
            .iter()
            .filter(|change| change.write.is_to_a_flag())
            .map(|change| change.subject.as_str())
            .collect();
        let changes: Vec<Value> = self
            .changes
            .iter()
            .map(|change| change.shown(true))
            .collect();
        json!({"flags": flags, "changes": changes})
    }
}

/// Leaves in the logged `detail` of an import only what it changed of `flag`.
pub(super) fn only_of(detail: &mut Value, flag: &str) {
    if let Some(flags) = detail["flags"].as_array_mut() {
        flags.retain(|name| name == flag);
    }
    if let Some(changes) = detail["changes"].as_array_mut() {
        changes.retain(|change| change["flag"] == flag);
    }
}

impl Write {
    fn is_to_a_flag(&self) -> bool {
        matches!(
            self,
            Write::Flag { .. }
                | Write::Description(_)
                | Write::FlagValues(_)
                | Write::Limits(_)
                | Write::Setting(..)
                | Write::Kill
                | Write::State(_)
        )
    }

    /// Whether what it replaces is for a caller that may read devices.
    fn is_of_devices(&self) -> bool {
        matches!(
            self,
            Write::GroupDevices(_)
                | Write::GroupMatch(..)
                | Write::DeviceValues(_)
                | Write::Setting("device", ..)
        )
    }
}

impl Change {
    fn shown(&self, reads: bool) -> Value {
        let mut shown = self.detail.clone();
        shown["action"] = json!(self.action);
        if reads || !self.write.is_of_devices() {
            if let Some(from) = &self.from {
                shown["from"] = from.clone();
            }
        } else if let Some(shown) = shown.as_object_mut() {
            shown.remove("removed");
        }
        shown
    }

    async fn make(
        &self,
        transaction: &mut Transaction<'static, Any>,
        caller: &Caller,
        now: i64,
    ) -> Result<(), Error> {
        let project = caller.project.as_str();
        let subject = self.subject.as_str();
        match &self.write {
            Write::Field(field) => field.write(transaction, project, now).await,
            Write::Group => write_group(transaction, project, subject, now).await,
            Write::GroupDevices(devices) => {
                write_group_devices(transaction, project, subject, devices).await
            }
            Write::GroupMatch(conditions, any) => {
                fields::write_match(transaction, project, subject, conditions, *any).await
            }
            Write::Flag { description } => {
                write_flag(transaction, caller, subject, description, now).await
            }
            Write::Description(description) => {
                sqlx::query("UPDATE flags SET description = $1 WHERE project = $2 AND name = $3")
                    .bind(description)
                    .bind(project)
                    .bind(subject)
                    .execute(&mut **transaction)
                    .await?;
                Ok(())
            }
            Write::FlagValues(values) => {
                fields::write_flag_values(transaction, project, subject, values).await
            }
            Write::Limits(limits) => write_limits(transaction, project, subject, limits).await,
            Write::Setting(scope, id, value) => {
                write_setting(transaction, project, subject, (scope, id), Some(value)).await
            }
            Write::Kill => write_kill(transaction, caller, subject, now).await,
            Write::State(state) => {
                lifecycle::write_state(transaction, project, subject, state.as_str(), now).await
            }
            Write::DeviceValues(values) => {
                fields::write_device_values(transaction, project, subject, values, now).await
            }
        }
    }
}

/// Compares a file with a project's state. The changes come in the order they are made:
/// what is defined before what uses it, and a flag's state last, since a flag that is
/// retired takes no change.
struct Planner<'a> {
    file: &'a File,
    state: &'a State,
    /// What devices declare, read only for a file that retires a flag.
    devices: Vec<lifecycle::Declaration>,
    refusals: Vec<Refusal>,
    plan: Plan,
}

impl Planner<'_> {
    fn refuse(&mut self, line: usize, message: impl Into<String>) {
        self.refusals.push(Refusal::new(line, message));
    }

    fn change(
        &mut self,
        line: usize,
        subject: &str,
        needs: Needed,
        (action, detail, from): (&'static str, Value, Option<Value>),
        write: Write,
    ) {
        self.plan.changes.push(Change {
            line,
            action,
            subject: subject.to_owned(),
            detail,
            from,
            needs,
            write,
            stays_off: false,
        });
    }

    /// The field's definition, in the file or in the project.
    fn defined(&self, on: Target, name: &str) -> Option<&NewField> {
        self.file
            .fields
            .iter()
            .map(|field| &field.value)
            .find(|field| field.on == on && field.name == name)
            .or_else(|| self.state.fields.get(&(on, name.to_owned())))
    }

    fn fields(&mut self) {
        for Lined { line, value: field } in &self.file.fields {
            let key = (field.on, field.name.clone());
            match self.state.fields.get(&key) {
                None => {
                    // Device and flag fields are named apart.
                    let subject = format!("{} {}", field.on.as_str(), field.name);
                    let does = ("create_field", json!(field), None);
                    let write = Write::Field(field.clone());
                    self.change(*line, &subject, Needed::Admin, does, write);
                }
                Some(defined) if defined != field => {
                    let message = format!(
                        "the {} field \"{}\" is defined already, and its version and reported \
                         marks never change",
                        field.on.as_str(),
                        field.name
                    );
                    self.refuse(*line, message);
                }
                Some(_) => {}
            }
        }
    }

    fn groups(&mut self) {
        const NEEDS: Needed = Needed::Permission(Permission::GroupsManage);
        let nothing = super::export::Group::default();
        for Group { name, holds } in &self.file.groups {
            let stored = self.state.groups.get(&name.value);
            let group = name.value.as_str();
            if stored.is_none() {
                let does = ("create_group", json!({"group": group}), None);
                self.change(name.line, group, NEEDS, does, Write::Group);
            }
            let stored = stored.unwrap_or(&nothing);
            let Some(Lined { line, value }) = holds else {
                continue;
            };
            let none = BTreeSet::new();
            let (devices, conditions, any) = match value {
                Holds::Devices(devices) => (devices, Vec::new(), false),
                Holds::Match { conditions, any } => {
                    for condition in conditions {
                        self.fits(condition);
                    }
                    let conditions = conditions.iter().map(|c| c.value.clone()).collect();
                    (&none, conditions, *any)
                }
            };
            // A group lists devices or has conditions, so one goes as the other comes.
            // Neither a match nor a list of conditions means anything by its order.
            let same = conditions.len() == stored.conditions.len()
                && conditions.iter().all(|c| stored.conditions.contains(c))
                && stored.conditions.iter().all(|c| conditions.contains(c));
            if !same || any != stored.any {
                let mut detail = conditions::shown(&conditions, any);
                detail.insert("group".to_owned(), json!(group));
                let from = (!stored.conditions.is_empty())
                    .then(|| Value::Object(conditions::shown(&stored.conditions, stored.any)));
                let does = ("set_group_match", Value::Object(detail), from);
                self.change(
                    *line,
                    group,
                    NEEDS,
                    does,
                    Write::GroupMatch(conditions, any),
                );
            }
            if *devices != stored.devices {
                let added: Vec<&String> = devices.difference(&stored.devices).collect();
                let removed: Vec<&String> = stored.devices.difference(devices).collect();
                let detail = json!({"group": group, "added": added, "removed": removed});
                let devices = devices.iter().cloned().collect();
                let does = ("set_group_devices", detail, None);
                self.change(*line, group, NEEDS, does, Write::GroupDevices(devices));
            }
        }
    }

    /// Refuses a condition on a field no one defines, and a comparison of versions of one
    /// that is not marked as a version.
    fn fits(&mut self, Lined { line, value }: &Lined<Condition>) {
        if value.field == FIRMWARE_VERSION {
            return;
        }
        let message = match self.defined(Target::Device, &value.field) {
            None => undefined(Target::Device, &value.field),
            Some(field) if value.compares_versions() && !field.version => {
                format!("the field \"{}\" is not marked as a version", value.field)
            }
            Some(_) => return,
        };
        self.refuse(*line, message);
    }

    fn flags(&mut self) {
        let mut identifiers: HashMap<_, String> = self
            .state
            .flags
            .keys()
            .map(|name| (flag_id(name), name.clone()))
            .collect();
        let groups: BTreeSet<&str> = self
            .state
            .groups
            .keys()
            .chain(self.file.groups.iter().map(|group| &group.name.value))
            .map(String::as_str)
            .collect();
        for flag in &self.file.flags {
            let name = &flag.name;
            let other = identifiers
                .entry(flag_id(&name.value))
                .or_insert_with(|| name.value.clone())
                .clone();
            if other != name.value {
                // A set could not tell the two apart (IOF-253).
                let message = format!(
                    "the flags \"{other}\" and \"{}\" have one identifier: choose another name",
                    name.value
                );
                self.refuse(name.line, message);
                continue;
            }
            self.flag(flag, &groups);
        }
    }

    fn flag(&mut self, flag: &Flag, groups: &BTreeSet<&str>) {
        let needs = Needed::Permission;
        let name = flag.name.value.as_str();
        let first = self.plan.changes.len();
        let description = flag.description.as_ref();
        let new = super::export::Flag {
            description: description.map_or(String::new(), |given| given.value.clone()),
            state: Lifecycle::Active.as_str().to_owned(),
            ..Default::default()
        };
        let stored = self.state.flags.get(name);
        if stored.is_none() {
            let description = new.description.clone();
            let detail = json!({"flag": name, "name": name, "description": description});
            let write = Write::Flag { description };
            let does = ("create_flag", detail, None);
            let line = flag.name.line;
            self.change(line, name, needs(Permission::FlagsCreate), does, write);
        }
        let stored = stored.unwrap_or(&new);

        if let Some(Lined { line, value }) = description
            && *value != stored.description
        {
            let detail = json!({"flag": name, "description": value});
            let does = ("set_description", detail, Some(json!(stored.description)));
            let write = Write::Description(value.clone());
            self.change(*line, name, needs(Permission::FlagsCreate), does, write);
        }
        if let Some((line, values, from)) =
            self.values(Target::Flag, &flag.fields, Some(&stored.fields))
        {
            let detail = json!({"flag": name, "fields": values});
            let does = ("set_flag_fields", detail, Some(json!(from)));
            let write = Write::FlagValues(values);
            self.change(line, name, needs(Permission::FlagsCreate), does, write);
        }

        let unfrozen = self.plan.changes.len();
        if let Some(Lined { line, value }) = &flag.limits
            && *value != stored.limits
        {
            let limits =
                |limits: &Limits| json!({"firmware": limits.firmware, "hardware": limits.hardware});
            let mut detail = limits(value);
            detail["flag"] = json!(name);
            let does = ("set_limits", detail, Some(limits(&stored.limits)));
            let write = Write::Limits(value.clone());
            self.change(*line, name, needs(Permission::FlagsLimits), does, write);
        }
        for Lined { line, value } in &flag.settings {
            let scope = value.scope;
            if scope == "group" && !groups.contains(value.scope_id.as_str()) {
                let message = format!(
                    "no group is named \"{}\", in the project or in the file",
                    value.scope_id
                );
                self.refuse(*line, message);
                continue;
            }
            let was = stored
                .settings
                .get(&(scope.to_owned(), value.scope_id.clone()));
            if was == Some(&value.value) {
                continue;
            }
            let mut detail = json!({"flag": name, "scope": scope, "value": value.value});
            let permission = if scope == "all" {
                Permission::FlagsSetAll
            } else {
                detail[scope] = json!(value.scope_id);
                Permission::FlagsSet
            };
            let from = was.map_or("unset", String::as_str);
            let does = ("set_setting", detail, Some(json!(from)));
            let write = Write::Setting(scope, value.scope_id.clone(), value.value.clone());
            self.change(*line, name, needs(permission), does, write);
        }
        if let Some(line) = flag.killed
            && !stored.killed
        {
            let does = ("kill", json!({"flag": name}), None);
            self.change(line, name, needs(Permission::FlagsKill), does, Write::Kill);
        }
        if stored.killed && flag.killed.is_none() {
            self.plan.warnings.push(Warning {
                line: flag.name.line,
                flag: name.to_owned(),
                message: format!(
                    "the flag \"{name}\" is killed and stays killed: an import lifts no kill"
                ),
                declaring: None,
            });
        }
        if let Some(Lined { line, value }) = &flag.state
            && value.as_str() != stored.state
        {
            self.state(*line, name, &stored.state, *value);
        }
        if stored.state == lifecycle::RETIRED {
            let refused: Vec<usize> = self.plan.changes[unfrozen..]
                .iter()
                .map(|change| change.line)
                .collect();
            for line in refused {
                self.refuse(line, lifecycle::unchangeable(name));
            }
        }
        let ends = flag.state.as_ref().map(|state| state.value);
        if ends == Some(Lifecycle::Retired) {
            for change in &mut self.plan.changes[first..] {
                change.stays_off = true;
            }
        }
    }

    /// Moves a flag to a state. Retiring one that devices declare turns it off on them,
    /// which is warned of and not refused (IOF-276).
    fn state(&mut self, line: usize, name: &str, from: &str, to: Lifecycle) {
        let mut detail = json!({"flag": name, "state": to.as_str(), "from": from});
        if to == Lifecycle::Retired {
            let versions = lifecycle::versions_declaring(&self.devices, name);
            let devices: u64 = versions.values().sum();
            detail["forced"] = json!(devices > 0);
            detail["devices"] = json!(devices);
            if devices > 0 {
                self.plan.warnings.push(Warning {
                    line,
                    flag: name.to_owned(),
                    message: format!(
                        "{}, and retiring it turns it off on them",
                        lifecycle::who_declares(name, &versions)
                    ),
                    declaring: Some(versions),
                });
            }
        }
        let needs = Needed::Permission(Permission::FlagsDelete);
        self.change(
            line,
            name,
            needs,
            ("set_state", detail, None),
            Write::State(to),
        );
    }

    fn device_values(&mut self) {
        for device in &self.file.devices {
            let id = device.id.value.as_str();
            let stored = self.state.devices.get(id);
            let Some((line, values, from)) = self.values(Target::Device, &device.fields, stored)
            else {
                continue;
            };
            let detail = json!({"device": id, "fields": values});
            let does = ("set_device_fields", detail, Some(json!(from)));
            let needs = Needed::Permission(Permission::GroupsManage);
            self.change(line, id, needs, does, Write::DeviceValues(values));
        }
    }

    /// Those of the `given` values that differ from the `stored` ones, with the line of the
    /// first and the values they replace.
    fn values(
        &mut self,
        on: Target,
        given: &[FieldValue],
        stored: Option<&Values>,
    ) -> Option<(usize, Values, Values)> {
        let mut first = None;
        let mut values = Values::new();
        let mut from = Values::new();
        for FieldValue { line, name, value } in given {
            match self.defined(on, name) {
                None => {
                    self.refuse(*line, undefined(on, name));
                    continue;
                }
                Some(field) if field.reported => {
                    let message = format!(
                        "the device field \"{name}\" is reported by devices, so no operator sets it"
                    );
                    self.refuse(*line, message);
                    continue;
                }
                Some(_) => {}
            }
            let was = stored.and_then(|stored| stored.get(name));
            if was == Some(value) {
                continue;
            }
            first.get_or_insert(*line);
            from.extend(was.map(|was| (name.clone(), was.clone())));
            values.insert(name.clone(), value.clone());
        }
        Some((first?, values, from))
    }
}
