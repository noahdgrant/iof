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
use iof_server::roles::Role;
use iof_server::server::{App, refusing, routes};
use iof_server::signer::{Credential, ServiceSigner, Signer};

/// How long each request may wait for the database.
const WAIT: Duration = Duration::from_millis(300);
const TIMEOUT: Duration = Duration::from_secs(30);
/// How much later than `WAIT` a refusal may come, however loaded the machine.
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
/// `Retry-After` of 1 or 2 seconds, `WAIT` rounded up and twice that, within `WAIT` of
/// `sent` and `SLACK` more.
fn assert_refused(answer: &Answer, sent: Instant) {
    let took = sent.elapsed();
    assert_eq!(answer.status, StatusCode::SERVICE_UNAVAILABLE, "{answer:?}");
    assert!(
        matches!(answer.retry_after, Some(1 | 2)),
        "Retry-After: {answer:?}"
    );
    assert!(
        took >= WAIT,
        "refused after {took:?}, before its wait ran out"
    );
    assert!(took < WAIT + SLACK, "refused after {took:?}");
}

/// A check-in that waits out its budget for a connection is refused, and nothing of it is
/// kept: the connector sends the report again.
#[tokio::test]
async fn a_check_in_that_waits_out_its_budget_is_refused_and_applies_nothing() {
    let server = server(None).await;
    // The serving pool's one connection, which every request waits for.
    let held = server.pool.raw().acquire().await.unwrap();

    let sent = Instant::now();
    let answer = server.send(server.check_in(true)).await;

    assert_refused(&answer, sent);
    drop(held);
    assert_eq!(server.device().await, None);
}

/// Every kind of request waiting for the database is refused the same way, never with 500
/// or 408: a read route, a change, a page of the web UI and a request to MCP.
#[tokio::test]
async fn reads_changes_web_ui_and_mcp_requests_that_wait_out_their_budget_are_refused() {
    let server = server(None).await;
    let held = server.pool.raw().acquire().await.unwrap();
    let mcp = r#"{"jsonrpc": "2.0", "id": 1, "method": "tools/list"}"#;
    let requests = [
        server.operator("GET", "/v1/flags", ""),
        server.operator("POST", "/v1/flags", r#"{"name": "a"}"#),
        server.operator("POST", "/mcp", mcp),
        Request::get("/api/session")
            .header(header::COOKIE, "iof_session=anything")
            .body(Body::empty())
            .unwrap(),
    ];

    for request in requests {
        let what = format!("{} {}", request.method(), request.uri());
        let sent = Instant::now();
        let answer = server.send(request).await;

        assert_refused(&answer, sent);
        assert!(answer.body.contains("busy"), "{what}: {answer:?}");
    }
    drop(held);
}

/// On PostgreSQL a check-in that waits for its project's turn, or for its device's record,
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
    use iof_server::database::locks::{INSTALL, LOCKS, PROJECTS};
    let turn = format!(
        "BEGIN; SELECT pg_advisory_xact_lock_shared({LOCKS}, {INSTALL}); \
         SELECT pg_advisory_xact_lock({PROJECTS}, hashtext('default'))"
    );
    let row = "BEGIN; SELECT 1 FROM devices WHERE id = 'd' FOR UPDATE";

    for holding in [turn.as_str(), row] {
        test_database::run(&mut holder, holding).await;
        let sent = Instant::now();
        let answer = server.send(server.check_in(true)).await;

        assert_refused(&answer, sent);
        test_database::run(&mut holder, "ROLLBACK").await;
        let device = server.device().await.unwrap();
        assert_eq!(device.report_sequence, None, "{holding}");
    }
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
    let connection = server.pool.raw().acquire().await.unwrap();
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
