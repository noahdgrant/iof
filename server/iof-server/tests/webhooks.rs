//! Webhooks: endpoints, the events they get, and the deliveries IoF sends them (IOF-216 to
//! IOF-220, IOF-240). See `design/webhooks.md`. Receivers listen on a local port, and
//! the dispatcher reads a clock each test sets.

use iof_server_test_support::database as test_database;

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Value, json};
use sqlx::AnyPool;
use tokio::io::AsyncReadExt;
use tower::ServiceExt;
use wiremock::{Mock, MockServer, ResponseTemplate, matchers};

use iof_protocol::report::{
    Declared, FlagState, Full, Refusal, RefusalReason, Report, RevertReason, State,
};
use iof_protocol::vectors;
use iof_server::config;
use iof_server::keys;
use iof_server::server::{App, routes};
use iof_server::signer::Signer;
use iof_server::webhooks::delivery::{Dispatcher, sign};
use iof_server::webhooks::{self, Registration};
use iof_server::{api, database, projects, reports};

/// The clock's reading when a test starts, in Unix milliseconds.
const START: i64 = 1_764_633_600_000;

/// A server with webhooks on: three attempts, the first retry after 30 seconds, finished
/// deliveries kept for an hour, and http endpoints allowed for the receivers here.
struct Install {
    _dir: tempfile::TempDir,
    pool: AnyPool,
    clock: Arc<AtomicI64>,
    router: Router,
    dispatcher: Arc<Dispatcher>,
    root: String,
}

fn settings() -> config::Webhooks {
    config::Webhooks {
        timeout: Duration::from_secs(3600),
        attempts: 3,
        first_retry: Duration::from_secs(30),
        keep: Duration::from_secs(3600),
        allow_http: true,
    }
}

impl Install {
    async fn new() -> Self {
        Self::with(settings()).await
    }

    async fn with(settings: config::Webhooks) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = test_database::database(dir.path());
        database::migrate(&path).await.unwrap();
        let pool = database::pool(&path).await.unwrap();
        let mut connection = pool.acquire().await.unwrap();
        let (_, root) = keys::create_install_admin(&mut connection, "root", "test", 1)
            .await
            .unwrap();
        projects::create(&mut connection, "lab", 1).await.unwrap();
        drop(connection);
        let clock = Arc::new(AtomicI64::new(START));
        let read = clock.clone();
        let read: api::Clock = Arc::new(move || read.load(Ordering::SeqCst));
        let router = api::router(pool.clone(), false, read.clone(), Vec::new());
        let dispatcher = Arc::new(Dispatcher::new(pool.clone(), settings, read).unwrap());
        Self {
            _dir: dir,
            pool,
            clock,
            router,
            dispatcher,
            root,
        }
    }

    /// Calls the operator API as the install admin in `project`, expecting success.
    async fn ok(&self, project: &str, method: Method, path: &str, body: Option<Value>) -> Value {
        let request = Request::builder()
            .method(method.clone())
            .uri(path)
            .header("authorization", format!("Bearer {}", self.root))
            .header("IoF-Project", project)
            .header("content-type", "application/json");
        let body = body.map_or(Body::empty(), |body| Body::from(body.to_string()));
        let response = self
            .router
            .clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let answer: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        assert!(status.is_success(), "{method} {path}: {status} {answer}");
        answer
    }

    /// Registers an endpoint of `project` and returns its ID and secret.
    async fn endpoint(&self, project: &str, url: &str, events: &[&str]) -> (i64, String) {
        let mut connection = self.pool.acquire().await.unwrap();
        let events: Vec<String> = events.iter().map(|event| (*event).to_owned()).collect();
        let registration = Registration { allow_http: true };
        let created = webhooks::create(&mut connection, project, url, &events, registration, START)
            .await
            .unwrap();
        (created.webhook.id, created.secret)
    }

    async fn flag(&self, project: &str, name: &str) {
        let body = Some(json!({"name": name}));
        self.ok(project, Method::POST, "/v1/flags", body).await;
    }

    async fn disable(&self, project: &str, flag: &str) {
        let path = format!("/v1/flags/{flag}/disable");
        self.ok(project, Method::PUT, &path, None).await;
    }

    async fn report(&self, report: Report) {
        let mut connection = self.pool.acquire().await.unwrap();
        let device = report.device_id.clone();
        reports::apply(&mut connection, "default", &device, Some(&report), START)
            .await
            .unwrap();
    }

    async fn deliveries(&self, project: &str, endpoint: i64) -> Vec<Value> {
        let path = format!("/v1/webhooks/{endpoint}/deliveries");
        let answer = self.ok(project, Method::GET, &path, None).await;
        answer["deliveries"].as_array().unwrap().clone()
    }

    /// Sends what is due `seconds` after the test's start.
    async fn at(&self, seconds: i64) {
        self.clock.store(START + seconds * 1000, Ordering::SeqCst);
        self.dispatcher.deliver_due().await;
    }
}

/// A receiver that answers every delivery with `status`.
async fn receiver(status: u16) -> MockServer {
    let server = MockServer::start().await;
    answer(&server, status).await;
    server
}

async fn answer(server: &MockServer, status: u16) {
    Mock::given(matchers::method("POST"))
        .respond_with(ResponseTemplate::new(status))
        .mount(server)
        .await;
}

/// Each delivery a receiver got: its headers' values and its body.
struct Got {
    id: String,
    timestamp: String,
    signature: String,
    text: String,
    body: Value,
}

async fn got(server: &MockServer) -> Vec<Got> {
    server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .map(|request| {
            let header = |name: &str| request.headers[name].to_str().unwrap().to_owned();
            let text = String::from_utf8(request.body.clone()).unwrap();
            assert_eq!(header("content-type"), "application/json");
            Got {
                id: header("webhook-id"),
                timestamp: header("webhook-timestamp"),
                signature: header("webhook-signature"),
                body: serde_json::from_str(&text).unwrap(),
                text,
            }
        })
        .collect()
}

