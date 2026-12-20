//! A stand-in for the AWS IoT Device Shadow service on an MQTT broker, for tests only
//! (design/aws-shadow/decisions/2026-12-20-stand-in-on-mosquitto.md). It keeps each
//! shadow in memory, merges each update, and answers on the shadow's topics as AWS
//! documents: `update/accepted`, then `update/delta` while desired and reported differ,
//! or `update/rejected`. Where the documentation leaves it open, it publishes the most: a
//! delta after every accepted update whose desired and reported states differ.

use std::collections::HashMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rumqttc::{AsyncClient, Event, Packet, QoS, SubscribeFilter, SubscribeReasonCode};
use serde_json::{Map, Value, json};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use crate::device_server::{Broker, options};
use crate::shadow::{self, Shadow};

/// A running stand-in.
pub struct StandIn {
    client: AsyncClient,
    subscribed: watch::Receiver<bool>,
    tasks: [JoinHandle<()>; 2],
}

/// Which shadows the stand-in plays, and the largest update it accepts.
#[derive(Clone, Debug)]
pub struct Service {
    /// One shadow of every thing, or every shadow of every thing when `None`.
    pub only: Option<Shadow>,
    /// Updates larger than this are rejected with 413, as AWS rejects one over its quota.
    pub max_document_bytes: Option<usize>,
}

