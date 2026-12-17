//! `iof convert` run the way an operator runs it: the built binary, with no server and no
//! key, on the generic source's sample, which leaves a flag out (IOF-383).

use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

fn sample() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src/convert/sources/generic/samples/csv")
}

fn convert(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_iof"))
        .arg("convert")
        .args(args)
        .current_dir(sample())
        .env_clear()
        .output()
        .unwrap()
}

#[test]
fn a_gap_fails_the_command_but_still_writes_the_file_and_both_reports() {
    let dir = tempfile::tempdir().unwrap();
    let report = dir.path().join("report.json");
    let output = convert(&["generic", "flags.csv", "--report", report.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let golden = |name: &str| std::fs::read_to_string(sample().join(name)).unwrap();
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        golden("file.json")
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(
        stderr,
        format!(
            "{}iof: 1 thing was left out, as the report says; pass --accept-gaps to import \
             without it\n",
            golden("report.txt")
        )
    );
    let written: Value = serde_json::from_str(&std::fs::read_to_string(&report).unwrap()).unwrap();
    assert_eq!(written["left_out"][0]["flag"], "theme");
    assert_eq!(written["left_out"][0]["why"], "not_on_or_off");
}

#[test]
fn accept_gaps_exits_0_and_out_writes_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("fleet.json");
    let output = convert(&[
        "generic",
        "flags.csv",
        "--accept-gaps",
        "--out",
        out.to_str().unwrap(),
    ]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"");
    let file = std::fs::read_to_string(sample().join("file.json")).unwrap();
    assert_eq!(std::fs::read_to_string(&out).unwrap(), file);
}

#[test]
fn a_file_it_cannot_read_exits_2() {
    let output = convert(&["generic", "missing.csv"]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).starts_with("iof: cannot read "));
}
