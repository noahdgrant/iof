//! What closing, reopening, deleting, freezing or unfreezing a flag does to the fleet,
//! counted before it is done (IOF-266). See "Warnings before a move" in `design/lifecycle.md`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use iof_protocol::report::FlagState;
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::AnyConnection;

pub(super) use super::export::Flag;
use super::lifecycle::{self, Declaration, Lifecycle};
use super::{Error, FirmwareLimit, Limits, StoredLimit, add_limit};
use crate::database;
use crate::freezes;
use crate::reports::{self, DeviceFlag};
use crate::resolve::{self, Inputs};

/// What a move does, over every device of the project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(super) struct Effect {
    /// Devices it turns the flag on and off for, at their next check-in.
    pub turns_on: u64,
    pub turns_off: u64,
    /// Devices that report the flag reverted. One that has not been retried keeps it off.
    pub reverted: u64,
    /// Devices it is on for now and not yet proven on: on trial, or on and not yet reported.
    pub on_trial: u64,
    pub not_yet_reported: u64,
    /// Devices whose last full report declares the flag, in all and by firmware version.
    pub declaring: u64,
    #[serde(serialize_with = "by_version")]
    pub versions: BTreeMap<Option<String>, u64>,
}

impl Effect {
    /// What closing the flag `name` as `to`, or reopening it, does, as a sentence.
    pub(super) fn told(&self, name: &str, to: Lifecycle) -> String {
        let devices = |count: u64| match count {
            1 => "1 device".to_owned(),
            _ => format!("{count} devices"),
        };
        let turns = match (self.turns_on, self.turns_off) {
            (0, 0) => "on or off for no device".to_owned(),
            (on, 0) => format!("on for {}", devices(on)),
            (0, off) => format!("off for {}", devices(off)),
            (on, off) => format!("on for {} and off for {}", devices(on), devices(off)),
        };
        let mut told = format!("{} turns it {turns}", doing(name, to));
        if self.declaring > 0 {
            told += &format!("; {}", lifecycle::who_declares(name, &self.versions));
        }
        told + unproven(to)
    }

    /// The same for a caller that may not read devices, so is not told of them.
    pub(super) fn untold(name: &str, to: Lifecycle) -> String {
        format!(
            "{} can turn it {} for devices that declare it; how many takes the permission \
             devices.read{}",
            doing(name, to),
            match to {
                Lifecycle::Kept => "on",
                Lifecycle::Dropped => "off",
                Lifecycle::Active => "on or off",
            },
            unproven(to)
        )
    }
}

/// The move of the flag `name` to the state `to`, in words.
fn doing(name: &str, to: Lifecycle) -> String {
    match to {
        Lifecycle::Active => format!("reopening the flag \"{name}\""),
        Lifecycle::Kept | Lifecycle::Dropped => {
            format!("closing the flag \"{name}\" as {}", to.as_str())
        }
    }
}

/// What closing a flag as kept means beyond the devices that declare it (IOF-266).
fn unproven(to: Lifecycle) -> &'static str {
    match to {
        Lifecycle::Kept => {
            "; firmware without the flag runs the behaviour with no automatic revert, on devices \
             that reverted it too"
        }
        Lifecycle::Active | Lifecycle::Dropped => "",
    }
}

/// Counts by firmware version, as the API lists them.
fn listed(versions: &BTreeMap<Option<String>, u64>) -> Vec<Value> {
    versions
        .iter()
        .map(|(version, devices)| json!({"firmware_version": version, "devices": devices}))
        .collect()
}

fn by_version<S: serde::Serializer>(
    versions: &BTreeMap<Option<String>, u64>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    listed(versions).serialize(serializer)
}

/// What the devices of a project say of some of its flags.
pub(super) struct Fleet {
    devices: Vec<Declaration>,
    /// The groups of each device, of those that set one of the flags.
    groups: HashMap<String, Vec<String>>,
    /// What each device last reported of each flag.
    reported: HashMap<String, HashMap<String, DeviceFlag>>,
    /// The devices that keep each flag that is frozen before or after the move.
    kept: HashMap<String, HashSet<String>>,
}

