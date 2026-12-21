//! The connector program refuses, with exit code 2 and a reason on stderr, what it cannot
//! start with, and no error quotes a connection string.

use std::process::{Command, Output};

const CONNECTOR: &str = env!("CARGO_BIN_EXE_iof-azure-twin-connector");
const STAND_IN: &str = env!("CARGO_BIN_EXE_iof-azure-twin-stand-in");

const HUB: &str =
    "HostName=fleet.azure-devices.net;SharedAccessKeyName=service;SharedAccessKey=c2VjcmV0LWtleQ==";
const KEY: &str = "iof_connector_test";

/// Every option the connector needs, with these in place of the defaults' values, and
/// these environment variables.
fn connector(env: &[(&str, &str)], changes: &[(&str, Option<&str>)], extra: &[&str]) -> Output {
    let mut options: Vec<(&str, Option<&str>)> = vec![
        ("--stand-in-feed", Some("http://127.0.0.1:1")),
        ("--key", Some("iof")),
        ("--max-desired-bytes", Some("4096")),
        ("--iof-url", Some("http://127.0.0.1:1")),
        ("--retry-ms", Some("1000")),
        ("--retry-max-ms", Some("60000")),
        ("--timeout-ms", Some("10000")),
    ];
    for (name, value) in changes {
        match options.iter_mut().find(|(option, _)| option == name) {
            Some(option) => option.1 = *value,
            None => options.push((name, *value)),
        }
    }
    let mut command = Command::new(CONNECTOR);
    for name in [
        "IOF_CONNECTOR_KEY",
        "IOTHUB_CONNECTION_STRING",
        "EVENTHUB_CONNECTION_STRING",
    ] {
        command.env_remove(name);
    }
    for (name, value) in options {
        if let Some(value) = value {
            command.args([name, value]);
        }
    }
    command.args(extra).envs(env.iter().copied());
    command.output().unwrap()
}

fn refused(output: &Output, stderr: &str) {
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains(stderr), "{output:?}");
    assert!(!error.contains("c2VjcmV0"), "{output:?}");
}

const BOTH: &[(&str, &str)] = &[
    ("IOF_CONNECTOR_KEY", KEY),
    ("IOTHUB_CONNECTION_STRING", HUB),
];

#[test]
fn the_keys_come_from_the_environment() {
    refused(
        &connector(&[("IOTHUB_CONNECTION_STRING", HUB)], &[], &[]),
        "iof-azure-twin-connector: IOF_CONNECTOR_KEY is not set",
    );
    refused(
        &connector(&[("IOF_CONNECTOR_KEY", KEY)], &[], &[]),
        "iof-azure-twin-connector: IOTHUB_CONNECTION_STRING is not set",
    );
}

#[test]
fn a_device_s_or_a_malformed_connection_string_is_refused_unquoted() {
    refused(
        &connector(
            &[
                ("IOF_CONNECTOR_KEY", KEY),
                (
                    "IOTHUB_CONNECTION_STRING",
                    "HostName=fleet.azure-devices.net;DeviceId=a;SharedAccessKey=c2VjcmV0LWtleQ==",
                ),
            ],
            &[],
            &[],
        ),
        "IOTHUB_CONNECTION_STRING: the IoT Hub connection string is a device's",
    );
    refused(
        &connector(
            &[
                ("IOF_CONNECTOR_KEY", KEY),
                ("IOTHUB_CONNECTION_STRING", "c2VjcmV0LWtleQ"),
            ],
            &[],
            &[],
        ),
        "is not name=value parts",
    );
}

#[test]
fn a_feed_must_be_chosen_and_only_one() {
    refused(
        &connector(BOTH, &[("--stand-in-feed", None)], &[]),
        "--consumer-group <NAME>|--stand-in-feed <URL>",
    );
    refused(
        &connector(
            BOTH,
            &[],
            &["--consumer-group", "iof", "--checkpoint-file", "c.json"],
        ),
        "cannot be used with",
    );
    refused(
        &connector(
            BOTH,
            &[("--stand-in-feed", None)],
            &["--consumer-group", "iof"],
        ),
        "--checkpoint-file <FILE>",
    );
}

#[test]
fn event_hubs_needs_its_connection_string() {
    refused(
        &connector(
            BOTH,
            &[("--stand-in-feed", None)],
            &["--consumer-group", "iof", "--checkpoint-file", "c.json"],
        ),
        "iof-azure-twin-connector: EVENTHUB_CONNECTION_STRING is not set",
    );
}

#[test]
fn the_key_and_the_size_limit_have_no_default() {
    refused(&connector(BOTH, &[("--key", None)], &[]), "--key <KEY>");
    refused(
        &connector(BOTH, &[("--key", Some("a.b"))], &[]),
        "is not a twin key",
    );
    refused(
        &connector(BOTH, &[("--max-desired-bytes", None)], &[]),
        "--max-desired-bytes <N>",
    );
    refused(
        &connector(BOTH, &[("--max-desired-bytes", Some("0"))], &[]),
        "--max-desired-bytes",
    );
}

#[test]
fn every_wait_is_given() {
    for option in ["--retry-ms", "--retry-max-ms", "--timeout-ms"] {
        refused(&connector(BOTH, &[(option, None)], &[]), option);
        refused(&connector(BOTH, &[(option, Some("0"))], &[]), option);
    }
}

#[test]
fn a_hub_url_that_is_not_http_is_refused() {
    refused(
        &connector(BOTH, &[], &["--hub-url", "ftp://fleet"]),
        "is not a hub's URL",
    );
}

#[test]
fn the_stand_in_needs_the_hub_s_connection_string() {
    let output = Command::new(STAND_IN)
        .args(["--listen", "127.0.0.1:0"])
        .env_remove("IOTHUB_CONNECTION_STRING")
        .output()
        .unwrap();
    refused(
        &output,
        "iof-azure-twin-stand-in: IOTHUB_CONNECTION_STRING is not set",
    );
    let output = Command::new(STAND_IN)
        .args(["--listen", "127.0.0.1:0", "--device-id", "a"])
        .env("IOTHUB_CONNECTION_STRING", HUB)
        .output()
        .unwrap();
    refused(&output, "--broker <HOST:PORT>");
}
