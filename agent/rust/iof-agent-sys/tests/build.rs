//! The build script stops a firmware's build that names its flags or settings wrongly,
//! with a message that says what to fix (design/rust/v1.1.md, Building the core). Each
//! test builds this crate as a firmware would, with cargo, in a target directory of its
//! own.

use std::process::Command;

/// Builds iof-agent-sys with the test firmware's settings, changed as `env` says. An
/// empty value leaves a variable unset, as a firmware's `.cargo/config.toml` can.
/// Returns whether it built, and its output.
fn build(name: &str, env: &[(&str, &str)]) -> (bool, String) {
    let mut cargo = Command::new(env!("CARGO"));
    cargo
        .args(["build", "--quiet", "--offline", "-p", "iof-agent-sys"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .env(
            "CARGO_TARGET_DIR",
            format!("{}/{name}", env!("CARGO_TARGET_TMPDIR")),
        );
    cargo.envs(env.iter().copied());
    let output = cargo.output().unwrap();
    let text = String::from_utf8_lossy(&output.stderr).into_owned();
    (output.status.success(), text)
}

fn fails_with(name: &str, env: &[(&str, &str)], message: &str) {
    let (built, output) = build(name, env);
    assert!(!built, "built, but should fail with {message}");
    assert!(output.contains(message), "expected {message} in:\n{output}");
}

#[test]
fn builds_with_the_flags_and_settings_given() {
    let (built, output) = build(
        "given",
        &[("IOF_FLAGS", " new-filter:live, v2.modem:restart ")],
    );
    assert!(built, "{output}");
}

#[test]
fn no_flag_list_fails() {
    fails_with(
        "no_flags",
        &[("IOF_FLAGS", "")],
        "iof-agent-sys: set IOF_FLAGS",
    );
}

#[test]
fn a_flag_with_no_kind_fails() {
    fails_with(
        "no_kind",
        &[("IOF_FLAGS", "new-filter")],
        "IOF_FLAGS: 'new-filter' is not name:live or name:restart",
    );
}

#[test]
fn a_flag_of_another_kind_fails() {
    fails_with(
        "other_kind",
        &[("IOF_FLAGS", "new-filter:sometimes")],
        "IOF_FLAGS: 'new-filter:sometimes' is not name:live or name:restart",
    );
}

#[test]
fn a_flag_that_makes_no_identifier_fails() {
    fails_with(
        "identifier",
        &[("IOF_FLAGS", "2fast:live")],
        "IOF_FLAGS: flag '2fast' does not make an identifier (2FAST)",
    );
}

#[test]
fn two_flags_with_one_identifier_fail() {
    fails_with(
        "twice",
        &[("IOF_FLAGS", "new-filter:live,new.filter:restart")],
        "IOF_FLAGS: flag 'new.filter' is listed twice, as NEW_FILTER",
    );
}

#[test]
fn a_missing_setting_fails_in_the_core() {
    fails_with(
        "no_limit",
        &[("IOF_CONTACT_LIMIT_S", "")],
        "Define IOF_CONTACT_LIMIT_S",
    );
}

#[test]
fn never_needs_no_contact_limit() {
    let (built, output) = build(
        "never",
        &[
            ("IOF_CONTACT_LIMIT_S", ""),
            ("IOF_CONTACT_SAVE_S", ""),
            ("IOF_CONTACT_LIMIT_NEVER", "1"),
            ("IOF_READ_MARKS_IN_FLASH", "1"),
        ],
    );
    assert!(built, "{output}");
}
