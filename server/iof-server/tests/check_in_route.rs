//! The connector's check-in call over HTTP, and the keys every route asks for: a connector
//! key reaches the check-in call and nothing else (IOF-40, IOF-120).

use iof_server_test_support::database as test_database;

use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use tower::ServiceExt;

use iof_protocol::vectors;
use iof_server::config::SignerConfig;
use iof_server::database;
use iof_server::keys::{self, Kind};
use iof_server::roles::Role;

/// A project admin.
const ADMIN: Role = Role::ProjectAdmin;
use iof_server::server::{App, routes};
use iof_server::signer::{Credential, ServiceSigner, Signer};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};

const CHECK_IN: &str = "/connector/v1/devices/dev-1/check-ins";

struct Api {
    dir: tempfile::TempDir,
    routes: Router,
    operator: String,
    connector: String,
}

/// The routes over a migrated database with one operator key and one connector key, and
/// a file signer holding the shared test key 1.
async fn api() -> Api {
    let dir = tempfile::tempdir().unwrap();
    let key = dir.path().join("signing.pem");
    std::fs::copy(vectors::path("keys/key-1-private.pem"), &key).unwrap();
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
    let signer = Signer::open(&SignerConfig::File {
        path: key,
        key_id: 1,
    })
    .unwrap();
    api_with(dir, signer).await
}

