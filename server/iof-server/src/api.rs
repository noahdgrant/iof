//! The operator API, version 1: JSON over HTTP(S), described by `openapi.json` beside this
//! crate's manifest and served at `/v1/openapi.json`. See "Operator API" in
//! `design/server.md`.
//!
//! Every route needs a live operator key as a bearer token. A missing, unknown or revoked
//! key gets 401 and a connector key gets 403 (IOF-120). The web UI calls the same routes in
//! this process as the person signed in (`router_as`), with no key. Each route then checks the
//! caller's permissions, groups and flag limit, as "Each route" in `design/roles.md`
//! says, and refuses with 403 and what it needed (IOF-162). Each change runs in one transaction with its entry in the
//! change log, which names the key and the time (IOF-42). Errors are
//! `{"error": "<sentence>"}`.
//!
//! Every route acts in one project, named by the `IoF-Project` header or else the key's
//! own, and reads and changes nothing of another (IOF-187). The project routes and the
//! install's change log act on the install, so they ignore the header. See
//! `design/projects.md`.
//!
//! A change to a flag that can turn it on is first put to the project's decision hooks,
//! which may refuse it (IOF-221). See `design/decision-hooks.md`.
//!
//! A change to a flag also queues its webhook event in the change's own transaction, and
//! nothing here sends it (IOF-216). See `design/webhooks.md`.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection};
use axum::extract::{Extension, FromRequest, Path, Query, Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{Any, AnyConnection, AnyPool, Transaction};

use crate::conditions;
use crate::database::{self, Bit};
use crate::decision_hooks::{self, Change};
use crate::freezes;
use crate::keys::{self, Caller, Kind};
use crate::lined::Refusal;
use crate::must_know;
use crate::people;
use crate::plugins::{Options, Plugins};
use crate::reports::{self, Device, refusal_text, revert_reason_text, state_text};
use crate::resolve::{self, Level, Resolution, Version};
use crate::roles::{self, Access, Permission, Role};
use crate::signer::Signings;
use crate::teams;
use crate::webhooks::Registration;
use iof_protocol::flag_set::{Protocol, flag_id};

mod attachments;
mod export;
mod fields;
mod fleet;
mod freeze;
mod guides;
mod hooks;
use hooks::{Needs, Proposed, Reach};
mod import;
mod import_file;
mod install;
mod lifecycle;
use lifecycle::{Lifecycle, Takes};
mod listing;
mod moves;
mod narrow_many;
mod narrowing;
use listing::{Key, List, Listing, number, text};
mod ownership;
mod plugins;
mod preview;
mod set_many;
mod standing;
mod status;
mod templates;
pub(crate) use status::PageCounts;
mod webhooks;

/// The request header that names the project a call acts in.
pub const PROJECT_HEADER: &str = "IoF-Project";

/// The published OpenAPI document of this API.
pub const OPENAPI: &str = include_str!("../openapi.json");

/// The time now, in Unix milliseconds. The server reads the system clock; a test sets it.
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// The system clock in Unix milliseconds: 0 before 1970, `i64::MAX` past its range.
pub fn system_time() -> i64 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    i64::try_from(now).unwrap_or(i64::MAX)
}

#[derive(Clone)]
struct Api {
    pool: AnyPool,
    restore_on_enable: bool,
    clock: Clock,
    mapped_roles: Arc<[(Option<String>, Role)]>,
    /// `None` when webhooks are off.
    webhooks: Option<Registration>,
    hooks: decision_hooks::Settings,
    /// The session token of the person the web UI calls as, to see that it is still live
    /// after a wait. `None` for the routes a key calls.
    session: Option<Arc<str>>,
    plugins: Plugins,
}

/// The operator API's routes, each behind the operator key check. `mapped_roles` is the
/// project and role of each `[[oidc.map]]` entry, since a role an entry names can't be
/// deleted.
pub fn router(
    pool: AnyPool,
    restore_on_enable: bool,
    clock: Clock,
    mapped_roles: Vec<(Option<String>, Role)>,
) -> Router {
    let webhooks = Some(Registration { allow_http: false });
    let hooks = decision_hooks::Settings::default();
    router_with(
        pool,
        restore_on_enable,
        clock,
        mapped_roles,
        webhooks,
        hooks,
        Default::default(),
    )
}

/// As [`router`], with what may be registered as a decision hook and how one is asked.
pub fn router_deciding(
    pool: AnyPool,
    restore_on_enable: bool,
    clock: Clock,
    mapped_roles: Vec<(Option<String>, Role)>,
    hooks: decision_hooks::Settings,
) -> Router {
    let webhooks = Some(Registration { allow_http: false });
    router_with(
        pool,
        restore_on_enable,
        clock,
        mapped_roles,
        webhooks,
        hooks,
        Default::default(),
    )
}

/// As [`router`], with what may be registered as a webhook and as a decision hook, and
/// what `GET /v1/project` says of each project's signer.
pub(crate) fn router_with(
    pool: AnyPool,
    restore_on_enable: bool,
    clock: Clock,
    mapped_roles: Vec<(Option<String>, Role)>,
    webhooks: Option<Registration>,
    decision_hooks: decision_hooks::Settings,
    signing: Signings,
) -> Router {
    let options = Options {
        restore_on_enable,
        mapped_roles,
        webhooks,
        decision_hooks,
        sources: Default::default(),
        signing,
    };
    router_hosting(&Plugins::new(pool, clock, options))
}

/// As [`router`], on the database, clock and options of the plugin host `plugins`, which
/// these routes manage and whose decision hooks they ask.
pub fn router_hosting(plugins: &Plugins) -> Router {
    let api = Api::of(plugins, None);
    routes()
        .route_layer(middleware::from_fn_with_state(api.clone(), operator))
        .with_state(api)
}

/// The operator API's routes called as `caller`, who has already been checked: the web
/// UI's person with a live session. Each route checks the caller's access as it does a
/// key's, so the UI can do nothing the API can't. The caller already stands in one project,
/// so the project header is not read.
pub fn router_as(
    pool: AnyPool,
    restore_on_enable: bool,
    clock: Clock,
    mapped_roles: Vec<(Option<String>, Role)>,
    caller: Caller,
) -> Router {
    let options = Options {
        restore_on_enable,
        mapped_roles,
        ..Options::default()
    };
    router_as_hosting(&Plugins::new(pool, clock, options), caller, None)
}

/// As [`router_as`], on a plugin host, with the person's session token. Without the token,
/// a person's change that a hook is asked about is refused, since the session can't be seen
/// to still be live. A plugin's own operations are served by these routes too.
pub(crate) fn router_as_hosting(
    plugins: &Plugins,
    caller: Caller,
    session: Option<&str>,
) -> Router {
    routes()
        .layer(Extension(caller))
        .with_state(Api::of(plugins, session))
}

/// IoF's guides, which the web UI serves to a person who is not signed in, as the operator
/// API serves them to a caller with no key (IOF-396).
pub(crate) fn guides_router(plugins: &Plugins) -> Router {
    guides::routes()
        .layer(middleware::from_fn(arrived))
        .with_state(Api::of(plugins, None))
}

/// Whether the web UI serves `path` of the operator API to a person who is not signed in.
pub(crate) fn open_to_anyone(path: &str) -> bool {
    guides::open(path)
}

/// When a request reached the API, from which the time it has is counted.
#[derive(Clone, Copy)]
struct Arrived(tokio::time::Instant);

async fn arrived(mut request: Request, next: Next) -> Response {
    let now = Arrived(tokio::time::Instant::now());
    request.extensions_mut().insert(now);
    next.run(request).await
}

fn routes() -> Router<Api> {
    Router::new()
        .route("/v1/openapi.json", get(openapi))
        .route("/v1/flags", post(create_flag).get(list_flags))
        .route("/v1/flag-batches", post(create_flags))
        .route(
            "/v1/flags/{name}",
            get(status::show_flag).delete(delete_flag),
        )
        .route("/v1/flags/{name}/limits", put(set_limits))
        .route("/v1/flags/{name}/settings/all", put(set_all))
        .route("/v1/flags/{name}/settings/groups/{group}", put(set_group))
        .route(
            "/v1/flags/{name}/settings/devices/{device}",
            put(set_device),
        )
        .route("/v1/flags/{name}/disable", put(disable).delete(enable))
        .route("/v1/flags/{name}/retries", post(retry))
        .route("/v1/groups", post(create_group).get(list_groups))
        .route("/v1/groups/{group}", axum::routing::delete(remove_group))
        .route(
            "/v1/groups/{group}/devices",
            get(list_group_devices)
                .put(set_group_devices)
                .patch(change_group_devices),
        )
        .route("/v1/devices", get(list_devices))
        .route("/v1/devices/{id}", get(show_device).delete(remove_device))
        .route("/v1/devices/{id}/report-requests", post(request_report))
        .route("/v1/keys", post(create_key).get(list_keys))
        .route("/v1/keys/{id}", axum::routing::delete(revoke_key))
        .route("/v1/keys/{id}/access", put(set_key_access))
        .route("/v1/people", get(list_people))
        .route("/v1/people/{id}/access", put(set_person_access))
        .route("/v1/change-log", get(change_log))
        .merge(lifecycle::routes())
        .merge(freeze::routes())
        .merge(preview::routes())
        .merge(ownership::routes())
        .merge(fields::routes())
        .merge(export::routes())
        .merge(import::routes())
        .merge(install::routes())
        .merge(webhooks::routes())
        .merge(hooks::routes())
        .merge(plugins::routes())
        .merge(status::routes())
        .merge(templates::routes())
        .merge(narrow_many::routes())
        .merge(set_many::routes())
        .merge(standing::routes())
        .merge(guides::routes())
        .merge(attachments::routes())
        .layer(middleware::from_fn(arrived))
}

/// What a route answers when it cannot do what was asked.
#[derive(Debug)]
enum Error {
    BadRequest(String),
    Unauthorized(String),
    Forbidden(String),
    NotFound(String),
    Conflict(String),
    /// It can't be done in the time the server gives a request.
    OutOfTime(String),
    /// The server is short of what it needs for it now.
    Unable(String),
    /// A file is refused for what is on this line of it.
    Line(StatusCode, Refusal),
    /// A change to many flags is refused for these of them.
    Flags(StatusCode, String, Vec<String>),
    Internal(String),
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            Error::Line(status, Refusal { line, message }) => {
                let body = json!({"error": format!("line {line}: {message}"), "line": line});
                return (status, Json(body)).into_response();
            }
            Error::Flags(status, message, flags) => {
                let body = json!({"error": message, "flags": flags});
                return (status, Json(body)).into_response();
            }
            Error::BadRequest(message) => (StatusCode::BAD_REQUEST, message),
            Error::Unauthorized(message) => (StatusCode::UNAUTHORIZED, message),
            Error::Forbidden(message) => (StatusCode::FORBIDDEN, message),
            Error::NotFound(message) => (StatusCode::NOT_FOUND, message),
            Error::Conflict(message) => (StatusCode::CONFLICT, message),
            Error::OutOfTime(message) => (StatusCode::REQUEST_TIMEOUT, message),
            Error::Unable(message) => (StatusCode::SERVICE_UNAVAILABLE, message),
            Error::Internal(message) => {
                // The detail goes to the server's log, not to the caller.
                eprintln!("iof-server: {message}");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "the server could not complete the request".to_owned(),
                )
            }
        };
        (status, Json(json!({"error": message}))).into_response()
    }
}

/// Refuses with the check's sentence (IOF-162).
fn allowed(check: Result<(), String>) -> Result<(), Error> {
    check.map_err(Error::Forbidden)
}

impl From<sqlx::Error> for Error {
    fn from(error: sqlx::Error) -> Self {
        Error::Internal(format!("database error: {error}"))
    }
}

impl From<JsonRejection> for Error {
    fn from(rejection: JsonRejection) -> Self {
        Error::BadRequest(rejection.body_text())
    }
}

impl From<PathRejection> for Error {
    fn from(rejection: PathRejection) -> Self {
        Error::BadRequest(rejection.body_text())
    }
}

/// A request's query, each parameter with its value, as a list takes it.
type Parameters = Result<Query<Vec<(String, String)>>, QueryRejection>;

fn parameters(given: Parameters) -> Result<Vec<(String, String)>, Error> {
    let Query(given) = given.map_err(|rejection| Error::BadRequest(rejection.body_text()))?;
    Ok(given)
}

