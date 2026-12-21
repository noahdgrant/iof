//! Flag templates, and creating a flag from one (IOF-353 to IOF-359). See
//! `design/templates.md`.

use std::collections::BTreeMap;

use axum::extract::rejection::PathRejection;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sqlx::{Any, AnyConnection, Transaction};

use super::attachments::{self, Attachment, On};
use super::fields::{self, Target, Values};
use super::hooks::{Needs, Proposed};
use super::listing::Page;
use super::moves::{self, Moves, Regrouped};
use super::{
    Answer, Api, Body, Error, Limits, SettingValue, allowed, distinct_identifier, group_exists,
    listed, named, needs, no_content, unique, write_flag, write_limits, write_setting,
};
use crate::decision_hooks::{self, Change};
use crate::keys::Caller;
use crate::roles::{self, Permission};
use crate::teams::{self, Party};

pub(super) fn routes() -> Router<Api> {
    Router::new()
        .route("/v1/flag-templates", get(list).post(create))
        .route(
            "/v1/flag-templates/{name}",
            get(show).put(set).delete(remove),
        )
        .route("/v1/flag-templates/{name}/preview", post(preview))
        .route(
            "/v1/flag-templates/{name}/attachments/{plugin}/{attachment}",
            axum::routing::put(attach).delete(detach),
        )
        .route(
            "/v1/flag-template-requirement",
            get(show_required).put(set_required),
        )
}

/// What a new flag starts with. Every part is optional, and it sets nothing for a single
/// device.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Template {
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub limits: Limits,
    #[serde(default)]
    pub owners: Vec<Party>,
    #[serde(default)]
    pub fields: Values,
    #[serde(default)]
    pub settings: Settings,
    /// What plugins attach to each flag made from it, which it gets a copy of (IOF-403).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
}

/// The settings a template gives, each `on`, `off` or a percentage.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    #[serde(default)]
    pub all_devices: Option<String>,
    #[serde(default)]
    pub groups: BTreeMap<String, String>,
}

impl Settings {
    /// Each setting as the scope, its ID and the value.
    pub(super) fn targets(&self) -> impl Iterator<Item = (&'static str, &str, &str)> {
        let all = self.all_devices.iter();
        let all = all.map(|value| ("all", "", value.as_str()));
        let groups = self.groups.iter();
        all.chain(groups.map(|(group, value)| ("group", group.as_str(), value.as_str())))
    }

    /// The settings with each value as a setting is stored, or why one can't be.
    fn stored(mut self) -> Result<Self, Error> {
        let values = self.all_devices.iter_mut().chain(self.groups.values_mut());
        for value in values {
            *value = SettingValue::try_from(value.clone())
                .ok()
                .and_then(SettingValue::stored)
                .ok_or_else(|| {
                    Error::BadRequest(format!(
                        "a template's setting is \"on\", \"off\" or a percentage from \"0%\" to \
                         \"100%\", not \"{value}\""
                    ))
                })?;
        }
        Ok(self)
    }
}

/// Refuses a template that says something the project can't give a flag now.
async fn fits(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    template: &Template,
) -> Result<(), Error> {
    template.limits.rows()?;
    for group in template.settings.groups.keys() {
        group_exists(transaction, project, group).await?;
    }
    fields::fitting(transaction, project, Target::Flag, &template.fields).await?;
    for owner in &template.owners {
        teams::exists(transaction, project, *owner)
            .await
            .map_err(super::ownership::team_error)?;
    }
    Ok(())
}

/// The template and when it was made.
async fn read(
    connection: &mut AnyConnection,
    project: &str,
    name: &str,
) -> Result<(Template, i64), Error> {
    let found: Option<(String, i64)> = sqlx::query_as(
        "SELECT body, created_at FROM flag_templates WHERE project = $1 AND name = $2",
    )
    .bind(project)
    .bind(name)
    .fetch_optional(connection)
    .await?;
    let (body, created_at) = found.ok_or_else(|| missing(name))?;
    Ok((parse(&body)?, created_at))
}

