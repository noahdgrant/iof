//! The IoF agent for Rust firmware: a safe API over the C agent core (design/rust-bindings.md).
//!
//! The firmware names its flags and the core's settings in its `.cargo/config.toml`
//! (see `iof-agent-sys`), implements [`Platform`] for its device and [`App`] for its
//! handlers, names its handlers with [`app!`], and starts the agent once at boot:
//!
//! ```ignore
//! iof_agent::app!(Firmware);
//! let agent = AGENT.init(Agent::new(&PLATFORM, retained, config));
//! agent.start()?;
//! if iof_agent::is_on(iof_agent::flags::NEW_FILTER) { /* the new behaviour */ }
//! ```
//!
//! The core is one instance, so the functions that read flags and that the transport
//! calls are free functions. Each is safe to call at any time and from any task: before
//! the agent starts, flags read off and the transport's calls fail with
//! [`Error::Config`] or do nothing, as in C.
#![no_std]

use core::ffi::{CStr, c_int, c_void};
use core::marker::PhantomData;
use core::mem::MaybeUninit;

pub use iof_agent_sys as sys;

/// A flag the firmware declared in `IOF_FLAGS`. The only values are the constants in
/// [`flags`], so a flag the firmware did not declare fails its build. With this
/// workspace's test flags, `fast-boot` and `new-radio`:
///
/// ```
/// # struct Firmware;
/// # impl iof_agent::App for Firmware {
/// #     fn flag_changed(_: iof_agent::Flag, _: iof_agent::Reason) {}
/// #     fn report_ready() {}
/// #     fn restart_pending(_: iof_agent::Flag, _: iof_agent::Reason) {}
/// # }
/// # iof_agent::app!(Firmware);
/// assert!(!iof_agent::is_on(iof_agent::flags::FAST_BOOT));
/// ```
///
/// ```compile_fail
/// # struct Firmware;
/// # impl iof_agent::App for Firmware {
/// #     fn flag_changed(_: iof_agent::Flag, _: iof_agent::Reason) {}
/// #     fn report_ready() {}
/// #     fn restart_pending(_: iof_agent::Flag, _: iof_agent::Reason) {}
/// # }
/// # iof_agent::app!(Firmware);
/// iof_agent::is_on(iof_agent::flags::FAST_BOTO);
/// ```
///
/// Nor can a flag be made from a number:
///
/// ```compile_fail
/// # struct Firmware;
/// # impl iof_agent::App for Firmware {
/// #     fn flag_changed(_: iof_agent::Flag, _: iof_agent::Reason) {}
/// #     fn report_ready() {}
/// #     fn restart_pending(_: iof_agent::Flag, _: iof_agent::Reason) {}
/// # }
/// # iof_agent::app!(Firmware);
/// iof_agent::is_on(iof_agent::Flag(0));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Flag(sys::iof_flag);

macro_rules! declare_flags {
    ($($id:ident = $index:expr),* $(,)?) => {
        /// The flags the firmware declared in `IOF_FLAGS`: `new-filter` is `NEW_FILTER`.
        pub mod flags {
            $(pub const $id: super::Flag = super::Flag($index);)*
        }
    };
}
sys::for_each_flag!(declare_flags);

/// The number of 32-bit words of retained memory the agent needs for the declared flags.
pub const RETAINED_WORDS: usize = sys::RETAINED_BYTES / 4;

/// Why a flag changed, or why a change waits for a restart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// A new flag set turned it on or off.
    Change,
    /// A flag set disabled it.
    Disable,
    /// The device reverted it.
    Revert,
}

/// Why a flag set was refused: the reasons of `protocol/iof.cddl`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Signature = 1,
    Device = 2,
    Older = 3,
    TooLarge = 4,
    Version = 5,
    Malformed = 6,
}

/// What a call into the agent can fail with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The agent has not started, or its configuration or platform is incomplete.
    Config,
    /// The store could not be read or written.
    Store,
    /// The flag set was refused.
    Refused(Refusal),
    /// No report is waiting.
    NoReport,
    /// The report does not fit the buffer.
    TooSmall,
    /// A code the core does not document; it would be a change to the core.
    Other(i32),
}

