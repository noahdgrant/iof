//! The service signer: a signing service the operator runs, so the key never reaches IoF
//! (IOF-134). The service is faked at the network.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use iof_server::config::SignerConfig;
use iof_server::signer::{Credential, ServiceSigner, Signer};
use serde_json::json;
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// The base64 of 64 bytes of 0xAB, a signature as the service returns it.
const SIGNATURE: &str =
    "q6urq6urq6urq6urq6urq6urq6urq6urq6urq6urq6urq6urq6urq6urq6urq6urq6urq6urq6urq6urq6urqw==";

/// A wait longer than any call to the fake service takes, so a test that sets it hits it
/// only when the service is made to hang.
const TIMEOUT: Duration = Duration::from_secs(10);

/// Writes `text` to a credential file with permission bits `mode`.
fn credential_file(dir: &Path, text: &str, mode: u32) -> PathBuf {
    let path = dir.join("signer.credential");
    std::fs::write(&path, text).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    path
}

/// The credential `secret`, read from a file the way the server reads it.
fn credential() -> Credential {
    let dir = tempfile::tempdir().unwrap();
    Credential::read(&credential_file(dir.path(), "secret\n", 0o600)).unwrap()
}

/// A service signer at `uri` that waits `timeout` for each call and `first_wait` before
/// its first retry.
fn service(uri: &str, timeout: Duration, first_wait: Duration) -> Signer {
    Signer::Service(ServiceSigner::new(uri, credential(), timeout, first_wait).unwrap())
}

fn signer(server: &MockServer) -> Signer {
    service(&server.uri(), TIMEOUT, Duration::ZERO)
}

#[tokio::test]
async fn lists_the_keys_the_service_offers() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/keys"))
        .and(header("authorization", "Bearer secret"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"keys": [{"id": 1}, {"id": 2}]})),
        )
        .expect(1)
        .mount(&server)
        .await;

    assert_eq!(signer(&server).keys().await.unwrap(), [1, 2]);
}

#[tokio::test]
async fn sends_the_key_id_and_the_bytes_and_returns_the_signature() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/sign"))
        .and(header("authorization", "Bearer secret"))
        .and(body_json(json!({"key_id": 2, "bytes": "ZmxhZyBzZXQ="})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"signature": SIGNATURE})))
        .expect(1)
        .mount(&server)
        .await;

    assert_eq!(
        signer(&server).sign(2, b"flag set").await.unwrap(),
        [0xAB; 64]
    );
}

#[tokio::test]
async fn a_trailing_slash_on_the_url_is_not_doubled() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/keys"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"keys": [{"id": 4}]})))
        .mount(&server)
        .await;
    let signer = service(&format!("{}/", server.uri()), TIMEOUT, Duration::ZERO);

    assert_eq!(signer.keys().await.unwrap(), [4]);
}

/// Mounts a response the service gives once, before it answers with `keys`.
async fn fails_once_then_lists_keys(server: &MockServer, failure: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path("/keys"))
        .respond_with(failure)
        .up_to_n_times(1)
        .with_priority(1)
        .expect(1)
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/keys"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"keys": [{"id": 1}]})))
        .expect(1)
        .mount(server)
        .await;
}

#[tokio::test]
async fn retries_a_server_error() {
    let server = MockServer::start().await;
    fails_once_then_lists_keys(&server, ResponseTemplate::new(503)).await;

    assert_eq!(signer(&server).keys().await.unwrap(), [1]);
}

#[tokio::test]
async fn retries_a_rate_limit() {
    let server = MockServer::start().await;
    fails_once_then_lists_keys(&server, ResponseTemplate::new(429)).await;

    assert_eq!(signer(&server).keys().await.unwrap(), [1]);
}

#[tokio::test]
async fn gives_up_after_three_server_errors() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/sign"))
        .respond_with(ResponseTemplate::new(500))
        .expect(3)
        .mount(&server)
        .await;

    let error = signer(&server).sign(2, b"flag set").await.unwrap_err();

    assert_eq!(
        error,
        format!(
            "the signing service at {}/sign answered 500 Internal Server Error",
            server.uri()
        )
    );
}

