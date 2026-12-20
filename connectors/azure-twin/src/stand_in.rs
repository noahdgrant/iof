//! A stand-in for Azure IoT Hub, for tests only
//! (design/azure-twin/decisions/2026-12-20-stand-ins.md). It keeps each device's twin in
//! memory and plays the three sides the connector and a device see:
//!
//! - the twin REST API, `PATCH /twins/{id}`, which checks the hub's shared access signature;
//! - the change feed: a twin change event for each change of a twin, as IoT Hub routes them,
//!   in process (`Hub::feed`) or over HTTP (`GET /changes`, which `RemoteFeed` reads);
//! - IoT Hub's twin topics for one device on an MQTT broker (`serve_device`), since the
//!   topics name no device and the broker cannot tell devices apart.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, patch};
use rumqttc::{AsyncClient, Event as MqttEvent, MqttOptions, Packet, QoS, SubscribeFilter};
use serde_json::{Map, Value, json};
use tokio::sync::{broadcast, watch};
use tokio::task::JoinHandle;

use crate::feed::{ChangeFeed, Event, Position};
use crate::twins::TwinApi;

/// The stand-in's twins and their change events, shared by its sides.
#[derive(Clone)]
pub struct Hub {
    state: Arc<Mutex<Twins>>,
    /// How many change events there are, for a feed that waits for the next.
    events: watch::Sender<usize>,
    /// Each desired-properties patch, with the device it is for, as IoT Hub sends it.
    desired: broadcast::Sender<(String, Vec<u8>)>,
}

#[derive(Default)]
struct Twins {
    twins: HashMap<String, Twin>,
    events: Vec<Event>,
    /// Statuses the REST API answers the next patches with, in place of taking them.
    answers: VecDeque<u16>,
}

#[derive(Default)]
struct Twin {
    desired: Map<String, Value>,
    reported: Map<String, Value>,
    desired_version: u64,
    reported_version: u64,
    version: u64,
}

impl Default for Hub {
    fn default() -> Hub {
        Hub {
            state: Arc::default(),
            events: watch::channel(0).0,
            desired: broadcast::channel(256).0,
        }
    }
}

impl Hub {
    /// A device's reported-properties patch, as IoT Hub takes it over MQTT: merged into the
    /// twin, with a change event. A patch that changes nothing raises no event, the reading
    /// of IoT Hub's documentation that costs most. Gives the reported properties' version,
    /// or 400 for a patch that is not a JSON object.
    pub fn report(&self, device_id: &str, patch: &[u8]) -> Result<u64, u16> {
        let Ok(Value::Object(patch)) = serde_json::from_slice::<Value>(patch) else {
            return Err(400);
        };
        let mut state = self.state.lock().unwrap();
        let twin = state.twins.entry(device_id.to_owned()).or_default();
        let before = twin.reported.clone();
        merge(&mut twin.reported, &patch);
        if twin.reported == before {
            return Ok(twin.reported_version);
        }
        twin.reported_version += 1;
        twin.version += 1;
        let mut changed = patch.clone();
        changed.insert("$version".to_owned(), json!(twin.reported_version));
        let body = json!({"version": twin.version, "properties": {"reported": changed}});
        let version = twin.reported_version;
        self.record(&mut state, device_id, body);
        Ok(version)
    }

    /// A desired-properties write, as the twin REST API takes it,
    /// `{"properties":{"desired":{...}}}`: merged into the twin, with a change event and a
    /// patch to the device. Gives the twin, or 400 for a body of another shape.
    pub fn write_desired(&self, device_id: &str, body: &[u8]) -> Result<Value, u16> {
        let request: Value = serde_json::from_slice(body).map_err(|_| 400u16)?;
        let Some(Value::Object(patch)) = request.pointer("/properties/desired").cloned() else {
            return Err(400);
        };
        let mut state = self.state.lock().unwrap();
        let twin = state.twins.entry(device_id.to_owned()).or_default();
        merge(&mut twin.desired, &patch);
        twin.desired_version += 1;
        twin.version += 1;
        let mut changed = patch.clone();
        changed.insert("$version".to_owned(), json!(twin.desired_version));
        let event = json!({"version": twin.version, "properties": {"desired": changed}});
        let answer = json!({
            "deviceId": device_id,
            "version": twin.version,
            "properties": properties(twin),
        });
        self.record(&mut state, device_id, event);
        let _ = self.desired.send((
            device_id.to_owned(),
            Value::Object(changed).to_string().into_bytes(),
        ));
        Ok(answer)
    }

