//! Freezing a flag, so that no new device gets it while those that have it keep it
//! (IOF-269 to IOF-274). See `design/freezing.md`.

use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use std::time::Duration;

use axum::http::{Method, StatusCode};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Value, json};
use tokio::task::JoinSet;
use wiremock::{Mock, MockServer, ResponseTemplate, matchers};

use iof_protocol::flag_set::{Flag, FlagSet, Protocol, encode, envelope, listed_on, protected};
use iof_protocol::report::{
    Declared, FlagState, Full, Refusal, RefusalReason, Report, RevertReason, State,
};
use iof_server::config::SignerConfig;
use iof_server::sets::check_in;
use iof_server::signer::{Credential, ServiceSigner, Signer};

// The support is shared with the tests of plugins, which use all of it.
#[allow(dead_code)]
#[path = "support/plugins.rs"]
mod support;
use support::{Install, NOW, options};

const FREEZE: &str = "/v1/flags/radio/freeze";

/// A full report of `device` on `firmware`, which declares `radio` and says nothing of it.
fn report(device: &str, sequence: u64, firmware: &str) -> Report {
    Report {
        version: (1, 0),
        device_id: device.to_owned(),
        sequence,
        held_set: None,
        full: Some(Full {
            firmware_version: firmware.to_owned(),
            hardware_revision: "B".to_owned(),
            declared: vec![Declared {
                name: "radio".to_owned(),
                restart: false,
            }],
        }),
        states: Vec::new(),
        refusal: None,
        key_ids: Some(vec![1]),
        fields: None,
        take: None,
    }
}

/// The report of a device whose flag reads `state`.
fn reading(device: &str, sequence: u64, state: FlagState) -> Report {
    let reverted = state == FlagState::Reverted;
    let mut report = report(device, sequence, "1.0.0");
    report.states = vec![State {
        name: "radio".to_owned(),
        state,
        waiting_for_restart: false,
        revert_reason: reverted.then_some(RevertReason::Reset),
        revert_number: reverted.then_some(1),
        confirmed_by_condition: false,
    }];
    report
}

fn signer(install: &Install) -> Signer {
    let key = install.dir.path().join("signing.pem");
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
    Signer::open(&SignerConfig::File {
        path: key,
        key_id: 1,
    })
    .unwrap()
}

/// Checks `device` in, and gives whether the set it is offered, or holds when it is offered
/// none, has `radio` on.
async fn gets(install: &Install, device: &str, report: Option<&Report>) -> bool {
    install.advance(1);
    let now = install.now.load(std::sync::atomic::Ordering::SeqCst);
    let signer = signer(install);
    check_in(&install.pool, Some(&signer), "default", device, report, now)
        .await
        .unwrap();
    last_set_has_it(install, device).await
}

async fn last_set_has_it(install: &Install, device: &str) -> bool {
    let set: Vec<u8> = sqlx::query_scalar(
        "SELECT bytes FROM device_sets WHERE project = 'default' AND device_id = $1",
    )
    .bind(device)
    .fetch_one(&install.pool)
    .await
    .unwrap();
    listed_on(&set, "radio").unwrap().is_some()
}

/// `device` checks in for the first time, and gives whether it gets `radio`.
async fn joins(install: &Install, device: &str) -> bool {
    gets(install, device, Some(&report(device, 1, "1.0.0"))).await
}

/// A server whose flag `radio` is on for the devices named, by a setting of each.
async fn on_for(devices: &[&str]) -> Install {
    let install = Install::new().await;
    install.flag("radio").await;
    for device in devices {
        set_one(&install, device, "on").await;
        assert!(joins(&install, device).await);
    }
    install
}

async fn set_one(install: &Install, device: &str, value: &str) {
    let path = format!("/v1/flags/radio/settings/devices/{device}");
    let body = Some(json!({"value": value}));
    install.ok(Method::PUT, &path, body).await;
}

/// Freezes `radio`, which must stay on for `devices` devices.
async fn freeze(install: &Install, devices: u64) {
    let answer = install.ok(Method::PUT, FREEZE, None).await;
    assert_eq!(answer, json!({"devices": devices}));
}

async fn listed(install: &Install) -> Value {
    install.ok(Method::GET, "/v1/flags", None).await["flags"][0].clone()
}

/// What `device` gets of `radio`, and what decided it, as its page says it.
async fn shown(install: &Install, device: &str) -> Value {
    let path = format!("/v1/devices/{device}");
    let flag = install.ok(Method::GET, &path, None).await["flags"][0].clone();
    json!([flag["resolution"], flag["level"]])
}

/// The details of the entries of the change log with `action`, oldest first.
async fn logged(install: &Install, action: &str) -> Vec<Value> {
    let log = install.log("/v1/change-log").await;
    let entries = log.into_iter().filter(|(_, _, done, _)| done == action);
    entries.map(|(.., detail)| detail).collect()
}

