//! Serving the APIs: HTTPS with the operator's certificate, or plain HTTP when the
//! configuration switches it on. Every request passes the edge first: it is logged, held
//! to the rate limit and the request timeout, and its body to `max_body_bytes`. Then it
//! needs a key: a connector key for the check-in call, an operator key for the operator
//! API and the MCP server at `/mcp`, or a person's session for the web UI's calls under `/api`.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{ConnectInfo, Path as UrlPath, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum_server::tls_rustls::{RustlsAcceptor, RustlsConfig};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use serde::Deserialize;
use serde_json::json;
use tokio::net::TcpSocket;
use tokio::task::JoinSet;
use tokio::time::Instant;
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::timeout::TimeoutLayer;

use iof_protocol::report::Report;

use crate::cluster;
use crate::config::{Config, RateLimit, Transport};
use crate::database::{Budget, Location, Pool};
use crate::decision_hooks;
use crate::health::Health;
use crate::keys::{self, Caller, Kind};
use crate::made_groups::Through;
use crate::metrics::{self, Metrics};
use crate::plugins::{Options, Plugins, source as sources};
use crate::sets::{self, CheckInError};
use crate::signer::{Signer, Signers};
use crate::stop::{Signals, Stop};
use crate::webhooks::Registration;
use crate::webhooks::delivery::Dispatcher;

/// What the routes share: the database and each project's signer.
///
/// The database is the operator API's pool of one connection, which each request takes
/// in turn, so the routes never meet a busy database. The long reads take none. A check-in
/// lets it go while the signer signs.
pub struct App {
    database: Pool,
    signers: Signers,
    mapped_projects: Vec<Option<String>>,
    webhooks: Option<Registration>,
    decision_hooks: decision_hooks::Settings,
    plugins: Option<Plugins>,
    /// When each key's last use was noted: a connector key's by the check-in call, and an
    /// operator key's by the operator API's routes.
    uses: keys::Uses,
}

impl App {
    /// `signer` signs the default project's flag sets.
    pub fn new(database: Pool, signer: Signer) -> Self {
        Self::with_signers(database, Signers::new(signer))
    }

    fn with_signers(database: Pool, signers: Signers) -> Self {
        Self {
            database,
            signers,
            mapped_projects: Vec::new(),
            webhooks: Some(Registration { allow_http: false }),
            decision_hooks: decision_hooks::Settings::default(),
            plugins: None,
            uses: keys::Uses::default(),
        }
    }

    /// What may be registered as a webhook; `None` when webhooks are off. Without this
    /// call they are on, for https endpoints.
    pub fn webhooks(mut self, registration: Option<Registration>) -> Self {
        self.webhooks = registration;
        self
    }

    /// What may be registered as a decision hook, and how one is asked. Without this
    /// call a hook is `https`.
    pub fn decision_hooks(mut self, settings: decision_hooks::Settings) -> Self {
        self.decision_hooks = settings;
        self
    }

    /// The plugin host the operator API manages. Its options then stand in place of
    /// `webhooks`, `decision_hooks` and `mapped_projects`, and of `routes`' own
    /// `restore_on_enable`.
    pub fn plugins(mut self, plugins: Plugins) -> Self {
        self.plugins = Some(plugins);
        self
    }

    /// Gives another project its signer. A key another project has is refused (IOF-190).
    pub fn project_signer(mut self, project: &str, signer: Signer) -> Result<Self, String> {
        self.signers.add(project, signer)?;
        Ok(self)
    }

    /// The project of each `[[oidc.map]]` entry, which the operator API won't rename; `None`
    /// for an entry that names no project, which is of the default one.
    pub fn mapped_projects(mut self, projects: Vec<Option<String>>) -> Self {
        self.mapped_projects = projects;
        self
    }
}

/// The APIs, without the edge. The check-in call takes a connector key. The operator
/// API's routes and the MCP server take an operator key, so a connector key is refused on
/// each of them (IOF-120). Enabling a flag follows `restore_on_enable`.
pub fn routes(app: Arc<App>, restore_on_enable: bool) -> Router {
    let operator = match &app.plugins {
        Some(plugins) => crate::api::router_noting(plugins, app.uses.clone()),
        None => crate::api::router_noting(
            &crate::api::host_with(
                app.database.clone(),
                restore_on_enable,
                Arc::new(crate::api::system_time),
                app.mapped_projects.clone(),
                app.webhooks,
                app.decision_hooks,
                app.signers.signing(),
            ),
            app.uses.clone(),
        ),
    };
    Router::new()
        .route(
            "/connector/v1/devices/{device_id}/check-ins",
            post(check_in),
        )
        .with_state(app)
        .merge(crate::mcp::router(operator.clone()))
        .merge(operator)
}

fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

/// The answer to a key that was refused, or to a database that failed while checking it.
fn refused(failure: keys::Error) -> Response {
    match failure {
        keys::Error::WrongKind => error(StatusCode::FORBIDDEN, &failure.to_string()),
        keys::Error::Database(message) => internal(&message),
        _ => error(StatusCode::UNAUTHORIZED, &failure.to_string()),
    }
}

/// A 500 whose cause goes to the log and not to the caller.
fn internal(message: &str) -> Response {
    eprintln!("iof-server: {message}");
    error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "the server failed; see its log",
    )
}

