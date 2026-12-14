//! The agent through the safe API, on a platform filled in in Rust (iof-agent-test-support):
//! flag sets, crashes, power cuts, lost contact, verdicts and reports. The flags are
//! the workspace's .cargo/config.toml's: fast-boot, live, and new-radio, restart.

use iof_agent::flags::{FAST_BOOT, NEW_RADIO};
use iof_agent::{Error, Reason, Refusal, Report};
use iof_agent_test_support::{Device, Event, Firmware, events, serial, vector};

iof_agent::app!(Firmware);

#[test]
fn a_signed_set_turns_its_flags_on() {
    let _serial = serial();
    let device = Device::new();
    device.start().unwrap();
    assert!(!iof_agent::is_on(FAST_BOOT));
    events();

    iof_agent::receive(&vector("ok-flags")).unwrap();

    assert!(iof_agent::is_on(FAST_BOOT));
    // new-radio's version range takes 2.1.0-rc1, from the next start.
    assert!(!iof_agent::is_on(NEW_RADIO));
    assert_eq!(
        events(),
        [
            Event::Changed(FAST_BOOT, Reason::Change),
            Event::RestartPending(NEW_RADIO, Reason::Change),
            Event::ReportReady,
        ]
    );
    device.restart(false).unwrap();
    assert!(iof_agent::is_on(NEW_RADIO));
}

#[test]
fn a_crash_reverts_a_flag_read_on_trial() {
    let _serial = serial();
    let device = Device::new();
    device.start().unwrap();
    iof_agent::receive(&vector("ok-flags")).unwrap();
    assert!(iof_agent::is_on(FAST_BOOT));

    device.restart(true).unwrap();

    assert!(!iof_agent::is_on(FAST_BOOT));
    assert_eq!(device.crashes_handled(), 1);
    // The revert lasts: a later start without a crash keeps it.
    device.restart(false).unwrap();
    assert!(!iof_agent::is_on(FAST_BOOT));
}

#[test]
fn a_crash_spares_a_flag_not_read() {
    let _serial = serial();
    let device = Device::new();
    device.start().unwrap();
    iof_agent::receive(&vector("ok-flags")).unwrap();

    device.restart(true).unwrap();

    assert!(iof_agent::is_on(FAST_BOOT));
}

#[test]
fn power_loss_reverts_nothing() {
    let _serial = serial();
    let device = Device::new();
    device.start().unwrap();
    iof_agent::receive(&vector("ok-flags")).unwrap();
    assert!(iof_agent::is_on(FAST_BOOT));

    device.restart(false).unwrap();

    assert!(iof_agent::is_on(FAST_BOOT));
    assert_eq!(device.crashes_handled(), 0);
}

#[test]
fn a_power_cut_at_any_write_leaves_the_old_set_or_the_new() {
    let _serial = serial();
    let (mut old, mut new) = (0, 0);
    for writes in 0.. {
        let device = Device::new();
        device.start().unwrap();
        device.cut_after(writes);
        let received = iof_agent::receive(&vector("ok-flags"));
        if !device.power_back() {
            // No write was cut: every cut point before this one has been tried.
            received.unwrap();
            break;
        }

        device.restart(false).unwrap();

        // The old set held nothing, so fast-boot is off with it and on with the new.
        if iof_agent::is_on(FAST_BOOT) {
            new += 1;
        } else {
            old += 1;
            iof_agent::receive(&vector("ok-flags")).unwrap();
            assert!(iof_agent::is_on(FAST_BOOT), "cut at write {writes}");
        }
    }
    assert!(
        old > 0 && new > 0,
        "old set {old} times, new set {new} times"
    );
}

#[test]
fn a_refused_set_names_its_reason_and_changes_nothing() {
    let _serial = serial();
    let device = Device::new();
    device.start().unwrap();

    assert_eq!(
        iof_agent::receive(&vector("refuse-device")),
        Err(Error::Refused(Refusal::Device))
    );
    assert_eq!(
        iof_agent::receive(&vector("refuse-signature-key")),
        Err(Error::Refused(Refusal::Signature))
    );
    assert_eq!(
        iof_agent::receive(&vector("refuse-signature-altered")),
        Err(Error::Refused(Refusal::Signature))
    );
    assert_eq!(
        iof_agent::receive(&vector("refuse-malformed")),
        Err(Error::Refused(Refusal::Malformed))
    );
    assert_eq!(
        iof_agent::receive(&vector("refuse-version")),
        Err(Error::Refused(Refusal::Version))
    );
    // Thirty flags, larger than the test firmware's 256-byte receive buffer.
    assert_eq!(
        iof_agent::receive(&vector("ok-large")),
        Err(Error::Refused(Refusal::TooLarge))
    );
    assert!(!iof_agent::is_on(FAST_BOOT));

    iof_agent::receive(&vector("ok-flags")).unwrap();
    assert_eq!(
        iof_agent::receive(&vector("refuse-older")),
        Err(Error::Refused(Refusal::Older))
    );
    assert!(iof_agent::is_on(FAST_BOOT));
}

