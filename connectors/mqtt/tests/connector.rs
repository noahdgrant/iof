//! The connector against a fake IoF: how it calls the check-in call, and what it does with
//! each answer in the protocol design's answer table. These need no broker.

use iof_mqtt_connector::test_support as common;

use std::time::Duration;

use common::{FakeIof, KEY, Request};
use iof_mqtt_connector::{
    Answer, Connector, ConnectorKey, DeviceFields, DeviceId, Fields, IofUrl, Refused, Settings,
    device_fields,
};
use tokio::sync::mpsc::UnboundedReceiver;

fn id(text: &str) -> DeviceId {
    DeviceId::new(text).unwrap()
}

fn connector(iof_url: &str) -> (Connector, UnboundedReceiver<(String, Answer)>) {
    connector_waiting(iof_url, 1, 2)
}

/// A connector that waits `retry_ms`, doubling up to `retry_max_ms`, before calling again.
fn connector_waiting(
    iof_url: &str,
    retry_ms: u64,
    retry_max_ms: u64,
) -> (Connector, UnboundedReceiver<(String, Answer)>) {
    connector_with(
        iof_url,
        retry_ms,
        retry_max_ms,
        DeviceFields::new(device_fields),
    )
}

fn connector_with(
    iof_url: &str,
    retry_ms: u64,
    retry_max_ms: u64,
    fields: DeviceFields,
) -> (Connector, UnboundedReceiver<(String, Answer)>) {
    Connector::new(Settings {
        iof_url: IofUrl::new(iof_url).unwrap(),
        connector_key: ConnectorKey::new(KEY).unwrap(),
        retry: Duration::from_millis(retry_ms),
        retry_max: Duration::from_millis(retry_max_ms),
        timeout: Duration::from_secs(3600),
        fields,
    })
}

/// Drops `connector` and waits until every device's worker has ended, which closes the
/// answers, and returns the answers given before that.
async fn drain(
    connector: Connector,
    mut answers: UnboundedReceiver<(String, Answer)>,
) -> Vec<(String, Answer)> {
    drop(connector);
    let mut given = Vec::new();
    while let Some(answer) = answers.recv().await {
        given.push(answer);
    }
    given
}

