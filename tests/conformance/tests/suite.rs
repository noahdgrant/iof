//! The suite against its own stub connector: the correct stub passes every check, and a
//! stub that breaks one rule fails the check for that rule. Each run starts the
//! `iof-server` that server/ builds, unchanged, or the one IOF_CONFORMANCE_SERVER_PROGRAM
//! names, which is how scripts/check-earlier-connectors.sh runs a release's tests against
//! a newer server.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;

const SUITE: &str = env!("CARGO_BIN_EXE_iof-conformance");
const STUB: &str = env!("CARGO_BIN_EXE_iof-conformance-stub");

/// Long enough for the stub's retries on a slow machine; a failing stub waits it out.
const TIME_LIMIT_MS: &str = "5000";

/// The iof-server that IOF_CONFORMANCE_SERVER_PROGRAM names, or else the one built from
/// server/, once. The name is the tests' own: IOF_SERVER is the iof CLI's server URL.
fn server() -> &'static PathBuf {
    static SERVER: OnceLock<PathBuf> = OnceLock::new();
    SERVER.get_or_init(|| {
        if let Some(server) = std::env::var_os("IOF_CONFORMANCE_SERVER_PROGRAM") {
            return PathBuf::from(server);
        }
        let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../server");
        let target = workspace.join("target");
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
        let status = Command::new(cargo)
            .arg("build")
            .arg("--locked")
            .args(["--bin", "iof-server", "--manifest-path"])
            .arg(workspace.join("Cargo.toml"))
            .arg("--target-dir")
            .arg(&target)
            .status()
            .unwrap();
        assert!(status.success(), "cannot build iof-server");
        target.join("debug/iof-server")
    })
}

fn check(stub_arguments: &[&str]) -> Output {
    let mut adapter = vec![STUB];
    adapter.extend(stub_arguments);
    suite(server(), TIME_LIMIT_MS, &adapter)
}

/// Runs the suite against `server` with the adapter command `adapter`.
fn suite(server: &Path, time_limit_ms: &str, adapter: &[&str]) -> Output {
    Command::new(SUITE)
        .args(["connector", "check"])
        .arg(server)
        .args(["--time-limit-ms", time_limit_ms, "--"])
        .args(adapter)
        .output()
        .unwrap()
}

/// Runs the suite with an adapter that is the shell script `script`.
fn scripted(script: &str, time_limit_ms: &str) -> Output {
    suite(server(), time_limit_ms, &["sh", "-c", script])
}

/// An adapter that answers every request with `reply`, whatever it was.
fn answering(reply: &str) -> String {
    format!("while read -r line; do echo '{reply}'; done")
}

/// An adapter that answers `start` and `device_send` with success and `device_receive`
/// with `received`, the reply's fields after `ok`.
fn receiving(received: &str) -> String {
    format!(
        r#"while read -r line; do
  id=$(printf '%s' "$line" | sed 's/.*"id":\([0-9]*\).*/\1/')
  case "$line" in
    *'"op":"device_receive"'*) printf '{{"id":%s,"ok":true,{received}}}\n' "$id" ;;
    *) printf '{{"id":%s,"ok":true}}\n' "$id" ;;
  esac
done"#
    )
}

/// The adapter fails the first check with `reason`, and the suite exits 1.
fn fails_first_check(output: &Output, reason: &str) {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let first = stdout.lines().next().unwrap_or_default();
    assert_eq!(
        first,
        format!("fail bytes-unchanged: {reason}"),
        "{output:?}"
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// The lines of stdout, with each failure's reason cut off after the check's name.
fn verdicts(output: &Output) -> Vec<String> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| line.split(':').next().unwrap().to_owned())
        .collect()
}

/// Runs the stub with `fault`, expects only `check` to fail and returns the output.
fn fails_only(fault: &str, check: &str) -> Output {
    let output = check_with_fault(fault);
    let expected: Vec<String> = [
        "bytes-unchanged",
        "device-id",
        "key-only-on-check-in",
        "refusal-not-retried",
        "unavailable-retried",
    ]
    .iter()
    .map(|name| {
        if *name == check {
            format!("fail {name}")
        } else {
            format!("pass {name}")
        }
    })
    .collect();
    assert_eq!(verdicts(&output), expected, "{output:?}");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    output
}

fn check_with_fault(fault: &str) -> Output {
    check(&["--fault", fault])
}

#[test]
fn correct_stub_passes() {
    let output = check(&[]);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "pass bytes-unchanged\npass device-id\npass key-only-on-check-in\n\
         pass refusal-not-retried\npass unavailable-retried\n",
        "{output:?}"
    );
    assert_eq!(output.status.code(), Some(0));
}

