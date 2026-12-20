//! A stand-in for Azure IoT Hub, for tests only: the twin REST API and the change feed over
//! HTTP, and IoT Hub's twin topics for one device on an MQTT broker, as `stand_in` in the
//! library says.

use std::process::ExitCode;

use clap::Parser;
use iof_azure_twin_connector::cli::{HUB_CONNECTION_STRING, address, secret};
use iof_azure_twin_connector::hub;
use iof_azure_twin_connector::stand_in::{self, Broker, Hub};

/// A stand-in for Azure IoT Hub, for tests only. It takes REST calls signed with the key of
/// the connection string in IOTHUB_CONNECTION_STRING. It runs until interrupted, and logs to
/// stderr.
#[derive(Parser)]
struct Arguments {
    /// Where it serves the twin REST API and the change feed
    #[arg(long, value_name = "HOST:PORT", value_parser = address)]
    listen: (String, u16),
    /// The MQTT broker the device uses, to play IoT Hub's twin topics on; with --device-id
    #[arg(long, value_name = "HOST:PORT", value_parser = address, requires = "device_id")]
    broker: Option<(String, u16)>,
    /// The one device whose twin topics it plays: the topics name no device
    #[arg(long, value_name = "ID", requires = "broker")]
    device_id: Option<String>,
    /// Its MQTT client ID
    #[arg(long, default_value = "iof-azure-twin-stand-in")]
    client_id: String,
}

#[tokio::main]
async fn main() -> ExitCode {
    let arguments = Arguments::parse();
    let sas = secret(HUB_CONNECTION_STRING).and_then(|text| {
        hub::Hub::parse(&text).map_err(|error| format!("{HUB_CONNECTION_STRING}: {error}"))
    });
    let sas = match sas {
        Ok(sas) => sas,
        Err(error) => {
            eprintln!("iof-azure-twin-stand-in: {error}");
            return ExitCode::from(2);
        }
    };
    let (host, port) = arguments.listen;
    let listener = match tokio::net::TcpListener::bind((host.as_str(), port)).await {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("iof-azure-twin-stand-in: cannot listen on {host}:{port}: {error}");
            return ExitCode::from(2);
        }
    };
    let hub = Hub::default();
    let http = stand_in::serve_http(hub.clone(), sas, listener);
    eprintln!("iof-azure-twin-stand-in: listening on http://{host}:{port}");
    let device = match (arguments.broker, arguments.device_id) {
        (Some((host, port)), Some(device_id)) => {
            let mut device = stand_in::serve_device(
                hub,
                Broker {
                    host,
                    port,
                    client_id: arguments.client_id,
                },
                device_id,
            );
            device.subscribed().await;
            eprintln!("iof-azure-twin-stand-in: subscribed");
            Some(device)
        }
        _ => None,
    };
    let _ = tokio::signal::ctrl_c().await;
    if let Some(device) = device {
        device.stop().await;
    }
    http.abort();
    ExitCode::SUCCESS
}
