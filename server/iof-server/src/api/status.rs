//! One flag, and what each flag's devices make of it: how many it is on for, how many
//! report it in each state (IOF-319) and how many each percentage takes in. See "A flag's
//! state across devices" in `design/server.md`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::AddAssign;

use iof_protocol::report::{FlagState, RevertReason};
use resolve::{GroupSetting, Setting, group_setting_for, setting_for};

use crate::must_know::Marked;

use super::fleet::{self, DeviceRow, Gate, Part, Reported, Rules, Runs, places, read_reports};
use super::*;
use crate::shared::Shared;

pub(super) fn routes() -> Router<Api> {
    Router::new()
        .route("/v1/flags/{name}/status", get(flag_status))
        .route("/v1/flags/{name}/reverts", get(flag_reverts))
}

/// One flag, as the list has it, with its rollouts for a caller that may count devices.
pub(super) async fn show_flag(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
) -> Answer {
    let Path(name) = name?;
    allowed(roles::any(&caller))?;
    let mut connection = api.pool.acquire().await?;
    let mut flag = listed(&mut connection, &caller, &listing::Page::one(&name))
        .await?
        .pop()
        .ok_or_else(|| Error::NotFound(format!("no flag is named \"{name}\"")))?;
    // A flag with none leaves them out, as the list does.
    let attached = super::attachments::of_flag(&mut connection, &caller.project, &name).await?;
    if !attached.is_empty() {
        flag["attachments"] =
            json!(super::attachments::shown(&mut connection, &caller.project, &attached).await?);
    }
    if roles::has(&caller, Permission::DevicesRead) {
        let groups = flag["settings"]["groups"]
            .as_object()
            .map(|groups| groups.keys().cloned().collect::<Vec<_>>());
        flag["group_sizes"] = json!(
            group_sizes(
                &mut connection,
                &caller.project,
                &groups.unwrap_or_default()
            )
            .await?
        );
    }
    // Its turn of the database ends here: counting reads the whole fleet.
    drop(connection);
    let settings = &flag["settings"];
    let percentage = |value: &Value| value.as_str().and_then(resolve::percentage).is_some();
    let counted = percentage(&settings["all_devices"])
        || settings["groups"]
            .as_object()
            .is_some_and(|groups| groups.values().any(percentage));
    if counted && roles::has(&caller, Permission::DevicesRead) {
        let found = api
            .plugins
            .snapshots()
            .read(async move |transaction| whole(transaction, &caller, &name).await)
            .await?;
        found.add_rollouts(&mut flag);
    }
    Ok(Json(flag).into_response())
}

/// How many devices each of `groups` holds, whether or not they have checked in, without
/// reading their IDs. A group with none is 0.
async fn group_sizes(
    connection: &mut sqlx::AnyConnection,
    project: &str,
    groups: &[String],
) -> Result<BTreeMap<String, u64>, Error> {
    let mut sizes: BTreeMap<String, u64> = groups.iter().map(|group| (group.clone(), 0)).collect();
    if groups.is_empty() {
        return Ok(sizes);
    }
    let names = serde_json::to_string(groups).expect("names are JSON");
    let counted: Vec<(String, i64)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT group_name, count(*) FROM group_members WHERE project = $1 AND {} \
         GROUP BY group_name",
        database::of_groups(connection, "$2")
    )))
    .bind(project)
    .bind(&names)
    .fetch_all(&mut *connection)
    .await?;
    for (group, devices) in counted {
        sizes.insert(group, u64::try_from(devices).unwrap_or_default());
    }
    Ok(sizes)
}

/// How many devices the flag is on for, and how many report it in each state.
#[derive(Debug, Clone, Default, Serialize)]
struct Counts {
    /// Devices that resolution turns it on for.
    on_for: u64,
    on_trial: u64,
    confirmed: u64,
    reverted: Reverted,
    /// Devices it is on for whose reports have it neither on nor reverted.
    not_yet_reported: u64,
    /// Devices it is off for whose reports have it on trial or confirmed, so that they run
    /// it until they check in.
    turning_off: u64,
    /// Of the devices that declare it, those each standing exclusion keeps it off for, by
    /// group (IOF-400). A device several hold counts under each.
    #[serde(
        serialize_with = "by_group",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    standing: BTreeMap<String, u64>,
}

/// What each standing exclusion keeps off, as the API lists it.
fn by_group<S: serde::Serializer>(
    held: &BTreeMap<String, u64>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let listed: Vec<Value> = held
        .iter()
        .map(|(group, devices)| json!({"by": "standing", "group": group, "devices": devices}))
        .collect();
    listed.serialize(serializer)
}

