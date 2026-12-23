//! The health check a load balancer reads (IOF-414, IOF-415): whether the process is alive,
//! and whether it can serve. See "Health" in the server design.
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
use axum::http::{StatusCode, header};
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
}

impl Health {
    pub(crate) fn new() -> Self {
        Self {
            has_database: Arc::new(AtomicBool::new(true)),
        }
    }

    /// Whether the copy has its database and, on PostgreSQL, its place in the install.
    pub(crate) fn has_database(&self, has: bool) {
        self.has_database.store(has, Ordering::Relaxed);
    }

    fn can_serve(&self) -> bool {
        self.has_database.load(Ordering::Relaxed)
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
            match &read {
                Ok(()) if !self.can_serve() => {
                    eprintln!("iof-server: the database can be read again");
                }
                Err(why) if self.can_serve() => {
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
