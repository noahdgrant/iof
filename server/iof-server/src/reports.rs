//! Applying the report a check-in carries to the device's record, and retrying reverted
//! flags. See "Applying a report" in `design/server.md`.
//!
//! The record keeps one row per device and flag with the state last reported. A reverted
//! state also writes the row's revert reason and number, the revert record. Later states
//! leave the record in place, so a device that loses its own record, such as after a
//! factory reset, still has the flag left out of its set (IOF-30). Only the end of a
//! retry for that revert clears it.

use crate::database::{Bit, Pool, Turn};
use crate::freezes;
use crate::last_check_ins::LastCheckIns;
use crate::webhooks;
use serde_json::json;
use sha2::{Digest, Sha256};

use sqlx::any::AnyRow;
use sqlx::{AnyConnection, AssertSqlSafe, Connection, Row};

mod events;

use iof_protocol::report::{
    Declared, FlagState, Refusal, RefusalReason, Report, RevertReason, State,
};

/// What applying a check-in did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The check-in carried no report.
    NoReport,
    /// The report updated the record.
    Recorded,
    /// A report older than the last one recorded, or that one again, so nothing in it was
    /// used. The sequence rules are stated on `apply`.
    Ignored,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyError {
    /// The report can never be applied, such as one naming another device. The connector
    /// drops it.
    Invalid(String),
    Database(String),
    /// PostgreSQL rolled the transaction back, as it and another waited for each other.
    Deadlock(String),
}

impl From<sqlx::Error> for ApplyError {
    fn from(error: sqlx::Error) -> Self {
        if crate::database::is_deadlock(&error) {
            Self::Deadlock(error.to_string())
        } else {
            // A wait that ran out is noted in the request's budget, which answers for it.
            crate::database::ran_out(&error);
            Self::Database(error.to_string())
        }
    }
}

/// A device's record, as reports and check-ins left it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub first_check_in: i64,
    pub last_check_in: i64,
    pub firmware_version: Option<String>,
    pub hardware_revision: Option<String>,
    pub protocol_version: Option<(u64, u64)>,
    pub key_ids: Option<Vec<u64>>,
    pub report_sequence: Option<u64>,
    pub held_set: Option<u64>,
    pub declared: Option<Vec<Declared>>,
    /// IoF asks the device for a full report in its next flag set.
    pub full_report_requested: bool,
    /// The device refused the last set IoF built for it.
    pub refusal: Option<Refusal>,
    /// Ordered by name.
    pub flags: Vec<DeviceFlag>,
}

/// The latest reported state of one flag on a device, and its revert record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceFlag {
    pub name: String,
    pub state: FlagState,
    pub waiting_for_restart: bool,
    /// The agent confirmed it by the firmware developer's condition (IOF-294).
    pub confirmed_by_condition: bool,
    pub revert_reason: Option<RevertReason>,
    pub revert_number: Option<u64>,
    /// The revert number an operator's retry clears.
    pub retry: Option<u64>,
    /// IoF knows the device reverted the flag and no retry exists, so resolution leaves
    /// it off.
    pub reverted_without_retry: bool,
}

/// Applies a check-in from `device_id` of `project` at `now` (Unix milliseconds), with the report it
/// carries, in one transaction.
///
/// A device ID not yet known is created (IOF-12), and its creation queues
/// `device.first_check_in` (IOF-351). A report that repeats the one last
/// recorded is ignored. A report is older than the last one when its sequence number is
/// lower, or the same with a lower take number. A full report replaces the record,
/// unless it is older than the last report and holds no newer set than the record: it is
/// then a late copy and is ignored. A device that lost its store cannot be told from a
/// late copy of its first report, so for sequence number 0 IoF also asks for a full
/// report, which holds the newer set that carried the request, and adds the report's
/// key IDs to the record, so the set can be signed with one of them. While a full report
/// is asked for, an older report's refusal of the device's set is recorded, with the key
/// IDs it lists: see `take_refusal`. A changes-only report
/// older than the last one is ignored; one that repeats the last sequence number, from
/// an agent that sends no take number or taken later, is applied, except that it takes no flag out of reverted. One that skips a sequence
/// number, or comes from a device with no full report on file, is applied and IoF asks
/// for a full report; so does a check-in without a report from a device with no record.
pub async fn apply(
    database: &Pool,
    project: &str,
    device_id: &str,
    report: Option<&Report>,
    now: i64,
) -> Result<Outcome, ApplyError> {
    let held = database.last_check_ins();
    let mut transaction = database.begin(Turn::CheckIn(project, device_id)).await?;
    let applied = apply_in(&mut transaction, held, project, device_id, report, now).await?;
    transaction.commit().await?;
    if applied.hold_time {
        held.hold(project, device_id, now);
    }
    Ok(applied.outcome)
}

