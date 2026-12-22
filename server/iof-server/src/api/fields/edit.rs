//! Editing a field's definition, every part of it, in one change (IOF-407). See "Edit a
//! field" in `design/fields.md`.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::rejection::PathRejection;
use axum::extract::{Extension, Path, State};
use axum::response::IntoResponse;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use sqlx::{Any, AnyConnection, Transaction};

use super::{GroupMark, NewField, Target, defines, outside, quoted, source, values_outside};
use crate::api::hooks::{self, Needs, Proposed};
use crate::api::moves::{Effect, Moves, Regrouped};
use crate::api::{Answer, Api, Body, Error, export, no_content};
use crate::conditions::Condition;
use crate::decision_hooks::Change;
use crate::keys::Caller;

/// The type of the question a hook is asked about a field that need no longer be known, for
/// each flag that turns on for some device, and the action it is asked as, which is never
/// logged.
pub(in crate::api) const RELEASED_QUESTION: &str = "field.may_be_unknown";
pub(in crate::api) const RELEASED: &str = "release_field";

/// What to change of a field. What is left out stays as it is, and what the field can no
/// longer have is refused until the same edit takes it off.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FieldEdit {
    name: Option<String>,
    version: Option<bool>,
    /// One of these true makes it the field's source in place of the one it has, and its own
    /// false leaves the field to operators.
    reported: Option<bool>,
    connector: Option<bool>,
    plugin: Option<bool>,
    must_be_known: Option<bool>,
    makes_groups: Option<bool>,
    /// `null` for no limit.
    #[serde(default, deserialize_with = "given")]
    max_groups: Option<Option<i64>>,
    /// Empty to take the list off.
    choices: Option<Vec<String>>,
    /// The parts as the caller read them, in the same terms: the edit is refused if any of
    /// them has changed since, so it writes over no one else's.
    was: Option<Box<FieldEdit>>,
}

/// Tells a member that is `null` from one left out.
fn given<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Option<i64>>, D::Error> {
    Option::deserialize(deserializer).map(Some)
}

impl FieldEdit {
    /// `field` as the edit leaves it, or why it can't.
    fn applied(self, field: &NewField) -> Result<NewField, String> {
        let mut after = field.clone();
        if let Some(name) = self.name {
            after.name = name;
        }
        if let Some(version) = self.version {
            after.version = version;
        }
        let marks = [self.reported, self.connector, self.plugin];
        if marks.contains(&Some(true)) {
            [after.reported, after.connector, after.plugin] = marks.map(|mark| mark == Some(true));
        } else {
            after.reported &= self.reported.is_none();
            after.connector &= self.connector.is_none();
            after.plugin &= self.plugin.is_none();
        }
        let supplied = |field: &NewField| field.connector || field.plugin;
        if supplied(&after) && !supplied(field) {
            // Either answer is wrong for some fields, so it is asked for, as at the
            // definition.
            after.must_be_known = None;
        }
        if let Some(must) = self.must_be_known {
            after.must_be_known = Some(must);
        }
        if let Some(makes_groups) = self.makes_groups {
            after.makes_groups = makes_groups;
            after.max_groups = after.max_groups.filter(|_| makes_groups);
        }
        if let Some(max) = self.max_groups {
            after.max_groups = max;
        }
        if let Some(choices) = self.choices {
            after.choices = Some(choices).filter(|choices| !choices.is_empty());
        } else if field.choices.is_some() && source_of(&after) != "operator" {
            return Err(format!(
                "the field \"{}\" has choices, which only a field whose values operators set \
                 takes: take them off in the same edit, with \"choices\": []",
                field.name
            ));
        }
        if self.makes_groups.is_none() && field.makes_groups && !supplied(&after) {
            return Err(format!(
                "the field \"{}\" makes groups, which only a field the connector or a plugin \
                 sets does: stop that in the same edit, with \"makes_groups\": false",
                field.name
            ));
        }
        after.checked()
    }
}

