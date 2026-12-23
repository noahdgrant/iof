//! A project's field source: a plugin asked for device field values at each check-in
//! (IOF-337 to IOF-339, IOF-341, IOF-342). See "From a plugin" in `design/lookup.md`. The
//! plugin is the probe of `server/plugins`, whose setting `on_supply` says what it answers.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::http::{Method, StatusCode};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use wiremock::{Mock, MockServer, ResponseTemplate, matchers};

use iof_protocol::vectors::open_sign1;
use iof_server::database;
use iof_server::made_groups::Through;
use iof_server::sets::check_in_with_fields;
use iof_server_test_support::database as test_database;

#[allow(dead_code)]
#[path = "support/plugins.rs"]
mod support;
use support::{Install, MEMORY, NOW, TIMEOUT, component, options};

/// A full report of `device`, protocol version [1, 0], firmware 1.0.0 on hardware A, which
/// declares `new-radio`.
fn report(device: &str) -> String {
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
    e.u8(0).unwrap().str("1.0.0").unwrap();
    e.u8(1).unwrap().str("A").unwrap();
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

/// A field source's grant of the default project, with storage and the hosts given.
fn source(timeout_ms: u64, max_concurrent: u64, hosts: &[String]) -> Value {
    json!({
        "projects": ["default"],
        "role": "viewer",
        "storage_bytes": 65536,
        "hosts": hosts,
        "field_source": {"timeout_ms": timeout_ms, "max_concurrent": max_concurrent},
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

/// The probe installed as `name` with this grant and what it answers, and turned on.
async fn source_plugin(install: &Install, name: &str, grant: Value, on_supply: &str) {
    install
        .probe(name, grant, json!({"on_supply": on_supply}))
        .await;
}

/// Checks `device` in with its report, which must succeed, and returns the answer.
async fn check_in(install: &Install, device: &str) -> Value {
    let path = format!("/connector/v1/devices/{device}/check-ins");
    let body = json!({"report": report(device)});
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

/// The values of `device` and where each came from.
async fn values(install: &Install, device: &str) -> (Value, Value) {
    let shown = install
        .ok(Method::GET, &format!("/v1/devices/{device}"), None)
        .await;
    let fields = match &shown["fields"] {
        Value::Null => json!({}),
        fields => fields.clone(),
    };
    (fields, shown["field_sources"].clone())
}

/// What the probe keeps under the install-wide `key`, or `None`.
async fn kept(install: &Install, key: &str) -> Option<String> {
    let value: Option<Vec<u8>> =
        sqlx::query_scalar("SELECT value FROM plugin_storage WHERE project IS NULL AND key = $1")
            .bind(key)
            .fetch_optional(install.pool.raw())
            .await
            .unwrap();
    value.map(|value| String::from_utf8(value).unwrap())
}

/// A service that answers `/slow` after `delay`.
async fn slow(delay: Duration) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(matchers::path("/slow"))
        .respond_with(ResponseTemplate::new(200).set_delay(delay))
        .mount(&server)
        .await;
    server
}

/// A service that holds each request until `release` are held at once, or for `longest`,
/// and counts the most it held at once.
struct Held {
    address: std::net::SocketAddr,
    most: Arc<AtomicUsize>,
}

impl Held {
    async fn start(release: usize, longest: Duration) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let most = Arc::new(AtomicUsize::new(0));
        let held = Arc::new(AtomicUsize::new(0));
        let changed = Arc::new(tokio::sync::Notify::new());
        let counted = most.clone();
        tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let (most, held, changed) = (counted.clone(), held.clone(), changed.clone());
                tokio::spawn(async move {
                    let mut read = Vec::new();
                    let mut buffer = [0u8; 1024];
                    while !read.windows(4).any(|end| end == b"\r\n\r\n") {
                        match socket.read(&mut buffer).await {
                            Ok(0) | Err(_) => return,
                            Ok(count) => read.extend_from_slice(&buffer[..count]),
                        }
                    }
                    let now = held.fetch_add(1, Ordering::SeqCst) + 1;
                    most.fetch_max(now, Ordering::SeqCst);
                    changed.notify_waiters();
                    let _ = tokio::time::timeout(longest, async {
                        loop {
                            let notified = changed.notified();
                            if held.load(Ordering::SeqCst) >= release {
                                break;
                            }
                            notified.await;
                        }
                    })
                    .await;
                    let answer =
                        b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
                    let _ = socket.write_all(answer).await;
                    held.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        Self { address, most }
    }

    fn uri(&self) -> String {
        format!("http://{}", self.address)
    }

    fn host(&self) -> String {
        self.address.to_string()
    }

    fn most_held(&self) -> u64 {
        self.most.load(Ordering::SeqCst) as u64
    }
}

#[tokio::test]
async fn the_field_sources_values_decide_the_set_of_a_devices_first_check_in() {
    let install = fleet().await;
    let grant = source(TIMEOUT - 1, 4, &[]);
    source_plugin(&install, "source", grant, "values channel=beta other=x").await;

    let answer = check_in(&install, "d1").await;

    assert!(lists_on(&answer), "{answer}");
    let (fields, sources) = values(&install, "d1").await;
    assert_eq!(fields, json!({"channel": "beta"}));
    assert_eq!(sources["channel"]["source"], "plugin");
    let question: Value = serde_json::from_str(&kept(&install, "question").await.unwrap()).unwrap();
    assert_eq!(
        question,
        json!({"project": "default", "device": "d1", "firmware_version": "1.0.0",
               "hardware_revision": "A", "fields": ["channel"], "supplied_at": null})
    );

    // The next question says when it last answered values.
    check_in(&install, "d1").await;
    let question: Value = serde_json::from_str(&kept(&install, "question").await.unwrap()).unwrap();
    assert!(question["supplied_at"].as_i64().is_some(), "{question}");
}

#[tokio::test]
async fn unchanged_keeps_the_values_and_empty_values_clear_them() {
    let install = fleet().await;
    source_plugin(
        &install,
        "source",
        source(TIMEOUT - 1, 1, &[]),
        "values channel=beta",
    )
    .await;
    check_in(&install, "d1").await;

    install.settings("source", json!({"on_supply": ""})).await;
    install.plugins.run_due().await;
    let answer = check_in(&install, "d1").await;
    assert!(
        lists_on(&answer) || answer.get("flag_set").is_none(),
        "{answer}"
    );
    assert_eq!(values(&install, "d1").await.0, json!({"channel": "beta"}));

    install
        .settings("source", json!({"on_supply": "none"}))
        .await;
    let answer = check_in(&install, "d1").await;
    assert!(!lists_on(&answer), "{answer}");
    assert_eq!(values(&install, "d1").await.0, json!({}));
}

#[tokio::test]
async fn a_value_that_is_not_text_a_field_holds_takes_none_of_them() {
    let install = fleet().await;
    source_plugin(
        &install,
        "source",
        source(TIMEOUT - 1, 1, &[]),
        "values channel=beta",
    )
    .await;
    check_in(&install, "d1").await;
    install
        .settings("source", json!({"on_supply": "values channel=\u{7}"}))
        .await;

    check_in(&install, "d1").await;

    assert_eq!(values(&install, "d1").await.0, json!({"channel": "beta"}));
    assert_eq!(install.show("source").await["state"], "running");
}

#[tokio::test]
async fn no_answer_in_time_keeps_the_values_and_does_not_stop_the_plugin() {
    let install = fleet().await;
    let service = slow(Duration::from_millis(1500)).await;
    let host = service.address().to_string();
    source_plugin(
        &install,
        "source",
        source(TIMEOUT - 1, 1, std::slice::from_ref(&host)),
        "values channel=beta",
    )
    .await;
    check_in(&install, "d1").await;
    let commands = format!("fetch GET {}/slow\nvalues channel=late", service.uri());
    install
        .settings("source", json!({"on_supply": commands}))
        .await;
    install.grant("source", source(200, 1, &[host])).await;

    let started = std::time::Instant::now();
    let answer = check_in(&install, "d1").await;

    assert!(started.elapsed() < Duration::from_millis(1500));
    assert!(
        lists_on(&answer) || answer.get("flag_set").is_none(),
        "{answer}"
    );
    assert_eq!(values(&install, "d1").await.0, json!({"channel": "beta"}));
    // The call goes on, and its answer is not taken.
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert_eq!(install.show("source").await["state"], "running");
    assert_eq!(values(&install, "d1").await.0, json!({"channel": "beta"}));
}

#[tokio::test]
async fn a_field_source_that_fails_is_stopped_and_check_ins_go_on() {
    let install = fleet().await;
    let cases = [
        ("panics", "panic out of cheese", TIMEOUT, "it trapped"),
        ("errs", "error no good", TIMEOUT, "no good"),
        ("loops", "loop", 500, "it ran past its time limit of 500 ms"),
        ("fills", "memory", TIMEOUT, "it passed its memory limit"),
    ];
    // One field source at a time in the default project, each failing its own way.
    for (name, command, timeout, reason) in cases {
        install
            .install(name, &component("probe"), MEMORY, timeout)
            .await;
        install.grant(name, source(TIMEOUT - 1, 1, &[])).await;
        install
            .settings(
                name,
                json!({"on_supply": format!("values channel=beta\n{command}")}),
            )
            .await;
        install.enable(name, true).await;

        check_in(&install, "d1").await;

        let shown = install.show(name).await;
        assert_eq!(shown["state"], "failed", "{name}: {shown}");
        let said = shown["failure"]["reason"].as_str().unwrap();
        assert!(said.contains(reason), "{name}: {said:?} lacks {reason:?}");
        assert_eq!(values(&install, "d1").await.0, json!({}), "{name}");
        // While it has failed, nothing is asked.
        check_in(&install, "d1").await;
        install.enable(name, false).await;
        install
            .ok(Method::DELETE, &format!("/v1/plugins/{name}"), None)
            .await;
    }
}

#[tokio::test]
async fn calls_for_different_devices_run_side_by_side_up_to_max_concurrent() {
    // With two turns, each request is held until both are: they can only be answered side
    // by side. With one, each is held a moment, long enough to see a second if one came.
    for (most, longest) in [
        (2, Duration::from_secs(30)),
        (1, Duration::from_millis(300)),
    ] {
        let install = fleet().await;
        let service = Held::start(2, longest).await;
        let commands = format!("fetch GET {}/held\nvalues channel=beta", service.uri());
        let grant = source(TIMEOUT - 1, most, &[service.host()]);
        source_plugin(&install, "source", grant, &commands).await;

        tokio::join!(check_in(&install, "d1"), check_in(&install, "d2"));

        assert_eq!(service.most_held(), most, "max_concurrent {most}");
        for device in ["d1", "d2"] {
            let supplied = values(&install, device).await.0;
            assert_eq!(supplied, json!({"channel": "beta"}), "{most}: {device}");
        }
    }
}

#[tokio::test]
async fn of_two_answers_for_a_device_the_one_whose_call_began_later_is_kept() {
    let install = fleet().await;
    let service = MockServer::start().await;
    let host = service.address().to_string();
    let commands = format!("values from fetch GET {}/answer", service.uri());
    source_plugin(
        &install,
        "source",
        source(TIMEOUT - 1, 2, &[host]),
        &commands,
    )
    .await;
    // A first call, so the plugin is ready before the two that are timed.
    check_in(&install, "d0").await;
    // The call that begins first answers last.
    Mock::given(matchers::path("/answer"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string("channel=beta")
                .set_delay(Duration::from_millis(2000)),
        )
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&service)
        .await;
    Mock::given(matchers::path("/answer"))
        .respond_with(ResponseTemplate::new(200).set_body_string("channel=alpha"))
        .with_priority(2)
        .mount(&service)
        .await;

    let later = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        check_in(&install, "d1").await
    };
    tokio::join!(check_in(&install, "d1"), later);

    assert_eq!(values(&install, "d1").await.0, json!({"channel": "alpha"}));
    let asked = service.received_requests().await.unwrap();
    assert_eq!(asked.len(), 3, "{asked:?}");
}

#[tokio::test]
async fn an_answer_that_names_a_field_twice_takes_none_of_them() {
    let install = fleet().await;
    source_plugin(
        &install,
        "source",
        source(TIMEOUT - 1, 1, &[]),
        "values channel=beta",
    )
    .await;
    check_in(&install, "d1").await;
    install
        .settings(
            "source",
            json!({"on_supply": "values channel=alpha channel=gamma"}),
        )
        .await;

    check_in(&install, "d1").await;

    assert_eq!(values(&install, "d1").await.0, json!({"channel": "beta"}));
    assert_eq!(install.show("source").await["state"], "running");
}

#[tokio::test]
async fn a_supply_keeps_its_storage_and_reads_the_api_and_changes_nothing_else() {
    let install = fleet().await;
    let mut grant = source(TIMEOUT - 1, 1, &[]);
    grant["role"] = json!("project_admin");
    grant["clock"] = json!(true);
    let commands = "set mine kept\ntimer later 60000\nemit default hello {}\n\
                    call default POST /v1/groups {\"name\":\"made\"}\n\
                    call default GET /v1/groups\nvalues channel=beta";
    source_plugin(&install, "source", grant, commands).await;

    check_in(&install, "d1").await;

    let supplied = kept(&install, "supplied").await.unwrap();
    let said: Vec<&str> = supplied.lines().collect();
    assert_eq!(said[0], "ok", "{supplied}");
    for refused in &said[1..3] {
        assert_eq!(
            *refused, "not granted: a field source changes nothing but its storage",
            "{supplied}"
        );
    }
    assert_eq!(
        said[3], "not granted: a field source may only read the operator API",
        "{supplied}"
    );
    assert!(said[4].starts_with("200 "), "{supplied}");
    assert_eq!(kept(&install, "mine").await.as_deref(), Some("kept"));
    assert_eq!(values(&install, "d1").await.0, json!({"channel": "beta"}));
    let groups = install.ok(Method::GET, "/v1/groups", None).await;
    assert!(!groups.to_string().contains("\"made\""), "{groups}");
}

#[tokio::test]
async fn a_request_with_a_timeout_gives_up_and_the_plugin_goes_on() {
    let install = fleet().await;
    let service = slow(Duration::from_millis(5000)).await;
    let host = service.address().to_string();
    let commands = format!(
        "within 200 fetch GET {}/slow\nvalues channel=beta",
        service.uri()
    );
    source_plugin(
        &install,
        "source",
        source(TIMEOUT - 1, 1, &[host]),
        &commands,
    )
    .await;

    let started = std::time::Instant::now();
    check_in(&install, "d1").await;

    assert!(started.elapsed() < Duration::from_millis(5000));
    let supplied = kept(&install, "supplied").await.unwrap();
    assert_eq!(supplied, "failed: no answer came within its 200 ms");
    assert_eq!(values(&install, "d1").await.0, json!({"channel": "beta"}));
}

#[tokio::test]
async fn an_answer_given_after_the_grant_changed_is_dropped() {
    let install = fleet().await;
    let service = slow(Duration::from_millis(1500)).await;
    let host = service.address().to_string();
    let commands = format!("fetch GET {}/slow\nvalues channel=beta", service.uri());
    let grant = source(TIMEOUT - 1, 1, std::slice::from_ref(&host));
    source_plugin(&install, "source", grant, &commands).await;

    let regrants = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let mut grant = source(TIMEOUT - 1, 1, std::slice::from_ref(&host));
        grant["projects"] = json!(["lab"]);
        install.grant("source", grant).await;
    };
    let (answer, ()) = tokio::join!(check_in(&install, "d1"), regrants);

    assert!(!lists_on(&answer), "{answer}");
    assert_eq!(values(&install, "d1").await.0, json!({}));
}

#[tokio::test]
async fn a_device_removed_while_its_call_is_held_open_drops_the_answer() {
    let install = fleet().await;
    let service = slow(Duration::from_millis(1500)).await;
    let host = service.address().to_string();
    let commands = format!("fetch GET {}/slow\nvalues channel=beta", service.uri());
    source_plugin(
        &install,
        "source",
        source(TIMEOUT - 1, 1, &[host]),
        &commands,
    )
    .await;
    install.settings("source", json!({"on_supply": ""})).await;
    check_in(&install, "d1").await;
    install
        .settings("source", json!({"on_supply": commands}))
        .await;

    let removes = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        install.ok(Method::DELETE, "/v1/devices/d1", None).await;
    };
    let (answer, ()) = tokio::join!(check_in(&install, "d1"), removes);

    assert!(!lists_on(&answer), "{answer}");
    assert_eq!(values(&install, "d1").await.0, json!({}));
    assert_eq!(install.show("source").await["state"], "running");
}

#[tokio::test]
async fn a_project_with_no_field_source_or_no_plugin_field_asks_nothing() {
    let install = Install::new().await;
    install.flag("new-radio").await;
    source_plugin(
        &install,
        "source",
        source(TIMEOUT - 1, 1, &[]),
        "error asked",
    )
    .await;

    // No field a plugin sets: nothing is asked.
    check_in(&install, "d1").await;
    assert_eq!(install.show("source").await["state"], "running");

    // Not granted the project: nothing is asked.
    let field = json!({"on": "device", "name": "channel", "plugin": true, "must_be_known": true});
    install.ok(Method::POST, "/v1/fields", Some(field)).await;
    let mut grant = source(TIMEOUT - 1, 1, &[]);
    grant["projects"] = json!(["lab"]);
    install.grant("source", grant).await;
    check_in(&install, "d1").await;
    assert_eq!(install.show("source").await["state"], "running");

    // Turned off: nothing is asked.
    install.grant("source", source(TIMEOUT - 1, 1, &[])).await;
    install.enable("source", false).await;
    check_in(&install, "d1").await;
    assert_eq!(install.show("source").await["state"], "off");
    assert!(kept(&install, "question").await.is_none());
}

#[tokio::test]
async fn a_field_source_grant_needs_both_numbers_and_a_project_has_one() {
    let install = Install::with(options(Some(Duration::from_secs(30)))).await;
    install
        .install("a", &component("probe"), MEMORY, 1000)
        .await;
    install
        .install("b", &component("probe"), MEMORY, 1000)
        .await;
    let path = "/v1/plugins/a/grant";
    let mut grant = json!({"projects": ["default"], "field_source": {"timeout_ms": 100}});
    install
        .refused(
            StatusCode::BAD_REQUEST,
            Method::PUT,
            path,
            Some(grant.clone()),
        )
        .await;
    for (timeout_ms, max_concurrent) in [(0, 1), (100, 0)] {
        grant["field_source"] = json!({"timeout_ms": timeout_ms, "max_concurrent": max_concurrent});
        let said = install
            .refused(
                StatusCode::BAD_REQUEST,
                Method::PUT,
                path,
                Some(grant.clone()),
            )
            .await;
        assert!(said.contains("above 0"), "{said}");
    }
    grant["field_source"] = json!({"timeout_ms": 30000, "max_concurrent": 1});
    let said = install
        .refused(
            StatusCode::BAD_REQUEST,
            Method::PUT,
            path,
            Some(grant.clone()),
        )
        .await;
    assert!(said.contains("request timeout of 30000 ms"), "{said}");

    grant["field_source"] = json!({"timeout_ms": 29999, "max_concurrent": 1});
    install.grant("a", grant.clone()).await;
    grant["projects"] = json!(["lab", "default"]);
    let said = install
        .refused(
            StatusCode::BAD_REQUEST,
            Method::PUT,
            "/v1/plugins/b/grant",
            Some(grant.clone()),
        )
        .await;
    assert!(
        said.contains("\"a\" is already the field source of the project \"default\""),
        "{said}"
    );
    grant["projects"] = json!(["lab"]);
    install.grant("b", grant).await;
}

#[tokio::test]
async fn of_two_grants_made_at_once_that_make_a_second_field_source_one_is_refused() {
    let install = Install::new().await;
    for name in ["a", "b"] {
        install
            .install(name, &component("probe"), MEMORY, TIMEOUT)
            .await;
    }
    let grant = source(TIMEOUT - 1, 1, &[]);
    let put = |name: &'static str| {
        let path = format!("/v1/plugins/{name}/grant");
        let body = grant.clone();
        let install = &install;
        async move {
            install
                .call(&install.root, "default", Method::PUT, &path, Some(body))
                .await
                .0
        }
    };

    let (a, b) = tokio::join!(put("a"), put("b"));

    let mut statuses = [a, b];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::NO_CONTENT, StatusCode::BAD_REQUEST]);
}

