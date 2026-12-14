//! A flag's lifecycle state and the stale report (IOF-263 to IOF-267). See
//! `design/lifecycle.md`.

use std::collections::{BTreeMap, HashMap, HashSet};

use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{Extension, Path, Query, State};
use axum::response::IntoResponse;
use axum::routing::{get, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{Any, AnyConnection, Transaction};

use super::{Answer, Api, Body, Error, allowed, may_own, no_content, unlimited};
use crate::conditions;
use crate::keys::Caller;
use crate::roles::{self, Permission};

/// The state a retired flag has, which it never leaves.
pub(super) const RETIRED: &str = "retired";

const DAY: i64 = 24 * 60 * 60 * 1000;

pub(super) fn routes() -> Router<Api> {
    Router::new()
        .route("/v1/flags/{name}/state", put(set_state))
        .route("/v1/stale-flags", get(stale_flags))
}

#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Lifecycle {
    Active,
    MadeDefault,
    Deprecated,
    Retired,
}

impl Lifecycle {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Lifecycle::Active => "active",
            Lifecycle::MadeDefault => "made_default",
            Lifecycle::Deprecated => "deprecated",
            Lifecycle::Retired => RETIRED,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NewState {
    state: Lifecycle,
    /// Retires a flag that devices still declare.
    #[serde(default)]
    force: bool,
}

/// Refuses a flag that is retired, which nothing changes (IOF-265).
pub(super) async fn not_retired(
    connection: &mut AnyConnection,
    project: &str,
    flag: &str,
) -> Result<(), Error> {
    if state_of(connection, project, flag).await?.as_deref() == Some(RETIRED) {
        return Err(Error::Conflict(unchangeable(flag)));
    }
    Ok(())
}

/// Why a retired flag is not changed.
pub(super) fn unchangeable(flag: &str) -> String {
    format!("the flag \"{flag}\" is retired: it is off on every device and can't be changed")
}

/// The flag's state, or `None` when there is no such flag.
pub(super) async fn state_of(
    connection: &mut AnyConnection,
    project: &str,
    flag: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT state FROM flags WHERE project = $1 AND name = $2")
        .bind(project)
        .bind(flag)
        .fetch_optional(connection)
        .await
}

/// Refuses whatever this move would be refused for, and returns what the change log would
/// say of it, or `None` for a move to the state the flag is in.
pub(super) async fn may_move(
    transaction: &mut Transaction<'static, Any>,
    caller: &Caller,
    name: &str,
    asked: &NewState,
) -> Result<Option<Value>, Error> {
    unlimited(caller, Permission::FlagsDelete)?;
    if asked.force && asked.state != Lifecycle::Retired {
        return Err(Error::BadRequest(
            "\"force\" is only for retiring a flag".to_owned(),
        ));
    }
    may_own(transaction, caller, name).await?;
    not_retired(transaction, &caller.project, name).await?;
    let from = state_of(transaction, &caller.project, name)
        .await?
        .unwrap_or_default();
    let to = asked.state.as_str();
    if from == to {
        return Ok(None);
    }
    let mut detail = json!({"flag": name, "state": to, "from": from});
    if asked.state == Lifecycle::Retired {
        let versions = declaring(transaction, &caller.project, name).await?;
        let devices: u64 = versions.values().sum();
        if devices > 0 && !asked.force {
            return Err(Error::Conflict(still_declared(name, &versions)));
        }
        detail["forced"] = json!(devices > 0);
        detail["devices"] = json!(devices);
    }
    Ok(Some(detail))
}

/// Stores the flag's state and when it moved to it.
pub(super) async fn write_state(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    flag: &str,
    state: &str,
    now: i64,
) -> Result<(), Error> {
    sqlx::query("UPDATE flags SET state = $1, state_since = $2 WHERE project = $3 AND name = $4")
        .bind(state)
        .bind(now)
        .bind(project)
        .bind(flag)
        .execute(&mut **transaction)
        .await?;
    Ok(())
}

/// Moves the flag to a state. Only retiring changes what a device runs, so no decision
/// hook is asked (IOF-224, IOF-264).
async fn set_state(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
    Body(asked): Body<NewState>,
) -> Answer {
    let Path(name) = name?;
    let mut transaction = api.begin().await?;
    let Some(detail) = may_move(&mut transaction, &caller, &name, &asked).await? else {
        return no_content();
    };
    let to = asked.state.as_str();
    write_state(&mut transaction, &caller.project, &name, to, (api.clock)()).await?;
    api.log(&mut transaction, &caller, "set_state", detail)
        .await?;
    transaction.commit().await?;
    no_content()
}

/// The devices whose last full report declares the flag, counted by firmware version.
async fn declaring(
    connection: &mut AnyConnection,
    project: &str,
    flag: &str,
) -> Result<BTreeMap<Option<String>, u64>, Error> {
    Ok(versions_declaring(
        &declarations(connection, project).await?,
        flag,
    ))
}

/// Those of `devices` that declare the flag, counted by firmware version.
pub(super) fn versions_declaring(
    devices: &[Declaration],
    flag: &str,
) -> BTreeMap<Option<String>, u64> {
    let mut versions = BTreeMap::new();
    for device in devices {
        if device.flags.iter().any(|name| name == flag) {
            *versions.entry(device.firmware_version.clone()).or_default() += 1;
        }
    }
    versions
}

/// A device's ID, firmware version, hardware revision and declared flags, as stored.
type DeclarationRow = (String, Option<String>, Option<String>, Option<String>);

/// What a device's last full report says it is and the flags it declares.
pub(super) struct Declaration {
    pub(super) id: String,
    pub(super) firmware_version: Option<String>,
    pub(super) hardware_revision: Option<String>,
    pub(super) flags: Vec<String>,
}

pub(super) async fn declarations(
    connection: &mut AnyConnection,
    project: &str,
) -> Result<Vec<Declaration>, Error> {
    let devices: Vec<DeclarationRow> = sqlx::query_as(
        "SELECT id, firmware_version, hardware_revision, declared_flags FROM devices
         WHERE project = $1",
    )
    .bind(project)
    .fetch_all(connection)
    .await?;
    devices
        .into_iter()
        .map(|(id, firmware_version, hardware_revision, declared)| {
            let declared: Vec<(String, bool)> = match declared {
                Some(text) => serde_json::from_str(&text)
                    .map_err(|error| Error::Internal(format!("declared flags: {error}")))?,
                None => Vec::new(),
            };
            Ok(Declaration {
                id,
                firmware_version,
                hardware_revision,
                flags: declared.into_iter().map(|(flag, _)| flag).collect(),
            })
        })
        .collect()
}

/// Why a flag that is still declared is not retired (IOF-266).
fn still_declared(flag: &str, versions: &BTreeMap<Option<String>, u64>) -> String {
    format!(
        "{}; retire it with force to turn it off on them",
        who_declares(flag, versions)
    )
}

/// How many devices declare the flag, and on which firmware.
pub(super) fn who_declares(flag: &str, versions: &BTreeMap<Option<String>, u64>) -> String {
    let devices: u64 = versions.values().sum();
    let listed: Vec<String> = versions
        .iter()
        .map(|(version, count)| format!("{} ({count})", version.as_deref().unwrap_or("unknown")))
        .collect();
    let (noun, verb) = if devices == 1 {
        ("device", "reports")
    } else {
        ("devices", "report")
    };
    format!(
        "{devices} {noun} still {verb} declaring the flag \"{flag}\", on firmware {}",
        listed.join(", ")
    )
}

/// What the caller counts as stale. IoF sets no default, so with none of these no flag is
/// stale (IOF-267).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stale {
    /// Days in the state after which a flag in it is stale.
    active_days: Option<u32>,
    made_default_days: Option<u32>,
    deprecated_days: Option<u32>,
    retired_days: Option<u32>,
    /// Stale when at least this percentage of the devices that declare it have it on.
    on_at_least: Option<u8>,
    /// Stale when at most this percentage of the devices that declare it have it on.
    on_at_most: Option<u8>,
    /// Stale when no device on this version or later declares it.
    not_declared_from: Option<String>,
}

