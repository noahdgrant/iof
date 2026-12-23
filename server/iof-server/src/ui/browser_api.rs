//! The operator API as the web application calls it from a person's browser: its routes
//! again under `/api`, as the person whose session cookie the request carries, and
//! `/api/session`, which says who that is. See "How it calls the API" in
//! `design/ui.md`.
//!
//! A request that may change something also carries the session's token in the header
//! `X-IoF-CSRF`. Another site can read no answer here and set no such header.

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use axum::{Json, Router};
use serde_json::json;
use tower::ServiceExt;

use super::{Session, Ui, Unanswered, private};
use crate::api;
use crate::config::DEFAULT_UI_REFRESH;
use crate::database::Budget;

/// The header that carries the session's token.
const CSRF_HEADER: &str = "X-IoF-CSRF";

pub(super) fn routes() -> Router<Ui> {
    Router::new()
        .route("/api/session", get(session))
        .route("/api/{*path}", any(operator))
}

/// An error as the operator API says one.
fn error(status: StatusCode, message: &str) -> Response {
    private((status, Json(json!({ "error": message }))).into_response())
}

/// The answer to a request with no session. On a server with sign-in off it says so, which
/// the web application's sign-in page shows.
fn signed_out(sign_in: bool) -> Response {
    let message = "the session has ended; sign in again";
    if sign_in {
        return error(StatusCode::UNAUTHORIZED, message);
    }
    let body = Json(json!({ "error": message, "sign_in": false }));
    private((StatusCode::UNAUTHORIZED, body).into_response())
}

/// The session the request carries, or the answer that says why there is none.
async fn signed_in(ui: &Ui, headers: &HeaderMap, uri: &Uri) -> Result<Session, Response> {
    ui.find_session(headers, uri)
        .await
        .map_err(|unanswered| match unanswered {
            Unanswered::SignedOut => signed_out(ui.sign_in.is_some()),
            Unanswered::NoProject(message) => error(StatusCode::NOT_FOUND, &message),
            Unanswered::Failed(message) => {
                eprintln!("iof-server: web UI: {message}");
                error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "the server could not complete the request",
                )
            }
        })
}

/// `GET /api/session`: the person, as they stand in the project the URL names, the token
/// their changes carry, and how often their pages read again. A route of the UI and not of the operator API.
async fn session(State(ui): State<Ui>, headers: HeaderMap, uri: Uri) -> Response {
    let session = match signed_in(&ui, &headers, &uri).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    let caller = &session.caller;
    let refresh = ui
        .sign_in
        .as_ref()
        .map_or(DEFAULT_UI_REFRESH, |sign_in| sign_in.refresh);
    private(
        Json(json!({
            "name": caller.name,
            "project": caller.project,
            "projects": session.projects,
            "default_project": session.default_project,
            "role": caller.role,
            "permissions": caller.role.map(crate::roles::Role::permissions).unwrap_or_default(),
            "system_admin": caller.system_admin,
            "schedules": session.schedules,
            "refresh_seconds": refresh.as_secs(),
            "webhooks": ui.plugins.options().webhooks.is_some(),
            "csrf": session.csrf(),
        }))
        .into_response(),
    )
}

/// `/api/v1/...`: the operator API's route `/v1/...`, called in this process as the
/// person signed in, so it checks their access as it checks a key's.
async fn operator(State(ui): State<Ui>, request: Request) -> Response {
    let reads = matches!(*request.method(), Method::GET | Method::HEAD);
    // A change goes before check-ins from here, so reading its session does not wait behind
    // a fleet either.
    if !reads && let Some(budget) = request.extensions().get::<Budget>() {
        budget.operator();
    }
    let session = match signed_in(&ui, request.headers(), request.uri()).await {
        Ok(session) => session,
        // IoF's guides and release notes are read signed out too (IOF-396).
        Err(_)
            if request.method() == Method::GET
                && request
                    .uri()
                    .path()
                    .strip_prefix("/api")
                    .is_some_and(api::open_to_anyone) =>
        {
            let router = api::guides_router(&ui.plugins);
            return match router.oneshot(forwarded(request)).await {
                Ok(response) => private(response),
                Err(never) => match never {},
            };
        }
        Err(response) => return response,
    };
    let token = request
        .headers()
        .get(CSRF_HEADER)
        .and_then(|value| value.to_str().ok());
    if !reads && token != Some(session.csrf().as_str()) {
        return error(
            StatusCode::FORBIDDEN,
            &format!("a change needs the session's token in the {CSRF_HEADER} header"),
        );
    }
    let router = api::router_as_hosting(&ui.plugins, session.caller.clone(), Some(&session.token));
    match router.oneshot(forwarded(request)).await {
        Ok(response) => private(response),
        Err(never) => match never {},
    }
}

/// The request as the operator API's router takes it: its path without `/api`, and its
/// query without `project`, which the session has read and a route would refuse. It is a
/// new request, so the router reads its own path parameters and none of this one's.
fn forwarded(request: Request) -> Request {
    let (parts, body) = request.into_parts();
    let path = parts.uri.path();
    let path = path.strip_prefix("/api").unwrap_or(path);
    let query: Vec<&str> = parts
        .uri
        .query()
        .into_iter()
        .flat_map(|query| query.split('&'))
        .filter(|pair| !pair.starts_with("project="))
        .collect();
    let uri = if query.is_empty() {
        path.to_owned()
    } else {
        format!("{path}?{}", query.join("&"))
    };
    let mut forwarded = Request::new(Body::new(body));
    *forwarded.method_mut() = parts.method;
    *forwarded.uri_mut() = uri.parse().expect("a part of a URI is a URI");
    *forwarded.headers_mut() = parts.headers;
    forwarded
}
