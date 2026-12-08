//! The serial transport against the real core, on iof-agent's test platform, with this
//! file as the connector at the other end of the link
//! (connectors/serial-example/README.md, The serial protocol). The literal frames are the
//! ones the connector's own framing, in Python, writes; the C framing is what the
//! transport sends and reads them with.

#[path = "../../iof-agent/tests/support/mod.rs"]
mod support;

use iof_agent::Error;
use iof_agent::flags::FAST_BOOT;
use iof_serial_link::{Buffers, Link, SendError, Settings, encoded_len_max, frame_len};
use support::{Device, Firmware, serial, vector};

iof_agent::app!(Firmware);

const HELLO: u8 = 0x01;
const CHECKIN: u8 = 0x02;
const REPORT: u8 = 0x03;
const ACK: u8 = 0x81;
const SET: u8 = 0x82;

const SETTINGS: Settings<'static> = Settings {
    device_id: c"dev-1",
    checkin_period_s: 30,
    ack_timeout_ms: 500,
};

fn buffer(len: usize) -> &'static mut [u8] {
    Box::leak(vec![0; len].into_boxed_slice())
}

fn buffers() -> Buffers<'static> {
    Buffers {
        receive: buffer(frame_len(256)),
        report: buffer(256),
        transmit: buffer(encoded_len_max(256)),
    }
}

fn crc(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0xffff, |crc, &byte| {
        (0..8).fold(crc ^ (u16::from(byte) << 8), |crc, _| {
            (crc << 1) ^ if crc & 0x8000 != 0 { 0x1021 } else { 0 }
        })
    })
}

/// A frame as the connector writes it.
fn frame(kind: u8, number: u8, payload: &[u8]) -> Vec<u8> {
    let mut body = vec![kind, number];
    body.extend((payload.len() as u16).to_be_bytes());
    body.extend(payload);
    body.extend(crc(&body).to_be_bytes());
    let mut out = vec![0x7e];
    for byte in body {
        if byte == 0x7e || byte == 0x7d {
            out.extend([0x7d, byte ^ 0x20]);
        } else {
            out.push(byte);
        }
    }
    out
}

/// What the connector reads in the device's frame: its type, number and payload.
fn read(bytes: &[u8]) -> (u8, u8, Vec<u8>) {
    assert_eq!(bytes[0], 0x7e);
    let mut body = Vec::new();
    let mut rest = bytes[1..].iter();
    while let Some(&byte) = rest.next() {
        body.push(if byte == 0x7d {
            rest.next().unwrap() ^ 0x20
        } else {
            byte
        });
    }
    let end = body.len() - 2;
    assert_eq!(crc(&body[..end]).to_be_bytes(), body[end..]);
    (body[0], body[1], body[4..end].to_vec())
}

fn send(link: &mut Link<'_>, bytes: &[u8]) {
    bytes.iter().for_each(|&byte| link.receive(byte));
}

/// The frame the link sends now, as the connector reads it.
fn sent(link: &mut Link<'_>, now_ms: u64) -> Option<(u8, u8, Vec<u8>)> {
    link.poll(now_ms).map(read)
}

/// A started device and its link, whose HELLO the connector has ACKed.
fn connected() -> (Device, Link<'static>) {
    let device = Device::new();
    device.start().unwrap();
    let mut link = Link::new(SETTINGS, buffers()).unwrap();
    assert_eq!(sent(&mut link, 0), Some((HELLO, 1, b"dev-1".to_vec())));
    send(&mut link, &frame(ACK, 1, &[]));
    (device, link)
}

#[test]
fn it_says_hello_then_checks_in_each_period() {
    let _serial = serial();
    Device::new().start().unwrap();
    let mut link = Link::new(SETTINGS, buffers()).unwrap();

    assert_eq!(
        link.poll(0),
        Some(
            &[
                0x7e, 0x01, 0x01, 0x00, 0x05, 0x64, 0x65, 0x76, 0x2d, 0x31, 0xbe, 0xae
            ][..]
        )
    );
    // One frame at a time: nothing more until the ACK.
    assert_eq!(link.poll(1), None);
    send(&mut link, &[0x7e, 0x81, 0x01, 0x00, 0x00, 0x18, 0x7c]);

    assert_eq!(link.poll(29_999), None);
    assert_eq!(
        link.poll(30_000),
        Some(&[0x7e, 0x02, 0x02, 0x00, 0x00, 0x07, 0xc8][..])
    );
    send(&mut link, &[0x7e, 0x81, 0x02, 0x00, 0x00, 0x41, 0x2c]);
    assert_eq!(link.poll(59_999), None);
    assert_eq!(sent(&mut link, 60_000), Some((CHECKIN, 3, vec![])));
}

#[test]
fn a_report_taken_before_hello_waits_for_its_ack() {
    let _serial = serial();
    Device::new().start().unwrap();
    let mut link = Link::new(SETTINGS, buffers()).unwrap();
    // The start's report waits before the link has sent anything, as at a boot. The
    // connector ignores a report from a device that has not said HELLO.
    link.report_send().unwrap();

    assert_eq!(sent(&mut link, 0), Some((HELLO, 1, b"dev-1".to_vec())));
    assert_eq!(sent(&mut link, 1), None);
    send(&mut link, &frame(ACK, 1, &[]));

    assert_eq!(
        sent(&mut link, 2).map(|(kind, number, _)| (kind, number)),
        Some((REPORT, 2))
    );
}

