//! The agent's crash and power-cut test firmware, in Rust on Embassy, for the board of the
//! hardware tests (IOF-25, IOF-26, IOF-27; design/rust/v1.1.md, Embassy sample; design/rust/v1.3.md). It is
//! tests/board-crash in Rust, and scripts/test-board-crashes.sh drives it through the
//! same console and the same lines, so one script tests both.
//!
//! Each start prints "crash: start reset=<causes> flag-a=<state> flag-b=<state>": the
//! chip's reset cause, and each flag's state as the agent's report gives it (off, trial,
//! confirmed or reverted), so printing them reads no flag. It then takes a signed flag
//! set that puts flag-a and flag-b on trial, which changes nothing once it holds that
//! set, reads flag-a, starts the independent watchdog and feeds it, and prints
//! "crash: ready". Then each line read from the console is a command:
//!
//! - start: prints the start line again, for a console opened after the start;
//! - confirm: confirms flag-a;
//! - watchdog: stops feeding the watchdog;
//! - lockup: locks up the core, which this chip does not reset: the watchdog does;
//! - fatal: panics, whose handler leaves the fatal mark and restarts;
//! - power: waits, feeding the watchdog, for its power to be cut.
#![no_std]
#![no_main]

// The platform is the sample's, filled in in Rust: its store, retained memory, reset
// cause and signature check.
#[path = "../../../samples/embassy/serial/src/platform.rs"]
mod platform;

use core::fmt::{self, Write as _};

use cortex_m_rt::{ExceptionFrame, exception};
use embassy_executor::Spawner;
use embassy_futures::select::{Either, select};
use embassy_stm32::flash::Flash;
use embassy_stm32::usart::{self, BufferedUart};
use embassy_stm32::wdg::IndependentWatchdog;
use embassy_stm32::{bind_interrupts, pac, peripherals};
use embassy_time::Timer;
use embedded_io::Write as _;
use embedded_io_async::Read as _;
use iof_agent::{Agent, App, Config, Flag, Key, Reason, flags};
use static_cell::StaticCell;

use platform::DiscoPlatform;

bind_interrupts!(struct Irqs {
    USART2 => usart::BufferedInterruptHandler<peripherals::USART2>;
});

/// The watchdog's period, and how long the loop waits for a character between feeds.
const WATCHDOG_US: u32 = 1_000_000;
const POLL_MS: u64 = 10;
/// The longest line the console prints.
const LINE_MAX: usize = 160;

/// The shared test vectors' key 1 (protocol/vectors/keys), which signed FLAG_SET.
static KEY_1: [u8; 65] = [
    0x04, 0xe7, 0x0b, 0x71, 0xe4, 0x6e, 0xdd, 0x08, 0x00, 0x67, 0x8c, 0xc8, 0x40, 0xfb, 0xbc, 0x00,
    0xc8, 0xb6, 0x6a, 0x25, 0xc5, 0x75, 0x82, 0xb8, 0xb1, 0x89, 0x12, 0x53, 0x89, 0x2f, 0x9e, 0x67,
    0xfb, 0x59, 0x9c, 0x3e, 0xce, 0x49, 0xe5, 0x50, 0x0d, 0xcb, 0x55, 0xbd, 0x40, 0xa8, 0xad, 0x62,
    0x69, 0xa4, 0x13, 0x6e, 0xd9, 0xb9, 0x5f, 0x38, 0x1e, 0x81, 0xb3, 0x4a, 0xc7, 0x96, 0x98, 0x15,
    0xcd,
];
static KEYS: [Key; 1] = [Key::new(1, &KEY_1)];

/// COSE_Sign1 (ESP256, key ID 1, signed by key 1 of the shared vectors) holding the flag
/// set {0: [1, 0], 1: "d", 2: 1, 3: [{0: "flag-a"}, {0: "flag-b"}], 4: []}, for device
/// "d".
static FLAG_SET: [u8; 110] = [
    0xd2, 0x84, 0x46, 0xa2, 0x01, 0x28, 0x04, 0x41, 0x01, 0xa0, 0x58, 0x20, 0xa5, 0x00, 0x82, 0x01,
    0x00, 0x01, 0x61, 0x64, 0x02, 0x01, 0x03, 0x82, 0xa1, 0x00, 0x66, 0x66, 0x6c, 0x61, 0x67, 0x2d,
    0x61, 0xa1, 0x00, 0x66, 0x66, 0x6c, 0x61, 0x67, 0x2d, 0x62, 0x04, 0x80, 0x58, 0x40, 0x10, 0xfd,
    0xcc, 0x4f, 0x7d, 0x45, 0x69, 0x7f, 0x79, 0xad, 0x2e, 0x79, 0xa6, 0xfb, 0xd9, 0x74, 0x51, 0x82,
    0xce, 0xce, 0x1a, 0x0d, 0x61, 0xf7, 0x05, 0xea, 0x07, 0xb6, 0x59, 0x98, 0x55, 0x6f, 0xea, 0xb0,
    0x24, 0x68, 0xad, 0x58, 0x43, 0xd8, 0x88, 0xc1, 0xb6, 0xf2, 0x1b, 0x7f, 0xaa, 0x4a, 0x5e, 0x1f,
    0xd0, 0xb4, 0xd6, 0x18, 0xa3, 0xde, 0x4a, 0x58, 0x6a, 0x1e, 0xab, 0x94, 0x06, 0x64,
];

