//! The devices a frozen flag stays on (IOF-269, IOF-270). See `design/freezing.md`.
//!
//! A freeze keeps the devices whose last set has the flag on. A fleet's worth of them is
//! found and written a part at a time before the freeze takes effect, so nobody waits for
//! it, and what check-ins changed meanwhile is made right in the transaction that puts the
//! freeze in effect. A set that was decided and not yet stored as a freeze began or took
//! effect is decided again (`sets::check_in`), so no set is missed and none decided before
//! the freeze is stored after it.

use std::collections::HashSet;

use serde_json::json;
use sqlx::AnyConnection;

use iof_protocol::flag_set::{self, Protocol};

use crate::database::{Pool, Turn, is_postgres};
use crate::resolve::inside;

/// How many devices are read, written or cleared at a time.
const SLICE: i64 = 2_000;

/// How old a freeze that never took effect is before its devices are cleared: far longer
/// than a request can take, so that none under way is touched.
const ABANDONED: i64 = 24 * 60 * 60 * 1000;

/// Those of a part of the project's devices whose last set has a flag on.
pub(crate) struct Slice {
    pub on: Vec<String>,
    /// The last device read, when more may follow.
    pub next: Option<String>,
}

/// A device's ID, its last set, the firmware version it last reported and the major and
/// minor protocol version its agent last reported.
type SetRow = (String, Vec<u8>, Option<String>, Option<i64>, Option<i64>);

/// Whether the set has the flag on for the device: it lists the flag, and the device's
/// firmware is within the limits it lists it with, as the device's agent matches them. That
/// is the agent it last reported, which may read a later version than the set's, as a set
/// is not built again for that alone. A set that can't be read has nothing on, the safe
/// state.
fn has_on(flag: &str, (device, set, firmware, major, minor): &SetRow) -> bool {
    let reported = major
        .zip(*minor)
        .map(|(major, minor)| (major as u64, minor as u64));
    let protocol = Protocol::of_reported(reported);
    match flag_set::listed_on(set, flag) {
        Ok(Some(limits)) => inside(&limits, firmware.as_deref(), |limit, firmware| {
            limit.admits_on(firmware, protocol)
        }),
        Ok(None) => false,
        Err(error) => {
            eprintln!("iof-server: cannot read the flag set of device {device:?}: {error}");
            false
        }
    }
}

/// Reads the devices after the device `after`. Every ID is above the empty one.
pub(crate) async fn slice(
    connection: &mut AnyConnection,
    project: &str,
    flag: &str,
    after: &str,
) -> Result<Slice, sqlx::Error> {
    let sets: Vec<SetRow> = sqlx::query_as(
        "SELECT s.device_id, s.bytes, d.firmware_version, d.protocol_major,
             d.protocol_minor FROM device_sets s
         JOIN devices d ON d.project = s.project AND d.id = s.device_id
         WHERE s.project = $1 AND s.device_id > $2 ORDER BY s.device_id LIMIT $3",
    )
    .bind(project)
    .bind(after)
    .bind(SLICE)
    .fetch_all(connection)
    .await?;
    let next = sets.last().filter(|_| sets.len() as i64 == SLICE);
    Ok(Slice {
        next: next.map(|(device, ..)| device.clone()),
        on: on(flag, sets),
    })
}

fn on(flag: &str, sets: Vec<SetRow>) -> Vec<String> {
    let on = sets.into_iter().filter(|set| has_on(flag, set));
    on.map(|(device, ..)| device).collect()
}

/// The devices after `after` up to `until`, or to the last, whose last set has each of
/// `flags` on, in the order of the flags: those a freeze of it would keep.
pub(crate) async fn on_between(
    connection: &mut AnyConnection,
    project: &str,
    flags: &[&str],
    (after, until): (&str, Option<&str>),
) -> Result<Vec<HashSet<String>>, sqlx::Error> {
    let up_to = if until.is_some() {
        "AND s.device_id <= $3"
    } else {
        ""
    };
    let sql = format!(
        "SELECT s.device_id, s.bytes, d.firmware_version, d.protocol_major,
             d.protocol_minor FROM device_sets s
         JOIN devices d ON d.project = s.project AND d.id = s.device_id
         WHERE s.project = $1 AND s.device_id > $2 {up_to}"
    );
    let query = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(project.to_owned())
        .bind(after.to_owned());
    let query = match until {
        Some(until) => query.bind(until.to_owned()),
        None => query,
    };
    let sets: Vec<SetRow> = query.fetch_all(connection).await?;
    let on = |flag: &&str| {
        let on = sets.iter().filter(|set| has_on(flag, set));
        on.map(|(device, ..)| device.clone()).collect()
    };
    Ok(flags.iter().map(on).collect())
}

