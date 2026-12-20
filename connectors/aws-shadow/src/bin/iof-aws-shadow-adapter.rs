//! The adapter the connector conformance suite drives (tests/conformance/README.md). It
//! runs the connector in this process against the broker it is given, and the stand-in for
//! the shadow service too unless told not to, and simulates each device as an MQTT client
//! of that broker that keeps its shadow as the agent's transport does.

use std::collections::HashMap;
use std::process::ExitCode;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use clap::Parser;
use iof_aws_shadow_connector::cli::{TlsArgs, address};
use iof_aws_shadow_connector::document::{self, Key};
use iof_aws_shadow_connector::shadow::Shadow;
use iof_aws_shadow_connector::stand_in::{self, Service, StandIn};
use iof_aws_shadow_connector::{Broker, DeviceServer, Documents, Tls, device_fields, serve};
use iof_mqtt_connector::{ConnectorKey, DeviceFields, IofUrl, Settings};
use rumqttc::{AsyncClient, Event, MqttOptions, Packet, QoS, SubscribeFilter};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

/// How long the adapter waits for the broker to take a subscription, or the shadow service
/// to accept a check-in.
const BROKER_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the connector waits before calling IoF again, and for one answer. The suite's
/// time limit covers two retries.
const RETRY: Duration = Duration::from_millis(100);
const RETRY_MAX: Duration = Duration::from_millis(400);
const TIMEOUT: Duration = Duration::from_secs(5);
const KEEP_ALIVE: Duration = Duration::from_secs(30);
/// Far above any set the suite sends, and within AWS's quota.
const MAX_DOCUMENT_BYTES: usize = 8000;

/// The adapter for the AWS IoT Device Shadow connector. It speaks the suite's JSON lines
/// on stdin and stdout.
#[derive(Parser)]
struct Arguments {
    /// The broker the connector and the simulated devices use
    #[arg(long, value_name = "HOST:PORT", value_parser = address)]
    broker: (String, u16),
    /// The broker plays the shadow service itself, as AWS IoT does, so no stand-in runs
    #[arg(long)]
    no_stand_in: bool,
    #[command(flatten)]
    tls: TlsArgs,
}

/// A simulated device: an MQTT client subscribed to its shadow's delta and accepted topics.
struct Device {
    client: AsyncClient,
    /// The `clientToken` of each accepted update of the device's shadow, in order.
    accepted: mpsc::UnboundedReceiver<Option<String>>,
    /// What the delta carried that the device takes: a set, or `None` for a refusal.
    received: mpsc::UnboundedReceiver<Option<Vec<u8>>>,
    check_ins: u64,
}

struct Adapter {
    host: String,
    port: u16,
    tls: Option<Tls>,
    stand_in: bool,
    /// Makes this run's client IDs differ from any other run's on the same broker.
    run: String,
    /// This run's shadow. The suite runs its checks at the same time, each with its own
    /// adapter, so each run has a shadow name of its own.
    shadow: Shadow,
    key: Key,
    server: Option<DeviceServer>,
    service: Option<StandIn>,
    devices: HashMap<String, Device>,
}

impl Adapter {
    fn broker(&self, client_id: String) -> Broker {
        Broker {
            host: self.host.clone(),
            port: self.port,
            client_id,
            keep_alive: KEEP_ALIVE,
            tls: self.tls.clone(),
        }
    }