#[tokio::test]
async fn does_not_retry_a_refused_credential() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/keys"))
        .respond_with(ResponseTemplate::new(401))
        .expect(1)
        .mount(&server)
        .await;

    let error = signer(&server).keys().await.unwrap_err();

    assert_eq!(
        error,
        format!(
            "the signing service at {}/keys answered 401 Unauthorized",
            server.uri()
        )
    );
}

#[tokio::test]
async fn retries_a_service_it_cannot_reach() {
    // A port that was free a moment ago and has nothing listening on it now.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let uri = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    // Three attempts wait 20 ms and then 40 ms between them; one attempt waits none.
    let signer = service(&uri, TIMEOUT, Duration::from_millis(20));
    let start = Instant::now();

    let error = signer.keys().await.unwrap_err();

    assert!(
        start.elapsed() >= Duration::from_millis(60),
        "{:?}",
        start.elapsed()
    );
    assert!(
        error.starts_with(&format!("cannot reach the signing service at {uri}/keys:")),
        "{error}"
    );
}

#[tokio::test]
async fn retries_a_service_that_does_not_answer_in_time() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/keys"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"keys": [{"id": 1}]}))
                .set_delay(TIMEOUT),
        )
        .expect(3)
        .mount(&server)
        .await;
    let signer = service(&server.uri(), Duration::from_millis(50), Duration::ZERO);

    let error = signer.keys().await.unwrap_err();

    assert!(
        error.starts_with(&format!(
            "cannot reach the signing service at {}/keys:",
            server.uri()
        )),
        "{error}"
    );
}

#[tokio::test]
async fn retries_an_answer_that_stalls_after_its_headers() {
    // Wiremock delays the whole answer, so a plain socket sends the status line and the
    // headers, promises a body and never sends it.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let uri = format!("http://{}", listener.local_addr().unwrap());
    let connections = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = connections.clone();
    std::thread::spawn(move || {
        let mut open = Vec::new();
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let mut request = Vec::new();
            let mut byte = [0u8; 1];
            while !request.ends_with(b"\r\n\r\n") {
                std::io::Read::read_exact(&mut stream, &mut byte).unwrap();
                request.push(byte[0]);
            }
            std::io::Write::write_all(
                &mut stream,
                b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 100\r\n\r\n",
            )
            .unwrap();
            open.push(stream);
        }
    });
    let signer = service(&uri, Duration::from_millis(50), Duration::ZERO);

    let error = signer.keys().await.unwrap_err();

    assert_eq!(connections.load(std::sync::atomic::Ordering::SeqCst), 3);
    assert!(
        error.starts_with(&format!(
            "the signing service at {uri}/keys gave an answer IoF cannot read:"
        )),
        "{error}"
    );
}

#[tokio::test]
async fn refuses_a_signature_that_is_not_64_bytes() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/sign"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"signature": "q6ur"})))
        .mount(&server)
        .await;

    let error = signer(&server).sign(2, b"flag set").await.unwrap_err();

    assert_eq!(
        error,
        format!(
            "the signing service at {}/sign returned a signature of 3 bytes, not 64",
            server.uri()
        )
    );
}

#[tokio::test]
async fn refuses_a_signature_that_is_not_base64() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/sign"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"signature": "not base64!"})))
        .mount(&server)
        .await;

    let error = signer(&server).sign(2, b"flag set").await.unwrap_err();

    assert!(
        error.starts_with(&format!(
            "the signing service at {}/sign returned a signature that is not base64:",
            server.uri()
        )),
        "{error}"
    );
}

#[tokio::test]
async fn refuses_an_answer_in_another_shape() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/keys"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"ids": [1]})))
        .expect(1)
        .mount(&server)
        .await;

    let error = signer(&server).keys().await.unwrap_err();

    assert!(
        error.starts_with(&format!(
            "the signing service at {}/keys gave an answer IoF cannot read:",
            server.uri()
        )),
        "{error}"
    );
}

/// The `[signer]` table for a service at `url`, its credential in a file with `mode`.
fn service_config(dir: &Path, url: &str, mode: u32, timeout_ms: u64) -> SignerConfig {
    SignerConfig::Service {
        url: url.into(),
        credential_file: credential_file(dir, "secret\n", mode),
        timeout_ms,
    }
}

