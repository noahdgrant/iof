//! The connector between the stand-in for IoT Hub and a fake IoF, in process: a device's
//! reported patch goes to IoF as a check-in, and IoF's answer comes back as a desired patch.
//! The twin REST calls go over HTTP to the stand-in's REST API, signed as for IoT Hub. No
//! test touches an Azure account (IOF-141).

// The MQTT connector's fake IoF, so both crates' tests share it.
use iof_mqtt_connector::test_support::{FakeIof, KEY, Request};

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use iof_azure_twin_connector::document::Key;
use iof_azure_twin_connector::feed::{ChangeFeed, Event as FeedEvent, Position};
use iof_azure_twin_connector::hub::Hub as Sas;
use iof_azure_twin_connector::stand_in::{self, Hub, RemoteFeed};
use iof_azure_twin_connector::twins::{RestTwins, TwinApi};
use iof_azure_twin_connector::{DeviceServer, Documents, device_fields, serve};
use iof_mqtt_connector::{ConnectorKey, DeviceFields, Fields, IofUrl, Settings};
use serde_json::{Value, json};
use tokio::sync::broadcast;

/// How long a test waits for the connector before it fails.
const LIMIT: Duration = Duration::from_secs(10);

const HUB: &str = "HostName=fleet.azure-devices.net;SharedAccessKeyName=service;SharedAccessKey=c2VjcmV0LWtleS1mb3ItdGhlLXRlc3QtMDEyMzQ1Njc4OQ==";
const OTHER_KEY: &str = "HostName=fleet.azure-devices.net;SharedAccessKeyName=service;SharedAccessKey=YW5vdGhlci1rZXktZm9yLXRoZS10ZXN0LTAxMjM0NTY3";

fn settings(iof_url: &str, fields: DeviceFields) -> Settings {
    Settings {
        iof_url: IofUrl::new(iof_url).unwrap(),
        connector_key: ConnectorKey::new(KEY).unwrap(),
        retry: Duration::from_millis(50),
        retry_max: Duration::from_millis(200),
        timeout: Duration::from_secs(5),
        fields,
    }
}

fn documents(max_desired_bytes: usize) -> Documents {
    Documents {
        key: Key::new("iof").unwrap(),
        max_desired_bytes,
    }
}

fn request(device_id: &str, body: &str) -> Request {
    Request {
        line: format!("POST /connector/v1/devices/{device_id}/check-ins HTTP/1.1"),
        authorization: format!("Bearer {KEY}"),
        body: body.to_owned(),
    }
}

/// The stand-in's REST API and change feed on a free port: its URL.
async fn rest(hub: &Hub, connection_string: &str) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    stand_in::serve_http(
        hub.clone(),
        Sas::parse(connection_string).unwrap(),
        listener,
    );
    url
}

fn rest_twins(url: &str, connection_string: &str) -> RestTwins {
    RestTwins::new(
        url,
        Sas::parse(connection_string).unwrap(),
        Duration::from_millis(20),
        Duration::from_millis(80),
        Duration::from_secs(5),
    )
    .unwrap()
}

/// The connector reading the stand-in's feed over HTTP and writing twins over REST, as the
/// program runs against the stand-in.
async fn start(
    hub: &Hub,
    iof: &FakeIof,
    max_desired_bytes: usize,
    fields: DeviceFields,
) -> DeviceServer {
    let url = rest(hub, HUB).await;
    serve(
        RemoteFeed::new(&url).unwrap(),
        rest_twins(&url, HUB),
        documents(max_desired_bytes),
        settings(&iof.url, fields),
    )
}

/// A device's reported patch, `{"iof":{"report":"<report>","token":"<rid>"}}`, as it
/// publishes it, each with a token of its own.
fn report(hub: &Hub, device_id: &str, report: &str) {
    static RID: AtomicU32 = AtomicU32::new(0);
    let rid = format!("iof-{}", RID.fetch_add(1, Ordering::Relaxed));
    let patch = json!({ "iof": { "report": report, "token": rid } });
    hub.report(device_id, patch.to_string().as_bytes()).unwrap();
}

/// Waits for the next desired patch for `device_id`, and returns its `iof`.
async fn desired(patches: &mut broadcast::Receiver<(String, Vec<u8>)>, device_id: &str) -> Value {
    tokio::time::timeout(LIMIT, async {
        loop {
            let (id, patch) = patches.recv().await.unwrap();
            if id == device_id {
                let patch: Value = serde_json::from_slice(&patch).unwrap();
                return patch["iof"].clone();
            }
        }
    })
    .await
    .expect("no desired patch came")
}

