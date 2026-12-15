//! The agent's BLE transport for Rust firmware, on TrouBLE (design/transports.md, "BLE in
//! Rust"; design/ble.md; IOF-330): the GATT service of the BLE design, over the framing and
//! the contact rules every BLE transport shares (iof/ble_link.h), and the calls on the core
//! that follow them.
//!
//! The firmware owns the radio controller, the host stack and the executor, so the crate
//! is generic over all three. It:
//! - makes a [`Link`] once the agent has started, and adds the [`Gatt`] to the
//!   attribute table of its GATT server, with [`ATTRIBUTES`] attributes of room;
//! - advertises the service ([`advertising_data`]) when its own policy says a device may be
//!   reached (IOF-101), with the advertising interval it chooses;
//! - hands each connection to [`serve`], which runs one contact, and asks it to send the
//!   pending report by signalling the [`Signal`](embassy_sync::signal::Signal) it was given;
//! - calls [`iof_agent::tick`], with the link up or down.
//!
//! A setting with no default left unset fails the build:
//!
//! ```compile_fail,E0063
//! let settings = iof_ble_link::Settings {};
//! ```
//!
//! ```compile_fail,E0063
//! let mut set = [0u8; 256];
//! let buffers = iof_ble_link::Buffers { set: &mut set };
//! ```
#![no_std]

use core::ffi::CStr;
use core::marker::PhantomData;
use core::mem::MaybeUninit;

use embassy_futures::select::{Either, select};
use embassy_sync::blocking_mutex::raw::RawMutex;
use embassy_sync::signal::Signal;
use iof_agent::Error;
use trouble_host::prelude::*;

#[allow(non_camel_case_types, non_upper_case_globals, dead_code)]
mod bindings;

/// The GATT service of design/ble.md, which every gateway looks for.
const SERVICE: u128 = 0x6f1f0001_5a3c_4c1e_9b7a_2d4e8c0a1f00;
const DEVICE_ID: u128 = 0x6f1f0002_5a3c_4c1e_9b7a_2d4e8c0a1f00;
const FLAG_SET: u128 = 0x6f1f0003_5a3c_4c1e_9b7a_2d4e8c0a1f00;
const REPORT: u128 = 0x6f1f0004_5a3c_4c1e_9b7a_2d4e8c0a1f00;
const CONTROL: u128 = 0x6f1f0005_5a3c_4c1e_9b7a_2d4e8c0a1f00;

/// The attributes the service takes in the attribute table: the service, four
/// characteristics of two each, and the Report's subscription.
pub const ATTRIBUTES: usize = 10;

/// The most bytes of one chunk, flags byte included: the ATT payload of the largest MTU
/// the controllers this crate is made for negotiate (247, less the 3 bytes of header).
const CHUNK_MAX: usize = 244;

/// What the firmware sets; IoF has no default.
#[derive(Clone, Copy)]
pub struct Settings<'a> {
    /// The device ID the firmware gives the agent: what the Device ID characteristic
    /// returns. UTF-8, and not empty.
    pub device_id: &'a CStr,
}

/// The memory the link works in, whose sizes the firmware decides.
pub struct Buffers<'a> {
    /// A flag set being received, which the core checks whole: the largest set taken.
    pub set: &'a mut [u8],
    /// The report being sent: the largest one sent.
    pub report: &'a mut [u8],
}

/// What a write to Flag Set did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chunk {
    /// The set goes on.
    More,
    /// The chunk ended the set, which [`Link::check_set`] now gives to the core.
    Whole,
}

/// Why a write is refused, which a gateway reads as an ATT error: it ends the contact, and
/// IoF offers the set again at the next one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The core still checks the last set.
    Busy,
    /// The chunk or opcode breaks a rule, or the set is too long. The set it belongs to is
    /// dropped.
    Invalid,
}

