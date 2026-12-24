//! The gateway's contact with a simulated device, against a stub of IoF's check-in call,
//! one test per way a contact can end (design/ble.md, "One contact").

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::post;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use iof_ble_gateway::fields::{DeviceFields, Fields, device_fields};
use iof_ble_gateway::frame::Control;
use iof_ble_gateway::gateway;
use iof_ble_gateway::iof::{Answer, ConnectorKey, Iof, IofUrl, Settings};
use iof_ble_gateway::sim::{Received, SimNetwork};
use tokio::sync::Notify;

/// What the stub answers to each call in turn, the last one for every call after.
type Answers = Arc<Mutex<Vec<(u16, String)>>>;
/// The device ID in the URL and the body of each call.
type Calls = Arc<Mutex<Vec<(String, String, String)>>>;

struct Stub {
    url: String,
    calls: Calls,
    called: Arc<Notify>,
}

impl Stub {
    /// Waits until `count` calls have come.
    async fn called(&self, count: usize) {
        tokio::time::timeout(WAIT, async {
            loop {
                let called = self.called.notified();
                if self.calls.lock().unwrap().len() >= count {
                    return;
                }
                called.await;
            }
        })
        .await
        .expect("the gateway never called IoF");
    }
}

async fn stub(answers: Vec<(u16, String)>) -> Stub {
    let calls: Calls = Arc::default();
    let called = Arc::new(Notify::new());
    let told = called.clone();
    let answers: Answers = Arc::new(Mutex::new(answers));
    let app = Router::new()
        .route(
            "/connector/v1/devices/{id}/check-ins",
            post(
                |State((calls, answers)): State<(Calls, Answers)>,
                 axum::extract::Path(id): axum::extract::Path<String>,
                 headers: axum::http::HeaderMap,
                 body: String| async move {
                    let auth = headers
                        .get("authorization")
                        .and_then(|value| value.to_str().ok())
                        .unwrap_or_default()
                        .to_owned();
                    calls.lock().unwrap().push((id, body, auth));
                    told.notify_waiters();
                    let mut answers = answers.lock().unwrap();
                    let (status, body) = if answers.len() > 1 {
                        answers.remove(0)
                    } else {
                        answers[0].clone()
                    };
                    (StatusCode::from_u16(status).unwrap(), body)
                },
            ),
        )
        .with_state((calls.clone(), answers));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    Stub { url, calls, called }
}

fn answer(set: Option<&[u8]>) -> (u16, String) {
    match set {
        Some(set) => (
            200,
            format!("{{\"flag_set\":\"{}\"}}", STANDARD.encode(set)),
        ),
        None => (200, "{}".to_owned()),
    }
}

fn iof(stub: &Stub, key: &str, attempts: u32) -> Arc<Iof> {
    iof_with(stub, key, attempts, DeviceFields::new(device_fields))
}

fn iof_with(stub: &Stub, key: &str, attempts: u32, fields: DeviceFields) -> Arc<Iof> {
    Arc::new(Iof::new(Settings {
        iof_url: IofUrl::new(&stub.url).unwrap(),
        connector_key: ConnectorKey::new(key).unwrap(),
        attempts,
        retry: Duration::from_millis(1),
        timeout: Duration::from_secs(5),
        fields,
    }))
}

const LINGER: Duration = Duration::from_millis(300);
const WAIT: Duration = Duration::from_secs(5);

/// A gateway on a new simulated network with chunks of 4 bytes, and the network.
fn gateway(iof: Arc<Iof>) -> SimNetwork {
    let (network, radio) = SimNetwork::new(4, 1000);
    tokio::spawn(gateway::run(radio, iof, LINGER));
    network
}

#[tokio::test]
async fn a_flag_set_across_chunks_reaches_the_device() {
    let set: Vec<u8> = (1..=11).collect();
    let stub = stub(vec![answer(Some(&set))]).await;
    let network = gateway(iof(&stub, "k", 1));
    network.connect("dev-1", None);
    assert_eq!(
        network.receive("dev-1", WAIT).await,
        Some(Received::Set(set))
    );
    assert_eq!(
        *stub.calls.lock().unwrap(),
        vec![("dev-1".to_owned(), "{}".to_owned(), "Bearer k".to_owned())]
    );
}