/// What [`apply_in`] did.
pub(crate) struct Applied {
    pub outcome: Outcome,
    /// The transaction leaves the device's last check-in time as it was: once it has
    /// committed, the caller has the time held, to be written with others'.
    pub hold_time: bool,
}

/// As [`apply`], in `transaction`, a check-in's under the device's turn, which it leaves to
/// commit. A known device whose report changes nothing costs one read and no write, unless
/// `held` has no room for its time.
pub(crate) async fn apply_in(
    transaction: &mut AnyConnection,
    held: &LastCheckIns,
    project: &str,
    device_id: &str,
    report: Option<&Report>,
    now: i64,
) -> Result<Applied, ApplyError> {
    if let Some(report) = report
        && report.device_id != device_id
    {
        return Err(ApplyError::Invalid(format!(
            "the report names device {:?}, not {device_id:?}",
            report.device_id
        )));
    }
    // A savepoint of the check-in's transaction.
    let mut transaction = Connection::begin(&mut *transaction).await?;
    // The device's turn keeps this row as it is read here but for its last check-in time.
    let known: Option<LastReport> = sqlx::query_as(
        "SELECT report_sequence, held_set, report_take, report_digest FROM devices
         WHERE project = $1 AND id = $2",
    )
    .bind(project)
    .bind(device_id)
    .fetch_optional(&mut *transaction)
    .await?;
    let hold_time = known.is_some() && held.has_room(project, device_id);
    if known.is_none() {
        sqlx::query(
            "INSERT INTO devices (id, first_check_in, last_check_in, project)
             VALUES ($1, $2, $2, $3)",
        )
        .bind(device_id)
        .bind(now)
        .bind(project)
        .execute(&mut *transaction)
        .await?;
        let data = json!({"device": device_id});
        webhooks::emit(
            &mut transaction,
            project,
            "device.first_check_in",
            data,
            now,
        )
        .await?;
    } else if !hold_time {
        sqlx::query(
            "UPDATE devices SET last_check_in = $1
             WHERE project = $2 AND id = $3 AND last_check_in < $1",
        )
        .bind(now)
        .bind(project)
        .bind(device_id)
        .execute(&mut *transaction)
        .await?;
    }
    let applied = |outcome| Applied { outcome, hold_time };
    let (last, last_held, last_take, last_digest) = known.unwrap_or_default();
    let outcome = match report {
        None => {
            if last.is_none() {
                request_full_report(&mut transaction, project, device_id).await?;
            }
            Outcome::NoReport
        }
        Some(report) => {
            let digest = digest(report);
            if last_digest.as_ref() == Some(&digest) {
                transaction.commit().await?;
                return Ok(applied(Outcome::Ignored));
            }
            let take = optional(report.take, "take number")?;
            let sequence = number(report.sequence, "report sequence")?;
            let held = optional(report.held_set, "held set number")?;
            let taken_before = take.zip(last_take).is_some_and(|(take, last)| take < last);
            let older =
                last.is_some_and(|last| sequence < last || (sequence == last && taken_before));
            // Set numbers only rise, so a set above the recorded one was issued since:
            // the report is newer than the record, whatever its sequence number.
            let newer_set = held.is_some_and(|held| last_held.is_none_or(|last| held > last));
            if report.full.is_some() {
                keep_declared(&mut transaction, project, device_id, report).await?;
            }
            if older && !(report.full.is_some() && newer_set) {
                if report.full.is_some() && sequence == 0 {
                    request_full_report(&mut transaction, project, device_id).await?;
                    add_key_ids(&mut transaction, project, device_id, report).await?;
                }
                let outcome =
                    take_refusal(&mut transaction, project, device_id, report, now).await?;
                transaction.commit().await?;
                return Ok(applied(outcome));
            }
            // Read before the report replaces them, to tell what is new to webhooks.
            let before = events::before(&mut transaction, project, device_id).await?;
            if report.full.is_some() {
                replace_record(&mut transaction, project, device_id, report).await?;
            } else {
                update_record(&mut transaction, project, device_id, report).await?;
                // `sequence >= last` here, and both fit in an i64, so this cannot overflow.
                if last.is_none_or(|last| sequence - last > 1) {
                    request_full_report(&mut transaction, project, device_id).await?;
                }
            }
            sqlx::query(
                "UPDATE devices SET report_take = $1, report_digest = $2
                 WHERE project = $3 AND id = $4",
            )
            .bind(take)
            .bind(digest)
            .bind(project)
            .bind(device_id)
            .execute(&mut *transaction)
            .await?;
            // A full report with no values says the firmware has set none.
            if report.full.is_some() || report.fields.is_some() {
                apply_fields(&mut transaction, project, device_id, report, now).await?;
            }
            let accepted = apply_states(
                &mut transaction,
                project,
                device_id,
                &report.states,
                report.full.is_some(),
            )
            .await?;
            // A set the device holds was not refused: a refusal recorded against it came
            // from a delivery that failed or a message someone else wrote.
            sqlx::query(
                "UPDATE device_sets SET refusal_reason = NULL
                 WHERE project = $1 AND device_id = $2 AND number = $3",
            )
            .bind(project)
            .bind(device_id)
            .bind(held)
            .execute(&mut *transaction)
            .await?;
            if let Some(refusal) = report.refusal {
                record_refusal(&mut transaction, project, device_id, refusal, held).await?;
            }
            events::emit(&mut transaction, project, device_id, &accepted, before, now).await?;
            Outcome::Recorded
        }
    };
    transaction.commit().await?;
    Ok(applied(outcome))
}

