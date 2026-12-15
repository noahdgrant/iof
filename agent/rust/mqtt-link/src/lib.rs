//! The agent's MQTT transport for Rust firmware (design/transports.md, "MQTT in Rust";
//! IOF-328): the shared rules of every MQTT transport (iof/mqtt_link.h), which keep the
//! topics of the MQTT connector (connectors/mqtt/README.md, "The topics") and call the
//! core.
//!
//! It knows no client and no executor, so it runs no network code. The firmware:
//! - subscribes its client, at QoS 1, to [`Link::flag_set_topic`] and
//!   [`Link::refusal_topic`] on every connection, before it checks in;
//! - passes what arrives on them to [`Link::receive`];
//! - publishes each [`Message`] that [`Link::check_in`] or [`Link::report_send`] hands it,
//!   at QoS 1 and not retained, when its own policy says (IOF-101);
//! - calls [`Link::published`] on the PUBACK of the latest message it published, and of no
//!   other: the PUBACK of an empty check-in that comes after a later report was published
//!   would deliver that report unacknowledged;
//! - calls [`Link::gave_up`] for a publish it gives up: one its client refused, one lost
//!   with its connection, or an MQTT 5 PUBACK of 0x80 or more.
//!
//! It calls no [`iof_agent::tick`], which the firmware calls with the link up or down.
//!
//! A setting with no default left unset fails the build:
//!
//! ```compile_fail,E0063
//! let settings = iof_mqtt_link::Settings { device_id: c"dev-1" };
//! ```
//!
//! ```compile_fail,E0063
//! let settings = iof_mqtt_link::Settings { root: c"iof" };
//! ```
#![no_std]

use core::ffi::{CStr, c_char, c_int, c_void};
use core::marker::PhantomData;
use core::mem::MaybeUninit;

use iof_agent::Error;

#[allow(non_camel_case_types, non_upper_case_globals, dead_code)]
mod bindings;

/// The bytes of [`Buffers::topics`] a root of `root_len` bytes and a device ID of
/// `device_id_len` bytes need.
pub const fn topics_len(root_len: usize, device_id_len: usize) -> usize {
    // IOF_MQTT_LINK_TOPICS_SIZE, a macro bindgen leaves out; a test holds the link's
    // own check to it.
    3 * (root_len + device_id_len) + 32
}

/// What the firmware sets; IoF has no default for either.
#[derive(Clone, Copy)]
pub struct Settings<'a> {
    /// The topic levels every topic is under, such as `iof`: one or more levels, none
    /// empty, with no `+` or `#`.
    pub root: &'a CStr,
    /// The device ID the firmware gives the agent: one topic level, so no `/`, `+` or
    /// `#`, and neither empty nor `.` or `..`.
    pub device_id: &'a CStr,
}

/// The memory the link works in, whose sizes the firmware decides.
pub struct Buffers<'a> {
    /// Where a report is taken to be sent: the largest one sent.
    pub report: &'a mut [u8],
    /// Where the three topics are written: at least [`topics_len`] bytes.
    pub topics: &'a mut [u8],
}

/// A message for the firmware to publish, at QoS 1 and not retained.
#[derive(Clone, Copy, Debug)]
pub struct Message<'a> {
    pub topic: &'a str,
    /// A report, or nothing for a check-in with nothing to report.
    pub payload: &'a [u8],
}

/// Why there is nothing to publish.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendError {
    /// The last report waits for [`Link::published`] or [`Link::gave_up`].
    Busy,
    /// The core gave no report, such as [`Error::NoReport`] when none waits.
    Agent(Error),
}

/// Why a message that arrived did nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReceiveError {
    /// The topic is not one of the agent's.
    Topic,
    /// The core refused the flag set, or could not store it: the next check-in's answer
    /// offers it again.
    Agent(Error),
}

/// What the C link handed to publish.
struct Outgoing {
    topic: *const c_char,
    payload: *const u8,
    len: usize,
}

/// The C link's publish: it keeps what it is handed, for the call that asked to return,
/// and the firmware publishes it.
unsafe extern "C" fn hand_over(
    ctx: *mut c_void,
    topic: *const c_char,
    payload: *const u8,
    len: usize,
) -> c_int {
    // SAFETY: Link::send points ctx at its Outgoing for the length of the call.
    let outgoing = unsafe { &mut *ctx.cast::<Option<Outgoing>>() };
    *outgoing = Some(Outgoing {
        topic,
        payload,
        len,
    });
    0
}

/// The device's end of the MQTT transport. There is one per firmware, as there is one
/// agent.
pub struct Link<'a> {
    /// Points into both buffers, which the link borrows for as long as it lives.
    raw: bindings::iof_mqtt_link,
    _buffers: PhantomData<&'a mut [u8]>,
}

