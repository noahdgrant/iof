//! The connector's side of the broker, through a Mosquitto broker in a container. It needs
//! Docker, so it is ignored by default; scripts/check.sh runs it when Docker is running and
//! in CI.

use iof_mqtt_connector::test_support as common;

use std::time::Duration;

use common::{Broker, FakeIof, KEY, Request};
use iof_mqtt_connector::{
    ConnectorKey, DeviceFields, IofUrl, Settings, Topics, device_fields, serve,
};
use rumqttc::{AsyncClient, Event, MqttOptions, Packet, QoS};
use tokio::sync::mpsc;

/// How long a test waits for the broker or the connector before it fails.
const LIMIT: Duration = Duration::from_secs(10);

fn broker(address: &str, client_id: &str) -> iof_mqtt_connector::Broker {
    let (host, port) = address.rsplit_once(':').unwrap();
    iof_mqtt_connector::Broker {
        host: host.to_owned(),
        port: port.parse().unwrap(),
        client_id: client_id.to_owned(),
        keep_alive: Duration::from_secs(30),
        max_packet_bytes: 1 << 16,
        topics: Topics::new("iof").unwrap(),
    }
}

fn settings(iof_url: &str) -> Settings {
    Settings {
        iof_url: IofUrl::new(iof_url).unwrap(),
        connector_key: ConnectorKey::new(KEY).unwrap(),
        retry: Duration::from_millis(100),
        retry_max: Duration::from_millis(400),
        timeout: Duration::from_secs(5),
        fields: DeviceFields::new(device_fields),
    }
}

/// A device on the broker: its client, and every packet the broker sends it.
async fn device(address: &str) -> (AsyncClient, mpsc::UnboundedReceiver<Packet>) {
    let (host, port) = address.rsplit_once(':').unwrap();
    let mut options = MqttOptions::new("device-a", host, port.parse().unwrap());
    // Lets the device send a check-in larger than the connector's limit.
    options.set_max_packet_size(1 << 20, 1 << 20);
    let (client, mut events) = AsyncClient::new(options, 16);
    let (packets, received) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok(event) = events.poll().await {
            if let Event::Incoming(packet) = event {
                let _ = packets.send(packet);
            }
        }
    });
    (client, received)
}

/// Waits for the next packet `matches` takes.
async fn next(packets: &mut mpsc::UnboundedReceiver<Packet>, matches: fn(&Packet) -> bool) {
    tokio::time::timeout(LIMIT, async {
        while !matches(&packets.recv().await.expect("the device lost the broker")) {}
    })
    .await
    .expect("the broker did not send the device what it waited for");
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn check_ins_wait_at_the_broker_while_the_connector_is_away() {
    let mosquitto = Broker::start();
    let iof = FakeIof::start(vec![
        Some((200, r#"{"flag_set":null}"#)),
        Some((400, r#"{"error":"the report is malformed"}"#)),
        Some((200, "{}")),
    ])
    .await;

    // The connector subscribes, and leaves the broker keeping its session.
    let mut server = serve(broker(&mosquitto.address, "connector"), settings(&iof.url));
    tokio::time::timeout(LIMIT, server.subscribed())
        .await
        .unwrap();
    server.stop().await;

    let (device, mut packets) = device(&mosquitto.address).await;
    device
        .subscribe("iof/a/refusal", QoS::AtLeastOnce)
        .await
        .unwrap();
    next(&mut packets, |packet| matches!(packet, Packet::SubAck(_))).await;
    // A device ID a URL would drop, then a check-in with nothing to report, then a report.
    for (topic, payload) in [
        ("iof/../check-in", vec![9]),
        ("iof/a/check-in", vec![]),
        ("iof/a/check-in", vec![1]),
    ] {
        device
            .publish(topic, QoS::AtLeastOnce, false, payload)
            .await
            .unwrap();
        next(&mut packets, |packet| matches!(packet, Packet::PubAck(_))).await;
    }

    let server = serve(broker(&mosquitto.address, "connector"), settings(&iof.url));
    next(&mut packets, |packet| {
        matches!(packet, Packet::Publish(publish)
            if publish.topic == "iof/a/refusal" && publish.payload.is_empty())
    })
    .await;
    server.stop().await;

    let request = |body: &str| Request {
        line: "POST /connector/v1/devices/a/check-ins HTTP/1.1".to_owned(),
        authorization: format!("Bearer {KEY}"),
        body: body.to_owned(),
    };
    assert_eq!(
        iof.requests(),
        [request("{}"), request(r#"{"report":"AQ=="}"#)]
    );
}

#[tokio::test]
#[ignore = "needs Docker"]
async fn check_in_larger_than_the_limit_is_dropped_and_the_next_goes_on() {
    let mosquitto = Broker::start();
    let iof = FakeIof::start(vec![Some((200, r#"{"flag_set":"AQID"}"#))]).await;
    let mut server = serve(broker(&mosquitto.address, "connector"), settings(&iof.url));
    tokio::time::timeout(LIMIT, server.subscribed())
        .await
        .unwrap();

    let (device, mut packets) = device(&mosquitto.address).await;
    device
        .subscribe("iof/a/flag-set", QoS::AtLeastOnce)
        .await
        .unwrap();
    next(&mut packets, |packet| matches!(packet, Packet::SubAck(_))).await;
    // The broker takes a packet larger than the connector's limit of 1 << 16 bytes.
    for payload in [vec![7; 1 << 17], vec![1]] {
        device
            .publish("iof/a/check-in", QoS::AtLeastOnce, false, payload)
            .await
            .unwrap();
        next(&mut packets, |packet| matches!(packet, Packet::PubAck(_))).await;
    }

    next(&mut packets, |packet| {
        matches!(packet, Packet::Publish(publish)
            if publish.topic == "iof/a/flag-set" && publish.payload[..] == [1, 2, 3])
    })
    .await;
    server.stop().await;
    assert_eq!(iof.bodies(), [r#"{"report":"AQ=="}"#]);
}
