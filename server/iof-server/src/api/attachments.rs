//! The data plugins attach to flags and flag templates (IOF-403). A plugin declares each
//! attachment in its description, with a schema; the server keeps each value as it was
//! given, after the schema and the plugin's own check take it, and learns nothing of what it
//! means. See design/plugins.md, "Attachments".

use axum::extract::rejection::PathRejection;
use axum::extract::{Extension, Path, State};
use axum::response::IntoResponse;
use axum::routing::{get, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{AnyConnection, Transaction};

use super::{Answer, Api, Body, Error, allowed, may_own, no_content, unlimited};
use crate::keys::Caller;
use crate::plugins::{self, Installed, State as PluginState};
use crate::roles::{self, Permission};

pub(super) fn routes() -> Router<Api> {
    Router::new()
        .route("/v1/plugin-attachments", get(list_declared))
        .route(
            "/v1/flags/{name}/attachments/{plugin}/{attachment}",
            put(set).delete(remove),
        )
}

/// One plugin's attachment of a flag or a template, as it is stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Attachment {
    pub plugin: String,
    pub name: String,
    pub value: Value,
}

/// What an attachment is set on, as the plugin's check is told.
#[derive(Debug, Clone, Copy)]
pub(super) enum On<'a> {
    Flag(&'a str),
    Template(&'a str),
}

/// Whether `plugin` is on in the project: installed, on, not failed and granted it. An
/// attachment of a plugin that is not is kept, and shown as from a plugin that is off.
fn on_here(plugin: &Installed, project: &str) -> bool {
    plugin.state == PluginState::Running && plugin.grant.projects.iter().any(|p| p == project)
}

/// The installed plugins, none of whose components are read.
async fn installed(connection: &mut AnyConnection) -> Result<Vec<Installed>, Error> {
    plugins::list(connection)
        .await
        .map_err(|error| Error::Internal(error.to_string()))
}

/// Each attachment as it is shown: with the title its plugin declares, or null when it
/// declares it no more, and whether its plugin is on in the project.
pub(super) async fn shown(
    connection: &mut AnyConnection,
    project: &str,
    attachments: &[Attachment],
) -> Result<Vec<Value>, Error> {
    if attachments.is_empty() {
        return Ok(Vec::new());
    }
    let installed = installed(connection).await?;
    Ok(attachments
        .iter()
        .map(|attachment| {
            let plugin = installed.iter().find(|p| p.name == attachment.plugin);
            let title = plugin
                .and_then(|p| p.attachments.iter().find(|a| a.name() == attachment.name))
                .map(|declared| declared.title().to_owned());
            json!({
                "plugin": attachment.plugin,
                "name": attachment.name,
                "value": attachment.value,
                "title": title,
                "plugin_on": plugin.is_some_and(|plugin| on_here(plugin, project)),
            })
        })
        .collect())
}

/// Refuses a value of `plugin`'s attachment `name` that its schema or its plugin does not
/// take (IOF-403). The plugin must be installed and granted the project, and declare the
/// attachment. A plugin that is off or has failed is not asked, so what it has set stays as
/// it is. Call it with no transaction open: the plugin may read the database while it checks.
pub(super) async fn checked(
    api: &Api,
    project: &str,
    attachment: &Attachment,
    on: On<'_>,
) -> Result<(), Error> {
    let Attachment {
        plugin: name,
        name: attachment_name,
        value,
    } = attachment;
    let plugin = {
        let mut connection = api.pool.acquire().await?;
        plugins::show(&mut connection, name).await.ok()
    };
    let declared = plugin
        .as_ref()
        .filter(|plugin| plugin.grant.projects.iter().any(|p| p == project))
        .and_then(|plugin| {
            plugin
                .attachments
                .iter()
                .find(|declared| declared.name() == attachment_name)
        });
    let (Some(plugin), Some(declared)) = (plugin.as_ref(), declared) else {
        return Err(Error::NotFound(format!(
            "no plugin \"{name}\" granted this project has the attachment \"{attachment_name}\""
        )));
    };
    schema_taken(declared.schema(), attachment)?;
    if !on_here(plugin, project) {
        return Ok(());
    }
    let (flag, template) = match on {
        On::Flag(flag) => (Some(flag), None),
        On::Template(template) => (None, Some(template)),
    };
    let request = json!({
        "attachment": attachment_name,
        "project": project,
        "flag": flag,
        "template": template,
        "value": value,
    });
    match api
        .plugins
        .check_attachment(plugin.id, request.to_string())
        .await
        .map_err(Error::Conflict)?
    {
        None | Some(Ok(())) => Ok(()),
        Some(Err(reason)) => Err(Error::BadRequest(format!(
            "the plugin \"{name}\" refuses the attachment \"{attachment_name}\": {reason}"
        ))),
    }
}

/// Refuses an attachment a template or an import keeps unchanged only where its schema, if
/// its plugin still declares it, does not take it. Its plugin need not be granted the
/// project, nor on, nor asked: what was taken before is kept as it is (IOF-403).
pub(super) async fn kept(
    connection: &mut AnyConnection,
    attachment: &Attachment,
) -> Result<(), Error> {
    let plugin = plugins::show(connection, &attachment.plugin).await.ok();
    let Some(declared) = plugin.as_ref().and_then(|plugin| {
        plugin
            .attachments
            .iter()
            .find(|declared| declared.name() == attachment.name)
    }) else {
        return Ok(());
    };
    schema_taken(declared.schema(), attachment)
}

/// Refuses a value its declared schema does not take.
fn schema_taken(schema: &Value, attachment: &Attachment) -> Result<(), Error> {
    iof_plugin_actions::schema::matches(schema, &attachment.value, "").map_err(|why| {
        Error::BadRequest(format!(
            "the attachment \"{}\" of the plugin \"{}\" is refused: {why}",
            attachment.name, attachment.plugin
        ))
    })
}

/// Refuses two attachments of one plugin and name in one list.
pub(super) fn distinct(attachments: &[Attachment]) -> Result<(), Error> {
    let mut seen = std::collections::BTreeSet::new();
    for Attachment { plugin, name, .. } in attachments {
        if !seen.insert((plugin, name)) {
            return Err(Error::BadRequest(format!(
                "the attachment \"{name}\" of the plugin \"{plugin}\" is given twice"
            )));
        }
    }
    Ok(())
}

/// The attachments of each flag of `project`, by flag, in the order of plugin and name.
pub(super) async fn of_flags(
    connection: &mut AnyConnection,
    project: &str,
) -> Result<std::collections::BTreeMap<String, Vec<Attachment>>, Error> {
    let rows: Vec<(String, String, String, String)> = sqlx::query_as(
        "SELECT flag, plugin, name, value FROM flag_attachments WHERE project = $1 \
         ORDER BY flag, plugin, name",
    )
    .bind(project)
    .fetch_all(connection)
    .await?;
    let mut by_flag: std::collections::BTreeMap<String, Vec<Attachment>> =
        std::collections::BTreeMap::new();
    for (flag, plugin, name, value) in rows {
        let value = serde_json::from_str(&value)
            .map_err(|error| Error::Internal(format!("cannot read an attachment: {error}")))?;
        by_flag.entry(flag).or_default().push(Attachment {
            plugin,
            name,
            value,
        });
    }
    Ok(by_flag)
}

/// The attachments of the flags of `project` that `flags` names, by flag, in the order of
/// plugin and name. Only those flags' rows are read.
pub(super) async fn of_named(
    connection: &mut AnyConnection,
    project: &str,
    flags: &[&str],
) -> Result<std::collections::BTreeMap<String, Vec<Attachment>>, Error> {
    let mut by_flag: std::collections::BTreeMap<String, Vec<Attachment>> =
        std::collections::BTreeMap::new();
    for chunk in flags.chunks(500) {
        let marks: Vec<String> = (0..chunk.len()).map(|at| format!("${}", at + 2)).collect();
        let sql = format!(
            "SELECT flag, plugin, name, value FROM flag_attachments WHERE project = $1 \
             AND flag IN ({}) ORDER BY flag, plugin, name",
            marks.join(", ")
        );
        let mut query = sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(project);
        for flag in chunk {
            query = query.bind(*flag);
        }
        let rows: Vec<(String, String, String, String)> = query.fetch_all(&mut *connection).await?;
        for (flag, plugin, name, value) in rows {
            let value = serde_json::from_str(&value)
                .map_err(|error| Error::Internal(format!("cannot read an attachment: {error}")))?;
            by_flag.entry(flag).or_default().push(Attachment {
                plugin,
                name,
                value,
            });
        }
    }
    Ok(by_flag)
}

/// The attachments of one flag.
pub(super) async fn of_flag(
    connection: &mut AnyConnection,
    project: &str,
    flag: &str,
) -> Result<Vec<Attachment>, Error> {
    let mut one = of_named(connection, project, &[flag]).await?;
    Ok(one.remove(flag).unwrap_or_default())
}

/// Stores `attachments` on `flag`, which has none of them yet, as a flag made from a
/// template is given its template's.
pub(super) async fn write(
    transaction: &mut Transaction<'static, sqlx::Any>,
    project: &str,
    flag: &str,
    attachments: &[Attachment],
) -> Result<(), Error> {
    for Attachment {
        plugin,
        name,
        value,
    } in attachments
    {
        sqlx::query(
            "INSERT INTO flag_attachments (project, flag, plugin, name, value) \
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(project)
        .bind(flag)
        .bind(plugin)
        .bind(name)
        .bind(value.to_string())
        .execute(&mut **transaction)
        .await?;
    }
    Ok(())
}

/// Stores `attachment` on `flag`, in place of the value it had of it, if any.
pub(super) async fn replace(
    transaction: &mut Transaction<'static, sqlx::Any>,
    project: &str,
    flag: &str,
    attachment: &Attachment,
) -> Result<(), Error> {
    sqlx::query(
        "DELETE FROM flag_attachments WHERE project = $1 AND flag = $2 AND plugin = $3 \
         AND name = $4",
    )
    .bind(project)
    .bind(flag)
    .bind(&attachment.plugin)
    .bind(&attachment.name)
    .execute(&mut **transaction)
    .await?;
    write(transaction, project, flag, std::slice::from_ref(attachment)).await
}

/// Each attachment the plugins on in the project declare, with its plugin, title and schema,
/// from which the web UI, `iof` and the MCP server offer it, and the attachments of plugins
/// granted the project that are off or have failed, as `plugin_on: false`. Any operator of
/// the project may read it.
async fn list_declared(State(api): State<Api>, Extension(caller): Extension<Caller>) -> Answer {
    allowed(roles::any(&caller))?;
    let mut connection = api.pool.acquire().await?;
    let installed = installed(&mut connection).await?;
    let declared: Vec<Value> = installed
        .iter()
        .filter(|plugin| plugin.grant.projects.contains(&caller.project))
        .flat_map(|plugin| {
            let on = on_here(plugin, &caller.project);
            plugin.attachments.iter().map(move |attachment| {
                json!({
                    "plugin": plugin.name,
                    "name": attachment.name(),
                    "title": attachment.title(),
                    "schema": attachment.schema(),
                    "plugin_on": on,
                })
            })
        })
        .collect();
    Ok(Json(json!({"attachments": declared})).into_response())
}

/// Refuses a caller that may not set the flag's attachments: those who may set its field
/// values, `flags.create` not limited to groups, on owned flags only for a caller limited to
/// its own.
async fn may_attach(api: &Api, caller: &Caller, flag: &str) -> Result<(), Error> {
    unlimited(caller, Permission::FlagsCreate)?;
    let mut transaction = api.begin().await?;
    may_own(&mut transaction, caller, flag).await
}

type AttachmentPath = Path<(String, String, String)>;

/// Sets one attachment of a flag, after its schema and its plugin take it.
async fn set(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    path: Result<AttachmentPath, PathRejection>,
    Body(value): Body<Value>,
) -> Answer {
    let Path((flag, plugin, name)) = path?;
    may_attach(&api, &caller, &flag).await?;
    let attachment = Attachment {
        plugin,
        name,
        value,
    };
    checked(&api, &caller.project, &attachment, On::Flag(&flag)).await?;
    let mut transaction = api.begin().await?;
    may_own(&mut transaction, &caller, &flag).await?;
    replace(&mut transaction, &caller.project, &flag, &attachment).await?;
    let detail = json!({"flag": flag, "plugin": attachment.plugin,
                        "attachment": attachment.name, "value": attachment.value});
    api.log(&mut transaction, &caller, "set_flag_attachment", detail)
        .await?;
    transaction.commit().await?;
    no_content()
}

/// Takes one attachment off a flag, whether or not its plugin is on.
async fn remove(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    path: Result<AttachmentPath, PathRejection>,
) -> Answer {
    let Path((flag, plugin, name)) = path?;
    unlimited(&caller, Permission::FlagsCreate)?;
    let mut transaction = api.begin().await?;
    may_own(&mut transaction, &caller, &flag).await?;
    let removed = sqlx::query(
        "DELETE FROM flag_attachments WHERE project = $1 AND flag = $2 AND plugin = $3 \
         AND name = $4",
    )
    .bind(&caller.project)
    .bind(&flag)
    .bind(&plugin)
    .bind(&name)
    .execute(&mut *transaction)
    .await?;
    if removed.rows_affected() == 0 {
        return Err(Error::NotFound(format!(
            "the flag \"{flag}\" has no attachment \"{name}\" of the plugin \"{plugin}\""
        )));
    }
    let detail = json!({"flag": flag, "plugin": plugin, "attachment": name, "value": null});
    api.log(&mut transaction, &caller, "remove_flag_attachment", detail)
        .await?;
    transaction.commit().await?;
    no_content()
}
