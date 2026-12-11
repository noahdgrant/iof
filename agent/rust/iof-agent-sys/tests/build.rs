//! The build script stops a firmware's build that names its flags or settings wrongly,
//! with a message that says what to fix (design/rust-bindings.md, Building the core). Each
//! test builds this crate as a firmware would, with cargo, in a target directory of its
//! own.

use std::fs;
use std::path::PathBuf;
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

/// The file `file` that the build script of the build `name` wrote into its OUT_DIR.
fn written(name: &str, file: &str) -> String {
    let builds = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}/debug/build"));
    fs::read_dir(builds)
        .unwrap()
        .find_map(|entry| fs::read_to_string(entry.unwrap().path().join("out").join(file)).ok())
        .unwrap()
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
        "iof-agent-sys: set IOF_FLAGS_DIR to the folder of the firmware's flag files",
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
fn two_flags_whose_names_hash_alike_fail() {
    fails_with(
        "hash",
        &[("IOF_FLAGS", "costarring:live,liquid:restart")],
        "IOF_FLAGS: the flags 'costarring' and 'liquid' have one identifier, 0x5e4daa9d: rename one",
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

/// A folder of empty flag files, made fresh, and its path for `IOF_FLAGS_DIR`.
fn flag_dir(name: &str, files: &[&str]) -> String {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-flags"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    for file in files {
        fs::write(dir.join(file), "").unwrap();
    }
    dir.to_str().unwrap().to_string()
}

/// The Rust constants the build script wrote for the build in `name`.
fn written_flags(name: &str) -> String {
    let builds = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(name)
        .join("debug/build");
    for entry in fs::read_dir(builds).unwrap() {
        let flags = entry.unwrap().path().join("out/flags.rs");
        if let Ok(text) = fs::read_to_string(flags) {
            return text;
        }
    }
    panic!("no flags.rs written by the build in {name}");
}

#[test]
fn flag_files_make_the_flags_sorted_by_name() {
    let dir = flag_dir(
        "dir_given",
        &["new-modem.restart", "new-filter.live", "a.b.live"],
    );
    let (built, output) = build("dir_given", &[("IOF_FLAGS", ""), ("IOF_FLAGS_DIR", &dir)]);
    assert!(built, "{output}");
    let written = written_flags("dir_given");
    assert!(
        written.contains("pub const IOF_FLAG_A_B: iof_flag = 0;"),
        "{written}"
    );
    assert!(
        written.contains("pub const IOF_FLAG_NEW_FILTER: iof_flag = 1;"),
        "{written}"
    );
    assert!(
        written.contains("pub const IOF_FLAG_NEW_MODEM: iof_flag = 2;"),
        "{written}"
    );
}

#[test]
fn flag_files_and_a_flag_list_together_fail() {
    let dir = flag_dir("dir_and_list", &["new-filter.live"]);
    fails_with(
        "dir_and_list",
        &[("IOF_FLAGS", "new-filter:live"), ("IOF_FLAGS_DIR", &dir)],
        "set only one of IOF_FLAGS_DIR and IOF_FLAGS",
    );
}

fn dir_fails_with(name: &str, files: &[&str], message: &str) {
    let dir = flag_dir(name, files);
    fails_with(name, &[("IOF_FLAGS", ""), ("IOF_FLAGS_DIR", &dir)], message);
}

#[test]
fn flag_files_that_make_one_identifier_fail() {
    dir_fails_with(
        "dir_twice",
        &["a-b.live", "a_b.live"],
        "a-b.live and a_b.live both make IOF_FLAG_A_B",
    );
}

#[test]
fn flag_files_whose_names_hash_alike_fail() {
    dir_fails_with(
        "dir_hash",
        &["costarring.live", "liquid.live"],
        "costarring.live and liquid.live: the flags 'costarring' and 'liquid' have one \
         identifier, 0x5e4daa9d: rename one",
    );
}

#[test]
fn a_flag_file_with_an_invalid_name_fails() {
    dir_fails_with(
        "dir_name",
        &["9lives.live", "ok.live"],
        "9lives.live: '9lives' is not a valid flag name",
    );
}

#[test]
fn a_flag_file_with_an_extension_that_is_not_a_kind_fails() {
    dir_fails_with(
        "dir_kind",
        &["notes.txt", "ok.live"],
        "notes.txt: 'txt' is not a kind",
    );
}

#[test]
fn an_empty_flag_folder_fails() {
    dir_fails_with("dir_empty", &[], "the folder holds no flag file");
}

/// A flag folder whose one flag file holds `text`.
fn flag_file_holding(name: &str, text: &str) -> String {
    let dir = flag_dir(name, &["new-filter.live"]);
    fs::write(PathBuf::from(&dir).join("new-filter.live"), text).unwrap();
    dir
}

#[test]
fn a_condition_for_one_flag_needs_a_save_interval() {
    let dir = flag_file_holding(
        "condition_one",
        "# Soaks first.\nconfirm-after-seconds 60\nconfirm-after-boots 3\n",
    );
    let env = [("IOF_FLAGS", ""), ("IOF_FLAGS_DIR", dir.as_str())];
    fails_with("condition_one", &env, "Define IOF_CONFIRM_SAVE_S");
    let mut saved = env.to_vec();
    saved.push(("IOF_CONFIRM_SAVE_S", "10"));
    let (built, output) = build("condition_one", &saved);
    assert!(built, "{output}");
    let header = written("condition_one", "iof_rust_flags.h");
    assert!(header.contains("X(NEW_FILTER, 60u, 3u)"), "{header}");
}

#[test]
fn a_condition_for_every_flag_builds() {
    let (built, output) = build(
        "condition_all",
        &[
            ("IOF_FLAGS", "new-filter:live"),
            ("IOF_CONFIRM_AFTER_S", "60"),
            ("IOF_CONFIRM_AFTER_BOOTS", "3"),
            ("IOF_CONFIRM_SAVE_S", "10"),
        ],
    );
    assert!(built, "{output}");
}

#[test]
fn a_flag_file_with_a_line_that_is_no_setting_fails() {
    for (name, text, message) in [
        (
            "line_mistyped",
            "confirm_after_boots 3",
            "new-filter.live: 'confirm_after_boots 3' is not",
        ),
        (
            "line_zero",
            "confirm-after-boots 0",
            "new-filter.live: 'confirm-after-boots 0' is not",
        ),
        (
            "line_large",
            "confirm-after-seconds 4294967296",
            "new-filter.live: confirm-after-seconds is more than 4294967295",
        ),
        (
            "line_twice",
            "confirm-after-boots 1\nconfirm-after-boots 2",
            "new-filter.live: confirm-after-boots is stated twice",
        ),
    ] {
        let dir = flag_file_holding(name, text);
        fails_with(name, &[("IOF_FLAGS", ""), ("IOF_FLAGS_DIR", &dir)], message);
    }
}
