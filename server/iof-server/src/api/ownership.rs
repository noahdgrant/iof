//! The routes for custom roles, flag owners and teams (IOF-171 to IOF-179). See "Each
//! route" in `design/roles.md`.

use axum::extract::rejection::PathRejection;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, put};
use axum::{Json, Router};
use serde::{Deserialize, Deserializer};
use serde_json::json;

use super::{Answer, Api, Body, Error, allowed, may_own, no_content, unlimited};
use crate::keys::Caller;
use crate::projects;
use crate::roles::{self, Permission, Role};
use crate::teams::{self, Party};

pub(super) fn routes() -> Router<Api> {
    Router::new()
        .route("/v1/roles", get(list_roles).post(create_role))
        .route("/v1/roles/{name}", put(set_role).delete(delete_role))
        .route(
            "/v1/flags/{name}/owners/{kind}/{id}",
            put(add_owner).delete(remove_owner),
        )
        .route("/v1/teams", get(list_teams).post(create_team))
        .route("/v1/teams/{id}", put(update_team).delete(delete_team))
        .route("/v1/teams/{id}/members", put(set_members))
}

fn role_error(error: roles::Error) -> Error {
    match error {
        roles::Error::EmptyName | roles::Error::ReservedName(_) => {
            Error::BadRequest(error.to_string())
        }
        roles::Error::NameInUse(_) | roles::Error::BuiltIn(_) | roles::Error::InUse { .. } => {
            Error::Conflict(error.to_string())
        }
        roles::Error::NotFound(_) => Error::NotFound(error.to_string()),
        roles::Error::Database(message) => Error::Internal(message),
    }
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

/// Refuses a caller without `permission` or with either limit: what it changes reaches
/// every device and every flag.
fn everywhere(caller: &Caller, permission: Permission) -> Result<(), Error> {
    unlimited(caller, permission)?;
    allowed(roles::every_flag(caller))
}

// Roles: IOF-171, IOF-172, IOF-175.

async fn list_roles(State(api): State<Api>, Extension(caller): Extension<Caller>) -> Answer {
    allowed(roles::any(&caller))?;
    let mut connection = api.pool.acquire().await?;
    let listed = roles::list(&mut connection, &caller.project)
        .await
        .map_err(role_error)?;
    Ok(Json(json!({"roles": listed})).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewRole {
    name: String,
    permissions: Vec<Permission>,
}

/// Refuses a caller that would put a permission it does not hold into a role.
fn puts(caller: &Caller, permissions: &[Permission]) -> Result<(), Error> {
    allowed(roles::holds(caller, permissions, "to put it in a role"))
}

async fn create_role(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    Body(role): Body<NewRole>,
) -> Answer {
    everywhere(&caller, Permission::RolesManage)?;
    puts(&caller, &role.permissions)?;
    let mut transaction = api.begin().await?;
    let created = roles::create(
        &mut transaction,
        &caller.project,
        &role.name,
        &role.permissions,
        (api.clock)(),
    )
    .await
    .map_err(role_error)?;
    let detail = json!({"name": created.name, "permissions": created.permissions});
    api.log(&mut transaction, &caller, "create_role", detail)
        .await?;
    transaction.commit().await?;
    Ok((StatusCode::CREATED, Json(created)).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewPermissions {
    permissions: Vec<Permission>,
}

async fn set_role(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
    Body(role): Body<NewPermissions>,
) -> Answer {
    let Path(name) = name?;
    everywhere(&caller, Permission::RolesManage)?;
    puts(&caller, &role.permissions)?;
    let mut transaction = api.begin().await?;
    let permissions = roles::set(&mut transaction, &caller.project, &name, &role.permissions)
        .await
        .map_err(role_error)?;
    let detail = json!({"name": name, "permissions": permissions});
    api.log(&mut transaction, &caller, "set_role", detail)
        .await?;
    transaction.commit().await?;
    no_content()
}

async fn delete_role(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
) -> Answer {
    let Path(name) = name?;
    everywhere(&caller, Permission::RolesManage)?;
    let mut transaction = api.begin().await?;
    let default = projects::is_default(&mut transaction, &caller.project).await?;
    let mapped: Vec<Role> = api
        .mapped_roles
        .iter()
        .filter(|(project, _)| match project {
            Some(project) => *project == caller.project,
            None => default,
        })
        .map(|(_, role)| role.clone())
        .collect();
    roles::delete(&mut transaction, &caller.project, &name, &mapped)
        .await
        .map_err(role_error)?;
    api.log(
        &mut transaction,
        &caller,
        "delete_role",
        json!({"name": name}),
    )
    .await?;
    transaction.commit().await?;
    no_content()
}

// Flag owners: IOF-176, IOF-177.

type OwnerPath = Result<Path<(String, teams::Kind, i64)>, PathRejection>;

async fn add_owner(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    path: OwnerPath,
) -> Answer {
    let Path((flag, kind, id)) = path?;
    unlimited(&caller, Permission::FlagsOwners)?;
    let mut transaction = api.begin().await?;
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
    unlimited(&caller, Permission::FlagsOwners)?;
    let mut transaction = api.begin().await?;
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
    let mut connection = api.pool.acquire().await?;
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
    everywhere(&caller, Permission::TeamsManage)?;
    let mut transaction = api.begin().await?;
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

async fn update_team(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    id: Result<Path<i64>, PathRejection>,
    Body(team): Body<TeamEdit>,
) -> Answer {
    let Path(id) = id?;
    everywhere(&caller, Permission::TeamsManage)?;
    let mut transaction = api.begin().await?;
    let link = match &team.provider_group {
        None => teams::Link::Keep,
        Some(None) => teams::Link::Unlink,
        Some(Some(group)) => teams::Link::To(group),
    };
    let provider_group = teams::update(&mut transaction, &caller.project, id, &team.name, link)
        .await
        .map_err(team_error)?;
    let detail = json!({"id": id, "name": team.name, "provider_group": provider_group});
    api.log(&mut transaction, &caller, "update_team", detail)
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
    everywhere(&caller, Permission::TeamsManage)?;
    let mut transaction = api.begin().await?;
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
    everywhere(&caller, Permission::TeamsManage)?;
    let mut transaction = api.begin().await?;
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
