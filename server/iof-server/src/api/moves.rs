//! What a change does to the fleet, counted before it is done: closing, reopening,
//! deleting, freezing or unfreezing a flag (IOF-266), and all that an import does (IOF-320).
//! See "Warnings before a move" in `design/lifecycle.md` and "The counts" in
//! `design/import.md`.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use iof_protocol::report::FlagState;
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::AnyConnection;

pub(super) use super::export::{Flag, Group};
use super::fields::Values;
use super::fleet::{self, DeviceRow, Gate, Part, Reported, Rules, Runs, places, read_reports};
use super::lifecycle::{self, Lifecycle};
use super::{Error, FirmwareLimit, Limits, StoredLimit, add_limit};
use crate::conditions::FIRMWARE_VERSION;
use crate::freezes;
use crate::must_know::Marked;
use crate::resolve::{self, GroupSetting, Inputs, Outcome};

/// What a change does to a flag, over every device of the project.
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
    /// Of the devices it turns on, what keeps each off now; of those it turns off, what
    /// keeps each off after it. A device several groups keep off counts under each.
    #[serde(serialize_with = "by_count")]
    pub kept_off_now: BTreeMap<KeptOff, u64>,
    #[serde(serialize_with = "by_count")]
    pub kept_off_after: BTreeMap<KeptOff, u64>,
}

/// What keeps a flag off on a device: the first step of resolution that decides it off, in
/// the order of the steps, so that of two counted alike the earlier is listed first. See
/// "Warnings before a move" in `design/lifecycle.md`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum KeptOff {
    /// A standing exclusion of the project, by its group (IOF-400).
    Standing {
        group: String,
    },
    /// The flag is closed as dropped.
    Dropped,
    /// The flag is not one the device can run: there is none, it is disabled, the device is
    /// outside its limits, or reverted it with no retry.
    NotOffered,
    /// The flag is frozen, and the device is not one it keeps.
    Frozen,
    /// The device's own setting.
    Device,
    /// A field that must be known and that the device has no value for (IOF-343).
    MissingField,
    /// A group set off, or to a percentage that leaves the device out, with its setting.
    Group {
        group: String,
        setting: String,
    },
    AllDevices,
    /// Nothing sets the flag for the device.
    NoSetting,
}

impl KeptOff {
    fn listed(&self, devices: u64) -> Value {
        let by = match self {
            Self::Dropped => "dropped",
            Self::NotOffered => "not_offered",
            Self::Frozen => "frozen",
            Self::Device => "device",
            Self::MissingField => "missing_field",
            Self::Standing { group } => {
                return json!({"by": "standing", "group": group, "devices": devices});
            }
            Self::Group { group, setting } => {
                return json!({"by": "group", "group": group, "setting": setting, "devices": devices});
            }
            Self::AllDevices => "all_devices",
            Self::NoSetting => "no_setting",
        };
        json!({"by": by, "devices": devices})
    }
}

/// What keeps devices off, the most devices first.
fn by_count<S: serde::Serializer>(
    kept: &BTreeMap<KeptOff, u64>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let mut counted: Vec<_> = kept.iter().collect();
    counted.sort_by(|(a, many), (b, more)| more.cmp(many).then_with(|| a.cmp(b)));
    let listed: Vec<Value> = counted
        .iter()
        .map(|(why, devices)| why.listed(**devices))
        .collect();
    listed.serialize(serializer)
}