fn types(got: &[Got]) -> Vec<&str> {
    got.iter()
        .map(|delivery| delivery.body["type"].as_str().unwrap())
        .collect()
}

/// Whether a receiver holding `secret` accepts the delivery, checked as the guide says.
fn verifies(secret: &str, delivery: &Got) -> bool {
    let key = BASE64
        .decode(secret.strip_prefix("whsec_").unwrap())
        .unwrap();
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, &key);
    let signed = format!("{}.{}.{}", delivery.id, delivery.timestamp, delivery.text);
    let signature = BASE64
        .decode(delivery.signature.strip_prefix("v1,").unwrap())
        .unwrap();
    ring::hmac::verify(&key, signed.as_bytes(), &signature).is_ok()
}

// Signing: IOF-217.

/// The example in docs/webhooks.md, whose signature was computed with Python's hmac.
#[test]
fn the_signature_is_the_one_of_the_guides_example() {
    let secret: Vec<u8> = (0..32).collect();
    let body = r#"{"id":"evt_00112233445566778899aabbccddeeff","type":"flag.disabled","created_at":1764633600000,"project":"default","data":{"flag":"new-radio","by":"alice","by_kind":"key"}}"#;

    let signature = sign(
        &secret,
        "evt_00112233445566778899aabbccddeeff",
        1_764_633_600,
        body,
    );

    assert_eq!(signature, "v1,nlVX5ni1ao5q53EAyFVbM4vBWWT8pWQ5oaKXoC5YPic=");
}

#[tokio::test]
async fn a_delivery_verifies_with_its_endpoints_secret_and_not_with_anothers() {
    let install = Install::new().await;
    let first = receiver(200).await;
    let second = receiver(204).await;
    let (_, mine) = install
        .endpoint("default", &first.uri(), &["flag.disabled"])
        .await;
    let (_, theirs) = install
        .endpoint("default", &second.uri(), &["flag.disabled"])
        .await;
    install.flag("default", "new-radio").await;
    install.disable("default", "new-radio").await;

    install.at(5).await;

    let delivery = &got(&first).await[0];
    assert!(verifies(&mine, delivery));
    assert!(!verifies(&theirs, delivery));
    assert!(verifies(&theirs, &got(&second).await[0]));
    assert_eq!(delivery.timestamp, "1764633605");
    assert_eq!(delivery.body["id"], json!(delivery.id));
    assert_eq!(delivery.body["created_at"], json!(START));
    assert_eq!(delivery.body["project"], "default");
    assert_eq!(
        delivery.body["data"],
        json!({"flag": "new-radio", "by": "root", "by_kind": "key"})
    );
}

// The events: IOF-216, IOF-187.

#[tokio::test]
async fn each_flag_change_and_disable_makes_its_event() {
    let install = Install::new().await;
    let all = receiver(200).await;
    install
        .endpoint("default", &all.uri(), &webhooks::EVENT_TYPES)
        .await;

    install.flag("default", "new-radio").await;
    let flag = "/v1/flags/new-radio";
    install
        .ok(
            "default",
            Method::PUT,
            &format!("{flag}/limits"),
            Some(json!({"hardware": ["B"]})),
        )
        .await;
    install
        .ok(
            "default",
            Method::PUT,
            &format!("{flag}/settings/devices/d1"),
            Some(json!({"value": "on"})),
        )
        .await;
    install
        .ok(
            "default",
            Method::PUT,
            &format!("{flag}/settings/all"),
            Some(json!({"value": "25%"})),
        )
        .await;
    install
        .ok(
            "default",
            Method::POST,
            &format!("{flag}/retries"),
            Some(json!({})),
        )
        .await;
    install.disable("default", "new-radio").await;
    install
        .ok("default", Method::DELETE, &format!("{flag}/disable"), None)
        .await;
    install.ok("default", Method::DELETE, flag, None).await;
    // Neither a group nor a key is a flag change.
    install
        .ok(
            "default",
            Method::POST,
            "/v1/groups",
            Some(json!({"name": "lab"})),
        )
        .await;
    // One delivery for each endpoint is under way at a time.
    for _ in 0..9 {
        install.at(0).await;
    }

    let got = got(&all).await;
    assert_eq!(
        types(&got),
        [
            "flag.created",
            "flag.limits_set",
            "flag.setting_set",
            "flag.setting_set",
            "flag.retried",
            "flag.disabled",
            "flag.enabled",
            "flag.deleted",
        ]
    );
    assert_eq!(got[0].body["data"]["flag"], "new-radio");
    assert_eq!(
        got[2].body["data"],
        json!({"flag": "new-radio", "scope": "device", "device": "d1", "value": "on",
               "by": "root", "by_kind": "key"})
    );
    assert_eq!(
        got[3].body["data"],
        json!({"flag": "new-radio", "scope": "all", "value": "25%", "by": "root", "by_kind": "key"})
    );
    let mut ids: Vec<&str> = got.iter().map(|delivery| delivery.id.as_str()).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 8, "two events carry different IDs");
    assert!(
        ids.iter()
            .all(|id| id.starts_with("evt_") && id.len() == 36)
    );
}

#[tokio::test]
async fn an_endpoint_gets_only_the_events_it_chose_from_its_own_project() {
    let install = Install::new().await;
    let disabled = receiver(200).await;
    install
        .endpoint("default", &disabled.uri(), &["flag.disabled"])
        .await;
    install.flag("default", "new-radio").await;
    install.flag("lab", "dark-mode").await;
    install.disable("lab", "dark-mode").await;
    install.disable("default", "new-radio").await;

    for _ in 0..3 {
        install.at(0).await;
    }

    let got = got(&disabled).await;
    assert_eq!(types(&got), ["flag.disabled"]);
    assert_eq!(got[0].body["data"]["flag"], "new-radio");
}

