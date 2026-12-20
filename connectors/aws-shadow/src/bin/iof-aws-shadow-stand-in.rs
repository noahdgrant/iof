//! A stand-in for the AWS IoT Device Shadow service on an MQTT broker, for tests only: it
//! plays every thing's shadows, classic and named, as `stand_in` in the library says.

use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use iof_aws_shadow_connector::Broker;
use iof_aws_shadow_connector::cli::address;
use iof_aws_shadow_connector::stand_in::{Service, serve};

/// A stand-in for the AWS IoT Device Shadow service, for tests only. It runs until
/// interrupted, and logs to stderr.
#[derive(Parser)]
struct Arguments {
    /// The MQTT broker the devices and the connector use
    #[arg(long, value_name = "HOST:PORT", value_parser = address)]
    broker: (String, u16),
    /// Its MQTT client ID
    #[arg(long, default_value = "iof-aws-shadow-stand-in")]
    client_id: String,
    /// Rejects an update larger than this with 413, as AWS rejects one over its quota
    #[arg(long, value_name = "N")]
    max_document_bytes: Option<usize>,
}

#[tokio::main]
async fn main() -> ExitCode {
    let arguments = Arguments::parse();
    let (host, port) = arguments.broker;
    let mut stand_in = serve(
        Broker {
            host,
            port,
            client_id: arguments.client_id,
            keep_alive: Duration::from_secs(30),
            tls: None,
        },
        Service {
            only: None,
            max_document_bytes: arguments.max_document_bytes,
        },
    );
    stand_in.subscribed().await;
    eprintln!("iof-aws-shadow-stand-in: subscribed");
    let _ = tokio::signal::ctrl_c().await;
    stand_in.stop().await;
    ExitCode::SUCCESS
}
