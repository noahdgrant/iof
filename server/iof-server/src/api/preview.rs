//! What a change to a flag reaches, without making it (IOF-320). A preview refuses what
//! the change itself would refuse before a decision hook is asked, and it writes nothing,
//! logs nothing and asks no hook.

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

/// What a flag becomes by a move whose effect is counted over the fleet.
enum Becomes {
    InState(Lifecycle),
    Frozen(bool),
    Deleted,
}

#[derive(Serialize)]
struct Preview {
    reach: &'static str,
    /// How many devices that is, for a caller that may read devices.
    #[serde(skip_serializing_if = "Option::is_none")]
    devices: Option<usize>,
    /// How many of them a percentage takes in.
    #[serde(rename = "in", skip_serializing_if = "Option::is_none")]
    taken_in: Option<usize>,
    /// What closing, reopening, deleting, freezing or unfreezing the flag does to them.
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
    let preview = api
        .plugins
        .snapshots()
        .read(async move |transaction| reached(transaction, &caller, &flag, &change).await)
        .await?;
    Ok(Json(preview).into_response())
}

/// Checks that the caller may make the change, and counts what it reaches.
async fn reached(
    transaction: &mut Transaction<'static, Any>,
    caller: &Caller,
    flag: &str,
    change: &Previewed,
) -> Result<Preview, Error> {
    let mut share = None;
    // For a move, what the flag becomes.
    let mut becomes: Option<Becomes> = None;
    let mut name_stays_taken = None;
    let reach = match change {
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
            reach
        }
        Previewed::Disable {} => {
            may_disable(transaction, caller, flag).await?;
            Reach::AllDevices
        }
        Previewed::Enable {} => {
            may_enable(transaction, caller, flag).await?;
            Reach::AllDevices
        }
        Previewed::Limits(limits) => {
            may_limit(transaction, caller, flag, limits).await?;
            Reach::AllDevices
        }
        Previewed::Retry(retry) => {
            let device = retry.device.as_deref();
            may_retry(transaction, caller, flag, device).await?;
            Reach::Reverted(device)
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
            becomes = Some(Becomes::InState(to));
            Reach::AllDevices
        }
        Previewed::Freeze {} => {
            may_freeze(transaction, caller, flag).await?;
            becomes = Some(Becomes::Frozen(true));
            Reach::AllDevices
        }
        Previewed::Unfreeze {} => {
            may_unfreeze(transaction, caller, flag).await?;
            becomes = Some(Becomes::Frozen(false));
            Reach::AllDevices
        }
        Previewed::Delete { force } => {
            let declared = lifecycle::may_delete(transaction, caller, flag, *force).await?;
            let was = lifecycle::was_declared(transaction, &caller.project, flag).await?;
            name_stays_taken = Some(was || !declared.is_empty());
            becomes = Some(Becomes::Deleted);
            Reach::AllDevices
        }
    };

    let counts = roles::has(caller, Permission::DevicesRead);
    let taken = |ids: &[String]| {
        share.map(|share| {
            ids.iter()
                .filter(|id| resolve::takes_in(flag, id, share))
                .count()
        })
    };
    let (reach, devices, taken_in) = match reach {
        Reach::AllDevices if counts => {
            let ids = reached_devices(transaction, caller).await?;
            ("all_devices", Some(ids.len()), taken(&ids))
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
            ("group", Some(ids.len()), taken(&ids))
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
            let after = match to {
                Becomes::Deleted => None,
                Becomes::Frozen(frozen) => Some(moves::Flag {
                    frozen,
                    ..before.clone()
                }),
                Becomes::InState(state) => Some(moves::Flag {
                    state: state.as_str().to_owned(),
                    frozen: false,
                    ..before.clone()
                }),
            };
            let flags = [(flag, Some(&before), after.as_ref())];
            let mut moves = Moves::of(project, &flags, Regrouped::default());
            while moves.slice(transaction).await? {}
            let (_, effect, keeps) = moves.found().next().expect("one flag is counted");
            let keeps = matches!(to, Becomes::Frozen(_)).then_some(keeps);
            (Some(effect), keeps)
        }
        _ => (None, None),
    };
    Ok(Preview {
        reach,
        devices,
        taken_in,
        effect,
        keeps,
        name_stays_taken,
    })
}
