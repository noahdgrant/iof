//! A project's standing exclusions: groups every flag of the project is off for (IOF-400).
//! Adding one only turns devices off and asks no hook; removing one is put to the decision
//! hooks, flag by flag. Both need `standing-exclusions.manage` and no limit to groups. See
//! "Standing exclusions" in `design/server.md`.

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::rejection::PathRejection;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{Any, AnyConnection, Transaction};

use super::export;
use super::hooks::{Needs, Proposed, Reach};
use super::lifecycle::held_by;
use super::moves::{Effect, Moves, Regrouped};
use super::{Answer, Api, Body, Error, allowed, group_exists, no_content, unlimited};
use crate::decision_hooks::Change;
use crate::keys::Caller;
use crate::resolve::{self, Outcome};
use crate::roles::{self, Permission};
use crate::standing;

/// The change log's actions, which `log` is also given by name so a test can find them, and
/// the type of the question a decision hook is asked about a removal for each flag it turns
/// on for some device.
pub(super) const ADDED: &str = "add_standing_exclusion";
pub(super) const REMOVED: &str = "remove_standing_exclusion";
pub(super) const QUESTION: &str = "standing_exclusion.removed";
/// The type of the question a hook is asked about a change to who a group holds that lets
/// devices out of a standing exclusion's group, for each flag it turns on for some of them,
/// and the action it is asked as, which is never logged.
pub(super) const LEFT_QUESTION: &str = "standing_exclusion.left";
pub(super) const LEFT: &str = "leave_standing_exclusion";

pub(super) fn routes() -> Router<Api> {
    Router::new()
        .route("/v1/standing-exclusions", get(list))
        .route("/v1/standing-exclusions/{group}", put(add).delete(remove))
        .route("/v1/standing-exclusions/{group}/preview", post(preview))
}

/// A new standing exclusion, or a new note for one.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewExclusion {
    /// Why the project holds the group off every flag, shown beside it.
    why: String,
}

/// A change to the standing exclusions that a preview counts.
#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(tag = "change", rename_all = "snake_case", deny_unknown_fields)]
enum Previewed {
    Add {},
    Remove {},
}

/// What adding or removing a standing exclusion does to one flag.
#[derive(Serialize)]
struct OfFlag {
    flag: String,
    effect: Effect,
    /// The flag is closed as kept: it stays off on the group's devices only while their
    /// firmware still has the flag's check.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    closed_as_kept: bool,
}

#[derive(Serialize)]
struct Preview {
    group: String,
    /// The devices the group holds, whether or not they have checked in.
    devices: u64,
    /// Each flag it turns on or off for some device, by name.
    flags: Vec<OfFlag>,
    /// For an addition, the flags closed as kept that it reaches, and what that means.
    #[serde(skip_serializing_if = "Option::is_none")]
    closed_as_kept: Option<ClosedAsKept>,
}

#[derive(Serialize)]
struct ClosedAsKept {
    flags: Vec<String>,
    note: &'static str,
}

/// What a standing exclusion means for a flag closed as kept.
const KEPT_NOTE: &str = "a flag closed as kept stays off on these devices only while their \
                         firmware still has the flag's check: firmware that drops it runs the \
                         behaviour whatever IoF says";

/// Refuses a caller that can't manage standing exclusions.
fn manages(caller: &Caller) -> Result<(), Error> {
    unlimited(caller, Permission::StandingExclusionsManage)
}

