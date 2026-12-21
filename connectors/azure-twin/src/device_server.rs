//! The connector's side of IoT Hub (design/azure-twin.md, The connector): it takes each
//! device's report from the twin change events of the feed, and writes IoF's answer into
//! the twin's desired properties.

use std::time::Duration;

use iof_mqtt_connector::{Answer, Connector, DeviceId, Refused, Settings};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::document::{self, CheckIn, Key};
use crate::feed::{ChangeFeed, Event};
use crate::twins::TwinApi;

/// Which key IoF's messages go under, and the largest desired patch the connector writes.
/// Each depends on the fleet, so none has a default.
#[derive(Clone, Debug)]
pub struct Documents {
    pub key: Key,
    /// The largest desired patch, in bytes, the connector writes: within IoT Hub's limits on
    /// a property and on the twin's desired properties, or less.
    pub max_desired_bytes: usize,
}

/// A running connector, reading the feed.
pub struct DeviceServer {
    connector: Connector,
    tasks: [JoinHandle<()>; 2],
}

/// Starts the connector on `feed`, writing answers with `twins` and calling IoF with
/// `settings`. It must be called from inside a Tokio runtime.
pub fn serve(
    feed: impl ChangeFeed,
    twins: impl TwinApi,
    documents: Documents,
    settings: Settings,
) -> DeviceServer {
    let retry = settings.retry;
    let (connector, answers) = Connector::new(settings);
    let tasks = [
        tokio::spawn(take_check_ins(
            feed,
            connector.clone(),
            documents.clone(),
            retry,
        )),
        tokio::spawn(write_answers(twins, documents, answers)),
    ];
    DeviceServer { connector, tasks }
}

impl DeviceServer {
    /// Stops calling IoF and reading the feed. Check-ins IoF has not answered are lost.
    pub async fn stop(self) {
        self.connector.stop();
        for task in self.tasks {
            task.abort();
            let _ = task.await;
        }
    }
}

/// What the connector does about one event of the feed.
#[derive(Debug, PartialEq)]
enum Step {
    CheckIn(DeviceId, CheckIn),
    /// Log a change of this device's twin that holds a check-in it cannot read.
    Unreadable {
        device: String,
        why: String,
    },
    UnusableDeviceId(String),
    /// Log a twin change event that names no device.
    NoDevice,
    Nothing,
}

/// The property that marks a twin change event, and its value.
const SCHEMA: (&str, &str) = ("iothub-message-schema", "twinChangeNotification");

fn step(documents: &Documents, event: &Event) -> Step {
    // The endpoint may carry the devices' telemetry and other events too.
    if event.properties.get(SCHEMA.0).map(String::as_str) != Some(SCHEMA.1) {
        return Step::Nothing;
    }
    // IoF's flags are a device's, not a module's.
    if event.properties.contains_key("moduleId") {
        return Step::Nothing;
    }
    let Some(device) = event.properties.get("deviceId") else {
        return Step::NoDevice;
    };
    match document::check_in(&event.body, &documents.key) {
        // A change of the desired properties, such as the connector's own write, or of the
        // application's own reported properties.
        Ok(None) => Step::Nothing,
        Ok(Some(check_in)) => match DeviceId::new(device) {
            Some(device_id) => Step::CheckIn(device_id, check_in),
            None => Step::UnusableDeviceId(device.clone()),
        },
        Err(why) => Step::Unreadable {
            device: device.clone(),
            why,
        },
    }
}

async fn take_check_ins(
    mut feed: impl ChangeFeed,
    connector: Connector,
    documents: Documents,
    retry: Duration,
) {
    log("reading the change feed");
    loop {
        let event = match feed.next().await {
            Ok(event) => event,
            Err(error) => {
                log(&format!(
                    "{error}; will read the change feed again in {} ms",
                    retry.as_millis()
                ));
                tokio::time::sleep(retry).await;
                continue;
            }
        };
        match step(&documents, &event) {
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
            Step::Unreadable { device, why } => {
                log(&format!("dropped a check-in from device {device:?}: {why}"))
            }
            Step::UnusableDeviceId(device) => log(&format!(
                "dropped a check-in from {device:?}: it cannot be a device ID, as IoF's URL would drop it"
            )),
            Step::NoDevice => log("dropped a twin change event that names no deviceId"),
            Step::Nothing => {}
        }
        // Handed to the connector, or nothing to hand: a restart starts after it.
        if let Err(error) = feed.handled(&event.position).await {
            log(&error);
        }
    }
}