pub(super) fn parse(body: &str) -> Result<Template, Error> {
    serde_json::from_str(body)
        .map_err(|error| Error::Internal(format!("cannot read a flag template: {error}")))
}

fn missing(name: &str) -> Error {
    Error::NotFound(format!("no flag template is named \"{name}\""))
}

/// The template as `caller` sees it: its owners by name, and of its group settings those of
/// the groups the caller reaches.
async fn shown(
    connection: &mut AnyConnection,
    caller: &Caller,
    name: &str,
    template: Template,
    created_at: i64,
) -> Result<Value, Error> {
    let mut owners = Vec::with_capacity(template.owners.len());
    for Party { kind, id } in &template.owners {
        // One removed since has no name, and a flag can't be made from the template.
        let of = match teams::name(
            connection,
            Party {
                kind: *kind,
                id: *id,
            },
        )
        .await
        {
            Ok(name) => name,
            Err(teams::Error::NotFound(_)) => String::new(),
            Err(error) => return Err(super::ownership::team_error(error)),
        };
        owners.push(json!({"kind": kind, "id": id, "name": of}));
    }
    let mut shown = json!(template);
    // Both lists, as a flag's are listed.
    shown["limits"] = json!({
        "firmware": template.limits.firmware,
        "hardware": template.limits.hardware,
    });
    shown["owners"] = json!(owners);
    shown["attachments"] =
        json!(attachments::shown(connection, &caller.project, &template.attachments).await?);
    shown["name"] = json!(name);
    shown["created_at"] = json!(created_at);
    Ok(shown)
}

/// The change log's detail of a template as it now is.
pub(super) fn recorded(name: &str, template: &Template) -> Value {
    let mut detail = json!(template);
    detail["name"] = json!(name);
    detail
}

/// Makes `template` as `name`, or replaces the project's of that name when it is `there`,
/// as an import does once it has checked the groups and fields it names. The owners are
/// checked here, as they are when a flag is made.
pub(super) async fn write(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    name: &str,
    template: &Template,
    there: bool,
    now: i64,
) -> Result<(), Error> {
    for owner in &template.owners {
        teams::exists(transaction, project, *owner)
            .await
            .map_err(|error| match error {
                missing @ teams::Error::NotFound(_) => Error::Conflict(format!(
                    "the flag template \"{name}\" names an owner the project lacks: {missing}"
                )),
                error => super::ownership::team_error(error),
            })?;
    }
    let body = json!(template).to_string();
    let query = if there {
        sqlx::query("UPDATE flag_templates SET body = $1 WHERE project = $2 AND name = $3")
            .bind(body)
            .bind(project)
            .bind(name)
    } else {
        sqlx::query(
            "INSERT INTO flag_templates (project, name, body, created_at) \
             VALUES ($1, $2, $3, $4)",
        )
        .bind(project)
        .bind(name)
        .bind(body)
        .bind(now)
    };
    query.execute(&mut **transaction).await?;
    Ok(())
}

/// Refuses a caller that may not manage templates: a template reaches every flag anyone
/// makes from it.
fn manages(caller: &Caller) -> Result<(), Error> {
    needs(caller, Permission::FlagTemplatesManage)
}

/// A template from a request's body, with its settings as they are stored.
pub(super) fn given(body: Map<String, Value>) -> Result<Template, Error> {
    let mut template: Template = serde_json::from_value(Value::Object(body))
        .map_err(|error| Error::BadRequest(error.to_string()))?;
    template.settings = std::mem::take(&mut template.settings).stored()?;
    attachments::distinct(&template.attachments)?;
    Ok(template)
}

/// Refuses an attachment of the template `name` that its schema or its plugin does not take,
/// so that a value a plugin can't use is refused when the template is saved (IOF-403). Call
/// it with no transaction open.
/// Refuses an attachment of `template` its schema or its plugin does not take. One `held`,
/// the template as it was, has unchanged is held to its schema alone, if its plugin still
/// declares it: its plugin may have lost the grant or refuse it now, and it stays as it was.
async fn attachments_taken(
    api: &Api,
    caller: &Caller,
    name: &str,
    template: &Template,
    held: &[Attachment],
) -> Result<(), Error> {
    for attachment in &template.attachments {
        if held.contains(attachment) {
            let mut connection = api.pool.acquire().await?;
            attachments::kept(&mut connection, attachment).await?;
        } else {
            attachments::checked(api, &caller.project, attachment, On::Template(name)).await?;
        }
    }
    Ok(())
}