/// The routes over a migrated database in `dir` with one operator key and one connector
/// key, and `signer`.
async fn api_with(dir: tempfile::TempDir, signer: Signer) -> Api {
    let path = test_database::database(dir.path());
    database::migrate(&path).await.unwrap();
    let mut connection = database::open(&path).await.unwrap();
    let (_, operator) = keys::create(
        &mut connection,
        "alice",
        Kind::Operator,
        Some(ADMIN),
        "test",
        1,
    )
    .await
    .unwrap();
    let (_, connector) = keys::create(&mut connection, "lwm2m", Kind::Connector, None, "alice", 1)
        .await
        .unwrap();
    drop(connection);
    let pool = database::pool(&path).await.unwrap();
    Api {
        dir,
        routes: routes(Arc::new(App::new(pool, signer)), false),
        operator,
        connector,
    }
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

impl Api {
    /// Sends a request with `key` as its bearer token, when there is one, and returns the
    /// status and the body as text.
    async fn send(
        &self,
        method: &str,
        uri: &str,
        key: Option<&str>,
        body: &str,
    ) -> (StatusCode, String) {
        let mut request = Request::builder().method(method).uri(uri);
        if let Some(key) = key {
            request = request.header("authorization", format!("Bearer {key}"));
        }
        let request = request
            .header("content-type", "application/json")
            .body(Body::from(body.to_owned()))
            .unwrap();
        let response = self.routes.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (status, String::from_utf8(bytes.to_vec()).unwrap())
    }

    /// Runs `sql` on the database through a second connection, as an operator change would.
    async fn run(&self, sql: &'static str) {
        let mut connection = database::open(test_database::database(self.dir.path()))
            .await
            .unwrap();
        sqlx::raw_sql(sql).execute(&mut connection).await.unwrap();
    }

    async fn check_in(&self, body: &str) -> (StatusCode, String) {
        self.check_in_from("dev-1", body).await
    }

    async fn check_in_from(&self, device: &str, body: &str) -> (StatusCode, String) {
        let key = self.connector.clone();
        let uri = format!("/connector/v1/devices/{device}/check-ins");
        self.send("POST", &uri, Some(&key), body).await
    }
}

/// The flag set in a 200 answer's body.
fn flag_set(body: &str) -> Vec<u8> {
    let json: serde_json::Value = serde_json::from_str(body).unwrap();
    BASE64.decode(json["flag_set"].as_str().unwrap()).unwrap()
}

#[tokio::test]
async fn a_check_in_with_a_connector_key_gets_the_device_s_set() {
    let api = api().await;

    let (status, body) = api.check_in("{}").await;

    assert_eq!(status, StatusCode::OK);
    let set = flag_set(&body);
    // A tagged COSE_Sign1 message whose protected header names key 1.
    assert_eq!(
        set[..9],
        [0xd2, 0x84, 0x46, 0xa2, 0x01, 0x28, 0x04, 0x41, 0x01]
    );
}

#[tokio::test]
async fn the_same_set_is_returned_until_a_report_says_the_device_holds_it() {
    let api = api().await;
    let (_, first) = api.check_in("{}").await;

    let (status, second) = api.check_in("{}").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(flag_set(&second), flag_set(&first));
}

#[tokio::test]
async fn a_report_in_the_body_is_applied() {
    let api = api().await;
    // ok-full is a full report from device "d".
    let report = BASE64.encode(vectors::read("report/ok-full.hex"));
    let uri = "/connector/v1/devices/d/check-ins";
    let key = api.connector.clone();

    let (status, body) = api
        .send(
            "POST",
            uri,
            Some(&key),
            &format!(r#"{{"report": "{report}"}}"#),
        )
        .await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.starts_with(r#"{"flag_set":""#), "{body}");
}

#[tokio::test]
async fn a_report_that_cannot_be_applied_is_answered_400() {
    let api = api().await;
    let other_device = BASE64.encode(vectors::read("report/ok-full.hex"));
    let malformed = BASE64.encode(vectors::read("report/bad-missing-sequence.hex"));
    let cases = [
        format!(r#"{{"report": "{other_device}"}}"#),
        format!(r#"{{"report": "{malformed}"}}"#),
        r#"{"report": "not base64!"}"#.to_owned(),
        r#"{"report": 7}"#.to_owned(),
        "not json".to_owned(),
    ];
    for body in cases {
        let (status, answer) = api.check_in(&body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}: {answer}");
        assert!(answer.starts_with(r#"{"error":"#), "{body}: {answer}");
    }
}

#[tokio::test]
async fn nothing_is_returned_once_the_device_holds_its_set() {
    let api = api().await;
    let uri = "/connector/v1/devices/d/check-ins";
    let key = api.connector.clone();
    // ok-full is a full report from "d" with sequence 1, so no full report is requested.
    let full = BASE64.encode(vectors::read("report/ok-full.hex"));
    let (_, first) = api
        .send(
            "POST",
            uri,
            Some(&key),
            &format!(r#"{{"report": "{full}"}}"#),
        )
        .await;
    let number = number(&flag_set(&first));
    // A changes-only report from "d": version [1, 0], sequence 2, holding `number`.
    let mut report = vec![
        0xa4, 0x00, 0x82, 0x01, 0x00, 0x01, 0x61, b'd', 0x02, 0x02, 0x03, 0x1b,
    ];
    report.extend(number.to_be_bytes());
    let body = format!(r#"{{"report": "{}"}}"#, BASE64.encode(report));

    let (status, answer) = api.send("POST", uri, Some(&key), &body).await;

    assert_eq!((status, answer.as_str()), (StatusCode::OK, "{}"));
}

#[tokio::test]
async fn a_check_in_without_a_valid_connector_key_is_refused() {
    let api = api().await;
    let operator = api.operator.clone();
    let cases = [
        (None, StatusCode::UNAUTHORIZED),
        (Some("iof_connector_00"), StatusCode::UNAUTHORIZED),
        (Some(operator.as_str()), StatusCode::FORBIDDEN),
    ];
    for (key, expected) in cases {
        let (status, body) = api.send("POST", CHECK_IN, key, "{}").await;
        assert_eq!(status, expected, "{key:?}: {body}");
    }
}

#[tokio::test]
async fn a_revoked_connector_key_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = test_database::database(dir.path());
    database::migrate(&path).await.unwrap();
    let mut connection = database::open(&path).await.unwrap();
    let (id, connector) = keys::create(&mut connection, "lwm2m", Kind::Connector, None, "alice", 1)
        .await
        .unwrap();
    keys::revoke(&mut connection, id, 2).await.unwrap();
    let key = dir.path().join("signing.pem");
    std::fs::copy(vectors::path("keys/key-1-private.pem"), &key).unwrap();
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
    let signer = Signer::open(&SignerConfig::File {
        path: key,
        key_id: 1,
    })
    .unwrap();
    let request = Request::post(CHECK_IN)
        .header("authorization", format!("Bearer {connector}"))
        .body(Body::from("{}"))
        .unwrap();

    drop(connection);
    let pool = database::pool(&path).await.unwrap();
    let response = routes(Arc::new(App::new(pool, signer)), false)
        .oneshot(request)
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

/// IOF-120: a connector key is refused on every route but the check-in call, and an
/// operator key gets past the key check on each of them.
#[tokio::test]
async fn a_connector_key_is_refused_on_every_other_route() {
    let api = api().await;
    let connector = api.connector.clone();
    let operator = api.operator.clone();
    let routes = [
        ("POST", "/v1/flags"),
        ("DELETE", "/v1/flags/f"),
        ("PUT", "/v1/flags/f/settings/all"),
        ("PUT", "/v1/flags/f/disable"),
        ("POST", "/v1/flags/f/retries"),
        ("POST", "/v1/groups"),
        ("GET", "/v1/devices"),
        ("DELETE", "/v1/devices/d"),
        ("POST", "/v1/devices/d/report-requests"),
        ("POST", "/v1/keys"),
        ("DELETE", "/v1/keys/999"),
        ("GET", "/v1/change-log"),
    ];
    for (method, uri) in routes {
        let (with_connector, _) = api.send(method, uri, Some(&connector), "{}").await;
        let (without, _) = api.send(method, uri, None, "{}").await;
        let (with_operator, _) = api.send(method, uri, Some(&operator), "{}").await;
        assert_eq!(with_connector, StatusCode::FORBIDDEN, "{method} {uri}");
        assert_eq!(without, StatusCode::UNAUTHORIZED, "{method} {uri}");
        assert!(
            ![StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN].contains(&with_operator),
            "{method} {uri}: {with_operator}"
        );
    }
}

/// A check-in waiting on the signer does not hold up others: while one device's set is
/// being signed, another device still gets its stored set.
#[tokio::test]
async fn a_check_in_waiting_on_the_signer_does_not_hold_up_another() {
    let dir = tempfile::tempdir().unwrap();
    let (signer, mut held) = held_signer(dir.path()).await;
    let api = Arc::new(api_with(dir, signer).await);
    let first = tokio::spawn({
        let api = api.clone();
        async move { api.check_in_from("b", "{}").await }
    });
    held.recv().await.unwrap().send(()).unwrap();
    let (_, stored) = first.await.unwrap();
    let stalled = tokio::spawn({
        let api = api.clone();
        async move { api.check_in_from("a", "{}").await }
    });
    let _unanswered = held.recv().await.unwrap();

    let again = tokio::time::timeout(Duration::from_secs(60), api.check_in_from("b", "{}")).await;

    let (status, body) = again.expect("the check-in waited for the signer");
    assert_eq!(status, StatusCode::OK);
    assert_eq!(flag_set(&body), flag_set(&stored));
    stalled.abort();
}

/// When two check-ins from one device both build a set, the one stored first stays the
/// device's set and the other check-in returns it.
#[tokio::test]
async fn a_set_signed_after_another_was_stored_is_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let (signer, mut held) = held_signer(dir.path()).await;
    let api = Arc::new(api_with(dir, signer).await);
    let earlier = tokio::spawn({
        let api = api.clone();
        async move { api.check_in_from("d", "{}").await }
    });
    let earlier_signature = held.recv().await.unwrap();
    let later = tokio::spawn({
        let api = api.clone();
        async move { api.check_in_from("d", "{}").await }
    });
    held.recv().await.unwrap().send(()).unwrap();
    let (_, stored) = later.await.unwrap();

    earlier_signature.send(()).unwrap();
    let (status, body) = earlier.await.unwrap();

    assert_eq!(status, StatusCode::OK);
    assert_eq!(flag_set(&body), flag_set(&stored));
}

/// The number of a set: the uint after key 2 of the payload of its COSE_Sign1 message.
fn number(set: &[u8]) -> u64 {
    let mut message = minicbor::Decoder::new(set);
    message.tag().unwrap();
    message.array().unwrap();
    message.bytes().unwrap();
    message.skip().unwrap();
    let mut payload = minicbor::Decoder::new(message.bytes().unwrap());
    payload.map().unwrap();
    for key in 0..2 {
        assert_eq!(payload.u8().unwrap(), key);
        payload.skip().unwrap();
    }
    assert_eq!(payload.u8().unwrap(), 2);
    payload.u64().unwrap()
}

/// A body carrying a changes-only report from "d": version [1, 0], `sequence`, holding
/// `held`.
fn holding(sequence: u8, held: u64) -> String {
    let mut report = vec![
        0xa4, 0x00, 0x82, 0x01, 0x00, 0x01, 0x61, b'd', 0x02, sequence, 0x03, 0x1b,
    ];
    report.extend(held.to_be_bytes());
    format!(r#"{{"report": "{}"}}"#, BASE64.encode(report))
}

/// Device "d" has reported in full, declaring `a`, and holds a set signed through `held`.
/// Flag `a` exists and has no setting.
async fn settle(api: &Arc<Api>, held: &mut mpsc::UnboundedReceiver<oneshot::Sender<()>>) {
    api.run("INSERT INTO flags (name, created_at) VALUES ('a', 1)")
        .await;
    let full = BASE64.encode(vectors::read("report/ok-full.hex"));
    let first = tokio::spawn({
        let api = api.clone();
        async move {
            api.check_in_from("d", &format!(r#"{{"report": "{full}"}}"#))
                .await
        }
    });
    held.recv().await.unwrap().send(()).unwrap();
    let (_, body) = first.await.unwrap();
    let (status, answer) = api
        .check_in_from("d", &holding(2, number(&flag_set(&body))))
        .await;
    assert_eq!((status, answer.as_str()), (StatusCode::OK, "{}"));
}

/// When two check-ins from a device holding its set both build a replacement, the one
/// decided later stays the device's set and the other check-in returns it.
#[tokio::test]
async fn a_set_replacing_a_stored_set_is_dropped_when_another_replaced_it_first() {
    let dir = tempfile::tempdir().unwrap();
    let (signer, mut held) = held_signer(dir.path()).await;
    let api = Arc::new(api_with(dir, signer).await);
    settle(&api, &mut held).await;
    api.run("INSERT INTO settings (flag, scope, scope_id, value) VALUES ('a', 'all', '', 'on')")
        .await;
    let earlier = tokio::spawn({
        let api = api.clone();
        async move { api.check_in_from("d", "{}").await }
    });
    let earlier_signature = held.recv().await.unwrap();
    let later = tokio::spawn({
        let api = api.clone();
        async move { api.check_in_from("d", "{}").await }
    });
    held.recv().await.unwrap().send(()).unwrap();
    let (_, stored) = later.await.unwrap();

    earlier_signature.send(()).unwrap();
    let (status, body) = earlier.await.unwrap();

    assert_eq!(status, StatusCode::OK);
    assert_eq!(flag_set(&body), flag_set(&stored));
}

/// IOF-35: when a check-in decided before a flag is disabled gets its signature back first, the set
/// decided after still replaces it, and its check-in returns the flag as disabled.
#[tokio::test]
async fn a_set_decided_after_a_disable_replaces_one_decided_before_it() {
    let dir = tempfile::tempdir().unwrap();
    let (signer, mut held) = held_signer(dir.path()).await;
    let api = Arc::new(api_with(dir, signer).await);
    settle(&api, &mut held).await;
    api.run("INSERT INTO settings (flag, scope, scope_id, value) VALUES ('a', 'all', '', 'on')")
        .await;
    let before = tokio::spawn({
        let api = api.clone();
        async move { api.check_in_from("d", "{}").await }
    });
    let before_signature = held.recv().await.unwrap();
    api.run("INSERT INTO disabled_flags (flag, disabled_by, disabled_at) VALUES ('a', 'alice', 2)")
        .await;
    let after = tokio::spawn({
        let api = api.clone();
        async move { api.check_in_from("d", "{}").await }
    });
    let after_signature = held.recv().await.unwrap();
    before_signature.send(()).unwrap();
    let (_, decided_before) = before.await.unwrap();

    after_signature.send(()).unwrap();
    let (status, body) = after.await.unwrap();
    // The set stored is the one that disables the flag, so the next check-in signs nothing.
    let (_, next) = tokio::time::timeout(Duration::from_secs(60), api.check_in_from("d", "{}"))
        .await
        .expect("the stored set lacked the disabled flag, so a new one waited for the signer");

    let set = flag_set(&body);
    assert_eq!(status, StatusCode::OK);
    assert!(number(&set) > number(&flag_set(&decided_before)));
    // The payload lists "a" under key 4, disabled: 0x04, an array of one, the text "a".
    assert!(set.windows(4).any(|w| w == [0x04, 0x81, 0x61, b'a']));
    assert_eq!(flag_set(&next), set);
}