impl Error {
    /// The error a core call's code other than 0 stands for, for a transport that calls
    /// the core through C, as the MQTT one does.
    pub fn from_code(code: c_int) -> Error {
        match code {
            sys::IOF_ERR_CONFIG => Error::Config,
            sys::IOF_ERR_STORE => Error::Store,
            sys::IOF_ERR_NO_REPORT => Error::NoReport,
            sys::IOF_ERR_TOO_SMALL => Error::TooSmall,
            1 => Error::Refused(Refusal::Signature),
            2 => Error::Refused(Refusal::Device),
            3 => Error::Refused(Refusal::Older),
            4 => Error::Refused(Refusal::TooLarge),
            5 => Error::Refused(Refusal::Version),
            6 => Error::Refused(Refusal::Malformed),
            other => Error::Other(other),
        }
    }
}

fn result(code: c_int) -> Result<(), Error> {
    if code == 0 {
        Ok(())
    } else {
        Err(Error::from_code(code))
    }
}

/// Whether the flag is on. Off until the agent starts and a valid flag set turns it on.
pub fn is_on(flag: Flag) -> bool {
    // SAFETY: the core takes any flag, and reads before it starts as off.
    unsafe { sys::iof_flag_is_on(flag.0) }
}

/// The firmware's verdict that a flag on trial works. Ignored unless it is on trial.
pub fn confirm(flag: Flag) {
    // SAFETY: as for is_on.
    unsafe { sys::iof_flag_confirm(flag.0) }
}

/// The firmware's verdict that a flag on trial fails, which reverts it.
pub fn fail(flag: Flag) {
    // SAFETY: as for is_on.
    unsafe { sys::iof_flag_fail(flag.0) }
}

/// A whole flag set arrived. `Ok` when the device holds it, the same set included.
pub fn receive(message: &[u8]) -> Result<(), Error> {
    // SAFETY: the core reads `len` bytes at `message`, and keeps no pointer to them.
    result(unsafe { sys::iof_core_receive(message.as_ptr(), message.len()) })
}

/// Counts the powered-on time without contact; the platform calls it at intervals.
pub fn tick() {
    // SAFETY: no arguments; the core does nothing before it starts.
    unsafe { sys::iof_core_tick() }
}

/// The transport reached the server.
pub fn contact() {
    // SAFETY: as for tick.
    unsafe { sys::iof_core_contact() }
}

/// A report taken by [`take_report`]: its first `len` bytes of the buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Report {
    pub len: usize,
    pub sequence: u32,
}

/// Writes the pending report into `buf`. It stays pending until [`report_delivered`]
/// names its sequence number.
pub fn take_report(buf: &mut [u8]) -> Result<Report, Error> {
    let (mut len, mut sequence) = (0, 0);
    // SAFETY: the core writes at most `cap` bytes into `buf`, and one value to each of
    // the two locals.
    let code =
        unsafe { sys::iof_core_report_take(buf.as_mut_ptr(), buf.len(), &mut len, &mut sequence) };
    result(code).map(|()| Report { len, sequence })
}

/// The device server acknowledged the report with this sequence number.
pub fn report_delivered(sequence: u32) {
    // SAFETY: the core takes any number.
    unsafe { sys::iof_core_report_delivered(sequence) }
}

/// The value of one field the device reports, which the core keeps reading: its name
/// and its value are `'static`.
#[repr(transparent)]
#[derive(Clone, Copy)]
pub struct Field(sys::iof_field);

// SAFETY: a Field points only to 'static text that nothing writes.
unsafe impl Sync for Field {}

impl Field {
    pub const fn new(name: &'static CStr, value: &'static CStr) -> Self {
        Field(sys::iof_field {
            name: name.as_ptr(),
            value: value.as_ptr(),
        })
    }
}