#[tokio::test]
async fn report_goes_to_iof_and_its_set_to_the_device() {
    // "AQID" is the bytes 1 2 3, and "q83v" the bytes ab cd ef.
    let iof = FakeIof::start(vec![Some((200, r#"{"flag_set":"AQID"}"#))]).await;
    let (connector, mut answers) = connector(&format!("{}/", iof.url));
    connector
        .check_in(&id("sensor 7?%"), Some(vec![0xab, 0xcd, 0xef]))
        .unwrap();
    assert_eq!(
        answers.recv().await,
        Some(("sensor 7?%".to_owned(), Answer::Set(vec![1, 2, 3])))
    );
    assert_eq!(
        iof.requests(),
        [Request {
            line: "POST /connector/v1/devices/sensor%207%3F%25/check-ins HTTP/1.1".to_owned(),
            authorization: format!("Bearer {KEY}"),
            body: r#"{"report":"q83v"}"#.to_owned(),
        }]
    );
}

#[tokio::test]
async fn check_in_without_report_or_set_tells_the_device_nothing() {
    let iof = FakeIof::start(vec![
        Some((200, r#"{"flag_set":null}"#)),
        Some((200, "{}")),
        Some((200, r#"{"flag_set":"AQID"}"#)),
    ])
    .await;
    let (connector, answers) = connector(&iof.url);
    connector.check_in(&id("a"), None).unwrap();
    connector.check_in(&id("a"), None).unwrap();
    connector.check_in(&id("a"), None).unwrap();
    assert_eq!(
        drain(connector, answers).await,
        [("a".to_owned(), Answer::Set(vec![1, 2, 3]))]
    );
    assert_eq!(iof.bodies(), ["{}", "{}", "{}"]);
}

#[tokio::test]
async fn without_the_integrators_fields_the_call_has_no_fields() {
    assert_eq!(device_fields("a"), None);
    let iof = FakeIof::start(vec![Some((200, "{}"))]).await;
    let (connector, answers) = connector(&iof.url);
    connector.check_in(&id("a"), Some(vec![1])).unwrap();
    drain(connector, answers).await;
    assert_eq!(iof.bodies(), [r#"{"report":"AQ=="}"#]);
}

#[tokio::test]
async fn the_fields_the_integrator_returns_go_with_each_call() {
    let iof = FakeIof::start(vec![
        Some((503, "")),
        Some((200, "{}")),
        Some((200, "{}")),
        Some((200, "{}")),
        Some((200, "{}")),
    ])
    .await;
    let lookups = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = lookups.clone();
    let fields = DeviceFields::new(move |device_id: &str| {
        let lookup = counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        match (device_id, lookup) {
            ("a", 0..=2) => Some(Fields::from([("tier".to_owned(), "standard".to_owned())])),
            // Values it no longer knows are cleared.
            ("a", 3) => Some(Fields::new()),
            // It can't find them out, so they are left out and the device keeps them.
            ("a", _) => None,
            _ => panic!("asked for another device"),
        }
    });
    let (connector, answers) = connector_with(&iof.url, 1, 2, fields);
    connector.check_in(&id("a"), Some(vec![1])).unwrap();
    connector.check_in(&id("a"), None).unwrap();
    connector.check_in(&id("a"), None).unwrap();
    connector.check_in(&id("a"), None).unwrap();
    drain(connector, answers).await;
    assert_eq!(
        iof.bodies(),
        [
            r#"{"fields":{"tier":"standard"},"report":"AQ=="}"#,
            r#"{"fields":{"tier":"standard"},"report":"AQ=="}"#,
            r#"{"fields":{"tier":"standard"}}"#,
            r#"{"fields":{}}"#,
            "{}",
        ]
    );
}

#[tokio::test]
async fn fields_that_cannot_be_found_out_are_left_out() {
    let iof = FakeIof::start(vec![Some((200, r#"{"flag_set":"AQID"}"#))]).await;
    let fields = DeviceFields::new(|_: &str| panic!("the customer database is down"));
    let (connector, answers) = connector_with(&iof.url, 1, 2, fields);
    connector.check_in(&id("a"), Some(vec![1])).unwrap();
    assert_eq!(
        drain(connector, answers).await,
        [("a".to_owned(), Answer::Set(vec![1, 2, 3]))]
    );
    assert_eq!(iof.bodies(), [r#"{"report":"AQ=="}"#]);
}

#[tokio::test]
async fn answer_that_is_not_a_check_in_answer_is_not_retried() {
    let iof = FakeIof::start(vec![
        Some((200, "not json")),
        Some((200, "[]")),
        Some((200, r#"{"flag_set":"not base64!"}"#)),
        Some((200, r#"{"flag_set":7}"#)),
    ])
    .await;
    let (connector, answers) = connector(&iof.url);
    for _ in 0..4 {
        connector.check_in(&id("a"), Some(vec![1])).unwrap();
    }
    assert_eq!(drain(connector, answers).await, []);
    assert_eq!(iof.requests().len(), 4);
}

#[tokio::test]
async fn refused_report_reaches_the_device_and_is_not_retried() {
    let iof = FakeIof::start(vec![
        Some((400, r#"{"error":"the report is malformed"}"#)),
        Some((200, r#"{"flag_set":"AQID"}"#)),
    ])
    .await;
    let (connector, answers) = connector(&iof.url);
    connector.check_in(&id("a"), Some(vec![1])).unwrap();
    connector.check_in(&id("a"), Some(vec![2])).unwrap();
    assert_eq!(
        drain(connector, answers).await,
        [
            ("a".to_owned(), Answer::Refusal),
            ("a".to_owned(), Answer::Set(vec![1, 2, 3]))
        ]
    );
    assert_eq!(
        iof.bodies(),
        [r#"{"report":"AQ=="}"#, r#"{"report":"Ag=="}"#]
    );
}

/// After `status`, the connector calls IoF no more for that device, refuses its later
/// check-ins so that none piles up in memory, and goes on calling IoF for other devices.
async fn stops_the_device_on(status: u16) {
    let iof = FakeIof::start(vec![
        Some((status, "")),
        Some((200, r#"{"flag_set":"AQID"}"#)),
    ])
    .await;
    let (connector, answers) = connector(&iof.url);
    connector.check_in(&id("a"), Some(vec![1])).unwrap();
    let refused = async {
        while connector.check_in(&id("a"), Some(vec![2])) != Err(Refused::DeviceStopped) {
            tokio::task::yield_now().await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), refused)
        .await
        .expect("the stopped device's check-ins were still taken");
    assert_eq!(
        connector.check_in(&id("a"), None),
        Err(Refused::DeviceStopped)
    );
    connector.check_in(&id("b"), Some(vec![3])).unwrap();
    assert!(!connector.halted());
    assert_eq!(
        drain(connector, answers).await,
        [("b".to_owned(), Answer::Set(vec![1, 2, 3]))]
    );
    assert_eq!(
        iof.bodies(),
        [r#"{"report":"AQ=="}"#, r#"{"report":"Aw=="}"#]
    );
}

#[tokio::test]
async fn report_or_id_too_large_for_iof_stops_only_that_device() {
    stops_the_device_on(413).await;
    stops_the_device_on(414).await;
}

#[tokio::test]
async fn id_too_long_for_a_url_is_refused_and_other_devices_go_on() {
    let iof = FakeIof::start(vec![Some((200, r#"{"flag_set":"AQID"}"#))]).await;
    let (connector, answers) = connector(&iof.url);
    // Each space is three bytes in the URL, so the URL is longer than an HTTP client sends.
    let long = " ".repeat(30_000);
    assert_eq!(
        connector.check_in(&id(&long), Some(vec![1])),
        Err(Refused::UrlTooLong)
    );
    connector.check_in(&id("b"), Some(vec![2])).unwrap();
    assert!(!connector.halted());
    assert_eq!(
        drain(connector, answers).await,
        [("b".to_owned(), Answer::Set(vec![1, 2, 3]))]
    );
    assert_eq!(iof.bodies(), [r#"{"report":"Ag=="}"#]);
}

#[tokio::test]
async fn unavailable_iof_is_called_again_with_the_same_report() {
    let iof = FakeIof::start(vec![
        Some((503, "")),
        Some((429, "")),
        None,
        Some((500, "")),
        Some((200, r#"{"flag_set":"AQID"}"#)),
    ])
    .await;
    let (connector, answers) = connector(&iof.url);
    connector.check_in(&id("a"), Some(vec![1])).unwrap();
    assert_eq!(
        drain(connector, answers).await,
        [("a".to_owned(), Answer::Set(vec![1, 2, 3]))]
    );
    assert_eq!(iof.bodies(), [r#"{"report":"AQ=="}"#; 5]);
}

/// After `status`, the connector calls IoF no more, for any device.
async fn halts_on(status: u16) {
    let iof = FakeIof::start(vec![Some((status, r#"{"error":"no"}"#))]).await;
    let (connector, mut answers) = connector(&iof.url);
    connector.check_in(&id("a"), Some(vec![1])).unwrap();
    connector.check_in(&id("a"), Some(vec![2])).unwrap();
    while !connector.halted() {
        tokio::task::yield_now().await;
    }
    assert_eq!(
        connector.check_in(&id("a"), Some(vec![3])),
        Err(Refused::Halted)
    );
    assert_eq!(connector.check_in(&id("b"), None), Err(Refused::Halted));
    drop(connector);
    assert_eq!(answers.recv().await, None);
    assert_eq!(iof.bodies(), [r#"{"report":"AQ=="}"#]);
}

#[tokio::test]
async fn wrong_or_revoked_key_stops_the_connector() {
    halts_on(401).await;
    halts_on(403).await;
}

#[tokio::test]
async fn answer_the_protocol_does_not_list_stops_the_connector() {
    halts_on(404).await;
    halts_on(302).await;
}

#[test]
fn iof_url_is_checked_before_the_connector_starts() {
    for url in [
        "no scheme",
        "ftp://iof.example",
        "https://iof.example/?a=1",
        "https://iof.example/#a",
    ] {
        assert!(IofUrl::new(url).is_err(), "{url:?}");
    }
    let long = format!("https://iof.example/{}", "a".repeat(70_000));
    assert_eq!(
        IofUrl::new(&long).unwrap_err(),
        format!("{long:?} is too long for an HTTP client to send")
    );
}

#[test]
fn connector_key_that_cannot_be_a_header_is_refused() {
    for key in ["k\r", "a b", "k\u{e9}"] {
        assert_eq!(
            ConnectorKey::new(key).unwrap_err(),
            "may hold only printable ASCII without spaces",
            "{key:?}"
        );
    }
    assert!(ConnectorKey::new("iof_connector_~!").is_ok());
}

#[tokio::test]
async fn base_url_path_is_kept() {
    let iof = FakeIof::start(vec![Some((200, "{}"))]).await;
    let (connector, answers) = connector(&format!("{}/iof/", iof.url));
    connector.check_in(&id("a"), None).unwrap();
    assert_eq!(drain(connector, answers).await, []);
    assert_eq!(
        iof.requests()[0].line,
        "POST /iof/connector/v1/devices/a/check-ins HTTP/1.1"
    );
}

#[tokio::test(start_paused = true)]
async fn waits_double_up_to_the_cap() {
    let iof = FakeIof::start(vec![
        Some((503, "")),
        Some((503, "")),
        Some((503, "")),
        Some((503, "")),
        Some((200, "{}")),
    ])
    .await;
    let (connector, answers) = connector_waiting(&iof.url, 10, 25);
    connector.check_in(&id("a"), Some(vec![1])).unwrap();
    assert_eq!(drain(connector, answers).await, []);
    assert_eq!(
        iof.gaps(),
        [10, 20, 25, 25].map(Duration::from_millis),
        "the clock is Tokio's paused one, so the gaps are exact"
    );
}

#[tokio::test(start_paused = true)]
async fn waits_at_least_as_long_as_retry_after_says() {
    let iof = FakeIof::start_with_headers(vec![
        Some((503, "Retry-After: 3\r\n", "")),
        // A Retry-After shorter than the connector's own wait does not shorten it.
        Some((503, "Retry-After: 0\r\n", "")),
        Some((429, "Retry-After: 2\r\n", "")),
        // One that is not a number of seconds is ignored.
        Some((503, "Retry-After: soon\r\n", "")),
        Some((200, "", "{}")),
    ])
    .await;
    let (connector, answers) = connector_waiting(&iof.url, 10, 25);
    connector.check_in(&id("a"), Some(vec![1])).unwrap();
    assert_eq!(drain(connector, answers).await, []);
    assert_eq!(
        iof.gaps(),
        [
            Duration::from_secs(3),
            Duration::from_millis(20),
            Duration::from_secs(2),
            Duration::from_millis(25),
        ],
        "the clock is Tokio's paused one, so the gaps are exact"
    );
}

#[tokio::test]
async fn stopped_connector_calls_iof_no_more() {
    let iof = FakeIof::start(vec![Some((503, "")); 5]).await;
    // A wait no test outlasts, so a second call could only come from a connector that
    // did not stop.
    let (connector, answers) = connector_waiting(&iof.url, 3_600_000, 3_600_000);
    connector.check_in(&id("a"), Some(vec![1])).unwrap();
    while iof.requests().is_empty() {
        tokio::task::yield_now().await;
    }
    connector.stop();
    let given = tokio::time::timeout(Duration::from_secs(10), drain(connector, answers))
        .await
        .expect("the stopped connector's worker did not end");
    assert_eq!(given, []);
    assert_eq!(iof.requests().len(), 1);
}