impl Fleet {
    /// Reads what [`Fleet::moved`] needs for each of `flags`, each with the flag as it is
    /// before and after the move.
    pub(super) async fn read(
        connection: &mut AnyConnection,
        project: &str,
        flags: &[(&str, Vec<&Flag>)],
    ) -> Result<Self, Error> {
        let mut set: BTreeSet<&str> = BTreeSet::new();
        let mut reported = HashMap::new();
        let mut kept = HashMap::new();
        for (name, settings) in flags {
            for flag in settings {
                let groups = flag.settings.keys().filter(|(scope, _)| scope == "group");
                set.extend(groups.map(|(_, group)| group.as_str()));
            }
            let of_flag = reports::flag_on_devices(connection, project, name).await?;
            reported.insert((*name).to_owned(), of_flag);
            if settings.iter().any(|flag| flag.frozen) {
                let devices = freezes::kept(connection, project, name).await?;
                kept.insert((*name).to_owned(), devices);
            }
        }
        let mut groups: HashMap<String, Vec<String>> = HashMap::new();
        if !set.is_empty() {
            let members: Vec<(String, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
                "SELECT device_id, group_name FROM group_members WHERE project = $1 AND {}",
                database::of_groups(connection, "$2")
            )))
            .bind(project)
            .bind(json!(set).to_string())
            .fetch_all(&mut *connection)
            .await?;
            for (device, group) in members {
                groups.entry(device).or_default().push(group);
            }
        }
        Ok(Self {
            devices: lifecycle::declarations(connection, project).await?,
            groups,
            reported,
            kept,
        })
    }

    /// How many devices keep the flag `name`, when it is frozen before or after the move.
    pub(super) fn keeps(&self, name: &str) -> u64 {
        self.kept
            .get(name)
            .map_or(0, |devices| devices.len() as u64)
    }

    /// What changing the flag `name` from `before` to `after` does. `None` is no flag.
    pub(super) fn moved(&self, name: &str, before: Option<&Flag>, after: Option<&Flag>) -> Effect {
        let (before, after) = (before.map(Rules::of), after.map(Rules::of));
        let nothing = HashMap::new();
        let reported = self.reported.get(name).unwrap_or(&nothing);
        let mut effect = Effect::default();
        for device in &self.devices {
            let declared = device.flags.iter().any(|flag| flag == name);
            let reported = reported.get(&device.id);
            let on = |rules: &Option<Rules>| {
                rules
                    .as_ref()
                    .is_some_and(|rules| rules.on(name, device, declared, reported, self))
            };
            let (was, is) = (on(&before), on(&after));
            effect.turns_on += u64::from(is && !was);
            effect.turns_off += u64::from(was && !is);
            match reported.map(|flag| flag.state) {
                Some(FlagState::Reverted) => effect.reverted += 1,
                Some(FlagState::OnTrial) => effect.on_trial += 1,
                Some(FlagState::Confirmed) => {}
                Some(FlagState::Off) | None => effect.not_yet_reported += u64::from(was),
            }
            if declared {
                effect.declaring += 1;
                let version = device.firmware_version.clone();
                *effect.versions.entry(version).or_default() += 1;
            }
        }
        effect
    }
}

/// A flag as it decides for each device.
struct Rules<'a> {
    /// What is the same on every device.
    inputs: Inputs,
    flag: &'a Flag,
}

impl<'a> Rules<'a> {
    fn of(flag: &'a Flag) -> Self {
        let mut inputs = Inputs {
            closed: resolve::closed(&flag.state),
            disabled: flag.disabled,
            ..Inputs::default()
        };
        for FirmwareLimit { exact, min, max } in &flag.limits.firmware {
            let kind = match exact {
                Some(_) => "firmware_exact",
                None => "firmware_range",
            };
            let (exact, min, max) = (exact.clone(), min.clone(), max.clone());
            let limit = (String::new(), kind.to_owned(), exact, min, max);
            add_limit(&mut inputs, limit);
        }
        inputs.hardware_limits = flag.limits.hardware.clone();
        Self { inputs, flag }
    }

    fn on(
        &self,
        name: &str,
        device: &Declaration,
        declared: bool,
        reported: Option<&DeviceFlag>,
        fleet: &Fleet,
    ) -> bool {
        if !declared {
            return false;
        }
        let setting = |scope: &str, id: &str| {
            let value = self.flag.settings.get(&(scope.to_owned(), id.to_owned()))?;
            Some(resolve::setting_for(value, name, &device.id))
        };
        let keeps = || {
            let kept = fleet.kept.get(name);
            kept.is_some_and(|kept| kept.contains(&device.id))
        };
        let inputs = Inputs {
            declared,
            frozen: self.flag.frozen.then(keeps),
            hardware_revision: device.hardware_revision.clone(),
            firmware_version: device.firmware_version.clone(),
            reverted_without_retry: reported.is_some_and(|flag| flag.reverted_without_retry),
            device_setting: setting("device", &device.id),
            group_settings: fleet
                .groups
                .get(&device.id)
                .into_iter()
                .flatten()
                .filter_map(|group| setting("group", group))
                .collect(),
            all_devices_setting: setting("all", ""),
            ..self.inputs.clone()
        };
        resolve::resolve(&inputs).is_on()
    }
}

/// One flag as it is stored, but for what does not decide what devices run.
pub(super) async fn stored(
    connection: &mut AnyConnection,
    project: &str,
    name: &str,
) -> Result<Flag, Error> {
    let mut flag = Flag {
        state: lifecycle::state_of(connection, project, name)
            .await?
            .unwrap_or_default(),
        ..Flag::default()
    };
    let disabled: Option<String> =
        sqlx::query_scalar("SELECT flag FROM disabled_flags WHERE project = $1 AND flag = $2")
            .bind(project)
            .bind(name)
            .fetch_optional(&mut *connection)
            .await?;
    flag.disabled = disabled.is_some();
    flag.frozen = freezes::current(connection, project, name).await?.is_some();
    let limits: Vec<StoredLimit> = sqlx::query_as(
        "SELECT flag, kind, value, range_min, range_max FROM flag_limits
         WHERE project = $1 AND flag = $2 ORDER BY id",
    )
    .bind(project)
    .bind(name)
    .fetch_all(&mut *connection)
    .await?;
    for limit in limits {
        flag.limits.add(limit);
    }
    let settings: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT scope, scope_id, value FROM settings WHERE project = $1 AND flag = $2",
    )
    .bind(project)
    .bind(name)
    .fetch_all(connection)
    .await?;
    for (scope, id, value) in settings {
        flag.settings.insert((scope, id), value);
    }
    Ok(flag)
}

impl Limits {
    /// Takes one limit as it is stored.
    pub(super) fn add(&mut self, (_, kind, value, min, max): StoredLimit) {
        if kind == "hardware" {
            self.hardware.extend(value);
        } else {
            let exact = value;
            self.firmware.push(FirmwareLimit { exact, min, max });
        }
    }
}