/// Sets the values of the fields this device reports, replacing all of them; none for an
/// empty slice. IoF takes a value only for a field an operator has defined as reported by
/// devices. Call it after each start: the core keeps nothing of them across a restart,
/// and does not send the values last delivered again. Fails before the agent starts and
/// for a name given twice.
pub fn set_fields(fields: &'static [Field]) -> Result<(), Error> {
    // SAFETY: a Field is an iof_field, and the slice and its text are 'static, as the
    // core reads them until the next call.
    result(unsafe { sys::iof_set_fields(fields.as_ptr().cast(), fields.len()) })
}

/// Why a store call failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreError {
    /// The store has no record with the number. Only a read returns it, and only then.
    NotFound,
    /// Any other failure, such as a record longer than the buffer.
    Failed,
}

/// Everything the agent needs from the device (design/agent.md, Platform interface).
///
/// The core calls it from the firmware's tasks and, with `IOF_READ_MARKS_IN_FLASH`,
/// from interrupts, so each method takes `&self` and a platform with state keeps it
/// behind its own lock or a critical section.
pub trait Platform: Sync {
    /// Reads record `id` into `buf` and returns its length. A record longer than `buf`
    /// fails with [`StoreError::Failed`].
    fn store_read(&self, id: u32, buf: &mut [u8]) -> Result<usize, StoreError>;
    /// Writes record `id`. One write is atomic across a power cut.
    fn store_write(&self, id: u32, data: &[u8]) -> Result<(), StoreError>;
    /// Deletes record `id`.
    fn store_delete(&self, id: u32) -> Result<(), StoreError>;
    /// The largest record the store takes.
    fn store_record_max(&self) -> usize;
    /// Whether `signature`, r then s, is a valid ECDSA P-256 signature by `key`, an
    /// uncompressed point, over the parts joined in order.
    fn verify_p256(&self, key: &[u8; 65], parts: Parts<'_>, signature: &[u8; 64]) -> bool;
    /// Whether the last reset was a crash. The firmware decides what counts.
    fn reset_was_crash(&self) -> bool;
    /// Clears what `reset_was_crash` read; called once crash reverts are saved.
    fn reset_handled(&self);
    /// Seconds since start.
    fn uptime_s(&self) -> u32;
    /// Takes the lock that guards the agent's changes of state.
    fn lock(&self);
    /// Releases it.
    fn unlock(&self);
    /// Whether the caller runs in an interrupt.
    fn in_interrupt(&self) -> bool;
}

/// The parts of a signed message, in order, as [`Platform::verify_p256`] gets them.
#[derive(Clone)]
pub struct Parts<'a>(core::slice::Iter<'a, sys::iof_part>);

impl<'a> Iterator for Parts<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        self.0.next().map(|part| {
            if part.len == 0 {
                &[][..]
            } else {
                // SAFETY: the core gives each part as `len` readable bytes that outlive
                // the call.
                unsafe { core::slice::from_raw_parts(part.data, part.len) }
            }
        })
    }
}

/// A public key a flag set may be signed with: its key ID and its P-256 point.
#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct Key(sys::iof_key);

// SAFETY: a Key points only to a 'static, immutable point.
unsafe impl Sync for Key {}
unsafe impl Send for Key {}

impl Key {
    pub const fn new(id: u64, point: &'static [u8; 65]) -> Self {
        Key(sys::iof_key {
            id,
            point: point.as_ptr(),
        })
    }
}

/// Who the device is, which the core keeps while it runs.
pub struct Config {
    /// The device ID that a flag set must name.
    pub device_id: &'static CStr,
    /// The running firmware's version.
    pub firmware_version: &'static CStr,
    /// The device's hardware revision.
    pub hardware_revision: &'static CStr,
    /// The keys a flag set may be signed with: at least one.
    pub keys: &'static [Key],
}

/// The agent's configuration and platform, as the core keeps them. Put it in a static
/// cell and call [`Agent::start`] once at boot.
pub struct Agent<P: 'static> {
    platform: sys::iof_platform,
    config: sys::iof_config,
    _platform: PhantomData<&'static P>,
}