/// The stub behind a lock that only one adapter may hold: a second adapter that starts
/// while another runs exits at once, so the check it serves fails.
fn alone(lock: &Path) -> String {
    format!(
        r#"mkdir '{lock}' 2>/dev/null || {{ echo "another adapter is running" >&2; exit 1; }}
trap "rmdir '{lock}'" EXIT
'{STUB}'"#,
        lock = lock.display()
    )
}

/// With --one-at-a-time no check starts before the last has stopped, so an adapter that
/// refuses to run beside another passes every check; without it, the checks overlap and one
/// fails.
#[test]
fn one_at_a_time_runs_no_two_checks_together() {
    let lock = std::env::temp_dir().join(format!("iof-conformance-alone-{}", std::process::id()));
    let _ = std::fs::remove_dir(&lock);
    let adapter = alone(&lock);
    let output = Command::new(SUITE)
        .args(["connector", "check", "--one-at-a-time"])
        .arg(server())
        .args(["--time-limit-ms", TIME_LIMIT_MS, "--", "sh", "-c", &adapter])
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "pass bytes-unchanged\npass device-id\npass key-only-on-check-in\n\
         pass refusal-not-retried\npass unavailable-retried\n",
        "{output:?}"
    );
    assert_eq!(output.status.code(), Some(0));

    let output = scripted(&adapter, TIME_LIMIT_MS);
    let _ = std::fs::remove_dir(&lock);
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("\nfail ")
            || String::from_utf8_lossy(&output.stdout).starts_with("fail "),
        "{output:?}"
    );
    assert_ne!(output.status.code(), Some(0), "{output:?}");
}

/// A second connector, in Python, written against docs/connector.md, passes every check: the
/// guide says all a connector needs (IOF-46).
#[test]
fn connector_from_the_guide_passes() {
    let connector = fixture("guide-connector");
    let output = suite(server(), TIME_LIMIT_MS, &[connector.to_str().unwrap()]);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "pass bytes-unchanged\npass device-id\npass key-only-on-check-in\n\
         pass refusal-not-retried\npass unavailable-retried\n",
        "{output:?}"
    );
    assert_eq!(output.status.code(), Some(0));
}

/// The TCP connector, written from the protocol design and the OpenAPI
/// document, passes every check through the adapter it ships (IOF-46).
#[test]
fn python_example_connector_passes() {
    let adapter = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../connectors/tcp/adapter.py");
    let output = suite(server(), TIME_LIMIT_MS, &[adapter.to_str().unwrap()]);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "pass bytes-unchanged\npass device-id\npass key-only-on-check-in\n\
         pass refusal-not-retried\npass unavailable-retried\n",
        "{output:?}"
    );
    assert_eq!(output.status.code(), Some(0));
}

/// The serial connector, over framed bytes on a pty pair, passes every check through
/// the adapter it ships, against an unchanged server (IOF-82, IOF-146).
#[test]
fn serial_example_connector_passes() {
    let adapter =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../connectors/serial/adapter.py");
    let output = suite(server(), TIME_LIMIT_MS, &[adapter.to_str().unwrap()]);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "pass bytes-unchanged\npass device-id\npass key-only-on-check-in\n\
         pass refusal-not-retried\npass unavailable-retried\n",
        "{output:?}"
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn changed_bytes_fail_bytes_unchanged() {
    let output = check_with_fault("change-bytes");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("fail bytes-unchanged: the device got a set that differs from IoF's"),
        "{output:?}"
    );
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn key_elsewhere_fails_key_only_on_check_in() {
    let output = fails_only("key-elsewhere", "key-only-on-check-in");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains(
            "fail key-only-on-check-in: the connector key was sent on GET /v1/devices, \
             which is not the check-in call"
        ),
        "{stdout}"
    );
}

#[test]
fn wrong_device_fails_device_id() {
    let output = check_with_fault("wrong-device");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains(
            "fail device-id: device conformance-a's report went to \
             POST /connector/v1/devices/conformance-a-x/check-ins, \
             not to device conformance-a's check-in"
        ),
        "{output:?}"
    );
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn refusal_as_success_fails_refusal_not_retried() {
    fails_only("refusal-as-success", "refusal-not-retried");
}

#[test]
fn retried_refusal_fails_refusal_not_retried() {
    let output = fails_only("retry-refusal", "refusal-not-retried");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("fail refusal-not-retried: the refused report was sent 2 times, not once"),
        "{stdout}"
    );
}

#[test]
fn no_retry_fails_unavailable_retried() {
    fails_only("no-retry", "unavailable-retried");
}

#[test]
fn server_that_does_not_start_cannot_run() {
    let output = Command::new(SUITE)
        .args(["connector", "check", "/nonexistent/iof-server", "--", STUB])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .starts_with("iof-conformance: cannot run /nonexistent/iof-server:"),
        "{output:?}"
    );
}

#[test]
fn probe_first_fails_unavailable_retried() {
    fails_only("probe-first", "unavailable-retried");
}

