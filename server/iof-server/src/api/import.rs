//! An import: a file that says what a project holds, applied in one transaction, and the
//! dry run that says what it would change (IOF-275 to IOF-277). See `design/import.md`.
//!
//! The file is read whole first (`import_file`), then compared with the project's state
//! (`export::State`), which gives the changes. Nothing is written until every change is
//! known, allowed and put to the decision hooks.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::rejection::{BytesRejection, QueryRejection};
use axum::extract::{DefaultBodyLimit, Extension, Query, State as Routed};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use sqlx::{Any, AnyConnection, Transaction};
use tokio::time::Instant;

use super::export::{self, State};
use super::fields::{self, NewField, Target, Values};
use super::freeze::takes_freeze;
use super::hooks::{self, Needs, Proposed, Reach};
use super::import_file::{FieldValue, File, Flag, Group, Holds, Lined, undefined};
use super::lifecycle::{self, Lifecycle, Moved, Takes};
use super::moves::{Effect, Fleet};
use super::{
    Answer, Api, Arrived, Error, Limits, allowed, write_disabled, write_flag, write_group,
    write_group_devices, write_limits, write_settings,
};
use crate::conditions::{self, Condition, FIRMWARE_VERSION};
use crate::keys::Caller;
use crate::lined::{Refusal, Text};
use crate::resolve::{self, Outcome};
use crate::roles::{self, Permission};
use crate::{decision_hooks, freezes, webhooks};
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

/// What of the project a file is compared with.
struct View {
    state: State,
    /// What closing or reopening does, of each flag the file closes or reopens.
    moved: HashMap<String, Effect>,
    /// The groups of each device the file has a setting for.
    groups: HashMap<String, Vec<String>>,
}

impl View {
    async fn read(
        connection: &mut AnyConnection,
        project: &str,
        file: &File,
    ) -> Result<Self, Error> {
        let state = State::read(connection, project).await?;
        let moved = Self::moved(connection, project, file, &state).await?;
        let settings = file.flags.iter().flat_map(|flag| &flag.settings);
        let set: BTreeSet<&str> = settings
            .filter(|setting| setting.value.scope == "device")
            .map(|setting| setting.value.scope_id.as_str())
            .collect();
        let mut groups: HashMap<String, Vec<String>> = HashMap::new();
        if !set.is_empty() {
            let members: Vec<(String, String)> = sqlx::query_as(
                "SELECT device_id, group_name FROM group_members
                 WHERE project = $1 AND device_id IN (SELECT value FROM json_each($2))",
            )
            .bind(project)
            .bind(json!(set).to_string())
            .fetch_all(&mut *connection)
            .await?;
            for (device, group) in members {
                groups.entry(device).or_default().push(group);
            }
        }
        Ok(Self {
            state,
            moved,
            groups,
        })
    }

    /// Counts what closing and reopening does, with the flag's settings, limits and whether
    /// it is disabled as the file leaves them, and its groups' devices as they are now.
    async fn moved(
        connection: &mut AnyConnection,
        project: &str,
        file: &File,
        state: &State,
    ) -> Result<HashMap<String, Effect>, Error> {
        let moves: Vec<(&str, Option<&export::Flag>, export::Flag)> = file
            .flags
            .iter()
            .filter_map(|flag| {
                let name = flag.name.value.as_str();
                let stored = state.flags.get(name);
                let from = stored.map_or(Lifecycle::Active.as_str(), |flag| &flag.state);
                let to = flag.state.as_ref()?.value;
                (to.as_str() != from).then(|| (name, stored, left(flag, stored, to)))
            })
            .collect();
        if moves.is_empty() {
            return Ok(HashMap::new());
        }
        let flags: Vec<(&str, Vec<&export::Flag>)> = moves
            .iter()
            .map(|(name, before, after)| (*name, before.iter().copied().chain([after]).collect()))
            .collect();
        let fleet = Fleet::read(connection, project, &flags).await?;
        Ok(moves
            .iter()
            .map(|(name, before, after)| {
                let effect = fleet.moved(name, *before, Some(after));
                ((*name).to_owned(), effect)
            })
            .collect())
    }
}