async fn count(install: &Install, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&install.pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_frozen_flag_stays_on_its_devices_and_reaches_no_other_however_it_is_set() {
    let install = on_for(&["d1", "d2"]).await;
    install
        .ok(Method::POST, "/v1/groups", Some(json!({"name": "beta"})))
        .await;
    assert!(!joins(&install, "late").await);

    freeze(&install, 2).await;

    assert!(gets(&install, "d1", None).await);
    assert_eq!(shown(&install, "d1").await, json!(["on", "frozen"]));
    assert!(!gets(&install, "late", None).await);
    assert_eq!(shown(&install, "late").await, json!(["off", "frozen"]));
    // Not from a percentage, a group or a setting of its own.
    install.set_all("radio", "100%").await;
    assert!(!gets(&install, "late", None).await);
    let members = Some(json!({"devices": ["late", "joiner"]}));
    install
        .ok(Method::PUT, "/v1/groups/beta/devices", members)
        .await;
    let path = "/v1/flags/radio/settings/groups/beta";
    install
        .ok(Method::PUT, path, Some(json!({"value": "on"})))
        .await;
    set_one(&install, "late", "on").await;
    assert!(!gets(&install, "late", None).await);
    assert!(!joins(&install, "joiner").await);
    assert!(!joins(&install, "stranger").await);

    // It is stored: a server started again keeps to it.
    let again = install.restarted().await;
    assert!(gets(&again, "d2", None).await);
    assert!(!gets(&again, "late", None).await);
    let frozen = listed(&again).await["frozen"].clone();
    assert_eq!(frozen["by"], "root");
    assert!(frozen["at"].as_i64().unwrap() >= NOW);

    // Disabling it still takes it from every device (IOF-271).
    again.ok(Method::PUT, "/v1/flags/radio/disable", None).await;
    assert!(!gets(&again, "d1", None).await);
    assert!(!gets(&again, "d2", None).await);
    assert_eq!(shown(&again, "d1").await, json!(["disabled", null]));
}

#[tokio::test]
async fn the_set_the_server_last_made_decides_who_keeps_it_and_not_what_was_reported() {
    let install = on_for(&["silent", "turned-off", "refused"]).await;
    // It refused the set that has the flag on, which is still the last one made for it.
    let number: i64 =
        sqlx::query_scalar("SELECT number FROM device_sets WHERE device_id = 'refused'")
            .fetch_one(&install.pool)
            .await
            .unwrap();
    let mut refusing = report("refused", 2, "1.0.0");
    refusing.refusal = Some(Refusal {
        set: number as u64,
        reason: RefusalReason::TooLarge,
    });
    assert!(gets(&install, "refused", Some(&refusing)).await);
    // Sent the flag off since, and still reporting it on.
    let on = reading("turned-off", 2, FlagState::Confirmed);
    gets(&install, "turned-off", Some(&on)).await;
    set_one(&install, "turned-off", "off").await;
    assert!(!gets(&install, "turned-off", None).await);
    // On by its settings, and not sent that yet.
    assert!(!joins(&install, "waiting").await);
    set_one(&install, "waiting", "on").await;
    // Off by its settings, and not sent that yet: its last set still has it on.
    set_one(&install, "silent", "off").await;

    freeze(&install, 2).await;

    assert!(gets(&install, "silent", None).await);
    assert!(gets(&install, "refused", None).await);
    assert!(!gets(&install, "turned-off", None).await);
    assert!(!gets(&install, "waiting", None).await);
}

#[tokio::test]
async fn a_device_outside_the_limits_of_its_set_does_not_have_the_flag_on_to_keep() {
    let install = on_for(&["inside", "outside"]).await;
    let limits = json!({"firmware": [{"min": "1.0.0", "max": "1.9.0"}]});
    let path = "/v1/flags/radio/limits";
    install.ok(Method::PUT, path, Some(limits)).await;
    for device in ["inside", "outside"] {
        gets(&install, device, None).await;
    }
    // The set lists it with its limits, which the new firmware is out of.
    let updated = report("outside", 2, "2.0.0");
    gets(&install, "outside", Some(&updated)).await;

    freeze(&install, 1).await;

    install.ok(Method::PUT, path, Some(json!({}))).await;
    assert_eq!(shown(&install, "outside").await, json!(["off", "frozen"]));
    assert!(gets(&install, "inside", None).await);
    // A limit set while it is frozen still holds.
    let limits = json!({"hardware": ["C"]});
    install.ok(Method::PUT, path, Some(limits)).await;
    assert!(!gets(&install, "inside", None).await);
    install.ok(Method::PUT, path, Some(json!({}))).await;
    assert!(gets(&install, "inside", None).await);
}

/// An agent before [2, 1] matches a range only to a firmware version of three numbers, so
/// one on `1.2` runs the flag off though its set lists it with `1.0..2.0`: a freeze does not
/// keep it, and it stays off once its firmware is `1.2.1` (IOF-98, IOF-270).
#[tokio::test]
async fn an_older_agent_on_a_version_its_ranges_do_not_match_is_not_kept() {
    let install = Install::new().await;
    install.flag("radio").await;
    let limits = json!({"firmware": [{"min": "1.0", "max": "2.0"}]});
    install
        .ok(Method::PUT, "/v1/flags/radio/limits", Some(limits))
        .await;
    for (device, firmware) in [("three", "1.2.0"), ("two", "1.2")] {
        set_one(&install, device, "on").await;
        let report = Report {
            version: (2, 0),
            ..report(device, 1, firmware)
        };
        assert!(gets(&install, device, Some(&report)).await, "{device}");
    }

    freeze(&install, 1).await;

    let updated = Report {
        version: (2, 0),
        ..report("two", 2, "1.2.1")
    };
    assert!(!gets(&install, "two", Some(&updated)).await);
    assert_eq!(shown(&install, "two").await, json!(["off", "frozen"]));
    assert_eq!(shown(&install, "three").await, json!(["on", "frozen"]));
}

/// A device whose agent now reads [2, 1] keeps the set written for [2, 0] while its content
/// is the same, and matches its limits as a [2, 1] agent does: on `1.3`, within `1.0..2.0`,
/// it runs the flag, so a freeze keeps it (IOF-98, IOF-270).
#[tokio::test]
async fn a_device_whose_agent_reads_2_1_is_judged_as_it_and_not_by_its_set() {
    let install = Install::new().await;
    install.flag("radio").await;
    let limits = json!({"firmware": [{"min": "1.0", "max": "2.0"}]});
    install
        .ok(Method::PUT, "/v1/flags/radio/limits", Some(limits))
        .await;
    set_one(&install, "d", "on").await;
    let first = Report {
        version: (2, 0),
        ..report("d", 1, "1.2.0")
    };
    assert!(gets(&install, "d", Some(&first)).await);
    let set = |install: &Install| {
        let pool = install.pool.clone();
        async move {
            sqlx::query_scalar::<_, Vec<u8>>(
                "SELECT bytes FROM device_sets WHERE project = 'default' AND device_id = 'd'",
            )
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };
    let before = set(&install).await;
    let updated = Report {
        version: (2, 1),
        ..report("d", 2, "1.3")
    };
    assert!(gets(&install, "d", Some(&updated)).await);
    // The set written for [2, 0] is kept.
    assert_eq!(set(&install).await, before);
    assert_eq!(shown(&install, "d").await, json!(["on", "device"]));

    freeze(&install, 1).await;

    assert_eq!(shown(&install, "d").await, json!(["on", "frozen"]));
}

#[tokio::test]
async fn a_kept_device_that_reverts_the_flag_has_it_off_until_it_is_retried() {
    let install = on_for(&["d1", "never"]).await;
    set_one(&install, "never", "off").await;
    let off = reading("never", 2, FlagState::Reverted);
    assert!(!gets(&install, "never", Some(&off)).await);
    freeze(&install, 1).await;

    let reverted = reading("d1", 2, FlagState::Reverted);
    assert!(!gets(&install, "d1", Some(&reverted)).await);
    assert_eq!(shown(&install, "d1").await, json!(["reverted", null]));
    for device in ["d1", "never"] {
        let body = Some(json!({"device": device}));
        install
            .ok(Method::POST, "/v1/flags/radio/retries", body)
            .await;
    }

    assert!(gets(&install, "d1", None).await);
    // A retry gives it to no device the freeze leaves out.
    assert!(!gets(&install, "never", None).await);
}

#[tokio::test]
async fn a_removed_device_is_taken_out_and_is_a_new_one_when_it_comes_back() {
    let install = on_for(&["d1", "d2"]).await;
    freeze(&install, 2).await;

    install.ok(Method::DELETE, "/v1/devices/d1", None).await;

    let kept = install.ok(Method::GET, "/v1/devices?keeps=radio", None);
    let kept = kept.await["devices"].clone();
    let ids: Vec<&Value> = kept.as_array().unwrap().iter().map(|d| &d["id"]).collect();
    assert_eq!(ids, ["d2"]);
    assert_eq!(
        install.ok(Method::PUT, FREEZE, None).await,
        json!({"devices": 1})
    );
    set_one(&install, "d1", "on").await;
    assert!(!joins(&install, "d1").await);
}

#[tokio::test]
async fn settings_changed_while_it_is_frozen_take_effect_once_it_is_unfrozen() {
    let install = on_for(&["d1", "d2"]).await;
    assert!(!joins(&install, "d3").await);
    freeze(&install, 2).await;
    set_one(&install, "d1", "off").await;
    set_one(&install, "d3", "on").await;
    assert!(gets(&install, "d1", None).await);
    assert!(!gets(&install, "d3", None).await);

    install.ok(Method::DELETE, FREEZE, None).await;

    assert!(!gets(&install, "d1", None).await);
    assert!(gets(&install, "d2", None).await);
    assert!(gets(&install, "d3", None).await);
    assert_eq!(listed(&install).await["frozen"], Value::Null);
    assert_eq!(
        install
            .refused(StatusCode::CONFLICT, Method::DELETE, FREEZE, None)
            .await,
        "the flag \"radio\" is not frozen"
    );
    // Frozen again, it is kept by those that have it now.
    freeze(&install, 2).await;
    assert!(!gets(&install, "d1", None).await);
    assert!(gets(&install, "d3", None).await);
}

#[tokio::test]
async fn freezing_a_frozen_flag_changes_nothing_and_each_freeze_is_one_entry() {
    let install = on_for(&["d1"]).await;
    freeze(&install, 1).await;
    let since = listed(&install).await["frozen"].clone();
    install.advance(1000);
    set_one(&install, "d2", "on").await;
    joins(&install, "d2").await;

    freeze(&install, 1).await;

    assert_eq!(listed(&install).await["frozen"], since);
    let entry = json!({"flag": "radio", "devices": 1});
    assert_eq!(logged(&install, "freeze_flag").await, [entry]);
    install.ok(Method::DELETE, FREEZE, None).await;
    let entry = json!({"flag": "radio"});
    assert_eq!(logged(&install, "unfreeze_flag").await, [entry]);
}

#[tokio::test]
async fn one_of_several_freezes_at_once_takes_effect() {
    let install = Arc::new(on_for(&["d1", "d2"]).await);

    let mut freezes = JoinSet::new();
    for _ in 0..4 {
        let install = install.clone();
        freezes.spawn(async move { install.ok(Method::PUT, FREEZE, None).await });
    }

    assert_eq!(freezes.join_all().await, vec![json!({"devices": 2}); 4]);
    assert_eq!(logged(&install, "freeze_flag").await.len(), 1);
    cleared(&install, 2).await;
}

/// Waits until only the `rows` devices of a freeze in effect are left.
async fn cleared(install: &Install, rows: i64) {
    for _ in 0..500 {
        let loose = count(install, "SELECT count(*) FROM loose_freezes").await;
        if loose == 0 {
            let left = count(install, "SELECT count(*) FROM frozen_devices").await;
            assert_eq!(left, rows);
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("an ended freeze was not cleared");
}

#[tokio::test]
async fn a_disabled_flag_takes_no_freeze_and_a_frozen_one_is_enabled_as_the_server_is_set() {
    let install = on_for(&["d1"]).await;
    let disable = "/v1/flags/radio/disable";
    install.ok(Method::PUT, disable, None).await;
    assert_eq!(
        install
            .refused(StatusCode::CONFLICT, Method::PUT, FREEZE, None)
            .await,
        "the flag \"radio\" is disabled, so there is no device to keep it on: enable it before \
         you freeze it"
    );

    // As IoF comes, enabling clears the settings and the freeze with them, so the flag
    // stays off until it is set again (IOF-71).
    let install = on_for(&["d1"]).await;
    freeze(&install, 1).await;
    install.ok(Method::PUT, disable, None).await;
    // Still frozen, and freezing it again is no error.
    freeze(&install, 1).await;
    install.ok(Method::DELETE, disable, None).await;
    assert!(!gets(&install, "d1", None).await);
    assert_eq!(listed(&install).await["frozen"], Value::Null);
    let entry =
        json!({"flag": "radio", "settings_kept": false, "settings_cleared": 1, "unfrozen": true});
    assert_eq!(logged(&install, "enable_flag").await, [entry]);

    // Where enabling restores the settings, it restores the freeze.
    let install = Install::with(iof_server::plugins::Options {
        restore_on_enable: true,
        ..options(None)
    })
    .await;
    install.flag("radio").await;
    install.set_all("radio", "on").await;
    assert!(joins(&install, "d1").await);
    freeze(&install, 1).await;
    install.ok(Method::PUT, disable, None).await;
    assert!(!gets(&install, "d1", None).await);
    assert!(!joins(&install, "d2").await);
    install.ok(Method::DELETE, disable, None).await;
    assert!(gets(&install, "d1", None).await);
    assert!(!gets(&install, "d2", None).await);
    let entry = json!({"flag": "radio", "settings_kept": true, "settings_cleared": 0});
    assert_eq!(logged(&install, "enable_flag").await, [entry]);
}

#[tokio::test]
async fn closing_a_flag_ends_its_freeze_and_a_closed_one_takes_none() {
    for state in ["kept", "dropped"] {
        let install = on_for(&["d1"]).await;
        assert!(!joins(&install, "d2").await);
        freeze(&install, 1).await;
        let path = "/v1/flags/radio/state";
        let body = |state: &str| Some(json!({"state": state}));
        install.ok(Method::PUT, path, body(state)).await;

        assert_eq!(listed(&install).await["frozen"], Value::Null);
        assert_eq!(gets(&install, "d1", None).await, state == "kept");
        assert_eq!(gets(&install, "d2", None).await, state == "kept");
        let moved = &logged(&install, "set_state").await[0];
        assert_eq!(moved["unfrozen"], true);
        assert_eq!(
            install
                .refused(StatusCode::CONFLICT, Method::PUT, FREEZE, None)
                .await,
            format!(
                "the flag \"radio\" is closed as {state}, and a closed flag takes no freeze: \
                 reopen it first"
            )
        );
        cleared(&install, 0).await;
        // Reopened, it has its settings and no freeze.
        install.ok(Method::PUT, path, body("active")).await;
        assert!(gets(&install, "d1", None).await);
        assert!(!gets(&install, "d2", None).await);
        assert_eq!(logged(&install, "set_state").await[1].get("unfrozen"), None);
    }
}

#[tokio::test]
async fn a_deleted_flag_leaves_nothing_of_its_freeze() {
    let install = Install::new().await;
    install.flag("radio").await;
    freeze(&install, 0).await;
    install.ok(Method::DELETE, "/v1/flags/radio", None).await;
    install.flag("radio").await;
    assert_eq!(listed(&install).await["frozen"], Value::Null);
}

#[tokio::test]
async fn freezing_needs_what_disabling_does_and_unfreezing_what_setting_for_all_does() {
    let install = on_for(&["d1"]).await;
    install
        .ok(Method::POST, "/v1/groups", Some(json!({"name": "beta"})))
        .await;
    let both = json!(["flags.disable", "flags.set-all"]);
    for (name, permissions) in [
        ("disabler", json!(["flags.disable"])),
        ("setter", json!(["flags.set-all"])),
        ("both", both),
    ] {
        let role = json!({"name": name, "permissions": permissions});
        install.ok(Method::POST, "/v1/roles", Some(role)).await;
    }
    let mut keys = Vec::new();
    for (name, role, access) in [
        ("disabler", "disabler", json!({})),
        ("setter", "setter", json!({})),
        ("limited", "both", json!({"groups": ["beta"]})),
        ("owner", "both", json!({"own_flags": true})),
    ] {
        let mut body = access;
        body["name"] = json!(name);
        body["kind"] = json!("operator");
        body["role"] = json!(role);
        let key = install.ok(Method::POST, "/v1/keys", Some(body)).await;
        keys.push((name, key["key"].as_str().unwrap().to_owned()));
    }
    // Each with the one who may, and what each other is told.
    let lacks = |permission: &str, name: &str| {
        format!(
            "this needs the permission {permission}, and the key \"{name}\" has the role \"{name}\""
        )
    };
    for (method, change, may, others) in [
        (
            Method::PUT,
            "freeze",
            "disabler",
            ("setter", lacks("flags.disable", "setter")),
        ),
        (
            Method::DELETE,
            "unfreeze",
            "setter",
            ("disabler", lacks("flags.set-all", "disabler")),
        ),
    ] {
        let preview = Some(json!({"change": change}));
        let refusals = [
            others,
            (
                "limited",
                "this needs a role not limited to groups, and the key \"limited\" is limited to \
                 \"beta\""
                    .to_owned(),
            ),
            (
                "owner",
                "this needs ownership of the flag \"radio\", and the key \"owner\" is limited to \
                 the flags it owns"
                    .to_owned(),
            ),
        ];
        let token = |name: &str| &keys.iter().find(|(key, _)| *key == name).unwrap().1;
        let previews = "/v1/flags/radio/preview";
        for (name, said) in &refusals {
            for (method, path, body) in [
                (method.clone(), FREEZE, None),
                (Method::POST, previews, preview.clone()),
            ] {
                let (status, answer) = install
                    .call(token(name), "default", method, path, body)
                    .await;
                assert_eq!(status, StatusCode::FORBIDDEN, "{change} by {name}");
                assert_eq!(answer["error"], *said);
            }
        }
        for (method, path, body) in [(Method::POST, previews, preview), (method, FREEZE, None)] {
            let (status, answer) = install
                .call(token(may), "default", method, path, body)
                .await;
            assert!(status.is_success(), "{change} by {may}: {answer}");
            // Neither may read devices, so a preview counts none.
            assert_eq!(answer.get("keeps"), None, "{answer}");
        }
    }
}

/// A service that answers every question with `allow`.
async fn deciding(install: &Install, allow: bool) -> MockServer {
    let service = MockServer::start().await;
    let answer = json!({"allow": allow, "reason": "holiday"});
    Mock::given(matchers::method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(answer))
        .mount(&service)
        .await;
    let hook = json!({"url": service.uri(), "timeout_ms": 5000, "on_no_answer": "deny"});
    install
        .ok(Method::POST, "/v1/decision-hooks", Some(hook))
        .await;
    service
}

async fn asked(service: &MockServer) -> Vec<Value> {
    let requests = service.received_requests().await.unwrap();
    let bodies = requests.iter().map(|request| &request.body);
    bodies
        .map(|body| serde_json::from_slice(body).unwrap())
        .collect()
}

#[tokio::test]
async fn a_hook_is_never_asked_of_a_freeze_and_one_that_denies_leaves_the_flag_frozen() {
    let install = on_for(&["d1"]).await;
    let service = deciding(&install, false).await;

    freeze(&install, 1).await;
    assert_eq!(asked(&service).await.len(), 0);

    let said = install
        .refused(StatusCode::FORBIDDEN, Method::DELETE, FREEZE, None)
        .await;
    assert!(said.contains("denied the change: holiday"), "{said}");
    assert_ne!(listed(&install).await["frozen"], Value::Null);
    let asked_of = asked(&service).await;
    assert_eq!(asked_of.len(), 1);
    assert_eq!(asked_of[0]["type"], "flag.unfrozen");
    assert_eq!(asked_of[0]["data"]["flag"], "radio");
    assert_eq!(logged(&install, "unfreeze_flag").await.len(), 0);
    assert_eq!(logged(&install, "deny_change").await.len(), 1);
}

#[tokio::test]
async fn removing_a_device_whose_off_hides_an_on_is_not_asked_of_a_frozen_flag() {
    let install = on_for(&["d1"]).await;
    install.set_all("radio", "on").await;
    set_one(&install, "d1", "off").await;
    freeze(&install, 1).await;
    let service = deciding(&install, false).await;

    install.ok(Method::DELETE, "/v1/devices/d1", None).await;

    assert_eq!(asked(&service).await.len(), 0);
}

#[tokio::test]
async fn a_preview_counts_who_keeps_the_flag_and_who_gains_and_loses_it() {
    let install = on_for(&["d1", "d2"]).await;
    assert!(!joins(&install, "d3").await);
    // On by its settings without having been sent it: a freeze takes it back.
    set_one(&install, "d3", "on").await;
    let preview = async |change: &str| {
        let path = "/v1/flags/radio/preview";
        let body = Some(json!({"change": change}));
        let answer = install.ok(Method::POST, path, body).await;
        let effect = &answer["effect"];
        json!([answer["keeps"], effect["turns_on"], effect["turns_off"]])
    };
    assert_eq!(preview("freeze").await, json!([2, 0, 1]));
    freeze(&install, 2).await;
    assert_eq!(preview("freeze").await, json!([2, 0, 0]));
    set_one(&install, "d1", "off").await;
    set_one(&install, "d4", "on").await;
    joins(&install, "d4").await;
    assert_eq!(preview("unfreeze").await, json!([2, 2, 1]));
    // Closing it ends the freeze, so it counts from what the freeze gives.
    let body = Some(json!({"change": "close", "outcome": "kept"}));
    let path = "/v1/flags/radio/preview";
    let closing = install.ok(Method::POST, path, body).await;
    assert_eq!(closing["effect"]["turns_on"], 2);
    assert_eq!(closing.get("keeps"), None);
    // A preview changes nothing.
    assert_ne!(listed(&install).await["frozen"], Value::Null);
    install.ok(Method::DELETE, FREEZE, None).await;
    let path = "/v1/flags/radio/preview";
    let body = Some(json!({"change": "unfreeze"}));
    install
        .refused(StatusCode::CONFLICT, Method::POST, path, body)
        .await;
}

#[tokio::test]
async fn a_frozen_flag_is_counted_and_listed_as_what_it_is() {
    let install = on_for(&["d1", "d2"]).await;
    install.flag("other").await;
    joins(&install, "d3").await;
    freeze(&install, 2).await;
    install.set_all("radio", "on").await;

    let counts = install
        .ok(Method::GET, "/v1/flags/radio/status", None)
        .await;
    assert_eq!(counts["on_for"], 2);
    for (query, names) in [("frozen=true", ["radio"]), ("frozen=false", ["other"])] {
        let path = format!("/v1/flags?{query}");
        let flags = install.ok(Method::GET, &path, None).await;
        let flags = flags["flags"].as_array().unwrap();
        let listed: Vec<&Value> = flags.iter().map(|flag| &flag["name"]).collect();
        assert_eq!(listed, names);
    }
    // A flag that is not frozen keeps no device, and so is one that is not there.
    for flag in ["other", "missing"] {
        let path = format!("/v1/devices?keeps={flag}");
        let devices = install.ok(Method::GET, &path, None).await;
        assert_eq!(devices["devices"], json!([]));
    }
}

#[tokio::test]
async fn webhooks_are_told_of_a_freeze_and_of_its_end() {
    let install = on_for(&["d1"]).await;
    let events = json!(["flag.frozen", "flag.unfrozen"]);
    let body = json!({"url": "https://hooks.example/iof", "events": events});
    let endpoint = install.ok(Method::POST, "/v1/webhooks", Some(body)).await;
    freeze(&install, 1).await;
    install.ok(Method::DELETE, FREEZE, None).await;

    let path = format!("/v1/webhooks/{}/deliveries", endpoint["id"]);
    let deliveries = install.ok(Method::GET, &path, None).await;
    let deliveries = deliveries["deliveries"].as_array().unwrap();
    let mut types: Vec<&str> = deliveries
        .iter()
        .map(|delivery| delivery["type"].as_str().unwrap())
        .collect();
    types.sort_unstable();
    assert_eq!(types, ["flag.frozen", "flag.unfrozen"]);
}

/// A service that signs anything, and takes `delay` about it.
async fn slow_signer(delay: Duration) -> (MockServer, Signer) {
    let service = MockServer::start().await;
    let signature = json!({"signature": BASE64.encode([0xAB; 64])});
    Mock::given(matchers::path("/keys"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"keys": [{"id": 1}]})))
        .mount(&service)
        .await;
    Mock::given(matchers::path("/sign"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(signature)
                .set_delay(delay),
        )
        .mount(&service)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("credential");
    std::fs::write(&path, "secret").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let credential = Credential::read(&path).unwrap();
    let timeout = Duration::from_secs(60);
    let signer = ServiceSigner::new(&service.uri(), credential, timeout, Duration::ZERO).unwrap();
    (service, Signer::Service(signer))
}

#[tokio::test]
async fn a_set_being_signed_as_the_flag_is_frozen_is_decided_again() {
    let install = on_for(&["has-it"]).await;
    install.set_all("radio", "on").await;
    let (service, signer) = slow_signer(Duration::from_millis(1500)).await;
    let first = report("d1", 1, "1.0.0");
    let mut offered = false;
    let signing = async || {
        let requests = service.received_requests().await.unwrap();
        let signing = |request: &&wiremock::Request| request.url.path() == "/sign";
        requests.iter().filter(signing).count()
    };
    let checking = async {
        let pool = &install.pool;
        let now = NOW + 50;
        let set = check_in(pool, Some(&signer), "default", "d1", Some(&first), now)
            .await
            .unwrap()
            .unwrap();
        offered = listed_on(&set, "radio").unwrap().is_some();
    };
    let freezing = async {
        // The set that has the flag on is on its way to being signed.
        while signing().await == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        freeze(&install, 1).await;
    };
    tokio::join!(checking, freezing);

    assert!(!offered);
    assert!(!last_set_has_it(&install, "d1").await);
    assert_eq!(signing().await, 2);
    assert!(gets(&install, "has-it", None).await);
}

#[tokio::test]
async fn whoever_checks_in_while_a_flag_is_frozen_keeps_it_exactly_if_sent_it() {
    let install = Install::new().await;
    install.flag("radio").await;
    install.set_all("radio", "50%").await;
    let signer = Arc::new(signer(&install));
    let ids: Vec<String> = (0..60).map(|n| format!("d{n:02}")).collect();
    let check = |id: &String, sequence: u64| {
        let (id, pool, signer) = (id.clone(), install.pool.clone(), signer.clone());
        async move {
            let report = report(&id, sequence, "1.0.0");
            check_in(&pool, Some(&signer), "default", &id, Some(&report), NOW)
                .await
                .unwrap();
        }
    };
    for id in &ids[..30] {
        check(id, 1).await;
    }
    install.set_all("radio", "on").await;

    let mut checks = JoinSet::new();
    for id in &ids {
        checks.spawn(check(id, 2));
    }
    install.ok(Method::PUT, FREEZE, None).await;
    checks.join_all().await;

    let kept = kept(&install).await;
    let mut have = BTreeSet::new();
    for id in &ids {
        if last_set_has_it(&install, id).await {
            have.insert(id.clone());
        }
    }
    assert_eq!(have, kept);
    for id in &ids {
        check(id, 3).await;
        let has_it = last_set_has_it(&install, id).await;
        assert_eq!(has_it, kept.contains(id), "{id}");
    }
}

/// The devices the API says keep `radio`.
async fn kept(install: &Install) -> BTreeSet<String> {
    let path = "/v1/devices?keeps=radio&limit=100";
    let devices = install.ok(Method::GET, path, None).await;
    let devices = devices["devices"].as_array().unwrap().iter();
    devices
        .map(|device| device["id"].as_str().unwrap().to_owned())
        .collect()
}

/// Stores a set with `radio` on for each of the devices d00000 to one before `count`,
/// which the rows say have checked in.
async fn fleet(install: &Install, count: usize) {
    let mut transaction = install.pool.begin().await.unwrap();
    for chunk in (0..count).collect::<Vec<_>>().chunks(5_000) {
        let ids: Vec<String> = chunk.iter().map(|n| format!("d{n:05}")).collect();
        sqlx::query(
            "INSERT INTO devices (project, id, first_check_in, last_check_in, firmware_version,
                 hardware_revision, declared_flags)
             SELECT 'default', value, 1, 1, '1.0.0', 'B', '[[\"radio\",false]]' FROM json_each($1)",
        )
        .bind(json!(ids).to_string())
        .execute(&mut *transaction)
        .await
        .unwrap();
    }
    let set = FlagSet {
        protocol: Protocol::V1,
        device_id: "d".to_owned(),
        number: 1,
        flags: vec![Flag {
            name: "radio".to_owned(),
            limits: Vec::new(),
            retry: None,
        }],
        disabled: Vec::new(),
        full_report: false,
    };
    let bytes = envelope(&protected(1), &encode(&set), &[0; 64]);
    sqlx::query(
        "INSERT INTO device_sets (project, device_id, number, content_hash, bytes, key_id)
         SELECT project, id, 1, $1, $2, 1 FROM devices",
    )
    .bind(vec![0u8; 32])
    .bind(bytes)
    .execute(&mut *transaction)
    .await
    .unwrap();
    transaction.commit().await.unwrap();
}

#[tokio::test]
async fn a_fleet_larger_than_one_part_is_kept_whole_and_cleared_whole() {
    let install = Install::new().await;
    install.flag("radio").await;
    fleet(&install, 4_500).await;

    freeze(&install, 4_500).await;

    let counts = install
        .ok(Method::GET, "/v1/flags/radio/status", None)
        .await;
    assert_eq!(counts["on_for"], 4_500);
    install.ok(Method::DELETE, FREEZE, None).await;
    cleared(&install, 0).await;
}

/// Each reports firmware on the other side of the limits after its part of the fleet was
/// read, which makes no new set for it.
#[tokio::test]
async fn a_device_whose_firmware_changes_as_the_flag_is_frozen_is_judged_by_the_new_one() {
    let install = Install::new().await;
    install.flag("radio").await;
    fleet(&install, 20_000).await;
    let limits = json!({"firmware": [{"min": "1.0.0", "max": "1.9.0"}]});
    let path = "/v1/flags/radio/limits";
    install.ok(Method::PUT, path, Some(limits)).await;
    let mut numbers = Vec::new();
    let number = "SELECT CAST(sum(number) AS BIGINT) FROM device_sets WHERE device_id LIKE 'a%'";
    for (device, firmware) in [("a-leaves", "1.0.0"), ("a-joins", "2.0.0")] {
        set_one(&install, device, "on").await;
        gets(&install, device, Some(&report(device, 1, firmware))).await;
        numbers.push(count(&install, number).await);
    }
    let install = Arc::new(install);

    let freezing = {
        let install = install.clone();
        tokio::spawn(async move { install.ok(Method::PUT, FREEZE, None).await })
    };
    while count(&install, "SELECT count(*) FROM frozen_devices").await == 0 {
        tokio::task::yield_now().await;
    }
    for (device, firmware) in [("a-leaves", "2.0.0"), ("a-joins", "1.0.0")] {
        gets(&install, device, Some(&report(device, 2, firmware))).await;
    }
    let under_way = count(&install, "SELECT count(*) FROM loose_freezes").await;
    assert_eq!(under_way, 1, "the freeze was over before the reports");

    assert_eq!(freezing.await.unwrap(), json!({"devices": 20_001}));
    assert_eq!(count(&install, number).await, numbers[1], "a set was made");
    assert!(kept(&install).await.contains("a-joins"));
    let kept = "SELECT count(*) FROM frozen_devices WHERE device_id = 'a-leaves'";
    assert_eq!(count(&install, kept).await, 0);
    assert_eq!(
        count(&install, "SELECT count(*) FROM loose_devices").await,
        0
    );
}

/// Nothing more is noted for it, and what it wrote is cleared at once.
#[tokio::test]
async fn a_freeze_refused_once_its_devices_are_written_leaves_nothing() {
    let install = Install::new().await;
    install.flag("radio").await;
    fleet(&install, 20_000).await;
    let install = Arc::new(install);

    let freezing = {
        let install = install.clone();
        tokio::spawn(async move {
            install
                .refused(StatusCode::CONFLICT, Method::PUT, FREEZE, None)
                .await
        })
    };
    while count(&install, "SELECT count(*) FROM frozen_devices").await == 0 {
        tokio::task::yield_now().await;
    }
    gets(&install, "d00000", Some(&report("d00000", 1, "2.0.0"))).await;
    let noted = count(&install, "SELECT count(*) FROM loose_devices").await;
    assert_eq!(noted, 1, "the freeze was over before the report");
    let disable = "/v1/flags/radio/disable";
    install.ok(Method::PUT, disable, None).await;

    let said = freezing.await.unwrap();
    assert!(said.contains("is disabled"), "{said}");
    cleared(&install, 0).await;
    let noted = count(&install, "SELECT count(*) FROM loose_devices").await;
    assert_eq!(noted, 0);
}

/// The database knows nothing yet of the rows a large freeze has just written, as on
/// PostgreSQL before it has sampled them, and must still clear them in short turns: a
/// check-in kept waiting too long for the database is answered with an error.
#[tokio::test]
async fn check_ins_do_not_wait_while_a_large_freeze_is_cleared() {
    let install = on_for(&["d1"]).await;
    freeze(&install, 1).await;
    for sql in [
        "INSERT INTO devices (project, id, first_check_in, last_check_in)
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 60000)
         SELECT 'default', 'e' || i, 1, 1 FROM n",
        "INSERT INTO frozen_devices (project, flag, number, device_id)
         SELECT z.project, z.flag, z.number, d.id FROM frozen_flags z
         JOIN devices d ON d.project = z.project AND d.id <> 'd1'",
    ] {
        sqlx::query(sql).execute(&install.pool).await.unwrap();
    }

    install.ok(Method::DELETE, FREEZE, None).await;

    let mut longest = Duration::ZERO;
    loop {
        let asked = std::time::Instant::now();
        gets(&install, "d1", None).await;
        longest = longest.max(asked.elapsed());
        if count(&install, "SELECT count(*) FROM loose_freezes").await == 0 {
            break;
        }
    }
    assert_eq!(
        count(&install, "SELECT count(*) FROM frozen_devices").await,
        0
    );
    assert!(longest < Duration::from_secs(3), "waited {longest:?}");
}

/// PostgreSQL keeps the plan of a check-in's reads, made when no device was frozen, until it
/// knows better. Unsampled, the devices of a freeze would each be read at every check-in.
#[tokio::test]
async fn a_freeze_in_effect_is_known_to_the_planner() {
    let install = on_for(&["d1", "d2"]).await;
    if install.pool.acquire().await.unwrap().backend_name() == "SQLite" {
        return;
    }

    freeze(&install, 2).await;

    let sampled = "SELECT count(*) FROM pg_stats WHERE tablename = 'frozen_devices'";
    assert!(count(&install, sampled).await > 0);
}

#[tokio::test]
async fn devices_left_by_a_freeze_that_never_took_effect_are_cleared_by_a_later_one() {
    let install = on_for(&["d1"]).await;
    // As a server that stopped part way left it, with more devices than are cleared at a time.
    for sql in [
        "INSERT INTO loose_freezes VALUES (5, 'default', 'radio', 0)",
        "INSERT INTO frozen_devices VALUES ('default', 'radio', 5, 'd1')",
        "INSERT INTO devices (project, id, first_check_in, last_check_in)
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 4500)
         SELECT 'default', 'e' || i, 1, 1 FROM n",
        "INSERT INTO loose_devices (number, project, device_id)
         SELECT 5, project, id FROM devices",
    ] {
        sqlx::query(sql).execute(&install.pool).await.unwrap();
    }
    assert_eq!(listed(&install).await["frozen"], Value::Null);
    set_one(&install, "d1", "off").await;
    assert!(!gets(&install, "d1", None).await);

    freeze(&install, 0).await;

    cleared(&install, 0).await;
    let noted = count(&install, "SELECT count(*) FROM loose_devices").await;
    assert_eq!(noted, 0);
}

