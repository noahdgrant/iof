//! The one client every source calls its API with. It repeats a call that failed for a
//! reason that can pass, and no other, and its errors never hold a header. See "Calling an
//! API" in design/converters.md.

use std::time::Duration;

use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::{Method, StatusCode, Url};
use serde_json::Value;

use super::source::Secret;
use crate::Error;

/// What a call sends.
enum Body<'a> {
    Json(&'a Value),
    /// Fields encoded as `application/x-www-form-urlencoded`.
    Form(&'a [(&'a str, &'a str)]),
}

/// How long one attempt waits for the whole answer.
const TIMEOUT: Duration = Duration::from_secs(30);

/// How much of a refusal's body an error quotes.
const QUOTED: usize = 200;

/// Signs each attempt of a call just before it is sent, such as with AWS Signature Version
/// 4, which signs the time, the URL and the body. Its errors must name no credential.
pub type Signer = Box<dyn Fn(&mut reqwest::Request) -> Result<(), Error>>;

/// A source's API, at one base URL.
pub struct Api {
    http: reqwest::Client,
    base: String,
    headers: HeaderMap,
    signer: Option<Signer>,
    /// Credentials a path or the base holds, such as an SDK key, which errors hide.
    hidden: Vec<Secret>,
    first_wait: Duration,
}

impl Api {
    /// `url` is the API's base, such as `https://flags.example.net/api`; a path is joined
    /// to it. `first_wait` is the wait before the first repeat, doubled each time.
    pub fn new(url: &str, first_wait: Duration) -> Result<Self, Error> {
        Url::parse(url)
            .ok()
            .filter(|url| matches!(url.scheme(), "http" | "https") && url.has_host())
            .ok_or_else(|| {
                Error::CannotRun(format!("the URL \"{url}\" is not an http or https URL"))
            })?;
        let http = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .build()
            .map_err(|error| Error::CannotRun(format!("cannot set up calls: {error}")))?;
        Ok(Self {
            http,
            base: url.trim_end_matches('/').to_owned(),
            headers: HeaderMap::new(),
            signer: None,
            hidden: Vec::new(),
            first_wait,
        })
    }

    /// Sends a header that is no secret with every call.
    pub fn header(mut self, name: &'static str, value: &str) -> Result<Self, Error> {
        let value = HeaderValue::from_str(value)
            .map_err(|_| Error::CannotRun(format!("the {name} header is not valid")))?;
        self.headers.insert(HeaderName::from_static(name), value);
        Ok(self)
    }

    /// Sends a credential as a header with every call, such as `authorization`.
    pub fn secret_header(mut self, name: &'static str, secret: &Secret) -> Result<Self, Error> {
        let mut value = HeaderValue::from_str(secret.expose()).map_err(|_| {
            Error::CannotRun(format!("the credential for the {name} header is not valid"))
        })?;
        value.set_sensitive(true);
        self.headers.insert(HeaderName::from_static(name), value);
        Ok(self)
    }

    /// Signs every attempt of every call with `signer`.
    pub fn signer(mut self, signer: Signer) -> Self {
        self.signer = Some(signer);
        self
    }

    /// Hides `secret` in every error and every line said on stderr, for a credential a
    /// path holds, such as an SDK key in a CDN's URL.
    pub fn hiding(mut self, secret: &Secret) -> Self {
        self.hidden.push(secret.clone());
        self
    }

    /// GETs `path` and answers its JSON.
    pub async fn get(&self, path: &str) -> Result<Value, Error> {
        self.call(Method::GET, path, None, &[])
            .await?
            .map(|(json, _)| json)
            .map_err(Error::CannotRun)
    }

    /// GETs `path` and answers its JSON, or `None` when the API answers 404, for a thing
    /// that need not be there.
    pub async fn find(&self, path: &str) -> Result<Option<Value>, Error> {
        Ok(self
            .call(Method::GET, path, None, &[])
            .await?
            .ok()
            .map(|(json, _)| json))
    }

    /// POSTs `body` to `path` and answers its JSON. Only for a call that reads, such as a
    /// query, since it may be made more than once.
    pub async fn post(&self, path: &str, body: &Value) -> Result<Value, Error> {
        self.call(Method::POST, path, Some(Body::Json(body)), &[])
            .await?
            .map(|(json, _)| json)
            .map_err(Error::CannotRun)
    }

    /// POSTs `fields` as a form to `path` and answers its JSON, for an API that takes only a
    /// form, such as an OAuth 2 token endpoint. Only for a call that is safe to repeat, as
    /// for `post`.
    pub async fn post_form(&self, path: &str, fields: &[(&str, &str)]) -> Result<Value, Error> {
        self.call(Method::POST, path, Some(Body::Form(fields)), &[])
            .await?
            .map(|(json, _)| json)
            .map_err(Error::CannotRun)
    }

    /// POSTs `body` to `path` with `headers` for this call alone, and answers its JSON and
    /// the answer's headers: for an API that pages with a header, such as a continuation
    /// token. Only for a call that reads, as for `post`.
    pub async fn post_paged(
        &self,
        path: &str,
        body: &Value,
        headers: &[(&'static str, &str)],
    ) -> Result<(Value, HeaderMap), Error> {
        self.call(Method::POST, path, Some(Body::Json(body)), headers)
            .await?
            .map_err(Error::CannotRun)
    }

    /// The call's JSON and the answer's headers, or for a 404 what the API said, with each
    /// hidden credential hidden.
    async fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<Body<'_>>,
        extra: &[(&'static str, &str)],
    ) -> Result<Result<(Value, HeaderMap), String>, Error> {
        match self.attempts(method, path, body, extra).await {
            Ok(Ok(answer)) => Ok(Ok(answer)),
            Ok(Err(failure)) => Ok(Err(self.hide(failure))),
            Err(Error::CannotRun(failure)) => Err(Error::CannotRun(self.hide(failure))),
            Err(other) => Err(other),
        }
    }

    /// `text` with each hidden credential as `[hidden]`.
    fn hide(&self, text: String) -> String {
        self.hidden.iter().fold(text, |text, secret| {
            text.replace(secret.expose(), &secret.to_string())
        })
    }

    async fn attempts(
        &self,
        method: Method,
        path: &str,
        body: Option<Body<'_>>,
        extra: &[(&'static str, &str)],
    ) -> Result<Result<(Value, HeaderMap), String>, Error> {
        let mut headers = self.headers.clone();
        for (name, value) in extra {
            let value = HeaderValue::from_str(value)
                .map_err(|_| Error::CannotRun(format!("the {name} header is not valid")))?;
            headers.insert(HeaderName::from_static(name), value);
        }
        let url = format!("{}/{}", self.base, path.trim_start_matches('/'));
        let mut wait = self.first_wait;
        let mut attempt = 1;
        loop {
            let mut request = self
                .http
                .request(method.clone(), &url)
                .headers(headers.clone());
            match &body {
                Some(Body::Json(json)) => request = request.json(json),
                Some(Body::Form(fields)) => {
                    let encoded: Vec<String> = fields
                        .iter()
                        .map(|(name, value)| format!("{}={}", form(name), form(value)))
                        .collect();
                    request = request
                        .header("content-type", "application/x-www-form-urlencoded")
                        .body(encoded.join("&"));
                }
                None => {}
            }
            let mut request = request
                .build()
                .map_err(|error| Error::CannotRun(format!("cannot call {url}: {error}")))?;
            if let Some(signer) = &self.signer {
                signer(&mut request)?;
            }
            let failure = match self.http.execute(request).await {
                Ok(answer) if answer.status().is_success() => {
                    let headers = answer.headers().clone();
                    return answer
                        .json()
                        .await
                        .map(|json| Ok((json, headers)))
                        .map_err(|error| {
                            Error::CannotRun(format!("{url} answered what is not JSON: {error}"))
                        });
                }
                Ok(answer) => {
                    let status = answer.status();
                    let text = answer.text().await.unwrap_or_default();
                    let quoted: String = text.chars().take(QUOTED).collect();
                    let failure = format!("{url} answered {status}: {quoted}");
                    if status == StatusCode::NOT_FOUND {
                        return Ok(Err(failure));
                    }
                    if !(status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS) {
                        return Err(Error::CannotRun(failure));
                    }
                    failure
                }
                Err(error) if error.is_connect() || error.is_timeout() => {
                    format!("cannot reach {url}: {error}")
                }
                Err(error) => return Err(Error::CannotRun(format!("cannot call {url}: {error}"))),
            };
            if attempt >= iof_client::ATTEMPTS {
                return Err(Error::CannotRun(failure));
            }
            eprintln!(
                "iof: {}; retrying ({} of {})",
                self.hide(failure),
                attempt + 1,
                iof_client::ATTEMPTS
            );
            tokio::time::sleep(wait).await;
            wait *= 2;
            attempt += 1;
        }
    }
}

/// `text` encoded for a form: every byte but a letter, a digit and `-._~` as `%XX`.
fn form(text: &str) -> String {
    const KEPT: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'.')
        .remove(b'_')
        .remove(b'~');
    percent_encoding::utf8_percent_encode(text, KEPT).to_string()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    use axum::Router;
    use axum::http::{HeaderMap, StatusCode};
    use axum::routing::get;
    use serde_json::json;

    use super::{Api, Duration};
    use crate::convert::source::Secret;

    fn run<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(future)
    }

    /// A stand-in that fails with `status` the first `failures` times and then answers.
    async fn stand_in(status: StatusCode, failures: u32) -> (String, Arc<AtomicU32>) {
        let calls = Arc::new(AtomicU32::new(0));
        let counted = calls.clone();
        let router = Router::new().route(
            "/api/flags",
            get(move |headers: HeaderMap| {
                let calls = counted.clone();
                async move {
                    let n = calls.fetch_add(1, Ordering::SeqCst);
                    let token = headers.get("authorization").map(|v| v.to_str().unwrap());
                    if n < failures {
                        (status, axum::Json(json!({"error": "not now"})))
                    } else {
                        (StatusCode::OK, axum::Json(json!({"token": token})))
                    }
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/api", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await });
        (url, calls)
    }

    #[test]
    fn a_call_that_can_pass_is_repeated_with_its_header() {
        run(async {
            let (url, calls) = stand_in(StatusCode::SERVICE_UNAVAILABLE, 2).await;
            let api = Api::new(&url, Duration::ZERO)
                .unwrap()
                .secret_header("authorization", &Secret::new("t0ken".to_owned()))
                .unwrap();
            assert_eq!(api.get("flags").await.unwrap(), json!({"token": "t0ken"}));
            assert_eq!(calls.load(Ordering::SeqCst), 3);
        });
    }

    #[test]
    fn a_refusal_stops_at_once_and_names_no_header() {
        run(async {
            let (url, calls) = stand_in(StatusCode::NOT_FOUND, 1).await;
            let api = Api::new(&url, Duration::ZERO)
                .unwrap()
                .secret_header("authorization", &Secret::new("t0ken".to_owned()))
                .unwrap();
            let error = api.get("/flags").await.unwrap_err().to_string();
            assert!(error.contains("404"), "{error}");
            assert!(!error.contains("t0ken"), "{error}");
            assert_eq!(calls.load(Ordering::SeqCst), 1);
        });
    }

    #[test]
    fn a_signer_signs_each_attempt_and_find_answers_none_for_a_404() {
        run(async {
            let (url, calls) = stand_in(StatusCode::SERVICE_UNAVAILABLE, 1).await;
            let signed = Arc::new(AtomicU32::new(0));
            let counted = signed.clone();
            let api = Api::new(&url, Duration::ZERO)
                .unwrap()
                .signer(Box::new(move |request| {
                    let n = counted.fetch_add(1, Ordering::SeqCst);
                    let value = format!("signed-{n}").parse().unwrap();
                    request.headers_mut().insert("authorization", value);
                    Ok(())
                }));
            assert_eq!(
                api.find("flags").await.unwrap(),
                Some(json!({"token": "signed-1"}))
            );
            assert_eq!(calls.load(Ordering::SeqCst), 2);
            assert_eq!(api.find("nothing").await.unwrap(), None);
            assert_eq!(signed.load(Ordering::SeqCst), 3);
        });
    }

    #[test]
    fn a_form_is_sent_encoded() {
        run(async {
            let router = Router::new().route(
                "/token",
                axum::routing::post(|headers: HeaderMap, body: String| async move {
                    let kind = headers["content-type"].to_str().unwrap().to_owned();
                    axum::Json(json!({"kind": kind, "body": body}))
                }),
            );
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            tokio::spawn(async move { axum::serve(listener, router).await });
            let api = Api::new(&url, Duration::ZERO).unwrap();
            assert_eq!(
                api.post_form("token", &[("grant_type", "a:b c"), ("x", "1&2=3")])
                    .await
                    .unwrap(),
                json!({"kind": "application/x-www-form-urlencoded",
                       "body": "grant_type=a%3Ab%20c&x=1%262%3D3"})
            );
        });
    }

    #[test]
    fn an_error_hides_a_credential_the_path_holds() {
        run(async {
            let (url, _) = stand_in(StatusCode::NOT_FOUND, 1).await;
            let key = Secret::new("sdk-k3y".to_owned());
            let api = Api::new(&url, Duration::ZERO).unwrap().hiding(&key);
            let error = api
                .get("files/sdk-k3y/config")
                .await
                .unwrap_err()
                .to_string();
            assert!(error.contains("files/[hidden]/config"), "{error}");
            assert!(!error.contains("sdk-k3y"), "{error}");
        });
    }

    #[test]
    fn a_call_that_keeps_failing_stops_after_the_attempts() {
        run(async {
            let (url, calls) = stand_in(StatusCode::TOO_MANY_REQUESTS, 10).await;
            let api = Api::new(&url, Duration::ZERO).unwrap();
            assert!(
                api.get("flags")
                    .await
                    .unwrap_err()
                    .to_string()
                    .contains("429")
            );
            assert_eq!(calls.load(Ordering::SeqCst), iof_client::ATTEMPTS);
        });
    }
}
