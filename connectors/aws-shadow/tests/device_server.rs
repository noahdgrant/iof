//! The connector and the stand-in for the shadow service, through a Mosquitto broker in a
//! container, with a fake IoF. It needs Docker, so it is ignored by default;
//! scripts/check.sh runs it when Docker is running and in CI.

// The MQTT connector's fake IoF and broker, so both crates' tests use the same Mosquitto.
use iof_mqtt_connector::test_support as common;

use std::time::Duration;

use common::{FakeIof, KEY, Request};
use iof_aws_shadow_connector::document::{self, Key};
use iof_aws_shadow_connector::shadow::Shadow;
use iof_aws_shadow_connector::stand_in::{self, Service, StandIn};
use iof_aws_shadow_connector::{Broker, DeviceServer, Documents, device_fields, serve};
use iof_mqtt_connector::{ConnectorKey, DeviceFields, Fields, IofUrl, Settings};
use rumqttc::{AsyncClient, Event, MqttOptions, Packet, QoS, SubscribeFilter};
use serde_json::Value;
use tokio::sync::mpsc;

/// How long a test waits for the broker or the connector before it fails.
const LIMIT: Duration = Duration::from_secs(10);

fn broker(address: &str, client_id: &str) -> Broker {
    let (host, port) = address.rsplit_once(':').unwrap();
    Broker {
        host: host.to_owned(),
        port: port.parse().unwrap(),
        client_id: client_id.to_owned(),
        keep_alive: Duration::from_secs(30),
        tls: None,
    }
}

fn key() -> Key {
    Key::new("iof").unwrap()
}

fn settings(iof_url: &str, fields: DeviceFields) -> Settings {
    Settings {
        iof_url: IofUrl::new(iof_url).unwrap(),
        connector_key: ConnectorKey::new(KEY).unwrap(),
        retry: Duration::from_millis(100),
        retry_max: Duration::from_millis(400),
        timeout: Duration::from_secs(5),
        fields,
    }
}

/// The stand-in and the connector for `shadow`, both subscribed.
async fn start(
    address: &str,
    shadow: &Shadow,
    iof: &FakeIof,
    max_document_bytes: usize,
    service_max: Option<usize>,
    fields: DeviceFields,
) -> (StandIn, DeviceServer) {
    let mut service = stand_in::serve(
        broker(address, "stand-in"),
        Service {
            only: None,
            max_document_bytes: service_max,
        },
    );
    tokio::time::timeout(LIMIT, service.subscribed())
        .await
        .unwrap();
    let documents = Documents {
        shadow: shadow.clone(),
        key: key(),
        max_document_bytes,
    };
    let mut server = serve(
        broker(address, "connector"),
        documents,
        settings(&iof.url, fields),
    );
    tokio::time::timeout(LIMIT, server.subscribed())
        .await
        .unwrap();
    (service, server)
}

/// A device on the broker, subscribed to its shadow's answers: the client, and each message
/// on them as its topic's suffix and its document.
struct Device {
    client: AsyncClient,
    shadow: Shadow,
    messages: mpsc::UnboundedReceiver<(String, Value)>,
    check_ins: u32,
}

impl Device {
    async fn connect(address: &str, shadow: &Shadow) -> Device {
        let (host, port) = address.rsplit_once(':').unwrap();
        let mut options = MqttOptions::new("device-a", host, port.parse().unwrap());
        options.set_max_packet_size(1 << 20, 1 << 20);
        let (client, mut events) = AsyncClient::new(options, 16);
        let (messages_tx, messages) = mpsc::unbounded_channel();
        let (subscribed_tx, mut subscribed) = mpsc::unbounded_channel();
        let watched = shadow.clone();
        tokio::spawn(async move {
            while let Ok(event) = events.poll().await {
                match event {
                    Event::Incoming(Packet::SubAck(_)) => {
                        let _ = subscribed_tx.send(());
                    }
                    Event::Incoming(Packet::Publish(publish)) => {
                        let (_, suffix) = watched.parse(&publish.topic).unwrap();
                        let document = serde_json::from_slice(&publish.payload).unwrap();
                        let _ = messages_tx.send((suffix.to_owned(), document));
                    }
                    _ => {}
                }
            }
        });
        let filters = ["update/delta", "update/accepted", "update/rejected"]
            .map(|suffix| SubscribeFilter::new(shadow.topic("a", suffix), QoS::AtLeastOnce));
        client.subscribe_many(filters).await.unwrap();
        tokio::time::timeout(LIMIT, subscribed.recv())
            .await
            .unwrap();
        Device {
            client,
            shadow: shadow.clone(),
            messages,
            check_ins: 0,
        }
    }

    /// Checks in with `report`, and waits until the service accepts it.
    async fn check_in(&mut self, report: Option<&[u8]>) {
        self.check_ins += 1;
        let token = format!("a-{}", self.check_ins);
        self.client
            .publish(
                self.shadow.topic("a", "update"),
                QoS::AtLeastOnce,
                false,
                document::reported(&key(), report, &token),
            )
            .await
            .unwrap();
        self.next(|suffix, document| {
            suffix == "update/accepted" && document["clientToken"] == token
        })
        .await;
    }

    /// Waits for the next message `matches` takes, and returns its document.
    async fn next(&mut self, matches: impl Fn(&str, &Value) -> bool) -> Value {
        tokio::time::timeout(LIMIT, async {
            loop {
                let (suffix, document) = self
                    .messages
                    .recv()
                    .await
                    .expect("the device lost the broker");
                if matches(&suffix, &document) {
                    return document;
                }
            }
        })
        .await
        .expect("the device did not get what it waited for")
    }

