//! The routes for flag owners and teams (IOF-176 to IOF-179). See "Each
//! route" in `design/roles.md`.

use axum::extract::rejection::PathRejection;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, put};
use axum::{Json, Router};
use serde::{Deserialize, Deserializer};
use serde_json::json;

use super::{Answer, Api, Body, Error, allowed, may_own, needs, no_content};
use crate::keys::Caller;
use crate::roles::{self, Permission};
use crate::teams::{self, Party};

pub(super) fn routes() -> Router<Api> {
    Router::new()
        .route(
            "/v1/flags/{name}/owners/{kind}/{id}",
            put(add_owner).delete(remove_owner),
        )
        .route("/v1/teams", get(list_teams).post(create_team))
        .route("/v1/teams/{id}", put(edit_team).delete(delete_team))
        .route("/v1/teams/{id}/members", put(set_members))
}

pub(super) fn team_error(error: teams::Error) -> Error {
    match error {
        teams::Error::EmptyName
        | teams::Error::EmptyProviderGroup
        | teams::Error::Connector(_)
        | teams::Error::TeamMember => Error::BadRequest(error.to_string()),
        teams::Error::NameInUse(_) | teams::Error::Owns { .. } => {
            Error::Conflict(error.to_string())
        }
        teams::Error::NotFound(_) | teams::Error::NotAnOwner { .. } => {
            Error::NotFound(error.to_string())
        }
        teams::Error::Database(message) => Error::Internal(message),
    }
}

// Flag owners: IOF-176, IOF-177.

type OwnerPath = Result<Path<(String, teams::Kind, i64)>, PathRejection>;

async fn add_owner(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    path: OwnerPath,
) -> Answer {
    let Path((flag, kind, id)) = path?;
    needs(&caller, Permission::FlagsOwners)?;
    let mut transaction = api.begin(&caller).await?;
    may_own(&mut transaction, &caller, &flag).await?;
    teams::add_owner(&mut transaction, &caller.project, &flag, Party { kind, id })
        .await
        .map_err(team_error)?;
    let name = teams::name(&mut transaction, Party { kind, id })
        .await
        .map_err(team_error)?;
    let detail = json!({"flag": flag, "kind": kind, "id": id, "name": name});
    api.log(&mut transaction, &caller, "add_owner", detail)
        .await?;
    transaction.commit().await?;
    no_content()
}

async fn remove_owner(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    path: OwnerPath,
) -> Answer {
    let Path((flag, kind, id)) = path?;
    needs(&caller, Permission::FlagsOwners)?;
    let mut transaction = api.begin(&caller).await?;
    may_own(&mut transaction, &caller, &flag).await?;
    teams::remove_owner(&mut transaction, &caller.project, &flag, Party { kind, id })
        .await
        .map_err(team_error)?;
    let name = teams::name(&mut transaction, Party { kind, id })
        .await
        .map_err(team_error)?;
    let detail = json!({"flag": flag, "kind": kind, "id": id, "name": name});
    api.log(&mut transaction, &caller, "remove_owner", detail)
        .await?;
    transaction.commit().await?;
    no_content()
}

// Teams: IOF-178, IOF-179.

async fn list_teams(State(api): State<Api>, Extension(caller): Extension<Caller>) -> Answer {
    allowed(roles::any(&caller))?;
    let mut connection = api.read().await?;
    let listed = teams::list(&mut connection, &caller.project)
        .await
        .map_err(team_error)?;
    Ok(Json(json!({"teams": listed})).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewTeam {
    name: String,
    #[serde(default)]
    provider_group: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TeamEdit {
    name: String,
    /// Left out keeps the link, `null` removes it.
    #[serde(default, deserialize_with = "present")]
    provider_group: Option<Option<String>>,
}

/// Tells a field given as `null` from one left out, which `default` makes `None`.
fn present<'de, D: Deserializer<'de>>(value: D) -> Result<Option<Option<String>>, D::Error> {
    Option::deserialize(value).map(Some)
}

async fn create_team(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    Body(team): Body<NewTeam>,
) -> Answer {
    needs(&caller, Permission::TeamsManage)?;
    let mut transaction = api.begin(&caller).await?;
    let id = teams::create(
        &mut transaction,
        &caller.project,
        &team.name,
        team.provider_group.as_deref(),
        (api.clock)(),
    )
    .await
    .map_err(team_error)?;
    let created = json!({
        "id": id, "name": team.name, "provider_group": team.provider_group, "members": [],
    });
    let detail = json!({"id": id, "name": team.name, "provider_group": team.provider_group});
    api.log(&mut transaction, &caller, "create_team", detail)
        .await?;
    transaction.commit().await?;
    Ok((StatusCode::CREATED, Json(created)).into_response())
}

async fn edit_team(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    id: Result<Path<i64>, PathRejection>,
    Body(team): Body<TeamEdit>,
) -> Answer {
    let Path(id) = id?;
    needs(&caller, Permission::TeamsManage)?;
    let mut transaction = api.begin(&caller).await?;
    let link = match &team.provider_group {
        None => teams::Link::Keep,
        Some(None) => teams::Link::Unlink,
        Some(Some(group)) => teams::Link::To(group),
    };
    let provider_group = teams::update(&mut transaction, &caller.project, id, &team.name, link)
        .await
        .map_err(team_error)?;
    let detail = json!({"id": id, "name": team.name, "provider_group": provider_group});
    api.log(&mut transaction, &caller, "edit_team", detail)
        .await?;
    transaction.commit().await?;
    no_content()
}

async fn delete_team(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    id: Result<Path<i64>, PathRejection>,
) -> Answer {
    let Path(id) = id?;
    needs(&caller, Permission::TeamsManage)?;
    let mut transaction = api.begin(&caller).await?;
    let name = teams::delete(&mut transaction, &caller.project, id)
        .await
        .map_err(team_error)?;
    let detail = json!({"id": id, "name": name});
    api.log(&mut transaction, &caller, "delete_team", detail)
        .await?;
    transaction.commit().await?;
    no_content()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Members {
    members: Vec<Party>,
}

/// Replaces the members added by hand.
async fn set_members(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    id: Result<Path<i64>, PathRejection>,
    Body(members): Body<Members>,
) -> Answer {
    let Path(id) = id?;
    needs(&caller, Permission::TeamsManage)?;
    let mut transaction = api.begin(&caller).await?;
    teams::set_members(&mut transaction, &caller.project, id, &members.members)
        .await
        .map_err(team_error)?;
    let team = Party {
        kind: teams::Kind::Team,
        id,
    };
    let name = teams::name(&mut transaction, team)
        .await
        .map_err(team_error)?;
    let detail = json!({"id": id, "name": name, "members": members.members});
    api.log(&mut transaction, &caller, "set_team_members", detail)
        .await?;
    transaction.commit().await?;
    no_content()
}
