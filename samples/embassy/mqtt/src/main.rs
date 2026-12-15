//! The IoF agent in a Rust firmware on Embassy over MQTT, on the STM32L476 Discovery kit
//! (design/transports.md, MQTT in Rust). Its user USB port is an Ethernet adapter
//! (CDC-NCM): the computer at the other end gives the board an address by DHCP, and the
//! board talks to the broker that IOF_BROKER names, on the topics under IOF_TOPIC_ROOT.
//! It lights the green LED while the flag `new-led` is on; README.md runs it. It confirms
//! the flag once the LED is lit, and sends each report when the agent says one is ready,
//! and again every few seconds until it is delivered. Pushing the joystick's centre
//! panics, to try a crash.
#![no_std]
#![no_main]

// The serial sample's platform: the same board's store, retained memory, reset cause and
// signature check.
#[path = "../../serial/src/platform.rs"]
mod platform;
mod session;

use core::ffi::CStr;
use core::net::SocketAddrV4;
use core::sync::atomic::{AtomicBool, Ordering};

use cortex_m_rt::{ExceptionFrame, exception};
use embassy_executor::Spawner;
use embassy_net::tcp::TcpSocket;
use embassy_net::{Stack, StackResources};
use embassy_stm32::flash::Flash;
use embassy_stm32::gpio::{Input, Level, Output, Pull, Speed};
use embassy_stm32::rng::Rng;
use embassy_stm32::time::Hertz;
use embassy_stm32::usb::{self, Driver};
use embassy_stm32::wdg::IndependentWatchdog;
use embassy_stm32::{bind_interrupts, peripherals, rcc, rng};
use embassy_time::{Duration, Timer, with_timeout};
use embassy_usb::class::cdc_ncm::embassy_net::{Device as NcmDevice, Runner as NcmRunner};
use embassy_usb::class::cdc_ncm::{CdcNcmClass, State as NcmState};
use embassy_usb::{Builder, UsbDevice};
use iof_agent::{Agent, App, Config, Flag, Key, Reason, flags};
use iof_mqtt_link::{Buffers, Link, Settings, topics_len};
use sha2::{Digest, Sha256};
use static_cell::StaticCell;

use platform::DiscoPlatform;
use session::Timing;

bind_interrupts!(struct Irqs {
    OTG_FS => usb::InterruptHandler<peripherals::USB_OTG_FS>;
    RNG => rng::InterruptHandler<peripherals::RNG>;
});

/// How often the device checks in, sends an undelivered report again, and gives the
/// broker up.
const TIMING: Timing = Timing {
    checkin_period: Duration::from_secs(5),
    report_retry: Duration::from_secs(5),
    answer_timeout: Duration::from_secs(10),
};
/// How long to wait before connecting again.
const RECONNECT: Duration = Duration::from_secs(2);
/// How often the LED follows the flag.
const LOOP_MS: u64 = 100;

/// The broker, and the topic levels every topic is under. build.rs stops the build when
/// either is unset.
const BROKER: &str = env!("IOF_BROKER");
const TOPIC_ROOT: &CStr =
    match CStr::from_bytes_with_nul(concat!(env!("IOF_TOPIC_ROOT"), "\0").as_bytes()) {
        Ok(root) => root,
        Err(_) => panic!("IOF_TOPIC_ROOT holds a NUL"),
    };

/// The largest flag set, as .cargo/config.toml gives it to the core.
const SET_MAX: usize = match usize::from_str_radix(env!("IOF_RECEIVE_BUFFER_SIZE"), 10) {
    Ok(size) => size,
    Err(_) => panic!("IOF_RECEIVE_BUFFER_SIZE is not a number"),
};
/// The largest report.
const REPORT_MAX: usize = 512;
/// The device ID is the chip's unique ID, 24 characters.
const TOPICS: usize = topics_len(TOPIC_ROOT.to_bytes().len(), 24);
/// The largest message the client takes: the largest flag set, its topic and the
/// packet's own fields.
const MESSAGE_MAX: usize = SET_MAX + TOPICS + 64;
/// The largest Ethernet frame.
const MTU: usize = 1514;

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
    // The main loop reads the flag each time round, so it needs no word of a change.
    fn flag_changed(_: Flag, _: Reason) {}
    fn report_ready() {
        REPORT_READY.store(true, Ordering::Relaxed);
    }
    // It declares no restart flag.
    fn restart_pending(_: Flag, _: Reason) {}
}

iof_agent::app!(Firmware);

type UsbDriver = Driver<'static, peripherals::USB_OTG_FS>;

#[embassy_executor::task]
async fn usb_task(mut device: UsbDevice<'static, UsbDriver>) -> ! {
    device.run().await
}

#[embassy_executor::task]
async fn ncm_task(runner: NcmRunner<'static, UsbDriver, MTU>) -> ! {
    runner.run().await
}

#[embassy_executor::task]
async fn net_task(mut runner: embassy_net::Runner<'static, NcmDevice<'static, MTU>>) -> ! {
    runner.run().await
}

/// Connects to the broker, runs a session until it ends, and connects again.
#[embassy_executor::task]
async fn mqtt_task(stack: Stack<'static>, device_id: &'static str, mut link: Link<'static>) {
    static RECEIVE: StaticCell<[u8; 2048]> = StaticCell::new();
    static SEND: StaticCell<[u8; 2048]> = StaticCell::new();
    static MESSAGE: StaticCell<[u8; MESSAGE_MAX]> = StaticCell::new();
    let receive = RECEIVE.init([0; 2048]);
    let send = SEND.init([0; 2048]);
    let message = MESSAGE.init([0; MESSAGE_MAX]);
    // build.rs has parsed it.
    let broker: SocketAddrV4 = BROKER.parse().unwrap();
    loop {
        stack.wait_config_up().await;
        let mut socket = TcpSocket::new(stack, receive, send);
        // The socket has no timeout of its own: that would close a connection that is
        // idle between check-ins. The connect and the session bound their own waits.
        let connected = with_timeout(TIMING.answer_timeout, socket.connect(broker)).await;
        if matches!(connected, Ok(Ok(()))) {
            session::run(
                &mut socket,
                device_id,
                &mut link,
                message,
                &REPORT_READY,
                TIMING,
            )
            .await;
        }
        socket.abort();
        Timer::after(RECONNECT).await;
    }
}

