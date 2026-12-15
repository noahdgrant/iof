//! The MQTT connector: it takes devices' check-ins from an MQTT broker, calls IoF
//! for each, and publishes IoF's answers back to the devices. README.md says how.

use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use iof_mqtt_connector::{
    Broker, ConnectorKey, DeviceFields, IofUrl, Settings, Topics, device_fields, serve,
};

/// An IoF connector for devices that speak MQTT through a broker. The connector key comes
/// from the IOF_CONNECTOR_KEY environment variable. It exits 2 when it cannot start.
#[derive(Parser)]
#[command(
    after_help = "Example:\n  IOF_CONNECTOR_KEY=iof_connector_... iof-mqtt-connector --broker 127.0.0.1:1883 \\\n    --client-id iof-connector --keep-alive-s 30 --max-packet-bytes 65536 --topic-root iof \\\n    --iof-url https://iof.example --retry-ms 1000 --retry-max-ms 60000 --timeout-ms 10000"
)]
struct Arguments {
    /// The MQTT broker devices publish their check-ins to
    #[arg(long, value_name = "HOST:PORT", value_parser = address)]
    broker: (String, u16),
    /// The connector's MQTT client ID; the broker keeps the connector's session under it
    #[arg(long)]
    client_id: String,
    /// The MQTT keep-alive, in whole seconds; 0 turns it off
    #[arg(long, value_name = "N")]
    keep_alive_s: u64,
    /// The largest MQTT packet the connector sends or passes on to IoF, which bounds a report and a flag set
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..))]
    max_packet_bytes: u32,
    /// The topic levels every device's topics are under, such as iof
    #[arg(long, value_name = "ROOT", value_parser = Topics::new)]
    topic_root: Topics,
    /// IoF's base URL; the connector calls POST {URL}/connector/v1/devices/{device_id}/check-ins
    #[arg(long, value_name = "URL", value_parser = IofUrl::new)]
    iof_url: IofUrl,
    /// How long to wait before calling IoF again after 429, 5xx or no answer; each wait doubles
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(1..))]
    retry_ms: u64,
    /// The longest wait between calls for one check-in
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(1..))]
    retry_max_ms: u64,
    /// How long to wait for IoF to answer one call
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(1..))]
    timeout_ms: u64,
}

fn address(text: &str) -> Result<(String, u16), String> {
    text.rsplit_once(':')
        .filter(|(host, _)| !host.is_empty())
        .and_then(|(host, port)| Some((host.to_owned(), port.parse().ok()?)))
        .ok_or_else(|| format!("{text:?} is not HOST:PORT"))
}

#[tokio::main]
async fn main() -> ExitCode {
    let arguments = Arguments::parse();
    let key = std::env::var("IOF_CONNECTOR_KEY").unwrap_or_default();
    if key.is_empty() {
        eprintln!("iof-mqtt-connector: IOF_CONNECTOR_KEY is not set");
        return ExitCode::from(2);
    }
    let key = match ConnectorKey::new(&key) {
        Ok(key) => key,
        Err(error) => {
            eprintln!("iof-mqtt-connector: IOF_CONNECTOR_KEY {error}");
            return ExitCode::from(2);
        }
    };
    let (host, port) = arguments.broker;
    let server = serve(
        Broker {
            host,
            port,
            client_id: arguments.client_id,
            keep_alive: Duration::from_secs(arguments.keep_alive_s),
            max_packet_bytes: arguments.max_packet_bytes as usize,
            topics: arguments.topic_root,
        },
        Settings {
            iof_url: arguments.iof_url,
            connector_key: key,
            retry: Duration::from_millis(arguments.retry_ms),
            retry_max: Duration::from_millis(arguments.retry_max_ms),
            timeout: Duration::from_millis(arguments.timeout_ms),
            fields: DeviceFields::new(device_fields),
        },
    );
    let _ = tokio::signal::ctrl_c().await;
    server.stop().await;
    ExitCode::SUCCESS
}
