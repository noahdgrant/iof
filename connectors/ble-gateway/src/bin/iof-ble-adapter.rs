//! The adapter the connector conformance suite drives (tests/conformance/README.md).
//! It runs the gateway in this process against simulated devices, each speaking the IoF GATT
//! service's chunks and opcodes in memory.

use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use iof_ble_gateway::fields::{DeviceFields, device_fields};
use iof_ble_gateway::gateway;
use iof_ble_gateway::iof::{ConnectorKey, Iof, IofUrl, Settings};
use iof_ble_gateway::sim::{Received, SimNetwork};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// How the gateway calls IoF: the suite's time limit covers two retries.
const ATTEMPTS: u32 = 4;
const RETRY: Duration = Duration::from_millis(100);
const TIMEOUT: Duration = Duration::from_secs(5);
/// How long a contact waits for the device's next message once it has answered.
const LINGER: Duration = Duration::from_millis(200);
/// A small chunk size, so that the suite's flag sets cross several chunks.
const PAYLOAD: usize = 20;
const LIMIT: usize = 1 << 20;

struct Adapter {
    network: SimNetwork,
    radio: Option<iof_ble_gateway::sim::SimRadio>,
    gateway: Option<tokio::task::JoinHandle<()>>,
}

impl Adapter {
    fn start(&mut self, request: &Value) -> Result<Value, String> {
        let iof = Iof::new(Settings {
            iof_url: IofUrl::new(field(request, "iof_url")?)?,
            connector_key: ConnectorKey::new(field(request, "connector_key")?)
                .map_err(|error| format!("connector_key {error}"))?,
            attempts: ATTEMPTS,
            retry: RETRY,
            timeout: TIMEOUT,
            fields: DeviceFields::new(device_fields),
        });
        let radio = self.radio.take().ok_or("start comes once")?;
        self.gateway = Some(tokio::spawn(gateway::run(radio, Arc::new(iof), LINGER)));
        Ok(json!({}))
    }

    fn device_send(&self, request: &Value) -> Result<Value, String> {
        let report = match request.get("report") {
            None | Some(Value::Null) => None,
            Some(report) => Some(
                hex::decode(report.as_str().ok_or("report is not a string")?)
                    .map_err(|error| format!("report is not hex: {error}"))?,
            ),
        };
        // The device is connected once the gateway's radio has it; IoF is not waited for.
        self.network
            .connect(field(request, "device_id")?, report.as_deref());
        Ok(json!({}))
    }

    async fn device_receive(&self, request: &Value) -> Result<Value, String> {
        let timeout = request
            .get("timeout_ms")
            .and_then(Value::as_u64)
            .ok_or("timeout_ms is not a whole number")?;
        Ok(
            match self
                .network
                .receive(field(request, "device_id")?, Duration::from_millis(timeout))
                .await
            {
                Some(Received::Set(set)) => {
                    json!({"received": "set", "flag_set": hex::encode(set)})
                }
                Some(Received::Refusal) => json!({"received": "refusal"}),
                None => json!({"received": "nothing"}),
            },
        )
    }
}

fn field<'a>(request: &'a Value, name: &str) -> Result<&'a str, String> {
    request
        .get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{name} is not a string"))
}

#[tokio::main]
async fn main() -> ExitCode {
    let (network, radio) = SimNetwork::new(PAYLOAD, LIMIT);
    let mut adapter = Adapter {
        network,
        radio: Some(radio),
        gateway: None,
    };
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut stdout = tokio::io::stdout();
    while let Ok(Some(line)) = lines.next_line().await {
        let request: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
        let op = request
            .get("op")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let result = match op.as_str() {
            "start" => adapter.start(&request),
            "device_send" => adapter.device_send(&request),
            "device_receive" => adapter.device_receive(&request).await,
            "stop" => {
                if let Some(gateway) = adapter.gateway.take() {
                    gateway.abort();
                }
                Ok(json!({}))
            }
            _ => Err(format!("unknown op {op:?}")),
        };
        let mut reply = json!({"id": request.get("id")});
        match result {
            Ok(Value::Object(fields)) => {
                reply["ok"] = json!(true);
                for (name, value) in fields {
                    reply[name] = value;
                }
            }
            Ok(_) => unreachable!("every op answers an object"),
            Err(error) => {
                reply["ok"] = json!(false);
                reply["error"] = json!(error);
            }
        }
        let _ = stdout.write_all(format!("{reply}\n").as_bytes()).await;
        let _ = stdout.flush().await;
        if op == "stop" {
            break;
        }
    }
    ExitCode::SUCCESS
}
