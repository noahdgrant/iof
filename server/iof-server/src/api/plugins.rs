//! The routes that manage plugins. A plugin is part of the install and not of one project,
//! so each route needs an install admin (IOF-198, IOF-199, IOF-239). See
//! `design/plugins/v1.md`.

use std::collections::BTreeMap;

use axum::extract::rejection::PathRejection;
use axum::extract::{DefaultBodyLimit, Extension, Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, put};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::Deserialize;
use serde_json::json;
use sqlx::{Sqlite, Transaction};

use super::{Answer, Api, Body, Error, allowed, no_content};
use crate::keys::Caller;
use crate::plugins::{self, Actor, Grant, Limits};
use crate::roles;

pub(super) fn routes() -> Router<Api> {
    Router::new()
        .route(
            "/v1/plugins",
            // A component is far larger than any other body, so only the server's own
            // `max_body_bytes` bounds it.
            get(list).post(install).layer(DefaultBodyLimit::disable()),
        )
        .route("/v1/plugins/{name}", get(show).delete(remove))
        .route("/v1/plugins/{name}/enabled", put(set_enabled))
        .route("/v1/plugins/{name}/grant", put(set_grant))
        .route("/v1/plugins/{name}/limits", put(set_limits))
        .route("/v1/plugins/{name}/settings", put(set_settings))
}

fn plugin_error(error: plugins::Error) -> Error {
    let sentence = error.to_string();
    match error {
        plugins::Error::NotFound(_) => Error::NotFound(sentence),
        plugins::Error::NameInUse(_) => Error::Conflict(sentence),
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
) -> Result<(String, Transaction<'static, Sqlite>), Error> {
    let Path(name) = name?;
    allowed(roles::install_admin(caller))?;
    Ok((name, api.begin().await?))
}

async fn list(State(api): State<Api>, Extension(caller): Extension<Caller>) -> Answer {
    allowed(roles::install_admin(&caller))?;
    let mut connection = api.pool.acquire().await?;
    let installed = plugins::list(&mut connection).await.map_err(plugin_error)?;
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
    let installed = plugins::show(&mut connection, &name)
        .await
        .map_err(plugin_error)?;
    Ok(Json(installed).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewPlugin {
    name: String,
    /// The component's bytes in base64.
    component: String,
    memory_bytes: u64,
    call_timeout_ms: u64,
}

async fn install(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    Body(asked): Body<NewPlugin>,
) -> Answer {
    allowed(roles::install_admin(&caller))?;
    let component = BASE64
        .decode(&asked.component)
        .map_err(|error| Error::BadRequest(format!("component is not base64: {error}")))?;
    let limits = Limits {
        memory_bytes: asked.memory_bytes,
        call_timeout_ms: asked.call_timeout_ms,
    };
    // No connection is held while the component is compiled and asked what it is.
    let inspected = api
        .plugins
        .inspect(component, limits)
        .await
        .map_err(plugin_error)?;
    let mut transaction = api.begin().await?;
    let installed = plugins::install(
        &mut transaction,
        actor(&caller),
        &asked.name,
        &inspected,
        limits,
        (api.clock)(),
    )
    .await
    .map_err(plugin_error)?;
    transaction.commit().await?;
    Ok((StatusCode::CREATED, Json(installed)).into_response())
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
    Body(limits): Body<Limits>,
) -> Answer {
    let (name, mut transaction) = managing(&api, &caller, name).await?;
    plugins::set_limits(
        &mut transaction,
        actor(&caller),
        &name,
        limits,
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
