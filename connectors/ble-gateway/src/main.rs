//! The BLE gateway: it connects to devices that advertise the IoF GATT service, calls IoF
//! for what each sends, and writes IoF's answer back. README.md says how.

use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use clap::{ArgGroup, Parser};
use iof_ble_gateway::fields::{DeviceFields, device_fields};
use iof_ble_gateway::gateway;
use iof_ble_gateway::iof::{ConnectorKey, Iof, IofUrl, Settings};
use iof_ble_gateway::stream::stream_radio;

/// An IoF connector for devices that reach it over BLE. The connector key comes from the
/// IOF_CONNECTOR_KEY environment variable. It exits 2 when it cannot start.
#[derive(Parser)]
#[command(
    group(ArgGroup::new("radio").required(true).args(["bluez", "board_tcp", "board_file"])),
    after_help = "Example:\n  IOF_CONNECTOR_KEY=iof_connector_... iof-ble-gateway --bluez \\\n    --iof-url https://iof.example --attempts 5 --retry-ms 1000 --timeout-ms 10000 \\\n    --linger-ms 5000 --max-report-bytes 65536"
)]
struct Arguments {
    /// Use this computer's Bluetooth adapter through BlueZ (needs a build with the bluez feature)
    #[arg(long)]
    bluez: bool,
    /// Use a Zephyr gateway board that relays frames over a TCP connection to HOST:PORT
    #[arg(long, value_name = "HOST:PORT")]
    board_tcp: Option<String>,
    /// Use a Zephyr gateway board that relays frames over this serial device or file. Set a
    /// serial device's mode first (raw, with the board's speed); the gateway does not
    #[arg(long, value_name = "PATH")]
    board_file: Option<String>,
    /// IoF's base URL; the gateway calls POST {URL}/connector/v1/devices/{device_id}/check-ins
    #[arg(long, value_name = "URL", value_parser = IofUrl::new)]
    iof_url: IofUrl,
    /// How many times to make one check-in call before giving up; a report it gives up on stays pending on the device
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..))]
    attempts: u32,
    /// How long to wait before calling IoF again after 429, 5xx or no answer; each wait doubles
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(1..))]
    retry_ms: u64,
    /// How long to wait for IoF to answer one call
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(1..))]
    timeout_ms: u64,
    /// How long to keep a connection open for the device's next report once it has been answered
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(1..))]
    linger_ms: u64,
    /// With a board: how long to wait for it to say a write reached the device
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(1..))]
    board_timeout_ms: Option<u64>,
    /// The largest report to take from a device; a longer one is dropped
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(1..))]
    max_report_bytes: u64,
}

/// `path` open for reading or for writing, so each half of the stream has its own handle.
async fn open(path: &str, write: bool) -> Result<tokio::fs::File, String> {
    let mut options = tokio::fs::OpenOptions::new();
    options.read(!write).write(write);
    options
        .open(path)
        .await
        .map_err(|error| format!("cannot open {path}: {error}"))
}

#[tokio::main]
async fn main() -> ExitCode {
    let arguments = Arguments::parse();
    let key = std::env::var("IOF_CONNECTOR_KEY").unwrap_or_default();
    let key = match ConnectorKey::new(&key) {
        Ok(key) => key,
        Err(_) if key.is_empty() => {
            eprintln!("iof-ble-gateway: IOF_CONNECTOR_KEY is not set");
            return ExitCode::from(2);
        }
        Err(error) => {
            eprintln!("iof-ble-gateway: IOF_CONNECTOR_KEY {error}");
            return ExitCode::from(2);
        }
    };
    let iof = Arc::new(Iof::new(Settings {
        iof_url: arguments.iof_url,
        connector_key: key,
        attempts: arguments.attempts,
        retry: Duration::from_millis(arguments.retry_ms),
        timeout: Duration::from_millis(arguments.timeout_ms),
        fields: DeviceFields::new(device_fields),
    }));
    let linger = Duration::from_millis(arguments.linger_ms);
    let report_limit = usize::try_from(arguments.max_report_bytes).unwrap_or(usize::MAX);
    let board_timeout = arguments.board_timeout_ms.map(Duration::from_millis);
    let running = async {
        let board_timeout =
            || board_timeout.ok_or_else(|| "a board needs --board-timeout-ms".to_owned());
        if let Some(address) = arguments.board_tcp {
            let socket = tokio::net::TcpStream::connect(&address)
                .await
                .map_err(|error| format!("cannot connect to the board at {address}: {error}"))?;
            let (read, write) = socket.into_split();
            gateway::run(
                stream_radio(read, write, report_limit, board_timeout()?),
                iof,
                linger,
            )
            .await;
        } else if let Some(path) = arguments.board_file {
            let read = open(&path, false).await?;
            let write = open(&path, true).await?;
            gateway::run(
                stream_radio(read, write, report_limit, board_timeout()?),
                iof,
                linger,
            )
            .await;
        } else {
            #[cfg(feature = "bluez")]
            {
                let radio = iof_ble_gateway::bluez::radio(
                    Duration::from_millis(arguments.retry_ms),
                    report_limit,
                )
                .await
                .map_err(|error| format!("cannot start BlueZ: {error}"))?;
                gateway::run(radio, iof, linger).await;
            }
            #[cfg(not(feature = "bluez"))]
            return Err("this build has no BlueZ support: build with --features bluez".to_owned());
        }
        Ok::<(), String>(())
    };
    tokio::select! {
        result = running => match result {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("iof-ble-gateway: {error}");
                ExitCode::from(2)
            }
        },
        _ = tokio::signal::ctrl_c() => ExitCode::SUCCESS,
    }
}
