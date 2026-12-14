//! Flag lifecycle states and the stale report (IOF-263 to IOF-267). See
//! `design/lifecycle.md`.

use std::os::unix::fs::PermissionsExt;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use wiremock::{Mock, MockServer, ResponseTemplate, matchers};

use iof_protocol::flag_set::{Flag, FlagSet, Protocol, encode};
use iof_protocol::report::{Declared, FlagState, Full, Report, State};
use iof_protocol::vectors::open_sign1;
use iof_server::config::SignerConfig;
use iof_server::reports;
use iof_server::sets::check_in;
use iof_server::signer::Signer;

// The support is shared with the tests of plugins, which use all of it.
#[allow(dead_code)]
#[path = "support/plugins.rs"]
mod support;
use support::{Install, NOW};

const DAY: i64 = 24 * 60 * 60 * 1000;

/// A full report of `device` on `firmware` that declares `flags`, with those in `on` on.
fn full(device: &str, firmware: &str, flags: &[&str], on: &[&str]) -> Report {
    Report {
        version: (1, 0),
        device_id: device.to_owned(),
        sequence: 1,
        held_set: None,
        full: Some(Full {
            firmware_version: firmware.to_owned(),
            hardware_revision: "B".to_owned(),
            declared: flags
                .iter()
                .map(|name| Declared {
                    name: (*name).to_owned(),
                    restart: false,
                })
                .collect(),
        }),
        states: on
            .iter()
            .map(|name| State {
                name: (*name).to_owned(),
                state: FlagState::Confirmed,
                waiting_for_restart: false,
                revert_reason: None,
                revert_number: None,
                confirmed_by_condition: false,
            })
            .collect(),
        refusal: None,
        key_ids: Some(vec![1]),
        fields: None,
        take: None,
    }
}

async fn device(install: &Install, id: &str, firmware: &str, flags: &[&str], on: &[&str]) {
    let report = full(id, firmware, flags, on);
    let mut connection = install.pool.acquire().await.unwrap();
    reports::apply(&mut connection, "default", id, Some(&report), NOW)
        .await
        .unwrap();
}

async fn move_to(install: &Install, flag: &str, body: Value) -> (StatusCode, Value) {
    let path = format!("/v1/flags/{flag}/state");
    install.send(Method::PUT, &path, Some(body)).await
}

async fn moved(install: &Install, flag: &str, state: &str) {
    let (status, answer) = move_to(install, flag, json!({"state": state})).await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "{flag} to {state}: {answer}"
    );
}

async fn listed(install: &Install, flag: &str) -> Value {
    let flags = install.ok(Method::GET, "/v1/flags", None).await;
    flags["flags"]
        .as_array()
        .unwrap()
        .iter()
        .find(|listed| listed["name"] == flag)
        .unwrap()
        .clone()
}

fn details(log: &[(String, String, String, Value)], action: &str) -> Vec<Value> {
    log.iter()
        .filter(|(_, _, done, _)| done == action)
        .map(|(.., detail)| detail.clone())
        .collect()
}

#[tokio::test]
async fn a_new_flag_is_active_and_moves_in_any_direction_without_changing_what_runs() {
    let install = Install::new().await;
    install.flag("radio").await;
    install.set_all("radio", "on").await;
    device(&install, "d1", "1.0.0", &["radio"], &["radio"]).await;
    assert_eq!(listed(&install, "radio").await["state"], "active");
    assert_eq!(listed(&install, "radio").await["state_since"], NOW);

    for state in [
        "made_default",
        "active",
        "deprecated",
        "made_default",
        "deprecated",
        "active",
    ] {
        install.advance(1);
        moved(&install, "radio", state).await;
        let flag = listed(&install, "radio").await;
        assert_eq!(flag["state"], state);
        assert_eq!(flag["settings"]["all_devices"], "on");
        let shown = install.ok(Method::GET, "/v1/devices/d1", None).await;
        assert_eq!(shown["flags"][0]["resolution"], "on", "{state}");
    }
    // Where it already is: nothing changes, so nothing is logged.
    install.advance(1);
    moved(&install, "radio", "active").await;
    assert_eq!(listed(&install, "radio").await["state_since"], NOW + 6);

    let logged = details(&install.log("/v1/change-log").await, "set_state");
    assert_eq!(logged.len(), 6);
    assert_eq!(
        logged[0],
        json!({"flag": "radio", "state": "made_default", "from": "active"})
    );
}