/// A JSON body whose rejection is answered as an `Error`, so every error is JSON.
struct Body<T>(T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for Body<T> {
    type Rejection = Error;

    async fn from_request(request: Request, state: &S) -> Result<Self, Self::Rejection> {
        let Json(value) = Json::<T>::from_request(request, state).await?;
        Ok(Body(value))
    }
}

type Answer = Result<Response, Error>;

fn no_content() -> Answer {
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// Lets the request through only with a live operator key that may act in the project the
/// request names, and hands the route its holder.
async fn operator(State(api): State<Api>, mut request: Request, next: Next) -> Response {
    let token = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .unwrap_or("")
        .to_owned();
    let path = request.uri().path();
    // IoF's guides say nothing of a project, so they are read with no key (IOF-396).
    if token.is_empty() && guides::open(path) {
        return next.run(request).await;
    }
    // A plugin's action is the one route under /v1/plugins that works in a project.
    let of_a_project = path
        .strip_prefix("/v1/plugins/")
        .is_some_and(|rest| rest.contains("/actions/"));
    let of_the_install = path == "/v1/projects"
        || path.starts_with("/v1/projects/")
        || path == "/v1/plugins"
        || (path.starts_with("/v1/plugins/") && !of_a_project)
        || path.starts_with("/v1/install/");
    let project = match request.headers().get(PROJECT_HEADER) {
        Some(value) if !of_the_install => match value.to_str() {
            Ok(project) => Some(project.to_owned()),
            Err(_) => {
                return Error::BadRequest(format!(
                    "the {PROJECT_HEADER} header is not a project name"
                ))
                .into_response();
            }
        },
        _ => None,
    };
    let checked = match api.pool.acquire().await {
        Ok(mut connection) => {
            keys::authenticate_in(&mut connection, &token, Kind::Operator, project.as_deref()).await
        }
        Err(error) => Err(keys::Error::Database(error.to_string())),
    };
    match checked {
        Ok(caller) => {
            request.extensions_mut().insert(caller);
            next.run(request).await
        }
        Err(error @ keys::Error::Refused) => Error::Unauthorized(error.to_string()).into_response(),
        Err(keys::Error::WrongKind) => {
            Error::Forbidden("a connector key reaches only the check-in call".to_owned())
                .into_response()
        }
        Err(error @ keys::Error::OtherProject { .. }) => {
            Error::Forbidden(error.to_string()).into_response()
        }
        Err(error @ keys::Error::UnknownProject(_)) => {
            Error::NotFound(error.to_string()).into_response()
        }
        Err(error) => Error::Internal(error.to_string()).into_response(),
    }
}

impl Api {
    fn of(plugins: &Plugins, session: Option<&str>) -> Self {
        let options = plugins.options();
        Self {
            pool: plugins.pool().clone(),
            restore_on_enable: options.restore_on_enable,
            clock: plugins.clock().clone(),
            mapped_roles: options.mapped_roles.clone().into(),
            webhooks: options.webhooks,
            hooks: options.decision_hooks,
            session: session.map(Arc::from),
            plugins: plugins.clone(),
        }
    }

    async fn begin(&self) -> Result<Transaction<'static, Any>, Error> {
        Ok(self.pool.begin().await?)
    }

    /// Queues the event of a change to a flag, if it has one, inside the change's
    /// transaction.
    async fn tell(
        &self,
        transaction: &mut Transaction<'static, Any>,
        caller: &Caller,
        action: &str,
        detail: &Value,
    ) -> Result<(), Error> {
        let by_kind = caller.holder.as_str();
        if let Some((event_type, data)) =
            crate::webhooks::of_change(action, detail, &caller.name, by_kind)
        {
            let now = (self.clock)();
            crate::webhooks::emit(transaction, &caller.project, event_type, data, now).await?;
        }
        Ok(())
    }

    /// Writes the change log entry of the caller's project for a change, inside the
    /// change's transaction, and queues its event.
    async fn log(
        &self,
        transaction: &mut Transaction<'static, Any>,
        caller: &Caller,
        action: &str,
        detail: Value,
    ) -> Result<(), Error> {
        self.tell(transaction, caller, action, &detail).await?;
        let now = (self.clock)();
        let entry: i64 = sqlx::query_scalar(
            "INSERT INTO change_log (at, key_name, action, detail, by_kind, by_id, project) \
             VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
        )
        .bind(now)
        .bind(&caller.name)
        .bind(action)
        .bind(detail.to_string())
        .bind(caller.holder.as_str())
        .bind(caller.id)
        .bind(&caller.project)
        .fetch_one(&mut **transaction)
        .await?;
        if names_flags(action) {
            sqlx::query(
                "INSERT INTO change_log_flags (project, flag, entry)
                 SELECT $1, value, $2 FROM json_each($3)",
            )
            .bind(&caller.project)
            .bind(entry)
            .bind(detail["flags"].to_string())
            .execute(&mut **transaction)
            .await?;
        }
        Ok(())
    }

    /// Writes the install's change log entry for a change to the install (IOF-232), inside
    /// the change's transaction.
    async fn log_install(
        &self,
        transaction: &mut Transaction<'static, Any>,
        caller: &Caller,
        action: &str,
        detail: Value,
    ) -> Result<(), Error> {
        sqlx::query(
            "INSERT INTO install_log (at, by_name, by_kind, by_id, action, detail) \
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind((self.clock)())
        .bind(&caller.name)
        .bind(caller.holder.as_str())
        .bind(caller.id)
        .bind(action)
        .bind(detail.to_string())
        .execute(&mut **transaction)
        .await?;
        Ok(())
    }
}

/// Whether the change log entry of `action` is of many flags, which its detail's `flags`
/// names, as an import's, a narrowing's and a setting made on many flags are.
fn names_flags(action: &str) -> bool {
    [import::LOGGED, narrow_many::LOGGED, set_many::LOGGED].contains(&action)
}

/// Refuses a name that is empty or only spaces.
fn named(what: &str, name: &str) -> Result<(), Error> {
    if name.trim().is_empty() {
        return Err(Error::BadRequest(format!("a {what} needs a name")));
    }
    Ok(())
}

async fn flag_exists(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    name: &str,
) -> Result<(), Error> {
    let found: Option<String> =
        sqlx::query_scalar("SELECT name FROM flags WHERE project = $1 AND name = $2")
            .bind(project)
            .bind(name)
            .fetch_optional(&mut **transaction)
            .await?;
    found
        .map(|_| ())
        .ok_or_else(|| Error::NotFound(format!("no flag is named \"{name}\"")))
}

async fn group_exists(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    name: &str,
) -> Result<(), Error> {
    let found: Option<String> =
        sqlx::query_scalar("SELECT name FROM groups WHERE project = $1 AND name = $2")
            .bind(project)
            .bind(name)
            .fetch_optional(&mut **transaction)
            .await?;
    found
        .map(|_| ())
        .ok_or_else(|| Error::NotFound(format!("no group is named \"{name}\"")))
}

fn unique(error: sqlx::Error, message: String) -> Error {
    match error.as_database_error() {
        Some(database) if database.is_unique_violation() => Error::Conflict(message),
        _ => error.into(),
    }
}

async fn openapi(Extension(caller): Extension<Caller>) -> Answer {
    allowed(roles::any(&caller))?;
    Ok(([(header::CONTENT_TYPE, "application/json")], OPENAPI).into_response())
}

/// Refuses a caller without `permission` or limited to groups.
fn unlimited(caller: &Caller, permission: Permission) -> Result<(), Error> {
    allowed(roles::permission(caller, permission))?;
    allowed(roles::unlimited(caller))
}

/// Refuses a caller without `permission` or that does not reach `device`.
async fn reaching(
    api: &Api,
    caller: &Caller,
    permission: Permission,
    device: &str,
) -> Result<(), Error> {
    allowed(roles::permission(caller, permission))?;
    let mut connection = api.pool.acquire().await?;
    allowed(roles::device(&mut connection, caller, device).await?)
}

/// Refuses a missing flag, a caller limited to its own flags that does not own this one,
/// and a flag whose lifecycle state does not take the change. Every route that changes what
/// devices run calls it.
async fn may_change(
    transaction: &mut Transaction<'static, Any>,
    caller: &Caller,
    flag: &str,
    takes: Takes,
) -> Result<(), Error> {
    may_own(transaction, caller, flag).await?;
    lifecycle::takes(transaction, &caller.project, flag, takes).await
}

/// Refuses a missing flag, and a caller limited to its own flags that does not own this one.
async fn may_own(
    transaction: &mut Transaction<'static, Any>,
    caller: &Caller,
    flag: &str,
) -> Result<(), Error> {
    flag_exists(transaction, &caller.project, flag).await?;
    if caller.own_flags && !teams::owns(transaction, caller, flag).await? {
        return Err(Error::Forbidden(roles::ownership(caller, flag)));
    }
    Ok(())
}

// Flags: IOF-1, IOF-94, IOF-188.

const FLAGS: List = List {
    table: "flags",
    id: text("t.name"),
    sorts: &[
        ("name", text("t.name")),
        ("created_at", number("t.created_at")),
        ("state", text("t.state")),
    ],
    searched: &["t.name", "t.description"],
};

/// The flags of the project that the request's `state`, `disabled`, `frozen`, `owner` and
/// `group` leave.
fn flags_asked(caller: &Caller, given: Vec<(String, String)>) -> Result<Listing, Error> {
    let mut list = Listing::new(FLAGS, given);
    let project = list.bind(caller.project.as_str());
    list.only(format!("t.project = {project}"));
    if let Some(group) = list.take("group")? {
        // A setting for another group is not for a caller limited to groups to learn of.
        allowed(roles::group(caller, &group))?;
        let group = list.bind(group.as_str());
        list.only(format!(
            "EXISTS (SELECT 1 FROM settings s WHERE s.project = t.project AND s.flag = t.name \
             AND s.scope = 'group' AND s.scope_id = {group})"
        ));
    }
    if let Some(state) = list.take("state")? {
        if !Lifecycle::ALL.iter().any(|one| one.as_str() == state) {
            return Err(Error::BadRequest(
                "state is active, kept or dropped".to_owned(),
            ));
        }
        let state = list.bind(state.as_str());
        list.only(format!("t.state = {state}"));
    }
    for (parameter, table) in [("disabled", "disabled_flags"), ("frozen", "frozen_flags")] {
        if let Some(is) = list.take_bool(parameter)? {
            let not = if is { "" } else { "NOT " };
            list.only(format!(
                "{not}EXISTS (SELECT 1 FROM {table} k WHERE k.project = t.project AND k.flag = t.name)"
            ));
        }
    }
    if let Some(owner) = list.take("owner")? {
        let (kind, id) = owner
            .split_once(':')
            .filter(|(kind, _)| ["key", "person", "team", "plugin"].contains(kind))
            .and_then(|(kind, id)| Some((kind, id.parse::<i64>().ok()?)))
            .ok_or_else(|| {
                Error::BadRequest(
                    "owner is KIND:ID, with a kind of key, person, team or plugin".to_owned(),
                )
            })?;
        let kind = list.bind(kind);
        let id = list.bind(Key::Number(id));
        list.only(format!(
            "EXISTS (SELECT 1 FROM flag_owners o WHERE o.project = t.project \
             AND o.flag = t.name AND o.kind = {kind} AND o.owner_id = {id})"
        ));
    }
    Ok(list)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewFlag {
    name: String,
    /// Left out, it is the template's, or empty with none.
    #[serde(default)]
    description: Option<String>,
    /// The flag template the flag starts from.
    #[serde(default)]
    template: Option<String>,
    /// The flag's limits from the start, which narrow the template's (IOF-368, IOF-369).
    #[serde(default)]
    limits: Option<Limits>,
}

async fn create_flag(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    Body(flag): Body<NewFlag>,
) -> Answer {
    allowed(roles::permission(&caller, Permission::FlagsCreate))?;
    named("flag", &flag.name)?;
    templates::create_flag(
        &api,
        &caller,
        &flag.name,
        flag.description,
        flag.template.as_deref(),
        flag.limits.as_ref(),
    )
    .await
}

/// One flag of a batch.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BatchFlag {
    name: String,
    /// Left out, it is the template's, or empty with none.
    #[serde(default)]
    description: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewFlags {
    flags: Vec<BatchFlag>,
    /// The flag template every flag starts from.
    #[serde(default)]
    template: Option<String>,
    /// Every flag's limits from the start, which narrow the template's.
    #[serde(default)]
    limits: Option<Limits>,
}

/// Creates many flags in one transaction, refused whole on any error, as `iof flag sync`
/// does (IOF-374, IOF-375). Each is created as `create_flag` creates one.
async fn create_flags(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    Body(batch): Body<NewFlags>,
) -> Answer {
    allowed(roles::permission(&caller, Permission::FlagsCreate))?;
    if batch.flags.is_empty() {
        return Err(Error::BadRequest("name at least one flag".to_owned()));
    }
    let mut seen = std::collections::BTreeSet::new();
    for flag in &batch.flags {
        named("flag", &flag.name)?;
        if !seen.insert(flag.name.as_str()) {
            return Err(Error::BadRequest(format!(
                "the flag \"{}\" is named twice",
                flag.name
            )));
        }
    }
    let flags: Vec<templates::Creating> = batch
        .flags
        .into_iter()
        .map(|flag| templates::Creating {
            name: flag.name,
            description: flag.description,
        })
        .collect();
    let created = templates::create_flags(
        &api,
        &caller,
        &flags,
        batch.template.as_deref(),
        batch.limits.as_ref(),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(json!({"flags": created}))).into_response())
}

/// Makes a flag, which its creator owns, so a caller limited to its own flags can roll it
/// out.
async fn write_flag(
    transaction: &mut Transaction<'static, Any>,
    caller: &Caller,
    name: &str,
    description: &str,
    now: i64,
) -> Result<(), Error> {
    sqlx::query(
        "INSERT INTO flags (name, description, created_at, project) VALUES ($1, $2, $3, $4)",
    )
    .bind(name)
    .bind(description)
    .bind(now)
    .bind(&caller.project)
    .execute(&mut **transaction)
    .await
    .map_err(|error| unique(error, format!("a flag named \"{name}\" already exists")))?;
    let creator = teams::Party {
        kind: match caller.holder {
            keys::Holder::Key => teams::Kind::Key,
            keys::Holder::Person => teams::Kind::Person,
            keys::Holder::Plugin => teams::Kind::Plugin,
        },
        id: caller.id,
    };
    teams::add_owner(transaction, &caller.project, name, creator)
        .await
        .map_err(ownership::team_error)
}

/// Refuses a name a deleted flag keeps taken (IOF-94), and a flag whose identifier another
/// flag of the project has or a deleted one keeps, as a set could not tell the two apart
/// (IOF-253). The name of a flag there is now is left to the insert to refuse.
async fn distinct_identifier(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    name: &str,
) -> Result<(), Error> {
    let taken = lifecycle::taken(transaction, project).await?;
    if taken.iter().any(|one| one == name) {
        return Err(Error::Conflict(lifecycle::never_again(name)));
    }
    let names: Vec<String> = sqlx::query_scalar("SELECT name FROM flags WHERE project = $1")
        .bind(project)
        .fetch_all(&mut **transaction)
        .await?;
    match names
        .into_iter()
        .chain(taken)
        .collect::<Vec<_>>()
        .iter()
        .find(|other| *other != name && flag_id(other) == flag_id(name))
    {
        Some(other) => Err(Error::Conflict(format!(
            "the flags \"{other}\" and \"{name}\" have one identifier: choose another name"
        ))),
        None => Ok(()),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Deletion {
    /// Deletes a flag that devices declare, which turns it off on them.
    #[serde(default)]
    force: bool,
}

/// Deletes a flag made by mistake (IOF-94). See `design/lifecycle.md`.
async fn delete_flag(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
    asked: Result<Query<Deletion>, QueryRejection>,
) -> Answer {
    let Path(name) = name?;
    let Query(asked) = asked.map_err(|rejection| Error::BadRequest(rejection.body_text()))?;
    let mut transaction = api.begin().await?;
    let versions = lifecycle::may_delete(&mut transaction, &caller, &name, asked.force).await?;
    let devices: u64 = versions.values().sum();
    let now = (api.clock)();
    lifecycle::delete(&mut transaction, &caller.project, &name, devices > 0, now).await?;
    let detail = json!({"flag": name, "forced": devices > 0, "devices": devices});
    api.log(&mut transaction, &caller, "delete_flag", detail)
        .await?;
    transaction.commit().await?;
    no_content()
}

/// Every flag, ordered by name, with its owners, limits, settings and whether it is disabled. Every role
/// reads every flag. A caller limited to groups sees the group settings of its own groups
/// and the device settings of the devices it reaches; the all-devices setting and the
/// limits apply to every device. Device settings name devices, so they need
/// `devices.read`. So does what `counts` asks for: each flag's counts of devices, which
/// take the longer the larger the fleet.
async fn list_flags(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    given: Parameters,
) -> Answer {
    allowed(roles::any(&caller))?;
    let mut asked = flags_asked(&caller, parameters(given)?)?;
    let counted = match asked.take("counts")?.as_deref() {
        Some("true") => roles::has(&caller, Permission::DevicesRead),
        Some("false") | None => false,
        Some(_) => return Err(Error::BadRequest("counts is true or false".to_owned())),
    };
    let mut connection = api.pool.acquire().await?;
    let page = asked.page(&mut connection).await?;
    let mut flags = listed(&mut connection, &caller, &page).await?;
    if counted {
        let version = last_entry(&mut connection).await?;
        // Its turn of the database ends here: counting reads the whole fleet.
        drop(connection);
        status::add_counts(&api, &caller, version, &mut flags).await?;
    }
    Ok(Json(page.answer("flags", flags)).into_response())
}

/// The newest entry of the change log, of any project.
async fn last_entry(connection: &mut sqlx::AnyConnection) -> Result<i64, sqlx::Error> {
    let last: Option<i64> = sqlx::query_scalar("SELECT max(id) FROM change_log")
        .fetch_one(connection)
        .await?;
    Ok(last.unwrap_or(0))
}

/// The flags on `page`, in its order, as `caller` sees them.
async fn listed(
    connection: &mut sqlx::AnyConnection,
    caller: &Caller,
    page: &listing::Page,
) -> Result<Vec<Value>, Error> {
    type FlagRow = (String, String, i64, String, i64, Option<String>);
    let flags: Vec<FlagRow> = sqlx::query_as(
        "SELECT name, description, created_at, state, coalesce(state_since, created_at), template
         FROM flags WHERE project = $1 ORDER BY name",
    )
    .bind(&caller.project)
    .fetch_all(&mut *connection)
    .await?;
    let flags = page.of(flags, |(name, ..)| Key::from(name.as_str()));
    let on_page: std::collections::HashSet<&str> =
        flags.iter().map(|(name, ..)| name.as_str()).collect();
    let disabled_flags: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT flag, disabled_by, disabled_at FROM disabled_flags WHERE project = $1",
    )
    .bind(&caller.project)
    .fetch_all(&mut *connection)
    .await?;
    let frozen_flags: Vec<(String, String, i64)> =
        sqlx::query_as("SELECT flag, frozen_by, frozen_at FROM frozen_flags WHERE project = $1")
            .bind(&caller.project)
            .fetch_all(&mut *connection)
            .await?;
    let limits: Vec<StoredLimit> = sqlx::query_as(
        "SELECT flag, kind, value, range_min, range_max FROM flag_limits
         WHERE project = $1 ORDER BY id",
    )
    .bind(&caller.project)
    .fetch_all(&mut *connection)
    .await?;
    let settings: Vec<(String, String, String, String)> = sqlx::query_as(
        "SELECT flag, scope, scope_id, value FROM settings WHERE project = $1 ORDER BY scope_id",
    )
    .bind(&caller.project)
    .fetch_all(&mut *connection)
    .await?;
    let mut visible = Vec::with_capacity(settings.len());
    for (flag, scope, scope_id, value) in settings {
        if !on_page.contains(flag.as_str()) {
            continue;
        }
        let sees = match scope.as_str() {
            "group" => roles::group(caller, &scope_id).is_ok(),
            "device" => {
                roles::has(caller, Permission::DevicesRead)
                    && roles::reaches(connection, caller, &scope_id).await?
            }
            _ => true,
        };
        if sees {
            visible.push((flag, scope, scope_id, value));
        }
    }
    let mut changes = last_changes(connection, caller, &on_page).await?;
    let mut values = fields::values(connection, &caller.project, fields::FLAG_VALUES).await?;
    let owners = teams::owners(connection, &caller.project).await?;
    let owned = teams::owned(connection, caller).await?;
    let mut attached = attachments::of_flags(connection, &caller.project).await?;
    Ok(flags
        .into_iter()
        .map(|(name, description, created_at, state, state_since, template)| {
            let since = |flags: &[(String, String, i64)]| {
                let found = flags.iter().find(|(flag, ..)| flag == &name);
                found.map(|(_, by, at)| json!({"by": by, "at": at}))
            };
            let disabled = since(&disabled_flags);
            let frozen = since(&frozen_flags);
            let firmware: Vec<Value> = limits
                .iter()
                .filter(|(flag, kind, ..)| flag == &name && kind != "hardware")
                .map(|(_, kind, value, min, max)| match kind.as_str() {
                    "firmware_exact" => json!({"exact": value}),
                    _ => {
                        let mut range = json!({});
                        if let Some(min) = min {
                            range["min"] = json!(min);
                        }
                        if let Some(max) = max {
                            range["max"] = json!(max);
                        }
                        range
                    }
                })
                .collect();
            let hardware: Vec<&Option<String>> = limits
                .iter()
                .filter(|(flag, kind, ..)| flag == &name && kind == "hardware")
                .map(|(_, _, value, ..)| value)
                .collect();
            let at = |level: &str| -> serde_json::Map<String, Value> {
                visible
                    .iter()
                    .filter(|(flag, scope, ..)| flag == &name && scope == level)
                    .map(|(.., scope_id, value)| (scope_id.clone(), json!(value)))
                    .collect()
            };
            let all = visible
                .iter()
                .find(|(flag, scope, ..)| flag == &name && scope == "all")
                .map(|(.., value)| value);
            let owners: Vec<&teams::Owner> = owners
                .iter()
                .filter(|(flag, _)| flag == &name)
                .map(|(_, owner)| owner)
                .collect();
            let carried = values.remove(&name);
            let mut flag = json!({
                "owners": owners,
                "owned": owned.contains(&name),
                "name": name,
                "description": description,
                "created_at": created_at,
                "state": state,
                "state_since": state_since,
                "disabled": disabled,
                "frozen": frozen,
                "limits": {"firmware": firmware, "hardware": hardware},
                "settings": {"all_devices": all, "groups": at("group"), "devices": at("device")},
            });
            if let Some(change) = changes.remove(&name) {
                flag["last_change"] = change;
            }
            if let Some(carried) = carried {
                flag["fields"] = json!(carried);
            }
            if let Some(template) = template {
                flag["template"] = json!(template);
            }
            if let Some(attachments) = attached.remove(flag["name"].as_str().unwrap_or_default()) {
                flag["attachments"] = json!(attachments);
            }
            flag
        })
        .collect())
}

/// The devices that have checked in and that the caller reaches.
async fn reached_devices(
    connection: &mut sqlx::AnyConnection,
    caller: &Caller,
) -> Result<Vec<String>, sqlx::Error> {
    let reached = roles::reached(connection, caller).await?;
    let mut ids: Vec<String> = sqlx::query_scalar("SELECT id FROM devices WHERE project = $1")
        .bind(&caller.project)
        .fetch_all(&mut *connection)
        .await?;
    if let Some(reached) = reached {
        ids.retain(|id| reached.contains(id));
    }
    Ok(ids)
}

/// The change log's last entry about each of `flags`, for a caller that may read the log. A change
/// a decision hook refused is no change. An import's entry holds all it changed, which can be a
/// whole fleet's settings, so of its detail only the flag is kept.
async fn last_changes(
    connection: &mut sqlx::AnyConnection,
    caller: &Caller,
    flags: &std::collections::HashSet<&str>,
) -> Result<std::collections::HashMap<String, Value>, sqlx::Error> {
    if flags.is_empty() || unlimited(caller, Permission::ChangeLogRead).is_err() {
        return Ok(Default::default());
    }
    let asked = serde_json::to_string(flags).expect("names are JSON");
    let sql = format!(
        "SELECT asked.value, (
             SELECT max(named.id) FROM (
                 SELECT max(t.id) AS id FROM change_log t
                 WHERE t.project = $1 AND {ABOUT_FLAG} = asked.value AND t.action <> 'deny_change'
                 UNION ALL
                 SELECT max(entry) FROM change_log_flags
                 WHERE project = $1 AND flag = asked.value) named)
         FROM json_each($2) asked"
    );
    let found: Vec<(String, Option<i64>)> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(&caller.project)
        .bind(&asked)
        .fetch_all(&mut *connection)
        .await?;
    let last: std::collections::HashMap<String, i64> = found
        .into_iter()
        .filter_map(|(flag, id)| Some((flag, id?)))
        .collect();
    let ids: std::collections::HashSet<i64> = last.values().copied().collect();
    let rows: Vec<LogRow> = sqlx::query_as(
        "SELECT id, at, key_name, by_kind, by_id, action,
                CASE action WHEN 'import' THEN '{}' ELSE detail END
         FROM change_log WHERE id IN (SELECT CAST(value AS BIGINT) FROM json_each($1))",
    )
    .bind(serde_json::to_string(&ids).expect("IDs are JSON"))
    .fetch_all(connection)
    .await?;
    let entries: std::collections::HashMap<i64, Value> = entries(rows)
        .into_iter()
        .filter_map(|entry| Some((entry["id"].as_i64()?, entry)))
        .collect();
    Ok(last
        .into_iter()
        .filter_map(|(flag, id)| {
            let mut entry = entries.get(&id)?.clone();
            if entry["action"] == import::LOGGED {
                entry["detail"] = json!({"flags": [flag]});
            } else if entry["action"] == narrow_many::LOGGED || entry["action"] == set_many::LOGGED
            {
                import::only_of(&mut entry["detail"], &flag);
            }
            Some((flag, entry))
        })
        .collect())
}

// Limits: IOF-76, IOF-77, IOF-98, IOF-99.

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Limits {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    firmware: Vec<FirmwareLimit>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    hardware: Vec<String>,
}

/// An exact firmware version, or a range of versions of dot-separated numbers with at least
/// one end (IOF-98).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FirmwareLimit {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    exact: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    min: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    max: Option<String>,
}

/// The row a firmware limit is stored as: its kind, its exact value, and its range ends.
type LimitRow<'a> = (&'a str, Option<&'a str>, Option<&'a str>, Option<&'a str>);

impl FirmwareLimit {
    fn row(&self) -> Result<LimitRow<'_>, Error> {
        let version = |end: &Option<String>| -> Result<Option<Version>, Error> {
            end.as_deref()
                .map(|text| {
                    Version::parse(text).ok_or_else(|| {
                        Error::BadRequest(format!(
                            "the range end \"{text}\" is not a version of dot-separated \
                             numbers, each of 64 bits at most"
                        ))
                    })
                })
                .transpose()
        };
        match (&self.exact, &self.min, &self.max) {
            (Some(exact), None, None) if !exact.is_empty() => {
                Ok(("firmware_exact", Some(exact), None, None))
            }
            (None, min, max) if min.is_some() || max.is_some() => {
                if let (Some(low), Some(high)) = (version(min)?, version(max)?)
                    && low > high
                {
                    return Err(Error::BadRequest(format!(
                        "the range {} to {} has its ends the wrong way round",
                        min.as_deref().unwrap_or_default(),
                        max.as_deref().unwrap_or_default()
                    )));
                }
                Ok(("firmware_range", None, min.as_deref(), max.as_deref()))
            }
            _ => Err(Error::BadRequest(
                "a firmware limit is {\"exact\": version} or {\"min\": version, \"max\": version}, \
                 with at least one end"
                    .to_owned(),
            )),
        }
    }
}

