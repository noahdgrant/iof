//! The AWS IoT Device Shadow connector: it takes devices' reports from their shadows,
//! calls IoF for each, and writes IoF's answers into the shadows. README.md says how.

use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use iof_aws_shadow_connector::cli::{ShadowArgs, TlsArgs, address};
use iof_aws_shadow_connector::document::Key;
use iof_aws_shadow_connector::{Broker, Documents, device_fields, serve};
use iof_mqtt_connector::{ConnectorKey, DeviceFields, IofUrl, Settings};

/// An IoF connector that carries flag sets and reports through AWS IoT Device Shadow. The
/// connector key comes from the IOF_CONNECTOR_KEY environment variable. It exits 2 when it
/// cannot start.
#[derive(Parser)]
#[command(
    after_help = "Example:\n  IOF_CONNECTOR_KEY=iof_connector_... iof-aws-shadow-connector \\\n    --broker abc123-ats.iot.eu-west-1.amazonaws.com:8883 --client-id iof-connector \\\n    --ca-file AmazonRootCA1.pem --cert-file connector.pem.crt --key-file connector.pem.key \\\n    --keep-alive-s 30 --shadow-name iof --key iof --max-document-bytes 8192 \\\n    --iof-url https://iof.example --retry-ms 1000 --retry-max-ms 60000 --timeout-ms 10000"
)]
struct Arguments {
    /// The MQTT broker: AWS IoT's data endpoint, or a stand-in
    #[arg(long, value_name = "HOST:PORT", value_parser = address)]
    broker: (String, u16),
    /// The connector's MQTT client ID; the broker keeps the connector's session under it
    #[arg(long)]
    client_id: String,
    #[command(flatten)]
    tls: TlsArgs,
    /// The MQTT keep-alive, in whole seconds; 0 turns it off
    #[arg(long, value_name = "N")]
    keep_alive_s: u64,
    #[command(flatten)]
    shadow: ShadowArgs,
    /// The key IoF's messages go under in the shadow's state, the same as the devices'
    #[arg(long, value_name = "KEY", value_parser = Key::new)]
    key: Key,
    /// The largest shadow document the connector writes or takes: AWS's quota, or less
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..))]
    max_document_bytes: u32,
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

#[tokio::main]
async fn main() -> ExitCode {
    let arguments = Arguments::parse();
    let key = std::env::var("IOF_CONNECTOR_KEY").unwrap_or_default();
    if key.is_empty() {
        eprintln!("iof-aws-shadow-connector: IOF_CONNECTOR_KEY is not set");
        return ExitCode::from(2);
    }
    let key = match ConnectorKey::new(&key) {
        Ok(key) => key,
        Err(error) => {
            eprintln!("iof-aws-shadow-connector: IOF_CONNECTOR_KEY {error}");
            return ExitCode::from(2);
        }
    };
    let tls = match arguments.tls.tls() {
        Ok(tls) => tls,
        Err(error) => {
            eprintln!("iof-aws-shadow-connector: {error}");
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
            tls,
        },
        Documents {
            shadow: arguments.shadow.shadow(),
            key: arguments.key,
            max_document_bytes: arguments.max_document_bytes as usize,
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
