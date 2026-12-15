//! The BLE transport against the real core, on iof-agent's test platform, with this file
//! as the gateway at the other end of the link (design/ble.md, "Chunks", "Control opcodes"
//! and "One contact"). The literal bytes are the ones the design defines.

use iof_agent::flags::FAST_BOOT;
use iof_agent::{Error, Refusal as SetRefusal};
use iof_agent_test_support::{Device, Firmware, serial, vector};
use iof_ble_link::{Buffers, Chunk, Link, Refusal, SendError, Settings};

iof_agent::app!(Firmware);

const FIRST: u8 = 0x01;
const LAST: u8 = 0x02;
const DELIVERED: u8 = 1;
const REFUSED: u8 = 2;
const CONTACT: u8 = 3;

fn buffer(len: usize) -> &'static mut [u8] {
    Box::leak(vec![0; len].into_boxed_slice())
}

fn new_link(set: usize, report: usize) -> Link<'static> {
    Link::new(
        Settings {
            device_id: c"dev-1",
        },
        Buffers {
            set: buffer(set),
            report: buffer(report),
        },
    )
    .unwrap()
}

/// A started device and its link.
fn started() -> (Device, Link<'static>) {
    let device = Device::new();
    device.start().unwrap();
    (device, new_link(256, 256))
}

/// The gateway writes a flag set in chunks of `payload` bytes of set, and gives the core
/// the whole set when the last chunk ends it.
fn write_set(link: &mut Link<'_>, set: &[u8], payload: usize) -> Result<(), Error> {
    let pieces: Vec<&[u8]> = if set.is_empty() {
        vec![set]
    } else {
        set.chunks(payload).collect()
    };
    for (n, piece) in pieces.iter().enumerate() {
        let flags = if n == 0 { FIRST } else { 0 } | if n + 1 == pieces.len() { LAST } else { 0 };
        let chunk = [&[flags][..], piece].concat();
        let outcome = link.flag_set_chunk(&chunk).unwrap();
        if n + 1 == pieces.len() {
            assert_eq!(outcome, Chunk::Whole);
            return link.check_set();
        }
        assert_eq!(outcome, Chunk::More);
    }
    unreachable!()
}

/// What the gateway reads of the message begun: each chunk the device notifies.
fn notified(link: &mut Link<'_>, payload: usize) -> Vec<Vec<u8>> {
    let mut chunks = Vec::new();
    let mut chunk = [0u8; 2048];
    while let Some(n) = link.next_chunk(payload, &mut chunk) {
        chunks.push(chunk[..n].to_vec());
    }
    chunks
}

/// The report of a set the device has applied, whole, taken by a check-in.
fn pending_report(link: &mut Link<'_>) -> Vec<u8> {
    write_set(link, &vector("ok-flags"), 20).unwrap();
    link.begin_check_in().unwrap();
    notified(link, 1000).concat()[1..].to_vec()
}

#[test]
fn a_contact_with_nothing_to_report_sends_one_chunk_of_no_bytes() {
    let _serial = serial();
    let (_device, mut link) = started();
    // The start's report is pending, so drain it first.
    link.begin_check_in().unwrap();
    notified(&mut link, 100);
    link.control(&[DELIVERED]).unwrap();

    link.begin_check_in().unwrap();

    assert_eq!(notified(&mut link, 100), vec![vec![FIRST | LAST]]);
}

#[test]
fn a_contact_sends_the_pending_report_in_chunks_that_make_it_whole() {
    let _serial = serial();
    let (_device, mut link) = started();
    let whole = pending_report(&mut link);
    assert!(whole.len() > 10);
    link.disconnected();

    link.begin_check_in().unwrap();
    let chunks = notified(&mut link, 10);

    assert!(chunks.len() > 1);
    assert_eq!(chunks[0][0], FIRST);
    assert_eq!(chunks.last().unwrap()[0], LAST);
    assert!(chunks[1..chunks.len() - 1].iter().all(|c| c[0] == 0));
    assert!(chunks.iter().all(|c| c.len() <= 11));
    let joined: Vec<u8> = chunks.iter().flat_map(|c| c[1..].to_vec()).collect();
    assert_eq!(joined, whole);
}

