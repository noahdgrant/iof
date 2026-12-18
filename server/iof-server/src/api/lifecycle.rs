//! A flag's lifecycle state and the stale report (IOF-263 to IOF-267). See
//! `design/lifecycle.md`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{Extension, Path, Query, State};
use axum::response::IntoResponse;
use axum::routing::{get, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{Any, AnyConnection, Transaction};

use super::hooks::{Needs, Proposed, Reach};
use super::{Answer, Api, Body, Error, allowed, may_change, may_own, no_content, unlimited};
use crate::conditions;
use crate::decision_hooks::Change;
use crate::freezes;
use crate::keys::Caller;
use crate::resolve::{self, Outcome};
use crate::roles::{self, Permission};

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
    Kept,
    Dropped,
}

impl Lifecycle {
    /// Every state, in the order a refusal lists them.
    pub(super) const ALL: [Lifecycle; 3] = [Lifecycle::Active, Lifecycle::Kept, Lifecycle::Dropped];

    pub(super) fn as_str(self) -> &'static str {
        match self {
            Lifecycle::Active => "active",
            Lifecycle::Kept => "kept",
            Lifecycle::Dropped => "dropped",
        }
    }

    /// What moving a flag to this state needs. Closing as dropped only turns it off.
    pub(super) fn permissions(self) -> &'static [Permission] {
        match self {
            Lifecycle::Dropped => &[Permission::FlagsClose],
            Lifecycle::Active | Lifecycle::Kept => {
                &[Permission::FlagsClose, Permission::FlagsSetAll]
            }
        }
    }

    /// What moving a flag from the stored state `from` to this one does, or why the flag
    /// must be reopened first.
    pub(super) fn moved(self, flag: &str, from: &str) -> Result<Moved, String> {
        match (resolve::closed(from), self) {
            (Some(Outcome::Kept), Lifecycle::Kept)
            | (Some(Outcome::Dropped), Lifecycle::Dropped)
            | (None, Lifecycle::Active) => Ok(Moved::Nowhere),
            (None, Lifecycle::Kept) | (Some(Outcome::Dropped), Lifecycle::Active) => {
                Ok(Moved::CanTurnOn)
            }
            (None, Lifecycle::Dropped) | (Some(Outcome::Kept), Lifecycle::Active) => {
                Ok(Moved::TurnsOff)
            }
            (Some(_), Lifecycle::Kept | Lifecycle::Dropped) => Err(format!(
                "the flag \"{flag}\" is closed as {from}: reopen it before closing it as {}",
                self.as_str()
            )),
        }
    }
}

/// What a move does to the devices that declare the flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Moved {
    /// The flag is in that state already.
    Nowhere,
    /// It can turn the flag on, so decision hooks are asked about it (IOF-264).
    CanTurnOn,
    /// It only takes devices toward off (IOF-224).
    TurnsOff,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewState {
    state: Lifecycle,
}

/// The lifecycle states in which a flag takes a change (IOF-265).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Takes {
    /// Active only, such as a setting, which a closed flag does not use.
    Active,
    /// All but dropped, such as disabling: one closed as kept is on.
    NotDropped,
    /// Any, such as its limits and owners.
    Any,
}

impl Takes {
    /// Refuses the change to a flag in the stored state `state`.
    pub(super) fn check(self, flag: &str, state: &str) -> Result<(), String> {
        match (self, resolve::closed(state)) {
            (Takes::Any, _) | (_, None) | (Takes::NotDropped, Some(Outcome::Kept)) => Ok(()),
            (Takes::Active, Some(Outcome::Kept)) => Err(format!(
                "the flag \"{flag}\" is closed as kept: it is on whatever its settings say, and \
                 they can't be changed until it is reopened"
            )),
            (_, Some(Outcome::Dropped)) => Err(format!(
                "the flag \"{flag}\" is closed as dropped: it is off on every device until it is \
                 reopened"
            )),
        }
    }
}

/// Refuses a flag whose state does not take the change.
pub(super) async fn takes(
    connection: &mut AnyConnection,
    project: &str,
    flag: &str,
    takes: Takes,
) -> Result<(), Error> {
    let state = state_of(connection, project, flag).await?;
    takes
        .check(flag, state.as_deref().unwrap_or_default())
        .map_err(Error::Conflict)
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

/// Refuses whatever this move would be refused for before a hook is asked, and returns
/// what it needs and what it does.
pub(super) async fn may_move<'a>(
    transaction: &mut Transaction<'static, Any>,
    caller: &Caller,
    name: &'a str,
    to: Lifecycle,
) -> Result<(Needs<'a>, Moved), Error> {
    let needs = Needs::of_flag(to.permissions(), Reach::Unlimited, name, Takes::Any);
    needs.access(transaction, caller).await?;
    may_own(transaction, caller, name).await?;
    let from = state_of(transaction, &caller.project, name)
        .await?
        .unwrap_or_default();
    let moved = to.moved(name, &from).map_err(Error::Conflict)?;
    if to == Lifecycle::Kept && moved != Moved::Nowhere {
        let held = held_declaring(transaction, &caller.project, &[name]).await?;
        if let Some((group, devices)) = held.into_values().next() {
            return Err(Error::Conflict(kept_refused(name, &group, devices)));
        }
    }
    Ok((needs, moved))
}

