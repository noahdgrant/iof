//! A server past what it can serve refuses what it cannot serve in time, with 503 and
//! `Retry-After`, and keeps nothing of it, and a check-in that has committed and then runs
//! out gets no set (IOF-409, IOF-15, IOF-53). See "Refusing what it cannot serve" in the
//! server design's decision on turns by project. On SQLite, and on PostgreSQL where
//! `IOF_TEST_POSTGRES` is set.

use iof_server_test_support::database as test_database;

use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};
use tower::ServiceExt;

use iof_protocol::report;
use iof_protocol::vectors;
use iof_server::config::SignerConfig;
use iof_server::database::{self, Pool};
use iof_server::keys::{self, Kind};
use iof_server::metrics::Metrics;
use iof_server::roles::Role;
use iof_server::server::{App, refusing, routes};
use iof_server::signer::{Credential, ServiceSigner, Signer};

/// How long each request may wait for the database.
const WAIT: Duration = Duration::from_millis(300);
const TIMEOUT: Duration = Duration::from_secs(30);
/// How long a request that has just arrived waits for a connection: one that waited longer
/// would run out before it finished.
const FIRST_WAIT: Duration = WAIT.checked_div(2).unwrap();
/// How much later than its wait a refusal may come, however loaded the machine.
const SLACK: Duration = Duration::from_secs(3);

struct Server {
    _dir: tempfile::TempDir,
    routes: Router,
    pool: Pool,
    operator: String,
    connector: String,
}

/// The routes of the API, MCP and the web UI behind the database budget, over a migrated
/// database with one operator key and one connector key, signing with `signer`, or with
/// key 1 from a file.
async fn server(signer: Option<Signer>) -> Server {
    let dir = tempfile::tempdir().unwrap();
    let signer = match signer {
        Some(signer) => signer,
        None => {
            let key = dir.path().join("signing.pem");
            std::fs::copy(vectors::path("keys/key-1-private.pem"), &key).unwrap();
            std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
            Signer::open(&SignerConfig::File {
                path: key,
                key_id: 1,
            })
            .unwrap()
        }
    };
    let path = test_database::database(dir.path());
    database::migrate(&path).await.unwrap();
    let pool = database::pool(&path).await.unwrap();
    let mut connection = test_database::connection(&pool).await;
    let role = Some(Role::ProjectAdmin);
    let (_, operator) = keys::create(&mut connection, "alice", Kind::Operator, role, "test", 1)
        .await
        .unwrap();
    let (_, connector) = keys::create(&mut connection, "lwm2m", Kind::Connector, None, "alice", 1)
        .await
        .unwrap();
    drop(connection);
    let clock: iof_server::api::Clock = Arc::new(iof_server::api::system_time);
    let ui = iof_server::ui::router(pool.clone(), false, clock, None, false);
    let app = Arc::new(App::new(pool.clone(), signer));
    Server {
        _dir: dir,
        routes: refusing(routes(app, false).merge(ui), WAIT, TIMEOUT),
        pool,
        operator,
        connector,
    }
}

/// An answer: its status, its `Retry-After` and its body.
#[derive(Debug)]
struct Answer {
    status: StatusCode,
    retry_after: Option<u64>,
    body: String,
}

impl Server {
    async fn send(&self, request: Request<Body>) -> Answer {
        send(self.routes.clone(), request).await
    }

    /// A check-in of device `d`, with the full report of the test vectors when `report`.
    fn check_in(&self, report: bool) -> Request<Body> {
        let body = if report {
            let report = BASE64.encode(vectors::read("report/ok-full.hex"));
            format!(r#"{{"report": "{report}"}}"#)
        } else {
            "{}".to_owned()
        };
        Request::post("/connector/v1/devices/d/check-ins")
            .header(header::AUTHORIZATION, format!("Bearer {}", self.connector))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body))
            .unwrap()
    }

    fn operator(&self, method: &str, uri: &str, body: &str) -> Request<Body> {
        Request::builder()
            .method(method)
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {}", self.operator))
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/json, text/event-stream")
            .header(header::HOST, "localhost")
            .body(Body::from(body.to_owned()))
            .unwrap()
    }

    /// The device's record, as the database holds it now.
    async fn device(&self) -> Option<iof_server::reports::Device> {
        let mut connection = test_database::connection(&self.pool).await;
        iof_server::reports::device(&mut connection, "default", "d")
            .await
            .unwrap()
    }
}