impl Limits {
    /// The rows the limits are stored as, the firmware's first, or why one can't be.
    fn rows(&self) -> Result<Vec<LimitRow<'_>>, Error> {
        let mut rows = self
            .firmware
            .iter()
            .map(FirmwareLimit::row)
            .collect::<Result<Vec<_>, _>>()?;
        for revision in &self.hardware {
            if revision.is_empty() {
                return Err(Error::BadRequest(
                    "a hardware revision cannot be empty".to_owned(),
                ));
            }
            rows.push(("hardware", Some(revision.as_str()), None, None));
        }
        Ok(rows)
    }
}

/// Refuses whatever setting these limits would be refused for before a hook is asked,
/// and returns what the change needs.
async fn may_limit<'a>(
    transaction: &mut Transaction<'static, Any>,
    caller: &Caller,
    flag: &'a str,
    limits: &Limits,
) -> Result<Needs<'a>, Error> {
    const PERMISSIONS: &[Permission] = &[Permission::FlagsLimits];
    let needs = Needs::of_flag(PERMISSIONS, Reach::Unlimited, flag, Takes::Any);
    needs.access(transaction, caller).await?;
    limits.rows()?;
    may_change(transaction, caller, flag, Takes::Any).await?;
    Ok(needs)
}

/// Replaces the flag's limits with ones already checked.
async fn write_limits(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    flag: &str,
    limits: &Limits,
) -> Result<(), Error> {
    sqlx::query("DELETE FROM flag_limits WHERE project = $1 AND flag = $2")
        .bind(project)
        .bind(flag)
        .execute(&mut **transaction)
        .await?;
    for (kind, value, min, max) in limits.rows()? {
        sqlx::query(
            "INSERT INTO flag_limits (flag, kind, value, range_min, range_max, project)
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(flag)
        .bind(kind)
        .bind(value)
        .bind(min)
        .bind(max)
        .bind(project)
        .execute(&mut **transaction)
        .await?;
    }
    Ok(())
}

/// Replaces the flag's limits. Empty lists remove that kind of limit.
async fn set_limits(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
    Body(limits): Body<Limits>,
) -> Answer {
    let Path(name) = name?;
    let mut transaction = api.begin().await?;
    let needs = may_limit(&mut transaction, &caller, &name, &limits).await?;
    let detail = json!({"flag": name, "firmware": limits.firmware, "hardware": limits.hardware});
    let change = hooks::limits_change(&mut transaction, &caller.project, &name, &limits).await?;
    let asking = Proposed::new(&name, "set_limits", detail.clone(), change);
    let (mut transaction, caller) = api
        .decided(transaction, &caller, needs, vec![asking])
        .await?;
    write_limits(&mut transaction, &caller.project, &name, &limits).await?;
    api.log(&mut transaction, &caller, "set_limits", detail)
        .await?;
    transaction.commit().await?;
    no_content()
}

// Settings: IOF-5, IOF-7, IOF-8, and percentages: IOF-57, IOF-184, IOF-185.

#[derive(Deserialize, Clone, Copy)]
#[serde(try_from = "String")]
enum SettingValue {
    On,
    Off,
    Unset,
    /// On for this share of the target's devices.
    Percentage(u8),
}

impl SettingValue {
    /// The text the setting is stored as, or `None` for no setting.
    fn stored(self) -> Option<String> {
        match self {
            Self::On => Some("on".to_owned()),
            Self::Off => Some("off".to_owned()),
            Self::Unset => None,
            Self::Percentage(share) => Some(format!("{share}%")),
        }
    }
}

impl TryFrom<String> for SettingValue {
    type Error = String;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        match text.as_str() {
            "on" => Ok(Self::On),
            "off" => Ok(Self::Off),
            "unset" => Ok(Self::Unset),
            _ => resolve::percentage(&text)
                .map(Self::Percentage)
                .ok_or_else(|| {
                    format!(
                        "\"{text}\" is not \"on\", \"off\", \"unset\" or a percentage \
                         from \"0%\" to \"100%\""
                    )
                }),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewSetting {
    value: SettingValue,
}

/// Refuses whatever this setting would be refused for before a hook is asked, and
/// returns what the change needs. `scope_id` is empty for all devices.
async fn may_set<'a>(
    transaction: &mut Transaction<'static, Any>,
    caller: &Caller,
    flag: &'a str,
    scope: &str,
    scope_id: &'a str,
    value: SettingValue,
) -> Result<Needs<'a>, Error> {
    let (permissions, reach): (&[Permission], _) = match scope {
        "group" => (&[Permission::FlagsSet], Reach::Group(scope_id)),
        "device" => (&[Permission::FlagsSet], Reach::Device(scope_id)),
        _ => (&[Permission::FlagsSetAll], Reach::Unlimited),
    };
    let needs = Needs::of_flag(permissions, reach, flag, Takes::Active);
    needs.access(transaction, caller).await?;
    if scope == "device" && matches!(value, SettingValue::Percentage(_)) {
        return Err(Error::BadRequest(
            "a percentage is for all devices or a group, not for one device".to_owned(),
        ));
    }
    may_change(transaction, caller, flag, Takes::Active).await?;
    if scope == "group" {
        group_exists(transaction, &caller.project, scope_id).await?;
    }
    Ok(needs)
}

/// Stores the flag's setting at one target, or with `None` removes it.
async fn write_setting(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    flag: &str,
    (scope, scope_id): (&str, &str),
    text: Option<&str>,
) -> Result<(), Error> {
    match text {
        Some(text) => {
            write_settings(transaction, project, &[(flag, scope, scope_id, text)]).await?;
        }
        None => {
            sqlx::query(
                "DELETE FROM settings
                 WHERE project = $1 AND flag = $2 AND scope = $3 AND scope_id = $4",
            )
            .bind(project)
            .bind(flag)
            .bind(scope)
            .bind(scope_id)
            .execute(&mut **transaction)
            .await?;
        }
    }
    Ok(())
}

/// Stores settings in one statement, since a file can have one for each device of a fleet.
/// Each is the flag, the scope, its ID and the value.
async fn write_settings(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    settings: &[(&str, &str, &str, &str)],
) -> Result<(), Error> {
    let settings: Vec<Value> = settings
        .iter()
        .map(|(flag, scope, id, value)| json!({"flag": flag, "scope": scope, "id": id, "value": value}))
        .collect();
    // SQLite needs the WHERE to tell the conflict clause from a join's.
    sqlx::query(
        "INSERT INTO settings (flag, scope, scope_id, value, project)
         SELECT json_extract(value, '$.flag'), json_extract(value, '$.scope'),
             json_extract(value, '$.id'), json_extract(value, '$.value'), $1
         FROM json_each($2) WHERE true
         ON CONFLICT (project, flag, scope, scope_id) DO UPDATE SET value = excluded.value",
    )
    .bind(project)
    .bind(json!(settings).to_string())
    .execute(&mut **transaction)
    .await?;
    Ok(())
}

/// Sets, or with `unset` removes, the flag's setting at one level. `scope_id` is empty for
/// all devices. A percentage is for all devices or a group, and needs what `on` there needs.
async fn set(
    api: &Api,
    caller: &Caller,
    flag: &str,
    scope: &str,
    scope_id: &str,
    value: SettingValue,
) -> Answer {
    let mut transaction = api.begin().await?;
    let needs = may_set(&mut transaction, caller, flag, scope, scope_id, value).await?;
    let text = value.stored();
    let text = text.as_deref();
    let mut detail = json!({"flag": flag, "scope": scope, "value": text.unwrap_or("unset")});
    match scope {
        "group" => detail["group"] = json!(scope_id),
        "device" => detail["device"] = json!(scope_id),
        _ => {}
    }
    let target = (scope, scope_id);
    let change =
        hooks::setting_change(&mut transaction, &caller.project, flag, target, text).await?;
    let asking = Proposed::new(flag, "set_setting", detail.clone(), change);
    let (mut transaction, caller) = api
        .decided(transaction, caller, needs, vec![asking])
        .await?;
    write_setting(&mut transaction, &caller.project, flag, target, text).await?;
    api.log(&mut transaction, &caller, "set_setting", detail)
        .await?;
    transaction.commit().await?;
    no_content()
}

async fn set_all(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
    Body(setting): Body<NewSetting>,
) -> Answer {
    let Path(name) = name?;
    set(&api, &caller, &name, "all", "", setting.value).await
}

async fn set_group(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    path: Result<Path<(String, String)>, PathRejection>,
    Body(setting): Body<NewSetting>,
) -> Answer {
    let Path((name, group)) = path?;
    set(&api, &caller, &name, "group", &group, setting.value).await
}

async fn set_device(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    path: Result<Path<(String, String)>, PathRejection>,
    Body(setting): Body<NewSetting>,
) -> Answer {
    let Path((name, device)) = path?;
    set(&api, &caller, &name, "device", &device, setting.value).await
}

// Disable and enable: IOF-34, IOF-70, IOF-71, IOF-72.

/// Refuses whatever disabling the flag would be refused for.
async fn may_disable(
    transaction: &mut Transaction<'static, Any>,
    caller: &Caller,
    flag: &str,
) -> Result<(), Error> {
    unlimited(caller, Permission::FlagsDisable)?;
    may_change(transaction, caller, flag, Takes::NotDropped).await
}

async fn is_disabled(
    connection: &mut sqlx::AnyConnection,
    project: &str,
    flag: &str,
) -> Result<bool, sqlx::Error> {
    let disabled: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM disabled_flags WHERE project = $1 AND flag = $2")
            .bind(project)
            .bind(flag)
            .fetch_optional(connection)
            .await?;
    Ok(disabled.is_some())
}

/// Disables the flag, or keeps who disabled it and when.
async fn write_disabled(
    transaction: &mut Transaction<'static, Any>,
    caller: &Caller,
    flag: &str,
    now: i64,
) -> Result<(), Error> {
    sqlx::query(
        "INSERT INTO disabled_flags (flag, disabled_by, disabled_at, project) VALUES ($1, $2, $3, $4)
         ON CONFLICT (project, flag) DO NOTHING",
    )
    .bind(flag)
    .bind(&caller.name)
    .bind(now)
    .bind(&caller.project)
    .execute(&mut **transaction)
    .await?;
    Ok(())
}

/// Disables the flag. That is an override: the flag's settings stay as they are. Disabling it
/// again keeps who first disabled it and when.
async fn disable(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
) -> Answer {
    let Path(name) = name?;
    let mut transaction = api.begin().await?;
    may_disable(&mut transaction, &caller, &name).await?;
    write_disabled(&mut transaction, &caller, &name, (api.clock)()).await?;
    api.log(
        &mut transaction,
        &caller,
        "disable_flag",
        json!({"flag": name}),
    )
    .await?;
    transaction.commit().await?;
    no_content()
}

/// Refuses whatever enabling it would be refused for before a hook is asked, and
/// returns what the change needs.
async fn may_enable<'a>(
    transaction: &mut Transaction<'static, Any>,
    caller: &Caller,
    flag: &'a str,
) -> Result<Needs<'a>, Error> {
    const PERMISSIONS: &[Permission] = &[Permission::FlagsDisable];
    // Enabling a flag closed as kept turns it on for every device that declares it.
    const KEPT: &[Permission] = &[Permission::FlagsDisable, Permission::FlagsSetAll];
    let mut needs = Needs::of_flag(PERMISSIONS, Reach::Unlimited, flag, Takes::NotDropped);
    needs.access(transaction, caller).await?;
    may_change(transaction, caller, flag, Takes::NotDropped).await?;
    let state = lifecycle::state_of(transaction, &caller.project, flag).await?;
    if state.as_deref().and_then(resolve::closed) == Some(resolve::Outcome::Kept) {
        needs.permissions = KEPT;
        needs.access(transaction, caller).await?;
    }
    if !is_disabled(transaction, &caller.project, flag).await? {
        return Err(Error::Conflict(format!(
            "the flag \"{flag}\" is not disabled"
        )));
    }
    Ok(needs)
}

