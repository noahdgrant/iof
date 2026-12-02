//! Serving the APIs: HTTPS with the operator's certificate, or plain HTTP when the
//! configuration switches it on. Every request passes the edge first: it is logged, held
//! to the rate limit and the request timeout, and its body to `max_body_bytes`.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use axum::Router;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum_server::tls_rustls::{RustlsAcceptor, RustlsConfig};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use tokio::time::Instant;
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::timeout::TimeoutLayer;

use crate::config::{Config, RateLimit, Transport};

/// Wraps `routes` in the edge every request passes, outermost first:
/// - a line on stderr with the peer, method, path and status;
/// - the rate limit, which answers 429 once a peer has used its window's requests;
/// - the request timeout, which answers 408 when a route takes longer;
/// - the body limit, which answers 413 to a body over `max_body_bytes`.
fn router(routes: Router, config: &Config) -> Router {
    let limiter = Arc::new(Limiter::new(config.rate_limit));
    routes
        .layer(RequestBodyLimitLayer::new(config.max_body_bytes))
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            config.request_timeout,
        ))
        .layer(middleware::from_fn_with_state(limiter, rate_limit))
        .layer(middleware::from_fn(log))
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

/// Binds `config.listen`, calls `ready` with the scheme and the address it bound, and
/// serves until the process ends. The caller holds the database lock.
pub async fn serve(config: &Config, ready: impl FnOnce(&str, SocketAddr)) -> Result<(), String> {
    let tls = match &config.transport {
        Transport::Https { cert, key } => Some(tls(cert, key)?),
        Transport::Http => None,
    };
    let listener = TcpListener::bind(config.listen)
        .map_err(|error| format!("cannot listen on {}: {error}", config.listen))?;
    listener
        .set_nonblocking(true)
        .map_err(|error| format!("cannot listen on {}: {error}", config.listen))?;
    let address = listener
        .local_addr()
        .map_err(|error| format!("cannot listen on {}: {error}", config.listen))?;
    let pool = crate::database::pool(&config.database).await?;
    let routes = crate::api::router(
        pool,
        config.restore_on_lift,
        Arc::new(crate::api::system_time),
    );
    let service = router(routes, config).into_make_service_with_connect_info::<SocketAddr>();
    let mut server = axum_server::from_tcp(listener)
        .map_err(|error| format!("cannot listen on {address}: {error}"))?;
    // axum-server leaves the header timeout off, so a client that never finished its
    // headers would hold a connection for ever.
    server
        .http_builder()
        .http1()
        .header_read_timeout(config.request_timeout);
    let served = match tls {
        Some(tls) => {
            let acceptor = RustlsAcceptor::new(tls).handshake_timeout(config.request_timeout);
            ready("https", address);
            server.acceptor(acceptor).serve(service).await
        }
        None => {
            ready("http", address);
            server.serve(service).await
        }
    };
    served.map_err(|error| format!("stopped serving on {address}: {error}"))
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
    use std::time::Duration;

    use axum::body::Body;
    use axum::routing::get;
    use tower::ServiceExt;

    use super::*;

    fn config(timeout: Duration, limit: RateLimit) -> Config {
        Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            database: "iof.db".into(),
            max_body_bytes: 100,
            request_timeout: timeout,
            rate_limit: limit,
            transport: Transport::Http,
            signer: crate::config::SignerConfig::File {
                path: "signing.pem".into(),
                key_id: 1,
            },
            restore_on_lift: false,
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