#[test]
fn a_set_in_chunks_turns_its_flag_on_and_counts_as_contact() {
    let _serial = serial();
    let (device, mut link) = started();

    write_set(&mut link, &vector("ok-flags"), 20).unwrap();

    assert!(iof_agent::is_on(FAST_BOOT));
    // The test firmware's limit without contact is 60 s; the set restarted it.
    device.advance(59);
    iof_agent::tick();
    assert!(iof_agent::is_on(FAST_BOOT));
}

#[test]
fn a_set_in_one_chunk_is_whole_at_once() {
    let _serial = serial();
    let (_device, mut link) = started();
    let chunk = [&[FIRST | LAST][..], &vector("ok-flags")].concat();

    assert_eq!(link.flag_set_chunk(&chunk), Ok(Chunk::Whole));
    link.check_set().unwrap();

    assert!(iof_agent::is_on(FAST_BOOT));
}

#[test]
fn a_set_the_core_refuses_says_why_and_is_no_contact() {
    let _serial = serial();
    let (device, mut link) = started();
    write_set(&mut link, &vector("ok-flags"), 20).unwrap();
    assert!(iof_agent::is_on(FAST_BOOT));
    device.advance(59);

    assert_eq!(
        write_set(&mut link, b"not a flag set", 20),
        Err(Error::Refused(SetRefusal::Malformed))
    );

    // The test firmware's limit without contact is 60 s, and the refused set restarted
    // nothing.
    device.advance(2);
    iof_agent::tick();
    assert!(!iof_agent::is_on(FAST_BOOT));
}

#[test]
fn a_write_during_a_check_is_refused_busy_and_the_set_goes_on() {
    let _serial = serial();
    let (_device, mut link) = started();
    let set = vector("ok-flags");
    let last = [&[FIRST | LAST][..], &set].concat();
    assert_eq!(link.flag_set_chunk(&last), Ok(Chunk::Whole));

    // The core has not yet checked the set.
    assert_eq!(link.flag_set_chunk(&last), Err(Refusal::Busy));
    link.check_set().unwrap();

    assert!(iof_agent::is_on(FAST_BOOT));
    assert_eq!(link.flag_set_chunk(&last), Ok(Chunk::Whole));
}

#[test]
fn a_chunk_that_breaks_a_rule_drops_the_set_it_belongs_to() {
    let _serial = serial();
    let (_device, mut link) = started();
    let set = vector("ok-flags");
    let (head, tail) = set.split_at(20);

    // Neither first nor after one.
    assert_eq!(
        link.flag_set_chunk(&[&[LAST][..], tail].concat()),
        Err(Refusal::Invalid)
    );
    // A bit this version does not define, and no flags byte at all.
    assert_eq!(
        link.flag_set_chunk(&[&[FIRST | 0x04][..], head].concat()),
        Err(Refusal::Invalid)
    );
    assert_eq!(link.flag_set_chunk(&[]), Err(Refusal::Invalid));
    // A set cut by a bad chunk is dropped: its last chunk is no longer after a first.
    assert_eq!(
        link.flag_set_chunk(&[&[FIRST][..], head].concat()),
        Ok(Chunk::More)
    );
    assert_eq!(
        link.flag_set_chunk(&[&[0x80][..], b"x"].concat()),
        Err(Refusal::Invalid)
    );
    assert_eq!(
        link.flag_set_chunk(&[&[LAST][..], tail].concat()),
        Err(Refusal::Invalid)
    );
    // A set longer than the buffer.
    let mut small = new_link(16, 64);
    assert_eq!(
        small.flag_set_chunk(&[&[FIRST][..], &[0u8; 17]].concat()),
        Err(Refusal::Invalid)
    );
    assert!(!iof_agent::is_on(FAST_BOOT));
}