#[tokio::test]
async fn a_plugins_events_reach_the_endpoints_that_chose_plugin_events() {
    let install = Install::new().await;
    let plugins = receiver(200).await;
    let disabled = receiver(200).await;
    install
        .endpoint("default", &plugins.uri(), &["plugin"])
        .await;
    install
        .endpoint("default", &disabled.uri(), &["flag.disabled"])
        .await;
    let mut connection = install.pool.acquire().await.unwrap();
    webhooks::emit(
        &mut connection,
        "default",
        "plugin.schedule_paused",
        json!({"flag": "new-radio"}),
        START,
    )
    .await
    .unwrap();
    drop(connection);

    install.at(0).await;

    assert_eq!(types(&got(&plugins).await), ["plugin.schedule_paused"]);
    assert!(got(&disabled).await.is_empty());
}

fn state(name: &str, state: FlagState, revert_number: Option<u64>) -> State {
    State {
        name: name.to_owned(),
        state,
        waiting_for_restart: false,
        revert_reason: revert_number.map(|_| RevertReason::Reset),
        revert_number,
        confirmed_by_condition: false,
    }
}

fn report(sequence: u64, full: bool, states: Vec<State>) -> Report {
    Report {
        version: (1, 0),
        device_id: "d1".to_owned(),
        sequence,
        held_set: None,
        full: full.then(|| Full {
            firmware_version: "1.0.0".to_owned(),
            hardware_revision: "B".to_owned(),
            declared: vec![Declared {
                name: "new-radio".to_owned(),
                restart: false,
            }],
        }),
        states,
        refusal: None,
        key_ids: None,
        fields: None,
        take: None,
    }
}

#[tokio::test]
async fn a_device_report_makes_an_event_only_when_a_state_is_new() {
    let install = Install::new().await;
    let devices = receiver(200).await;
    install
        .endpoint(
            "default",
            &devices.uri(),
            &["device.flag_confirmed", "device.flag_reverted"],
        )
        .await;
    let confirmed = || state("new-radio", FlagState::Confirmed, None);
    let reverted = |number| state("new-radio", FlagState::Reverted, Some(number));

    install.report(report(1, true, vec![confirmed()])).await;
    // A device says again what it holds, in a full report and in a changes-only one.
    install.report(report(2, true, vec![confirmed()])).await;
    install.report(report(3, false, vec![confirmed()])).await;
    install.report(report(4, false, vec![reverted(1)])).await;
    install.report(report(5, true, vec![reverted(1)])).await;
    install.report(report(6, false, vec![reverted(2)])).await;
    for _ in 0..4 {
        install.at(0).await;
    }

    let got = got(&devices).await;
    assert_eq!(
        types(&got),
        [
            "device.flag_confirmed",
            "device.flag_reverted",
            "device.flag_reverted"
        ]
    );
    assert_eq!(
        got[0].body["data"],
        json!({"device": "d1", "flag": "new-radio"})
    );
    assert_eq!(
        got[1].body["data"],
        json!({"device": "d1", "flag": "new-radio", "reason": "reset", "revert_number": 1})
    );
    assert_eq!(got[2].body["data"]["revert_number"], 2);
}

/// IOF-280: an agent that sends no take number can deliver an older take last. The record
/// keeps the flag reverted, so webhooks are not told it was confirmed.
#[tokio::test]
async fn a_late_state_the_record_refuses_makes_no_event() {
    let install = Install::new().await;
    let devices = receiver(200).await;
    install
        .endpoint(
            "default",
            &devices.uri(),
            &["device.flag_confirmed", "device.flag_reverted"],
        )
        .await;
    let on_trial = state("new-radio", FlagState::OnTrial, None);
    let reverted = state("new-radio", FlagState::Reverted, Some(1));
    let confirmed = state("new-radio", FlagState::Confirmed, None);

    install.report(report(1, true, vec![on_trial])).await;
    install.report(report(2, false, vec![reverted])).await;
    install.report(report(2, false, vec![confirmed])).await;
    for _ in 0..2 {
        install.at(0).await;
    }

    assert_eq!(types(&got(&devices).await), ["device.flag_reverted"]);
}

#[tokio::test]
async fn a_revert_without_a_number_and_a_flag_named_twice_make_one_event_each() {
    let install = Install::new().await;
    let devices = receiver(200).await;
    install
        .endpoint(
            "default",
            &devices.uri(),
            &["device.flag_confirmed", "device.flag_reverted"],
        )
        .await;
    let reverted = || state("new-radio", FlagState::Reverted, None);
    let confirmed = || state("dark-mode", FlagState::Confirmed, None);

    install.report(report(1, true, vec![reverted()])).await;
    install.report(report(2, false, vec![reverted()])).await;
    install
        .report(report(3, false, vec![confirmed(), confirmed()]))
        .await;
    for _ in 0..4 {
        install.at(0).await;
    }

    let got = got(&devices).await;
    assert_eq!(
        types(&got),
        ["device.flag_reverted", "device.flag_confirmed"]
    );
}

#[tokio::test]
async fn a_refused_set_makes_one_event_for_each_new_refusal() {
    let install = Install::new().await;
    let refusals = receiver(200).await;
    install
        .endpoint("default", &refusals.uri(), &["device.set_refused"])
        .await;
    install.report(report(1, true, vec![])).await;
    sqlx::query(
        "INSERT INTO device_sets (device_id, number, content_hash, bytes, key_id)
         VALUES ('d1', 7, $1, $1, 1)",
    )
    .bind(vec![0u8])
    .execute(&install.pool)
    .await
    .unwrap();
    let refusing = |sequence, set, reason| Report {
        refusal: Some(Refusal { set, reason }),
        ..report(sequence, false, vec![])
    };

    install
        .report(refusing(2, 7, RefusalReason::TooLarge))
        .await;
    install
        .report(refusing(3, 7, RefusalReason::TooLarge))
        .await;
    // A refusal of a set IoF did not build records nothing.
    install.report(refusing(4, 6, RefusalReason::Older)).await;
    install
        .report(refusing(5, 0, RefusalReason::Signature))
        .await;
    for _ in 0..3 {
        install.at(0).await;
    }

    let got = got(&refusals).await;
    assert_eq!(types(&got), ["device.set_refused", "device.set_refused"]);
    assert_eq!(
        got[0].body["data"],
        json!({"device": "d1", "set": 7, "reason": "too_large"})
    );
    assert_eq!(got[1].body["data"]["reason"], "signature");
}