/// The bearer token of a request, or `""` without one, which no key matches.
fn bearer(headers: &HeaderMap) -> &str {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .unwrap_or("")
}

/// The caller, and whether its project is the default one, which signs with `[signer]`.
async fn authenticate(
    app: &App,
    headers: &HeaderMap,
    needs: Kind,
) -> Result<(Caller, bool), Response> {
    let mut tries = app.database.authentication_tries();
    let (caller, default) = loop {
        let mut connection = app
            .database
            .authenticating()
            .await
            .map_err(|error| internal(&error.to_string()))?;
        let caller = match keys::authenticate(&mut connection, bearer(headers), needs).await {
            Ok(caller) => caller,
            // A connection is not pinged before it is lent: one found broken is put aside.
            Err(keys::Error::Database(_))
                if tries > 0 && crate::database::broken(connection).await =>
            {
                tries -= 1;
                continue;
            }
            Err(error) => return Err(refused(error)),
        };
        let default = crate::projects::is_default(&mut connection, &caller.project)
            .await
            .map_err(|error| internal(&error.to_string()))?;
        break (caller, default);
    };
    app.uses
        .note(&app.database, caller.id, crate::api::system_time())
        .await;
    Ok((caller, default))
}

/// The body of a check-in: `{"report": "<base64>", "fields": {name: value}}`, each
/// member optional. `fields` is taken as any JSON, since one that does not fit is logged
/// and leaves the device's values, and does not refuse the report.
#[derive(Deserialize)]
struct CheckIn {
    report: Option<String>,
    fields: Option<serde_json::Value>,
}

/// `POST /connector/v1/devices/{device_id}/check-ins`, as the protocol design's connector
/// interface defines it. The connector key's project is the device's (IOF-187). A report
/// that can never be applied is answered 400, so the connector drops it.
async fn check_in(
    State(app): State<Arc<App>>,
    UrlPath(device_id): UrlPath<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(now) = now() else {
        return internal("the clock is before 1970 or out of range");
    };
    let given = given(&body);
    // A key this copy remembers is looked for in the check-in's own transaction, which
    // takes no query of its own. Once a minute, as its use is due to be noted, and for a
    // body that is refused, the database is asked for the key itself.
    let fingerprint = keys::fingerprint(bearer(&headers));
    let remembered = app.database.remembered().key(&fingerprint);
    if let (Ok(given), Some(remembered)) = (&given, remembered)
        && app.uses.noted(remembered.key.id, now)
    {
        let from = Sender {
            project: &remembered.project,
            default: remembered.default,
            key: Through {
                name: &remembered.key.name,
                id: Some(remembered.key.id),
            },
            fingerprint: Some(&fingerprint),
        };
        // One that is not the project's any more is refused, or found in another, below.
        if let Some(answer) = serve_check_in(&app, from, &device_id, given, now).await {
            return answer;
        }
    }
    let (caller, default) = match authenticate(&app, &headers, Kind::Connector).await {
        Ok(caller) => caller,
        Err(response) => return response,
    };
    let given = match given {
        Ok(given) => given,
        Err(message) => return error(StatusCode::BAD_REQUEST, &message),
    };
    let from = Sender {
        project: &caller.project,
        default,
        key: Through {
            name: &caller.name,
            id: Some(caller.id),
        },
        fingerprint: None,
    };
    serve_check_in(&app, from, &device_id, &given, now)
        .await
        .unwrap_or_else(|| internal("a check-in looked for a key it was not given"))
}

/// What the body of a check-in gives: the report and the connector's field values, or why
/// it can never be applied.
fn given(body: &[u8]) -> Result<(Option<Report>, Option<serde_json::Value>), String> {
    let body: CheckIn = serde_json::from_slice(body)
        .map_err(|failure| format!("the body is not a check-in: {failure}"))?;
    let report = body
        .report
        .map(|text| {
            let bytes = BASE64
                .decode(text)
                .map_err(|failure| format!("the report is not base64: {failure}"))?;
            iof_protocol::report::decode(&bytes).map_err(|failure| failure.to_string())
        })
        .transpose()?;
    Ok((report, body.fields))
}

/// The connector a check-in is from.
struct Sender<'a> {
    project: &'a str,
    /// Whether that is the default project, which signs with `[signer]`.
    default: bool,
    key: Through<'a>,
    /// The key's, when the key is one this copy remembers and the database has not been
    /// asked for it.
    fingerprint: Option<&'a [u8]>,
}

/// Serves a check-in, or gives `None`, with nothing of it kept, when the project no longer
/// holds the remembered key.
async fn serve_check_in(
    app: &App,
    from: Sender<'_>,
    device_id: &str,
    (report, fields): &(Option<Report>, Option<serde_json::Value>),
    now: i64,
) -> Option<Response> {
    let project = from.project;
    let signer = app.signers.of(project, from.default);
    let served = sets::check_in_with_fields(
        &app.database,
        app.plugins.as_ref(),
        signer,
        project,
        device_id,
        from.fingerprint,
        report.as_ref(),
        fields.as_ref(),
        from.key,
        now,
    )
    .await;
    Some(match served {
        Ok(Some(set)) => Json(json!({ "flag_set": BASE64.encode(set) })).into_response(),
        Ok(None) => Json(json!({})).into_response(),
        Err(CheckInError::KeyNotHeld) => return None,
        Err(CheckInError::Invalid(message)) => error(StatusCode::BAD_REQUEST, &message),
        Err(CheckInError::OutOfTime) => match Budget::current() {
            Some(budget) => busy(&budget),
            None => internal("a check-in ran out of time outside a request"),
        },
        Err(CheckInError::Database(message)) => internal(&format!(
            "check-in from device {device_id:?} of project {project:?} failed: {message}"
        )),
    })
}

