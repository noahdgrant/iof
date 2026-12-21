//! The Azure IoT Hub device twin connector: it takes devices' reports from their twins'
//! change events, calls IoF for each, and writes IoF's answers into the twins. README.md
//! says how.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use clap::{ArgGroup, Parser};
use iof_azure_twin_connector::cli::{EVENTS_CONNECTION_STRING, HUB_CONNECTION_STRING, secret};
use iof_azure_twin_connector::document::Key;
use iof_azure_twin_connector::event_hubs::EventHubs;
use iof_azure_twin_connector::feed::Checkpoint;
use iof_azure_twin_connector::hub::Hub;
use iof_azure_twin_connector::stand_in::RemoteFeed;
use iof_azure_twin_connector::twins::RestTwins;
use iof_azure_twin_connector::{DeviceServer, Documents, device_fields, serve};
use iof_mqtt_connector::{ConnectorKey, DeviceFields, IofUrl, Settings};

/// An IoF connector that carries flag sets and reports through Azure IoT Hub device twins.
/// The connector key comes from IOF_CONNECTOR_KEY, the hub's connection string from
/// IOTHUB_CONNECTION_STRING, and with --consumer-group the Event Hubs connection string from
/// EVENTHUB_CONNECTION_STRING. It exits 2 when it cannot start.
#[derive(Parser)]
#[command(
    group(ArgGroup::new("feed").required(true).args(["consumer_group", "stand_in_feed"])),
    after_help = "Example:\n  IOF_CONNECTOR_KEY=iof_connector_... IOTHUB_CONNECTION_STRING=\"HostName=...\" \\\n    EVENTHUB_CONNECTION_STRING=\"Endpoint=sb://...;EntityPath=...\" iof-azure-twin-connector \\\n    --consumer-group iof --checkpoint-file /var/lib/iof/checkpoint.json --key iof \\\n    --max-desired-bytes 4096 --iof-url https://iof.example --retry-ms 1000 \\\n    --retry-max-ms 60000 --timeout-ms 10000"
)]
struct Arguments {
    /// The Event Hubs consumer group the connector reads twin change events in, its own
    #[arg(long, value_name = "NAME", requires = "checkpoint_file")]
    consumer_group: Option<String>,
    /// Where the connector keeps how far it has read each partition, so a restart starts there
    #[arg(long, value_name = "FILE", requires = "consumer_group")]
    checkpoint_file: Option<PathBuf>,
    /// A stand-in's change feed, for tests, in place of Event Hubs
    #[arg(long, value_name = "URL")]
    stand_in_feed: Option<String>,
    /// The hub's twin REST API; https:// and the connection string's HostName without it
    #[arg(long, value_name = "URL")]
    hub_url: Option<String>,
    /// The twin property IoF's messages go under, the same as the devices'
    #[arg(long, value_name = "KEY", value_parser = Key::new)]
    key: Key,
    /// The largest desired patch the connector writes, within IoT Hub's limits
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..))]
    max_desired_bytes: u32,
    /// IoF's base URL; the connector calls POST {URL}/connector/v1/devices/{device_id}/check-ins
    #[arg(long, value_name = "URL", value_parser = IofUrl::new)]
    iof_url: IofUrl,
    /// How long to wait before calling IoF or IoT Hub again after 429, 5xx or no answer; each wait doubles
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(1..))]
    retry_ms: u64,
    /// The longest wait between calls for one check-in or one write
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(1..))]
    retry_max_ms: u64,
    /// How long to wait for IoF or IoT Hub to answer one call
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(1..))]
    timeout_ms: u64,
}

#[tokio::main]
async fn main() -> ExitCode {
    let arguments = Arguments::parse();
    match start(arguments).await {
        Ok(server) => {
            let _ = tokio::signal::ctrl_c().await;
            server.stop().await;
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("iof-azure-twin-connector: {error}");
            ExitCode::from(2)
        }
    }
}

async fn start(arguments: Arguments) -> Result<DeviceServer, String> {
    let key = secret("IOF_CONNECTOR_KEY")?;
    let key = ConnectorKey::new(&key).map_err(|error| format!("IOF_CONNECTOR_KEY {error}"))?;
    let hub = Hub::parse(&secret(HUB_CONNECTION_STRING)?)
        .map_err(|error| format!("{HUB_CONNECTION_STRING}: {error}"))?;
    let retry = Duration::from_millis(arguments.retry_ms);
    let retry_max = Duration::from_millis(arguments.retry_max_ms);
    let timeout = Duration::from_millis(arguments.timeout_ms);
    let hub_url = arguments
        .hub_url
        .unwrap_or_else(|| format!("https://{}", hub.host()));
    let twins = RestTwins::new(&hub_url, hub, retry, retry_max, timeout)?;
    let documents = Documents {
        key: arguments.key,
        max_desired_bytes: arguments.max_desired_bytes as usize,
    };
    let settings = Settings {
        iof_url: arguments.iof_url,
        connector_key: key,
        retry,
        retry_max,
        timeout,
        fields: DeviceFields::new(device_fields),
    };
    match (
        arguments.consumer_group,
        arguments.checkpoint_file,
        arguments.stand_in_feed,
    ) {
        (Some(group), Some(checkpoint), None) => {
            let events = secret(EVENTS_CONNECTION_STRING)?;
            let checkpoint = Checkpoint::load(&checkpoint)?;
            let feed = EventHubs::open(&events, &group, checkpoint, retry).await?;
            Ok(serve(feed, twins, documents, settings))
        }
        (None, None, Some(url)) => Ok(serve(RemoteFeed::new(&url)?, twins, documents, settings)),
        _ => unreachable!("clap takes one feed"),
    }
}