async fn send(routes: Router, request: Request<Body>) -> Answer {
    let response = routes.oneshot(request).await.unwrap();
    let status = response.status();
    let retry_after = response
        .headers()
        .get(header::RETRY_AFTER)
        .map(|value| value.to_str().unwrap().parse().unwrap());
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    Answer {
        status,
        retry_after,
        body: String::from_utf8(body.to_vec()).unwrap(),
    }
}

/// The sequence number of the report a check-in carries.
fn sequence() -> Option<u64> {
    Some(
        report::decode(&vectors::read("report/ok-full.hex"))
            .unwrap()
            .sequence,
    )
}

/// Asserts that `answer` refuses the request for want of the database: 503 with a
/// `Retry-After` of 1 or 2 seconds, `WAIT` rounded up and twice that, once `wait` has passed
/// since `sent` and within `SLACK` more.
fn assert_refused(answer: &Answer, sent: Instant, wait: Duration) {
    let took = sent.elapsed();
    assert_eq!(answer.status, StatusCode::SERVICE_UNAVAILABLE, "{answer:?}");
    assert!(
        matches!(answer.retry_after, Some(1 | 2)),
        "Retry-After: {answer:?}"
    );
    assert!(
        took >= wait,
        "refused after {took:?}, before its wait ran out"
    );
    assert!(took < wait + SLACK, "refused after {took:?}");
}

/// Every connection of the serving pool, which every request then waits for.
async fn hold(pool: &Pool) -> Vec<sqlx::pool::PoolConnection<sqlx::Any>> {
    let mut held = hold_others(pool).await;
    if let Some(kept) = pool.kept_for_changes() {
        held.push(kept.acquire().await.unwrap());
    }
    held
}

/// Every connection of the serving pool that requests other than operators' changes take.
async fn hold_others(pool: &Pool) -> Vec<sqlx::pool::PoolConnection<sqlx::Any>> {
    let mut held = Vec::new();
    for _ in 0..pool.raw().options().get_max_connections() {
        held.push(pool.raw().acquire().await.unwrap());
    }
    held
}

/// A check-in of device `device`, with no report.
fn check_in_of(server: &Server, device: &str) -> Request<Body> {
    Request::post(format!("/connector/v1/devices/{device}/check-ins"))
        .header(
            header::AUTHORIZATION,
            format!("Bearer {}", server.connector),
        )
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{}"))
        .unwrap()
}