/// Refuses a `[projects.<name>.signer]` table of the default project's name now: it signs
/// with `[signer]`, and a project has one key (IOF-190).
async fn refuse_a_second_default_signer(pool: &Pool, signers: &Signers) -> Result<(), String> {
    let failed = |error: sqlx::Error| format!("cannot read the default project: {error}");
    let mut connection = pool.reading().await.map_err(failed)?;
    let default = crate::projects::default_name(&mut connection)
        .await
        .map_err(failed)?;
    if signers.names(&default) {
        return Err(format!(
            "[projects.{default}.signer] names the default project, which signs with [signer]"
        ));
    }
    Ok(())
}

/// The time in Unix milliseconds.
fn now() -> Option<i64> {
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    i64::try_from(since.as_millis()).ok()
}

/// Wraps `routes` in the edge every request passes, outermost first:
/// - a line on stderr with the peer, method, path and status;
/// - the rate limit, which answers 429 once a peer has used its window's requests;
/// - the request timeout, which answers 408 when a route takes longer;
/// - the body limit, which answers 413 to a body over `max_body_bytes`;
/// - the database budget, which answers 503 to a request whose wait for the database ran
///   out ([`refusing`]).
fn router(routes: Router, config: &Config) -> Router {
    let limiter = Arc::new(Limiter::new(config.rate_limit));
    refusing(routes, config.database_wait, config.request_timeout)
        .layer(RequestBodyLimitLayer::new(config.max_body_bytes))
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            config.request_timeout,
        ))
        .layer(middleware::from_fn_with_state(limiter, rate_limit))
        .layer(middleware::from_fn(log))
}

/// Gives each request of `routes` a [`Budget`] as it arrives: `wait` for the database in
/// all, and no wait past nine tenths of `request_timeout`. Every wait for the database on
/// the request's task draws on it, and the request rides with it in its extensions, so
/// MCP, which calls the operator API on a task of its own, takes it along.
///
/// A request whose wait ran out is answered where its route failed: 503 with `Retry-After`
/// while nothing of it can have committed, as its transaction under way, if any, is rolled
/// back; 500 saying it may be partly applied once a change of it may have. A check-in that
/// has committed is answered by its route, 200 with no set.
pub fn refusing(routes: Router, wait: Duration, request_timeout: Duration) -> Router {
    routes.layer(middleware::from_fn(
        move |mut request: Request, next: Next| {
            let budget = Budget::new(wait, request_timeout);
            request.extensions_mut().insert(budget.clone());
            within(budget, next.run(request))
        },
    ))
}

/// How many new connections may wait for the server to accept them. The standard library's 128
/// is few for connectors that all reconnect at once: Linux ignores the rest, and each tries
/// again a second later or more. Linux caps it at `net.core.somaxconn`.
const WAITING_CONNECTIONS: u32 = 1024;

/// Listens on `address`, with [`WAITING_CONNECTIONS`], without blocking.
fn listen(address: SocketAddr) -> std::io::Result<TcpListener> {
    let socket = if address.is_ipv4() {
        TcpSocket::new_v4()?
    } else {
        TcpSocket::new_v6()?
    };
    // As the standard library does, so a server that restarts gets its port back at once.
    socket.set_reuseaddr(true)?;
    socket.bind(address)?;
    socket.listen(WAITING_CONNECTIONS)?.into_std()
}

/// Runs `serving`, a request's answer, within `budget`, and answers 503 in place of a
/// failure where its wait for the database ran out.
pub(crate) async fn within(budget: Budget, serving: impl Future<Output = Response>) -> Response {
    let response = budget.clone().scope(serving).await;
    if response.status() != StatusCode::INTERNAL_SERVER_ERROR || !budget.ran_out() {
        response
    } else if budget.may_have_committed() {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "the server ran out of time for the database after part of the request may have \
             been applied: it may be partly applied, so check before sending it again",
        )
    } else {
        busy(&budget)
    }
}

/// The answer to a request the database could not serve within its budget: 503, and
/// `Retry-After` a whole number of seconds drawn evenly from `s` to `2s`, where `s` is the
/// budget rounded up to whole seconds, so a fleet refused in one moment does not come back
/// in one moment.
fn busy(budget: &Budget) -> Response {
    let wait = budget.wait();
    let least = (wait.as_secs() + u64::from(wait.subsec_nanos() > 0)).max(1);
    // A fixed wait, should the system have no random bytes to give.
    let spread = getrandom::u64().map_or(0, |random| random % (least + 1));
    let mut response = error(
        StatusCode::SERVICE_UNAVAILABLE,
        "the server is busy: try again after Retry-After seconds",
    );
    response
        .headers_mut()
        .insert(header::RETRY_AFTER, (least + spread).into());
    response
}

