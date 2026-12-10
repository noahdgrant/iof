//! Custom fields on devices and flags, and groups defined by them (IOF-225, IOF-226,
//! IOF-237, IOF-238, IOF-240). See `design/fields/decisions/2026-12-10-fields-devices-report.md`.
//!
//! Which devices a field group holds is the database view `group_members`, so nothing here
//! updates a membership: it follows the values.

use std::collections::BTreeMap;

use axum::extract::rejection::PathRejection;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{Any, AnyConnection, Transaction};

use super::{
    Answer, Api, Body, Error, allowed, group_exists, may_change, no_content, read_device, unique,
    unlimited,
};
use crate::conditions::{self, Condition, FIRMWARE_VERSION};
use crate::database::Bit;
use crate::keys::Caller;
use crate::roles::{self, Permission};

/// The routes of fields and of the groups they define.
pub(super) fn routes() -> Router<Api> {
    Router::new()
        .route("/v1/fields", get(list_fields).post(create_field))
        .route(
            "/v1/fields/{on}/{name}",
            axum::routing::delete(delete_field),
        )
        .route("/v1/devices/{id}/fields", put(set_device_fields))
        .route("/v1/flags/{name}/fields", put(set_flag_fields))
        .route("/v1/groups/{group}/match", put(set_group_match))
}

/// What carries a field. Devices' and flags' fields are defined apart.
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Target {
    Device,
    Flag,
}

impl Target {
    fn as_str(self) -> &'static str {
        match self {
            Target::Device => "device",
            Target::Flag => "flag",
        }
    }
}

/// Values by field name: of a device or a flag.
pub(super) type Values = BTreeMap<String, String>;

/// The values of each device or flag of a project that has any, read by `sql`, which
/// takes the project and gives each row's owner, field name and value.
pub(super) async fn values(
    connection: &mut AnyConnection,
    project: &str,
    sql: &'static str,
) -> Result<BTreeMap<String, Values>, sqlx::Error> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(sql)
        .bind(project)
        .fetch_all(connection)
        .await?;
    let mut values: BTreeMap<String, Values> = BTreeMap::new();
    for (owner, name, value) in rows {
        values.entry(owner).or_default().insert(name, value);
    }
    Ok(values)
}

pub(super) const FLAG_VALUES: &str = "SELECT flag, name, value FROM flag_fields WHERE project = $1";

/// The conditions of each group of a project that has any, in the order they were given.
pub(super) async fn group_conditions(
    connection: &mut AnyConnection,
    project: &str,
) -> Result<BTreeMap<String, Vec<Condition>>, Error> {
    let rows: Vec<(String, Option<String>, String, String)> = sqlx::query_as(
        "SELECT group_name, name, op, operands FROM group_conditions WHERE project = $1 \
         ORDER BY group_name, position",
    )
    .bind(project)
    .fetch_all(connection)
    .await?;
    let mut groups: BTreeMap<String, Vec<Condition>> = BTreeMap::new();
    for (group, name, op, operands) in rows {
        // A row left out would widen or narrow the group, so it fails the read.
        let condition = Condition::stored(name, &op, &operands).ok_or_else(|| {
            sqlx::Error::Decode(format!("the group \"{group}\" has a condition no one gave").into())
        })?;
        groups.entry(group).or_default().push(condition);
    }
    Ok(groups)
}

/// The values of one device.
pub(super) async fn of_device(
    connection: &mut AnyConnection,
    project: &str,
    device: &str,
) -> Result<Values, sqlx::Error> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT name, value FROM device_fields WHERE project = $1 AND device_id = $2",
    )
    .bind(project)
    .bind(device)
    .fetch_all(connection)
    .await?;
    Ok(rows.into_iter().collect())
}

