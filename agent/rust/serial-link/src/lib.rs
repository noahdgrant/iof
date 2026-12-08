//! The serial example's agent transport for Rust firmware (docs/custom-protocol.md;
//! IOF-146, IOF-156). It carries flag sets and reports in the frames
//! connectors/serial-example/README.md defines, with the C framing every platform's
//! transport uses, and calls the core as the C transports do.
//!
//! It knows no chip and no executor: the firmware hands it each byte received, writes
//! out the frame [`Link::poll`] returns, and says when a report goes (IOF-101). It does
//! not call [`iof_agent::tick`], which the firmware calls with the link up or down.
#![no_std]

use core::ffi::CStr;
use core::marker::PhantomData;

use iof_agent::Error;

#[allow(non_camel_case_types, non_upper_case_globals, dead_code)]
mod bindings;

/// Device to connector, and connector to device.
const HELLO: u8 = 0x01;
const CHECKIN: u8 = 0x02;
const REPORT: u8 = 0x03;
const ACK: u8 = 0x81;
const SET: u8 = 0x82;

/// The bytes of a frame with a payload of `payload` bytes, before escaping: the size of
/// [`Buffers::receive`] for that payload.
pub const fn frame_len(payload: usize) -> usize {
    bindings::IOF_FRAME_OVERHEAD as usize + payload
}

/// The most bytes such a frame takes on the wire.
pub const fn encoded_len_max(payload: usize) -> usize {
    1 + 2 * frame_len(payload)
}

/// What the firmware sets; IoF has no default for any of them.
#[derive(Clone, Copy)]
pub struct Settings<'a> {
    /// The device ID the firmware gives the agent; the HELLO frame names it.
    pub device_id: &'a CStr,
    /// A check-in with nothing to report goes this often: the longest a flag change
    /// waits to reach the device. Above 0.
    pub checkin_period_s: u32,
    /// How long to wait for the connector's ACK of a frame before the device sends the
    /// next. Above 0.
    pub ack_timeout_ms: u32,
}

/// The memory the link works in, whose sizes the firmware decides.
pub struct Buffers<'a> {
    /// A frame being received: [`frame_len`] of the largest flag set.
    pub receive: &'a mut [u8],
    /// The report, and so the largest one sent. It holds the device ID too.
    pub report: &'a mut [u8],
    /// The frame being sent: [`encoded_len_max`] of the report's size.
    pub transmit: &'a mut [u8],
}

/// Why [`Link::report_send`] sends nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendError {
    /// The last report waits to be sent or ACKed.
    Busy,
    /// The core gave no report, such as [`Error::NoReport`] when none waits.
    Agent(Error),
}

/// The report taken and not yet answered.
#[derive(Clone, Copy)]
struct Held {
    len: usize,
    sequence: u32,
}

/// The frame that waits for its ACK.
#[derive(Clone, Copy)]
struct Awaited {
    kind: u8,
    sent_ms: u64,
}

/// The device's end of the link. There is one per firmware, as there is one agent.
pub struct Link<'a> {
    settings: Settings<'a>,
    /// Points into the receive buffer, which the link borrows for as long as it lives.
    decoder: bindings::iof_frame_decoder,
    _receive: PhantomData<&'a mut [u8]>,
    report: &'a mut [u8],
    transmit: &'a mut [u8],
    held: Option<Held>,
    awaited: Option<Awaited>,
    number: u8,
    sent_ms: u64,
    hello_needed: bool,
}

impl<'a> Link<'a> {
    /// The link, whose next [`poll`](Self::poll) sends HELLO. Make it once the agent has
    /// started. [`Error::Config`] for a zero setting, an empty device ID, or a buffer too
    /// small for what it holds.
    pub fn new(settings: Settings<'a>, buffers: Buffers<'a>) -> Result<Self, Error> {
        let id = settings.device_id.to_bytes();
        if id.is_empty()
            || id.len() > buffers.report.len()
            || settings.checkin_period_s == 0
            || settings.ack_timeout_ms == 0
            || buffers.receive.len() < frame_len(0)
            || buffers.transmit.len() < encoded_len_max(buffers.report.len())
        {
            return Err(Error::Config);
        }
        let mut decoder = core::mem::MaybeUninit::zeroed();
        // SAFETY: the decoder is plain C data, which all zeroes is a value of, and init
        // keeps a pointer to the receive buffer, which the link borrows for 'a and does
        // not otherwise touch.
        let decoder = unsafe {
            bindings::iof_frame_decoder_init(
                decoder.as_mut_ptr(),
                buffers.receive.as_mut_ptr(),
                buffers.receive.len(),
            );
            decoder.assume_init()
        };
        Ok(Link {
            settings,
            decoder,
            _receive: PhantomData,
            report: buffers.report,
            transmit: buffers.transmit,
            held: None,
            awaited: None,
            number: 0,
            sent_ms: 0,
            hello_needed: true,
        })
    }