#[tokio::test]
async fn a_retired_flag_is_refused_every_change_and_its_name_is_not_used_again() {
    let install = Install::new().await;
    install.flag("radio").await;
    install.set_all("radio", "on").await;
    moved(&install, "radio", "retired").await;

    let gone = "the flag \"radio\" is retired: it is off on every device and can't be changed";
    for (method, path, body) in [
        (Method::PUT, "state", json!({"state": "active"})),
        (Method::PUT, "state", json!({"state": "made_default"})),
        (Method::PUT, "state", json!({"state": "deprecated"})),
        (
            Method::PUT,
            "state",
            json!({"state": "retired", "force": true}),
        ),
        (Method::PUT, "settings/all", json!({"value": "on"})),
        (Method::PUT, "settings/all", json!({"value": "50%"})),
        (Method::PUT, "settings/devices/d1", json!({"value": "on"})),
        (Method::PUT, "limits", json!({})),
        (Method::PUT, "disable", Value::Null),
        (Method::DELETE, "disable", Value::Null),
        (Method::POST, "retries", json!({})),
    ] {
        let path = format!("/v1/flags/radio/{path}");
        let body = (!body.is_null()).then_some(body);
        let said = install
            .refused(StatusCode::CONFLICT, method, &path, body)
            .await;
        assert_eq!(said, gone, "{path}");
    }
    let said = install
        .refused(
            StatusCode::CONFLICT,
            Method::DELETE,
            "/v1/flags/radio",
            None,
        )
        .await;
    assert_eq!(said, gone);
    let said = install
        .refused(
            StatusCode::CONFLICT,
            Method::POST,
            "/v1/flags",
            Some(json!({"name": "radio"})),
        )
        .await;
    assert_eq!(
        said,
        "the name \"radio\" is retired and is never used again in this project"
    );
    // Its name is still free in another project.
    let (status, _) = install
        .call(
            &install.root,
            "lab",
            Method::POST,
            "/v1/flags",
            Some(json!({"name": "radio"})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    // Neither who owns it nor what describes it turns anything on.
    install
        .ok(Method::DELETE, "/v1/flags/radio/owners/key/1", None)
        .await;
    install
        .ok(
            Method::POST,
            "/v1/fields",
            Some(json!({"on": "flag", "name": "ticket"})),
        )
        .await;
    install
        .ok(
            Method::PUT,
            "/v1/flags/radio/fields",
            Some(json!({"fields": {"ticket": "UI-12"}})),
        )
        .await;
    assert_eq!(listed(&install, "radio").await["fields"]["ticket"], "UI-12");
}

#[tokio::test]
async fn a_bad_move_or_a_caller_who_may_not_delete_the_flag_is_refused() {
    let install = Install::new().await;
    install.flag("radio").await;
    install
        .ok(Method::POST, "/v1/groups", Some(json!({"name": "beta"})))
        .await;

    let (status, _) = move_to(&install, "radio", json!({"state": "deleted"})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, answer) =
        move_to(&install, "radio", json!({"state": "active", "force": true})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(answer["error"], "\"force\" is only for retiring a flag");
    let (status, _) = move_to(&install, "missing", json!({"state": "active"})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    for (name, role, groups, own_flags) in [
        ("viewer", "viewer", Value::Null, false),
        ("limited", "operator", json!(["beta"]), false),
        ("owner-only", "operator", Value::Null, true),
    ] {
        let mut body = json!({"name": name, "kind": "operator", "role": role,
            "own_flags": own_flags});
        if !groups.is_null() {
            body["groups"] = groups;
        }
        let key = install.ok(Method::POST, "/v1/keys", Some(body)).await;
        for state in ["deprecated", "retired"] {
            let (status, answer) = install
                .call(
                    key["key"].as_str().unwrap(),
                    "default",
                    Method::PUT,
                    "/v1/flags/radio/state",
                    Some(json!({"state": state})),
                )
                .await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{name} to {state}: {answer}");
        }
    }
    assert_eq!(listed(&install, "radio").await["state"], "active");
}

/// The payload of the set `d1` is sent at `now`.
async fn sent(install: &Install, now: i64, report: Option<&Report>) -> Vec<u8> {
    let key = install.dir.path().join("signing.pem");
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
    let signer = Signer::open(&SignerConfig::File {
        path: key,
        key_id: 1,
    })
    .unwrap();
    let message = check_in(&install.pool, Some(&signer), "default", "d1", report, now)
        .await
        .unwrap()
        .expect("a set");
    open_sign1(&message).1
}

fn set(number: i64, flags: &[&str], full_report: bool) -> FlagSet {
    FlagSet {
        protocol: Protocol::V1,
        device_id: "d1".to_owned(),
        number: number as u64,
        flags: flags
            .iter()
            .map(|name| Flag {
                name: (*name).to_owned(),
                limits: Vec::new(),
                retry: None,
            })
            .collect(),
        disabled: Vec::new(),
        full_report,
    }
}

#[tokio::test]
async fn retiring_a_declared_flag_needs_force_which_turns_it_off_on_those_devices() {
    let install = Install::new().await;
    install.flag("radio").await;
    install.set_all("radio", "on").await;
    let report = full("d1", "1.0.0", &["radio"], &[]);
    assert_eq!(
        sent(&install, NOW, Some(&report)).await,
        encode(&set(NOW, &["radio"], false))
    );
    device(&install, "d2", "1.0.0", &["radio"], &[]).await;
    device(&install, "d3", "1.1.0", &["radio"], &[]).await;
    device(&install, "d4", "2.0.0", &["other"], &[]).await;

    let (status, answer) = move_to(&install, "radio", json!({"state": "retired"})).await;

    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        answer["error"],
        "3 devices still report declaring the flag \"radio\", on firmware 1.0.0 (2), \
         1.1.0 (1); retire it with force to turn it off on them"
    );
    assert_eq!(listed(&install, "radio").await["state"], "active");

    let (status, _) = move_to(
        &install,
        "radio",
        json!({"state": "retired", "force": true}),
    )
    .await;

    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        sent(&install, NOW + 1, None).await,
        encode(&set(NOW + 1, &[], false))
    );
    let shown = install.ok(Method::GET, "/v1/devices/d1", None).await;
    assert_eq!(shown["flags"][0]["resolution"], "retired");
    assert_eq!(
        details(&install.log("/v1/change-log").await, "set_state"),
        [
            json!({"flag": "radio", "state": "retired", "from": "active",
            "forced": true, "devices": 3})
        ]
    );
}

#[tokio::test]
async fn a_refused_retirement_names_every_firmware_version_that_declares_the_flag() {
    let install = Install::new().await;
    install.flag("radio").await;
    for patch in 10..31 {
        let version = format!("1.0.{patch}");
        device(&install, &format!("d{patch}"), &version, &["radio"], &[]).await;
    }
    // A record with no version.
    sqlx::query(
        "INSERT INTO devices (id, first_check_in, last_check_in, declared_flags)
         VALUES ('bare', 0, 0, '[[\"radio\", false]]')",
    )
    .execute(&install.pool)
    .await
    .unwrap();

    let (status, answer) = move_to(&install, "radio", json!({"state": "retired"})).await;

    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        answer["error"],
        "22 devices still report declaring the flag \"radio\", on firmware unknown (1), \
         1.0.10 (1), 1.0.11 (1), 1.0.12 (1), 1.0.13 (1), 1.0.14 (1), 1.0.15 (1), \
         1.0.16 (1), 1.0.17 (1), 1.0.18 (1), 1.0.19 (1), 1.0.20 (1), 1.0.21 (1), \
         1.0.22 (1), 1.0.23 (1), 1.0.24 (1), 1.0.25 (1), 1.0.26 (1), 1.0.27 (1), \
         1.0.28 (1), 1.0.29 (1), 1.0.30 (1); retire it with force to turn it off on them"
    );
}

#[tokio::test]
async fn a_flag_no_device_declares_retires_without_force() {
    let install = Install::new().await;
    install.flag("radio").await;
    device(&install, "d1", "1.0.0", &["other"], &[]).await;

    let (status, _) = move_to(
        &install,
        "radio",
        json!({"state": "retired", "force": true}),
    )
    .await;

    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        details(&install.log("/v1/change-log").await, "set_state"),
        [
            json!({"flag": "radio", "state": "retired", "from": "active",
            "forced": false, "devices": 0})
        ]
    );
}

