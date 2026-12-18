//! Field values a project's field source, a plugin, supplies at a device's check-in
//! (IOF-337 to IOF-339, IOF-342). See "From a plugin" in `design/lookup.md`.
//!
//! The check-in applies the report, lets the database go, asks the plugin and then, in the
//! transaction that decides the flag set, stores the answer, so that check-in's set follows
//! it. No answer in time keeps the device's values.

use std::collections::HashSet;

use serde_json::json;
use sqlx::AnyConnection;

use crate::conditions;
use crate::connector_fields::{self, Source};
use crate::plugins::{self, FieldSource, Plugins, Supply};

/// What a project's field source answered at a check-in that began at `started`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Answer {
    pub supply: Supply,
    /// The field source that answered, as it was granted when it was asked.
    pub source: FieldSource,
    /// The time the call began, Unix milliseconds: of two answers for a device, the one
    /// whose call began later is kept.
    pub started: i64,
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
    started: i64,
) -> Answer {
    Answer {
        supply: plugins.supply(source, project.to_owned(), question).await,
        source,
        started,
        since,
    }
}

/// Stores `answer` for `device_id` at `now`, in the transaction that decides its set,
/// unless its field source is no longer the project's under the grant it was asked under,
/// or an answer from a call that began later is kept already. `values` replaces the values
/// of every field a plugin sets: a name that is not such a field is left out, and a value
/// that is not text a field holds, or a name given twice, takes none of them, with the
/// reason on stderr.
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
    if later.flatten().is_some_and(|kept| kept > answer.started) {
        return Ok(());
    }
    let Some(values) = values else {
        sqlx::query("UPDATE devices SET supply_started_at = $1 WHERE project = $2 AND id = $3")
            .bind(answer.started)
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
    .bind(answer.started)
    .bind(project)
    .bind(device_id)
    .execute(connection)
    .await?;
    Ok(())
}