/// The devices the flag's freeze keeps, or would keep were it frozen now.
pub(crate) async fn kept(
    connection: &mut AnyConnection,
    project: &str,
    flag: &str,
) -> Result<HashSet<String>, sqlx::Error> {
    if let Some(freeze) = current(connection, project, flag).await? {
        let devices: Vec<String> = sqlx::query_scalar(
            "SELECT device_id FROM frozen_devices
             WHERE project = $1 AND flag = $2 AND number = $3",
        )
        .bind(project)
        .bind(flag)
        .bind(freeze)
        .fetch_all(connection)
        .await?;
        return Ok(devices.into_iter().collect());
    }
    let mut kept = HashSet::new();
    let mut after = Some(String::new());
    while let Some(from) = after {
        let slice = slice(connection, project, flag, &from).await?;
        kept.extend(slice.on);
        after = slice.next;
    }
    Ok(kept)
}

/// The freeze in effect on the flag.
pub(crate) async fn current(
    connection: &mut AnyConnection,
    project: &str,
    flag: &str,
) -> Result<Option<i64>, sqlx::Error> {
    sqlx::query_scalar("SELECT number FROM frozen_flags WHERE project = $1 AND flag = $2")
        .bind(project)
        .bind(flag)
        .fetch_optional(connection)
        .await
}

/// How many devices `freeze` keeps the flag on.
pub(crate) async fn count(
    connection: &mut AnyConnection,
    project: &str,
    flag: &str,
    freeze: i64,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT count(*) FROM frozen_devices WHERE project = $1 AND flag = $2 AND number = $3",
    )
    .bind(project)
    .bind(flag)
    .bind(freeze)
    .fetch_one(connection)
    .await
}

/// Begins a freeze, which nothing sees before [`take_effect`], and gives its number: the
/// next set number, which no set then has, so every set stored from here on has a higher
/// one.
pub(crate) async fn begin(
    connection: &mut AnyConnection,
    project: &str,
    flag: &str,
    now: i64,
) -> Result<i64, sqlx::Error> {
    // Under the project's turn alone, so above every number of a set of the project decided
    // before, and below every one decided after.
    let freeze = crate::sets::next_number(connection, now).await?;
    let outdated = if is_postgres(connection) {
        "UPDATE projects SET outdated_through = $1 WHERE name = $2"
    } else {
        "UPDATE meta SET outdated_through = $1 WHERE $2 = $2"
    };
    sqlx::query(outdated)
        .bind(freeze)
        .bind(project)
        .execute(&mut *connection)
        .await?;
    loosen(connection, project, flag, freeze, (false, now)).await?;
    Ok(freeze)
}

/// Notes `freeze`, begun or ended at `now`, as one whose devices are not all settled. On
/// PostgreSQL, where its number is not the time, when it began is kept beside it.
async fn loosen(
    connection: &mut AnyConnection,
    project: &str,
    flag: &str,
    freeze: i64,
    (ended, now): (bool, i64),
) -> Result<(), sqlx::Error> {
    let sql = if is_postgres(connection) {
        "INSERT INTO loose_freezes (number, project, flag, ended, began_at)
         VALUES ($1, $2, $3, $4, $5)"
    } else {
        "INSERT INTO loose_freezes (number, project, flag, ended) VALUES ($1, $2, $3, $4)"
    };
    let query = sqlx::query(sql)
        .bind(freeze)
        .bind(project)
        .bind(flag)
        .bind(i64::from(ended));
    let query = if is_postgres(connection) {
        query.bind(now)
    } else {
        query
    };
    query.execute(connection).await?;
    Ok(())
}