/// A file that says `flag` of `radio`.
fn with(mut flag: Value) -> Value {
    flag["name"] = json!("radio");
    json!({"version": 1, "flags": [flag]})
}

#[tokio::test]
async fn an_export_says_a_flag_is_frozen_and_an_import_freezes_it() {
    let install = on_for(&["d1"]).await;
    freeze(&install, 1).await;
    let exported = install.ok(Method::GET, "/v1/export", None).await;
    assert_eq!(exported["flags"][0]["frozen"], true, "{exported}");
    // Back into the project it came from, it changes nothing.
    let same = install.ok(Method::POST, "/v1/import", Some(exported.clone()));
    assert_eq!(same.await["changes"], json!([]));
    assert!(gets(&install, "d1", None).await);
    // In another, no device has had the flag, so none gets it.
    let (status, answer) = install
        .call(
            &install.root,
            "lab",
            Method::POST,
            "/v1/import",
            Some(exported),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let (_, flags) = install
        .call(&install.root, "lab", Method::GET, "/v1/flags", None)
        .await;
    assert_ne!(flags["flags"][0]["frozen"], Value::Null);

    // One already there stays on the devices that have it, whatever the file sets.
    let install = on_for(&["d1"]).await;
    assert!(!joins(&install, "d2").await);
    let file = with(json!({"frozen": true, "settings": {"all_devices": "on"}}));
    let answer = install.ok(Method::POST, "/v1/import", Some(file)).await;
    let actions: Vec<&Value> = answer["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|change| &change["action"])
        .collect();
    assert_eq!(actions, ["set_setting", "freeze_flag"]);
    assert!(gets(&install, "d1", None).await);
    assert!(!gets(&install, "d2", None).await);
    // A file that says nothing of the freeze leaves it, and warns of what waits for its end.
    let file = with(json!({"settings": {"all_devices": "50%"}}));
    let answer = install.ok(Method::POST, "/v1/import", Some(file)).await;
    let warned = answer["warnings"][0]["message"].as_str().unwrap();
    assert!(warned.contains("is frozen and stays frozen"), "{answer}");
    assert_ne!(listed(&install).await["frozen"], Value::Null);
    // One that closes the flag ends it.
    let file = with(json!({"state": "dropped"}));
    let answer = install.ok(Method::POST, "/v1/import", Some(file)).await;
    assert_eq!(answer["warnings"].as_array().unwrap().len(), 1, "{answer}");
    assert_eq!(listed(&install).await["frozen"], Value::Null);
}

#[tokio::test]
async fn an_import_is_refused_a_freeze_the_route_refuses() {
    let install = on_for(&["d1"]).await;
    let refused = async |flag: Value| {
        let file = Some(with(flag));
        install
            .refused(StatusCode::BAD_REQUEST, Method::POST, "/v1/import", file)
            .await
    };
    assert_eq!(
        refused(json!({"frozen": false})).await,
        "line 1: \"frozen\" is only true: an import unfreezes no flag, so leave it out"
    );
    let said = refused(json!({"frozen": true, "state": "kept"})).await;
    assert!(
        said.contains("closed as kept, and a closed flag takes no freeze"),
        "{said}"
    );
    install
        .ok(Method::PUT, "/v1/flags/radio/disable", None)
        .await;
    let said = refused(json!({"frozen": true})).await;
    assert!(said.contains("is disabled"), "{said}");
}
