//! What counting across a fleet reads, a part of the devices at a time, and how a flag
//! decides on each: for how a flag fares now (`status`) and for what a change to it does
//! (`moves`).

use std::collections::{BTreeMap, HashMap, HashSet};

use iof_protocol::flag_set::Protocol;
use iof_protocol::report::{FlagState, RevertReason};
use serde::Serialize;
use sqlx::any::{AnyArguments, AnyRow};
use sqlx::{Any, AnyConnection, FromRow};

use super::{Error, lifecycle};
use crate::database;
use crate::resolve::{self, Level, Outcome, Setting};

/// How many devices a part of the fleet has.
pub(super) const SLICE: i64 = 5_000;

/// A device's ID, firmware version, hardware revision, declared flags and the major and
/// minor protocol version its agent last reported, as stored.
pub(super) type DeviceRow = (
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<i64>,
    Option<i64>,
);

/// What a device row says a device runs: all of it but the ID, its agent as the protocol
/// it reads.
pub(super) type Runs = (Option<String>, Option<String>, Option<String>, Protocol);

/// What `device` runs.
pub(super) fn runs(device: &DeviceRow) -> Runs {
    (
        device.1.clone(),
        device.2.clone(),
        device.3.clone(),
        protocol(device),
    )
}

/// The protocol the agent of `device` reads, from the version it last reported.
fn protocol(device: &DeviceRow) -> Protocol {
    let reported = device.4.zip(device.5);
    Protocol::of_reported(reported.map(|(major, minor)| (major as u64, minor as u64)))
}

/// The devices after the device `after`, up to [`SLICE`] of them, and the last when more
/// may follow. Every ID is above the empty one.
pub(super) async fn devices(
    connection: &mut AnyConnection,
    project: &str,
    after: &str,
) -> Result<(Vec<DeviceRow>, Option<String>), Error> {
    let devices: Vec<DeviceRow> = sqlx::query_as(
        "SELECT id, firmware_version, hardware_revision, declared_flags, protocol_major,
             protocol_minor FROM devices
         WHERE project = $1 AND id > $2 ORDER BY id LIMIT $3",
    )
    .bind(project)
    .bind(after)
    .bind(SLICE)
    .fetch_all(connection)
    .await?;
    let last = devices.last().filter(|_| devices.len() as i64 == SLICE);
    let last = last.map(|(id, ..)| id.clone());
    Ok((devices, last))
}

/// What a device last reported of a flag.
#[derive(Debug, Clone, Copy)]
pub(super) struct Reported {
    pub state: FlagState,
    pub reason: Option<RevertReason>,
    /// It reverted the flag and no retry exists.
    pub kept_off: bool,
}

/// What decides a flag on every device alike, before the settings do.
#[derive(Clone, Default)]
pub(super) struct Rules {
    /// Whether the flag is disabled, its state and its limits.
    pub inputs: resolve::Inputs,
    pub all_devices: Option<String>,
    pub frozen: bool,
}

/// Whether a flag a setting turns on is on for a device.
#[derive(Clone, Copy, Default)]
pub(super) struct Gate {
    open: bool,
    /// The same where the device reverted it with no retry.
    once_reverted: bool,
}

impl Gate {
    pub(super) fn is_open(self, reported: Option<Reported>) -> bool {
        match reported {
            Some(Reported { kept_off: true, .. }) => self.once_reverted,
            _ => self.open,
        }
    }
}

impl Rules {
    pub(super) fn gate(&self, declared: bool, device: &DeviceRow) -> Gate {
        let open = |reverted_without_retry| {
            let inputs = resolve::Inputs {
                declared,
                reverted_without_retry,
                all_devices_setting: Some(Setting::On),
                firmware_version: device.1.clone(),
                hardware_revision: device.2.clone(),
                protocol: protocol(device),
                ..self.inputs.clone()
            };
            resolve::resolve(&inputs).is_on()
        };
        Gate {
            open: open(false),
            once_reverted: open(true),
        }
    }

    /// Whether the flag is on for a device whose gate is open: one closed as kept whatever
    /// its settings say, a frozen one for the devices it `keeps`, and any other as its
    /// settings have `decided`.
    pub(super) fn turns_on(
        &self,
        keeps: impl FnOnce() -> bool,
        decided: impl FnOnce() -> Option<(Setting, Level)>,
    ) -> bool {
        if self.inputs.closed == Some(Outcome::Kept) {
            true
        } else if self.frozen {
            keeps()
        } else {
            matches!(decided(), Some((Setting::On, _)))
        }
    }
}

/// The flags a device row declares.
pub(super) fn declared(device: &DeviceRow) -> Result<HashSet<String>, Error> {
    Ok(lifecycle::declared(device.3.as_deref())?
        .into_iter()
        .collect())
}

/// The devices `ids`, a JSON list, of the project.
pub(super) async fn listed(
    connection: &mut AnyConnection,
    project: &str,
    ids: &str,
) -> Result<Vec<DeviceRow>, Error> {
    let sql = format!(
        "SELECT id, firmware_version, hardware_revision, declared_flags, protocol_major,
             protocol_minor FROM devices
         WHERE project = $1 AND {} ORDER BY id",
        database::in_list(connection, "id", "$2")
    );
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(project)
        .bind(ids)
        .fetch_all(connection)
        .await?)
}

/// The devices after `after` up to `until`, or to the last of the project, or else those
/// of `ids`, and what is asked of them for `flags`.
#[derive(Clone, Copy)]
pub(super) struct Part<'a> {
    pub project: &'a str,
    pub flags: &'a [String],
    pub after: &'a str,
    pub until: Option<&'a str>,
    /// The devices, as a JSON list of IDs, in place of `after` and `until`.
    pub ids: Option<&'a str>,
}

