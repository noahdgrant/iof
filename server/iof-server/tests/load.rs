//! IOF-53: with 100 devices, a change for all devices reaches each one at its next
//! check-in. The test runs `iof-server serve` as an operator runs it, and 100 simulated
//! devices check in at once over HTTP through a connector key.
//!
//! It runs without the test harness, so the check-in times it reports always reach the
//! output of `cargo test`. Run it alone with `cargo test --test load`.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use iof_protocol::vectors::{self, open_sign1};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

const BINARY: &str = env!("CARGO_BIN_EXE_iof-server");

/// The number of simulated devices.
const DEVICES: usize = 100;

/// A running server, stopped when dropped.
struct Server {
    child: Child,
    address: String,
    /// Held open so the server can still write on stderr.
    _stderr: std::io::BufReader<std::process::ChildStderr>,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Writes a configuration for plain HTTP on a free port with a key file holding the
/// shared test key 1, and a rate limit no simulated fleet reaches.
fn config(dir: &Path) -> PathBuf {
    let key = dir.join("signing.pem");
    std::fs::copy(vectors::path("keys/key-1-private.pem"), &key).unwrap();
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
    let path = dir.join("iof.toml");
    let body = format!(
        "listen = \"127.0.0.1:0\"\ndatabase = \"{}\"\nmax_body_bytes = 65536\n\
         request_timeout_seconds = 60\ndatabase_wait_ms = 20000\nrate_limit_requests = 100000\n\
         rate_limit_window_seconds = 60\ninsecure_http = true\n\
         [signer]\nkind = \"file\"\npath = \"{}\"\nkey_id = 1\n",
        dir.join("iof.db").display(),
        key.display()
    );
    std::fs::write(&path, body).unwrap();
    path
}

/// Creates the first operator key and returns it.
fn init(config: &Path) -> String {
    let output = Command::new(BINARY)
        .args([Path::new("init"), config, Path::new("alice")])
        .output()
        .unwrap();
    assert!(output.status.success(), "init: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// Starts the server and waits for the line that says where it serves.
async fn start(config: &Path) -> Server {
    let mut child = Command::new(BINARY)
        .arg("serve")
        .arg(config)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stderr = std::io::BufReader::new(child.stderr.take().unwrap());
    let mut line = String::new();
    std::io::BufRead::read_line(&mut stderr, &mut line).unwrap();
    let address = line
        .trim_end()
        .strip_prefix("iof-server: serving http://")
        .unwrap_or_else(|| panic!("unexpected first line: {line:?}"))
        .to_owned();
    Server {
        child,
        address,
        _stderr: stderr,
    }
}

/// Sends one request on a new connection and returns the status code and the body.
async fn send(address: &str, method: &str, uri: &str, key: &str, body: &str) -> (u16, String) {
    let mut stream = BufReader::new(TcpStream::connect(address).await.unwrap());
    let request = format!(
        "{method} {uri} HTTP/1.1\r\nHost: iof\r\nConnection: close\r\n\
         Authorization: Bearer {key}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\n\r\n{body}",
        body.len()
    );
    stream
        .get_mut()
        .write_all(request.as_bytes())
        .await
        .unwrap();
    let mut status_line = String::new();
    stream.read_line(&mut status_line).await.unwrap();
    let status = status_line
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or_else(|| panic!("{method} {uri}: no status in {status_line:?}"));
    let mut rest = String::new();
    stream.read_to_string(&mut rest).await.unwrap();
    let (_, body) = rest.split_once("\r\n\r\n").unwrap_or(("", ""));
    (status, body.to_owned())
}

/// The payload of the flag set in a check-in answer's body.
fn payload(body: &str) -> Vec<u8> {
    let json: serde_json::Value = serde_json::from_str(body).unwrap();
    let set = json["flag_set"]
        .as_str()
        .unwrap_or_else(|| panic!("no flag set in {body}"));
    open_sign1(&BASE64.decode(set).unwrap()).1
}

/// The number of a set: the uint after key 2 of its payload.
fn number(payload: &[u8]) -> u64 {
    let mut payload = minicbor::Decoder::new(payload);
    payload.map().unwrap();
    for key in 0..2 {
        assert_eq!(payload.u8().unwrap(), key);
        payload.skip().unwrap();
    }
    assert_eq!(payload.u8().unwrap(), 2);
    payload.u64().unwrap()
}

/// A CBOR text string of fewer than 24 bytes.
fn text(value: &str) -> Vec<u8> {
    assert!(value.len() < 24);
    let mut bytes = vec![0x60 | value.len() as u8];
    bytes.extend(value.as_bytes());
    bytes
}

/// A full report from `device` with sequence 1: firmware "1.0", hardware "r1", declaring
/// flag "f" with no restart, "f" off, and holding key 1.
fn full_report(device: &str) -> String {
    let mut report = vec![0xa6, 0x00, 0x82, 0x01, 0x00, 0x01];
    report.extend(text(device));
    report.extend([0x02, 0x01, 0x04, 0xa3, 0x00]);
    report.extend(text("1.0"));
    report.push(0x01);
    report.extend(text("r1"));
    // 2: [["f", false]]
    report.extend([0x02, 0x81, 0x82, 0x61, b'f', 0xf4]);
    // 5: [{0: "f", 1: 0}]
    report.extend([0x05, 0x81, 0xa2, 0x00, 0x61, b'f', 0x01, 0x00]);
    // 7: [1]
    report.extend([0x07, 0x81, 0x01]);
    format!(r#"{{"report": "{}"}}"#, BASE64.encode(report))
}

/// A changes-only report from `device` with sequence 2, holding set `held`.
fn holding(device: &str, held: u64) -> String {
    let mut report = vec![0xa4, 0x00, 0x82, 0x01, 0x00, 0x01];
    report.extend(text(device));
    report.extend([0x02, 0x02, 0x03, 0x1b]);
    report.extend(held.to_be_bytes());
    format!(r#"{{"report": "{}"}}"#, BASE64.encode(report))
}

/// Every device checks in at once with the body `body` gives it from its index and ID. Returns each device's
/// status, answer and check-in time, in device order.
async fn check_in_all(
    address: &str,
    connector: &str,
    devices: &[String],
    body: impl Fn(usize, &str) -> String,
) -> Vec<(u16, String, Duration)> {
    let tasks: Vec<_> = devices
        .iter()
        .enumerate()
        .map(|(at, device)| {
            let address = address.to_owned();
            let connector = connector.to_owned();
            let uri = format!("/connector/v1/devices/{device}/check-ins");
            let body = body(at, device);
            tokio::spawn(async move {
                let started = Instant::now();
                let (status, answer) = send(&address, "POST", &uri, &connector, &body).await;
                (status, answer, started.elapsed())
            })
        })
        .collect();
    let mut results = Vec::with_capacity(tasks.len());
    for task in tasks {
        results.push(task.await.unwrap());
    }
    results
}

/// One line of check-in times: the count, then the fastest, median, 95th percentile and
/// slowest in milliseconds.
fn times(round: &str, results: &[(u16, String, Duration)]) -> String {
    let mut times: Vec<Duration> = results.iter().map(|(_, _, time)| *time).collect();
    times.sort();
    let at = |fraction: f64| times[((times.len() - 1) as f64 * fraction).round() as usize];
    let ms = |time: Duration| time.as_secs_f64() * 1000.0;
    format!(
        "load: {round}: {} check-ins, min {:.1} ms, median {:.1} ms, p95 {:.1} ms, max {:.1} ms",
        times.len(),
        ms(at(0.0)),
        ms(at(0.5)),
        ms(at(0.95)),
        ms(at(1.0)),
    )
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    // cargo-nextest, which runs the tests in CI, asks which tests there are, and again for
    // those that are ignored.
    if std::env::args().any(|argument| argument == "--list") {
        if !std::env::args().any(|argument| argument == "--ignored") {
            println!("a_change_reaches_every_device: test");
        }
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path());
    let operator = init(&config);
    let server = start(&config).await;
    let address = server.address.as_str();
    let (status, body) = send(
        address,
        "POST",
        "/v1/keys",
        &operator,
        r#"{"name": "load", "kind": "connector"}"#,
    )
    .await;
    assert_eq!(status, 201, "{body}");
    let json: serde_json::Value = serde_json::from_str(&body).unwrap();
    let connector = json["key"].as_str().unwrap().to_owned();
    let (status, body) = send(address, "POST", "/v1/flags", &operator, r#"{"name": "f"}"#).await;
    assert_eq!(status, 201, "{body}");
    let devices: Vec<String> = (0..DEVICES).map(|n| format!("d{n:03}")).collect();

    // Each device reports in full and gets its first set, with nothing on: key 3 holds
    // an empty array.
    let first = check_in_all(address, &connector, &devices, |_, device| {
        full_report(device)
    })
    .await;
    let mut held = Vec::with_capacity(DEVICES);
    for (device, (status, body, _)) in devices.iter().zip(&first) {
        assert_eq!(*status, 200, "{device}: {body}");
        let payload = payload(body);
        assert!(payload.windows(2).any(|w| w == [0x03, 0x80]), "{device}");
        held.push(number(&payload));
    }
    println!("{}", times("first check-in, full report", &first));

    // Each device reports holding it, and is sent nothing.
    let holds = check_in_all(address, &connector, &devices, |at, device| {
        holding(device, held[at])
    })
    .await;
    for (device, (status, body, _)) in devices.iter().zip(&holds) {
        assert_eq!((*status, body.as_str()), (200, "{}"), "{device}");
    }

    // The operator turns "f" on for all devices.
    let (status, body) = send(
        address,
        "PUT",
        "/v1/flags/f/settings/all",
        &operator,
        r#"{"value": "on"}"#,
    )
    .await;
    assert_eq!(status, 204, "{body}");

    // At its next check-in, each device gets a newer set listing "f" on: key 3 holds an
    // array of one flag, {0: "f"}.
    let next = check_in_all(address, &connector, &devices, |_, _| "{}".to_owned()).await;
    for ((device, (status, body, _)), before) in devices.iter().zip(&next).zip(&held) {
        assert_eq!(*status, 200, "{device}: {body}");
        let payload = payload(body);
        let id = [vec![0x01], text(device)].concat();
        assert!(payload.windows(id.len()).any(|w| w == id), "{device}");
        assert!(
            payload
                .windows(6)
                .any(|w| w == [0x03, 0x81, 0xa1, 0x00, 0x61, b'f']),
            "{device}: f is not on"
        );
        assert!(number(&payload) > *before, "{device}: the set is not newer");
    }
    println!("{}", times("next check-in after a change for all", &next));
    drop(server);
}