/// Writes `devices` as ones that `freeze` keeps. One removed meanwhile is left out, also
/// when it is back and has no set yet, and so is every one when the flag was deleted.
pub(crate) async fn add(
    connection: &mut AnyConnection,
    project: &str,
    flag: &str,
    freeze: i64,
    devices: &[String],
) -> Result<(), sqlx::Error> {
    if devices.is_empty() {
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO frozen_devices (project, flag, number, device_id)
         SELECT d.project, f.name, $3, d.id FROM devices d
         JOIN device_sets s ON s.project = d.project AND s.device_id = d.id
         JOIN flags f ON f.project = d.project AND f.name = $2
         WHERE d.project = $1 AND d.id IN (SELECT value FROM json_each($4))",
    )
    .bind(project)
    .bind(flag)
    .bind(freeze)
    .bind(json!(devices).to_string())
    .execute(connection)
    .await?;
    Ok(())
}

/// Notes a device that reports another firmware version than the one on record while a freeze
/// is being written: the limits in its set may have kept it, or left it out, by the old one.
pub(crate) async fn firmware_reported(
    connection: &mut AnyConnection,
    project: &str,
    device: &str,
    firmware: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO loose_devices (number, project, device_id)
         SELECT l.number, d.project, d.id FROM loose_freezes l
         JOIN devices d ON d.project = l.project AND d.id = $2
         WHERE l.project = $1 AND l.ended = 0 AND d.firmware_version IS DISTINCT FROM $3
         ON CONFLICT DO NOTHING",
    )
    .bind(project)
    .bind(device)
    .bind(firmware)
    .execute(connection)
    .await?;
    Ok(())
}

