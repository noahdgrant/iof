//! A call that fails for a reason that can pass is made again, only when repeating it is
//! safe and can't change the answer. A GET is made again after any such failure. A PUT or
//! DELETE is made again only when the server can't have applied it: no connection, a 429
//! or a 503. A POST is made once. The fake server stands in for the operator API; the wait
//! between attempts is zero.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::time::Duration;

use clap::Parser;
use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use iof_cli::{Cli, Client, Error};

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap()
}

/// How long a test's client waits for an answer. Every delayed answer takes far longer.
const TIMEOUT: Duration = Duration::from_secs(1);
const LONGER: Duration = Duration::from_secs(600);

/// Runs `iof <args>` through the library against `server`.
fn run(server: &str, args: &[&str]) -> Result<Option<serde_json::Value>, Error> {
    let cli = Cli::try_parse_from(std::iter::once("iof").chain(args.iter().copied())).unwrap();
    Client::new(server, "key", Duration::ZERO, TIMEOUT)
        .unwrap()
        .run(&cli.command)
}

/// A port nothing listens on: it was free a moment ago.
fn closed_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// A fake server that answers the first `times` calls of `verb route` with `first`, then
/// with 200 and `{"devices": []}`.
fn after(
    runtime: &tokio::runtime::Runtime,
    verb: &str,
    route: &str,
    first: ResponseTemplate,
    times: u64,
) -> MockServer {
    runtime.block_on(async {
        let server = MockServer::start().await;
        Mock::given(method(verb))
            .and(path(route))
            .respond_with(first)
            .up_to_n_times(times)
            .mount(&server)
            .await;
        Mock::given(method(verb))
            .and(path(route))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"devices": []})))
            .mount(&server)
            .await;
        server
    })
}

/// A server on a local port that answers each call with a 200 whose body breaks off, and
/// counts the calls.
fn breaking() -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let count = std::sync::Arc::new(AtomicUsize::new(0));
    let counted = count.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            counted.fetch_add(1, Ordering::SeqCst);
            let mut request = [0; 4096];
            let _ = stream.read(&mut request);
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 100\r\n\r\n{\"dev",
            );
        }
    });
    (url, count)
}

/// A fake server that answers `first` to the first `times` calls of `verb route`, then 200.
fn flaky(
    runtime: &tokio::runtime::Runtime,
    verb: &str,
    route: &str,
    first: u16,
    times: u64,
) -> MockServer {
    let busy = ResponseTemplate::new(first).set_body_json(json!({"error": "busy"}));
    after(runtime, verb, route, busy, times)
}

fn calls(runtime: &tokio::runtime::Runtime, server: &MockServer) -> usize {
    runtime.block_on(server.received_requests()).unwrap().len()
}

#[test]
fn a_5xx_is_retried_until_it_passes() {
    let runtime = runtime();
    let server = flaky(&runtime, "GET", "/v1/devices", 503, 2);
    assert_eq!(
        run(&server.uri(), &["device", "list"]),
        Ok(Some(json!({"devices": []})))
    );
    assert_eq!(calls(&runtime, &server), 3);
}

#[test]
fn a_429_is_retried() {
    let runtime = runtime();
    let server = flaky(&runtime, "PUT", "/v1/flags/f/kill", 429, 1);
    assert!(run(&server.uri(), &["flag", "kill", "f"]).is_ok());
    assert_eq!(calls(&runtime, &server), 2);
}

#[test]
fn it_gives_up_after_three_attempts() {
    let runtime = runtime();
    let server = flaky(&runtime, "DELETE", "/v1/devices/d", 503, 3);
    assert_eq!(
        run(&server.uri(), &["device", "remove", "d", "--yes"]),
        Err(Error::Refused {
            status: 503,
            message: "busy".to_owned()
        })
    );
    assert_eq!(calls(&runtime, &server), 3);
}

#[test]
fn a_post_is_made_once() {
    let runtime = runtime();
    let server = flaky(&runtime, "POST", "/v1/flags", 503, 1);
    assert_eq!(
        run(&server.uri(), &["flag", "new", "f"]),
        Err(Error::Refused {
            status: 503,
            message: "busy".to_owned()
        })
    );
    assert_eq!(calls(&runtime, &server), 1);
}

#[test]
fn a_4xx_is_not_retried() {
    let runtime = runtime();
    let server = flaky(&runtime, "GET", "/v1/devices", 404, 1);
    assert!(matches!(
        run(&server.uri(), &["device", "list"]),
        Err(Error::Refused { status: 404, .. })
    ));
    assert_eq!(calls(&runtime, &server), 1);
}

#[test]
fn a_refused_connection_cannot_run() {
    let result = run(
        &format!("http://127.0.0.1:{}", closed_port()),
        &["device", "list"],
    );
    let Err(Error::CannotRun(message)) = result else {
        panic!("{result:?}");
    };
    assert!(
        message.starts_with("no answer from the server: "),
        "{message}"
    );
}

#[test]
fn a_refused_connection_is_retried_and_each_retry_is_said_on_stderr() {
    // The binary waits its own first wait, then twice that, before its two retries.
    let output = Command::new(env!("CARGO_BIN_EXE_iof"))
        .args(["flag", "remove", "f", "--yes"])
        .env_clear()
        .env("IOF_SERVER", format!("http://127.0.0.1:{}", closed_port()))
        .env("IOF_KEY", "key")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(lines.len(), 3, "{stderr}");
    assert!(
        lines[0].starts_with("iof: no answer from the server: "),
        "{stderr}"
    );
    assert!(lines[0].ends_with("; retrying (1 of 3)"), "{stderr}");
    assert!(lines[1].ends_with("; retrying (2 of 3)"), "{stderr}");
    assert!(
        lines[2].starts_with("iof: no answer from the server: "),
        "{stderr}"
    );
}

