//! The connector passes the conformance suite against an unchanged `iof-server`, with the
//! stand-in for IoT Hub in the adapter's process (IOF-82, IOF-140). It builds and runs the
//! server and the suite, so it is ignored by default; scripts/check.sh runs it, and CI. The
//! server is the one built from server/, or the one IOF_CONFORMANCE_SERVER_PROGRAM names,
//! which is how scripts/check-earlier-connectors.sh runs a release's connector against a
//! newer server (IOF-110).

use std::path::{Path, PathBuf};
use std::process::Command;

const ADAPTER: &str = env!("CARGO_BIN_EXE_iof-azure-twin-adapter");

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
#[ignore = "builds and runs iof-server"]
fn passes_the_conformance_suite() {
    let server = std::env::var_os("IOF_CONFORMANCE_SERVER_PROGRAM")
        .map_or_else(|| build("../../server", "iof-server"), PathBuf::from);
    let suite = build("../../tests/conformance", "iof-conformance");
    let output = Command::new(suite)
        .args(["connector", "check"])
        .arg(server)
        .args(["--time-limit-ms", TIME_LIMIT_MS, "--", ADAPTER])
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