/// A device's first check-in, and again once it is removed (IOF-351).
#[tokio::test]
async fn a_device_s_first_check_in_makes_one_event_and_again_once_it_is_removed() {
    let install = Install::new().await;
    let new = receiver(200).await;
    install
        .endpoint("default", &new.uri(), &["device.first_check_in"])
        .await;
    let mut connection = install.pool.acquire().await.unwrap();
    // A check-in without a report records the device as well.
    reports::apply(&mut connection, "default", "d2", None, START)
        .await
        .unwrap();
    drop(connection);

    install.report(report(1, true, vec![])).await;
    install.report(report(2, false, vec![])).await;
    install
        .ok("default", Method::DELETE, "/v1/devices/d1", None)
        .await;
    install.report(report(1, true, vec![])).await;
    for _ in 0..4 {
        install.at(0).await;
    }

    let got = got(&new).await;
    let devices: Vec<&Value> = got.iter().map(|got| &got.body["data"]).collect();
    assert_eq!(types(&got), ["device.first_check_in"; 3]);
    assert_eq!(
        devices,
        [
            &json!({"device": "d2"}),
            &json!({"device": "d1"}),
            &json!({"device": "d1"})
        ]
    );
}

/// A reset device numbers its reports from 0 again, so its refusal is taken from a report
/// older than the one on record.
#[tokio::test]
async fn a_reset_device_s_refusal_makes_one_event() {
    let install = Install::new().await;
    let refusals = receiver(200).await;
    install
        .endpoint("default", &refusals.uri(), &["device.set_refused"])
        .await;
    install.report(report(5, true, vec![])).await;
    sqlx::query(
        "INSERT INTO device_sets (device_id, number, content_hash, bytes, key_id)
         VALUES ('d1', 7, $1, $1, 1)",
    )
    .bind(vec![0u8])
    .execute(&install.pool)
    .await
    .unwrap();
    // Asks for a full report, which is when an older report's refusal is taken.
    install.report(report(0, true, vec![])).await;
    // May be a late copy about an earlier set, as the device holds the key of this one.
    let unnumbered = Report {
        key_ids: Some(vec![1]),
        refusal: Some(Refusal {
            set: 0,
            reason: RefusalReason::Signature,
        }),
        ..report(1, false, vec![])
    };
    let numbered = Report {
        refusal: Some(Refusal {
            set: 7,
            reason: RefusalReason::TooLarge,
        }),
        ..report(2, false, vec![])
    };

    install.report(unnumbered).await;
    install.report(numbered.clone()).await;
    install.report(numbered).await;
    for _ in 0..3 {
        install.at(0).await;
    }

    let got = got(&refusals).await;
    assert_eq!(types(&got), ["device.set_refused"]);
    assert_eq!(
        got[0].body["data"],
        json!({"device": "d1", "set": 7, "reason": "too_large"})
    );
}

// Retries: IOF-219, IOF-218.