// SAFETY: an Agent holds pointers only to 'static data: the platform, which is Sync, the
// retained memory it was given exclusively, and the config's strings and keys.
unsafe impl<P: Platform> Send for Agent<P> {}

impl<P: Platform> Agent<P> {
    /// The agent for `platform`, whose read marks live in `retained`, which must keep its
    /// contents across a restart and hold at least [`RETAINED_WORDS`] words.
    pub fn new(
        platform: &'static P,
        retained: &'static mut [MaybeUninit<u32>],
        config: Config,
    ) -> Self {
        Agent {
            platform: sys::iof_platform {
                ctx: platform as *const P as *mut c_void,
                store_read: Some(store_read::<P>),
                store_write: Some(store_write::<P>),
                store_delete: Some(store_delete::<P>),
                store_record_max: platform.store_record_max(),
                verify_p256: Some(verify_p256::<P>),
                retained: retained.as_mut_ptr().cast(),
                retained_len: core::mem::size_of_val(retained),
                reset_was_crash: Some(reset_was_crash::<P>),
                reset_handled: Some(reset_handled::<P>),
                uptime_s: Some(uptime_s::<P>),
                lock: Some(lock::<P>),
                unlock: Some(unlock::<P>),
                in_interrupt: Some(in_interrupt::<P>),
            },
            config: sys::iof_config {
                platform: core::ptr::null(),
                device_id: config.device_id.as_ptr(),
                firmware_version: config.firmware_version.as_ptr(),
                hardware_revision: config.hardware_revision.as_ptr(),
                keys: config.keys.as_ptr().cast(),
                key_count: config.keys.len(),
            },
            _platform: PhantomData,
        }
    }

    /// Starts the agent (design/agent.md, Startup): loads the held set, reverts what a
    /// crash calls for and publishes the flags. On an error every flag stays off.
    pub fn start(&'static mut self) -> Result<(), Error> {
        self.config.platform = &self.platform;
        // SAFETY: the config, the platform and all they point to are 'static, as the
        // core keeps them while it runs.
        result(unsafe { sys::iof_init(&self.config) })
    }
}

/// The firmware's handlers, which the agent calls outside its lock, so they may call it.
/// Name the type that implements it with [`app!`]. Every handler is required:
///
/// ```compile_fail
/// struct Firmware;
/// impl iof_agent::App for Firmware {
///     fn flag_changed(_: iof_agent::Flag, _: iof_agent::Reason) {}
///     fn report_ready() {}
/// }
/// ```
pub trait App {
    /// A live flag turned on or off.
    fn flag_changed(flag: Flag, reason: Reason);
    /// Something new is waiting to be reported; the firmware decides when to take it.
    fn report_ready();
    /// A restart flag's change waits for a restart, which the firmware decides on.
    /// Required even with no restart flag, so none can be declared without it.
    fn restart_pending(flag: Flag, reason: Reason);
}

/// Names the firmware's [`App`]: `iof_agent::app!(Firmware);`, once in the firmware.
#[macro_export]
macro_rules! app {
    ($app:ty) => {
        #[unsafe(no_mangle)]
        extern "C" fn iof_app_flag_changed(
            flag: $crate::sys::iof_flag,
            reason: $crate::sys::iof_reason,
        ) {
            $crate::__private::flag_changed::<$app>(flag, reason)
        }
        #[unsafe(no_mangle)]
        extern "C" fn iof_app_report_ready() {
            <$app as $crate::App>::report_ready()
        }
        #[unsafe(no_mangle)]
        extern "C" fn iof_app_restart_pending(
            flag: $crate::sys::iof_flag,
            reason: $crate::sys::iof_reason,
        ) {
            $crate::__private::restart_pending::<$app>(flag, reason)
        }
    };
}

#[doc(hidden)]
pub mod __private {
    use super::{App, Flag, Reason, sys};