impl FieldEdit {
    /// Why `self`, read as `was`, holds what no field could, where its name, its group limit or
    /// its choices alone, or its sources together, show it: a caller is not told to read again what reading can't mend.
    /// A `was` whose parts only conflict with each other otherwise is told the field differs.
    fn malformed(&self) -> Option<String> {
        if self.was.is_some() {
            return Some("it holds no \"was\"".to_owned());
        }
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_';
        if let Some(name) = &self.name
            && (name.is_empty() || !name.bytes().all(plain))
        {
            return Some(
                "a field's name is one or more ASCII letters, digits, \"-\" and \"_\"".to_owned(),
            );
        }
        let sources = [self.reported, self.connector, self.plugin];
        if sources
            .iter()
            .filter(|source| **source == Some(true))
            .count()
            > 1
        {
            return Some("a field has one source".to_owned());
        }
        if self.max_groups.flatten().is_some_and(|max| max < 1) {
            return Some("max_groups is 1 or more, or null for no cap".to_owned());
        }
        let mut seen = std::collections::BTreeSet::new();
        let choices = self.choices.iter().flatten();
        choices
            .filter(|choice| !crate::conditions::is_value(choice) || !seen.insert(*choice))
            .map(|choice| {
                format!(
                    "the choice \"{choice}\" is empty, has control characters or is given twice"
                )
            })
            .next()
    }

    /// Whether any part `self`, read as `was`, gives is not as `field` has it.
    fn differs(&self, field: &NewField) -> bool {
        let choices = field.choices.clone().unwrap_or_default();
        let parts = [
            self.name.as_ref().map(|name| *name != field.name),
            self.version.map(|version| version != field.version),
            self.reported.map(|reported| reported != field.reported),
            self.connector.map(|connector| connector != field.connector),
            self.plugin.map(|plugin| plugin != field.plugin),
            self.must_be_known.map(|must| must != field.must_be_known()),
            self.makes_groups.map(|makes| makes != field.makes_groups),
            self.max_groups.map(|max| max != field.max_groups),
            self.choices.as_ref().map(|given| *given != choices),
        ];
        parts.into_iter().flatten().any(|differs| differs)
    }
}

fn source_of(field: &NewField) -> &'static str {
    source(field.reported, field.connector, field.plugin)
}

/// The definition of `name` and what `edit` makes of it, or why the edit is refused, before
/// any hook is asked.
async fn edited(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    (target, name): (Target, &str),
    mut edit: FieldEdit,
) -> Result<(NewField, NewField), Error> {
    let before = read(transaction, project, target, name).await?;
    if let Some(was) = edit.was.take() {
        if let Some(refused) = was.malformed() {
            return Err(Error::BadRequest(format!(
                "\"was\" is no field's: {refused}"
            )));
        }
        if was.differs(&before) {
            return Err(Error::Conflict(format!(
                "the {} field \"{name}\" has changed since it was read: read it again",
                target.as_str()
            )));
        }
    }
    let after = edit.applied(&before).map_err(Error::BadRequest)?;
    fits(transaction, project, &before, &after).await?;
    Ok((before, after))
}

async fn read(
    connection: &mut AnyConnection,
    project: &str,
    target: Target,
    name: &str,
) -> Result<NewField, Error> {
    let defined = NewField::all(connection, project).await?;
    let found = |field: &NewField| field.on == target && field.name == name;
    defined
        .into_iter()
        .find(found)
        .ok_or_else(|| Error::NotFound(format!("no {} field is named \"{name}\"", target.as_str())))
}

