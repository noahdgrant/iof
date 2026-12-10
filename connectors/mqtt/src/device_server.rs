//! The connector's side of the broker: it takes every device's check-ins from the broker
//! and publishes IoF's answers back to each device.

use std::time::Duration;

use rumqttc::{AsyncClient, Event, EventLoop, MqttOptions, Packet, QoS, SubscribeReasonCode};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use crate::connector::{Answer, Connector, Refused, Settings, log};
use crate::topic::{DeviceId, Topics};

/// How the connector reaches the broker. Each value depends on the fleet and the broker,
/// so none has a default.
#[derive(Clone, Debug)]
pub struct Broker {
    pub host: String,
    pub port: u16,
    /// The connector's MQTT client ID. The broker keeps the connector's session under it,
    /// so check-ins published while the connector is away wait for it.
    pub client_id: String,
    pub keep_alive: Duration,
    /// The largest MQTT packet the connector sends or passes on to IoF, which bounds a
    /// report and a flag set. A larger check-in is taken from the broker, logged and
    /// dropped.
    pub max_packet_bytes: usize,
    /// The topics devices and the connector use.
    pub topics: Topics,
}

/// A running connector, connected to the broker or trying to be.
pub struct DeviceServer {
    connector: Connector,
    client: AsyncClient,
    subscribed: watch::Receiver<bool>,
    tasks: [JoinHandle<()>; 2],
}

/// Starts the connector against `broker`, calling IoF with `settings`. It must be called
/// from inside a Tokio runtime.
pub fn serve(broker: Broker, settings: Settings) -> DeviceServer {
    let mut options = MqttOptions::new(broker.client_id, broker.host, broker.port);
    // The connector takes any packet MQTT allows. A smaller limit would make it leave the
    // broker on an oversized check-in without acknowledging it, and the broker sends that
    // check-in again first on every reconnection to the kept session, so no other
    // check-in would get through. `step` drops it instead.
    options
        .set_clean_session(false)
        .set_keep_alive(broker.keep_alive)
        .set_max_packet_size(MQTT_MAX_PACKET_BYTES, broker.max_packet_bytes);
    let topics = broker.topics;
    let max_packet_bytes = broker.max_packet_bytes;
    let (client, events) = AsyncClient::new(options, 64);
    let retry = settings.retry;
    let (connector, answers) = Connector::new(settings);
    let (subscribed_tx, subscribed) = watch::channel(false);
    let tasks = [
        tokio::spawn(take_check_ins(
            events,
            client.clone(),
            connector.clone(),
            subscribed_tx,
            topics.clone(),
            max_packet_bytes,
            retry,
        )),
        tokio::spawn(publish_answers(client.clone(), topics, answers)),
    ];
    DeviceServer {
        connector,
        client,
        subscribed,
        tasks,
    }
}

impl DeviceServer {
    /// Waits until the broker has the connector's subscription to check-ins.
    pub async fn subscribed(&mut self) {
        let _ = self.subscribed.wait_for(|subscribed| *subscribed).await;
    }

    /// Stops calling IoF and leaves the broker. Check-ins IoF has not answered are lost.
    pub async fn stop(self) {
        self.connector.stop();
        let _ = self.client.disconnect().await;
        for task in self.tasks {
            task.abort();
        }
    }
}

/// The largest packet MQTT 3.1.1 allows: a fixed header and the largest remaining length.
const MQTT_MAX_PACKET_BYTES: usize = 1 + 4 + 268_435_455;

/// What the connector does about one packet from the broker.
#[derive(Debug, PartialEq)]
enum Step {
    /// Subscribe to every device's check-ins.
    Subscribe,
    /// The broker took the subscription.
    Subscribed,
    /// The broker refused the subscription, as one with ACLs does when the connector's
    /// are wrong.
    Refused,
    /// Pass a check-in to IoF.
    CheckIn(DeviceId, Option<Vec<u8>>),
    /// Log a message on a topic that is not a check-in topic, and drop it.
    NotCheckIn(String),
    /// Log a check-in from a topic level that cannot be a device ID, and drop it.
    UnusableDeviceId(String),
    /// Log a check-in in a packet larger than the operator's limit, and drop it.
    TooLarge {
        topic: String,
        bytes: usize,
    },
    Nothing,
}

