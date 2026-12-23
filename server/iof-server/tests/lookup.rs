//! The lookup plugin, shipped with the server (IOF-339, IOF-341, IOF-342, IOF-344, IOF-352):
//! a project's field source that asks an HTTP service about each device. See "The lookup
//! plugin" in `design/lookup.md`. The plugin is the component of `server/plugins/lookup`,
//! run by a server whose clock each test sets, against a local service.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::http::{Method, StatusCode};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Value, json};
use wiremock::{Mock, MockServer, Request, ResponseTemplate, matchers};

use iof_protocol::report::{Declared, Full, Report};
use iof_protocol::vectors::open_sign1;
use iof_server::config::SignerConfig;
use iof_server::database::locks::{DEVICES, device_key};
use iof_server::signer::Signer;
use iof_server_test_support::database as test_database;

#[allow(dead_code)]
#[path = "support/plugins.rs"]
mod support;
use support::{Install, NOW, TIMEOUT, component};

const SECRET: &str = "a secret only IoF and the service know";
const REFRESH_SECONDS: i64 = 3600;
const RETRY_SECONDS: i64 = 60;

/// A full report of `device`, protocol version [1, 0], with these versions, which declares
/// `new-radio`.
fn report(device: &str, firmware: &str, hardware: &str) -> String {
    let mut e = minicbor::Encoder::new(Vec::new());
    e.map(4).unwrap();
    e.u8(0)
        .unwrap()
        .array(2)
        .unwrap()
        .u8(1)
        .unwrap()
        .u8(0)
        .unwrap();
    e.u8(1).unwrap().str(device).unwrap();
    e.u8(2).unwrap().u8(1).unwrap();
    e.u8(4).unwrap().map(3).unwrap();
    e.u8(0).unwrap().str(firmware).unwrap();
    e.u8(1).unwrap().str(hardware).unwrap();
    e.u8(2).unwrap().array(1).unwrap().array(2).unwrap();
    e.str("new-radio").unwrap().bool(false).unwrap();
    BASE64.encode(e.into_writer())
}

/// Whether the set in a check-in's answer lists `new-radio` on: a set of protocol version
/// [1, 0] names its flags, and no flag here is disabled.
fn lists_on(answer: &Value) -> bool {
    let Some(set) = answer["flag_set"].as_str() else {
        return false;
    };
    let (_, payload, _) = open_sign1(&BASE64.decode(set).unwrap());
    payload.windows(9).any(|bytes| bytes == b"new-radio")
}

/// The plugin's grant, as the guide gives it: the default project, as its field source, a
/// role that reads devices, storage, the clock and the service's host.
fn grant(host: &str) -> Value {
    json!({
        "projects": ["default"],
        "role": "viewer",
        "storage_bytes": 1 << 20,
        "clock": true,
        "hosts": [host],
        "field_source": {"timeout_ms": TIMEOUT - 1, "max_concurrent": 4},
    })
}

/// Every setting, for a service at `url`.
fn settings(url: &str) -> Value {
    json!({
        "url": url,
        "secret": SECRET,
        "timeout_ms": "2000",
        "refresh_seconds": REFRESH_SECONDS.to_string(),
        "retry_seconds": RETRY_SECONDS.to_string(),
        "allow_http": "true",
    })
}

/// An install whose default project has the flag `new-radio`, on for the group `beta`, which
/// holds the devices whose `channel`, a field a plugin sets, is `beta`.
async fn fleet() -> Install {
    let install = Install::new().await;
    install.flag("new-radio").await;
    let field = json!({"on": "device", "name": "channel", "plugin": true, "must_be_known": false});
    install.ok(Method::POST, "/v1/fields", Some(field)).await;
    install
        .ok(Method::POST, "/v1/groups", Some(json!({"name": "beta"})))
        .await;
    let terms = json!({"match": {"channel": "beta"}});
    install
        .ok(Method::PUT, "/v1/groups/beta/match", Some(terms))
        .await;
    let path = "/v1/flags/new-radio/settings/groups/beta";
    install
        .ok(Method::PUT, path, Some(json!({"value": "on"})))
        .await;
    install
}

/// The plugin installed as `lookup` under its grant and these settings, and turned on.
async fn lookup(install: &Install, host: &str, settings: Value) {
    install
        .install("lookup", &component("lookup"), 32 << 20, 10_000)
        .await;
    install.grant("lookup", grant(host)).await;
    install.settings("lookup", settings).await;
    install.enable("lookup", true).await;
    install.plugins.run_due().await;
}

/// A service that answers each request with `answer`.
async fn service(answer: ResponseTemplate) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(matchers::method("POST"))
        .and(matchers::path("/devices"))
        .respond_with(answer)
        .mount(&server)
        .await;
    server
}

fn fields(values: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({"fields": values}))
}

/// A fleet and the plugin, set up for `service`.
async fn looked_up(service: &MockServer) -> Install {
    let install = fleet().await;
    let url = format!("{}/devices", service.uri());
    lookup(&install, &service.address().to_string(), settings(&url)).await;
    install
}

/// Checks `device` in with its report, which must succeed, and returns the answer.
async fn check_in_with(install: &Install, device: &str, firmware: &str, hardware: &str) -> Value {
    let path = format!("/connector/v1/devices/{device}/check-ins");
    let body = json!({"report": report(device, firmware, hardware)});
    let (status, answer) = install
        .call(
            &install.connector,
            "default",
            Method::POST,
            &path,
            Some(body),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    answer
}

async fn check_in(install: &Install, device: &str) -> Value {
    check_in_with(install, device, "1.0.0", "A").await
}

/// The values of `device`.
async fn values(install: &Install, device: &str) -> Value {
    let shown = install
        .ok(Method::GET, &format!("/v1/devices/{device}"), None)
        .await;
    match &shown["fields"] {
        Value::Null => json!({}),
        fields => fields.clone(),
    }
}

/// What the plugin keeps of `device`, or null.
async fn kept(install: &Install, device: &str) -> Value {
    let value: Option<Vec<u8>> =
        sqlx::query_scalar("SELECT value FROM plugin_storage WHERE key = $1")
            .bind(format!("device/{device}"))
            .fetch_optional(install.pool.raw())
            .await
            .unwrap();
    value.map_or(Value::Null, |value| serde_json::from_slice(&value).unwrap())
}

async fn asked(service: &MockServer) -> Vec<Request> {
    service.received_requests().await.unwrap()
}

fn header<'a>(request: &'a Request, name: &str) -> &'a str {
    request.headers.get(name).unwrap().to_str().unwrap()
}

/// Whether a request's signature is that of its ID, time and body, keyed with `key`, as a
/// Standard Webhooks receiver checks it.
fn signed(request: &Request, key: &[u8]) -> bool {
    let id = header(request, "webhook-id");
    let timestamp = header(request, "webhook-timestamp");
    let body = std::str::from_utf8(&request.body).unwrap();
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key);
    let expected = ring::hmac::sign(&key, format!("{id}.{timestamp}.{body}").as_bytes());
    header(request, "webhook-signature") == format!("v1,{}", BASE64.encode(expected))
}