/// What closing the flag `name` as `to`, or reopening it, can do, as a sentence. How many
/// devices that is is counted apart. A caller that may not read devices, which `counts` says,
/// is told what it takes.
pub(super) fn warned(name: &str, to: Lifecycle, counts: bool) -> String {
    format!(
        "{} can turn it {} for devices that declare it{}{}",
        doing(name, to),
        match to {
            Lifecycle::Kept => "on",
            Lifecycle::Dropped => "off",
            Lifecycle::Active => "on or off",
        },
        match counts {
            true => "",
            false => "; how many takes the permission devices.read",
        },
        unproven(to)
    )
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

/// A flag as it decides for each device.
struct Side {
    rules: Rules,
    /// Its settings for groups and for devices, by name and by ID.
    groups: HashMap<String, String>,
    devices: HashMap<String, String>,
}

impl Side {
    fn of(flag: &Flag) -> Self {
        let mut rules = Rules {
            inputs: Inputs {
                closed: resolve::closed(&flag.state),
                disabled: flag.disabled,
                hardware_limits: flag.limits.hardware.clone(),
                ..Inputs::default()
            },
            all_devices: None,
            frozen: flag.frozen,
        };
        for FirmwareLimit { exact, min, max } in &flag.limits.firmware {
            let kind = match exact {
                Some(_) => "firmware_exact",
                None => "firmware_range",
            };
            let (exact, min, max) = (exact.clone(), min.clone(), max.clone());
            let limit = (String::new(), kind.to_owned(), exact, min, max);
            add_limit(&mut rules.inputs, limit);
        }
        let mut groups = HashMap::new();
        let mut devices = HashMap::new();
        for ((scope, id), value) in &flag.settings {
            match scope.as_str() {
                "all" => rules.all_devices = Some(value.clone()),
                "group" => drop(groups.insert(id.clone(), value.clone())),
                _ => drop(devices.insert(id.clone(), value.clone())),
            }
        }
        Self {
            rules,
            groups,
            devices,
        }
    }

    /// Whether the flag `name` is on for `device`, which is in the groups `within`, lacks a
    /// field that must be known for the flag when `missing_field`, and whose gate is open.
    fn on(
        &self,
        name: &str,
        device: &str,
        within: &HashSet<&str>,
        missing_field: bool,
        keeps: impl FnOnce() -> bool,
    ) -> bool {
        self.rules.turns_on(keeps, || {
            let comes_to = |value: &String| resolve::setting_for(value, name, device);
            let own = self.devices.get(device).map(comes_to);
            let set = within.iter().filter_map(|group| self.groups.get(*group));
            let of_group = |value: &String| resolve::group_setting_for(value, name, device);
            let of_groups: Vec<_> = set.map(of_group).collect();
            let all = self.rules.all_devices.as_ref();
            // A percentage is worked out only where it decides: it is the one costly step.
            let all = all.filter(|_| own.is_none() && !missing_field && of_groups.is_empty());
            resolve::decided(own, missing_field, &of_groups, all.map(comes_to))
        })
    }

    /// What keeps the flag `name` off for `device`, which its settings decide off, as `on`
    /// takes them. Each of the groups that keep it off, where they do.
    fn kept_off(
        &self,
        name: &str,
        device: &str,
        within: &HashSet<&str>,
        missing_field: bool,
    ) -> Vec<KeptOff> {
        if self.devices.contains_key(device) {
            return vec![KeptOff::Device];
        }
        if missing_field {
            return vec![KeptOff::MissingField];
        }
        let set = within
            .iter()
            .filter_map(|group| self.groups.get_key_value(*group));
        let set: Vec<_> = set
            .map(|(group, value)| {
                (
                    group,
                    value,
                    resolve::group_setting_for(value, name, device),
                )
            })
            .collect();
        // A group set off decides before one whose percentage leaves the device out.
        let deciding = match set
            .iter()
            .any(|(.., setting)| *setting == GroupSetting::Off)
        {
            true => GroupSetting::Off,
            false => GroupSetting::NotTakenIn,
        };
        let groups: Vec<KeptOff> = set
            .into_iter()
            .filter(|(.., setting)| *setting == deciding)
            .map(|(group, value, _)| KeptOff::Group {
                group: group.clone(),
                setting: value.clone(),
            })
            .collect();
        match (groups.is_empty(), &self.rules.all_devices) {
            (false, _) => groups,
            (true, Some(_)) => vec![KeptOff::AllDevices],
            (true, None) => vec![KeptOff::NoSetting],
        }
    }

    /// The setting that turns the flag `name` on for `device`, which is in the groups
    /// `within`, where its settings decide that it is on: its own, the first group by name
    /// that takes it in, or all devices'. `None` where no setting decides, as for a flag
    /// closed as kept or frozen.
    fn turned_on_by(&self, name: &str, device: &str, within: &HashSet<&str>) -> Option<Target> {
        if self.rules.inputs.closed.is_some() || self.rules.frozen {
            return None;
        }
        if let Some(value) = self.devices.get(device) {
            return Some(("device".to_owned(), device.to_owned(), value.clone()));
        }
        let mut groups: Vec<(&str, &String)> = within
            .iter()
            .filter_map(|group| Some((*group, self.groups.get(*group)?)))
            .collect();
        if !groups.is_empty() {
            groups.sort_unstable();
            let taken_in = groups.into_iter().find(|(_, value)| {
                resolve::group_setting_for(value, name, device) == resolve::GroupSetting::On
            });
            let (group, value) = taken_in?;
            return Some(("group".to_owned(), group.to_owned(), value.clone()));
        }
        let all = self.rules.all_devices.clone()?;
        Some(("all".to_owned(), String::new(), all))
    }
}

/// A setting: its scope, the group's name or the device's ID, or nothing for all devices, and
/// its value.
pub(super) type Target = (String, String, String);

/// What a change does to who is in the groups.
#[derive(Default)]
pub(super) struct Regrouped {
    /// The groups it can change the devices of, as it leaves them.
    pub groups: BTreeMap<String, Group>,
    /// The field values it gives devices.
    pub values: HashMap<String, Values>,
    /// The fields it defines as ones that must be known.
    pub must_be_known: Vec<String>,
    /// A defined field that it makes one that must be known, or with false one that need not
    /// be, with the groups that use it as they are (IOF-407).
    pub must_know: Option<(String, bool)>,
    /// The project's standing exclusions as it leaves them, or `None` where it leaves them
    /// as they are (IOF-400).
    pub standing: Option<BTreeSet<String>>,
}

impl Regrouped {
    /// The fields its groups ask about.
    fn fields(&self) -> HashSet<&str> {
        let conditions = self.groups.values().flat_map(|group| &group.conditions);
        conditions
            .map(|condition| condition.field.as_str())
            .filter(|field| *field != FIRMWARE_VERSION)
            .collect()
    }

    /// Which of its groups come to hold the device, whose values are `now` before the change.
    fn holding<'a>(
        &'a self,
        (device, firmware, ..): &'a DeviceRow,
        now: Option<&'a Values>,
    ) -> impl Iterator<Item = &'a str> {
        let given = self.values.get(device);
        let value = move |field: &str| {
            if field == FIRMWARE_VERSION {
                return firmware.as_deref();
            }
            let given = given.and_then(|values| values.get(field));
            let value = given.or_else(|| now?.get(field));
            value.map(String::as_str)
        };
        self.groups
            .iter()
            .filter(move |(_, group)| group.holds(device, value))
            .map(|(name, _)| name.as_str())
    }
}

