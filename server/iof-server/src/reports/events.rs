//! What a report tells webhooks (IOF-216): a flag newly confirmed or reverted, and a set
//! newly refused. A device says again what it holds in later reports, so each state is
//! compared with the record as it was before the report.

use std::collections::HashMap;

use serde_json::json;
use sqlx::AnyConnection;

use iof_protocol::report::{FlagState, State};

use super::{revert_reason_text, state_text};
use crate::webhooks;

/// What the record held before the report.
pub(super) struct Before {
    /// Each flag's state and the number of its revert record.
    flags: HashMap<String, (String, Option<i64>)>,
    /// The device's set, when it was refused: its number and the reason.
    refusal: Option<(i64, String)>,
}

async fn refusal(
    connection: &mut AnyConnection,
    project: &str,
    device_id: &str,
) -> Result<Option<(i64, String)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT number, refusal_reason FROM device_sets
         WHERE project = $1 AND device_id = $2 AND refusal_reason IS NOT NULL",
    )
    .bind(project)
    .bind(device_id)
    .fetch_optional(connection)
    .await
}

pub(super) async fn before(
    connection: &mut AnyConnection,
    project: &str,
    device_id: &str,
) -> Result<Before, sqlx::Error> {
    let flags: Vec<(String, String, Option<i64>)> = sqlx::query_as(
        "SELECT flag, state, revert_number FROM device_flags
         WHERE project = $1 AND device_id = $2",
    )
    .bind(project)
    .bind(device_id)
    .fetch_all(&mut *connection)
    .await?;
    Ok(Before {
        flags: flags
            .into_iter()
            .map(|(flag, state, revert)| (flag, (state, revert)))
            .collect(),
        refusal: refusal(connection, project, device_id).await?,
    })
}

/// Queues the events of a report that has been applied: of the flag states the record
/// took, and of a refusal new to it.
pub(super) async fn emit(
    connection: &mut AnyConnection,
    project: &str,
    device_id: &str,
    states: &[&State],
    mut before: Before,
    now: i64,
) -> Result<(), sqlx::Error> {
    for state in states {
        let revert = state.revert_number.and_then(|n| i64::try_from(n).ok());
        // Kept as the report goes on, so a flag it names twice is told once.
        let was = before.flags.insert(
            state.name.clone(),
            (state_text(state.state).to_owned(), revert),
        );
        let was_in = |text: &str| was.as_ref().is_some_and(|(state, _)| state == text);
        let (event_type, data) = match state.state {
            FlagState::Confirmed if !was_in("confirmed") => (
                "device.flag_confirmed",
                json!({"device": device_id, "flag": state.name}),
            ),
            // A revert is known by its number; one reported without, by the state.
            FlagState::Reverted
                if revert.map_or(!was_in("reverted"), |revert| {
                    was.as_ref().is_none_or(|(_, had)| *had != Some(revert))
                }) =>
            {
                (
                    "device.flag_reverted",
                    json!({
                        "device": device_id,
                        "flag": state.name,
                        "reason": state.revert_reason.map(revert_reason_text),
                        "revert_number": state.revert_number,
                    }),
                )
            }
            _ => continue,
        };
        webhooks::emit(connection, project, event_type, data, now).await?;
    }
    let refused = refusal(connection, project, device_id).await?;
    if let Some((set, reason)) = &refused
        && refused != before.refusal
    {
        let data = json!({"device": device_id, "set": set, "reason": reason});
        webhooks::emit(connection, project, "device.set_refused", data, now).await?;
    }
    Ok(())
}