/// What a device's record keeps of `report` to tell whether the next repeats it. Decoded
/// reports differ in this text exactly when they differ, and one is only compared with the
/// last, so a change of format after an upgrade costs one report applied again.
pub(crate) fn digest(report: &Report) -> Vec<u8> {
    Sha256::digest(format!("{report:?}")).to_vec()
}

/// What a device's record says of its last report: its sequence number, the set it held, its
/// take number and its digest.
type LastReport = (Option<i64>, Option<i64>, Option<i64>, Option<Vec<u8>>);

/// Marks the flags a full report declares, however late it arrives, and those the device
/// declared until now, one of which may have been made since it said so. The name of a flag
/// that any device has ever declared is never used again (IOF-94).
async fn keep_declared(
    connection: &mut AnyConnection,
    project: &str,
    device_id: &str,
    report: &Report,
) -> Result<(), ApplyError> {
    let full = report.full.as_ref().expect("a full report");
    let names: Vec<&str> = full
        .declared
        .iter()
        .map(|flag| flag.name.as_str())
        .collect();
    let mut names: Vec<String> = names.into_iter().map(str::to_owned).collect();
    names.extend(declared_by(connection, project, device_id).await?);
    // The rows of both lists in one statement, in the order of their names, so two
    // check-ins whose lists overlap lock them in one order and neither waits for the other
    // in a circle. Rows already marked are not locked, which is nearly all after the first
    // report.
    let sql = format!(
        "SELECT name FROM flags
         WHERE project = $1 AND declared = 0 AND name IN (SELECT value FROM json_each($2))
         ORDER BY name{}",
        crate::database::for_no_key_update(connection)
    );
    let unmarked: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(project)
        .bind(json!(names).to_string())
        .fetch_all(&mut *connection)
        .await?;
    if !unmarked.is_empty() {
        mark_declared(connection, project, &json!(unmarked).to_string()).await?;
    }
    Ok(())
}

/// Marks the flags `device_id` declares now, before its record goes.
pub(crate) async fn mark_declared_by(
    connection: &mut AnyConnection,
    project: &str,
    device_id: &str,
) -> Result<(), sqlx::Error> {
    let names = declared_by(connection, project, device_id).await?;
    if names.is_empty() {
        return Ok(());
    }
    mark_declared(connection, project, &json!(names).to_string()).await
}

/// The names of the flags `device_id` declares now.
async fn declared_by(
    connection: &mut AnyConnection,
    project: &str,
    device_id: &str,
) -> Result<Vec<String>, sqlx::Error> {
    let stored: Option<Option<String>> =
        sqlx::query_scalar("SELECT declared_flags FROM devices WHERE project = $1 AND id = $2")
            .bind(project)
            .bind(device_id)
            .fetch_optional(&mut *connection)
            .await?;
    let Some(stored) = stored.flatten() else {
        return Ok(Vec::new());
    };
    let declared: Vec<(String, bool)> =
        serde_json::from_str(&stored).expect("declared flags are JSON");
    Ok(declared.into_iter().map(|(name, _)| name).collect())
}

/// Marks the flags of `names`, a JSON list, as declared by a device.
async fn mark_declared(
    connection: &mut AnyConnection,
    project: &str,
    names: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE flags SET declared = 1
         WHERE project = $1 AND declared = 0 AND name IN (SELECT value FROM json_each($2))",
    )
    .bind(project)
    .bind(names)
    .execute(connection)
    .await?;
    Ok(())
}

