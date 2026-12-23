//! Groups IoF makes from the values of a field marked as one that makes groups, at a
//! check-in (IOF-364 to IOF-366). See "Groups a field makes" in `design/fields.md`.

use serde_json::json;
use sqlx::AnyConnection;

/// Who a check-in came through, whom the change log names for a group it makes: the
/// connector's key.
#[derive(Debug, Clone, Copy)]
pub struct Through<'a> {
    /// The key's name.
    pub name: &'a str,
    /// The key's ID, or `None` when no key is known.
    pub id: Option<i64>,
}

impl Through<'_> {
    /// A check-in whose key is not known, as in a test of check-ins alone.
    pub const UNNAMED: Through<'static> = Through {
        name: "connector",
        id: None,
    };
}

/// The change log's action for a group made.
pub(crate) const LOGGED: &str = "make_group";

/// What became of one value of a field that makes groups.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    /// Its group was made now.
    Made,
    /// IoF made its group before.
    There,
    /// The value can't be a group's name.
    NoName,
    /// A group the field did not make has the name.
    Taken,
    /// The field has made as many groups as it may.
    Capped(i64),
}

impl Outcome {
    /// Why the value made no group, when it should have and did not.
    fn refusal(&self) -> Option<String> {
        Some(match self {
            Outcome::Made | Outcome::There => return None,
            Outcome::NoName => "it has a space at an end, so it can't be a group's name".to_owned(),
            Outcome::Taken => "a group the field did not make has its name".to_owned(),
            Outcome::Capped(max) => format!("the field has made the {max} groups it may make"),
        })
    }
}

/// The name of the group of `value` of `field`, `field=value`, or `None` when the value
/// can't be one: a space at either end would not show in a list of groups.
fn group_name(field: &str, value: &str) -> Option<String> {
    (value.trim() == value).then(|| format!("{field}={value}"))
}

/// Makes the group of each value `device_id` holds of a field that makes groups, when there
/// is none, in the check-in's transaction, and records each in the change log as made
/// through `through`. A value that can't be a group's name, one whose name a group the field
/// did not make has, and one of a field that has made as many groups as it may make none, and
/// the reason goes to stderr: refusing the check-in would make the connector drop its
/// report. Returns whether it made any.
pub(crate) async fn make(
    connection: &mut AnyConnection,
    project: &str,
    device_id: &str,
    through: Through<'_>,
    now: i64,
) -> Result<bool, sqlx::Error> {
    let mut made = false;
    let values: Vec<(String, String, Option<i64>)> = sqlx::query_as(
        "SELECT f.name, f.value, d.max_groups FROM device_fields f
         JOIN field_definitions d
             ON d.project = f.project AND d.target = f.target AND d.name = f.name
         WHERE f.project = $1 AND f.device_id = $2 AND d.makes_groups = 1
         ORDER BY f.name",
    )
    .bind(project)
    .bind(device_id)
    .fetch_all(&mut *connection)
    .await?;
    for (field, value, max) in values {
        let outcome = match group_name(&field, &value) {
            None => Outcome::NoName,
            Some(group) => make_one(connection, project, &field, &value, &group, max, now).await?,
        };
        if let Some(reason) = outcome.refusal() {
            eprintln!(
                "iof-server: the value {value:?} of the field {field:?} of device {device_id:?} \
                 of project {project:?} made no group: {reason}"
            );
        }
        if outcome == Outcome::Made {
            made = true;
            let detail = json!({"group": format!("{field}={value}"), "field": field,
                                "value": value, "device": device_id});
            sqlx::query(
                "INSERT INTO change_log (at, key_name, action, detail, by_kind, by_id, project) \
                 VALUES ($1, $2, $3, $4, 'key', $5, $6)",
            )
            .bind(now)
            .bind(through.name)
            .bind(LOGGED)
            .bind(detail.to_string())
            .bind(through.id)
            .bind(project)
            .execute(&mut *connection)
            .await?;
        }
    }
    Ok(made)
}

