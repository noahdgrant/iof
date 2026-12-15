//! The agent's platform on the nRF52833, filled in in Rust (design/rust-bindings.md,
//! Embassy sample): a store in flash whose writes the radio schedules, the reset reason as
//! the crash test, and RAM a reset keeps for the read marks.

use core::cell::{RefCell, UnsafeCell};
use core::future::Future;
use core::mem::MaybeUninit;
use core::pin::pin;
use core::sync::atomic::{AtomicBool, Ordering};
use core::task::Poll;

use cortex_m::peripheral::SCB;
use cortex_m::peripheral::scb::VectActive;
use embassy_futures::poll_once;
use embassy_nrf::pac;
use iof_agent::{Parts, Platform, RETAINED_WORDS, StoreError};
use nrf_mpsl::Flash;
use p256::ecdsa::signature::hazmat::PrehashVerifier;
use p256::ecdsa::{Signature, VerifyingKey};
use sequential_storage::cache::{Cache, Uncached};
use sequential_storage::map::{MapConfig, MapStorage};
use sha2::{Digest, Sha256};

/// The store's flash: the last 32 KB of the chip's 512 KB, which memory.x keeps from the
/// firmware, as offsets from the start of flash.
const STORE: core::ops::Range<u32> = 0x0007_8000..0x0008_0000;
/// The largest record the store takes. A flag set's pieces, IOF_SET_PIECE_SIZE in
/// .cargo/config.toml, must fit it.
const RECORD_MAX: usize = 256;

type Store = MapStorage<u32, Flash<'static>, Cache<Uncached, Uncached, Uncached, u32>>;

/// Memory that keeps its contents across a reset, which cortex-m-rt leaves as it was:
/// the agent's read marks, then the fatal mark the panic and HardFault handlers leave.
#[unsafe(link_section = ".uninit.iof")]
static mut RETAINED: MaybeUninit<[u32; RETAINED_WORDS + 1]> = MaybeUninit::uninit();
/// The fatal mark's value; any other means no fatal error.
const FATAL: u32 = 0xfa7a_1e44;

/// Leaves the fatal mark, which the next start's crash test reads, and resets.
pub fn reset_after_fatal_error() -> ! {
    // SAFETY: a fatal error ends the program; nothing else writes the word meanwhile.
    unsafe {
        let words = (&raw mut RETAINED).cast::<u32>();
        words.add(RETAINED_WORDS).write_volatile(FATAL);
    }
    SCB::sys_reset()
}

/// The agent's share of retained memory. Call once.
pub fn retained() -> &'static mut [MaybeUninit<u32>] {
    // SAFETY: called once, so this is the only reference to the agent's words; the
    // fatal mark after them is touched only through raw pointers.
    unsafe {
        let words = (&raw mut RETAINED).cast::<MaybeUninit<u32>>();
        core::slice::from_raw_parts_mut(words, RETAINED_WORDS)
    }
}

/// Runs a flash operation to its end, which the radio schedules in the gaps between its
/// events, without leaving the call. The executor does not run while it waits, so it does
/// the work the radio's low-priority task would: that task is one of the executor's.
fn finish<F: Future>(operation: F) -> F::Output {
    let mut operation = pin!(operation);
    loop {
        if let Poll::Ready(output) = poll_once(operation.as_mut()) {
            return output;
        }
        // SAFETY: no other code runs the radio's low-priority work while this call holds
        // the only thread that does.
        unsafe { nrf_mpsl::raw::mpsl_low_priority_process() };
    }
}

pub struct BoardPlatform {
    store: RefCell<Store>,
    crashed: AtomicBool,
    /// Whether a call of the agent is under way.
    held: UnsafeCell<bool>,
}

// SAFETY: the agent is called only from tasks of one executor, none of which gives up the
// thread inside a call, so no two calls overlap, and `store` and `held` are touched only
// inside one. The agent is never called from an interrupt (in_interrupt).
unsafe impl Sync for BoardPlatform {}