/// Marks the device's set refused: the one `refusal` names, unless the report holds it.
/// A refusal on signature names set 0, as the device does not trust the number of a set
/// whose signature failed: it is taken to be the current set.
async fn record_refusal(
    connection: &mut AnyConnection,
    project: &str,
    device_id: &str,
    refusal: Refusal,
    held: Option<i64>,
) -> Result<(), ApplyError> {
    let any_number = refusal.set == 0 && refusal.reason == RefusalReason::Signature;
    sqlx::query(
        "UPDATE device_sets SET refusal_reason = $1
         WHERE project = $2 AND device_id = $3 AND (($4 AND number IS DISTINCT FROM $5) OR number = $6)",
    )
    .bind(refusal_text(refusal.reason))
    .bind(project)
    .bind(device_id)
    .bind(any_number)
    .bind(held)
    .bind(number(refusal.set, "refused set number")?)
    .execute(connection)
    .await?;
    Ok(())
}

/// Takes the refusal of an older report, and the key IDs it lists, and nothing else of
/// it. A device that started its numbers again refuses its set under a number already
/// passed, and IoF could not otherwise sign one it accepts (IOF-135). Only while a full
/// report is asked for, and only a refusal of the current set: by its number, or on
/// signature from a device that holds no set. A refusal on signature names no set, so it
/// may be a late copy of one of an earlier set: the current set is marked refused only
/// when the keys listed leave out the one it is signed with.
async fn take_refusal(
    connection: &mut AnyConnection,
    project: &str,
    device_id: &str,
    report: &Report,
    now: i64,
) -> Result<Outcome, ApplyError> {
    let Some(refusal) = report.refusal else {
        return Ok(Outcome::Ignored);
    };
    let unnumbered =
        refusal.set == 0 && refusal.reason == RefusalReason::Signature && report.held_set.is_none();
    let current: Option<(i64, i64)> = sqlx::query_as(
        "SELECT s.number, s.key_id FROM device_sets s
         JOIN devices d ON d.project = s.project AND d.id = s.device_id
         WHERE s.project = $1 AND s.device_id = $2 AND d.full_report_requested = 1
             AND s.number IS DISTINCT FROM d.held_set",
    )
    .bind(project)
    .bind(device_id)
    .fetch_optional(&mut *connection)
    .await?;
    let Some((_, key)) = current.filter(|&(number, _)| unnumbered || number as u64 == refusal.set)
    else {
        return Ok(Outcome::Ignored);
    };
    let before = events::before(connection, project, device_id).await?;
    sqlx::query(
        "UPDATE devices SET key_ids = coalesce($1, key_ids) WHERE project = $2 AND id = $3",
    )
    .bind(key_ids(report))
    .bind(project)
    .bind(device_id)
    .execute(&mut *connection)
    .await?;
    let holds_key = report
        .key_ids
        .as_ref()
        .is_none_or(|ids| ids.contains(&(key as u64)));
    if !(unnumbered && holds_key) {
        let held = optional(report.held_set, "held set number")?;
        record_refusal(connection, project, device_id, refusal, held).await?;
        events::emit(connection, project, device_id, &[], before, now).await?;
    }
    Ok(Outcome::Recorded)
}

/// Adds the report's key IDs to those on record, which only widens what IoF may sign
/// with: the newest key its signer offers is still the one picked (IOF-135).
async fn add_key_ids(
    connection: &mut AnyConnection,
    project: &str,
    device_id: &str,
    report: &Report,
) -> Result<(), ApplyError> {
    let Some(added) = &report.key_ids else {
        return Ok(());
    };
    let recorded: Option<String> =
        sqlx::query_scalar("SELECT key_ids FROM devices WHERE project = $1 AND id = $2")
            .bind(project)
            .bind(device_id)
            .fetch_one(&mut *connection)
            .await?;
    let mut ids: Vec<u64> = recorded.map_or_else(Vec::new, |text| {
        serde_json::from_str(&text).expect("key IDs are JSON")
    });
    for id in added {
        if !ids.contains(id) {
            ids.push(*id);
        }
    }
    sqlx::query("UPDATE devices SET key_ids = $1 WHERE project = $2 AND id = $3")
        .bind(serde_json::to_string(&ids).expect("a list of numbers is JSON"))
        .bind(project)
        .bind(device_id)
        .execute(connection)
        .await?;
    Ok(())
}

async fn request_full_report(
    connection: &mut AnyConnection,
    project: &str,
    device_id: &str,
) -> Result<(), ApplyError> {
    sqlx::query("UPDATE devices SET full_report_requested = 1 WHERE project = $1 AND id = $2")
        .bind(project)
        .bind(device_id)
        .execute(connection)
        .await?;
    Ok(())
}

