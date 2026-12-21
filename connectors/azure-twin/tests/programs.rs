//! The two programs as they are run: the stand-in plays IoT Hub's twin topics for one
//! device on a Mosquitto broker in a container, and serves the REST API and the change feed
//! the connector program uses. A device on the broker checks in as the agent's twin mode
//! does, and takes its set from a desired patch and from the full twin. It needs Docker, so
//! it is ignored by default; scripts/check.sh runs it when Docker is running and in CI.

// The MQTT connector's fake IoF and broker, so both crates' tests use the same Mosquitto.
use iof_mqtt_connector::test_support::{Broker, FakeIof};

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use rumqttc::{AsyncClient, Event, MqttOptions, Packet, QoS, SubscribeFilter};
use serde_json::Value;
use tokio::sync::mpsc;

const CONNECTOR: &str = env!("CARGO_BIN_EXE_iof-azure-twin-connector");
const STAND_IN: &str = env!("CARGO_BIN_EXE_iof-azure-twin-stand-in");
const HUB: &str =
    "HostName=fleet.azure-devices.net;SharedAccessKeyName=service;SharedAccessKey=c2VjcmV0LWtleQ==";
const LIMIT: Duration = Duration::from_secs(20);

/// A program that is killed when the test ends.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Starts the stand-in and waits until it says it is subscribed: its URL.
fn stand_in(broker: &str) -> (Running, String) {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut child = Command::new(STAND_IN)
        .args(["--listen", &format!("127.0.0.1:{port}")])
        .args(["--broker", broker, "--device-id", "a"])
        .env("IOTHUB_CONNECTION_STRING", HUB)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stderr = BufReader::new(child.stderr.take().unwrap());
    let mut url = None;
    for line in stderr.lines() {
        let line = line.unwrap();
        if let Some(found) = line.strip_prefix("iof-azure-twin-stand-in: listening on ") {
            url = Some(found.to_owned());
        }
        if line == "iof-azure-twin-stand-in: subscribed" {
            break;
        }
    }
    (
        Running(child),
        url.expect("the stand-in said where it listens"),
    )
}

fn connector(url: &str, iof: &str) -> Running {
    Running(
        Command::new(CONNECTOR)
            .args(["--stand-in-feed", url, "--hub-url", url])
            .args([
                "--key",
                "iof",
                "--max-desired-bytes",
                "4096",
                "--iof-url",
                iof,
            ])
            .args([
                "--retry-ms",
                "100",
                "--retry-max-ms",
                "400",
                "--timeout-ms",
                "5000",
            ])
            .env("IOF_CONNECTOR_KEY", "iof_connector_test-key")
            .env("IOTHUB_CONNECTION_STRING", HUB)
            .spawn()
            .unwrap(),
    )
}

/// The device: an MQTT client subscribed to the twin's topics, and each message on them.
async fn device(broker: &str) -> (AsyncClient, mpsc::UnboundedReceiver<(String, Value)>) {
    let (host, port) = broker.rsplit_once(':').unwrap();
    let options = MqttOptions::new("a", host, port.parse().unwrap());
    let (client, mut events) = AsyncClient::new(options, 16);
    let (messages_tx, messages) = mpsc::unbounded_channel();
    let (subscribed_tx, mut subscribed) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok(event) = events.poll().await {
            match event {
                Event::Incoming(Packet::SubAck(_)) => {
                    let _ = subscribed_tx.send(());
                }
                Event::Incoming(Packet::Publish(publish)) => {
                    let body = serde_json::from_slice(&publish.payload).unwrap_or(Value::Null);
                    let _ = messages_tx.send((publish.topic.clone(), body));
                }
                _ => {}
            }
        }
    });
    client
        .subscribe_many(
            [
                "$iothub/twin/PATCH/properties/desired/#",
                "$iothub/twin/res/#",
            ]
            .map(|filter| SubscribeFilter::new(filter.to_owned(), QoS::AtLeastOnce)),
        )
        .await
        .unwrap();
    tokio::time::timeout(LIMIT, subscribed.recv())
        .await
        .unwrap();
    (client, messages)
}

async fn next(
    messages: &mut mpsc::UnboundedReceiver<(String, Value)>,
    prefix: &str,
) -> (String, Value) {
    tokio::time::timeout(LIMIT, async {
        loop {
            let (topic, body) = messages.recv().await.unwrap();
            if topic.starts_with(prefix) {
                return (topic, body);
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("nothing came on {prefix}"))
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn a_device_s_report_reaches_iof_and_its_set_the_device() {
    let broker = Broker::start();
    let iof = FakeIof::start(vec![Some((200, r#"{"flag_set":"AQID"}"#))]).await;
    let (_stand_in, url) = stand_in(&broker.address);
    let _connector = connector(&url, &iof.url);
    let (client, mut messages) = device(&broker.address).await;

    client
        .publish(
            "$iothub/twin/PATCH/properties/reported/?$rid=1",
            QoS::AtLeastOnce,
            false,
            br#"{"iof":{"report":"CQg=","token":"1"}}"#.to_vec(),
        )
        .await
        .unwrap();
    let (topic, _) = next(&mut messages, "$iothub/twin/res/").await;
    assert_eq!(topic, "$iothub/twin/res/204/?$rid=1&$version=1");
    let (topic, patch) = next(&mut messages, "$iothub/twin/PATCH/properties/desired/").await;
    assert_eq!(topic, "$iothub/twin/PATCH/properties/desired/?$version=1");
    assert_eq!(patch["iof"], "AQID");

    // A device that connects again asks for the full twin, which holds the set.
    client
        .publish(
            "$iothub/twin/GET/?$rid=2",
            QoS::AtLeastOnce,
            false,
            Vec::new(),
        )
        .await
        .unwrap();
    let (topic, twin) = next(&mut messages, "$iothub/twin/res/").await;
    assert_eq!(topic, "$iothub/twin/res/200/?$rid=2");
    assert_eq!(twin["desired"]["iof"], "AQID");
    assert_eq!(twin["reported"]["iof"]["report"], "CQg=");

    // A reported patch that is not an object is refused, as IoT Hub refuses it.
    client
        .publish(
            "$iothub/twin/PATCH/properties/reported/?$rid=3",
            QoS::AtLeastOnce,
            false,
            b"[1]".to_vec(),
        )
        .await
        .unwrap();
    let (topic, _) = next(&mut messages, "$iothub/twin/res/").await;
    assert_eq!(topic, "$iothub/twin/res/400/?$rid=3");
    assert_eq!(iof.bodies(), [r#"{"report":"CQg="}"#]);
}