    /// A byte arrived. One that ends a SET frame gives the set to the core, which checks
    /// its signature before this returns; one that ends the awaited ACK is server
    /// contact.
    pub fn receive(&mut self, byte: u8) {
        // SAFETY: the decoder was initialised, and its buffer is still borrowed.
        let result = unsafe { bindings::iof_frame_push(&mut self.decoder, byte) };
        if result != bindings::IOF_FRAME_READY {
            return;
        }
        match self.decoder.type_ {
            SET => {
                // SAFETY: a ready frame's payload is `len` bytes of the receive buffer,
                // unchanged until the next push.
                let set = unsafe {
                    core::slice::from_raw_parts(self.decoder.payload, self.decoder.len.into())
                };
                // The core reports a set it refuses. One it could not store is dropped:
                // the next check-in offers it again.
                let _ = iof_agent::receive(set);
            }
            ACK if self.decoder.number == self.number => {
                let Some(awaited) = self.awaited.take() else {
                    return;
                };
                match awaited.kind {
                    HELLO => self.hello_needed = false,
                    REPORT => {
                        if let Some(held) = self.held.take() {
                            iof_agent::report_delivered(held.sequence);
                        }
                    }
                    _ => {}
                }
                iof_agent::contact();
            }
            _ => {}
        }
    }

    /// The next frame to write out, when one is due: HELLO, then a report that is
    /// waiting, else a CHECKIN each period. `now_ms` counts up from any start. Call it
    /// often, and after bytes are received.
    pub fn poll(&mut self, now_ms: u64) -> Option<&[u8]> {
        if let Some(awaited) = self.awaited {
            if now_ms - awaited.sent_ms < self.settings.ack_timeout_ms.into() {
                return None;
            }
            // No ACK. The report stays pending in the core for the firmware's next
            // call, and the connector may have restarted and forgotten the device.
            if awaited.kind == REPORT {
                self.held = None;
            }
            self.awaited = None;
            self.hello_needed = true;
        }
        let (kind, payload) = if self.hello_needed {
            (HELLO, self.settings.device_id.to_bytes())
        } else if let Some(held) = self.held {
            (REPORT, &self.report[..held.len])
        } else if now_ms - self.sent_ms >= u64::from(self.settings.checkin_period_s) * 1000 {
            (CHECKIN, &[][..])
        } else {
            return None;
        };
        self.number = self.number.wrapping_add(1);
        // SAFETY: the payload and the transmit buffer are distinct, and each is as long
        // as given. It fits: no payload is longer than the report buffer.
        let len = unsafe {
            bindings::iof_frame_encode(
                kind,
                self.number,
                payload.as_ptr(),
                payload.len(),
                self.transmit.as_mut_ptr(),
                self.transmit.len(),
            )
        };
        self.awaited = Some(Awaited {
            kind,
            sent_ms: now_ms,
        });
        self.sent_ms = now_ms;
        Some(&self.transmit[..len])
    }

    /// Takes the pending report, for a later poll to send as a REPORT frame, delivered
    /// when the connector ACKs it. The firmware calls it when its own policy says; a
    /// report whose ACK does not come stays pending for the next call.
    pub fn report_send(&mut self) -> Result<(), SendError> {
        if self.held.is_some() {
            return Err(SendError::Busy);
        }
        let report = iof_agent::take_report(self.report).map_err(SendError::Agent)?;
        self.held = Some(Held {
            len: report.len,
            sequence: report.sequence,
        });
        Ok(())
    }
}
