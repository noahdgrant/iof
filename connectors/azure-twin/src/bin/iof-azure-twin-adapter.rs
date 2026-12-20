//! The adapter the connector conformance suite drives (tests/conformance/README.md). It runs
//! the connector in this process. By default the hub is the stand-in, in process too: the
//! connector reads its change feed and writes its twins over its REST API, and each device
//! patches its reported properties and takes its desired patches as IoT Hub has them. With
//! --hub it runs against a real hub instead, for scripts/try-against-azure.sh only: each
//! device is an MQTT client of the hub, and the connector reads Event Hubs.

use std::collections::HashMap;
use std::process::ExitCode;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use clap::Parser;
use iof_azure_twin_connector::cli::{EVENTS_CONNECTION_STRING, HUB_CONNECTION_STRING, secret};
use iof_azure_twin_connector::document::{self, CheckIn, Key};
use iof_azure_twin_connector::event_hubs::EventHubs;
use iof_azure_twin_connector::feed::Checkpoint;
use iof_azure_twin_connector::hub::Hub as Sas;
use iof_azure_twin_connector::stand_in::{self, Hub};
use iof_azure_twin_connector::twins::RestTwins;
use iof_azure_twin_connector::{DeviceServer, Documents, device_fields, serve};
use iof_mqtt_connector::{ConnectorKey, DeviceFields, IofUrl, Settings};
use rumqttc::{AsyncClient, Event, MqttOptions, Packet, QoS, SubscribeFilter, Transport};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

/// How long the adapter waits for the hub to take a subscription or a reported patch.
const HUB_TIMEOUT: Duration = Duration::from_secs(20);
/// How long the connector waits before calling IoF or the hub again, and for one answer.
/// The suite's time limit covers two retries.
const RETRY: Duration = Duration::from_millis(100);
const RETRY_MAX: Duration = Duration::from_millis(400);
const TIMEOUT: Duration = Duration::from_secs(5);
/// Far above any set the suite sends, and within IoT Hub's limits on a property.
const MAX_DESIRED_BYTES: usize = 2048;
/// How long a device's signature lasts on a real hub.
const SIGNATURE_LIFETIME: u64 = 3600;
/// How long a new Event Hubs reader may take to attach, before which it misses events.
const FEED_SETTLES: Duration = Duration::from_secs(10);
const API_VERSION: &str = "2021-04-12";

/// The adapter for the Azure IoT Hub device twin connector. It speaks the suite's JSON lines
/// on stdin and stdout.
#[derive(Parser)]
struct Arguments {
    /// Run against a real hub: the devices conformance-a and conformance-b must be in its
    /// registry, IOTHUB_CONNECTION_STRING must be a policy's with ServiceConnect and
    /// DeviceConnect, and EVENTHUB_CONNECTION_STRING the built-in endpoint's
    #[arg(long, requires = "consumer_group")]
    hub: bool,
    /// The consumer group the connector reads in, with --hub
    #[arg(long, value_name = "NAME", requires = "hub")]
    consumer_group: Option<String>,
}

/// A simulated device: what the hub's desired patches carried that it takes, a set or
/// `None` for a refusal, and for a device on a real hub its MQTT client.
struct Device {
    received: mpsc::UnboundedReceiver<CheckIn>,
    mqtt: Option<Mqtt>,
    check_ins: u64,
}

/// A device's connection to a real hub, and the `$rid` of each reported patch the hub took.
struct Mqtt {
    client: AsyncClient,
    taken: mpsc::UnboundedReceiver<String>,
}

enum Target {
    StandIn(Hub),
    Real { sas: Sas, consumer_group: String },
}