async fn list(State(api): State<Api>, Extension(caller): Extension<Caller>) -> Answer {
    allowed(roles::any(&caller))?;
    let mut connection = api.pool.acquire().await?;
    let rows: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT name, body, created_at FROM flag_templates WHERE project = $1 ORDER BY name",
    )
    .bind(&caller.project)
    .fetch_all(&mut *connection)
    .await?;
    let mut templates = Vec::with_capacity(rows.len());
    for (name, body, created_at) in rows {
        let template = parse(&body)?;
        templates.push(shown(&mut connection, &caller, &name, template, created_at).await?);
    }
    Ok(Json(json!({"templates": templates})).into_response())
}

async fn show(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
) -> Answer {
    let Path(name) = name?;
    allowed(roles::any(&caller))?;
    let mut connection = api.pool.acquire().await?;
    let (template, created_at) = read(&mut connection, &caller.project, &name).await?;
    let shown = shown(&mut connection, &caller, &name, template, created_at).await?;
    Ok(Json(shown).into_response())
}

async fn create(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    Body(mut body): Body<Map<String, Value>>,
) -> Answer {
    manages(&caller)?;
    let Some(Value::String(name)) = body.remove("name") else {
        return Err(Error::BadRequest("a flag template needs a name".to_owned()));
    };
    named("flag template", &name)?;
    let template = given(body)?;
    attachments_taken(&api, &caller, &name, &template, &[]).await?;
    let now = (api.clock)();
    let mut transaction = api.begin().await?;
    fits(&mut transaction, &caller.project, &template).await?;
    sqlx::query(
        "INSERT INTO flag_templates (project, name, body, created_at) VALUES ($1, $2, $3, $4)",
    )
    .bind(&caller.project)
    .bind(&name)
    .bind(json!(template).to_string())
    .bind(now)
    .execute(&mut *transaction)
    .await
    .map_err(|error| {
        unique(
            error,
            format!("a flag template named \"{name}\" already exists"),
        )
    })?;
    let detail = recorded(&name, &template);
    api.log(&mut transaction, &caller, "create_flag_template", detail)
        .await?;
    let shown = shown(&mut transaction, &caller, &name, template, now).await?;
    transaction.commit().await?;
    Ok((StatusCode::CREATED, Json(shown)).into_response())
}

/// Replaces the whole template. The flags made from it keep what they were given.
async fn set(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
    Body(body): Body<Map<String, Value>>,
) -> Answer {
    let Path(name) = name?;
    manages(&caller)?;
    let template = given(body)?;
    let (before, _) = {
        let mut connection = api.pool.acquire().await?;
        read(&mut connection, &caller.project, &name).await?
    };
    // What the template had stays as it was, though its plugin may refuse it now.
    attachments_taken(&api, &caller, &name, &template, &before.attachments).await?;
    let mut transaction = api.begin().await?;
    let (_, created_at) = read(&mut transaction, &caller.project, &name).await?;
    fits(&mut transaction, &caller.project, &template).await?;
    sqlx::query("UPDATE flag_templates SET body = $1 WHERE project = $2 AND name = $3")
        .bind(json!(template).to_string())
        .bind(&caller.project)
        .bind(&name)
        .execute(&mut *transaction)
        .await?;
    let detail = recorded(&name, &template);
    api.log(&mut transaction, &caller, "edit_flag_template", detail)
        .await?;
    let shown = shown(&mut transaction, &caller, &name, template, created_at).await?;
    transaction.commit().await?;
    Ok(Json(shown).into_response())
}

