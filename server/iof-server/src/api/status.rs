//! One flag, and what each flag's devices make of it: how many it is on for, how many
//! report it in each state (IOF-319) and how many each percentage takes in. See "A flag's
//! state across devices" in `design/server.md`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::AddAssign;

use iof_protocol::report::{FlagState, RevertReason};
use resolve::{Outcome, Setting, setting_for};

use super::*;
use crate::shared::Shared;

pub(super) fn routes() -> Router<Api> {
    Router::new().route("/v1/flags/{name}/status", get(flag_status))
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

/// What a device last reported of a flag.
#[derive(Debug, Clone, Copy)]
struct Reported {
    state: FlagState,
    reason: Option<RevertReason>,
    /// It reverted the flag and no retry exists.
    kept_off: bool,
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

/// What counting finds of one flag, over the devices the caller reaches.
#[derive(Debug, Clone, Default)]
pub(crate) struct Found {
    counts: Counts,
    /// Of the percentage for all devices, when there is one.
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

/// How many devices a slice reads.
const SLICE: i64 = 5_000;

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

/// What decides a flag on every device alike, before the settings do.
#[derive(Clone, Default)]
struct Rules {
    /// Whether the flag is disabled, its state and its limits.
    inputs: resolve::Inputs,
    all_devices: Option<String>,
    frozen: bool,
}

/// Whether a flag a setting turns on is on for a device.
#[derive(Clone, Copy)]
struct Gate {
    open: bool,
    /// The same where the device reverted it with no retry.
    once_reverted: bool,
}

impl Rules {
    fn gate(&self, declared: bool, device: &DeviceRow) -> Gate {
        let open = |reverted_without_retry| {
            let inputs = resolve::Inputs {
                declared,
                reverted_without_retry,
                all_devices_setting: Some(Setting::On),
                firmware_version: device.1.clone(),
                hardware_revision: device.2.clone(),
                ..self.inputs.clone()
            };
            resolve::resolve(&inputs).is_on()
        };
        Gate {
            open: open(false),
            once_reverted: open(true),
        }
    }
}

/// A device's ID, firmware version, hardware revision and declared flags, as stored.
type DeviceRow = (String, Option<String>, Option<String>, Option<String>);

/// What a device row says a device runs: all of it but the ID.
type Runs = (Option<String>, Option<String>, Option<String>);

/// What a fleet's devices mostly share, and so is worked out once: the gates of a firmware
/// version, hardware revision and declared flags, and what a text of reports says.
#[derive(Default)]
struct Alike {
    gates: HashMap<Runs, Vec<Gate>>,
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
        let devices: Vec<DeviceRow> = sqlx::query_as(
            "SELECT id, firmware_version, hardware_revision, declared_flags FROM devices
             WHERE project = $1 AND id > $2 ORDER BY id LIMIT $3",
        )
        .bind(&self.project)
        .bind(&self.after)
        .bind(SLICE)
        .fetch_all(&mut **transaction)
        .await?;
        let more = devices.len() as i64 == SLICE;
        // The last slice holds every ID above, for the group members that never checked in.
        let until = devices
            .last()
            .filter(|_| more)
            .map(|(last, ..)| last.clone());
        let until = until.as_deref();

        let mut rules = self.rules(transaction).await?;
        let mut own: HashMap<String, Vec<(usize, Setting)>> = HashMap::new();
        let mut of_groups: HashMap<String, Vec<(usize, String)>> = HashMap::new();
        for (flag, scope, id, value) in self.settings(transaction, until).await? {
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

        let mut grouped: HashMap<String, Vec<(usize, Setting)>> = HashMap::new();
        let mut reached: HashSet<String> = HashSet::new();
        for (group, device) in self.members(transaction, &of_groups, until).await? {
            for (flag, value) in of_groups.get(&group).into_iter().flatten() {
                let setting = setting_for(value, &self.flags[*flag], &device);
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

        let kept = self.kept(transaction, until).await?;
        let mut reports = self.reports(transaction, until).await?;
        let mut alike = Alike::default();
        // Borrowed apart from what is found, which changes below.
        let places = places(&self.flags);
        let mut of_the_groups: Vec<Vec<Setting>> = vec![Vec::new(); self.flags.len()];
        for device in devices {
            if self.groups.is_some() && !reached.contains(&device.0) {
                continue;
            }
            let shared = (device.1.clone(), device.2.clone(), device.3.clone());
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
                let open = match reported {
                    Some(Reported { kept_off: true, .. }) => gates[flag].once_reverted,
                    _ => gates[flag].open,
                };
                // Whether a percentage takes a device in is the one costly step.
                let mut all_devices = None;
                if open || found.all_devices.is_some() {
                    let value = rules[flag].all_devices.as_ref();
                    all_devices = value.map(|value| setting_for(value, name, &device.0));
                }
                if let (Some(share), Some(setting)) = (&mut found.all_devices, all_devices) {
                    *share += setting;
                }
                let own = own.iter().find(|(of, _)| *of == flag);
                let decided = || {
                    resolve::decided(
                        own.map(|(_, setting)| *setting),
                        &of_the_groups[flag],
                        all_devices,
                    )
                };
                // One closed as kept is on whatever its settings say, and a frozen one for
                // the devices it keeps.
                let on = open
                    && if rules[flag].inputs.closed == Some(Outcome::Kept) {
                        true
                    } else if rules[flag].frozen {
                        kept[flag].contains(&device.0)
                    } else {
                        matches!(decided(), Some((Setting::On, _)))
                    };
                found.counts.add(on, reported);
            }
            for (flag, _) in grouped {
                of_the_groups[*flag].clear();
            }
        }
        self.after = until.unwrap_or_default().to_owned();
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

    /// The query `sql` of this project and slice, whose `$2` is the JSON list `names`.
    fn asked<'q, T: for<'r> sqlx::FromRow<'r, sqlx::any::AnyRow>>(
        &self,
        sql: &str,
        names: &impl Serialize,
        until: Option<&str>,
    ) -> sqlx::query::QueryAs<'q, Any, T, sqlx::any::AnyArguments> {
        let query = sqlx::query_as(sqlx::AssertSqlSafe(sql.to_owned()))
            .bind(self.project.clone())
            .bind(serde_json::to_string(names).expect("names are JSON"))
            .bind(self.after.clone());
        match until {
            Some(until) => query.bind(until.to_owned()),
            None => query,
        }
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

    /// The settings of the flags, those of devices up to `until` only: each flag's place,
    /// scope, scope ID and value.
    async fn settings(
        &self,
        connection: &mut sqlx::AnyConnection,
        until: Option<&str>,
    ) -> Result<Vec<(usize, String, String, String)>, Error> {
        let places = places(&self.flags);
        let sql = format!(
            "SELECT flag, scope, scope_id, value FROM settings
             WHERE project = $1 AND flag IN (SELECT value FROM json_each($2))
                 AND (scope <> 'device' OR ({}))",
            up_to("scope_id", until)
        );
        let settings: Vec<(String, String, String, String)> = self
            .asked(&sql, &self.flags, until)
            .fetch_all(connection)
            .await?;
        Ok(settings
            .into_iter()
            .filter_map(|(flag, scope, id, value)| {
                Some((*places.get(flag.as_str())?, scope, id, value))
            })
            .collect())
    }

    /// The members up to `until`, as group and device, of the groups in `of_groups` and of
    /// those the caller is limited to.
    async fn members<T>(
        &self,
        connection: &mut sqlx::AnyConnection,
        of_groups: &HashMap<String, T>,
        until: Option<&str>,
    ) -> Result<Vec<(String, String)>, Error> {
        let groups: HashSet<&String> = of_groups
            .keys()
            .chain(self.groups.iter().flatten())
            .collect();
        if groups.is_empty() {
            return Ok(Vec::new());
        }
        let sql = format!(
            "SELECT group_name, device_id FROM group_members
             WHERE project = $1 AND {} AND {}",
            database::of_groups(connection, "$2"),
            up_to("device_id", until)
        );
        Ok(self
            .asked(&sql, &groups, until)
            .fetch_all(connection)
            .await?)
    }

    /// The devices up to `until` that each flag's freeze keeps it on, in the order of the
    /// flags.
    async fn kept(
        &self,
        connection: &mut sqlx::AnyConnection,
        until: Option<&str>,
    ) -> Result<Vec<HashSet<String>>, Error> {
        let places = places(&self.flags);
        let sql = format!(
            "SELECT y.flag, y.device_id FROM frozen_flags z
             JOIN frozen_devices y
                 ON y.project = z.project AND y.flag = z.flag AND y.number = z.number
             WHERE z.project = $1 AND z.flag IN (SELECT value FROM json_each($2)) AND {}",
            up_to("y.device_id", until)
        );
        let rows: Vec<(String, String)> = self
            .asked(&sql, &self.flags, until)
            .fetch_all(connection)
            .await?;
        let mut kept = vec![HashSet::new(); self.flags.len()];
        for (flag, device) in rows {
            if let Some(place) = places.get(flag.as_str()) {
                kept[*place].insert(device);
            }
        }
        Ok(kept)
    }

    /// What the devices up to `until` last reported of the flags: a text for each device,
    /// which [`read_reports`] reads. The database puts it together, since reading a row for
    /// each device and flag takes many times as long.
    async fn reports(
        &self,
        connection: &mut sqlx::AnyConnection,
        until: Option<&str>,
    ) -> Result<HashMap<String, String>, Error> {
        let joined = match connection.backend_name() {
            "SQLite" => "group_concat",
            _ => "string_agg",
        };
        let sql = format!(
            "SELECT f.device_id, {joined}(octet_length(f.flag) || ':' || f.flag
                 || CASE f.state
                        WHEN 'on_trial' THEN 't'
                        WHEN 'confirmed' THEN 'c'
                        WHEN 'reverted' THEN CASE f.revert_reason
                            WHEN 'reset' THEN 'r'
                            WHEN 'failure' THEN 'f'
                            WHEN 'lost_contact' THEN 'l'
                            ELSE 'u' END
                        ELSE 'o' END
                 || CASE WHEN (f.state = 'reverted' OR f.revert_number IS NOT NULL)
                             AND NOT EXISTS (
                                 SELECT 1 FROM retries r
                                 WHERE r.project = f.project AND r.device_id = f.device_id
                                     AND r.flag = f.flag)
                        THEN '!' ELSE '.' END, '')
             FROM device_flags f
             WHERE f.project = $1 AND f.flag IN (SELECT value FROM json_each($2)) AND {}
             GROUP BY f.device_id",
            up_to("f.device_id", until)
        );
        let reports: Vec<(String, String)> = self
            .asked(&sql, &self.flags, until)
            .fetch_all(connection)
            .await?;
        Ok(reports.into_iter().collect())
    }
}

/// The condition that holds `column` to the devices of a slice, whose values
/// [`Count::asked`] binds. With no upper end the column has none, rather than a value that
/// stands for none, so that the database reads only the slice from its index.
fn up_to(column: &str, until: Option<&str>) -> String {
    match until {
        Some(_) => format!("{column} > $3 AND {column} <= $4"),
        None => format!("{column} > $3"),
    }
}

/// What a text of [`Count::reports`] says of each flag, by its place in `places`. Each flag
/// is the length of its name in bytes, a colon, the name, and a letter each for its state and for
/// whether the revert keeps it off.
fn read_reports(text: &str, places: &HashMap<&str, usize>) -> Vec<Option<Reported>> {
    let mut reported = vec![None; places.len()];
    let mut rest = text;
    while let Some((name, said, next)) = next_report(rest) {
        rest = next;
        let (state, reason) = match &said[..1] {
            "t" => (FlagState::OnTrial, None),
            "c" => (FlagState::Confirmed, None),
            "r" => (FlagState::Reverted, Some(RevertReason::Reset)),
            "f" => (FlagState::Reverted, Some(RevertReason::Failure)),
            "l" => (FlagState::Reverted, Some(RevertReason::LostContact)),
            "u" => (FlagState::Reverted, None),
            _ => (FlagState::Off, None),
        };
        if let Some(place) = places.get(name) {
            reported[*place] = Some(Reported {
                state,
                reason,
                kept_off: &said[1..] == "!",
            });
        }
    }
    reported
}

/// The first flag of `text`, its two letters, and the text after it.
fn next_report(text: &str) -> Option<(&str, &str, &str)> {
    let (length, after) = text.split_once(':')?;
    let (name, after) = after.split_at_checked(length.parse().ok()?)?;
    let (said, next) = after.split_at_checked(2)?;
    said.is_ascii().then_some((name, said, next))
}

/// The place of each flag in `flags`.
fn places(flags: &[String]) -> HashMap<&str, usize> {
    let names = flags.iter().enumerate();
    names.map(|(at, name)| (name.as_str(), at)).collect()
}

/// The gate of each flag on a device.
fn gates(flags: &[String], rules: &[Rules], device: &DeviceRow) -> Result<Vec<Gate>, Error> {
    let declared: HashSet<String> = lifecycle::declared(device.3.as_deref())?
        .into_iter()
        .collect();
    Ok(flags
        .iter()
        .zip(rules)
        .map(|(name, rules)| rules.gate(declared.contains(name), device))
        .collect())
}
