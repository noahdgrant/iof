//! Field values a project's field source, a plugin, supplies at a device's check-in
//! (IOF-337 to IOF-339, IOF-342). See "From a plugin" in `design/lookup.md`.
//!
//! The check-in applies the report, lets the database go, asks the plugin and then, in the
//! transaction that decides the flag set, stores the answer, so that check-in's set follows
//! it. No answer in time keeps the device's values.

use std::collections::{BTreeSet, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::json;
use sqlx::AnyConnection;

use crate::conditions;
use crate::connector_fields::{self, Source};
use crate::plugins::{self, FieldSource, Plugins, Supply};

/// The check-ins of this server that may still store an answer of a field source. It holds
/// those under way and nothing of the others, so it does not grow with the fleet.
#[derive(Default)]
pub(crate) struct Calls(Arc<Mutex<UnderWay>>);

#[derive(Default)]
struct UnderWay {
    /// Each by its device, when it began and a number of its own. A device ID that two
    /// projects use is one device here: at worst an answer is written that need not be, and
    /// a project renamed meanwhile changes nothing.
    calls: BTreeSet<(String, i64, u64)>,
    begun: u64,
}

impl Calls {
    /// Counts a check-in of `device_id` that began at `started` until what this returns is
    /// dropped. A check-in does so before it first waits for anything, the database included,
    /// so none that began later can end without seeing it.
    pub(crate) fn begin(&self, device_id: &str, started: i64) -> Call {
        let mut under_way = locked(&self.0);
        under_way.begun += 1;
        let key = (device_id.to_owned(), started, under_way.begun);
        under_way.calls.insert(key.clone());
        Call {
            all: self.0.clone(),
            key,
        }
    }
}

fn locked(under_way: &Mutex<UnderWay>) -> MutexGuard<'_, UnderWay> {
    // Each use makes one change to the set, so a panic leaves it whole.
    under_way.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A check-in that may still store its field source's answer. Dropping it says that it no
/// longer can, however the check-in ended.
pub(crate) struct Call {
    all: Arc<Mutex<UnderWay>>,
    key: (String, i64, u64),
}

impl Call {
    /// The time the check-in began, Unix milliseconds.
    fn started(&self) -> i64 {
        self.key.1
    }

    /// Whether a check-in of the same device that began earlier may still store an answer.
    fn follows_one_under_way(&self) -> bool {
        let (device, started, _) = &self.key;
        let earlier = (device.clone(), i64::MIN, 0)..(device.clone(), *started, 0);
        locked(&self.all).calls.range(earlier).next().is_some()
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        locked(&self.all).calls.remove(&self.key);
    }
}

/// What a project's field source answered at a check-in.
pub(crate) struct Answer {
    pub supply: Supply,
    /// The field source that answered, as it was granted when it was asked.
    pub source: FieldSource,
    /// The check-in: of two answers for a device, that of the one that began later is kept.
    pub call: Call,
    /// The device's first check-in when it was asked about, which tells it from a device
    /// removed and checked in again since.
    pub since: i64,
}

/// The field source of `project` and the fields a plugin sets there, or `None` when there
/// is no such field, or no field source that is on, and so nothing to ask. A project with
/// no such field reads no plugin.
pub(crate) async fn of_project(
    connection: &mut AnyConnection,
    project: &str,
) -> Result<Option<(FieldSource, Vec<String>)>, sqlx::Error> {
    let fields = connector_fields::defined(connection, project, Source::Plugin).await?;
    if fields.is_empty() {
        return Ok(None);
    }
    let source = plugins::field_source(connection, project).await?;
    Ok(source.map(|source| (source, fields)))
}

/// The question a field source is asked about `device_id`, whose record the check-in has
/// just written: the versions it reported, the fields a plugin sets and when the plugin
/// last answered values for it; and the device's first check-in.
pub(crate) async fn question(
    connection: &mut AnyConnection,
    project: &str,
    device_id: &str,
    fields: &[String],
) -> Result<(String, i64), sqlx::Error> {
    let (firmware, hardware, supplied_at, since): (
        Option<String>,
        Option<String>,
        Option<i64>,
        i64,
    ) = sqlx::query_as(
        "SELECT firmware_version, hardware_revision, supplied_at, first_check_in FROM devices
             WHERE project = $1 AND id = $2",
    )
    .bind(project)
    .bind(device_id)
    .fetch_one(connection)
    .await?;
    let mut question = json!({
        "project": project,
        "device": device_id,
        "fields": fields,
        "supplied_at": supplied_at,
    });
    if let Some(firmware) = firmware {
        question["firmware_version"] = json!(firmware);
    }
    if let Some(hardware) = hardware {
        question["hardware_revision"] = json!(hardware);
    }
    Ok((question.to_string(), since))
}

/// Asks `source`, the field source of `project`, the question, within the grant's wait.
pub(crate) async fn ask(
    plugins: &Plugins,
    source: FieldSource,
    project: &str,
    (question, since): (String, i64),
    call: Call,
) -> Answer {
    Answer {
        supply: plugins.supply(source, project.to_owned(), question).await,
        source,
        call,
        since,
    }
}

/// Stores `answer` for `device_id` at `now`, in the transaction that decides its set,
/// unless its field source is no longer the project's under the grant it was asked under,
/// or an answer from a call that began later is kept already.
///
/// `unchanged` is written only where values from a call that began earlier may still come,
/// which must not undo it. SQLite has one server, which knows its calls. On PostgreSQL
/// another copy may have such a call, so there it is always written.
///
/// `values` replaces the values of every field a plugin sets: a name that is not such a
/// field is left out, and a value that is not text a field holds, or a name given twice,
/// takes none of them, with the reason on stderr.
pub(crate) async fn store(
    connection: &mut AnyConnection,
    project: &str,
    device_id: &str,
    answer: &Answer,
    now: i64,
) -> Result<(), sqlx::Error> {
    let values = match &answer.supply {
        Supply::NoAnswer => return Ok(()),
        Supply::Unchanged => None,
        Supply::Values(values) => Some(values),
    };
    if plugins::field_source(connection, project).await? != Some(answer.source) {
        eprintln!(
            "iof-server: the answer of plugin {} for device {device_id:?} of project \
             {project:?} is dropped: it is no longer the field source it was when asked",
            answer.source.id
        );
        return Ok(());
    }
    let later: Option<Option<i64>> =
        sqlx::query_scalar("SELECT supply_started_at FROM devices WHERE project = $1 AND id = $2")
            .bind(project)
            .bind(device_id)
            .fetch_optional(&mut *connection)
            .await?;
    if later
        .flatten()
        .is_some_and(|kept| kept > answer.call.started())
    {
        return Ok(());
    }
    let Some(values) = values else {
        if !crate::database::is_postgres(connection) && !answer.call.follows_one_under_way() {
            return Ok(());
        }
        sqlx::query("UPDATE devices SET supply_started_at = $1 WHERE project = $2 AND id = $3")
            .bind(answer.call.started())
            .bind(project)
            .bind(device_id)
            .execute(&mut *connection)
            .await?;
        return Ok(());
    };
    let refused = |why: String| {
        eprintln!(
            "iof-server: the field source of project {project:?} supplied no values for \
             device {device_id:?}: {why}"
        );
    };
    let defined = connector_fields::defined(connection, project, Source::Plugin).await?;
    let mut named = HashSet::new();
    let mut taken = Vec::new();
    for (name, value) in values {
        if !named.insert(name) {
            refused(format!("it gave {name:?} more than once"));
            return Ok(());
        }
        if !defined.contains(name) {
            continue;
        }
        if !conditions::is_value(value) {
            refused(format!(
                "the value of {name:?} is not text with no control characters"
            ));
            return Ok(());
        }
        taken.push(json!({"name": name, "value": value}));
    }
    connector_fields::replace(connection, project, device_id, Source::Plugin, taken, now).await?;
    sqlx::query(
        "UPDATE devices SET supplied_at = $1, supply_started_at = $2 WHERE project = $3 AND id = $4",
    )
    .bind(now)
    .bind(answer.call.started())
    .bind(project)
    .bind(device_id)
    .execute(connection)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_check_in_sees_the_earlier_ones_of_its_device_until_they_end_and_none_is_kept() {
        let calls = Calls::default();
        let call = calls.begin("d1", 100);
        let _later = calls.begin("d1", 101);
        let _at_once = calls.begin("d1", 100);
        let _of_another = calls.begin("d0", 1);
        let _of_another = calls.begin("d10", 1);
        assert!(!call.follows_one_under_way());

        let earlier = [calls.begin("d1", 99), calls.begin("d1", 99)];
        for one in earlier {
            assert!(call.follows_one_under_way());
            drop(one);
        }
        assert!(!call.follows_one_under_way());

        drop((call, _later, _at_once));
        let left: Vec<String> = locked(&calls.0)
            .calls
            .iter()
            .map(|(device, ..)| device.clone())
            .collect();
        assert_eq!(left, ["d0", "d10"]);
    }
}