/// Decides what the connector does about `packet`, taking check-ins in packets of up to
/// `max_packet_bytes`.
fn step(topics: &Topics, max_packet_bytes: usize, packet: Packet) -> Step {
    match packet {
        // Subscribes even when the broker kept the session: the kept subscription may be
        // under another topic root, and subscribing again to the same filter is harmless.
        Packet::ConnAck(_) => Step::Subscribe,
        Packet::SubAck(ack) => {
            if ack
                .return_codes
                .iter()
                .all(|code| matches!(code, SubscribeReasonCode::Success(_)))
            {
                Step::Subscribed
            } else {
                Step::Refused
            }
        }
        Packet::Publish(publish) => {
            let Some(level) = topics.check_in_level(&publish.topic) else {
                return Step::NotCheckIn(publish.topic);
            };
            let Some(device_id) = DeviceId::new(level) else {
                return Step::UnusableDeviceId(level.to_owned());
            };
            if publish.size() > max_packet_bytes {
                return Step::TooLarge {
                    bytes: publish.size(),
                    topic: publish.topic,
                };
            }
            // An empty payload is a check-in with nothing to report.
            Step::CheckIn(
                device_id,
                (!publish.payload.is_empty()).then(|| publish.payload.to_vec()),
            )
        }
        _ => Step::Nothing,
    }
}

async fn take_check_ins(
    mut events: EventLoop,
    client: AsyncClient,
    connector: Connector,
    subscribed: watch::Sender<bool>,
    topics: Topics,
    max_packet_bytes: usize,
    retry: Duration,
) {
    loop {
        let packet = match events.poll().await {
            Ok(Event::Incoming(packet)) => packet,
            Ok(Event::Outgoing(_)) => continue,
            Err(error) => {
                // The next poll connects again.
                log(&format!(
                    "lost the broker ({error}); will try again in {} ms",
                    retry.as_millis()
                ));
                tokio::time::sleep(retry).await;
                continue;
            }
        };
        match step(&topics, max_packet_bytes, packet) {
            Step::Subscribe => {
                log("connected to the broker");
                if let Err(error) = client.try_subscribe(topics.check_ins(), QoS::AtLeastOnce) {
                    log(&format!("cannot subscribe to check-ins: {error}"));
                }
            }
            Step::Subscribed => {
                subscribed.send_replace(true);
            }
            Step::Refused => log(&format!(
                "the broker refused the subscription to {}, so no check-in reaches the connector: check the broker's ACLs and restart the connector",
                topics.check_ins()
            )),
            Step::CheckIn(device_id, report) => {
                let why = match connector.check_in(&device_id, report) {
                    Ok(()) => None,
                    Err(Refused::UrlTooLong) => {
                        Some("its ID makes IoF's URL longer than an HTTP client sends")
                    }
                    Err(Refused::DeviceStopped) => {
                        Some("the connector has stopped calling IoF for it until restarted")
                    }
                    Err(Refused::Halted) => {
                        Some("the connector has stopped calling IoF until restarted")
                    }
                };
                if let Some(why) = why {
                    log(&format!(
                        "dropped a check-in from device {:?}: {why}",
                        device_id.as_str()
                    ));
                }
            }
            Step::NotCheckIn(topic) => log(&format!(
                "ignored a message on {topic:?}, which is not a check-in topic"
            )),
            Step::UnusableDeviceId(level) => log(&format!(
                "dropped a check-in from {level:?}: it cannot be a device ID, as IoF's URL would drop or split it"
            )),
            Step::TooLarge { topic, bytes } => log(&format!(
                "dropped a check-in on {topic:?}: its packet is {bytes} bytes, more than --max-packet-bytes {max_packet_bytes}"
            )),
            Step::Nothing => {}
        }
    }
}

async fn publish_answers(
    client: AsyncClient,
    topics: Topics,
    mut answers: mpsc::UnboundedReceiver<(String, Answer)>,
) {
    while let Some((device_id, answer)) = answers.recv().await {
        let (topic, payload) = message(&topics, &device_id, answer);
        if let Err(error) = client
            .publish(topic, QoS::AtLeastOnce, false, payload)
            .await
        {
            // The next check-in fetches the set again.
            log(&format!(
                "device {device_id:?}: could not pass IoF's answer on ({error})"
            ));
        }
    }
}

