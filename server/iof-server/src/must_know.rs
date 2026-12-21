//! The fields that must be known, and the flags a missing value keeps off (IOF-343): step
//! 6a of "Resolving a device's flags" in `design/server.md`. A device with no value for
//! such a field gets off a flag that a group using the field sets off, or to a percentage
//! under 100%, whether or not the group holds it.

use std::collections::{BTreeSet, HashMap, HashSet};

use sqlx::AnyConnection;

use crate::conditions::Condition;
use crate::resolve;

/// The flags of `project` that are off on `device` because it has no value for a field
/// that must be known.
pub(crate) async fn held(
    connection: &mut AnyConnection,
    project: &str,
    device: &str,
) -> Result<HashSet<String>, sqlx::Error> {
    // The joins are crossed so that SQLite starts from the marked fields: a project with
    // none reads no settings. The values are those `resolve::keeps_some_off` leaves out.
    let flags: Vec<String> = sqlx::query_scalar(
        "SELECT s.flag FROM field_definitions d
         CROSS JOIN group_conditions c
         CROSS JOIN settings s
         WHERE d.project = $1 AND d.target = 'device' AND d.must_be_known = 1
             AND c.project = d.project AND c.name = d.name
             AND s.project = c.project AND s.scope = 'group' AND s.scope_id = c.group_name
             AND s.value NOT IN ('on', '100%')
             AND NOT EXISTS (SELECT 1 FROM device_fields v
                 WHERE v.project = d.project AND v.device_id = $2 AND v.name = d.name)",
    )
    .bind(project)
    .bind(device)
    .fetch_all(connection)
    .await?;
    Ok(flags.into_iter().collect())
}

/// The devices that have checked in which `flag` is off on for that reason.
pub(crate) async fn held_devices(
    connection: &mut AnyConnection,
    project: &str,
    flag: &str,
) -> Result<HashSet<String>, sqlx::Error> {
    let devices: Vec<String> = sqlx::query_scalar(
        "SELECT i.id FROM field_definitions d
         CROSS JOIN group_conditions c
         CROSS JOIN settings s
         CROSS JOIN devices i
         WHERE d.project = $1 AND d.target = 'device' AND d.must_be_known = 1
             AND c.project = d.project AND c.name = d.name
             AND s.project = c.project AND s.flag = $2 AND s.scope = 'group'
             AND s.scope_id = c.group_name AND s.value NOT IN ('on', '100%')
             AND i.project = d.project
             AND NOT EXISTS (SELECT 1 FROM device_fields v
                 WHERE v.project = d.project AND v.device_id = i.id AND v.name = d.name)",
    )
    .bind(project)
    .bind(flag)
    .fetch_all(connection)
    .await?;
    Ok(devices.into_iter().collect())
}

/// The fields that must be known which `device` has no value for, by name.
pub(crate) async fn missing(
    connection: &mut AnyConnection,
    project: &str,
    device: &str,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT name FROM field_definitions d
         WHERE project = $1 AND target = 'device' AND must_be_known = 1
             AND NOT EXISTS (SELECT 1 FROM device_fields v
                 WHERE v.project = d.project AND v.device_id = $2 AND v.name = d.name)
         ORDER BY name",
    )
    .bind(project)
    .bind(device)
    .fetch_all(connection)
    .await
}

/// The marked fields of a project and the groups that use them, for those that work out a
/// fleet's devices rather than ask about one.
#[derive(Debug, Clone, Default)]
pub(crate) struct Marked {
    fields: BTreeSet<String>,
    /// The marked fields that each group's conditions use.
    groups: HashMap<String, Vec<String>>,
}

impl Marked {
    pub(crate) async fn read(
        connection: &mut AnyConnection,
        project: &str,
    ) -> Result<Self, sqlx::Error> {
        let fields: Vec<String> = sqlx::query_scalar(
            "SELECT name FROM field_definitions
             WHERE project = $1 AND target = 'device' AND must_be_known = 1",
        )
        .bind(project)
        .fetch_all(&mut *connection)
        .await?;
        let mut marked = Self::of(fields);
        if marked.fields.is_empty() {
            return Ok(marked);
        }
        let uses: Vec<(String, String)> = sqlx::query_as(
            "SELECT c.group_name, c.name FROM field_definitions d
             CROSS JOIN group_conditions c
             WHERE d.project = $1 AND d.target = 'device' AND d.must_be_known = 1
                 AND c.project = d.project AND c.name = d.name",
        )
        .bind(project)
        .fetch_all(connection)
        .await?;
        for (group, field) in uses {
            marked.groups.entry(group).or_default().push(field);
        }
        Ok(marked)
    }

    /// The marked `fields`, with no group using one yet.
    fn of(fields: impl IntoIterator<Item = String>) -> Self {
        Self {
            fields: fields.into_iter().collect(),
            groups: HashMap::new(),
        }
    }

    /// Marks `fields` too.
    pub(crate) fn mark(&mut self, fields: impl IntoIterator<Item = String>) {
        self.fields.extend(fields);
    }

    /// Marks the project's field `field`, or with `must` false takes its mark off, with the
    /// groups that use it as they are.
    pub(crate) async fn change(
        &mut self,
        connection: &mut AnyConnection,
        project: &str,
        field: &str,
        must: bool,
    ) -> Result<(), sqlx::Error> {
        self.fields.remove(field);
        for uses in self.groups.values_mut() {
            uses.retain(|used| used != field);
        }
        if !must {
            return Ok(());
        }
        let using: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT group_name FROM group_conditions WHERE project = $1 AND name = $2",
        )
        .bind(project)
        .bind(field)
        .fetch_all(connection)
        .await?;
        self.fields.insert(field.to_owned());
        for group in using {
            self.groups.entry(group).or_default().push(field.to_owned());
        }
        Ok(())
    }

    /// Takes `conditions` as those of `group`.
    pub(crate) fn regroup(&mut self, group: &str, conditions: &[Condition]) {
        let uses = conditions.iter().map(|condition| &condition.field);
        let uses = uses.filter(|field| self.fields.contains(*field));
        self.groups
            .insert(group.to_owned(), uses.cloned().collect());
    }

    /// Whether the conditions of `group` use a marked field.
    pub(crate) fn used_by(&self, group: &str) -> bool {
        self.groups.get(group).is_some_and(|uses| !uses.is_empty())
    }

    /// The fields a device must have a value for, or a flag with these settings for groups,
    /// each a group and its value, is off on it.
    pub(crate) fn needed<'a>(
        &self,
        settings: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> BTreeSet<String> {
        let holding = settings
            .into_iter()
            .filter(|(_, value)| resolve::keeps_some_off(value));
        let fields = holding.filter_map(|(group, _)| self.groups.get(group));
        fields.flatten().cloned().collect()
    }
}
