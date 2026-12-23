//! The copy's metrics, in Prometheus's text format, on an address of their own that
//! `metrics_listen` gives (IOF-410). See "Metrics" in the server design.
//!
//! Counting touches memory alone, and so does reading the page: what only the database
//! knows is read beside it, on a timer. No label holds anything a fleet or an operator
//! names, so the page does not grow with either.

use std::net::SocketAddr;
use std::os::fd::{AsFd, OwnedFd};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::Request;
use axum::http::{Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use hyper_util::rt::TokioIo;
use prometheus::{
    Gauge, Histogram, HistogramOpts, HistogramVec, IntCounterVec, IntGauge, IntGaugeVec, Opts,
    Registry, TextEncoder,
};
use rustix::process::{Resource, getrlimit};
use sqlx::AnyPool;
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;

use crate::database::Pool;

/// How often what waits in the database is counted, and how long a count may take.
const COUNT_EVERY: Duration = Duration::from_secs(10);

/// How long the endpoint waits after it could not accept a connection.
const ACCEPT_AGAIN: Duration = Duration::from_millis(100);

/// Where the waits for the database are timed, by what they wait for.
#[derive(Clone)]
pub(crate) struct Waits {
    /// For a serving connection and, where a transaction begins, for its turn.
    pub requests: Histogram,
    /// For a connection to authenticate a caller on.
    pub authentication: Histogram,
    /// For a plugin's turn among the copies.
    pub plugin_turns: Histogram,
}

/// What a copy counts.
#[derive(Clone)]
pub struct Metrics {
    registry: Registry,
    requests: IntCounterVec,
    check_ins: Histogram,
    waits: Waits,
    in_use: IntGaugeVec,
    connections: IntGaugeVec,
    open_connections: IntGauge,
    open_files_limit: Gauge,
    waiting: IntGaugeVec,
}

impl Metrics {
    /// Metrics whose histograms tell times apart up to `longest`, the request timeout.
    pub fn new(longest: Duration) -> Result<Self, String> {
        Self::registered(longest).map_err(|error| format!("cannot set up the metrics: {error}"))
    }

    fn registered(longest: Duration) -> Result<Self, prometheus::Error> {
        let buckets = buckets(longest);
        let gauges =
            |name: &str, help: &str, label: &str| IntGaugeVec::new(Opts::new(name, help), &[label]);
        let waits = HistogramVec::new(
            HistogramOpts::new(
                "iof_database_wait_seconds",
                "How long each wait for the database took, those that ran out included",
            )
            .buckets(buckets.clone()),
            &["pool"],
        )?;
        let metrics = Self {
            registry: Registry::new(),
            requests: IntCounterVec::new(
                Opts::new(
                    "iof_requests_total",
                    "Requests answered, by HTTP status, check-ins apart from the rest",
                ),
                &["request", "status"],
            )?,
            check_ins: Histogram::with_opts(
                HistogramOpts::new(
                    "iof_check_in_duration_seconds",
                    "How long each check-in answered 200 took",
                )
                .buckets(buckets),
            )?,
            waits: Waits {
                requests: waits.with_label_values(&["requests"]),
                authentication: waits.with_label_values(&["authentication"]),
                plugin_turns: waits.with_label_values(&["plugin_turns"]),
            },
            in_use: gauges(
                "iof_database_connections_in_use",
                "Database connections in use now",
                "pool",
            )?,
            connections: gauges(
                "iof_database_connections",
                "Database connections the copy holds",
                "pool",
            )?,
            open_connections: IntGauge::new(
                "iof_open_connections",
                "Connections open to the copy's APIs, each an open file",
            )?,
            open_files_limit: Gauge::new(
                "iof_open_files_limit",
                "How many files the copy may have open",
            )?,
            waiting: gauges(
                "iof_queue_waiting",
                "What waits in the install's queues, the same on every copy; absent while it \
                 cannot be read",
                "queue",
            )?,
        };
        let registry = &metrics.registry;
        registry.register(Box::new(metrics.requests.clone()))?;
        registry.register(Box::new(metrics.check_ins.clone()))?;
        registry.register(Box::new(waits))?;
        registry.register(Box::new(metrics.in_use.clone()))?;
        registry.register(Box::new(metrics.connections.clone()))?;
        registry.register(Box::new(metrics.open_connections.clone()))?;
        registry.register(Box::new(metrics.open_files_limit.clone()))?;
        registry.register(Box::new(metrics.waiting.clone()))?;
        // A series that begins at its first refusal has no rate to alert on.
        for request in ["check_in", "other"] {
            for status in ["408", "429", "503"] {
                metrics.requests.with_label_values(&[request, status]);
            }
        }
        Ok(metrics)
    }

    pub(crate) fn waits(&self) -> Waits {
        self.waits.clone()
    }

    /// Counts what `edge` answers, its own refusals included, and times its check-ins.
    pub fn counting(&self, edge: Router) -> Router {
        let metrics = self.clone();
        edge.layer(middleware::from_fn(move |request: Request, next: Next| {
            let metrics = metrics.clone();
            async move {
                let check_in = is_check_in(request.uri().path());
                let started = Instant::now();
                let response = next.run(request).await;
                metrics.answered(check_in, response.status(), started.elapsed());
                response
            }
        }))
    }

    fn answered(&self, check_in: bool, status: StatusCode, took: Duration) {
        let request = if check_in { "check_in" } else { "other" };
        self.requests
            .with_label_values(&[request, status.as_str()])
            .inc();
        if check_in && status == StatusCode::OK {
            self.check_ins.observe(took.as_secs_f64());
        }
    }

    /// The page, as it stands now. It waits for nothing.
    pub fn page(&self, pool: &Pool, open_connections: usize) -> String {
        for (name, in_use, connections) in pool.usage() {
            let labels = &[name];
            self.in_use.with_label_values(labels).set(in_use.into());
            self.connections
                .with_label_values(labels)
                .set(connections.into());
        }
        self.open_connections
            .set(i64::try_from(open_connections).unwrap_or(i64::MAX));
        #[allow(clippy::cast_precision_loss)]
        self.open_files_limit.set(
            getrlimit(Resource::Nofile)
                .current
                .map_or(f64::INFINITY, |limit| limit as f64),
        );
        // It fails only on a metric with no name or no value, which none here is.
        TextEncoder::new()
            .encode_to_string(&self.registry.gather())
            .unwrap_or_default()
    }

    /// Counts what waits in the database on `reads`, connections that only read and that no
    /// request waits for, again and again.
    async fn count_queues(&self, reads: &AnyPool) {
        let mut failing = false;
        loop {
            let failure = self.count_queues_once(reads).await.err();
            if let Some(why) = &failure
                && !failing
            {
                eprintln!("iof-server: cannot count what waits for the metrics: {why}");
            }
            failing = failure.is_some();
            tokio::time::sleep(COUNT_EVERY).await;
        }
    }

    /// Counts once. A count that fails or takes too long leaves no value, not an old one.
    async fn count_queues_once(&self, reads: &AnyPool) -> Result<(), String> {
        let counting = sqlx::query_as(
            "SELECT (SELECT count(*) FROM webhook_deliveries WHERE state = 'pending'),
                    (SELECT count(*) FROM plugin_events)",
        )
        .fetch_one(reads);
        let counted: Result<(i64, i64), String> =
            match tokio::time::timeout(COUNT_EVERY, counting).await {
                Ok(counted) => counted.map_err(|error| error.to_string()),
                Err(_) => Err("the database did not answer".to_owned()),
            };
        match counted {
            Ok((deliveries, events)) => {
                let waiting = |queue| self.waiting.with_label_values(&[queue]);
                waiting("webhook_deliveries").set(deliveries);
                waiting("plugin_events").set(events);
                Ok(())
            }
            Err(why) => {
                self.waiting.reset();
                Err(why)
            }
        }
    }
}

/// Upper bounds that double from a millisecond until they reach `longest`, which the
/// operator sets, so no fixed maximum hides how long a slow answer took.
fn buckets(longest: Duration) -> Vec<f64> {
    let mut bounds = vec![0.001];
    let mut last = 0.001;
    while last < longest.as_secs_f64() {
        last *= 2.0;
        bounds.push(last);
    }
    bounds
}

fn is_check_in(path: &str) -> bool {
    path.starts_with("/connector/v1/devices/") && path.ends_with("/check-ins")
}

/// The address the metrics are served on.
pub(crate) struct Endpoint {
    listener: TcpListener,
    address: SocketAddr,
    /// A file held open for nothing but to be given up, so a copy at its limit on open
    /// files can still accept one connection here.
    spare: Mutex<Option<OwnedFd>>,
}

impl Endpoint {
    pub(crate) async fn bind(address: SocketAddr) -> Result<Self, String> {
        let failed =
            |error: std::io::Error| format!("cannot serve the metrics on {address}: {error}");
        let listener = TcpListener::bind(address).await.map_err(failed)?;
        let endpoint = Self {
            address: listener.local_addr().map_err(failed)?,
            listener,
            spare: Mutex::default(),
        };
        endpoint.keep_spare();
        Ok(endpoint)
    }

    pub(crate) fn address(&self) -> SocketAddr {
        self.address
    }

    /// Serves `metrics` until the tasks returned are dropped. `apis` counts the connections
    /// to the APIs, and `reads` is what the queues are counted on.
    pub(crate) fn serve(
        self,
        metrics: Metrics,
        pool: Pool,
        reads: AnyPool,
        apis: axum_server::Handle<SocketAddr>,
    ) -> JoinSet<()> {
        let mut serving = JoinSet::new();
        let counting = metrics.clone();
        serving.spawn(async move { counting.count_queues(&reads).await });
        let page = Arc::new(move || metrics.page(&pool, apis.connection_count()));
        serving.spawn(Arc::new(self).accept_all(page));
        serving
    }

    async fn accept_all(self: Arc<Self>, page: Arc<impl Fn() -> String + Send + Sync + 'static>) {
        loop {
            let stream = self.accept().await;
            let (endpoint, page) = (self.clone(), page.clone());
            tokio::spawn(async move {
                answer(stream, &*page).await;
                // With no wait since the connection closed, so its file is taken before
                // the APIs' listener can have it.
                endpoint.keep_spare();
            });
        }
    }

    /// The next connection. At the limit on open files the spare file is given up for it,
    /// again with no wait between.
    async fn accept(&self) -> TcpStream {
        loop {
            match self.listener.accept().await {
                Ok((stream, _)) => return stream,
                Err(_) if self.spare().take().is_some() => {}
                Err(_) => {
                    tokio::time::sleep(ACCEPT_AGAIN).await;
                    self.keep_spare();
                }
            }
        }
    }

    fn spare(&self) -> std::sync::MutexGuard<'_, Option<OwnedFd>> {
        self.spare.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn keep_spare(&self) {
        let mut spare = self.spare();
        if spare.is_none() {
            *spare = self.listener.as_fd().try_clone_to_owned().ok();
        }
    }
}

/// How long a reader of the metrics has to send its request and take the answer.
const READER: Duration = Duration::from_secs(10);

/// Answers the one request of a connection, and closes it.
async fn answer(stream: TcpStream, page: &(impl Fn() -> String + Sync)) {
    let service = hyper::service::service_fn(async |request| {
        Ok::<_, std::convert::Infallible>(respond(&request, page))
    });
    let connection = hyper::server::conn::http1::Builder::new()
        .keep_alive(false)
        .serve_connection(TokioIo::new(stream), service);
    // A reader that has gone, or is too slow, is owed nothing.
    let _ = tokio::time::timeout(READER, connection).await;
}

fn respond<B>(request: &hyper::Request<B>, page: impl Fn() -> String) -> Response {
    if request.uri().path() != "/metrics" {
        return StatusCode::NOT_FOUND.into_response();
    }
    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        return (
            StatusCode::METHOD_NOT_ALLOWED,
            [(header::ALLOW, "GET, HEAD")],
        )
            .into_response();
    }
    ([(header::CONTENT_TYPE, prometheus::TEXT_FORMAT)], page()).into_response()
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::routing::get;
    use tower::ServiceExt;

    use super::*;
    use crate::database::{opened, short_reads};

    const LONGEST: Duration = Duration::from_secs(30);

    fn has(page: &str, line: &str) -> bool {
        page.lines().any(|at| at == line)
    }

    /// Each refusal the edge or a route gives is counted by its status, and is no check-in
    /// answered.
    #[tokio::test]
    async fn each_refusal_is_counted_by_its_status() {
        let (_dir, pool, _) = opened().await;
        let metrics = Metrics::new(LONGEST).unwrap();
        for status in [408, 429, 503] {
            let status = StatusCode::from_u16(status).unwrap();
            let edge = metrics.counting(Router::new().fallback(get(move || async move { status })));
            for path in ["/connector/v1/devices/d/check-ins", "/v1/flags"] {
                let request = Request::get(path).body(Body::empty()).unwrap();
                edge.clone().oneshot(request).await.unwrap();
            }
        }

        let page = metrics.page(&pool, 0);

        for request in ["check_in", "other"] {
            for status in ["408", "429", "503"] {
                let line =
                    format!("iof_requests_total{{request=\"{request}\",status=\"{status}\"}} 1");
                assert!(has(&page, &line), "no {line} in {page}");
            }
        }
        assert!(has(&page, "iof_check_in_duration_seconds_count 0"));
    }

    /// Each wait is timed once, one that ran out included.
    #[tokio::test]
    async fn each_wait_for_the_database_is_timed() {
        let (_dir, pool, _) = opened().await;
        let metrics = Metrics::new(LONGEST).unwrap();
        let pool = pool
            .timed_waits(Duration::from_millis(50))
            .measured(metrics.waits());
        pool.read().await.unwrap().commit().await.unwrap();
        drop(pool.reading().await.unwrap());
        drop(pool.authenticating().await.unwrap());
        let held = pool.raw().acquire().await.unwrap();
        pool.timed(pool.read()).await.unwrap_err();
        drop(held);

        let page = metrics.page(&pool, 0);

        for line in [
            "iof_database_wait_seconds_count{pool=\"requests\"} 3",
            "iof_database_wait_seconds_count{pool=\"authentication\"} 1",
        ] {
            assert!(has(&page, line), "no {line} in {page}");
        }
    }

    /// What waits is counted while every serving connection is taken, and a count that
    /// fails leaves no value.
    #[tokio::test]
    async fn what_waits_is_counted_beside_the_requests_and_dropped_when_it_cannot_be() {
        let (_dir, pool, _) = opened().await;
        let mut writing = pool.writing().await;
        for statement in [
            "INSERT INTO webhooks (id, project, url, events, secret, created_at)
             SELECT 1, name, 'https://a.example', '[]', $1, 1 FROM projects LIMIT 1",
            "INSERT INTO webhook_deliveries
                 (webhook, event_id, type, body, created_at, state, next_attempt_at)
             VALUES (1, 'a', 't', '{}', 1, 'pending', 1), (1, 'b', 't', '{}', 1, 'pending', 1),
                    (1, 'c', 't', '{}', 1, 'delivered', 1)",
        ] {
            let mut query = sqlx::query(statement);
            if statement.contains("$1") {
                query = query.bind(vec![0_u8; 32]);
            }
            query.execute(&mut writing).await.unwrap();
        }
        let metrics = Metrics::new(LONGEST).unwrap();
        let reads = short_reads(pool.connect_options());
        let mut held = vec![pool.raw().acquire().await.unwrap()];
        if let Some(kept) = pool.kept_for_changes() {
            held.push(kept.acquire().await.unwrap());
        }

        metrics.count_queues_once(&reads).await.unwrap();
        let counted = metrics.page(&pool, 0);
        reads.close().await;
        metrics.count_queues_once(&reads).await.unwrap_err();
        let failed = metrics.page(&pool, 0);

        for line in [
            "iof_queue_waiting{queue=\"webhook_deliveries\"} 2",
            "iof_queue_waiting{queue=\"plugin_events\"} 0",
        ] {
            assert!(has(&counted, line), "no {line} in {counted}");
        }
        assert!(!failed.contains("iof_queue_waiting{"), "{failed}");
    }

    /// The last bound is no shorter than the request timeout, whatever the operator sets.
    #[test]
    fn the_histograms_reach_the_request_timeout() {
        for longest in [Duration::from_secs(1), Duration::from_secs(3600)] {
            assert!(*buckets(longest).last().unwrap() >= longest.as_secs_f64());
        }
    }
}
