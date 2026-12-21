//! The change feed from Event Hubs, which IoT Hub routes twin change events to: its built-in
//! endpoint or an event hub of the operator's (design/azure-twin/decisions/2026-12-20-change-feed-from-event-hubs.md).
//! The only file that names Microsoft's client. It reads every partition in the consumer
//! group the operator names, from after the checkpoint file's positions, or from the newest
//! event of a partition the file does not name. No test reaches Event Hubs: only
//! scripts/try-against-azure.sh, run by a person, does.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use azure_messaging_eventhubs::models::AmqpSimpleValue;
use azure_messaging_eventhubs::{
    ConsumerClient, OpenReceiverOptions, StartLocation, StartPosition,
};
use futures_util::StreamExt;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::feed::{ChangeFeed, Checkpoint, Event, Position};

/// The events of every partition of an event hub, as they arrive.
pub struct EventHubs {
    events: mpsc::Receiver<Result<Event, String>>,
    checkpoint: Checkpoint,
    tasks: Vec<JoinHandle<()>>,
}

impl EventHubs {
    /// Connects with `connection_string`, an Event Hubs connection string that names the
    /// event hub as its EntityPath, as the built-in endpoint's does, and starts reading each
    /// partition in `consumer_group`. After a lost connection a partition's reader waits
    /// `retry` and reads on from the last event it read.
    pub async fn open(
        connection_string: &str,
        consumer_group: &str,
        checkpoint: Checkpoint,
        retry: Duration,
    ) -> Result<EventHubs, String> {
        let client = ConsumerClient::builder()
            .with_consumer_group(consumer_group.to_owned())
            .open_with_connection_string(connection_string, None)
            .await
            .map_err(|error| {
                format!(
                    "cannot connect to Event Hubs: {}",
                    without_secrets(&error.to_string())
                )
            })?;
        let properties = client
            .get_eventhub_properties()
            .await
            .map_err(|error| format!("cannot read the event hub's partitions: {error}"))?;
        let client = Arc::new(client);
        let (events_tx, events) = mpsc::channel(64);
        let tasks = properties
            .partition_ids
            .into_iter()
            .map(|partition| {
                let after = checkpoint.last(&partition);
                tokio::spawn(read(
                    client.clone(),
                    partition,
                    after,
                    events_tx.clone(),
                    retry,
                ))
            })
            .collect();
        Ok(EventHubs {
            events,
            checkpoint,
            tasks,
        })
    }
}

impl Drop for EventHubs {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

impl ChangeFeed for EventHubs {
    async fn next(&mut self) -> Result<Event, String> {
        self.events
            .recv()
            .await
            .unwrap_or_else(|| Err("every Event Hubs reader stopped".to_owned()))
    }

