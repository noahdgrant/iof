//! The health check a load balancer reads (IOF-414, IOF-415): whether the process is alive,
//! and whether it can serve and has not been told to stop. See "Health" in the server design.
//!
//! Both answer from memory, so a copy with more requests than it can serve still answers
//! them. What says whether a copy can serve is what it learns beside the requests: on
//! PostgreSQL its [`Member`](crate::cluster::Member), on a connection of its own, and on
//! SQLite [`Health::watch`].

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::Router;
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::get;

/// How often a copy on SQLite reads its database to see that it can.
const TICK: Duration = Duration::from_secs(1);
/// How long that read may take.
const PATIENCE: Duration = Duration::from_secs(5);

/// Whether this copy can serve. It can once it listens, since it has its database and its
/// place in the install by then.
#[derive(Clone)]
pub(crate) struct Health {
    has_database: Arc<AtomicBool>,
    stopping: Arc<AtomicBool>,
}

impl Health {
    pub(crate) fn new() -> Self {
        Self {
            has_database: Arc::new(AtomicBool::new(true)),
            stopping: Arc::default(),
        }
    }

    /// Whether the copy has its database and, on PostgreSQL, its place in the install.
    pub(crate) fn has_database(&self, has: bool) {
        self.has_database.store(has, Ordering::Relaxed);
    }

    /// The copy was told to stop: it says it cannot serve from here on.
    pub(crate) fn stopping(&self) {
        self.stopping.store(true, Ordering::Relaxed);
    }

    fn can_serve(&self) -> bool {
        self.has_database.load(Ordering::Relaxed) && !self.stopping.load(Ordering::Relaxed)
    }

    /// `routes`, whose answers each end their connection once the copy was told to stop. So
    /// a load balancer or connector that keeps connections open sends its next request on
    /// a new one, and few are left idle for the copy to close under a request on its way.
    pub(crate) fn leaving(&self, routes: Router) -> Router {
        let health = self.clone();
        routes.layer(middleware::map_response(move |mut response: Response| {
            if health.stopping.load(Ordering::Relaxed) {
                let close = HeaderValue::from_static("close");
                response.headers_mut().insert(header::CONNECTION, close);
            }
            std::future::ready(response)
        }))
    }

    /// The two routes. They take no key and pass no edge: a load balancer asks from the
    /// address its clients' requests come from, whose rate limit would refuse it, and a
    /// log line for each question would hide the rest.
    pub(crate) fn routes(&self) -> Router {
        let health = self.clone();
        Router::new()
            .route("/health/live", get(async || answer(true)))
            .route(
                "/health/ready",
                get(async move || answer(health.can_serve())),
            )
    }

    /// Reads the SQLite database at `path` until it is dropped, and holds whether it could.
    /// It takes no turn, and a log written ahead lets it read beside any change, so it
    /// never waits for requests.
    pub(crate) async fn watch(&self, path: &Path) {
        let mut database = crate::database::Reader::new(path);
        loop {
            let read = tokio::time::timeout(PATIENCE, database.read())
                .await
                .unwrap_or_else(|_| Err("it did not answer".to_owned()));
            let could = self.has_database.load(Ordering::Relaxed);
            match &read {
                Ok(()) if !could => {
                    eprintln!("iof-server: the database can be read again");
                }
                Err(why) if could => {
                    eprintln!("iof-server: cannot read the database: {why}");
                }
                _ => {}
            }
            self.has_database(read.is_ok());
            tokio::time::sleep(TICK).await;
        }
    }
}

fn answer(yes: bool) -> Response {
    let status = if yes {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (status, [(header::CACHE_CONTROL, "no-store")]).into_response()
}