#[tokio::test]
async fn a_new_devices_first_set_follows_the_signed_answer() {
    let service = service(fields(json!({"channel": "beta", "other": "x"}))).await;
    let install = looked_up(&service).await;

    let answer = check_in(&install, "d1").await;

    assert!(lists_on(&answer), "{answer}");
    assert_eq!(values(&install, "d1").await, json!({"channel": "beta"}));
    let asked = asked(&service).await;
    assert_eq!(asked.len(), 1);
    let request = &asked[0];
    let body: Value = serde_json::from_slice(&request.body).unwrap();
    assert_eq!(
        body,
        json!({"project": "default", "device_id": "d1", "firmware_version": "1.0.0",
               "hardware_revision": "A"})
    );
    assert_eq!(header(request, "content-type"), "application/json");
    assert_eq!(
        header(request, "webhook-timestamp"),
        (NOW / 1000).to_string()
    );
    let id = header(request, "webhook-id");
    let hex = id.strip_prefix("lkp_").unwrap();
    assert!(
        hex.len() == 32
            && hex
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_uppercase()),
        "{id}"
    );
    assert!(signed(request, SECRET.as_bytes()));
    // A changed body, or another key, does not verify.
    let mut changed = request.clone();
    changed.body = request.body.replace("d1", "d2");
    assert!(!signed(&changed, SECRET.as_bytes()));
    assert!(!signed(request, b"another secret"));
}

trait Replace {
    fn replace(&self, from: &str, to: &str) -> Vec<u8>;
}

impl Replace for Vec<u8> {
    fn replace(&self, from: &str, to: &str) -> Vec<u8> {
        String::from_utf8_lossy(self).replace(from, to).into_bytes()
    }
}

#[tokio::test]
async fn a_secret_in_the_standard_webhooks_form_keys_with_the_bytes_it_encodes() {
    let service = service(fields(json!({"channel": "beta"}))).await;
    let install = fleet().await;
    let url = format!("{}/devices", service.uri());
    let mut given = settings(&url);
    given["secret"] = json!(format!("whsec_{}", BASE64.encode(b"sixteen bytes!!!")));
    lookup(&install, &service.address().to_string(), given).await;

    check_in(&install, "d1").await;

    assert!(signed(&asked(&service).await[0], b"sixteen bytes!!!"));
}

#[tokio::test]
async fn it_asks_for_each_reason_and_no_other() {
    let service = service(fields(json!({"channel": "beta"}))).await;
    let install = looked_up(&service).await;
    let count = || async { asked(&service).await.len() };

    // No answer yet.
    check_in(&install, "d1").await;
    assert_eq!(count().await, 1);
    // An answer younger than refresh_seconds, with nothing changed: not asked.
    install.advance(REFRESH_SECONDS * 1000 - 1);
    check_in(&install, "d1").await;
    assert_eq!(count().await, 1);
    // The answer as old as refresh_seconds.
    install.advance(1);
    check_in(&install, "d1").await;
    assert_eq!(count().await, 2);
    check_in(&install, "d1").await;
    assert_eq!(count().await, 2);
    // A field defined since the last request.
    let field = json!({"on": "device", "name": "tier", "plugin": true, "must_be_known": false});
    install.ok(Method::POST, "/v1/fields", Some(field)).await;
    check_in(&install, "d1").await;
    assert_eq!(count().await, 3);
    check_in(&install, "d1").await;
    assert_eq!(count().await, 3);
    // Another firmware version.
    check_in_with(&install, "d1", "1.1.0", "A").await;
    assert_eq!(count().await, 4);
    check_in_with(&install, "d1", "1.1.0", "A").await;
    assert_eq!(count().await, 4);
    // Another hardware revision.
    check_in_with(&install, "d1", "1.1.0", "B").await;
    assert_eq!(count().await, 5);
    check_in_with(&install, "d1", "1.1.0", "B").await;
    assert_eq!(count().await, 5);
    // Another service: every device is asked about again.
    let url = format!("{}/devices?v=2", service.uri());
    install.settings("lookup", settings(&url)).await;
    install.plugins.run_due().await;
    check_in_with(&install, "d1", "1.1.0", "B").await;
    assert_eq!(count().await, 6);
    check_in_with(&install, "d1", "1.1.0", "B").await;
    assert_eq!(count().await, 6);
    // Another device is asked about on its own.
    check_in(&install, "d2").await;
    assert_eq!(count().await, 7);
}

#[tokio::test]
async fn refresh_seconds_0_asks_at_every_check_in() {
    let service = service(fields(json!({"channel": "beta"}))).await;
    let install = fleet().await;
    let url = format!("{}/devices", service.uri());
    let mut given = settings(&url);
    given["refresh_seconds"] = json!("0");
    lookup(&install, &service.address().to_string(), given).await;

    for _ in 0..3 {
        check_in(&install, "d1").await;
    }

    assert_eq!(asked(&service).await.len(), 3);
}

/// A server that takes each connection and closes it with no answer, and counts them.
async fn hang_up() -> (std::net::SocketAddr, Arc<AtomicUsize>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let taken = Arc::new(AtomicUsize::new(0));
    let counted = taken.clone();
    tokio::spawn(async move {
        loop {
            let (socket, _) = listener.accept().await.unwrap();
            counted.fetch_add(1, Ordering::SeqCst);
            drop(socket);
        }
    });
    (address, taken)
}

#[tokio::test]
async fn each_kind_of_no_answer_keeps_the_values_and_waits_retry_seconds() {
    let kinds: Vec<(&str, ResponseTemplate)> = vec![
        (
            "not in time",
            fields(json!({"channel": "late"})).set_delay(Duration::from_millis(4000)),
        ),
        ("a 500", ResponseTemplate::new(500)),
        ("a 404", ResponseTemplate::new(404)),
        (
            "a 201",
            ResponseTemplate::new(201).set_body_json(json!({"fields": {"channel": "x"}})),
        ),
        (
            "a redirect",
            ResponseTemplate::new(302).insert_header("location", "/elsewhere"),
        ),
        (
            "not JSON",
            ResponseTemplate::new(200).set_body_string("channel=x"),
        ),
        (
            "no fields",
            ResponseTemplate::new(200).set_body_json(json!({"values": {}})),
        ),
        (
            "fields not an object",
            ResponseTemplate::new(200).set_body_json(json!({"fields": ["x"]})),
        ),
        ("a number", fields(json!({"channel": 7}))),
        ("empty text", fields(json!({"channel": ""}))),
        ("a control character", fields(json!({"channel": "x\u{7}"}))),
        (
            "a name twice",
            ResponseTemplate::new(200).set_body_raw(
                r#"{"fields":{"channel":"x","channel":"y"}}"#,
                "application/json",
            ),
        ),
        (
            "a name that is no field, twice",
            ResponseTemplate::new(200).set_body_raw(
                r#"{"fields":{"channel":"x","site":"a","site":"b"}}"#,
                "application/json",
            ),
        ),
        (
            "over 64 KiB",
            fields(json!({"channel": "x", "other": "y".repeat(64 * 1024)})),
        ),
    ];
    let service = MockServer::start().await;
    let install = fleet().await;
    let url = format!("{}/devices", service.uri());
    let mut given = settings(&url);
    given["refresh_seconds"] = json!("0");
    lookup(&install, &service.address().to_string(), given).await;
    // A device for each kind, which first gets an answer and then that kind of none.
    for (number, (kind, answer)) in kinds.into_iter().enumerate() {
        let device = &format!("d{number}");
        service.reset().await;
        Mock::given(matchers::any())
            .respond_with(fields(json!({"channel": "beta"})))
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&service)
            .await;
        Mock::given(matchers::any())
            .respond_with(answer)
            .with_priority(2)
            .mount(&service)
            .await;
        check_in(&install, device).await;
        assert_eq!(
            values(&install, device).await,
            json!({"channel": "beta"}),
            "{kind}"
        );

        let answer = check_in(&install, device).await;

        assert_eq!(asked(&service).await.len(), 2, "{kind}");
        assert!(
            lists_on(&answer) || answer.get("flag_set").is_none(),
            "{kind}: {answer}"
        );
        assert_eq!(
            values(&install, device).await,
            json!({"channel": "beta"}),
            "{kind}"
        );
        assert_eq!(install.show("lookup").await["state"], "running", "{kind}");
        // Not asked again until retry_seconds have passed.
        install.advance(RETRY_SECONDS * 1000 - 1);
        check_in(&install, device).await;
        assert_eq!(asked(&service).await.len(), 2, "{kind}");
        install.advance(1);
        check_in(&install, device).await;
        assert_eq!(asked(&service).await.len(), 3, "{kind}");
    }
}