struct Adapter {
    target: Target,
    /// This run's twin property. The suite's checks share their devices, so each run has a
    /// key of its own.
    key: Key,
    run: String,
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
        let documents = Documents {
            key: self.key.clone(),
            max_desired_bytes: MAX_DESIRED_BYTES,
        };
        let server = match &self.target {
            Target::StandIn(hub) => {
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                    .await
                    .map_err(|error| format!("cannot listen: {error}"))?;
                let url = format!(
                    "http://{}",
                    listener.local_addr().map_err(|error| error.to_string())?
                );
                let sas = stand_in_sas();
                stand_in::serve_http(hub.clone(), sas.clone(), listener);
                let twins = RestTwins::new(&url, sas, RETRY, RETRY_MAX, TIMEOUT)?;
                serve(hub.feed(), twins, documents, settings)
            }
            Target::Real {
                sas,
                consumer_group,
            } => {
                let checkpoint =
                    std::env::temp_dir().join(format!("iof-azure-twin-adapter-{}.json", self.run));
                let feed = EventHubs::open(
                    &secret(EVENTS_CONNECTION_STRING)?,
                    consumer_group,
                    Checkpoint::load(&checkpoint)?,
                    RETRY,
                )
                .await?;
                let url = format!("https://{}", sas.host());
                let twins = RestTwins::new(&url, sas.clone(), RETRY, RETRY_MAX, TIMEOUT)?;
                let server = serve(feed, twins, documents, settings);
                tokio::time::sleep(FEED_SETTLES).await;
                server
            }
        };
        self.server = Some(server);
        Ok(json!({}))
    }

    async fn device(&mut self, device_id: &str) -> Result<&mut Device, String> {
        if !self.devices.contains_key(device_id) {
            let device = match &self.target {
                Target::StandIn(hub) => in_process(hub, device_id, &self.key),
                Target::Real { sas, .. } => connect(sas, device_id, &self.key).await?,
            };
            self.devices.insert(device_id.to_owned(), device);
        }
        Ok(self.devices.get_mut(device_id).unwrap())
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
        let key = self.key.clone();
        let hub = match &self.target {
            Target::StandIn(hub) => Some(hub.clone()),
            Target::Real { .. } => None,
        };
        let device = self.device(&device_id).await?;
        device.check_ins += 1;
        // The $rid, also the patch's token, as the agent's transport sends them.
        let rid = device.check_ins.to_string();
        let patch = document::reported(&key, report.as_deref(), &rid);
        match (&mut device.mqtt, hub) {
            (_, Some(hub)) => {
                hub.report(&device_id, &patch)
                    .map_err(|status| format!("the stand-in answered {status}"))?;
            }
            (Some(mqtt), None) => {
                mqtt.client
                    .publish(
                        format!("$iothub/twin/PATCH/properties/reported/?$rid={rid}"),
                        QoS::AtMostOnce,
                        false,
                        patch,
                    )
                    .await
                    .map_err(|error| error.to_string())?;
                // The hub's 204 for the patch means the change event is on its way.
                tokio::time::timeout(HUB_TIMEOUT, async {
                    while let Some(taken) = mqtt.taken.recv().await {
                        if taken == rid {
                            return;
                        }
                    }
                })
                .await
                .map_err(|_| "the hub did not take the reported patch in time")?;
            }
            (None, None) => unreachable!("a device on a real hub has a connection"),
        }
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
        for (_, device) in self.devices.drain() {
            if let Some(mqtt) = device.mqtt {
                let _ = mqtt.client.disconnect().await;
            }
        }
        Ok(json!({}))
    }
}

/// The key the in-process stand-in and the connector share; nothing outside the process
/// sees it.
fn stand_in_sas() -> Sas {
    Sas::parse(
        "HostName=stand-in.azure-devices.net;SharedAccessKeyName=service;\
         SharedAccessKey=c3RhbmQtaW4ta2V5LW9mLXRoZS1hZGFwdGVy",
    )
    .expect("a connection string")
}

/// A device of the stand-in: it takes each desired patch for it with IoF's key, once, as
/// the agent's transport drops a repeated set.
fn in_process(hub: &Hub, device_id: &str, key: &Key) -> Device {
    let (received_tx, received) = mpsc::unbounded_channel();
    let mut patches = hub.desired_patches();
    let (device_id, key) = (device_id.to_owned(), key.clone());
    tokio::spawn(async move {
        let mut last = None;
        while let Ok((device, patch)) = patches.recv().await {
            if device == device_id {
                take(&patch, &key, &mut last, &received_tx);
            }
        }
    });
    Device {
        received,
        mqtt: None,
        check_ins: 0,
    }
}