#[tokio::test]
async fn the_report_reaches_iof_unchanged_and_the_device_gets_the_set() {
    let report = vec![0xa5, 0, 1, 2, 3, 4, 5, 6, 7];
    let stub = stub(vec![answer(Some(&[9, 9]))]).await;
    let network = gateway(iof(&stub, "k", 1));
    network.connect("dev-1", Some(&report));
    assert_eq!(
        network.receive("dev-1", WAIT).await,
        Some(Received::Set(vec![9, 9]))
    );
    // The device is told its report was delivered, then gets the set.
    assert_eq!(network.controls("dev-1"), vec![Control::Delivered]);
    let calls = stub.calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(
        calls[0].1,
        format!("{{\"report\":\"{}\"}}", STANDARD.encode(&report))
    );
}

#[tokio::test]
async fn without_the_integrators_fields_the_call_has_no_fields() {
    assert_eq!(device_fields("dev-1"), None);
    let stub = stub(vec![answer(None)]).await;
    let iof = iof(&stub, "k", 1);
    assert_eq!(iof.check_in("dev-1", Some(&[1])).await, Ok(Answer::Nothing));
    assert_eq!(stub.calls.lock().unwrap()[0].1, r#"{"report":"AQ=="}"#);
}

#[tokio::test]
async fn the_fields_the_integrator_returns_go_with_each_call() {
    let stub = stub(vec![(503, String::new()), answer(None)]).await;
    let fields = DeviceFields::new(|device_id: &str| {
        Some(Fields::from([(
            "site".to_owned(),
            format!("{device_id}-site"),
        )]))
    });
    let network = gateway(iof_with(&stub, "k", 2, fields));
    network.connect("dev-1", Some(&[1]));
    assert_eq!(network.receive("dev-1", WAIT).await, None);
    assert_eq!(network.controls("dev-1"), vec![Control::Delivered]);
    let bodies: Vec<String> = stub
        .calls
        .lock()
        .unwrap()
        .iter()
        .map(|call| call.1.clone())
        .collect();
    assert_eq!(
        bodies,
        [r#"{"fields":{"site":"dev-1-site"},"report":"AQ=="}"#; 2]
    );
}

#[tokio::test]
async fn no_fields_from_the_integrator_leaves_fields_out_and_empty_ones_clear_them() {
    let stub = stub(vec![answer(None)]).await;
    let none = iof_with(&stub, "k", 1, DeviceFields::new(|_: &str| None));
    none.check_in("dev-1", None).await.unwrap();
    let empty = iof_with(
        &stub,
        "k",
        1,
        DeviceFields::new(|_: &str| Some(Fields::new())),
    );
    empty.check_in("dev-1", None).await.unwrap();
    let failing = iof_with(
        &stub,
        "k",
        1,
        DeviceFields::new(|_: &str| panic!("the database is down")),
    );
    failing.check_in("dev-1", None).await.unwrap();
    let bodies: Vec<String> = stub
        .calls
        .lock()
        .unwrap()
        .iter()
        .map(|call| call.1.clone())
        .collect();
    assert_eq!(bodies, ["{}", r#"{"fields":{}}"#, "{}"]);
}

#[tokio::test]
async fn iof_refusing_the_report_reaches_the_device_as_a_refusal() {
    let stub = stub(vec![(400, "{\"error\":\"malformed\"}".to_owned())]).await;
    let network = gateway(iof(&stub, "k", 3));
    network.connect("dev-1", Some(&[1, 2]));
    assert_eq!(
        network.receive("dev-1", WAIT).await,
        Some(Received::Refusal)
    );
    assert_eq!(network.controls("dev-1"), vec![Control::Refused]);
    // A refusal is not retried.
    assert_eq!(stub.calls.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn nothing_to_deliver_sends_the_device_no_flag_set_and_no_refusal() {
    let stub = stub(vec![answer(None)]).await;
    let network = gateway(iof(&stub, "k", 1));
    network.connect("dev-1", Some(&[1]));
    network.connect("dev-2", None);
    assert_eq!(
        network.receive("dev-1", Duration::from_millis(500)).await,
        None
    );
    assert_eq!(
        network.receive("dev-2", Duration::from_millis(100)).await,
        None
    );
    assert_eq!(stub.calls.lock().unwrap().len(), 2);
    // A report IoF took is Delivered; a check-in with none is Contact.
    assert_eq!(network.controls("dev-1"), vec![Control::Delivered]);
    assert_eq!(network.controls("dev-2"), vec![Control::Contact]);
}

#[tokio::test]
async fn a_report_sent_later_on_the_open_connection_is_a_second_check_in() {
    let stub = stub(vec![answer(None), answer(Some(&[7]))]).await;
    let network = gateway(iof(&stub, "k", 1));
    let device = network.connect("dev-1", None);
    stub.called(1).await;
    device.notify(&[1, 2, 3, 4, 5]);
    assert_eq!(
        network.receive("dev-1", WAIT).await,
        Some(Received::Set(vec![7]))
    );
    let calls = stub.calls.lock().unwrap();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].1, "{}");
    assert_eq!(
        calls[1].1,
        format!("{{\"report\":\"{}\"}}", STANDARD.encode([1, 2, 3, 4, 5]))
    );
}

#[tokio::test]
async fn iof_answering_503_is_called_again() {
    let stub = stub(vec![
        (503, "{}".to_owned()),
        (503, "{}".to_owned()),
        answer(Some(&[1])),
    ])
    .await;
    let network = gateway(iof(&stub, "k", 3));
    network.connect("dev-1", None);
    assert_eq!(
        network.receive("dev-1", WAIT).await,
        Some(Received::Set(vec![1]))
    );
    assert_eq!(stub.calls.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn after_a_503_with_retry_after_the_call_waits_at_least_that_long() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let times = calls.clone();
    let app = Router::new().route(
        "/connector/v1/devices/{id}/check-ins",
        post(move || async move {
            let mut times = times.lock().unwrap();
            times.push(std::time::Instant::now());
            use axum::response::IntoResponse;
            if times.len() == 1 {
                (
                    StatusCode::SERVICE_UNAVAILABLE,
                    [("retry-after", "1")],
                    "{}",
                )
                    .into_response()
            } else {
                (StatusCode::OK, "{}").into_response()
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let iof = Iof::new(Settings {
        iof_url: IofUrl::new(&url).unwrap(),
        connector_key: ConnectorKey::new("k").unwrap(),
        attempts: 2,
        retry: Duration::from_millis(1),
        timeout: Duration::from_secs(5),
        fields: DeviceFields::new(device_fields),
    });
    assert_eq!(iof.check_in("dev-1", None).await, Ok(Answer::Nothing));
    let calls = calls.lock().unwrap();
    assert_eq!(calls.len(), 2);
    assert!(calls[1] - calls[0] >= Duration::from_secs(1));
}

#[tokio::test]
async fn a_call_that_fails_every_attempt_tells_the_device_nothing() {
    let stub = stub(vec![(503, "{}".to_owned())]).await;
    let network = gateway(iof(&stub, "k", 2));
    network.connect("dev-1", Some(&[1]));
    assert_eq!(
        network.receive("dev-1", Duration::from_millis(500)).await,
        None
    );
    assert_eq!(stub.calls.lock().unwrap().len(), 2);
    // No Delivered: the device keeps the report for its next contact.
    assert_eq!(network.controls("dev-1"), vec![]);
}

#[tokio::test]
async fn a_revoked_key_stops_the_gateway_calling_iof_for_every_device() {
    let stub = stub(vec![(401, "{\"error\":\"bad key\"}".to_owned())]).await;
    let network = gateway(iof(&stub, "k", 5));
    network.connect("dev-1", None);
    assert_eq!(
        network.receive("dev-1", Duration::from_millis(400)).await,
        None
    );
    network.connect("dev-2", None);
    assert_eq!(
        network.receive("dev-2", Duration::from_millis(400)).await,
        None
    );
    assert_eq!(stub.calls.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_device_id_that_is_not_one_url_segment_is_never_sent_to_iof() {
    let stub = stub(vec![answer(Some(&[1]))]).await;
    let network = gateway(iof(&stub, "k", 1));
    network.connect("..", None);
    network.connect("", None);
    assert_eq!(
        network.receive("..", Duration::from_millis(400)).await,
        None
    );
    assert_eq!(network.receive("", Duration::from_millis(100)).await, None);
    assert!(stub.calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_device_id_with_a_slash_is_one_percent_encoded_segment() {
    let stub = stub(vec![answer(Some(&[1]))]).await;
    let network = gateway(iof(&stub, "k", 1));
    network.connect("a/b c", None);
    assert_eq!(
        network.receive("a/b c", WAIT).await,
        Some(Received::Set(vec![1]))
    );
    assert_eq!(stub.calls.lock().unwrap()[0].0, "a/b c");
}

#[tokio::test]
async fn a_second_connection_with_the_same_id_is_dropped_while_the_first_is_in_contact() {
    let stub = stub(vec![answer(Some(&[1]))]).await;
    let network = gateway(iof(&stub, "k", 1));
    let _first = network.connect("dev-1", None);
    // The first stays open and silent, so its contact runs for the linger.
    let _ = network.receive("dev-1", WAIT).await;
    let _second = network.connect("dev-1", None);
    // The first has answered and lingers; the second asked while it ran, so no second call.
    // pause: only time shows that no call comes.
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(stub.calls.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn the_key_is_the_check_in_calls_bearer_token_and_nothing_else() {
    // The key is in the Authorization header and in neither the URL nor the body.
    let stub = stub(vec![answer(Some(&[1]))]).await;
    let network = gateway(iof(&stub, "iof_connector_secret", 1));
    network.connect("dev-1", Some(&[1]));
    network.receive("dev-1", WAIT).await;
    let calls = stub.calls.lock().unwrap();
    assert_eq!(calls[0].2, "Bearer iof_connector_secret");
    assert!(
        calls
            .iter()
            .all(|(id, body, _)| !id.contains("secret") && !body.contains("secret"))
    );
}

/// One check-in with a report against a stub that answers `status` and `body` every time,
/// with 2 attempts: the calls the stub saw and the controls the device got.
async fn one_report_against(status: u16, body: &str) -> (usize, Vec<Control>) {
    let stub = stub(vec![(status, body.to_owned())]).await;
    let network = gateway(iof(&stub, "k", 2));
    network.connect("dev-1", Some(&[1]));
    assert_eq!(
        network.receive("dev-1", Duration::from_millis(500)).await,
        None
    );
    let calls = stub.calls.lock().unwrap().len();
    (calls, network.controls("dev-1"))
}

#[tokio::test]
async fn a_status_to_repeat_is_called_again_and_never_tells_the_device_delivered() {
    for status in [429, 500, 502] {
        assert_eq!(one_report_against(status, "{}").await, (2, vec![]));
    }
}

#[tokio::test]
async fn a_200_that_is_not_a_check_in_answer_is_called_again_and_not_delivered() {
    for body in [
        "not json",
        "[]",
        "{\"flag_set\":5}",
        "{\"flag_set\":\"!!\"}",
    ] {
        assert_eq!(one_report_against(200, body).await, (2, vec![]), "{body}");
    }
}

#[tokio::test]
async fn a_413_or_414_drops_that_call_and_the_gateway_goes_on_for_other_devices() {
    for status in [413, 414] {
        assert_eq!(one_report_against(status, "{}").await, (1, vec![]));
    }
    let stub = stub(vec![(413, "{}".to_owned()), answer(Some(&[1]))]).await;
    let network = gateway(iof(&stub, "k", 3));
    network.connect("dev-1", Some(&[1]));
    // The stub answers calls in the order they come, so dev-1's must come first.
    stub.called(1).await;
    network.connect("dev-2", None);
    assert_eq!(
        network.receive("dev-2", WAIT).await,
        Some(Received::Set(vec![1]))
    );
}

#[tokio::test]
async fn a_403_or_an_unlisted_status_stops_the_gateway_calling_iof() {
    for status in [403, 404] {
        let stub = stub(vec![(status, "{}".to_owned())]).await;
        let network = gateway(iof(&stub, "k", 5));
        network.connect("dev-1", None);
        assert_eq!(
            network.receive("dev-1", Duration::from_millis(300)).await,
            None
        );
        network.connect("dev-2", None);
        assert_eq!(
            network.receive("dev-2", Duration::from_millis(300)).await,
            None
        );
        assert_eq!(stub.calls.lock().unwrap().len(), 1, "{status}");
    }
}

#[tokio::test]
async fn a_device_id_too_long_for_a_url_is_never_sent_to_iof() {
    let stub = stub(vec![answer(Some(&[1]))]).await;
    let network = gateway(iof(&stub, "k", 1));
    let id = "x".repeat(70_000);
    network.connect(&id, None);
    assert_eq!(network.receive(&id, Duration::from_millis(400)).await, None);
    assert!(stub.calls.lock().unwrap().is_empty());
}

#[test]
fn a_base_url_or_key_that_cannot_work_is_refused_at_start() {
    for url in [
        "not a url",
        "ftp://iof.example",
        "https://iof.example/?a=b",
        "https://iof.example/#f",
    ] {
        assert!(IofUrl::new(url).is_err(), "{url}");
    }
    assert!(IofUrl::new(&format!("https://iof.example/{}", "x".repeat(70_000))).is_err());
    for key in ["", "has space", "caf\u{e9}"] {
        assert!(ConnectorKey::new(key).is_err(), "{key:?}");
    }
}
