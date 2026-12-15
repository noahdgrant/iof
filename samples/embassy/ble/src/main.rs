//! The IoF agent in a Rust firmware on Embassy, on the Qorvo DWM3001CDK
//! (design/transports.md, "BLE in Rust"; design/rust-bindings.md, Embassy sample). It
//! reaches IoF over BLE through a gateway, on TrouBLE and Nordic's SoftDevice Controller,
//! and lights the green LED (D9) while the flag `new-led` is on; README.md runs it. It
//! confirms the flag once the LED is lit. Pushing SW2 panics, to try a crash.
#![no_std]
#![no_main]

mod platform;

use core::ffi::CStr;

use cortex_m_rt::{ExceptionFrame, exception};
use embassy_executor::Spawner;
use embassy_futures::join::join;
use embassy_nrf::gpio::{Input, Level, Output, OutputDrive, Pull};
use embassy_nrf::interrupt::{self, InterruptExt, Priority};
use embassy_nrf::rng::{self, Rng};
use embassy_nrf::wdt::{self, Watchdog};
use embassy_nrf::{bind_interrupts, pac, peripherals};
use embassy_sync::blocking_mutex::raw::{CriticalSectionRawMutex, NoopRawMutex};
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Timer};
use iof_agent::{Agent, App, Config, Flag, Key, Reason, flags};
use iof_ble_link::{ATTRIBUTES, Buffers, Gatt, Link, Settings, advertising_data, serve};
use nrf_mpsl::{MultiprotocolServiceLayer, SessionMem, raw as mpsl_raw};
use nrf_sdc as sdc;
use static_cell::StaticCell;
use trouble_host::prelude::*;

use platform::BoardPlatform;

bind_interrupts!(struct Irqs {
    RNG => rng::InterruptHandler<peripherals::RNG>;
    EGU0_SWI0 => nrf_mpsl::LowPrioInterruptHandler;
    CLOCK_POWER => nrf_mpsl::ClockInterruptHandler;
    RADIO => nrf_mpsl::HighPrioInterruptHandler;
    TIMER0 => nrf_mpsl::HighPrioInterruptHandler;
    RTC0 => nrf_mpsl::HighPrioInterruptHandler;
});

/// How often the device advertises while it wants contact: the product's trade of battery
/// against how long a gateway waits to find it. IoF has no default.
const ADVERTISING_INTERVAL: Duration = Duration::from_millis(1000);
/// How often the LED follows the flag and the agent's clock is told.
const LOOP_MS: u64 = 100;

/// The largest flag set, as .cargo/config.toml gives it to the core.
const SET_MAX: usize = match usize::from_str_radix(env!("IOF_RECEIVE_BUFFER_SIZE"), 10) {
    Ok(size) => size,
    Err(_) => panic!("IOF_RECEIVE_BUFFER_SIZE is not a number"),
};
/// The largest report.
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

static PLATFORM: StaticCell<BoardPlatform> = StaticCell::new();
static AGENT: StaticCell<Agent<BoardPlatform>> = StaticCell::new();
/// The chip's unique ID in hex, and its NUL.
static DEVICE_ID: StaticCell<[u8; 17]> = StaticCell::new();

/// The agent has a report to send: asks the contact in progress to notify it.
static REPORT_READY: Signal<CriticalSectionRawMutex, ()> = Signal::new();

struct Firmware;

impl App for Firmware {
    // The main loop reads the flag each tick, so it needs no word of a change.
    fn flag_changed(_: Flag, _: Reason) {}
    // The firmware's policy (IOF-101): a report goes at once, over the contact there is.
    fn report_ready() {
        REPORT_READY.signal(());
    }
    // It declares no restart flag.
    fn restart_pending(_: Flag, _: Reason) {}
}

iof_agent::app!(Firmware);

#[embassy_executor::task]
async fn mpsl_task(mpsl: &'static MultiprotocolServiceLayer<'static>) -> ! {
    mpsl.run().await
}

