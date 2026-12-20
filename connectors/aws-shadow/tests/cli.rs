//! The connector program refuses, with exit code 2 and a reason on stderr, what it cannot
//! start with.

use std::process::{Command, Output};

const CONNECTOR: &str = env!("CARGO_BIN_EXE_iof-aws-shadow-connector");

/// Every option the connector needs, with these in place of the defaults' values.
fn connector(key: Option<&str>, changes: &[(&str, Option<&str>)], extra: &[&str]) -> Output {
    let mut options: Vec<(&str, Option<&str>)> = vec![
        ("--broker", Some("127.0.0.1:1883")),
        ("--client-id", Some("iof-connector")),
        ("--keep-alive-s", Some("30")),
        ("--shadow-name", Some("iof")),
        ("--key", Some("iof")),
        ("--max-document-bytes", Some("8192")),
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
    command.env_remove("IOF_CONNECTOR_KEY");
    for (name, value) in options {
        if let Some(value) = value {
            command.args([name, value]);
        }
    }
    command.args(extra);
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

const KEY: Option<&str> = Some("iof_connector_test");

#[test]
fn missing_key_is_refused() {
    refused(
        &connector(None, &[], &[]),
        "iof-aws-shadow-connector: IOF_CONNECTOR_KEY is not set",
    );
}

#[test]
fn a_shadow_must_be_chosen_and_only_one() {
    refused(
        &connector(KEY, &[("--shadow-name", None)], &[]),
        "--classic-shadow|--shadow-name",
    );
    refused(
        &connector(KEY, &[], &["--classic-shadow"]),
        "cannot be used with",
    );
    refused(
        &connector(KEY, &[("--shadow-name", Some("a/b"))], &[]),
        "is not a shadow name",
    );
}

#[test]
fn the_key_and_the_size_limit_have_no_default() {
    refused(&connector(KEY, &[("--key", None)], &[]), "--key <KEY>");
    refused(
        &connector(KEY, &[("--key", Some("a\"b"))], &[]),
        "is not a document key",
    );
    refused(
        &connector(KEY, &[("--max-document-bytes", None)], &[]),
        "--max-document-bytes <N>",
    );
    refused(
        &connector(KEY, &[("--max-document-bytes", Some("0"))], &[]),
        "--max-document-bytes",
    );
}

#[test]
fn tls_takes_all_three_files() {
    refused(
        &connector(KEY, &[("--ca-file", Some("ca.pem"))], &[]),
        "--cert-file <FILE>",
    );
}

#[test]
fn a_tls_file_that_cannot_be_read_is_refused() {
    let missing = std::env::temp_dir().join("iof-aws-shadow-no-such-file.pem");
    let missing = missing.to_str().unwrap();
    refused(
        &connector(
            KEY,
            &[
                ("--ca-file", Some(missing)),
                ("--cert-file", Some(missing)),
                ("--key-file", Some(missing)),
            ],
            &[],
        ),
        &format!("iof-aws-shadow-connector: cannot read {missing}"),
    );
}