#[test]
fn a_set_turns_its_flag_on_and_its_report_goes_until_acked() {
    let _serial = serial();
    let (_device, mut link) = connected();

    send(&mut link, &frame(SET, 7, &vector("ok-flags")));

    assert!(iof_agent::is_on(FAST_BOOT));
    link.report_send().unwrap();
    assert_eq!(link.report_send(), Err(SendError::Busy));
    let (kind, number, report) = sent(&mut link, 10).unwrap();
    assert_eq!((kind, number), (REPORT, 2));
    assert!(!report.is_empty());
    send(&mut link, &frame(ACK, 2, &[]));
    // The core dropped the delivered report, so there is nothing to send (IOF-19).
    assert_eq!(link.report_send(), Err(SendError::Agent(Error::NoReport)));
    assert_eq!(sent(&mut link, 20), None);
}

#[test]
fn a_report_that_gets_no_ack_stays_pending_and_hello_goes_again() {
    let _serial = serial();
    let (_device, mut link) = connected();
    send(&mut link, &frame(SET, 7, &vector("ok-flags")));
    link.report_send().unwrap();
    let (_, _, report) = sent(&mut link, 10).unwrap();

    assert_eq!(sent(&mut link, 509), None);
    // An ACK of another frame is not this one's.
    send(&mut link, &frame(ACK, 9, &[]));
    assert_eq!(sent(&mut link, 510), Some((HELLO, 3, b"dev-1".to_vec())));
    send(&mut link, &frame(ACK, 3, &[]));

    link.report_send().unwrap();
    assert_eq!(sent(&mut link, 520), Some((REPORT, 4, report)));
}

#[test]
fn each_ack_is_server_contact() {
    let _serial = serial();
    let (device, mut link) = connected();
    send(&mut link, &frame(SET, 7, &vector("ok-flags")));
    assert!(iof_agent::is_on(FAST_BOOT));

    // The test firmware's limit without contact is 60 s.
    device.advance(59);
    iof_agent::tick();
    assert_eq!(sent(&mut link, 30_000), Some((CHECKIN, 2, vec![])));
    send(&mut link, &frame(ACK, 2, &[]));
    device.advance(59);
    iof_agent::tick();
    assert!(iof_agent::is_on(FAST_BOOT));

    // An ACK that answers nothing is no contact.
    send(&mut link, &frame(ACK, 2, &[]));
    device.advance(2);
    iof_agent::tick();
    assert!(!iof_agent::is_on(FAST_BOOT));
}

#[test]
fn a_damaged_or_oversized_frame_changes_nothing() {
    let _serial = serial();
    let (_device, mut link) = connected();
    // The start's report is delivered first, so that none waits.
    link.report_send().unwrap();
    assert_eq!(sent(&mut link, 10).map(|(kind, ..)| kind), Some(REPORT));
    send(&mut link, &frame(ACK, 2, &[]));

    let mut damaged = frame(SET, 7, &vector("ok-flags"));
    *damaged.last_mut().unwrap() ^= 0x01;
    send(&mut link, &damaged);
    send(&mut link, &frame(SET, 8, &[0; 257]));
    // REFUSED, which asks nothing of the device.
    send(&mut link, &frame(0x83, 1, &[]));

    assert!(!iof_agent::is_on(FAST_BOOT));
    assert_eq!(link.report_send(), Err(SendError::Agent(Error::NoReport)));
    // The link finds the next frame.
    send(&mut link, &frame(SET, 9, &vector("ok-flags")));
    assert!(iof_agent::is_on(FAST_BOOT));
}

#[test]
fn a_report_larger_than_its_buffer_is_not_sent() {
    let _serial = serial();
    Device::new().start().unwrap();
    iof_agent::receive(&vector("ok-flags")).unwrap();
    let mut small = buffers();
    small.report = buffer(5);
    let mut link = Link::new(SETTINGS, small).unwrap();

    assert_eq!(link.report_send(), Err(SendError::Agent(Error::TooSmall)));
}

#[test]
fn settings_and_buffers_that_cannot_work_are_refused() {
    let refused = |settings, buffers| Link::new(settings, buffers).err() == Some(Error::Config);
    let with = |change: fn(&mut Buffers<'static>)| {
        let mut b = buffers();
        change(&mut b);
        b
    };

    assert!(refused(
        Settings {
            device_id: c"",
            ..SETTINGS
        },
        buffers()
    ));
    assert!(refused(
        Settings {
            checkin_period_s: 0,
            ..SETTINGS
        },
        buffers()
    ));
    assert!(refused(
        Settings {
            ack_timeout_ms: 0,
            ..SETTINGS
        },
        buffers()
    ));
    // The device ID goes where a report does, so it must fit.
    assert!(refused(SETTINGS, with(|b| b.report = buffer(4))));
    assert!(refused(SETTINGS, with(|b| b.receive = buffer(5))));
    assert!(refused(
        SETTINGS,
        with(|b| b.transmit = buffer(encoded_len_max(256) - 1))
    ));
}
