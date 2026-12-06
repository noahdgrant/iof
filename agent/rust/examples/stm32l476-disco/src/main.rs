//! The IoF agent in a Rust firmware on Embassy, on the STM32L476 Discovery kit
//! (design/rust/v1.1.md, Embassy example). It starts the agent, ticks it each second, and
//! lights the green LED while the flag `new-led` is on. Pushing the joystick's centre
//! panics, to try a crash. It has no transport, so it receives no flag set by itself.
#![no_std]
#![no_main]

mod platform;

use core::ffi::CStr;

use cortex_m_rt::{ExceptionFrame, exception};
use embassy_executor::Spawner;
use embassy_stm32::flash::Flash;
use embassy_stm32::gpio::{Input, Level, Output, Pull, Speed};
use embassy_stm32::wdg::IndependentWatchdog;
use embassy_time::Timer;
use iof_agent::{Agent, App, Config, Flag, Key, Reason, flags};
use static_cell::StaticCell;

use platform::DiscoPlatform;

/// The key flag sets are signed with: here the shared test vectors' key 1. A product
/// puts its own.
static KEY_1: [u8; 65] = [
    0x04, 0xe7, 0x0b, 0x71, 0xe4, 0x6e, 0xdd, 0x08, 0x00, 0x67, 0x8c, 0xc8, 0x40, 0xfb, 0xbc, 0x00,
    0xc8, 0xb6, 0x6a, 0x25, 0xc5, 0x75, 0x82, 0xb8, 0xb1, 0x89, 0x12, 0x53, 0x89, 0x2f, 0x9e, 0x67,
    0xfb, 0x59, 0x9c, 0x3e, 0xce, 0x49, 0xe5, 0x50, 0x0d, 0xcb, 0x55, 0xbd, 0x40, 0xa8, 0xad, 0x62,
    0x69, 0xa4, 0x13, 0x6e, 0xd9, 0xb9, 0x5f, 0x38, 0x1e, 0x81, 0xb3, 0x4a, 0xc7, 0x96, 0x98, 0x15,
    0xcd,
];
static KEYS: [Key; 1] = [Key::new(1, &KEY_1)];

const FIRMWARE_VERSION: &CStr =
    match CStr::from_bytes_with_nul(concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes()) {
        Ok(version) => version,
        Err(_) => panic!("the package version holds a NUL"),
    };

static PLATFORM: StaticCell<DiscoPlatform> = StaticCell::new();
static AGENT: StaticCell<Agent<DiscoPlatform>> = StaticCell::new();
static DEVICE_ID: StaticCell<[u8; 25]> = StaticCell::new();

struct Firmware;

impl App for Firmware {
    // The main loop reads the flag each second, so it needs no word of a change.
    fn flag_changed(_: Flag, _: Reason) {}
    // With no transport, nothing takes the report.
    fn report_ready() {}
    // It declares no restart flag.
    fn restart_pending(_: Flag, _: Reason) {}
}

iof_agent::app!(Firmware);

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    let p = embassy_stm32::init(Default::default());
    // The platform reads the reset cause first, before anything clears it.
    let platform = PLATFORM.init(DiscoPlatform::new(Flash::new_blocking(p.FLASH)));
    let mut watchdog = IndependentWatchdog::new(p.IWDG, 8_000_000);
    watchdog.unleash();

    // The device ID is the chip's unique ID, in hex.
    let device_id = DEVICE_ID.init([0; 25]);
    device_id[..24].copy_from_slice(embassy_stm32::uid::uid_hex_bytes());
    let config = Config {
        device_id: CStr::from_bytes_with_nul(device_id).unwrap(),
        firmware_version: FIRMWARE_VERSION,
        hardware_revision: c"stm32l476g-disco",
        keys: &KEYS,
    };
    let agent = AGENT.init(Agent::new(platform, platform::retained(), config));
    // On an error every flag stays off, which is safe; the firmware runs on.
    let _ = agent.start();

    let mut led = Output::new(p.PE8, Level::Low, Speed::Low);
    let joystick = Input::new(p.PA0, Pull::Down);
    loop {
        led.set_level(iof_agent::is_on(flags::NEW_LED).into());
        if joystick.is_high() {
            panic!("crash asked for");
        }
        iof_agent::tick();
        watchdog.pet();
        Timer::after_secs(1).await;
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