#[tokio::test]
async fn no_decision_hook_is_asked_about_a_state_and_webhooks_are_told() {
    let install = Install::new().await;
    install.flag("radio").await;
    let service = MockServer::start().await;
    Mock::given(matchers::method("POST"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"allow": false, "reason": "freeze"})),
        )
        .mount(&service)
        .await;
    // The device's own off holds the flag off: removing it would be asked, were the flag
    // not retired.
    install.set_all("radio", "on").await;
    install
        .ok(
            Method::PUT,
            "/v1/flags/radio/settings/devices/d1",
            Some(json!({"value": "off"})),
        )
        .await;
    device(&install, "d1", "1.0.0", &[], &[]).await;
    install
        .ok(
            Method::POST,
            "/v1/decision-hooks",
            Some(json!({"url": service.uri(), "timeout_ms": 5000, "on_no_answer": "deny"})),
        )
        .await;
    let endpoint = install
        .ok(
            Method::POST,
            "/v1/webhooks",
            Some(json!({"url": "https://hooks.example/iof", "events": ["flag.state_set"]})),
        )
        .await;

    moved(&install, "radio", "deprecated").await;
    moved(&install, "radio", "retired").await;
    install.ok(Method::DELETE, "/v1/devices/d1", None).await;

    assert!(service.received_requests().await.unwrap().is_empty());
    let path = format!("/v1/webhooks/{}/deliveries", endpoint["id"]);
    let deliveries = install.ok(Method::GET, &path, None).await;
    let types: Vec<&Value> = deliveries["deliveries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|delivery| &delivery["type"])
        .collect();
    assert_eq!(types, ["flag.state_set", "flag.state_set"]);
}

