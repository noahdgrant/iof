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

use iof_protocol::vectors::open_sign1;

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
/// level that reads devices, storage, the clock and the service's host.
fn grant(host: &str) -> Value {
    json!({
        "projects": ["default"],
        "level": "viewer",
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
            .fetch_optional(&install.pool)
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
    // A call may run 500 ms, and its request gives up at 450. The database is held for
    // 800 ms from when the request comes, so the plugin waits some 350 ms for it to note the
    // failure: counted, that would pass the limit, and excused, it is within as long again.
    install
        .install("lookup", &component("lookup"), 32 << 20, 500)
        .await;
    install.grant("lookup", grant(&address.to_string())).await;
    let mut given = settings(&format!("http://{address}/devices"));
    given["timeout_ms"] = json!("4000");
    install.settings("lookup", given).await;
    install.enable("lookup", true).await;
    install.plugins.run_due().await;
    let pool = install.pool.clone();
    let holder = tokio::spawn(async move {
        came.notified().await;
        let connection = pool.acquire().await.unwrap();
        tokio::time::sleep(Duration::from_millis(800)).await;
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
