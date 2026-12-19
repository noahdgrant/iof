//! The routes that manage plugins. A plugin is part of the install and not of one project,
//! so each route needs an install admin (IOF-198, IOF-199, IOF-239). See
//! `design/plugins.md`.

use std::collections::BTreeMap;

use axum::extract::rejection::PathRejection;
use axum::extract::{DefaultBodyLimit, Extension, Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{Any, AnyConnection, Transaction};

use super::hooks::{Needs, Reach};
use super::lifecycle::Takes;
use super::{Answer, Api, Body, Error, allowed, group_exists, may_own, no_content};
use crate::keys::Caller;
use crate::plugins::publishers::{self, Entry};
use crate::plugins::{
    self, Access, Actor, Grant, Installed, Offered, Overrides, State as PluginState,
};
use crate::roles::{self, Permission};

pub(super) fn routes() -> Router<Api> {
    Router::new()
        .route(
            "/v1/plugins",
            // A component is far larger than any other body, so only the server's own
            // `max_body_bytes` bounds it.
            get(list).post(install).layer(DefaultBodyLimit::disable()),
        )
        .route("/v1/plugins/{name}", get(show).delete(remove))
        .route("/v1/plugins/{name}/upgrade", post(upgrade))
        .route("/v1/plugins/{name}/enabled", put(set_enabled))
        .route("/v1/plugins/{name}/grant", put(set_grant))
        .route("/v1/plugins/{name}/limits", put(set_limits))
        .route("/v1/plugins/{name}/settings", put(set_settings))
        .route("/v1/plugins/{name}/actions/{action}", post(act))
        .route("/v1/plugin-actions", get(list_actions))
        .route("/v1/publishers", get(list_publishers).post(add_publisher))
        .route("/v1/publishers/{name}", delete(remove_publisher))
}

fn plugin_error(error: plugins::Error) -> Error {
    let sentence = error.to_string();
    match error {
        plugins::Error::NotFound(_) | plugins::Error::NoPublisher(_) => Error::NotFound(sentence),
        plugins::Error::NameInUse { .. } | plugins::Error::PublisherInUse(_) => {
            Error::Conflict(sentence)
        }
        plugins::Error::Database(message) => Error::Internal(message),
        _ => Error::BadRequest(sentence),
    }
}

fn actor(caller: &Caller) -> Actor<'_> {
    Actor {
        name: &caller.name,
        kind: caller.holder.as_str(),
        id: caller.id,
    }
}

/// The name of the path, once the caller is seen to manage the install, and a transaction.
async fn managing(
    api: &Api,
    caller: &Caller,
    name: Result<Path<String>, PathRejection>,
) -> Result<(String, Transaction<'static, Any>), Error> {
    let Path(name) = name?;
    allowed(roles::install_admin(caller))?;
    Ok((name, api.begin().await?))
}

async fn list(State(api): State<Api>, Extension(caller): Extension<Caller>) -> Answer {
    allowed(roles::install_admin(&caller))?;
    let mut connection = api.pool.acquire().await?;
    let mut installed = plugins::list(&mut connection).await.map_err(plugin_error)?;
    signers(&api, &mut connection, &mut installed).await?;
    Ok(Json(json!({"plugins": installed})).into_response())
}

async fn show(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
) -> Answer {
    let Path(name) = name?;
    allowed(roles::install_admin(&caller))?;
    let mut connection = api.pool.acquire().await?;
    let mut installed = plugins::show(&mut connection, &name)
        .await
        .map_err(plugin_error)?;
    signers(&api, &mut connection, std::slice::from_mut(&mut installed)).await?;
    Ok(Json(installed).into_response())
}