#[tokio::test]
async fn no_connection_keeps_the_values_waits_retry_seconds_and_the_status_says_so() {
    let good = service(fields(json!({"channel": "beta"}))).await;
    let (address, taken) = hang_up().await;
    let install = fleet().await;
    let mut given = settings(&format!("{}/devices", good.uri()));
    given["refresh_seconds"] = json!("0");
    install
        .install("lookup", &component("lookup"), 32 << 20, 10_000)
        .await;
    let mut granted = grant(&good.address().to_string());
    granted["hosts"] = json!([good.address().to_string(), address.to_string()]);
    install.grant("lookup", granted).await;
    install.settings("lookup", given.clone()).await;
    install.enable("lookup", true).await;
    install.plugins.run_due().await;
    check_in(&install, "d1").await;
    given["url"] = json!(format!("http://{address}/devices"));
    install.settings("lookup", given).await;
    install.plugins.run_due().await;

    check_in(&install, "d1").await;

    assert_eq!(taken.load(Ordering::SeqCst), 1);
    assert_eq!(values(&install, "d1").await, json!({"channel": "beta"}));
    assert_eq!(install.show("lookup").await["state"], "running");
    install.advance(RETRY_SECONDS * 1000 - 1);
    check_in(&install, "d1").await;
    assert_eq!(taken.load(Ordering::SeqCst), 1);
    install.advance(1);
    check_in(&install, "d1").await;
    assert_eq!(taken.load(Ordering::SeqCst), 2);
    assert_eq!(values(&install, "d1").await, json!({"channel": "beta"}));
    // The status is asked again once the plugin starts again.
    install.enable("lookup", false).await;
    install.enable("lookup", true).await;
    install.plugins.run_due().await;
    let said = install
        .status("lookup", "default: last no answer")
        .await
        .unwrap();
    assert!(said.contains("\"d1\""), "{said}");
}

#[tokio::test]
async fn a_service_that_hangs_past_the_call_limit_does_not_stop_the_plugin() {
    let service = MockServer::start().await;
    Mock::given(matchers::any())
        .respond_with(fields(json!({"channel": "beta"})))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&service)
        .await;
    Mock::given(matchers::any())
        .respond_with(fields(json!({"channel": "late"})).set_delay(Duration::from_secs(5)))
        .with_priority(2)
        .mount(&service)
        .await;
    let install = fleet().await;
    // A call may run 1 s, and a request may take 4 s.
    install
        .install("lookup", &component("lookup"), 32 << 20, 1000)
        .await;
    install
        .grant("lookup", grant(&service.address().to_string()))
        .await;
    let mut given = settings(&format!("{}/devices", service.uri()));
    given["timeout_ms"] = json!("4000");
    given["refresh_seconds"] = json!("0");
    install.settings("lookup", given).await;
    install.enable("lookup", true).await;
    install.plugins.run_due().await;
    check_in(&install, "d1").await;

    check_in(&install, "d1").await;

    let shown = install.show("lookup").await;
    assert_eq!(shown["state"], "running", "{shown}");
    assert_eq!(values(&install, "d1").await, json!({"channel": "beta"}));
    // It noted the failure, so it waits retry_seconds.
    check_in(&install, "d1").await;
    assert_eq!(asked(&service).await.len(), 2);
}

/// A service that holds each request unanswered, and says when one has come.
async fn holding() -> (std::net::SocketAddr, Arc<tokio::sync::Notify>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let came = Arc::new(tokio::sync::Notify::new());
    let told = came.clone();
    tokio::spawn(async move {
        let mut held = Vec::new();
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut read = Vec::new();
            let mut buffer = [0u8; 4096];
            while !read.windows(4).any(|end| end == b"\r\n\r\n") {
                match tokio::io::AsyncReadExt::read(&mut socket, &mut buffer).await {
                    Ok(0) | Err(_) => break,
                    Ok(count) => read.extend_from_slice(&buffer[..count]),
                }
            }
            told.notify_one();
            held.push(socket);
        }
    });
    (address, came)
}

#[tokio::test]
async fn a_busy_database_while_it_notes_no_answer_does_not_stop_the_plugin() {
    let (address, came) = holding().await;
    let install = fleet().await;
    // A call may run 4 s, and its request gives up at 3.6. The database is held for 6 s from
    // when the request comes, so the plugin waits some 2.4 s for it to note the failure:
    // counted, that would pass the limit, and excused, it is within as long again. What is
    // left on each side is for a machine that is busy with other work.
    install
        .install("lookup", &component("lookup"), 32 << 20, 4_000)
        .await;
    install.grant("lookup", grant(&address.to_string())).await;
    let mut given = settings(&format!("http://{address}/devices"));
    given["timeout_ms"] = json!("10000");
    install.settings("lookup", given).await;
    install.enable("lookup", true).await;
    install.plugins.run_due().await;
    let pool = install.pool.clone();
    let holder = tokio::spawn(async move {
        came.notified().await;
        let connection = pool.raw().acquire().await.unwrap();
        tokio::time::sleep(Duration::from_secs(6)).await;
        drop(connection);
    });

    check_in(&install, "d1").await;

    holder.await.unwrap();
    let shown = install.show("lookup").await;
    assert_eq!(shown["state"], "running", "{shown}");
    assert_eq!(
        kept(&install, "d1").await["failed_url"],
        json!(format!("http://{address}/devices"))
    );
}