#[tokio::test]
async fn only_the_field_source_sets_a_plugin_field() {
    let install = fleet().await;
    source_plugin(
        &install,
        "source",
        source(TIMEOUT - 1, 1, &[]),
        "values channel=beta",
    )
    .await;
    check_in(&install, "d1").await;

    let body = json!({"fields": {"channel": "alpha"}});
    let said = install
        .refused(
            StatusCode::CONFLICT,
            Method::PUT,
            "/v1/devices/d1/fields",
            Some(body),
        )
        .await;
    assert!(said.contains("is set by a plugin"), "{said}");

    // The connector's fields are not a plugin's.
    let path = "/connector/v1/devices/d1/check-ins";
    let body = json!({"fields": {"channel": "alpha"}});
    install
        .call(
            &install.connector,
            "default",
            Method::POST,
            path,
            Some(body),
        )
        .await;
    assert_eq!(values(&install, "d1").await.0, json!({"channel": "beta"}));

    let listed = install.ok(Method::GET, "/v1/fields", None).await;
    assert_eq!(listed["plugin"], json!(["channel"]));
    let exported = install.ok(Method::GET, "/v1/export", None).await;
    assert_eq!(exported["devices"], json!([]), "{exported}");
}

#[tokio::test]
async fn a_plugin_field_is_a_device_field_of_one_source_that_says_whether_it_must_be_known() {
    let install = Install::new().await;
    for (body, said) in [
        (
            json!({"on": "device", "name": "x", "plugin": true}),
            "must say whether it must be known",
        ),
        (
            json!({"on": "flag", "name": "x", "plugin": true, "must_be_known": false}),
            "only a device field",
        ),
        (
            json!({"on": "device", "name": "x", "plugin": true, "connector": true, "must_be_known": false}),
            "a field has one source",
        ),
        (
            json!({"on": "device", "name": "x", "plugin": true, "reported": true, "must_be_known": false}),
            "a field has one source",
        ),
    ] {
        let refused = install
            .refused(
                StatusCode::BAD_REQUEST,
                Method::POST,
                "/v1/fields",
                Some(body),
            )
            .await;
        assert!(refused.contains(said), "{refused}");
    }
    let body = json!({"on": "device", "name": "tier", "plugin": true, "must_be_known": true,
                      "makes_groups": true});
    let made = install
        .ok(Method::POST, "/v1/fields", Some(body.clone()))
        .await;
    assert_eq!(made, body);
}

