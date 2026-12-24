//! `metrics_listen`: each copy's metrics, in Prometheus's text format, on an address of
//! their own (IOF-411). See "Metrics" in the server design.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Child, ChildStderr, Command, Stdio};
use std::time::Duration;

/// A running server, stopped when dropped.
struct Server {
    child: Child,
    address: SocketAddr,
    metrics: SocketAddr,
    _stderr: BufReader<ChildStderr>,
    _dir: tempfile::TempDir,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Starts the server under `ulimit -n <files>`, answering `requests` requests a minute from
/// each peer, and reads both addresses from its log.
fn start(files: u32, requests: u32) -> Server {
    let dir = tempfile::tempdir().unwrap();
    let key = dir.path().join("signing.pem");
    let vectors = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../protocol/vectors/keys");
    std::fs::copy(vectors.join("key-1-private.pem"), &key).unwrap();
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
    let config = dir.path().join("iof.toml");
    let text = format!(
        "listen = \"127.0.0.1:0\"\nmetrics_listen = \"127.0.0.1:0\"\ndatabase = \"{}\"\n\
         max_body_bytes = 100\nrequest_timeout_seconds = 30\ndatabase_wait_ms = 10000\n\
         rate_limit_requests = {requests}\nrate_limit_window_seconds = 60\n\
         insecure_http = true\n[signer]\nkind = \"file\"\npath = \"{}\"\nkey_id = 1\n",
        dir.path().join("iof.db").display(),
        key.display()
    );
    std::fs::write(&config, text).unwrap();
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(format!("ulimit -n {files} && exec \"$0\" serve \"$1\""))
        .arg(env!("CARGO_BIN_EXE_iof-server"))
        .arg(&config)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stderr = BufReader::new(child.stderr.take().unwrap());
    let mut address = |before: &str, after: &str| {
        let mut line = String::new();
        stderr.read_line(&mut line).unwrap();
        line.trim_end()
            .strip_prefix(before)
            .and_then(|rest| rest.strip_suffix(after))
            .unwrap_or_else(|| panic!("unexpected line: {line:?}"))
            .parse()
            .unwrap()
    };
    Server {
        address: address("iof-server: serving http://", ""),
        metrics: address("iof-server: metrics on http://", "/metrics"),
        child,
        _stderr: stderr,
        _dir: dir,
    }
}

/// What `address` answers a GET of `path`, or what arrived within 20 seconds.
fn get(address: SocketAddr, path: &str) -> String {
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: iof\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut answer = Vec::new();
    let _ = stream.read_to_end(&mut answer);
    String::from_utf8(answer).unwrap()
}

/// The value of the series written `series` on the page.
fn value(page: &str, series: &str) -> f64 {
    page.lines()
        .find_map(|line| line.strip_prefix(series)?.strip_prefix(' '))
        .unwrap_or_else(|| panic!("no {series} in {page}"))
        .parse()
        .unwrap()
}

#[test]
fn metrics_are_on_their_own_address_and_not_with_the_apis() {
    let server = start(1000, 1000);

    let public = get(server.address, "/metrics");
    let page = get(server.metrics, "/metrics");
    let elsewhere = get(server.metrics, "/v1/flags");

    assert!(!public.contains("iof_requests_total"), "{public}");
    assert!(page.starts_with("HTTP/1.1 200 OK\r\n"), "{page}");
    assert!(
        page.contains("content-type: text/plain; version=0.0.4"),
        "{page}"
    );
    assert_eq!(
        value(
            &page,
            "iof_requests_total{request=\"other\",status=\"503\"}"
        ),
        0.0
    );
    assert!(elsewhere.starts_with("HTTP/1.1 404 "), "{elsewhere}");
}

#[test]
fn a_request_over_the_rate_limit_is_counted_and_the_metrics_have_no_limit() {
    let server = start(1000, 1);
    let check_in = "/connector/v1/devices/d/check-ins";
    get(server.address, check_in);
    get(server.address, check_in);

    get(server.metrics, "/metrics");
    let page = get(server.metrics, "/metrics");

    assert_eq!(
        value(
            &page,
            "iof_requests_total{request=\"check_in\",status=\"429\"}"
        ),
        1.0
    );
}

#[test]
fn open_connections_are_shown_with_the_limit_on_open_files() {
    let server = start(300, 1000);
    let _held: Vec<_> = (0..20)
        .map(|_| TcpStream::connect(server.address).unwrap())
        .collect();
    // Answered once every connection before it has been accepted.
    get(server.address, "/v1/nothing");

    let page = get(server.metrics, "/metrics");

    assert!(value(&page, "iof_open_connections") >= 20.0, "{page}");
    assert_eq!(value(&page, "iof_open_files_limit"), 300.0);
}

/// A copy that holds every file it may have open accepts no connection to its APIs, and
/// still answers each reader of its metrics, which is when they are needed.
#[test]
fn a_server_out_of_open_files_still_answers_its_metrics() {
    let server = start(100, 1000);
    // More than the files it may open, and few enough that those it cannot accept fit in the
    // listener's queue of 128: past that, connecting waits until it times out.
    let _held: Vec<_> = (0..120)
        .map(|_| TcpStream::connect(server.address).unwrap())
        .collect();

    for _ in 0..5 {
        let page = get(server.metrics, "/metrics");
        assert!(value(&page, "iof_open_connections") > 20.0, "{page}");
    }
}
