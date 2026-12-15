//! The adapter the connector conformance suite drives (tests/conformance/README.md).
//! It runs the connector in this process against the broker it is given, and simulates
//! each device as an MQTT client of that broker.

use std::collections::HashMap;
use std::process::ExitCode;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use clap::Parser;
use iof_mqtt_connector::{
    Broker, ConnectorKey, DeviceFields, DeviceServer, IofUrl, Settings, Topics, device_fields,
    serve,
};
use rumqttc::{AsyncClient, Event, MqttOptions, Packet, QoS};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

/// How long the adapter waits for the broker to take a subscription or a check-in.
const BROKER_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the connector waits before calling IoF again, and for one answer. The suite's
/// time limit covers two retries.
const RETRY: Duration = Duration::from_millis(100);
const RETRY_MAX: Duration = Duration::from_millis(400);
const TIMEOUT: Duration = Duration::from_secs(5);
const KEEP_ALIVE: Duration = Duration::from_secs(30);
const MAX_PACKET_BYTES: usize = 1 << 20;

/// The adapter for the MQTT connector. It speaks the suite's JSON lines on stdin
/// and stdout.
#[derive(Parser)]
struct Arguments {
    /// The broker the connector and the simulated devices use.
    #[arg(long, value_name = "HOST:PORT")]
    broker: String,
}

/// A simulated device: an MQTT client subscribed to its own answers.
struct Device {
    client: AsyncClient,
    /// The broker's acknowledgement of each check-in, in order.
    acknowledged: mpsc::UnboundedReceiver<()>,
    /// What the device server sent the device: a flag set, or `None` for a refusal.
    received: mpsc::UnboundedReceiver<Option<Vec<u8>>>,
}

struct Adapter {
    host: String,
    port: u16,
    /// Makes this run's MQTT client IDs differ from any other run's on the same broker.
    run: String,
    /// This run's topics. The suite runs its checks at the same time, each with its own
    /// adapter, so each run has its own topic root on the shared broker.
    topics: Topics,
    server: Option<DeviceServer>,
    devices: HashMap<String, Device>,
}

impl Adapter {
    async fn start(&mut self, request: &Value) -> Result<Value, String> {
        let settings = Settings {
            iof_url: IofUrl::new(field(request, "iof_url")?)?,
            connector_key: ConnectorKey::new(field(request, "connector_key")?)
                .map_err(|error| format!("connector_key {error}"))?,
            retry: RETRY,
            retry_max: RETRY_MAX,
            timeout: TIMEOUT,
            fields: DeviceFields::new(device_fields),
        };
        let mut server = serve(self.broker(format!("iof-connector-{}", self.run)), settings);
        tokio::time::timeout(BROKER_TIMEOUT, server.subscribed())
            .await
            .map_err(|_| "the connector did not subscribe to check-ins in time".to_owned())?;
        self.server = Some(server);
        Ok(json!({}))
    }

    fn broker(&self, client_id: String) -> Broker {
        Broker {
            host: self.host.clone(),
            port: self.port,
            client_id,
            keep_alive: KEEP_ALIVE,
            max_packet_bytes: MAX_PACKET_BYTES,
            topics: self.topics.clone(),
        }
    }

    async fn device(&mut self, device_id: &str) -> Result<&mut Device, String> {
        if !self.devices.contains_key(device_id) {
            let device = self.connect(device_id).await?;
            self.devices.insert(device_id.to_owned(), device);
        }
        Ok(self.devices.get_mut(device_id).unwrap())
    }