/// Sets one attachment of the template, after its schema and its plugin take it, and leaves
/// the rest of the template as it is (IOF-403).
async fn attach(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    path: Result<Path<(String, String, String)>, PathRejection>,
    Body(value): Body<Value>,
) -> Answer {
    let Path((name, plugin, attachment)) = path?;
    manages(&caller)?;
    let attachment = Attachment {
        plugin,
        name: attachment,
        value,
    };
    {
        let mut connection = api.pool.acquire().await?;
        read(&mut connection, &caller.project, &name).await?;
    }
    attachments::checked(&api, &caller.project, &attachment, On::Template(&name)).await?;
    changed(&api, &caller, &name, |template| {
        template
            .attachments
            .retain(|held| (&held.plugin, &held.name) != (&attachment.plugin, &attachment.name));
        template.attachments.push(attachment);
        template
            .attachments
            .sort_by(|a, b| (&a.plugin, &a.name).cmp(&(&b.plugin, &b.name)));
        Ok(())
    })
    .await
}

/// Takes one attachment off the template, whether or not its plugin is on.
async fn detach(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    path: Result<Path<(String, String, String)>, PathRejection>,
) -> Answer {
    let Path((name, plugin, attachment)) = path?;
    manages(&caller)?;
    changed(&api, &caller, &name, |template| {
        let before = template.attachments.len();
        template
            .attachments
            .retain(|held| (&held.plugin, &held.name) != (&plugin, &attachment));
        if template.attachments.len() == before {
            return Err(Error::NotFound(format!(
                "the flag template \"{name}\" has no attachment \"{attachment}\" of the plugin \
                 \"{plugin}\""
            )));
        }
        Ok(())
    })
    .await
}

/// Changes the template `name` as `change` does, logged as a set of the whole template.
async fn changed(
    api: &Api,
    caller: &Caller,
    name: &str,
    change: impl FnOnce(&mut Template) -> Result<(), Error>,
) -> Answer {
    let mut transaction = api.begin().await?;
    let (mut template, created_at) = read(&mut transaction, &caller.project, name).await?;
    change(&mut template)?;
    write(&mut transaction, &caller.project, name, &template, true, 0).await?;
    let detail = recorded(name, &template);
    api.log(&mut transaction, caller, "edit_flag_template", detail)
        .await?;
    let shown = shown(&mut transaction, caller, name, template, created_at).await?;
    transaction.commit().await?;
    Ok(Json(shown).into_response())
}

async fn remove(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
) -> Answer {
    let Path(name) = name?;
    manages(&caller)?;
    let mut transaction = api.begin().await?;
    lock(&mut transaction, &caller.project).await?;
    let removed = sqlx::query("DELETE FROM flag_templates WHERE project = $1 AND name = $2")
        .bind(&caller.project)
        .bind(&name)
        .execute(&mut *transaction)
        .await?;
    if removed.rows_affected() == 0 {
        return Err(missing(&name));
    }
    if required(&mut transaction, &caller.project).await?
        && count(&mut transaction, &caller.project).await? == 0
    {
        return Err(Error::Conflict(format!(
            "\"{name}\" is the project's last flag template, and the project requires every \
             new flag to be created from one: stop requiring it first"
        )));
    }
    let detail = json!({"name": name});
    api.log(&mut transaction, &caller, "delete_flag_template", detail)
        .await?;
    transaction.commit().await?;
    no_content()
}

// Requiring a template for every new flag: IOF-360.

/// Whether the project requires every new flag to be created from a template.
pub(super) async fn required(connection: &mut AnyConnection, project: &str) -> Result<bool, Error> {
    let required: i64 =
        sqlx::query_scalar("SELECT templates_required FROM projects WHERE name = $1")
            .bind(project)
            .fetch_one(connection)
            .await?;
    Ok(required == 1)
}

async fn count(connection: &mut AnyConnection, project: &str) -> Result<i64, Error> {
    let templates = sqlx::query_scalar("SELECT count(*) FROM flag_templates WHERE project = $1")
        .bind(project)
        .fetch_one(connection)
        .await?;
    Ok(templates)
}