impl Part<'_> {
    /// The query `sql` of this project and part, whose `$2` is the JSON list `names`.
    fn asked<'q, T: for<'r> FromRow<'r, AnyRow>>(
        &self,
        sql: &str,
        names: &impl Serialize,
    ) -> sqlx::query::QueryAs<'q, Any, T, AnyArguments> {
        let query = sqlx::query_as(sqlx::AssertSqlSafe(sql.to_owned()))
            .bind(self.project.to_owned())
            .bind(serde_json::to_string(names).expect("names are JSON"));
        if let Some(ids) = self.ids {
            return query.bind(ids.to_owned());
        }
        let query = query.bind(self.after.to_owned());
        match self.until {
            Some(until) => query.bind(until.to_owned()),
            None => query,
        }
    }

    /// The condition that holds `column` to the devices of this part, whose values
    /// [`Part::asked`] binds. With no upper end the column has none, rather than a value
    /// that stands for none, so that the database reads only the part from its index.
    fn holds(&self, connection: &AnyConnection, column: &str) -> String {
        if self.ids.is_some() {
            return database::in_list(connection, column, "$3");
        }
        match self.until {
            Some(_) => format!("{column} > $3 AND {column} <= $4"),
            None => format!("{column} > $3"),
        }
    }

    /// The settings of the flags, of devices in this part only: each flag's place, scope,
    /// scope ID and value.
    pub(super) async fn settings(
        &self,
        connection: &mut AnyConnection,
    ) -> Result<Vec<(usize, String, String, String)>, Error> {
        let places = places(self.flags);
        let sql = format!(
            "SELECT flag, scope, scope_id, value FROM settings
             WHERE project = $1 AND flag IN (SELECT value FROM json_each($2))
                 AND (scope <> 'device' OR ({}))",
            self.holds(connection, "scope_id")
        );
        let settings: Vec<(String, String, String, String)> =
            self.asked(&sql, &self.flags).fetch_all(connection).await?;
        Ok(settings
            .into_iter()
            .filter_map(|(flag, scope, id, value)| {
                Some((*places.get(flag.as_str())?, scope, id, value))
            })
            .collect())
    }

    /// The members of `groups` in this part, as group and device.
    pub(super) async fn members(
        &self,
        connection: &mut AnyConnection,
        groups: &HashSet<&str>,
    ) -> Result<Vec<(String, String)>, Error> {
        if groups.is_empty() {
            return Ok(Vec::new());
        }
        let sql = format!(
            "SELECT group_name, device_id FROM group_members
             WHERE project = $1 AND {} AND {}",
            database::of_groups(connection, "$2"),
            self.holds(connection, "device_id")
        );
        Ok(self.asked(&sql, groups).fetch_all(connection).await?)
    }

    /// The values of the fields `names` on this part's devices, by device and field.
    pub(super) async fn values(
        &self,
        connection: &mut AnyConnection,
        names: &HashSet<&str>,
    ) -> Result<HashMap<String, BTreeMap<String, String>>, Error> {
        let mut values: HashMap<String, BTreeMap<String, String>> = HashMap::new();
        if names.is_empty() {
            return Ok(values);
        }
        let sql = format!(
            "SELECT device_id, name, value FROM device_fields
             WHERE project = $1 AND name IN (SELECT value FROM json_each($2)) AND {}",
            self.holds(connection, "device_id")
        );
        let rows: Vec<(String, String, String)> =
            self.asked(&sql, names).fetch_all(connection).await?;
        for (device, name, value) in rows {
            values.entry(device).or_default().insert(name, value);
        }
        Ok(values)
    }

    /// The devices of this part that each flag's freeze keeps it on, in the order of the
    /// flags.
    pub(super) async fn kept(
        &self,
        connection: &mut AnyConnection,
    ) -> Result<Vec<HashSet<String>>, Error> {
        let places = places(self.flags);
        let sql = format!(
            "SELECT y.flag, y.device_id FROM frozen_flags z
             JOIN frozen_devices y
                 ON y.project = z.project AND y.flag = z.flag AND y.number = z.number
             WHERE z.project = $1 AND z.flag IN (SELECT value FROM json_each($2)) AND {}",
            self.holds(connection, "y.device_id")
        );
        let rows: Vec<(String, String)> =
            self.asked(&sql, &self.flags).fetch_all(connection).await?;
        let mut kept = vec![HashSet::new(); self.flags.len()];
        for (flag, device) in rows {
            if let Some(place) = places.get(flag.as_str()) {
                kept[*place].insert(device);
            }
        }
        Ok(kept)
    }

    /// What this part's devices last reported of the flags: a text for each device,
    /// which [`read_reports`] reads. The database puts it together, since reading a row for
    /// each device and flag takes many times as long.
    pub(super) async fn reports(
        &self,
        connection: &mut AnyConnection,
    ) -> Result<HashMap<String, String>, Error> {
        let joined = if crate::database::is_postgres(connection) {
            "string_agg"
        } else {
            "group_concat"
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
            self.holds(connection, "f.device_id")
        );
        let reports: Vec<(String, String)> =
            self.asked(&sql, &self.flags).fetch_all(connection).await?;
        Ok(reports.into_iter().collect())
    }
}

/// What a text of [`Part::reports`] says of each flag, by its place in `places`. Each flag
/// is the length of its name in bytes, a colon, the name, and a letter each for its state and for
/// whether the revert keeps it off.
pub(super) fn read_reports(text: &str, places: &HashMap<&str, usize>) -> Vec<Option<Reported>> {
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
pub(super) fn places(flags: &[String]) -> HashMap<&str, usize> {
    let names = flags.iter().enumerate();
    names.map(|(at, name)| (name.as_str(), at)).collect()
}