    /// The twin as IoT Hub gives it to a device that asks, `{"desired":{...},"reported":{...}}`.
    pub fn twin(&self, device_id: &str) -> Value {
        let mut state = self.state.lock().unwrap();
        properties(state.twins.entry(device_id.to_owned()).or_default())
    }

    /// The desired patches from now on, each with the device it is for.
    pub fn desired_patches(&self) -> broadcast::Receiver<(String, Vec<u8>)> {
        self.desired.subscribe()
    }

    /// The change feed, in process, from the first event.
    pub fn feed(&self) -> Feed {
        Feed {
            hub: self.clone(),
            next: 0,
        }
    }

    /// Answers the next patches of the REST API with these statuses, in order, without
    /// taking them, as when IoT Hub throttles or fails.
    pub fn answer_patches_with(&self, statuses: &[u16]) {
        self.state.lock().unwrap().answers.extend(statuses);
    }

    /// The change events from the one numbered `from`, at most `limit`.
    fn events_from(&self, from: usize, limit: usize) -> Vec<Event> {
        let state = self.state.lock().unwrap();
        state
            .events
            .iter()
            .skip(from)
            .take(limit)
            .cloned()
            .collect()
    }

    /// Waits until there are more than `count` change events, or `limit` passes.
    async fn wait_for_more(&self, count: usize, limit: Duration) {
        let mut events = self.events.subscribe();
        let _ = tokio::time::timeout(limit, events.wait_for(|n| *n > count)).await;
    }

    fn record(&self, state: &mut Twins, device_id: &str, body: Value) {
        let sequence = state.events.len() as i64;
        state.events.push(Event {
            properties: BTreeMap::from([
                (
                    "iothub-message-schema".to_owned(),
                    "twinChangeNotification".to_owned(),
                ),
                ("opType".to_owned(), "updateTwin".to_owned()),
                ("deviceId".to_owned(), device_id.to_owned()),
            ]),
            body: body.to_string().into_bytes(),
            position: Position {
                partition: "0".to_owned(),
                sequence,
            },
        });
        self.events.send_replace(state.events.len());
    }
}

/// The stand-in written to in process, as the REST API writes it.
impl TwinApi for Hub {
    async fn patch(&self, device_id: &str, body: Vec<u8>) -> Result<(), String> {
        self.write_desired(device_id, &body)
            .map(|_| ())
            .map_err(|status| format!("the stand-in answered {status}"))
    }
}

/// Merges `patch` into `section`: an object merges into an object, `null` removes a key,
/// anything else replaces it, as IoT Hub merges a twin patch.
fn merge(section: &mut Map<String, Value>, patch: &Map<String, Value>) {
    for (key, value) in patch {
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

fn properties(twin: &Twin) -> Value {
    let mut desired = twin.desired.clone();
    desired.insert("$version".to_owned(), json!(twin.desired_version));
    let mut reported = twin.reported.clone();
    reported.insert("$version".to_owned(), json!(twin.reported_version));
    json!({"desired": desired, "reported": reported})
}

/// The stand-in's change feed, in process.
pub struct Feed {
    hub: Hub,
    next: usize,
}

impl ChangeFeed for Feed {
    async fn next(&mut self) -> Result<Event, String> {
        loop {
            if let Some(event) = self.hub.events_from(self.next, 1).pop() {
                self.next += 1;
                return Ok(event);
            }
            self.hub
                .wait_for_more(self.next, Duration::from_secs(3600))
                .await;
        }
    }

    async fn handled(&mut self, _position: &Position) -> Result<(), String> {
        Ok(())
    }
}

/// How long `GET /changes` waits for an event before it answers with none.
const LONG_POLL: Duration = Duration::from_secs(5);

/// Serves the twin REST API and the change feed on `listener`, taking only calls signed
/// with `sas`'s key.
pub fn serve_http(
    hub: Hub,
    sas: crate::hub::Hub,
    listener: tokio::net::TcpListener,
) -> JoinHandle<()> {
    let app = Router::new()
        .route("/twins/{id}", patch(patch_twin))
        .route("/changes", get(changes))
        .with_state((hub, sas));
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    })
}