#[tokio::test]
async fn a_failed_delivery_is_retried_with_a_doubling_wait_and_the_same_id() {
    let install = Install::new().await;
    let flaky = MockServer::start().await;
    Mock::given(matchers::method("POST"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(2)
        .mount(&flaky)
        .await;
    answer(&flaky, 200).await;
    let (id, secret) = install
        .endpoint("default", &flaky.uri(), &["flag.created"])
        .await;
    install.flag("default", "new-radio").await;

    install.at(0).await;
    let first = install.deliveries("default", id).await;
    install.at(29).await;
    let before_the_first_wait_ends = got(&flaky).await.len();
    install.at(30).await;
    install.at(89).await;
    let before_the_second_wait_ends = got(&flaky).await.len();
    install.at(90).await;

    let got = got(&flaky).await;
    assert_eq!(before_the_first_wait_ends, 1);
    assert_eq!(before_the_second_wait_ends, 2);
    assert_eq!(got.len(), 3);
    assert!(got.iter().all(|delivery| delivery.id == got[0].id));
    assert!(got.iter().all(|delivery| delivery.text == got[0].text));
    assert!(got.iter().all(|delivery| verifies(&secret, delivery)));
    assert_eq!(got[2].timestamp, "1764633690");
    assert_eq!(
        first,
        [
            json!({"event_id": got[0].id, "type": "flag.created", "state": "pending",
                "attempts": 1, "created_at": START, "last_attempt_at": START,
                "next_attempt_at": START + 30_000, "response_status": 503,
                "error": "the receiver answered 503 Service Unavailable"})
        ]
    );
    assert_eq!(
        install.deliveries("default", id).await,
        [
            json!({"event_id": got[0].id, "type": "flag.created", "state": "delivered",
                "attempts": 3, "created_at": START, "last_attempt_at": START + 90_000,
                "next_attempt_at": null, "response_status": 200, "error": null})
        ]
    );
}

#[tokio::test]
async fn a_delivery_fails_when_its_attempts_are_spent() {
    let install = Install::new().await;
    let down = receiver(500).await;
    let (id, _) = install
        .endpoint("default", &down.uri(), &["flag.created"])
        .await;
    install.flag("default", "new-radio").await;

    for seconds in [0, 30, 90, 1000] {
        install.at(seconds).await;
    }

    assert_eq!(got(&down).await.len(), 3);
    let listed = install.deliveries("default", id).await;
    assert_eq!(listed[0]["state"], "failed");
    assert_eq!(listed[0]["attempts"], 3);
    assert_eq!(listed[0]["next_attempt_at"], Value::Null);
}

#[tokio::test]
async fn an_answer_that_cannot_pass_fails_the_delivery_at_once() {
    // A redirect is not followed, so the place it names gets nothing.
    let elsewhere = receiver(200).await;
    let moved = MockServer::start().await;
    Mock::given(matchers::method("POST"))
        .respond_with(ResponseTemplate::new(307).insert_header("location", elsewhere.uri()))
        .mount(&moved)
        .await;
    for (server, status) in [(receiver(404).await, 404), (moved, 307)] {
        let install = Install::new().await;
        let (id, _) = install
            .endpoint("default", &server.uri(), &["flag.created"])
            .await;
        install.flag("default", "new-radio").await;

        install.at(0).await;
        install.at(1000).await;

        assert_eq!(got(&server).await.len(), 1, "{status}");
        let listed = install.deliveries("default", id).await;
        assert_eq!(
            (&listed[0]["state"], &listed[0]["response_status"]),
            (&json!("failed"), &json!(status))
        );
    }
    assert!(got(&elsewhere).await.is_empty());
}

#[tokio::test]
async fn an_answer_that_asks_for_later_is_retried() {
    for status in [408, 425, 429] {
        let install = Install::new().await;
        let server = receiver(status).await;
        let (id, _) = install
            .endpoint("default", &server.uri(), &["flag.created"])
            .await;
        install.flag("default", "new-radio").await;

        install.at(0).await;

        let listed = install.deliveries("default", id).await;
        assert_eq!(
            (&listed[0]["state"], &listed[0]["response_status"]),
            (&json!("pending"), &json!(status))
        );
    }
}

#[tokio::test]
async fn a_timeout_and_a_refused_connection_are_retried() {
    let silent = Silent::start().await;
    // Port 1, which nothing listens on. A port bound and freed could be taken again by
    // another test's receiver before the delivery, which would then answer.
    let freed = "127.0.0.1:1";
    for (url, error) in [
        (silent.url.clone(), "no answer within the timeout"),
        (format!("http://{freed}/hook"), "cannot reach the receiver"),
    ] {
        let install = Install::with(config::Webhooks {
            timeout: Duration::from_millis(200),
            ..settings()
        })
        .await;
        let (id, _) = install.endpoint("default", &url, &["flag.created"]).await;
        install.flag("default", "new-radio").await;

        install.at(0).await;

        let listed = install.deliveries("default", id).await;
        assert_eq!(listed[0]["state"], "pending", "{url}");
        assert_eq!(listed[0]["response_status"], Value::Null);
        let said = listed[0]["error"].as_str().unwrap();
        assert!(said.starts_with(error), "{said}");
    }
}

#[tokio::test]
async fn a_failing_endpoint_is_left_alone_until_its_first_wait_ends() {
    let install = Install::new().await;
    let down = receiver(500).await;
    install
        .endpoint("default", &down.uri(), &["flag.created"])
        .await;
    install.flag("default", "new-radio").await;
    install.flag("default", "dark-mode").await;

    install.at(0).await;
    install.at(29).await;

    assert_eq!(got(&down).await.len(), 1);
}

#[tokio::test]
async fn changing_a_failing_endpoint_ends_its_hold() {
    let install = Install::new().await;
    let down = receiver(503).await;
    let fixed = receiver(200).await;
    let (id, _) = install
        .endpoint("default", &down.uri(), &["flag.created"])
        .await;
    install.flag("default", "new-radio").await;
    install.flag("default", "dark-mode").await;
    install.at(0).await;

    let mut connection = install.pool.acquire().await.unwrap();
    let events = ["flag.created".to_owned()];
    let registration = Registration { allow_http: true };
    webhooks::update(
        &mut connection,
        "default",
        id,
        &fixed.uri(),
        &events,
        registration,
    )
    .await
    .unwrap();
    drop(connection);
    install.at(0).await;

    let got = got(&fixed).await;
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].body["data"]["flag"], "dark-mode");
}