/// Replaces the device's record with a full report, and drops the flag rows it does not
/// list unless they hold a revert record.
async fn replace_record(
    connection: &mut AnyConnection,
    project: &str,
    device_id: &str,
    report: &Report,
) -> Result<(), ApplyError> {
    let full = report.full.as_ref().expect("a full report");
    let declared: Vec<(&str, bool)> = full
        .declared
        .iter()
        .map(|flag| (flag.name.as_str(), flag.restart))
        .collect();
    freezes::firmware_reported(connection, project, device_id, &full.firmware_version).await?;
    sqlx::query(
        "UPDATE devices SET firmware_version = $1, hardware_revision = $2, protocol_major = $3,
             protocol_minor = $4, key_ids = $5, report_sequence = $6, held_set = $7,
             declared_flags = $8, full_report_requested = 0
         WHERE project = $9 AND id = $10",
    )
    .bind(&full.firmware_version)
    .bind(&full.hardware_revision)
    .bind(number(report.version.0, "protocol major version")?)
    .bind(number(report.version.1, "protocol minor version")?)
    .bind(key_ids(report))
    .bind(number(report.sequence, "report sequence")?)
    .bind(optional(report.held_set, "held set number")?)
    .bind(serde_json::to_string(&declared).expect("a list of names and flags is JSON"))
    .bind(project)
    .bind(device_id)
    .execute(&mut *connection)
    .await?;
    sqlx::query(
        "DELETE FROM device_flags
         WHERE project = $1 AND device_id = $2 AND state != 'reverted' AND revert_number IS NULL",
    )
    .bind(project)
    .bind(device_id)
    .execute(connection)
    .await?;
    Ok(())
}

/// Updates the record with what a changes-only report carries.
async fn update_record(
    connection: &mut AnyConnection,
    project: &str,
    device_id: &str,
    report: &Report,
) -> Result<(), ApplyError> {
    sqlx::query(
        "UPDATE devices SET protocol_major = $1, protocol_minor = $2, report_sequence = $3,
             held_set = coalesce($4, held_set), key_ids = coalesce($5, key_ids)
         WHERE project = $6 AND id = $7",
    )
    .bind(number(report.version.0, "protocol major version")?)
    .bind(number(report.version.1, "protocol minor version")?)
    .bind(number(report.sequence, "report sequence")?)
    .bind(optional(report.held_set, "held set number")?)
    .bind(key_ids(report))
    .bind(project)
    .bind(device_id)
    .execute(connection)
    .await?;
    Ok(())
}

/// Replaces the device's values of the fields defined as reported by devices with those
/// the report carries (IOF-260). A value for any other field, or one that is not text a
/// field holds, is not taken: the rest of the report still counts, as refusing it all
/// would lose the flags' states. A value already held keeps its time.
async fn apply_fields(
    connection: &mut AnyConnection,
    project: &str,
    device_id: &str,
    report: &Report,
    now: i64,
) -> Result<(), ApplyError> {
    let values: Vec<(&String, &String)> = report
        .fields
        .iter()
        .flatten()
        .filter(|(_, value)| crate::conditions::is_value(value))
        .collect();
    let names: Vec<&String> = values.iter().map(|(name, _)| *name).collect();
    sqlx::query(
        "DELETE FROM device_fields
         WHERE project = $1 AND device_id = $2
           AND name NOT IN (SELECT value FROM json_each($3))
           AND name IN (SELECT name FROM field_definitions
                        WHERE project = $1 AND target = 'device' AND reported = 1)
           AND given_by IS NULL",
    )
    .bind(project)
    .bind(device_id)
    .bind(serde_json::to_string(&names).expect("names are JSON"))
    .execute(&mut *connection)
    .await?;
    for (name, value) in values {
        sqlx::query(
            "INSERT INTO device_fields (project, device_id, name, value, set_at)
             SELECT project, $2, name, $4, $5 FROM field_definitions
             WHERE project = $1 AND target = 'device' AND name = $3 AND reported = 1
             ON CONFLICT (project, device_id, name) DO UPDATE SET
                 value = excluded.value, set_at = excluded.set_at, given_by = NULL
             WHERE device_fields.value IS DISTINCT FROM excluded.value
                 OR device_fields.given_by IS NOT NULL",
        )
        .bind(project)
        .bind(device_id)
        .bind(name)
        .bind(value)
        .bind(now)
        .execute(&mut *connection)
        .await?;
    }
    Ok(())
}

