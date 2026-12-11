//! A device for the tests, filled in in Rust as a firmware fills it: a record store in
//! memory that can cut the power at any write, retained memory that survives a restart,
//! a crash test the test sets, real P-256 signature checks and a clock the test moves.
//!
//! The core is one instance in C statics, so the tests in a file run one at a time,
//! each holding [`serial`]'s guard, and each starts its own device.
//!
//! The tests of iof-agent use it, and so do those of the packages built on the agent. The
//! firmware that builds the core in a test names the flags `fast-boot` and `new-radio`, as
//! the agent's workspace's `.cargo/config.toml` does, and its device is `dev-1`, the one
//! the shared vectors target.

use std::collections::BTreeMap;
use std::mem::MaybeUninit;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

use iof_agent::{Agent, App, Config, Flag, Key, Parts, Platform, Reason, StoreError};
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, VerifyingKey};

pub fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    let guard = SERIAL
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    EVENTS.lock().unwrap().clear();
    guard
}

/// What the agent told the firmware, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Changed(Flag, Reason),
    ReportReady,
    RestartPending(Flag, Reason),
}

static EVENTS: Mutex<Vec<Event>> = Mutex::new(Vec::new());

pub fn events() -> Vec<Event> {
    std::mem::take(&mut *EVENTS.lock().unwrap())
}

pub struct Firmware;

impl App for Firmware {
    fn flag_changed(flag: Flag, reason: Reason) {
        EVENTS.lock().unwrap().push(Event::Changed(flag, reason));
    }
    fn report_ready() {
        EVENTS.lock().unwrap().push(Event::ReportReady);
    }
    fn restart_pending(flag: Flag, reason: Reason) {
        EVENTS
            .lock()
            .unwrap()
            .push(Event::RestartPending(flag, reason));
    }
}

#[derive(Default)]
struct State {
    records: BTreeMap<u32, Vec<u8>>,
    crashed: bool,
    handled: usize,
    uptime_s: u32,
    /// Whether a call now runs in an interrupt.
    interrupt: bool,
    /// Writes and deletes left before the power is cut, when one is scheduled.
    writes_until_cut: Option<usize>,
    cut: bool,
}

pub struct TestPlatform {
    state: Mutex<State>,
}

impl TestPlatform {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// Counts a write towards a scheduled cut: true when this write is lost to it.
    fn reaches_cut(&self) -> bool {
        let mut state = self.state();
        if state.cut {
            return true;
        }
        match state.writes_until_cut {
            Some(0) => {
                state.cut = true;
                true
            }
            Some(left) => {
                state.writes_until_cut = Some(left - 1);
                false
            }
            None => false,
        }
    }
}

impl Platform for TestPlatform {
    fn store_read(&self, id: u32, buf: &mut [u8]) -> Result<usize, StoreError> {
        let state = self.state();
        if state.cut {
            return Err(StoreError::Failed);
        }
        let record = state.records.get(&id).ok_or(StoreError::NotFound)?;
        let into = buf.get_mut(..record.len()).ok_or(StoreError::Failed)?;
        into.copy_from_slice(record);
        Ok(record.len())
    }

    fn store_write(&self, id: u32, data: &[u8]) -> Result<(), StoreError> {
        if data.len() > self.store_record_max() || self.reaches_cut() {
            return Err(StoreError::Failed);
        }
        self.state().records.insert(id, data.to_vec());
        Ok(())
    }

    fn store_delete(&self, id: u32) -> Result<(), StoreError> {
        if self.reaches_cut() {
            return Err(StoreError::Failed);
        }
        self.state().records.remove(&id);
        Ok(())
    }

    fn store_record_max(&self) -> usize {
        128
    }

    fn verify_p256(&self, key: &[u8; 65], parts: Parts<'_>, signature: &[u8; 64]) -> bool {
        let message: Vec<u8> = parts.flatten().copied().collect();
        let (Ok(key), Ok(signature)) = (
            VerifyingKey::from_sec1_bytes(key),
            Signature::from_slice(signature),
        ) else {
            return false;
        };
        key.verify(&message, &signature).is_ok()
    }

    fn reset_was_crash(&self) -> bool {
        self.state().crashed
    }

    fn reset_handled(&self) {
        let mut state = self.state();
        state.crashed = false;
        state.handled += 1;
    }

    fn uptime_s(&self) -> u32 {
        self.state().uptime_s
    }