/// Writes one line per request. The query is left out, so nothing in it reaches the log.
async fn log(ConnectInfo(peer): ConnectInfo<SocketAddr>, request: Request, next: Next) -> Response {
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    let response = next.run(request).await;
    eprintln!(
        "iof-server: {peer} {method} {path} {}",
        response.status().as_u16()
    );
    response
}

async fn rate_limit(
    State(limiter): State<Arc<Limiter>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request,
    next: Next,
) -> Response {
    if limiter.admit(peer.ip()) {
        next.run(request).await
    } else {
        StatusCode::TOO_MANY_REQUESTS.into_response()
    }
}

/// Counts each source's requests in fixed windows, so one peer that uses up its limit
/// does not refuse anyone else. A source is an IPv4 address or an IPv6 /64, the block
/// one host is usually given, so a host cannot dodge its limit by changing the low bits.
///
/// Once a window's length has passed since the last sweep, the next request forgets
/// every source whose window has ended. The table holds at most the sources seen in the
/// last two windows.
struct Limiter {
    limit: RateLimit,
    state: Mutex<Sources>,
}

struct Sources {
    swept: Instant,
    windows: HashMap<Source, Window>,
}

#[derive(PartialEq, Eq, Hash)]
enum Source {
    V4(Ipv4Addr),
    V6Block(u64),
}

impl From<IpAddr> for Source {
    fn from(address: IpAddr) -> Self {
        match address.to_canonical() {
            IpAddr::V4(address) => Self::V4(address),
            IpAddr::V6(address) => Self::V6Block((address.to_bits() >> 64) as u64),
        }
    }
}

struct Window {
    started: Instant,
    admitted: u64,
}

impl Limiter {
    fn new(limit: RateLimit) -> Self {
        Self {
            limit,
            state: Mutex::new(Sources {
                swept: Instant::now(),
                windows: HashMap::new(),
            }),
        }
    }

    /// Whether one more request from `peer` fits in its current window, counting it if
    /// it does.
    fn admit(&self, peer: IpAddr) -> bool {
        let now = Instant::now();
        let length = self.limit.window;
        // The counts are plain numbers, so a panic elsewhere cannot leave one half written.
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if now.duration_since(state.swept) >= length {
            state
                .windows
                .retain(|_, window| now.duration_since(window.started) < length);
            state.swept = now;
        }
        let window = state.windows.entry(peer.into()).or_insert(Window {
            started: now,
            admitted: 0,
        });
        if now.duration_since(window.started) >= length {
            window.started = now;
            window.admitted = 0;
        }
        if window.admitted < self.limit.requests {
            window.admitted += 1;
            true
        } else {
            false
        }
    }
}

/// Opens the signers and the database, binds `config.listen`, calls `ready` with the
/// scheme and the address it bound, and serves until SIGTERM or SIGINT tells it to stop. It
/// then finishes what it has under way, as "Stopping" in the server design says, or, told
/// again or before it listens, returns at once with it unfinished. The caller holds the
/// database lock, has migrated the database, and ends the process without waiting for
/// tasks still running.
pub async fn serve(config: &Config, ready: impl FnOnce(&str, SocketAddr)) -> Result<(), String> {
    let mut signals = Signals::listen()?;
    let (tell, stop) = Stop::new();
    let listening = std::cell::Cell::new(false);
    let serving = serve_until(config, stop, |scheme, address| {
        listening.set(true);
        ready(scheme, address);
    });
    tokio::pin!(serving);
    tokio::select! {
        served = &mut serving => return served,
        () = signals.next() => {}
    }
    if !listening.get() {
        eprintln!("iof-server: told to stop before it served");
        return Ok(());
    }
    tell.send_replace(true);
    tokio::select! {
        served = &mut serving => served,
        () = signals.next() => {
            eprintln!("iof-server: told again to stop: stopping with requests unfinished");
            Ok(())
        }
    }
}