/// Makes saving the result of any delivery to the endpoint `id` fail, as a full disk would.
async fn refuse_records(pool: &AnyPool, id: i64) {
    // The two databases write a trigger differently.
    let trigger = if pool.connect_options().database_url.scheme() == "sqlite" {
        format!(
            "CREATE TRIGGER full_disk BEFORE UPDATE ON webhook_deliveries WHEN OLD.webhook = {id}
             BEGIN SELECT RAISE(ABORT, 'the disk is full'); END"
        )
    } else {
        format!(
            "CREATE FUNCTION full_disk() RETURNS trigger LANGUAGE plpgsql
                 AS $$ BEGIN RAISE EXCEPTION 'the disk is full'; END $$;
             CREATE TRIGGER full_disk BEFORE UPDATE ON webhook_deliveries FOR EACH ROW
                 WHEN (OLD.webhook = {id}) EXECUTE FUNCTION full_disk()"
        )
    };
    sqlx::raw_sql(sqlx::AssertSqlSafe(trigger))
        .execute(pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_delivery_whose_result_cannot_be_saved_waits_before_it_is_sent_again() {
    let install = Install::new().await;
    let server = receiver(200).await;
    let (id, _) = install
        .endpoint("default", &server.uri(), &["flag.created"])
        .await;
    refuse_records(&install.pool, id).await;
    install.flag("default", "new-radio").await;

    install.at(0).await;
    install.at(29).await;
    let within_the_first_wait = got(&server).await.len();
    install.at(30).await;

    let got = got(&server).await;
    assert_eq!(within_the_first_wait, 1);
    assert_eq!(got.len(), 2);
    assert_eq!(got[0].id, got[1].id);
}

#[tokio::test]
async fn the_running_dispatcher_does_not_resend_what_it_cannot_record() {
    let install = Install::new().await;
    let mut unrecorded = Receiver::start().await;
    let mut healthy = Receiver::start().await;
    let (id, _) = install
        .endpoint("default", &unrecorded.url, &["flag.created"])
        .await;
    install
        .endpoint("default", &healthy.url, &["flag.created"])
        .await;
    refuse_records(&install.pool, id).await;
    for flag in ["one", "two", "three"] {
        install.flag("default", flag).await;
    }

    let running = tokio::spawn(install.dispatcher.clone().run());
    // Each of these is sent after the dispatcher has looked at the queue again.
    for _ in 0..3 {
        healthy.received.recv().await.unwrap();
    }
    running.abort();

    unrecorded.received.recv().await.unwrap();
    assert!(unrecorded.received.try_recv().is_err());
}

#[tokio::test]
async fn an_http_endpoint_is_not_sent_to_once_http_is_turned_off() {
    let install = Install::with(config::Webhooks {
        allow_http: false,
        ..settings()
    })
    .await;
    let server = receiver(200).await;
    let (id, _) = install
        .endpoint("default", &server.uri(), &["flag.created"])
        .await;
    install.flag("default", "new-radio").await;

    install.at(0).await;

    assert!(got(&server).await.is_empty());
    let listed = install.deliveries("default", id).await;
    assert_eq!(listed[0]["state"], "failed");
    assert_eq!(
        listed[0]["error"],
        "this server's configuration does not allow http endpoints"
    );
}

// The delivery log: IOF-220.

#[tokio::test]
async fn finished_deliveries_are_dropped_after_the_time_the_operator_keeps_them() {
    let install = Install::new().await;
    let server = receiver(200).await;
    let (id, _) = install
        .endpoint("default", &server.uri(), &["flag.created"])
        .await;
    install.flag("default", "new-radio").await;
    install.at(0).await;

    install.at(3599).await;
    let kept = install.deliveries("default", id).await.len();
    install.at(3600).await;

    assert_eq!(kept, 1);
    assert!(install.deliveries("default", id).await.is_empty());
}

#[tokio::test]
async fn the_latest_hundred_deliveries_are_listed_newest_first() {
    let install = Install::new().await;
    let (id, _) = install
        .endpoint("default", "http://127.0.0.1:1", &["plugin"])
        .await;
    let mut connection = install.pool.acquire().await.unwrap();
    for number in 0..101 {
        let event = format!("plugin.n{number}");
        webhooks::emit(&mut connection, "default", &event, json!({}), START)
            .await
            .unwrap();
    }
    drop(connection);

    let listed = install.deliveries("default", id).await;

    assert_eq!(listed.len(), 100);
    assert_eq!(listed[0]["type"], "plugin.n100");
    assert_eq!(listed[99]["type"], "plugin.n1");
}

// A slow endpoint delays nothing.

/// A receiver that takes each connection, reads the request and never answers.
struct Silent {
    url: String,
    received: tokio::sync::mpsc::UnboundedReceiver<()>,
}

impl Silent {
    async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/hook", listener.local_addr().unwrap());
        let (arrived, received) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut first = [0; 1];
                if stream.read_exact(&mut first).await.is_ok() {
                    let _ = arrived.send(());
                }
                held.push(stream);
            }
        });
        Self { url, received }
    }
}

/// A receiver that answers 200 and says when each delivery arrives.
struct Receiver {
    url: String,
    received: tokio::sync::mpsc::UnboundedReceiver<()>,
}

impl Receiver {
    async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/hook", listener.local_addr().unwrap());
        let (arrived, received) = tokio::sync::mpsc::unbounded_channel();
        let routes = Router::new().route(
            "/hook",
            axum::routing::post(move || async move {
                let _ = arrived.send(());
            }),
        );
        tokio::spawn(async move { axum::serve(listener, routes).await });
        Self { url, received }
    }
}

/// The routes of a whole server over `install`'s database, the check-in call among them.
fn server_routes(install: &Install) -> Router {
    let signer = Signer::open(&config::SignerConfig::File {
        path: key_file(install._dir.path()),
        key_id: 1,
    })
    .unwrap();
    routes(Arc::new(App::new(install.pool.clone(), signer)), false)
}

#[tokio::test]
async fn a_silent_endpoint_delays_no_change_check_in_or_other_endpoint() {
    let install = Install::new().await;
    let mut silent = Silent::start().await;
    let mut healthy = Receiver::start().await;
    let (silent_id, _) = install
        .endpoint(
            "default",
            &silent.url,
            &["flag.created", "device.flag_confirmed"],
        )
        .await;
    install
        .endpoint("default", &healthy.url, &["flag.disabled"])
        .await;
    let mut connection = install.pool.acquire().await.unwrap();
    let (_, connector) = keys::create(
        &mut connection,
        "lwm2m",
        keys::Kind::Connector,
        None,
        "root",
        1,
    )
    .await
    .unwrap();
    drop(connection);
    let server = server_routes(&install);
    let running = tokio::spawn(install.dispatcher.clone().run());
    install.flag("default", "new-radio").await;
    // The delivery to the silent endpoint is now under way, and stays so for an hour.
    silent.received.recv().await.unwrap();

    // A full report from "d1": version [1, 0], sequence 1, firmware "1.0", hardware "B",
    // declaring "new-radio" with no restart, and "new-radio" confirmed.
    let mut confirmed = b"\xa5\x00\x82\x01\x00\x01\x62d1\x02\x01".to_vec();
    confirmed.extend(b"\x04\xa3\x00\x631.0\x01\x61B\x02\x81\x82\x69new-radio\xf4");
    confirmed.extend(b"\x05\x81\xa2\x00\x69new-radio\x01\x02");
    let body = json!({"report": BASE64.encode(confirmed)});
    let (status, _) = Install::call_on(
        &server,
        &connector,
        "default",
        Method::POST,
        "/connector/v1/devices/d1/check-ins",
        Some(body),
    )
    .await;
    // Each flag disabled reaches the healthy endpoint, the second after the dispatcher has looked
    // at the queue again with the silent endpoint's delivery still under way.
    install.disable("default", "new-radio").await;
    healthy.received.recv().await.unwrap();
    install.flag("default", "dark-mode").await;
    install.disable("default", "dark-mode").await;
    healthy.received.recv().await.unwrap();

    assert_eq!(status, StatusCode::OK);
    let queued: Vec<(Value, Value)> = install
        .deliveries("default", silent_id)
        .await
        .into_iter()
        .map(|delivery| (delivery["type"].clone(), delivery["attempts"].clone()))
        .collect();
    assert_eq!(
        queued,
        [
            (json!("flag.created"), json!(0)),
            (json!("device.flag_confirmed"), json!(0)),
            (json!("flag.created"), json!(0)),
        ]
    );
    assert!(
        silent.received.try_recv().is_err(),
        "one delivery is under way for an endpoint at a time"
    );
    running.abort();
}

