//! A project's standing exclusions: groups that every flag of the project is off for,
//! before a freeze, a closing as kept and every setting (IOF-400). See "Standing
//! exclusions" in `design/server.md`.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use sqlx::AnyConnection;

/// A standing exclusion as the API lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Exclusion {
    pub group: String,
    /// Why the project holds the group off every flag.
    pub why: String,
    pub added_by: String,
    pub added_at: i64,
}

/// The project's standing exclusions, by group.
pub async fn list(
    connection: &mut AnyConnection,
    project: &str,
) -> Result<Vec<Exclusion>, sqlx::Error> {
    let rows: Vec<(String, String, String, i64)> = sqlx::query_as(
        "SELECT group_name, why, added_by, added_at FROM standing_exclusions
         WHERE project = $1 ORDER BY group_name",
    )
    .bind(project)
    .fetch_all(connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(group, why, added_by, added_at)| Exclusion {
            group,
            why,
            added_by,
            added_at,
        })
        .collect())
}

/// The groups that are the project's standing exclusions.
pub async fn groups(
    connection: &mut AnyConnection,
    project: &str,
) -> Result<BTreeSet<String>, sqlx::Error> {
    let groups: Vec<String> =
        sqlx::query_scalar("SELECT group_name FROM standing_exclusions WHERE project = $1")
            .bind(project)
            .fetch_all(connection)
            .await?;
    Ok(groups.into_iter().collect())
}

/// The first group by name of the standing exclusions that hold `device`, or `None`.
pub async fn holding(
    connection: &mut AnyConnection,
    project: &str,
    device: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT s.group_name FROM standing_exclusions s
         JOIN group_members m ON m.project = s.project AND m.group_name = s.group_name
         WHERE s.project = $1 AND m.device_id = $2
         ORDER BY s.group_name LIMIT 1",
    )
    .bind(project)
    .bind(device)
    .fetch_optional(connection)
    .await
}

/// Every device the standing exclusions hold, each with the first of their groups by name
/// that holds it, whether or not it has checked in.
pub async fn held(
    connection: &mut AnyConnection,
    project: &str,
) -> Result<BTreeMap<String, String>, sqlx::Error> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT m.device_id, min(s.group_name) FROM standing_exclusions s
         JOIN group_members m ON m.project = s.project AND m.group_name = s.group_name
         WHERE s.project = $1 GROUP BY m.device_id",
    )
    .bind(project)
    .fetch_all(connection)
    .await?;
    Ok(rows.into_iter().collect())
}

/// The exclusion of `group`, or `None` when it is none.
pub async fn of_group(
    connection: &mut AnyConnection,
    project: &str,
    group: &str,
) -> Result<Option<Exclusion>, sqlx::Error> {
    let listed = list(connection, project).await?;
    Ok(listed
        .into_iter()
        .find(|exclusion| exclusion.group == group))
}

/// Adds `group` as a standing exclusion, or gives its note a new `why` when it is one.
pub async fn add(
    connection: &mut AnyConnection,
    project: &str,
    group: &str,
    why: &str,
    (by, at): (&str, i64),
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO standing_exclusions (project, group_name, why, added_by, added_at)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (project, group_name) DO UPDATE SET why = excluded.why",
    )
    .bind(project)
    .bind(group)
    .bind(why)
    .bind(by)
    .bind(at)
    .execute(connection)
    .await?;
    Ok(())
}

/// Removes the standing exclusion of `group`, and says whether there was one.
pub async fn remove(
    connection: &mut AnyConnection,
    project: &str,
    group: &str,
) -> Result<bool, sqlx::Error> {
    let removed =
        sqlx::query("DELETE FROM standing_exclusions WHERE project = $1 AND group_name = $2")
            .bind(project)
            .bind(group)
            .execute(connection)
            .await?;
    Ok(removed.rows_affected() > 0)
}