/// A count of what changing some flags does, under way: the devices are read once for all
/// of them, a part at a time.
pub(super) struct Moves {
    project: String,
    flags: Vec<String>,
    /// Each of `flags` before and after the change. `None` is no flag.
    sides: Vec<(Option<Side>, Option<Side>)>,
    regrouped: Regrouped,
    effects: Vec<Effect>,
    /// How many devices it turns some flag on or off for.
    moved: u64,
    /// How many devices keep each of `flags`, of those frozen before or after the change.
    keeps: Vec<u64>,
    /// The last device counted.
    after: String,
    /// Where it is asked, of each of `flags`, the settings that turn it on for a device it
    /// was off for, each with the first such device by ID.
    reached: Option<Vec<BTreeMap<Target, String>>>,
    /// The devices left to read, by ID, where they are not all of the project's.
    listed: Option<VecDeque<String>>,
    /// Where the change is already written, the devices it let out of a standing
    /// exclusion's group, each with the group that held it (IOF-400).
    released: BTreeMap<String, String>,
}

/// What devices that run the same have in common, and so is worked out once.
struct Alike {
    /// Of each flag, before and after the change.
    gates: Vec<(Gate, Gate)>,
    /// The same as if they declared every flag, where `Moves::reached` is asked.
    answers: Vec<(Gate, Gate)>,
    /// The places of the flags they declare.
    declared: Vec<usize>,
    devices: u64,
}

impl Moves {
    /// Of `flags`, each with how it is before and after the change.
    pub(super) fn of(
        project: &str,
        flags: &[(&str, Option<&Flag>, Option<&Flag>)],
        regrouped: Regrouped,
    ) -> Self {
        let sides = flags.iter();
        Self {
            project: project.to_owned(),
            flags: flags.iter().map(|(name, ..)| (*name).to_owned()).collect(),
            sides: sides
                .map(|(_, before, after)| (before.map(Side::of), after.map(Side::of)))
                .collect(),
            regrouped,
            effects: vec![Effect::default(); flags.len()],
            moved: 0,
            keeps: vec![0; flags.len()],
            after: String::new(),
            reached: None,
            listed: None,
            released: BTreeMap::new(),
        }
    }