static PLATFORM: StaticCell<DiscoPlatform> = StaticCell::new();
static AGENT: StaticCell<Agent<DiscoPlatform>> = StaticCell::new();

struct Firmware;

impl App for Firmware {
    fn flag_changed(_: Flag, _: Reason) {}
    fn report_ready() {}
    // It declares no restart flag.
    fn restart_pending(_: Flag, _: Reason) {}
}

iof_agent::app!(Firmware);

/// Text built in place, for the start line.
struct Line {
    bytes: [u8; LINE_MAX],
    len: usize,
}

impl fmt::Write for Line {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len + text.len();
        self.bytes
            .get_mut(self.len..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

impl Line {
    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

/// The state names of protocol/iof.cddl, by value.
const STATE_NAMES: [&str; 4] = ["off", "trial", "confirmed", "reverted"];

/// A reader of the definite-length CBOR of a report, enough to find each flag's state.
struct Cbor<'a> {
    bytes: &'a [u8],
}

impl<'a> Cbor<'a> {
    /// The next item's major type and argument; None at the end, or for an indefinite
    /// length, which a report never has.
    fn head(&mut self) -> Option<(u8, u64)> {
        let (&first, rest) = self.bytes.split_first()?;
        let size = match first & 0x1f {
            24 => 1,
            25 => 2,
            26 => 4,
            27 => 8,
            0..=23 => 0,
            _ => return None,
        };
        let (number, rest) = rest.split_at_checked(size)?;
        self.bytes = rest;
        let argument = match size {
            0 => u64::from(first & 0x1f),
            _ => number.iter().fold(0, |sum, &b| (sum << 8) | u64::from(b)),
        };
        Some((first >> 5, argument))
    }

    /// Passes over one item.
    fn skip(&mut self) -> Option<()> {
        let (major, argument) = self.head()?;
        match major {
            0 | 1 | 7 => {}
            2 | 3 => {
                let (_, rest) = self
                    .bytes
                    .split_at_checked(usize::try_from(argument).ok()?)?;
                self.bytes = rest;
            }
            4 => (0..argument).try_for_each(|_| self.skip())?,
            5 => (0..argument * 2).try_for_each(|_| self.skip())?,
            6 => self.skip()?,
            _ => return None,
        }
        Some(())
    }

    /// The text of the next item.
    fn text(&mut self) -> Option<&'a [u8]> {
        let (major, length) = self.head()?;
        let (text, rest) = self.bytes.split_at_checked(usize::try_from(length).ok()?)?;
        self.bytes = rest;
        (major == 3).then_some(text)
    }

    /// The next item as a number.
    fn number(&mut self) -> Option<u64> {
        let (major, argument) = self.head()?;
        (major == 0).then_some(argument)
    }

    /// A flag's name and state from one state map: {0: name, 1: state, ...}.
    fn state(&mut self) -> Option<(&'a [u8], u64)> {
        let (major, pairs) = self.head()?;
        if major != 5 {
            return None;
        }
        let (mut name, mut state) = (None, None);
        for _ in 0..pairs {
            match self.number()? {
                0 => name = Some(self.text()?),
                1 => state = Some(self.number()?),
                _ => self.skip()?,
            }
        }
        Some((name?, state?))
    }
}

/// Each flag's state in the pending report, which is full until one is delivered, and
/// none is here; "none" for a flag the report does not give.
fn report_states() -> [&'static str; 2] {
    let mut states = ["none"; 2];
    let mut buffer = [0u8; 256];
    let Ok(report) = iof_agent::take_report(&mut buffer) else {
        return states;
    };
    let mut cbor = Cbor {
        bytes: &buffer[..report.len],
    };
    let _ = (|| {
        let (major, pairs) = cbor.head()?;
        if major != 5 {
            return None;
        }
        for _ in 0..pairs {
            if cbor.number()? != 5 {
                cbor.skip()?;
                continue;
            }
            let (major, count) = cbor.head()?;
            if major != 4 {
                return None;
            }
            for _ in 0..count {
                let (name, state) = cbor.state()?;
                let name = match name {
                    b"flag-a" => 0,
                    b"flag-b" => 1,
                    _ => continue,
                };
                states[name] = usize::try_from(state)
                    .ok()
                    .and_then(|state| STATE_NAMES.get(state))
                    .unwrap_or(&"unknown");
            }
        }
        Some(())
    })();
    states
}

/// The start line: the reset cause, read before the agent handles it, and each flag's
/// state once the agent has started.
fn start_line(reset: pac::rcc::regs::Csr) -> Line {
    let mut line = Line {
        bytes: [0; LINE_MAX],
        len: 0,
    };
    let causes = [
        (reset.borrstf(), "brownout"),
        (reset.pinrstf(), "pin"),
        (reset.sftrstf(), "software"),
        (reset.iwdgrstf() || reset.wwdgrstf(), "watchdog"),
    ];
    let _ = line.write_str("crash: start reset=");
    let mut separator = "";
    for (set, name) in causes {
        if set {
            let _ = write!(line, "{separator}{name}");
            separator = ",";
        }
    }
    if separator.is_empty() {
        let _ = line.write_str("none");
    }
    let [flag_a, flag_b] = report_states();
    let _ = write!(line, " flag-a={flag_a} flag-b={flag_b}");
    line
}

/// Masks faults, then raises one: the HardFault can't be taken, so the core locks up.
fn lock_up() {
    // SAFETY: the instructions touch no memory; the core ends up locked, as asked.
    unsafe { core::arch::asm!("cpsid f", "udf #0", options(nomem, nostack)) };
}

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    // The reset cause, read before the platform and the agent clear it.
    let reset = pac::RCC.csr().read();
    let p = embassy_stm32::init(Default::default());
    let platform = PLATFORM.init(DiscoPlatform::new(Flash::new_blocking(p.FLASH)));