/// Devices that report the flag reverted. A report need not say why, so the reasons can
/// add up to less than `devices`.
#[derive(Debug, Clone, Default, Serialize)]
struct Reverted {
    devices: u64,
    reset: u64,
    failure: u64,
    lost_contact: u64,
}

impl Counts {
    fn add(&mut self, on: bool, reported: Option<Reported>) {
        self.on_for += u64::from(on);
        match reported.map(|flag| (flag.state, flag.reason)) {
            Some((FlagState::OnTrial, _)) => {
                self.on_trial += 1;
                self.turning_off += u64::from(!on);
            }
            Some((FlagState::Confirmed, _)) => {
                self.confirmed += 1;
                self.turning_off += u64::from(!on);
            }
            Some((FlagState::Reverted, reason)) => {
                self.reverted.devices += 1;
                match reason {
                    Some(RevertReason::Reset) => self.reverted.reset += 1,
                    Some(RevertReason::Failure) => self.reverted.failure += 1,
                    Some(RevertReason::LostContact) => self.reverted.lost_contact += 1,
                    None => {}
                }
            }
            Some((FlagState::Off, _)) | None => self.not_yet_reported += u64::from(on),
        }
    }
}

/// How many of a target's devices its percentage takes in.
#[derive(Debug, Clone, Copy, Default, Serialize)]
struct Share {
    #[serde(rename = "in")]
    taken: u64,
    devices: u64,
}

impl AddAssign<Setting> for Share {
    fn add_assign(&mut self, setting: Setting) {
        self.devices += 1;
        self.taken += u64::from(setting == Setting::On);
    }
}

impl AddAssign<GroupSetting> for Share {
    fn add_assign(&mut self, setting: GroupSetting) {
        self.devices += 1;
        self.taken += u64::from(setting == GroupSetting::On);
    }
}

/// What counting finds of one flag, over the devices the caller reaches.
#[derive(Debug, Clone, Default)]
pub(crate) struct Found {
    counts: Counts,
    /// Of the percentage for all devices, when there is one: over the devices no setting
    /// for a group or a device decides for.
    all_devices: Option<Share>,
    /// Of each percentage for a group the caller reaches. A member counts whether or not
    /// it has checked in.
    groups: BTreeMap<String, Share>,
}

impl Found {
    /// Adds `rollouts` to `flag`, as the list has it, when it has a percentage.
    fn add_rollouts(&self, flag: &mut Value) {
        if self.all_devices.is_some() || !self.groups.is_empty() {
            flag["rollouts"] = json!({"all_devices": self.all_devices, "groups": self.groups});
        }
    }
}

async fn flag_status(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
) -> Answer {
    let Path(name) = name?;
    allowed(roles::permission(&caller, Permission::DevicesRead))?;
    let found = api
        .plugins
        .snapshots()
        .read(async move |transaction| {
            flag_exists(transaction, &caller.project, &name).await?;
            whole(transaction, &caller, &name).await
        })
        .await?;
    Ok(Json(found.counts).into_response())
}

/// What the devices that report a flag reverted have in common: how many there are, and
/// how many of them gave each reason, run each firmware version and are each hardware
/// revision.
#[derive(Debug, Default, Serialize)]
struct Reverts {
    devices: u64,
    reasons: Reasons,
    /// The most devices first.
    firmware: Vec<Many>,
    hardware: Vec<Many>,
}

/// A report need not say why a device reverted the flag: those are `not_given`.
#[derive(Debug, Default, Serialize)]
struct Reasons {
    reset: u64,
    failure: u64,
    lost_contact: u64,
    not_given: u64,
}

/// How many of the devices have one firmware version or hardware revision, `None` for those
/// that never reported one.
#[derive(Debug, Serialize)]
struct Many {
    value: Option<String>,
    devices: u64,
}