#[tokio::test]
async fn a_changed_url_asks_again_within_retry_seconds() {
    let failing = service(ResponseTemplate::new(500)).await;
    let good = service(fields(json!({"channel": "beta"}))).await;
    let install = fleet().await;
    install
        .install("lookup", &component("lookup"), 32 << 20, 10_000)
        .await;
    let mut granted = grant(&failing.address().to_string());
    granted["hosts"] = json!([failing.address().to_string(), good.address().to_string()]);
    install.grant("lookup", granted).await;
    install
        .settings("lookup", settings(&format!("{}/devices", failing.uri())))
        .await;
    install.enable("lookup", true).await;
    install.plugins.run_due().await;
    check_in(&install, "d1").await;
    assert_eq!(asked(&failing).await.len(), 1);
    install
        .settings("lookup", settings(&format!("{}/devices", good.uri())))
        .await;
    install.plugins.run_due().await;

    check_in(&install, "d1").await;

    assert_eq!(asked(&good).await.len(), 1);
    assert_eq!(values(&install, "d1").await, json!({"channel": "beta"}));
}

#[tokio::test]
async fn an_answer_the_server_dropped_is_asked_for_again() {
    // The server waits 300 ms for the plugin. The first answer is quick and stored, the
    // second takes a second and is dropped, and the rest are quick.
    let service = MockServer::start().await;
    let answers = [
        fields(json!({"channel": "beta"})),
        fields(json!({"channel": "late"})).set_delay(Duration::from_millis(1000)),
    ];
    for (priority, answer) in (1..).zip(answers) {
        Mock::given(matchers::any())
            .respond_with(answer)
            .up_to_n_times(1)
            .with_priority(priority)
            .mount(&service)
            .await;
    }
    Mock::given(matchers::any())
        .respond_with(fields(json!({"channel": "alpha"})))
        .with_priority(3)
        .mount(&service)
        .await;
    let install = fleet().await;
    install
        .install("lookup", &component("lookup"), 32 << 20, 10_000)
        .await;
    let mut granted = grant(&service.address().to_string());
    granted["field_source"]["timeout_ms"] = json!(300);
    install.grant("lookup", granted).await;
    install
        .settings("lookup", settings(&format!("{}/devices", service.uri())))
        .await;
    install.enable("lookup", true).await;
    install.plugins.run_due().await;
    check_in(&install, "d1").await;
    install.advance(REFRESH_SECONDS * 1000);
    check_in(&install, "d1").await;
    assert_eq!(values(&install, "d1").await, json!({"channel": "beta"}));
    // The dropped call ends, and the plugin notes what it answered.
    let mut waited = 0;
    while kept(&install, "d1").await["asked"]["at"] != json!(NOW + REFRESH_SECONDS * 1000) {
        waited += 1;
        assert!(waited < 100, "the second call does not end");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    check_in(&install, "d1").await;

    assert_eq!(asked(&service).await.len(), 3);
    assert_eq!(values(&install, "d1").await, json!({"channel": "alpha"}));
}

#[tokio::test]
async fn without_each_setting_it_asks_nothing_and_its_status_says_so() {
    let service = service(fields(json!({"channel": "beta"}))).await;
    let install = fleet().await;
    let url = format!("{}/devices", service.uri());
    lookup(&install, &service.address().to_string(), settings(&url)).await;
    let cases: [(&str, Value, &str); 13] = [
        ("url", Value::Null, "url is not set"),
        ("secret", Value::Null, "secret is not set"),
        ("secret", json!(""), "secret is not set"),
        (
            "secret",
            json!("whsec_not base64!"),
            "secret starts whsec_ and what follows is not base64",
        ),
        (
            "timeout_ms",
            json!("4294967296"),
            "timeout_ms is not above 0 and below 2^32",
        ),
        ("retry_seconds", Value::Null, "retry_seconds is not set"),
        (
            "refresh_seconds",
            json!("18446744073709551615"),
            "refresh_seconds is too large",
        ),
        ("timeout_ms", Value::Null, "timeout_ms is not set"),
        ("timeout_ms", json!("0"), "timeout_ms is not above 0"),
        ("refresh_seconds", Value::Null, "refresh_seconds is not set"),
        (
            "retry_seconds",
            json!("1.5"),
            "retry_seconds is not a whole number",
        ),
        (
            "allow_http",
            Value::Null,
            "url is http, which needs allow_http = true",
        ),
        ("url", json!("ftp://example.com"), "url is not an https URL"),
    ];
    for (name, value, why) in cases {
        let mut given = settings(&url);
        match value {
            Value::Null => {
                given.as_object_mut().unwrap().remove(name);
            }
            value => given[name] = value,
        }
        install.settings("lookup", given).await;
        install.plugins.run_due().await;

        check_in(&install, "d1").await;

        assert_eq!(asked(&service).await.len(), 0, "{name}");
        let said = install.status("lookup", "service").await.unwrap();
        assert!(
            said.starts_with("not set up, so it asks nothing: "),
            "{said}"
        );
        assert!(said.contains(why), "{said:?} lacks {why:?}");
    }
    install.settings("lookup", settings(&url)).await;
    install.plugins.run_due().await;
    // The service's origin, and not the rest of its URL, which may hold a token.
    assert_eq!(
        install.status("lookup", "service").await.unwrap(),
        service.uri()
    );
}

#[tokio::test]
async fn while_it_is_off_no_service_is_asked() {
    let service = service(fields(json!({"channel": "beta"}))).await;
    let install = looked_up(&service).await;
    install.enable("lookup", false).await;

    let answer = check_in(&install, "d1").await;

    assert!(!lists_on(&answer), "{answer}");
    assert_eq!(asked(&service).await.len(), 0);
    assert_eq!(values(&install, "d1").await, json!({}));
}

#[tokio::test]
async fn it_declares_its_name_and_limits() {
    let install = Install::new().await;
    let made = install
        .install_declared("lookup", &component("lookup"))
        .await;
    assert_eq!(made["name"], "lookup");
    let shown = install.show("lookup").await;
    assert_eq!(shown["state"], "off", "{shown}");
}

#[tokio::test]
async fn a_device_removed_and_checked_in_again_is_asked_about_again() {
    let service = service(fields(json!({"channel": "beta"}))).await;
    let install = looked_up(&service).await;
    check_in(&install, "d1").await;
    install.ok(Method::DELETE, "/v1/devices/d1", None).await;

    check_in(&install, "d1").await;

    assert_eq!(asked(&service).await.len(), 2);
    assert_eq!(values(&install, "d1").await, json!({"channel": "beta"}));
}

#[tokio::test]
async fn a_request_leaves_out_the_versions_iof_does_not_know() {
    let service = service(fields(json!({"channel": "beta"}))).await;
    let install = looked_up(&service).await;

    install.check_in().await;

    let body: Value = serde_json::from_slice(&asked(&service).await[0].body).unwrap();
    assert_eq!(body, json!({"project": "default", "device_id": "dev-1"}));
}

/// The sample service of the guide, `docs/lookup.md`.
fn sample() -> String {
    let guide = include_str!("../../../docs/lookup.md");
    let blocks: Vec<&str> = guide
        .split("```python\n")
        .skip(1)
        .map(|block| block.split("```").next().unwrap())
        .collect();
    assert_eq!(blocks.len(), 1, "the guide has no one sample service");
    blocks[0].to_owned()
}

/// A program, stopped when dropped.
struct Running(std::process::Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[tokio::test]
async fn the_guides_sample_service_verifies_each_request_and_answers_it() {
    let whsec = format!(
        "whsec_{}",
        BASE64.encode(b"thirty-two bytes of a secret key")
    );
    for secret in [SECRET, whsec.as_str()] {
        sample_answers(secret).await;
    }
}

/// The guide's sample service, run with `secret`, and the plugin given the same.
async fn sample_answers(secret: &str) {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("lookup_service.py");
    std::fs::write(&script, sample()).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let _service = Running(
        std::process::Command::new("python3")
            .arg("-I")
            .arg(&script)
            .env("LOOKUP_SECRET", secret)
            .env("PORT", port.to_string())
            .spawn()
            .expect("python3 runs"),
    );
    let address = format!("127.0.0.1:{port}");
    let mut tries = 0;
    while tokio::net::TcpStream::connect(&address).await.is_err() {
        tries += 1;
        assert!(tries < 200, "the sample service does not listen");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let install = fleet().await;
    // The sample refuses a request whose time is far from its own.
    let real = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis();
    install
        .now
        .store(i64::try_from(real).unwrap(), Ordering::SeqCst);
    let mut given = settings(&format!("http://{address}/"));
    given["secret"] = json!(secret);
    lookup(&install, &address, given).await;

    let known = check_in(&install, "SN-004212").await;
    check_in(&install, "SN-009999").await;

    assert!(lists_on(&known), "{secret}: {known}");
    assert_eq!(
        values(&install, "SN-004212").await,
        json!({"channel": "beta"}),
        "{secret}"
    );
    assert_eq!(values(&install, "SN-009999").await, json!({}));
    // A request someone else signed is refused.
    let forged = reqwest::Client::new()
        .post(format!("http://{address}/"))
        .header("webhook-id", "lkp_0")
        .header("webhook-timestamp", (real / 1000).to_string())
        .header("webhook-signature", "v1,AAAA")
        .body(r#"{"project":"default","device_id":"SN-004212"}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(forged.status().as_u16(), 401);
}

// The actions (IOF-340, IOF-345, IOF-346, IOF-347).

/// Calls the plugin's `action` with `token` in `project`.
async fn act(
    install: &Install,
    token: &str,
    project: &str,
    action: &str,
    body: Value,
) -> (StatusCode, Value) {
    let path = format!("/v1/plugins/lookup/actions/{action}");
    install
        .call(token, project, Method::POST, &path, Some(body))
        .await
}

/// Calls `action` as the system admin, who is a project admin, and expects it done.
async fn done(install: &Install, action: &str, body: Value) -> Value {
    let (status, answer) = act(install, &install.root, "default", action, body).await;
    assert_eq!(status, StatusCode::OK, "{action}: {answer}");
    answer
}

/// A service whose answer each test sets.
async fn answering(answer: ResponseTemplate) -> MockServer {
    let server = MockServer::start().await;
    set_answer(&server, answer).await;
    server
}

async fn set_answer(server: &MockServer, answer: ResponseTemplate) {
    server.reset().await;
    Mock::given(matchers::method("POST"))
        .respond_with(answer)
        .mount(server)
        .await;
}

#[tokio::test]
async fn a_device_said_to_have_changed_is_asked_about_and_its_set_follows_the_new_answer() {
    let service = answering(fields(json!({"channel": "beta"}))).await;
    let install = looked_up(&service).await;
    assert!(lists_on(&check_in(&install, "d1").await));
    check_in(&install, "d2").await;
    // The record changes, and until IoF is told, the old answer stands.
    set_answer(&service, fields(json!({"channel": "stable"}))).await;
    check_in(&install, "d1").await;
    assert_eq!(asked(&service).await.len(), 0);

    let answer = done(&install, "changed", json!({"devices": ["d1", "d1"]})).await;

    assert_eq!(answer, json!({"all": false, "devices": ["d1"]}));
    let answer = check_in(&install, "d1").await;
    assert!(!lists_on(&answer), "{answer}");
    assert_eq!(values(&install, "d1").await, json!({"channel": "stable"}));
    assert_eq!(asked(&service).await.len(), 1);
    // Once, and only the device named.
    check_in(&install, "d1").await;
    check_in(&install, "d2").await;
    assert_eq!(asked(&service).await.len(), 1);
    assert_eq!(values(&install, "d2").await, json!({"channel": "beta"}));
}

#[tokio::test]
async fn all_changed_asks_about_every_device_once() {
    let service = answering(fields(json!({"channel": "beta"}))).await;
    let install = looked_up(&service).await;
    for device in ["d1", "d2"] {
        check_in(&install, device).await;
    }
    set_answer(&service, fields(json!({"channel": "stable"}))).await;

    let answer = done(&install, "changed", json!({"all": true})).await;

    assert_eq!(answer, json!({"all": true, "devices": []}));
    for device in ["d1", "d2", "d1", "d2"] {
        check_in(&install, device).await;
    }
    assert_eq!(asked(&service).await.len(), 2);
    for device in ["d1", "d2"] {
        assert_eq!(values(&install, device).await, json!({"channel": "stable"}));
    }
    // A device new since is asked about as any new device is, and only once.
    check_in(&install, "d3").await;
    check_in(&install, "d3").await;
    assert_eq!(asked(&service).await.len(), 3);
}

#[tokio::test]
async fn a_device_said_to_have_changed_is_asked_about_within_retry_seconds_of_no_answer() {
    let service = answering(fields(json!({"channel": "beta"}))).await;
    let install = fleet().await;
    let mut given = settings(&format!("{}/devices", service.uri()));
    given["refresh_seconds"] = json!("0");
    lookup(&install, &service.address().to_string(), given).await;
    check_in(&install, "d1").await;
    set_answer(&service, ResponseTemplate::new(500)).await;
    check_in(&install, "d1").await;
    check_in(&install, "d1").await;
    assert_eq!(asked(&service).await.len(), 1);
    set_answer(&service, fields(json!({"channel": "stable"}))).await;

    done(&install, "changed", json!({"devices": ["d1"]})).await;
    check_in(&install, "d1").await;

    assert_eq!(asked(&service).await.len(), 1);
    assert_eq!(values(&install, "d1").await, json!({"channel": "stable"}));
    // And a mark of every device does it too.
    set_answer(&service, ResponseTemplate::new(500)).await;
    check_in(&install, "d1").await;
    check_in(&install, "d1").await;
    assert_eq!(asked(&service).await.len(), 1);
    done(&install, "changed", json!({"all": true})).await;
    check_in(&install, "d1").await;
    assert_eq!(asked(&service).await.len(), 2);
}

/// A service that holds each request until it is let go, then answers `{"fields":
/// {"channel": <channel>}}` with the channel set then, and counts the requests.
struct Gate {
    address: std::net::SocketAddr,
    came: Arc<tokio::sync::Notify>,
    go: Arc<tokio::sync::Semaphore>,
    channel: Arc<std::sync::Mutex<String>>,
    count: Arc<AtomicUsize>,
}

impl Gate {
    async fn start() -> Gate {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let gate = Gate {
            address: listener.local_addr().unwrap(),
            came: Arc::new(tokio::sync::Notify::new()),
            go: Arc::new(tokio::sync::Semaphore::new(0)),
            channel: Arc::new(std::sync::Mutex::new("beta".to_owned())),
            count: Arc::new(AtomicUsize::new(0)),
        };
        let (came, go, channel, count) = (
            gate.came.clone(),
            gate.go.clone(),
            gate.channel.clone(),
            gate.count.clone(),
        );
        tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let (came, go, channel, count) =
                    (came.clone(), go.clone(), channel.clone(), count.clone());
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut read = Vec::new();
                    let mut buffer = [0u8; 4096];
                    // The headers and the body, whose length they give.
                    loop {
                        let text = String::from_utf8_lossy(&read).to_lowercase();
                        if let Some(end) = text.find("\r\n\r\n") {
                            let length = text
                                .lines()
                                .find_map(|line| line.strip_prefix("content-length: "))
                                .map_or(0, |length| length.trim().parse().unwrap());
                            if read.len() >= end + 4 + length {
                                break;
                            }
                        }
                        match socket.read(&mut buffer).await {
                            Ok(0) | Err(_) => return,
                            Ok(read_now) => read.extend_from_slice(&buffer[..read_now]),
                        }
                    }
                    count.fetch_add(1, Ordering::SeqCst);
                    came.notify_waiters();
                    go.acquire().await.unwrap().forget();
                    let channel = channel.lock().unwrap().clone();
                    let body = json!({"fields": {"channel": channel}}).to_string();
                    let response = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\n\
                         content-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(response.as_bytes()).await;
                });
            }
        });
        gate
    }

    fn answer(&self, channel: &str) {
        *self.channel.lock().unwrap() = channel.to_owned();
    }

    fn count(&self) -> usize {
        self.count.load(Ordering::SeqCst)
    }

    /// Waits until the service has had `count` requests.
    async fn arrived(&self, count: usize) {
        loop {
            let came = self.came.notified();
            if self.count() >= count {
                return;
            }
            came.await;
        }
    }
}