#[test]
fn retry_without_report_fails_unavailable_retried() {
    let output = fails_only("retry-without-report", "unavailable-retried");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains(
            "fail unavailable-retried: no check-in carried the report again after IoF \
             answered 503 to it"
        ),
        "{stdout}"
    );
}

#[test]
fn key_on_stop_fails_key_only_on_check_in() {
    let output = fails_only("key-on-stop", "key-only-on-check-in");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains(
            "fail key-only-on-check-in: the connector key was sent on GET /v1/devices, \
             which is not the check-in call"
        ),
        "{stdout}"
    );
}

#[test]
fn adapter_refusing_fails_check() {
    let output = scripted(
        &answering(r#"{"id":1,"ok":false,"error":"no device server"}"#),
        TIME_LIMIT_MS,
    );
    fails_first_check(&output, "start: the adapter failed: no device server");
}

#[test]
fn adapter_wrong_id_fails_check() {
    let output = scripted(&answering(r#"{"id":7,"ok":true}"#), TIME_LIMIT_MS);
    fails_first_check(&output, "start: the adapter answered id 7 to id 1");
}

#[test]
fn adapter_not_json_fails_check() {
    let output = scripted(&answering("hello"), TIME_LIMIT_MS);
    fails_first_check(
        &output,
        "start: the adapter's reply is not JSON (expected value at line 1 column 1): hello",
    );
}

#[test]
fn adapter_without_ok_fails_check() {
    let output = scripted(&answering(r#"{"id":1}"#), TIME_LIMIT_MS);
    fails_first_check(
        &output,
        r#"start: the adapter's reply has no "ok": {"id":1}"#,
    );
}

#[test]
fn adapter_unknown_received_fails_check() {
    let output = scripted(&receiving(r#""received":"maybe""#), TIME_LIMIT_MS);
    fails_first_check(
        &output,
        r#"the adapter sent no "received" this suite knows: {"id":3,"ok":true,"received":"maybe"}"#,
    );
}

#[test]
fn adapter_bad_hex_fails_check() {
    let output = scripted(
        &receiving(r#""received":"set","flag_set":"zz""#),
        TIME_LIMIT_MS,
    );
    fails_first_check(
        &output,
        r#"the adapter sent a set that is not hex: {"flag_set":"zz","id":3,"ok":true,"received":"set"}"#,
    );
}

#[test]
fn adapter_exiting_fails_check() {
    let output = scripted("read -r line", TIME_LIMIT_MS);
    fails_first_check(&output, "start: the adapter exited");
}

/// The suite waits for a reply no longer than the time limit, so a silent adapter cannot
/// hang it.
#[test]
fn silent_adapter_fails_in_time() {
    let output = scripted("cat > /dev/null", "200");
    fails_first_check(&output, "start: the adapter did not answer in time");
}

#[test]
fn server_with_wrong_banner_cannot_run() {
    let output = suite(&fixture("wrong-banner-iof-server"), TIME_LIMIT_MS, &[STUB]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "iof-conformance: iof-server did not start: listening somewhere\n"
    );
}

#[test]
fn server_without_connector_key_cannot_run() {
    let output = suite(&fixture("keyless-iof-server"), TIME_LIMIT_MS, &[STUB]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .starts_with("iof-conformance: cannot issue a connector key: "),
        "{output:?}"
    );
}

/// The eval of the integrator's agent skill: the command it gives for running the suite, run
/// as a shell runs it with `iof-conformance` and `iof-server` installed and the stub as the
/// adapter, passes. A change to the suite's command that breaks the skill fails here.
#[test]
fn integrator_skill_command_passes() {
    let skill =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../skills/iof-integrator/SKILL.md");
    let text = std::fs::read_to_string(&skill).unwrap();
    let commands: Vec<&str> = text
        .lines()
        .filter(|line| line.starts_with("iof-conformance "))
        .collect();
    assert!(
        !commands.is_empty(),
        "no iof-conformance command in {}",
        skill.display()
    );
    let installed = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(SUITE, installed.path().join("iof-conformance")).unwrap();
    std::os::unix::fs::symlink(server(), installed.path().join("iof-server")).unwrap();
    let path = format!(
        "{}:{}",
        installed.path().display(),
        std::env::var("PATH").unwrap_or_default()
    );
    for command in commands {
        assert!(command.contains("path/to/your-adapter"), "{command}");
        let output = Command::new("sh")
            .arg("-c")
            .arg(command.replace("path/to/your-adapter", STUB))
            .env("PATH", &path)
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "pass bytes-unchanged\npass device-id\npass key-only-on-check-in\n\
             pass refusal-not-retried\npass unavailable-retried\n",
            "{command}: {output:?}"
        );
        assert_eq!(output.status.code(), Some(0), "{command}");
    }
}