/// Counts the devices the caller reaches that report the flag reverted, by reason, firmware
/// version and hardware revision. It reads only those devices, so it stays cheap on a large
/// fleet with few reverts.
async fn flag_reverts(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
) -> Answer {
    let Path(name) = name?;
    allowed(roles::permission(&caller, Permission::DevicesRead))?;
    let mut transaction = api.pool.begin().await?;
    flag_exists(&mut transaction, &caller.project, &name).await?;
    let reached = match &caller.groups {
        Some(_) => format!(
            " AND f.device_id IN (SELECT device_id FROM group_members \
             WHERE project = $1 AND {})",
            database::of_groups(&transaction, "$3")
        ),
        None => String::new(),
    };
    let own = caller
        .groups
        .as_ref()
        .map(|groups| serde_json::to_string(groups).expect("names are JSON"));
    let mut reverts = Reverts::default();
    for column in [
        "f.revert_reason",
        "d.firmware_version",
        "d.hardware_revision",
    ] {
        let sql = format!(
            "SELECT {column}, count(*) FROM device_flags f \
             JOIN devices d ON d.project = f.project AND d.id = f.device_id \
             WHERE f.project = $1 AND f.flag = $2 AND f.state = 'reverted'{reached} \
             GROUP BY {column}"
        );
        // The column is one of the three above, and every value is bound.
        let mut query = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(&caller.project)
            .bind(&name);
        if let Some(own) = &own {
            query = query.bind(own);
        }
        let counted: Vec<(Option<String>, i64)> = query.fetch_all(&mut *transaction).await?;
        let mut many: Vec<Many> = counted
            .into_iter()
            .map(|(value, devices)| Many {
                value,
                devices: u64::try_from(devices).unwrap_or_default(),
            })
            .collect();
        many.sort_by(|a, b| {
            b.devices
                .cmp(&a.devices)
                .then_with(|| a.value.cmp(&b.value))
        });
        match column {
            "f.revert_reason" => {
                for Many { value, devices } in many {
                    reverts.devices += devices;
                    let reasons = &mut reverts.reasons;
                    *match value.as_deref() {
                        Some("reset") => &mut reasons.reset,
                        Some("failure") => &mut reasons.failure,
                        Some("lost_contact") => &mut reasons.lost_contact,
                        _ => &mut reasons.not_given,
                    } += devices;
                }
            }
            "d.firmware_version" => reverts.firmware = many,
            _ => reverts.hardware = many,
        }
    }
    Ok(Json(reverts).into_response())
}

/// Counts one flag over the whole fleet, in the moment of `transaction`.
async fn whole(
    transaction: &mut Transaction<'static, Any>,
    caller: &Caller,
    name: &str,
) -> Result<Found, Error> {
    let mut count = Count::of(caller, vec![name.to_owned()]);
    while count.slice(transaction).await? {}
    Ok(count.found.pop().expect("one flag is counted"))
}

/// The counts of a page of flags, kept for others who reach the same devices.
pub(crate) type PageCounts = Shared<Asked, Vec<Found>>;

/// Whose devices are counted, and for which flags.
#[derive(Debug, PartialEq, Eq, Hash)]
pub(crate) struct Asked {
    project: String,
    /// `None` for every device.
    groups: Option<Vec<String>>,
    flags: Vec<String>,
}

/// Adds its counts to each of `flags`, which the list answers. `version` is the last entry
/// of the change log before they are counted, so that a change is in the counts asked for
/// after it.
///
/// The devices are counted a slice at a time, each slice in the moment it is read. Between
/// two of them whoever waits for a read of their own, such as a preview, gets it.
pub(super) async fn add_counts(
    api: &Api,
    caller: &Caller,
    version: i64,
    flags: &mut [Value],
) -> Result<(), Error> {
    if flags.is_empty() {
        return Ok(());
    }
    let names: Vec<String> = flags
        .iter()
        .filter_map(|flag| flag["name"].as_str().map(str::to_owned))
        .collect();
    let groups = caller.groups.clone().map(|mut groups| {
        groups.sort();
        groups
    });
    let asked = Asked {
        project: caller.project.clone(),
        groups,
        flags: names.clone(),
    };
    let work = async {
        let mut count = Count::of(caller, names);
        loop {
            let more;
            (count, more) = api
                .plugins
                .snapshots()
                .read(async move |transaction| {
                    let more = count.slice(transaction).await?;
                    Ok::<_, Error>((count, more))
                })
                .await?;
            if !more {
                return Ok::<_, Error>(count.found);
            }
        }
    };
    let found = api.plugins.page_counts().get(asked, version, work).await?;
    for (flag, found) in flags.iter_mut().zip(found.iter()) {
        flag["counts"] = json!(found.counts);
        found.add_rollouts(flag);
    }
    Ok(())
}

/// A count of some flags at once, under way: the devices are read once for all of them.
struct Count {
    project: String,
    /// The groups the caller is limited to, or `None` for every device.
    groups: Option<HashSet<String>>,
    flags: Vec<String>,
    /// In the order of `flags`.
    found: Vec<Found>,
    /// The last device counted. Every ID is above the empty one.
    after: String,
}

/// What a fleet's devices mostly share, and so is worked out once: the gates of a firmware
/// version, hardware revision and declared flags, and what a text of reports says.
#[derive(Default)]
struct Alike {
    /// Of each flag, its gate and whether the device declares it.
    gates: HashMap<Runs, Vec<(Gate, bool)>>,
    reports: HashMap<String, Vec<Option<Reported>>>,
}