#[tokio::test]
async fn a_mark_made_while_a_request_is_out_still_stands_after_it() {
    let gate = Gate::start().await;
    let install = fleet().await;
    let address = gate.address.to_string();
    lookup(
        &install,
        &address,
        settings(&format!("http://{address}/devices")),
    )
    .await;

    // The record changes while the first request is out, and the answer is the old one.
    let (answer, ()) = tokio::join!(check_in(&install, "d1"), async {
        gate.arrived(1).await;
        done(&install, "changed", json!({"devices": ["d1"]})).await;
        gate.go.add_permits(1);
    });

    assert!(lists_on(&answer), "{answer}");
    assert_eq!(values(&install, "d1").await, json!({"channel": "beta"}));
    gate.answer("stable");
    gate.go.add_permits(1);
    let answer = check_in(&install, "d1").await;
    assert!(!lists_on(&answer), "{answer}");
    assert_eq!(values(&install, "d1").await, json!({"channel": "stable"}));
    assert_eq!(gate.count(), 2);
    // That answer came after the mark, so the device is not asked about again.
    check_in(&install, "d1").await;
    assert_eq!(gate.count(), 2);
    // Nor is a mark of every device made while a request is out lost.
    done(&install, "changed", json!({"devices": ["d1"]})).await;
    gate.answer("beta");
    tokio::join!(check_in(&install, "d1"), async {
        gate.arrived(3).await;
        done(&install, "changed", json!({"all": true})).await;
        gate.go.add_permits(1);
    });
    gate.go.add_permits(1);
    check_in(&install, "d1").await;
    assert_eq!(gate.count(), 4);
}