/// Records the flags' reported states, and returns those it took, in the report's order.
/// A reverted state writes the revert record. A retry ends when the device reports the flag
/// in any state other than reverted for the retried revert number, and its revert record
/// ends with it. A reverted flag leaves that state only by a retry (IOF-30), so without one
/// a changes-only report, not `full`, that says otherwise was taken before the revert and
/// arrives late: its state of that flag is not taken.
///
/// The states go as one JSON list, so however many flags the report has, they cost two
/// statements, and a third when a retry ends. A flag the report names twice counts as its
/// last state.
async fn apply_states<'a>(
    connection: &mut AnyConnection,
    project: &str,
    device_id: &str,
    states: &'a [State],
    full: bool,
) -> Result<Vec<&'a State>, ApplyError> {
    let mut last: Vec<&State> = Vec::new();
    for state in states {
        last.retain(|kept| kept.name != state.name);
        last.push(state);
    }
    if last.is_empty() {
        return Ok(Vec::new());
    }
    let mut rows = Vec::new();
    for state in &last {
        let is_reverted = state.state == FlagState::Reverted;
        let (reason, revert) = if is_reverted {
            (
                state.revert_reason.map(revert_reason_text),
                optional(state.revert_number, "revert number")?,
            )
        } else {
            (None, None)
        };
        rows.push(json!({
            "name": state.name,
            "state": state_text(state.state),
            "waiting": i64::from(state.waiting_for_restart),
            "reason": reason,
            "revert": revert,
            "reverted": i64::from(is_reverted),
            "confirmed": i64::from(
                state.state == FlagState::Confirmed && state.confirmed_by_condition,
            ),
        }));
    }
    let rows = serde_json::Value::Array(rows).to_string();
    let taken: Vec<String> = sqlx::query_scalar(
        "INSERT INTO device_flags
             (device_id, flag, state, waiting_for_restart, revert_reason, revert_number, project,
              confirmed_by_condition)
         SELECT $2, json_extract(j.value, '$.name'), json_extract(j.value, '$.state'),
                CAST(json_extract(j.value, '$.waiting') AS BIGINT),
                json_extract(j.value, '$.reason'),
                CAST(json_extract(j.value, '$.revert') AS BIGINT), $1,
                CAST(json_extract(j.value, '$.confirmed') AS BIGINT)
         FROM json_each($3) j
         WHERE $4 = 1 OR json_extract(j.value, '$.state') = 'reverted' OR NOT EXISTS (
             SELECT 1 FROM device_flags f
             WHERE f.project = $1 AND f.device_id = $2 AND f.flag = json_extract(j.value, '$.name')
               AND f.state = 'reverted' AND NOT EXISTS (SELECT 1 FROM retries r
                   WHERE r.project = f.project AND r.device_id = f.device_id AND r.flag = f.flag))
         ON CONFLICT (project, device_id, flag) DO UPDATE SET
             state = excluded.state,
             waiting_for_restart = excluded.waiting_for_restart,
             confirmed_by_condition = excluded.confirmed_by_condition,
             revert_reason = CASE WHEN excluded.state = 'reverted'
                 THEN excluded.revert_reason ELSE device_flags.revert_reason END,
             revert_number = CASE WHEN excluded.state = 'reverted'
                 THEN excluded.revert_number ELSE device_flags.revert_number END
         RETURNING flag",
    )
    .bind(project)
    .bind(device_id)
    .bind(&rows)
    .bind(i64::from(full))
    .fetch_all(&mut *connection)
    .await?;
    let accepted: Vec<&State> = last
        .into_iter()
        .filter(|state| taken.contains(&state.name))
        .collect();
    if accepted.is_empty() {
        return Ok(accepted);
    }
    let names: Vec<&str> = accepted.iter().map(|state| state.name.as_str()).collect();
    let ended: Vec<(String, i64)> = sqlx::query_as(
        "DELETE FROM retries
         WHERE project = $1 AND device_id = $2 AND EXISTS (SELECT 1 FROM json_each($3) j
             WHERE json_extract(j.value, '$.name') = retries.flag
               AND json_extract(j.value, '$.name') IN (SELECT value FROM json_each($4))
               AND NOT (CAST(json_extract(j.value, '$.reverted') AS BIGINT) = 1
                   AND retries.revert_number
                       IS NOT DISTINCT FROM CAST(json_extract(j.value, '$.revert') AS BIGINT)))
         RETURNING flag, revert_number",
    )
    .bind(project)
    .bind(device_id)
    .bind(&rows)
    .bind(serde_json::to_string(&names).expect("names are JSON"))
    .fetch_all(&mut *connection)
    .await?;
    if !ended.is_empty() {
        let ended: Vec<serde_json::Value> = ended
            .into_iter()
            .map(|(flag, number)| json!({"name": flag, "revert": number}))
            .collect();
        sqlx::query(
            "UPDATE device_flags SET revert_reason = NULL, revert_number = NULL
             WHERE project = $1 AND device_id = $2 AND EXISTS (SELECT 1 FROM json_each($3) j
                 WHERE json_extract(j.value, '$.name') = device_flags.flag
                   AND CAST(json_extract(j.value, '$.revert') AS BIGINT)
                       = device_flags.revert_number)",
        )
        .bind(project)
        .bind(device_id)
        .bind(serde_json::Value::Array(ended).to_string())
        .execute(connection)
        .await?;
    }
    Ok(accepted)
}

