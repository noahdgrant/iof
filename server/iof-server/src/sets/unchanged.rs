//! Check-ins that change nothing, which nearly all are: one read answers them. See "A
//! check-in that changes nothing" in `design/server.md`.

use crate::connector_fields;
use crate::database::Pool;
use crate::device_state::{self, DeviceState};
use crate::project_settings::ProjectSettings;
use crate::reports;

use super::{Given, wanted};

/// The answer to a check-in that changed nothing.
pub(super) struct Unchanged {
    /// The set to return, if any.
    pub(super) set: Option<Vec<u8>>,
}

/// Answers a check-in that changes nothing with one read, outside a transaction and under no
/// turn, and has its time held. `None`, with nothing changed, for any other, and wherever
/// that is in doubt: then [`super::decide`] serves it from its start.
///
/// The read is one statement, so it sees the device and the version of its project's
/// settings as they were at one moment, every change committed before it included. Of that
/// version this copy remembers the settings, the live keys among them, or it is in doubt.
/// So the answer is the one [`super::decide`] would have given at that moment, and a change or a
/// check-in of the device that commits later comes after this one.
///
/// `asks` is whether the project's field source, if it has one, is to be asked.
pub(super) async fn answer(
    database: &Pool,
    asks: bool,
    project: &str,
    device_id: &str,
    given: Given<'_>,
    now: i64,
) -> Result<Option<Unchanged>, sqlx::Error> {
    let Some(settings) = database.remembered().last(project) else {
        return Ok(None);
    };
    let held = database.last_check_ins();
    let may_be = given.key.is_none_or(|key| settings.key(key).is_some())
        && (!asks || settings.plugin_fields.is_empty())
        && given
            .report
            .is_none_or(|report| report.device_id == device_id)
        && held.has_room(project, device_id);
    if !may_be {
        return Ok(None);
    }
    let Some(device) = device_state::read_alone(database, project, device_id).await? else {
        return Ok(None);
    };
    let is_unchanged = device.settings_version == settings.version()
        && nothing_to_apply(&settings, &device, given)
        && nothing_pending(&device)
        && device.is_current(&wanted(&settings, &device));
    if !is_unchanged {
        return Ok(None);
    }
    held.hold(project, device_id, now);
    Ok(Some(Unchanged {
        set: device.offered(),
    }))
}

/// Whether what the check-in carries is on `device`'s record already, and every group its
/// values make is there.
fn nothing_to_apply(settings: &ProjectSettings, device: &DeviceState, given: Given<'_>) -> bool {
    let own = &device.own;
    let reported = match given.report {
        Some(report) => device.report_digest.as_ref() == Some(&reports::digest(report)),
        // A device with no report on record is asked for a full one.
        None => device.has_reported,
    };
    reported
        && given
            .fields
            .is_none_or(|fields| connector_fields::as_held(own, &settings.connector_fields, fields))
        && settings
            .group_fields
            .iter()
            .all(|field| !own.fields.contains_key(field) || own.made.contains(field))
}