/// Holds the project's row until the transaction ends, so that turning the requirement on
/// and deleting the last template, in two transactions, don't both pass their checks.
async fn lock(transaction: &mut Transaction<'static, Any>, project: &str) -> Result<(), Error> {
    sqlx::query("UPDATE projects SET templates_required = templates_required WHERE name = $1")
        .bind(project)
        .execute(&mut **transaction)
        .await?;
    Ok(())
}

/// What a flag created with no template is refused for when the project requires one.
fn needs_one() -> Error {
    Error::BadRequest(
        "the project requires every new flag to be created from a flag template: name one as \
         \"template\""
            .to_owned(),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Requirement {
    required: bool,
}

async fn show_required(State(api): State<Api>, Extension(caller): Extension<Caller>) -> Answer {
    allowed(roles::any(&caller))?;
    let mut connection = api.pool.acquire().await?;
    let required = required(&mut connection, &caller.project).await?;
    Ok(Json(json!({"required": required})).into_response())
}

/// Turns the requirement on or off. It can't be turned on while the project has no template.
async fn set_required(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    Body(body): Body<Requirement>,
) -> Answer {
    manages(&caller)?;
    let mut transaction = api.begin().await?;
    lock(&mut transaction, &caller.project).await?;
    let was = required(&mut transaction, &caller.project).await?;
    if body.required && !was && count(&mut transaction, &caller.project).await? == 0 {
        return Err(Error::Conflict(
            "the project has no flag template to require: make one first".to_owned(),
        ));
    }
    if body.required != was {
        sqlx::query("UPDATE projects SET templates_required = $1 WHERE name = $2")
            .bind(i64::from(body.required))
            .bind(&caller.project)
            .execute(&mut *transaction)
            .await?;
        let detail = json!({"required": body.required});
        api.log(
            &mut transaction,
            &caller,
            "set_flag_template_requirement",
            detail,
        )
        .await?;
    }
    transaction.commit().await?;
    Ok(Json(json!({"required": body.required})).into_response())
}

// Creating a flag from a template: IOF-354 to IOF-358.

/// Refuses whatever creating `flag` from `template`, named `from`, would be refused for.
async fn may_use(
    transaction: &mut Transaction<'static, Any>,
    caller: &Caller,
    flag: &str,
    from: &str,
    template: &Template,
) -> Result<(), Error> {
    let held: Option<String> =
        sqlx::query_scalar("SELECT name FROM flags WHERE project = $1 AND name = $2")
            .bind(&caller.project)
            .bind(flag)
            .fetch_optional(&mut **transaction)
            .await?;
    if held.is_some() {
        return Err(Error::Conflict(format!(
            "a flag named \"{flag}\" already exists"
        )));
    }
    distinct_identifier(transaction, &caller.project, flag).await?;
    // What the template names can be gone since it was written.
    fits(transaction, &caller.project, template)
        .await
        .map_err(|error| match error {
            Error::BadRequest(why) | Error::NotFound(why) => {
                Error::Conflict(format!("the flag template \"{from}\" can't be used: {why}"))
            }
            other => other,
        })
}

/// The settings of the template as changes to the flag not yet made, so that the hooks are
/// asked about those that turn a device on (IOF-357).
fn proposed(flag: &str, from: &str, template: &Template) -> Vec<Proposed> {
    template
        .settings
        .targets()
        .map(|(scope, group, value)| {
            let mut detail =
                json!({"flag": flag, "scope": scope, "value": value, "template": from});
            if !template.attachments.is_empty() {
                detail["attachments"] = json!(template.attachments);
            }
            if scope == "group" {
                detail["group"] = json!(group);
            }
            let change = Change::Set {
                current: None,
                new: decision_hooks::share(value),
                beneath: 0,
            };
            Proposed::new(flag, "set_setting", detail, change)
        })
        .collect()
}

/// The flag a template would make, as the counts of a move read it.
fn made(from: &str, template: &Template) -> moves::Flag {
    let settings = template.settings.targets();
    let settings =
        settings.map(|(scope, id, value)| ((scope.to_owned(), id.to_owned()), value.to_owned()));
    moves::Flag {
        description: template.description.clone(),
        state: "active".to_owned(),
        disabled: false,
        frozen: false,
        declared: false,
        limits: template.limits.clone(),
        settings: settings.collect(),
        fields: template.fields.clone(),
        template: Some(from.to_owned()),
        attachments: template.attachments.clone(),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Previewed {
    flag: String,
    /// The limits the flag is given, which narrow the template's.
    #[serde(default)]
    limits: Limits,
}

/// How many devices a flag created from the template would be on for at their next
/// check-in, counted as a change's preview is, without making it or asking a hook. It
/// refuses what creating the flag would refuse before the hooks are asked.
async fn preview(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
    Body(Previewed { flag, limits }): Body<Previewed>,
) -> Answer {
    let Path(from) = name?;
    allowed(roles::permission(&caller, Permission::FlagsCreate))?;
    named("flag", &flag)?;
    let answer = api
        .plugins
        .snapshots()
        .read(async move |transaction| {
            let (mut template, _) = read(transaction, &caller.project, &from).await?;
            may_use(transaction, &caller, &flag, &from, &template).await?;
            template.limits = narrowed(&template.limits, &limits, &flag)?;
            if !roles::has(&caller, Permission::DevicesRead) {
                return Ok(json!({}));
            }
            let after = made(&from, &template);
            let flags = [(flag.as_str(), None, Some(&after))];
            let mut moves = Moves::of(&caller.project, &flags, Regrouped::default());
            while moves.slice(transaction).await? {}
            let (_, effect, _) = moves.found().next().expect("one flag is counted");
            Ok::<_, Error>(json!({"effect": effect}))
        })
        .await?;
    Ok(Json(answer).into_response())
}

/// The template's limits narrowed by those `flag` is given, or why it would be left nowhere to
/// run.
fn narrowed(template: &Limits, given: &Limits, flag: &str) -> Result<Limits, Error> {
    given.rows()?;
    template
        .narrowed(given)
        .map_err(|emptied| Error::Conflict(emptied.refusal(flag)))
}

/// A flag to create: its name and, when given, its description.
pub(super) struct Creating {
    pub name: String,
    pub description: Option<String>,
}

/// Creates `flag`, with what the template `from` gives when there is one, in one transaction,
/// and answers the flag as it then is. `description` takes the place of the template's, and
/// `given` limits narrow the template's (IOF-368 to IOF-370). Each of `values` takes the place
/// of the template's value of that field, and `None` leaves the flag without one (IOF-225).
pub(super) async fn create_flag(
    api: &Api,
    caller: &Caller,
    flag: &str,
    description: Option<String>,
    from: Option<&str>,
    given: Option<&Limits>,
    values: Option<&Given>,
) -> Answer {
    let flags = [Creating {
        name: flag.to_owned(),
        description,
    }];
    let mut created = create_flags(api, caller, &flags, from, given, values).await?;
    let created = created.pop().unwrap_or_default();
    // A flag given anything beyond a name and description is answered as listed.
    let created = if from.is_some() || given.is_some() || values.is_some() {
        created
    } else {
        json!({"name": created["name"], "description": created["description"],
            "created_at": created["created_at"]})
    };
    Ok((StatusCode::CREATED, Json(created)).into_response())
}

/// The field values a request gives a new flag, with `None` for a field it is to have no
/// value of.
type Given = BTreeMap<String, Option<String>>;

/// The values a new flag has: those `given` over a template's `from`, each of them one its
/// field takes.
async fn values_over(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    from: &Values,
    given: Option<&Given>,
) -> Result<Values, Error> {
    let mut values = from.clone();
    for (name, value) in given.into_iter().flatten() {
        fields::defined(transaction, project, Target::Flag, name).await?;
        match value {
            Some(value) => values.insert(name.clone(), value.clone()),
            None => values.remove(name),
        };
    }
    fields::fitting(transaction, project, Target::Flag, &values).await?;
    Ok(values)
}

/// Creates every one of `flags` as `create_flag` creates one, all in one transaction that a
/// refusal of any leaves undone (IOF-374), and answers each as listed, in the order given.
/// The decision hooks are asked once, about every flag a template turns on.
pub(super) async fn create_flags(
    api: &Api,
    caller: &Caller,
    flags: &[Creating],
    from: Option<&str>,
    given: Option<&Limits>,
    values: Option<&Given>,
) -> Result<Vec<Value>, Error> {
    const NEEDS: Needs<'static> = Needs {
        permissions: &[Permission::FlagsCreate],
        device: None,
        flag: None,
    };
    let mut transaction = api.begin().await?;
    let mut caller = caller.clone();
    let mut template = Template::default();
    let mut limits = given.cloned().unwrap_or_default();
    limits.rows()?;
    if from.is_none() && required(&mut transaction, &caller.project).await? {
        return Err(needs_one());
    }
    if let Some(from) = from {
        (template, _) = read(&mut transaction, &caller.project, from).await?;
        let mut asking = Vec::new();
        for flag in flags {
            may_use(&mut transaction, &caller, &flag.name, from, &template).await?;
            asking.extend(proposed(&flag.name, from, &template));
        }
        // The same for every flag, so a refusal names the first.
        let first = flags.first().map_or(from, |flag| flag.name.as_str());
        limits = narrowed(&template.limits, &limits, first)?;
        // Values that can't be set are refused before any hook is asked, as limits are.
        values_over(&mut transaction, &caller.project, &template.fields, values).await?;
        (transaction, caller) = api.decided(transaction, &caller, NEEDS, asking).await?;
        // The hooks were asked about the template as it was.
        match read(&mut transaction, &caller.project, from).await {
            Ok((now, _)) if now == template => {}
            Ok(_) | Err(Error::NotFound(_)) => {
                return Err(Error::Conflict(format!(
                    "the flag template \"{from}\" changed while the decision hooks were \
                     deciding; try again"
                )));
            }
            Err(error) => return Err(error),
        }
        for flag in flags {
            may_use(&mut transaction, &caller, &flag.name, from, &template).await?;
        }
    }
    let caller = &caller;

    let now = (api.clock)();
    let project = caller.project.clone();
    let fields = values_over(&mut transaction, &project, &template.fields, values).await?;
    let mut created = Vec::with_capacity(flags.len());
    for Creating {
        name: flag,
        description,
    } in flags
    {
        let description = description
            .clone()
            .unwrap_or_else(|| template.description.clone());
        super::distinct_identifier(&mut transaction, &project, flag).await?;
        write_flag(&mut transaction, caller, flag, &description, now).await?;
        if let Some(from) = from {
            sqlx::query("UPDATE flags SET template = $1 WHERE project = $2 AND name = $3")
                .bind(from)
                .bind(&project)
                .bind(flag)
                .execute(&mut *transaction)
                .await?;
        }
        write_limits(&mut transaction, &project, flag, &limits).await?;
        for owner in &template.owners {
            teams::add_owner(&mut transaction, &project, flag, *owner)
                .await
                .map_err(super::ownership::team_error)?;
        }
        fields::write_flag_values(&mut transaction, &project, flag, &fields).await?;
        // A copy, whether or not each plugin is on: creating a flag never waits on one.
        attachments::write(&mut transaction, &project, flag, &template.attachments).await?;
        for (scope, group, value) in template.settings.targets() {
            let target = (scope, group);
            write_setting(&mut transaction, &project, flag, target, Some(value)).await?;
        }
        let mut detail = match from {
            Some(from) => {
                let mut detail = json!(template);
                detail["template"] = json!(from);
                detail
            }
            None => json!({}),
        };
        if from.is_some() || given.is_some() {
            detail["limits"] = json!(limits);
        }
        if from.is_some() || values.is_some() {
            detail["fields"] = json!(fields);
        }
        detail["name"] = json!(flag);
        detail["description"] = json!(description);
        detail["created_at"] = json!(now);
        api.log(&mut transaction, caller, "create_flag", detail)
            .await?;
        let listed = listed(&mut transaction, caller, &Page::one(flag)).await?;
        created.push(json!(listed.into_iter().next()));
    }
    transaction.commit().await?;
    Ok(created)
}