async fn signers(
    api: &Api,
    connection: &mut AnyConnection,
    installed: &mut [Installed],
) -> Result<(), Error> {
    plugins::name_signers(connection, api.plugins.sources(), installed)
        .await
        .map_err(plugin_error)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewPlugin {
    /// What to install it under, in place of the name the plugin declares.
    #[serde(default)]
    name: Option<String>,
    /// The component's bytes in base64; this or `source`.
    #[serde(default)]
    component: Option<String>,
    /// The `https` URL or `github:` release to download it from.
    #[serde(default)]
    source: Option<String>,
    /// The `.minisig` file of `component`.
    #[serde(default)]
    signature: Option<String>,
    /// Holds the component to this one.
    #[serde(default)]
    sha256: Option<String>,
    /// In place of what the plugin declares it needs.
    #[serde(default)]
    memory_bytes: Option<u64>,
    #[serde(default)]
    call_timeout_ms: Option<u64>,
}

async fn install(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    Body(asked): Body<NewPlugin>,
) -> Answer {
    allowed(roles::install_admin(&caller))?;
    let offered = match (asked.component, asked.source) {
        (Some(component), None) => Offered::File {
            component: BASE64
                .decode(&component)
                .map_err(|error| Error::BadRequest(format!("component is not base64: {error}")))?,
            signature: asked.signature,
        },
        (None, Some(url)) if asked.signature.is_none() => Offered::Source(url),
        (None, Some(_)) => {
            return Err(Error::BadRequest(
                "a source's signature is the .minisig file beside it: leave out \"signature\""
                    .to_owned(),
            ));
        }
        _ => {
            return Err(Error::BadRequest(
                "give \"component\" or \"source\", one of the two".to_owned(),
            ));
        }
    };
    // No connection is held while the component is downloaded, compiled and asked what it
    // is.
    let inspected = api
        .plugins
        .take(
            offered,
            asked.sha256.as_deref(),
            Overrides {
                memory_bytes: asked.memory_bytes,
                call_timeout_ms: asked.call_timeout_ms,
            },
        )
        .await
        .map_err(plugin_error)?;
    let mut transaction = api.begin().await?;
    let mut installed = plugins::install(
        &mut transaction,
        actor(&caller),
        asked.name.as_deref().unwrap_or(inspected.declared_name()),
        &inspected,
        (api.clock)(),
    )
    .await
    .map_err(plugin_error)?;
    signers(&api, &mut transaction, std::slice::from_mut(&mut installed)).await?;
    transaction.commit().await?;
    Ok((StatusCode::CREATED, Json(installed)).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewVersion {
    /// The fingerprint of another trusted publisher, which the new version may be signed by.
    #[serde(default)]
    publisher: Option<String>,
}

async fn upgrade(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
    Body(asked): Body<NewVersion>,
) -> Answer {
    let Path(name) = name?;
    allowed(roles::install_admin(&caller))?;
    // No connection is held while the new version is downloaded and checked.
    let update = api
        .plugins
        .fetch_update(&name, asked.publisher.as_deref())
        .await
        .map_err(plugin_error)?;
    let mut transaction = api.begin().await?;
    plugins::update(
        &mut transaction,
        actor(&caller),
        &name,
        &update,
        api.hooks.request_timeout,
        (api.clock)(),
    )
    .await
    .map_err(plugin_error)?;
    let mut installed = plugins::show(&mut transaction, &name)
        .await
        .map_err(plugin_error)?;
    signers(&api, &mut transaction, std::slice::from_mut(&mut installed)).await?;
    transaction.commit().await?;
    Ok(Json(installed).into_response())
}

async fn list_publishers(State(api): State<Api>, Extension(caller): Extension<Caller>) -> Answer {
    allowed(roles::install_admin(&caller))?;
    let mut connection = api.pool.acquire().await?;
    let listed = publishers::list(&mut connection, api.plugins.sources())
        .await
        .map_err(plugin_error)?;
    Ok(Json(json!({"publishers": listed})).into_response())
}

async fn add_publisher(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    Body(entry): Body<Entry>,
) -> Answer {
    allowed(roles::install_admin(&caller))?;
    let mut transaction = api.begin().await?;
    let added = publishers::add(
        &mut transaction,
        api.plugins.sources(),
        actor(&caller),
        &entry,
        (api.clock)(),
    )
    .await
    .map_err(plugin_error)?;
    transaction.commit().await?;
    Ok((StatusCode::CREATED, Json(added)).into_response())
}

async fn remove_publisher(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
) -> Answer {
    let (name, mut transaction) = managing(&api, &caller, name).await?;
    let signed = publishers::remove(
        &mut transaction,
        api.plugins.sources(),
        actor(&caller),
        &name,
        (api.clock)(),
    )
    .await
    .map_err(plugin_error)?;
    transaction.commit().await?;
    Ok(Json(json!({"plugins": signed})).into_response())
}

async fn remove(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
) -> Answer {
    let (name, mut transaction) = managing(&api, &caller, name).await?;
    plugins::remove(&mut transaction, actor(&caller), &name, (api.clock)())
        .await
        .map_err(plugin_error)?;
    transaction.commit().await?;
    no_content()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Enabled {
    enabled: bool,
}

async fn set_enabled(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
    Body(asked): Body<Enabled>,
) -> Answer {
    let (name, mut transaction) = managing(&api, &caller, name).await?;
    plugins::set_enabled(
        &mut transaction,
        actor(&caller),
        &name,
        asked.enabled,
        api.hooks.request_timeout,
        (api.clock)(),
    )
    .await
    .map_err(plugin_error)?;
    transaction.commit().await?;
    no_content()
}

async fn set_grant(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
    Body(grant): Body<Grant>,
) -> Answer {
    let (name, mut transaction) = managing(&api, &caller, name).await?;
    plugins::set_grant(
        &mut transaction,
        actor(&caller),
        &name,
        grant,
        api.hooks.request_timeout,
        (api.clock)(),
    )
    .await
    .map_err(plugin_error)?;
    transaction.commit().await?;
    no_content()
}

async fn set_limits(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
    Body(overrides): Body<Overrides>,
) -> Answer {
    let (name, mut transaction) = managing(&api, &caller, name).await?;
    plugins::set_limits(
        &mut transaction,
        actor(&caller),
        &name,
        overrides,
        api.hooks.request_timeout,
        (api.clock)(),
    )
    .await
    .map_err(plugin_error)?;
    transaction.commit().await?;
    no_content()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    settings: BTreeMap<String, String>,
}

async fn set_settings(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
    Body(asked): Body<Settings>,
) -> Answer {
    let (name, mut transaction) = managing(&api, &caller, name).await?;
    plugins::set_settings(
        &mut transaction,
        actor(&caller),
        &name,
        &asked.settings,
        (api.clock)(),
    )
    .await
    .map_err(plugin_error)?;
    transaction.commit().await?;
    no_content()
}

/// Each action of each plugin that is on in the project and has not failed, with what it
/// takes, where it is offered and what it answers, from which the web UI, `iof` and the MCP
/// server offer it (IOF-393). Any operator of the project may read it; calling an action
/// needs what it says it needs.
async fn list_actions(State(api): State<Api>, Extension(caller): Extension<Caller>) -> Answer {
    allowed(roles::any(&caller))?;
    let mut connection = api.pool.acquire().await?;
    let installed = plugins::list(&mut connection).await.map_err(plugin_error)?;
    let actions: Vec<Value> = installed
        .into_iter()
        .filter(|plugin| {
            plugin.state == PluginState::Running && plugin.grant.projects.contains(&caller.project)
        })
        .flat_map(|plugin| {
            let name = plugin.name;
            plugin.actions.into_iter().map(move |action| {
                let mut listed = json!(action);
                listed["plugin"] = json!(name);
                listed
            })
        })
        .collect();
    Ok(Json(json!({"actions": actions})).into_response())
}

/// Calls an action of a plugin for an operator of the project, who needs what the action
/// says it needs (IOF-236). Unlike the routes above it is not for install admins alone, and
/// it reads the project header.
async fn act(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    path: Result<Path<(String, String)>, PathRejection>,
    Body(body): Body<Value>,
) -> Answer {
    let Path((name, action)) = path?;
    let mut transaction = api.begin().await?;
    let plugin = plugins::show(&mut transaction, &name)
        .await
        .map_err(plugin_error)?;
    let on_here = plugin.enabled && plugin.grant.projects.contains(&caller.project);
    let described = plugin
        .actions
        .iter()
        .find(|described| described.name() == action);
    let Some(described) = on_here.then_some(described).flatten() else {
        return Err(Error::NotFound(format!(
            "no plugin \"{name}\" that is on in this project has the action \"{action}\""
        )));
    };
    if plugin.state == PluginState::Failed {
        return Err(Error::Conflict(format!(
            "the plugin \"{name}\" has failed: {}",
            plugin
                .failure
                .as_ref()
                .map_or("", |failure| failure.reason.as_str())
        )));
    }
    // Before the plugin sees it, and before the access it needs is read from it (IOF-394).
    iof_plugin_actions::schema::matches(described.input(), &body, "").map_err(Error::BadRequest)?;
    let target = match described.needs() {
        Access::Reading => {
            allowed(roles::permission(&caller, Permission::DevicesRead))?;
            None
        }
        // What the action says decides which devices a group holds, so it reaches them all.
        Access::ManagingGroups => {
            allowed(roles::permission(&caller, Permission::GroupsManage))?;
            allowed(roles::unlimited(&caller))?;
            None
        }
        // With no flag named, the action is about every flag at all devices, such as a
        // plugin's schedule templates for them: it needs setting any flag at all devices.
        Access::SettingAFlag if matches!(body.get("flag"), None | Some(Value::Null)) => {
            if body.get("group").is_some_and(|group| !group.is_null()) {
                return Err(Error::BadRequest(
                    "a \"group\" is for a \"flag\", and this names none".to_owned(),
                ));
            }
            let needs = Needs {
                permissions: &[Permission::FlagsSetAll],
                reach: Reach::Unlimited,
                flag: None,
            };
            needs.access(&mut transaction, &caller).await?;
            if caller.own_flags {
                return Err(Error::Forbidden(
                    "this action reaches every flag, and you may change only the flags you own"
                        .to_owned(),
                ));
            }
            Some(json!({"plugin": name, "action": action, "flag": null, "group": null}))
        }
        Access::SettingAFlag => {
            let flag = body
                .get("flag")
                .and_then(Value::as_str)
                .ok_or_else(|| Error::BadRequest("\"flag\" is a flag's name".to_owned()))?;
            let group = match body.get("group") {
                None | Some(Value::Null) => None,
                Some(Value::String(group)) => Some(group.as_str()),
                Some(_) => {
                    return Err(Error::BadRequest("\"group\" is a group's name".to_owned()));
                }
            };
            let needs = match group {
                Some(group) => Needs::of_flag(
                    &[Permission::FlagsSet],
                    Reach::Group(group),
                    flag,
                    Takes::Any,
                ),
                None => Needs::of_flag(
                    &[Permission::FlagsSetAll],
                    Reach::Unlimited,
                    flag,
                    Takes::Any,
                ),
            };
            needs.access(&mut transaction, &caller).await?;
            may_own(&mut transaction, &caller, flag).await?;
            if let Some(group) = group {
                group_exists(&mut transaction, &caller.project, group).await?;
            }
            Some(json!({"plugin": name, "action": action, "flag": flag, "group": group}))
        }
    };
    drop(transaction);
    let request = json!({
        "action": action,
        "plugin": name,
        "project": caller.project,
        "by": caller.name,
        "by_kind": caller.holder.as_str(),
        "groups": caller.groups,
        "body": body,
    });
    let answer = api
        .plugins
        .act(plugin.id, request.to_string(), described.changes())
        .await
        .map_err(Error::Conflict)?;
    let answer = answer.map_err(Error::BadRequest)?;
    if let Some(detail) = target {
        let mut transaction = api.begin().await?;
        api.log(&mut transaction, &caller, "plugin_action", detail)
            .await?;
        transaction.commit().await?;
    }
    Ok(Json(answer).into_response())
}