/// Starts the stand-in on `broker`. It must be called from inside a Tokio runtime.
pub fn serve(broker: Broker, service: Service) -> StandIn {
    let (client, mut events) = AsyncClient::new(options(&broker, true), 64);
    let (subscribed_tx, subscribed) = watch::channel(false);
    let (outbox, mut queued) = mpsc::unbounded_channel::<(String, Vec<u8>)>();
    let filters: Vec<String> = match &service.only {
        Some(shadow) => vec![shadow.filter("update")],
        None => vec![
            Shadow::Classic.filter("update"),
            "$aws/things/+/shadow/name/+/update".to_owned(),
        ],
    };
    let subscriber = client.clone();
    let take = tokio::spawn(async move {
        let mut shadows = Shadows::default();
        loop {
            let packet = match events.poll().await {
                Ok(Event::Incoming(packet)) => packet,
                Ok(Event::Outgoing(_)) => continue,
                Err(error) => {
                    eprintln!("iof-aws-shadow-stand-in: lost the broker ({error})");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
            };
            match packet {
                Packet::ConnAck(_) => {
                    let filters = filters
                        .iter()
                        .map(|filter| SubscribeFilter::new(filter.clone(), QoS::AtLeastOnce));
                    let _ = subscriber.try_subscribe_many(filters);
                }
                Packet::SubAck(ack) => {
                    let granted = ack
                        .return_codes
                        .iter()
                        .all(|code| matches!(code, SubscribeReasonCode::Success(_)));
                    subscribed_tx.send_replace(granted);
                }
                Packet::Publish(publish) => {
                    let Some((thing, shadow, "update")) = shadow::split(&publish.topic) else {
                        continue;
                    };
                    if service.only.as_ref().is_some_and(|only| *only != shadow) {
                        continue;
                    }
                    let key = (thing.to_owned(), shadow.clone());
                    for (suffix, document) in
                        shadows.update(key, &publish.payload, service.max_document_bytes)
                    {
                        let _ = outbox.send((shadow.topic(thing, suffix), document));
                    }
                }
                _ => {}
            }
        }
    });
    let publisher = client.clone();
    let publish = tokio::spawn(async move {
        while let Some((topic, document)) = queued.recv().await {
            let _ = publisher
                .publish(topic, QoS::AtLeastOnce, false, document)
                .await;
        }
    });
    StandIn {
        client,
        subscribed,
        tasks: [take, publish],
    }
}

impl StandIn {
    /// Waits until the broker has the stand-in's subscriptions.
    pub async fn subscribed(&mut self) {
        let _ = self.subscribed.wait_for(|subscribed| *subscribed).await;
    }

    pub async fn stop(self) {
        let _ = self.client.disconnect().await;
        for task in self.tasks {
            task.abort();
        }
    }
}

/// One shadow's state.
#[derive(Default)]
struct Document {
    desired: Map<String, Value>,
    reported: Map<String, Value>,
    version: u64,
}

/// Every shadow the stand-in has seen, by thing and shadow.
#[derive(Default)]
struct Shadows(HashMap<(String, Shadow), Document>);

impl Shadows {
    /// Applies an update and returns what the service publishes, in order, each with the
    /// suffix of the topic it goes to.
    fn update(
        &mut self,
        key: (String, Shadow),
        payload: &[u8],
        max_document_bytes: Option<usize>,
    ) -> Vec<(&'static str, Vec<u8>)> {
        let request: Value = serde_json::from_slice(payload).unwrap_or(Value::Null);
        let token = request.get("clientToken").cloned();
        let reject = |code: u16, message: &str| {
            let mut answer = json!({"code": code, "message": message, "timestamp": now()});
            if let Some(token) = &token {
                answer["clientToken"] = token.clone();
            }
            vec![("update/rejected", answer.to_string().into_bytes())]
        };
        if max_document_bytes.is_some_and(|max| payload.len() > max) {
            return reject(413, "Payload too large");
        }
        let Some(state) = request.get("state").and_then(Value::as_object) else {
            return reject(400, "Missing required node: state");
        };
        let sections = ["desired", "reported"];
        if state.iter().any(|(name, value)| {
            !sections.contains(&name.as_str()) || !(value.is_object() || value.is_null())
        }) {
            return reject(400, "Invalid JSON");
        }
        let document = self.0.entry(key).or_default();
        for (name, section) in [
            ("desired", &mut document.desired),
            ("reported", &mut document.reported),
        ] {
            match state.get(name) {
                Some(Value::Null) => section.clear(),
                Some(Value::Object(update)) => merge(section, update),
                _ => {}
            }
        }
        document.version += 1;
        let timestamp = now();
        let mut accepted = json!({
            "state": state,
            "metadata": metadata(&Value::Object(state.clone()), timestamp),
            "version": document.version,
            "timestamp": timestamp,
        });
        if let Some(token) = &token {
            accepted["clientToken"] = token.clone();
        }
        let mut answers = vec![("update/accepted", accepted.to_string().into_bytes())];
        let delta = difference(&document.desired, &document.reported);
        if !delta.is_empty() {
            let delta = Value::Object(delta);
            let mut message = json!({
                "state": delta,
                "metadata": metadata(&delta, timestamp),
                "version": document.version,
                "timestamp": timestamp,
            });
            if let Some(token) = &token {
                message["clientToken"] = token.clone();
            }
            answers.push(("update/delta", message.to_string().into_bytes()));
        }
        answers
    }
}

/// Merges `update` into `section`: an object merges into an object, `null` removes a key,
/// anything else replaces it.
fn merge(section: &mut Map<String, Value>, update: &Map<String, Value>) {
    for (key, value) in update {
        match (section.get_mut(key), value) {
            (_, Value::Null) => {
                section.remove(key);
            }
            (Some(Value::Object(old)), Value::Object(new)) => merge(old, new),
            _ => {
                section.insert(key.clone(), value.clone());
            }
        }
    }
}

/// The desired state's fields whose value differs from the reported state's.
fn difference(desired: &Map<String, Value>, reported: &Map<String, Value>) -> Map<String, Value> {
    let mut delta = Map::new();
    for (key, value) in desired {
        match (value, reported.get(key)) {
            (Value::Object(desired), Some(Value::Object(reported))) => {
                let inner = difference(desired, reported);
                if !inner.is_empty() {
                    delta.insert(key.clone(), Value::Object(inner));
                }
            }
            (value, Some(reported)) if value == reported => {}
            _ => {
                delta.insert(key.clone(), value.clone());
            }
        }
    }
    delta
}

/// The service's metadata for `state`: each value replaced by when it was written.
fn metadata(state: &Value, timestamp: u64) -> Value {
    match state {
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, value)| (key.clone(), metadata(value, timestamp)))
                .collect(),
        ),
        _ => json!({"timestamp": timestamp}),
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> (String, Shadow) {
        ("a".to_owned(), Shadow::Classic)
    }

    /// The topics and documents of one update, each document without its timestamps.
    fn update(
        shadows: &mut Shadows,
        payload: &str,
        max: Option<usize>,
    ) -> Vec<(&'static str, Value)> {
        shadows
            .update(key(), payload.as_bytes(), max)
            .into_iter()
            .map(|(suffix, document)| {
                let mut document: Value = serde_json::from_slice(&document).unwrap();
                let object = document.as_object_mut().unwrap();
                object.remove("timestamp");
                object.remove("metadata");
                (suffix, document)
            })
            .collect()
    }

    #[test]
    fn a_desired_value_is_accepted_and_published_as_a_delta() {
        let mut shadows = Shadows::default();
        assert_eq!(
            update(
                &mut shadows,
                r#"{"state":{"desired":{"iof":"AQ=="}},"clientToken":"c"}"#,
                None
            ),
            [
                (
                    "update/accepted",
                    json!({"state":{"desired":{"iof":"AQ=="}},"version":1,"clientToken":"c"})
                ),
                (
                    "update/delta",
                    json!({"state":{"iof":"AQ=="},"version":1,"clientToken":"c"})
                ),
            ]
        );
    }

    #[test]
    fn a_report_that_still_differs_publishes_the_delta_again() {
        let mut shadows = Shadows::default();
        update(
            &mut shadows,
            r#"{"state":{"desired":{"iof":"AQ=="}}}"#,
            None,
        );
        assert_eq!(
            update(
                &mut shadows,
                r#"{"state":{"reported":{"iof":"Ag=="}},"clientToken":"d"}"#,
                None
            ),
            [
                (
                    "update/accepted",
                    json!({"state":{"reported":{"iof":"Ag=="}},"version":2,"clientToken":"d"})
                ),
                (
                    "update/delta",
                    json!({"state":{"iof":"AQ=="},"version":2,"clientToken":"d"})
                ),
            ]
        );
    }

    #[test]
    fn no_delta_once_reported_matches_desired() {
        let mut shadows = Shadows::default();
        update(
            &mut shadows,
            r#"{"state":{"desired":{"led":"on","n":{"a":1,"b":2}}}}"#,
            None,
        );
        assert_eq!(
            update(
                &mut shadows,
                r#"{"state":{"reported":{"led":"on","n":{"a":1,"b":3}}}}"#,
                None
            )[1],
            ("update/delta", json!({"state":{"n":{"b":2}},"version":2}))
        );
        assert_eq!(
            update(
                &mut shadows,
                r#"{"state":{"reported":{"n":{"b":2}}}}"#,
                None
            )
            .len(),
            1
        );
        // A null removes a key, and the delta with it.
        update(&mut shadows, r#"{"state":{"desired":{"x":1}}}"#, None);
        assert_eq!(
            update(&mut shadows, r#"{"state":{"desired":{"x":null}}}"#, None).len(),
            1
        );
    }

    #[test]
    fn a_document_that_is_not_an_update_is_rejected() {
        let mut shadows = Shadows::default();
        for (payload, code, message) in [
            ("{", 400, "Missing required node: state"),
            (
                r#"{"clientToken":"t"}"#,
                400,
                "Missing required node: state",
            ),
            (
                r#"{"state":{"desired":1},"clientToken":"t"}"#,
                400,
                "Invalid JSON",
            ),
            (
                r#"{"state":{"other":{}},"clientToken":"t"}"#,
                400,
                "Invalid JSON",
            ),
        ] {
            let answers = update(&mut shadows, payload, None);
            assert_eq!(answers.len(), 1, "{payload}");
            assert_eq!(answers[0].0, "update/rejected", "{payload}");
            assert_eq!(answers[0].1["code"], code, "{payload}");
            assert_eq!(answers[0].1["message"], message, "{payload}");
        }
    }

    #[test]
    fn an_update_over_the_limit_is_rejected_with_its_token() {
        let mut shadows = Shadows::default();
        let payload = r#"{"state":{"desired":{"iof":"AQ=="}},"clientToken":"iof-connector"}"#;
        assert_eq!(
            update(&mut shadows, payload, Some(payload.len() - 1)),
            [(
                "update/rejected",
                json!({"code":413,"message":"Payload too large","clientToken":"iof-connector"})
            )]
        );
        assert_eq!(
            update(&mut shadows, payload, Some(payload.len()))[0].0,
            "update/accepted"
        );
    }
}