/// Where each value of one device's came from, and when (IOF-261).
pub(super) async fn sources_of_device(
    connection: &mut AnyConnection,
    project: &str,
    device: &str,
) -> Result<serde_json::Map<String, Value>, sqlx::Error> {
    let rows: Vec<(String, Bit, Option<i64>)> = sqlx::query_as(
        "SELECT f.name, d.reported, f.set_at FROM device_fields f
         JOIN field_definitions d
             ON d.project = f.project AND d.target = f.target AND d.name = f.name
         WHERE f.project = $1 AND f.device_id = $2",
    )
    .bind(project)
    .bind(device)
    .fetch_all(connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(name, reported, at)| {
            let source = if reported.0 { "device" } else { "operator" };
            let mut from = json!({"source": source});
            if let Some(at) = at {
                from["at"] = json!(at);
            }
            (name, from)
        })
        .collect())
}

/// Refuses a caller that does not manage field definitions: they are for the project's
/// admins (IOF-237), by their role and no permission, and for none limited to groups
/// (IOF-240) or to its own flags, since removing one reaches every flag or every group.
fn defines(caller: &Caller) -> Result<(), Error> {
    allowed(roles::admin(caller))?;
    allowed(roles::unlimited(caller))?;
    allowed(roles::every_flag(caller))
}

/// Every definition, by what carries it.
async fn list_fields(State(api): State<Api>, Extension(caller): Extension<Caller>) -> Answer {
    allowed(roles::any(&caller))?;
    allowed(roles::unlimited(&caller))?;
    let mut connection = api.pool.acquire().await?;
    let names =
        "SELECT name FROM field_definitions WHERE project = $1 AND target = $2 ORDER BY name";
    let mut listed = serde_json::Map::new();
    for target in [Target::Device, Target::Flag] {
        let defined: Vec<String> = sqlx::query_scalar(names)
            .bind(&caller.project)
            .bind(target.as_str())
            .fetch_all(&mut *connection)
            .await?;
        listed.insert(target.as_str().to_owned(), json!(defined));
    }
    let versions: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM field_definitions WHERE project = $1 AND version = 1 ORDER BY name",
    )
    .bind(&caller.project)
    .fetch_all(&mut *connection)
    .await?;
    if !versions.is_empty() {
        listed.insert("versions".to_owned(), json!(versions));
    }
    let reported = reported_fields(&mut connection, &caller.project).await?;
    if !reported.is_empty() {
        listed.insert("reported".to_owned(), json!(reported));
    }
    Ok(Json(listed).into_response())
}

/// The device fields of `project` that devices report, by name.
async fn reported_fields(
    connection: &mut AnyConnection,
    project: &str,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT name FROM field_definitions WHERE project = $1 AND reported = 1 ORDER BY name",
    )
    .bind(project)
    .fetch_all(connection)
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewField {
    on: Target,
    name: String,
    /// The field holds a version, so conditions may compare it (IOF-258).
    #[serde(default)]
    version: bool,
    /// Devices report its values, and no operator sets them (IOF-260, IOF-261).
    #[serde(default)]
    reported: bool,
}