/// The exclusions, and to a caller that may read devices and is limited to no groups, the
/// devices each holds, the open flags it keeps from closing as kept, and the devices they
/// hold in all.
async fn list(State(api): State<Api>, Extension(caller): Extension<Caller>) -> Answer {
    allowed(roles::any(&caller))?;
    let counts =
        roles::permission(&caller, Permission::DevicesRead).is_ok() && caller.groups.is_none();
    if !counts {
        let mut connection = api.pool.acquire().await?;
        let listed = standing::list(&mut connection, &caller.project).await?;
        return Ok(Json(json!({"standing_exclusions": listed})).into_response());
    }
    // Counted in one snapshot, so the counts agree with each other and no check-in waits.
    let answer = api
        .plugins
        .snapshots()
        .read(async move |transaction| {
            let project = &caller.project;
            let listed = standing::list(transaction, project).await?;
            let open = open_flags(transaction, project).await?;
            let mut counted = Vec::new();
            for exclusion in listed {
                let devices: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM group_members WHERE project = $1 AND group_name = $2",
                )
                .bind(project)
                .bind(&exclusion.group)
                .fetch_one(&mut **transaction)
                .await?;
                let group = BTreeSet::from([exclusion.group.clone()]);
                let declared = held_by(transaction, project, &group, None).await?;
                let keeps_open = declared.keys().filter(|flag| open.contains(*flag)).count();
                let mut shown = json!(exclusion);
                shown["devices"] = json!(devices);
                shown["keeps_open"] = json!(keeps_open);
                counted.push(shown);
            }
            let held = standing::held(transaction, project).await?.len();
            Ok::<_, Error>(json!({"standing_exclusions": counted, "devices": held}))
        })
        .await?;
    Ok(Json(answer).into_response())
}

/// The project's flags that are not closed, which closing as kept could still close.
async fn open_flags(
    connection: &mut AnyConnection,
    project: &str,
) -> Result<BTreeSet<String>, Error> {
    let flags: Vec<(String, String)> =
        sqlx::query_as("SELECT name, state FROM flags WHERE project = $1")
            .bind(project)
            .fetch_all(connection)
            .await?;
    Ok(flags
        .into_iter()
        .filter(|(_, state)| resolve::closed(state).is_none())
        .map(|(name, _)| name)
        .collect())
}

/// Adds the group as a standing exclusion, or gives one a new note. It only turns devices
/// off, so no decision hook is asked.
async fn add(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    group: Result<Path<String>, PathRejection>,
    Body(new): Body<NewExclusion>,
) -> Answer {
    let Path(group) = group?;
    manages(&caller)?;
    let why = new.why.trim();
    if why.is_empty() {
        return Err(Error::BadRequest(
            "a standing exclusion needs a note of why, in \"why\"".to_owned(),
        ));
    }
    let mut transaction = api.begin().await?;
    group_exists(&mut transaction, &caller.project, &group).await?;
    let project = caller.project.clone();
    let was = standing::of_group(&mut transaction, &project, &group).await?;
    let now = (api.clock)();
    standing::add(&mut transaction, &project, &group, why, (&caller.name, now)).await?;
    let mut detail = json!({"group": group, "why": why});
    if let Some(was) = &was {
        detail["was"] = json!(was.why);
    }
    api.log(&mut transaction, &caller, "add_standing_exclusion", detail)
        .await?;
    let added = standing::of_group(&mut transaction, &project, &group).await?;
    transaction.commit().await?;
    let status = match was {
        Some(_) => StatusCode::OK,
        None => StatusCode::CREATED,
    };
    Ok((status, Json(added)).into_response())
}

/// Removes the standing exclusion of the group, once the decision hooks allow each flag it
/// turns on for some device.
async fn remove(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    group: Result<Path<String>, PathRejection>,
) -> Answer {
    let Path(group) = group?;
    manages(&caller)?;
    let mut transaction = api.begin().await?;
    let project = caller.project.clone();
    let Some(was) = standing::of_group(&mut transaction, &project, &group).await? else {
        return Err(not_one(&group));
    };
    let mut proposed = Vec::new();
    if super::hooks::any(&mut transaction, &project).await? {
        for (flag, effect, _) in effects(&mut transaction, &project, &group, false).await? {
            let detail = json!({"flag": flag, "group": group, "turns_on": effect.turns_on});
            let change = Change::RemoveStandingExclusion;
            proposed.push(Proposed::new(&flag, REMOVED, detail, change));
        }
    }
    const PERMISSIONS: &[Permission] = &[Permission::StandingExclusionsManage];
    let needs = Needs {
        permissions: PERMISSIONS,
        reach: Reach::Unlimited,
        flag: None,
    };
    let (mut transaction, caller) = api.decided(transaction, &caller, needs, proposed).await?;
    if !standing::remove(&mut transaction, &project, &group).await? {
        return Err(not_one(&group));
    }
    let detail = json!({"group": group, "why": was.why});
    api.log(
        &mut transaction,
        &caller,
        "remove_standing_exclusion",
        detail,
    )
    .await?;
    transaction.commit().await?;
    no_content()
}

