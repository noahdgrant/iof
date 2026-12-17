//! Flag lifecycle states and the stale report (IOF-263 to IOF-267). See
//! `design/lifecycle.md`.

use std::os::unix::fs::PermissionsExt;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use wiremock::{Mock, MockServer, ResponseTemplate, matchers};

use iof_protocol::flag_set::{Flag, FlagSet, Limit, Protocol, Version, encode};
use iof_protocol::report::{Declared, FlagState, Full, Report, RevertReason, State};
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

/// A key with the role `role` in the default project, and the rest of `access`.
async fn key(install: &Install, name: &str, role: &str, access: Value) -> String {
    let mut body = access;
    body["name"] = json!(name);
    body["kind"] = json!("operator");
    body["role"] = json!(role);
    let created = install.ok(Method::POST, "/v1/keys", Some(body)).await;
    created["key"].as_str().unwrap().to_owned()
}

/// What the device `d1` gets of its first flag, and what decided it.
async fn resolved(install: &Install) -> (String, Value) {
    let shown = install.ok(Method::GET, "/v1/devices/d1", None).await;
    let flag = &shown["flags"][0];
    (
        flag["resolution"].as_str().unwrap().to_owned(),
        flag["level"].clone(),
    )
}

/// What `change` would do to `radio`.
async fn effect(install: &Install, change: Value) -> Value {
    let path = "/v1/flags/radio/preview";
    install.ok(Method::POST, path, Some(change)).await["effect"].clone()
}

#[tokio::test]
async fn a_flag_is_closed_either_way_and_reopened_to_its_settings() {
    let install = Install::new().await;
    install.flag("radio").await;
    install.set_all("radio", "off").await;
    device(&install, "d1", "1.0.0", &["radio"], &[]).await;
    let flag = listed(&install, "radio").await;
    assert_eq!(
        (&flag["state"], &flag["state_since"]),
        (&json!("active"), &json!(NOW))
    );

    for (state, resolution, level) in [
        ("kept", "on", json!("closed")),
        ("active", "off", json!("all_devices")),
        ("dropped", "dropped", Value::Null),
        ("active", "off", json!("all_devices")),
    ] {
        install.advance(1);
        moved(&install, "radio", state).await;
        let flag = listed(&install, "radio").await;
        assert_eq!(flag["state"], state);
        assert_eq!(flag["settings"]["all_devices"], "off");
        let got = resolved(&install).await;
        assert_eq!(got, (resolution.to_owned(), level), "{state}");
    }
    // Where it already is: nothing changes, so nothing is logged.
    install.advance(1);
    moved(&install, "radio", "active").await;
    assert_eq!(listed(&install, "radio").await["state_since"], NOW + 4);

    let entry = |state: &str, from: &str| json!({"flag": "radio", "state": state, "from": from, "devices": 1});
    assert_eq!(
        details(&install.log("/v1/change-log").await, "set_state"),
        [
            entry("kept", "active"),
            entry("active", "kept"),
            entry("dropped", "active"),
            entry("active", "dropped"),
        ]
    );
}

#[tokio::test]
async fn a_closed_flag_is_reopened_before_it_is_closed_the_other_way() {
    let install = Install::new().await;
    install.flag("radio").await;
    for (state, other) in [("kept", "dropped"), ("dropped", "kept")] {
        moved(&install, "radio", state).await;

        let (status, answer) = move_to(&install, "radio", json!({"state": other})).await;

        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(
            answer["error"],
            format!(
                "the flag \"radio\" is closed as {state}: reopen it before closing it as {other}"
            )
        );
        assert_eq!(listed(&install, "radio").await["state"], state);
        moved(&install, "radio", "active").await;
    }
}