async fn create_field(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    Body(field): Body<NewField>,
) -> Answer {
    defines(&caller)?;
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_';
    if field.name.is_empty() || !field.name.bytes().all(plain) {
        return Err(Error::BadRequest(
            "a field's name is one or more ASCII letters, digits, \"-\" and \"_\"".to_owned(),
        ));
    }
    if field.version && matches!(field.on, Target::Flag) {
        return Err(Error::BadRequest(
            "only a device field is marked as a version".to_owned(),
        ));
    }
    if field.reported && matches!(field.on, Target::Flag) {
        return Err(Error::BadRequest(
            "only a device field is reported by devices".to_owned(),
        ));
    }
    let on = field.on.as_str();
    let mut transaction = api.begin().await?;
    sqlx::query(
        "INSERT INTO field_definitions (project, target, name, created_at, version, reported) \
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(&caller.project)
    .bind(on)
    .bind(&field.name)
    .bind((api.clock)())
    .bind(i64::from(field.version))
    .bind(i64::from(field.reported))
    .execute(&mut *transaction)
    .await
    .map_err(|error| {
        unique(
            error,
            format!("a {on} field named \"{}\" already exists", field.name),
        )
    })?;
    let mut created = json!({"on": on, "name": field.name});
    if field.version {
        created["version"] = json!(true);
    }
    if field.reported {
        created["reported"] = json!(true);
    }
    api.log(&mut transaction, &caller, "create_field", created.clone())
        .await?;
    transaction.commit().await?;
    Ok((StatusCode::CREATED, Json(created)).into_response())
}

/// Refuses a name with no definition for `target`.
async fn defined(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    target: Target,
    name: &str,
) -> Result<(), Error> {
    let found: Option<String> = sqlx::query_scalar(
        "SELECT name FROM field_definitions WHERE project = $1 AND target = $2 AND name = $3",
    )
    .bind(project)
    .bind(target.as_str())
    .bind(name)
    .fetch_optional(&mut **transaction)
    .await?;
    found
        .map(|_| ())
        .ok_or_else(|| Error::NotFound(format!("no {} field is named \"{name}\"", target.as_str())))
}

/// Removes a definition and its values. One that defines a group stays: a group with one
/// condition fewer would hold devices nobody chose.
async fn delete_field(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    path: Result<Path<(Target, String)>, PathRejection>,
) -> Answer {
    let Path((target, name)) = path?;
    defines(&caller)?;
    let on = target.as_str();
    let mut transaction = api.begin().await?;
    defined(&mut transaction, &caller.project, target, &name).await?;
    let (values, groups): (&str, Vec<String>) = match target {
        Target::Device => (
            "SELECT count(*) FROM device_fields WHERE project = $1 AND name = $2",
            sqlx::query_scalar(
                "SELECT DISTINCT group_name FROM group_conditions WHERE project = $1 AND name = $2 \
                 ORDER BY group_name",
            )
            .bind(&caller.project)
            .bind(&name)
            .fetch_all(&mut *transaction)
            .await?,
        ),
        Target::Flag => (
            "SELECT count(*) FROM flag_fields WHERE project = $1 AND name = $2",
            Vec::new(),
        ),
    };
    if !groups.is_empty() {
        let named: Vec<String> = groups.iter().map(|group| format!("\"{group}\"")).collect();
        return Err(Error::Conflict(format!(
            "the device field \"{name}\" defines the groups {}: change their match first",
            named.join(", ")
        )));
    }
    let removed: i64 = sqlx::query_scalar(values)
        .bind(&caller.project)
        .bind(&name)
        .fetch_one(&mut *transaction)
        .await?;
    sqlx::query("DELETE FROM field_definitions WHERE project = $1 AND target = $2 AND name = $3")
        .bind(&caller.project)
        .bind(on)
        .bind(&name)
        .execute(&mut *transaction)
        .await?;
    let detail = json!({"on": on, "name": name, "values_removed": removed});
    api.log(&mut transaction, &caller, "delete_field", detail)
        .await?;
    transaction.commit().await?;
    no_content()
}

/// Refuses a value that is empty or holds a control character, and a name with no
/// definition for `target`.
async fn fitting(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    target: Target,
    values: &Values,
) -> Result<(), Error> {
    for (name, value) in values {
        if !conditions::is_value(value) {
            return Err(Error::BadRequest(format!(
                "the value of the field \"{name}\" must be text with no control characters"
            )));
        }
        defined(transaction, project, target, name).await?;
    }
    Ok(())
}

/// Replaces the rows of one device or flag: `delete` takes the project and its
/// name, and `insert` those, a field's name and its value.
async fn replace(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    owner: &str,
    values: &Values,
    delete: &'static str,
    insert: &'static str,
) -> Result<(), Error> {
    sqlx::query(delete)
        .bind(project)
        .bind(owner)
        .execute(&mut **transaction)
        .await?;
    for (name, value) in values {
        sqlx::query(insert)
            .bind(project)
            .bind(owner)
            .bind(name)
            .bind(value)
            .execute(&mut **transaction)
            .await?;
    }
    Ok(())
}

/// Replaces the values an operator set on `device` with `values`. One that stays as it
/// was keeps its time.
async fn replace_operator_values(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    device: &str,
    values: &Values,
    now: i64,
) -> Result<(), Error> {
    let names: Vec<&String> = values.keys().collect();
    sqlx::query(
        "DELETE FROM device_fields
         WHERE project = $1 AND device_id = $2
           AND name NOT IN (SELECT value FROM json_each($3))
           AND name NOT IN (SELECT name FROM field_definitions
                            WHERE project = $1 AND target = 'device' AND reported = 1)",
    )
    .bind(project)
    .bind(device)
    .bind(json!(names).to_string())
    .execute(&mut **transaction)
    .await?;
    for (name, value) in values {
        sqlx::query(
            "INSERT INTO device_fields (project, device_id, name, value, set_at)
             VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT (project, device_id, name) DO UPDATE SET
                 value = excluded.value, set_at = excluded.set_at
             WHERE device_fields.value IS DISTINCT FROM excluded.value",
        )
        .bind(project)
        .bind(device)
        .bind(name)
        .bind(value)
        .bind(now)
        .execute(&mut **transaction)
        .await?;
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewValues {
    fields: Values,
}

/// Replaces the values an operator set on a device; those it reported stay. They decide which devices a field group holds, so this
/// needs what setting a group's devices needs, and no caller limited to groups (IOF-238).
async fn set_device_fields(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    id: Result<Path<String>, PathRejection>,
    Body(new): Body<NewValues>,
) -> Answer {
    let Path(id) = id?;
    unlimited(&caller, Permission::GroupsManage)?;
    let mut transaction = api.begin().await?;
    read_device(&mut transaction, &caller.project, &id).await?;
    fitting(
        &mut transaction,
        &caller.project,
        Target::Device,
        &new.fields,
    )
    .await?;
    let reported = reported_fields(&mut transaction, &caller.project).await?;
    if let Some(name) = new.fields.keys().find(|name| reported.contains(name)) {
        return Err(Error::Conflict(format!(
            "the device field \"{name}\" is reported by devices, so no operator sets it"
        )));
    }
    replace_operator_values(
        &mut transaction,
        &caller.project,
        &id,
        &new.fields,
        (api.clock)(),
    )
    .await?;
    let detail = json!({"device": id, "fields": new.fields});
    api.log(&mut transaction, &caller, "set_device_fields", detail)
        .await?;
    transaction.commit().await?;
    no_content()
}

/// Replaces a flag's values, which describe it and change nothing on a device. Whoever may
/// describe a new flag may; a caller limited to groups may not, since they are seen with
/// the flag everywhere.
async fn set_flag_fields(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
    Body(new): Body<NewValues>,
) -> Answer {
    let Path(name) = name?;
    unlimited(&caller, Permission::FlagsCreate)?;
    let mut transaction = api.begin().await?;
    may_change(&mut transaction, &caller, &name).await?;
    fitting(&mut transaction, &caller.project, Target::Flag, &new.fields).await?;
    replace(
        &mut transaction,
        &caller.project,
        &name,
        &new.fields,
        "DELETE FROM flag_fields WHERE project = $1 AND flag = $2",
        "INSERT INTO flag_fields (project, flag, name, value) VALUES ($1, $2, $3, $4)",
    )
    .await?;
    let detail = json!({"flag": name, "fields": new.fields});
    api.log(&mut transaction, &caller, "set_flag_fields", detail)
        .await?;
    transaction.commit().await?;
    no_content()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewMatch {
    /// The values by field, each a condition that the field equals it.
    #[serde(rename = "match")]
    terms: Option<Values>,
    /// The conditions, each a line or an object: see `Condition::given`.
    conditions: Option<Vec<Value>>,
    /// One condition is enough; otherwise all must hold.
    #[serde(default)]
    any: bool,
}

impl NewMatch {
    fn conditions(self) -> Result<(Vec<Condition>, bool), Error> {
        let conditions = match (self.terms, self.conditions) {
            (Some(terms), None) => terms
                .into_iter()
                .map(|(field, value)| {
                    let object = json!({"field": field, "op": "equals", "value": value});
                    Condition::given(object)
                })
                .collect::<Result<Vec<_>, _>>(),
            (None, Some(given)) => given.into_iter().map(Condition::given).collect(),
            _ => Err("give match or conditions, and not both".to_owned()),
        }
        .map_err(Error::BadRequest)?;
        // With no condition there is nothing for any of them to mean.
        let any = self.any && !conditions.is_empty();
        Ok((conditions, any))
    }
}

/// Refuses a condition on a field no one defined, and a comparison of versions of a field
/// not marked as one.
async fn asks_a_field(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    condition: &Condition,
) -> Result<(), Error> {
    let field = &condition.field;
    if field == FIRMWARE_VERSION {
        return Ok(());
    }
    defined(transaction, project, Target::Device, field).await?;
    if condition.compares_versions() {
        let Bit(version) = sqlx::query_scalar(
            "SELECT version FROM field_definitions \
             WHERE project = $1 AND target = 'device' AND name = $2",
        )
        .bind(project)
        .bind(field)
        .fetch_one(&mut **transaction)
        .await?;
        if !version {
            return Err(Error::BadRequest(format!(
                "the field \"{field}\" is not marked as a version"
            )));
        }
    }
    Ok(())
}

/// Replaces the conditions that define a group (IOF-226, IOF-256 to IOF-258). None removes
/// them. A group that lists devices is refused them, so no list is dropped unasked.
async fn set_group_match(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    group: Result<Path<String>, PathRejection>,
    Body(new): Body<NewMatch>,
) -> Answer {
    let Path(group) = group?;
    unlimited(&caller, Permission::GroupsManage)?;
    let (conditions, any) = new.conditions()?;
    let mut transaction = api.begin().await?;
    group_exists(&mut transaction, &caller.project, &group).await?;
    let listed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM group_devices WHERE project = $1 AND group_name = $2",
    )
    .bind(&caller.project)
    .bind(&group)
    .fetch_one(&mut *transaction)
    .await?;
    if listed > 0 && !conditions.is_empty() {
        return Err(Error::Conflict(format!(
            "the group \"{group}\" lists devices: empty it before defining it by fields"
        )));
    }
    sqlx::query("DELETE FROM group_conditions WHERE project = $1 AND group_name = $2")
        .bind(&caller.project)
        .bind(&group)
        .execute(&mut *transaction)
        .await?;
    for (position, condition) in (1_i64..).zip(&conditions) {
        asks_a_field(&mut transaction, &caller.project, condition).await?;
        let field = Some(&condition.field).filter(|field| *field != FIRMWARE_VERSION);
        sqlx::query(
            "INSERT INTO group_conditions (project, group_name, position, name, op, operands) \
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(&caller.project)
        .bind(&group)
        .bind(position)
        .bind(field)
        .bind(condition.op())
        .bind(json!(condition.operands()).to_string())
        .execute(&mut *transaction)
        .await?;
    }
    sqlx::query("UPDATE groups SET match_any = $1 WHERE project = $2 AND name = $3")
        .bind(i64::from(any))
        .bind(&caller.project)
        .bind(&group)
        .execute(&mut *transaction)
        .await?;
    let mut detail = conditions::shown(&conditions, any);
    detail.insert("group".to_owned(), json!(group));
    api.log(
        &mut transaction,
        &caller,
        "set_group_match",
        Value::Object(detail),
    )
    .await?;
    transaction.commit().await?;
    no_content()
}

/// Refuses to list devices in a group a match defines.
pub(super) async fn lists_devices(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    group: &str,
) -> Result<(), Error> {
    let terms: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM group_conditions WHERE project = $1 AND group_name = $2",
    )
    .bind(project)
    .bind(group)
    .fetch_one(&mut **transaction)
    .await?;
    if terms > 0 {
        return Err(Error::Conflict(format!(
            "the group \"{group}\" is defined by fields: remove its match before listing devices"
        )));
    }
    Ok(())
}
