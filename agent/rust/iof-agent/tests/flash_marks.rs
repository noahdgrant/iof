//! The agent built with `IOF_READ_MARKS_IN_FLASH`, which writes a flag's read mark to
//! flash in the flag's first read on trial and so can't do it in an interrupt
//! (design/rust-bindings.md, Building the core). The core's switches are chosen when it is
//! built, so `it_runs_in_a_build_with_read_marks_in_flash` runs the other tests of this
//! file, which are ignored in a plain run, in a build of their own.

use iof_agent::flags::FAST_BOOT;
use iof_agent_test_support::{Device, Firmware, serial, vector};

iof_agent::app!(Firmware);

#[test]
fn it_runs_in_a_build_with_read_marks_in_flash() {
    let target = format!("{}/flash-marks", env!("CARGO_TARGET_TMPDIR"));
    let output = std::process::Command::new(env!("CARGO"))
        .args([
            "test",
            "--quiet",
            "--offline",
            "-p",
            "iof-agent",
            "--test",
            "flash_marks",
            "--",
            "--ignored",
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .env("CARGO_TARGET_DIR", target)
        .env("IOF_READ_MARKS_IN_FLASH", "1")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{text}");
    assert!(text.contains("2 passed"), "{text}");
}

#[test]
#[ignore = "runs in a build of its own, from the test above"]
fn a_read_in_an_interrupt_returns_off_and_writes_no_mark() {
    let _serial = serial();
    let device = Device::new();
    device.start().unwrap();
    iof_agent::receive(&vector("ok-flags")).unwrap();

    device.in_interrupt(true);
    assert!(!iof_agent::is_on(FAST_BOOT));
    device.in_interrupt(false);
    assert!(iof_agent::is_on(FAST_BOOT));
}

#[test]
#[ignore = "runs in a build of its own, from the test above"]
fn a_crash_reverts_a_flag_whose_read_mark_is_in_flash() {
    let _serial = serial();
    let device = Device::new();
    device.start().unwrap();
    iof_agent::receive(&vector("ok-flags")).unwrap();
    assert!(iof_agent::is_on(FAST_BOOT));

    device.restart(true).unwrap();

    assert!(!iof_agent::is_on(FAST_BOOT));
    assert_eq!(device.crashes_handled(), 1);
}
