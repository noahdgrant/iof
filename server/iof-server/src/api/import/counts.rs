//! How many devices an import turns each flag on and off for, counted with every change of
//! the file applied (IOF-320). See "The counts" in `design/import.md`.

use std::collections::BTreeMap;

use super::moves::{Effect, Flag, Group, Moves, Regrouped};
use super::*;

/// What the file does to one flag.
#[derive(serde::Serialize)]
struct Counted {
    flag: String,
    effect: Effect,
}

/// Counts what an import of the file would do to each flag it can reach.
pub(super) async fn count(
    Routed(api): Routed<Api>,
    Extension(caller): Extension<Caller>,
    held: Result<Query<Held>, QueryRejection>,
    given: Given,
) -> Answer {
    let Query(held) = held.map_err(|rejection| Error::BadRequest(rejection.body_text()))?;
    may_import(&caller)?;
    allowed(roles::permission(&caller, Permission::DevicesRead))?;
    let (file, refusals) = read(given)?;
    let file = Arc::new(file);
    let held = Holds {
        expected: held.expected,
        changed: "the project or the file has changed since the dry run, so this would not \
                  count what it showed: run it again",
    };
    let Some(moves) = compare_fleet(&api, &caller, &file, &refusals, held, Plan::moves).await?
    else {
        return Ok(answered(Vec::new()));
    };
    let flags = moves.found();
    let flags = flags.map(|(flag, effect, _)| Counted { flag, effect });
    Ok(answered(flags.collect()))
}

/// What a comparison of the fleet is held to.
pub(super) struct Holds {
    /// The digest of what the file did when it was compared before.
    pub expected: Option<String>,
    /// Why the comparison is refused when the file no longer does that.
    pub changed: &'static str,
}

/// What the changes of `file` do to the fleet, as `of` the plan compares it, or `None` when
/// it compares nothing.
///
/// The fleet is read a part at a time, each part in one moment, so that whoever waits for a
/// read of their own, such as the preview of a change, gets it in between. When the project
/// changes meanwhile the comparison starts over, or is refused when the file no longer does
/// what `held` expects, so it is never of two projects at once.
pub(super) async fn compare_fleet(
    api: &Api,
    caller: &Caller,
    file: &Arc<File>,
    refusals: &[Refusal],
    held: Holds,
    of: fn(&Plan, &State, &str) -> Option<Moves>,
) -> Result<Option<Moves>, Error> {
    let snapshots = api.plugins.snapshots();
    loop {
        let (caller, file, refusals) = (caller.clone(), file.clone(), refusals.to_vec());
        let (project, expected) = (caller.project.clone(), held.expected.clone());
        let changed = held.changed;
        let (moves, version) = snapshots
            .read(async move |transaction| {
                let version = super::super::last_entry(transaction, &caller.project).await?;
                let view = View::read(transaction, &caller.project, &file).await?;
                let plan = Plan::of(&view, &caller, &file, refusals)?;
                if expected.is_some_and(|expected| expected != plan.digest) {
                    return Err(Error::Conflict(changed.to_owned()));
                }
                Ok((of(&plan, &view.state, &caller.project), version))
            })
            .await?;
        let Some(mut moves) = moves else {
            return Ok(None);
        };
        loop {
            let project = project.clone();
            let read = snapshots.read(async move |transaction| {
                if changed_since(transaction, &project, version).await? {
                    return Ok(None);
                }
                let more = moves.slice(transaction).await?;
                Ok::<_, Error>(Some((moves, more)))
            });
            match read.await? {
                None => break,
                Some((counted, true)) => moves = counted,
                Some((counted, false)) => return Ok(Some(counted)),
            }
        }
    }
}

fn answered(flags: Vec<Counted>) -> axum::response::Response {
    Json(json!({"flags": flags})).into_response()
}

/// Whether the project's change log has an entry after `version`. A check-in makes none: it
/// changes one device, which is counted as it was before or after.
async fn changed_since(
    connection: &mut AnyConnection,
    project: &str,
    version: i64,
) -> Result<bool, sqlx::Error> {
    let entry: Option<i64> =
        sqlx::query_scalar("SELECT id FROM change_log WHERE id > $1 AND project = $2 LIMIT 1")
            .bind(version)
            .bind(project)
            .fetch_optional(connection)
            .await?;
    Ok(entry.is_some())
}

impl Plan {
    /// The count of what the changes do to every flag they can turn on or off for a device:
    /// those whose rules they change, and those set for a group whose devices they can
    /// change, whether the file names the flag or not. `None` when there is none.
    pub(super) fn moves(&self, state: &State, project: &str) -> Option<Moves> {
        self.compared(state, project, false)
    }

    /// What the decision hooks are asked about beside the changes themselves: the settings
    /// that the changes bring to turn a flag on for a device, where they change who a group
    /// holds. `None` when they change no group's devices.
    pub(super) fn regrouping(&self, state: &State, project: &str) -> Option<Moves> {
        self.compared(state, project, true)
    }