/// Puts `freeze` in effect, and gives how many devices it keeps. A device whose set was
/// stored since it began is judged by that set, and one whose firmware changed by that
/// firmware. One of those with no set, as it was removed and is back, is not kept.
pub(crate) async fn take_effect(
    connection: &mut AnyConnection,
    project: &str,
    flag: &str,
    freeze: i64,
    (by, now): (&str, i64),
) -> Result<i64, sqlx::Error> {
    let sets: Vec<SetRow> = sqlx::query_as(
        "SELECT s.device_id, s.bytes, d.firmware_version, d.protocol_major,
             d.protocol_minor FROM device_sets s
         JOIN devices d ON d.project = s.project AND d.id = s.device_id
         WHERE s.project = $1 AND s.number > $2
         UNION ALL
         SELECT s.device_id, s.bytes, d.firmware_version, d.protocol_major,
             d.protocol_minor FROM loose_devices l
         JOIN devices d ON d.project = l.project AND d.id = l.device_id
         JOIN device_sets s ON s.project = d.project AND s.device_id = d.id
         WHERE l.project = $1 AND l.number = $2",
    )
    .bind(project)
    .bind(freeze)
    .fetch_all(&mut *connection)
    .await?;
    sqlx::query(
        "DELETE FROM frozen_devices WHERE project = $1 AND flag = $2 AND number = $3
             AND device_id IN (
                 SELECT device_id FROM device_sets WHERE project = $1 AND number > $3
                 UNION ALL SELECT device_id FROM loose_devices WHERE number = $3)",
    )
    .bind(project)
    .bind(flag)
    .bind(freeze)
    .execute(&mut *connection)
    .await?;
    add(connection, project, flag, freeze, &on(flag, sets)).await?;
    sqlx::query(
        "INSERT INTO frozen_flags (project, flag, number, frozen_by, frozen_at)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(project)
    .bind(flag)
    .bind(freeze)
    .bind(by)
    .bind(now)
    .execute(&mut *connection)
    .await?;
    sqlx::query("DELETE FROM loose_freezes WHERE number = $1")
        .bind(freeze)
        .execute(&mut *connection)
        .await?;
    // Every set of the project decided before this, which holds its turn alone, has a
    // number up to the last one given.
    let outdated = if is_postgres(connection) {
        "UPDATE projects SET outdated_through = (SELECT last_value FROM set_numbers)
         WHERE name = $1"
    } else {
        "UPDATE meta SET outdated_through = last_set_number WHERE $1 = $1"
    };
    sqlx::query(outdated)
        .bind(project)
        .execute(&mut *connection)
        .await?;
    count(connection, project, flag, freeze).await
}

/// Samples the frozen devices again, outside any transaction, so it holds no lock on the
/// table past itself. PostgreSQL keeps the plan of a check-in's reads that it made when no
/// device was frozen, which reads every row of the table, until it has.
pub(crate) async fn sample(pool: &Pool) -> Result<(), sqlx::Error> {
    if pool.is_postgres() {
        // Outside any transaction, so it holds no lock on the table past itself.
        sqlx::query("ANALYZE frozen_devices")
            .execute(&mut *pool.reading().await?)
            .await?;
    }
    Ok(())
}

/// Freezes the flag within one transaction, as an import does, which holds the database
/// while it writes.
pub(crate) async fn at_once(
    connection: &mut AnyConnection,
    project: &str,
    flag: &str,
    (by, now): (&str, i64),
) -> Result<(), sqlx::Error> {
    let devices: Vec<String> = kept(connection, project, flag).await?.into_iter().collect();
    let freeze = begin(connection, project, flag, now).await?;
    add(connection, project, flag, freeze, &devices).await?;
    take_effect(connection, project, flag, freeze, (by, now)).await?;
    Ok(())
}

/// Ends the flag's freeze, and says whether there was one. [`clear`] then clears its
/// devices.
pub(crate) async fn end(
    connection: &mut AnyConnection,
    project: &str,
    flag: &str,
    now: i64,
) -> Result<bool, sqlx::Error> {
    let Some(freeze) = current(connection, project, flag).await? else {
        return Ok(false);
    };
    sqlx::query("DELETE FROM frozen_flags WHERE project = $1 AND flag = $2")
        .bind(project)
        .bind(flag)
        .execute(&mut *connection)
        .await?;
    loosen(connection, project, flag, freeze, (true, now)).await?;
    Ok(true)
}

/// Gives up `freeze`, which did not take effect: no more devices are noted for it, and
/// [`clear`] clears what it wrote.
pub(crate) async fn abandon(
    connection: &mut AnyConnection,
    freeze: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE loose_freezes SET ended = 1 WHERE number = $1")
        .bind(freeze)
        .execute(connection)
        .await?;
    Ok(())
}

/// Clears the devices kept by and noted for freezes that have ended, and of those that never took effect and
/// nobody is writing any more. It takes its project's turn alone for a part of them at a
/// time.
pub(crate) async fn clear(pool: &Pool, now: i64) -> Result<(), sqlx::Error> {
    loop {
        // A freeze that never took effect is found by when it began: on SQLite its number.
        let began = if pool.is_postgres() {
            "began_at"
        } else {
            "number"
        };
        let sql = format!(
            "SELECT number, project, flag FROM loose_freezes
             WHERE (ended = 1 OR {began} < $1) AND ($2 IS NULL OR project = $2)
             ORDER BY number LIMIT 1"
        );
        let since = now.saturating_sub(ABANDONED);
        let found = loose(&mut *pool.read().await?, &sql, since, None).await?;
        let Some((_, project, _)) = found else {
            return Ok(());
        };
        let mut transaction = pool.begin(Turn::Change(&project)).await?;
        // Found again under the turn, in its project: another copy may have cleared it
        // meanwhile.
        let Some((freeze, _, flag)) = loose(&mut transaction, &sql, since, Some(&project)).await?
        else {
            continue;
        };
        // One range of the key, found first. Joined in one statement, the parts would each be
        // compared with the whole freeze where the database has no statistics of it yet.
        let last: Option<String> = sqlx::query_scalar(
            "SELECT device_id FROM frozen_devices WHERE project = $1 AND flag = $2 AND number = $3
             ORDER BY device_id LIMIT 1 OFFSET $4",
        )
        .bind(&project)
        .bind(&flag)
        .bind(freeze)
        .bind(SLICE - 1)
        .fetch_optional(&mut *transaction)
        .await?;
        let sql = match last {
            Some(_) => {
                "DELETE FROM frozen_devices WHERE project = $1 AND flag = $2 AND number = $3
                     AND device_id <= $4"
            }
            None => "DELETE FROM frozen_devices WHERE project = $1 AND flag = $2 AND number = $3",
        };
        let mut rows = sqlx::query(sql).bind(&project).bind(&flag).bind(freeze);
        if let Some(last) = &last {
            rows = rows.bind(last);
        }
        rows.execute(&mut *transaction).await?;
        if last.is_none() {
            clear_noted(&mut transaction, freeze).await?;
        }
        transaction.commit().await?;
    }
}

/// The first freeze `sql` finds whose devices are to be cleared.
async fn loose(
    connection: &mut AnyConnection,
    sql: &str,
    since: i64,
    project: Option<&str>,
) -> Result<Option<(i64, String, String)>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(sql.to_owned()))
        .bind(since)
        .bind(project)
        .fetch_optional(connection)
        .await
}