impl<'a> Link<'a> {
    /// The link, which writes its topics into the topic buffer. [`Error::Config`] for a
    /// root or device ID that cannot be part of a topic, or a buffer too small.
    pub fn new(settings: Settings<'_>, buffers: Buffers<'a>) -> Result<Self, Error> {
        // MQTT topics are UTF-8, which the C link does not check.
        if settings.root.to_str().is_err() || settings.device_id.to_str().is_err() {
            return Err(Error::Config);
        }
        let config = bindings::iof_mqtt_link_config {
            publish: Some(hand_over),
            root: settings.root.as_ptr(),
            device_id: settings.device_id.as_ptr(),
            report_buf: buffers.report.as_mut_ptr(),
            report_cap: buffers.report.len(),
            topic_buf: buffers.topics.as_mut_ptr().cast(),
            topic_cap: buffers.topics.len(),
            // One caller at a time, as &mut self says.
            lock: None,
            unlock: None,
            deliver: None,
            ctx: core::ptr::null_mut(),
        };
        let mut raw = MaybeUninit::<bindings::iof_mqtt_link>::zeroed();
        // SAFETY: the link is plain C data, which all zeroes is a value of. Init reads
        // the root and device ID during the call only, and keeps the buffers, which the
        // link borrows for 'a and does not otherwise touch.
        let raw = unsafe {
            if bindings::iof_mqtt_link_init(raw.as_mut_ptr(), &config) != 0 {
                return Err(Error::Config);
            }
            raw.assume_init()
        };
        Ok(Link {
            raw,
            _buffers: PhantomData,
        })
    }

    /// The topic the connector publishes this device's flag sets on.
    pub fn flag_set_topic(&self) -> &str {
        // SAFETY: a link that started has its topics, in the buffer it borrows.
        unsafe { topic(bindings::iof_mqtt_link_flag_set_topic(&self.raw)) }
    }

    /// The topic the connector tells the device on that IoF refused its report.
    pub fn refusal_topic(&self) -> &str {
        // SAFETY: as for flag_set_topic.
        unsafe { topic(bindings::iof_mqtt_link_refusal_topic(&self.raw)) }
    }

    /// The client received a message. A flag set is server contact, and goes to the core,
    /// which checks its signature before this returns. A message on the refusal topic
    /// drops the report in flight, which stays pending to be sent again.
    pub fn receive(&mut self, topic: &str, payload: &[u8]) -> Result<(), ReceiveError> {
        // SAFETY: the link started, and reads `topic` and `payload` for their lengths
        // during the call only.
        let code = unsafe {
            bindings::iof_mqtt_link_receive(
                &mut self.raw,
                topic.as_ptr().cast(),
                topic.len(),
                payload.as_ptr(),
                payload.len(),
            )
        };
        match code {
            0 => Ok(()),
            bindings::IOF_MQTT_LINK_ERR_TOPIC => Err(ReceiveError::Topic),
            code => Err(ReceiveError::Agent(Error::from_code(code))),
        }
    }

    /// The pending report, as a check-in to publish. It is delivered by
    /// [`published`](Self::published). [`Error::NoReport`] when nothing waits, which
    /// sends nothing (IOF-19).
    pub fn report_send(&mut self) -> Result<Message<'_>, SendError> {
        self.send(bindings::iof_mqtt_link_report_send)
    }

    /// Like [`report_send`](Self::report_send), but with nothing to report the check-in
    /// is empty, which asks the connector for the device's flag set.
    pub fn check_in(&mut self) -> Result<Message<'_>, SendError> {
        self.send(bindings::iof_mqtt_link_check_in)
    }

    /// The broker acknowledged the latest message (PUBACK): the report it carried is
    /// delivered, and the acknowledgement is server contact.
    pub fn published(&mut self) {
        // SAFETY: the link started.
        unsafe { bindings::iof_mqtt_link_published(&mut self.raw) }
    }

    /// The firmware gave a publish up: the report stays pending to be sent again.
    pub fn gave_up(&mut self) {
        // SAFETY: the link started.
        unsafe { bindings::iof_mqtt_link_gave_up(&mut self.raw) }
    }

    fn send(
        &mut self,
        call: unsafe extern "C" fn(*mut bindings::iof_mqtt_link) -> c_int,
    ) -> Result<Message<'_>, SendError> {
        let mut outgoing: Option<Outgoing> = None;
        self.raw.config.ctx = (&raw mut outgoing).cast();
        // SAFETY: the link started, its buffers are still borrowed, and ctx points at
        // `outgoing`, which outlives the call; only a send publishes.
        let code = unsafe { call(&mut self.raw) };
        if code == bindings::IOF_ERR_BUSY {
            return Err(SendError::Busy);
        }
        // The link returns 0 only once it has handed a message over, since hand_over
        // takes every one.
        let (0, Some(outgoing)) = (code, outgoing) else {
            return Err(SendError::Agent(Error::from_code(code)));
        };
        // SAFETY: the topic is one of the link's, and the payload is `len` bytes of the
        // report buffer, or none. Both stay unchanged while the message borrows the link.
        unsafe {
            Ok(Message {
                topic: topic(outgoing.topic),
                payload: if outgoing.len == 0 {
                    &[]
                } else {
                    core::slice::from_raw_parts(outgoing.payload, outgoing.len)
                },
            })
        }
    }
}

/// # Safety
///
/// `topic` is a NUL-terminated topic of the link, which outlives `'a`.
unsafe fn topic<'a>(topic: *const c_char) -> &'a str {
    // SAFETY: the caller's promise. The link builds its topics from the root and device
    // ID, which are UTF-8, and ASCII.
    unsafe { core::str::from_utf8_unchecked(CStr::from_ptr(topic).to_bytes()) }
}