#[tokio::test]
async fn a_closed_flag_takes_no_setting_and_only_one_closed_as_kept_is_disabled_or_retried() {
    let install = Install::new().await;
    install
        .ok(Method::POST, "/v1/groups", Some(json!({"name": "beta"})))
        .await;
    let kept = "the flag \"radio\" is closed as kept: it is on whatever its settings say, and \
                they can't be changed until it is reopened";
    let dropped = "the flag \"radio\" is closed as dropped: it is off on every device until it \
                   is reopened";
    let settings = [
        (Method::PUT, "settings/all", json!({"value": "on"})),
        (Method::PUT, "settings/all", json!({"value": "off"})),
        (Method::PUT, "settings/all", json!({"value": "50%"})),
        (Method::PUT, "settings/all", json!({"value": "unset"})),
        (Method::PUT, "settings/groups/beta", json!({"value": "off"})),
        (Method::PUT, "settings/devices/d1", json!({"value": "on"})),
    ];
    let overrides = [
        (Method::PUT, "disable", Value::Null),
        (Method::DELETE, "disable", Value::Null),
        (Method::POST, "retries", json!({})),
    ];
    install.flag("radio").await;
    install.set_all("radio", "25%").await;
    for (state, refusal) in [("kept", kept), ("dropped", dropped)] {
        moved(&install, "radio", state).await;
        let refused = settings
            .iter()
            .chain(overrides.iter().filter(|_| state == "dropped"));
        for (method, path, body) in refused {
            let path = format!("/v1/flags/radio/{path}");
            let body = (!body.is_null()).then(|| body.clone());
            let said = install
                .refused(StatusCode::CONFLICT, method.clone(), &path, body)
                .await;
            assert_eq!(said, refusal, "{path}");
        }
        // What does not decide who gets it while it is closed still changes.
        for (method, path, body) in overrides.iter().filter(|_| state == "kept") {
            let path = format!("/v1/flags/radio/{path}");
            let body = (!body.is_null()).then(|| body.clone());
            install.ok(method.clone(), &path, body).await;
        }
        let limits = json!({"firmware": [{"min": "2.0.0"}], "hardware": [state]});
        let path = "/v1/flags/radio/limits";
        install.ok(Method::PUT, path, Some(limits.clone())).await;
        assert_eq!(listed(&install, "radio").await["limits"], limits);
        let said = install
            .refused(
                StatusCode::CONFLICT,
                Method::POST,
                "/v1/flags",
                Some(json!({"name": "radio"})),
            )
            .await;
        assert_eq!(said, "a flag named \"radio\" already exists");
        moved(&install, "radio", "active").await;
        // Enabling it while it was closed as kept cleared no setting (IOF-71).
        assert_eq!(
            listed(&install, "radio").await["settings"]["all_devices"],
            "25%"
        );
    }
    let enabled = details(&install.log("/v1/change-log").await, "enable_flag");
    assert_eq!(
        enabled,
        [json!({"flag": "radio", "settings_kept": true, "settings_cleared": 0})]
    );
}