impl Stale {
    fn check(&self) -> Result<(), Error> {
        if [self.on_at_least, self.on_at_most]
            .into_iter()
            .flatten()
            .any(|share| share > 100)
        {
            return Err(Error::BadRequest(
                "a share of devices is a whole number from 0 to 100".to_owned(),
            ));
        }
        match &self.not_declared_from {
            Some(version) if semver::Version::parse(version).is_err() => Err(Error::BadRequest(
                format!("\"{version}\" is not a semantic version"),
            )),
            _ => Ok(()),
        }
    }

    /// The criteria a flag meets. A retired flag is off for good, so only its age counts.
    fn met(&self, flag: &Measured) -> Vec<&'static str> {
        let mut met = Vec::new();
        let days = match flag.state.as_str() {
            "active" => self.active_days,
            "made_default" => self.made_default_days,
            "deprecated" => self.deprecated_days,
            _ => self.retired_days,
        };
        if days.is_some_and(|days| flag.age >= i64::from(days) * DAY) {
            met.push("age");
        }
        if flag.state == RETIRED {
            return met;
        }
        // A flag no device declares has no share.
        if flag.declaring > 0 {
            let on = flag.on * 100;
            if self
                .on_at_least
                .is_some_and(|share| on >= u64::from(share) * flag.declaring)
            {
                met.push("on_at_least");
            }
            if self
                .on_at_most
                .is_some_and(|share| on <= u64::from(share) * flag.declaring)
            {
                met.push("on_at_most");
            }
        }
        if let Some(from) = &self.not_declared_from {
            // A version that can't be compared may be a later one.
            let newer = flag.versions.keys().any(|version| {
                version.as_deref().is_none_or(|version| {
                    semver::Version::parse(version).is_err()
                        || conditions::version_order(version, from).is_ge()
                })
            });
            if !newer {
                met.push("not_declared_from");
            }
        }
        met
    }
}

