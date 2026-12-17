//! The routes that act on the install and not on one project: the projects, the install's
//! change log and who manages the install (IOF-186, IOF-232, IOF-239); and what the install
//! knows of the project of the call. See `design/projects.md`.

use axum::extract::rejection::PathRejection;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

use super::{Answer, Api, Body, Error, LogRow, allowed, entries, no_content, person_error};
use crate::keys::{Caller, Holder};
use crate::projects::{self, Project};
use crate::teams::{self, Party};
use crate::{people, plugins, roles};

pub(super) fn routes() -> Router<Api> {
    Router::new()
        .route("/v1/projects", get(list_projects).post(create_project))
        .route("/v1/projects/{name}/name", put(rename_project))
        .route("/v1/project", get(show_project))
        .route("/v1/install/change-log", get(install_log))
        .route("/v1/people/{id}/install-admin", put(set_install_admin))
}

/// Lists the projects the caller can act in: every one for an install admin, a key's own,
/// or those a person has a role in. A person with a role in none is refused.
async fn list_projects(State(api): State<Api>, Extension(caller): Extension<Caller>) -> Answer {
    let mut connection = api.pool.acquire().await?;
    let listed: Vec<Project> = if caller.install_admin {
        projects::list(&mut connection).await?
    } else {
        match caller.holder {
            Holder::Person => projects::of_person(&mut connection, caller.id).await?,
            Holder::Key | Holder::Plugin => projects::list(&mut connection)
                .await?
                .into_iter()
                .filter(|project| project.name == caller.project)
                .collect(),
        }
    };
    if listed.is_empty() {
        allowed(roles::any(&caller))?;
    }
    Ok(Json(json!({"projects": listed})).into_response())
}

/// The project of the call: its name, when it was created, and its signer as the server's
/// configuration gives it, or `null` where it gives none (IOF-190).
async fn show_project(State(api): State<Api>, Extension(caller): Extension<Caller>) -> Answer {
    allowed(roles::any(&caller))?;
    let mut connection = api.pool.acquire().await?;
    let created_at: Option<i64> =
        sqlx::query_scalar("SELECT created_at FROM projects WHERE name = $1")
            .bind(&caller.project)
            .fetch_optional(&mut *connection)
            .await?;
    let created_at = created_at
        .ok_or_else(|| Error::NotFound(format!("there is no project \"{}\"", caller.project)))?;
    let default = projects::is_default(&mut connection, &caller.project).await?;
    let signer = api.plugins.options().signing.of(&caller.project, default);
    Ok(
        Json(json!({"name": caller.project, "created_at": created_at, "signer": signer}))
            .into_response(),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewProject {
    name: String,
}

fn project_error(error: projects::Error) -> Error {
    match error {
        projects::Error::BadName(_) => Error::BadRequest(error.to_string()),
        projects::Error::NameInUse(_) => Error::Conflict(error.to_string()),
        projects::Error::NotFound(_) => Error::NotFound(error.to_string()),
        projects::Error::Database(message) => Error::Internal(message),
    }
}

async fn create_project(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    Body(project): Body<NewProject>,
) -> Answer {
    allowed(roles::install_admin(&caller))?;
    let mut transaction = api.begin().await?;
    let created = projects::create(&mut transaction, &project.name, (api.clock)())
        .await
        .map_err(project_error)?;
    let detail = json!({"name": created.name});
    api.log_install(&mut transaction, &caller, "create_project", detail)
        .await?;
    transaction.commit().await?;
    Ok((StatusCode::CREATED, Json(created)).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewName {
    name: String,
}

/// Renames a project, and everything it holds goes with it (IOF-386). The default project
/// stays the default. What names it outside the database, the server's configuration and a
/// plugin's grant, can't follow, so the rename is refused while either does. The
/// configuration's `[signer]` and an `[[oidc.map]]` entry with no `project` are the default
/// project's whatever its name, so they don't count.
async fn rename_project(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
    Body(asked): Body<NewName>,
) -> Answer {
    let Path(from) = name?;
    allowed(roles::install_admin(&caller))?;
    let to = asked.name;
    let configured = |place: &str| {
        Error::Conflict(format!(
            "the server's configuration names the project \"{from}\" in {place}: name \"{to}\" \
             there and restart the server first"
        ))
    };
    let signing = &api.plugins.options().signing;
    if signing.projects.contains_key(&from) {
        return Err(configured(&format!("[projects.{from}.signer]")));
    }
    if api
        .mapped_roles
        .iter()
        .any(|(project, _)| project.as_deref() == Some(from.as_str()))
    {
        return Err(configured("an [[oidc.map]] entry"));
    }
    let mut transaction = api.begin().await?;
    // The default project signs with [signer], so a table of its new name would give it two.
    if signing.projects.contains_key(&to) && projects::is_default(&mut transaction, &from).await? {
        return Err(Error::Conflict(format!(
            "the server's configuration has [projects.{to}.signer], and the default project \
             signs with [signer]: remove that table and restart the server first"
        )));
    }
    let granted: Vec<(String, String)> =
        sqlx::query_as("SELECT name, grants FROM plugins ORDER BY name")
            .fetch_all(&mut *transaction)
            .await?;
    for (plugin, grants) in granted {
        let grant: plugins::Grant = serde_json::from_str(&grants).map_err(|error| {
            Error::Internal(format!("the plugin \"{plugin}\"'s grant: {error}"))
        })?;
        if grant.projects.contains(&from) {
            return Err(Error::Conflict(format!(
                "the plugin \"{plugin}\" is granted the project \"{from}\": take the grant \
                 away, rename the project and grant it again"
            )));
        }
    }
    projects::rename(&mut transaction, &from, &to)
        .await
        .map_err(project_error)?;
    let detail = json!({"from": from, "to": to});
    api.log_install(&mut transaction, &caller, "rename_project", detail.clone())
        .await?;
    let renamed = Caller {
        project: to.clone(),
        ..caller.clone()
    };
    api.log(&mut transaction, &renamed, "rename_project", detail)
        .await?;
    let renamed = projects::list(&mut transaction)
        .await?
        .into_iter()
        .find(|project| project.name == to)
        .ok_or_else(|| Error::Internal(format!("the project \"{to}\" is gone")))?;
    transaction.commit().await?;
    Ok(Json(renamed).into_response())
}

async fn install_log(State(api): State<Api>, Extension(caller): Extension<Caller>) -> Answer {
    allowed(roles::install_admin(&caller))?;
    let mut connection = api.pool.acquire().await?;
    let rows: Vec<LogRow> = sqlx::query_as(
        "SELECT id, at, by_name, by_kind, by_id, action, detail FROM install_log ORDER BY id",
    )
    .fetch_all(&mut *connection)
    .await?;
    Ok(Json(json!({"entries": entries(rows)})).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InstallAdmin {
    install_admin: bool,
}

async fn set_install_admin(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    id: Result<Path<i64>, PathRejection>,
    Body(asked): Body<InstallAdmin>,
) -> Answer {
    let Path(id) = id?;
    allowed(roles::install_admin(&caller))?;
    let mut transaction = api.begin().await?;
    people::set_install_admin(&mut transaction, id, asked.install_admin)
        .await
        .map_err(person_error)?;
    let person = Party {
        kind: teams::Kind::Person,
        id,
    };
    let name = teams::name(&mut transaction, person)
        .await
        .map_err(|error| Error::Internal(error.to_string()))?;
    let detail = json!({"id": id, "name": name, "install_admin": asked.install_admin});
    api.log_install(&mut transaction, &caller, "set_install_admin", detail)
        .await?;
    transaction.commit().await?;
    no_content()
}