/// As [`serve`], until `stop` is told, and then until what is under way is finished or its
/// time has run out.
async fn serve_until(
    config: &Config,
    stop: Stop,
    ready: impl FnOnce(&str, SocketAddr),
) -> Result<(), String> {
    let tls = match &config.transport {
        Transport::Https { cert, key } => Some(tls(cert, key)?),
        Transport::Http => None,
    };
    let mut signers = Signers::new(Signer::open(&config.signer)?);
    for (project, signer) in &config.project_signers {
        let signer = Signer::open(signer)
            .map_err(|why| format!("the signer of the project \"{project}\": {why}"))?;
        signers.add(project, signer)?;
    }
    let registration = config.webhooks.map(|webhooks| Registration {
        allow_http: webhooks.allow_http,
    });
    let hooks = decision_hooks::Settings {
        allow_http: config.decision_hooks_allow_http,
        request_timeout: Some(config.request_timeout),
        ..decision_hooks::Settings::default()
    };
    // Copies join a PostgreSQL install before they read or write it.
    let mut member = match &config.database {
        Location::Sqlite(_) => None,
        Location::Postgres(url) => Some(cluster::join(url, &signers).await?),
    };
    let mut pool = crate::database::serving_pool(
        config.database.clone(),
        Some(config.request_timeout),
        config.connections,
    )
    .await?
    .timed_waits(config.database_wait);
    let metrics = match config.metrics_listen {
        Some(address) => {
            let metrics = Metrics::new(config.request_timeout)?;
            pool = pool.measured(metrics.waits());
            Some((metrics, metrics::Endpoint::bind(address).await?))
        }
        None => None,
    };
    warn_of_slow_hooks(&pool, config.request_timeout).await?;
    refuse_a_second_default_signer(&pool, &signers).await?;
    let mapped_projects: Vec<Option<String>> = config
        .oidc
        .iter()
        .flat_map(|oidc| &oidc.map)
        .map(|entry| entry.project.clone())
        .collect();
    let plugins = Plugins::new(
        pool.clone(),
        Arc::new(crate::api::system_time),
        Options {
            restore_on_enable: config.restore_on_enable,
            mapped_projects: mapped_projects.clone(),
            webhooks: registration,
            decision_hooks: hooks,
            sources: sources::Settings {
                max_bytes: Some(config.max_body_bytes),
                request_timeout: Some(config.request_timeout),
                ..sources::Settings::default()
            },
            signing: signers.signing(),
        },
    );
    crate::database::open_beside(plugins.snapshots(), plugins.reads()).await?;
    // Before the plugins: each applies to the installs that follow. A copy that does not
    // share a PostgreSQL install's settings stops here, with nothing written.
    let (require, maximum) = (config.require_plugin_signatures, config.plugin_maximum);
    if member.is_some() {
        plugins.join_settings(require, maximum).await?;
    } else {
        plugins.require_signatures(require).await?;
        plugins.set_maximum(maximum).await?;
    }
    plugins.trust(&config.publishers).await?;
    plugins.configure(&config.plugins).await?;
    // Copies configure the install one at a time: the next joins from here.
    if let Some(member) = &mut member {
        member.settled().await?;
    }
    let sign_in = config
        .oidc
        .as_ref()
        .map(|oidc| {
            crate::ui::SignIn::open(oidc, config.request_timeout).map(|sign_in| {
                let sign_in = sign_in
                    .webhooks(registration)
                    .decision_hooks(hooks)
                    .refresh(config.ui_refresh);
                Arc::new(sign_in.plugins(plugins.clone()))
            })
        })
        .transpose()?;
    let ui = crate::ui::router(
        pool.clone(),
        config.restore_on_enable,
        Arc::new(crate::api::system_time),
        sign_in,
        config.not_for_production,
    );
    let dispatcher = match config.webhooks {
        Some(settings) => {
            let clock = Arc::new(crate::api::system_time);
            Some(Arc::new(Dispatcher::new(pool.clone(), settings, clock)?))
        }
        None => {
            warn_of_unsent_webhooks(&pool).await?;
            None
        }
    };
    let app = App::with_signers(pool.clone(), signers)
        .mapped_projects(mapped_projects)
        .webhooks(registration)
        .decision_hooks(hooks)
        .plugins(plugins.clone());
    let app = Arc::new(app);
    let listener = listen(config.listen)
        .map_err(|error| format!("cannot listen on {}: {error}", config.listen))?;
    let address = listener
        .local_addr()
        .map_err(|error| format!("cannot listen on {}: {error}", config.listen))?;
    let health = Health::new();
    let mut edge = router(routes(app, config.restore_on_enable).merge(ui), config);
    if let Some((metrics, _)) = &metrics {
        edge = metrics.counting(edge);
    }
    let service = health
        .leaving(edge.merge(health.routes()))
        .into_make_service_with_connect_info::<SocketAddr>();
    let server = axum_server::from_tcp(listener)
        .map_err(|error| format!("cannot listen on {address}: {error}"))?;
    let refusals = crate::open_files::Refusals::default();
    let mut server = server.accept_error_handler(move |peer: Option<&SocketAddr>, error| {
        // With a peer, one connection failed, as at its TLS handshake, and the rest go on.
        if peer.is_none() {
            refusals.say(error);
        }
    });
    // axum-server leaves the header timeout off, so a client that never finished its
    // headers would hold a connection for ever.
    server
        .http_builder()
        .http1()
        .header_read_timeout(config.request_timeout);
    let handle = axum_server::Handle::new();
    let server = server.handle(handle.clone());
    let metrics_address = metrics.as_ref().map(|(_, endpoint)| endpoint.address());
    let ready = |scheme: &str, address| {
        ready(scheme, address);
        if let Some(address) = metrics_address {
            eprintln!("iof-server: metrics on http://{address}/metrics");
        }
    };
    // Served until this function returns, which drops it: so while a stop finishes what is
    // under way too.
    let _metrics = metrics.map(|(metrics, endpoint)| {
        endpoint.serve(
            metrics,
            pool.clone(),
            plugins.reads().clone(),
            handle.clone(),
        )
    });
    // One copy at a time sends webhooks and runs plugins' events and timers.
    let told = stop.clone();
    let work = move |running: &mut JoinSet<()>| {
        if let Some(dispatcher) = &dispatcher {
            running.spawn(dispatcher.clone().run_until(told.clone()));
        }
        running.spawn(plugins.clone().run_until(told.clone()));
    };
    // Ends when a copy loses its place in the install for good, or has been told to stop
    // and has handed the timed work on, with the place it still has.
    let timed = async {
        match member {
            Some(member) => member.lead(&health, &stop, work).await.map(Some),
            None => {
                let mut running = JoinSet::new();
                work(&mut running);
                if let Location::Sqlite(path) = &config.database {
                    tokio::select! {
                        () = health.watch(path) => {}
                        () = stop.told() => {}
                    }
                }
                while running.join_next().await.is_some() {}
                Ok(None)
            }
        }
    };
    let serving = async {
        match tls {
            Some(tls) => {
                let acceptor = RustlsAcceptor::new(tls).handshake_timeout(config.request_timeout);
                ready("https", address);
                server.acceptor(acceptor).serve(service).await
            }
            None => {
                ready("http", address);
                server.serve(service).await
            }
        }
    };
    let serving = async {
        let served = serving.await;
        served.map_err(|error| format!("stopped serving on {address}: {error}"))
    };
    let timed = async {
        tokio::select! {
            ended = timed => ended,
            () = async {
                stop.told().await;
                tokio::time::sleep(config.stop_notice.saturating_add(config.stop_timeout)).await;
            } => {
                eprintln!(
                    "iof-server: stopped waiting for a webhook delivery or a plugin's call: it \
                     is made again"
                );
                Ok(None)
            }
        }
    };
    let stopping = async {
        stop.told().await;
        health.stopping();
        eprintln!("iof-server: told to stop: finishing the requests under way");
        // A load balancer sends requests here until it has asked again.
        tokio::time::sleep(config.stop_notice).await;
        handle.graceful_shutdown(Some(config.stop_timeout));
        Ok(())
    };
    let ended = async { tokio::try_join!(serving, timed, stopping) };
    let ((), member, ()) = tokio::select! {
        ended = ended => ended?,
        // Every copy writes the times of the check-ins it served.
        never = crate::last_check_ins::run(&pool) => match never {},
    };
    let cut = handle.connection_count();
    if cut > 0 {
        eprintln!("iof-server: stop_timeout_seconds ran out: cut off {cut} connections");
    }
    if tokio::time::timeout(config.database_wait, hand_over(&pool, member))
        .await
        .is_err()
    {
        eprintln!(
            "iof-server: the database did not answer in time as this copy left it: last \
             check-in times it held may be lost"
        );
    }
    eprintln!("iof-server: stopped");
    Ok(())
}

