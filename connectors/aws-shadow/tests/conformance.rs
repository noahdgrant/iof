//! The connector passes the conformance suite against an unchanged `iof-server`, with its
//! devices, the connector and the stand-in for the shadow service talking through a
//! Mosquitto broker in a container (IOF-82, IOF-139). It needs Docker, so it is ignored by
//! default; scripts/check.sh runs it when Docker is running and in CI. The server is the one
//! built from server/, or the one IOF_CONFORMANCE_SERVER_PROGRAM names, which is how
//! scripts/check-earlier-connectors.sh runs a release's connector against a newer server
//! (IOF-110).

// The MQTT connector's broker, so both crates' tests use the same Mosquitto.
use iof_mqtt_connector::test_support as common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::Broker;

const ADAPTER: &str = env!("CARGO_BIN_EXE_iof-aws-shadow-adapter");

/// Long enough for the connector's retries on a slow machine.
const TIME_LIMIT_MS: &str = "5000";

/// Builds the binary `bin` of the Cargo workspace at `workspace`, in that workspace's own
/// target directory so the build is shared with its own tests, and returns its path.
fn build(workspace: &str, bin: &str) -> PathBuf {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join(workspace);
    let target = workspace.join("target");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let status = Command::new(cargo)
        .args(["build", "--locked", "--bin", bin, "--manifest-path"])
        .arg(workspace.join("Cargo.toml"))
        .arg("--target-dir")
        .arg(&target)
        .status()
        .unwrap();
    assert!(status.success(), "cannot build {bin}");
    target.join("debug").join(bin)
}

#[test]
#[ignore = "needs Docker"]
fn passes_the_conformance_suite() {
    let server = std::env::var_os("IOF_CONFORMANCE_SERVER_PROGRAM")
        .map_or_else(|| build("../../server", "iof-server"), PathBuf::from);
    let suite = build("../../tests/conformance", "iof-conformance");
    let broker = Broker::start();
    let output = Command::new(suite)
        .args(["connector", "check"])
        .arg(server)
        .args(["--time-limit-ms", TIME_LIMIT_MS, "--"])
        .args([ADAPTER, "--broker", &broker.address])
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "pass bytes-unchanged\npass device-id\npass key-only-on-check-in\n\
         pass refusal-not-retried\npass unavailable-retried\n",
        "{output:?}"
    );
    assert_eq!(output.status.code(), Some(0));
}