impl Count {
    fn of(caller: &Caller, flags: Vec<String>) -> Self {
        Self {
            project: caller.project.clone(),
            groups: caller
                .groups
                .as_ref()
                .map(|groups| groups.iter().cloned().collect()),
            found: vec![Found::default(); flags.len()],
            flags,
            after: String::new(),
        }
    }

    /// Counts the next devices, and says whether any may be left. Every device is counted
    /// once and whole, from one moment.
    async fn slice(&mut self, transaction: &mut Transaction<'static, Any>) -> Result<bool, Error> {
        let (devices, until) = fleet::devices(transaction, &self.project, &self.after).await?;
        // The last part holds every ID above, for the group members that never checked in.
        let part = Part {
            project: &self.project,
            flags: &self.flags,
            after: &self.after,
            until: until.as_deref(),
            ids: None,
        };

        let mut rules = self.rules(transaction).await?;
        let marked = Marked::read(transaction, &self.project).await?;
        let mut own: HashMap<String, Vec<(usize, Setting)>> = HashMap::new();
        let mut of_groups: HashMap<String, Vec<(usize, String)>> = HashMap::new();
        for (flag, scope, id, value) in part.settings(transaction).await? {
            match scope.as_str() {
                "all" => rules[flag].all_devices = Some(value),
                "group" => of_groups.entry(id).or_default().push((flag, value)),
                _ => {
                    let setting = setting_for(&value, &self.flags[flag], &id);
                    own.entry(id).or_default().push((flag, setting));
                }
            }
        }
        for (found, rules) in self.found.iter_mut().zip(&rules) {
            if let Some(value) = &rules.all_devices
                && resolve::percentage(value).is_some()
            {
                found.all_devices.get_or_insert_default();
            }
        }
        for (group, settings) in &of_groups {
            for (flag, value) in settings {
                if self.sees(group) && resolve::percentage(value).is_some() {
                    self.found[*flag].groups.entry(group.clone()).or_default();
                }
            }
        }

        // The fields a device must have a value for, or each flag is off on it.
        let needed: Vec<BTreeSet<String>> = (0..self.flags.len())
            .map(|flag| {
                marked.needed(of_groups.iter().flat_map(|(group, settings)| {
                    let of_flag = settings.iter().filter(move |(of, _)| *of == flag);
                    of_flag.map(move |(_, value)| (group.as_str(), value.as_str()))
                }))
            })
            .collect();
        let asked = needed.iter().flatten().map(String::as_str).collect();
        let values = part.values(transaction, &asked).await?;

        let mut grouped: HashMap<String, Vec<(usize, GroupSetting)>> = HashMap::new();
        let mut reached: HashSet<String> = HashSet::new();
        // The standing exclusions that hold each device, which keep it off every flag.
        let standing = crate::standing::groups(transaction, &self.project).await?;
        let mut held: HashMap<String, Vec<String>> = HashMap::new();
        let groups = of_groups.keys().chain(self.groups.iter().flatten());
        let groups = groups.chain(&standing).map(String::as_str).collect();
        for (group, device) in part.members(transaction, &groups).await? {
            if standing.contains(&group) {
                held.entry(device.clone()).or_default().push(group.clone());
            }
            for (flag, value) in of_groups.get(&group).into_iter().flatten() {
                let setting = group_setting_for(value, &self.flags[*flag], &device);
                if let Some(share) = self.found[*flag].groups.get_mut(&group)
                    && resolve::percentage(value).is_some()
                {
                    *share += setting;
                }
                grouped
                    .entry(device.clone())
                    .or_default()
                    .push((*flag, setting));
            }
            if self.groups.is_some() && self.sees(&group) {
                reached.insert(device);
            }
        }

        let kept = part.kept(transaction).await?;
        let mut reports = part.reports(transaction).await?;
        let mut alike = Alike::default();
        // Borrowed apart from what is found, which changes below.
        let places = places(&self.flags);
        let mut of_the_groups: Vec<Vec<GroupSetting>> = vec![Vec::new(); self.flags.len()];
        for device in devices {
            if self.groups.is_some() && !reached.contains(&device.0) {
                continue;
            }
            let shared = fleet::runs(&device);
            let gates = match alike.gates.entry(shared) {
                std::collections::hash_map::Entry::Occupied(known) => known.into_mut(),
                std::collections::hash_map::Entry::Vacant(new) => {
                    new.insert(gates(&self.flags, &rules, &device)?)
                }
            };
            let reported = reports.remove(&device.0).unwrap_or_default();
            let reported = alike
                .reports
                .entry(reported)
                .or_insert_with_key(|text| read_reports(text, &places));
            let own = own.get(&device.0).map(Vec::as_slice).unwrap_or_default();
            let grouped = grouped
                .get(&device.0)
                .map(Vec::as_slice)
                .unwrap_or_default();
            for (flag, setting) in grouped {
                of_the_groups[*flag].push(*setting);
            }
            for (flag, name) in self.flags.iter().enumerate() {
                let found = &mut self.found[flag];
                let reported = reported[flag];
                let (gate, declares) = gates[flag];
                let holding = held.get(&device.0);
                if declares {
                    for group in holding.into_iter().flatten() {
                        *found.counts.standing.entry(group.clone()).or_default() += 1;
                    }
                }
                let open = holding.is_none() && gate.is_open(reported);
                // Whether a percentage takes a device in is the one costly step.
                let mut all_devices = None;
                if open || found.all_devices.is_some() {
                    let value = rules[flag].all_devices.as_ref();
                    all_devices = value.map(|value| setting_for(value, name, &device.0));
                }
                let own = own.iter().find(|(of, _)| *of == flag);
                let has = values.get(&device.0);
                let missing = needed[flag]
                    .iter()
                    .any(|field| has.is_none_or(|has| !has.contains_key(field)));
                // The percentage picks among the devices no other rule decides for.
                let remaining = own.is_none() && !missing && of_the_groups[flag].is_empty();
                if let (Some(share), Some(setting), true) =
                    (&mut found.all_devices, all_devices, remaining)
                {
                    *share += setting;
                }
                let decided = || {
                    resolve::decided(
                        own.map(|(_, setting)| *setting),
                        missing,
                        &of_the_groups[flag],
                        all_devices,
                    )
                };
                let keeps = || kept[flag].contains(&device.0);
                let on = open && rules[flag].turns_on(keeps, decided);
                found.counts.add(on, reported);
            }
            for (flag, _) in grouped {
                of_the_groups[*flag].clear();
            }
        }
        let more = until.is_some();
        self.after = until.unwrap_or_default();
        Ok(more)
    }

