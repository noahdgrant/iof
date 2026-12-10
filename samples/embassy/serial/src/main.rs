//! The IoF agent in a Rust firmware on Embassy, on the STM32L476 Discovery kit
//! (design/rust-bindings.md, Embassy sample). It checks in with IoF over a serial link, on
//! USART2, the ST-Link's serial port, and lights the green LED while the flag `new-led` is
//! on; README.md runs it. It confirms the flag once the LED is lit, and sends each report
//! when the agent says one is ready, and again every few seconds until it is delivered.
//! Pushing the joystick's centre panics, to try a crash.
#![no_std]
#![no_main]

mod platform;

use core::ffi::CStr;
use core::sync::atomic::{AtomicBool, Ordering};

use cortex_m_rt::{ExceptionFrame, exception};
use embassy_executor::Spawner;
use embassy_futures::select::{Either, select};
use embassy_stm32::flash::Flash;
use embassy_stm32::gpio::{Input, Level, Output, Pull, Speed};
use embassy_stm32::usart::{self, BufferedUart};
use embassy_stm32::wdg::IndependentWatchdog;
use embassy_stm32::{bind_interrupts, peripherals, rcc};
use embassy_time::{Instant, Timer};
use embedded_io_async::{Read as _, Write as _};
use iof_agent::{Agent, App, Config, Flag, Key, Reason, flags};
use iof_serial_link::{Buffers, Link, SendError, Settings, encoded_len_max, frame_len};
use static_cell::StaticCell;

use platform::DiscoPlatform;

bind_interrupts!(struct Irqs {
    USART2 => usart::BufferedInterruptHandler<peripherals::USART2>;
});

/// The longest a flag change waits to reach the device, and how long the connector's ACK
/// may take.
const CHECKIN_PERIOD_S: u32 = 5;
const ACK_TIMEOUT_MS: u32 = 2000;
/// How often a report that was not delivered is sent again.
const REPORT_RETRY_MS: u64 = 5000;
/// How often the LED follows the flag and the link looks for a frame to send.
const LOOP_MS: u64 = 100;

/// The largest flag set, as .cargo/config.toml gives it to the core.
const SET_MAX: usize = match usize::from_str_radix(env!("IOF_RECEIVE_BUFFER_SIZE"), 10) {
    Ok(size) => size,
    Err(_) => panic!("IOF_RECEIVE_BUFFER_SIZE is not a number"),
};
/// The largest report: the connector's --max-payload-bytes takes at least this.
const REPORT_MAX: usize = 512;

/// The operator's public key, which build.rs copies from the file IOF_OPERATOR_KEY names.
static OPERATOR_KEY: [u8; 65] = *include_bytes!(concat!(env!("OUT_DIR"), "/operator_key.bin"));
/// The key ID the operator gave this key in IoF's [signer].
static KEYS: [Key; 1] = [Key::new(1, &OPERATOR_KEY)];
const FIRMWARE_VERSION: &CStr =
    match CStr::from_bytes_with_nul(concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes()) {
        Ok(version) => version,
        Err(_) => panic!("the package version holds a NUL"),
    };

static PLATFORM: StaticCell<DiscoPlatform> = StaticCell::new();
static AGENT: StaticCell<Agent<DiscoPlatform>> = StaticCell::new();
static DEVICE_ID: StaticCell<[u8; 25]> = StaticCell::new();

/// The agent has something to report.
static REPORT_READY: AtomicBool = AtomicBool::new(false);

struct Firmware;

impl App for Firmware {
    // The main loop reads the flag each second, so it needs no word of a change.
    fn flag_changed(_: Flag, _: Reason) {}
    fn report_ready() {
        REPORT_READY.store(true, Ordering::Relaxed);
    }
    // It declares no restart flag.
    fn restart_pending(_: Flag, _: Reason) {}
}

iof_agent::app!(Firmware);

/// The serial link: it gives the transport each byte received, writes the frames the
/// transport has to send, and sends the reports.
#[embassy_executor::task]
async fn link_task(mut port: BufferedUart<'static>, mut link: Link<'static>) {
    let mut reported = Instant::now();
    let mut bytes = [0; 64];
    loop {
        if REPORT_READY.load(Ordering::Relaxed) || reported.elapsed().as_millis() >= REPORT_RETRY_MS
        {
            // While the last report is still on its way, this one stays asked for.
            if link.report_send() != Err(SendError::Busy) {
                REPORT_READY.store(false, Ordering::Relaxed);
                reported = Instant::now();
            }
        }
        if let Some(frame) = link.poll(Instant::now().as_millis()) {
            // A frame that does not go gets no ACK, and the link sends again.
            let _ = port.write_all(frame).await;
        }
        if let Either::First(Ok(n)) =
            select(port.read(&mut bytes), Timer::after_millis(LOOP_MS)).await
        {
            // A flag set's signature is checked here, in the byte that ends its frame.
            bytes[..n].iter().for_each(|&byte| link.receive(byte));
        }
    }
}