/// The reverts a retry of the flag `$2` of the project `$1` takes: those on the device
/// `$3`, or on every device when it is null. A revert the device reported without a number
/// cannot be named, so it is not retried.
const RETRIED: &str = "FROM device_flags
     WHERE project = $1 AND flag = $2 AND revert_number IS NOT NULL
       AND ($3 IS NULL OR device_id = $3)";

/// Retries `flag` of `project` on `device`, or on every device of it when `None`, that IoF
/// knows reverted it (IOF-116, IOF-117). Each retry names the device's revert number, so it
/// clears that revert and no later one. Returns how many devices it retried.
pub async fn retry(
    connection: &mut AnyConnection,
    project: &str,
    flag: &str,
    device: Option<&str>,
    requested_by: &str,
    now: i64,
) -> Result<u64, String> {
    let result = sqlx::query(AssertSqlSafe(format!(
        "INSERT INTO retries
             (device_id, flag, revert_number, requested_by, requested_at, project)
         SELECT device_id, flag, revert_number, $4, $5, $1 {RETRIED}
         ON CONFLICT (project, device_id, flag) DO UPDATE SET
             revert_number = excluded.revert_number,
             requested_by = excluded.requested_by,
             requested_at = excluded.requested_at"
    )))
    .bind(project)
    .bind(flag)
    .bind(device)
    .bind(requested_by)
    .bind(now)
    .execute(connection)
    .await
    .map_err(|error| format!("cannot retry {flag}: {error}"))?;
    Ok(result.rows_affected())
}

/// How many devices [`retry`] would retry with the same arguments.
pub async fn retriable(
    connection: &mut AnyConnection,
    project: &str,
    flag: &str,
    device: Option<&str>,
) -> Result<i64, sqlx::Error> {
    let sql = format!("SELECT count(*) {RETRIED}");
    sqlx::query_scalar(AssertSqlSafe(sql))
        .bind(project)
        .bind(flag)
        .bind(device)
        .fetch_one(connection)
        .await
}

/// Reads the record of `device_id` of `project`, or `None` for a device that has never
/// checked in there.
pub async fn device(
    connection: &mut AnyConnection,
    project: &str,
    device_id: &str,
) -> Result<Option<Device>, String> {
    let failed = |error: sqlx::Error| {
        // A wait that ran out is noted in the request's budget, which answers for it.
        crate::database::ran_out(&error);
        format!("cannot read device {device_id}: {error}")
    };
    let Some(row) = sqlx::query(
        "SELECT d.first_check_in, d.last_check_in, d.firmware_version, d.hardware_revision,
             d.protocol_major, d.protocol_minor, d.key_ids, d.report_sequence, d.held_set,
             d.declared_flags, d.full_report_requested, s.number, s.refusal_reason
         FROM devices d
         LEFT JOIN device_sets s ON s.project = d.project AND s.device_id = d.id
         WHERE d.project = $1 AND d.id = $2",
    )
    .bind(project)
    .bind(device_id)
    .fetch_optional(&mut *connection)
    .await
    .map_err(failed)?
    else {
        return Ok(None);
    };
    let major: Option<i64> = row.get("protocol_major");
    let minor: Option<i64> = row.get("protocol_minor");
    let key_ids: Option<String> = row.get("key_ids");
    let declared: Option<String> = row.get("declared_flags");
    let set: Option<i64> = row.get("number");
    let refusal: Option<String> = row.get("refusal_reason");
    let mut device = Device {
        id: device_id.to_owned(),
        first_check_in: row.get("first_check_in"),
        last_check_in: row.get("last_check_in"),
        firmware_version: row.get("firmware_version"),
        hardware_revision: row.get("hardware_revision"),
        protocol_version: major.zip(minor).map(|(a, b)| (a as u64, b as u64)),
        key_ids: key_ids.map(|text| serde_json::from_str(&text).expect("key IDs are JSON")),
        report_sequence: row
            .get::<Option<i64>, _>("report_sequence")
            .map(|n| n as u64),
        held_set: row.get::<Option<i64>, _>("held_set").map(|n| n as u64),
        declared: declared.map(|text| {
            let pairs: Vec<(String, bool)> =
                serde_json::from_str(&text).expect("declared flags are JSON");
            pairs
                .into_iter()
                .map(|(name, restart)| Declared { name, restart })
                .collect()
        }),
        full_report_requested: row.get::<Bit, _>("full_report_requested").0,
        refusal: set.zip(refusal).map(|(set, reason)| Refusal {
            set: set as u64,
            reason: refusal_from(&reason),
        }),
        flags: Vec::new(),
    };
    let rows = sqlx::query(
        "SELECT f.flag, f.state, f.waiting_for_restart, f.revert_reason, f.revert_number,
             f.confirmed_by_condition,
             r.revert_number AS retry
         FROM device_flags f
         LEFT JOIN retries r ON r.project = f.project AND r.device_id = f.device_id
             AND r.flag = f.flag
         WHERE f.project = $1 AND f.device_id = $2 ORDER BY f.flag",
    )
    .bind(project)
    .bind(device_id)
    .fetch_all(connection)
    .await
    .map_err(failed)?;
    device.flags = rows.iter().map(device_flag).collect();
    Ok(Some(device))
}