    fn reason(reason: sys::iof_reason) -> Reason {
        match reason {
            sys::IOF_REASON_DISABLE => Reason::Disable,
            sys::IOF_REASON_REVERT => Reason::Revert,
            _ => Reason::Change,
        }
    }

    pub fn flag_changed<A: App>(flag: sys::iof_flag, why: sys::iof_reason) {
        A::flag_changed(Flag(flag), reason(why))
    }

    pub fn restart_pending<A: App>(flag: sys::iof_flag, why: sys::iof_reason) {
        A::restart_pending(Flag(flag), reason(why))
    }
}

// The platform's functions as the core calls them. Each `ctx` is the `&'static P` that
// Agent::new stored.

fn platform<'a, P>(ctx: *mut c_void) -> &'a P {
    // SAFETY: ctx is the &'static P given to Agent::new.
    unsafe { &*(ctx as *const P) }
}

fn code(result: Result<(), StoreError>) -> c_int {
    match result {
        Ok(()) => 0,
        Err(StoreError::NotFound) => sys::IOF_ERR_NOT_FOUND,
        Err(StoreError::Failed) => -1,
    }
}

unsafe extern "C" fn store_read<P: Platform>(
    ctx: *mut c_void,
    id: u32,
    buf: *mut c_void,
    cap: usize,
    len: *mut usize,
) -> c_int {
    let buf: &mut [u8] = if cap == 0 {
        &mut []
    } else {
        // SAFETY: the core gives `cap` writable bytes at `buf`.
        unsafe { core::slice::from_raw_parts_mut(buf.cast(), cap) }
    };
    match platform::<P>(ctx).store_read(id, buf) {
        Ok(read) if read <= cap => {
            // SAFETY: the core gives a writable length.
            unsafe { *len = read };
            0
        }
        Ok(_) => -1,
        Err(error) => code(Err(error)),
    }
}

unsafe extern "C" fn store_write<P: Platform>(
    ctx: *mut c_void,
    id: u32,
    data: *const c_void,
    len: usize,
) -> c_int {
    let data: &[u8] = if len == 0 {
        &[]
    } else {
        // SAFETY: the core gives `len` readable bytes at `data`.
        unsafe { core::slice::from_raw_parts(data.cast(), len) }
    };
    code(platform::<P>(ctx).store_write(id, data))
}

unsafe extern "C" fn store_delete<P: Platform>(ctx: *mut c_void, id: u32) -> c_int {
    code(platform::<P>(ctx).store_delete(id))
}

unsafe extern "C" fn verify_p256<P: Platform>(
    ctx: *mut c_void,
    key: *const u8,
    parts: *const sys::iof_part,
    count: usize,
    signature: *const u8,
) -> c_int {
    // SAFETY: the core gives a 65-byte key, `count` parts and a 64-byte signature.
    let (key, signature, parts) = unsafe {
        (
            &*key.cast::<[u8; 65]>(),
            &*signature.cast::<[u8; 64]>(),
            if count == 0 {
                &[][..]
            } else {
                core::slice::from_raw_parts(parts, count)
            },
        )
    };
    if platform::<P>(ctx).verify_p256(key, Parts(parts.iter()), signature) {
        0
    } else {
        -1
    }
}

unsafe extern "C" fn reset_was_crash<P: Platform>(ctx: *mut c_void) -> bool {
    platform::<P>(ctx).reset_was_crash()
}

unsafe extern "C" fn reset_handled<P: Platform>(ctx: *mut c_void) {
    platform::<P>(ctx).reset_handled()
}

unsafe extern "C" fn uptime_s<P: Platform>(ctx: *mut c_void) -> u32 {
    platform::<P>(ctx).uptime_s()
}

unsafe extern "C" fn lock<P: Platform>(ctx: *mut c_void) {
    platform::<P>(ctx).lock()
}

unsafe extern "C" fn unlock<P: Platform>(ctx: *mut c_void) {
    platform::<P>(ctx).unlock()
}

unsafe extern "C" fn in_interrupt<P: Platform>(ctx: *mut c_void) -> bool {
    platform::<P>(ctx).in_interrupt()
}
