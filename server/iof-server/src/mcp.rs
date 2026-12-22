//! The MCP server at `/mcp`, over Streamable HTTP (IOF-227). A tool call becomes a request
//! to the operator API's own routes, in this process, with the caller's `Authorization`
//! and `IoF-Project` headers, so a key can do here exactly what it can do there, and each
//! change is in the change log under its name (IOF-228, IOF-229). See `design/mcp.md`.

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, header, request};
use axum::middleware::{self, Next};
use axum::response::Response;
use iof_mcp::{Answer, Backend, Call, Server};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use tower::ServiceExt;

use crate::api::PROJECT_HEADER;
use crate::database::Budget;
use crate::server::within;

/// The operator API's routes, called in this process.
#[derive(Clone)]
struct InProcess {
    api: Router,
}

impl InProcess {
    async fn send(&self, request: Request) -> Response {
        match self.api.clone().oneshot(request).await {
            Ok(response) => response,
            Err(never) => match never {},
        }
    }
}

impl Backend for InProcess {
    async fn call(&self, call: Call, mcp: &iof_mcp::Request) -> Result<Answer, String> {
        let parts = mcp
            .get::<request::Parts>()
            .ok_or("the call came with no HTTP request")?;
        let mut forwarded = caller_headers(&parts.headers);
        if let Some(project) = &call.project {
            let project = HeaderValue::from_str(project)
                .map_err(|_| format!("{project:?} cannot be sent as a project name"))?;
            forwarded.insert(PROJECT_HEADER, project);
        }
        let body = match &call.body {
            Some(body) => {
                forwarded.insert(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("application/json"),
                );
                Body::from(body.to_string())
            }
            None => Body::empty(),
        };
        let request = request_to(&call, forwarded, body)?;
        // MCP serves the call on a task of its own, so the request's budget comes along.
        let response = match parts.extensions.get::<Budget>() {
            Some(budget) => within(budget.clone(), self.send(request)).await,
            None => self.send(request).await,
        };
        let status = response.status().as_u16();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .map_err(|error| format!("the answer broke off: {error}"))?;
        Ok(Answer {
            status,
            body: serde_json::from_slice(&body).ok(),
        })
    }
}

/// The headers that say who is calling and in which project.
fn caller_headers(headers: &HeaderMap) -> HeaderMap {
    let mut kept = HeaderMap::new();
    for name in [header::AUTHORIZATION.as_str(), PROJECT_HEADER] {
        if let (Ok(name), Some(value)) = (
            header::HeaderName::from_bytes(name.as_bytes()),
            headers.get(name),
        ) {
            kept.insert(name, value.clone());
        }
    }
    kept
}

/// What a path segment or a query value keeps: the characters a URL never reads as
/// anything else. A value stays one segment of the path and can't reach another route.
const KEPT: AsciiSet = NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

fn request_to(call: &Call, headers: HeaderMap, body: Body) -> Result<Request, String> {
    let encoded = |text: &str| utf8_percent_encode(text, &KEPT).to_string();
    let mut uri = "/v1".to_owned();
    for part in &call.path {
        uri.push('/');
        uri.push_str(&encoded(part));
    }
    for (number, (name, value)) in call.query.iter().enumerate() {
        uri.push(if number == 0 { '?' } else { '&' });
        uri.push_str(&format!("{}={}", encoded(name), encoded(value)));
    }
    let mut request = Request::builder()
        .method(call.method.as_str())
        .uri(uri)
        .body(body)
        .map_err(|error| format!("the call cannot be made: {error}"))?;
    *request.headers_mut() = headers;
    Ok(request)
}

/// Lets a request through to MCP only with a live operator key that may act in the
/// project it names (IOF-228), as the API judges it: the API's refusal is the answer.
async fn operator(State(api): State<InProcess>, request: Request, next: Next) -> Response {
    let mut check = Request::new(Body::empty());
    *check.headers_mut() = caller_headers(request.headers());
    *check.uri_mut() = axum::http::Uri::from_static("/v1/openapi.json");
    let checked = api.send(check).await;
    if checked.status().is_success() {
        next.run(request).await
    } else {
        checked
    }
}

/// The `/mcp` route over the operator API's routes `api`, which check each call's key.
pub(crate) fn router(api: Router) -> Router {
    let api = InProcess { api };
    // The document is part of this program, and a test makes the tools from it.
    let server = serde_json::from_str(crate::api::OPENAPI)
        .map_err(|error| error.to_string())
        .and_then(|document| Server::new(&document, api.clone()))
        .expect("the OpenAPI document makes tools");
    Router::new()
        .route_service("/mcp", server.into_http_service())
        .route_layer(middleware::from_fn_with_state(api, operator))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The operator API takes no query today, so no tool call can show this.
    #[test]
    fn a_query_is_encoded_into_the_request() {
        let call = Call {
            method: "GET".to_owned(),
            path: vec!["devices".to_owned(), "a b".to_owned()],
            query: vec![
                ("after".to_owned(), "x&y".to_owned()),
                ("limit".to_owned(), "2".to_owned()),
            ],
            project: None,
            body: None,
        };
        let request = request_to(&call, HeaderMap::new(), Body::empty()).unwrap();
        assert_eq!(
            request.uri().to_string(),
            "/v1/devices/a%20b?after=x%26y&limit=2"
        );
    }
}