#[test]
fn a_timeout_of_a_get_is_retried() {
    let runtime = runtime();
    let slow = ResponseTemplate::new(200).set_delay(LONGER);
    let server = after(&runtime, "GET", "/v1/devices", slow, 1);
    assert_eq!(
        run(&server.uri(), &["device", "list"]),
        Ok(Some(json!({"devices": []})))
    );
    assert_eq!(calls(&runtime, &server), 2);
}

/// The DELETE may have been applied before the answer was lost. Made again, it would be
/// refused with a 404, so it is made once and says it may have been applied.
#[test]
fn a_timeout_of_a_delete_is_not_retried() {
    let runtime = runtime();
    let slow = ResponseTemplate::new(204).set_delay(LONGER);
    let server = runtime.block_on(async {
        let server = MockServer::start().await;
        Mock::given(method("DELETE"))
            .respond_with(slow)
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .respond_with(
                ResponseTemplate::new(404).set_body_json(json!({"error": "no such flag"})),
            )
            .mount(&server)
            .await;
        server
    });
    let result = run(&server.uri(), &["flag", "lift", "f", "--yes"]);
    let Err(Error::CannotRun(message)) = result else {
        panic!("{result:?}");
    };
    assert!(
        message.starts_with("no answer from the server: "),
        "{message}"
    );
    assert!(
        message.ends_with("; it may have been applied, so check before running it again"),
        "{message}"
    );
    assert_eq!(calls(&runtime, &server), 1);
}

#[test]
fn a_502_of_a_put_is_not_retried_and_may_have_been_applied() {
    let runtime = runtime();
    let server = flaky(&runtime, "PUT", "/v1/flags/f/kill", 502, 1);
    assert_eq!(
        run(&server.uri(), &["flag", "kill", "f"]),
        Err(Error::CannotRun(
            "the server answered 502: busy; it may have been applied, so check before \
             running it again"
                .to_owned()
        ))
    );
    assert_eq!(calls(&runtime, &server), 1);
}

#[test]
fn a_504_of_a_delete_is_not_retried_and_may_have_been_applied() {
    let runtime = runtime();
    let server = flaky(&runtime, "DELETE", "/v1/flags/f/kill", 504, 1);
    assert_eq!(
        run(&server.uri(), &["flag", "lift", "f", "--yes"]),
        Err(Error::CannotRun(
            "the server answered 504: busy; it may have been applied, so check before \
             running it again"
                .to_owned()
        ))
    );
    assert_eq!(calls(&runtime, &server), 1);
}

#[test]
fn a_502_of_a_get_is_retried() {
    let runtime = runtime();
    let server = flaky(&runtime, "GET", "/v1/devices", 502, 1);
    assert!(run(&server.uri(), &["device", "list"]).is_ok());
    assert_eq!(calls(&runtime, &server), 2);
}

#[test]
fn a_broken_answer_to_a_get_is_retried_until_it_gives_up() {
    let (url, count) = breaking();
    let result = run(&url, &["device", "list"]);
    assert_eq!(
        result,
        Err(Error::CannotRun(format!(
            "the server's answer broke off: error decoding response body for url ({url}/v1/devices)"
        )))
    );
    assert_eq!(count.load(std::sync::atomic::Ordering::SeqCst), 3);
}

#[test]
fn a_broken_answer_to_a_put_is_not_retried() {
    let (url, count) = breaking();
    let result = run(&url, &["flag", "kill", "f"]);
    assert_eq!(
        result,
        Err(Error::CannotRun(format!(
            "the server's answer broke off: error decoding response body for url \
             ({url}/v1/flags/f/kill); it may have been applied, so check before running it again"
        )))
    );
    assert_eq!(count.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[test]
fn a_5xx_that_is_not_json_is_retried_until_it_passes() {
    let runtime = runtime();
    let html = ResponseTemplate::new(503).set_body_string("<html>Service Unavailable</html>");
    let server = after(&runtime, "GET", "/v1/devices", html, 2);
    assert_eq!(
        run(&server.uri(), &["device", "list"]),
        Ok(Some(json!({"devices": []})))
    );
    assert_eq!(calls(&runtime, &server), 3);
}

#[test]
fn a_4xx_that_is_not_json_is_refused() {
    let runtime = runtime();
    let text = ResponseTemplate::new(413).set_body_string("Request Entity Too Large");
    let server = after(&runtime, "PUT", "/v1/flags/f/limits", text, 1);
    assert_eq!(
        run(&server.uri(), &["flag", "limit", "f"]),
        Err(Error::Refused {
            status: 413,
            message: "no reason given".to_owned()
        })
    );
    assert_eq!(calls(&runtime, &server), 1);
}

#[test]
fn an_answer_that_is_not_json_cannot_run() {
    let runtime = runtime();
    let server = runtime.block_on(async {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_string("<html>"))
            .mount(&server)
            .await;
        server
    });
    assert_eq!(
        run(&server.uri(), &["device", "list"]),
        Err(Error::CannotRun(format!(
            "the server's answer (200 OK) is not JSON; is {}/ an IoF server?",
            server.uri()
        )))
    );
}

#[test]
fn a_server_under_a_path_keeps_it() {
    let runtime = runtime();
    let server = flaky(&runtime, "GET", "/iof/v1/devices", 503, 1);
    let base = format!("{}/iof/", server.uri());
    assert!(run(&base, &["device", "list"]).is_ok());
}