/// Takes the message for `key` in a desired patch, unless it is the last one taken.
fn take(
    patch: &[u8],
    key: &Key,
    last: &mut Option<CheckIn>,
    received: &mpsc::UnboundedSender<CheckIn>,
) {
    match document::desired_patch(patch, key) {
        Ok(Some(message)) if last.as_ref() != Some(&message) => {
            *last = Some(message.clone());
            let _ = received.send(message);
        }
        Ok(_) => {}
        Err(why) => eprintln!("iof-azure-twin-adapter: a desired patch {why}"),
    }
}

/// A device of a real hub: an MQTT client over TLS on port 8883, its client ID the device's
/// ID, signed with the policy's key, subscribed to its desired patches and the hub's answers.
async fn connect(sas: &Sas, device_id: &str, key: &Key) -> Result<Device, String> {
    let expiry = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        + SIGNATURE_LIFETIME;
    let mut options = MqttOptions::new(device_id, sas.host(), 8883);
    options
        .set_credentials(
            format!("{}/{device_id}/?api-version={API_VERSION}", sas.host()),
            sas.device_signature(device_id, expiry),
        )
        .set_keep_alive(Duration::from_secs(60))
        .set_clean_session(true)
        .set_transport(Transport::tls_with_default_config());
    let (client, mut events) = AsyncClient::new(options, 16);
    let (subscribed_tx, mut subscribed) = mpsc::unbounded_channel();
    let (taken_tx, taken) = mpsc::unbounded_channel();
    let (received_tx, received) = mpsc::unbounded_channel();
    client
        .subscribe_many([
            SubscribeFilter::new(
                "$iothub/twin/PATCH/properties/desired/#".to_owned(),
                QoS::AtMostOnce,
            ),
            SubscribeFilter::new("$iothub/twin/res/#".to_owned(), QoS::AtMostOnce),
        ])
        .await
        .map_err(|error| error.to_string())?;
    let key = key.clone();
    tokio::spawn(async move {
        let mut last = None;
        loop {
            match events.poll().await {
                Ok(Event::Incoming(Packet::SubAck(_))) => {
                    let _ = subscribed_tx.send(());
                }
                Ok(Event::Incoming(Packet::Publish(publish))) => {
                    if publish
                        .topic
                        .starts_with("$iothub/twin/PATCH/properties/desired/")
                    {
                        take(&publish.payload, &key, &mut last, &received_tx);
                    } else if let Some(rest) = publish.topic.strip_prefix("$iothub/twin/res/2") {
                        let rid = rest
                            .split_once('?')
                            .and_then(|(_, query)| {
                                query.split('&').find_map(|part| part.strip_prefix("$rid="))
                            })
                            .unwrap_or_default();
                        let _ = taken_tx.send(rid.to_owned());
                    } else {
                        eprintln!("iof-azure-twin-adapter: the hub answered {}", publish.topic);
                    }
                }
                Ok(_) => {}
                Err(error) => {
                    eprintln!("iof-azure-twin-adapter: a device lost the hub ({error})");
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
        }
    });
    tokio::time::timeout(HUB_TIMEOUT, subscribed.recv())
        .await
        .map_err(|_| "the hub did not take the device's subscriptions in time")?;
    Ok(Device {
        received,
        mqtt: Some(Mqtt { client, taken }),
        check_ins: 0,
    })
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
    let run = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let run = format!("{}-{run}", std::process::id());
    let target = match (arguments.hub, arguments.consumer_group) {
        (true, Some(consumer_group)) => {
            let sas = secret(HUB_CONNECTION_STRING).and_then(|text| {
                Sas::parse(&text).map_err(|error| format!("{HUB_CONNECTION_STRING}: {error}"))
            });
            match sas {
                Ok(sas) => Target::Real {
                    sas,
                    consumer_group,
                },
                Err(error) => {
                    eprintln!("iof-azure-twin-adapter: {error}");
                    return ExitCode::from(2);
                }
            }
        }
        _ => Target::StandIn(Hub::default()),
    };
    let mut adapter = Adapter {
        target,
        key: Key::new(&format!("iof-conformance-{run}")).expect("a key"),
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