#[tokio::test]
async fn a_managing_groups_action_needs_a_project_admin() {
    let install = Install::new().await;
    install
        .probe("probe", json!({"projects": ["default"]}), json!({}))
        .await;
    let described = install.show("probe").await;
    let regroup = described["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|action| action["name"] == "regroup")
        .unwrap()
        .clone();
    assert_eq!(regroup["needs"], "managing_groups");
    install
        .ok(Method::POST, "/v1/groups", Some(json!({"name": "beta"})))
        .await;
    let path = "/v1/plugins/probe/actions/regroup";
    for (role, allowed) in [
        ("project_admin", true),
        ("editor", false),
        ("viewer", false),
    ] {
        let body = json!({"name": format!("k-{role}"), "kind": "operator", "role": role});
        let key = install.ok(Method::POST, "/v1/keys", Some(body)).await;
        let token = key["key"].as_str().unwrap();
        let (status, answer) = install
            .call(token, "default", Method::POST, path, Some(json!({})))
            .await;
        assert_eq!(status.is_success(), allowed, "{role}: {status} {answer}");
    }
}

/// The probe, installed as `source` with a call limit of `call_timeout_ms`, as a field
/// source granted `host`, running `commands` at each check-in.
async fn limited_source(install: &Install, call_timeout_ms: u64, host: String, commands: &str) {
    install
        .install("source", &component("probe"), MEMORY, call_timeout_ms)
        .await;
    install
        .grant("source", source(TIMEOUT - 1, 1, &[host]))
        .await;
    install
        .settings("source", json!({"on_supply": commands}))
        .await;
    install.enable("source", true).await;
}

#[tokio::test]
async fn a_fetch_with_no_timeout_gives_up_before_the_call_limit() {
    let install = fleet().await;
    let service = slow(Duration::from_millis(5000)).await;
    let commands = format!("fetch GET {}/slow\nvalues channel=beta", service.uri());
    limited_source(&install, 1000, service.address().to_string(), &commands).await;

    check_in(&install, "d1").await;

    let shown = install.show("source").await;
    assert_eq!(shown["state"], "running", "{shown}");
    let supplied = kept(&install, "supplied").await.unwrap();
    let within: u64 = supplied
        .strip_prefix("failed: no answer came within its ")
        .and_then(|rest| rest.strip_suffix(" ms"))
        .unwrap_or_else(|| panic!("{supplied}"))
        .parse()
        .unwrap();
    assert!(within <= 900, "{supplied}");
    assert_eq!(values(&install, "d1").await.0, json!({"channel": "beta"}));
}

#[tokio::test]
async fn a_fetch_with_no_time_left_fails_and_does_not_stop_the_plugin() {
    let install = fleet().await;
    let service = slow(Duration::from_millis(5000)).await;
    let commands = format!(
        "within 900 fetch GET {0}/slow\nfetch GET {0}/slow\nvalues channel=beta",
        service.uri()
    );
    limited_source(&install, 1000, service.address().to_string(), &commands).await;

    check_in(&install, "d1").await;

    let shown = install.show("source").await;
    assert_eq!(shown["state"], "running", "{shown}");
    let supplied = kept(&install, "supplied").await.unwrap();
    let said: Vec<&str> = supplied.lines().collect();
    assert!(
        said[0].starts_with("failed: no answer came within its "),
        "{supplied}"
    );
    assert_eq!(
        said[1], "failed: the call has no time left to wait for an answer",
        "{supplied}"
    );
    assert_eq!(values(&install, "d1").await.0, json!({"channel": "beta"}));
}

/// How long something that has to happen may take before the test fails.
const PATIENCE: Duration = Duration::from_secs(50);

/// A service that answers each request when the test says, and as it says.
struct Asked(tokio::net::TcpListener);

impl Asked {
    async fn start() -> Self {
        Self(tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap())
    }

    fn host(&self) -> String {
        self.0.local_addr().unwrap().to_string()
    }

    /// The next request, once it has come.
    async fn next(&self) -> Waiting {
        let (mut socket, _) = tokio::time::timeout(PATIENCE, self.0.accept())
            .await
            .expect("no request came")
            .unwrap();
        let mut read = Vec::new();
        while !read.windows(4).any(|end| end == b"\r\n\r\n") {
            assert_ne!(socket.read_buf(&mut read).await.unwrap(), 0);
        }
        Waiting(socket)
    }
}

/// A request that waits for its answer.
struct Waiting(tokio::net::TcpStream);

impl Waiting {
    async fn answer(mut self, body: &str) {
        let answer = format!(
            "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        self.0.write_all(answer.as_bytes()).await.unwrap();
    }
}

/// A fleet whose field source answers each check-in what `service` says: `unchanged`, or
/// the values it gives.
async fn answered_by(service: &Asked) -> Install {
    let install = fleet().await;
    let commands = format!("values from fetch GET http://{}/", service.host());
    let grant = source(TIMEOUT - 1, 4, &[service.host()]);
    source_plugin(&install, "source", grant, &commands).await;
    install
}

/// Checks `d1` in through `database` at `now`.
async fn check_in_at(install: &Install, database: &iof_server::database::Pool, now: i64) {
    let plugins = Some(&install.plugins);
    let through = Through::UNNAMED;
    check_in_with_fields(
        database, plugins, None, "default", "d1", None, None, None, through, now,
    )
    .await
    .unwrap();
}

/// When the call began that the record of `d1` says was the last to be kept.
async fn call_kept(install: &Install) -> Option<i64> {
    sqlx::query_scalar("SELECT supply_started_at FROM devices WHERE id = 'd1'")
        .fetch_one(install.pool.raw())
        .await
        .unwrap()
}

/// What `call_kept` is after an `unchanged` that began at `now` and could undo nothing: on
/// SQLite nothing is written, and on PostgreSQL, where another copy may have an earlier
/// call out, it always is.
fn unwritten_after(now: i64) -> Option<i64> {
    std::env::var_os("IOF_TEST_POSTGRES").map(|_| now)
}

#[tokio::test]
async fn values_from_an_earlier_call_do_not_undo_a_later_unchanged() {
    let service = Asked::start().await;
    let install = answered_by(&service).await;
    let earlier = check_in_at(&install, &install.pool, NOW);
    let later = async {
        let earlier_asks = service.next().await;
        let answers = async { service.next().await.answer("unchanged").await };
        tokio::join!(check_in_at(&install, &install.pool, NOW + 1), answers);
        earlier_asks.answer("channel=beta").await;
    };

    tokio::join!(earlier, later);

    assert_eq!(values(&install, "d1").await.0, json!({}));
}

/// The earlier one is held up before its report is applied, so before its plugin call.
#[tokio::test]
async fn values_of_a_check_in_that_waited_for_the_database_do_not_undo_a_later_unchanged() {
    if std::env::var_os("IOF_TEST_POSTGRES").is_some() {
        // The connection held here holds the lock every other waits for.
        return;
    }
    let service = Asked::start().await;
    let install = answered_by(&service).await;
    let waits = database::pool(test_database::database(install.dir.path()))
        .await
        .unwrap();
    let held = waits.raw().acquire().await.unwrap();
    let earlier = async {
        tokio::join!(check_in_at(&install, &waits, NOW), async {
            service.next().await.answer("channel=beta").await;
        });
    };
    let later = async {
        // Its request comes first: the earlier check-in has no connection yet.
        let answers = async { service.next().await.answer("unchanged").await };
        tokio::join!(check_in_at(&install, &install.pool, NOW + 1), answers);
        drop(held);
    };

    // Polled first, the later one is the first to wait for a request.
    let mut earlier = std::pin::pin!(earlier);
    let mut later = std::pin::pin!(later);
    tokio::select! {
        biased;
        () = &mut later => earlier.await,
        () = &mut earlier => panic!("the earlier check-in did not wait"),
    }

    assert_eq!(values(&install, "d1").await.0, json!({}));
}

#[tokio::test]
async fn an_unchanged_with_no_other_call_out_leaves_the_record_unwritten() {
    let service = Asked::start().await;
    let install = answered_by(&service).await;

    tokio::join!(check_in_at(&install, &install.pool, NOW), async {
        service.next().await.answer("unchanged").await;
    });

    assert_eq!(call_kept(&install).await, unwritten_after(NOW));
}

/// Of two calls, only one that began earlier can undo an answer.
#[tokio::test]
async fn an_unchanged_with_only_a_later_call_out_leaves_the_record_unwritten() {
    let service = Asked::start().await;
    let install = answered_by(&service).await;
    let (ended, has_ended) = tokio::sync::oneshot::channel();
    let earlier = async {
        check_in_at(&install, &install.pool, NOW).await;
        let kept = call_kept(&install).await;
        ended.send(()).unwrap();
        kept
    };
    let later = async {
        let earlier_asks = service.next().await;
        tokio::join!(check_in_at(&install, &install.pool, NOW + 1), async {
            let later_asks = service.next().await;
            earlier_asks.answer("unchanged").await;
            has_ended.await.unwrap();
            later_asks.answer("channel=beta").await;
        });
    };

    let (kept, ()) = tokio::join!(earlier, later);

    assert_eq!(kept, unwritten_after(NOW));
    assert_eq!(values(&install, "d1").await.0, json!({"channel": "beta"}));
}

/// As when a check-in passes the request timeout: its answer goes nowhere.
#[tokio::test]
async fn a_check_in_that_was_given_up_does_not_have_a_later_unchanged_written() {
    let service = Asked::start().await;
    let install = answered_by(&service).await;
    let given_up = tokio::select! {
        () = check_in_at(&install, &install.pool, NOW) => panic!("it was not answered"),
        asks = service.next() => asks,
    };

    tokio::join!(check_in_at(&install, &install.pool, NOW + 1), async {
        service.next().await.answer("unchanged").await;
    });
    given_up.answer("channel=beta").await;

    assert_eq!(call_kept(&install).await, unwritten_after(NOW + 1));
    assert_eq!(values(&install, "d1").await.0, json!({}));
}

/// The lookup plugin reads the clock and its storage before it asks its service, so its
/// request comes only once those reads, its row's and the check of its grant are done.
#[tokio::test]
async fn what_a_plugin_call_reads_does_not_wait_for_the_connection_check_ins_take() {
    let service = Asked::start().await;
    let install = fleet().await;
    install
        .install("source", &component("lookup"), MEMORY, TIMEOUT)
        .await;
    let mut grant = source(TIMEOUT - 1, 1, &[service.host()]);
    grant["clock"] = json!(true);
    install.grant("source", grant).await;
    let settings = json!({
        "url": format!("http://{}/", service.host()), "secret": "s", "timeout_ms": "30000",
        "refresh_seconds": "0", "retry_seconds": "0", "allow_http": "true",
    });
    install.settings("source", settings).await;
    install.enable("source", true).await;

    tokio::join!(check_in_at(&install, &install.pool, NOW), async {
        // Its turn comes once the check-in has applied its report.
        let held = install.pool.raw().acquire().await.unwrap();
        let asks = service.next().await;
        drop(held);
        asks.answer(r#"{"fields": {"channel": "beta"}}"#).await;
    });

    assert_eq!(values(&install, "d1").await.0, json!({"channel": "beta"}));
}

#[tokio::test]
async fn a_plugin_turned_off_while_its_call_runs_reads_nothing_more() {
    let service = Asked::start().await;
    let install = fleet().await;
    let url = format!("http://{}/", service.host());
    let commands = format!("fetch GET {url}\nfetch GET {url}\nvalues channel=beta");
    let grant = source(TIMEOUT - 1, 1, &[service.host()]);
    source_plugin(&install, "source", grant, &commands).await;

    tokio::join!(check_in_at(&install, &install.pool, NOW), async {
        let asks = service.next().await;
        install.enable("source", false).await;
        asks.answer("").await;
    });

    let asked_again = tokio::time::timeout(Duration::ZERO, service.0.accept()).await;
    assert!(asked_again.is_err());
    assert_eq!(values(&install, "d1").await.0, json!({}));
}

#[tokio::test]
async fn a_plugin_call_reads_what_it_wrote() {
    let install = fleet().await;
    let commands = "set mine 1\nget mine\nset mine 2\nget mine";
    source_plugin(&install, "source", source(TIMEOUT - 1, 1, &[]), commands).await;

    check_in(&install, "d1").await;

    let supplied = kept(&install, "supplied").await.unwrap();
    assert_eq!(supplied, "ok\nok 1\nok\nok 2");
}

/// Each check-in calls the plugin, so a write at each call is a commit at each check-in.
/// PostgreSQL makes a new version of a row at any update of it, even one that changes
/// nothing; SQLite writes nothing then, and has no version to look at.
#[tokio::test]
async fn a_call_that_used_no_more_than_the_ones_before_leaves_the_plugins_row_unwritten() {
    if std::env::var_os("IOF_TEST_POSTGRES").is_none() {
        return;
    }
    let install = fleet().await;
    source_plugin(&install, "source", source(TIMEOUT - 1, 1, &[]), "").await;
    let version = async || -> String {
        sqlx::query_scalar("SELECT xmin::text FROM plugins WHERE name = 'source'")
            .fetch_one(install.pool.raw())
            .await
            .unwrap()
    };
    let installed = version().await;
    check_in(&install, "d1").await;
    assert_ne!(
        version().await,
        installed,
        "the first call used more than none"
    );
    // More than any call uses, so that how long the next one takes does not matter.
    sqlx::query("UPDATE plugins SET peak_memory_bytes = $1, slowest_call_ms = $1")
        .bind(i64::MAX)
        .execute(&mut *test_database::connection(&install.pool).await)
        .await
        .unwrap();
    let kept = version().await;

    check_in(&install, "d1").await;

    assert_eq!(version().await, kept);
}