/// Refuses what the project holds that `after` can't take: another field of its name, a
/// group that compares versions of a field that no longer holds one, and a value outside
/// its choices (IOF-402).
async fn fits(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    before: &NewField,
    after: &NewField,
) -> Result<(), Error> {
    let on = before.on.as_str();
    if after.name != before.name {
        let taken: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM field_definitions \
             WHERE project = $1 AND target = $2 AND name = $3",
        )
        .bind(project)
        .bind(on)
        .bind(&after.name)
        .fetch_one(&mut **transaction)
        .await?;
        if taken > 0 {
            return Err(Error::Conflict(format!(
                "a {on} field named \"{}\" already exists",
                after.name
            )));
        }
    }
    if before.version && !after.version {
        let conditions = super::group_conditions(transaction, project).await?;
        let compares =
            |condition: &Condition| condition.field == before.name && condition.compares_versions();
        let groups: Vec<String> = conditions
            .into_iter()
            .filter(|(_, conditions)| conditions.iter().any(compares))
            .map(|(group, _)| group)
            .collect();
        if !groups.is_empty() {
            return Err(Error::Conflict(format!(
                "these groups compare versions of the field \"{}\", so it stays a version: {}; \
                 change their conditions first",
                before.name,
                quoted(&groups)
            )));
        }
    }
    if let Some(choices) = &after.choices
        && after.choices != before.choices
    {
        let outside = outside(transaction, project, before.on, &before.name, choices).await?;
        if !outside.is_empty() {
            let refused = values_outside(before.on, &before.name, &outside);
            return Err(Error::Conflict(refused));
        }
    }
    Ok(())
}

/// What an edit does to the flags of devices with no value for the field.
#[derive(Serialize)]
struct Preview {
    /// The devices that have checked in and have no value for a device field.
    devices_without_value: u64,
    /// How many devices it turns some flag on or off for, each once.
    devices: u64,
    /// Each flag it turns on or off for some device, by name.
    flags: Vec<OfFlag>,
}

#[derive(Serialize)]
struct OfFlag {
    flag: String,
    effect: Effect,
}

/// What the edit of `before` to `after` does to the flags of devices. Only whether the field
/// must be known decides one, since every value stays.
async fn effects(
    connection: &mut AnyConnection,
    project: &str,
    before: &NewField,
    after: &NewField,
) -> Result<(u64, Vec<OfFlag>), Error> {
    if before.must_be_known() == after.must_be_known() {
        return Ok((0, Vec::new()));
    }
    let state = export::State::read(connection, project).await?;
    let flags: Vec<(&str, Option<&export::Flag>, Option<&export::Flag>)> = state
        .flags
        .iter()
        .map(|(name, flag)| (name.as_str(), Some(flag), Some(flag)))
        .collect();
    let regrouped = Regrouped {
        must_know: Some((before.name.clone(), after.must_be_known())),
        ..Regrouped::default()
    };
    let mut moves = Moves::of(project, &flags, regrouped);
    while moves.slice(connection).await? {}
    let devices = moves.moved();
    let flags = moves
        .found()
        .filter(|(_, effect, _)| effect.turns_on > 0 || effect.turns_off > 0)
        .map(|(flag, effect, _)| OfFlag { flag, effect })
        .collect();
    Ok((devices, flags))
}

/// What an edit does, without making it. It refuses what the edit would but for a hook's
/// denial, and asks no hook.
pub(super) async fn preview(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    path: Result<Path<(Target, String)>, PathRejection>,
    Body(edit): Body<FieldEdit>,
) -> Answer {
    let Path((target, name)) = path?;
    defines(&caller)?;
    let preview = api
        .plugins
        .snapshots()
        .read(async move |transaction| {
            let project = &caller.project;
            let (before, after) = edited(transaction, project, (target, &name), edit).await?;
            let without: i64 = match target {
                Target::Flag => 0,
                Target::Device => {
                    sqlx::query_scalar(
                        "SELECT count(*) FROM devices d WHERE d.project = $1 AND NOT EXISTS
                             (SELECT 1 FROM device_fields f WHERE f.project = d.project
                                 AND f.device_id = d.id AND f.name = $2)",
                    )
                    .bind(project)
                    .bind(&name)
                    .fetch_one(&mut **transaction)
                    .await?
                }
            };
            let (devices, flags) = effects(transaction, project, &before, &after).await?;
            Ok::<_, Error>(Preview {
                devices_without_value: u64::try_from(without).unwrap_or_default(),
                devices,
                flags,
            })
        })
        .await?;
    Ok(Json(preview).into_response())
}