    // The tests call the agent from one thread at a time.
    fn lock(&self) {}
    fn unlock(&self) {}

    fn in_interrupt(&self) -> bool {
        self.state().interrupt
    }
}

/// The key the shared vectors are signed with, key 1.
fn keys() -> &'static [Key] {
    static KEYS: OnceLock<[Key; 1]> = OnceLock::new();
    KEYS.get_or_init(|| {
        let path = vectors("keys/key-1-public.hex");
        let point: [u8; 65] = hex(&std::fs::read_to_string(path).unwrap())
            .try_into()
            .unwrap();
        [Key::new(1, Box::leak(Box::new(point)))]
    })
}

/// A device with its store and its retained memory, which outlive each start.
pub struct Device {
    pub platform: &'static TestPlatform,
    retained: *mut MaybeUninit<u32>,
}

impl Default for Device {
    fn default() -> Self {
        Self::new()
    }
}

impl Device {
    pub fn new() -> Self {
        let retained = vec![MaybeUninit::uninit(); iof_agent::RETAINED_WORDS].into_boxed_slice();
        Device {
            platform: Box::leak(Box::new(TestPlatform {
                state: Mutex::new(State::default()),
            })),
            retained: Box::leak(retained).as_mut_ptr(),
        }
    }

    /// Starts the device, as after a restart: the store and retained memory are as the
    /// last boot left them.
    pub fn start(&self) -> Result<(), iof_agent::Error> {
        // SAFETY: the memory is leaked, so 'static, and the agent of the last boot is
        // never used again, as after a real restart.
        let retained: &'static mut [MaybeUninit<u32>] =
            unsafe { std::slice::from_raw_parts_mut(self.retained, iof_agent::RETAINED_WORDS) };
        let config = Config {
            device_id: c"dev-1",
            firmware_version: c"2.1.0-rc1",
            hardware_revision: c"rev-a",
            keys: keys(),
        };
        Box::leak(Box::new(Agent::new(self.platform, retained, config))).start()
    }

    /// The next start finds a crash, or a power loss when `crashed` is false.
    pub fn restart(&self, crashed: bool) -> Result<(), iof_agent::Error> {
        self.platform.state().crashed = crashed;
        self.start()
    }

    pub fn crashes_handled(&self) -> usize {
        self.platform.state().handled
    }

    /// Cuts the power at the write or delete after `writes` more succeed.
    pub fn cut_after(&self, writes: usize) {
        self.platform.state().writes_until_cut = Some(writes);
    }

    /// Every store call fails from now, until [`Device::power_back`].
    pub fn store_fails(&self) {
        self.platform.state().cut = true;
    }

    /// Whether a scheduled cut happened; the power is then back.
    pub fn power_back(&self) -> bool {
        let mut state = self.platform.state();
        state.writes_until_cut = None;
        std::mem::take(&mut state.cut)
    }

    /// Calls from now run in an interrupt, or in a task again.
    pub fn in_interrupt(&self, interrupt: bool) {
        self.platform.state().interrupt = interrupt;
    }

    pub fn advance(&self, seconds: u32) {
        self.platform.state().uptime_s += seconds;
    }
}

/// A signed flag set from protocol/vectors/signed-flag-set. Each targets dev-1.
pub fn vector(name: &str) -> Vec<u8> {
    let path = vectors(&format!("signed-flag-set/{name}.hex"));
    hex(&std::fs::read_to_string(path).unwrap())
}

/// The path of `name` under `protocol/vectors`, in the checkout the test runs in: Cargo
/// runs a test in its package's directory. The path is not compiled in, since a build
/// cache may hand one checkout the library that another one built.
fn vectors(name: &str) -> PathBuf {
    let package = std::env::current_dir()
        .unwrap_or_else(|error| panic!("cannot tell where the test runs: {error}"));
    package
        .ancestors()
        .map(|directory| directory.join("protocol/vectors"))
        .find(|vectors| vectors.is_dir())
        .unwrap_or_else(|| panic!("no protocol/vectors above {}", package.display()))
        .join(name)
}

fn hex(text: &str) -> Vec<u8> {
    let digits: String = text
        .lines()
        .filter(|line| !line.starts_with('#'))
        .flat_map(|line| line.split_whitespace())
        .collect();
    (0..digits.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&digits[i..i + 2], 16).unwrap())
        .collect()
}