#[test]
fn a_new_first_chunk_drops_a_partial_set() {
    let _serial = serial();
    let (_device, mut link) = started();
    let set = vector("ok-flags");
    assert_eq!(
        link.flag_set_chunk(&[&[FIRST][..], &set[..7]].concat()),
        Ok(Chunk::More)
    );

    write_set(&mut link, &set, 30).unwrap();

    assert!(iof_agent::is_on(FAST_BOOT));
}

#[test]
fn delivered_ends_the_report_in_flight_and_is_contact() {
    let _serial = serial();
    let (device, mut link) = started();
    pending_report(&mut link);
    assert_eq!(link.begin_report().map(|_| ()), Err(SendError::Busy));

    link.control(&[DELIVERED]).unwrap();

    // The core dropped the report, so there is nothing to send (IOF-19).
    assert_eq!(
        link.begin_report().map(|_| ()),
        Err(SendError::Agent(Error::NoReport))
    );
    device.advance(59);
    iof_agent::tick();
    assert!(iof_agent::is_on(FAST_BOOT));
}

#[test]
fn refused_keeps_the_report_pending_and_is_no_contact() {
    let _serial = serial();
    let (device, mut link) = started();
    write_set(&mut link, &vector("ok-flags"), 20).unwrap();
    assert!(iof_agent::is_on(FAST_BOOT));
    device.advance(59);
    link.begin_check_in().unwrap();
    let first = notified(&mut link, 1000);

    link.control(&[REFUSED]).unwrap();

    link.begin_report().unwrap();
    assert_eq!(notified(&mut link, 1000), first);
    device.advance(2);
    iof_agent::tick();
    assert!(!iof_agent::is_on(FAST_BOOT));
}

#[test]
fn contact_restarts_the_limit_without_server_contact() {
    let _serial = serial();
    let (device, mut link) = started();
    write_set(&mut link, &vector("ok-flags"), 20).unwrap();
    assert!(iof_agent::is_on(FAST_BOOT));

    device.advance(59);
    iof_agent::tick();
    link.control(&[CONTACT]).unwrap();
    device.advance(59);
    iof_agent::tick();

    assert!(iof_agent::is_on(FAST_BOOT));
}

#[test]
fn a_value_that_is_not_exactly_one_known_opcode_is_refused() {
    let _serial = serial();
    let (_device, mut link) = started();

    for value in [&[][..], &[0], &[4], &[255], &[DELIVERED, CONTACT]] {
        assert_eq!(link.control(value), Err(Refusal::Invalid), "{value:?}");
    }
}

#[test]
fn a_gateway_that_goes_leaves_the_report_pending_for_the_next_contact() {
    let _serial = serial();
    let (_device, mut link) = started();
    write_set(&mut link, &vector("ok-flags"), 20).unwrap();
    link.begin_check_in().unwrap();
    let first = notified(&mut link, 1000);

    link.disconnected();

    link.begin_check_in().unwrap();
    assert_eq!(notified(&mut link, 1000), first);
}

#[test]
fn a_report_that_does_not_fit_is_not_sent() {
    let _serial = serial();
    Device::new().start().unwrap();
    let mut link = new_link(256, 4);

    assert_eq!(link.begin_check_in(), Err(Error::TooSmall));
}

#[test]
fn settings_and_buffers_that_cannot_work_are_refused() {
    let _serial = serial();
    let make = |id: &'static std::ffi::CStr, set: usize, report: usize| {
        Link::new(
            Settings { device_id: id },
            Buffers {
                set: buffer(set),
                report: buffer(report),
            },
        )
        .map(|_| ())
    };

    assert_eq!(make(c"", 64, 64), Err(Error::Config));
    assert_eq!(make(c"\xff", 64, 64), Err(Error::Config));
    assert_eq!(make(c"dev-1", 0, 64), Err(Error::Config));
    assert_eq!(make(c"dev-1", 64, 0), Err(Error::Config));
    assert_eq!(make(c"dev-1", 64, 64), Ok(()));
}