/// 80 MHz from the MSI at 48 MHz, which also clocks USB and the random number generator.
/// The board's 32 kHz crystal keeps the MSI within what USB takes.
fn clock() -> embassy_stm32::Config {
    let mut config = embassy_stm32::Config::default();
    config.rcc.ls.lse = Some(rcc::LseConfig {
        frequency: Hertz(32_768),
        mode: rcc::LseMode::Oscillator(rcc::LseDrive::Low),
    });
    config.rcc.msi = Some(rcc::MSIRange::RANGE48M);
    config.rcc.pll = Some(rcc::Pll {
        source: rcc::PllSource::MSI,
        prediv: rcc::PllPreDiv::DIV6,
        mul: rcc::PllMul::MUL20,
        divp: None,
        divq: None,
        divr: Some(rcc::PllRDiv::DIV2),
    });
    config.rcc.sys = rcc::Sysclk::PLL1_R;
    config.rcc.mux.clk48sel = rcc::mux::Clk48sel::MSI;
    config
}

/// A MAC address of this chip's own: locally administered and not multicast. `end` keeps
/// the board's and the computer's apart.
fn mac(end: u8) -> [u8; 6] {
    let hash = Sha256::new()
        .chain_update(embassy_stm32::uid::uid())
        .chain_update([end])
        .finalize();
    let mut mac = [0; 6];
    mac.copy_from_slice(&hash[..6]);
    mac[0] = (mac[0] & 0xfc) | 0x02;
    mac
}

/// The user USB port as an Ethernet adapter, and the network stack on it, which takes its
/// address by DHCP. `seed` starts the stack's ports and sequence numbers.
fn network(
    spawner: Spawner,
    otg: embassy_stm32::Peri<'static, peripherals::USB_OTG_FS>,
    dp: embassy_stm32::Peri<'static, peripherals::PA12>,
    dm: embassy_stm32::Peri<'static, peripherals::PA11>,
    seed: u64,
) -> Option<Stack<'static>> {
    static EP_OUT: StaticCell<[u8; 256]> = StaticCell::new();
    static CONFIG_DESCRIPTOR: StaticCell<[u8; 256]> = StaticCell::new();
    static BOS_DESCRIPTOR: StaticCell<[u8; 256]> = StaticCell::new();
    static CONTROL: StaticCell<[u8; 128]> = StaticCell::new();
    static CLASS: StaticCell<NcmState> = StaticCell::new();
    static NET: StaticCell<embassy_usb::class::cdc_ncm::embassy_net::State<MTU, 4, 4>> =
        StaticCell::new();
    static RESOURCES: StaticCell<StackResources<3>> = StaticCell::new();

    let mut config = usb::Config::default();
    config.vbus_detection = false;
    let driver = Driver::new_fs(otg, Irqs, dp, dm, EP_OUT.init([0; 256]), config);
    // The IDs of pid.codes' test range: a product puts its own here.
    let mut config = embassy_usb::Config::new(0x1209, 0x0001);
    config.manufacturer = Some("IoF");
    config.product = Some("IoF MQTT sample");
    config.serial_number = Some("iof-embassy-mqtt");
    let mut builder = Builder::new(
        driver,
        config,
        CONFIG_DESCRIPTOR.init([0; 256]),
        BOS_DESCRIPTOR.init([0; 256]),
        &mut [],
        CONTROL.init([0; 128]),
    );
    let class = CdcNcmClass::new(&mut builder, CLASS.init(NcmState::new()), mac(0), 64);
    let device = builder.build();
    let (ncm, net) = class.into_embassy_net_device::<MTU, 4, 4>(
        NET.init(embassy_usb::class::cdc_ncm::embassy_net::State::new()),
        mac(1),
    );
    let dhcp = embassy_net::Config::dhcpv4(Default::default());
    let (stack, net_runner) =
        embassy_net::new(net, dhcp, RESOURCES.init(StackResources::new()), seed);
    spawner.spawn(usb_task(device).ok()?);
    spawner.spawn(ncm_task(ncm).ok()?);
    spawner.spawn(net_task(net_runner).ok()?);
    Some(stack)
}

/// The device's end of the MQTT transport, with the memory it works in.
fn link(device_id: &'static CStr) -> Result<Link<'static>, iof_agent::Error> {
    static REPORT: StaticCell<[u8; REPORT_MAX]> = StaticCell::new();
    static TOPIC: StaticCell<[u8; TOPICS]> = StaticCell::new();
    Link::new(
        Settings {
            root: TOPIC_ROOT,
            device_id,
        },
        Buffers {
            report: REPORT.init([0; REPORT_MAX]),
            topics: TOPIC.init([0; TOPICS]),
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
    if agent.start().is_ok() {
        let mut seed = [0; 8];
        Rng::new(p.RNG, Irqs).fill_bytes(&mut seed);
        let seed = u64::from_le_bytes(seed);
        if let (Some(stack), Ok(link), Ok(id)) = (
            network(spawner, p.USB_OTG_FS, p.PA12, p.PA11, seed),
            link(device_id),
            device_id.to_str(),
        ) && let Ok(task) = mqtt_task(stack, id, link)
        {
            spawner.spawn(task);
        }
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
