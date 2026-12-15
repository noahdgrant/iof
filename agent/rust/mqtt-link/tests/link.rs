//! The MQTT transport against the real core, on iof-agent's test platform, with this file
//! as the firmware and its MQTT client. The topics are those of the MQTT connector
//! (connectors/mqtt/README.md, "The topics").

use core::ffi::CStr;

use iof_agent::flags::FAST_BOOT;
use iof_agent::{Error, Refusal};
use iof_agent_test_support::{Device, Firmware, serial, vector};
use iof_mqtt_link::{Buffers, Link, ReceiveError, SendError, Settings, topics_len};

iof_agent::app!(Firmware);

const SETTINGS: Settings<'static> = Settings {
    root: c"iof/site",
    device_id: c"dev-1",
};
const FLAG_SET: &str = "iof/site/dev-1/flag-set";
const REFUSAL: &str = "iof/site/dev-1/refusal";
const CHECK_IN: &str = "iof/site/dev-1/check-in";

fn buffer(len: usize) -> &'static mut [u8] {
    Box::leak(vec![0; len].into_boxed_slice())
}

fn buffers() -> Buffers<'static> {
    Buffers {
        report: buffer(256),
        topics: buffer(topics_len(8, 5)),
    }
}

fn started() -> (Device, Link<'static>) {
    let device = Device::new();
    device.start().unwrap();
    (device, Link::new(SETTINGS, buffers()).unwrap())
}

/// The check-in's payload, having checked its topic.
fn check_in(link: &mut Link<'_>) -> Vec<u8> {
    let message = link.check_in().unwrap();
    assert_eq!(message.topic, CHECK_IN);
    message.payload.to_vec()
}

#[test]
fn it_subscribes_to_the_connectors_topics() {
    let _serial = serial();
    let (_device, link) = started();

    assert_eq!(link.flag_set_topic(), FLAG_SET);
    assert_eq!(link.refusal_topic(), REFUSAL);
}

#[test]
fn a_check_in_carries_the_report_until_the_puback_and_then_nothing() {
    let _serial = serial();
    let (_device, mut link) = started();

    // A device reports in full on its first start.
    assert!(!check_in(&mut link).is_empty());
    link.published();

    assert!(check_in(&mut link).is_empty());
}

#[test]
fn a_flag_set_turns_a_flag_on_and_its_report_returns() {
    let _serial = serial();
    let (_device, mut link) = started();
    check_in(&mut link);
    link.published();
    assert_eq!(
        link.report_send().map(|_| ()),
        Err(SendError::Agent(Error::NoReport))
    );

    assert_eq!(link.receive(FLAG_SET, &vector("ok-flags")), Ok(()));

    assert!(iof_agent::is_on(FAST_BOOT));
    let report = link.report_send().unwrap();
    assert_eq!(report.topic, CHECK_IN);
    assert!(!report.payload.is_empty());
}

#[test]
fn a_report_waits_for_its_puback_and_one_given_up_is_sent_again() {
    let _serial = serial();
    let (_device, mut link) = started();
    let first = check_in(&mut link);

    assert_eq!(link.report_send().map(|_| ()), Err(SendError::Busy));
    assert_eq!(link.check_in().map(|_| ()), Err(SendError::Busy));
    link.gave_up();

    assert_eq!(check_in(&mut link), first);
}

#[test]
fn a_refusal_drops_the_report_in_flight_which_stays_pending() {
    let _serial = serial();
    let (_device, mut link) = started();
    let first = check_in(&mut link);

    assert_eq!(link.receive(REFUSAL, &[]), Ok(()));

    assert_eq!(check_in(&mut link), first);
}

#[test]
fn a_message_on_another_topic_is_refused_and_changes_nothing() {
    let _serial = serial();
    let (_device, mut link) = started();

    assert_eq!(
        link.receive("iof/site/dev-2/flag-set", &vector("ok-flags")),
        Err(ReceiveError::Topic)
    );

    assert!(!iof_agent::is_on(FAST_BOOT));
}

#[test]
fn a_set_the_core_refuses_says_why() {
    let _serial = serial();
    let (_device, mut link) = started();

    assert_eq!(
        link.receive(FLAG_SET, b"not a flag set"),
        Err(ReceiveError::Agent(Error::Refused(Refusal::Malformed)))
    );
}

#[test]
fn a_report_too_large_for_the_buffer_is_not_sent() {
    let _serial = serial();
    Device::new().start().unwrap();
    let buffers = Buffers {
        report: buffer(4),
        topics: buffer(topics_len(8, 5)),
    };
    let mut link = Link::new(SETTINGS, buffers).unwrap();

    assert_eq!(
        link.check_in().map(|_| ()),
        Err(SendError::Agent(Error::TooSmall))
    );
}

#[test]
fn settings_that_make_no_topic_and_buffers_too_small_are_refused() {
    let _serial = serial();
    let refused = |root: &'static CStr, device_id: &'static CStr, report, topics| {
        let buffers = Buffers {
            report: buffer(report),
            topics: buffer(topics),
        };
        Link::new(Settings { root, device_id }, buffers).map(|_| ())
    };

    for root in [
        c"",
        c"/iof",
        c"iof/",
        c"iof//site",
        c"iof/+",
        c"iof/#",
        c"\xff",
    ] {
        assert_eq!(
            refused(root, c"dev-1", 256, 128),
            Err(Error::Config),
            "{root:?}"
        );
    }
    for id in [c"", c".", c"..", c"a/b", c"+", c"#", c"\xff"] {
        assert_eq!(refused(c"iof", id, 256, 128), Err(Error::Config), "{id:?}");
    }
    assert_eq!(refused(c"iof", c"dev-1", 0, 128), Err(Error::Config));
    assert_eq!(
        refused(c"iof", c"dev-1", 256, topics_len(3, 5) - 1),
        Err(Error::Config)
    );
    assert_eq!(refused(c"iof", c"dev-1", 256, topics_len(3, 5)), Ok(()));
}