    // The buffer holds the longest line, which the driver's blocking write needs: it spins
    // when a write is longer than the room in the buffer.
    let mut tx_buffer = [0u8; LINE_MAX + 2];
    let mut rx_buffer = [0u8; 64];
    // The ST-Link's serial port, which is the board's console.
    let Ok(console) = BufferedUart::new(
        p.USART2,
        p.PD6,
        p.PD5,
        &mut tx_buffer,
        &mut rx_buffer,
        Irqs,
        usart::Config::default(),
    ) else {
        loop {
            Timer::after_secs(1).await;
        }
    };
    let (mut tx, mut rx) = console.split();
    let mut say = |text: fmt::Arguments| {
        let mut line = Line {
            bytes: [0; LINE_MAX],
            len: 0,
        };
        let _ = line.write_fmt(text);
        let _ = tx.write_all(line.as_str().as_bytes());
        let _ = tx.write_all(b"\r\n");
        let _ = tx.flush();
    };

    let config = Config {
        device_id: c"d",
        firmware_version: c"1.0.0",
        hardware_revision: c"r1",
        keys: &KEYS,
    };
    let agent = AGENT.init(Agent::new(platform, platform::retained(), config));
    if agent.start().is_err() {
        say(format_args!("crash: the agent failed to start"));
        return;
    }
    let start = start_line(reset);
    say(format_args!("{}", start.as_str()));

    if iof_agent::receive(&FLAG_SET).is_err() {
        say(format_args!("crash: the agent did not take the flag set"));
        return;
    }
    say(format_args!(
        "crash: flag-a={}",
        if iof_agent::is_on(flags::FLAG_A) {
            "on"
        } else {
            "off"
        }
    ));
    let mut watchdog = IndependentWatchdog::new(p.IWDG, WATCHDOG_US);
    watchdog.unleash();
    say(format_args!("crash: ready"));

    let mut command = [0u8; 16];
    let mut length = 0;
    let mut feeding = true;
    loop {
        if feeding {
            watchdog.pet();
        }
        let mut byte = [0u8; 1];
        let Either::First(Ok(1)) = select(rx.read(&mut byte), Timer::after_millis(POLL_MS)).await
        else {
            continue;
        };
        if byte[0] != b'\r' && byte[0] != b'\n' {
            if length < command.len() {
                command[length] = byte[0];
                length += 1;
            }
            continue;
        }
        let name = core::str::from_utf8(&command[..length]).unwrap_or("");
        length = 0;
        match name {
            "start" => say(format_args!("{}", start.as_str())),
            "confirm" => {
                iof_agent::confirm(flags::FLAG_A);
                say(format_args!("crash: confirmed flag-a"));
            }
            "watchdog" => {
                say(format_args!("crash: no longer feeding the watchdog"));
                feeding = false;
            }
            "lockup" => {
                say(format_args!("crash: locking up"));
                lock_up();
            }
            "fatal" => {
                say(format_args!("crash: raising a fatal error"));
                panic!("a fatal error asked for");
            }
            "power" => say(format_args!("crash: waiting for the power cut")),
            "" => {}
            other => say(format_args!("crash: unknown command {other}")),
        }
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    platform::reset_after_fatal_error()
}

#[exception]
unsafe fn HardFault(_: &ExceptionFrame) -> ! {
    platform::reset_after_fatal_error()
}