fn not_one(group: &str) -> Error {
    Error::NotFound(format!("the group \"{group}\" is not a standing exclusion"))
}

/// What adding or removing the standing exclusion of the group does, without doing it. It
/// refuses what the change would but for a hook's denial, and asks no hook.
async fn preview(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    group: Result<Path<String>, PathRejection>,
    Body(change): Body<Previewed>,
) -> Answer {
    let Path(group) = group?;
    manages(&caller)?;
    allowed(roles::permission(&caller, Permission::DevicesRead))?;
    let preview = api
        .plugins
        .snapshots()
        .read(async move |transaction| {
            let project = &caller.project;
            group_exists(transaction, project, &group).await?;
            let is_one = standing::of_group(transaction, project, &group).await?;
            let adding = change == Previewed::Add {};
            if !adding && is_one.is_none() {
                return Err(not_one(&group));
            }
            let devices: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM group_members WHERE project = $1 AND group_name = $2",
            )
            .bind(project)
            .bind(&group)
            .fetch_one(&mut **transaction)
            .await?;
            let found = effects(transaction, project, &group, adding).await?;
            let flags: Vec<OfFlag> = found
                .into_iter()
                .map(|(flag, effect, closed_as_kept)| OfFlag {
                    flag,
                    effect,
                    closed_as_kept,
                })
                .collect();
            let kept: Vec<String> = flags
                .iter()
                .filter(|of| of.closed_as_kept)
                .map(|of| of.flag.clone())
                .collect();
            let closed_as_kept = (adding && !kept.is_empty()).then_some(ClosedAsKept {
                flags: kept,
                note: KEPT_NOTE,
            });
            Ok::<_, Error>(Preview {
                group,
                devices: u64::try_from(devices).unwrap_or_default(),
                flags,
                closed_as_kept,
            })
        })
        .await?;
    Ok(Json(preview).into_response())
}

/// Of each flag that adding (`adding`) or removing the standing exclusion of `group` turns
/// on or off for some device, its name, the effect and whether it is closed as kept.
async fn effects(
    connection: &mut AnyConnection,
    project: &str,
    group: &str,
    adding: bool,
) -> Result<Vec<(String, Effect, bool)>, Error> {
    let state = export::State::read(connection, project).await?;
    let mut after: BTreeSet<String> = standing::groups(connection, project).await?;
    match adding {
        true => drop(after.insert(group.to_owned())),
        false => drop(after.remove(group)),
    }
    let flags: Vec<(&str, Option<&export::Flag>, Option<&export::Flag>)> = state
        .flags
        .iter()
        .map(|(name, flag)| (name.as_str(), Some(flag), Some(flag)))
        .collect();
    let regrouped = Regrouped {
        standing: Some(after),
        ..Regrouped::default()
    };
    let mut moves = Moves::of(project, &flags, regrouped);
    while moves.slice(connection).await? {}
    Ok(moves
        .found()
        .filter(|(_, effect, _)| effect.turns_on > 0 || effect.turns_off > 0)
        .map(|(flag, effect, _)| {
            let kept = state
                .flags
                .get(&flag)
                .map(|flag| resolve::closed(&flag.state));
            let kept = kept == Some(Some(Outcome::Kept));
            (flag, effect, kept)
        })
        .collect())
}