    /// Whether the caller reaches the devices of `group`.
    fn sees(&self, group: &str) -> bool {
        self.groups
            .as_ref()
            .is_none_or(|groups| groups.contains(group))
    }

    fn names(&self) -> String {
        serde_json::to_string(&self.flags).expect("names are JSON")
    }

    /// What decides each flag but its settings.
    async fn rules(&self, connection: &mut sqlx::AnyConnection) -> Result<Vec<Rules>, Error> {
        let places = places(&self.flags);
        let mut rules = vec![Rules::default(); self.flags.len()];
        let stored: Vec<(String, String, Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT f.name, f.state, k.flag, z.flag FROM flags f
             LEFT JOIN disabled_flags k ON k.project = f.project AND k.flag = f.name
             LEFT JOIN frozen_flags z ON z.project = f.project AND z.flag = f.name
             WHERE f.project = $1 AND f.name IN (SELECT value FROM json_each($2))",
        )
        .bind(&self.project)
        .bind(self.names())
        .fetch_all(&mut *connection)
        .await?;
        for (name, state, disabled, frozen) in stored {
            let Some(place) = places.get(name.as_str()) else {
                continue;
            };
            rules[*place].frozen = frozen.is_some();
            let inputs = &mut rules[*place].inputs;
            inputs.closed = resolve::closed(&state);
            inputs.disabled = disabled.is_some();
        }
        let limits: Vec<StoredLimit> = sqlx::query_as(
            "SELECT flag, kind, value, range_min, range_max FROM flag_limits
             WHERE project = $1 AND flag IN (SELECT value FROM json_each($2)) ORDER BY id",
        )
        .bind(&self.project)
        .bind(self.names())
        .fetch_all(connection)
        .await?;
        for limit in limits {
            if let Some(place) = places.get(limit.0.as_str()) {
                add_limit(&mut rules[*place].inputs, limit);
            }
        }
        Ok(rules)
    }
}

/// The gate of each flag on a device, and whether it declares the flag.
fn gates(
    flags: &[String],
    rules: &[Rules],
    device: &DeviceRow,
) -> Result<Vec<(Gate, bool)>, Error> {
    let declared = fleet::declared(device)?;
    Ok(flags
        .iter()
        .zip(rules)
        .map(|(name, rules)| {
            let declares = declared.contains(name);
            (rules.gate(declares, device), declares)
        })
        .collect())
}