    /// The comparison of `moves`, or, `asking`, that of `regrouping`.
    fn compared(&self, state: &State, project: &str, asking: bool) -> Option<Moves> {
        let mut flags: BTreeMap<&str, Flag> = BTreeMap::new();
        let mut regrouped = Regrouped::default();
        for change in &self.changes {
            let subject = change.subject.as_str();
            match &change.write {
                Write::Group(_) | Write::GroupDevices(_) | Write::GroupMatch(..) => {
                    let stored = || state.groups.get(subject).cloned().unwrap_or_default();
                    let groups = regrouped.groups.entry(subject.to_owned());
                    change.write.to_group(groups.or_insert_with(stored));
                }
                Write::Limits(_)
                | Write::Setting(..)
                | Write::Disable
                | Write::Freeze
                | Write::State(_) => {
                    let stored = || state.flags.get(subject).cloned().unwrap_or_else(unset);
                    change
                        .write
                        .to_flag(flags.entry(subject).or_insert_with(stored));
                }
                Write::DeviceValues(values) => {
                    regrouped.values.insert(subject.to_owned(), values.clone());
                }
                Write::Standing(..) => {
                    let stored = || state.standing.keys().cloned().collect();
                    let standing = regrouped.standing.get_or_insert_with(stored);
                    standing.insert(subject.to_owned());
                }
                Write::Field(field) if field.must_be_known() => {
                    regrouped.must_be_known.push(field.name.clone());
                }
                // A field's group mark acts at check-ins, and a template or the requirement at
                // the flags made from them, which are changes of their own.
                Write::Field(_)
                | Write::FieldGroups(_)
                | Write::FieldChoices(..)
                | Write::Template(..)
                | Write::RequireTemplates
                | Write::Flag { .. }
                | Write::Description(_)
                | Write::FlagValues(_)
                | Write::Attachment(_) => {}
            }
        }
        // A group the file does not name gains and loses devices by the values it gives them.
        let given: BTreeSet<&String> = regrouped.values.values().flat_map(Values::keys).collect();
        for (name, group) in &state.groups {
            let asks = |condition: &Condition| given.contains(&condition.field);
            if !regrouped.groups.contains_key(name) && group.conditions.iter().any(asks) {
                regrouped.groups.insert(name.clone(), group.clone());
            }
        }
        // A standing exclusion added, or one whose devices change, reaches every flag.
        let excluding = regrouped.standing.is_some()
            || (regrouped.groups.keys()).any(|group| state.standing.contains_key(group));
        for (name, flag) in &state.flags {
            if excluding {
                flags.entry(name).or_insert_with(|| flag.clone());
                continue;
            }
            let mut settings = flag.settings.keys();
            let decided =
                flag.state == Lifecycle::Active.as_str() && !flag.disabled && !flag.frozen;
            if decided
                && !flags.contains_key(name.as_str())
                && settings.any(|(scope, id)| scope == "group" && regrouped.groups.contains_key(id))
            {
                flags.insert(name, flag.clone());
            }
        }
        if asking && regrouped.groups.is_empty() {
            return None;
        }
        let listed = asking
            .then(|| self.regrouped_devices(state, &regrouped))
            .flatten();
        let flags: Vec<(&str, Option<&Flag>, Option<&Flag>)> = flags
            .iter()
            .map(|(name, after)| (*name, state.flags.get(*name), Some(after)))
            .collect();
        (!flags.is_empty()).then(|| {
            let moves = Moves::of(project, &flags, regrouped);
            match (asking, listed) {
                (false, _) => moves,
                (true, None) => moves.asking(),
                (true, Some(listed)) => moves.asking().listed(listed),
            }
        })
    }

    /// The only devices whose groups the changes can change: those a group lists, as it is
    /// and as they leave it, and those they give values. `None` when a group's conditions
    /// change, which any device can come to meet or stop meeting.
    fn regrouped_devices(&self, state: &State, regrouped: &Regrouped) -> Option<BTreeSet<String>> {
        if self
            .changes
            .iter()
            .any(|change| matches!(change.write, Write::GroupMatch(..)))
        {
            return None;
        }
        let mut devices: BTreeSet<String> = regrouped.values.keys().cloned().collect();
        for (name, group) in &regrouped.groups {
            devices.extend(group.devices.iter().cloned());
            let stored = state.groups.get(name).into_iter();
            devices.extend(stored.flat_map(|group| group.devices.iter().cloned()));
        }
        Some(devices)
    }
}

impl Write {
    /// Makes of `group` what this change leaves.
    fn to_group(&self, group: &mut Group) {
        match self {
            Write::GroupDevices(devices) => group.devices = devices.iter().cloned().collect(),
            Write::GroupMatch(conditions, any) => {
                group.conditions.clone_from(conditions);
                group.any = *any;
            }
            _ => {}
        }
    }

    /// Makes of `flag` what this change leaves, as far as that decides what devices run.
    fn to_flag(&self, flag: &mut Flag) {
        match self {
            Write::Limits(limits) => flag.limits = limits.clone(),
            Write::Setting(scope, id, value) => {
                let target = ((*scope).to_owned(), id.clone());
                flag.settings.insert(target, value.clone());
            }
            Write::Disable => flag.disabled = true,
            Write::Freeze => flag.frozen = true,
            Write::State(to) => {
                to.as_str().clone_into(&mut flag.state);
                // As `lifecycle::write_state` does.
                flag.frozen = false;
            }
            _ => {}
        }
    }
}

/// A flag as it is made, before anything is set.
fn unset() -> Flag {
    Flag {
        state: Lifecycle::Active.as_str().to_owned(),
        ..Flag::default()
    }
}