/// Why there is no report to notify.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendError {
    /// The last report waits for Delivered or Refused.
    Busy,
    /// The core gave no report, such as [`Error::NoReport`] when none waits.
    Agent(Error),
}

/// The device's end of the BLE transport, with the rules that need no radio. There is one
/// per firmware, as there is one agent.
pub struct Link<'a> {
    settings: Settings<'a>,
    /// Points into both buffers, which the link borrows for as long as it lives.
    raw: bindings::iof_ble_link,
    _buffers: PhantomData<&'a mut [u8]>,
}

impl<'a> Link<'a> {
    /// The link. Make it once the agent has started. [`Error::Config`] for an empty or
    /// non-UTF-8 device ID, or an empty buffer.
    pub fn new(settings: Settings<'a>, buffers: Buffers<'a>) -> Result<Self, Error> {
        if settings.device_id.to_bytes().is_empty()
            || settings.device_id.to_str().is_err()
            || buffers.set.is_empty()
            || buffers.report.is_empty()
        {
            return Err(Error::Config);
        }
        let mut raw = MaybeUninit::<bindings::iof_ble_link>::zeroed();
        // SAFETY: the link is plain C data, which init sets whole, and keeps pointers to
        // the buffers, which the link borrows for 'a and does not otherwise touch.
        let raw = unsafe {
            bindings::iof_ble_link_init(
                raw.as_mut_ptr(),
                buffers.set.as_mut_ptr(),
                buffers.set.len(),
                buffers.report.as_mut_ptr(),
                buffers.report.len(),
            );
            raw.assume_init()
        };
        Ok(Link {
            settings,
            raw,
            _buffers: PhantomData,
        })
    }

    /// A chunk written to Flag Set.
    pub fn flag_set_chunk(&mut self, chunk: &[u8]) -> Result<Chunk, Refusal> {
        // SAFETY: the link started, and reads `chunk` for its length during the call only.
        let code = unsafe {
            bindings::iof_ble_link_flag_set_chunk(&mut self.raw, chunk.as_ptr(), chunk.len())
        };
        match code {
            0 => Ok(Chunk::More),
            code if code == bindings::IOF_BLE_LINK_SET_COMPLETE as i32 => Ok(Chunk::Whole),
            bindings::IOF_BLE_LINK_ERR_BUSY => Err(Refusal::Busy),
            _ => Err(Refusal::Invalid),
        }
    }

    /// Gives the whole set to the core, which checks its signature before this returns.
    /// The set is server contact when the core holds it. [`Error::Refused`] says why the
    /// core did not, which the device's next report says too, and [`Error::Store`] that it
    /// could not keep it: the next contact offers it again.
    pub fn check_set(&mut self) -> Result<(), Error> {
        // SAFETY: the link started.
        match unsafe { bindings::iof_ble_link_check_set(&mut self.raw) } {
            0 => Ok(()),
            code => Err(Error::from_code(code)),
        }
    }

    /// A write to Control: Delivered, Refused or Contact, and nothing else.
    pub fn control(&mut self, value: &[u8]) -> Result<(), Refusal> {
        // SAFETY: the link started, and reads `value` for its length during the call only.
        match unsafe { bindings::iof_ble_link_control(&mut self.raw, value.as_ptr(), value.len()) }
        {
            0 => Ok(()),
            _ => Err(Refusal::Invalid),
        }
    }

    /// Takes the first message of a contact: the pending report, or, when none waits, a
    /// message of no bytes. Read it with [`next_chunk`](Self::next_chunk).
    pub fn begin_check_in(&mut self) -> Result<(), Error> {
        // SAFETY: the link started.
        match unsafe { bindings::iof_ble_link_begin_check_in(&mut self.raw) } {
            0 => Ok(()),
            code => Err(Error::from_code(code)),
        }
    }

