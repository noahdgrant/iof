//! The agent before it starts, in a test program of its own, as the core is one instance
//! and the other tests start it.

use iof_agent::Error;
use iof_agent::flags::FAST_BOOT;

struct Firmware;

impl iof_agent::App for Firmware {
    fn flag_changed(_: iof_agent::Flag, _: iof_agent::Reason) {}
    fn report_ready() {}
    fn restart_pending(_: iof_agent::Flag, _: iof_agent::Reason) {}
}

iof_agent::app!(Firmware);

#[test]
fn before_it_starts_flags_read_off_and_the_transport_calls_fail() {
    assert!(!iof_agent::is_on(FAST_BOOT));
    assert_eq!(iof_agent::receive(&[0xd2]), Err(Error::Config));
    assert_eq!(iof_agent::take_report(&mut [0; 64]), Err(Error::Config));
    // These do nothing before a start, and a flag stays off.
    iof_agent::confirm(FAST_BOOT);
    iof_agent::fail(FAST_BOOT);
    iof_agent::tick();
    iof_agent::contact();
    iof_agent::report_delivered(0);
    assert!(!iof_agent::is_on(FAST_BOOT));
}