#[tokio::test]
async fn closing_needs_flags_close_and_what_can_turn_it_on_needs_flags_set_all_too() {
    let install = Install::new().await;
    install.flag("radio").await;
    install
        .ok(Method::POST, "/v1/groups", Some(json!({"name": "beta"})))
        .await;
    let (status, _) = move_to(&install, "radio", json!({"state": "retired"})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = move_to(
        &install,
        "radio",
        json!({"state": "dropped", "force": true}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = move_to(&install, "missing", json!({"state": "kept"})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    for (name, permissions) in [
        ("closer", json!(["flags.close"])),
        ("setter", json!(["flags.set-all", "flags.delete"])),
        ("both", json!(["flags.close", "flags.set-all"])),
    ] {
        let role = json!({"name": name, "permissions": permissions});
        install.ok(Method::POST, "/v1/roles", Some(role)).await;
    }
    let closer = key(&install, "closer", "closer", json!({})).await;
    let setter = key(&install, "setter", "setter", json!({})).await;
    let both = key(&install, "both", "both", json!({})).await;
    let limited = key(&install, "limited", "both", json!({"groups": ["beta"]})).await;
    let owner = key(&install, "owner", "both", json!({"own_flags": true})).await;
    let close = "this needs the permission flags.close, and the key \"setter\" has the role \
                 \"setter\"";
    let set_all = "this needs the permission flags.set-all, and the key \"closer\" has the role \
                   \"closer\"";
    let groups = "this needs a role not limited to groups, and the key \"limited\" is limited to \
                  \"beta\"";
    let owned = "this needs ownership of the flag \"radio\", and the key \"owner\" is limited to \
                 the flags it owns";
    let ask = async |token: &str, path: &str, method: Method, body: Value| {
        let path = format!("/v1/flags/radio/{path}");
        install
            .call(token, "default", method, &path, Some(body))
            .await
    };
    for (from, to, refused) in [
        ("active", "kept", true),
        ("active", "dropped", false),
        ("kept", "active", true),
        ("dropped", "active", true),
    ] {
        moved(&install, "radio", "active").await;
        moved(&install, "radio", from).await;
        let preview = match to {
            "active" => json!({"change": "reopen"}),
            outcome => json!({"change": "close", "outcome": outcome}),
        };
        for (path, method, body) in [
            ("preview", Method::POST, preview),
            ("state", Method::PUT, json!({"state": to})),
        ] {
            for (token, said) in [(&setter, close), (&limited, groups), (&owner, owned)] {
                let (status, answer) = ask(token, path, method.clone(), body.clone()).await;
                assert_eq!(status, StatusCode::FORBIDDEN, "{from} to {to}: {answer}");
                assert_eq!(answer["error"], said);
            }
            if refused {
                let (status, answer) = ask(&closer, path, method.clone(), body.clone()).await;
                assert_eq!(status, StatusCode::FORBIDDEN, "{from} to {to}");
                assert_eq!(answer["error"], set_all);
            }
        }
        assert_eq!(listed(&install, "radio").await["state"], from);
        let may = if refused { &both } else { &closer };
        let (status, answer) = ask(may, "state", Method::PUT, json!({"state": to})).await;
        assert!(status.is_success(), "{from} to {to}: {answer}");
        assert_eq!(listed(&install, "radio").await["state"], to);
    }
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
async fn a_set_lists_a_flag_closed_as_kept_on_and_leaves_out_one_closed_as_dropped() {
    let install = Install::new().await;
    install.flag("radio").await;
    let off = Some(json!({"value": "off"}));
    let path = "/v1/flags/radio/settings/devices/d1";
    install.ok(Method::PUT, path, off).await;
    let limits = json!({"firmware": [{"min": "1.0.0"}]});
    install
        .ok(Method::PUT, "/v1/flags/radio/limits", Some(limits))
        .await;
    let report = full("d1", "1.0.0", &["radio"], &[]);
    assert_eq!(
        sent(&install, NOW, Some(&report)).await,
        encode(&set(NOW, &[], false))
    );

    moved(&install, "radio", "kept").await;
    let mut kept = set(NOW + 1, &["radio"], false);
    kept.flags[0].limits = vec![Limit::Range {
        min: Version::parse("1.0.0"),
        max: None,
    }];
    assert_eq!(sent(&install, NOW + 1, None).await, encode(&kept));

    // Disabled, it is listed so; dropped, it is not listed, disabled or not.
    install
        .ok(Method::PUT, "/v1/flags/radio/disable", None)
        .await;
    let mut disabled = set(NOW + 2, &[], false);
    disabled.disabled = vec!["radio".to_owned()];
    assert_eq!(sent(&install, NOW + 2, None).await, encode(&disabled));
    moved(&install, "radio", "active").await;
    moved(&install, "radio", "dropped").await;
    assert_eq!(
        sent(&install, NOW + 3, None).await,
        encode(&set(NOW + 3, &[], false))
    );
    // Reopened, it is as disabled as it was.
    moved(&install, "radio", "active").await;
    assert_eq!(resolved(&install).await.0, "disabled");
}

/// Applies a first report of `id` that says `state` of `radio`, which its firmware has.
async fn reporting(install: &Install, id: &str, firmware: &str, state: FlagState) {
    let mut report = full(id, firmware, &["radio"], &["radio"]);
    let reverted = state == FlagState::Reverted;
    report.states[0].state = state;
    report.states[0].revert_reason = reverted.then_some(RevertReason::Reset);
    report.states[0].revert_number = reverted.then_some(1);
    let mut connection = install.pool.acquire().await.unwrap();
    reports::apply(&mut connection, "default", id, Some(&report), NOW)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_preview_counts_what_closing_reopening_and_deleting_do_to_devices_in_each_state() {
    let install = Install::new().await;
    install.flag("radio").await;
    install
        .ok(Method::POST, "/v1/groups", Some(json!({"name": "beta"})))
        .await;
    let devices = json!({"devices": ["trial", "confirmed", "reverted", "silent", "limited"]});
    install
        .ok(Method::PUT, "/v1/groups/beta/devices", Some(devices))
        .await;
    let on = Some(json!({"value": "on"}));
    install
        .ok(Method::PUT, "/v1/flags/radio/settings/groups/beta", on)
        .await;
    let limits = json!({"firmware": [{"min": "1.0.0"}]});
    install
        .ok(Method::PUT, "/v1/flags/radio/limits", Some(limits))
        .await;
    // On for the group, but for the one that reverted it and the one outside its limits.
    reporting(&install, "trial", "1.0.0", FlagState::OnTrial).await;
    reporting(&install, "confirmed", "1.0.0", FlagState::Confirmed).await;
    reporting(&install, "reverted", "1.0.0", FlagState::Reverted).await;
    device(&install, "silent", "1.1.0", &["radio"], &[]).await;
    device(&install, "limited", "0.9.0", &["radio"], &[]).await;
    // Off for these, of which the last does not have the flag.
    device(&install, "other", "1.1.0", &["radio"], &[]).await;
    device(&install, "newest", "2.0.0", &[], &[]).await;

    // What keeps the devices off that a move turns on, or turns off: `by`, of `devices`.
    let by = |by: &str, devices: u64| json!([{"by": by, "devices": devices}]);
    let none = || json!([]);
    let counts = |on: u64, off: u64, unreported: u64, now: Value, after: Value| {
        json!({
            "turns_on": on, "turns_off": off, "reverted": 1, "on_trial": 1,
            "not_yet_reported": unreported, "declaring": 6,
            "versions": [
                {"firmware_version": "0.9.0", "devices": 1},
                {"firmware_version": "1.0.0", "devices": 3},
                {"firmware_version": "1.1.0", "devices": 2},
            ],
            "kept_off_now": now, "kept_off_after": after,
        })
    };
    let keep = json!({"change": "close", "outcome": "kept"});
    let drop = json!({"change": "close", "outcome": "dropped"});
    let reopen = json!({"change": "reopen"});
    let delete = json!({"change": "delete", "force": true});
    let before = install.log("/v1/change-log").await.len();
    assert_eq!(
        effect(&install, keep.clone()).await,
        counts(1, 0, 1, by("no_setting", 1), none())
    );
    assert_eq!(
        effect(&install, drop.clone()).await,
        counts(0, 3, 1, none(), by("dropped", 3))
    );
    // A deleted flag is no flag.
    assert_eq!(
        effect(&install, delete.clone()).await,
        counts(0, 3, 1, none(), by("not_offered", 3))
    );
    assert_eq!(install.log("/v1/change-log").await.len(), before);

    moved(&install, "radio", "kept").await;
    assert_eq!(
        effect(&install, reopen.clone()).await,
        counts(0, 1, 2, none(), by("no_setting", 1))
    );
    assert_eq!(
        effect(&install, delete).await,
        counts(0, 4, 2, none(), by("not_offered", 4))
    );
    // Disabled, it is on for none, and nothing but enabling it turns it on.
    install
        .ok(Method::PUT, "/v1/flags/radio/disable", None)
        .await;
    assert_eq!(
        effect(&install, reopen.clone()).await,
        counts(0, 0, 0, none(), none())
    );
    install
        .ok(Method::DELETE, "/v1/flags/radio/disable", None)
        .await;
    moved(&install, "radio", "active").await;
    moved(&install, "radio", "dropped").await;
    assert_eq!(
        effect(&install, reopen).await,
        counts(3, 0, 0, by("dropped", 3), none())
    );
}

/// What `change` does to `flag`, as its preview answers.
async fn effect_on(install: &Install, flag: &str, change: Value) -> Value {
    let path = format!("/v1/flags/{flag}/preview");
    install.ok(Method::POST, &path, Some(change)).await["effect"].clone()
}

/// Makes the group `name` of `devices` and sets `radio` to `value` for it.
async fn grouped(install: &Install, name: &str, devices: &[&str], value: &str) {
    let group = json!({"name": name});
    install.ok(Method::POST, "/v1/groups", Some(group)).await;
    let path = format!("/v1/groups/{name}/devices");
    let devices = json!({"devices": devices});
    install.ok(Method::PUT, &path, Some(devices)).await;
    let path = format!("/v1/flags/radio/settings/groups/{name}");
    install
        .ok(Method::PUT, &path, Some(json!({"value": value})))
        .await;
}

/// IOF-266: of the devices a move turns on, what keeps each off now; of those it turns off,
/// what keeps each off after it. A device two groups set off is counted under each.
#[tokio::test]
async fn a_preview_says_what_keeps_each_device_it_turns_on_or_off_off() {
    let install = Install::new().await;
    install.flag("radio").await;
    let fleet = [
        "vip-1",
        "vip-2",
        "both",
        "protected-1",
        "slow-1",
        "own",
        "plain",
        "beta-1",
    ];
    for id in fleet {
        device(&install, id, "1.0.0", &["radio", "beam"], &[]).await;
    }
    grouped(
        &install,
        "vip-devices",
        &["vip-1", "vip-2", "both", "own"],
        "off",
    )
    .await;
    grouped(&install, "protected", &["both", "protected-1"], "off").await;
    grouped(&install, "slow", &["slow-1"], "0%").await;
    grouped(&install, "beta", &["beta-1"], "on").await;
    // The device's own setting decides before its group's.
    let path = "/v1/flags/radio/settings/devices/own";
    install
        .ok(Method::PUT, path, Some(json!({"value": "off"})))
        .await;

    let keep = json!({"change": "close", "outcome": "kept"});
    let mut kept_off = vec![
        json!({"by": "group", "group": "vip-devices", "setting": "off", "devices": 3}),
        json!({"by": "group", "group": "protected", "setting": "off", "devices": 2}),
        json!({"by": "device", "devices": 1}),
        json!({"by": "group", "group": "slow", "setting": "0%", "devices": 1}),
        json!({"by": "no_setting", "devices": 1}),
    ];
    let closing = effect(&install, keep.clone()).await;
    assert_eq!(closing["turns_on"], 7);
    assert_eq!(closing["kept_off_now"], json!(kept_off));
    assert_eq!(closing["kept_off_after"], json!([]));

    install.set_all("radio", "off").await;
    kept_off[4] = json!({"by": "all_devices", "devices": 1});
    assert_eq!(
        effect(&install, keep).await["kept_off_now"],
        json!(kept_off)
    );

    // Reopening says the same of the devices it turns off.
    moved(&install, "radio", "kept").await;
    let reopening = effect(&install, json!({"change": "reopen"})).await;
    assert_eq!(reopening["turns_off"], 7);
    assert_eq!(reopening["kept_off_now"], json!([]));
    assert_eq!(reopening["kept_off_after"], json!(kept_off));

    // A flag closed as dropped keeps every device off.
    moved(&install, "radio", "active").await;
    moved(&install, "radio", "dropped").await;
    let reopening = effect(&install, json!({"change": "reopen"})).await;
    assert_eq!(reopening["turns_on"], 1);
    assert_eq!(
        reopening["kept_off_now"],
        json!([{"by": "dropped", "devices": 1}])
    );

    // A field that must be known, and that a device has no value for, keeps it off before
    // its groups do.
    install.flag("beam").await;
    let field = json!({"on": "device", "name": "tier", "must_be_known": true});
    install.ok(Method::POST, "/v1/fields", Some(field)).await;
    let group = json!({"name": "tier-vip"});
    install.ok(Method::POST, "/v1/groups", Some(group)).await;
    let matching = json!({"match": {"tier": "vip"}});
    install
        .ok(Method::PUT, "/v1/groups/tier-vip/match", Some(matching))
        .await;
    for (group, value) in [("tier-vip", "off"), ("vip-devices", "off")] {
        let path = format!("/v1/flags/beam/settings/groups/{group}");
        install
            .ok(Method::PUT, &path, Some(json!({"value": value})))
            .await;
    }
    assert_eq!(
        effect_on(
            &install,
            "beam",
            json!({"change": "close", "outcome": "kept"})
        )
        .await["kept_off_now"],
        json!([{"by": "missing_field", "devices": 8}])
    );
}

/// IOF-71: it turns the flag on for every device, so it needs what that needs, and hooks are
/// asked.
#[tokio::test]
async fn enabling_a_flag_closed_as_kept_turns_it_on_again_with_its_settings() {
    let install = Install::new().await;
    install.flag("radio").await;
    install.set_all("radio", "25%").await;
    moved(&install, "radio", "kept").await;
    device(&install, "d1", "1.0.0", &["radio"], &[]).await;
    let path = "/v1/flags/radio/disable";
    install.ok(Method::PUT, path, None).await;
    assert_eq!(resolved(&install).await.0, "disabled");
    for (name, permissions) in [
        ("disabler", json!(["flags.disable"])),
        ("setter", json!(["flags.set-all"])),
    ] {
        let role = json!({"name": name, "permissions": permissions});
        install.ok(Method::POST, "/v1/roles", Some(role)).await;
    }
    let disabler = key(&install, "disabler", "disabler", json!({})).await;
    let setter = key(&install, "setter", "setter", json!({})).await;
    let preview = json!({"change": "enable"});
    for (caller, lacks) in [(&disabler, "flags.set-all"), (&setter, "flags.disable")] {
        for (method, path, body) in [
            (Method::DELETE, path, None),
            (
                Method::POST,
                "/v1/flags/radio/preview",
                Some(preview.clone()),
            ),
        ] {
            let (status, said) = install.call(caller, "default", method, path, body).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{said}");
            assert!(said["error"].as_str().unwrap().contains(lacks), "{said}");
        }
    }

    let service = deciding(false).await;
    let hook = json!({"url": service.uri(), "timeout_ms": 5000, "on_no_answer": "deny"});
    let made = install
        .ok(Method::POST, "/v1/decision-hooks", Some(hook))
        .await;
    install
        .refused(StatusCode::FORBIDDEN, Method::DELETE, path, None)
        .await;
    assert_eq!(asked(&service).await.len(), 1);
    assert_eq!(asked(&service).await[0].0, "flag.enabled");
    assert_eq!(resolved(&install).await.0, "disabled");

    let hook = format!("/v1/decision-hooks/{}", made["id"]);
    install.ok(Method::DELETE, &hook, None).await;
    install.ok(Method::DELETE, path, None).await;
    assert_eq!(resolved(&install).await, ("on".to_owned(), json!("closed")));
    assert_eq!(
        listed(&install, "radio").await["settings"]["all_devices"],
        "25%"
    );
    // It counts as on where its settings leave it off.
    device(&install, "d2", "1.0.0", &["radio"], &[]).await;
    device(&install, "d3", "1.0.0", &["radio"], &[]).await;
    let path_of_counts = "/v1/flags/radio/status";
    let counts = install.ok(Method::GET, path_of_counts, None).await;
    assert_eq!(counts["on_for"], 3);

    // Any other flag is enabled with flags.disable alone, and stays off.
    moved(&install, "radio", "active").await;
    install.ok(Method::PUT, path, None).await;
    let (status, said) = install
        .call(&disabler, "default", Method::DELETE, path, None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{said}");
    assert_eq!(resolved(&install).await.0, "off");
}

/// A service that answers every question with `allow`.
async fn deciding(allow: bool) -> MockServer {
    let service = MockServer::start().await;
    Mock::given(matchers::method("POST"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"allow": allow, "reason": "freeze"})),
        )
        .mount(&service)
        .await;
    service
}

/// What the service was asked, as (type, flag, state, the state before).
async fn asked(service: &MockServer) -> Vec<(String, Value)> {
    let requests = service.received_requests().await.unwrap();
    requests
        .iter()
        .map(|request| {
            let body: Value = serde_json::from_slice(&request.body).unwrap();
            let kind = body["type"].as_str().unwrap().to_owned();
            (kind, json!([body["data"]["from"], body["data"]["state"]]))
        })
        .collect()
}

#[tokio::test]
async fn hooks_decide_on_closing_as_kept_and_reopening_a_dropped_flag_and_on_no_other_move() {
    let install = Install::new().await;
    for flag in ["radio", "gone"] {
        install.flag(flag).await;
    }
    moved(&install, "gone", "dropped").await;
    let service = deciding(false).await;
    install
        .ok(
            Method::POST,
            "/v1/decision-hooks",
            Some(json!({"url": service.uri(), "timeout_ms": 5000, "on_no_answer": "deny"})),
        )
        .await;

    for (flag, to, from) in [("radio", "kept", "active"), ("gone", "active", "dropped")] {
        let (status, answer) = move_to(&install, flag, json!({"state": to})).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{flag}");
        let said = answer["error"].as_str().unwrap();
        assert!(said.contains("denied the change: freeze"), "{said}");
        assert_eq!(listed(&install, flag).await["state"], from);
    }
    moved(&install, "radio", "dropped").await;

    let question = |from: &str, to: &str| ("flag.state_set".to_owned(), json!([from, to]));
    let questions = [question("active", "kept"), question("dropped", "active")];
    assert_eq!(asked(&service).await, questions);
    let denied = details(&install.log("/v1/change-log").await, "deny_change");
    assert_eq!(denied.len(), 2);
    assert_eq!(
        denied[0]["change"],
        json!({"type": "flag.state_set", "state": "kept", "from": "active", "devices": 0})
    );

    // One closed as kept is reopened with every hook denying.
    install.flag("stays").await;
    sqlx::query("UPDATE flags SET state = 'kept' WHERE name = 'stays'")
        .execute(&install.pool)
        .await
        .unwrap();
    moved(&install, "stays", "active").await;
    assert_eq!(asked(&service).await.len(), 2);
}

#[tokio::test]
async fn a_hook_that_gives_no_answer_stops_a_flag_from_being_closed_as_kept() {
    let install = Install::new().await;
    install.flag("radio").await;
    let refusing = "http://127.0.0.1:1/";
    install
        .ok(
            Method::POST,
            "/v1/decision-hooks",
            Some(json!({"url": refusing, "timeout_ms": 500, "on_no_answer": "deny"})),
        )
        .await;

    let (status, answer) = move_to(&install, "radio", json!({"state": "kept"})).await;

    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    assert_eq!(listed(&install, "radio").await["state"], "active");
    moved(&install, "radio", "dropped").await;
}

#[tokio::test]
async fn webhooks_are_told_of_each_move_and_an_unused_setting_s_removal_is_not_asked_about() {
    let install = Install::new().await;
    install.flag("radio").await;
    // The device's own off holds the flag off: removing it would be asked, were the flag
    // not closed.
    install.set_all("radio", "on").await;
    let off = Some(json!({"value": "off"}));
    let path = "/v1/flags/radio/settings/devices/d1";
    install.ok(Method::PUT, path, off).await;
    device(&install, "d1", "1.0.0", &[], &[]).await;
    let endpoint = install
        .ok(
            Method::POST,
            "/v1/webhooks",
            Some(json!({"url": "https://hooks.example/iof", "events": ["flag.state_set"]})),
        )
        .await;
    for state in ["kept", "active", "dropped"] {
        moved(&install, "radio", state).await;
    }
    let service = deciding(false).await;
    install
        .ok(
            Method::POST,
            "/v1/decision-hooks",
            Some(json!({"url": service.uri(), "timeout_ms": 5000, "on_no_answer": "deny"})),
        )
        .await;
    install.ok(Method::DELETE, "/v1/devices/d1", None).await;

    assert_eq!(asked(&service).await, []);
    let path = format!("/v1/webhooks/{}/deliveries", endpoint["id"]);
    let deliveries = install.ok(Method::GET, &path, None).await;
    let types: Vec<&Value> = deliveries["deliveries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|delivery| &delivery["type"])
        .collect();
    assert_eq!(types, ["flag.state_set"; 3]);
}

// Deleting, for mistakes only: IOF-94.

/// Creates a flag named `name`, and expects to be told its name is never used again.
async fn never_again(install: &Install, name: &str) {
    let said = install
        .refused(
            StatusCode::CONFLICT,
            Method::POST,
            "/v1/flags",
            Some(json!({"name": name})),
        )
        .await;
    assert_eq!(
        said,
        format!(
            "the name \"{name}\" was a flag's that devices have declared, so it is never used \
             again in this project: a device that still has that firmware would get the new \
             flag's answer"
        )
    );
}

#[tokio::test]
async fn deleting_a_declared_flag_needs_force_and_its_name_is_never_used_again() {
    let install = Install::new().await;
    install.flag("radio").await;
    install.set_all("radio", "on").await;
    let report = full("d1", "1.0.0", &["radio"], &[]);
    sent(&install, NOW, Some(&report)).await;
    device(&install, "d2", "1.0.0", &["radio"], &[]).await;
    device(&install, "d3", "1.1.0", &["radio"], &[]).await;
    device(&install, "d4", "2.0.0", &["other"], &[]).await;
    // A record with no version.
    sqlx::query(
        "INSERT INTO devices (id, first_check_in, last_check_in, declared_flags)
         VALUES ('bare', 0, 0, '[[\"radio\", false]]')",
    )
    .execute(&install.pool)
    .await
    .unwrap();

    for path in ["/v1/flags/radio", "/v1/flags/radio?force=false"] {
        let said = install
            .refused(StatusCode::CONFLICT, Method::DELETE, path, None)
            .await;
        assert_eq!(
            said,
            "4 devices still report declaring the flag \"radio\", on firmware unknown (1), \
             1.0.0 (2), 1.1.0 (1); close the flag to finish with it, or delete it with force to \
             turn it off on them"
        );
    }
    assert_eq!(listed(&install, "radio").await["state"], "active");
    // Who may not read devices is told that some declare it, and no more of them.
    let role = json!({"name": "deleter", "permissions": ["flags.delete"]});
    install.ok(Method::POST, "/v1/roles", Some(role)).await;
    let deleter = key(&install, "deleter", "deleter", json!({})).await;
    let (status, said) = install
        .call(&deleter, "default", Method::DELETE, "/v1/flags/radio", None)
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        said["error"],
        "devices still report declaring the flag \"radio\"; close the flag to finish with it, or \
         delete it with force to turn it off on them"
    );

    let path = "/v1/flags/radio?force=true";
    install.ok(Method::DELETE, path, None).await;

    assert_eq!(
        sent(&install, NOW + 1, None).await,
        encode(&set(NOW + 1, &[], false))
    );
    assert_eq!(
        details(&install.log("/v1/change-log").await, "delete_flag"),
        [json!({"flag": "radio", "forced": true, "devices": 4})]
    );
    never_again(&install, "radio").await;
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
}

#[tokio::test]
async fn a_flag_no_device_ever_declared_frees_its_name() {
    let install = Install::new().await;
    install.flag("radio").await;
    device(&install, "d1", "1.0.0", &["other"], &[]).await;
    let previewed = install
        .ok(
            Method::POST,
            "/v1/flags/radio/preview",
            Some(json!({"change": "delete"})),
        )
        .await;
    assert_eq!(previewed["name_stays_taken"], false);

    // Force is taken where nothing needs it.
    let path = "/v1/flags/radio?force=true";
    install.ok(Method::DELETE, path, None).await;

    assert_eq!(
        details(&install.log("/v1/change-log").await, "delete_flag"),
        [json!({"flag": "radio", "forced": false, "devices": 0})]
    );
    install.flag("radio").await;
    assert_eq!(listed(&install, "radio").await["state"], "active");
}

/// The last report of each device leaves the flag out, so nothing is refused, and the name
/// stays taken: the devices may come back with the firmware they had.
#[tokio::test]
async fn a_name_stays_taken_whichever_way_a_device_once_declared_the_flag() {
    let install = Install::new().await;
    let newer = |flags: &[&str], sequence: u64| {
        let mut report = full("d1", "2.0.0", flags, &[]);
        report.sequence = sequence;
        report
    };
    let apply = async |report: &Report| {
        let mut connection = install.pool.acquire().await.unwrap();
        reports::apply(&mut connection, "default", "d1", Some(report), NOW)
            .await
            .unwrap();
    };
    // Before the flag was made, and in a report that arrives after a newer one.
    apply(&newer(&["early"], 5)).await;
    for flag in ["early", "late", "removed", "closed", "never"] {
        install.flag(flag).await;
    }
    apply(&newer(&["closed"], 6)).await;
    apply(&newer(&["late"], 3)).await;
    // By a device that is then removed.
    device(&install, "d2", "1.0.0", &["removed"], &[]).await;
    install.ok(Method::DELETE, "/v1/devices/d2", None).await;
    apply(&newer(&[], 7)).await;
    moved(&install, "closed", "kept").await;

    for flag in ["early", "late", "removed", "closed", "never"] {
        let previewed = install
            .ok(
                Method::POST,
                &format!("/v1/flags/{flag}/preview"),
                Some(json!({"change": "delete"})),
            )
            .await;
        assert_eq!(previewed["name_stays_taken"], flag != "never", "{flag}");
        let path = format!("/v1/flags/{flag}");
        install.ok(Method::DELETE, &path, None).await;
    }

    for flag in ["early", "late", "removed", "closed"] {
        never_again(&install, flag).await;
    }
    install.flag("never").await;
}

/// Two names with one identifier, as a set could not tell them apart.
#[tokio::test]
async fn a_deleted_flag_s_identifier_stays_taken() {
    use iof_protocol::flag_set::flag_id;
    let mut seen = std::collections::HashMap::new();
    let (first, second) = (0..)
        .find_map(|number| {
            let name = format!("f{number}");
            let other = seen.insert(flag_id(&name), name.clone())?;
            Some((other, name))
        })
        .unwrap();
    let install = Install::new().await;
    install.flag(&first).await;
    device(&install, "d1", "1.0.0", &[&first], &[]).await;
    let path = format!("/v1/flags/{first}?force=true");
    install.ok(Method::DELETE, &path, None).await;

    let said = install
        .refused(
            StatusCode::CONFLICT,
            Method::POST,
            "/v1/flags",
            Some(json!({"name": second})),
        )
        .await;

    assert!(said.contains("have one identifier"), "{said}");
}

/// A report and a deletion are each whole, whichever is first: either the deletion is
/// refused, or the report finds no flag. Forced, the name is taken either way.
#[tokio::test]
async fn a_report_that_arrives_as_the_flag_is_deleted_leaves_its_name_taken() {
    let install = Install::new().await;
    for round in 0..20 {
        let flag = format!("radio-{round}");
        let device_id = format!("d{round}");
        install.flag(&flag).await;
        device(&install, &device_id, "1.0.0", &[&flag], &[]).await;
        let mut gone = full(&device_id, "2.0.0", &[], &[]);
        gone.sequence = 2;
        let path = format!("/v1/flags/{flag}?force=true");
        let report = async {
            let mut connection = install.pool.acquire().await.unwrap();
            reports::apply(&mut connection, "default", &device_id, Some(&gone), NOW)
                .await
                .unwrap();
        };

        tokio::join!(report, install.ok(Method::DELETE, &path, None));

        never_again(&install, &flag).await;
    }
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
/// is declared by none. `unused` is closed as kept and `gone` as dropped.
/// Ten days have passed since each move.
async fn aged() -> Install {
    let install = Install::new().await;
    for flag in ["everyone", "gone", "half", "unused"] {
        install.flag(flag).await;
    }
    moved(&install, "unused", "kept").await;
    moved(&install, "gone", "dropped").await;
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
            "name": "everyone", "state": "active", "state_since": NOW, "age_days": 10,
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
    for (query, flags) in [
        (
            "?active_days=10",
            vec![("everyone", "age"), ("half", "age")],
        ),
        ("?active_days=11", vec![]),
        ("?kept_days=10", vec![("unused", "age")]),
        ("?kept_days=11", vec![]),
        ("?dropped_days=1", vec![("gone", "age")]),
    ] {
        assert_eq!(stale(&install, query).await, met(&flags), "{query}");
    }
    // The share of the devices declaring a flag that have it on. None declares `unused`.
    assert_eq!(
        stale(&install, "?on_at_least=100").await,
        met(&[("everyone", "on_at_least")])
    );
    assert_eq!(
        stale(&install, "?on_at_most=50").await,
        met(&[("half", "on_at_most")])
    );
    // The versions declaring it, in version order with pre-releases.
    assert_eq!(
        stale(&install, "?not_declared_from=2.0.0").await,
        met(&[
            ("everyone", "not_declared_from"),
            ("gone", "not_declared_from"),
            ("half", "not_declared_from"),
            ("unused", "not_declared_from"),
        ])
    );
    assert_eq!(
        stale(&install, "?not_declared_from=2.0.0-rc.1").await,
        met(&[
            ("gone", "not_declared_from"),
            ("unused", "not_declared_from"),
        ])
    );
    // A version that can't be compared may be a later one.
    device(&install, "d3", "nightly", &["half"], &[]).await;
    assert_eq!(
        stale(&install, "?not_declared_from=3.0.0").await,
        met(&[
            ("everyone", "not_declared_from"),
            ("gone", "not_declared_from"),
            ("unused", "not_declared_from"),
        ])
    );
    // A closed flag is judged by its age and by what declares it, not by who has it on.
    for outcome in ["kept", "dropped"] {
        moved(&install, "everyone", outcome).await;
        assert_eq!(stale(&install, "?on_at_least=100").await, met(&[]));
        assert_eq!(
            stale(&install, "?not_declared_from=2.0.0").await[0],
            met(&[("everyone", "not_declared_from")])[0]
        );
        moved(&install, "everyone", "active").await;
    }
    // Any number of dotted numbers, compared as numbers, a missing one counting as 0, then
    // pre-releases.
    device(&install, "d4", "38.30", &["everyone"], &[]).await;
    for (from, stale_everyone) in [
        ("38.4", false),
        ("38.30", false),
        ("38.30.0", false),
        // A pre-release comes before its release, which declares the flag.
        ("38.30-rc.1", false),
        ("38.30.0.1-rc.1", true),
        ("38.30.0.1", true),
        ("38.31", true),
    ] {
        let found = stale(&install, &format!("?not_declared_from={from}")).await;
        let everyone = found.iter().any(|(name, _)| name == "everyone");
        assert_eq!(everyone, stale_everyone, "{from}");
    }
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
        "not_declared_from=v2",
        "older_than=1",
    ] {
        let path = format!("/v1/stale-flags?{query}");
        install
            .refused(StatusCode::BAD_REQUEST, Method::GET, &path, None)
            .await;
    }
}