/// A report goes from the device's reported patch, through the change feed and the
/// connector, to IoF, and IoF's set comes back as a desired patch. A refusal is the empty
/// string, and a check-in with nothing to report has no report.
#[tokio::test]
async fn a_report_reaches_iof_and_the_set_the_twin() {
    let iof = FakeIof::start(vec![
        Some((200, r#"{"flag_set":"AQID"}"#)),
        Some((400, r#"{"error":"the report is malformed"}"#)),
        Some((200, r#"{"flag_set":"BAUG"}"#)),
    ])
    .await;
    let hub = Hub::default();
    let mut patches = hub.desired_patches();
    let server = start(&hub, &iof, 4096, DeviceFields::new(device_fields)).await;

    report(&hub, "a", "CQg=");
    assert_eq!(desired(&mut patches, "a").await, "AQID");
    assert_eq!(hub.twin("a")["desired"]["iof"], "AQID");
    report(&hub, "a", "Bw==");
    assert_eq!(desired(&mut patches, "a").await, "");
    report(&hub, "a", "");
    assert_eq!(desired(&mut patches, "a").await, "BAUG");
    server.stop().await;
    assert_eq!(
        iof.requests(),
        [
            request("a", r#"{"report":"CQg="}"#),
            request("a", r#"{"report":"Bw=="}"#),
            request("a", "{}"),
        ]
    );
}

/// Changes that carry no report of IoF's key are no check-in: another property, a desired
/// write such as the connector's own. (A module twin's change is in the unit tests.)
#[tokio::test]
async fn a_change_without_a_report_is_no_check_in() {
    let iof = FakeIof::start(vec![Some((200, r#"{"flag_set":"AQID"}"#))]).await;
    let hub = Hub::default();
    let mut patches = hub.desired_patches();
    let server = start(&hub, &iof, 4096, DeviceFields::new(device_fields)).await;

    hub.report("a", br#"{"battery":80}"#).unwrap();
    hub.write_desired("a", br#"{"properties":{"desired":{"other":1}}}"#)
        .unwrap();
    let _ = desired(&mut patches, "a").await;
    report(&hub, "b", "AQ==");
    assert_eq!(desired(&mut patches, "b").await, "AQID");
    server.stop().await;
    assert_eq!(iof.requests(), [request("b", r#"{"report":"AQ=="}"#)]);
}

/// The place to give a device's fields (IOF-350): the connector sends what it returns.
#[tokio::test]
async fn the_connector_sends_the_fields_it_is_given() {
    let iof = FakeIof::start(vec![Some((200, r#"{"flag_set":"AQID"}"#))]).await;
    let hub = Hub::default();
    let mut patches = hub.desired_patches();
    let fields = DeviceFields::new(|device_id| {
        Some(Fields::from([(
            "tier".to_owned(),
            format!("gold-{device_id}"),
        )]))
    });
    let server = start(&hub, &iof, 4096, fields).await;
    report(&hub, "a", "");
    assert_eq!(desired(&mut patches, "a").await, "AQID");
    server.stop().await;
    assert_eq!(
        iof.requests(),
        [request("a", r#"{"fields":{"tier":"gold-a"}}"#)]
    );
}

/// A set whose desired patch is over --max-desired-bytes is not written, so the twin keeps
/// the set it has and the next set that fits is written.
#[tokio::test]
async fn a_set_that_does_not_fit_is_not_written() {
    // A 100-byte set's patch is 173 bytes: 136 of base64 and 37 around it.
    let large = format!(r#"{{"flag_set":"{}"}}"#, "A".repeat(136));
    let large: &'static str = Box::leak(large.into_boxed_str());
    let iof = FakeIof::start(vec![
        Some((200, r#"{"flag_set":"AQID"}"#)),
        Some((200, large)),
        Some((200, r#"{"flag_set":"BAUG"}"#)),
    ])
    .await;
    let hub = Hub::default();
    let mut patches = hub.desired_patches();
    let server = start(&hub, &iof, 172, DeviceFields::new(device_fields)).await;
    report(&hub, "a", "AQ==");
    assert_eq!(desired(&mut patches, "a").await, "AQID");
    report(&hub, "a", "Ag==");
    report(&hub, "a", "Aw==");
    assert_eq!(desired(&mut patches, "a").await, "BAUG");
    server.stop().await;
    assert_eq!(iof.requests().len(), 3);
}

/// A write is signed with the hub's key, and the stand-in, as IoT Hub, refuses another
/// key with 401: the write fails at once, and the error does not quote the key.
#[tokio::test]
async fn a_write_signed_with_another_key_is_refused_and_not_tried_again() {
    let hub = Hub::default();
    let url = rest(&hub, HUB).await;
    let error = rest_twins(&url, OTHER_KEY)
        .patch(
            "a",
            br#"{"properties":{"desired":{"iof":"AQID"}}}"#.to_vec(),
        )
        .await
        .unwrap_err();
    assert!(error.starts_with("IoT Hub answered 401"), "{error}");
    assert!(!error.contains("YW5vdGhlci1rZXk"), "{error}");
    assert!(!error.contains("times"), "{error}");
    assert_eq!(hub.twin("a")["desired"].get("iof"), None);
}

/// A 4xx is the hub refusing the write: it is not tried again, so the next answer is taken
/// by the next write.
#[tokio::test]
async fn a_refused_write_is_not_tried_again() {
    let hub = Hub::default();
    let url = rest(&hub, HUB).await;
    let twins = rest_twins(&url, HUB);
    hub.answer_patches_with(&[400]);
    let body = br#"{"properties":{"desired":{"iof":"AQID"}}}"#.to_vec();
    let error = twins.patch("a", body.clone()).await.unwrap_err();
    assert!(error.starts_with("IoT Hub answered 400"), "{error}");
    assert_eq!(hub.twin("a")["desired"].get("iof"), None);
    twins.patch("a", body).await.unwrap();
    assert_eq!(hub.twin("a")["desired"]["iof"], "AQID");
}

/// A 429 or a 5xx is the hub throttling or failing: the write is tried again until it is
/// taken, or until it has failed `ATTEMPTS` times.
#[tokio::test]
async fn a_throttled_or_failed_write_is_tried_again() {
    let hub = Hub::default();
    let url = rest(&hub, HUB).await;
    let twins = rest_twins(&url, HUB);
    hub.answer_patches_with(&[429, 503, 500]);
    twins
        .patch(
            "a",
            br#"{"properties":{"desired":{"iof":"AQID"}}}"#.to_vec(),
        )
        .await
        .unwrap();
    assert_eq!(hub.twin("a")["desired"]["iof"], "AQID");

    hub.answer_patches_with(&[503; 5]);
    let error = twins
        .patch(
            "a",
            br#"{"properties":{"desired":{"iof":"BAUG"}}}"#.to_vec(),
        )
        .await
        .unwrap_err();
    assert!(error.starts_with("IoT Hub answered 503"), "{error}");
    assert!(error.ends_with("5 times"), "{error}");
    assert_eq!(hub.twin("a")["desired"]["iof"], "AQID");
}

/// A device ID with characters a URL's path does not keep reaches the right twin.
#[tokio::test]
async fn a_device_id_is_encoded_in_the_url() {
    let hub = Hub::default();
    let url = rest(&hub, HUB).await;
    rest_twins(&url, HUB)
        .patch(
            "a b/c#d",
            br#"{"properties":{"desired":{"iof":"AQID"}}}"#.to_vec(),
        )
        .await
        .unwrap();
    assert_eq!(hub.twin("a b/c#d")["desired"]["iof"], "AQID");
}

/// Two check-ins in a row with nothing to report each change the twin, by their tokens, so
/// each raises a change event and reaches IoF: the stand-in raises none for a patch that
/// changes nothing.
#[tokio::test]
async fn check_ins_with_nothing_to_report_each_reach_iof() {
    let iof = FakeIof::start(vec![
        Some((200, r#"{"flag_set":"AQID"}"#)),
        Some((200, r#"{"flag_set":"BAUG"}"#)),
    ])
    .await;
    let hub = Hub::default();
    let mut patches = hub.desired_patches();
    let server = start(&hub, &iof, 4096, DeviceFields::new(device_fields)).await;
    report(&hub, "a", "");
    assert_eq!(desired(&mut patches, "a").await, "AQID");
    report(&hub, "a", "");
    assert_eq!(desired(&mut patches, "a").await, "BAUG");
    server.stop().await;
    assert_eq!(iof.requests(), [request("a", "{}"), request("a", "{}")]);
}

/// The stand-in's feed, whose first read and whose recording of each event fail, as a lost
/// connection to Event Hubs or a full disk would.
struct Failing {
    feed: stand_in::Feed,
    reads_to_fail: u32,
}

impl ChangeFeed for Failing {
    async fn next(&mut self) -> Result<FeedEvent, String> {
        if self.reads_to_fail > 0 {
            self.reads_to_fail -= 1;
            return Err("the feed was lost".to_owned());
        }
        self.feed.next().await
    }

    async fn handled(&mut self, _position: &Position) -> Result<(), String> {
        Err("cannot write the checkpoint".to_owned())
    }
}

/// A feed that fails to read is read again after the wait, and one that cannot record an
/// event goes on with the next: the report still reaches IoF and the set the twin.
#[tokio::test]
async fn a_lost_feed_is_read_again() {
    let iof = FakeIof::start(vec![
        Some((200, r#"{"flag_set":"AQID"}"#)),
        Some((200, r#"{"flag_set":"BAUG"}"#)),
    ])
    .await;
    let hub = Hub::default();
    let mut patches = hub.desired_patches();
    let url = rest(&hub, HUB).await;
    let server = serve(
        Failing {
            feed: hub.feed(),
            reads_to_fail: 1,
        },
        rest_twins(&url, HUB),
        documents(4096),
        settings(&iof.url, DeviceFields::new(device_fields)),
    );
    report(&hub, "a", "AQ==");
    assert_eq!(desired(&mut patches, "a").await, "AQID");
    report(&hub, "a", "Ag==");
    assert_eq!(desired(&mut patches, "a").await, "BAUG");
    server.stop().await;
    assert_eq!(
        iof.requests(),
        [
            request("a", r#"{"report":"AQ=="}"#),
            request("a", r#"{"report":"Ag=="}"#)
        ]
    );
}
