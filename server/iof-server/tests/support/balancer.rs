//! A load balancer for the tests of several copies: it asks each copy whether it can serve,
//! as the install guide has an operator set one up, and gives each request to the next copy
//! that said yes. It never tries a request on a second copy, so a request a copy lost shows
//! as 502.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::Response;

/// How often it asks each copy.
const EVERY: Duration = Duration::from_millis(100);
/// How long a copy may take to say it can serve.
const ANSWER: Duration = Duration::from_secs(5);

struct Copy {
    url: String,
    ready: bool,
    answered: usize,
}

#[derive(Clone)]
pub struct Balancer {
    pub url: String,
    copies: Arc<Mutex<Vec<Copy>>>,
}

impl Balancer {
    pub async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let balancer = Self {
            url: format!("http://{}", listener.local_addr().unwrap()),
            copies: Arc::default(),
        };
        let next = Arc::new(AtomicUsize::new(0));
        let client = reqwest::Client::new();
        let serving = balancer.clone();
        let forward = move |method: Method, uri: Uri, headers: HeaderMap, body: Bytes| {
            let (balancer, client) = (serving.clone(), client.clone());
            let turn = next.fetch_add(1, Ordering::SeqCst);
            async move {
                balancer
                    .forward(&client, turn, method, uri, headers, body)
                    .await
            }
        };
        tokio::spawn(async move {
            axum::serve(listener, Router::new().fallback(forward))
                .await
                .unwrap();
        });
        balancer
    }

    /// Adds a copy, which gets requests once it says it can serve.
    pub fn add(&self, url: &str) {
        self.copies.lock().unwrap().push(Copy {
            url: url.to_owned(),
            ready: false,
            answered: 0,
        });
        let (copies, url) = (self.copies.clone(), url.to_owned());
        tokio::spawn(async move {
            // A connection for each question, as a check that finds a copy gone needs.
            let client = reqwest::Client::builder()
                .pool_max_idle_per_host(0)
                .timeout(ANSWER)
                .build()
                .unwrap();
            loop {
                let asked = client.get(format!("{url}/health/ready")).send().await;
                let ready = asked.is_ok_and(|answer| answer.status().is_success());
                for copy in copies.lock().unwrap().iter_mut() {
                    if copy.url == url {
                        copy.ready = ready;
                    }
                }
                // pause: how often a load balancer checks.
                tokio::time::sleep(EVERY).await;
            }
        });
    }

    /// Whether the copy last said it can serve.
    pub fn sends_to(&self, url: &str) -> bool {
        let copies = self.copies.lock().unwrap();
        copies.iter().any(|copy| copy.url == url && copy.ready)
    }

    /// How many requests the copy has answered.
    pub fn answered(&self, url: &str) -> usize {
        let copies = self.copies.lock().unwrap();
        copies.iter().find(|copy| copy.url == url).unwrap().answered
    }

    async fn forward(
        &self,
        client: &reqwest::Client,
        turn: usize,
        method: Method,
        uri: Uri,
        mut headers: HeaderMap,
        body: Bytes,
    ) -> Response {
        let answer = |status: StatusCode, body: Bytes| {
            let mut response = Response::new(Body::from(body));
            *response.status_mut() = status;
            response
        };
        let chosen = {
            let copies = self.copies.lock().unwrap();
            let ready: Vec<&Copy> = copies.iter().filter(|copy| copy.ready).collect();
            match ready.len() {
                0 => None,
                count => Some(ready[turn % count].url.clone()),
            }
        };
        let Some(url) = chosen else {
            return answer(StatusCode::BAD_GATEWAY, "no copy can serve".into());
        };
        headers.remove("host");
        let sent = client
            .request(method, format!("{url}{uri}"))
            .headers(headers)
            .body(body)
            .send()
            .await;
        let whole = match sent {
            Ok(response) => {
                let status = response.status();
                response.bytes().await.map(|body| (status, body))
            }
            Err(error) => Err(error),
        };
        match whole {
            Ok((status, body)) => {
                for copy in self.copies.lock().unwrap().iter_mut() {
                    if copy.url == url {
                        copy.answered += 1;
                    }
                }
                answer(status, body)
            }
            Err(error) => {
                eprintln!("the copy at {url} lost a request: {error:?}");
                answer(StatusCode::BAD_GATEWAY, "the copy lost it".into())
            }
        }
    }
}
