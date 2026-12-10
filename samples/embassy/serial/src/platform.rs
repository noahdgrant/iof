//! The agent's platform on the STM32L476 Discovery kit, filled in in Rust
//! (design/rust-bindings.md, Embassy sample).

use core::cell::{RefCell, UnsafeCell};
use core::mem::MaybeUninit;
use core::sync::atomic::{AtomicBool, Ordering};

use cortex_m::peripheral::SCB;
use cortex_m::peripheral::scb::VectActive;
use embassy_embedded_hal::adapter::BlockingAsync;
use embassy_stm32::flash::{Blocking, Flash};
use embassy_stm32::pac;
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use iof_agent::{Parts, Platform, RETAINED_WORDS, StoreError};
use p256::ecdsa::signature::hazmat::PrehashVerifier;
use p256::ecdsa::{Signature, VerifyingKey};
use sequential_storage::cache::{Cache, Uncached};
use sequential_storage::map::{MapConfig, MapStorage};
use sha2::{Digest, Sha256};

/// The store's flash: the last 64 KB of the chip's 1 MB, which memory.x keeps from the
/// firmware, as offsets from the start of flash.
const STORE: core::ops::Range<u32> = 0x000f_0000..0x0010_0000;
/// The largest record the store takes. A flag set's pieces, IOF_SET_PIECE_SIZE in
/// .cargo/config.toml, must fit it.
const RECORD_MAX: usize = 256;

type Store = MapStorage<
    u32,
    BlockingAsync<Flash<'static, Blocking>>,
    Cache<Uncached, Uncached, Uncached, u32>,
>;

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

pub struct DiscoPlatform {
    store: Mutex<CriticalSectionRawMutex, RefCell<Store>>,
    crashed: AtomicBool,
    /// The critical section the agent's lock holds, restored when it unlocks.
    held: UnsafeCell<Option<critical_section::RestoreState>>,
}

// SAFETY: `held` is touched only by whoever holds the agent's lock, inside the critical
// section it took; the store is behind a critical-section mutex.
unsafe impl Sync for DiscoPlatform {}

impl DiscoPlatform {
    /// The platform over the chip's flash. Reads the reset cause, so call it before
    /// anything clears the reset flags.
    pub fn new(flash: Flash<'static, Blocking>) -> Self {
        let csr = pac::RCC.csr().read();
        // SAFETY: the fatal mark may be anything after a power-up; it is read as a word.
        let fatal = unsafe {
            (&raw const RETAINED)
                .cast::<u32>()
                .add(RETAINED_WORDS)
                .read_volatile()
        };
        DiscoPlatform {
            store: Mutex::new(RefCell::new(MapStorage::new(
                BlockingAsync::new(flash),
                const { MapConfig::new(STORE) },
                Cache::new_uncached(),
            ))),
            // A watchdog reset or a fatal error is a crash; a power-up, the reset pin and
            // a software reset are not.
            crashed: AtomicBool::new(csr.iwdgrstf() || csr.wwdgrstf() || fatal == FATAL),
            held: UnsafeCell::new(None),
        }
    }

    fn with_store<R>(&self, f: impl FnOnce(&mut Store, &mut [u8]) -> R) -> R {
        let mut buffer = [0u8; RECORD_MAX + 16];
        self.store
            .lock(|store| f(&mut store.borrow_mut(), &mut buffer))
    }
}

impl Platform for DiscoPlatform {
    fn store_read(&self, id: u32, buf: &mut [u8]) -> Result<usize, StoreError> {
        self.with_store(|store, buffer| {
            let item = embassy_futures::block_on(store.fetch_item::<Option<&[u8]>>(buffer, &id));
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
            embassy_futures::block_on(store.store_item(buffer, &id, &Some(data)))
                .map_err(|_| StoreError::Failed)
        })
    }

    fn store_delete(&self, id: u32) -> Result<(), StoreError> {
        self.with_store(|store, buffer| {
            embassy_futures::block_on(store.store_item(buffer, &id, &None::<&[u8]>))
                .map_err(|_| StoreError::Failed)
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
        pac::RCC.csr().modify(|w| w.set_rmvf(true));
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

    fn lock(&self) {
        // SAFETY: released in unlock, which the core calls after each lock.
        let state = unsafe { critical_section::acquire() };
        // SAFETY: inside the critical section, so no one else touches `held`.
        unsafe { *self.held.get() = Some(state) };
    }

    fn unlock(&self) {
        // SAFETY: the critical section lock took is still held.
        if let Some(state) = unsafe { (*self.held.get()).take() } {
            // SAFETY: the state lock's acquire returned.
            unsafe { critical_section::release(state) };
        }
    }

    fn in_interrupt(&self) -> bool {
        SCB::vect_active() != VectActive::ThreadMode
    }
}