async fn write_answers(
    twins: impl TwinApi,
    documents: Documents,
    mut answers: mpsc::UnboundedReceiver<(String, Answer)>,
) {
    while let Some((device_id, answer)) = answers.recv().await {
        let Some(body) = patch(&documents, &device_id, &answer) else {
            continue;
        };
        if let Err(why) = twins.patch(&device_id, body).await {
            // The next check-in fetches the set again.
            log(&format!(
                "device {device_id:?}: IoF's answer was not written to its twin: {why}"
            ));
        }
    }
}

/// The patch that writes IoF's `answer` into `device_id`'s twin, or `None`, logged, when it
/// is larger than the operator's limit.
fn patch(documents: &Documents, device_id: &str, answer: &Answer) -> Option<Vec<u8>> {
    let body = document::desired(&documents.key, answer);
    if body.len() > documents.max_desired_bytes {
        log(&format!(
            "device {device_id:?}: the flag set's desired patch is {} bytes, more than --max-desired-bytes {}, so it was not written to the twin; the device keeps the set it holds",
            body.len(),
            documents.max_desired_bytes
        ));
        return None;
    }
    Some(body)
}

pub(crate) fn log(message: &str) {
    eprintln!("iof-azure-twin-connector: {message}");
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::feed::Position;

    fn documents() -> Documents {
        Documents {
            key: Key::new("iof").unwrap(),
            max_desired_bytes: 64,
        }
    }

    fn event(properties: &[(&str, &str)], body: &[u8]) -> Event {
        Event {
            properties: properties
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect::<BTreeMap<_, _>>(),
            body: body.to_vec(),
            position: Position {
                partition: "0".to_owned(),
                sequence: 1,
            },
        }
    }

    const CHANGE: [(&str, &str); 3] = [
        ("iothub-message-schema", "twinChangeNotification"),
        ("opType", "updateTwin"),
        ("deviceId", "a"),
    ];

    #[test]
    fn a_reported_change_is_a_check_in_from_the_device() {
        assert_eq!(
            step(
                &documents(),
                &event(
                    &CHANGE,
                    br#"{"version":3,"properties":{"reported":{"iof":{"report":"AQI=","token":"iof-1"},"$version":2}}}"#
                )
            ),
            Step::CheckIn(DeviceId::new("a").unwrap(), Some(vec![1, 2]))
        );
        assert_eq!(
            step(
                &documents(),
                &event(
                    &CHANGE,
                    br#"{"properties":{"reported":{"iof":{"report":"","token":"iof-2"}}}}"#
                )
            ),
            Step::CheckIn(DeviceId::new("a").unwrap(), None)
        );
    }

    #[test]
    fn the_connector_s_own_write_and_other_events_are_no_check_in() {
        let own = br#"{"version":4,"properties":{"desired":{"iof":"AQID","$version":3}}}"#;
        assert_eq!(step(&documents(), &event(&CHANGE, own)), Step::Nothing);
        let report = br#"{"properties":{"reported":{"iof":{"report":"AQI=","token":"iof-3"}}}}"#;
        // Telemetry, and a module twin's change.
        assert_eq!(
            step(&documents(), &event(&[("deviceId", "a")], report)),
            Step::Nothing
        );
        let mut module = CHANGE.to_vec();
        module.push(("moduleId", "m"));
        assert_eq!(step(&documents(), &event(&module, report)), Step::Nothing);
    }

    #[test]
    fn a_change_that_cannot_be_read_is_dropped() {
        assert_eq!(
            step(
                &documents(),
                &event(
                    &CHANGE,
                    br#"{"properties":{"reported":{"iof":{"report":1}}}}"#
                )
            ),
            Step::Unreadable {
                device: "a".to_owned(),
                why: "its value is 1, not a string".to_owned()
            }
        );
        let report = br#"{"properties":{"reported":{"iof":{"report":"","token":"iof-2"}}}}"#;
        assert_eq!(
            step(&documents(), &event(&CHANGE[..2], report)),
            Step::NoDevice
        );
        let mut dots = CHANGE.to_vec();
        dots[2] = ("deviceId", "..");
        assert_eq!(
            step(&documents(), &event(&dots, report)),
            Step::UnusableDeviceId("..".to_owned())
        );
    }

    #[test]
    fn a_set_whose_patch_is_over_the_limit_is_not_written() {
        // The patch of an 18-byte set is 61 bytes: 24 of base64 and 37 around it.
        let documents = Documents {
            max_desired_bytes: 61,
            ..documents()
        };
        assert_eq!(
            patch(&documents, "a", &Answer::Set(vec![0; 18])),
            Some(br#"{"properties":{"desired":{"iof":"AAAAAAAAAAAAAAAAAAAAAAAA"}}}"#.to_vec())
        );
        assert_eq!(patch(&documents, "a", &Answer::Set(vec![0; 19])), None);
        assert!(patch(&documents, "a", &Answer::Refusal).is_some());
    }
}
