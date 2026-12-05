//! `iof` says each retry on stderr. Which calls are retried, and when, is the client's:
//! `iof-client/tests/retries.rs`.

use std::net::TcpListener;
use std::process::Command;

/// A port nothing listens on: it was free a moment ago.
fn closed_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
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