/// Edits a field, as a project's admin. Every value, condition and template that names it
/// follows a new name, and every value stays when another source sets it, so no device leaves
/// a group. A field that need no longer be known can turn flags on, which is put to the
/// decision hooks, flag by flag.
pub(super) async fn edit_field(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    path: Result<Path<(Target, String)>, PathRejection>,
    Body(edit): Body<FieldEdit>,
) -> Answer {
    let Path((target, name)) = path?;
    defines(&caller)?;
    let project = caller.project.clone();
    let mut transaction = api.begin(&caller).await?;
    let (before, after) = edited(&mut transaction, &project, (target, &name), edit).await?;
    if before == after {
        return no_content();
    }
    let releases = before.must_be_known() && !after.must_be_known();
    let mut caller = caller;
    if releases && hooks::any(&mut transaction, &project).await? {
        let asked = turned_on(&mut transaction, &project, &before, &after).await?;
        if !asked.is_empty() {
            let proposed = asked
                .iter()
                .map(|(flag, turns_on)| {
                    let detail = json!({"flag": flag, "field": name, "turns_on": turns_on});
                    Proposed::new(flag, RELEASED, detail, Change::ReleaseField)
                })
                .collect();
            let needs = Needs {
                permissions: &[],
                device: None,
                flag: None,
            };
            (transaction, caller) = api.decided(transaction, &caller, needs, proposed).await?;
            defines(&caller)?;
            let meanwhile = || {
                Error::Conflict(format!(
                    "the field \"{name}\" or what it turns on changed while the decision hooks \
                     were deciding; try again"
                ))
            };
            if read(&mut transaction, &project, target, &name).await? != before {
                return Err(meanwhile());
            }
            fits(&mut transaction, &project, &before, &after).await?;
            let asked: BTreeMap<String, u64> = asked.into_iter().collect();
            let now = turned_on(&mut transaction, &project, &before, &after).await?;
            let more =
                |(flag, count): &(String, u64)| asked.get(flag).is_none_or(|was| count > was);
            if now.iter().any(more) {
                return Err(meanwhile());
            }
        }
    }
    write(&mut transaction, &project, &before, &after).await?;
    let detail = json!({"on": target, "name": name, "before": before, "after": after});
    api.log(&mut transaction, &caller, "edit_field", detail)
        .await?;
    transaction.commit().await?;
    no_content()
}

/// The flags the edit turns on for some device, each with how many.
async fn turned_on(
    connection: &mut AnyConnection,
    project: &str,
    before: &NewField,
    after: &NewField,
) -> Result<Vec<(String, u64)>, Error> {
    let (_, flags) = effects(connection, project, before, after).await?;
    let on = flags.into_iter().filter(|of| of.effect.turns_on > 0);
    Ok(on.map(|of| (of.flag, of.effect.turns_on)).collect())
}