    /// Takes the pending report, to notify when the firmware's policy says. [`SendError::Busy`]
    /// while one waits for Delivered or Refused; [`Error::NoReport`] when none waits, which
    /// sends nothing (IOF-19).
    pub fn begin_report(&mut self) -> Result<(), SendError> {
        // SAFETY: the link started.
        match unsafe { bindings::iof_ble_link_begin_report(&mut self.raw) } {
            0 => Ok(()),
            bindings::IOF_ERR_BUSY => Err(SendError::Busy),
            code => Err(SendError::Agent(Error::from_code(code))),
        }
    }

    /// Writes the next chunk of the message begun into `chunk`, which holds `payload` bytes
    /// of message after the flags byte, so `payload` is the ATT payload less one. Returns
    /// its length, or `None` once the message is whole. `chunk` is at least `payload + 1`
    /// long.
    pub fn next_chunk(&mut self, payload: usize, chunk: &mut [u8]) -> Option<usize> {
        let payload = payload.min(chunk.len().saturating_sub(1));
        // SAFETY: the link started, and writes at most payload + 1 bytes into `chunk`.
        match unsafe {
            bindings::iof_ble_link_next_chunk(&mut self.raw, chunk.as_mut_ptr(), payload)
        } {
            0 => None,
            len => Some(len),
        }
    }

    /// The gateway has gone: what it never answered stays pending in the core.
    pub fn disconnected(&mut self) {
        // SAFETY: the link started.
        unsafe { bindings::iof_ble_link_disconnected(&mut self.raw) }
    }
}

/// The BLE service's characteristics, in the attribute table.
pub struct Gatt {
    flag_set: Characteristic<[u8; 0]>,
    report: Characteristic<[u8; 0]>,
    control: Characteristic<[u8; 0]>,
}

impl Gatt {
    /// Adds the service to `table`, which has room for [`ATTRIBUTES`] more attributes. The
    /// Device ID characteristic returns `link`'s device ID.
    pub fn add<'d, M: RawMutex, const MAX: usize>(
        table: &mut AttributeTable<'d, M, MAX>,
        link: &Link<'d>,
    ) -> Gatt {
        let mut service = table.add_service(trouble_host::attribute::Service::new(Uuid::new_long(
            SERVICE.to_le_bytes(),
        )));
        service.add_characteristic_ro(
            Uuid::new_long(DEVICE_ID.to_le_bytes()),
            link.settings.device_id.to_bytes(),
        );
        // Writes reach the transport before the server stores them, and it stores none.
        let flag_set = service
            .add_characteristic_small(
                Uuid::new_long(FLAG_SET.to_le_bytes()),
                [CharacteristicProp::Write],
                [],
            )
            .build();
        let report = service
            .add_characteristic_small(
                Uuid::new_long(REPORT.to_le_bytes()),
                [CharacteristicProp::Notify],
                [],
            )
            .build();
        let control = service
            .add_characteristic_small(
                Uuid::new_long(CONTROL.to_le_bytes()),
                [CharacteristicProp::Write],
                [],
            )
            .build();
        service.build();
        Gatt {
            flag_set,
            report,
            control,
        }
    }
}

/// The advertising data of a device that wants contact: general discoverable, and the
/// service's UUID, which a gateway looks for. Returns the length written, at most 31.
pub fn advertising_data(out: &mut [u8]) -> Result<usize, Error> {
    AdStructure::encode_slice(
        &[
            AdStructure::Flags(LE_GENERAL_DISCOVERABLE | BR_EDR_NOT_SUPPORTED),
            AdStructure::CompleteServiceUuids128(&[SERVICE.to_le_bytes()]),
        ],
        out,
    )
    .map_err(|_| Error::TooSmall)
}

/// The ATT error a refused write is answered with.
fn att_error(refusal: Refusal) -> AttErrorCode {
    match refusal {
        Refusal::Busy => AttErrorCode::INSUFFICIENT_RESOURCES,
        Refusal::Invalid => AttErrorCode::UNLIKELY_ERROR,
    }
}

