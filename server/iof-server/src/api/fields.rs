//! Custom fields on devices and flags, and groups defined by them (IOF-225, IOF-226,
//! IOF-237, IOF-238, IOF-240). See `design/fields/v1.md`.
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
use serde_json::json;
use sqlx::{Sqlite, SqliteConnection, Transaction};

use super::{
    Answer, Api, Body, Error, allowed, group_exists, may_change, no_content, read_device, unique,
    unlimited,
};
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

/// Values by field name: of a device, a flag or a group's match.
pub(super) type Values = BTreeMap<String, String>;

/// The values of each device, flag or group of a project that has any, read by `sql`, which
/// takes the project and gives each row's owner, field name and value.
pub(super) async fn values(
    connection: &mut SqliteConnection,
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

pub(super) const FLAG_VALUES: &str = "SELECT flag, name, value FROM flag_fields WHERE project = ?";
pub(super) const MATCHES: &str =
    "SELECT group_name, name, value FROM group_matches WHERE project = ?";

/// The values of one device.
pub(super) async fn of_device(
    connection: &mut SqliteConnection,
    project: &str,
    device: &str,
) -> Result<Values, sqlx::Error> {
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT name, value FROM device_fields WHERE project = ? AND device_id = ?")
            .bind(project)
            .bind(device)
            .fetch_all(connection)
            .await?;
    Ok(rows.into_iter().collect())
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
    let names = "SELECT name FROM field_definitions WHERE project = ? AND target = ? ORDER BY name";
    let mut listed = serde_json::Map::new();
    for target in [Target::Device, Target::Flag] {
        let defined: Vec<String> = sqlx::query_scalar(names)
            .bind(&caller.project)
            .bind(target.as_str())
            .fetch_all(&mut *connection)
            .await?;
        listed.insert(target.as_str().to_owned(), json!(defined));
    }
    Ok(Json(listed).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewField {
    on: Target,
    name: String,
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
    let on = field.on.as_str();
    let mut transaction = api.begin().await?;
    sqlx::query(
        "INSERT INTO field_definitions (project, target, name, created_at) VALUES (?, ?, ?, ?)",
    )
    .bind(&caller.project)
    .bind(on)
    .bind(&field.name)
    .bind((api.clock)())
    .execute(&mut *transaction)
    .await
    .map_err(|error| {
        unique(
            error,
            format!("a {on} field named \"{}\" already exists", field.name),
        )
    })?;
    let created = json!({"on": on, "name": field.name});
    api.log(&mut transaction, &caller, "create_field", created.clone())
        .await?;
    transaction.commit().await?;
    Ok((StatusCode::CREATED, Json(created)).into_response())
}

/// Refuses a name with no definition for `target`.
async fn defined(
    transaction: &mut Transaction<'static, Sqlite>,
    project: &str,
    target: Target,
    name: &str,
) -> Result<(), Error> {
    let found: Option<String> = sqlx::query_scalar(
        "SELECT name FROM field_definitions WHERE project = ? AND target = ? AND name = ?",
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
/// term fewer would hold more devices than anyone chose.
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
            "SELECT count(*) FROM device_fields WHERE project = ? AND name = ?",
            sqlx::query_scalar(
                "SELECT group_name FROM group_matches WHERE project = ? AND name = ? \
                 ORDER BY group_name",
            )
            .bind(&caller.project)
            .bind(&name)
            .fetch_all(&mut *transaction)
            .await?,
        ),
        Target::Flag => (
            "SELECT count(*) FROM flag_fields WHERE project = ? AND name = ?",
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
    sqlx::query("DELETE FROM field_definitions WHERE project = ? AND target = ? AND name = ?")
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
    transaction: &mut Transaction<'static, Sqlite>,
    project: &str,
    target: Target,
    values: &Values,
) -> Result<(), Error> {
    for (name, value) in values {
        if value.is_empty() || value.chars().any(char::is_control) {
            return Err(Error::BadRequest(format!(
                "the value of the field \"{name}\" must be text with no control characters"
            )));
        }
        defined(transaction, project, target, name).await?;
    }
    Ok(())
}

/// Replaces the rows of one device, flag or group: `delete` takes the project and its
/// name, and `insert` those, a field's name and its value.
async fn replace(
    transaction: &mut Transaction<'static, Sqlite>,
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewValues {
    fields: Values,
}

/// Replaces a device's values. They decide which devices a field group holds, so this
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
    replace(
        &mut transaction,
        &caller.project,
        &id,
        &new.fields,
        "DELETE FROM device_fields WHERE project = ? AND device_id = ?",
        "INSERT INTO device_fields (project, device_id, name, value) VALUES (?, ?, ?, ?)",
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
        "DELETE FROM flag_fields WHERE project = ? AND flag = ?",
        "INSERT INTO flag_fields (project, flag, name, value) VALUES (?, ?, ?, ?)",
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
    #[serde(rename = "match")]
    terms: Values,
}

/// Replaces the match that defines a group (IOF-226). An empty one removes it. A group
/// that lists devices is refused a match, so no list is dropped unasked.
async fn set_group_match(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    group: Result<Path<String>, PathRejection>,
    Body(new): Body<NewMatch>,
) -> Answer {
    let Path(group) = group?;
    unlimited(&caller, Permission::GroupsManage)?;
    let mut transaction = api.begin().await?;
    group_exists(&mut transaction, &caller.project, &group).await?;
    let listed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM group_devices WHERE project = ? AND group_name = ?",
    )
    .bind(&caller.project)
    .bind(&group)
    .fetch_one(&mut *transaction)
    .await?;
    if listed > 0 && !new.terms.is_empty() {
        return Err(Error::Conflict(format!(
            "the group \"{group}\" lists devices: empty it before defining it by fields"
        )));
    }
    fitting(
        &mut transaction,
        &caller.project,
        Target::Device,
        &new.terms,
    )
    .await?;
    replace(
        &mut transaction,
        &caller.project,
        &group,
        &new.terms,
        "DELETE FROM group_matches WHERE project = ? AND group_name = ?",
        "INSERT INTO group_matches (project, group_name, name, value) VALUES (?, ?, ?, ?)",
    )
    .await?;
    let detail = json!({"group": group, "match": new.terms});
    api.log(&mut transaction, &caller, "set_group_match", detail)
        .await?;
    transaction.commit().await?;
    no_content()
}

/// Refuses to list devices in a group a match defines.
pub(super) async fn lists_devices(
    transaction: &mut Transaction<'static, Sqlite>,
    project: &str,
    group: &str,
) -> Result<(), Error> {
    let terms: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM group_matches WHERE project = ? AND group_name = ?",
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