/// Clears a part of the devices noted for `freeze`, and the freeze itself with the last of
/// them, which are deleted with it.
async fn clear_noted(connection: &mut AnyConnection, freeze: i64) -> Result<(), sqlx::Error> {
    let last: Option<String> = sqlx::query_scalar(
        "SELECT device_id FROM loose_devices WHERE number = $1
         ORDER BY device_id LIMIT 1 OFFSET $2",
    )
    .bind(freeze)
    .bind(SLICE - 1)
    .fetch_optional(&mut *connection)
    .await?;
    let clearing = match last {
        Some(last) => {
            sqlx::query("DELETE FROM loose_devices WHERE number = $1 AND device_id <= $2")
                .bind(freeze)
                .bind(last)
        }
        None => sqlx::query("DELETE FROM loose_freezes WHERE number = $1").bind(freeze),
    };
    clearing.execute(connection).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use iof_protocol::flag_set::{Flag, FlagSet, Protocol, encode, envelope, protected};

    use super::*;
    use crate::database::opened;

    /// It is a new device, which the freeze leaves out, though its part of the fleet was
    /// read while it had the flag on.
    #[tokio::test]
    async fn a_device_removed_and_back_while_the_freeze_is_written_is_not_kept() {
        let (_dir, pool, _) = opened().await;
        let mut connection = pool.writing().await;
        let set = FlagSet {
            protocol: Protocol::V1,
            device_id: "d".to_owned(),
            number: 1,
            flags: vec![Flag {
                name: "radio".to_owned(),
                limits: Vec::new(),
                retry: None,
            }],
            disabled: Vec::new(),
            full_report: false,
        };
        let insert = "INSERT INTO devices (id, first_check_in, last_check_in)
                      SELECT value, 1, 1 FROM json_each($1)";
        sqlx::query("INSERT INTO flags (name, created_at) VALUES ('radio', 1)")
            .execute(&mut connection)
            .await
            .unwrap();
        let all = json!(["reports", "silent", "stays"]).to_string();
        sqlx::query(insert)
            .bind(all)
            .execute(&mut connection)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO device_sets (project, device_id, number, content_hash, bytes, key_id)
             SELECT project, id, 1, $1, $2, 1 FROM devices",
        )
        .bind(vec![0u8; 32])
        .bind(envelope(&protected(1), &encode(&set), &[0; 64]))
        .execute(&mut connection)
        .await
        .unwrap();

        let freeze = begin(&mut connection, "default", "radio", 10)
            .await
            .unwrap();
        let slice = slice(&mut connection, "default", "radio", "")
            .await
            .unwrap();
        assert_eq!(slice.on, ["reports", "silent", "stays"]);
        sqlx::query("DELETE FROM devices WHERE id <> 'stays'")
            .execute(&mut connection)
            .await
            .unwrap();
        // Neither has a set yet, as when the signer does not answer.
        let back = json!(["reports", "silent"]).to_string();
        sqlx::query(insert)
            .bind(back)
            .execute(&mut connection)
            .await
            .unwrap();
        firmware_reported(&mut connection, "default", "reports", "1.0.0")
            .await
            .unwrap();
        add(&mut connection, "default", "radio", freeze, &slice.on)
            .await
            .unwrap();
        let by = ("ops", 20);
        take_effect(&mut connection, "default", "radio", freeze, by)
            .await
            .unwrap();

        let kept = kept(&mut connection, "default", "radio").await.unwrap();
        assert_eq!(kept, HashSet::from(["stays".to_owned()]));
    }
}