/// The last thing a copy told to stop does, with every request ended and the timed work
/// handed on: it writes what it holds in memory, gives up its connections, and then its
/// place in the install, so the place outlasts its last write. The caller bounds all of it
/// by `database_wait_ms`.
async fn hand_over(pool: &Pool, member: Option<cluster::Member>) {
    if let Err(why) = crate::last_check_ins::write_held(pool).await {
        eprintln!("iof-server: cannot write last check-in times, which are lost: {why}");
    }
    pool.close().await;
    if let Some(member) = member {
        member.leave().await;
    }
}

/// Says so when endpoints are registered and nothing will send to them.
async fn warn_of_unsent_webhooks(pool: &Pool) -> Result<(), String> {
    let failed = |error: sqlx::Error| format!("cannot read the webhooks: {error}");
    let registered: i64 = sqlx::query_scalar("SELECT count(*) FROM webhooks")
        .fetch_one(&mut *pool.reading().await.map_err(failed)?)
        .await
        .map_err(failed)?;
    if registered > 0 {
        eprintln!(
            "iof-server: {registered} webhook endpoints are registered and the configuration \
             has no [webhooks] table: their events are queued and not sent"
        );
    }
    Ok(())
}

/// Says so when a decision hook's timeout is no longer under the request timeout, since a
/// change that waits that long is given up before the hook's rule can apply.
async fn warn_of_slow_hooks(pool: &Pool, timeout: std::time::Duration) -> Result<(), String> {
    let mut connection = pool
        .reading()
        .await
        .map_err(|error| format!("cannot read the decision hooks: {error}"))?;
    let limit = i64::try_from(timeout.as_millis()).unwrap_or(i64::MAX);
    let slow: i64 =
        sqlx::query_scalar("SELECT count(*) FROM decision_hooks WHERE timeout_ms >= $1")
            .bind(limit)
            .fetch_one(&mut *connection)
            .await
            .map_err(|error| format!("cannot read the decision hooks: {error}"))?;
    if slow > 0 {
        eprintln!(
            "iof-server: {slow} decision hooks have a timeout that is not under \
             request_timeout_seconds: a change they are silent about fails, whatever their \
             rule says"
        );
    }
    let plugins: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM plugins
         WHERE json_extract(grants, '$.decision_hook') IS NOT NULL AND call_timeout_ms >= $1",
    )
    .bind(limit)
    .fetch_one(&mut *connection)
    .await
    .map_err(|error| format!("cannot read the plugins: {error}"))?;
    if plugins > 0 {
        eprintln!(
            "iof-server: {plugins} plugins that are decision hooks have a call_timeout_ms that \
             is not under request_timeout_seconds: a change one of them is silent about fails, \
             whatever its rule says"
        );
    }
    Ok(())
}