/// Runs one contact on a connection, until the gateway disconnects (design/ble.md, "One
/// contact"): it takes the gateway's writes to Flag Set and Control, and, when the gateway
/// subscribes to Report, notifies the first message, the pending report or a message of no
/// bytes. Each time `report_wanted` is signalled while the gateway is subscribed, it
/// notifies the pending report. A flag set's signature is checked here, in the write that
/// ends it.
///
/// It serves one gateway, and ends when the connection does; the firmware advertises
/// again when its policy says. Handle only one connection at a time with it, as it is for
/// the core's one link.
pub async fn serve<R: RawMutex, P: PacketPool>(
    link: &mut Link<'_>,
    service: &Gatt,
    connection: &GattConnection<'_, '_, P>,
    report_wanted: &Signal<R, ()>,
) {
    let mut subscribed = false;
    // A request from before this contact says nothing about it.
    report_wanted.reset();
    loop {
        match select(connection.next(), report_wanted.wait()).await {
            Either::First(GattConnectionEvent::Disconnected { .. }) => break,
            Either::First(GattConnectionEvent::Gatt { event }) => {
                let was_subscribed = subscribed;
                handle(link, service, event).await;
                subscribed = service.report.should_notify(connection);
                if subscribed && !was_subscribed && link.begin_check_in().is_ok() {
                    notify_message(link, service, connection).await;
                }
            }
            Either::First(_) => {}
            Either::Second(()) => {
                if subscribed && link.begin_report().is_ok() {
                    notify_message(link, service, connection).await;
                }
            }
        }
    }
    link.disconnected();
}

/// One GATT event: a write to Flag Set or Control goes to the link, and anything else to
/// the attribute server, which answers reads and subscriptions.
async fn handle<P: PacketPool>(link: &mut Link<'_>, service: &Gatt, event: GattEvent<'_, '_, P>) {
    let GattEvent::Write(write) = event else {
        if let Ok(reply) = event.accept() {
            reply.send().await;
        }
        return;
    };
    let handle = write.handle();
    let outcome = if handle == service.flag_set.handle {
        write
            .with_data(|offset, data| {
                if offset == 0 {
                    link.flag_set_chunk(data)
                } else {
                    Err(Refusal::Invalid)
                }
            })
            .map(Some)
    } else if handle == service.control.handle {
        write
            .with_data(|offset, data| {
                if offset == 0 {
                    link.control(data)
                } else {
                    Err(Refusal::Invalid)
                }
            })
            .map(|()| None)
    } else {
        if let Ok(reply) = write.accept() {
            reply.send().await;
        }
        return;
    };
    match outcome {
        Err(refusal) => {
            if let Ok(reply) = write.reject(att_error(refusal)) {
                reply.send().await;
            }
        }
        Ok(chunk) => {
            if let Ok(reply) = write.accept_unprocessed() {
                reply.send().await;
            }
            if chunk == Some(Chunk::Whole) {
                // The core's refusal goes in the device's next report, and no ATT error
                // answers it: the gateway has delivered what it was given.
                let _ = link.check_set();
            }
        }
    }
}

/// Notifies the message begun, in chunks of the connection's ATT payload.
async fn notify_message<P: PacketPool>(
    link: &mut Link<'_>,
    service: &Gatt,
    connection: &GattConnection<'_, '_, P>,
) {
    let payload = usize::from(connection.raw().att_mtu())
        .saturating_sub(3)
        .min(CHUNK_MAX);
    let mut chunk = [0u8; CHUNK_MAX];
    while let Some(len) = link.next_chunk(payload.saturating_sub(1), &mut chunk) {
        // A chunk that does not go ends the message: the gateway reads Delivered or
        // Refused for none, and the report stays pending.
        if service
            .report
            .notify_raw(connection, &chunk[..len], false)
            .await
            .is_err()
        {
            break;
        }
    }
}