/// A row of `device_flags` with the revert number of its retry as `retry`.
fn device_flag(row: &AnyRow) -> DeviceFlag {
    let state = state_from(row.get("state"));
    let revert_number: Option<i64> = row.get("revert_number");
    let retry: Option<i64> = row.get("retry");
    let reverted = state == FlagState::Reverted || revert_number.is_some();
    DeviceFlag {
        name: row.get("flag"),
        state,
        waiting_for_restart: row.get::<Bit, _>("waiting_for_restart").0,
        confirmed_by_condition: row.get::<Bit, _>("confirmed_by_condition").0,
        revert_reason: row
            .get::<Option<String>, _>("revert_reason")
            .map(|reason| revert_reason_from(&reason)),
        revert_number: revert_number.map(|n| n as u64),
        retry: retry.map(|n| n as u64),
        reverted_without_retry: reverted && retry.is_none(),
    }
}

/// A number from a report as SQLite stores it. SQLite's integers are signed 64-bit, so a
/// number above `i64::MAX` makes the report invalid.
fn number(value: u64, what: &str) -> Result<i64, ApplyError> {
    i64::try_from(value)
        .map_err(|_| ApplyError::Invalid(format!("the {what} {value} is too large")))
}

fn optional(value: Option<u64>, what: &str) -> Result<Option<i64>, ApplyError> {
    value.map(|value| number(value, what)).transpose()
}

fn key_ids(report: &Report) -> Option<String> {
    report
        .key_ids
        .as_ref()
        .map(|ids| serde_json::to_string(ids).expect("a list of numbers is JSON"))
}

// The text each value has in the schema's CHECK constraints.

pub(crate) fn state_text(state: FlagState) -> &'static str {
    match state {
        FlagState::Off => "off",
        FlagState::OnTrial => "on_trial",
        FlagState::Confirmed => "confirmed",
        FlagState::Reverted => "reverted",
    }
}

fn state_from(text: &str) -> FlagState {
    match text {
        "off" => FlagState::Off,
        "on_trial" => FlagState::OnTrial,
        "confirmed" => FlagState::Confirmed,
        "reverted" => FlagState::Reverted,
        other => unreachable!("the schema refuses flag state {other:?}"),
    }
}

pub(crate) fn revert_reason_text(reason: RevertReason) -> &'static str {
    match reason {
        RevertReason::Reset => "reset",
        RevertReason::Failure => "failure",
        RevertReason::LostContact => "lost_contact",
    }
}

fn revert_reason_from(text: &str) -> RevertReason {
    match text {
        "reset" => RevertReason::Reset,
        "failure" => RevertReason::Failure,
        "lost_contact" => RevertReason::LostContact,
        other => unreachable!("the schema refuses revert reason {other:?}"),
    }
}

pub(crate) fn refusal_text(reason: RefusalReason) -> &'static str {
    match reason {
        RefusalReason::Signature => "signature",
        RefusalReason::Device => "device",
        RefusalReason::Older => "older",
        RefusalReason::TooLarge => "too_large",
        RefusalReason::Version => "version",
        RefusalReason::Malformed => "malformed",
    }
}

fn refusal_from(text: &str) -> RefusalReason {
    match text {
        "signature" => RefusalReason::Signature,
        "device" => RefusalReason::Device,
        "older" => RefusalReason::Older,
        "too_large" => RefusalReason::TooLarge,
        "version" => RefusalReason::Version,
        "malformed" => RefusalReason::Malformed,
        other => unreachable!("the schema refuses refusal reason {other:?}"),
    }
}
