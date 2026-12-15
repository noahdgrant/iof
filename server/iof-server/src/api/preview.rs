//! What a change to a flag reaches and does to devices, without making it (IOF-320). A
//! preview refuses what the change itself would refuse before a decision hook is asked, and
//! it writes nothing, logs nothing and asks no hook. What it does is counted as an import's
//! changes are, by [`Moves`].

use axum::extract::rejection::PathRejection;
use axum::extract::{Extension, Path, State};
use axum::response::IntoResponse;
use axum::routing::post;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use sqlx::{Any, Transaction};

use super::freeze::{may_freeze, may_unfreeze};
use super::lifecycle::{self, Lifecycle};
use super::moves::{self, Effect, Moves, Regrouped};
use super::{
    Answer, Api, Body, Error, Limits, NewRetry, SettingValue, may_disable, may_enable, may_limit,
    may_retry, may_set, reached_devices,
};
use crate::keys::Caller;
use crate::must_know;
use crate::reports;
use crate::resolve;
use crate::roles::{self, Permission};

pub(super) fn routes() -> Router<Api> {
    Router::new().route("/v1/flags/{name}/preview", post(preview))
}

/// A change to a flag, with what the route that makes it takes.
#[derive(Deserialize)]
#[serde(tag = "change", rename_all = "snake_case", deny_unknown_fields)]
enum Previewed {
    /// For all devices, unless a group or a device is named.
    Set {
        value: SettingValue,
        group: Option<String>,
        device: Option<String>,
    },
    Disable {},
    Enable {},
    Limits(Limits),
    Retry(NewRetry),
    Close {
        outcome: Closing,
    },
    Reopen {},
    Freeze {},
    Unfreeze {},
    Delete {
        #[serde(default)]
        force: bool,
    },
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Closing {
    Kept,
    Dropped,
}

/// The devices a change is about.
enum Reach<'a> {
    /// Every device that has checked in.
    AllDevices,
    /// The devices a group holds, whether or not they have checked in.
    Group(&'a str),
    Device,
    /// The devices that reverted the flag, or the one named if it did.
    Reverted(Option<&'a str>),
}

/// What a flag becomes by a change, whose effect is counted over the fleet.
enum Becomes {
    InState(Lifecycle),
    Frozen(bool),
    Deleted,
    /// Its setting for a scope and its ID, or none.
    Set(&'static str, String, Option<String>),
    Disabled,
    /// Enabled, keeping its settings and its freeze or clearing them.
    Enabled {
        keeps: bool,
    },
    Limited(Limits),
}

/// How many of the devices a percentage decides for it picks.
#[derive(Serialize)]
struct Picked {
    #[serde(rename = "in")]
    taken_in: usize,
    devices: usize,
}

#[derive(Serialize)]
struct Preview {
    reach: &'static str,
    /// How many devices that is, for a caller that may read devices.
    #[serde(skip_serializing_if = "Option::is_none")]
    devices: Option<usize>,
    /// For a percentage, how many devices it decides for and how many of them it picks: a
    /// group's members, or for all devices those no group or device setting decides for.
    #[serde(skip_serializing_if = "Option::is_none")]
    picked: Option<Picked>,
    /// What the change does to the devices of the project: how many it turns the flag on
    /// and off for. None for a retry.
    #[serde(skip_serializing_if = "Option::is_none")]
    effect: Option<Effect>,
    /// For a freeze or its end, how many devices the freeze keeps the flag on.
    #[serde(skip_serializing_if = "Option::is_none")]
    keeps: Option<u64>,
    /// For a deletion, whether the name stays taken.
    #[serde(skip_serializing_if = "Option::is_none")]
    name_stays_taken: Option<bool>,
}

async fn preview(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
    Body(change): Body<Previewed>,
) -> Answer {
    let Path(flag) = name?;
    let restores = api.restore_on_enable;
    let preview = api
        .plugins
        .snapshots()
        .read(async move |transaction| {
            reached(transaction, &caller, &flag, &change, restores).await
        })
        .await?;
    Ok(Json(preview).into_response())
}

/// Checks that the caller may make the change, and counts what it reaches and does.
async fn reached(
    transaction: &mut Transaction<'static, Any>,
    caller: &Caller,
    flag: &str,
    change: &Previewed,
    restores: bool,
) -> Result<Preview, Error> {
    let mut share = None;
    let mut name_stays_taken = None;
    let (reach, becomes) = match change {
        Previewed::Set {
            value,
            group,
            device,
        } => {
            let (scope, scope_id, reach) = match (group, device) {
                (Some(_), Some(_)) => {
                    return Err(Error::BadRequest(
                        "a setting is for a group or a device, not both".to_owned(),
                    ));
                }
                (Some(group), None) => ("group", group.as_str(), Reach::Group(group)),
                (None, Some(device)) if device.is_empty() => {
                    return Err(Error::BadRequest("a device ID cannot be empty".to_owned()));
                }
                (None, Some(device)) => ("device", device.as_str(), Reach::Device),
                (None, None) => ("all", "", Reach::AllDevices),
            };
            may_set(transaction, caller, flag, scope, scope_id, *value).await?;
            if let SettingValue::Percentage(percentage) = value {
                share = Some(*percentage);
            }
            let set = Becomes::Set(scope, scope_id.to_owned(), value.stored());
            (reach, Some(set))
        }
        Previewed::Disable {} => {
            may_disable(transaction, caller, flag).await?;
            (Reach::AllDevices, Some(Becomes::Disabled))
        }
        Previewed::Enable {} => {
            may_enable(transaction, caller, flag).await?;
            // As enabling does: a closed flag keeps its settings, and so does any where the
            // server restores them.
            let state = lifecycle::state_of(transaction, &caller.project, flag).await?;
            let closed = state.as_deref().and_then(resolve::closed).is_some();
            let keeps = restores || closed;
            (Reach::AllDevices, Some(Becomes::Enabled { keeps }))
        }
        Previewed::Limits(limits) => {
            may_limit(transaction, caller, flag, limits).await?;
            (Reach::AllDevices, Some(Becomes::Limited(limits.clone())))
        }
        Previewed::Retry(retry) => {
            let device = retry.device.as_deref();
            may_retry(transaction, caller, flag, device).await?;
            (Reach::Reverted(device), None)
        }
        Previewed::Close { .. } | Previewed::Reopen {} => {
            let to = match change {
                Previewed::Close {
                    outcome: Closing::Kept,
                } => Lifecycle::Kept,
                Previewed::Close {
                    outcome: Closing::Dropped,
                } => Lifecycle::Dropped,
                _ => Lifecycle::Active,
            };
            lifecycle::may_move(transaction, caller, flag, to).await?;
            (Reach::AllDevices, Some(Becomes::InState(to)))
        }
        Previewed::Freeze {} => {
            may_freeze(transaction, caller, flag).await?;
            (Reach::AllDevices, Some(Becomes::Frozen(true)))
        }
        Previewed::Unfreeze {} => {
            may_unfreeze(transaction, caller, flag).await?;
            (Reach::AllDevices, Some(Becomes::Frozen(false)))
        }
        Previewed::Delete { force } => {
            let declared = lifecycle::may_delete(transaction, caller, flag, *force).await?;
            let was = lifecycle::was_declared(transaction, &caller.project, flag).await?;
            name_stays_taken = Some(was || !declared.is_empty());
            (Reach::AllDevices, Some(Becomes::Deleted))
        }
    };

    let counts = roles::has(caller, Permission::DevicesRead);
    let picked = |ids: &[String]| {
        share.map(|share| Picked {
            taken_in: ids
                .iter()
                .filter(|id| resolve::takes_in(flag, id, share))
                .count(),
            devices: ids.len(),
        })
    };
    let (reach, devices, picked) = match reach {
        Reach::AllDevices if counts => {
            let ids = reached_devices(transaction, caller).await?;
            let picked = match share {
                Some(_) => picked(&remaining(transaction, caller, flag, &ids).await?),
                None => None,
            };
            ("all_devices", Some(ids.len()), picked)
        }
        Reach::AllDevices => ("all_devices", None, None),
        Reach::Group(group) if counts => {
            let ids: Vec<String> = sqlx::query_scalar(
                "SELECT device_id FROM group_members WHERE project = $1 AND group_name = $2",
            )
            .bind(&caller.project)
            .bind(group)
            .fetch_all(&mut **transaction)
            .await?;
            ("group", Some(ids.len()), picked(&ids))
        }
        Reach::Group(_) => ("group", None, None),
        Reach::Device => ("device", counts.then_some(1), None),
        Reach::Reverted(device) => {
            let reach = device.map_or("reverted", |_| "device");
            let reverted = if counts {
                let groups = caller.groups.as_deref();
                let project = &caller.project;
                let count = reports::retriable(transaction, project, flag, device, groups);
                Some(count.await? as usize)
            } else {
                None
            };
            (reach, reverted, None)
        }
    };
    let (effect, keeps) = match becomes {
        Some(to) if counts => {
            let project = &caller.project;
            let before = moves::stored(transaction, project, flag).await?;
            let keeps = matches!(to, Becomes::Frozen(_));
            let after = becoming(&before, to);
            let flags = [(flag, Some(&before), after.as_ref())];
            let mut moves = Moves::of(project, &flags, Regrouped::default());
            // A caller limited to groups is told only of the devices it reaches.
            if caller.groups.is_some() {
                moves = moves.only(reached_devices(transaction, caller).await?);
            }
            while moves.slice(transaction).await? {}
            let (_, effect, kept) = moves.found().next().expect("one flag is counted");
            (Some(effect), keeps.then_some(kept))
        }
        _ => (None, None),
    };
    Ok(Preview {
        reach,
        devices,
        picked,
        effect,
        keeps,
        name_stays_taken,
    })
}

/// The flag `before` as the change makes it, or `None` once it is deleted.
fn becoming(before: &moves::Flag, to: Becomes) -> Option<moves::Flag> {
    let mut after = before.clone();
    match to {
        Becomes::Deleted => return None,
        Becomes::Frozen(frozen) => after.frozen = frozen,
        Becomes::InState(state) => {
            after.state = state.as_str().to_owned();
            after.frozen = false;
        }
        Becomes::Set(scope, id, value) => {
            let key = (scope.to_owned(), id);
            match value {
                Some(value) => drop(after.settings.insert(key, value)),
                None => drop(after.settings.remove(&key)),
            }
        }
        Becomes::Disabled => after.disabled = true,
        Becomes::Enabled { keeps } => {
            after.disabled = false;
            if !keeps {
                after.settings.clear();
                after.frozen = false;
            }
        }
        Becomes::Limited(limits) => after.limits = limits,
    }
    Some(after)
}

/// Of the devices `ids`, those that no setting of the flag for a group or a device decides
/// for, and no missing field that must be known, and so the setting for all devices does.
async fn remaining(
    transaction: &mut Transaction<'static, Any>,
    caller: &Caller,
    flag: &str,
    ids: &[String],
) -> Result<Vec<String>, Error> {
    let decided: Vec<String> = sqlx::query_scalar(
        "SELECT scope_id FROM settings
         WHERE project = $1 AND flag = $2 AND scope = 'device'
         UNION
         SELECT m.device_id FROM group_members m
         JOIN settings s ON s.project = m.project AND s.scope = 'group'
             AND s.scope_id = m.group_name
         WHERE m.project = $1 AND s.flag = $2",
    )
    .bind(&caller.project)
    .bind(flag)
    .fetch_all(&mut **transaction)
    .await?;
    let mut decided: std::collections::HashSet<String> = decided.into_iter().collect();
    decided.extend(must_know::held_devices(transaction, &caller.project, flag).await?);
    Ok(ids
        .iter()
        .filter(|id| !decided.contains(*id))
        .cloned()
        .collect())
}
