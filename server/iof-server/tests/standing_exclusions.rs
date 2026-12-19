//! A project's standing exclusions: groups every flag of the project is off for, before a
//! freeze, a closing as kept and every setting (IOF-400). See "Standing exclusions" in
//! `design/server.md`.

use std::os::unix::fs::PermissionsExt;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use wiremock::{Mock, MockServer, ResponseTemplate, matchers};

use iof_protocol::flag_set::listed_on;
use iof_protocol::report::{Declared, Full, Report};
use iof_server::config::SignerConfig;
use iof_server::sets::check_in;
use iof_server::signer::Signer;

// The support is shared with the tests of plugins, which use all of it.
#[allow(dead_code)]
#[path = "support/plugins.rs"]
mod support;
use support::Install;

const EXCLUSIONS: &str = "/v1/standing-exclusions";
const REGULATED: &str = "/v1/standing-exclusions/regulated";

/// A full report of `device`, which declares `flags`.
fn report(device: &str, sequence: u64, flags: &[&str]) -> Report {
    Report {
        version: (1, 0),
        device_id: device.to_owned(),
        sequence,
        held_set: None,
        full: Some(Full {
            firmware_version: "1.0.0".to_owned(),
            hardware_revision: "B".to_owned(),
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
        take: None,
    }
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

/// `device` checks in, with a first report that declares `radio` and `beam` when `first`,
/// and gives whether its set has `flag` on.
async fn gets(install: &Install, device: &str, flag: &str, first: bool) -> bool {
    install.advance(1);
    let now = install.now.load(std::sync::atomic::Ordering::SeqCst);
    let report = first.then(|| report(device, 1, &["radio", "beam"]));
    check_in(
        &install.pool,
        Some(&signer(install)),
        "default",
        device,
        report.as_ref(),
        now,
    )
    .await
    .unwrap();
    let set: Vec<u8> = sqlx::query_scalar(
        "SELECT bytes FROM device_sets WHERE project = 'default' AND device_id = $1",
    )
    .bind(device)
    .fetch_one(&install.pool)
    .await
    .unwrap();
    listed_on(&set, flag).unwrap().is_some()
}

/// A server with the flag `radio` and the group `regulated`, which holds `d1`; `d1` and `d2`
/// have checked in declaring `radio` and `beam`.
async fn fleet() -> Install {
    let install = Install::new().await;
    install.flag("radio").await;
    install
        .ok(
            Method::POST,
            "/v1/groups",
            Some(json!({"name": "regulated"})),
        )
        .await;
    let members = json!({"devices": ["d1"]});
    install
        .ok(Method::PUT, "/v1/groups/regulated/devices", Some(members))
        .await;
    for device in ["d1", "d2"] {
        gets(&install, device, "radio", true).await;
    }
    install
}

async fn exclude(install: &Install) -> Value {
    let body = json!({"why": "never on devices of a regulated kind"});
    install.ok(Method::PUT, REGULATED, Some(body)).await
}

async fn set(install: &Install, path: &str, value: &str) {
    let path = format!("/v1/flags/radio/settings/{path}");
    install
        .ok(Method::PUT, &path, Some(json!({"value": value})))
        .await;
}

async fn close(install: &Install, state: &str) -> (StatusCode, Value) {
    let body = json!({"state": state});
    install
        .send(Method::PUT, "/v1/flags/radio/state", Some(body))
        .await
}

#[tokio::test]
async fn a_held_device_is_off_whatever_turns_the_flag_on_until_the_exclusion_is_removed() {
    let install = fleet().await;
    exclude(&install).await;
    install
        .ok(Method::POST, "/v1/groups", Some(json!({"name": "beta"})))
        .await;
    let members = json!({"devices": ["d1", "d2"]});
    install
        .ok(Method::PUT, "/v1/groups/beta/devices", Some(members))
        .await;

    // Each step that comes after it, one at a time.
    set(&install, "devices/d1", "on").await;
    assert!(
        !gets(&install, "d1", "radio", false).await,
        "its own setting"
    );
    install
        .ok(
            Method::PUT,
            "/v1/flags/radio/settings/devices/d1",
            Some(json!({"value": "unset"})),
        )
        .await;
    set(&install, "groups/beta", "on").await;
    assert!(!gets(&install, "d1", "radio", false).await, "a group on");
    assert!(gets(&install, "d2", "radio", false).await);
    set(&install, "groups/beta", "100%").await;
    assert!(
        !gets(&install, "d1", "radio", false).await,
        "a percentage of 100%"
    );
    set(&install, "groups/beta", "unset").await;
    set(&install, "all", "on").await;
    assert!(
        !gets(&install, "d1", "radio", false).await,
        "all devices on"
    );

    // A flag made after the exclusion is off on it too.
    install.flag("beam").await;
    let path = "/v1/flags/beam/settings/all";
    install
        .ok(Method::PUT, path, Some(json!({"value": "on"})))
        .await;
    assert!(!gets(&install, "d1", "beam", false).await, "a later flag");
    assert!(gets(&install, "d2", "beam", false).await);

    // What the device's own page says keeps it off.
    let shown = install.ok(Method::GET, "/v1/devices/d1", None).await;
    let radio = shown["flags"]
        .as_array()
        .unwrap()
        .iter()
        .find(|flag| flag["name"] == "radio")
        .unwrap()
        .clone();
    assert_eq!(radio["level"], "standing", "{radio}");
    assert_eq!(shown["standing_exclusion"], "regulated");

    install.ok(Method::DELETE, REGULATED, None).await;
    assert!(
        gets(&install, "d1", "radio", false).await,
        "once it is removed"
    );
}

#[tokio::test]
async fn a_freeze_that_keeps_a_device_does_not_keep_it_on_against_an_exclusion() {
    let install = fleet().await;
    set(&install, "all", "on").await;
    assert!(gets(&install, "d1", "radio", false).await);
    assert!(gets(&install, "d2", "radio", false).await);
    install
        .ok(Method::PUT, "/v1/flags/radio/freeze", None)
        .await;
    exclude(&install).await;
    assert!(!gets(&install, "d1", "radio", false).await);
    assert!(gets(&install, "d2", "radio", false).await);
}

#[tokio::test]
async fn exclusions_are_listed_logged_and_only_an_admin_adds_or_removes_one() {
    let install = fleet().await;
    let added = exclude(&install).await;
    assert_eq!(added["group"], "regulated");
    assert_eq!(added["why"], "never on devices of a regulated kind");
    let listed = install.ok(Method::GET, EXCLUSIONS, None).await;
    assert_eq!(
        listed["standing_exclusions"][0]["group"], "regulated",
        "{listed}"
    );

    let said = install
        .refused(
            StatusCode::BAD_REQUEST,
            Method::PUT,
            REGULATED,
            Some(json!({"why": " "})),
        )
        .await;
    assert!(said.contains("why"), "{said}");
    let said = install
        .refused(
            StatusCode::NOT_FOUND,
            Method::PUT,
            "/v1/standing-exclusions/nobody",
            Some(json!({"why": "x"})),
        )
        .await;
    assert!(said.contains("no group"), "{said}");

    let key = json!({"name": "ops", "kind": "operator", "role": "operator"});
    let key = install.ok(Method::POST, "/v1/keys", Some(key)).await;
    let key = key["key"].as_str().unwrap();
    let body = Some(json!({"why": "x"}));
    for (method, body) in [(Method::PUT, body), (Method::DELETE, None)] {
        let (status, answer) = install
            .call(key, "default", method.clone(), REGULATED, body)
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method}: {answer}");
        assert!(
            answer["error"]
                .as_str()
                .unwrap()
                .contains("standing-exclusions.manage"),
            "{answer}"
        );
    }
    let (status, _) = install
        .call(key, "default", Method::GET, EXCLUSIONS, None)
        .await;
    assert_eq!(status, StatusCode::OK);

    install.ok(Method::DELETE, REGULATED, None).await;
    let log = install.log("/v1/change-log").await;
    let actions: Vec<&str> = log
        .iter()
        .map(|(_, _, action, _)| action.as_str())
        .collect();
    assert!(actions.contains(&"add_standing_exclusion"), "{actions:?}");
    assert!(
        actions.contains(&"remove_standing_exclusion"),
        "{actions:?}"
    );
    install
        .refused(StatusCode::NOT_FOUND, Method::DELETE, REGULATED, None)
        .await;
}

#[tokio::test]
async fn the_list_counts_the_devices_each_holds_and_the_open_flags_it_keeps_from_closing_as_kept() {
    let install = fleet().await;
    install.flag("other").await;
    exclude(&install).await;
    // `beam` is declared but is no flag of the project, and `other` is declared by no device
    // of the group, so only `radio` is kept from closing as kept.
    let listed = install.ok(Method::GET, EXCLUSIONS, None).await;
    assert_eq!(listed["devices"], 1, "{listed}");
    let regulated = &listed["standing_exclusions"][0];
    assert_eq!(regulated["devices"], 1, "{listed}");
    assert_eq!(regulated["keeps_open"], 1, "{listed}");
    let (status, answer) = close(&install, "kept").await;
    assert_eq!(status, StatusCode::CONFLICT, "{answer}");

    // A closed flag is not kept open.
    close(&install, "dropped").await;
    let listed = install.ok(Method::GET, EXCLUSIONS, None).await;
    assert_eq!(listed["standing_exclusions"][0]["keeps_open"], 0);

    // A device two exclusions hold counts once in all.
    let body = json!({"name": "loaners"});
    install.ok(Method::POST, "/v1/groups", Some(body)).await;
    let members = json!({"devices": ["d1", "d2"]});
    let path = "/v1/groups/loaners/devices";
    install.ok(Method::PUT, path, Some(members)).await;
    let body = json!({"why": "units out on loan stay as shipped"});
    let path = "/v1/standing-exclusions/loaners";
    install.ok(Method::PUT, path, Some(body)).await;
    let listed = install.ok(Method::GET, EXCLUSIONS, None).await;
    assert_eq!(listed["devices"], 2, "{listed}");
    assert_eq!(listed["standing_exclusions"][0]["devices"], 2, "{listed}");

    // Counting devices needs `devices.read`, so a role without it gets the exclusions alone.
    let role = json!({"name": "setter", "permissions": ["flags.set"]});
    install.ok(Method::POST, "/v1/roles", Some(role)).await;
    let key = json!({"name": "ci", "kind": "operator", "role": "setter"});
    let key = install.ok(Method::POST, "/v1/keys", Some(key)).await;
    let key = key["key"].as_str().unwrap();
    let (status, listed) = install
        .call(key, "default", Method::GET, EXCLUSIONS, None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(listed.get("devices").is_none(), "{listed}");
    let first = &listed["standing_exclusions"][0];
    assert_eq!(first["group"], "loaners");
    assert!(first.get("devices").is_none() && first.get("keeps_open").is_none());
}

#[tokio::test]
async fn closing_as_kept_is_refused_while_an_exclusion_holds_a_device_that_declares_it() {
    let install = fleet().await;
    exclude(&install).await;

    let (status, answer) = close(&install, "kept").await;
    assert_eq!(status, StatusCode::CONFLICT, "{answer}");
    let said = answer["error"].as_str().unwrap();
    assert!(
        said.contains("\"regulated\"") && said.contains("1 device"),
        "{said}"
    );
    let path = "/v1/flags/radio/preview";
    let body = json!({"change": "close", "outcome": "kept"});
    let (status, _) = install.send(Method::POST, path, Some(body)).await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Dropped is allowed, and so is kept for a flag no held device declares.
    install.flag("other").await;
    let body = json!({"state": "kept"});
    install
        .ok(Method::PUT, "/v1/flags/other/state", Some(body))
        .await;
    let (status, answer) = close(&install, "dropped").await;
    assert!(status.is_success(), "{answer}");
    close(&install, "active").await;

    install.ok(Method::DELETE, REGULATED, None).await;
    let (status, answer) = close(&install, "kept").await;
    assert!(status.is_success(), "{answer}");
}

#[tokio::test]
async fn a_group_that_is_a_standing_exclusion_cannot_be_removed() {
    let install = fleet().await;
    exclude(&install).await;
    let said = install
        .refused(
            StatusCode::CONFLICT,
            Method::DELETE,
            "/v1/groups/regulated",
            None,
        )
        .await;
    assert!(said.contains("standing exclusion"), "{said}");
    install.ok(Method::DELETE, REGULATED, None).await;
    install
        .ok(Method::DELETE, "/v1/groups/regulated", None)
        .await;
}

/// The reasons a preview's effect lists, as (by, group).
fn reasons(effect: &Value, key: &str) -> Vec<(String, String)> {
    effect[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|why| {
            let text = |key: &str| why[key].as_str().unwrap_or_default().to_owned();
            (text("by"), text("group"))
        })
        .collect()
}

#[tokio::test]
async fn previews_status_and_closing_counts_say_what_an_exclusion_keeps_off() {
    let install = fleet().await;
    set(&install, "all", "on").await;
    exclude(&install).await;

    let status = install
        .ok(Method::GET, "/v1/flags/radio/status", None)
        .await;
    assert_eq!(status["on_for"], 1, "{status}");
    assert_eq!(
        status["standing"],
        json!([{"by": "standing", "group": "regulated", "devices": 1}])
    );

    // Unsetting all devices turns it off for d2 only.
    let path = "/v1/flags/radio/preview";
    let body = json!({"change": "set", "value": "unset"});
    let preview = install.ok(Method::POST, path, Some(body)).await;
    assert_eq!(preview["effect"]["turns_off"], 1, "{preview}");

    // Its own setting on turns nothing on.
    let body = json!({"change": "set", "value": "on", "device": "d1"});
    let preview = install.ok(Method::POST, path, Some(body)).await;
    assert_eq!(preview["effect"]["turns_on"], 0, "{preview}");

    // Removing the exclusion is the one change that turns it on for d1.
    let body = json!({"change": "remove"});
    let preview = install
        .ok(Method::POST, &format!("{REGULATED}/preview"), Some(body))
        .await;
    assert_eq!(preview["group"], "regulated");
    assert_eq!(preview["devices"], 1);
    let radio = &preview["flags"][0];
    assert_eq!(radio["flag"], "radio", "{preview}");
    assert_eq!(radio["effect"]["turns_on"], 1);
    assert_eq!(
        reasons(&radio["effect"], "kept_off_now"),
        [("standing".to_owned(), "regulated".to_owned())]
    );
}

#[tokio::test]
async fn adding_is_previewed_changes_nothing_until_made_and_asks_no_hook() {
    let install = fleet().await;
    set(&install, "all", "on").await;
    install.flag("beam").await;
    install
        .ok(
            Method::PUT,
            "/v1/flags/beam/state",
            Some(json!({"state": "kept"})),
        )
        .await;
    let service = deciding(&install, false).await;

    let body = json!({"change": "add"});
    let preview = install
        .ok(Method::POST, &format!("{REGULATED}/preview"), Some(body))
        .await;
    assert_eq!(preview["devices"], 1, "{preview}");
    let flags: Vec<(String, u64)> = preview["flags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|of| {
            let flag = of["flag"].as_str().unwrap().to_owned();
            (flag, of["effect"]["turns_off"].as_u64().unwrap())
        })
        .collect();
    assert_eq!(flags, [("beam".to_owned(), 1), ("radio".to_owned(), 1)]);
    assert_eq!(
        reasons(&preview["flags"][1]["effect"], "kept_off_after"),
        [("standing".to_owned(), "regulated".to_owned())]
    );
    assert_eq!(preview["closed_as_kept"]["flags"], json!(["beam"]));
    let note = preview["closed_as_kept"]["note"].as_str().unwrap();
    assert!(
        note.contains("firmware still has the flag's check"),
        "{note}"
    );

    // The preview changed nothing.
    let listed = install.ok(Method::GET, EXCLUSIONS, None).await;
    assert_eq!(listed["standing_exclusions"], json!([]));
    assert!(gets(&install, "d1", "radio", false).await);

    // A hook that would refuse is never asked.
    exclude(&install).await;
    assert_eq!(asked(&service).await.len(), 0);
    assert!(!gets(&install, "d1", "radio", false).await);
}

/// A service that answers every question with `allow`.
async fn deciding(install: &Install, allow: bool) -> MockServer {
    let service = MockServer::start().await;
    let answer = json!({"allow": allow, "reason": "audit"});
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
async fn removing_is_asked_of_the_hooks_flag_by_flag_and_a_denial_keeps_it() {
    let install = fleet().await;
    set(&install, "all", "on").await;
    exclude(&install).await;
    let service = deciding(&install, false).await;

    let said = install
        .refused(StatusCode::FORBIDDEN, Method::DELETE, REGULATED, None)
        .await;
    assert!(said.contains("denied the change: audit"), "{said}");
    let questions = asked(&service).await;
    assert_eq!(questions.len(), 1, "{questions:?}");
    assert_eq!(questions[0]["type"], "standing_exclusion.removed");
    let data = &questions[0]["data"];
    assert_eq!(data["flag"], "radio");
    assert_eq!(data["group"], "regulated");
    assert_eq!(data["turns_on"], 1);
    let listed = install.ok(Method::GET, EXCLUSIONS, None).await;
    assert_eq!(listed["standing_exclusions"][0]["group"], "regulated");
    assert!(!gets(&install, "d1", "radio", false).await);

    service.reset().await;
    let answer = json!({"allow": true});
    Mock::given(matchers::method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(answer))
        .mount(&service)
        .await;
    install.ok(Method::DELETE, REGULATED, None).await;
    assert!(gets(&install, "d1", "radio", false).await);
}

#[tokio::test]
async fn an_export_carries_the_exclusions_into_a_fresh_project_that_resolves_the_same() {
    let install = fleet().await;
    set(&install, "all", "on").await;
    exclude(&install).await;
    let exported = install.ok(Method::GET, "/v1/export", None).await;
    assert_eq!(
        exported["standing_exclusions"],
        json!([{"group": "regulated", "why": "never on devices of a regulated kind"}])
    );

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
    assert_eq!(
        answer["summary"]["standing_exclusions"]["created"], 1,
        "{answer}"
    );
    let (_, listed) = install
        .call(&install.root, "lab", Method::GET, EXCLUSIONS, None)
        .await;
    assert_eq!(listed["standing_exclusions"][0]["group"], "regulated");
    assert_eq!(
        listed["standing_exclusions"][0]["why"],
        "never on devices of a regulated kind"
    );

    for (device, on) in [("d1", false), ("d2", true)] {
        install.advance(1);
        let now = install.now.load(std::sync::atomic::Ordering::SeqCst);
        let report = report(device, 1, &["radio"]);
        let signer = signer(&install);
        check_in(
            &install.pool,
            Some(&signer),
            "lab",
            device,
            Some(&report),
            now,
        )
        .await
        .unwrap();
        let set: Vec<u8> = sqlx::query_scalar(
            "SELECT bytes FROM device_sets WHERE project = 'lab' AND device_id = $1",
        )
        .bind(device)
        .fetch_one(&install.pool)
        .await
        .unwrap();
        assert_eq!(listed_on(&set, "radio").unwrap().is_some(), on, "{device}");
    }
}

#[tokio::test]
async fn an_import_that_adds_an_exclusion_counts_what_it_turns_off_and_refuses_an_unknown_group() {
    let install = fleet().await;
    set(&install, "all", "on").await;
    let file = json!({
        "version": 1,
        "standing_exclusions": [{"group": "regulated", "why": "never on devices of a regulated kind"}],
    });
    let counts = install
        .ok(
            Method::POST,
            "/v1/import/preview/counts",
            Some(file.clone()),
        )
        .await;
    let radio = &counts["flags"][0];
    assert_eq!(radio["flag"], "radio", "{counts}");
    assert_eq!(radio["effect"]["turns_off"], 1);
    assert_eq!(
        reasons(&radio["effect"], "kept_off_after"),
        [("standing".to_owned(), "regulated".to_owned())]
    );
    let preview = install
        .ok(Method::POST, "/v1/import/preview", Some(file.clone()))
        .await;
    assert_eq!(
        preview["summary"]["standing_exclusions"]["created"], 1,
        "{preview}"
    );
    install.ok(Method::POST, "/v1/import", Some(file)).await;
    assert!(!gets(&install, "d1", "radio", false).await);

    // Closing as kept in a file is refused as the route refuses it.
    let file = json!({"version": 1, "flags": [{"name": "radio", "state": "kept"}]});
    let said = install
        .refused(
            StatusCode::BAD_REQUEST,
            Method::POST,
            "/v1/import",
            Some(file),
        )
        .await;
    assert!(said.contains("standing exclusion \"regulated\""), "{said}");

    let file = json!({
        "version": 1,
        "standing_exclusions": [{"group": "nobody", "why": "x"}],
    });
    let (status, answer) = install.send(Method::POST, "/v1/import", Some(file)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
    assert!(
        answer["error"]
            .as_str()
            .unwrap()
            .contains("no group is named \"nobody\"")
    );
}

/// The key of an operator, who manages groups and not standing exclusions.
async fn operator(install: &Install) -> String {
    let key = json!({"name": "ops", "kind": "operator", "role": "operator"});
    let key = install.ok(Method::POST, "/v1/keys", Some(key)).await;
    key["key"].as_str().unwrap().to_owned()
}

/// Sends as `key` and gives the status and the error, if any.
async fn as_key(
    install: &Install,
    key: &str,
    method: Method,
    path: &str,
    body: Value,
) -> (StatusCode, String) {
    let (status, answer) = install.call(key, "default", method, path, Some(body)).await;
    let error = answer["error"].as_str().unwrap_or_default().to_owned();
    (status, error)
}

/// Each question `service` was asked, of a device leaving an exclusion's group, with the
/// change that let it out and the devices it turns the flag on for.
async fn left(service: &MockServer) -> Vec<(String, String, u64)> {
    let questions = asked(service).await;
    questions
        .iter()
        .map(|question| {
            assert_eq!(question["type"], "standing_exclusion.left", "{question}");
            let data = &question["data"];
            assert_eq!(data["groups"], json!(["regulated"]), "{question}");
            (
                data["flag"].as_str().unwrap().to_owned(),
                data["change"].as_str().unwrap().to_owned(),
                data["turns_on"].as_u64().unwrap(),
            )
        })
        .collect()
}

#[tokio::test]
async fn letting_a_device_out_of_an_exclusions_list_is_the_admins_and_the_hooks() {
    let install = fleet().await;
    set(&install, "all", "on").await;
    exclude(&install).await;
    let ops = operator(&install).await;
    let devices = "/v1/groups/regulated/devices";

    // Adding devices to the group only holds more off, so it stays the operator's.
    let add = json!({"add": ["d3"]});
    let (status, said) = as_key(&install, &ops, Method::PATCH, devices, add).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    let more = json!({"devices": ["d1", "d3", "d4"]});
    let (status, said) = as_key(&install, &ops, Method::PUT, devices, more).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{said}");

    // Letting one out is not, whether by the list or by taking it off it; d3 and d4 have
    // not checked in, and are let out too.
    for (method, body) in [
        (Method::PUT, json!({"devices": ["d3"]})),
        (Method::PATCH, json!({"remove": ["d1"]})),
        (Method::PATCH, json!({"remove": ["d4"]})),
    ] {
        let (status, said) = as_key(&install, &ops, method.clone(), devices, body).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method}: {said}");
        assert!(said.contains("standing-exclusions.manage"), "{said}");
    }
    assert!(!gets(&install, "d1", "radio", false).await);

    // An admin's is put to the hooks, and a denial refuses it.
    let service = deciding(&install, false).await;
    let fewer = json!({"devices": ["d3"]});
    let said = install
        .refused(StatusCode::FORBIDDEN, Method::PUT, devices, Some(fewer))
        .await;
    assert!(said.contains("denied the change: audit"), "{said}");
    let radio = ("radio".to_owned(), "set_group_devices".to_owned(), 1);
    assert_eq!(left(&service).await, [radio]);
    assert!(!gets(&install, "d1", "radio", false).await);

    // Letting out only devices nothing turns on asks nothing.
    service.reset().await;
    let answer = json!({"allow": true});
    Mock::given(matchers::method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(answer))
        .mount(&service)
        .await;
    install
        .ok(Method::PATCH, devices, Some(json!({"remove": ["d4"]})))
        .await;
    assert!(asked(&service).await.is_empty());

    install
        .ok(Method::PATCH, devices, Some(json!({"remove": ["d1"]})))
        .await;
    let radio = ("radio".to_owned(), "edit_group_devices".to_owned(), 1);
    assert_eq!(left(&service).await, [radio]);
    assert!(gets(&install, "d1", "radio", false).await);
    let log = install.log("/v1/change-log").await;
    let removed = log
        .iter()
        .filter(|(_, _, action, _)| action == "remove_group_devices")
        .count();
    assert_eq!(removed, 2, "{log:?}");
}

/// A server with the flag `radio` on for all devices, the operator-set device field `kind`
/// and the group `regulated` of the devices of kind `medical`, a standing exclusion: `d1`
/// is of that kind, and `d2` of none; both have checked in declaring `radio` and `beam`.
async fn fleet_by_kind() -> Install {
    let install = Install::new().await;
    install.flag("radio").await;
    for device in ["d1", "d2"] {
        gets(&install, device, "radio", true).await;
    }
    let field = json!({"on": "device", "name": "kind"});
    install.ok(Method::POST, "/v1/fields", Some(field)).await;
    let medical = json!({"fields": {"kind": "medical"}});
    install
        .ok(Method::PUT, "/v1/devices/d1/fields", Some(medical))
        .await;
    install
        .ok(
            Method::POST,
            "/v1/groups",
            Some(json!({"name": "regulated"})),
        )
        .await;
    let by_kind = json!({"match": {"kind": "medical"}});
    install
        .ok(Method::PUT, "/v1/groups/regulated/match", Some(by_kind))
        .await;
    set(&install, "all", "on").await;
    exclude(&install).await;
    assert!(!gets(&install, "d1", "radio", false).await);
    install
}

#[tokio::test]
async fn a_match_or_values_that_let_a_device_out_are_the_admins_and_the_hooks() {
    let install = fleet_by_kind().await;
    let ops = operator(&install).await;
    let matched = "/v1/groups/regulated/match";

    // A device given the kind joins the group, which is the operator's to do.
    let medical = json!({"fields": {"kind": "medical"}});
    let (status, said) = as_key(
        &install,
        &ops,
        Method::PUT,
        "/v1/devices/d2/fields",
        medical,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{said}");
    assert!(!gets(&install, "d2", "radio", false).await);

    let other = json!({"match": {"kind": "other"}});
    let none = json!({"fields": {}});
    for (path, body) in [
        (matched, other.clone()),
        ("/v1/devices/d1/fields", none.clone()),
    ] {
        let (status, said) = as_key(&install, &ops, Method::PUT, path, body).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}: {said}");
        assert!(said.contains("standing-exclusions.manage"), "{said}");
    }

    let service = deciding(&install, false).await;
    for (path, body, change) in [
        ("/v1/devices/d1/fields", none, "set_device_fields"),
        (matched, other, "set_group_match"),
    ] {
        service.reset().await;
        deny(&service).await;
        let said = install
            .refused(StatusCode::FORBIDDEN, Method::PUT, path, Some(body))
            .await;
        assert!(said.contains("denied the change: audit"), "{said}");
        let turns_on = if change == "set_group_match" { 2 } else { 1 };
        let radio = ("radio".to_owned(), change.to_owned(), turns_on);
        assert_eq!(left(&service).await, [radio]);
    }
    assert!(!gets(&install, "d1", "radio", false).await);

    service.reset().await;
    let answer = json!({"allow": true});
    Mock::given(matchers::method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(answer))
        .mount(&service)
        .await;
    install
        .ok(
            Method::PUT,
            "/v1/devices/d1/fields",
            Some(json!({"fields": {}})),
        )
        .await;
    assert!(gets(&install, "d1", "radio", false).await);
    assert!(!gets(&install, "d2", "radio", false).await);
}

/// Has `service` deny every question.
async fn deny(service: &MockServer) {
    let answer = json!({"allow": false, "reason": "audit"});
    Mock::given(matchers::method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(answer))
        .mount(service)
        .await;
}

#[tokio::test]
async fn a_value_a_device_reports_moves_it_out_of_an_exclusion_unasked() {
    let install = Install::new().await;
    install.flag("radio").await;
    let field = json!({"on": "device", "name": "site", "reported": true});
    install.ok(Method::POST, "/v1/fields", Some(field)).await;
    install
        .ok(
            Method::POST,
            "/v1/groups",
            Some(json!({"name": "regulated"})),
        )
        .await;
    let by_site = json!({"match": {"site": "ward"}});
    install
        .ok(Method::PUT, "/v1/groups/regulated/match", Some(by_site))
        .await;
    set(&install, "all", "on").await;
    let reports = |site: &str, sequence| {
        let mut report = report("d1", sequence, &["radio"]);
        report.fields = Some([("site".to_owned(), site.to_owned())].into());
        report
    };
    let checks_in = async |report: Report| {
        install.advance(1);
        let now = install.now.load(std::sync::atomic::Ordering::SeqCst);
        let signer = signer(&install);
        check_in(
            &install.pool,
            Some(&signer),
            "default",
            "d1",
            Some(&report),
            now,
        )
        .await
        .unwrap();
        let set: Vec<u8> = sqlx::query_scalar(
            "SELECT bytes FROM device_sets WHERE project = 'default' AND device_id = 'd1'",
        )
        .fetch_one(&install.pool)
        .await
        .unwrap();
        listed_on(&set, "radio").unwrap().is_some()
    };
    checks_in(reports("ward", 1)).await;
    exclude(&install).await;
    let service = deciding(&install, false).await;
    assert!(!checks_in(reports("ward", 2)).await);

    // The device's own value is a fact: it is never refused, and no hook is asked.
    checks_in(reports("home", 3)).await;
    assert!(checks_in(reports("home", 4)).await);
    assert!(asked(&service).await.is_empty());
}

#[tokio::test]
async fn an_import_that_lets_a_device_out_of_an_exclusion_is_the_admins() {
    let install = fleet().await;
    set(&install, "all", "on").await;
    exclude(&install).await;
    let ops = operator(&install).await;

    let more = json!({"version": 1, "groups": [{"name": "regulated", "devices": ["d1", "d2"]}]});
    let (status, said) = as_key(&install, &ops, Method::POST, "/v1/import", more).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    assert!(!gets(&install, "d2", "radio", false).await);

    let fewer = json!({"version": 1, "groups": [{"name": "regulated", "devices": ["d2"]}]});
    let (status, said) = as_key(&install, &ops, Method::POST, "/v1/import", fewer.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{said}");
    assert!(said.contains("standing-exclusions.manage"), "{said}");
    assert!(!gets(&install, "d1", "radio", false).await);

    // An admin's is asked of the hooks with the settings it brings to turn a flag on.
    let service = deciding(&install, false).await;
    let said = install
        .refused(
            StatusCode::FORBIDDEN,
            Method::POST,
            "/v1/import",
            Some(fewer.clone()),
        )
        .await;
    assert!(said.contains("denied"), "{said}");
    assert_eq!(asked(&service).await.len(), 1);
    service.reset().await;
    let answer = json!({"allow": true});
    Mock::given(matchers::method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(answer))
        .mount(&service)
        .await;
    install.ok(Method::POST, "/v1/import", Some(fewer)).await;
    assert!(gets(&install, "d1", "radio", false).await);
}

#[tokio::test]
async fn an_import_cannot_close_as_kept_a_flag_an_exclusion_it_makes_holds_a_device_declaring() {
    let install = Install::new().await;
    install.flag("radio").await;
    gets(&install, "d1", "radio", true).await;
    let file = json!({
        "version": 1,
        "groups": [{"name": "regulated", "devices": ["d1"]}],
        "standing_exclusions": [{"group": "regulated", "why": "never on devices of a regulated kind"}],
        "flags": [{"name": "radio", "state": "kept"}],
    });
    let said = install
        .refused(
            StatusCode::BAD_REQUEST,
            Method::POST,
            "/v1/import",
            Some(file),
        )
        .await;
    assert!(said.contains("standing exclusion \"regulated\""), "{said}");
    let (_, listed) = install.send(Method::GET, EXCLUSIONS, None).await;
    assert_eq!(listed["standing_exclusions"], json!([]));
}

#[tokio::test]
async fn an_exclusion_added_after_closing_as_kept_keeps_a_held_device_off() {
    let install = fleet().await;
    set(&install, "all", "on").await;
    let (status, answer) = close(&install, "kept").await;
    assert!(status.is_success(), "{answer}");
    assert!(gets(&install, "d1", "radio", false).await);
    exclude(&install).await;
    assert!(!gets(&install, "d1", "radio", false).await);
    assert!(gets(&install, "d2", "radio", false).await);
}
