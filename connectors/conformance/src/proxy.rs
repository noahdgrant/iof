//! A small HTTP proxy between the connector and the server. It records every request and
//! answer, so a check sees exactly what the connector sent, and it can play an
//! unavailable server by answering 503 to the first check-ins.

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

/// One request the connector made and what it got back.
#[derive(Clone, Debug)]
pub struct Exchange {
    pub method: String,
    /// The path and query as the connector sent them, still percent-encoded.
    pub target: String,
    pub headers: Vec<(String, Vec<u8>)>,
    pub body: Vec<u8>,
    pub status: u16,
    pub answer: Vec<u8>,
}

impl Exchange {
    /// The device ID of a check-in call, decoded, or `None` when the request is not one.
    pub fn check_in_device(&self) -> Option<String> {
        check_in_device(&self.method, &self.target)
    }
}

fn check_in_device(method: &str, target: &str) -> Option<String> {
    if method != "POST" {
        return None;
    }
    let id = target
        .strip_prefix("/connector/v1/devices/")?
        .strip_suffix("/check-ins")?;
    if id.is_empty() || id.contains('/') {
        return None;
    }
    percent_decode(id)
}

fn percent_decode(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&first, tail)) = rest.split_first() {
        if first == b'%' {
            let digits = std::str::from_utf8(tail.get(..2)?).ok()?;
            bytes.push(u8::from_str_radix(digits, 16).ok()?);
            rest = &tail[2..];
        } else {
            bytes.push(first);
            rest = tail;
        }
    }
    String::from_utf8(bytes).ok()
}

struct Shared {
    server: String,
    /// How many more check-ins get 503 before they pass to the server. Other requests
    /// always pass, so they cannot use up the 503s a check-in should get.
    unavailable: Mutex<usize>,
    log: Mutex<Vec<Exchange>>,
    client: reqwest::Client,
}

pub struct Proxy {
    /// Where it listens, as `http://address`. The connector is given this as IoF's URL.
    pub url: String,
    shared: Arc<Shared>,
    task: tokio::task::JoinHandle<()>,
}

impl Proxy {
    /// Listens on a free local port and passes requests to `server`, answering 503 to the
    /// first `unavailable` check-ins.
    pub async fn start(server: &str, unavailable: usize) -> Result<Self, String> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|error| format!("cannot start the proxy: {error}"))?;
        let address = listener
            .local_addr()
            .map_err(|error| format!("cannot start the proxy: {error}"))?;
        let shared = Arc::new(Shared {
            server: server.to_owned(),
            unavailable: Mutex::new(unavailable),
            log: Mutex::new(Vec::new()),
            client: reqwest::Client::new(),
        });
        let app = Router::new().fallback(relay).with_state(shared.clone());
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Ok(Self {
            url: format!("http://{address}"),
            shared,
            task,
        })
    }

    /// Every exchange so far, in the order the requests arrived.
    pub fn log(&self) -> Vec<Exchange> {
        self.shared.log.lock().expect("log").clone()
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn relay(State(shared): State<Arc<Shared>>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let body = to_bytes(body, usize::MAX).await.unwrap_or_default();
    let target = parts
        .uri
        .path_and_query()
        .map_or_else(|| parts.uri.path().to_owned(), |target| target.to_string());
    let headers: Vec<(String, Vec<u8>)> = parts
        .headers
        .iter()
        .map(|(name, value)| (name.to_string(), value.as_bytes().to_vec()))
        .collect();
    let refuse = check_in_device(parts.method.as_str(), &target).is_some() && {
        let mut unavailable = shared.unavailable.lock().expect("unavailable");
        let refuse = *unavailable > 0;
        *unavailable = unavailable.saturating_sub(1);
        refuse
    };
    let (status, answer, content_type) = if refuse {
        (503, Vec::new(), None)
    } else {
        forward(
            &shared,
            &parts.method,
            &target,
            &parts.headers,
            body.to_vec(),
        )
        .await
    };
    shared.log.lock().expect("log").push(Exchange {
        method: parts.method.to_string(),
        target,
        headers,
        body: body.to_vec(),
        status,
        answer: answer.clone(),
    });
    let mut response = (
        StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY),
        Body::from(answer),
    )
        .into_response();
    if let Some(content_type) = content_type {
        response
            .headers_mut()
            .insert(axum::http::header::CONTENT_TYPE, content_type);
    }
    response
}

/// Sends the request on to the server. A server that cannot be reached is a 502.
async fn forward(
    shared: &Shared,
    method: &axum::http::Method,
    target: &str,
    headers: &axum::http::HeaderMap,
    body: Vec<u8>,
) -> (u16, Vec<u8>, Option<axum::http::HeaderValue>) {
    let mut request = shared
        .client
        .request(method.clone(), format!("{}{target}", shared.server))
        .body(body);
    for (name, value) in headers {
        if name != axum::http::header::HOST && name != axum::http::header::CONTENT_LENGTH {
            request = request.header(name, value);
        }
    }
    match request.send().await {
        Ok(response) => {
            let status = response.status().as_u16();
            let content_type = response
                .headers()
                .get(axum::http::header::CONTENT_TYPE)
                .cloned();
            let answer = response
                .bytes()
                .await
                .map(|b| b.to_vec())
                .unwrap_or_default();
            (status, answer, content_type)
        }
        Err(_) => (502, Vec::new(), None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A server that answers every request with 200, standing in for `iof-server`.
    async fn ok_server() -> (String, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let url = format!("http://{}", listener.local_addr().expect("address"));
        let app = Router::new().fallback(|| async { "ok" });
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (url, task)
    }

    #[tokio::test]
    async fn only_check_ins_get_unavailable() {
        let (server, _task) = ok_server().await;
        let proxy = Proxy::start(&server, 1).await.expect("proxy");
        let client = reqwest::Client::new();
        let check_in = format!("{}/connector/v1/devices/x/check-ins", proxy.url);
        client
            .get(format!("{}/health", proxy.url))
            .send()
            .await
            .expect("health");
        client.get(&check_in).send().await.expect("get check-in");
        client.post(&check_in).send().await.expect("first check-in");
        client
            .post(&check_in)
            .send()
            .await
            .expect("second check-in");

        let seen: Vec<(String, String, u16)> = proxy
            .log()
            .into_iter()
            .map(|exchange| (exchange.method, exchange.target, exchange.status))
            .collect();
        let expected = [
            ("GET", "/health", 200),
            ("GET", "/connector/v1/devices/x/check-ins", 200),
            ("POST", "/connector/v1/devices/x/check-ins", 503),
            ("POST", "/connector/v1/devices/x/check-ins", 200),
        ]
        .map(|(method, target, status)| (method.to_owned(), target.to_owned(), status));
        assert_eq!(seen, expected);
    }
}