/// The flags of the stale report as (name, criteria met).
async fn stale(install: &Install, query: &str) -> Vec<(String, Vec<String>)> {
    let path = format!("/v1/stale-flags{query}");
    let report = install.ok(Method::GET, &path, None).await;
    report["flags"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|flag| !flag["stale"].as_array().unwrap().is_empty())
        .map(|flag| {
            let met = serde_json::from_value(flag["stale"].clone()).unwrap();
            (flag["name"].as_str().unwrap().to_owned(), met)
        })
        .collect()
}

fn met(flags: &[(&str, &str)]) -> Vec<(String, Vec<String>)> {
    flags
        .iter()
        .map(|(name, met)| ((*name).to_owned(), vec![(*met).to_owned()]))
        .collect()
}

/// `everyone` is on for both devices that declare it, `half` for one of two, and `unused`
/// is declared by none. `everyone` is made default, `unused` deprecated, `gone` retired.
/// Ten days have passed since each move.
async fn aged() -> Install {
    let install = Install::new().await;
    for flag in ["everyone", "gone", "half", "unused"] {
        install.flag(flag).await;
    }
    moved(&install, "everyone", "made_default").await;
    moved(&install, "unused", "deprecated").await;
    moved(&install, "gone", "retired").await;
    let both = ["everyone", "half"];
    device(&install, "d1", "1.0.0", &both, &["everyone", "half"]).await;
    device(&install, "d2", "2.0.0-rc.1", &both, &["everyone"]).await;
    install.advance(10 * DAY);
    install
}