    async fn handled(&mut self, position: &Position) -> Result<(), String> {
        self.checkpoint.record(position)
    }
}

/// Reads one partition from after `after` into `events`, again after each lost connection.
async fn read(
    client: Arc<ConsumerClient>,
    partition: String,
    mut after: Option<i64>,
    events: mpsc::Sender<Result<Event, String>>,
    retry: Duration,
) {
    loop {
        let options = OpenReceiverOptions {
            start_position: Some(start(after)),
            ..Default::default()
        };
        match client
            .open_receiver_on_partition(partition.clone(), Some(options))
            .await
        {
            Ok(receiver) => {
                let mut stream = Box::pin(receiver.stream_events());
                while let Some(received) = stream.next().await {
                    let received = match received {
                        Ok(received) => received,
                        Err(error) => {
                            let _ = events
                                .send(Err(format!(
                                    "lost partition {partition} of Event Hubs ({error})"
                                )))
                                .await;
                            break;
                        }
                    };
                    let data = received.event_data();
                    let Some(event) = event(
                        &partition,
                        data.properties(),
                        data.body(),
                        received.sequence_number(),
                    ) else {
                        continue;
                    };
                    after = Some(event.position.sequence);
                    if events.send(Ok(event)).await.is_err() {
                        return;
                    }
                }
            }
            Err(error) => {
                let _ = events
                    .send(Err(format!(
                        "cannot read partition {partition} of Event Hubs ({error})"
                    )))
                    .await;
            }
        }
        tokio::time::sleep(retry).await;
    }
}

/// Where a partition's reader starts: after the last event taken, or at the newest event,
/// when none was, so a first start does not send IoF every report the hub still keeps.
fn start(after: Option<i64>) -> StartPosition {
    StartPosition {
        location: match after {
            Some(sequence) => StartLocation::SequenceNumber(sequence),
            None => StartLocation::Latest,
        },
        inclusive: false,
    }
}

/// An event as the feed gives it: its string properties, which IoT Hub's are, and its
/// body. `None` for one with no sequence number, which cannot be checkpointed.
fn event(
    partition: &str,
    properties: Option<&HashMap<String, AmqpSimpleValue>>,
    body: Option<&[u8]>,
    sequence: Option<i64>,
) -> Option<Event> {
    let properties: BTreeMap<String, String> = properties
        .into_iter()
        .flatten()
        .filter_map(|(name, value)| match value {
            AmqpSimpleValue::String(text) => Some((name.clone(), text.clone())),
            _ => None,
        })
        .collect();
    Some(Event {
        properties,
        body: body.unwrap_or_default().to_vec(),
        position: Position {
            partition: partition.to_owned(),
            sequence: sequence?,
        },
    })
}

/// An error's text with any `SharedAccessKey=...` cut out, in case a client quotes the
/// connection string.
fn without_secrets(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("SharedAccessKey=") {
        let start = at + "SharedAccessKey=".len();
        out.push_str(&rest[..start]);
        out.push_str("...");
        rest = &rest[start..];
        rest = &rest[rest.find(';').unwrap_or(rest.len())..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_partition_starts_after_its_checkpoint_or_at_the_newest_event() {
        assert_eq!(
            start(Some(41)),
            StartPosition {
                location: StartLocation::SequenceNumber(41),
                inclusive: false
            }
        );
        assert_eq!(
            start(None),
            StartPosition {
                location: StartLocation::Latest,
                inclusive: false
            }
        );
    }

    #[test]
    fn an_event_keeps_its_string_properties_body_and_position() {
        let properties = HashMap::from([
            (
                "deviceId".to_owned(),
                AmqpSimpleValue::String("dev-1".to_owned()),
            ),
            (
                "opType".to_owned(),
                AmqpSimpleValue::String("updateTwin".to_owned()),
            ),
            ("count".to_owned(), AmqpSimpleValue::Int(3)),
        ]);
        assert_eq!(
            event("2", Some(&properties), Some(b"{}"), Some(9)),
            Some(Event {
                properties: BTreeMap::from([
                    ("deviceId".to_owned(), "dev-1".to_owned()),
                    ("opType".to_owned(), "updateTwin".to_owned()),
                ]),
                body: b"{}".to_vec(),
                position: Position {
                    partition: "2".to_owned(),
                    sequence: 9
                },
            })
        );
        let empty = event("0", None, None, Some(1)).unwrap();
        assert!(empty.properties.is_empty());
        assert!(empty.body.is_empty());
        assert_eq!(event("0", None, Some(b"{}"), None), None);
    }

    #[test]
    fn an_error_never_holds_the_key() {
        assert_eq!(
            without_secrets(
                "bad Endpoint=sb://x/;SharedAccessKeyName=service;SharedAccessKey=c2VjcmV0;EntityPath=h"
            ),
            "bad Endpoint=sb://x/;SharedAccessKeyName=service;SharedAccessKey=...;EntityPath=h"
        );
        assert_eq!(
            without_secrets("SharedAccessKey=c2VjcmV0"),
            "SharedAccessKey=..."
        );
        assert_eq!(without_secrets("no key"), "no key");
    }
}