/// Why the flag can't be closed as kept while the standing exclusion of `group` holds
/// `devices` devices that declare it (IOF-400).
pub(super) fn kept_refused(flag: &str, group: &str, devices: u64) -> String {
    let devices = match devices {
        1 => "1 device that declares".to_owned(),
        many => format!("{many} devices that declare"),
    };
    format!(
        "the flag \"{flag}\" can't be closed as kept: the standing exclusion \"{group}\" holds \
         {devices} it, and firmware without the flag's check would run it there; \
         close it as dropped, or remove the exclusion first"
    )
}

/// Of `flags`, each that a standing exclusion holds a device declaring, with the first such
/// group by name and how many of its devices declare the flag (IOF-400).
pub(super) async fn held_declaring(
    connection: &mut AnyConnection,
    project: &str,
    flags: &[&str],
) -> Result<BTreeMap<String, (String, u64)>, Error> {
    let groups = crate::standing::groups(connection, project).await?;
    held_by(connection, project, &groups, Some(flags)).await
}

/// Of `flags`, or of every flag when `None`, each that one of `groups` holds a device
/// declaring, with the first such group by name and how many of its devices declare it.
pub(super) async fn held_by(
    connection: &mut AnyConnection,
    project: &str,
    groups: &BTreeSet<String>,
    flags: Option<&[&str]>,
) -> Result<BTreeMap<String, (String, u64)>, Error> {
    if groups.is_empty() {
        return Ok(BTreeMap::new());
    }
    let sql = format!(
        "SELECT m.group_name, d.declared_flags FROM group_members m
         JOIN devices d ON d.project = m.project AND d.id = m.device_id
         WHERE m.project = $1 AND {} ORDER BY m.group_name",
        crate::database::of_groups(connection, "$2")
    );
    let names = serde_json::to_string(groups).expect("names are JSON");
    let rows: Vec<(String, Option<String>)> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(project)
        .bind(names)
        .fetch_all(connection)
        .await?;
    let mut held: BTreeMap<String, (String, u64)> = BTreeMap::new();
    for (group, stored) in rows {
        for flag in declared(stored.as_deref())? {
            if flags.is_some_and(|flags| !flags.contains(&flag.as_str())) {
                continue;
            }
            let (first, devices) = held.entry(flag).or_insert_with(|| (group.clone(), 0));
            if *first == group {
                *devices += 1;
            }
        }
    }
    Ok(held)
}

/// What the change log says of a move.
async fn detail(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    name: &str,
    to: Lifecycle,
) -> Result<Value, Error> {
    let from = state_of(transaction, project, name).await?;
    let devices: u64 = declaring(transaction, project, name).await?.values().sum();
    let mut detail = json!({"flag": name, "state": to.as_str(), "from": from, "devices": devices});
    if freezes::current(transaction, project, name)
        .await?
        .is_some()
    {
        detail["unfrozen"] = json!(true);
    }
    Ok(detail)
}

/// Stores the flag's state and when it moved to it. Closing a flag ends its freeze
/// (IOF-265).
pub(super) async fn write_state(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    flag: &str,
    state: &str,
    now: i64,
) -> Result<(), Error> {
    freezes::end(transaction, project, flag).await?;
    sqlx::query("UPDATE flags SET state = $1, state_since = $2 WHERE project = $3 AND name = $4")
        .bind(state)
        .bind(now)
        .bind(project)
        .bind(flag)
        .execute(&mut **transaction)
        .await?;
    Ok(())
}

/// Closes the flag, or reopens it (IOF-264).
async fn set_state(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
    Body(asked): Body<NewState>,
) -> Answer {
    let Path(name) = name?;
    let to = asked.state;
    let mut transaction = api.begin().await?;
    let (needs, moved) = may_move(&mut transaction, &caller, &name, to).await?;
    let asking = match moved {
        Moved::Nowhere => return no_content(),
        Moved::TurnsOff => Vec::new(),
        Moved::CanTurnOn => {
            let asking = detail(&mut transaction, &caller.project, &name, to).await?;
            vec![Proposed::new(&name, "set_state", asking, Change::Move)]
        }
    };
    let (mut transaction, caller) = api.decided(transaction, &caller, needs, asking).await?;
    // A standing exclusion may have been added while the hooks decided.
    if to == Lifecycle::Kept {
        let held = held_declaring(&mut transaction, &caller.project, &[&name]).await?;
        if let Some((group, devices)) = held.into_values().next() {
            return Err(Error::Conflict(kept_refused(&name, &group, devices)));
        }
    }
    // Counted again, since devices went on checking in while the hooks decided.
    let detail = detail(&mut transaction, &caller.project, &name, to).await?;
    let now = (api.clock)();
    write_state(&mut transaction, &caller.project, &name, to.as_str(), now).await?;
    api.log(&mut transaction, &caller, "set_state", detail)
        .await?;
    transaction.commit().await?;
    api.clear_freezes();
    no_content()
}