/// 80 MHz from the 4 MHz MSI. A software signature check on the clock the chip starts on
/// takes longer than the watchdog allows.
fn clock() -> embassy_stm32::Config {
    let mut config = embassy_stm32::Config::default();
    config.rcc.msi = Some(rcc::MSIRange::RANGE4M);
    config.rcc.pll = Some(rcc::Pll {
        source: rcc::PllSource::MSI,
        prediv: rcc::PllPreDiv::DIV1,
        mul: rcc::PllMul::MUL40,
        divp: None,
        divq: None,
        divr: Some(rcc::PllRDiv::DIV2),
    });
    config.rcc.sys = rcc::Sysclk::PLL1_R;
    config
}

/// USART2 on PD5 and PD6, at the connector's --baud.
fn serial_port(
    usart: embassy_stm32::Peri<'static, peripherals::USART2>,
    rx: embassy_stm32::Peri<'static, peripherals::PD6>,
    tx: embassy_stm32::Peri<'static, peripherals::PD5>,
) -> Result<BufferedUart<'static>, usart::ConfigError> {
    // Embassy's buffered write takes a frame whole or refuses it, so this holds the
    // largest one.
    static TX: StaticCell<[u8; encoded_len_max(REPORT_MAX)]> = StaticCell::new();
    // The largest set's frame and an ACK, so that nothing is lost while the link is busy.
    static RX: StaticCell<[u8; encoded_len_max(SET_MAX) + encoded_len_max(0)]> = StaticCell::new();
    let mut config = usart::Config::default();
    config.baudrate = 115_200;
    BufferedUart::new(
        usart,
        rx,
        tx,
        TX.init([0; encoded_len_max(REPORT_MAX)]),
        RX.init([0; encoded_len_max(SET_MAX) + encoded_len_max(0)]),
        Irqs,
        config,
    )
}

/// The link's end of the transport, with the memory it works in.
fn link(device_id: &'static CStr) -> Result<Link<'static>, iof_agent::Error> {
    static RECEIVE: StaticCell<[u8; frame_len(SET_MAX)]> = StaticCell::new();
    static REPORT: StaticCell<[u8; REPORT_MAX]> = StaticCell::new();
    static TRANSMIT: StaticCell<[u8; encoded_len_max(REPORT_MAX)]> = StaticCell::new();
    Link::new(
        Settings {
            device_id,
            checkin_period_s: CHECKIN_PERIOD_S,
            ack_timeout_ms: ACK_TIMEOUT_MS,
        },
        Buffers {
            receive: RECEIVE.init([0; frame_len(SET_MAX)]),
            report: REPORT.init([0; REPORT_MAX]),
            transmit: TRANSMIT.init([0; encoded_len_max(REPORT_MAX)]),
        },
    )
}

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let p = embassy_stm32::init(clock());
    // The platform reads the reset cause first, before anything clears it.
    let platform = PLATFORM.init(DiscoPlatform::new(Flash::new_blocking(p.FLASH)));
    let mut watchdog = IndependentWatchdog::new(p.IWDG, 8_000_000);
    watchdog.unleash();

    // The device ID is the chip's unique ID, in hex.
    let device_id = DEVICE_ID.init([0; 25]);
    device_id[..24].copy_from_slice(embassy_stm32::uid::uid_hex_bytes());
    let device_id = CStr::from_bytes_with_nul(device_id).unwrap();
    let config = Config {
        device_id,
        firmware_version: FIRMWARE_VERSION,
        hardware_revision: c"stm32l476g-disco",
        keys: &KEYS,
    };
    let agent = AGENT.init(Agent::new(platform, platform::retained(), config));
    // On an error every flag stays off, which is safe; the firmware runs on.
    if agent.start().is_ok()
        && let (Ok(port), Ok(link)) = (serial_port(p.USART2, p.PD6, p.PD5), link(device_id))
        && let Ok(task) = link_task(port, link)
    {
        spawner.spawn(task);
    }

    let mut led = Output::new(p.PE8, Level::Low, Speed::Low);
    let joystick = Input::new(p.PA0, Pull::Down);
    loop {
        let on = iof_agent::is_on(flags::NEW_LED);
        led.set_level(on.into());
        // The new behaviour ran and worked, so it ends its trial.
        if on {
            iof_agent::confirm(flags::NEW_LED);
        }
        if joystick.is_high() {
            panic!("crash asked for");
        }
        // It counts whole seconds, so calling it more often than that is as good.
        iof_agent::tick();
        watchdog.pet();
        Timer::after_millis(LOOP_MS).await;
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