    async fn start(&mut self, request: &Value) -> Result<Value, String> {
        if self.stand_in {
            let mut service = stand_in::serve(
                self.broker(format!("iof-stand-in-{}", self.run)),
                Service {
                    only: Some(self.shadow.clone()),
                    max_document_bytes: None,
                },
            );
            tokio::time::timeout(BROKER_TIMEOUT, service.subscribed())
                .await
                .map_err(|_| "the stand-in did not subscribe in time".to_owned())?;
            self.service = Some(service);
        }
        let settings = Settings {
            iof_url: IofUrl::new(field(request, "iof_url")?)?,
            connector_key: ConnectorKey::new(field(request, "connector_key")?)
                .map_err(|error| format!("connector_key {error}"))?,
            retry: RETRY,
            retry_max: RETRY_MAX,
            timeout: TIMEOUT,
            fields: DeviceFields::new(device_fields),
        };
        let documents = Documents {
            shadow: self.shadow.clone(),
            key: self.key.clone(),
            max_document_bytes: MAX_DOCUMENT_BYTES,
        };
        let mut server = serve(
            self.broker(format!("iof-connector-{}", self.run)),
            documents,
            settings,
        );
        tokio::time::timeout(BROKER_TIMEOUT, server.subscribed())
            .await
            .map_err(|_| "the connector did not subscribe to the shadows in time".to_owned())?;
        self.server = Some(server);
        Ok(json!({}))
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
            .set_max_packet_size(1 << 20, 1 << 20);
        if let Some(tls) = &self.tls {
            options.set_transport(tls.transport());
        }
        let (client, mut events) = AsyncClient::new(options, 16);
        let (subscribed_tx, mut subscribed) = mpsc::unbounded_channel();
        let (accepted_tx, accepted) = mpsc::unbounded_channel();
        let (received_tx, received) = mpsc::unbounded_channel();
        let delta = self.shadow.topic(device_id, "update/delta");
        let accepted_topic = self.shadow.topic(device_id, "update/accepted");
        client
            .subscribe_many([
                SubscribeFilter::new(delta.clone(), QoS::AtLeastOnce),
                SubscribeFilter::new(accepted_topic.clone(), QoS::AtLeastOnce),
            ])
            .await
            .map_err(|error| error.to_string())?;
        let key = self.key.clone();
        tokio::spawn(async move {
            // The last message the device took from a delta: the service may publish the
            // same delta again after each report, and the device takes it once, as the
            // agent's transport does.
            let mut last: Option<Option<Vec<u8>>> = None;
            loop {
                match events.poll().await {
                    Ok(Event::Incoming(Packet::SubAck(_))) => {
                        let _ = subscribed_tx.send(());
                    }
                    Ok(Event::Incoming(Packet::Publish(publish))) => {
                        if publish.topic == accepted_topic {
                            let _ = accepted_tx.send(document::token(&publish.payload));
                        } else if publish.topic == delta {
                            match document::delta(&publish.payload, &key) {
                                Ok(Some(message)) if last.as_ref() != Some(&message) => {
                                    last = Some(message.clone());
                                    let _ = received_tx.send(message);
                                }
                                Ok(_) => {}
                                Err(why) => eprintln!("iof-aws-shadow-adapter: a delta {why}"),
                            }
                        }
                    }
                    Ok(_) => {}
                    Err(error) => {
                        eprintln!("iof-aws-shadow-adapter: a device lost the broker ({error})");
                        tokio::time::sleep(RETRY).await;
                    }
                }
            }
        });
        tokio::time::timeout(BROKER_TIMEOUT, subscribed.recv())
            .await
            .map_err(|_| "the broker did not take the device's subscriptions in time")?;
        Ok(Device {
            client,
            accepted,
            received,
            check_ins: 0,
        })
    }

    async fn device_send(&mut self, request: &Value) -> Result<Value, String> {
        let report = match request.get("report") {
            None | Some(Value::Null) => None,
            Some(report) => Some(
                hex::decode(report.as_str().ok_or("report is not a string")?)
                    .map_err(|error| format!("report is not hex: {error}"))?,
            ),
        };
        let device_id = field(request, "device_id")?.to_owned();
        let update = self.shadow.topic(&device_id, "update");
        let key = self.key.clone();
        let device = self.device(&device_id).await?;
        device.check_ins += 1;
        let token = format!("{device_id}-{}", device.check_ins);
        device
            .client
            .publish(
                update,
                QoS::AtLeastOnce,
                false,
                document::reported(&key, report.as_deref(), &token),
            )
            .await
            .map_err(|error| error.to_string())?;
        // The service accepting the update, with the device's token, means the device server
        // has the check-in.
        tokio::time::timeout(BROKER_TIMEOUT, async {
            while let Some(accepted) = device.accepted.recv().await {
                if accepted.as_deref() == Some(token.as_str()) {
                    return;
                }
            }
        })
        .await
        .map_err(|_| "the shadow service did not accept the check-in in time")?;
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
        if let Some(service) = self.service.take() {
            service.stop().await;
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
    let tls = match arguments.tls.tls() {
        Ok(tls) => tls,
        Err(error) => {
            eprintln!("iof-aws-shadow-adapter: {error}");
            return ExitCode::from(2);
        }
    };
    let run = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let run = format!("{}-{run}", std::process::id());
    let (host, port) = arguments.broker;
    let mut adapter = Adapter {
        host,
        port,
        tls,
        stand_in: !arguments.no_stand_in,
        shadow: Shadow::named(&format!("iof-conformance-{run}")).expect("one topic level"),
        key: Key::new("iof").expect("a key"),
        run,
        server: None,
        service: None,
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