/// Enables the flag. Unless `restore_on_enable` is set, it also deletes the flag's settings at
/// every level, keeping its limits, and ends its freeze, so the flag stays off until an
/// operator sets it again. A
/// flag closed as kept is on again and keeps its settings, which it does not use (IOF-71).
/// A flag that is not disabled is refused, so enabling it by mistake cannot clear its settings.
async fn enable(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
) -> Answer {
    let Path(name) = name?;
    let mut transaction = api.begin().await?;
    let needs = may_enable(&mut transaction, &caller, &name).await?;
    // The state can't change while the hooks decide: the change is then refused.
    let state = lifecycle::state_of(&mut transaction, &caller.project, &name).await?;
    let closed = state.as_deref().and_then(resolve::closed).is_some();
    let keeps = api.restore_on_enable || closed;
    let asked = json!({"flag": name, "settings_kept": keeps});
    let asking = Proposed::new(&name, "enable_flag", asked, Change::Enable);
    let (mut transaction, caller) = api
        .decided(transaction, &caller, needs, vec![asking])
        .await?;
    sqlx::query("DELETE FROM disabled_flags WHERE project = $1 AND flag = $2")
        .bind(&caller.project)
        .bind(&name)
        .execute(&mut *transaction)
        .await?;
    // The devices a freeze keeps are who gets the flag as much as its settings are.
    let unfrozen = !keeps && freezes::end(&mut transaction, &caller.project, &name).await?;
    let cleared = if keeps {
        0
    } else {
        sqlx::query("DELETE FROM settings WHERE project = $1 AND flag = $2")
            .bind(&caller.project)
            .bind(&name)
            .execute(&mut *transaction)
            .await?
            .rows_affected()
    };
    let mut detail = json!({"flag": name, "settings_kept": keeps, "settings_cleared": cleared});
    if unfrozen {
        detail["unfrozen"] = json!(true);
    }
    api.log(&mut transaction, &caller, "enable_flag", detail)
        .await?;
    transaction.commit().await?;
    if unfrozen {
        api.clear_freezes();
    }
    no_content()
}

