//! The routes for webhook endpoints and their deliveries (IOF-216, IOF-220). Each needs
//! the admin role in the project, not limited to groups (IOF-240). See "Operator API" in
//! `design/webhooks/v1.md`.

use axum::extract::rejection::PathRejection;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

use super::{Answer, Api, Body, Error, allowed, no_content};
use crate::keys::Caller;
use crate::roles;
use crate::webhooks::{self, Registration};

pub(super) fn routes() -> Router<Api> {
    Router::new()
        .route("/v1/webhooks", get(list).post(create))
        .route("/v1/webhooks/{id}", put(update).delete(remove))
        .route("/v1/webhooks/{id}/deliveries", get(deliveries))
}

fn webhook_error(error: webhooks::Error) -> Error {
    match error {
        webhooks::Error::BadUrl
        | webhooks::Error::HttpNotAllowed
        | webhooks::Error::Credentials
        | webhooks::Error::NoEvents
        | webhooks::Error::UnknownEvent(_) => Error::BadRequest(error.to_string()),
        webhooks::Error::Taken(_) => Error::Conflict(error.to_string()),
        webhooks::Error::NotFound(_) => Error::NotFound(error.to_string()),
        webhooks::Error::Database(message) => Error::Internal(message),
    }
}

fn manages(caller: &Caller) -> Result<(), Error> {
    allowed(roles::admin(caller))?;
    allowed(roles::unlimited(caller))
}

/// What may be registered, refused on a server that would send nothing.
fn registration(api: &Api) -> Result<Registration, Error> {
    api.webhooks.ok_or_else(|| {
        Error::Conflict(
            "webhooks are off on this server: its configuration has no [webhooks] table".to_owned(),
        )
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Endpoint {
    url: String,
    events: Vec<String>,
}

async fn list(State(api): State<Api>, Extension(caller): Extension<Caller>) -> Answer {
    manages(&caller)?;
    let mut connection = api.pool.acquire().await?;
    let listed = webhooks::list(&mut connection, &caller.project)
        .await
        .map_err(webhook_error)?;
    Ok(Json(json!({"webhooks": listed})).into_response())
}

async fn create(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    Body(endpoint): Body<Endpoint>,
) -> Answer {
    manages(&caller)?;
    let registration = registration(&api)?;
    let mut transaction = api.begin().await?;
    let created = webhooks::create(
        &mut transaction,
        &caller.project,
        &endpoint.url,
        &endpoint.events,
        registration,
        (api.clock)(),
    )
    .await
    .map_err(webhook_error)?;
    let detail = json!({
        "id": created.webhook.id,
        "url": webhooks::origin(&created.webhook.url),
        "events": created.webhook.events,
    });
    api.log(&mut transaction, &caller, "create_webhook", detail)
        .await?;
    transaction.commit().await?;
    Ok((StatusCode::CREATED, Json(created)).into_response())
}

async fn update(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    id: Result<Path<i64>, PathRejection>,
    Body(endpoint): Body<Endpoint>,
) -> Answer {
    let Path(id) = id?;
    manages(&caller)?;
    let registration = registration(&api)?;
    let mut transaction = api.begin().await?;
    let events = webhooks::update(
        &mut transaction,
        &caller.project,
        id,
        &endpoint.url,
        &endpoint.events,
        registration,
    )
    .await
    .map_err(webhook_error)?;
    let detail = json!({"id": id, "url": webhooks::origin(&endpoint.url), "events": events});
    api.log(&mut transaction, &caller, "set_webhook", detail)
        .await?;
    transaction.commit().await?;
    no_content()
}

/// Removing works with webhooks off too, so a queue nothing sends can be dropped.
async fn remove(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    id: Result<Path<i64>, PathRejection>,
) -> Answer {
    let Path(id) = id?;
    manages(&caller)?;
    let mut transaction = api.begin().await?;
    let url = webhooks::remove(&mut transaction, &caller.project, id)
        .await
        .map_err(webhook_error)?;
    let detail = json!({"id": id, "url": webhooks::origin(&url)});
    api.log(&mut transaction, &caller, "delete_webhook", detail)
        .await?;
    transaction.commit().await?;
    no_content()
}

async fn deliveries(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    id: Result<Path<i64>, PathRejection>,
) -> Answer {
    let Path(id) = id?;
    manages(&caller)?;
    let mut connection = api.pool.acquire().await?;
    let listed = webhooks::deliveries(&mut connection, &caller.project, id)
        .await
        .map_err(webhook_error)?;
    Ok(Json(json!({"deliveries": listed})).into_response())
}