/// The flag as `file` leaves it, in the state `to`, as far as that decides what devices run.
fn left(file: &Flag, stored: Option<&export::Flag>, to: Lifecycle) -> export::Flag {
    let mut flag = stored.cloned().unwrap_or_default();
    flag.state = to.as_str().to_owned();
    flag.disabled |= file.disabled.is_some();
    flag.frozen = to == Lifecycle::Active && (flag.frozen || file.frozen.is_some());
    if let Some(limits) = &file.limits {
        flag.limits = limits.value.clone();
    }
    for setting in &file.settings {
        let setting = &setting.value;
        let target = (setting.scope.to_owned(), setting.scope_id.clone());
        flag.settings.insert(target, setting.value.clone());
    }
    flag
}

/// What `file` would change now. The project is read beside check-ins, so nobody waits
/// while a large file is compared, and it can change as soon as this is answered.
async fn compared(
    api: &Api,
    caller: &Caller,
    file: &Arc<File>,
    refusals: Vec<Refusal>,
) -> Result<Plan, Error> {
    let (caller, file) = (caller.clone(), file.clone());
    api.plugins
        .snapshots()
        .read(async move |transaction| {
            let view = View::read(transaction, &caller.project, &file).await?;
            Plan::of(&view, &caller, &file, refusals)
        })
        .await
}

/// Says what the file would change, and changes nothing. It refuses what the import would,
/// but for a decision hook's denial, since none is asked.
async fn preview(
    Routed(api): Routed<Api>,
    Extension(caller): Extension<Caller>,
    given: Given,
) -> Answer {
    may_import(&caller)?;
    let (file, refusals) = read(given)?;
    may_tell(&caller, &file, &refusals)?;
    let plan = compared(&api, &caller, &Arc::new(file), refusals).await?;
    Ok(Json(plan.shown()).into_response())
}

/// What an import is held to.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Held {
    /// The digest of the dry run that was confirmed.
    expected: Option<String>,
}

/// Makes every change the file asks for, or none.
///
/// The file is compared twice. The first time says what is wrong, whether it is what a
/// person confirmed and what to ask the decision hooks, and holds nobody up. The project can
/// change meanwhile, by a change or by a check-in, so only the second, in the transaction
/// that writes, says what is changed. It must do all the first did and nothing else.
async fn import(
    Routed(api): Routed<Api>,
    Extension(caller): Extension<Caller>,
    Extension(Arrived(arrived)): Extension<Arrived>,
    held: Result<Query<Held>, QueryRejection>,
    given: Given,
) -> Answer {
    let begun = Instant::now();
    let Query(held) = held.map_err(|rejection| Error::BadRequest(rejection.body_text()))?;
    may_import(&caller)?;
    let (file, refusals) = read(given)?;
    may_tell(&caller, &file, &refusals)?;
    let file = Arc::new(file);
    let before = compared(&api, &caller, &file, refusals).await?;
    if held
        .expected
        .is_some_and(|expected| expected != before.digest)
    {
        return Err(Error::Conflict(
            "the project or the file has changed since the dry run, so the import would not do \
             what it showed; nothing was changed: run it again"
                .to_owned(),
        ));
    }
    if before.changes.is_empty() {
        return Ok(Json(before.shown()).into_response());
    }
    let (asked, permissions) = before.asked();
    let transaction = api.begin().await?;
    let (mut transaction, caller) = match permissions {
        None => (transaction, caller),
        Some(permissions) => {
            let needs = Needs {
                permissions,
                reach: Reach::Unlimited,
                flag: None,
            };
            // What is left once the hooks have decided is for comparing again and writing.
            let until = api
                .hooks
                .request_timeout
                .map(|whole| arrived + whole.saturating_sub(2 * begun.elapsed()));
            api.decided_by(transaction, &caller, needs, asked, until)
                .await?
        }
    };
    let caller = api.current(&mut transaction, &caller).await?;
    may_import(&caller)?;
    may_tell(&caller, &file, &[])?;
    let view = View::read(&mut transaction, &caller.project, &file).await?;
    let plan = Plan::of(&view, &caller, &file, Vec::new())?;
    // The hooks were asked, and the person who imports confirmed, what `before` does.
    if plan.digest != before.digest {
        return Err(Error::Conflict(
            "the project changed while the file was compared with it, so the import would \
             do something else; nothing was changed: try again"
                .to_owned(),
        ));
    }
    plan.make(&mut transaction, &api, &caller).await?;
    api.log(&mut transaction, &caller, LOGGED, plan.logged())
        .await?;
    transaction.commit().await?;
    api.clear_freezes();
    Ok(Json(plan.shown()).into_response())
}

