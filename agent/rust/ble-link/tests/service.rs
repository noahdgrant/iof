//! The GATT service the transport adds to a server's attribute table, and what a device
//! advertises, against the UUIDs and the room design/ble.md fixes.

use embassy_sync::blocking_mutex::raw::NoopRawMutex;
use iof_agent_test_support::{Firmware, serial};
use iof_ble_link::{ATTRIBUTES, Buffers, Gatt, Link, Settings, advertising_data};
use trouble_host::prelude::*;

iof_agent::app!(Firmware);

#[test]
fn the_service_fits_the_room_it_says_it_takes() {
    let _serial = serial();
    let (mut set, mut report) = ([0u8; 64], [0u8; 64]);
    let link = Link::new(
        Settings {
            device_id: c"dev-1",
        },
        Buffers {
            set: &mut set,
            report: &mut report,
        },
    )
    .unwrap();
    let mut table: AttributeTable<'_, NoopRawMutex, ATTRIBUTES> = AttributeTable::new();

    Gatt::add(&mut table, &link);

    // A table of exactly that size panics when the service needs more; this is also not
    // room to spare.
    let mut bigger: AttributeTable<'_, NoopRawMutex, { ATTRIBUTES + 1 }> = AttributeTable::new();
    Gatt::add(&mut bigger, &link);
    assert_eq!(bigger.len(), table.len());
    assert_eq!(table.len(), ATTRIBUTES);
}

#[test]
fn the_service_is_advertised_by_its_uuid() {
    let mut data = [0u8; 31];

    let len = advertising_data(&mut data).unwrap();

    assert_eq!(
        &data[..len],
        &[
            // Flags: general discoverable, BR/EDR not supported.
            2, 0x01, 0x06, //
            // The complete list of 128-bit service UUIDs, 6f1f0001-5a3c-4c1e-9b7a-2d4e8c0a1f00
            // in the order a radio sends it.
            17, 0x07, 0x00, 0x1f, 0x0a, 0x8c, 0x4e, 0x2d, 0x7a, 0x9b, 0x1e, 0x4c, 0x3c, 0x5a, 0x01,
            0x00, 0x1f, 0x6f,
        ]
    );
}

#[test]
fn a_buffer_too_small_for_the_advertisement_is_refused() {
    let mut data = [0u8; 10];

    assert_eq!(advertising_data(&mut data), Err(iof_agent::Error::TooSmall));
}
