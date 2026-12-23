//! The last check-in times of known devices, which a copy holds for a few seconds and
//! writes together. See "Last check-in times" in `design/server.md`.
//!
//! A check-in's time is held once its transaction has committed, and leaves only once it is
//! written, so a write that fails or is cut short loses none: the next one writes them. A
//! copy that crashes loses those it holds, and nothing else (IOF-243).

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::json;
use sqlx::AnyConnection;

use crate::database::{self, Pool, Turn, Uncommitted};

/// How long a copy holds the times before it writes them. A second or two would write a
/// large fleet's nearly as often as it checks in; a minute would show in the web UI, which
/// tells times to the minute. At five seconds one commit already stands for every check-in
/// of a copy in that time, so waiting longer saves next to nothing.
const INTERVAL: Duration = Duration::from_secs(5);

/// How many times a copy holds, some 10 MB of them, plus those of the check-ins under way
/// as it gets there. Above it a check-in writes its device's time itself, in its own
/// transaction, so no time is lost and the copy's memory has a bound.
const MOST: usize = 100_000;

/// How many times one transaction writes: few enough that a check-in which waits for the
/// connection on SQLite, or for a device's row on PostgreSQL, hardly waits.
const BATCH: usize = 1_000;

/// Each project's devices with a time to write, by project and device ID.
type Held = BTreeMap<String, BTreeMap<String, i64>>;

/// The times one copy holds.
#[derive(Default)]
pub(crate) struct LastCheckIns(Mutex<Held>);

impl LastCheckIns {
    fn held(&self) -> MutexGuard<'_, Held> {
        // Each use makes one change at a time, so a panic leaves it whole.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the time of `device` can be held: it has one held already, or there is room.
    pub(crate) fn has_room(&self, project: &str, device: &str) -> bool {
        let held = self.held();
        held.values().map(BTreeMap::len).sum::<usize>() < MOST
            || held
                .get(project)
                .is_some_and(|devices| devices.contains_key(device))
    }

    /// Holds the time of a check-in of `device` that has committed, to be written.
    pub(crate) fn hold(&self, project: &str, device: &str, now: i64) {
        let mut held = self.held();
        let devices = held.entry(project.to_owned()).or_default();
        let time = devices.entry(device.to_owned()).or_insert(now);
        *time = now.max(*time);
    }

    /// The next times of `project` to write, in the order of the device IDs, after `after`.
    fn batch(&self, project: &str, after: Option<&String>) -> Vec<(String, i64)> {
        let held = self.held();
        let Some(devices) = held.get(project) else {
            return Vec::new();
        };
        let after = after.map_or(std::ops::Bound::Unbounded, std::ops::Bound::Excluded);
        devices
            .range::<String, _>((after, std::ops::Bound::Unbounded))
            .take(BATCH)
            .map(|(device, time)| (device.clone(), *time))
            .collect()
    }

    /// Lets go of the times of `batch`, now written, but for those of the devices `behind`
    /// and those of a check-in since.
    fn forget(&self, project: &str, batch: &[(String, i64)], behind: &[String]) {
        let mut held = self.held();
        let Some(devices) = held.get_mut(project) else {
            return;
        };
        for (device, time) in batch {
            if devices.get(device) == Some(time) && !behind.contains(device) {
                devices.remove(device);
            }
        }
        if devices.is_empty() {
            held.remove(project);
        }
    }
}

/// Writes the times this copy holds every [`INTERVAL`], for as long as it serves. One that
/// cannot be written, as while the database is away, is tried again at the next.
pub(crate) async fn run(pool: &Pool) -> Infallible {
    loop {
        tokio::time::sleep(INTERVAL).await;
        if let Err(why) = write_held(pool).await {
            eprintln!("iof-server: cannot write last check-in times, and will try again: {why}");
        }
    }
}

/// Writes every time this copy holds now. A stop calls it once the last check-in has ended
/// and before the pool closes. It may be called at any time, and cut short at any time.
///
/// Each of its transactions waits for the database within `database_wait_ms`, as timed work
/// does. A project whose times cannot be written, as while a long change of it runs, keeps
/// them, the others' are still written, and the first failure is returned.
pub async fn write_held(pool: &Pool) -> Result<(), String> {
    pool.timed(async {
        let mut failure = None;
        let projects: Vec<String> = pool.last_check_ins().held().keys().cloned().collect();
        for project in projects {
            if let Err(why) = write_project(pool, &project).await {
                failure.get_or_insert(why);
            }
        }
        failure.map_or(Ok(()), Err)
    })
    .await
}

async fn write_project(pool: &Pool, project: &str) -> Result<(), String> {
    let held = pool.last_check_ins();
    let mut batch = held.batch(project, None);
    while let Some((last, _)) = batch.last() {
        let failed = |error: sqlx::Error| error.to_string();
        let mut transaction = pool.begin(Turn::Shared(project)).await.map_err(failed)?;
        let behind = write(&mut transaction, project, &batch)
            .await
            .map_err(failed)?;
        database::commit(transaction)
            .await
            .map_err(|error| match error {
                Uncommitted::OutOfTime => "the wait for the database ran out".to_owned(),
                Uncommitted::Unknown(error) | Uncommitted::Failed(error) => failed(error),
            })?;
        held.forget(project, &batch, &behind);
        batch = held.batch(project, Some(last));
    }
    Ok(())
}

/// Writes the times of `batch`, on PostgreSQL in one statement, and gives the devices it left behind.
///
/// It only updates, so a device removed since is not made again, and only a row with an
/// earlier time, so a time another copy wrote never moves backwards.
///
/// On PostgreSQL it locks the rows in the order of their IDs, the same on every copy, and
/// passes over a row a check-in or another copy's batch holds, whose device it leaves
/// behind. So it waits for nobody's row while it holds others, and is in no deadlock.
async fn write(
    connection: &mut AnyConnection,
    project: &str,
    batch: &[(String, i64)],
) -> Result<Vec<String>, sqlx::Error> {
    if database::is_postgres(connection) {
        let times: Vec<_> = batch
            .iter()
            .map(|(device, time)| json!({"id": device, "time": time}))
            .collect();
        let times = serde_json::Value::Array(times).to_string();
        return sqlx::query_scalar(
            "WITH given AS MATERIALIZED (
                 SELECT id, time FROM jsonb_to_recordset($2::text::jsonb) AS t(id text, time bigint)
             ), locked AS MATERIALIZED (
                 SELECT d.id FROM devices d JOIN given g ON g.id = d.id
                 WHERE d.project = $1 AND d.last_check_in < g.time
                 ORDER BY d.id FOR NO KEY UPDATE OF d SKIP LOCKED
             ), written AS (
                 UPDATE devices d SET last_check_in = greatest(d.last_check_in, g.time)
                 FROM locked l JOIN given g ON g.id = l.id
                 WHERE d.project = $1 AND d.id = l.id
                 RETURNING d.id
             )
             SELECT g.id FROM given g JOIN devices d ON d.project = $1 AND d.id = g.id
             WHERE d.last_check_in < g.time AND g.id NOT IN (SELECT id FROM written)",
        )
        .bind(project)
        .bind(times)
        .fetch_all(connection)
        .await;
    }
    // SQLite plans one statement for them all as a read of every device of the project, and
    // each of these is a call in the same process.
    for (device, time) in batch {
        sqlx::query(
            "UPDATE devices SET last_check_in = $1
             WHERE project = $2 AND id = $3 AND last_check_in < $1",
        )
        .bind(time)
        .bind(project)
        .bind(device)
        .execute(&mut *connection)
        .await?;
    }
    Ok(Vec::new())
}