    /// Counts a change already written that let the devices `released` out of the standing
    /// exclusions that held them, each named beside it: they count as held off before it.
    /// Only they are read.
    pub(super) fn released(mut self, released: BTreeMap<String, String>) -> Self {
        self.listed = Some(released.keys().cloned().collect());
        self.released = released;
        self
    }

    /// Reads only the devices `ids`: those the change can change, where they are known.
    pub(super) fn listed(mut self, ids: BTreeSet<String>) -> Self {
        self.listed = Some(ids.into_iter().collect());
        self
    }

    /// Finds the settings that turn each flag on for a device it was off for, whether the
    /// device declares the flag or not, of the devices whose groups or values the change
    /// changes: what the decision hooks are asked about. What it counts is then of those
    /// devices only.
    pub(super) fn asking(mut self) -> Self {
        self.reached = Some(vec![BTreeMap::new(); self.flags.len()]);
        self
    }

    /// Of each flag, the settings that turn it on for a device it was off for, and the first
    /// such device by ID, where `asking`.
    pub(super) fn reached(self) -> impl Iterator<Item = (String, BTreeMap<Target, String>)> {
        let reached = self.reached.unwrap_or_default();
        self.flags.into_iter().zip(reached)
    }

    /// How many devices the change turns some flag on or off for, each once.
    pub(super) fn moved(&self) -> u64 {
        self.moved
    }

    /// What the change does to each flag, and how many devices keep it.
    pub(super) fn found(self) -> impl Iterator<Item = (String, Effect, u64)> {
        let counted = self.flags.into_iter().zip(self.effects).zip(self.keeps);
        counted.map(|((flag, effect), keeps)| (flag, effect, keeps))
    }