#[test]
fn a_failed_flag_reverts_and_a_confirmed_one_survives_a_crash() {
    let _serial = serial();
    let device = Device::new();
    device.start().unwrap();
    iof_agent::receive(&vector("ok-flags")).unwrap();
    device.restart(false).unwrap();
    assert!(iof_agent::is_on(FAST_BOOT) && iof_agent::is_on(NEW_RADIO));
    events();

    iof_agent::confirm(FAST_BOOT);
    iof_agent::fail(NEW_RADIO);
    device.restart(true).unwrap();

    assert!(iof_agent::is_on(FAST_BOOT));
    assert!(!iof_agent::is_on(NEW_RADIO));
}

#[test]
fn a_failed_live_flag_turns_off_at_once() {
    let _serial = serial();
    let device = Device::new();
    device.start().unwrap();
    iof_agent::receive(&vector("ok-flags")).unwrap();
    events();

    iof_agent::fail(FAST_BOOT);

    assert!(!iof_agent::is_on(FAST_BOOT));
    assert_eq!(
        events(),
        [
            Event::Changed(FAST_BOOT, Reason::Revert),
            Event::ReportReady
        ]
    );
}

#[test]
fn lost_contact_reverts_a_read_trial_flag_and_contact_restarts_the_count() {
    let _serial = serial();
    let device = Device::new();
    device.start().unwrap();
    iof_agent::receive(&vector("ok-flags")).unwrap();
    assert!(iof_agent::is_on(FAST_BOOT));

    // The test firmware's contact limit is 60 seconds.
    device.advance(40);
    iof_agent::tick();
    iof_agent::contact();
    device.advance(40);
    iof_agent::tick();
    assert!(iof_agent::is_on(FAST_BOOT));

    device.advance(21);
    iof_agent::tick();
    assert!(!iof_agent::is_on(FAST_BOOT));
}

#[test]
fn a_report_is_taken_until_it_is_delivered() {
    let _serial = serial();
    let device = Device::new();
    // A first start has a full report due.
    device.start().unwrap();

    assert_eq!(iof_agent::take_report(&mut [0; 4]), Err(Error::TooSmall));
    let mut buf = [0; 512];
    let Report { len, sequence } = iof_agent::take_report(&mut buf).unwrap();
    let report = &buf[..len];
    let names = |name: &[u8]| report.windows(name.len()).any(|window| window == name);
    assert!(names(b"dev-1") && names(b"fast-boot") && names(b"new-radio") && names(b"2.1.0-rc1"));
    assert_eq!(iof_agent::take_report(&mut buf).unwrap().sequence, sequence);

    iof_agent::report_delivered(sequence);

    assert_eq!(iof_agent::take_report(&mut buf), Err(Error::NoReport));
}

#[test]
fn field_values_set_by_the_firmware_are_reported() {
    use iof_agent::Field;
    static FIELDS: [Field; 1] = [Field::new(c"channel", c"beta")];
    static TWICE: [Field; 2] = [Field::new(c"channel", c"a"), Field::new(c"channel", c"b")];
    let _serial = serial();
    let device = Device::new();
    assert_eq!(iof_agent::set_fields(&TWICE), Err(Error::Config));
    device.start().unwrap();
    let mut buf = [0; 512];
    let first = iof_agent::take_report(&mut buf).unwrap();
    iof_agent::report_delivered(first.sequence);

    assert_eq!(iof_agent::set_fields(&TWICE), Err(Error::Config));
    iof_agent::set_fields(&FIELDS).unwrap();

    let Report { len, .. } = iof_agent::take_report(&mut buf).unwrap();
    // Key 8: {"channel": "beta"}, then key 9: the second take of the first boot.
    assert!(buf[..len].ends_with(b"\x08\xa1\x67channel\x64beta\x09\x1a\x00\x01\x00\x02"));
}

#[test]
fn a_start_whose_store_fails_leaves_every_flag_off() {
    let _serial = serial();
    let device = Device::new();
    device.start().unwrap();
    iof_agent::receive(&vector("ok-flags")).unwrap();
    device.store_fails();

    assert_eq!(device.restart(false), Err(Error::Store));
    assert!(!iof_agent::is_on(FAST_BOOT));
}

#[test]
fn a_platform_with_no_functions_is_not_valid() {
    // SAFETY: the core reads nothing through a null platform.
    assert!(!unsafe { iof_agent::sys::iof_platform_valid(std::ptr::null()) });
}

#[test]
fn the_handlers_get_each_reason_the_core_gives() {
    let _serial = serial();
    use iof_agent::sys;
    // The functions that app! defines, as the core calls them.
    iof_app_flag_changed(sys::IOF_FLAG_FAST_BOOT, sys::IOF_REASON_DISABLE);
    iof_app_flag_changed(sys::IOF_FLAG_FAST_BOOT, sys::IOF_REASON_REVERT);
    iof_app_restart_pending(sys::IOF_FLAG_NEW_RADIO, sys::IOF_REASON_CHANGE);
    iof_app_report_ready();
    assert_eq!(
        events(),
        [
            Event::Changed(FAST_BOOT, Reason::Disable),
            Event::Changed(FAST_BOOT, Reason::Revert),
            Event::RestartPending(NEW_RADIO, Reason::Change),
            Event::ReportReady,
        ]
    );
}