#[tokio::test]
async fn the_report_measures_each_flag_and_with_no_definition_none_is_stale() {
    let install = aged().await;

    let report = install.ok(Method::GET, "/v1/stale-flags", None).await;

    assert_eq!(
        report["flags"][0],
        json!({
            "name": "everyone", "state": "made_default", "state_since": NOW, "age_days": 10,
            "devices": 2, "declaring": 2, "on": 2, "on_percent": 100,
            "versions": [
                {"firmware_version": "1.0.0", "devices": 1},
                {"firmware_version": "2.0.0-rc.1", "devices": 1},
            ],
            "stale": [],
        })
    );
    assert_eq!(report["flags"][2]["on_percent"], 50);
    assert_eq!(report["flags"][3]["declaring"], 0);
    assert_eq!(report["flags"][3]["on_percent"], Value::Null);
    assert_eq!(stale(&install, "").await, met(&[]));
}

#[tokio::test]
async fn each_measure_marks_the_flags_that_meet_it() {
    let install = aged().await;

    // Age, state by state: ten days is stale at ten and not at eleven.
    assert_eq!(
        stale(&install, "?made_default_days=10").await,
        met(&[("everyone", "age")])
    );
    assert_eq!(stale(&install, "?made_default_days=11").await, met(&[]));
    assert_eq!(
        stale(&install, "?deprecated_days=1").await,
        met(&[("unused", "age")])
    );
    assert_eq!(
        stale(&install, "?retired_days=1").await,
        met(&[("gone", "age")])
    );
    assert_eq!(
        stale(&install, "?active_days=1").await,
        met(&[("half", "age")])
    );
    // The share of the devices declaring a flag that have it on. None declares `unused`.
    assert_eq!(
        stale(&install, "?on_at_least=100").await,
        met(&[("everyone", "on_at_least")])
    );
    assert_eq!(
        stale(&install, "?on_at_most=50").await,
        met(&[("half", "on_at_most")])
    );
    // The versions declaring it, in semantic version order with pre-releases.
    assert_eq!(
        stale(&install, "?not_declared_from=2.0.0").await,
        met(&[
            ("everyone", "not_declared_from"),
            ("half", "not_declared_from"),
            ("unused", "not_declared_from"),
        ])
    );
    assert_eq!(
        stale(&install, "?not_declared_from=2.0.0-rc.1").await,
        met(&[("unused", "not_declared_from")])
    );
    // A version that can't be compared may be a later one.
    device(&install, "d3", "nightly", &["half"], &[]).await;
    assert_eq!(
        stale(&install, "?not_declared_from=3.0.0").await,
        met(&[
            ("everyone", "not_declared_from"),
            ("unused", "not_declared_from"),
        ])
    );
}

#[tokio::test]
async fn a_caller_limited_to_groups_counts_only_its_groups_devices() {
    let install = aged().await;
    install
        .ok(Method::POST, "/v1/groups", Some(json!({"name": "beta"})))
        .await;
    install
        .ok(
            Method::PUT,
            "/v1/groups/beta/devices",
            Some(json!({"devices": ["d2"]})),
        )
        .await;
    let key = install
        .ok(
            Method::POST,
            "/v1/keys",
            Some(json!({"name": "beta", "kind": "operator", "role": "viewer",
                "groups": ["beta"]})),
        )
        .await;

    let (status, report) = install
        .call(
            key["key"].as_str().unwrap(),
            "default",
            Method::GET,
            "/v1/stale-flags",
            None,
        )
        .await;

    assert_eq!(status, StatusCode::OK);
    let half = &report["flags"][2];
    assert_eq!(
        (&half["devices"], &half["declaring"], &half["on"]),
        (&json!(1), &json!(1), &json!(0))
    );
    assert_eq!(
        half["versions"],
        json!([{"firmware_version": "2.0.0-rc.1", "devices": 1}])
    );
}

#[tokio::test]
async fn a_bad_definition_is_refused() {
    let install = Install::new().await;

    for query in [
        "on_at_least=101",
        "on_at_most=-1",
        "active_days=soon",
        "not_declared_from=2",
        "older_than=1",
    ] {
        let path = format!("/v1/stale-flags?{query}");
        install
            .refused(StatusCode::BAD_REQUEST, Method::GET, &path, None)
            .await;
    }
}