/// Makes the configuration's `require_plugin_signatures` and `[plugin_maximum]` the
/// install's, and returns each change as `setting: before -> after`. `dry_run` changes
/// nothing. The caller holds the lock of a SQLite database.
pub async fn apply_plugin_settings(config: &Config, dry_run: bool) -> Result<Vec<String>, String> {
    if !dry_run {
        crate::database::migrate(&config.database).await?;
    }
    let pool = crate::database::pool(&config.database).await?;
    let clock = Arc::new(crate::api::system_time);
    let plugins = Plugins::new(pool, clock, Options::default());
    let (require, maximum) = (config.require_plugin_signatures, config.plugin_maximum);
    let changes = plugins
        .settings_differences(require, maximum)
        .await?
        .into_iter()
        .map(|d| format!("{}: {} -> {}", d.setting, d.install, d.here))
        .collect();
    if !dry_run {
        plugins.require_signatures(require).await?;
        plugins.set_maximum(maximum).await?;
        if matches!(config.database, Location::Postgres(_)) {
            plugins.hold_settings().await?;
        }
    }
    Ok(changes)
}

/// Reads the operator's certificate chain and private key, both PEM files.
fn tls(cert: &Path, key: &Path) -> Result<RustlsConfig, String> {
    let chain = CertificateDer::pem_file_iter(cert)
        .and_then(|certificates| certificates.collect::<Result<Vec<_>, _>>())
        .map_err(|error| {
            format!(
                "cannot read the TLS certificate {}: {error}",
                cert.display()
            )
        })?;
    let private = PrivateKeyDer::from_pem_file(key)
        .map_err(|error| format!("cannot read the TLS key {}: {error}", key.display()))?;
    let mut server = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|error| format!("cannot set up TLS: {error}"))?
    .with_no_client_auth()
    .with_single_cert(chain, private)
    .map_err(|error| {
        format!(
            "the TLS certificate {} and key {} do not make a usable pair: {error}",
            cert.display(),
            key.display()
        )
    })?;
    server.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(RustlsConfig::from_config(Arc::new(server)))
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::routing::get;
    use tower::ServiceExt;

    use super::*;

    fn config(timeout: Duration, limit: RateLimit) -> Config {
        Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            metrics_listen: None,
            database: Location::Sqlite("iof.db".into()),
            connections: 1,
            max_body_bytes: 100,
            request_timeout: timeout,
            database_wait: timeout / 2,
            stop_notice: Duration::ZERO,
            stop_timeout: timeout,
            rate_limit: limit,
            transport: Transport::Http,
            signer: crate::config::SignerConfig::File {
                path: "signing.pem".into(),
                key_id: 1,
            },
            project_signers: Default::default(),
            restore_on_enable: false,
            oidc: None,
            ui_refresh: crate::config::DEFAULT_UI_REFRESH,
            webhooks: None,
            decision_hooks_allow_http: false,
            plugins: Vec::new(),
            publishers: Vec::new(),
            require_plugin_signatures: false,
            plugin_maximum: Default::default(),
            not_for_production: false,
        }
    }

    fn request(path: &str) -> Request {
        let mut request = Request::get(path).body(Body::empty()).unwrap();
        request
            .extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 5000))));
        request
    }

    #[tokio::test(start_paused = true)]
    async fn a_route_slower_than_the_request_timeout_is_answered_408() {
        let routes = Router::new().route(
            "/slow",
            get(|| async {
                tokio::time::sleep(Duration::from_secs(31)).await;
                "late"
            }),
        );
        let limit = RateLimit {
            requests: 10,
            window: Duration::from_secs(60),
        };
        let edge = router(routes, &config(Duration::from_secs(30), limit));

        let response = edge.oneshot(request("/slow")).await.unwrap();

        assert_eq!(response.status(), StatusCode::REQUEST_TIMEOUT);
    }

    /// `Retry-After` is drawn from the wait rounded up to whole seconds, `s`, to `2s`, so
    /// a fleet refused in one moment comes back over `s` seconds.
    #[test]
    fn retry_after_falls_evenly_from_the_wait_to_twice_it() {
        let budget = Budget::new(Duration::from_millis(2_500), Duration::from_secs(30));

        let seconds: std::collections::BTreeSet<u64> = (0..200)
            .map(|_| {
                let response = busy(&budget);
                assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
                let value = &response.headers()[header::RETRY_AFTER];
                value.to_str().unwrap().parse().unwrap()
            })
            .collect();

        assert_eq!(seconds, (3..=6).collect());
    }

    /// A route that fails once its wait for the database ran out is refused, and one that
    /// fails for any other reason is not.
    #[tokio::test]
    async fn only_a_failure_whose_wait_ran_out_is_answered_503() {
        let failing = |ran_out: bool| {
            Router::new().route(
                "/",
                get(move || async move {
                    if ran_out {
                        Budget::current().unwrap().run_out();
                    }
                    StatusCode::INTERNAL_SERVER_ERROR
                }),
            )
        };
        let wait = Duration::from_secs(1);
        let timeout = Duration::from_secs(30);

        let out = refusing(failing(true), wait, timeout).oneshot(request("/"));
        let fault = refusing(failing(false), wait, timeout).oneshot(request("/"));

        let out = out.await.unwrap();
        assert_eq!(out.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert!(out.headers().contains_key(header::RETRY_AFTER));
        assert_eq!(
            fault.await.unwrap().status(),
            StatusCode::INTERNAL_SERVER_ERROR
        );
    }

    /// A request of two transactions whose change committed before its second ran out is
    /// answered 500, saying it may be partly applied: a 503 says nothing was applied.
    #[tokio::test]
    async fn a_request_that_runs_out_after_a_change_committed_is_answered_500() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("iof.db");
        crate::database::migrate(&path).await.unwrap();
        let pool = crate::database::pool(&path).await.unwrap();
        let routes = Router::new().route(
            "/",
            get(move || async move {
                let change = pool.begin(crate::database::Turn::Change("default")).await;
                change.unwrap().commit().await.unwrap();
                // Another request takes the one connection before the second transaction.
                let _held = pool.raw().acquire().await.unwrap();
                match pool.read().await {
                    Ok(_) => StatusCode::OK,
                    Err(_) => StatusCode::INTERNAL_SERVER_ERROR,
                }
            }),
        );
        let edge = refusing(routes, Duration::from_millis(200), Duration::from_secs(30));

        let response = edge.oneshot(request("/")).await.unwrap();

        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert!(!response.headers().contains_key(header::RETRY_AFTER));
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();
        assert!(body.contains("it may be partly applied"), "{body}");
    }

    const PEER: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));

    fn two_a_minute() -> Limiter {
        Limiter::new(RateLimit {
            requests: 2,
            window: Duration::from_secs(60),
        })
    }

    #[tokio::test(start_paused = true)]
    async fn the_rate_limit_admits_again_when_the_window_ends() {
        let limiter = two_a_minute();

        let first_window = [
            limiter.admit(PEER),
            limiter.admit(PEER),
            limiter.admit(PEER),
        ];
        tokio::time::advance(Duration::from_secs(59)).await;
        let still_first = limiter.admit(PEER);
        tokio::time::advance(Duration::from_secs(1)).await;
        let second_window = [
            limiter.admit(PEER),
            limiter.admit(PEER),
            limiter.admit(PEER),
        ];

        assert_eq!(first_window, [true, true, false]);
        assert!(!still_first);
        assert_eq!(second_window, [true, true, false]);
    }

    #[tokio::test(start_paused = true)]
    async fn one_peer_over_its_limit_does_not_refuse_another() {
        let limiter = two_a_minute();
        let other: IpAddr = "198.51.100.7".parse().unwrap();

        let flood = [
            limiter.admit(PEER),
            limiter.admit(PEER),
            limiter.admit(PEER),
        ];
        let operator = [limiter.admit(other), limiter.admit(other)];

        assert_eq!(flood, [true, true, false]);
        assert_eq!(operator, [true, true]);
    }

    #[tokio::test(start_paused = true)]
    async fn addresses_in_one_ipv6_64_share_a_limit() {
        let limiter = two_a_minute();
        let addresses: [IpAddr; 4] = [
            "2001:db8:1:2::1".parse().unwrap(),
            "2001:db8:1:2::2".parse().unwrap(),
            "2001:db8:1:2:ffff::9".parse().unwrap(),
            "2001:db8:1:3::1".parse().unwrap(),
        ];

        let admitted = addresses.map(|address| limiter.admit(address));

        assert_eq!(admitted, [true, true, false, true]);
    }

    #[tokio::test(start_paused = true)]
    async fn an_ipv4_mapped_address_counts_as_its_ipv4_address() {
        let limiter = two_a_minute();
        let mapped: IpAddr = "::ffff:192.0.2.1".parse().unwrap();

        let admitted = [
            limiter.admit(PEER),
            limiter.admit(mapped),
            limiter.admit(PEER),
        ];

        assert_eq!(admitted, [true, true, false]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_peer_forgotten_after_its_window_starts_afresh() {
        let limiter = two_a_minute();
        let other: IpAddr = "198.51.100.7".parse().unwrap();

        let first = [limiter.admit(PEER), limiter.admit(PEER)];
        tokio::time::advance(Duration::from_secs(61)).await;
        // This admission sweeps out every window that has ended, PEER's included.
        let sweeper = limiter.admit(other);
        let forgotten = {
            let state = limiter.state.lock().unwrap();
            (
                state.windows.len(),
                state.windows.contains_key(&PEER.into()),
            )
        };
        let again = [
            limiter.admit(PEER),
            limiter.admit(PEER),
            limiter.admit(PEER),
        ];

        assert_eq!(first, [true, true]);
        assert!(sweeper);
        assert_eq!(forgotten, (1, false));
        assert_eq!(again, [true, true, false]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_peer_whose_window_has_not_ended_survives_the_sweep() {
        let limiter = two_a_minute();
        let live: IpAddr = "198.51.100.7".parse().unwrap();
        let sweeper: IpAddr = "203.0.113.9".parse().unwrap();

        limiter.admit(PEER);
        tokio::time::advance(Duration::from_secs(30)).await;
        let live_first = [limiter.admit(live), limiter.admit(live)];
        tokio::time::advance(Duration::from_secs(31)).await;
        // 61 seconds since the limiter began, so this admission sweeps.
        limiter.admit(sweeper);
        let kept = {
            let state = limiter.state.lock().unwrap();
            (
                state.windows.len(),
                state.windows.contains_key(&PEER.into()),
                state.windows.contains_key(&live.into()),
            )
        };
        let live_again = limiter.admit(live);

        assert_eq!(live_first, [true, true]);
        assert_eq!(kept, (2, false, true));
        assert!(!live_again);
    }
}