/// A change by an operator to who groups hold, written in a loop: `begin` gives the
/// transaction to write it in, and `written` the transaction and caller to finish it with,
/// or `None` to write it again in the next. Where the change lets a device out of a standing
/// exclusion's group, the caller must also be able to manage standing exclusions, and each
/// flag it turns on for some of those devices is put to the decision hooks; once they allow
/// it, it is written again (IOF-400).
pub(super) struct Regrouping<'a> {
    api: &'a Api,
    caller: Caller,
    /// The change log's action of the change, given to the hooks.
    change: &'static str,
    /// Who the standing exclusions held before it was written.
    before: BTreeMap<String, String>,
    /// The transaction to write it in once the hooks allowed it.
    allowed: Option<Transaction<'static, Any>>,
    asked: bool,
}

impl<'a> Regrouping<'a> {
    pub(super) fn new(api: &'a Api, caller: &Caller, change: &'static str) -> Self {
        Self {
            api,
            caller: caller.clone(),
            change,
            before: BTreeMap::new(),
            allowed: None,
            asked: false,
        }
    }

    /// The transaction to write the change in.
    pub(super) async fn begin(&mut self) -> Result<Transaction<'static, Any>, Error> {
        let mut transaction = match self.allowed.take() {
            Some(allowed) => allowed,
            None => self.api.begin().await?,
        };
        self.before = standing::held(&mut transaction, &self.caller.project).await?;
        Ok(transaction)
    }

    /// The transaction the change is written in and the caller as it stands there, or
    /// `None` where the hooks were asked and it is to be written again.
    pub(super) async fn written(
        &mut self,
        mut transaction: Transaction<'static, Any>,
    ) -> Result<Option<(Transaction<'static, Any>, Caller)>, Error> {
        let project = self.caller.project.clone();
        let before = std::mem::take(&mut self.before);
        if before.is_empty() {
            return Ok(Some((transaction, self.caller.clone())));
        }
        let after = standing::held(&mut transaction, &project).await?;
        let released: BTreeMap<String, String> = before
            .into_iter()
            .filter(|(device, _)| !after.contains_key(device))
            .collect();
        if released.is_empty() {
            return Ok(Some((transaction, self.caller.clone())));
        }
        manages(&self.caller)?;
        if self.asked || !super::hooks::any(&mut transaction, &project).await? {
            return Ok(Some((transaction, self.caller.clone())));
        }
        let groups: BTreeSet<String> = released.values().cloned().collect();
        let state = export::State::read(&mut transaction, &project).await?;
        let flags: Vec<(&str, Option<&export::Flag>, Option<&export::Flag>)> = state
            .flags
            .iter()
            .map(|(name, flag)| (name.as_str(), Some(flag), Some(flag)))
            .collect();
        let mut moves = Moves::of(&project, &flags, Regrouped::default()).released(released);
        while moves.slice(&mut transaction).await? {}
        let proposed: Vec<Proposed> = moves
            .found()
            .filter(|(_, effect, _)| effect.turns_on > 0)
            .map(|(flag, effect, _)| {
                let detail = json!({
                    "flag": flag,
                    "groups": groups,
                    "turns_on": effect.turns_on,
                    "change": self.change,
                });
                Proposed::new(&flag, LEFT, detail, Change::RemoveStandingExclusion)
            })
            .collect();
        if proposed.is_empty() {
            return Ok(Some((transaction, self.caller.clone())));
        }
        // The hooks are asked with nothing written.
        drop(transaction);
        const PERMISSIONS: &[Permission] = &[
            Permission::GroupsManage,
            Permission::StandingExclusionsManage,
        ];
        let needs = Needs {
            permissions: PERMISSIONS,
            reach: Reach::Unlimited,
            flag: None,
        };
        let transaction = self.api.begin().await?;
        let (allowed, caller) = self
            .api
            .decided(transaction, &self.caller, needs, proposed)
            .await?;
        self.allowed = Some(allowed);
        self.caller = caller;
        self.asked = true;
        Ok(None)
    }
}