    /// Counts the next devices, and says whether any may be left. Every device is counted
    /// once and whole, from one moment.
    pub(super) async fn slice(&mut self, connection: &mut AnyConnection) -> Result<bool, Error> {
        let (devices, until, ids) = match &mut self.listed {
            None => {
                let (devices, until) =
                    fleet::devices(connection, &self.project, &self.after).await?;
                (devices, until, None)
            }
            Some(listed) => {
                let next = listed.len().min(fleet::SLICE as usize);
                let ids = serde_json::to_string(&listed.drain(..next).collect::<Vec<_>>())
                    .expect("IDs are JSON");
                let devices = fleet::listed(connection, &self.project, &ids).await?;
                // More follow while any is left, and `after` stays where it is.
                let more = (!listed.is_empty()).then(|| self.after.clone());
                (devices, more, Some(ids))
            }
        };
        let part = Part {
            project: &self.project,
            flags: &self.flags,
            after: &self.after,
            until: until.as_deref(),
            ids: ids.as_deref(),
        };

        // The groups as they are, and those the change makes others of. The standing
        // exclusions hold a device off every flag, before and after the change.
        let standing_before = crate::standing::groups(connection, &self.project).await?;
        let standing_after = self.regrouped.standing.as_ref();
        let standing_after = standing_after.unwrap_or(&standing_before).clone();
        let sides = self.sides.iter().flat_map(|(a, b)| a.iter().chain(b));
        let set = sides.flat_map(|side| side.groups.keys());
        let set = set.chain(&standing_before).chain(&standing_after);
        let set: HashSet<&str> = set.map(String::as_str).collect();
        let mut within: HashMap<String, HashSet<String>> = HashMap::new();
        for (group, device) in part.members(connection, &set).await? {
            within.entry(device).or_default().insert(group);
        }
        // What a device must have a value for, or each flag is off on it, as things are
        // and as the change leaves them.
        let marked = Marked::read(connection, part.project).await?;
        let mut later_marked = marked.clone();
        later_marked.mark(self.regrouped.must_be_known.iter().cloned());
        if let Some((field, must)) = &self.regrouped.must_know {
            later_marked
                .change(connection, part.project, field, *must)
                .await?;
        }
        for (name, group) in &self.regrouped.groups {
            later_marked.regroup(name, &group.conditions);
        }
        let needed = |side: &Option<Side>, marked: &Marked| {
            let groups = side.iter().flat_map(|side| &side.groups);
            marked.needed(groups.map(|(group, value)| (group.as_str(), value.as_str())))
        };
        let needed: Vec<(BTreeSet<String>, BTreeSet<String>)> = self
            .sides
            .iter()
            .map(|(before, after)| (needed(before, &marked), needed(after, &later_marked)))
            .collect();
        // A device held off for want of a value can be let go by a condition that no longer
        // asks for it, whatever its groups.
        let needs_change = needed.iter().any(|(before, after)| before != after);
        let mut asked = self.regrouped.fields();
        let both = needed.iter().flat_map(|(a, b)| a.iter().chain(b));
        asked.extend(both.map(String::as_str));
        let values = part.values(connection, &asked).await?;

        let frozen = |side: &Option<Side>| side.as_ref().is_some_and(|side| side.rules.frozen);
        // A flag frozen before or after is turned on by no setting, so what its freeze keeps
        // is not asked.
        let asking = self.reached.is_some();
        let frozen = |side: &Option<Side>| !asking && frozen(side);
        let mut kept = match self.sides.iter().any(|(before, _)| frozen(before)) {
            true => part.kept(connection).await?,
            false => vec![HashSet::new(); self.flags.len()],
        };
        let sides = self.sides.iter().zip(&self.flags);
        let freezing: Vec<(usize, &str)> = sides
            .enumerate()
            .filter(|(_, ((before, after), _))| frozen(after) && !frozen(before))
            .map(|(flag, (_, name))| (flag, name.as_str()))
            .collect();
        if !freezing.is_empty() {
            let names: Vec<&str> = freezing.iter().map(|(_, name)| *name).collect();
            let within = (part.after, part.until);
            let on = freezes::on_between(connection, part.project, &names, within).await?;
            for ((flag, _), devices) in freezing.iter().zip(on) {
                kept[*flag] = devices;
            }
        }
        for (keeps, kept) in self.keeps.iter_mut().zip(&kept) {
            *keeps += kept.len() as u64;
        }

        let mut reports = part.reports(connection).await?;
        let places = places(&self.flags);
        let mut alike: HashMap<Runs, Alike> = HashMap::new();
        let mut told: HashMap<String, Vec<Option<Reported>>> = HashMap::new();
        let nowhere = HashSet::new();
        for device in &devices {
            let id = device.0.as_str();
            let now = within.get(id).unwrap_or(&nowhere);
            let now: HashSet<&str> = now.iter().map(String::as_str).collect();
            let untouched = |group: &&str| !self.regrouped.groups.contains_key(*group);
            let later: HashSet<&str> = now
                .iter()
                .copied()
                .filter(untouched)
                .chain(self.regrouped.holding(device, values.get(id)))
                .collect();
            // Only a device whose groups, values or fields that must be known change can be
            // turned on by that.
            let held = |within: &HashSet<&str>, standing: &BTreeSet<String>| -> Vec<KeptOff> {
                let holding = standing
                    .iter()
                    .filter(|group| within.contains(group.as_str()));
                let holding = holding.map(|group| KeptOff::Standing {
                    group: group.clone(),
                });
                holding.collect()
            };
            let held_before = match self.released.get(id) {
                Some(group) => vec![KeptOff::Standing {
                    group: group.clone(),
                }],
                None => held(&now, &standing_before),
            };
            let held_after = held(&later, &standing_after);
            let (free_before, free_after) = (held_before.is_empty(), held_after.is_empty());
            if asking
                && !needs_change
                && now == later
                && held_before == held_after
                && !self.regrouped.values.contains_key(id)
            {
                continue;
            }
            let runs = fleet::runs(device);
            let alike = match alike.entry(runs) {
                Entry::Occupied(known) => known.into_mut(),
                Entry::Vacant(new) => new.insert(Alike::of(&self.sides, &places, device, asking)?),
            };
            alike.devices += 1;
            let reported = reports.remove(id).unwrap_or_default();
            let reported = told
                .entry(reported)
                .or_insert_with_key(|text| read_reports(text, &places));
            let has = values.get(id);
            let given = self.regrouped.values.get(id);
            let known = |field: &String| has.is_some_and(|has| has.contains_key(field));
            let given = |field: &String| given.is_some_and(|given| given.contains_key(field));
            let mut moved = false;
            for (flag, (before, after)) in self.sides.iter().enumerate() {
                let reported = reported[flag];
                let declares = alike.declared.contains(&flag);
                let on = |side: &Option<Side>,
                          gate: Gate,
                          within: &HashSet<&str>,
                          missing,
                          free: bool| {
                    let keeps = || kept[flag].contains(id);
                    free && gate.is_open(reported)
                        && side.as_ref().is_some_and(|side| {
                            side.on(&self.flags[flag], id, within, missing, keeps)
                        })
                };
                let (gate_before, gate_after) = alike.gates[flag];
                let (needed_before, needed_after) = &needed[flag];
                let missed_before = !needed_before.iter().all(known);
                let missed_after = !needed_after
                    .iter()
                    .all(|field| known(field) || given(field));
                let was = on(before, gate_before, &now, missed_before, free_before);
                let is = on(after, gate_after, &later, missed_after, free_after);
                let kept_off =
                    |side: &Option<Side>, gate: Gate, within, missing, held: &Vec<_>| match side {
                        Some(_) if declares && !held.is_empty() => held.clone(),
                        Some(side) if side.rules.inputs.closed == Some(Outcome::Dropped) => {
                            vec![KeptOff::Dropped]
                        }
                        Some(side) if gate.is_open(reported) => match side.rules.frozen {
                            true => vec![KeptOff::Frozen],
                            false => side.kept_off(&self.flags[flag], id, within, missing),
                        },
                        _ => vec![KeptOff::NotOffered],
                    };
                if let Some(reached) = &mut self.reached {
                    // A device the flag as the change leaves it turns on with the groups,
                    // values and fields held off it has now, and through the same setting, is
                    // turned on by the flag's own changes, such as wider limits, which are
                    // asked about themselves. Any other is turned on by its groups or values.
                    let (open_before, open_after) = alike.answers[flag];
                    let name = &self.flags[flag];
                    let by = |within: &HashSet<&str>| {
                        let after = after.as_ref()?;
                        after.turned_on_by(name, id, within)
                    };
                    let covered = |by_later: &Target| {
                        on(after, open_after, &now, missed_before, free_before)
                            && by(&now).as_ref() == Some(by_later)
                    };
                    if on(after, open_after, &later, missed_after, free_after)
                        && !on(before, open_before, &now, missed_before, free_before)
                        && let Some(by) = by(&later)
                        && !covered(&by)
                    {
                        reached[flag].entry(by).or_insert_with(|| id.to_owned());
                    }
                }
                let effect = &mut self.effects[flag];
                let count = |counted: &mut BTreeMap<KeptOff, u64>, why: Vec<KeptOff>| {
                    why.into_iter()
                        .for_each(|why| *counted.entry(why).or_default() += 1);
                };
                if is && !was {
                    let why = kept_off(before, gate_before, &now, missed_before, &held_before);
                    count(&mut effect.kept_off_now, why);
                } else if was && !is {
                    let why = kept_off(after, gate_after, &later, missed_after, &held_after);
                    count(&mut effect.kept_off_after, why);
                }
                moved |= is != was;
                effect.turns_on += u64::from(is && !was);
                effect.turns_off += u64::from(was && !is);
                match reported.map(|flag| flag.state) {
                    Some(FlagState::Reverted) => effect.reverted += 1,
                    Some(FlagState::OnTrial) => effect.on_trial += 1,
                    Some(FlagState::Confirmed) => {}
                    Some(FlagState::Off) | None => effect.not_yet_reported += u64::from(was),
                }
            }
            self.moved += u64::from(moved);
        }
        for ((version, ..), alike) in alike {
            for flag in alike.declared {
                let effect = &mut self.effects[flag];
                effect.declaring += alike.devices;
                *effect.versions.entry(version.clone()).or_default() += alike.devices;
            }
        }
        let more = until.is_some();
        self.after = until.unwrap_or_default();
        Ok(more)
    }
}

impl Alike {
    fn of(
        sides: &[(Option<Side>, Option<Side>)],
        places: &HashMap<&str, usize>,
        device: &DeviceRow,
        asking: bool,
    ) -> Result<Self, Error> {
        let declares = fleet::declared(device)?;
        let declared: Vec<usize> = declares
            .iter()
            .filter_map(|name| places.get(name.as_str()).copied())
            .collect();
        let gates = sides.iter().enumerate().map(|(flag, (before, after))| {
            let gate = |side: &Option<Side>| {
                let side = side.as_ref().filter(|_| declared.contains(&flag));
                side.map_or(Gate::default(), |side| side.rules.gate(true, device))
            };
            (gate(before), gate(after))
        });
        let answers = sides.iter().filter(|_| asking).map(|(before, after)| {
            let gate = |side: &Option<Side>| {
                side.as_ref()
                    .map_or(Gate::default(), |side| side.rules.gate(true, device))
            };
            (gate(before), gate(after))
        });
        Ok(Self {
            gates: gates.collect(),
            answers: answers.collect(),
            declared,
            devices: 0,
        })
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