impl BoardPlatform {
    /// The platform over the chip's flash. Reads the reset reason, so call it before
    /// anything clears it.
    pub fn new(flash: Flash<'static>) -> Self {
        let reason = pac::POWER.resetreas().read();
        // The reason stays until it is cleared, so a reset that nothing handled reads again.
        pac::POWER.resetreas().write_value(reason);
        // SAFETY: the fatal mark may be anything after a power-up; it is read as a word.
        let fatal = unsafe {
            (&raw const RETAINED)
                .cast::<u32>()
                .add(RETAINED_WORDS)
                .read_volatile()
        };
        BoardPlatform {
            store: RefCell::new(MapStorage::new(
                flash,
                const { MapConfig::new(STORE) },
                Cache::new_uncached(),
            )),
            // A watchdog reset, a lock-up and a fatal error are crashes; a power-up, the
            // reset pin, the system off wake-up and a software reset are not.
            crashed: AtomicBool::new(reason.dog() || reason.lockup() || fatal == FATAL),
            held: UnsafeCell::new(false),
        }
    }

    fn with_store<R>(&self, f: impl FnOnce(&mut Store, &mut [u8]) -> R) -> R {
        let mut buffer = [0u8; RECORD_MAX + 16];
        f(&mut self.store.borrow_mut(), &mut buffer)
    }
}

impl Platform for BoardPlatform {
    fn store_read(&self, id: u32, buf: &mut [u8]) -> Result<usize, StoreError> {
        self.with_store(|store, buffer| {
            let item = finish(store.fetch_item::<Option<&[u8]>>(buffer, &id));
            match item {
                // A deleted record is stored as None, as the chip's flash can't clear an item.
                Ok(None | Some(None)) => Err(StoreError::NotFound),
                Ok(Some(Some(record))) => {
                    let into = buf.get_mut(..record.len()).ok_or(StoreError::Failed)?;
                    into.copy_from_slice(record);
                    Ok(record.len())
                }
                Err(_) => Err(StoreError::Failed),
            }
        })
    }

    fn store_write(&self, id: u32, data: &[u8]) -> Result<(), StoreError> {
        self.with_store(|store, buffer| {
            finish(store.store_item(buffer, &id, &Some(data))).map_err(|_| StoreError::Failed)
        })
    }

    fn store_delete(&self, id: u32) -> Result<(), StoreError> {
        self.with_store(|store, buffer| {
            finish(store.store_item(buffer, &id, &None::<&[u8]>)).map_err(|_| StoreError::Failed)
        })
    }

    fn store_record_max(&self) -> usize {
        RECORD_MAX
    }

    fn verify_p256(&self, key: &[u8; 65], parts: Parts<'_>, signature: &[u8; 64]) -> bool {
        let mut hash = Sha256::new();
        parts.for_each(|part| hash.update(part));
        let (Ok(key), Ok(signature)) = (
            VerifyingKey::from_sec1_bytes(key),
            Signature::from_slice(signature),
        ) else {
            return false;
        };
        key.verify_prehash(&hash.finalize(), &signature).is_ok()
    }

    fn reset_was_crash(&self) -> bool {
        self.crashed.load(Ordering::Relaxed)
    }

    fn reset_handled(&self) {
        // SAFETY: only a fatal error, which ends the program, writes the mark otherwise.
        unsafe {
            (&raw mut RETAINED)
                .cast::<u32>()
                .add(RETAINED_WORDS)
                .write_volatile(0)
        };
        self.crashed.store(false, Ordering::Relaxed);
    }

    fn uptime_s(&self) -> u32 {
        embassy_time::Instant::now().as_secs() as u32
    }

    // A critical section would hold off the radio's interrupts, and a flash write waits
    // for them, so the lock only says that a call is under way. No two overlap (above).
    fn lock(&self) {
        // SAFETY: see `Sync` above.
        unsafe { *self.held.get() = true };
    }

    fn unlock(&self) {
        // SAFETY: see `Sync` above.
        unsafe { *self.held.get() = false };
    }

    fn in_interrupt(&self) -> bool {
        SCB::vect_active() != VectActive::ThreadMode
    }
}