type Shared = (Hub, crate::hub::Hub);

async fn patch_twin(
    State((hub, sas)): State<Shared>,
    Path(id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> (StatusCode, String) {
    let authorization = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if !signed(&sas, authorization) {
        return (
            StatusCode::UNAUTHORIZED,
            json!({"Message": "ErrorCode:IotHubUnauthorizedAccess;Unauthorized"}).to_string(),
        );
    }
    if query.get("api-version").map(String::as_str) != Some("2021-04-12") {
        return (
            StatusCode::BAD_REQUEST,
            json!({"Message": "ErrorCode:InvalidProtocolVersion"}).to_string(),
        );
    }
    let scripted = hub.state.lock().unwrap().answers.pop_front();
    if let Some(status) = scripted {
        let status = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        return (
            status,
            json!({"Message": "scripted by the test"}).to_string(),
        );
    }
    match hub.write_desired(&id, &body) {
        Ok(twin) => (StatusCode::OK, twin.to_string()),
        Err(_) => (
            StatusCode::BAD_REQUEST,
            json!({"Message": "ErrorCode:ArgumentInvalid"}).to_string(),
        ),
    }
}

/// Whether `authorization` is `sas`'s signature, unexpired.
fn signed(sas: &crate::hub::Hub, authorization: &str) -> bool {
    let Some(expiry) = authorization
        .split('&')
        .find_map(|part| part.strip_prefix("se="))
        .and_then(|expiry| expiry.parse::<u64>().ok())
    else {
        return false;
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    expiry > now && sas.signature(expiry) == authorization
}

/// `GET /changes?from=N`: the change events from the one numbered N, waiting a while for
/// one when there is none yet, as `[{"sequence":n,"properties":{...},"body":"..."}]`.
async fn changes(
    State((hub, _)): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> (StatusCode, String) {
    let from: usize = query.get("from").and_then(|n| n.parse().ok()).unwrap_or(0);
    hub.wait_for_more(from, LONG_POLL).await;
    let events: Vec<Value> = hub
        .events_from(from, 100)
        .into_iter()
        .map(|event| {
            json!({
                "sequence": event.position.sequence,
                "properties": event.properties,
                "body": String::from_utf8_lossy(&event.body),
            })
        })
        .collect();
    (StatusCode::OK, Value::Array(events).to_string())
}

/// The stand-in's change feed over HTTP, for a connector in another process.
pub struct RemoteFeed {
    client: reqwest::Client,
    url: String,
    next: i64,
    queue: VecDeque<Event>,
}

impl RemoteFeed {
    /// Reads the feed of the stand-in at `url`, such as `http://127.0.0.1:8080`, from its
    /// first event.
    pub fn new(url: &str) -> Result<RemoteFeed, String> {
        let url = url.trim_end_matches('/');
        if !url.starts_with("http://") {
            return Err(format!(
                "{url:?} is not a stand-in's URL: give http:// and a host and port"
            ));
        }
        let client = reqwest::Client::builder()
            .timeout(LONG_POLL * 2)
            .build()
            .map_err(|error| format!("cannot make an HTTP client: {error}"))?;
        Ok(RemoteFeed {
            client,
            url: url.to_owned(),
            next: 0,
            queue: VecDeque::new(),
        })
    }

    async fn fetch(&mut self) -> Result<(), String> {
        let answer = self
            .client
            .get(format!("{}/changes?from={}", self.url, self.next))
            .send()
            .await
            .and_then(|response| response.error_for_status())
            .map_err(|error| format!("cannot read the stand-in's change feed ({error})"))?;
        let text = answer
            .text()
            .await
            .map_err(|error| format!("cannot read the stand-in's change feed ({error})"))?;
        let events: Vec<Value> = serde_json::from_str(&text)
            .map_err(|error| format!("the stand-in's change feed is not JSON ({error})"))?;
        for event in events {
            let sequence = event["sequence"]
                .as_i64()
                .ok_or("an event has no sequence")?;
            let properties = event["properties"]
                .as_object()
                .map(|properties| {
                    properties
                        .iter()
                        .filter_map(|(name, value)| {
                            Some((name.clone(), value.as_str()?.to_owned()))
                        })
                        .collect()
                })
                .unwrap_or_default();
            self.queue.push_back(Event {
                properties,
                body: event["body"]
                    .as_str()
                    .unwrap_or_default()
                    .as_bytes()
                    .to_vec(),
                position: Position {
                    partition: "0".to_owned(),
                    sequence,
                },
            });
            self.next = sequence + 1;
        }
        Ok(())
    }
}

impl ChangeFeed for RemoteFeed {
    async fn next(&mut self) -> Result<Event, String> {
        while self.queue.is_empty() {
            self.fetch().await?;
        }
        Ok(self.queue.pop_front().expect("not empty"))
    }

    async fn handled(&mut self, _position: &Position) -> Result<(), String> {
        Ok(())
    }
}

/// Where the stand-in reaches the broker its device uses.
#[derive(Clone, Debug)]
pub struct Broker {
    pub host: String,
    pub port: u16,
    pub client_id: String,
}

/// IoT Hub's twin topics for one device, running.
pub struct DeviceSide {
    client: AsyncClient,
    subscribed: watch::Receiver<bool>,
    tasks: [JoinHandle<()>; 2],
}

const REPORTED: &str = "$iothub/twin/PATCH/properties/reported/";
const GET: &str = "$iothub/twin/GET/";

/// Plays IoT Hub's twin topics on `broker` for the device `device_id`: it takes the
/// device's reported patches and GETs, answers each on `$iothub/twin/res/...`, and sends it
/// each desired patch. It must be called from inside a Tokio runtime.
pub fn serve_device(hub: Hub, broker: Broker, device_id: String) -> DeviceSide {
    let mut options = MqttOptions::new(&broker.client_id, &broker.host, broker.port);
    options
        .set_clean_session(true)
        .set_keep_alive(Duration::from_secs(30))
        .set_max_packet_size(1 << 20, 1 << 20);
    let (client, mut events) = AsyncClient::new(options, 64);
    let (subscribed_tx, subscribed) = watch::channel(false);
    let subscriber = client.clone();
    let taker = hub.clone();
    let device = device_id.clone();
    let take = tokio::spawn(async move {
        loop {
            let packet = match events.poll().await {
                Ok(MqttEvent::Incoming(packet)) => packet,
                Ok(MqttEvent::Outgoing(_)) => continue,
                Err(error) => {
                    eprintln!("iof-azure-twin-stand-in: lost the broker ({error})");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
            };
            match packet {
                Packet::ConnAck(_) => {
                    let filters = [format!("{REPORTED}#"), format!("{GET}#")]
                        .map(|filter| SubscribeFilter::new(filter, QoS::AtLeastOnce));
                    let _ = subscriber.try_subscribe_many(filters);
                }
                Packet::SubAck(_) => {
                    subscribed_tx.send_replace(true);
                }
                Packet::Publish(publish) => {
                    let Some(rid) = rid(&publish.topic) else {
                        continue;
                    };
                    let (topic, body) = if publish.topic.starts_with(REPORTED) {
                        match taker.report(&device, &publish.payload) {
                            Ok(version) => (
                                format!("$iothub/twin/res/204/?$rid={rid}&$version={version}"),
                                Vec::new(),
                            ),
                            Err(status) => (
                                format!("$iothub/twin/res/{status}/?$rid={rid}"),
                                json!({"errorCode": 400004, "message": "the patch is not a JSON object"})
                                    .to_string()
                                    .into_bytes(),
                            ),
                        }
                    } else if publish.topic.starts_with(GET) {
                        (
                            format!("$iothub/twin/res/200/?$rid={rid}"),
                            taker.twin(&device).to_string().into_bytes(),
                        )
                    } else {
                        continue;
                    };
                    let _ = subscriber.try_publish(topic, QoS::AtLeastOnce, false, body);
                }
                _ => {}
            }
        }
    });
    let publisher = client.clone();
    let mut patches = hub.desired_patches();
    let send = tokio::spawn(async move {
        loop {
            let (device, patch) = match patches.recv().await {
                Ok(patch) => patch,
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return,
            };
            if device != device_id {
                continue;
            }
            let version = serde_json::from_slice::<Value>(&patch)
                .ok()
                .and_then(|patch| patch["$version"].as_u64())
                .unwrap_or_default();
            let _ = publisher
                .publish(
                    format!("$iothub/twin/PATCH/properties/desired/?$version={version}"),
                    QoS::AtLeastOnce,
                    false,
                    patch,
                )
                .await;
        }
    });
    DeviceSide {
        client,
        subscribed,
        tasks: [take, send],
    }
}

impl DeviceSide {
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

/// The `$rid` property of a topic, after its `?`.
fn rid(topic: &str) -> Option<&str> {
    let (_, properties) = topic.split_once('?')?;
    properties
        .split('&')
        .find_map(|property| property.strip_prefix("$rid="))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(event: &Event) -> Value {
        serde_json::from_slice(&event.body).unwrap()
    }

    #[test]
    fn a_report_is_merged_and_becomes_a_change_event() {
        let hub = Hub::default();
        assert_eq!(hub.report("a", br#"{"iof":"AQ==","led":"on"}"#), Ok(1));
        assert_eq!(hub.report("a", br#"{"led":null}"#), Ok(2));
        assert_eq!(hub.report("a", b"[1]"), Err(400));
        // A patch that changes nothing raises no event.
        assert_eq!(hub.report("a", br#"{"led":null}"#), Ok(2));
        let events = hub.events_from(0, 10);
        assert_eq!(events.len(), 2);
        assert_eq!(
            events[0].properties,
            BTreeMap::from([
                ("deviceId".to_owned(), "a".to_owned()),
                (
                    "iothub-message-schema".to_owned(),
                    "twinChangeNotification".to_owned()
                ),
                ("opType".to_owned(), "updateTwin".to_owned()),
            ])
        );
        assert_eq!(
            body(&events[0]),
            json!({"version":1,"properties":{"reported":{"iof":"AQ==","led":"on","$version":1}}})
        );
        assert_eq!(events[1].position.sequence, 1);
        assert_eq!(
            hub.twin("a"),
            json!({"desired":{"$version":0},"reported":{"iof":"AQ==","$version":2}})
        );
    }

    #[test]
    fn a_desired_write_patches_the_device_and_is_a_change_event() {
        let hub = Hub::default();
        let mut patches = hub.desired_patches();
        let twin = hub
            .write_desired("a", br#"{"properties":{"desired":{"iof":"AQID"}}}"#)
            .unwrap();
        assert_eq!(
            twin,
            json!({"deviceId":"a","version":1,"properties":{"desired":{"iof":"AQID","$version":1},"reported":{"$version":0}}})
        );
        let (device, patch) = patches.try_recv().unwrap();
        assert_eq!(device, "a");
        assert_eq!(
            serde_json::from_slice::<Value>(&patch).unwrap(),
            json!({"iof":"AQID","$version":1})
        );
        assert_eq!(
            body(&hub.events_from(0, 1)[0]),
            json!({"version":1,"properties":{"desired":{"iof":"AQID","$version":1}}})
        );
        for bad in [
            &b"{"[..],
            br#"{"properties":{}}"#,
            br#"{"properties":{"desired":1}}"#,
        ] {
            assert_eq!(hub.write_desired("a", bad), Err(400));
        }
    }

    #[test]
    fn a_rid_is_read_from_the_topic_s_properties() {
        assert_eq!(rid("$iothub/twin/GET/?$rid=7"), Some("7"));
        assert_eq!(
            rid("$iothub/twin/PATCH/properties/reported/?$version=2&$rid=iof-1"),
            Some("iof-1")
        );
        assert_eq!(rid("$iothub/twin/GET/"), None);
        assert_eq!(rid("$iothub/twin/GET/?$version=2"), None);
    }

    #[test]
    fn only_an_unexpired_signature_of_the_hub_s_key_is_taken() {
        let sas = crate::hub::Hub::parse(
            "HostName=h.azure-devices.net;SharedAccessKeyName=service;SharedAccessKey=c2VjcmV0",
        )
        .unwrap();
        let other = crate::hub::Hub::parse(
            "HostName=h.azure-devices.net;SharedAccessKeyName=service;SharedAccessKey=b3RoZXI=",
        )
        .unwrap();
        let later = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
            + 60;
        assert!(signed(&sas, &sas.signature(later)));
        assert!(!signed(&sas, &other.signature(later)));
        assert!(!signed(&sas, &sas.signature(1_000)));
        assert!(!signed(&sas, ""));
    }
}