/// IOF-409: an operator's disable sent while a fleet's check-ins wait for the database goes
/// before them, and succeeds within its budget. In arriving order it would wait behind
/// every check-in sent before it, until each was served or refused, so it would be answered
/// after all of them. How long it takes depends on the machine; which are served before it
/// does not. One refused before it took no connection from it, however many are on a slow
/// machine.
#[tokio::test]
async fn a_disable_sent_during_overload_succeeds_within_its_budget() {
    let server = server(None).await;
    let created = server
        .send(server.operator("POST", "/v1/flags", r#"{"name": "a"}"#))
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{created:?}");
    let held = hold(&server.pool).await;
    let check_ins: Vec<_> = (0..200)
        .map(|device| {
            let routes = server.routes.clone();
            let request = check_in_of(&server, &format!("d{device}"));
            tokio::spawn(async move {
                let answer = send(routes, request).await;
                (answer, Instant::now())
            })
        })
        .collect();
    // Every check-in is queued for a connection before the disable is sent.
    // pause: nothing says how many requests wait for a connection.
    tokio::time::sleep(Duration::from_millis(50)).await;

    let disabling = tokio::spawn(send(
        server.routes.clone(),
        server.operator("PUT", "/v1/flags/a/disable", ""),
    ));
    // pause: nothing says that the disable waits too.
    tokio::time::sleep(Duration::from_millis(20)).await;
    let sent = Instant::now();
    drop(held);
    let disabled = disabling.await.unwrap();
    let done = Instant::now();

    assert_eq!(disabled.status, StatusCode::NO_CONTENT, "{disabled:?}");
    assert!(sent.elapsed() < WAIT, "disabled after {:?}", sent.elapsed());
    let mut refused = 0;
    let mut before = 0;
    let count = check_ins.len();
    for check_in in check_ins {
        let (answer, answered) = check_in.await.unwrap();
        before += usize::from(answer.status == StatusCode::OK && answered < done);
        assert!(
            matches!(
                answer.status,
                StatusCode::OK | StatusCode::SERVICE_UNAVAILABLE
            ),
            "{answer:?}"
        );
        refused += usize::from(answer.status == StatusCode::SERVICE_UNAVAILABLE);
    }
    // The load is past what the database serves within the budget, or the test shows
    // nothing.
    assert!(refused > 0, "no check-in was refused");
    assert!(
        before < count / 2,
        "{before} of the {count} check-ins sent before the disable were served before it"
    );
}

/// IOF-409: a check-in whose client closes its connection while the check-in waits for the
/// database is dropped, and takes no connection: once the connections are free, within what
/// would have been its budget, it still has not reached the database.
#[tokio::test]
async fn a_check_in_whose_client_has_gone_takes_no_connection() {
    let server = server(None).await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let routes = server.routes.clone();
    tokio::spawn(async move { axum::serve(listener, routes).await });
    let held = hold(&server.pool).await;
    let report = BASE64.encode(vectors::read("report/ok-full.hex"));
    let body = format!(r#"{{"report": "{report}"}}"#);
    let request = format!(
        "POST /connector/v1/devices/d/check-ins HTTP/1.1\r\nHost: iof\r\n\
         Authorization: Bearer {}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\n\r\n{body}",
        server.connector,
        body.len()
    );
    let mut client = TcpStream::connect(address).await.unwrap();
    client.write_all(request.as_bytes()).await.unwrap();
    // pause: within its budget the check-in comes to wait, and then its client's end is seen.
    tokio::time::sleep(WAIT / 6).await;

    drop(client);
    // pause: as above.
    tokio::time::sleep(WAIT / 6).await;
    drop(held);
    // pause: the check-in's whole budget, in which it would have reached the database.
    tokio::time::sleep(WAIT).await;

    assert_eq!(server.device().await, None);
}

/// A check-in that waits out its budget for a connection is refused, and nothing of it is
/// kept: the connector sends the report again.
#[tokio::test]
async fn a_check_in_that_waits_out_its_budget_is_refused_and_applies_nothing() {
    let server = server(None).await;
    // The serving pool's connections, which every request waits for.
    let held = hold(&server.pool).await;

    let sent = Instant::now();
    let answer = server.send(server.check_in(true)).await;

    assert_refused(&answer, sent, FIRST_WAIT);
    drop(held);
    assert_eq!(server.device().await, None);
}

/// IOF-409: a check-in still waiting for its first connection at half of its budget is
/// refused then, though a connection comes free before the budget ends. Served that late,
/// past capacity every check-in would run out part of the way, and hardly any be answered.
#[tokio::test]
async fn a_check_in_that_could_not_finish_in_time_is_refused_before_it_starts() {
    let server = server(None).await;
    let held = hold(&server.pool).await;

    let sent = Instant::now();
    let waiting = tokio::spawn(send(server.routes.clone(), server.check_in(true)));
    // pause: the part of the budget after which it is too late.
    tokio::time::sleep(WAIT * 4 / 5).await;
    drop(held);
    let answer = waiting.await.unwrap();

    assert_refused(&answer, sent, FIRST_WAIT);
    assert_eq!(server.device().await, None);
}

/// IOF-411: the metrics of a copy whose every serving connection is taken, the one kept for
/// operators' changes among them, are read at once and show it, and name no device.
#[tokio::test]
async fn metrics_are_read_while_the_database_is_out_of_reach_and_count_the_refusal() {
    let server = server(None).await;
    let metrics = Metrics::new(TIMEOUT).unwrap();
    let edge = metrics.counting(server.routes.clone());
    let served = send(edge.clone(), server.check_in(false)).await;
    assert_eq!(served.status, StatusCode::OK, "{served:?}");
    let _held = hold(&server.pool).await;
    let refused = send(edge, check_in_of(&server, "device-of-metrics")).await;
    assert_eq!(
        refused.status,
        StatusCode::SERVICE_UNAVAILABLE,
        "{refused:?}"
    );

    let page = metrics.page(&server.pool, 0);

    let held = server.pool.raw().options().get_max_connections();
    for line in [
        "iof_requests_total{request=\"check_in\",status=\"200\"} 1".to_owned(),
        "iof_requests_total{request=\"check_in\",status=\"503\"} 1".to_owned(),
        "iof_check_in_duration_seconds_count 1".to_owned(),
        format!("iof_database_connections_in_use{{pool=\"requests\"}} {held}"),
        format!("iof_database_connections{{pool=\"requests\"}} {held}"),
    ] {
        assert!(page.lines().any(|at| at == line), "no {line} in {page}");
    }
    assert!(!page.contains("device-of-metrics"), "{page}");
}

/// Every kind of request waiting for the database is refused the same way, never with 500
/// or 408: a read route, a change and a request to MCP. MCP, whose
/// caller is authenticated beside the requests, answers a tool's refusal as the tool's
/// error, as it answers every refusal of the API.
#[tokio::test]
async fn reads_changes_web_ui_and_mcp_requests_that_wait_out_their_budget_are_refused() {
    let server = server(None).await;
    let held = hold(&server.pool).await;
    let mcp = r#"{"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "listFlags", "arguments": {}}}"#;
    let requests = [
        (server.operator("GET", "/v1/flags", ""), FIRST_WAIT),
        (
            server.operator("POST", "/v1/flags", r#"{"name": "a"}"#),
            WAIT,
        ),
    ];

    for (request, wait) in requests {
        let what = format!("{} {}", request.method(), request.uri());
        let sent = Instant::now();
        let answer = server.send(request).await;

        assert_refused(&answer, sent, wait);
        assert!(answer.body.contains("busy"), "{what}: {answer:?}");
    }
    let sent = Instant::now();
    let answer = server.send(server.operator("POST", "/mcp", mcp)).await;
    assert!(
        sent.elapsed() < WAIT + SLACK,
        "refused after {:?}",
        sent.elapsed()
    );
    assert_eq!(answer.status, StatusCode::OK, "{answer:?}");
    assert!(
        answer.body.contains(r#""status":503"#) && answer.body.contains("busy"),
        "{answer:?}"
    );
    drop(held);
}

/// The web UI reads its caller's session beside the requests, on the connections for
/// authentication: with every serving connection held, a session that is not live is told
/// so at once, and not refused as busy.
#[tokio::test]
async fn the_web_ui_reads_its_session_beside_the_requests() {
    let server = server(None).await;
    let held = hold(&server.pool).await;

    let sent = Instant::now();
    let answer = server
        .send(
            Request::get("/api/session")
                .header(header::COOKIE, "iof_session=anything")
                .body(Body::empty())
                .unwrap(),
        )
        .await;

    assert_eq!(answer.status, StatusCode::UNAUTHORIZED, "{answer:?}");
    assert!(sent.elapsed() < WAIT, "answered after {:?}", sent.elapsed());
    drop(held);
}

/// IOF-409: on PostgreSQL requests other than operators' changes hold at most `connections`
/// less one. With all of those held, a check-in is refused while the one left stands idle,
/// and a disable takes it at once.
#[tokio::test]
async fn postgresql_a_change_finds_the_connection_other_requests_leave() {
    let server = server(None).await;
    if server.pool.kept_for_changes().is_none() {
        return;
    }
    let created = server
        .send(server.operator("POST", "/v1/flags", r#"{"name": "a"}"#))
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{created:?}");
    let held = hold_others(&server.pool).await;

    let sent = Instant::now();
    let check_in = server.send(server.check_in(false)).await;
    assert_refused(&check_in, sent, FIRST_WAIT);
    let sent = Instant::now();
    let disabled = server
        .send(server.operator("PUT", "/v1/flags/a/disable", ""))
        .await;

    assert_eq!(disabled.status, StatusCode::NO_CONTENT, "{disabled:?}");
    assert!(sent.elapsed() < WAIT, "disabled after {:?}", sent.elapsed());
    drop(held);
}

/// On PostgreSQL a check-in that waits for its project's or its device's turn, or for its
/// device's record,
/// waits no longer than its budget, as `lock_timeout` is set to what is left of it.
#[tokio::test]
async fn postgresql_a_check_in_waiting_for_its_turn_or_a_row_waits_out_its_budget() {
    let server = server(None).await;
    let Some(mut holder) = test_database::holder(&server.pool).await else {
        return;
    };
    assert_eq!(
        server.send(server.check_in(false)).await.status,
        StatusCode::OK
    );
    use iof_server::database::locks::{DEVICES, INSTALL, LOCKS, PROJECTS, device_key};
    let turn = format!(
        "BEGIN; SELECT pg_advisory_xact_lock_shared({LOCKS}, {INSTALL}); \
         SELECT pg_advisory_xact_lock({PROJECTS}, hashtext('default'))"
    );
    let device = format!(
        "BEGIN; SELECT pg_advisory_xact_lock({DEVICES}, {})",
        device_key("default", "d")
    );
    let row = "BEGIN; SELECT 1 FROM devices WHERE id = 'd' FOR UPDATE";

    for holding in [turn.as_str(), device.as_str(), row] {
        test_database::run(&mut holder, holding).await;
        let sent = Instant::now();
        let answer = server.send(server.check_in(true)).await;

        assert_refused(&answer, sent, WAIT);
        test_database::run(&mut holder, "ROLLBACK").await;
        let device = server.device().await.unwrap();
        assert_eq!(device.report_sequence, None, "{holding}");
    }
}

/// On PostgreSQL a check-in that changes nothing takes no turn and waits for no row, but its
/// one read is bounded by its budget too: while something holds the whole table it is
/// refused, and once that ends the connection that waited serves again.
#[tokio::test]
async fn postgresql_a_check_in_that_changes_nothing_waits_out_its_budget_for_its_read() {
    let server = server(None).await;
    let Some(mut holder) = test_database::holder(&server.pool).await else {
        return;
    };
    let first = server.send(server.check_in(true)).await;
    assert_eq!(first.status, StatusCode::OK, "{first:?}");
    test_database::run(&mut holder, "BEGIN; LOCK TABLE devices").await;

    let sent = Instant::now();
    let answer = server.send(server.check_in(true)).await;
    assert_refused(&answer, sent, WAIT);
    test_database::run(&mut holder, "ROLLBACK").await;
    let again = server.send(server.check_in(true)).await;

    assert_eq!((again.status, again.body), (StatusCode::OK, first.body));
}

/// On PostgreSQL a check-in that changes nothing, whose connection the database has ended
/// since, as when it restarts, is served on another.
#[tokio::test]
async fn postgresql_a_check_in_that_changes_nothing_passes_over_a_broken_connection() {
    let server = server(None).await;
    let Some(mut holder) = test_database::holder(&server.pool).await else {
        return;
    };
    let first = server.send(server.check_in(true)).await;
    assert_eq!(first.status, StatusCode::OK, "{first:?}");
    let ended: i64 = sqlx::query_scalar(
        "SELECT count(pg_terminate_backend(pid)) FROM pg_stat_activity
         WHERE datname = current_database() AND application_name = $1",
    )
    .bind(iof_server::database::locks::APPLICATION)
    .fetch_one(&mut holder)
    .await
    .unwrap();

    let again = server.send(server.check_in(true)).await;

    assert!(ended > 0);
    assert_eq!((again.status, again.body), (StatusCode::OK, first.body));
}

/// A check-in that has committed its decision, and runs out of its budget waiting to store
/// what the signing service signed, is answered 200 with no set and its report is kept. The set
/// stored before is not served: it has a flag on that the committed decision disabled.
#[tokio::test]
async fn a_check_in_that_runs_out_after_its_decision_committed_gets_no_set() {
    let dir = tempfile::tempdir().unwrap();
    let (signer, mut held) = held_signer(dir.path()).await;
    let server = server(Some(signer)).await;
    test_database::write(
        &server.pool,
        "INSERT INTO flags (name, created_at) VALUES ('a', 1);
         INSERT INTO settings (flag, scope, scope_id, value) VALUES ('a', 'all', '', 'on');",
    )
    .await;
    let first = tokio::spawn(send(server.routes.clone(), server.check_in(false)));
    held.recv().await.unwrap().send(()).unwrap();
    let first = first.await.unwrap();
    assert!(first.body.contains("flag_set"), "{first:?}");
    test_database::write(
        &server.pool,
        "INSERT INTO disabled_flags (flag, disabled_by, disabled_at) VALUES ('a', 'alice', 2)",
    )
    .await;

    let second = tokio::spawn(send(server.routes.clone(), server.check_in(true)));
    let signing = held.recv().await.unwrap();
    // Time with the signer uses none of the budget: the wait to store the set does.
    let connection = hold(&server.pool).await;
    signing.send(()).unwrap();
    let second = second.await.unwrap();
    drop(connection);

    assert_eq!(second.status, StatusCode::OK, "{second:?}");
    assert_eq!(second.body, "{}");
    assert_eq!(server.device().await.unwrap().report_sequence, sequence());
}

/// A signing service faked at the network. It offers key 1 at once and holds each sign
/// call until the test answers it: every call sends the test a sender, and the service
/// answers with a signature when the test sends on it.
async fn held_signer(
    dir: &std::path::Path,
) -> (Signer, mpsc::UnboundedReceiver<oneshot::Sender<()>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (calls, held) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            tokio::spawn(answer(stream, calls.clone()));
        }
    });
    let credential = dir.join("signer.credential");
    std::fs::write(&credential, "secret").unwrap();
    std::fs::set_permissions(&credential, std::fs::Permissions::from_mode(0o600)).unwrap();
    let signer = ServiceSigner::new(
        &url,
        Credential::read(&credential).unwrap(),
        Duration::from_secs(3600),
        Duration::ZERO,
    )
    .unwrap();
    (Signer::Service(signer), held)
}

/// Answers one call to the fake signing service, then closes the connection.
async fn answer(stream: TcpStream, calls: mpsc::UnboundedSender<oneshot::Sender<()>>) {
    let mut stream = BufReader::new(stream);
    let mut request_line = String::new();
    stream.read_line(&mut request_line).await.unwrap();
    let mut length = 0;
    loop {
        let mut line = String::new();
        stream.read_line(&mut line).await.unwrap();
        if line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; length];
    stream.read_exact(&mut body).await.unwrap();
    let body = if request_line.starts_with("GET /keys") {
        r#"{"keys": [{"id": 1}]}"#.to_owned()
    } else {
        let (answer, answered) = oneshot::channel();
        calls.send(answer).unwrap();
        if answered.await.is_err() {
            return;
        }
        format!(r#"{{"signature": "{}"}}"#, BASE64.encode([0xab; 64]))
    };
    let response = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
         connection: close\r\n\r\n{body}",
        body.len()
    );
    stream
        .get_mut()
        .write_all(response.as_bytes())
        .await
        .unwrap();
}