    /// Waits for the next delta that carries IoF's key, and returns its value.
    async fn delta(&mut self) -> Value {
        self.next(|suffix, document| {
            suffix == "update/delta" && document["state"].get("iof").is_some()
        })
        .await["state"]["iof"]
            .clone()
    }
}

fn request(body: &str) -> Request {
    Request {
        line: "POST /connector/v1/devices/a/check-ins HTTP/1.1".to_owned(),
        authorization: format!("Bearer {KEY}"),
        body: body.to_owned(),
    }
}

/// A report goes from the device's update, through the stand-in's accepted document and the
/// connector, to IoF, and IoF's set comes back on the delta. Then a report IoF refuses gets
/// a refusal.
async fn a_report_reaches_iof_and_the_set_the_device(shadow: Shadow) {
    let mosquitto = common::Broker::start();
    let iof = FakeIof::start(vec![
        Some((200, r#"{"flag_set":"AQID"}"#)),
        Some((400, r#"{"error":"the report is malformed"}"#)),
    ])
    .await;
    let (service, server) = start(
        &mosquitto.address,
        &shadow,
        &iof,
        8192,
        None,
        DeviceFields::new(device_fields),
    )
    .await;
    let mut device = Device::connect(&mosquitto.address, &shadow).await;

    device.check_in(Some(&[9, 8])).await;
    assert_eq!(device.delta().await, "AQID");
    device.check_in(Some(&[7])).await;
    // The service publishes the delta again after the report, so the refusal is the first
    // delta that differs.
    let refusal = device
        .next(|suffix, document| suffix == "update/delta" && document["state"]["iof"] != "AQID")
        .await;
    assert_eq!(refusal["state"]["iof"], "");
    server.stop().await;
    service.stop().await;
    assert_eq!(
        iof.requests(),
        [
            request(r#"{"report":"CQg="}"#),
            request(r#"{"report":"Bw=="}"#)
        ]
    );
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn a_classic_shadow_carries_the_report_and_the_set() {
    a_report_reaches_iof_and_the_set_the_device(Shadow::Classic).await;
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn a_named_shadow_carries_the_report_and_the_set() {
    a_report_reaches_iof_and_the_set_the_device(Shadow::named("iof").unwrap()).await;
}

/// The place to give a device's fields (IOF-350): the connector sends what it returns.
#[tokio::test]
#[ignore = "needs Docker"]
async fn the_connector_sends_the_fields_it_is_given() {
    let mosquitto = common::Broker::start();
    let shadow = Shadow::named("iof").unwrap();
    let iof = FakeIof::start(vec![Some((200, r#"{"flag_set":"AQID"}"#))]).await;
    let fields = DeviceFields::new(|device_id| {
        Some(Fields::from([(
            "tier".to_owned(),
            format!("gold-{device_id}"),
        )]))
    });
    let (service, server) = start(&mosquitto.address, &shadow, &iof, 8192, None, fields).await;
    let mut device = Device::connect(&mosquitto.address, &shadow).await;
    device.check_in(None).await;
    assert_eq!(device.delta().await, "AQID");
    server.stop().await;
    service.stop().await;
    assert_eq!(iof.requests(), [request(r#"{"fields":{"tier":"gold-a"}}"#)]);
}

/// A set whose document is over --max-document-bytes is not written, so the device's next
/// delta is the next set. One over the service's own limit is written and rejected.
#[tokio::test]
#[ignore = "needs Docker"]
async fn a_set_that_does_not_fit_is_not_written() {
    let mosquitto = common::Broker::start();
    let shadow = Shadow::named("iof").unwrap();
    // A 100-byte set's document is 198 bytes: 136 of base64 and 62 around it.
    let large = format!(r#"{{"flag_set":"{}"}}"#, "A".repeat(136));
    let large: &'static str = Box::leak(large.into_boxed_str());
    let iof = FakeIof::start(vec![
        Some((200, large)),
        Some((200, r#"{"flag_set":"AQID"}"#)),
        Some((200, large)),
        Some((200, r#"{"flag_set":"BAUG"}"#)),
    ])
    .await;
    let (service, server) = start(
        &mosquitto.address,
        &shadow,
        &iof,
        197,
        None,
        DeviceFields::new(device_fields),
    )
    .await;
    let mut device = Device::connect(&mosquitto.address, &shadow).await;
    device.check_in(None).await;
    device.check_in(Some(&[1])).await;
    assert_eq!(device.delta().await, "AQID");
    server.stop().await;
    service.stop().await;

    // The connector takes the document, and the service rejects it.
    let (service, server) = start(
        &mosquitto.address,
        &shadow,
        &iof,
        8192,
        Some(197),
        DeviceFields::new(device_fields),
    )
    .await;
    device.check_in(Some(&[2])).await;
    let rejected = device
        .next(|suffix, document| {
            suffix == "update/rejected" && document["clientToken"] == "iof-connector"
        })
        .await;
    assert_eq!(rejected["code"], 413);
    device.check_in(Some(&[3])).await;
    assert_eq!(
        device
            .next(|suffix, document| suffix == "update/delta" && document["state"]["iof"] == "BAUG")
            .await["state"]["iof"],
        "BAUG"
    );
    server.stop().await;
    service.stop().await;
    assert_eq!(iof.requests().len(), 4);
}