/// What an import can need. A caller with none of these could import nothing.
const CHANGES: [Permission; 7] = [
    Permission::FlagsCreate,
    Permission::FlagsClose,
    Permission::FlagsLimits,
    Permission::FlagsSet,
    Permission::FlagsSetAll,
    Permission::FlagsDisable,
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

/// Refuses a file that says what a group holds, a value of a device or a device's setting
/// to a caller that may not read devices. Whether such a line changes anything, or is
/// refused for what the project holds, tells what it holds, so this comes before the file
/// is compared.
fn may_tell(caller: &Caller, file: &File, refusals: &[Refusal]) -> Result<(), Error> {
    let Some(line) = file.of_devices() else {
        return Ok(());
    };
    roles::permission(caller, Permission::DevicesRead).map_err(|message| {
        let wrong = first_of(refusals).map(refused);
        wrong.unwrap_or_else(|| forbidden(line, message))
    })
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

fn forbidden(line: usize, message: String) -> Error {
    Error::Line(StatusCode::FORBIDDEN, Refusal::new(line, message))
}

fn first_of(refusals: &[Refusal]) -> Option<Refusal> {
    refusals.iter().min_by_key(|refusal| refusal.line).cloned()
}

/// What a change needs of its caller.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Needed {
    /// What only a project's admins do, whatever their permissions (IOF-237).
    Admin,
    /// Every one of them.
    Permissions(&'static [Permission]),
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
    Disable,
    Freeze,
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
    /// What a setting or limits do to the devices they are for, given what those have now.
    does: Option<decision_hooks::Change>,
}

/// What the person who imports should know of a change, which refuses nothing.
struct Warning {
    line: usize,
    flag: String,
    message: String,
    /// What closing or reopening the flag does.
    effect: Option<Effect>,
}

#[derive(Default)]
struct Plan {
    changes: Vec<Change>,
    warnings: Vec<Warning>,
    summary: Map<String, Value>,
    /// What the plan tells and what its changes do, whatever the lines that ask for them:
    /// the same for two plans that do the same.
    digest: String,
    /// Whether the answer tells what the changes do to devices: the caller may read them.
    sees_devices: bool,
}

impl Plan {
    /// What `file` changes in the caller's project. It refuses the file for the first line
    /// that is wrong, those in `refusals` included, and then for the first that asks for
    /// what the caller may not do.
    fn of(
        view: &View,
        caller: &Caller,
        file: &File,
        refusals: Vec<Refusal>,
    ) -> Result<Self, Error> {
        let mut planner = Planner {
            file,
            state: &view.state,
            moved: &view.moved,
            contradicted: BTreeSet::new(),
            refusals,
            plan: Self {
                sees_devices: roles::has(caller, Permission::DevicesRead),
                ..Self::default()
            },
        };
        planner.fields();
        planner.groups();
        planner.flags();
        planner.device_values();
        let Planner {
            refusals, mut plan, ..
        } = planner;
        if let Some(first) = first_of(&refusals) {
            return Err(refused(first));
        }
        plan.allowed(caller)?;
        plan.summarise(file);
        for change in &mut plan.changes {
            change.does = change.effect(view);
        }
        plan.digest = plan.digested();
        Ok(plan)
    }

    /// Refuses a caller that may not make every change, for the first by line it may not.
    fn allowed(&self, caller: &Caller) -> Result<(), Error> {
        let refused = self.changes.iter().filter_map(|change| {
            let check = match change.needs {
                Needed::Admin => roles::admin(caller),
                Needed::Permissions(permissions) => permissions
                    .iter()
                    .try_for_each(|permission| roles::permission(caller, *permission)),
            };
            Some((change.line, check.err()?))
        });
        match refused.min_by_key(|(line, _)| *line) {
            Some((line, message)) => Err(forbidden(line, message)),
            None => Ok(()),
        }
    }

    /// Hashes all that a person is told of the plan but the lines and what moves with each
    /// check-in, and what the devices a setting is for have now. With that gone, a setting
    /// that turned nothing on could come to turn a flag on.
    fn digested(&self) -> String {
        let changes = self.changes.iter().map(|change| {
            let mut told = change.shown();
            // How many devices declare a flag that is closed moves as they check in. What
            // that does is in the warning.
            if let (Write::State(_), Some(told)) = (&change.write, told.as_object_mut()) {
                told.remove("devices");
            }
            if let Some(decision_hooks::Change::Set {
                current, beneath, ..
            }) = &change.does
            {
                told["before"] = json!(current.unwrap_or(*beneath));
            }
            told.to_string()
        });
        let warnings = self.warnings.iter().map(|warning| {
            // The counts of a move change with each check-in, and so does the message, which
            // holds them. Whether it turns the flag on or off for any device is told.
            let does = match &warning.effect {
                None => json!(warning.message),
                Some(effect) => json!([
                    effect.turns_on > 0,
                    effect.turns_off > 0,
                    effect.reverted > 0,
                    effect.declaring > 0,
                ]),
            };
            json!({"flag": warning.flag, "does": does}).to_string()
        });
        let mut told: Vec<String> = changes.chain(warnings).collect();
        told.sort_unstable();
        told.push(json!(self.summary).to_string());
        // Each is one line, since JSON escapes a line break.
        hex::encode(Sha256::digest(told.join("\n")))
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
    fn asked(&self) -> (Vec<Proposed>, Option<&'static [Permission]>) {
        let mut asked = Vec::new();
        let mut permissions = None;
        for change in self.changes.iter().filter(|change| !change.stays_off) {
            let Some(does) = change.does.as_ref().filter(|does| does.can_turn_on()) else {
                continue;
            };
            if let (None, Needed::Permissions(needed)) = (permissions, change.needs) {
                permissions = Some(needed);
            }
            let (flag, detail) = (change.subject.as_str(), change.detail.clone());
            let proposed = Proposed::new(flag, change.action, detail, does.clone());
            asked.push(proposed.on_line(change.line));
        }
        (asked, permissions)
    }

    /// Makes the changes and tells of them. What there can be a fleet of is written in one
    /// statement: the settings once their flags and groups are there, and the devices'
    /// values once their fields are.
    async fn make(
        &self,
        transaction: &mut Transaction<'static, Any>,
        api: &Api,
        caller: &Caller,
    ) -> Result<(), Error> {
        let now = (api.clock)();
        let mut settings = Vec::new();
        let mut values = Vec::new();
        for change in &self.changes {
            let subject = change.subject.as_str();
            match &change.write {
                Write::Setting(scope, id, value) => {
                    settings.push((subject, *scope, id.as_str(), value.as_str()));
                }
                Write::DeviceValues(given) => values.push((subject, given)),
                _ => change.make(transaction, caller, now).await?,
            }
        }
        if !settings.is_empty() {
            write_settings(transaction, &caller.project, &settings).await?;
        }
        if !values.is_empty() {
            fields::write_device_values(transaction, &caller.project, &values, now).await?;
        }
        self.tell(transaction, caller, now).await
    }

    /// Queues the event of each change to a flag, as if it was made by itself.
    async fn tell(
        &self,
        transaction: &mut Transaction<'static, Any>,
        caller: &Caller,
        now: i64,
    ) -> Result<(), Error> {
        if !webhooks::listened(transaction, &caller.project).await? {
            return Ok(());
        }
        let by_kind = caller.holder.as_str();
        let events: Vec<(&str, Value)> = self
            .changes
            .iter()
            .filter_map(|change| {
                let mut detail = change.detail.clone();
                if matches!(change.write, Write::Flag { .. }) {
                    detail["created_at"] = json!(now);
                }
                webhooks::of_change(change.action, &detail, &caller.name, by_kind)
            })
            .collect();
        webhooks::emit_all(transaction, &caller.project, &events, now).await?;
        Ok(())
    }

    /// The plan as the route answers it.
    fn shown(&self) -> Value {
        let changes: Vec<Value> = self
            .changes
            .iter()
            .map(|change| {
                let mut shown = change.shown();
                shown["line"] = json!(change.line);
                // How many declare a flag that is closed or reopened.
                if let (false, Some(told)) = (self.sees_devices, shown.as_object_mut())
                    && change.action == "set_state"
                {
                    told.remove("devices");
                }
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
                if let Some(effect) = &warning.effect {
                    shown["effect"] = json!(effect);
                }
                shown
            })
            .collect();
        json!({
            "summary": self.summary,
            "changes": changes,
            "warnings": warnings,
            "digest": self.digest,
        })
    }

    /// The change log's detail of the import.
    fn logged(&self) -> Value {
        let flags: BTreeSet<&str> = self
            .changes
            .iter()
            .filter(|change| change.write.is_to_a_flag())
            .map(|change| change.subject.as_str())
            .collect();
        let changes: Vec<Value> = self.changes.iter().map(Change::shown).collect();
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
                | Write::Disable
                | Write::Freeze
                | Write::State(_)
        )
    }
}

impl Change {
    /// What a setting, limits or a move do to the devices they are for, and `None` for any
    /// other change.
    fn effect(&self, view: &View) -> Option<decision_hooks::Change> {
        let unmade = super::export::Flag::default();
        let flag = self.subject.as_str();
        let stored = view.state.flags.get(flag).unwrap_or(&unmade);
        let setting = |scope: &str, id: &str| -> Option<&String> {
            stored.settings.get(&(scope.to_owned(), id.to_owned()))
        };
        match &self.write {
            Write::Setting(scope, id, value) => {
                let all = setting("all", "").map(String::as_str);
                let beneath = match *scope {
                    "device" => {
                        let groups = view.groups.get(id).into_iter().flatten();
                        let groups: Vec<String> = groups
                            .filter_map(|group| setting("group", group).cloned())
                            .collect();
                        hooks::taken(flag, id, &groups, all)
                    }
                    "group" => all.map_or(0, decision_hooks::share),
                    _ => 0,
                };
                Some(decision_hooks::Change::Set {
                    current: setting(scope, id).map(|value| decision_hooks::share(value)),
                    new: decision_hooks::share(value),
                    beneath,
                })
            }
            Write::Limits(limits) => Some(hooks::limits_replaced(&stored.limits, limits)),
            Write::State(Lifecycle::Kept) => Some(decision_hooks::Change::Move),
            Write::State(Lifecycle::Active) => (resolve::closed(&stored.state)
                == Some(Outcome::Dropped))
            .then_some(decision_hooks::Change::Move),
            _ => None,
        }
    }

    fn shown(&self) -> Value {
        let mut shown = self.detail.clone();
        shown["action"] = json!(self.action);
        if let Some(from) = &self.from {
            shown["from"] = from.clone();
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
            Write::Disable => write_disabled(transaction, caller, subject, now).await,
            Write::Freeze => {
                let by = (caller.name.as_str(), now);
                Ok(freezes::at_once(transaction, project, subject, by).await?)
            }
            Write::State(state) => {
                lifecycle::write_state(transaction, project, subject, state.as_str(), now).await
            }
            // `Plan::make` writes these together.
            Write::Setting(..) | Write::DeviceValues(_) => Ok(()),
        }
    }
}

/// Compares a file with a project's state. The changes come in the order they are made:
/// what is defined before what uses it, a flag's reopening before its other changes, and its
/// closing after them, since a closed flag takes no setting.
struct Planner<'a> {
    file: &'a File,
    state: &'a State,
    moved: &'a HashMap<String, Effect>,
    /// The fields the file defines otherwise than the project does, which is refused.
    contradicted: BTreeSet<(Target, String)>,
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
            does: None,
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

    /// Whether the field's definition in the file is refused, so what uses the field is not
    /// to blame.
    fn is_broken(&self, on: Target, name: &str) -> bool {
        self.contradicted.contains(&(on, name.to_owned())) || self.file.breaks_field(on, name)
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
                    self.contradicted.insert(key);
                }
                Some(_) => {}
            }
        }
    }

    fn groups(&mut self) {
        const NEEDS: Needed = Needed::Permissions(&[Permission::GroupsManage]);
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
        if value.field == FIRMWARE_VERSION || self.is_broken(Target::Device, &value.field) {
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
            .chain(&self.state.taken)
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
            if self.state.taken.contains(&name.value) {
                self.refuse(name.line, lifecycle::never_again(&name.value));
            } else if other != name.value {
                // A set could not tell the two apart (IOF-253).
                let message = format!(
                    "the flags \"{other}\" and \"{}\" have one identifier: choose another name",
                    name.value
                );
                self.refuse(name.line, message);
            }
            self.flag(flag, &groups);
        }
    }

    fn flag(&mut self, flag: &Flag, groups: &BTreeSet<&str>) {
        const CREATE: Needed = Needed::Permissions(&[Permission::FlagsCreate]);
        const LIMITS: Needed = Needed::Permissions(&[Permission::FlagsLimits]);
        const SET: Needed = Needed::Permissions(&[Permission::FlagsSet]);
        const SET_ALL: Needed = Needed::Permissions(&[Permission::FlagsSetAll]);
        const DISABLE: Needed = Needed::Permissions(&[Permission::FlagsDisable]);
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
            self.change(line, name, CREATE, does, write);
        }
        let stored = stored.unwrap_or(&new);

        if let Some(Lined { line, value }) = description
            && *value != stored.description
        {
            let detail = json!({"flag": name, "description": value});
            let does = ("set_description", detail, Some(json!(stored.description)));
            let write = Write::Description(value.clone());
            self.change(*line, name, CREATE, does, write);
        }
        if let Some((line, values, from)) =
            self.values(Target::Flag, &flag.fields, Some(&stored.fields))
        {
            let detail = json!({"flag": name, "fields": values});
            let does = ("set_flag_fields", detail, Some(json!(from)));
            let write = Write::FlagValues(values);
            self.change(line, name, CREATE, does, write);
        }

        // A flag is reopened before the changes a closed one does not take.
        let asked = flag.state.as_ref();
        let reopens = asked.filter(|state| state.value == Lifecycle::Active);
        if let Some(Lined { line, value }) = reopens {
            self.state(*line, name, stored, *value);
        }
        let state = reopens.map_or(stored.state.as_str(), |_| Lifecycle::Active.as_str());
        if let Some(Lined { line, value }) = &flag.limits
            && *value != stored.limits
        {
            let limits =
                |limits: &Limits| json!({"firmware": limits.firmware, "hardware": limits.hardware});
            let mut detail = limits(value);
            detail["flag"] = json!(name);
            let does = ("set_limits", detail, Some(limits(&stored.limits)));
            let write = Write::Limits(value.clone());
            self.change(*line, name, LIMITS, does, write);
        }
        for Lined { line, value } in &flag.settings {
            let scope = value.scope;
            if scope == "group" && !groups.contains(value.scope_id.as_str()) {
                if self.file.breaks_groups() {
                    continue;
                }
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
            if let Err(message) = Takes::Active.check(name, state) {
                self.refuse(*line, message);
                continue;
            }
            let mut detail = json!({"flag": name, "scope": scope, "value": value.value});
            let needs = if scope == "all" {
                SET_ALL
            } else {
                detail[scope] = json!(value.scope_id);
                SET
            };
            let from = was.map_or("unset", String::as_str);
            let does = ("set_setting", detail, Some(json!(from)));
            let write = Write::Setting(scope, value.scope_id.clone(), value.value.clone());
            self.change(*line, name, needs, does, write);
        }
        let closes = asked.filter(|state| state.value != Lifecycle::Active);
        if let Some(line) = flag.frozen
            && !(stored.frozen && closes.is_none())
        {
            let ends_in = closes.map_or(state, |state| state.value.as_str());
            match takes_freeze(name, ends_in, stored.disabled) {
                Err(message) => self.refuse(line, message),
                Ok(()) => {
                    let does = ("freeze_flag", json!({"flag": name}), None);
                    self.change(line, name, DISABLE, does, Write::Freeze);
                }
            }
        }
        if stored.frozen && flag.frozen.is_none() && closes.is_none() {
            self.plan.warnings.push(Warning {
                line: flag.name.line,
                flag: name.to_owned(),
                message: format!(
                    "the flag \"{name}\" is frozen and stays frozen: an import unfreezes no \
                     flag, and what it sets takes effect once the flag is unfrozen"
                ),
                effect: None,
            });
        }
        if let Some(line) = flag.disabled
            && !stored.disabled
        {
            match Takes::NotDropped.check(name, state) {
                Err(message) => self.refuse(line, message),
                Ok(()) => {
                    let does = ("disable_flag", json!({"flag": name}), None);
                    self.change(line, name, DISABLE, does, Write::Disable);
                }
            }
        }
        if stored.disabled && flag.disabled.is_none() {
            self.plan.warnings.push(Warning {
                line: flag.name.line,
                flag: name.to_owned(),
                message: format!(
                    "the flag \"{name}\" is disabled and stays disabled: an import enables no flag"
                ),
                effect: None,
            });
        }
        if let Some(Lined { line, value }) = asked.filter(|_| reopens.is_none()) {
            self.state(*line, name, stored, *value);
        }
        if asked.is_some_and(|state| state.value == Lifecycle::Dropped) {
            for change in &mut self.plan.changes[first..] {
                change.stays_off = true;
            }
        }
    }

    /// Closes a flag or reopens it, when it is not in that state. What that does to devices
    /// is warned of and not refused (IOF-266, IOF-276).
    fn state(&mut self, line: usize, name: &str, stored: &export::Flag, to: Lifecycle) {
        let from = stored.state.as_str();
        match to.moved(name, from) {
            Ok(Moved::Nowhere) => return,
            Ok(_) => {}
            Err(message) => return self.refuse(line, message),
        }
        let effect = self.moved.get(name).cloned().unwrap_or_default();
        let devices = effect.declaring;
        let mut detail =
            json!({"flag": name, "state": to.as_str(), "from": from, "devices": devices});
        if stored.frozen {
            detail["unfrozen"] = json!(true);
        }
        // One closed as kept runs on firmware without the flag too, so it is always told.
        if !self.plan.sees_devices {
            // With none in the file where no device declares the flag, that would be told.
            self.plan.warnings.push(Warning {
                line,
                flag: name.to_owned(),
                message: Effect::untold(name, to),
                effect: None,
            });
        } else if devices > 0 || to == Lifecycle::Kept {
            self.plan.warnings.push(Warning {
                line,
                flag: name.to_owned(),
                message: effect.told(name, to),
                effect: Some(effect),
            });
        }
        self.change(
            line,
            name,
            Needed::Permissions(to.permissions()),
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
            let needs = Needed::Permissions(&[Permission::GroupsManage]);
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
            if self.is_broken(on, name) {
                continue;
            }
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
