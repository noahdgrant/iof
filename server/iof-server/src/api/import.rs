//! An import: a file that says what a project holds, applied in one transaction, and the
//! dry run that says what it would change (IOF-275 to IOF-277). See `design/import.md`.
//!
//! The file is read whole first (`import_file`), then compared with the project's state
//! (`export::State`), which gives the changes. Nothing is written until every change is
//! known, allowed and put to the decision hooks.

use std::collections::{BTreeMap, BTreeSet, HashMap};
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
use super::hooks::{self, Needs, Proposed};
use super::import_file::{FieldValue, File, Flag, Group, Holds, Lined, NamedTemplate, undefined};
use super::lifecycle::{self, Lifecycle, Moved, Takes};
use super::moves;
use super::templates::{self, Template};
use super::{
    Answer, Api, Arrived, Error, Limits, allowed, write_disabled, write_flag, write_group,
    write_group_devices, write_limits, write_settings,
};
use crate::conditions::{self, Condition, FIRMWARE_VERSION, Test};
use crate::keys::Caller;
use crate::lined::{Refusal, Text};
use crate::must_know::Marked;
use crate::resolve::{self, Outcome};
use crate::roles::{self, Permission};
use crate::teams::{self, Party};
use crate::{decision_hooks, freezes, webhooks};
use iof_protocol::flag_set::flag_id;

mod counts;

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
        .route(
            "/v1/import/preview/counts",
            post(counts::count).layer(unbounded()),
        )
}

type Given = Result<Bytes, BytesRejection>;

/// What of the project a file is compared with.
struct View {
    state: State,
    /// The groups of each device the file has a setting for.
    groups: HashMap<String, Vec<String>>,
    /// The fields each of those devices has a value for, whoever set it.
    values: HashMap<String, BTreeSet<String>>,
    /// The other groups that hold one of the devices of each group the file has a setting
    /// for.
    neighbours: HashMap<String, BTreeSet<String>>,
    marked: Marked,
    /// Each flag that a standing exclusion, stored or the file's, holds a device declaring,
    /// with the first such group and how many devices: it can't be closed as kept (IOF-400).
    held: BTreeMap<String, (String, u64)>,
}

impl View {
    async fn read(
        connection: &mut AnyConnection,
        project: &str,
        file: &File,
    ) -> Result<Self, Error> {
        let state = State::read(connection, project).await?;
        let settings = || file.flags.iter().flat_map(|flag| &flag.settings);
        let of = |scope: &'static str| {
            settings()
                .filter(move |setting| setting.value.scope == scope)
                .map(|setting| setting.value.scope_id.as_str())
                .collect::<BTreeSet<&str>>()
        };
        let set = of("device");
        let set_groups = of("group");
        let mut neighbours: HashMap<String, BTreeSet<String>> = HashMap::new();
        if !set_groups.is_empty() {
            let pairs: Vec<(String, String)> = sqlx::query_as(
                "SELECT DISTINCT a.group_name, b.group_name FROM group_members a
                 JOIN group_members b ON b.project = a.project AND b.device_id = a.device_id
                     AND b.group_name != a.group_name
                 WHERE a.project = $1 AND a.group_name IN (SELECT value FROM json_each($2))",
            )
            .bind(project)
            .bind(json!(set_groups).to_string())
            .fetch_all(&mut *connection)
            .await?;
            for (group, other) in pairs {
                neighbours.entry(group).or_default().insert(other);
            }
        }
        let mut groups: HashMap<String, Vec<String>> = HashMap::new();
        let mut values: HashMap<String, BTreeSet<String>> = HashMap::new();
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
            let held: Vec<(String, String)> = sqlx::query_as(
                "SELECT device_id, name FROM device_fields
                 WHERE project = $1 AND device_id IN (SELECT value FROM json_each($2))",
            )
            .bind(project)
            .bind(json!(set).to_string())
            .fetch_all(&mut *connection)
            .await?;
            for (device, field) in held {
                values.entry(device).or_default().insert(field);
            }
        }
        let marked = Marked::read(connection, project).await?;
        let mut standing: BTreeSet<String> = state.standing.keys().cloned().collect();
        let given = file.standing_exclusions.iter();
        standing.extend(given.map(|exclusion| exclusion.group.value.clone()));
        let held = lifecycle::held_by(connection, project, &standing, None).await?;
        Ok(Self {
            state,
            groups,
            values,
            neighbours,
            marked,
            held,
        })
    }
}

/// What `file` would change now. The project is read beside check-ins, so nobody waits
/// while a large file is compared, and it can change as soon as this is answered. One that
/// is compared `to_make` the changes has what the change log and the decision hooks are told
/// of devices, which takes reading the fleet.
async fn compared(
    api: &Api,
    caller: &Caller,
    file: &Arc<File>,
    refusals: Vec<Refusal>,
    to_make: bool,
) -> Result<Plan, Error> {
    let (caller, file) = (caller.clone(), file.clone());
    api.plugins
        .snapshots()
        .read(async move |transaction| {
            let view = View::read(transaction, &caller.project, &file).await?;
            let mut plan = Plan::of(&view, &caller, &file, refusals)?;
            if to_make {
                plan.count_declaring(transaction, &caller.project).await?;
            }
            Ok(plan)
        })
        .await
}

/// Says what the file would change, and changes nothing. It refuses what the import would,
/// but for a decision hook's denial, since none is asked. It counts no devices, so that the
/// changes are there at once on any fleet: [`counts::count`] does.
async fn preview(
    Routed(api): Routed<Api>,
    Extension(caller): Extension<Caller>,
    given: Given,
) -> Answer {
    may_import(&caller)?;
    let (file, refusals) = read(given)?;
    may_tell(&caller, &file, &refusals)?;
    let plan = compared(&api, &caller, &Arc::new(file), refusals, false).await?;
    Ok(Json(plan.shown()).into_response())
}