/// Makes `group`, defined by `field` equal to `value`, unless `field` made one for the value
/// already, a group has its name or `field` has made `max` groups.
async fn make_one(
    connection: &mut AnyConnection,
    project: &str,
    field: &str,
    value: &str,
    group: &str,
    max: Option<i64>,
    now: i64,
) -> Result<Outcome, sqlx::Error> {
    let found: Option<Option<String>> =
        sqlx::query_scalar("SELECT made_by FROM groups WHERE project = $1 AND name = $2")
            .bind(project)
            .bind(group)
            .fetch_optional(&mut *connection)
            .await?;
    match found {
        Some(Some(made_by)) if made_by == field => return Ok(Outcome::There),
        _ => {}
    }
    // A group made before the field was renamed keeps its name (IOF-407).
    let operands = json!([value]).to_string();
    let renamed: Option<String> = sqlx::query_scalar(
        "SELECT g.name FROM groups g
         JOIN group_conditions c ON c.project = g.project AND c.group_name = g.name
         WHERE g.project = $1 AND g.made_by = $2 AND c.name = $2 AND c.op = 'equals'
             AND c.operands = $3 LIMIT 1",
    )
    .bind(project)
    .bind(field)
    .bind(&operands)
    .fetch_optional(&mut *connection)
    .await?;
    if renamed.is_some() {
        return Ok(Outcome::There);
    }
    if found.is_some() {
        return Ok(Outcome::Taken);
    }
    if let Some(max) = max {
        // The field's definition, held to the end, so check-ins that would each make one of
        // its groups count them one at a time and none makes one past `max`. The other
        // check-ins' `FOR KEY SHARE` on it, through their values, does not stop it.
        let lock = format!(
            "SELECT name FROM field_definitions
             WHERE project = $1 AND target = 'device' AND name = $2{}",
            crate::database::for_no_key_update(connection)
        );
        sqlx::query(sqlx::AssertSqlSafe(lock))
            .bind(project)
            .bind(field)
            .execute(&mut *connection)
            .await?;
        // Looked for again: the check-in it waited for may have made this very group,
        // which is then there, not one past the cap.
        let found: Option<Option<String>> =
            sqlx::query_scalar("SELECT made_by FROM groups WHERE project = $1 AND name = $2")
                .bind(project)
                .bind(group)
                .fetch_optional(&mut *connection)
                .await?;
        match found {
            Some(Some(made_by)) if made_by == field => return Ok(Outcome::There),
            Some(_) => return Ok(Outcome::Taken),
            None => {}
        }
        let made: i64 =
            sqlx::query_scalar("SELECT count(*) FROM groups WHERE project = $1 AND made_by = $2")
                .bind(project)
                .bind(field)
                .fetch_one(&mut *connection)
                .await?;
        if made >= max {
            return Ok(Outcome::Capped(max));
        }
    }
    // A check-in of another device with the value may make it meanwhile, on PostgreSQL.
    let inserted = sqlx::query(
        "INSERT INTO groups (name, created_at, project, made_by) VALUES ($1, $2, $3, $4) \
         ON CONFLICT DO NOTHING",
    )
    .bind(group)
    .bind(now)
    .bind(project)
    .bind(field)
    .execute(&mut *connection)
    .await?;
    if inserted.rows_affected() == 0 {
        return Ok(Outcome::There);
    }
    sqlx::query(
        "INSERT INTO group_conditions (project, group_name, position, name, op, operands) \
         VALUES ($1, $2, 1, $3, 'equals', $4)",
    )
    .bind(project)
    .bind(group)
    .bind(field)
    .bind(operands)
    .execute(&mut *connection)
    .await?;
    Ok(Outcome::Made)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_group_is_named_field_equals_value_unless_the_value_has_a_space_at_an_end() {
        assert_eq!(group_name("site", "oslo").as_deref(), Some("site=oslo"));
        assert_eq!(
            group_name("site", "new york").as_deref(),
            Some("site=new york")
        );
        assert_eq!(group_name("site", "oslo "), None);
        assert_eq!(group_name("site", " oslo"), None);
    }

    #[test]
    fn only_a_value_that_made_no_group_it_should_have_is_logged() {
        assert_eq!(Outcome::Made.refusal(), None);
        assert_eq!(Outcome::There.refusal(), None);
        for skipped in [Outcome::NoName, Outcome::Taken, Outcome::Capped(3)] {
            assert!(skipped.refusal().is_some(), "{skipped:?}");
        }
    }
}
