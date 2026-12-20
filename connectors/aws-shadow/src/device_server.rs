//! The connector's side of the broker (design/aws-shadow.md, The connector): it takes each
//! device's report from its shadow's `update/accepted`, and writes IoF's answer into the
//! shadow's desired state.

use std::time::Duration;

use iof_mqtt_connector::{Answer, Connector, DeviceId, Refused, Settings};
use rumqttc::{
    AsyncClient, Event, EventLoop, MqttOptions, Packet, QoS, SubscribeFilter, SubscribeReasonCode,
};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use crate::document::{self, CONNECTOR_TOKEN, CheckIn, Key};
use crate::shadow::Shadow;
use crate::tls::Tls;

/// How the connector reaches the broker, which is AWS IoT or a stand-in for it. Each value
/// depends on the fleet, so none has a default.
#[derive(Clone, Debug)]
pub struct Broker {
    pub host: String,
    pub port: u16,
    /// The connector's MQTT client ID. The broker keeps the connector's session under it,
    /// so reports accepted while the connector is away wait for it.
    pub client_id: String,
    pub keep_alive: Duration,
    /// Mutual TLS, as AWS IoT needs; `None` connects without it, as to a local stand-in.
    pub tls: Option<Tls>,
}

/// Which shadow and key IoF's messages go through, and the largest document the connector
/// writes or takes. Each depends on the fleet, so none has a default.
#[derive(Clone, Debug)]
pub struct Documents {
    pub shadow: Shadow,
    pub key: Key,
    /// The largest document, in bytes, the connector writes or takes: AWS's shadow
    /// document size quota, or less.
    pub max_document_bytes: usize,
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
pub fn serve(broker: Broker, documents: Documents, settings: Settings) -> DeviceServer {
    let (client, events) = AsyncClient::new(options(&broker, false), 64);
    let retry = settings.retry;
    let (connector, answers) = Connector::new(settings);
    let (subscribed_tx, subscribed) = watch::channel(false);
    let tasks = [
        tokio::spawn(take_check_ins(
            events,
            client.clone(),
            connector.clone(),
            subscribed_tx,
            documents.clone(),
            retry,
        )),
        tokio::spawn(write_answers(client.clone(), documents, answers)),
    ];
    DeviceServer {
        connector,
        client,
        subscribed,
        tasks,
    }
}

/// The client options for `broker`: a kept session unless `clean`, and any packet MQTT
/// allows, since the documents' own limit is checked on each.
pub(crate) fn options(broker: &Broker, clean: bool) -> MqttOptions {
    let mut options = MqttOptions::new(&broker.client_id, &broker.host, broker.port);
    options
        .set_clean_session(clean)
        .set_keep_alive(broker.keep_alive)
        .set_max_packet_size(MQTT_MAX_PACKET_BYTES, MQTT_MAX_PACKET_BYTES);
    if let Some(tls) = &broker.tls {
        options.set_transport(tls.transport());
    }
    options
}

impl DeviceServer {
    /// Waits until the broker has the connector's subscriptions.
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

/// The largest packet MQTT allows: a fixed header and the largest remaining length.
const MQTT_MAX_PACKET_BYTES: usize = 1 + 4 + 268_435_455;

/// What the connector does about one packet from the broker.
#[derive(Debug, PartialEq)]
enum Step {
    Subscribe,
    Subscribed,
    /// The broker refused a subscription, as AWS IoT does when the policy lacks it.
    Refused,
    CheckIn(DeviceId, CheckIn),
    /// The service rejected the connector's write to this thing's shadow.
    Rejected {
        thing: String,
        why: String,
    },
    /// Log an accepted document from this thing that holds a check-in it cannot read.
    Unreadable {
        thing: String,
        why: String,
    },
    UnusableDeviceId(String),
    TooLarge {
        topic: String,
        bytes: usize,
    },
    /// Log a message on a topic that is not one the connector subscribes to.
    NotOurs(String),
    Nothing,
}

fn step(documents: &Documents, packet: Packet) -> Step {
    match packet {
        // Subscribes on every connection, even to a kept session, as the MQTT connector
        // does: the kept subscriptions may be another shadow's.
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
            let Some((thing, suffix)) = documents.shadow.parse(&publish.topic) else {
                return Step::NotOurs(publish.topic);
            };
            if publish.payload.len() > documents.max_document_bytes {
                return Step::TooLarge {
                    bytes: publish.payload.len(),
                    topic: publish.topic,
                };
            }
            match suffix {
                "update/accepted" => {
                    let check_in = match document::check_in(&publish.payload, &documents.key) {
                        Ok(Some(check_in)) => check_in,
                        Ok(None) => return Step::Nothing,
                        Err(why) => {
                            return Step::Unreadable {
                                thing: thing.to_owned(),
                                why,
                            };
                        }
                    };
                    match DeviceId::new(thing) {
                        Some(device_id) => Step::CheckIn(device_id, check_in),
                        None => Step::UnusableDeviceId(thing.to_owned()),
                    }
                }
                "update/rejected" => {
                    if document::token(&publish.payload).as_deref() == Some(CONNECTOR_TOKEN) {
                        Step::Rejected {
                            thing: thing.to_owned(),
                            why: document::rejection(&publish.payload),
                        }
                    } else {
                        // A device's own update, which the device hears of itself.
                        Step::Nothing
                    }
                }
                _ => Step::NotOurs(publish.topic),
            }
        }
        _ => Step::Nothing,
    }
}

async fn take_check_ins(
    mut events: EventLoop,
    client: AsyncClient,
    connector: Connector,
    subscribed: watch::Sender<bool>,
    documents: Documents,
    retry: Duration,
) {
    let filters = [
        documents.shadow.filter("update/accepted"),
        documents.shadow.filter("update/rejected"),
    ];
    loop {
        let packet = match events.poll().await {
            Ok(Event::Incoming(packet)) => packet,
            Ok(Event::Outgoing(_)) => continue,
            Err(error) => {
                log(&format!(
                    "lost the broker ({error}); will try again in {} ms",
                    retry.as_millis()
                ));
                tokio::time::sleep(retry).await;
                continue;
            }
        };
        match step(&documents, packet) {
            Step::Subscribe => {
                log("connected to the broker");
                let filters = filters
                    .iter()
                    .map(|filter| SubscribeFilter::new(filter.clone(), QoS::AtLeastOnce));
                if let Err(error) = client.try_subscribe_many(filters) {
                    log(&format!("cannot subscribe to the shadows: {error}"));
                }
            }
            Step::Subscribed => {
                subscribed.send_replace(true);
            }
            Step::Refused => log(&format!(
                "the broker refused the subscription to {} or {}, so no report reaches the connector: check the IoT policy and restart the connector",
                filters[0], filters[1]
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
            Step::Rejected { thing, why } => log(&format!(
                "device {thing:?}: the shadow service rejected IoF's answer ({why}); IoF offers it again at the next check-in"
            )),
            Step::Unreadable { thing, why } => {
                log(&format!("dropped a check-in from device {thing:?}: {why}"))
            }
            Step::UnusableDeviceId(thing) => log(&format!(
                "dropped a check-in from {thing:?}: it cannot be a device ID, as IoF's URL would drop it"
            )),
            Step::TooLarge { topic, bytes } => log(&format!(
                "dropped a document on {topic:?}: it is {bytes} bytes, more than --max-document-bytes {}",
                documents.max_document_bytes
            )),
            Step::NotOurs(topic) => log(&format!(
                "ignored a message on {topic:?}, which is not one of the shadow's answers"
            )),
            Step::Nothing => {}
        }
    }
}

async fn write_answers(
    client: AsyncClient,
    documents: Documents,
    mut answers: mpsc::UnboundedReceiver<(String, Answer)>,
) {
    while let Some((device_id, answer)) = answers.recv().await {
        let Some((topic, payload)) = update(&documents, &device_id, &answer) else {
            continue;
        };
        if let Err(error) = client
            .publish(topic, QoS::AtLeastOnce, false, payload)
            .await
        {
            // The next check-in fetches the set again.
            log(&format!(
                "device {device_id:?}: could not write IoF's answer to its shadow ({error})"
            ));
        }
    }
}

/// The topic and document that write IoF's `answer` into `device_id`'s shadow, or `None`,
/// logged, when the document is larger than the operator's limit.
fn update(documents: &Documents, device_id: &str, answer: &Answer) -> Option<(String, Vec<u8>)> {
    let payload = document::desired(&documents.key, answer);
    if payload.len() > documents.max_document_bytes {
        log(&format!(
            "device {device_id:?}: the flag set's document is {} bytes, more than --max-document-bytes {}, so it was not written to the shadow; the device keeps the set it holds",
            payload.len(),
            documents.max_document_bytes
        ));
        return None;
    }
    Some((documents.shadow.topic(device_id, "update"), payload))
}

pub(crate) fn log(message: &str) {
    eprintln!("iof-aws-shadow-connector: {message}");
}

#[cfg(test)]
mod tests {
    use rumqttc::{ConnAck, ConnectReturnCode, Publish, SubAck};

    use super::*;

    fn documents() -> Documents {
        Documents {
            shadow: Shadow::named("iof").unwrap(),
            key: Key::new("iof").unwrap(),
            max_document_bytes: 128,
        }
    }

    fn publish(topic: &str, payload: &[u8]) -> Packet {
        let mut publish = Publish::new(topic, QoS::AtLeastOnce, payload.to_vec());
        publish.pkid = 1;
        Packet::Publish(publish)
    }

    const ACCEPTED: &str = "$aws/things/a/shadow/name/iof/update/accepted";
    const REJECTED: &str = "$aws/things/a/shadow/name/iof/update/rejected";

    #[test]
    fn every_connection_subscribes() {
        for session_present in [false, true] {
            let ack = ConnAck::new(ConnectReturnCode::Success, session_present);
            assert_eq!(step(&documents(), Packet::ConnAck(ack)), Step::Subscribe);
        }
    }

    #[test]
    fn subscribed_only_when_every_filter_is_granted() {
        let ack = |codes| Packet::SubAck(SubAck::new(1, codes));
        let granted = SubscribeReasonCode::Success(QoS::AtLeastOnce);
        assert_eq!(
            step(&documents(), ack(vec![granted, granted])),
            Step::Subscribed
        );
        assert_eq!(
            step(
                &documents(),
                ack(vec![granted, SubscribeReasonCode::Failure])
            ),
            Step::Refused
        );
    }

    #[test]
    fn an_accepted_report_is_a_check_in_from_the_thing() {
        assert_eq!(
            step(
                &documents(),
                publish(
                    ACCEPTED,
                    br#"{"state":{"reported":{"iof":"AQI="}},"clientToken":"x"}"#
                )
            ),
            Step::CheckIn(DeviceId::new("a").unwrap(), Some(vec![1, 2]))
        );
        assert_eq!(
            step(
                &documents(),
                publish(ACCEPTED, br#"{"state":{"reported":{"iof":""}}}"#)
            ),
            Step::CheckIn(DeviceId::new("a").unwrap(), None)
        );
    }

    #[test]
    fn the_echo_of_the_connector_s_own_write_is_no_check_in() {
        let echo = document::desired(&documents().key, &Answer::Set(vec![1]));
        assert_eq!(step(&documents(), publish(ACCEPTED, &echo)), Step::Nothing);
    }

    #[test]
    fn an_unreadable_check_in_is_dropped() {
        assert_eq!(
            step(
                &documents(),
                publish(ACCEPTED, br#"{"state":{"reported":{"iof":1}}}"#)
            ),
            Step::Unreadable {
                thing: "a".to_owned(),
                why: "its value is 1, not a string".to_owned()
            }
        );
        assert_eq!(
            step(
                &documents(),
                publish(
                    "$aws/things/../shadow/name/iof/update/accepted",
                    br#"{"state":{"reported":{"iof":""}}}"#
                )
            ),
            Step::UnusableDeviceId("..".to_owned())
        );
    }

    #[test]
    fn a_document_over_the_limit_is_dropped() {
        // 129 bytes: one over the limit of 128.
        let mut payload = br#"{"state":{"reported":{"iof":""}},"pad":""#.to_vec();
        payload.resize(127, b'x');
        payload.extend_from_slice(b"\"}");
        assert_eq!(payload.len(), 129);
        assert_eq!(
            step(&documents(), publish(ACCEPTED, &payload)),
            Step::TooLarge {
                topic: ACCEPTED.to_owned(),
                bytes: 129
            }
        );
    }

    #[test]
    fn only_the_connector_s_own_rejection_is_logged() {
        assert_eq!(
            step(
                &documents(),
                publish(
                    REJECTED,
                    br#"{"code":400,"message":"Invalid JSON","clientToken":"iof-connector"}"#
                )
            ),
            Step::Rejected {
                thing: "a".to_owned(),
                why: r#"400 "Invalid JSON""#.to_owned()
            }
        );
        assert_eq!(
            step(
                &documents(),
                publish(REJECTED, br#"{"code":400,"clientToken":"dev-1"}"#)
            ),
            Step::Nothing
        );
    }

    #[test]
    fn other_topics_are_ignored() {
        for topic in [
            "$aws/things/a/shadow/update/accepted",
            "$aws/things/a/shadow/name/iof/update/delta",
        ] {
            assert_eq!(
                step(&documents(), publish(topic, b"{}")),
                Step::NotOurs(topic.to_owned())
            );
        }
    }

    #[test]
    fn an_answer_goes_to_the_thing_s_update_topic() {
        assert_eq!(
            update(&documents(), "a", &Answer::Set(vec![1, 2, 3])),
            Some((
                "$aws/things/a/shadow/name/iof/update".to_owned(),
                br#"{"clientToken":"iof-connector","state":{"desired":{"iof":"AQID"}}}"#.to_vec()
            ))
        );
        let classic = Documents {
            shadow: Shadow::Classic,
            ..documents()
        };
        assert_eq!(
            update(&classic, "a", &Answer::Refusal).unwrap().0,
            "$aws/things/a/shadow/update"
        );
    }

    #[test]
    fn a_set_whose_document_is_over_the_limit_is_not_written() {
        // The document of a 50-byte set is 130 bytes: 68 of base64 and 62 around it.
        let documents = documents();
        assert_eq!(
            document::desired(&documents.key, &Answer::Set(vec![0; 50])).len(),
            130
        );
        assert_eq!(update(&documents, "a", &Answer::Set(vec![0; 50])), None);
        assert!(update(&documents, "a", &Answer::Set(vec![0; 30])).is_some());
    }
}