/// What an import, or a count of what one does, is held to.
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
    let before = compared(&api, &caller, &file, refusals, true).await?;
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
    let (mut asked, mut permissions) = before.asked();
    // What the file turns on for devices by who its groups hold is worked out only where a
    // hook can be asked about it, since it reads the whole fleet.
    let project = caller.project.clone();
    let deciding = before.regroups()
        && api
            .plugins
            .snapshots()
            .read(async move |connection| hooks::any(connection, &project).await)
            .await?;
    let reached = match deciding {
        false => None,
        true => {
            let held = counts::Holds {
                expected: Some(before.digest.clone()),
                changed: "the project changed while the file was compared with it, so the \
                          import would do something else; nothing was changed: try again",
            };
            let regrouping = Plan::regrouping;
            let moves = counts::compare_fleet(&api, &caller, &file, &[], held, regrouping);
            Some(Reached::of(moves.await?))
        }
    };
    if let Some(reached) = &reached {
        let more = before.regrouped(reached);
        if !more.is_empty() {
            // The import's other permissions are checked when it is compared again.
            permissions.get_or_insert(&[]);
        }
        asked.extend(more);
    }
    let transaction = api.begin(&caller).await?;
    let (mut transaction, caller) = match permissions {
        None => (transaction, caller),
        Some(permissions) => {
            let needs = Needs {
                permissions,
                device: None,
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
    let mut plan = Plan::of(&view, &caller, &file, Vec::new())?;
    // The hooks were asked, and the person who imports confirmed, what `before` does.
    if plan.digest != before.digest {
        return Err(Error::Conflict(
            "the project changed while the file was compared with it, so the import would \
             do something else; nothing was changed: try again"
                .to_owned(),
        ));
    }
    // A hook registered since the first comparison was not asked what the file's changes of
    // who groups hold turn on.
    if reached.is_none() && plan.regroups() && hooks::any(&mut transaction, &caller.project).await?
    {
        return Err(Error::Conflict(
            "a decision hook was registered while the file was compared, so it was not asked \
             about the file; nothing was changed: try again"
                .to_owned(),
        ));
    }
    // A setting that comes to turn a flag on for a device by who the groups hold, while the
    // hooks decided, is one they were not asked about.
    if let Some(reached) = &reached {
        let moves = plan.regrouping(&view.state, &caller.project);
        let now = Reached::of(match moves {
            None => None,
            Some(mut moves) => {
                while moves.slice(&mut transaction).await? {}
                Some(moves)
            }
        });
        if let Some((flag, ..)) = now.0.keys().find(|key| !reached.0.contains_key(*key)) {
            return Err(Error::Conflict(format!(
                "a setting came to turn the flag \"{flag}\" on for a device while the \
                 decision hooks decided, which they were not asked about; nothing was \
                 changed: try again"
            )));
        }
    }
    plan.count_declaring(&mut transaction, &caller.project)
        .await?;
    let held = crate::standing::held(&mut transaction, &caller.project).await?;
    plan.make(&mut transaction, &api, &caller).await?;
    plan.standing_kept(&mut transaction, &caller, &held).await?;
    api.log(&mut transaction, &caller, LOGGED, plan.logged())
        .await?;
    transaction.commit().await?;
    // A freeze it wrote is sampled once its transaction has ended, which a lock on the
    // table would outlast.
    freezes::sample(&api.pool).await?;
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
    allowed(roles::admin(caller))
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

/// Of each flag, the settings an import's changes bring to turn it on for a device it was
/// off for, as the import leaves them, with their value and the first such device by ID.
#[derive(Default)]
struct Reached(BTreeMap<(String, String, String), (String, String)>);

impl Reached {
    fn of(moves: Option<moves::Moves>) -> Self {
        let mut reached = Self::default();
        let found = moves.into_iter().flat_map(moves::Moves::reached);
        for (flag, settings) in found {
            for ((scope, id, value), device) in settings {
                let key = (flag.clone(), scope, id);
                reached.0.insert(key, (value, device));
            }
        }
        reached
    }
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
    /// A device field comes to make groups, with a cap or none.
    FieldGroups(Option<i64>),
    /// A field comes to take only these values (IOF-401).
    FieldChoices(Target, Vec<String>),
    /// A group, and the field that made it.
    Group(Option<String>),
    /// The group is made a standing exclusion with this note of why, and whether it is one
    /// already, with another note (IOF-400).
    Standing(String, bool),
    /// A flag template, and whether the project has one of its name.
    Template(Template, bool),
    /// Every new flag must start from a template from now on.
    RequireTemplates,
    GroupDevices(Vec<String>),
    GroupMatch(Vec<Condition>, bool),
    Flag {
        description: String,
        /// The flag template it starts from, and the owners and attachments that gives it.
        template: Option<String>,
        owners: Vec<Party>,
        attachments: Vec<super::attachments::Attachment>,
    },
    Description(String),
    FlagValues(Values),
    /// One plugin's attachment of the flag, in place of any it had (IOF-403).
    Attachment(super::attachments::Attachment),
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
    /// For a flag closed or reopened, whether a device has ever declared it.
    declared: bool,
}

/// What the person who imports should know of a change, which refuses nothing.
struct Warning {
    line: usize,
    flag: String,
    message: String,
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
            held: &view.held,
            contradicted: BTreeSet::new(),
            made: made_groups(&view.state),
            refusals,
            plan: Self {
                sees_devices: roles::has(caller, Permission::DevicesRead),
                ..Self::default()
            },
        };
        planner.fields();
        planner.choices_hold();
        planner.groups();
        planner.standing();
        planner.templates();
        planner.flags();
        planner.require_templates();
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

    /// Writes how many devices declare each flag that is closed or reopened in its change,
    /// as the route that moves one flag does.
    async fn count_declaring(
        &mut self,
        connection: &mut AnyConnection,
        project: &str,
    ) -> Result<(), Error> {
        let moved = |change: &&mut Change| matches!(change.write, Write::State(_));
        let mut moved = self.changes.iter_mut().filter(moved).peekable();
        if moved.peek().is_none() {
            return Ok(());
        }
        let devices = lifecycle::declarations(connection, project).await?;
        for change in moved {
            let versions = lifecycle::versions_declaring(&devices, &change.subject);
            change.detail["devices"] = json!(versions.values().sum::<u64>());
        }
        Ok(())
    }

    /// Hashes all that a person is told of the plan but the lines and what moves with each
    /// check-in, and what the devices a setting is for have now. With that gone, a setting
    /// that turned nothing on could come to turn a flag on. So it is with a flag that is
    /// closed, which a device can come to declare, but only for a caller that may know it.
    fn digested(&self) -> String {
        let changes = self.changes.iter().map(|change| {
            let mut told = change.shown();
            // How many devices declare a flag that is closed moves as they check in.
            if let (Write::State(_), Some(told)) = (&change.write, told.as_object_mut()) {
                told.remove("devices");
                if self.sees_devices {
                    told.insert("declared".to_owned(), json!(change.declared));
                }
            }
            if let Some(decision_hooks::Change::Set {
                current, beneath, ..
            }) = &change.does
            {
                told["before"] = json!(current.unwrap_or(*beneath));
            }
            told.to_string()
        });
        let warnings = self
            .warnings
            .iter()
            .map(|warning| json!({"flag": warning.flag, "message": warning.message}).to_string());
        let mut told: Vec<String> = changes.chain(warnings).collect();
        told.sort_unstable();
        told.push(json!(self.summary).to_string());
        // Each is one line, since JSON escapes a line break.
        hex::encode(Sha256::digest(told.join("\n")))
    }

    /// Counts what the file names: what is created, what is changed and what is as it says.
    fn summarise(&mut self, file: &File) {
        type Section = fn(&Write) -> bool;
        let sections: [(&str, usize, Section); 6] = [
            ("fields", file.fields.len(), |write| {
                matches!(
                    write,
                    Write::Field(_) | Write::FieldGroups(_) | Write::FieldChoices(..)
                )
            }),
            ("groups", file.groups.len(), |write| {
                matches!(
                    write,
                    Write::Group(_) | Write::GroupDevices(_) | Write::GroupMatch(..)
                )
            }),
            (
                "standing_exclusions",
                file.standing_exclusions.len(),
                |write| matches!(write, Write::Standing(..)),
            ),
            ("templates", file.templates.len(), |write| {
                matches!(write, Write::Template(..))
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
                        Write::Field(_)
                            | Write::Group(_)
                            | Write::Standing(_, false)
                            | Write::Template(_, false)
                            | Write::Flag { .. }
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
        for change in &self.changes {
            let Some(does) = change.asked() else {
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

    /// Whether a change can change who a group holds: its members, its conditions or the
    /// values of a device.
    fn regroups(&self) -> bool {
        self.changes.iter().any(Change::regroups)
    }

    /// The questions about the settings that the file's changes to who groups hold, or to
    /// devices' values, bring to turn a flag on for a device that had it off, but for those
    /// the changes themselves ask about (IOF-277). Each says so with `regrouped`. A setting
    /// the file changes is asked about at its line, and one it leaves at the line that
    /// changes what the group, or else the device, holds.
    fn regrouped(&self, reached: &Reached) -> Vec<Proposed> {
        let regrouping = |change: &&Change| change.regroups();
        let first = self
            .changes
            .iter()
            .filter(regrouping)
            .map(|change| change.line);
        let first = first.min().unwrap_or_default();
        // A group and a device may share a name, so each is looked for among its own changes.
        let line_of = |subject: &str, of_device: bool| {
            let changes = self.changes.iter().filter(regrouping);
            changes
                .filter(|change| matches!(change.write, Write::DeviceValues(_)) == of_device)
                .filter(|change| change.subject == subject)
                .map(|change| change.line)
                .min()
        };
        let mut asked = Vec::new();
        for ((flag, scope, id), (value, device)) in &reached.0 {
            let set = self.changes.iter().find(|change| {
                change.subject == *flag
                    && matches!(&change.write, Write::Setting(at, of, _) if at == scope && of == id)
            });
            let (line, mut detail, action) = match set {
                Some(change) if change.asked().is_some() => continue,
                Some(change) => (change.line, change.detail.clone(), change.action),
                None => {
                    let mut detail = json!({"flag": flag, "scope": scope, "value": value});
                    if scope != "all" {
                        detail[scope.as_str()] = json!(id);
                    }
                    let held = (scope == "group").then(|| line_of(id, false)).flatten();
                    let line = held.or_else(|| line_of(device, true)).unwrap_or(first);
                    (line, detail, "set_setting")
                }
            };
            detail["regrouped"] = json!(true);
            let does = decision_hooks::Change::Regrouped;
            asked.push(Proposed::new(flag, action, detail, does).on_line(line));
        }
        asked
    }

    /// Refuses, once the changes are written, what they do to the standing exclusions as
    /// they leave them (IOF-400): a flag closed as kept that one holds a device declaring,
    /// and, to a caller that can't manage them, a device let out of one's group, which the
    /// decision hooks were asked about with the settings it turns on. `held` is who the
    /// exclusions held before.
    async fn standing_kept(
        &self,
        transaction: &mut Transaction<'static, Any>,
        caller: &Caller,
        held: &BTreeMap<String, String>,
    ) -> Result<(), Error> {
        let kept: Vec<(&str, usize)> = self
            .changes
            .iter()
            .filter(|change| matches!(change.write, Write::State(Lifecycle::Kept)))
            .map(|change| (change.subject.as_str(), change.line))
            .collect();
        if !kept.is_empty() {
            let flags: Vec<&str> = kept.iter().map(|(flag, _)| *flag).collect();
            let found = lifecycle::held_declaring(transaction, &caller.project, &flags).await?;
            if let Some((flag, line)) = kept.iter().find(|(flag, _)| found.contains_key(*flag)) {
                let (group, devices) = &found[*flag];
                let message = lifecycle::kept_refused(flag, group, *devices);
                return Err(refused(Refusal::new(*line, message)));
            }
        }
        let manages = roles::has(caller, Permission::StandingExclusionsManage);
        if held.is_empty() || manages {
            return Ok(());
        }
        let after = crate::standing::held(transaction, &caller.project).await?;
        if let Some((device, group)) = held.iter().find(|(device, _)| !after.contains_key(*device))
        {
            let line = self
                .changes
                .iter()
                .filter(|change| change.regroups())
                .map(|change| change.line)
                .min()
                .unwrap_or_default();
            let message = format!(
                "the file lets the device \"{device}\" out of the group \"{group}\", a standing \
                 exclusion: that needs standing-exclusions.manage"
            );
            return Err(forbidden(line, message));
        }
        Ok(())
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
                json!({
                    "line": warning.line,
                    "flag": warning.flag,
                    "message": warning.message,
                })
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
    for list in ["changes", "skipped"] {
        if let Some(changes) = detail[list].as_array_mut() {
            changes.retain(|change| change["flag"] == flag);
        }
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
    fn regroups(&self) -> bool {
        matches!(
            self.write,
            Write::GroupDevices(_) | Write::GroupMatch(..) | Write::DeviceValues(_)
        )
    }

    /// What the change does that a hook is asked about, or `None` when it is not asked:
    /// when it can only move devices toward off, or the flag is closed as dropped by the
    /// file and so off afterwards.
    fn asked(&self) -> Option<&decision_hooks::Change> {
        let does = self.does.as_ref().filter(|does| does.can_turn_on());
        does.filter(|_| !self.stays_off)
    }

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
                if *scope == "group" {
                    let others: Vec<&String> = view
                        .neighbours
                        .get(id)
                        .into_iter()
                        .flatten()
                        .filter_map(|group| setting("group", group))
                        .collect();
                    let current = setting(scope, id).map(String::as_str);
                    return Some(decision_hooks::group_set(current, value, all, &others));
                }
                let beneath = match *scope {
                    "device" => {
                        let groups = view.groups.get(id).into_iter().flatten();
                        let groups: Vec<String> = groups
                            .filter_map(|group| setting("group", group).cloned())
                            .collect();
                        let has = view.values.get(id);
                        let settings = stored.settings.iter();
                        let of_groups = settings.filter_map(|((scope, group), value)| {
                            (scope == "group").then_some((group.as_str(), value.as_str()))
                        });
                        let needed = view.marked.needed(of_groups);
                        let missing = !needed
                            .iter()
                            .all(|field| has.is_some_and(|has| has.contains(field)));
                        hooks::taken(flag, id, missing, &groups, all)
                    }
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
            Write::FieldGroups(max) => {
                let name = subject.strip_prefix("device ").unwrap_or(subject);
                let mark = Some(fields::GroupMark::new(*max));
                fields::GroupMark::write(mark, transaction, project, name).await
            }
            Write::FieldChoices(on, choices) => {
                let name = subject.split_once(' ').map_or(subject, |(_, name)| name);
                fields::write_choices(transaction, project, *on, name, choices).await
            }
            Write::Group(made_by) => {
                write_group(transaction, project, subject, now).await?;
                if let Some(field) = made_by {
                    sqlx::query("UPDATE groups SET made_by = $1 WHERE project = $2 AND name = $3")
                        .bind(field)
                        .bind(project)
                        .bind(subject)
                        .execute(&mut **transaction)
                        .await?;
                }
                Ok(())
            }
            Write::Standing(why, _) => {
                let by = (caller.name.as_str(), now);
                crate::standing::add(transaction, project, subject, why, by).await?;
                Ok(())
            }
            Write::Template(template, there) => {
                templates::write(transaction, project, subject, template, *there, now).await
            }
            Write::RequireTemplates => {
                sqlx::query("UPDATE projects SET templates_required = 1 WHERE name = $1")
                    .bind(project)
                    .execute(&mut **transaction)
                    .await?;
                Ok(())
            }
            Write::GroupDevices(devices) => {
                write_group_devices(transaction, project, subject, devices).await
            }
            Write::GroupMatch(conditions, any) => {
                fields::write_match(transaction, project, subject, conditions, *any).await
            }
            Write::Flag {
                description,
                template,
                owners,
                attachments,
            } => {
                write_flag(transaction, caller, subject, description, now).await?;
                if let Some(template) = template {
                    sqlx::query("UPDATE flags SET template = $1 WHERE project = $2 AND name = $3")
                        .bind(template)
                        .bind(project)
                        .bind(subject)
                        .execute(&mut **transaction)
                        .await?;
                }
                for owner in owners {
                    teams::add_owner(transaction, project, subject, *owner)
                        .await
                        .map_err(super::ownership::team_error)?;
                }
                super::attachments::write(transaction, project, subject, attachments).await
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
            Write::Attachment(attachment) => {
                super::attachments::replace(transaction, project, subject, attachment).await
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

/// The groups a field made in `state`, by the field and the value its condition names.
fn made_groups(state: &State) -> BTreeMap<(String, String), String> {
    let made = state.groups.iter().filter_map(|(name, group)| {
        let field = group.made_by.as_ref()?;
        match group.conditions.as_slice() {
            [
                Condition {
                    field: named,
                    test: Test::Equals(value),
                },
            ] if named == field => Some(((field.clone(), value.clone()), name.clone())),
            _ => None,
        }
    });
    // Of two a project already holds for one value, the one a check-in takes first, named
    // `field=value`, is the one named, and otherwise the first by name.
    let mut by_value: BTreeMap<(String, String), String> = BTreeMap::new();
    for ((field, value), name) in made {
        let named = name == format!("{field}={value}");
        by_value
            .entry((field, value))
            .and_modify(|kept| {
                if named {
                    kept.clone_from(&name);
                }
            })
            .or_insert(name);
    }
    by_value
}

/// Compares a file with a project's state. The changes come in the order they are made:
/// what is defined before what uses it, a flag's reopening before its other changes, and its
/// closing after them, since a closed flag takes no setting.
struct Planner<'a> {
    file: &'a File,
    state: &'a State,
    held: &'a BTreeMap<String, (String, u64)>,
    /// The fields the file defines otherwise than the project does, which is refused.
    contradicted: BTreeSet<(Target, String)>,
    /// The groups a field made, the project's and then the file's, by the field and its value,
    /// so that no two are made for one value.
    made: BTreeMap<(String, String), String>,
    refusals: Vec<Refusal>,
    plan: Plan,
}

impl<'a> Planner<'a> {
    /// Why `attachment` can't be kept, if it can't: its plugin must be installed, and while
    /// the plugin declares it, its value must have the shape it declares (IOF-403). An
    /// import does not ask the plugin: what was exported is taken back as it was.
    fn attachment_refused(&self, attachment: &super::attachments::Attachment) -> Option<String> {
        let Some(declared) = self.state.plugins.get(&attachment.plugin) else {
            return Some(format!(
                "has the attachment \"{}\" of the plugin \"{}\", which is not installed",
                attachment.name, attachment.plugin
            ));
        };
        let schema = declared.get(&attachment.name)?;
        iof_plugin_actions::schema::matches(schema, &attachment.value, "")
            .err()
            .map(|why| {
                format!(
                    "has the attachment \"{}\" of the plugin \"{}\", which is refused: {why}",
                    attachment.name, attachment.plugin
                )
            })
    }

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
            declared: false,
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
                Some(defined) if defined.unmarked() != field.unmarked() => {
                    let message = format!(
                        "the {} field \"{}\" is defined already with another type, source or \
                         must_be_known, which an import does not change: edit the field first",
                        field.on.as_str(),
                        field.name
                    );
                    self.refuse(*line, message);
                    self.contradicted.insert(key);
                }
                Some(defined) => {
                    // The file takes no mark off: what it leaves out stays.
                    let marked = (field.makes_groups, field.max_groups);
                    if field.makes_groups && marked != (defined.makes_groups, defined.max_groups) {
                        let subject = format!("device {}", field.name);
                        let mark = |makes: bool, max: Option<i64>| {
                            let mut mark = json!({"makes_groups": makes});
                            if let Some(max) = max {
                                mark["max_groups"] = json!(max);
                            }
                            mark
                        };
                        let mut detail = mark(true, field.max_groups);
                        detail["name"] = json!(field.name);
                        let from = mark(defined.makes_groups, defined.max_groups);
                        let does = ("set_field_groups", detail, Some(from));
                        let write = Write::FieldGroups(field.max_groups);
                        self.change(*line, &subject, Needed::Admin, does, write);
                    }
                    // Nor does it take a list of choices off.
                    if let Some(choices) = &field.choices
                        && field.choices != defined.choices
                    {
                        let on = field.on.as_str();
                        let subject = format!("{on} {}", field.name);
                        let detail = json!({"on": on, "name": field.name, "choices": choices});
                        let from = json!({"choices": defined.choices.clone().unwrap_or_default()});
                        let does = ("set_field_choices", detail, Some(from));
                        let write = Write::FieldChoices(field.on, choices.clone());
                        self.change(*line, &subject, Needed::Admin, does, write);
                    }
                }
            }
        }
    }

    /// The values the field may take, as the file gives them or else as the project has
    /// them, or `None` for any (IOF-401).
    fn choices(&self, on: Target, name: &str) -> Option<&'a [String]> {
        let file = self.file;
        let state = self.state;
        file.fields
            .iter()
            .map(|field| &field.value)
            .find(|field| field.on == on && field.name == name && field.choices.is_some())
            .or_else(|| state.fields.get(&(on, name.to_owned())))
            .and_then(|field| field.choices.as_deref())
    }

    /// Refuses a list of choices the file gives while a value the file leaves as it is lies
    /// outside it: of a device, a flag or a flag template it does not replace.
    fn choices_hold(&mut self) {
        let file = self.file;
        let state = self.state;
        for Lined { line, value: field } in &file.fields {
            let Some(choices) = &field.choices else {
                continue;
            };
            let name = &field.name;
            let given = |fields: &[FieldValue]| fields.iter().any(|given| given.name == *name);
            let mut outside = BTreeSet::new();
            let mut kept = |value: Option<&String>| {
                outside.extend(value.filter(|value| !choices.contains(value)).cloned());
            };
            match field.on {
                Target::Device => {
                    for (id, values) in &state.devices {
                        let in_file = file.devices.iter().find(|device| device.id.value == *id);
                        if !in_file.is_some_and(|device| given(&device.fields)) {
                            kept(values.get(name));
                        }
                    }
                }
                Target::Flag => {
                    for (flag, stored) in &state.flags {
                        let in_file = file.flags.iter().find(|given| given.name.value == *flag);
                        if !in_file.is_some_and(|flag| given(&flag.fields)) {
                            kept(stored.fields.get(name));
                        }
                    }
                    for (template, stored) in &state.templates {
                        let in_file = file.templates.iter().any(|t| t.name.value == *template);
                        if !in_file {
                            kept(stored.fields.get(name));
                        }
                    }
                }
            }
            if !outside.is_empty() {
                let outside: Vec<String> = outside.into_iter().collect();
                self.refuse(*line, fields::values_outside(field.on, name, &outside));
            }
        }
    }

    /// Whether the device field makes groups, in the file or in the project.
    fn makes_groups(&self, name: &str) -> bool {
        let key = (Target::Device, name.to_owned());
        let in_file = self.file.fields.iter().map(|field| &field.value);
        let in_file = in_file
            .filter(|field| field.on == Target::Device && field.name == name)
            .any(|field| field.makes_groups);
        in_file
            || self
                .state
                .fields
                .get(&key)
                .is_some_and(|field| field.makes_groups)
    }

    /// Refuses what a file says of the field that made a group that can't be so: a group
    /// that exists keeps whoever made it, and a new one is named and defined by its value.
    fn made_by(&mut self, group: &Group, stored: Option<&export::Group>) -> bool {
        let name = group.name.value.as_str();
        if let Some(stored) = stored {
            let Some(Lined { line, value }) = &group.made_by else {
                return true;
            };
            if stored.made_by.as_ref() == Some(value) {
                return true;
            }
            let message = match &stored.made_by {
                None => format!("the group \"{name}\" exists, and no field made it"),
                Some(other) => format!("the field \"{other}\" made the group \"{name}\""),
            };
            self.refuse(*line, message);
            return false;
        }
        let Some(Lined { line, value: field }) = &group.made_by else {
            return true;
        };
        if self.is_broken(Target::Device, field) {
            return false;
        }
        if !self.makes_groups(field) {
            let message = match self.defined(Target::Device, field) {
                None => undefined(Target::Device, field),
                Some(_) => format!(
                    "the device field \"{field}\" makes no groups, so it made no group \"{name}\""
                ),
            };
            self.refuse(*line, message);
            return false;
        }
        let one = match group.holds.as_ref().map(|holds| &holds.value) {
            Some(Holds::Match { conditions, any }) if conditions.len() == 1 && !any => {
                let condition = &conditions[0].value;
                match &condition.test {
                    // Its name may be of the field's name before a rename (IOF-407).
                    Test::Equals(value) => (condition.field == *field).then_some(value),
                    _ => None,
                }
            }
            _ => None,
        };
        let Some(value) = one else {
            let message = format!(
                "a group the field \"{field}\" makes has one condition, that the field equals a \
                 value"
            );
            self.refuse(*line, message);
            return false;
        };
        // A check-in takes the group named `field=value` as that value's, so the name says no
        // other value.
        if let Some(named) = name.strip_prefix(&format!("{field}="))
            && named != value
        {
            let message = format!(
                "a check-in takes the group \"{name}\" as the one the field \"{field}\" made of \
                 the value \"{named}\", so its condition is that the field equals \"{named}\""
            );
            self.refuse(*line, message);
            return false;
        }
        // A check-in finds the group a value makes by its name or its condition, so one value
        // makes one.
        if let Some(other) = self.made.get(&(field.clone(), value.clone())).cloned() {
            let message = format!(
                "the field \"{field}\" made the group \"{other}\" of the value \"{value}\", so it \
                 made no group \"{name}\" of it too"
            );
            self.refuse(*line, message);
            return false;
        }
        self.made
            .insert((field.clone(), value.clone()), name.to_owned());
        true
    }

    /// Makes standing exclusions of the groups the file names as ones, once each group is
    /// the project's or the file's. The file only adds them: one it leaves out stays.
    fn standing(&mut self) {
        const NEEDS: Needed = Needed::Permissions(&[Permission::StandingExclusionsManage]);
        for exclusion in &self.file.standing_exclusions {
            let Lined { line, value: group } = &exclusion.group;
            let known = self.state.groups.contains_key(group)
                || self
                    .file
                    .groups
                    .iter()
                    .any(|given| given.name.value == *group);
            if !known {
                let message = format!("no group is named \"{group}\"");
                self.refuse(*line, message);
                continue;
            }
            let stored = self.state.standing.get(group);
            if stored == Some(&exclusion.why) {
                continue;
            }
            let detail = json!({"group": group, "why": exclusion.why});
            let from = stored.map(|why| json!({"why": why}));
            let does = (super::standing::ADDED, detail, from);
            let write = Write::Standing(exclusion.why.clone(), stored.is_some());
            self.change(*line, group, NEEDS, does, write);
        }
    }

    fn groups(&mut self) {
        const NEEDS: Needed = Needed::Permissions(&[Permission::GroupsManage]);
        let nothing = super::export::Group::default();
        for given in &self.file.groups {
            let Group { name, holds, .. } = given;
            let stored = self.state.groups.get(&name.value);
            if !self.made_by(given, stored) {
                continue;
            }
            let group = name.value.as_str();
            if stored.is_none() {
                let made_by = given.made_by.as_ref().map(|field| field.value.clone());
                let mut detail = json!({"group": group});
                if let Some(field) = &made_by {
                    detail["made_by"] = json!(field);
                }
                let does = ("create_group", detail, None);
                self.change(name.line, group, NEEDS, does, Write::Group(made_by));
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
            if let Some(field) = &stored.made_by
                && (!same || any != stored.any || *devices != stored.devices)
            {
                let message = format!(
                    "the field \"{field}\" made the group \"{group}\", so its condition can't \
                     change"
                );
                self.refuse(*line, message);
                continue;
            }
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

    /// The flag templates the file makes or changes, after the groups and flag fields they
    /// name and before the flags that start from them.
    fn templates(&mut self) {
        const NEEDS: Needed = Needed::Permissions(&[Permission::FlagTemplatesManage]);
        let file: &'a File = self.file;
        for NamedTemplate { name, value } in &file.templates {
            let template = name.value.as_str();
            let mut fits = true;
            for group in value.settings.groups.keys() {
                let known = self.state.groups.contains_key(group)
                    || file.groups.iter().any(|given| given.name.value == *group);
                if !known && !file.breaks_groups() {
                    let message = format!(
                        "the flag template \"{template}\" names no group \"{group}\", in the \
                         project or in the file"
                    );
                    self.refuse(name.line, message);
                    fits = false;
                }
            }
            for field in value.fields.keys() {
                if self.defined(Target::Flag, field).is_none()
                    && !self.is_broken(Target::Flag, field)
                {
                    let message = format!(
                        "the flag template \"{template}\" gives a value of a field that is not \
                         there: {}",
                        undefined(Target::Flag, field)
                    );
                    self.refuse(name.line, message);
                    fits = false;
                }
            }
            for attachment in &value.attachments {
                if let Some(why) = self.attachment_refused(attachment) {
                    self.refuse(name.line, format!("the flag template \"{template}\" {why}"));
                    fits = false;
                }
            }
            for (field, given) in &value.fields {
                let chosen = self.choices(Target::Flag, field);
                if let Some(refused) =
                    chosen.and_then(|choices| fields::not_a_choice(field, given, choices))
                {
                    let message = format!("the flag template \"{template}\" gives {refused}");
                    self.refuse(name.line, message);
                    fits = false;
                }
            }
            let stored = self.state.templates.get(template);
            if !fits || stored == Some(value) {
                continue;
            }
            let detail = templates::recorded(template, value);
            let (action, from) = match stored {
                None => ("create_flag_template", None),
                Some(was) => (
                    "edit_flag_template",
                    Some(templates::recorded(template, was)),
                ),
            };
            let write = Write::Template(value.clone(), stored.is_some());
            self.change(name.line, template, NEEDS, (action, detail, from), write);
        }
    }

    /// Requires a template for every new flag, after the flags of the file: those it creates
    /// with none came from a project that did not require one then, as an export has them.
    fn require_templates(&mut self) {
        let Some(line) = self.file.templates_required else {
            return;
        };
        if self.state.templates_required {
            return;
        }
        if self.state.templates.is_empty() && self.file.templates.is_empty() {
            if !self.file.breaks_templates() {
                self.refuse(
                    line,
                    "the project has no flag template to require: give one in \"templates\"",
                );
            }
            return;
        }
        let needs = Needed::Permissions(&[Permission::FlagTemplatesManage]);
        let does = (
            "set_flag_template_requirement",
            json!({"required": true}),
            None,
        );
        self.change(line, "", needs, does, Write::RequireTemplates);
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
        let known = self.state;
        let stored = known.flags.get(name);
        let template = self.template(flag, stored, groups);
        let given = template.map(|(_, template)| template);
        let mut new = super::export::Flag {
            description: description.map_or_else(
                || given.map_or(String::new(), |template| template.description.clone()),
                |given| given.value.clone(),
            ),
            state: Lifecycle::Active.as_str().to_owned(),
            ..Default::default()
        };
        if let Some(template) = given {
            // What the file says is compared with what the template gave the flag.
            new.limits = template.limits.clone();
            new.fields = template.fields.clone();
            new.attachments = template.attachments.clone();
            new.settings = template
                .settings
                .targets()
                .map(|(scope, id, value)| ((scope.to_owned(), id.to_owned()), value.to_owned()))
                .collect();
        }
        if stored.is_none() {
            let description = new.description.clone();
            let mut detail = json!({"flag": name, "name": name, "description": description});
            let mut owners = Vec::new();
            let mut attachments = Vec::new();
            if let Some((from, template)) = template {
                detail["template"] = json!(from);
                if !template.owners.is_empty() {
                    detail["owners"] = json!(template.owners);
                }
                if !template.attachments.is_empty() {
                    detail["attachments"] = json!(template.attachments);
                }
                owners.clone_from(&template.owners);
                attachments.clone_from(&template.attachments);
            }
            let write = Write::Flag {
                description,
                template: template.map(|(from, _)| from.to_owned()),
                owners,
                attachments,
            };
            let does = ("create_flag", detail, None);
            let line = flag.name.line;
            self.change(line, name, CREATE, does, write);
            if let (Some((_, template)), Some(at)) = (template, &flag.template) {
                self.give_template(name, at.line, template, flag);
            }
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
        if let Some(Lined { line, value }) = &flag.attachments {
            for attachment in value {
                if let Some(why) = self.attachment_refused(attachment) {
                    self.refuse(*line, format!("the flag \"{name}\" {why}"));
                    continue;
                }
                if stored.attachments.contains(attachment) {
                    continue;
                }
                let from = stored
                    .attachments
                    .iter()
                    .find(|had| had.plugin == attachment.plugin && had.name == attachment.name)
                    .map(|had| had.value.clone());
                let detail = json!({"flag": name, "plugin": attachment.plugin,
                                    "attachment": attachment.name, "value": attachment.value});
                let does = ("set_flag_attachment", detail, from);
                let write = Write::Attachment(attachment.clone());
                self.change(*line, name, CREATE, does, write);
            }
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
        if let Some((from, _)) = template {
            // A hook is told which template a flag came from in each question about it.
            for change in &mut self.plan.changes[first..] {
                change.detail["template"] = json!(from);
            }
        }
    }

    /// The flag template a flag starts from, when the file creates it from one, or why it
    /// can't.
    fn template(
        &mut self,
        flag: &Flag,
        stored: Option<&export::Flag>,
        groups: &BTreeSet<&str>,
    ) -> Option<(&'a str, &'a Template)> {
        let name = flag.name.value.as_str();
        let known: &'a State = self.state;
        match (stored, &flag.template) {
            (None, None) => {
                if known.templates_required {
                    self.refuse(
                        flag.name.line,
                        "the project requires every new flag to be created from a flag template: \
                         give the flag a \"template\"",
                    );
                }
                None
            }
            (None, Some(Lined { line, value })) => {
                // One the file makes takes the place of the project's of the same name.
                let file: &'a File = self.file;
                let found = file.template(value).or_else(|| {
                    let (from, template) = known.templates.get_key_value(value)?;
                    Some((from.as_str(), template))
                });
                let Some((from, template)) = found else {
                    if !file.breaks_templates() {
                        self.refuse(*line, format!("no flag template is named \"{value}\""));
                    }
                    return None;
                };
                // What the template names can be gone, or be in this file only.
                for group in template.settings.groups.keys() {
                    if !groups.contains(group.as_str()) && !self.file.breaks_groups() {
                        let message = format!(
                            "the flag template \"{from}\" can't be used: no group is named \
                             \"{group}\", in the project or in the file"
                        );
                        self.refuse(*line, message);
                    }
                }
                for field in template.fields.keys() {
                    if self.defined(Target::Flag, field).is_none()
                        && !self.is_broken(Target::Flag, field)
                    {
                        let message = format!(
                            "the flag template \"{from}\" can't be used: {}",
                            undefined(Target::Flag, field)
                        );
                        self.refuse(*line, message);
                    }
                }
                Some((from, template))
            }
            (Some(stored), Some(Lined { line, value })) => {
                if stored.template.as_deref() != Some(value.as_str()) {
                    let was = stored.template.as_ref().map_or_else(
                        || "from no template".to_owned(),
                        |was| format!("from the flag template \"{was}\""),
                    );
                    let message = format!(
                        "the flag \"{name}\" exists, created {was}: a template is for a new flag"
                    );
                    self.refuse(*line, message);
                }
                None
            }
            (Some(_), None) => None,
        }
    }

    /// The changes that give a new flag what its template gives it, except for what the
    /// file says of the same: that is compared with what the template gave.
    fn give_template(&mut self, name: &str, line: usize, template: &Template, flag: &Flag) {
        const CREATE: Needed = Needed::Permissions(&[Permission::FlagsCreate]);
        if template.limits != Limits::default() {
            let limits = &template.limits;
            let detail = json!({
                "flag": name, "firmware": limits.firmware, "hardware": limits.hardware,
            });
            let does = ("set_limits", detail, None);
            self.change(line, name, CREATE, does, Write::Limits(limits.clone()));
        }
        if !template.fields.is_empty() {
            let detail = json!({"flag": name, "fields": template.fields});
            let does = ("set_flag_fields", detail, None);
            let write = Write::FlagValues(template.fields.clone());
            self.change(line, name, CREATE, does, write);
        }
        for (scope, id, value) in template.settings.targets() {
            // The file's own setting is then written, not this one.
            let overridden = flag.settings.iter().any(|given| {
                given.value.scope == scope
                    && given.value.scope_id == id
                    && given.value.value != value
            });
            if overridden {
                continue;
            }
            let mut detail = json!({"flag": name, "scope": scope, "value": value});
            if scope == "group" {
                detail["group"] = json!(id);
            }
            let does = ("set_setting", detail, Some(json!("unset")));
            let write = Write::Setting(scope, id.to_owned(), value.to_owned());
            self.change(line, name, CREATE, does, write);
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
        if to == Lifecycle::Kept
            && let Some((group, devices)) = self.held.get(name)
        {
            return self.refuse(line, lifecycle::kept_refused(name, group, *devices));
        }
        let mut detail = json!({"flag": name, "state": to.as_str(), "from": from});
        if stored.frozen {
            detail["unfrozen"] = json!(true);
        }
        // One closed as kept runs on firmware without the flag too, so it is always told. Who
        // may not read devices is, or with no warning where no device ever declared the flag,
        // that would be told.
        let counts = self.plan.sees_devices;
        if stored.declared || to == Lifecycle::Kept || !counts {
            self.plan.warnings.push(Warning {
                line,
                flag: name.to_owned(),
                message: moves::warned(name, to, counts),
            });
        }
        self.change(
            line,
            name,
            Needed::Permissions(to.permissions()),
            ("set_state", detail, None),
            Write::State(to),
        );
        if let Some(change) = self.plan.changes.last_mut() {
            change.declared = stored.declared;
        }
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
                Some(field) if field.reported || field.connector || field.plugin => {
                    let by = if field.reported {
                        "is reported by devices"
                    } else if field.connector {
                        "is set by the connector"
                    } else {
                        "is set by a plugin"
                    };
                    let message =
                        format!("the device field \"{name}\" {by}, so no operator sets it");
                    self.refuse(*line, message);
                    continue;
                }
                Some(_) => {}
            }
            let chosen = self.choices(on, name);
            if let Some(refused) =
                chosen.and_then(|choices| fields::not_a_choice(name, value, choices))
            {
                self.refuse(*line, refused);
                continue;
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