#[tokio::test]
async fn changed_names_devices_or_all_and_not_both() {
    let service = answering(fields(json!({"channel": "beta"}))).await;
    let install = looked_up(&service).await;
    let cases = [
        (
            json!({}),
            "give the \"devices\" that changed, or \"all\": true",
        ),
        (
            json!({"devices": []}),
            "give the \"devices\" that changed, or \"all\": true",
        ),
        (
            json!({"all": false}),
            "give the \"devices\" that changed, or \"all\": true",
        ),
        (
            json!({"devices": ["d1"], "all": true}),
            "give \"devices\" or \"all\", not both",
        ),
        (
            json!({"devices": [""]}),
            "each of \"devices\" is a device's ID, which is not empty",
        ),
    ];
    for (body, why) in cases {
        let (status, answer) = act(&install, &install.root, "default", "changed", body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
        assert_eq!(answer["error"], why);
    }
    // The server holds a body to the input before the plugin sees it.
    let (status, _) = act(
        &install,
        &install.root,
        "default",
        "changed",
        json!({"devices": "d1"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn changed_refuses_a_device_iof_does_not_know() {
    let service = answering(fields(json!({"channel": "beta"}))).await;
    let install = looked_up(&service).await;
    check_in(&install, "d1").await;
    let before = stored(&install).await;

    let (status, answer) = act(
        &install,
        &install.root,
        "default",
        "changed",
        json!({"devices": ["d1", "SN 1/2"]}),
    )
    .await;

    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
    assert_eq!(answer["error"], "no device has the ID \"SN 1/2\"");
    // Nothing is marked, not even the device IoF knows.
    assert_eq!(stored(&install).await, before);
    // Nor one removed since it checked in.
    let path = "/connector/v1/devices/d9/check-ins";
    let body = json!({"report": report("d9", "1.0.0", "A")});
    let (status, _) = install
        .call(
            &install.connector,
            "default",
            Method::POST,
            path,
            Some(body),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    install.ok(Method::DELETE, "/v1/devices/d9", None).await;
    let (status, answer) = act(
        &install,
        &install.root,
        "default",
        "changed",
        json!({"devices": ["d9"]}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
    assert_eq!(answer["error"], "no device has the ID \"d9\"");
}

/// Every key of the plugin's storage, with its value.
async fn stored(install: &Install) -> Vec<(String, Vec<u8>)> {
    sqlx::query_as("SELECT key, value FROM plugin_storage ORDER BY key")
        .fetch_all(install.pool.raw())
        .await
        .unwrap()
}

#[tokio::test]
async fn try_says_what_iof_would_take_and_ignore_and_keeps_nothing() {
    let service = answering(fields(json!({"channel": "beta"}))).await;
    let install = looked_up(&service).await;
    check_in_with(&install, "d1", "1.2.0", "B").await;
    let before = stored(&install).await;
    set_answer(
        &service,
        fields(json!({"channel": "stable", "tier": "vip", "site": "oslo"})),
    )
    .await;

    let answer = done(&install, "try", json!({"device": "d1"})).await;

    assert_eq!(
        answer,
        json!({"device": "d1", "status": 200, "takes": {"channel": "stable"},
               "ignored": ["site", "tier"]})
    );
    let asked = asked(&service).await;
    assert_eq!(asked.len(), 1);
    let body: Value = serde_json::from_slice(&asked[0].body).unwrap();
    assert_eq!(
        body,
        json!({"project": "default", "device_id": "d1", "firmware_version": "1.2.0",
               "hardware_revision": "B"})
    );
    assert!(signed(&asked[0], SECRET.as_bytes()));
    assert_eq!(stored(&install).await, before);
    assert_eq!(values(&install, "d1").await, json!({"channel": "beta"}));
    // Nor does it make the device due: the check-in after asks nothing.
    check_in_with(&install, "d1", "1.2.0", "B").await;
    assert_eq!(values(&install, "d1").await, json!({"channel": "beta"}));
    assert_eq!(service.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn try_says_why_an_answer_is_none_and_keeps_nothing() {
    let (refusing, _) = hang_up().await;
    let service = answering(fields(json!({"channel": "beta"}))).await;
    let install = fleet().await;
    install
        .install("lookup", &component("lookup"), 32 << 20, 10_000)
        .await;
    let mut granted = grant(&service.address().to_string());
    granted["hosts"] = json!([service.address().to_string(), refusing.to_string()]);
    install.grant("lookup", granted).await;
    let url = format!("{}/devices", service.uri());
    install.settings("lookup", settings(&url)).await;
    install.enable("lookup", true).await;
    install.plugins.run_due().await;
    check_in(&install, "d1").await;
    let before = stored(&install).await;
    for (answer, expected) in [
        (
            ResponseTemplate::new(404),
            json!({"device": "d1", "status": 404,
                   "no_answer": "the service does not know it (404)"}),
        ),
        (
            ResponseTemplate::new(200).set_body_raw(
                r#"{"fields":{"channel":"x","site":"a","site":"b"}}"#,
                "application/json",
            ),
            json!({"device": "d1", "status": 200,
                   "no_answer": "it gives \"site\" more than once"}),
        ),
        (
            fields(json!({"channel": 7})),
            json!({"device": "d1", "status": 200,
                   "no_answer": "the value of \"channel\" is not text with no control characters"}),
        ),
    ] {
        set_answer(&service, answer).await;
        assert_eq!(
            done(&install, "try", json!({"device": "d1"})).await,
            expected
        );
        assert_eq!(stored(&install).await, before);
    }
    // No connection: no status.
    let mut given = settings(&format!("http://{refusing}/devices"));
    given["timeout_ms"] = json!("2000");
    install.settings("lookup", given).await;
    install.plugins.run_due().await;
    let before_url = stored(&install).await;
    let answer = done(&install, "try", json!({"device": "d1"})).await;
    assert_eq!(answer["device"], "d1");
    assert!(answer.get("status").is_none(), "{answer}");
    assert!(answer["no_answer"].is_string(), "{answer}");
    assert_eq!(stored(&install).await, before_url);
    assert_eq!(values(&install, "d1").await, json!({"channel": "beta"}));
}

#[tokio::test]
async fn try_is_refused_a_device_iof_does_not_know_and_while_it_is_not_set_up() {
    let service = answering(fields(json!({"channel": "beta"}))).await;
    let install = looked_up(&service).await;
    let refused = |body: Value| async {
        let (status, answer) = act(&install, &install.root, "default", "try", body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
        answer["error"].as_str().unwrap().to_owned()
    };

    assert_eq!(
        refused(json!({"device": "SN 1/2"})).await,
        "no device has the ID \"SN 1/2\""
    );
    assert_eq!(
        refused(json!({"device": ""})).await,
        "\"device\" is a device's ID, which is not empty"
    );
    let mut given = settings(&format!("{}/devices", service.uri()));
    given.as_object_mut().unwrap().remove("secret");
    install.settings("lookup", given).await;
    install.plugins.run_due().await;
    check_in(&install, "d1").await;
    assert_eq!(
        refused(json!({"device": "d1"})).await,
        "it is not set up, so it asks nothing: secret is not set"
    );
    assert_eq!(asked(&service).await.len(), 0);
}

#[tokio::test]
async fn try_is_refused_in_a_project_with_no_field_a_plugin_sets() {
    let service = answering(fields(json!({"channel": "beta"}))).await;
    let install = Install::new().await;
    let url = format!("{}/devices", service.uri());
    lookup(&install, &service.address().to_string(), settings(&url)).await;
    check_in(&install, "d1").await;

    let (status, answer) = act(
        &install,
        &install.root,
        "default",
        "try",
        json!({"device": "d1"}),
    )
    .await;

    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
    assert_eq!(
        answer["error"],
        "the project has no field a plugin sets, so the plugin asks about no device"
    );
}

#[tokio::test]
async fn each_action_needs_managing_groups_in_a_project_it_is_granted() {
    let service = answering(fields(json!({"channel": "beta"}))).await;
    let install = looked_up(&service).await;
    check_in(&install, "d1").await;
    let key = |name: &'static str, role: &'static str| {
        let install = &install;
        async move {
            let body = json!({"name": name, "kind": "operator", "role": role});
            let made = install.ok(Method::POST, "/v1/keys", Some(body)).await;
            made["key"].as_str().unwrap().to_owned()
        }
    };
    let viewer = key("eve", "viewer").await;
    let editor = key("bea", "editor").await;
    let admin = key("oli", "project_admin").await;
    let bodies = [
        ("changed", json!({"devices": ["d1"]})),
        ("try", json!({"device": "d1"})),
    ];
    for (action, body) in bodies {
        // Neither a viewer nor an editor manages groups.
        for (token, name, role) in [(&viewer, "eve", "a viewer"), (&editor, "bea", "an editor")] {
            let (status, answer) = act(&install, token, "default", action, body.clone()).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{action}: {answer}");
            assert_eq!(
                answer["error"],
                format!(
                    "this needs the permission groups.manage, and the key \"{name}\" is {role}"
                ),
                "{action}"
            );
        }
        // A connector's key has no role (IOF-301).
        let (status, _) = act(
            &install,
            &install.connector,
            "default",
            action,
            body.clone(),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{action}");
        // A project the plugin is not granted has no such action.
        let (status, answer) = act(&install, &install.root, "lab", action, body.clone()).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{action}: {answer}");
        // A project admin may.
        let (status, answer) = act(&install, &admin, "default", action, body).await;
        assert_eq!(status, StatusCode::OK, "{action}: {answer}");
    }
    // Only the project admin's try asked the service, besides the check-in.
    assert_eq!(asked(&service).await.len(), 2);
}

/// A full report of `device` on firmware `firmware` declaring `flags`, as a connector
/// decodes it.
fn declaring(device: &str, firmware: &str, flags: &[&str]) -> Report {
    Report {
        version: (1, 0),
        device_id: device.to_owned(),
        sequence: 1,
        take: None,
        held_set: None,
        full: Some(Full {
            firmware_version: firmware.to_owned(),
            hardware_revision: "A".to_owned(),
            declared: flags
                .iter()
                .map(|name| Declared {
                    name: (*name).to_owned(),
                    restart: false,
                })
                .collect(),
        }),
        states: Vec::new(),
        refusal: None,
        key_ids: Some(vec![1]),
        fields: None,
    }
}

fn signer(install: &Install) -> Signer {
    Signer::open(&SignerConfig::File {
        path: install.dir.path().join("signing.pem"),
        key_id: 1,
    })
    .unwrap()
}

/// A service whose first answer is `first` and every later one `then`.
async fn answering_then(first: Value, then: Value) -> MockServer {
    let service = MockServer::start().await;
    Mock::given(matchers::any())
        .respond_with(fields(first))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&service)
        .await;
    Mock::given(matchers::any())
        .respond_with(fields(then))
        .with_priority(2)
        .mount(&service)
        .await;
    service
}

/// IOF-339, IOF-408: a check-in that PostgreSQL rolls back for a deadlock, and that tries
/// again, still asks the field source: the attempt that failed changed nothing of what was
/// left to do.
#[tokio::test]
async fn a_check_in_tried_again_after_a_deadlock_still_asks_the_field_source() {
    let service = answering_then(json!({"channel": "beta"}), json!({"channel": "alpha"})).await;
    let install = looked_up(&service).await;
    let Some(mut holder) = test_database::holder(&install.pool).await else {
        return;
    };
    check_in(&install, "d1").await;
    install.advance(REFRESH_SECONDS * 1000);
    // The next report declares `new-radio` as if for the first time, so the check-in locks
    // its row while it holds the device's turn.
    let sql = "UPDATE flags SET declared = 0 WHERE name = 'new-radio'";
    test_database::run(&mut holder, sql).await;
    let sql = "BEGIN; SELECT name FROM flags WHERE name = 'new-radio' FOR UPDATE";
    test_database::run(&mut holder, sql).await;

    let steer = async {
        test_database::waiting_in(&mut holder, "flags", 1).await;
        // The device's turn, which the check-in holds: each waits for the other, and
        // PostgreSQL rolls the check-in back, as the holder's check waits an hour.
        let sql = format!(
            "SELECT pg_advisory_xact_lock({DEVICES}, {})",
            device_key("default", "d1")
        );
        test_database::run(&mut holder, &sql).await;
        test_database::run(&mut holder, "ROLLBACK").await;
    };
    let (answer, ()) = tokio::join!(check_in_with(&install, "d1", "1.0.1", "A"), steer);

    assert_eq!(asked(&service).await.len(), 2);
    assert_eq!(values(&install, "d1").await, json!({"channel": "alpha"}));
    assert!(!lists_on(&answer));
}

/// IOF-339, IOF-408: the field source's answer is stored while the same device checks in
/// on another copy. The answer waits for the device's turn, which the other check-in
/// holds, so neither loses what the other wrote, and the later decision's set is stored.
#[tokio::test]
async fn an_answer_is_stored_while_the_device_checks_in_on_another_copy() {
    let service = answering_then(json!({"channel": "beta"}), json!({"channel": "alpha"})).await;
    let install = looked_up(&service).await;
    let Some(mut plugin_row) = test_database::holder(&install.pool).await else {
        return;
    };
    let mut flag_row = test_database::holder(&install.pool).await.unwrap();
    let other = install.restarted().await;
    check_in(&install, "d1").await;
    install.advance(REFRESH_SECONDS * 1000);
    install.flag("other").await;
    // The answer waits to be kept by the plugin, and the other check-in waits on the flag
    // it declares first, holding the device's turn.
    let sql = "BEGIN; SELECT id FROM plugins WHERE name = 'lookup' FOR NO KEY UPDATE";
    test_database::run(&mut plugin_row, sql).await;
    let sql = "BEGIN; SELECT name FROM flags WHERE name = 'other' FOR UPDATE";
    test_database::run(&mut flag_row, sql).await;
    let now = install.now.load(Ordering::SeqCst);
    let signer = signer(&other);

    let asking = check_in_with(&install, "d1", "1.0.1", "A");
    let steer = async {
        test_database::waiting_in(&mut plugin_row, "plugins", 1).await;
        let report = declaring("d1", "1.0.2", &["new-radio", "other"]);
        let checking = iof_server::sets::check_in(
            &other.pool,
            Some(&signer),
            "default",
            "d1",
            Some(&report),
            now,
        );
        let held = async {
            test_database::waiting_in(&mut flag_row, "flags", 1).await;
            test_database::run(&mut plugin_row, "ROLLBACK").await;
            test_database::waiting(&mut flag_row, 2).await;
            test_database::run(&mut flag_row, "ROLLBACK").await;
        };
        let (checked, ()) = tokio::join!(checking, held);
        checked.unwrap()
    };
    let (answer, other_set) = tokio::join!(asking, steer);

    assert!(other_set.is_some());
    assert_eq!(asked(&service).await.len(), 2);
    assert_eq!(values(&install, "d1").await, json!({"channel": "alpha"}));
    let (firmware, numbers, stored): (String, i64, i64) = sqlx::query_as(
        "SELECT d.firmware_version, (SELECT last_value FROM set_numbers), s.number
         FROM devices d JOIN device_sets s ON s.project = d.project AND s.device_id = d.id
         WHERE d.id = 'd1'",
    )
    .fetch_one(&mut plugin_row)
    .await
    .unwrap();
    assert_eq!(firmware, "1.0.2");
    assert_eq!(stored, numbers);
    assert!(!lists_on(&answer));
}

/// IOF-341, IOF-408: the field source's calls on two copies keep what they know at once,
/// each waiting for the plugin's row, so the plugin's storage is never passed: one is
/// kept, and the other is refused and asked again later.
#[tokio::test]
async fn field_source_calls_on_two_copies_never_pass_the_plugins_storage() {
    let service = service(fields(json!({"channel": "beta"}))).await;
    let install = looked_up(&service).await;
    let Some(mut holder) = test_database::holder(&install.pool).await else {
        return;
    };
    check_in(&install, "d0").await;
    let (held, entry): (i64, i64) = sqlx::query_as(
        "SELECT CAST(sum(octet_length(key) + octet_length(value)) AS BIGINT),
             CAST(max(octet_length(key) + octet_length(value)) FILTER (WHERE key = 'device/d0')
                 AS BIGINT)
         FROM plugin_storage",
    )
    .fetch_one(&mut holder)
    .await
    .unwrap();
    // Room for one more device's entry, not two.
    let most = held + entry + entry / 2;
    let mut granted = grant(&service.address().to_string());
    granted["storage_bytes"] = json!(most);
    install.grant("lookup", granted).await;
    install.plugins.run_due().await;
    let other = install.restarted().await;
    other.plugins.run_due().await;
    let sql = "BEGIN; SELECT id FROM plugins WHERE name = 'lookup' FOR NO KEY UPDATE";
    test_database::run(&mut holder, sql).await;

    let steer = async {
        test_database::waiting_in(&mut holder, "plugins", 2).await;
        test_database::run(&mut holder, "ROLLBACK").await;
    };
    let (one, two, ()) = tokio::join!(check_in(&install, "d1"), check_in(&other, "d2"), steer);

    assert!(one.is_object() && two.is_object());
    let (kept, total): (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE key LIKE 'device/%'),
             CAST(sum(octet_length(key) + octet_length(value)) AS BIGINT)
         FROM plugin_storage",
    )
    .fetch_one(&mut holder)
    .await
    .unwrap();
    assert_eq!(kept, 2);
    assert!(total <= most, "{total} of {most}");
}
