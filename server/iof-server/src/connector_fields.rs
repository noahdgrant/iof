//! Field values a connector gives with a device's check-in (IOF-348, IOF-349). See "From
//! the connector" in `design/lookup.md`.

use serde_json::Value;
use sqlx::AnyConnection;

use crate::conditions;

/// Replaces the values of `device_id`'s fields that the connector sets with those of
/// `given`, the check-in's `fields`, at `now`. A name that is not such a field is left out,
/// so one connector can serve projects that use different fields. A `given` that is not an
/// object, or a value of such a field that is not text a field holds, takes none of them:
/// the device keeps its values and the reason goes to stderr, since refusing the check-in
/// would make the connector drop its report. A value already held keeps its time.
pub(crate) async fn apply(
    connection: &mut AnyConnection,
    project: &str,
    device_id: &str,
    given: &Value,
    now: i64,
) -> Result<(), sqlx::Error> {
    let Some(given) = given.as_object() else {
        eprintln!(
            "iof-server: the check-in of device {device_id:?} of project {project:?} took no \
             fields: they are not an object"
        );
        return Ok(());
    };
    let defined: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM field_definitions \
         WHERE project = $1 AND target = 'device' AND connector = 1",
    )
    .bind(project)
    .fetch_all(&mut *connection)
    .await?;
    let mut values = Vec::new();
    for name in defined {
        let Some(value) = given.get(&name) else {
            continue;
        };
        match value.as_str().filter(|value| conditions::is_value(value)) {
            Some(value) => values.push(serde_json::json!({"name": name, "value": value})),
            None => {
                eprintln!(
                    "iof-server: the check-in of device {device_id:?} of project {project:?} \
                     took no fields: the value of {name:?} is not text with no control \
                     characters"
                );
                return Ok(());
            }
        }
    }
    let values = Value::Array(values).to_string();
    sqlx::query(
        "DELETE FROM device_fields
         WHERE project = $1 AND device_id = $2
           AND name NOT IN (SELECT json_extract(value, '$.name') FROM json_each($3))
           AND name IN (SELECT name FROM field_definitions
                        WHERE project = $1 AND target = 'device' AND connector = 1)",
    )
    .bind(project)
    .bind(device_id)
    .bind(&values)
    .execute(&mut *connection)
    .await?;
    // SQLite needs the WHERE to tell the conflict clause from a join's.
    sqlx::query(
        "INSERT INTO device_fields (project, device_id, name, value, set_at)
         SELECT $1, $2, json_extract(value, '$.name'), json_extract(value, '$.value'), $4
         FROM json_each($3) WHERE true
         ON CONFLICT (project, device_id, name) DO UPDATE SET
             value = excluded.value, set_at = excluded.set_at
         WHERE device_fields.value IS DISTINCT FROM excluded.value",
    )
    .bind(project)
    .bind(device_id)
    .bind(&values)
    .bind(now)
    .execute(connection)
    .await?;
    Ok(())
}
