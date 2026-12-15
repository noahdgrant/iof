//! A firmware that uses the transport before the agent starts. It is a file of its own, so
//! a program in which the core was never started.

use iof_agent::Error;
use iof_agent_test_support::{Firmware, serial};
use iof_mqtt_link::{Buffers, Link, SendError, Settings, topics_len};

iof_agent::app!(Firmware);

#[test]
fn nothing_is_sent() {
    let _serial = serial();
    let mut report = [0; 256];
    let mut topics = [0; topics_len(3, 5)];
    let settings = Settings {
        root: c"iof",
        device_id: c"dev-1",
    };
    let buffers = Buffers {
        report: &mut report,
        topics: &mut topics,
    };
    let mut link = Link::new(settings, buffers).unwrap();

    assert_eq!(
        link.check_in().map(|_| ()),
        Err(SendError::Agent(Error::Config))
    );
}
