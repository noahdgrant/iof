//! The connector program refuses, with exit code 2 and a reason on stderr, what it cannot
//! start with.

use std::process::{Command, Output};

const CONNECTOR: &str = env!("CARGO_BIN_EXE_iof-mqtt-connector");
const ADAPTER: &str = env!("CARGO_BIN_EXE_iof-mqtt-adapter");

fn connector(key: Option<&str>, broker: &str, topic_root: &str, iof_url: &str) -> Output {
    let mut command = Command::new(CONNECTOR);
    command.env_remove("IOF_CONNECTOR_KEY").args([
        "--broker",
        broker,
        "--client-id",
        "iof-connector",
        "--keep-alive-s",
        "30",
        "--max-packet-bytes",
        "65536",
        "--topic-root",
        topic_root,
        "--iof-url",
        iof_url,
        "--retry-ms",
        "1000",
        "--retry-max-ms",
        "60000",
        "--timeout-ms",
        "10000",
    ]);
    if let Some(key) = key {
        command.env("IOF_CONNECTOR_KEY", key);
    }
    command.output().unwrap()
}

fn refused(output: &Output, stderr: &str) {
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(stderr),
        "{output:?}"
    );
}

#[test]
fn missing_key_is_refused() {
    let output = connector(None, "127.0.0.1:1883", "iof", "http://127.0.0.1:1");
    refused(
        &output,
        "iof-mqtt-connector: IOF_CONNECTOR_KEY is not set\n",
    );
}

#[test]
fn key_that_cannot_be_a_header_is_refused_without_printing_it() {
    let output = connector(
        Some("iof_connector_secret\r"),
        "127.0.0.1:1883",
        "iof",
        "http://127.0.0.1:1",
    );
    refused(
        &output,
        "iof-mqtt-connector: IOF_CONNECTOR_KEY may hold only printable ASCII without spaces\n",
    );
    assert!(!String::from_utf8_lossy(&output.stderr).contains("secret"));
}

#[test]
fn broker_that_is_not_host_and_port_is_refused() {
    let output = connector(
        Some("iof_connector_key"),
        "127.0.0.1",
        "iof",
        "http://127.0.0.1:1",
    );
    refused(&output, "\"127.0.0.1\" is not HOST:PORT");
}

#[test]
fn topic_root_with_a_wildcard_is_refused() {
    let output = connector(
        Some("iof_connector_key"),
        "127.0.0.1:1883",
        "iof/#",
        "http://127.0.0.1:1",
    );
    refused(&output, "\"iof/#\" is not a topic root");
}

#[test]
fn iof_url_that_is_not_http_is_refused() {
    let output = connector(
        Some("iof_connector_key"),
        "127.0.0.1:1883",
        "iof",
        "ftp://iof.example",
    );
    refused(&output, "\"ftp://iof.example\" is not IoF's base URL");
}

#[test]
fn adapter_refuses_a_broker_that_is_not_host_and_port() {
    let output = Command::new(ADAPTER)
        .args(["--broker", "nowhere"])
        .output()
        .unwrap();
    refused(
        &output,
        "iof-mqtt-adapter: --broker \"nowhere\" is not HOST:PORT\n",
    );
}