#[test]
fn opens_a_service_at_an_https_url() {
    let dir = tempfile::tempdir().unwrap();
    let config = service_config(dir.path(), "https://signer.example", 0o600, 5000);

    assert!(matches!(Signer::open(&config), Ok(Signer::Service(_))));
}

#[test]
fn refuses_a_service_url_that_is_not_https() {
    let dir = tempfile::tempdir().unwrap();
    let config = service_config(dir.path(), "http://signer.example", 0o600, 5000);

    assert_eq!(
        Signer::open(&config).err().unwrap(),
        "the signing service URL http://signer.example must start with https://, \
         so the credential and the flag sets are not sent in the clear"
    );
}

#[test]
fn refuses_a_timeout_of_zero() {
    let dir = tempfile::tempdir().unwrap();
    let config = service_config(dir.path(), "https://signer.example", 0o600, 0);

    assert_eq!(
        Signer::open(&config).err().unwrap(),
        "the signing service timeout_ms is 0, so every call would fail; set it above 0"
    );
}

#[test]
fn refuses_a_credential_file_others_can_read() {
    for mode in [0o640, 0o604] {
        let dir = tempfile::tempdir().unwrap();
        let config = service_config(dir.path(), "https://signer.example", mode, 5000);

        assert_eq!(
            Signer::open(&config).err().unwrap(),
            format!(
                "the credential file {} can be read by others than its owner; \
                 run chmod 600 on it",
                dir.path().join("signer.credential").display()
            ),
            "mode {mode:o}"
        );
    }
}

#[test]
fn refuses_a_missing_credential_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("absent");
    let config = SignerConfig::Service {
        url: "https://signer.example".into(),
        credential_file: path.clone(),
        timeout_ms: 5000,
    };

    let error = Signer::open(&config).err().unwrap();

    assert!(
        error.starts_with(&format!(
            "cannot read the credential file {}:",
            path.display()
        )),
        "{error}"
    );
}

#[test]
fn a_credential_does_not_show_in_debug_output() {
    assert_eq!(format!("{:?}", credential()), "[redacted]");
}

/// A service offering keys 1 and 2, where 2 is the newer.
async fn offering_keys_1_and_2() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/keys"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"keys": [{"id": 1}, {"id": 2}]})),
        )
        .mount(&server)
        .await;
    server
}

#[tokio::test]
async fn a_device_holding_only_the_older_key_gets_a_set_signed_with_it() {
    let server = offering_keys_1_and_2().await;
    Mock::given(method("POST"))
        .and(path("/sign"))
        .and(body_json(json!({"key_id": 1, "bytes": "ZmxhZyBzZXQ="})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"signature": SIGNATURE})))
        .expect(1)
        .mount(&server)
        .await;
    let signer = signer(&server);

    let key_id = signer.key_for(Some(&[1])).await.unwrap();

    assert_eq!(key_id, 1);
    assert_eq!(signer.sign(key_id, b"flag set").await.unwrap(), [0xAB; 64]);
}

#[tokio::test]
async fn a_device_holding_both_keys_gets_the_newer() {
    let server = offering_keys_1_and_2().await;

    assert_eq!(signer(&server).key_for(Some(&[1, 2])).await.unwrap(), 2);
}

#[tokio::test]
async fn a_device_that_has_not_reported_its_keys_gets_the_newest() {
    let server = offering_keys_1_and_2().await;

    assert_eq!(signer(&server).key_for(None).await.unwrap(), 2);
}

#[tokio::test]
async fn no_key_for_a_device_that_holds_none_the_signer_offers() {
    let server = offering_keys_1_and_2().await;

    assert_eq!(
        signer(&server).key_for(Some(&[3])).await.unwrap_err(),
        "the signer offers keys [1, 2] and the device holds [3], so no set can be signed for it"
    );
}

#[tokio::test]
async fn no_key_when_the_service_offers_none() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/keys"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"keys": []})))
        .mount(&server)
        .await;

    assert_eq!(
        signer(&server).key_for(None).await.unwrap_err(),
        "the signer offers no keys"
    );
}