// The operator API: IOF-216, IOF-240, IOF-187.

impl Install {
    /// Calls `router` with `key` in `project`.
    async fn call_on(
        router: &Router,
        key: &str,
        project: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {key}"))
            .header("IoF-Project", project)
            .header("content-type", "application/json");
        let body = body.map_or(Body::empty(), |body| Body::from(body.to_string()));
        let response = router
            .clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    /// The status and error sentence the install admin gets in `project`.
    async fn refusal(
        &self,
        project: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (u16, String) {
        let (status, answer) =
            Self::call_on(&self.router, &self.root, project, method, path, body).await;
        let sentence = answer["error"].as_str().unwrap_or_default().to_owned();
        (status.as_u16(), sentence)
    }
}

fn endpoint(url: &str) -> Option<Value> {
    Some(json!({"url": url, "events": ["flag.disabled"]}))
}

#[tokio::test]
async fn an_admin_registers_changes_and_removes_endpoints_and_the_secret_is_shown_once() {
    let install = Install::new().await;
    let created = install
        .ok(
            "default",
            Method::POST,
            "/v1/webhooks",
            Some(json!({
                "url": "https://hooks.example.net/in/t0ken?key=s3cret",
                "events": ["flag.disabled", "flag.created", "flag.disabled"],
            })),
        )
        .await;
    let secret = created["secret"].as_str().unwrap();
    assert!(secret.starts_with("whsec_"));
    assert_eq!(BASE64.decode(&secret[6..]).unwrap().len(), 32);

    let listed = install
        .ok("default", Method::GET, "/v1/webhooks", None)
        .await;
    assert_eq!(
        listed,
        json!({"webhooks": [{"id": 1, "url": "https://hooks.example.net/in/t0ken?key=s3cret",
                             "events": ["flag.created", "flag.disabled"], "created_at": START}]})
    );
    install
        .ok(
            "default",
            Method::PUT,
            "/v1/webhooks/1",
            Some(json!({"url": "https://other.example.net:8443/x", "events": ["plugin"]})),
        )
        .await;
    let listed = install
        .ok("default", Method::GET, "/v1/webhooks", None)
        .await;
    assert_eq!(
        listed["webhooks"][0]["url"],
        "https://other.example.net:8443/x"
    );
    assert_eq!(listed["webhooks"][0]["events"], json!(["plugin"]));
    install
        .ok("default", Method::DELETE, "/v1/webhooks/1", None)
        .await;
    let listed = install
        .ok("default", Method::GET, "/v1/webhooks", None)
        .await;
    assert_eq!(listed, json!({"webhooks": []}));

    // Every role reads the change log, so it holds no path, query or secret.
    let log = install
        .ok("default", Method::GET, "/v1/change-log", None)
        .await;
    let entries: Vec<(&Value, &Value)> = log["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| (&entry["action"], &entry["detail"]))
        .collect();
    assert_eq!(
        entries,
        [
            (
                &json!("create_webhook"),
                &json!({"id": 1, "url": "https://hooks.example.net",
                        "events": ["flag.created", "flag.disabled"]})
            ),
            (
                &json!("edit_webhook"),
                &json!({"id": 1, "url": "https://other.example.net:8443", "events": ["plugin"]})
            ),
            (
                &json!("delete_webhook"),
                &json!({"id": 1, "url": "https://other.example.net:8443"})
            ),
        ]
    );
}

#[tokio::test]
async fn an_endpoint_that_cannot_be_used_is_refused() {
    let install = Install::new().await;
    let not_https = "a webhook's URL is an https URL with a host";
    for (url, sentence) in [
        ("hooks.example.net", not_https),
        ("ftp://hooks.example.net", not_https),
        ("unix:/run/hook", not_https),
        (
            "http://hooks.example.net",
            "this server takes only https endpoints; its [webhooks] table can set allow_http = true",
        ),
        (
            "https://ann:pw@hooks.example.net",
            "a webhook's URL can't hold a user name or a password",
        ),
    ] {
        let refused = install
            .refusal("default", Method::POST, "/v1/webhooks", endpoint(url))
            .await;
        assert_eq!(refused, (400, sentence.to_owned()), "{url}");
    }
    let url = "https://hooks.example.net";
    let none = Some(json!({"url": url, "events": []}));
    assert_eq!(
        install
            .refusal("default", Method::POST, "/v1/webhooks", none)
            .await,
        (400, "a webhook needs at least one event".to_owned())
    );
    let unknown = Some(json!({"url": url, "events": ["flag.exploded"]}));
    let (status, sentence) = install
        .refusal("default", Method::POST, "/v1/webhooks", unknown)
        .await;
    assert_eq!(status, 400);
    assert!(
        sentence.starts_with("\"flag.exploded\" is not an event; choose from flag.created, "),
        "{sentence}"
    );
}

#[tokio::test]
async fn a_url_is_registered_once_in_a_project() {
    let install = Install::new().await;
    let url = "https://hooks.example.net/a";
    let other = "https://hooks.example.net/b";
    install
        .ok("default", Method::POST, "/v1/webhooks", endpoint(url))
        .await;
    let taken = (
        409,
        format!("a webhook of this project already has the URL {url}"),
    );

    let again = install
        .refusal("default", Method::POST, "/v1/webhooks", endpoint(url))
        .await;
    install
        .ok("default", Method::POST, "/v1/webhooks", endpoint(other))
        .await;
    let listed = install
        .ok("default", Method::GET, "/v1/webhooks", None)
        .await;
    let second = listed["webhooks"][1]["id"].as_i64().unwrap();
    let path = format!("/v1/webhooks/{second}");
    let moved = install
        .refusal("default", Method::PUT, &path, endpoint(url))
        .await;
    // Another project's endpoints are its own.
    install
        .ok("lab", Method::POST, "/v1/webhooks", endpoint(url))
        .await;

    assert_eq!(again, taken);
    assert_eq!(moved, taken);
    assert_eq!(listed["webhooks"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn an_endpoint_of_another_project_is_not_there() {
    let install = Install::new().await;
    let url = "https://hooks.example.net";
    install
        .ok("default", Method::POST, "/v1/webhooks", endpoint(url))
        .await;
    let missing = (404, "no webhook has the ID 1".to_owned());

    for (method, path, body) in [
        (Method::PUT, "/v1/webhooks/1", endpoint(url)),
        (Method::DELETE, "/v1/webhooks/1", None),
        (Method::GET, "/v1/webhooks/1/deliveries", None),
    ] {
        let refused = install.refusal("lab", method.clone(), path, body).await;
        assert_eq!(refused, missing, "{method} {path}");
    }
    let listed = install.ok("lab", Method::GET, "/v1/webhooks", None).await;
    assert_eq!(listed, json!({"webhooks": []}));
}

#[tokio::test]
async fn only_a_projects_admins_not_limited_to_groups_manage_its_webhooks() {
    let install = Install::new().await;
    let url = "https://hooks.example.net";
    install
        .ok("default", Method::POST, "/v1/webhooks", endpoint(url))
        .await;
    install
        .ok(
            "default",
            Method::POST,
            "/v1/groups",
            Some(json!({"name": "beta"})),
        )
        .await;
    // A custom role with every permission is still not the admin role.
    let permissions =
        install.ok("default", Method::GET, "/v1/roles", None).await["roles"][2]["permissions"]
            .clone();
    install
        .ok(
            "default",
            Method::POST,
            "/v1/roles",
            Some(json!({"name": "everything", "permissions": permissions})),
        )
        .await;
    for (name, access, sentence) in [
        (
            "olga",
            json!({"role": "operator"}),
            "this needs the admin role, and the key \"olga\" has the role \"operator\"",
        ),
        (
            "eve",
            json!({"role": "everything"}),
            "this needs the admin role, and the key \"eve\" has the role \"everything\"",
        ),
        (
            "gus",
            json!({"role": "admin", "groups": ["beta"]}),
            "this needs a role not limited to groups, and the key \"gus\" is limited to \"beta\"",
        ),
    ] {
        let mut body = access;
        body["name"] = json!(name);
        body["kind"] = json!("operator");
        let created = install
            .ok("default", Method::POST, "/v1/keys", Some(body))
            .await;
        let key = created["key"].as_str().unwrap();
        for (method, path, body) in [
            (Method::GET, "/v1/webhooks", None),
            (Method::POST, "/v1/webhooks", endpoint(url)),
            (Method::PUT, "/v1/webhooks/1", endpoint(url)),
            (Method::DELETE, "/v1/webhooks/1", None),
            (Method::GET, "/v1/webhooks/1/deliveries", None),
        ] {
            let (status, answer) =
                Install::call_on(&install.router, key, "default", method.clone(), path, body).await;
            assert_eq!(
                (status, answer),
                (StatusCode::FORBIDDEN, json!({"error": sentence})),
                "{name}: {method} {path}"
            );
        }
    }
    // A limit to owned flags changes nothing here: a webhook changes no flag.
    let owner =
        Some(json!({"name": "ola", "kind": "operator", "role": "admin", "own_flags": true}));
    let created = install.ok("default", Method::POST, "/v1/keys", owner).await;
    let (status, _) = Install::call_on(
        &install.router,
        created["key"].as_str().unwrap(),
        "default",
        Method::GET,
        "/v1/webhooks",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn a_server_with_webhooks_off_registers_none_and_still_removes() {
    let install = Install::new().await;
    let url = "https://hooks.example.net";
    install
        .ok("default", Method::POST, "/v1/webhooks", endpoint(url))
        .await;
    let signer = Signer::open(&config::SignerConfig::File {
        path: key_file(install._dir.path()),
        key_id: 1,
    })
    .unwrap();
    let app = App::new(install.pool.clone(), signer).webhooks(None);
    let off = routes(Arc::new(app), false);
    let call = async |method: Method, path: &str, body: Option<Value>| {
        Install::call_on(&off, &install.root, "default", method, path, body).await
    };
    let refused = json!({
        "error": "webhooks are off on this server: its configuration has no [webhooks] table"
    });

    let created = call(Method::POST, "/v1/webhooks", endpoint(url)).await;
    let changed = call(Method::PUT, "/v1/webhooks/1", endpoint(url)).await;
    let removed = call(Method::DELETE, "/v1/webhooks/1", None).await;

    assert_eq!(created, (StatusCode::CONFLICT, refused.clone()));
    assert_eq!(changed, (StatusCode::CONFLICT, refused));
    assert_eq!(removed.0, StatusCode::NO_CONTENT);
}

fn key_file(dir: &std::path::Path) -> std::path::PathBuf {
    let path = dir.join("key.pem");
    std::fs::copy(vectors::path("keys/key-1-private.pem"), &path).unwrap();
    std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    path
}