/// The SoftDevice Controller: one connection, as a peripheral, with the largest packets.
fn controller(
    peripherals: sdc::Peripherals<'static>,
    rng: &'static mut Rng<'static, embassy_nrf::mode::Async>,
    mpsl: &'static MultiprotocolServiceLayer<'static>,
) -> Result<sdc::SoftdeviceController<'static>, sdc::Error> {
    // More than the controller needs for this configuration is fine; less fails the build
    // call, which the firmware's start reports by not running the link.
    static MEMORY: StaticCell<sdc::Mem<12_288>> = StaticCell::new();
    sdc::Builder::new()?
        .support_adv()
        .support_peripheral()
        .support_dle_peripheral()
        .peripheral_count(1)?
        .buffer_cfg(
            DefaultPacketPool::MTU as u16,
            DefaultPacketPool::MTU as u16,
            3,
            3,
        )?
        .build(peripherals, rng, mpsl, MEMORY.init(sdc::Mem::new()))
}

/// The radio address: static random, from the chip's own.
fn address() -> Address {
    let ficr = pac::FICR;
    let (low, high) = (
        ficr.deviceaddr(0).read().to_le_bytes(),
        ficr.deviceaddr(1).read().to_le_bytes(),
    );
    let mut bytes = [low[0], low[1], low[2], low[3], high[0], high[1]];
    // The two top bits of a static random address are set.
    bytes[5] |= 0xc0;
    Address::random(bytes)
}