// Retries: IOF-116, IOF-117.

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewRetry {
    #[serde(default)]
    device: Option<String>,
}

/// Refuses whatever this retry would be refused for before a hook is asked, and returns
/// what the change needs.
async fn may_retry<'a>(
    transaction: &mut Transaction<'static, Any>,
    caller: &Caller,
    flag: &'a str,
    device: Option<&'a str>,
) -> Result<Needs<'a>, Error> {
    let reach = device.map_or(Reach::Any, Reach::Device);
    const PERMISSIONS: &[Permission] = &[Permission::FlagsRetry];
    let needs = Needs::of_flag(PERMISSIONS, reach, flag, Takes::NotDropped);
    needs.access(transaction, caller).await?;
    may_change(transaction, caller, flag, Takes::NotDropped).await?;
    Ok(needs)
}

/// Retries the flag on one device, or on every device IoF knows reverted it that the
/// caller reaches.
async fn retry(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    name: Result<Path<String>, PathRejection>,
    Body(asked): Body<NewRetry>,
) -> Answer {
    let Path(name) = name?;
    let mut transaction = api.begin().await?;
    let device = asked.device.as_deref();
    let needs = may_retry(&mut transaction, &caller, &name, device).await?;
    let asking = json!({"flag": name, "device": asked.device});
    let asking = Proposed::new(&name, "retry", asking, Change::Retry);
    let (mut transaction, caller) = api
        .decided(transaction, &caller, needs, vec![asking])
        .await?;
    let now = (api.clock)();
    let retried = reports::retry(
        &mut transaction,
        &caller.project,
        &name,
        asked.device.as_deref(),
        caller.groups.as_deref(),
        &caller.name,
        now,
    )
    .await
    .map_err(Error::Internal)?;
    let detail = json!({"flag": name, "device": asked.device, "retried": retried});
    api.log(&mut transaction, &caller, "retry", detail).await?;
    transaction.commit().await?;
    Ok(Json(json!({"retried": retried})).into_response())
}

// Groups: IOF-6.

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewGroup {
    name: String,
}

async fn write_group(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    name: &str,
    now: i64,
) -> Result<(), Error> {
    sqlx::query("INSERT INTO groups (name, created_at, project) VALUES ($1, $2, $3)")
        .bind(name)
        .bind(now)
        .bind(project)
        .execute(&mut **transaction)
        .await
        .map_err(|error| unique(error, format!("a group named \"{name}\" already exists")))?;
    Ok(())
}

async fn create_group(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    Body(group): Body<NewGroup>,
) -> Answer {
    unlimited(&caller, Permission::GroupsManage)?;
    named("group", &group.name)?;
    let now = (api.clock)();
    let mut transaction = api.begin().await?;
    write_group(&mut transaction, &caller.project, &group.name, now).await?;
    let created = json!({"name": group.name, "created_at": now});
    api.log(&mut transaction, &caller, "create_group", created.clone())
        .await?;
    transaction.commit().await?;
    Ok((StatusCode::CREATED, Json(created)).into_response())
}

/// Removes a group, and its devices or conditions, as long as nothing names it: a flag's
/// setting or percentage, whose removal can turn a flag on and goes to the decision hooks
/// (IOF-221), a key's or person's limit, which would otherwise reach nothing (IOF-367), and
/// a standing exclusion, whose removal is the admin's and the decision hooks' (IOF-400).
/// A group IoF made from a field's values is made again at the next check-in with its
/// value.
async fn remove_group(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    group: Result<Path<String>, PathRejection>,
) -> Answer {
    let Path(group) = group?;
    unlimited(&caller, Permission::GroupsManage)?;
    let mut transaction = api.begin().await?;
    group_exists(&mut transaction, &caller.project, &group).await?;
    let flags: Vec<String> = sqlx::query_scalar(
        "SELECT flag FROM settings WHERE project = $1 AND scope = 'group' AND scope_id = $2 \
         ORDER BY flag",
    )
    .bind(&caller.project)
    .bind(&group)
    .fetch_all(&mut *transaction)
    .await?;
    if !flags.is_empty() {
        let named: Vec<String> = flags.iter().map(|flag| format!("\"{flag}\"")).collect();
        return Err(Error::Conflict(format!(
            "the flags {} have a setting for the group \"{group}\": unset them first",
            named.join(", ")
        )));
    }
    let limited: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM api_keys k
                 WHERE k.project = $1 AND k.revoked_at IS NULL AND k.groups IS NOT NULL
                   AND EXISTS (SELECT 1 FROM json_each(k.groups) g WHERE g.value = $2))
              + (SELECT count(*) FROM person_access p
                 WHERE p.project = $1 AND p.groups IS NOT NULL
                   AND EXISTS (SELECT 1 FROM json_each(p.groups) g WHERE g.value = $2))",
    )
    .bind(&caller.project)
    .bind(&group)
    .fetch_one(&mut *transaction)
    .await?;
    if limited > 0 {
        return Err(Error::Conflict(format!(
            "{limited} keys or people are limited to the group \"{group}\": change their \
             access first"
        )));
    }
    if crate::standing::of_group(&mut transaction, &caller.project, &group)
        .await?
        .is_some()
    {
        return Err(Error::Conflict(format!(
            "the group \"{group}\" is a standing exclusion, which keeps its devices off every \
             flag: an admin removes the exclusion first"
        )));
    }
    sqlx::query("DELETE FROM groups WHERE project = $1 AND name = $2")
        .bind(&caller.project)
        .bind(&group)
        .execute(&mut *transaction)
        .await?;
    api.log(
        &mut transaction,
        &caller,
        "remove_group",
        json!({"group": group}),
    )
    .await?;
    transaction.commit().await?;
    no_content()
}

const GROUPS: List = List {
    table: "groups",
    id: text("t.name"),
    sorts: &[
        ("name", text("t.name")),
        ("created_at", number("t.created_at")),
    ],
    searched: &["t.name"],
};