/// The topic and payload that tell `device_id` IoF's `answer`.
fn message(topics: &Topics, device_id: &str, answer: Answer) -> (String, Vec<u8>) {
    match answer {
        Answer::Set(flag_set) => (topics.flag_set(device_id), flag_set),
        Answer::Refusal => (topics.refusal(device_id), Vec::new()),
    }
}

#[cfg(test)]
mod tests {
    use rumqttc::{ConnAck, ConnectReturnCode, Publish, SubAck};

    use super::*;

    fn topics() -> Topics {
        Topics::new("iof").unwrap()
    }

    /// A QoS 1 publish as the broker sends it, with a packet ID.
    fn publish(topic: &str, payload: &[u8]) -> Packet {
        let mut publish = Publish::new(topic, QoS::AtLeastOnce, payload.to_vec());
        publish.pkid = 1;
        Packet::Publish(publish)
    }

    /// The step for `packet`, taking packets of up to 64 bytes.
    fn step(topics: &Topics, packet: Packet) -> Step {
        super::step(topics, 64, packet)
    }

    #[test]
    fn every_connection_subscribes_even_to_a_kept_session() {
        for session_present in [false, true] {
            let ack = ConnAck::new(ConnectReturnCode::Success, session_present);
            assert_eq!(step(&topics(), Packet::ConnAck(ack)), Step::Subscribe);
        }
    }

    #[test]
    fn subscribed_only_when_the_broker_takes_the_subscription() {
        let ack = |codes| Packet::SubAck(SubAck::new(1, codes));
        assert_eq!(
            step(
                &topics(),
                ack(vec![SubscribeReasonCode::Success(QoS::AtLeastOnce)])
            ),
            Step::Subscribed
        );
        assert_eq!(
            step(&topics(), ack(vec![SubscribeReasonCode::Failure])),
            Step::Refused
        );
    }

    #[test]
    fn check_in_topic_gives_a_check_in() {
        assert_eq!(
            step(&topics(), publish("iof/a/check-in", &[1, 2])),
            Step::CheckIn(DeviceId::new("a").unwrap(), Some(vec![1, 2]))
        );
        assert_eq!(
            step(&topics(), publish("iof/a/check-in", &[])),
            Step::CheckIn(DeviceId::new("a").unwrap(), None)
        );
    }

    #[test]
    fn other_topics_are_ignored() {
        for topic in ["iof/a/flag-set", "other/a/check-in"] {
            assert_eq!(
                step(&topics(), publish(topic, &[1])),
                Step::NotCheckIn(topic.to_owned())
            );
        }
        assert_eq!(step(&topics(), Packet::PingResp), Step::Nothing);
    }

    #[test]
    fn check_in_from_a_level_that_cannot_be_a_device_id_is_dropped() {
        for (topic, level) in [("iof/../check-in", ".."), ("iof//check-in", "")] {
            assert_eq!(
                step(&topics(), publish(topic, &[1])),
                Step::UnusableDeviceId(level.to_owned())
            );
        }
    }

    #[test]
    fn check_in_larger_than_the_limit_is_dropped() {
        // A publish of topic "iof/a/check-in" is 2 + 14 bytes of topic and 2 of packet ID
        // after a 2-byte fixed header, so a payload of 45 bytes makes it 65 bytes, one over.
        assert_eq!(
            step(&topics(), publish("iof/a/check-in", &[0; 45])),
            Step::TooLarge {
                topic: "iof/a/check-in".to_owned(),
                bytes: 65
            }
        );
        assert_eq!(
            step(&topics(), publish("iof/a/check-in", &[0; 44])),
            Step::CheckIn(DeviceId::new("a").unwrap(), Some(vec![0; 44]))
        );
    }

    #[test]
    fn answers_go_to_the_device_s_topics() {
        assert_eq!(
            message(&topics(), "a", Answer::Set(vec![1, 2, 3])),
            ("iof/a/flag-set".to_owned(), vec![1, 2, 3])
        );
        assert_eq!(
            message(&topics(), "a", Answer::Refusal),
            ("iof/a/refusal".to_owned(), vec![])
        );
    }
}