/// Whether nothing waits for `device` to answer it: a request for a full report, a set it
/// refused, or a retry.
fn nothing_pending(device: &DeviceState) -> bool {
    !device.full_report_requested
        && device.set.as_ref().is_none_or(|set| set.refusal.is_none())
        && device.own.reverted.values().all(Option::is_none)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::os::unix::fs::PermissionsExt;

    use serde_json::{Value, json};
    use sqlx::AnyConnection;

    use iof_protocol::report::{
        Declared, FlagState, Full, Refusal, RefusalReason, Report, RevertReason, State,
    };
    use iof_protocol::vectors;

    use super::super::{Supplying, in_full};
    use super::*;
    use crate::config::SignerConfig;
    use crate::database;
    use crate::made_groups::Through;
    use crate::project_settings::tests::{Numbers, migrated, run};
    use crate::signer::Signer;

    const FLAGS: &[&str] = &["f0", "f1", "f2", "f3"];
    const GROUPS: &[&str] = &["g0", "g1", "g2"];
    const DEVICES: &[&str] = &["d0", "d1", "d2", "d3"];
    const SITES: &[&str] = &["oslo", "rome", "\"new\" york", "oslo", "rome", " bergen"];
    const VERSIONS: &[&str] = &["1.0.0", "1.2.0", "2.0.0"];

    /// What the project starts with. The connector sets `site`, which makes groups, and
    /// `tier`; an operator sets `owner`.
    const BASE: &str = "
        INSERT INTO flags (name, created_at) VALUES ('f0', 1), ('f1', 1), ('f2', 1), ('f3', 1);
        INSERT INTO groups (name, created_at) VALUES ('g0', 1), ('g1', 1), ('g2', 1);
        INSERT INTO settings (flag, scope, scope_id, value) VALUES
            ('f0', 'all', '', 'on'), ('f1', 'all', '', '50%'), ('f2', 'group', 'g0', 'on');
        INSERT INTO field_definitions
            (project, target, name, created_at, connector, makes_groups, must_be_known) VALUES
            ('default', 'device', 'site', 1, 1, 1, 0), ('default', 'device', 'tier', 1, 1, 0, 0),
            ('default', 'device', 'owner', 1, 0, 0, 1);
        INSERT INTO webhooks (project, url, events, secret, created_at) VALUES
            ('default', 'https://hooks.example',
             '[\"device.first_check_in\",\"flag.reverted\",\"flag.confirmed\"]', BYTES, 1);";

    /// A statement that gives every row of every table, and what numbers the sets, as text.
    async fn everything(connection: &mut AnyConnection) -> String {
        let postgres = database::is_postgres(connection);
        let tables: Vec<String> = sqlx::query_scalar(if postgres {
            "SELECT table_name::text FROM information_schema.tables
             WHERE table_schema = current_schema() AND table_type = 'BASE TABLE' ORDER BY 1"
        } else {
            "SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%'
             ORDER BY 1"
        })
        .fetch_all(&mut *connection)
        .await
        .unwrap();
        let mut parts = Vec::new();
        for table in tables {
            if postgres {
                parts.push(format!(
                    "SELECT '{table}' || t::text AS line FROM {table} t"
                ));
                continue;
            }
            let columns: Vec<String> =
                sqlx::query_scalar("SELECT 'quote(\"' || name || '\")' FROM pragma_table_info($1)")
                    .bind(&table)
                    .fetch_all(&mut *connection)
                    .await
                    .unwrap();
            parts.push(format!(
                "SELECT '{table}' || {} AS line FROM {table}",
                columns.join(" || ',' || ")
            ));
        }
        if postgres {
            parts.push("SELECT 'set_numbers' || last_value FROM set_numbers".to_owned());
        }
        let list = if postgres {
            "string_agg(line, ';' ORDER BY line)"
        } else {
            "group_concat(line, ';')"
        };
        format!(
            "SELECT {list} FROM (SELECT line FROM ({}) lines ORDER BY line) lines",
            parts.join(" UNION ALL ")
        )
    }

    async fn dump(connection: &mut AnyConnection, everything: &str) -> String {
        sqlx::query_scalar(sqlx::AssertSqlSafe(everything.to_owned()))
            .fetch_one(connection)
            .await
            .unwrap()
    }

    /// A change by an operator, or by whatever else changes what decides a device's set,
    /// `device`'s where it is of one.
    fn change(numbers: &mut Numbers, device: &str, at: i64) -> String {
        let (flag, group) = (numbers.of(FLAGS), numbers.of(GROUPS));
        let on = numbers.of(&["on", "off"]);
        let value = numbers.of(&["on", "off", "0%", "30%", "70%", "100%"]);
        let set = |scope: &str, id: &str, value: &str| {
            format!(
                "INSERT INTO settings (flag, scope, scope_id, value)
                     VALUES ('{flag}', '{scope}', '{id}', '{value}')
                 ON CONFLICT (project, flag, scope, scope_id) DO UPDATE SET value = excluded.value"
            )
        };
        // Of a device that is there, as a table that names one needs.
        let field = |name: &str, value: &str, by: &str| {
            format!(
                "INSERT INTO device_fields (project, device_id, name, value, set_at, given_by)
                     SELECT project, id, '{name}', '{value}', {at}, {by} FROM devices
                     WHERE id = '{device}'
                 ON CONFLICT (project, device_id, name) DO UPDATE SET
                     value = excluded.value, given_by = excluded.given_by"
            )
        };
        match numbers.below(25) {
            0 | 1 => set("all", "", value),
            2 | 3 => set("group", group, value),
            4 => set("device", device, on),
            5 => format!("DELETE FROM settings WHERE flag = '{flag}'"),
            6 => format!(
                "INSERT INTO disabled_flags (flag, disabled_by, disabled_at)
                     VALUES ('{flag}', 'a', 1) ON CONFLICT DO NOTHING"
            ),
            7 => "DELETE FROM disabled_flags".to_owned(),
            8 => format!(
                "DELETE FROM frozen_flags WHERE flag = '{flag}';
                 INSERT INTO frozen_flags (project, flag, number, frozen_by, frozen_at)
                     VALUES ('default', '{flag}', {at}, 'a', 1);
                 INSERT INTO frozen_devices (project, flag, number, device_id)
                     VALUES ('default', '{flag}', {at}, '{device}')"
            ),
            9 => "DELETE FROM frozen_flags".to_owned(),
            10 => format!(
                "UPDATE flags SET state = '{}' WHERE name = '{flag}'",
                numbers.of(&["active", "kept", "dropped"])
            ),
            11 => format!(
                "INSERT INTO flag_limits (flag, kind, value) VALUES ('{flag}', 'hardware', '{}')",
                numbers.of(&["A", "B"])
            ),
            12 => format!(
                "INSERT INTO flag_limits (flag, kind, range_min) VALUES ('{flag}',
                     'firmware_range', '{}')",
                numbers.of(VERSIONS)
            ),
            13 => "DELETE FROM flag_limits".to_owned(),
            14 => format!(
                "INSERT INTO group_devices (group_name, device_id) VALUES ('{group}', '{device}')
                 ON CONFLICT DO NOTHING"
            ),
            15 => format!("DELETE FROM group_devices WHERE device_id = '{device}'"),
            16 => {
                let (name, value) = match numbers.below(3) {
                    0 => ("NULL", numbers.of(VERSIONS)),
                    1 => ("'owner'", "us"),
                    _ => ("'site'", "oslo"),
                };
                let op = if name == "NULL" { "at_least" } else { "equals" };
                format!(
                    "DELETE FROM group_conditions WHERE group_name = '{group}';
                     INSERT INTO group_conditions (group_name, position, name, op, operands)
                         VALUES ('{group}', 1, {name}, '{op}', '[\"{value}\"]')"
                )
            }
            17 => format!(
                "INSERT INTO standing_exclusions (project, group_name, why, added_by, added_at)
                     VALUES ('default', '{group}', 'w', 'a', 1) ON CONFLICT DO NOTHING"
            ),
            18 => "DELETE FROM standing_exclusions".to_owned(),
            19 => field("owner", numbers.of(&["us", "them"]), "NULL"),
            // Often a value whose group no check-in has made yet.
            20 | 21 => field("site", &format!("site-{}", at % 50), "'operator'"),
            22 => "INSERT INTO retries (device_id, flag, revert_number, requested_by,
                       requested_at, project)
                   SELECT device_id, flag, revert_number, 'a', 1, project FROM device_flags
                   WHERE revert_number IS NOT NULL ON CONFLICT DO NOTHING"
                .to_owned(),
            23 => format!("DELETE FROM devices WHERE id = '{device}'"),
            _ => "DELETE FROM groups WHERE made_by IS NOT NULL".to_owned(),
        }
    }

    /// A report of `device` that holds the set numbered `held`, newer than the one with
    /// `sequence` and at times with one missed between.
    fn report(numbers: &mut Numbers, device: &str, sequence: u64, held: Option<u64>) -> Report {
        let full = sequence == 0 || numbers.below(2) == 0;
        let states = FLAGS
            .iter()
            .filter(|_| numbers.0 % 7 < 3)
            .map(|name| (*name).to_owned())
            .collect::<Vec<_>>()
            .into_iter()
            .map(|name| {
                let reverted = numbers.below(5) == 0;
                State {
                    name,
                    state: if reverted {
                        FlagState::Reverted
                    } else {
                        FlagState::Confirmed
                    },
                    waiting_for_restart: false,
                    revert_reason: reverted.then_some(RevertReason::Failure),
                    revert_number: reverted.then(|| 1 + numbers.below(2) as u64),
                    confirmed_by_condition: false,
                }
            })
            .collect();
        let refusal = match (numbers.below(30), held) {
            (0, Some(set)) => Some((set, RefusalReason::TooLarge)),
            (1, _) => Some((0, RefusalReason::Signature)),
            _ => None,
        };
        Report {
            version: [(1, 0), (2, 0), (2, 1)][numbers.below(3)],
            device_id: device.to_owned(),
            sequence: sequence + 1 + u64::from(numbers.below(20) == 0),
            take: None,
            held_set: held.filter(|_| refusal.is_none() && numbers.below(3) > 0),
            full: full.then(|| Full {
                firmware_version: numbers.of(VERSIONS).to_owned(),
                hardware_revision: numbers.of(&["A", "B"]).to_owned(),
                declared: FLAGS[numbers.below(2)..]
                    .iter()
                    .map(|name| Declared {
                        name: (*name).to_owned(),
                        restart: false,
                    })
                    .collect(),
            }),
            states,
            refusal: refusal.map(|(set, reason)| Refusal { set, reason }),
            // The signer holds key 1 alone.
            key_ids: Some(vec![if numbers.below(20) == 0 { 2 } else { 1 }]),
            fields: None,
        }
    }

    /// Whenever one read answers a check-in, serving it in full gives the same bytes and
    /// changes nothing in the database: no event, no change log, no set number. Whenever it
    /// does not, it has changed nothing itself; and once that check-in is served in full, one
    /// read answers the same again, unless something waits for the device's answer or its set
    /// cannot be built. Over changes and check-ins made at random.
    #[tokio::test]
    async fn one_read_answers_as_serving_in_full_does_and_only_when_that_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let location = migrated(&dir).await;
        let mut connection = database::open(&location).await.unwrap();
        run(&mut connection, BASE).await;
        let pool = database::pool(&location).await.unwrap();
        let key = dir.path().join("signing.pem");
        std::fs::copy(vectors::path("keys/key-1-private.pem"), &key).unwrap();
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
        let signer = Signer::open(&SignerConfig::File {
            path: key,
            key_id: 1,
        })
        .unwrap();
        let everything = everything(&mut connection).await;
        let mut numbers = Numbers(762);
        let mut last: BTreeMap<&str, Report> = BTreeMap::new();
        let mut fields: BTreeMap<&str, Value> = BTreeMap::new();
        let (mut answered, mut with_a_set, mut again) = (0, 0, 0);

        for round in 0..400 {
            let now = 1_764_633_600_000 + round;
            let mut device = numbers.of(DEVICES);
            // After a change, often a check-in that carries nothing, so that the change alone
            // decides which way it is served.
            let mut bare = false;
            if numbers.below(3) == 0 {
                let sql = change(&mut numbers, device, now);
                run(&mut connection, &sql).await;
                match numbers.below(3) {
                    0 => device = numbers.of(DEVICES),
                    1 => bare = true,
                    _ => {}
                }
            }
            let held: Option<i64> =
                sqlx::query_scalar("SELECT number FROM device_sets WHERE device_id = $1")
                    .bind(device)
                    .fetch_optional(&mut connection)
                    .await
                    .unwrap();
            let report = match (numbers.below(8), last.get(device)) {
                _ if bare => None,
                (0..3, _) => None,
                (3..6, Some(last)) => Some(last.clone()),
                (_, last) => {
                    let sequence = last.map_or(0, |last| last.sequence);
                    let held = held.map(|number| number as u64);
                    Some(self::report(&mut numbers, device, sequence, held))
                }
            };
            if let Some(report) = &report {
                last.insert(device, report.clone());
            }
            let values = match (numbers.below(8), fields.get(device)) {
                _ if bare => None,
                (0, _) => Some(json!({"site": numbers.of(SITES), "tier": "gold", "other": "x"})),
                (1, _) => Some(json!({"site": numbers.of(SITES)})),
                (2, _) => Some(json!([1])),
                (3..6, Some(values)) => Some(values.clone()),
                _ => None,
            };
            if let Some(values) = &values {
                fields.insert(device, values.clone());
            }
            let given = Given {
                key: None,
                report: report.as_ref(),
                fields: values.as_ref(),
                through: Through::UNNAMED,
            };
            for repeated in [false, true] {
                let before = dump(&mut connection, &everything).await;
                let one = answer(&pool, false, "default", device, given, now)
                    .await
                    .unwrap();
                let read = dump(&mut connection, &everything).await;
                let full = in_full(
                    &pool,
                    None,
                    Some(&signer),
                    ("default", device),
                    given,
                    Supplying::Done,
                    now,
                    &mut false,
                )
                .await
                .unwrap();
                let after = dump(&mut connection, &everything).await;

                let what = format!("round {round}, {device}, {report:?}, {values:?}");
                assert_eq!(read, before, "{what}");
                if let Some(one) = one {
                    assert_eq!(one.set, full, "{what}");
                    assert_eq!(after, before, "{what}");
                    answered += 1;
                    with_a_set += i32::from(full.is_some());
                } else if repeated && after == before {
                    let waits: i64 = sqlx::query_scalar(
                        "SELECT count(*) FROM devices d
                         LEFT JOIN device_sets s ON s.project = d.project AND s.device_id = d.id
                         WHERE d.id = $1 AND (d.full_report_requested = 1
                             OR s.refusal_reason IS NOT NULL OR s.number IS NULL
                             OR d.key_ids = '[2]'
                             OR EXISTS (SELECT 1 FROM retries r WHERE r.device_id = d.id)
                             OR EXISTS (SELECT 1 FROM device_fields f WHERE f.device_id = d.id
                                 AND f.name = 'site' AND f.value LIKE ' %'))",
                    )
                    .bind(device)
                    .fetch_one(&mut connection)
                    .await
                    .unwrap();
                    // A late report, and fields that are no object, are looked at each time.
                    let odd = values.as_ref().is_some_and(|values| !values.is_object());
                    let late = report
                        .as_ref()
                        .is_some_and(|report| last[device].sequence > report.sequence);
                    assert!(
                        waits == 1 || odd || late,
                        "not answered by one read: {what}"
                    );
                    again += 1;
                }
            }
        }

        assert!(
            answered > 150 && with_a_set > 50 && answered > with_a_set && again > 0,
            "{answered} answered by one read, {with_a_set} with a set, {again} not"
        );
    }
}