/// Every group, ordered by name, with its devices. A caller limited to groups sees only
/// its own.
async fn list_groups(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    given: Parameters,
) -> Answer {
    allowed(roles::permission(&caller, Permission::DevicesRead))?;
    let mut asked = Listing::new(GROUPS, parameters(given)?);
    let project = asked.bind(caller.project.as_str());
    asked.only(format!("t.project = {project}"));
    if let Some(own) = &caller.groups {
        let own = asked.bind_all(own);
        asked.only(format!("t.name IN {own}"));
    }
    let mut connection = api.pool.acquire().await?;
    let page = asked.page(&mut connection).await?;
    let groups: Vec<(String, i64, Bit, Option<String>)> = sqlx::query_as(
        "SELECT name, created_at, match_any, made_by FROM groups WHERE project = $1 \
         ORDER BY name",
    )
    .bind(&caller.project)
    .fetch_all(&mut *connection)
    .await?;
    // Only those of the page's groups: a search must not read the whole fleet's.
    let on_page = serde_json::to_string(&page.ids).expect("a list of strings is JSON");
    let members: Vec<(String, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT group_name, device_id FROM group_members WHERE project = $1 AND {}
         ORDER BY device_id",
        database::of_groups(&connection, "$2")
    )))
    .bind(&caller.project)
    .bind(&on_page)
    .fetch_all(&mut *connection)
    .await?;
    let mut devices: HashMap<String, Vec<String>> = HashMap::new();
    for (group, device) in members {
        devices.entry(group).or_default().push(device);
    }
    let mut conditions = fields::group_conditions(&mut connection, &caller.project).await?;
    let listed: Vec<Value> = page
        .of(groups, |(name, ..)| Key::from(name.as_str()))
        .into_iter()
        .map(|(name, created_at, Bit(any), made_by)| {
            let devices = devices.remove(&name).unwrap_or_default();
            let mut group = json!({"name": name, "created_at": created_at, "devices": devices});
            if let Some(made_by) = made_by {
                group["made_by"] = json!(made_by);
            }
            if let (Some(conditions), Some(group)) =
                (conditions.remove(&name), group.as_object_mut())
            {
                group.extend(conditions::shown(&conditions, any));
            }
            group
        })
        .collect();
    Ok(Json(page.answer("groups", listed)).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Members {
    devices: Vec<String>,
}

/// Replaces the devices the group lists.
async fn write_group_devices(
    transaction: &mut Transaction<'static, Any>,
    project: &str,
    group: &str,
    devices: &[String],
) -> Result<(), Error> {
    sqlx::query("DELETE FROM group_devices WHERE project = $1 AND group_name = $2")
        .bind(project)
        .bind(group)
        .execute(&mut **transaction)
        .await?;
    // One statement, since a group can list a fleet. SQLite needs the WHERE to tell the
    // conflict clause from a join's.
    sqlx::query(
        "INSERT INTO group_devices (group_name, device_id, project)
         SELECT $1, value, $2 FROM json_each($3) WHERE true ON CONFLICT DO NOTHING",
    )
    .bind(group)
    .bind(project)
    .bind(json!(devices).to_string())
    .execute(&mut **transaction)
    .await?;
    Ok(())
}

/// Replaces the group's devices. A device need not have checked in yet. One that leaves a
/// standing exclusion's group is the admin's and the decision hooks' (IOF-400).
async fn set_group_devices(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    group: Result<Path<String>, PathRejection>,
    Body(members): Body<Members>,
) -> Answer {
    let Path(group) = group?;
    unlimited(&caller, Permission::GroupsManage)?;
    if members.devices.iter().any(|device| device.is_empty()) {
        return Err(Error::BadRequest("a device ID cannot be empty".to_owned()));
    }
    let project = caller.project.as_str();
    let mut regrouping = standing::Regrouping::new(&api, &caller, "set_group_devices");
    let (mut transaction, caller) = loop {
        let mut written = regrouping.begin().await?;
        let transaction = &mut written;
        group_exists(transaction, project, &group).await?;
        fields::lists_devices(transaction, project, &group).await?;
        write_group_devices(transaction, project, &group, &members.devices).await?;
        if let Some(done) = regrouping.written(written).await? {
            break done;
        }
    };
    let detail = json!({"group": group, "devices": members.devices});
    api.log(&mut transaction, &caller, "set_group_devices", detail)
        .await?;
    transaction.commit().await?;
    no_content()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MemberChanges {
    #[serde(default)]
    add: Vec<String>,
    #[serde(default)]
    remove: Vec<String>,
}

/// Each of `devices` once, in the order given.
fn once(devices: &[String]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    devices
        .iter()
        .filter(|device| seen.insert(device.as_str()))
        .cloned()
        .collect()
}

/// Adds devices to the group's list and removes others from it. Only the devices that
/// joined or left are logged, each way in an entry of its own, so an ID that was there
/// already, or was not, changes nothing. Removing one from a standing exclusion's group is
/// the admin's and the decision hooks' (IOF-400).
async fn change_group_devices(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    group: Result<Path<String>, PathRejection>,
    Body(changes): Body<MemberChanges>,
) -> Answer {
    let Path(group) = group?;
    unlimited(&caller, Permission::GroupsManage)?;
    let (add, remove) = (once(&changes.add), once(&changes.remove));
    if add.iter().chain(&remove).any(|device| device.is_empty()) {
        return Err(Error::BadRequest("a device ID cannot be empty".to_owned()));
    }
    let removing: std::collections::HashSet<&str> = remove.iter().map(String::as_str).collect();
    if let Some(both) = add.iter().find(|device| removing.contains(device.as_str())) {
        return Err(Error::BadRequest(format!(
            "the device \"{both}\" cannot be both added and removed"
        )));
    }
    let project = caller.project.as_str();
    let mut regrouping = standing::Regrouping::new(&api, &caller, "change_group_devices");
    let (mut transaction, caller, added, removed) = loop {
        let mut written = regrouping.begin().await?;
        let transaction = &mut written;
        group_exists(transaction, project, &group).await?;
        fields::lists_devices(transaction, project, &group).await?;
        // What the statements themselves changed, so that of two calls at once that add or
        // remove the same device only one logs it.
        let mut added: std::collections::HashSet<String> = std::collections::HashSet::new();
        if !add.is_empty() {
            added = sqlx::query_scalar(
                "INSERT INTO group_devices (group_name, device_id, project)
                 SELECT $1, value, $2 FROM json_each($3) WHERE true
                 ON CONFLICT DO NOTHING RETURNING device_id",
            )
            .bind(&group)
            .bind(project)
            .bind(json!(add).to_string())
            .fetch_all(&mut **transaction)
            .await?
            .into_iter()
            .collect();
        }
        let mut removed: std::collections::HashSet<String> = std::collections::HashSet::new();
        if !remove.is_empty() {
            removed = sqlx::query_scalar(
                "DELETE FROM group_devices WHERE project = $1 AND group_name = $2
                 AND device_id IN (SELECT value FROM json_each($3)) RETURNING device_id",
            )
            .bind(project)
            .bind(&group)
            .bind(json!(remove).to_string())
            .fetch_all(&mut **transaction)
            .await?
            .into_iter()
            .collect();
        }
        if let Some((transaction, caller)) = regrouping.written(written).await? {
            break (transaction, caller, added, removed);
        }
    };
    // In the order given.
    let added: Vec<String> = add
        .into_iter()
        .filter(|device| added.contains(device))
        .collect();
    let removed: Vec<String> = remove
        .into_iter()
        .filter(|device| removed.contains(device))
        .collect();
    if !added.is_empty() {
        let detail = json!({"group": group, "devices": added});
        api.log(&mut transaction, &caller, "add_group_devices", detail)
            .await?;
    }
    if !removed.is_empty() {
        let detail = json!({"group": group, "devices": removed});
        api.log(&mut transaction, &caller, "remove_group_devices", detail)
            .await?;
    }
    transaction.commit().await?;
    Ok(Json(json!({"added": added.len(), "removed": removed.len()})).into_response())
}

const MEMBERS: List = List {
    table: "group_members",
    id: text("t.device_id"),
    sorts: &[("id", text("t.device_id"))],
    searched: &["t.device_id"],
};

/// The group's devices, those that have not checked in yet among them, each with what it
/// reported, as the list of devices shows it.
async fn list_group_devices(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    group: Result<Path<String>, PathRejection>,
    given: Parameters,
) -> Answer {
    let Path(group) = group?;
    allowed(roles::permission(&caller, Permission::DevicesRead))?;
    // Who is in another group is not for a caller limited to groups to learn.
    allowed(roles::group(&caller, &group))?;
    let mut asked = Listing::new(MEMBERS, parameters(given)?);
    let project = asked.bind(caller.project.as_str());
    let name = asked.bind(group.as_str());
    asked.only(format!("t.project = {project} AND t.group_name = {name}"));
    let mut connection = api.pool.acquire().await?;
    let found: Option<String> =
        sqlx::query_scalar("SELECT name FROM groups WHERE project = $1 AND name = $2")
            .bind(&caller.project)
            .bind(&group)
            .fetch_optional(&mut *connection)
            .await?;
    if found.is_none() {
        return Err(Error::NotFound(format!("no group is named \"{group}\"")));
    }
    let page = asked.page(&mut connection).await?;
    let mut members = Vec::with_capacity(page.ids.len());
    for id in &page.ids {
        let Key::Text(id) = id else { continue };
        let device = reports::device(&mut connection, &caller.project, id)
            .await
            .map_err(Error::Internal)?;
        let shown = match device {
            Some(device) => view(&mut connection, &caller.project, &device).await?,
            None => Value::Null,
        };
        members.push(json!({"id": id, "device": shown}));
    }
    Ok(Json(page.answer("devices", members)).into_response())
}

// Devices: IOF-20 to IOF-22, IOF-81, IOF-95, IOF-126.

/// A device as operators see it: what it reported, and for each flag IoF has, how
/// resolution decides it and whether a change is pending.
async fn view(
    connection: &mut sqlx::AnyConnection,
    project: &str,
    device: &Device,
) -> Result<Value, Error> {
    let inputs = load_inputs(connection, project, device).await?;
    let flags: Vec<Value> = inputs
        .iter()
        .map(|(name, inputs)| {
            let resolution = resolve::resolve(inputs);
            let reported = device.flags.iter().find(|flag| &flag.name == name);
            let (outcome, level) = describe(resolution);
            let runs_on = reported.is_some_and(|flag| {
                matches!(
                    flag.state,
                    iof_protocol::report::FlagState::OnTrial | iof_protocol::report::FlagState::Confirmed
                )
            });
            json!({
                "name": name,
                "resolution": outcome,
                "level": level,
                "state": reported.map(|flag| state_text(flag.state)),
                "confirmed_by_condition": reported.is_some_and(|flag| flag.confirmed_by_condition),
                "waiting_for_restart": reported.is_some_and(|flag| flag.waiting_for_restart),
                "revert_reason": reported.and_then(|flag| flag.revert_reason.map(revert_reason_text)),
                "revert_number": reported.and_then(|flag| flag.revert_number),
                "retry": reported.and_then(|flag| flag.retry),
                "pending": resolution != Resolution::Unsupported && resolution.is_on() != runs_on,
            })
        })
        .collect();
    let unknown: Vec<&str> = device
        .declared
        .iter()
        .flatten()
        .map(|declared| declared.name.as_str())
        .filter(|name| !inputs.iter().any(|(known, _)| known == name))
        .collect();
    let carried = fields::of_device(connection, project, &device.id).await?;
    let mut shown = json!({
        "id": device.id,
        "first_check_in": device.first_check_in,
        "last_check_in": device.last_check_in,
        "firmware_version": device.firmware_version,
        "hardware_revision": device.hardware_revision,
        "protocol_version": device.protocol_version.map(|(major, minor)| [major, minor]),
        "key_ids": device.key_ids,
        "held_set": device.held_set,
        "full_report_requested": device.full_report_requested,
        "refusal": device.refusal.map(|refusal| json!({"set": refusal.set, "reason": refusal_text(refusal.reason)})),
        "flags": flags,
        "unknown_flags": unknown,
    });
    let missing = must_know::missing(connection, project, &device.id).await?;
    if !missing.is_empty() {
        shown["missing_fields"] = json!(missing);
    }
    // The standing exclusion that keeps the device off every flag (IOF-400).
    if let Some(group) = crate::standing::holding(connection, project, &device.id).await? {
        shown["standing_exclusion"] = json!(group);
    }
    if !carried.is_empty() {
        shown["fields"] = json!(carried);
        shown["field_sources"] =
            Value::Object(fields::sources_of_device(connection, project, &device.id).await?);
    }
    Ok(shown)
}

/// The resolution as the API names it, and the level whose setting decided it.
fn describe(resolution: Resolution) -> (&'static str, Option<&'static str>) {
    let level = |level: Level| match level {
        Level::Device => "device",
        Level::MissingField => "missing_field",
        Level::Group => "group",
        Level::AllDevices => "all_devices",
        Level::Closed => "closed",
        Level::Frozen => "frozen",
        Level::Standing => "standing",
    };
    match resolution {
        Resolution::Unsupported => ("unsupported", None),
        Resolution::Dropped => ("dropped", None),
        Resolution::Disabled => ("disabled", None),
        Resolution::OutsideHardwareLimits => ("outside_hardware_limits", None),
        Resolution::Reverted => ("reverted", None),
        Resolution::OutsideFirmwareLimits(by) => ("outside_firmware_limits", Some(level(by))),
        Resolution::On(by) => ("on", Some(level(by))),
        Resolution::Off(by) => ("off", by.map(level)),
    }
}

async fn read_device(
    connection: &mut sqlx::AnyConnection,
    project: &str,
    id: &str,
) -> Result<Device, Error> {
    reports::device(connection, project, id)
        .await
        .map_err(Error::Internal)?
        .ok_or_else(|| Error::NotFound(format!("no device has the ID \"{id}\"")))
}

const DEVICES: List = List {
    table: "devices",
    id: text("t.id"),
    sorts: &[
        ("id", text("t.id")),
        ("first_check_in", number("t.first_check_in")),
        ("last_check_in", number("t.last_check_in")),
    ],
    searched: &["t.id", "t.firmware_version", "t.hardware_revision"],
};

/// The devices the caller reaches that the request's `health`, `firmware`, `hardware`,
/// `group`, `keeps`, `flag`, `state` and `field` leave.
fn devices_asked(
    connection: &AnyConnection,
    caller: &Caller,
    given: Vec<(String, String)>,
) -> Result<Listing, Error> {
    let mut list = Listing::new(DEVICES, given);
    let project = list.bind(caller.project.as_str());
    list.only(format!("t.project = {project}"));
    if let Some(own) = &caller.groups {
        let own = serde_json::to_string(own).expect("names are JSON");
        let own = list.bind(own.as_str());
        list.only(format!(
            "t.id IN (SELECT device_id FROM group_members WHERE project = {project} AND {})",
            database::of_groups(connection, &own)
        ));
    }
    if let Some(health) = list.take("health")? {
        let reverted = "EXISTS (SELECT 1 FROM device_flags f WHERE f.project = t.project \
                        AND f.device_id = t.id AND f.state = 'reverted')";
        let refused = "EXISTS (SELECT 1 FROM device_sets s WHERE s.project = t.project \
                       AND s.device_id = t.id AND s.refusal_reason IS NOT NULL)";
        list.only(match health.as_str() {
            "ok" => format!("NOT {reverted} AND NOT {refused}"),
            "reverted" => reverted.to_owned(),
            "refused" => refused.to_owned(),
            _ => {
                return Err(Error::BadRequest(
                    "health is ok, reverted or refused".to_owned(),
                ));
            }
        });
    }
    for (parameter, column) in [
        ("firmware", "t.firmware_version"),
        ("hardware", "t.hardware_revision"),
    ] {
        if let Some(value) = list.take(parameter)? {
            let value = list.bind(value.as_str());
            list.only(format!("{column} = {value}"));
        }
    }
    if let Some(group) = list.take("group")? {
        // Who is in another group is not for a caller limited to groups to learn.
        allowed(roles::group(caller, &group))?;
        let group = list.bind(group.as_str());
        list.only(format!(
            "t.id IN (SELECT device_id FROM group_members \
             WHERE project = {project} AND group_name = {group})"
        ));
    }
    if let Some(flag) = list.take("keeps")? {
        let flag = list.bind(flag.as_str());
        list.only(format!(
            "t.id IN (SELECT y.device_id FROM frozen_flags z JOIN frozen_devices y \
                 ON y.project = z.project AND y.flag = z.flag AND y.number = z.number \
             WHERE z.project = {project} AND z.flag = {flag})"
        ));
    }
    let flag = list.take("flag")?;
    let state = list.take("state")?;
    if let Some(flag) = flag {
        let mut reported = String::new();
        if let Some(state) = state {
            if !["off", "on_trial", "confirmed", "reverted"].contains(&state.as_str()) {
                return Err(Error::BadRequest(
                    "state is off, on_trial, confirmed or reverted".to_owned(),
                ));
            }
            reported = format!(" AND state = {}", list.bind(state.as_str()));
        }
        let flag = list.bind(flag.as_str());
        list.only(format!(
            "t.id IN (SELECT device_id FROM device_flags \
             WHERE project = {project} AND flag = {flag}{reported})"
        ));
    } else if state.is_some() {
        return Err(Error::BadRequest("state needs a flag".to_owned()));
    }
    if let Some(field) = list.take("field")? {
        let (name, value) = field
            .split_once('=')
            .ok_or_else(|| Error::BadRequest("field is NAME=VALUE".to_owned()))?;
        let name = list.bind(name);
        let value = list.bind(value);
        list.only(format!(
            "t.id IN (SELECT device_id FROM device_values \
             WHERE project = {project} AND name = {name} AND value = {value})"
        ));
    }
    Ok(list)
}

/// Lists every device the caller reaches.
async fn list_devices(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    given: Parameters,
) -> Answer {
    allowed(roles::permission(&caller, Permission::DevicesRead))?;
    let given = parameters(given)?;
    let mut connection = api.pool.acquire().await?;
    let asked = devices_asked(&connection, &caller, given)?;
    let page = asked.page(&mut connection).await?;
    let mut devices = Vec::with_capacity(page.ids.len());
    for id in &page.ids {
        let Key::Text(id) = id else { continue };
        // A device removed since the page was read is left out.
        let Some(device) = reports::device(&mut connection, &caller.project, id)
            .await
            .map_err(Error::Internal)?
        else {
            continue;
        };
        devices.push(view(&mut connection, &caller.project, &device).await?);
    }
    Ok(Json(page.answer("devices", devices)).into_response())
}

async fn show_device(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    id: Result<Path<String>, PathRejection>,
) -> Answer {
    let Path(id) = id?;
    reaching(&api, &caller, Permission::DevicesRead, &id).await?;
    let mut connection = api.pool.acquire().await?;
    let device = read_device(&mut connection, &caller.project, &id).await?;
    Ok(Json(view(&mut connection, &caller.project, &device).await?).into_response())
}

/// Removes the device's record, its settings, its group membership and its field values
/// (IOF-95), which one that never checked in may have too. Change
/// log entries that name it stay.
async fn remove_device(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    id: Result<Path<String>, PathRejection>,
) -> Answer {
    let Path(id) = id?;
    let needs = Needs {
        permissions: &[Permission::DevicesRemove],
        reach: Reach::Device(&id),
        flag: None,
    };
    let mut transaction = api.begin().await?;
    needs.access(&mut transaction, &caller).await?;
    // Removing the device removes its own settings, which can turn a flag on (IOF-221).
    let asking = hooks::unmasked(&mut transaction, &caller.project, &id).await?;
    let asked: Vec<String> = asking.iter().map(|asking| asking.flag.clone()).collect();
    let (mut transaction, caller) = api.decided(transaction, &caller, needs, asking).await?;
    // A setting made while the hooks decided may unmask a flag none was asked about.
    let now = hooks::unmasked(&mut transaction, &caller.project, &id).await?;
    if now.iter().any(|now| !asked.contains(&now.flag)) {
        return Err(Error::Conflict(format!(
            "the settings of the device \"{id}\" changed while its decision hooks were deciding; \
             try again"
        )));
    }
    reports::mark_declared_by(&mut transaction, &caller.project, &id).await?;
    let mut removed = 0;
    for statement in [
        "DELETE FROM devices WHERE id = $1 AND project = $2",
        "DELETE FROM settings WHERE scope = 'device' AND scope_id = $1 AND project = $2",
        "DELETE FROM group_devices WHERE device_id = $1 AND project = $2",
        "DELETE FROM device_fields WHERE device_id = $1 AND project = $2",
    ] {
        removed += sqlx::query(statement)
            .bind(&id)
            .bind(&caller.project)
            .execute(&mut *transaction)
            .await?
            .rows_affected();
    }
    if removed == 0 {
        return Err(Error::NotFound(format!("no device has the ID \"{id}\"")));
    }
    api.log(
        &mut transaction,
        &caller,
        "remove_device",
        json!({"device": id}),
    )
    .await?;
    transaction.commit().await?;
    no_content()
}

/// Asks the device for a full report in its next flag set (IOF-126).
async fn request_report(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    id: Result<Path<String>, PathRejection>,
) -> Answer {
    let Path(id) = id?;
    reaching(&api, &caller, Permission::DevicesRequestReport, &id).await?;
    let mut transaction = api.begin().await?;
    let asked =
        sqlx::query("UPDATE devices SET full_report_requested = 1 WHERE project = $1 AND id = $2")
            .bind(&caller.project)
            .bind(&id)
            .execute(&mut *transaction)
            .await?;
    if asked.rows_affected() == 0 {
        return Err(Error::NotFound(format!("no device has the ID \"{id}\"")));
    }
    api.log(
        &mut transaction,
        &caller,
        "request_full_report",
        json!({"device": id}),
    )
    .await?;
    transaction.commit().await?;
    Ok(StatusCode::ACCEPTED.into_response())
}

// Keys: IOF-41, IOF-73, IOF-120, IOF-160, IOF-161, IOF-233, IOF-239.

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewKey {
    name: String,
    kind: Kind,
    #[serde(default)]
    role: Option<Role>,
    #[serde(default)]
    groups: Option<Vec<String>>,
    #[serde(default)]
    own_flags: bool,
    #[serde(default)]
    install_admin: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewAccess {
    role: Role,
    #[serde(default)]
    groups: Option<Vec<String>>,
    #[serde(default)]
    own_flags: bool,
}

impl From<NewAccess> for Access {
    fn from(access: NewAccess) -> Self {
        Self {
            role: access.role,
            groups: access.groups,
            own_flags: access.own_flags,
        }
    }
}

/// The API's answer to a refused key change.
fn key_error(error: keys::Error) -> Error {
    match error {
        keys::Error::EmptyName
        | keys::Error::RoleNeeded
        | keys::Error::ConnectorAccess
        | keys::Error::NoGroups => Error::BadRequest(error.to_string()),
        keys::Error::NameInUse(_) | keys::Error::InstallAccess => {
            Error::Conflict(error.to_string())
        }
        keys::Error::NotFound(_) | keys::Error::UnknownGroup(_) | keys::Error::UnknownRole(_) => {
            Error::NotFound(error.to_string())
        }
        other => Error::Internal(other.to_string()),
    }
}

/// Refuses a caller without `keys.manage`, or that would manage the key with this ID
/// while it reaches beyond the caller's limits. A key of another project is not there, and
/// an install admin key is managed only by an install admin.
async fn manages(api: &Api, caller: &Caller, id: i64) -> Result<keys::Reach, Error> {
    allowed(roles::permission(caller, Permission::KeysManage))?;
    let mut connection = api.pool.acquire().await?;
    let key = keys::reach(&mut connection, id).await.map_err(key_error)?;
    if key.install_admin {
        allowed(roles::install_admin(caller))?;
    } else if key.project != caller.project {
        return Err(key_error(keys::Error::NotFound(id)));
    }
    allowed(roles::key_within(
        caller,
        &format!("the key {id}"),
        key.groups.as_deref(),
        key.own_flags,
    ))?;
    Ok(key)
}

/// Refuses a caller that would give access beyond its own: limits wider than its own, or a
/// role with a permission it does not hold (IOF-175).
async fn gives(api: &Api, caller: &Caller, access: &Access) -> Result<(), Error> {
    allowed(roles::key_within(
        caller,
        "the new access",
        access.groups.as_deref(),
        access.own_flags,
    ))?;
    let mut connection = api.pool.acquire().await?;
    let permissions = roles::permissions_of(&mut connection, &caller.project, &access.role)
        .await?
        .ok_or_else(|| key_error(keys::Error::UnknownRole(access.role.as_str().to_owned())))?;
    allowed(roles::holds(
        caller,
        &permissions,
        &format!("to give the role \"{}\"", access.role.as_str()),
    ))
}

/// Creates a key and returns it, the only time anyone sees it.
async fn create_key(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    Body(key): Body<NewKey>,
) -> Answer {
    if key.install_admin {
        return create_install_key(&api, &caller, key).await;
    }
    allowed(roles::permission(&caller, Permission::KeysManage))?;
    let access = key.role.map(|role| Access {
        role,
        groups: key.groups.clone(),
        own_flags: key.own_flags,
    });
    match &access {
        Some(access) => gives(&api, &caller, access).await?,
        None => allowed(roles::key_within(
            &caller,
            "the new access",
            key.groups.as_deref(),
            key.own_flags,
        ))?,
    }
    if access.is_none() && (key.groups.is_some() || key.own_flags) {
        return Err(key_error(match key.kind {
            Kind::Operator => keys::Error::RoleNeeded,
            Kind::Connector => keys::Error::ConnectorAccess,
        }));
    }
    let mut transaction = api.begin().await?;
    let (id, token) = keys::create_in(
        &mut transaction,
        &caller.project,
        &key.name,
        key.kind,
        access.as_ref(),
        &caller.name,
        (api.clock)(),
    )
    .await
    .map_err(key_error)?;
    let created = keys::list(&mut transaction, &caller.project, false)
        .await
        .map_err(key_error)?
        .into_iter()
        .find(|listed| listed.id == id)
        .expect("the key was just created");
    let mut answer = json!({
        "id": id,
        "name": created.name,
        "kind": created.kind,
        "role": created.role,
        "groups": created.groups,
        "own_flags": created.own_flags,
    });
    api.log(&mut transaction, &caller, "create_key", answer.clone())
        .await?;
    transaction.commit().await?;
    answer["key"] = json!(token);
    Ok((StatusCode::CREATED, Json(answer)).into_response())
}

/// Creates an install admin key (IOF-239), which only an install admin may.
async fn create_install_key(api: &Api, caller: &Caller, key: NewKey) -> Answer {
    allowed(roles::install_admin(caller))?;
    let other_access = key.kind != Kind::Operator
        || key.role.is_some_and(|role| role != Role::Admin)
        || key.groups.is_some()
        || key.own_flags;
    if other_access {
        return Err(Error::BadRequest(
            "an install admin key is an operator key with the admin role and no limits".to_owned(),
        ));
    }
    let mut transaction = api.begin().await?;
    let (id, token) =
        keys::create_install_admin(&mut transaction, &key.name, &caller.name, (api.clock)())
            .await
            .map_err(key_error)?;
    let mut answer = json!({
        "id": id,
        "name": key.name,
        "kind": "operator",
        "role": Role::Admin,
        "groups": null,
        "own_flags": false,
        "install_admin": true,
    });
    api.log_install(&mut transaction, caller, "create_key", answer.clone())
        .await?;
    transaction.commit().await?;
    answer["key"] = json!(token);
    Ok((StatusCode::CREATED, Json(answer)).into_response())
}

const KEYS: List = List {
    table: "api_keys",
    id: number("t.id"),
    sorts: &[
        ("id", number("t.id")),
        ("name", text("t.name")),
        ("created_at", number("t.created_at")),
    ],
    searched: &["t.name"],
};

/// Lists every key the caller manages: all of them, or for a limited caller, those within
/// its limits. An install admin also sees the install admin keys.
async fn list_keys(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    given: Parameters,
) -> Answer {
    allowed(roles::permission(&caller, Permission::KeysManage))?;
    let mut asked = Listing::new(KEYS, parameters(given)?);
    let mut connection = api.pool.acquire().await?;
    let listed: Vec<keys::Listed> =
        keys::list(&mut connection, &caller.project, caller.install_admin)
            .await
            .map_err(key_error)?
            .into_iter()
            .filter(|key| roles::within(&caller, key.groups.as_deref(), key.own_flags))
            .collect();
    let managed: Vec<i64> = listed.iter().map(|key| key.id).collect();
    asked.only_numbers("t.id", &managed);
    if let Some(revoked) = asked.take_bool("revoked")? {
        let not = if revoked { "NOT " } else { "" };
        asked.only(format!("t.revoked_at IS {not}NULL"));
    }
    let page = asked.page(&mut connection).await?;
    let listed = page.of(listed, |key| Key::Number(key.id));
    Ok(Json(page.answer("keys", listed)).into_response())
}

/// Replaces an operator key's role and limits.
async fn set_key_access(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    id: Result<Path<i64>, PathRejection>,
    Body(access): Body<NewAccess>,
) -> Answer {
    let Path(id) = id?;
    if manages(&api, &caller, id).await?.install_admin {
        return Err(key_error(keys::Error::InstallAccess));
    }
    let access = Access::from(access);
    gives(&api, &caller, &access).await?;
    let mut transaction = api.begin().await?;
    keys::set_access(&mut transaction, id, &access)
        .await
        .map_err(key_error)?;
    let set = keys::list(&mut transaction, &caller.project, false)
        .await
        .map_err(key_error)?
        .into_iter()
        .find(|listed| listed.id == id)
        .expect("the key was just changed");
    let detail = json!({
        "id": id, "name": set.name, "role": set.role, "groups": set.groups,
        "own_flags": set.own_flags,
    });
    api.log(&mut transaction, &caller, "set_key_access", detail)
        .await?;
    transaction.commit().await?;
    no_content()
}

/// Revokes a key. Any key may revoke itself, with no permission; `keys.manage` revokes the
/// keys the caller manages. A person's ID is not a key's, so a person has no key of its own to revoke.
async fn revoke_key(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    id: Result<Path<i64>, PathRejection>,
) -> Answer {
    let Path(id) = id?;
    let install_admin = if caller.is_key(id) {
        caller.install_admin
    } else {
        manages(&api, &caller, id).await?.install_admin
    };
    let mut transaction = api.begin().await?;
    keys::revoke(&mut transaction, id, (api.clock)())
        .await
        .map_err(key_error)?;
    let key = teams::Party {
        kind: teams::Kind::Key,
        id,
    };
    let name = teams::name(&mut transaction, key)
        .await
        .map_err(|error| Error::Internal(error.to_string()))?;
    let detail = json!({"id": id, "name": name});
    if install_admin {
        api.log_install(&mut transaction, &caller, "revoke_key", detail)
            .await?;
    } else {
        api.log(&mut transaction, &caller, "revoke_key", detail)
            .await?;
    }
    transaction.commit().await?;
    no_content()
}

// People: IOF-160, IOF-161, IOF-164, IOF-193, IOF-233.

/// The API's answer to a refused change to a person.
fn person_error(error: people::Error) -> Error {
    match error {
        people::Error::NotFound(_) => Error::NotFound(error.to_string()),
        people::Error::Access(error) => key_error(error),
        people::Error::InstallAdmin(_) => Error::Conflict(error.to_string()),
        people::Error::Database(message) => Error::Internal(message),
    }
}

const PEOPLE: List = List {
    table: "people",
    id: number("t.id"),
    sorts: &[
        ("id", number("t.id")),
        ("name", text("t.name")),
        ("first_sign_in", number("t.first_sign_in")),
        ("last_sign_in", number("t.last_sign_in")),
    ],
    searched: &["t.name", "t.subject"],
};

/// Lists every person the caller manages: all of them, or for a limited caller, those
/// within its limits.
async fn list_people(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    given: Parameters,
) -> Answer {
    allowed(roles::permission(&caller, Permission::PeopleManage))?;
    let mut asked = Listing::new(PEOPLE, parameters(given)?);
    let mut connection = api.pool.acquire().await?;
    let listed: Vec<people::Listed> = people::list(&mut connection, &caller.project)
        .await
        .map_err(person_error)?
        .into_iter()
        .filter(|person| roles::within(&caller, person.groups.as_deref(), person.own_flags))
        .collect();
    let managed: Vec<i64> = listed.iter().map(|person| person.id).collect();
    asked.only_numbers("t.id", &managed);
    let page = asked.page(&mut connection).await?;
    let listed = page.of(listed, |person| Key::Number(person.id));
    Ok(Json(page.answer("people", listed)).into_response())
}

/// Sets a person's role and limits in the project, so sign-in no longer takes them from
/// the identity provider there.
async fn set_person_access(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    id: Result<Path<i64>, PathRejection>,
    Body(access): Body<NewAccess>,
) -> Answer {
    let Path(id) = id?;
    allowed(roles::permission(&caller, Permission::PeopleManage))?;
    {
        let mut connection = api.pool.acquire().await?;
        let (groups, own_flags) = people::reach(&mut connection, &caller.project, id)
            .await
            .map_err(person_error)?;
        allowed(roles::key_within(
            &caller,
            &format!("the person {id}"),
            groups.as_deref(),
            own_flags,
        ))?;
    }
    let access = Access::from(access);
    gives(&api, &caller, &access).await?;
    let mut transaction = api.begin().await?;
    people::set_access(&mut transaction, &caller.project, id, &access)
        .await
        .map_err(person_error)?;
    let set = people::list(&mut transaction, &caller.project)
        .await
        .map_err(person_error)?
        .into_iter()
        .find(|listed| listed.id == id)
        .expect("the person was just changed");
    let detail = json!({
        "id": id, "name": set.name, "role": set.role, "groups": set.groups,
        "own_flags": set.own_flags,
    });
    api.log(&mut transaction, &caller, "set_person_access", detail)
        .await?;
    transaction.commit().await?;
    no_content()
}

// The change log: IOF-42.

const CHANGES: List = List {
    table: "change_log",
    id: number("t.id"),
    sorts: &[("id", number("t.id")), ("at", number("t.at"))],
    searched: &["t.key_name", "t.action", "t.detail"],
};

/// The flag an entry of the change log, `t`, is about. Only the entry of a flag's creation
/// names it "name". An index holds these very words, so the two change together.
const ABOUT_FLAG: &str = "CASE t.action WHEN 'create_flag' THEN json_extract(t.detail, '$.name') \
                          ELSE json_extract(t.detail, '$.flag') END";

/// The entries of the project that the request's `flag`, `by` and `action` leave.
fn changes_asked(project: &str, given: Vec<(String, String)>) -> Result<Listing, Error> {
    let mut list = Listing::new(CHANGES, given);
    let project = list.bind(project);
    list.only(format!("t.project = {project}"));
    if let Some(flag) = list.take("flag")? {
        let flag = list.bind(flag.as_str());
        list.only(format!(
            // Two queries rather than an OR, so that each is answered from its index.
            "t.id IN (SELECT t.id FROM change_log t \
                      WHERE t.project = {project} AND {ABOUT_FLAG} = {flag} \
                      UNION ALL \
                      SELECT entry FROM change_log_flags \
                      WHERE project = {project} AND flag = {flag})"
        ));
    }
    for (parameter, column) in [("by", "t.key_name"), ("action", "t.action")] {
        if let Some(value) = list.take(parameter)? {
            let value = list.bind(value.as_str());
            list.only(format!("{column} = {value}"));
        }
    }
    Ok(list)
}

/// Reads the project's log. An import is one entry however many flags it changed, so to a
/// reader that asks about one flag it shows only that flag's changes. A caller limited to groups
/// is refused: entries name devices and groups it does not reach.
async fn change_log(
    State(api): State<Api>,
    Extension(caller): Extension<Caller>,
    given: Parameters,
) -> Answer {
    unlimited(&caller, Permission::ChangeLogRead)?;
    let given = parameters(given)?;
    let flag = given
        .iter()
        .find(|(name, _)| name == "flag")
        .map(|(_, flag)| flag.clone());
    let asked = changes_asked(&caller.project, given)?;
    let mut connection = api.pool.acquire().await?;
    let page = asked.page(&mut connection).await?;
    let ids: Vec<String> = page
        .ids
        .iter()
        .filter_map(|id| match id {
            Key::Number(id) => Some(id.to_string()),
            Key::Text(_) => None,
        })
        .collect();
    let rows: Vec<LogRow> = sqlx::query_as(
        "SELECT id, at, key_name, by_kind, by_id, action, detail FROM change_log
         WHERE project = $1 AND id IN (SELECT CAST(value AS BIGINT) FROM json_each($2))",
    )
    .bind(&caller.project)
    .bind(serde_json::to_string(&ids).expect("a list of strings is JSON"))
    .fetch_all(&mut *connection)
    .await?;
    let rows = page.of(rows, |(id, ..)| Key::Number(*id));
    let mut entries = entries(rows);
    if let Some(flag) = flag.filter(|flag| !flag.is_empty()) {
        for entry in &mut entries {
            if entry["action"].as_str().is_some_and(names_flags) {
                import::only_of(&mut entry["detail"], &flag);
            }
        }
    }
    Ok(Json(page.answer("entries", entries)).into_response())
}

/// A row of a change log: ID, time, who by name, kind and ID, action and detail.
type LogRow = (i64, i64, String, String, Option<i64>, String, String);

/// The entries of a change log, as both logs give them.
fn entries(rows: Vec<LogRow>) -> Vec<Value> {
    rows.into_iter()
        .map(|(id, at, by, by_kind, by_id, action, detail)| {
            let detail: Value = serde_json::from_str(&detail).unwrap_or(Value::String(detail));
            json!({
                "id": id,
                "at": at,
                "by": by,
                "by_kind": by_kind,
                "by_id": by_id,
                "action": action,
                "detail": detail,
            })
        })
        .collect()
}

/// A row of `flag_limits`: flag, kind, value, range_min, range_max.
type StoredLimit = (
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
);

/// Adds one stored limit of a flag to what resolves it.
fn add_limit(inputs: &mut resolve::Inputs, (_, kind, value, min, max): StoredLimit) {
    let version = |text: Option<String>| {
        text.map(|text| Version::parse(&text).expect("the API stores only versions"))
    };
    match kind.as_str() {
        "hardware" => inputs.hardware_limits.extend(value),
        "firmware_exact" => inputs
            .firmware_limits
            .extend(value.map(resolve::Limit::Exact)),
        _ => inputs.firmware_limits.push(resolve::Limit::Range {
            min: version(min),
            max: version(max),
        }),
    }
}

/// Reads what resolution needs for every flag of `project` on `device`, ordered by flag
/// name.
async fn load_inputs(
    connection: &mut sqlx::AnyConnection,
    project: &str,
    device: &Device,
) -> Result<Vec<(String, resolve::Inputs)>, sqlx::Error> {
    use std::collections::HashSet;

    let flags: Vec<(String, String, Bit, Bit)> = sqlx::query_as(
        "SELECT f.name, f.state, z.flag IS NOT NULL, y.flag IS NOT NULL FROM flags f
         LEFT JOIN frozen_flags z ON z.project = f.project AND z.flag = f.name
         LEFT JOIN frozen_devices y ON y.project = z.project AND y.flag = z.flag
             AND y.number = z.number AND y.device_id = $2
         WHERE f.project = $1 ORDER BY f.name",
    )
    .bind(project)
    .bind(&device.id)
    .fetch_all(&mut *connection)
    .await?;
    let disabled: HashSet<String> =
        sqlx::query_scalar("SELECT flag FROM disabled_flags WHERE project = $1")
            .bind(project)
            .fetch_all(&mut *connection)
            .await?
            .into_iter()
            .collect();
    let limits: Vec<StoredLimit> = sqlx::query_as(
        "SELECT flag, kind, value, range_min, range_max FROM flag_limits
         WHERE project = $1 ORDER BY id",
    )
    .bind(project)
    .fetch_all(&mut *connection)
    .await?;
    let settings: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT flag, scope, value FROM settings
         WHERE project = $2 AND (scope = 'all' OR (scope = 'device' AND scope_id = $1)
            OR (scope = 'group' AND scope_id IN
                (SELECT group_name FROM group_members WHERE project = $2 AND device_id = $1)))",
    )
    .bind(&device.id)
    .bind(project)
    .fetch_all(&mut *connection)
    .await?;

    let held = must_know::held(connection, project, &device.id).await?;
    let standing = crate::standing::holding(connection, project, &device.id)
        .await?
        .is_some();

    let mut inputs: HashMap<&str, resolve::Inputs> = flags
        .iter()
        .map(|(name, state, Bit(frozen), Bit(keeps))| {
            let flag = resolve::Inputs {
                declared: device
                    .declared
                    .iter()
                    .flatten()
                    .any(|declared| &declared.name == name),
                standing,
                closed: resolve::closed(state),
                disabled: disabled.contains(name),
                missing_field: held.contains(name),
                frozen: frozen.then_some(*keeps),
                hardware_revision: device.hardware_revision.clone(),
                firmware_version: device.firmware_version.clone(),
                protocol: Protocol::of_reported(device.protocol_version),
                reverted_without_retry: device
                    .flags
                    .iter()
                    .any(|flag| &flag.name == name && flag.reverted_without_retry),
                ..resolve::Inputs::default()
            };
            (name.as_str(), flag)
        })
        .collect();
    for limit in limits {
        if let Some(inputs) = inputs.get_mut(limit.0.as_str()) {
            add_limit(inputs, limit);
        }
    }
    for (flag, scope, value) in settings {
        let setting = || resolve::setting_for(&value, &flag, &device.id);
        let Some(inputs) = inputs.get_mut(flag.as_str()) else {
            continue;
        };
        match scope.as_str() {
            "device" => inputs.device_setting = Some(setting()),
            "group" => {
                let setting = resolve::group_setting_for(&value, &flag, &device.id);
                inputs.group_settings.push(setting);
            }
            _ => inputs.all_devices_setting = Some(setting()),
        }
    }
    Ok(flags
        .iter()
        .map(|(name, ..)| {
            let flag = inputs.remove(name.as_str()).expect("one entry per name");
            (name.clone(), flag)
        })
        .collect())
}