    async fn connect(&self, device_id: &str) -> Result<Device, String> {
        let broker = self.broker(format!("iof-device-{}-{device_id}", self.run));
        let mut options = MqttOptions::new(broker.client_id, broker.host, broker.port);
        options
            .set_keep_alive(broker.keep_alive)
            .set_max_packet_size(broker.max_packet_bytes, broker.max_packet_bytes);
        let (client, mut events) = AsyncClient::new(options, 16);
        let (subscribed_tx, mut subscribed) = mpsc::unbounded_channel();
        let (acknowledged_tx, acknowledged) = mpsc::unbounded_channel();
        let (received_tx, received) = mpsc::unbounded_channel();
        let flag_set = self.topics.flag_set(device_id);
        let refusal = self.topics.refusal(device_id);
        client
            .subscribe(&flag_set, QoS::AtLeastOnce)
            .await
            .map_err(|error| error.to_string())?;
        client
            .subscribe(&refusal, QoS::AtLeastOnce)
            .await
            .map_err(|error| error.to_string())?;
        tokio::spawn(async move {
            loop {
                match events.poll().await {
                    Ok(Event::Incoming(Packet::SubAck(_))) => {
                        let _ = subscribed_tx.send(());
                    }
                    Ok(Event::Incoming(Packet::PubAck(_))) => {
                        let _ = acknowledged_tx.send(());
                    }
                    Ok(Event::Incoming(Packet::Publish(publish))) => {
                        let message = if publish.topic == flag_set {
                            Some(publish.payload.to_vec())
                        } else if publish.topic == refusal {
                            None
                        } else {
                            continue;
                        };
                        let _ = received_tx.send(message);
                    }
                    Ok(_) => {}
                    Err(error) => {
                        eprintln!("iof-mqtt-adapter: a device lost the broker ({error})");
                        tokio::time::sleep(RETRY).await;
                    }
                }
            }
        });
        for _ in 0..2 {
            tokio::time::timeout(BROKER_TIMEOUT, subscribed.recv())
                .await
                .map_err(|_| "the broker did not take the device's subscription in time")?;
        }
        Ok(Device {
            client,
            acknowledged,
            received,
        })
    }

    async fn device_send(&mut self, request: &Value) -> Result<Value, String> {
        let report = match request.get("report") {
            None | Some(Value::Null) => Vec::new(),
            Some(report) => hex::decode(report.as_str().ok_or("report is not a string")?)
                .map_err(|error| format!("report is not hex: {error}"))?,
        };
        let device_id = field(request, "device_id")?.to_owned();
        let check_in = self.topics.check_in(&device_id);
        let device = self.device(&device_id).await?;
        device
            .client
            .publish(check_in, QoS::AtLeastOnce, false, report)
            .await
            .map_err(|error| error.to_string())?;
        // The broker's acknowledgement means the device server has the check-in.
        tokio::time::timeout(BROKER_TIMEOUT, device.acknowledged.recv())
            .await
            .map_err(|_| "the broker did not acknowledge the check-in in time")?;
        Ok(json!({}))
    }

    async fn device_receive(&mut self, request: &Value) -> Result<Value, String> {
        let timeout = request
            .get("timeout_ms")
            .and_then(Value::as_u64)
            .ok_or("timeout_ms is not a whole number")?;
        let device_id = field(request, "device_id")?.to_owned();
        let device = self.device(&device_id).await?;
        Ok(
            match tokio::time::timeout(Duration::from_millis(timeout), device.received.recv()).await
            {
                Ok(Some(Some(flag_set))) => {
                    json!({"received": "set", "flag_set": hex::encode(flag_set)})
                }
                Ok(Some(None)) => json!({"received": "refusal"}),
                Ok(None) | Err(_) => json!({"received": "nothing"}),
            },
        )
    }

    async fn stop(&mut self) -> Result<Value, String> {
        if let Some(server) = self.server.take() {
            server.stop().await;
        }
        Ok(json!({}))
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
    let arguments = Arguments::parse();
    let Some((host, port)) = arguments
        .broker
        .rsplit_once(':')
        .and_then(|(host, port)| Some((host.to_owned(), port.parse().ok()?)))
    else {
        eprintln!(
            "iof-mqtt-adapter: --broker {:?} is not HOST:PORT",
            arguments.broker
        );
        return ExitCode::from(2);
    };
    let run = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let run = format!("{}-{run}", std::process::id());
    let mut adapter = Adapter {
        host,
        port,
        topics: Topics::new(&format!("iof-conformance/{run}")).expect("the root is two levels"),
        run,
        server: None,
        devices: HashMap::new(),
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
            "start" => adapter.start(&request).await,
            "device_send" => adapter.device_send(&request).await,
            "device_receive" => adapter.device_receive(&request).await,
            "stop" => adapter.stop().await,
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