// Deleting a flag made by mistake: IOF-94.

/// Refuses whatever deleting the flag would be refused for, and returns how many devices
/// declare it, by firmware version.
pub(super) async fn may_delete(
    transaction: &mut Transaction<'static, Any>,
    caller: &Caller,
    flag: &str,
    force: bool,
) -> Result<BTreeMap<Option<String>, u64>, Error> {
    unlimited(caller, Permission::FlagsDelete)?;
    may_change(transaction, caller, flag, Takes::Any).await?;
    let versions = declaring(transaction, &caller.project, flag).await?;
    if !versions.is_empty() && !force {
        let who = if roles::has(caller, Permission::DevicesRead) {
            who_declares(flag, &versions)
        } else {
            format!("devices still report declaring the flag \"{flag}\"")
        };
        return Err(Error::Conflict(format!(
            "{who}; close the flag to finish with it, or delete it with force to turn it off on \
             them"
        )));
    }
    Ok(versions)
}

/// Whether the name of `flag` stays taken once it is deleted: a device that has declared it
/// may come back, and would get the answer of another flag of that name.
pub(super) async fn was_declared(
    connection: &mut AnyConnection,
    project: &str,
    flag: &str,
) -> Result<bool, sqlx::Error> {
    let declared: Option<i64> =
        sqlx::query_scalar("SELECT declared FROM flags WHERE project = $1 AND name = $2")
            .bind(project)
            .bind(flag)
            .fetch_optional(connection)
            .await?;
    Ok(declared == Some(1))
}

/// Deletes the flag with its settings, limits and retries (the schema cascades), and keeps
/// its name taken when a device `declares` it now or ever did.
pub(super) async fn delete(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    flag: &str,
    declares: bool,
    now: i64,
) -> Result<(), Error> {
    if declares || was_declared(transaction, project, flag).await? {
        sqlx::query("INSERT INTO deleted_flags (project, name, deleted_at) VALUES ($1, $2, $3)")
            .bind(project)
            .bind(flag)
            .bind(now)
            .execute(&mut **transaction)
            .await?;
    }
    sqlx::query("DELETE FROM flags WHERE project = $1 AND name = $2")
        .bind(project)
        .bind(flag)
        .execute(&mut **transaction)
        .await?;
    Ok(())
}

/// The names of the project's deleted flags that stay taken.
pub(super) async fn taken(
    connection: &mut AnyConnection,
    project: &str,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT name FROM deleted_flags WHERE project = $1")
        .bind(project)
        .fetch_all(connection)
        .await
}

/// Why a deleted flag's name is not used again.
pub(super) fn never_again(name: &str) -> String {
    format!(
        "the name \"{name}\" was a flag's that devices have declared, so it is never used again \
         in this project: a device that still has that firmware would get the new flag's answer"
    )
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

/// A device's ID, firmware version and declared flags, as stored.
type DeclarationRow = (String, Option<String>, Option<String>);

/// What a device's last full report says it runs and the flags it declares.
pub(super) struct Declaration {
    pub(super) id: String,
    pub(super) firmware_version: Option<String>,
    pub(super) flags: Vec<String>,
}

pub(super) async fn declarations(
    connection: &mut AnyConnection,
    project: &str,
) -> Result<Vec<Declaration>, Error> {
    let devices: Vec<DeclarationRow> = sqlx::query_as(
        "SELECT id, firmware_version, declared_flags FROM devices
         WHERE project = $1",
    )
    .bind(project)
    .fetch_all(connection)
    .await?;
    devices
        .into_iter()
        .map(|(id, firmware_version, declared)| {
            Ok(Declaration {
                id,
                firmware_version,
                flags: self::declared(declared.as_deref())?,
            })
        })
        .collect()
}

/// The flags a device's stored declaration names.
pub(super) fn declared(stored: Option<&str>) -> Result<Vec<String>, Error> {
    let Some(text) = stored else {
        return Ok(Vec::new());
    };
    let declared: Vec<(String, bool)> = serde_json::from_str(text)
        .map_err(|error| Error::Internal(format!("declared flags: {error}")))?;
    Ok(declared.into_iter().map(|(flag, _)| flag).collect())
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
    kept_days: Option<u32>,
    dropped_days: Option<u32>,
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
            Some(version) if !conditions::is_version(version) => {
                Err(Error::BadRequest(format!("\"{version}\" is not a version")))
            }
            _ => Ok(()),
        }
    }

    /// The criteria a flag meets. A closed flag is judged by its age and by the firmware that
    /// still declares it, since what is on no longer says whether it is done.
    fn met(&self, flag: &Measured) -> Vec<&'static str> {
        let mut met = Vec::new();
        let closed = resolve::closed(&flag.state);
        let days = match closed {
            None => self.active_days,
            Some(Outcome::Kept) => self.kept_days,
            Some(Outcome::Dropped) => self.dropped_days,
        };
        if days.is_some_and(|days| flag.age >= i64::from(days) * DAY) {
            met.push("age");
        }
        // A flag no device declares has no share.
        if closed.is_none() && flag.declaring > 0 {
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
                    !conditions::is_version(version)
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