/// The link's end of the transport, with the memory it works in.
fn link(device_id: &'static CStr) -> Result<Link<'static>, iof_agent::Error> {
    static SET: StaticCell<[u8; SET_MAX]> = StaticCell::new();
    static REPORT: StaticCell<[u8; REPORT_MAX]> = StaticCell::new();
    Link::new(
        Settings { device_id },
        Buffers {
            set: SET.init([0; SET_MAX]),
            report: REPORT.init([0; REPORT_MAX]),
        },
    )
}

/// Advertises, serves each gateway that connects, and advertises again when it goes.
async fn contacts<C: Controller>(
    mut peripheral: Peripheral<'_, C, DefaultPacketPool>,
    mut link: Link<'_>,
) {
    let mut table: AttributeTable<'_, NoopRawMutex, ATTRIBUTES> = AttributeTable::new();
    let gatt = Gatt::add(&mut table, &link);
    let server: AttributeServer<'_, NoopRawMutex, DefaultPacketPool, ATTRIBUTES, 1> =
        AttributeServer::new(table);
    let mut advertisement = [0u8; 31];
    let Ok(len) = advertising_data(&mut advertisement) else {
        return;
    };
    let parameters = AdvertisementParameters {
        interval_min: ADVERTISING_INTERVAL,
        interval_max: ADVERTISING_INTERVAL,
        ..Default::default()
    };
    loop {
        let Ok(advertiser) = peripheral
            .advertise(
                &parameters,
                Advertisement::ConnectableScannableUndirected {
                    adv_data: &advertisement[..len],
                    scan_data: &[],
                },
            )
            .await
        else {
            Timer::after_secs(1).await;
            continue;
        };
        let Ok(connection) = advertiser.accept().await else {
            continue;
        };
        let Ok(connection) = connection.with_attribute_server(&server) else {
            continue;
        };
        serve(&mut link, &gatt, &connection, &REPORT_READY).await;
    }
}

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    // The radio's interrupts are at the highest priority, so Embassy's own go below them.
    let mut config = embassy_nrf::config::Config::default();
    config.gpiote_interrupt_priority = Priority::P2;
    config.time_interrupt_priority = Priority::P2;
    let p = embassy_nrf::init(config);
    interrupt::USBD.set_priority(Priority::P2);

    // The radio's multiprotocol service layer, with the 32.768 kHz clock the chip's RC
    // oscillator makes, which every board has.
    let clock = mpsl_raw::mpsl_clock_lfclk_cfg_t {
        source: mpsl_raw::MPSL_CLOCK_LF_SRC_RC as u8,
        rc_ctiv: mpsl_raw::MPSL_RECOMMENDED_RC_CTIV as u8,
        rc_temp_ctiv: mpsl_raw::MPSL_RECOMMENDED_RC_TEMP_CTIV as u8,
        accuracy_ppm: mpsl_raw::MPSL_DEFAULT_CLOCK_ACCURACY_PPM as u16,
        skip_wait_lfclk_started: mpsl_raw::MPSL_DEFAULT_SKIP_WAIT_LFCLK_STARTED != 0,
    };
    static SESSIONS: StaticCell<SessionMem<1>> = StaticCell::new();
    static MPSL: StaticCell<MultiprotocolServiceLayer<'static>> = StaticCell::new();
    let mpsl = match MultiprotocolServiceLayer::with_timeslots(
        nrf_mpsl::Peripherals::new(p.RTC0, p.TIMER0, p.TEMP, p.PPI_CH19, p.PPI_CH30, p.PPI_CH31),
        Irqs,
        clock,
        SESSIONS.init(SessionMem::new()),
    ) {
        Ok(mpsl) => MPSL.init(mpsl),
        Err(_) => platform::reset_after_fatal_error(),
    };
    let mpsl: &'static MultiprotocolServiceLayer<'static> = mpsl;
    spawner.spawn(mpsl_task(mpsl).unwrap());

    // The platform reads the reset reason first, before anything clears it.
    let platform = PLATFORM.init(BoardPlatform::new(nrf_mpsl::Flash::take(mpsl, p.NVMC)));
    let (mut watchdog, [handle]) = {
        let mut config = wdt::Config::default();
        // Eight seconds, which a flag set's signature check takes well under.
        config.timeout_ticks = 32768 * 8;
        config.action_during_sleep = wdt::SleepConfig::Run;
        config.action_during_debug_halt = wdt::HaltConfig::Pause;
        Watchdog::try_new(p.WDT, config).unwrap_or_else(|_| platform::reset_after_fatal_error())
    };
    let _ = &mut watchdog;
    let mut handle = handle;

    // The device ID is the chip's unique ID, in hex.
    let device_id = DEVICE_ID.init([0; 17]);
    for (n, word) in [pac::FICR.deviceid(0).read(), pac::FICR.deviceid(1).read()]
        .into_iter()
        .enumerate()
    {
        for (k, digit) in device_id[n * 8..(n + 1) * 8].iter_mut().enumerate() {
            *digit = b"0123456789abcdef"[(word >> (28 - 4 * k) & 0xf) as usize];
        }
    }
    let device_id = CStr::from_bytes_with_nul(device_id).unwrap();
    let config = Config {
        device_id,
        firmware_version: FIRMWARE_VERSION,
        hardware_revision: c"dwm3001cdk",
        keys: &KEYS,
    };
    let agent = AGENT.init(Agent::new(platform, platform::retained(), config));
    // On an error every flag stays off, which is safe; the firmware runs on.
    let started = agent.start().is_ok();

    let led_and_agent = async {
        // Active low: the board's green LED lights with the pin low.
        let mut led = Output::new(p.P0_04, Level::High, OutputDrive::Standard);
        let button = Input::new(p.P0_02, Pull::Up);
        loop {
            let on = iof_agent::is_on(flags::NEW_LED);
            led.set_level(if on { Level::Low } else { Level::High });
            // The new behaviour ran and worked, so it ends its trial.
            if on {
                iof_agent::confirm(flags::NEW_LED);
            }
            if button.is_low() {
                panic!("crash asked for");
            }
            // It counts whole seconds, so calling it more often than that is as good.
            iof_agent::tick();
            handle.pet();
            Timer::after_millis(LOOP_MS).await;
        }
    };

    static RNG: StaticCell<Rng<'static, embassy_nrf::mode::Async>> = StaticCell::new();
    let rng = RNG.init(Rng::new(p.RNG, Irqs));
    let sdc_peripherals = sdc::Peripherals::new(
        p.PPI_CH17, p.PPI_CH18, p.PPI_CH20, p.PPI_CH21, p.PPI_CH22, p.PPI_CH23, p.PPI_CH24,
        p.PPI_CH25, p.PPI_CH26, p.PPI_CH27, p.PPI_CH28, p.PPI_CH29,
    );
    match (
        started,
        controller(sdc_peripherals, rng, mpsl),
        link(device_id),
    ) {
        (true, Ok(controller), Ok(link)) => {
            static RESOURCES: StaticCell<HostResources<DefaultPacketPool, 1, 2>> =
                StaticCell::new();
            let stack = trouble_host::new(controller, RESOURCES.init(HostResources::new()))
                .set_random_address(address())
                .build();
            let peripheral = stack.peripheral();
            let mut runner = stack.runner();
            // The host's runner ends only on an error, which leaves the firmware as it is
            // with no link.
            let _ = join(
                led_and_agent,
                join(runner.run(), contacts(peripheral, link)),
            )
            .await;
        }
        // Nothing reaches IoF, and every flag stays off, which is safe.
        _ => led_and_agent.await,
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
