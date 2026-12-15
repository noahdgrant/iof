//! The device of the end-to-end test (scripts/test-rust-mqtt.sh; IOF-328): the transport
//! on the real core, on iof-agent's test platform, with the Embassy sample's MQTT session
//! over a TCP connection, on a computer. It is the device `dev-1` of the shared vectors,
//! whose flag `fast-boot` it shows on standard output and confirms while it is on.
//!
//! Usage: mqtt_device BROKER_ADDRESS TOPIC_ROOT

// The sample's session, built here so a computer runs what the board runs.
#[path = "../../../../samples/embassy/mqtt/src/session.rs"]
mod session;

use std::ffi::CString;
use std::net::SocketAddr;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};

use embassy_time::Duration;
use embedded_io_adapters::tokio_1::FromTokio;
use iof_agent::{App, Flag, Reason, flags};
use iof_agent_test_support::Device;
use iof_mqtt_link::{Buffers, Link, Settings, topics_len};
use session::Timing;

static REPORT_READY: AtomicBool = AtomicBool::new(false);

struct Firmware;

impl App for Firmware {
    fn flag_changed(_: Flag, _: Reason) {}
    fn report_ready() {
        REPORT_READY.store(true, Ordering::Relaxed);
    }
    fn restart_pending(_: Flag, _: Reason) {}
}

iof_agent::app!(Firmware);

/// Short, so that the test does not wait long.
const TIMING: Timing = Timing {
    checkin_period: Duration::from_millis(1000),
    report_retry: Duration::from_millis(1000),
    answer_timeout: Duration::from_millis(5000),
};

/// The behaviour behind the flag: it says when it turns on or off.
async fn firmware() {
    let mut shown = None;
    loop {
        let on = iof_agent::is_on(flags::FAST_BOOT);
        if shown != Some(on) {
            println!("fast-boot: {}", if on { "on" } else { "off" });
            shown = Some(on);
        }
        if on {
            iof_agent::confirm(flags::FAST_BOOT);
        }
        iof_agent::tick();
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

async fn connections(broker: SocketAddr, mut link: Link<'_>) {
    let mut message = vec![0; 1024];
    loop {
        if let Ok(stream) = tokio::net::TcpStream::connect(broker).await {
            let ended = session::run(
                FromTokio::new(stream),
                "dev-1",
                &mut link,
                &mut message,
                &REPORT_READY,
                TIMING,
            )
            .await;
            println!("session ended: {ended:?}");
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [broker, root] = arguments.as_slice() else {
        eprintln!("usage: mqtt_device BROKER_ADDRESS TOPIC_ROOT");
        return ExitCode::from(2);
    };
    let (Ok(broker), Ok(root)) = (broker.parse(), CString::new(root.as_str())) else {
        eprintln!("not a broker address and a topic root");
        return ExitCode::from(2);
    };

    let device = Device::new();
    if let Err(error) = device.start() {
        eprintln!("the agent did not start: {error:?}");
        return ExitCode::FAILURE;
    }
    let mut report = [0; 512];
    let mut topics = vec![0; topics_len(root.count_bytes(), 5)];
    let settings = Settings {
        root: &root,
        device_id: c"dev-1",
    };
    let buffers = Buffers {
        report: &mut report,
        topics: &mut topics,
    };
    let Ok(link) = Link::new(settings, buffers) else {
        eprintln!("'{}' cannot be a topic root", root.to_string_lossy());
        return ExitCode::from(2);
    };
    tokio::join!(firmware(), connections(broker, link));
    ExitCode::SUCCESS
}