/// What the report measures of one flag, over the devices the caller reaches.
struct Measured {
    state: String,
    age: i64,
    declaring: u64,
    on: u64,
    versions: BTreeMap<Option<String>, u64>,
}

async fn stale_flags(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    stale: Result<Query<Stale>, QueryRejection>,
) -> Answer {
    allowed(roles::permission(&caller, Permission::DevicesRead))?;
    let Query(stale) = stale.map_err(|rejection| Error::BadRequest(rejection.body_text()))?;
    stale.check()?;
    let now = (api.clock)();
    let listed = api
        .plugins
        .snapshots()
        .read(async move |transaction| measure(transaction, &caller, &stale, now).await)
        .await?;
    Ok(Json(json!({"flags": listed})).into_response())
}

/// Every flag with how long it has been in its state, the share of the devices declaring
/// it that report it on, the firmware versions that declare it, and which of the caller's
/// criteria it meets.
async fn measure(
    transaction: &mut Transaction<'static, Any>,
    caller: &Caller,
    stale: &Stale,
    now: i64,
) -> Result<Vec<Value>, Error> {
    let flags: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT name, state, coalesce(state_since, created_at) FROM flags
         WHERE project = $1 ORDER BY name",
    )
    .bind(&caller.project)
    .fetch_all(&mut **transaction)
    .await?;
    let devices = declarations(transaction, &caller.project).await?;
    let within = roles::reached(transaction, caller).await?;
    let on: HashSet<(String, String)> = sqlx::query_as(
        "SELECT device_id, flag FROM device_flags
         WHERE project = $1 AND state IN ('on_trial', 'confirmed')",
    )
    .bind(&caller.project)
    .fetch_all(&mut **transaction)
    .await?
    .into_iter()
    .collect();
    let mut reached = 0_u64;
    // By flag: how many declare it, how many of those have it on, and their versions.
    type Counts = (u64, u64, BTreeMap<Option<String>, u64>);
    let mut counts: HashMap<String, Counts> = HashMap::new();
    for device in devices {
        let Declaration {
            id,
            firmware_version: version,
            flags: declared,
            ..
        } = device;
        if within.as_ref().is_some_and(|ids| !ids.contains(&id)) {
            continue;
        }
        reached += 1;
        for flag in declared {
            let has_on = on.contains(&(id.clone(), flag.clone()));
            let (declaring, running, versions) = counts.entry(flag).or_default();
            *declaring += 1;
            *running += u64::from(has_on);
            *versions.entry(version.clone()).or_default() += 1;
        }
    }
    let listed = flags
        .into_iter()
        .map(|(name, state, since)| {
            let (declaring, on, versions) = counts.remove(&name).unwrap_or_default();
            let measured = Measured {
                state,
                age: now.saturating_sub(since).max(0),
                declaring,
                on,
                versions,
            };
            let met = stale.met(&measured);
            let versions: Vec<Value> = measured
                .versions
                .iter()
                .map(|(version, devices)| json!({"firmware_version": version, "devices": devices}))
                .collect();
            json!({
                "name": name,
                "state": measured.state,
                "state_since": since,
                "age_days": measured.age / DAY,
                "devices": reached,
                "declaring": declaring,
                "on": on,
                "on_percent": (declaring > 0).then(|| on * 100 / declaring),
                "versions": versions,
                "stale": met,
            })
        })
        .collect();
    Ok(listed)
}