/// Stores `after` in place of `before`.
async fn write(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    before: &NewField,
    after: &NewField,
) -> Result<(), Error> {
    if before.name != after.name {
        rename(transaction, project, before, after).await?;
    }
    let on = after.on.as_str();
    sqlx::query(
        "UPDATE field_definitions SET version = $1, reported = $2, connector = $3, plugin = $4, \
             must_be_known = $5, makes_groups = $6, max_groups = $7, choices = $8 \
         WHERE project = $9 AND target = $10 AND name = $11",
    )
    .bind(i64::from(after.version))
    .bind(i64::from(after.reported))
    .bind(i64::from(after.connector))
    .bind(i64::from(after.plugin))
    .bind(i64::from(after.must_be_known()))
    .bind(i64::from(after.makes_groups))
    .bind(after.max_groups)
    .bind(
        after
            .choices
            .as_ref()
            .map(|choices| json!(choices).to_string()),
    )
    .bind(project)
    .bind(on)
    .bind(&after.name)
    .execute(&mut **transaction)
    .await?;
    if before.makes_groups && !after.makes_groups {
        // Its groups stay, as ordinary groups defined by fields.
        GroupMark::write(None, transaction, project, &after.name).await?;
    }
    let (was, is) = (source_of(before), source_of(after));
    if was != is {
        // Each value stays, shown as the one who gave it, until the new source gives one.
        sqlx::query(
            "UPDATE device_fields SET given_by = NULLIF(COALESCE(given_by, $1), $2) \
             WHERE project = $3 AND name = $4",
        )
        .bind(was)
        .bind(is)
        .bind(project)
        .bind(&after.name)
        .execute(&mut **transaction)
        .await?;
    }
    Ok(())
}

/// Gives the field its new name wherever the project holds it. The groups it made keep
/// their names, by which settings, templates and plugins know them.
async fn rename(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    before: &NewField,
    after: &NewField,
) -> Result<(), Error> {
    let on = before.on.as_str();
    // The rows that reference the definition move to a copy of it, so that none is ever
    // without one.
    sqlx::query(
        "INSERT INTO field_definitions \
             (project, target, name, created_at, version, reported, connector, plugin, \
              must_be_known, makes_groups, max_groups, choices) \
         SELECT project, target, $1, created_at, version, reported, connector, plugin, \
              must_be_known, makes_groups, max_groups, choices \
         FROM field_definitions WHERE project = $2 AND target = $3 AND name = $4",
    )
    .bind(&after.name)
    .bind(project)
    .bind(on)
    .bind(&before.name)
    .execute(&mut **transaction)
    .await?;
    let named: &[&'static str] = match before.on {
        Target::Device => &[
            "UPDATE device_fields SET name = $1 WHERE project = $2 AND name = $3",
            "UPDATE group_conditions SET name = $1 WHERE project = $2 AND name = $3",
            "UPDATE groups SET made_by = $1 WHERE project = $2 AND made_by = $3",
        ],
        Target::Flag => &["UPDATE flag_fields SET name = $1 WHERE project = $2 AND name = $3"],
    };
    for sql in named {
        sqlx::query(*sql)
            .bind(&after.name)
            .bind(project)
            .bind(&before.name)
            .execute(&mut **transaction)
            .await?;
    }
    if before.on == Target::Flag {
        rename_in_templates(transaction, project, &before.name, &after.name).await?;
    }
    sqlx::query("DELETE FROM field_definitions WHERE project = $1 AND target = $2 AND name = $3")
        .bind(project)
        .bind(on)
        .bind(&before.name)
        .execute(&mut **transaction)
        .await?;
    Ok(())
}

/// Gives the flag field its new name in the values of the project's flag templates.
async fn rename_in_templates(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    from: &str,
    to: &str,
) -> Result<(), Error> {
    let templates: Vec<(String, String)> =
        sqlx::query_as("SELECT name, body FROM flag_templates WHERE project = $1")
            .bind(project)
            .fetch_all(&mut **transaction)
            .await?;
    for (template, body) in templates {
        let mut body: Value = serde_json::from_str(&body)
            .map_err(|_| Error::Internal(format!("a flag template's body is not JSON: {body}")))?;
        let Some(fields) = body.get_mut("fields").and_then(Value::as_object_mut) else {
            continue;
        };
        let Some(value) = fields.remove(from) else {
            continue;
        };
        fields.insert(to.to_owned(), value);
        sqlx::query("UPDATE flag_templates SET body = $1 WHERE project = $2 AND name = $3")
            .bind(body.to_string())
            .bind(project)
            .bind(template)
            .execute(&mut **transaction)
            .await?;
    }
    Ok(())
}
