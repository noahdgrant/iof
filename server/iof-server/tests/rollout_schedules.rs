//! Rollout schedules, the plugin shipped with the server (IOF-209 to IOF-215, IOF-235,
//! IOF-236). See `design/rollout-schedules.md`. The plugin is the component of
//! `server/plugins/rollout-schedules`, run by a server whose clock each test sets. Devices
//! report through `reports::apply`, as a connector's check-in would.

use std::sync::atomic::{AtomicU64, Ordering};

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use wiremock::{Mock, MockServer, ResponseTemplate, matchers};

use iof_protocol::report::{Declared, FlagState, Full, Report, RevertReason, State};
use iof_server::reports;

use iof_server_test_support::database as test_database;

// The support is shared with the tests of plugins, which use all of it.
#[allow(dead_code)]
#[path = "support/plugins.rs"]
mod support;
use support::{Install, MEMORY, NOW, TIMEOUT, component};

const FLAG: &str = "new_ui";
const DEVICES: [&str; 8] = ["d1", "d2", "d3", "d4", "d5", "d6", "d7", "d8"];

/// The plugin's role has what the schedules change, and the events it needs.
fn grant() -> Value {
    json!({
        "projects": ["default"],
        "role": "project_admin",
        "events": [
            "flag.setting_set", "flag.limits_set", "flag.disabled", "flag.enabled",
            "flag.deleted", "flag.state_set", "flag.frozen",
        ],
        "storage_bytes": 1 << 20,
        "clock": true,
    })
}

struct Rollout {
    install: Install,
    /// A project admin of the default project.
    operator: String,
}

/// A server with the flag `new_ui`, eight devices that have checked in and declare it, and
/// the plugin installed and on, under the name the `iof` tool and the web UI look for.
async fn rollout_with(grant: Value) -> Rollout {
    let install = Install::new().await;
    install.flag(FLAG).await;
    for device in DEVICES {
        report(&install, device, vec![]).await;
    }
    let component = component("rollout_schedules");
    install
        .install("rollout-schedules", &component, MEMORY, TIMEOUT)
        .await;
    install.grant("rollout-schedules", grant).await;
    install.enable("rollout-schedules", true).await;
    install.plugins.run_due().await;
    let operator = key(&install, "oli", "project_admin").await;
    Rollout { install, operator }
}

async fn rollout() -> Rollout {
    rollout_with(grant()).await
}

async fn key(install: &Install, name: &str, role: &str) -> String {
    let body = json!({"name": name, "kind": "operator", "role": role});
    let made = install.ok(Method::POST, "/v1/keys", Some(body)).await;
    made["key"].as_str().unwrap().to_owned()
}

static SEQUENCE: AtomicU64 = AtomicU64::new(1);

/// A device's report: a full one that declares the flag, with these states of it.
async fn report(install: &Install, device: &str, states: Vec<State>) {
    let report = Report {
        version: (1, 0),
        device_id: device.to_owned(),
        sequence: SEQUENCE.fetch_add(1, Ordering::SeqCst),
        held_set: None,
        full: Some(Full {
            firmware_version: "1.0.0".to_owned(),
            hardware_revision: "B".to_owned(),
            declared: vec![Declared {
                name: FLAG.to_owned(),
                restart: false,
            }],
        }),
        states,
        refusal: None,
        key_ids: None,
        fields: None,
        take: None,
    };
    reports::apply(&install.pool, "default", device, Some(&report), NOW)
        .await
        .unwrap();
}

fn state(state: FlagState) -> State {
    State {
        name: FLAG.to_owned(),
        state,
        waiting_for_restart: false,
        revert_reason: (state == FlagState::Reverted).then_some(RevertReason::Failure),
        revert_number: (state == FlagState::Reverted).then_some(1),
        confirmed_by_condition: false,
    }
}

impl Rollout {
    async fn act(&self, token: &str, action: &str, body: Value) -> (StatusCode, Value) {
        let path = format!("/v1/plugins/rollout-schedules/actions/{action}");
        self.install
            .call(token, "default", Method::POST, &path, Some(body))
            .await
    }

    /// Does an action as the operator, which must be answered.
    async fn ok(&self, action: &str, body: Value) -> Value {
        let (status, answer) = self.act(&self.operator, action, body).await;
        assert_eq!(status, StatusCode::OK, "{action}: {answer}");
        answer
    }

    /// Creates a schedule for every device with these steps, as (percent, wait in seconds).
    async fn create(&self, steps: &[(u64, u64)], confirmed_percent: u64, limit: Option<u64>) {
        let steps: Vec<Value> = steps
            .iter()
            .map(|(percent, wait)| json!({"percent": percent, "wait_seconds": wait}))
            .collect();
        let mut body =
            json!({"flag": FLAG, "steps": steps, "confirmed_percent": confirmed_percent});
        if let Some(limit) = limit {
            body["revert_limit"] = json!(limit);
        }
        self.ok("create", body).await;
    }

    async fn on_flag(&self, action: &str) -> Value {
        self.ok(action, json!({"flag": FLAG})).await
    }

    /// The one schedule there is.
    async fn schedule(&self) -> Value {
        let listed = self.ok("list", json!({})).await;
        let schedules = listed["schedules"].as_array().unwrap();
        assert_eq!(schedules.len(), 1, "{listed}");
        schedules[0].clone()
    }

    async fn state(&self) -> String {
        self.schedule().await["state"].as_str().unwrap().to_owned()
    }

    /// Lets time pass, and the plugin do what is due.
    async fn pass(&self, milliseconds: i64) {
        self.install.advance(milliseconds);
        self.install.plugins.run_due().await;
    }

    /// The setting of the flag for every device.
    async fn setting(&self) -> Value {
        let flags = self.install.ok(Method::GET, "/v1/flags", None).await;
        flags["flags"]
            .as_array()
            .unwrap()
            .iter()
            .find(|flag| flag["name"] == FLAG)
            .unwrap()["settings"]["all_devices"]
            .clone()
    }

    /// The devices the flag is on for, by the percentage.
    async fn taken_in(&self) -> Vec<String> {
        let devices = self.install.ok(Method::GET, "/v1/devices", None).await;
        devices["devices"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|device| {
                device["flags"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|flag| flag["name"] == FLAG && flag["resolution"] == "on")
            })
            .map(|device| device["id"].as_str().unwrap().to_owned())
            .collect()
    }

    async fn report_all(&self, devices: &[String], reported: FlagState) {
        for device in devices {
            report(&self.install, device, vec![state(reported)]).await;
        }
    }
}

const MINUTE: i64 = 60_000;
/// More than the time between two looks at a schedule that waits.
const LOOK: i64 = 30_000;

// Steps: IOF-210, IOF-211, IOF-215.

#[tokio::test]
async fn a_schedule_takes_each_step_after_its_wait_and_once_the_share_has_confirmed() {
    let r = rollout().await;
    r.create(&[(50, 60), (100, 0)], 100, None).await;
    assert_eq!(r.setting().await, "50%");
    let taken = r.taken_in().await;
    assert!(
        !taken.is_empty() && taken.len() < DEVICES.len(),
        "{taken:?}"
    );

    // Everyone confirmed, but the wait is not over: nothing moves.
    r.report_all(&taken, FlagState::Confirmed).await;
    r.pass(59_000).await;
    assert_eq!(r.setting().await, "50%");
    assert_eq!(r.schedule().await["step"], 1);

    // The wait is over, and the second step is an ordinary change: 100% for all.
    r.pass(1_000).await;
    assert_eq!(r.setting().await, "100%");
    assert_eq!(r.schedule().await["step"], 2);
    assert_eq!(r.taken_in().await.len(), DEVICES.len());

    // Its devices have not all confirmed yet.
    r.pass(LOOK).await;
    let waiting = r.schedule().await;
    assert_eq!(waiting["state"], "running");
    assert!(
        waiting["waiting"]
            .as_str()
            .unwrap()
            .contains("100% of the step's 8 devices"),
        "{waiting}"
    );
    r.report_all(&r.taken_in().await, FlagState::Confirmed)
        .await;
    r.pass(LOOK).await;
    let done = r.schedule().await;
    assert_eq!(done["state"], "done");
    assert_eq!(done["reason"], "every step is done");
    assert_eq!(r.setting().await, "100%");
}

#[tokio::test]
async fn the_wait_alone_moves_nothing_and_neither_does_a_share_that_is_not_there() {
    let r = rollout().await;
    r.create(&[(50, 60), (100, 0)], 75, None).await;
    let taken = r.taken_in().await;
    // The wait is long over, and none of the devices has confirmed.
    for _ in 0..10 {
        r.pass(MINUTE).await;
    }
    assert_eq!(r.setting().await, "50%");
    let waiting = r.schedule().await;
    assert_eq!(waiting["state"], "running");
    assert!(
        waiting["waiting"].as_str().unwrap().starts_with(&format!(
            "waiting for 75% of the step's {} devices",
            taken.len()
        )),
        "{waiting}"
    );

    // A share short of 75% moves nothing, and the share does.
    let needed = (taken.len() * 75).div_ceil(100);
    r.report_all(&taken[..needed - 1], FlagState::Confirmed)
        .await;
    r.pass(LOOK).await;
    assert_eq!(r.setting().await, "50%");
    r.report_all(&taken[..needed], FlagState::Confirmed).await;
    r.pass(LOOK).await;
    assert_eq!(r.setting().await, "100%");
}

#[tokio::test]
async fn a_step_is_a_change_of_the_plugin_in_the_change_log_and_the_create_is_the_operators() {
    let r = rollout().await;
    r.create(&[(50, 0), (100, 0)], 0, None).await;
    r.pass(LOOK).await;
    assert_eq!(r.setting().await, "100%");

    let log = r.install.log("/v1/change-log").await;
    let made: Vec<_> = log
        .iter()
        .filter(|(_, _, action, _)| matches!(action.as_str(), "set_setting" | "plugin_action"))
        .map(|(by, kind, action, detail)| {
            (
                by.as_str(),
                kind.as_str(),
                action.as_str(),
                detail["value"].as_str(),
            )
        })
        .collect();
    assert_eq!(
        made,
        [
            ("rollout-schedules", "plugin", "set_setting", Some("50%")),
            ("oli", "key", "plugin_action", None),
            ("rollout-schedules", "plugin", "set_setting", Some("100%")),
        ]
    );
}

#[tokio::test]
async fn a_group_gets_its_own_schedule_beside_the_one_for_all_devices() {
    let r = rollout().await;
    r.install
        .ok(Method::POST, "/v1/groups", Some(json!({"name": "beta"})))
        .await;
    r.install
        .ok(
            Method::PUT,
            "/v1/groups/beta/devices",
            Some(json!({"devices": ["d1", "d2"]})),
        )
        .await;
    r.create(&[(100, 0)], 100, None).await;
    let group = json!({"flag": FLAG, "group": "beta",
                       "steps": [{"percent": 100, "wait_seconds": 0}], "confirmed_percent": 100});
    r.ok("create", group).await;

    let listed = r.ok("list", json!({})).await;
    assert_eq!(listed["schedules"].as_array().unwrap().len(), 2);
    let flags = r.install.ok(Method::GET, "/v1/flags", None).await;
    let settings = &flags["flags"][0]["settings"];
    assert_eq!(settings["all_devices"], "100%");
    assert_eq!(settings["groups"]["beta"], "100%");
}

#[tokio::test]
async fn two_schedules_on_one_flag_each_take_their_steps_and_never_pause_each_other() {
    let r = rollout().await;
    r.install
        .ok(Method::POST, "/v1/groups", Some(json!({"name": "beta"})))
        .await;
    r.install
        .ok(
            Method::PUT,
            "/v1/groups/beta/devices",
            Some(json!({"devices": ["d1", "d2"]})),
        )
        .await;
    let steps = |percents: &[u64]| -> Vec<Value> {
        percents
            .iter()
            .map(|percent| json!({"percent": percent, "wait_seconds": 0}))
            .collect()
    };
    let all = json!({"flag": FLAG, "steps": steps(&[10, 20, 30]), "confirmed_percent": 0});
    let group = json!({"flag": FLAG, "group": "beta", "steps": steps(&[40, 60, 80]),
                       "confirmed_percent": 0});
    r.ok("create", all).await;
    r.ok("create", group).await;

    for _ in 0..3 {
        r.pass(LOOK).await;
    }

    let listed = r.ok("list", json!({})).await;
    for schedule in listed["schedules"].as_array().unwrap() {
        assert_eq!(schedule["state"], "done", "{listed}");
        assert_eq!(schedule["step"], 3, "{listed}");
    }
    let flags = r.install.ok(Method::GET, "/v1/flags", None).await;
    let settings = &flags["flags"][0]["settings"];
    assert_eq!(settings["all_devices"], "30%");
    assert_eq!(settings["groups"]["beta"], "80%");
}

#[tokio::test]
async fn a_change_made_while_two_schedules_run_still_pauses_both() {
    let r = rollout().await;
    r.install
        .ok(Method::POST, "/v1/groups", Some(json!({"name": "beta"})))
        .await;
    let steps = json!([{"percent": 10, "wait_seconds": 0}, {"percent": 20, "wait_seconds": 0}]);
    r.ok(
        "create",
        json!({"flag": FLAG, "steps": steps, "confirmed_percent": 0}),
    )
    .await;
    r.ok(
        "create",
        json!({"flag": FLAG, "group": "beta", "steps": steps, "confirmed_percent": 0}),
    )
    .await;
    // The plugin is not told of this change, so only the check of the flag can find it.
    let mut no_events = grant();
    no_events["events"] = json!([]);
    r.install.grant("rollout-schedules", no_events).await;
    put(
        &r,
        &r.install.root.clone(),
        &format!("/v1/flags/{FLAG}/settings/devices/d1"),
        json!({"value": "on"}),
    )
    .await;

    r.pass(LOOK).await;

    let listed = r.ok("list", json!({})).await;
    for schedule in listed["schedules"].as_array().unwrap() {
        assert_eq!(schedule["state"], "paused", "{listed}");
    }
}

// Pausing on reverts: IOF-212.

#[tokio::test]
async fn a_schedule_pauses_when_reverts_pass_its_limit_and_not_before() {
    let r = rollout().await;
    r.create(&[(50, 0), (100, 0)], 100, Some(1)).await;
    let taken = r.taken_in().await;
    assert!(taken.len() >= 3, "{taken:?}");

    // At the limit: not past it.
    r.report_all(&taken[..1], FlagState::Reverted).await;
    r.pass(LOOK).await;
    assert_eq!(r.state().await, "running");
    r.report_all(&taken[1..2], FlagState::Reverted).await;
    r.pass(LOOK).await;

    let paused = r.schedule().await;
    assert_eq!(paused["state"], "paused");
    assert!(
        paused["reason"]
            .as_str()
            .unwrap()
            .contains("reverted the flag, past the limit of 1"),
        "{paused}"
    );
    assert_eq!(r.setting().await, "50%");
    // A paused schedule takes no step, however long it waits and whoever confirms.
    r.report_all(&taken[2..], FlagState::Confirmed).await;
    r.pass(10 * MINUTE).await;
    assert_eq!(r.setting().await, "50%");
}

#[tokio::test]
async fn a_schedule_with_no_limit_never_pauses_itself_on_reverts() {
    let r = rollout().await;
    r.create(&[(50, 0), (100, 0)], 100, None).await;
    let taken = r.taken_in().await;

    r.report_all(&taken, FlagState::Reverted).await;
    for _ in 0..5 {
        r.pass(MINUTE).await;
    }

    let waiting = r.schedule().await;
    assert_eq!(waiting["state"], "running", "{waiting}");
    assert_eq!(r.setting().await, "50%");
}

// Pause, resume and stop: IOF-213.

#[tokio::test]
async fn an_operator_pauses_resumes_and_stops_a_schedule() {
    let r = rollout().await;
    r.create(&[(50, 0), (100, 0)], 0, None).await;

    let paused = r.on_flag("pause").await;
    assert_eq!(paused["state"], "paused");
    assert_eq!(paused["reason"], "paused by oli");
    r.pass(10 * MINUTE).await;
    assert_eq!(r.setting().await, "50%");

    let resumed = r.on_flag("resume").await;
    assert_eq!(resumed["state"], "running");
    r.pass(LOOK).await;
    assert_eq!(r.setting().await, "100%");

    // Stopped for good: a stopped schedule can't be resumed or paused, only replaced.
    let stopped = r.on_flag("stop").await;
    assert_eq!(stopped["state"], "stopped");
    assert_eq!(stopped["reason"], "stopped by oli");
    for action in ["pause", "resume", "stop"] {
        let (status, answer) = r.act(&r.operator, action, json!({"flag": FLAG})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{action}: {answer}");
        assert!(
            answer["error"]
                .as_str()
                .unwrap()
                .contains("the schedule is over")
        );
    }
    r.create(&[(10, 0)], 0, None).await;
    r.pass(10 * MINUTE).await;
    assert_eq!(r.setting().await, "10%");
}

#[tokio::test]
async fn a_schedule_that_does_not_exist_or_runs_already_is_refused() {
    let r = rollout().await;
    let (status, answer) = r.act(&r.operator, "pause", json!({"flag": FLAG})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        answer["error"]
            .as_str()
            .unwrap()
            .contains("there is no schedule")
    );

    r.create(&[(10, 60)], 100, None).await;
    let body = json!({"flag": FLAG, "steps": [{"percent": 20, "wait_seconds": 1}],
                      "confirmed_percent": 1});
    let (status, answer) = r.act(&r.operator, "create", body).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        answer["error"]
            .as_str()
            .unwrap()
            .contains("already has a schedule")
    );
    assert_eq!(r.setting().await, "10%");
}

#[tokio::test]
async fn a_schedule_is_refused_what_is_not_a_schedule() {
    let r = rollout().await;
    let step = |percent: u64| json!({"percent": percent, "wait_seconds": 1});
    for (body, why) in [
        (
            json!({"flag": FLAG, "steps": [], "confirmed_percent": 1}),
            "at least one step",
        ),
        (
            json!({"flag": FLAG, "steps": [step(101)], "confirmed_percent": 1}),
            "0 to 100",
        ),
        (
            json!({"flag": FLAG, "steps": [step(5)], "confirmed_percent": 101}),
            "0 to 100",
        ),
        // Nothing has a default: the share is asked for.
        (
            json!({"flag": FLAG, "steps": [step(5)]}),
            "confirmed_percent",
        ),
        (
            json!({"flag": FLAG, "steps": [step(5)], "confirmed_percent": 1, "more": 1}),
            "more",
        ),
    ] {
        let (status, answer) = r.act(&r.operator, "create", body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
        assert!(answer["error"].as_str().unwrap().contains(why), "{answer}");
    }
    assert_eq!(r.setting().await, Value::Null);
}

// Editing a schedule: IOF-410.

/// Steps as the plugin takes them, from (percent, wait in seconds).
fn steps_of(steps: &[(u64, u64)]) -> Value {
    steps
        .iter()
        .map(|(percent, wait)| json!({"percent": percent, "wait_seconds": wait}))
        .collect()
}

/// An edit by hand of the schedule for all devices, made at `step`.
fn edit_at(step: u64, steps: &[(u64, u64)], confirmed_percent: u64, limit: Option<u64>) -> Value {
    let mut body = json!({"flag": FLAG, "step": step, "steps": steps_of(steps),
                          "confirmed_percent": confirmed_percent});
    if let Some(limit) = limit {
        body["revert_limit"] = json!(limit);
    }
    body
}

#[tokio::test]
async fn an_edit_keeps_the_time_already_waited_and_sets_nothing_at_once() {
    let r = rollout().await;
    r.create(&[(10, 3600), (50, 0)], 0, None).await;
    r.pass(10 * MINUTE).await;

    // The current step's wait goes from an hour to twenty minutes, and a step is added.
    let edited = r
        .ok(
            "edit",
            edit_at(1, &[(10, 1200), (40, 0), (100, 0)], 0, None),
        )
        .await;
    assert_eq!(edited["state"], "running");
    assert_eq!(edited["step"], 1);
    assert_eq!(edited["steps"], steps_of(&[(10, 1200), (40, 0), (100, 0)]));
    assert_eq!(r.setting().await, "10%");

    // The ten minutes waited count toward the twenty.
    r.pass(9 * MINUTE).await;
    assert_eq!(r.setting().await, "10%");
    r.pass(MINUTE + LOOK).await;
    assert_eq!(r.setting().await, "40%");
    assert_eq!(r.schedule().await["step"], 2);
}

#[tokio::test]
async fn an_edit_that_keeps_the_wait_waits_it_out_from_when_the_step_was_applied() {
    let r = rollout().await;
    r.create(&[(10, 3600), (50, 0)], 0, None).await;
    r.pass(30 * MINUTE).await;
    r.ok("edit", edit_at(1, &[(10, 3600), (25, 0)], 0, None))
        .await;
    r.pass(29 * MINUTE).await;
    assert_eq!(r.setting().await, "10%");
    r.pass(MINUTE).await;
    assert_eq!(r.setting().await, "25%");
}

#[tokio::test]
async fn a_wait_shortened_below_the_time_waited_moves_on_at_the_next_look() {
    let r = rollout().await;
    r.create(&[(10, 3600), (50, 0)], 0, None).await;
    r.pass(10 * MINUTE).await;
    r.ok("edit", edit_at(1, &[(10, 300), (50, 0)], 0, None))
        .await;
    assert_eq!(r.setting().await, "10%");
    r.pass(LOOK).await;
    assert_eq!(r.setting().await, "50%");
}

#[tokio::test]
async fn a_wait_made_longer_holds_the_step_until_the_new_wait_is_over() {
    let r = rollout().await;
    r.create(&[(10, 600), (50, 0)], 0, None).await;
    r.pass(5 * MINUTE).await;
    r.ok("edit", edit_at(1, &[(10, 3600), (50, 0)], 0, None))
        .await;
    // Past the old wait's end, the step holds.
    r.pass(10 * MINUTE).await;
    assert_eq!(r.setting().await, "10%");
    // An hour after the step was taken, it moves on.
    r.pass(45 * MINUTE + LOOK).await;
    assert_eq!(r.setting().await, "50%");
}

#[tokio::test]
async fn an_edit_keeps_a_paused_schedule_paused_and_changes_its_share_and_limit() {
    let r = rollout().await;
    r.create(&[(10, 0), (50, 0)], 100, Some(3)).await;
    r.on_flag("pause").await;
    // A later step may lower the share, as at create.
    let edited = r
        .ok("edit", edit_at(1, &[(10, 0), (5, 0), (50, 0)], 0, None))
        .await;
    assert_eq!(edited["state"], "paused");
    assert_eq!(edited["reason"], "paused by oli");
    assert_eq!(
        (&edited["confirmed_percent"], &edited["revert_limit"]),
        (&json!(0), &Value::Null)
    );
    r.pass(10 * MINUTE).await;
    assert_eq!(r.setting().await, "10%");
    r.on_flag("resume").await;
    r.pass(LOOK).await;
    assert_eq!(r.setting().await, "5%");
}

#[tokio::test]
async fn an_edit_made_at_a_step_the_schedule_has_moved_on_from_is_refused() {
    let r = rollout().await;
    r.create(&[(10, 0), (50, 3600), (100, 0)], 0, None).await;
    r.pass(LOOK).await;
    assert_eq!(r.schedule().await["step"], 2);

    let stale = r
        .refused(
            "edit",
            edit_at(1, &[(10, 60), (50, 3600), (100, 0)], 0, None),
        )
        .await;
    assert!(
        stale.contains("the edit was made at step 1, and the schedule is at step 2 of 3 (50%)"),
        "{stale}"
    );
    assert_eq!(
        r.schedule().await["steps"],
        steps_of(&[(10, 0), (50, 3600), (100, 0)])
    );
}

#[tokio::test]
async fn an_edit_keeps_the_steps_taken_and_the_current_steps_percent() {
    let r = rollout().await;
    r.create(&[(10, 0), (50, 3600), (100, 0)], 0, None).await;
    r.pass(LOOK).await;
    let step = |percent: u64| json!({"percent": percent, "wait_seconds": 1});
    for (body, says) in [
        (
            edit_at(2, &[(10, 5), (50, 3600), (100, 0)], 0, None),
            "step 1 was taken already",
        ),
        (
            edit_at(2, &[(20, 0), (50, 3600), (100, 0)], 0, None),
            "step 1 was taken already",
        ),
        (
            edit_at(2, &[(10, 0), (60, 3600), (100, 0)], 0, None),
            "the current step, step 2, sets 50%",
        ),
        (edit_at(2, &[(10, 0)], 0, None), "the schedule is at step 2"),
        (
            edit_at(2, &[(10, 0), (50, 0), (101, 0)], 0, None),
            "0 to 100",
        ),
        (
            edit_at(2, &[(10, 0), (50, 0)], 101, None),
            "confirmed_percent is 0 to 100",
        ),
        (
            json!({"flag": FLAG, "step": 2, "steps": [step(10), step(50)]}),
            "confirmed_percent",
        ),
        (json!({"flag": FLAG, "step": 2}), "an edit gives steps"),
        (
            json!({"flag": FLAG, "step": 2, "schedule_template": "standard",
                   "confirmed_percent": 1}),
            "gives no steps, confirmed_percent or revert_limit",
        ),
    ] {
        let refused = r.refused("edit", body.clone()).await;
        assert!(refused.contains(says), "{body}: {refused}");
    }
    let schedule = r.schedule().await;
    assert_eq!(
        schedule["steps"],
        steps_of(&[(10, 0), (50, 3600), (100, 0)])
    );
    assert_eq!(r.setting().await, "50%");
}

#[tokio::test]
async fn a_schedule_that_is_over_or_not_there_is_refused_an_edit() {
    let r = rollout().await;
    let missing = r.refused("edit", edit_at(1, &[(10, 0)], 0, None)).await;
    assert!(missing.contains("there is no schedule"), "{missing}");

    r.create(&[(10, 0)], 0, None).await;
    r.pass(LOOK).await;
    assert_eq!(r.state().await, "done");
    let done = r
        .refused("edit", edit_at(1, &[(10, 0), (50, 0)], 0, None))
        .await;
    assert!(done.contains("the schedule is over"), "{done}");

    r.create(&[(10, 3600)], 0, None).await;
    r.on_flag("stop").await;
    let stopped = r
        .refused("edit", edit_at(1, &[(10, 0), (50, 0)], 0, None))
        .await;
    assert!(stopped.contains("the schedule is over"), "{stopped}");
}

#[tokio::test]
async fn an_edit_copies_a_schedule_templates_steps_above_the_current_one_and_its_name() {
    let r = rollout().await;
    let standard = json!({
        "name": "standard",
        "steps": steps_of(&[(10, 86400), (50, 86400), (100, 0)]),
        "confirmed_percent": 90,
        "revert_limit": 2,
    });
    r.ok("schedule-template-create", standard).await;
    r.create(&[(5, 0), (25, 3600), (40, 0)], 0, None).await;
    r.pass(LOOK).await;
    assert_eq!(r.setting().await, "25%");

    let edited = r
        .ok(
            "edit",
            json!({"flag": FLAG, "step": 2, "schedule_template": "standard"}),
        )
        .await;
    assert_eq!(
        edited["steps"],
        steps_of(&[(5, 0), (25, 3600), (50, 86400), (100, 0)])
    );
    assert_eq!(
        (
            &edited["confirmed_percent"],
            &edited["revert_limit"],
            &edited["schedule_template"]
        ),
        (&json!(90), &json!(2), &json!("standard"))
    );
    assert_eq!(edited["step"], 2);
    assert_eq!(r.setting().await, "25%");

    // An edit by hand clears the name, since the plan is no longer the schedule template's.
    let by_hand = r
        .ok(
            "edit",
            edit_at(2, &[(5, 0), (25, 3600), (50, 86400), (100, 0)], 90, Some(2)),
        )
        .await;
    assert_eq!(by_hand["schedule_template"], Value::Null);

    // A schedule template with no step above the current one leaves nothing to take.
    let low = json!({"name": "low", "steps": steps_of(&[(10, 0), (25, 0)]),
                     "confirmed_percent": 0});
    r.ok("schedule-template-create", low).await;
    let none_above = r
        .refused(
            "edit",
            json!({"flag": FLAG, "step": 2, "schedule_template": "low"}),
        )
        .await;
    assert!(
        none_above
            .contains("the schedule template \"low\" has no step above the current step's 25%"),
        "{none_above}"
    );
    let gone = r
        .refused(
            "edit",
            json!({"flag": FLAG, "step": 2, "schedule_template": "fast"}),
        )
        .await;
    assert!(
        gone.contains("no schedule template is named \"fast\""),
        "{gone}"
    );
}

#[tokio::test]
async fn an_edit_is_the_operators_in_the_change_log_and_tells_the_old_and_new_plan() {
    let r = rollout().await;
    let listener = json!({"projects": ["default"], "events": ["plugin"], "storage_bytes": 65536});
    r.install.probe("listener", listener, json!({})).await;
    r.create(&[(10, 3600), (50, 0)], 90, Some(2)).await;
    r.ok("edit", edit_at(1, &[(10, 60), (100, 0)], 80, None))
        .await;
    r.install.plugins.run_due().await;

    let log = r.install.log("/v1/change-log").await;
    let (by, kind, _, detail) = log
        .iter()
        .find(|(_, _, action, detail)| action == "plugin_action" && detail["action"] == "edit")
        .unwrap_or_else(|| panic!("{log:?}"));
    assert_eq!((by.as_str(), kind.as_str()), ("oli", "key"));
    assert_eq!(
        *detail,
        json!({"plugin": "rollout-schedules", "action": "edit", "flag": FLAG, "group": null})
    );

    let heard = r.install.status("listener", "events").await.unwrap();
    let edited = heard
        .lines()
        .find(|line| line.starts_with("plugin.rollout-schedules.edited "))
        .unwrap_or_else(|| panic!("{heard}"));
    let data: Value = serde_json::from_str(edited.splitn(3, ' ').nth(2).unwrap()).unwrap();
    assert_eq!(data["by"], "oli");
    assert_eq!(
        data["old"],
        json!({"steps": steps_of(&[(10, 3600), (50, 0)]), "confirmed_percent": 90,
               "revert_limit": 2, "schedule_template": null})
    );
    assert_eq!(
        data["new"],
        json!({"steps": steps_of(&[(10, 60), (100, 0)]), "confirmed_percent": 80,
               "revert_limit": null, "schedule_template": null})
    );
    assert_eq!((&data["step"], &data["steps"]), (&json!(1), &json!(2)));
}

#[tokio::test]
async fn editing_a_schedule_needs_what_creating_it_needs() {
    let r = rollout().await;
    r.install
        .ok(Method::POST, "/v1/groups", Some(json!({"name": "beta"})))
        .await;
    r.create(&[(10, 3600), (50, 0)], 0, None).await;
    let viewer = key(&r.install, "eve", "viewer").await;
    let editor = key(&r.install, "owen", "editor").await;
    let body = edit_at(1, &[(10, 60), (50, 0)], 0, None);
    for token in [&viewer, &editor] {
        let (status, answer) = r.act(token, "edit", body.clone()).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    }
    let (status, _) = r.act(&r.install.connector, "edit", body).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(
        r.schedule().await["steps"],
        steps_of(&[(10, 3600), (50, 0)])
    );
}

// Disabling a flag: IOF-214.

#[tokio::test]
async fn disabling_stops_a_schedule_for_good() {
    let r = rollout().await;
    r.create(&[(50, 0), (100, 0)], 0, None).await;

    r.install
        .ok(Method::PUT, &format!("/v1/flags/{FLAG}/disable"), None)
        .await;
    r.install.plugins.run_due().await;
    let stopped = r.schedule().await;
    assert_eq!(stopped["state"], "stopped");
    assert!(
        stopped["reason"]
            .as_str()
            .unwrap()
            .contains("disabled by root"),
        "{stopped}"
    );

    // Enabling it does not create it again, and no later step runs.
    r.install
        .ok(Method::DELETE, &format!("/v1/flags/{FLAG}/disable"), None)
        .await;
    r.pass(10 * MINUTE).await;
    assert_eq!(r.state().await, "stopped");
    assert_eq!(r.setting().await, Value::Null);
    let (status, _) = r.act(&r.operator, "resume", json!({"flag": FLAG})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn disabling_while_the_plugin_was_off_is_found_when_it_is_on_again() {
    let r = rollout().await;
    r.create(&[(50, 0), (100, 0)], 0, None).await;

    r.install.enable("rollout-schedules", false).await;
    r.install
        .ok(Method::PUT, &format!("/v1/flags/{FLAG}/disable"), None)
        .await;
    r.install.enable("rollout-schedules", true).await;
    r.pass(LOOK).await;

    assert_eq!(r.state().await, "stopped");
    assert_eq!(r.setting().await, "50%");
}

#[tokio::test]
async fn deleting_the_flag_stops_its_schedule() {
    let r = rollout().await;
    r.create(&[(50, 60)], 0, None).await;

    r.install
        .ok(
            Method::DELETE,
            &format!("/v1/flags/{FLAG}?force=true"),
            None,
        )
        .await;
    r.install.plugins.run_due().await;

    assert_eq!(r.state().await, "stopped");
}

// Closing: IOF-265.

#[tokio::test]
async fn closing_a_flag_either_way_stops_its_schedule_and_reopening_creates_it_no_more() {
    for outcome in ["kept", "dropped"] {
        let r = rollout().await;
        r.create(&[(50, 60), (100, 0)], 0, None).await;
        // A paused schedule never looks again by itself, so only the event stops it.
        r.ok("pause", json!({"flag": FLAG})).await;
        let path = format!("/v1/flags/{FLAG}/state");
        let to = |state: &str| Some(json!({"state": state}));

        r.install.ok(Method::PUT, &path, to(outcome)).await;
        r.install.plugins.run_due().await;

        let stopped = r.schedule().await;
        assert_eq!(stopped["state"], "stopped");
        assert_eq!(
            stopped["reason"],
            format!("the flag was closed as {outcome} by root")
        );
        let create = json!({"flag": FLAG, "steps": [{"percent": 5, "wait_seconds": 0}],
            "confirmed_percent": 0});
        let (status, answer) = r.act(&r.operator, "create", create.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(answer["error"], format!("the flag is closed as {outcome}"));

        r.install.ok(Method::PUT, &path, to("active")).await;
        r.pass(10 * MINUTE).await;

        assert_eq!(r.state().await, "stopped", "{outcome}");
        assert_eq!(r.setting().await, "50%", "{outcome}");
        let (status, answer) = r.act(&r.operator, "create", create).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
    }
}

/// A plugin granted before there were states hears nothing of one, and finds the flag
/// closed the next time it looks.
#[tokio::test]
async fn a_schedule_not_told_of_a_closing_stops_when_it_next_looks() {
    let mut granted = grant();
    granted["events"] = json!(["flag.disabled"]);
    let r = rollout_with(granted).await;
    r.create(&[(50, 60), (100, 0)], 0, None).await;

    let path = format!("/v1/flags/{FLAG}/state");
    r.install
        .ok(Method::PUT, &path, Some(json!({"state": "dropped"})))
        .await;
    r.pass(10 * MINUTE).await;

    let stopped = r.schedule().await;
    assert_eq!(stopped["state"], "stopped");
    assert_eq!(stopped["reason"], "the flag was closed as dropped");
}

/// A paused schedule never looks again by itself, so with no event only the resume can
/// find the flag closed.
#[tokio::test]
async fn a_paused_schedule_not_told_of_a_closing_is_refused_a_resume() {
    let mut granted = grant();
    granted["events"] = json!(["flag.disabled"]);
    let r = rollout_with(granted).await;
    r.create(&[(50, 60), (100, 0)], 0, None).await;
    r.ok("pause", json!({"flag": FLAG})).await;
    let path = format!("/v1/flags/{FLAG}/state");
    r.install
        .ok(Method::PUT, &path, Some(json!({"state": "dropped"})))
        .await;

    let (status, answer) = r.act(&r.operator, "resume", json!({"flag": FLAG})).await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(answer["error"], "the flag is closed as dropped");
    assert_eq!(r.state().await, "paused");
}

// Freezing: IOF-272.

/// The plugin granted the event, and one granted before there were freezes, which finds the
/// flag frozen the next time it looks.
#[tokio::test]
async fn freezing_a_flag_pauses_its_schedule_and_nothing_creates_or_resumes_one_until_it_ends() {
    let mut earlier = grant();
    earlier["events"] = json!(["flag.disabled"]);
    let freeze = format!("/v1/flags/{FLAG}/freeze");
    for (granted, reason) in [
        (grant(), "the flag was frozen by root"),
        (earlier, "the flag was frozen"),
    ] {
        let r = rollout_with(granted).await;
        r.create(&[(50, 60), (100, 0)], 0, None).await;

        r.install.ok(Method::PUT, &freeze, None).await;
        r.pass(10 * MINUTE).await;

        let paused = r.schedule().await;
        assert_eq!(paused["state"], "paused");
        assert_eq!(paused["reason"], reason);
        assert_eq!(r.setting().await, "50%");
        let refusal = "the flag is frozen: unfreeze it first";
        let flag = json!({"flag": FLAG});
        let (status, answer) = r.act(&r.operator, "resume", flag.clone()).await;
        assert_eq!(
            (status, &answer["error"]),
            (StatusCode::BAD_REQUEST, &json!(refusal))
        );
        r.ok("stop", flag.clone()).await;
        let create = json!({"flag": FLAG, "steps": [{"percent": 50, "wait_seconds": 60},
            {"percent": 100, "wait_seconds": 0}], "confirmed_percent": 0});
        let (status, answer) = r.act(&r.operator, "create", create.clone()).await;
        assert_eq!(
            (status, &answer["error"]),
            (StatusCode::BAD_REQUEST, &json!(refusal))
        );

        // Unfreezing it resumes nothing by itself.
        r.install.ok(Method::DELETE, &freeze, None).await;
        r.ok("create", create).await;
        r.install.ok(Method::PUT, &freeze, None).await;
        r.pass(MINUTE / 2).await;
        r.install.ok(Method::DELETE, &freeze, None).await;
        r.pass(10 * MINUTE).await;
        assert_eq!(r.state().await, "paused");
        assert_eq!(r.setting().await, "50%");
        r.ok("resume", flag).await;
        r.pass(10 * MINUTE).await;
        assert_eq!(r.setting().await, "100%");
    }
}

// A change the schedule did not make: IOF-235.

async fn put(r: &Rollout, token: &str, path: &str, body: Value) {
    let (status, answer) = r
        .install
        .call(token, "default", Method::PUT, path, Some(body))
        .await;
    assert!(status.is_success(), "{path}: {status} {answer}");
}

#[tokio::test]
async fn any_change_to_the_flag_the_schedule_did_not_make_pauses_it_until_a_resume() {
    let r = rollout().await;
    r.install
        .ok(Method::POST, "/v1/groups", Some(json!({"name": "beta"})))
        .await;
    let other = key(&r.install, "otto", "project_admin").await;
    let root = r.install.root.clone();
    let settings = format!("/v1/flags/{FLAG}/settings");
    let cases: Vec<(&str, String, String, Value)> = vec![
        (
            "rolling it back",
            root.clone(),
            format!("{settings}/all"),
            json!({"value": "off"}),
        ),
        (
            "lowering the percentage",
            root.clone(),
            format!("{settings}/all"),
            json!({"value": "5%"}),
        ),
        (
            "a group's setting",
            other.clone(),
            format!("{settings}/groups/beta"),
            json!({"value": "on"}),
        ),
        (
            "a device's setting",
            other.clone(),
            format!("{settings}/devices/d1"),
            json!({"value": "on"}),
        ),
        (
            "the limits",
            root.clone(),
            format!("/v1/flags/{FLAG}/limits"),
            json!({"firmware": [{"exact": "1.0.0"}], "hardware": []}),
        ),
    ];

    for (what, token, path, body) in cases {
        r.create(&[(50, 0), (100, 0)], 0, None).await;
        put(&r, &token, &path, body).await;
        r.install.plugins.run_due().await;
        let paused = r.schedule().await;
        assert_eq!(paused["state"], "paused", "{what}: {paused}");
        // No later step runs until an explicit resume.
        let held = r.setting().await;
        r.pass(10 * MINUTE).await;
        assert_eq!(r.setting().await, held, "{what}");
        assert_eq!(r.state().await, "paused", "{what}");
        r.on_flag("stop").await;
    }
}

#[tokio::test]
async fn a_schedule_never_undoes_a_rollback_and_a_resume_sets_nothing() {
    let r = rollout().await;
    r.create(&[(50, 0), (100, 0)], 0, None).await;
    put(
        &r,
        &r.install.root.clone(),
        &format!("/v1/flags/{FLAG}/settings/all"),
        json!({"value": "off"}),
    )
    .await;
    r.install.plugins.run_due().await;
    assert_eq!(r.state().await, "paused");
    assert_eq!(r.setting().await, "off");

    let resumed = r.on_flag("resume").await;

    assert_eq!(resumed["state"], "running");
    assert_eq!(r.setting().await, "off");
    // The next step is the schedule's own, once the resumed schedule has waited its time.
    r.pass(LOOK).await;
    assert_eq!(r.setting().await, "100%");
}

#[tokio::test]
async fn a_change_by_another_plugin_pauses_a_schedule_too() {
    let r = rollout().await;
    let probe = json!({
        "projects": ["default"], "role": "project_admin", "clock": true, "storage_bytes": 65536,
    });
    r.create(&[(50, 0), (100, 0)], 0, None).await;
    let command =
        format!("call default PUT /v1/flags/{FLAG}/settings/devices/d1 {{\"value\":\"off\"}}");
    r.install
        .probe("other", probe, json!({"on_start": command}))
        .await;

    r.install.plugins.run_due().await;
    r.install.plugins.run_due().await;

    let paused = r.schedule().await;
    assert_eq!(paused["state"], "paused", "{paused}");
    assert!(
        paused["reason"]
            .as_str()
            .unwrap()
            .contains("other changed the flag")
    );
}

#[tokio::test]
async fn a_change_is_found_without_the_events_too() {
    let mut no_events = grant();
    no_events["events"] = json!([]);
    let r = rollout_with(no_events).await;
    r.create(&[(50, 0), (100, 0)], 0, None).await;
    put(
        &r,
        &r.install.root.clone(),
        &format!("/v1/flags/{FLAG}/settings/all"),
        json!({"value": "5%"}),
    )
    .await;

    r.pass(LOOK).await;

    assert_eq!(r.state().await, "paused");
    assert_eq!(r.setting().await, "5%");
}

// A server that stops between the writes of a step: IOF-244. A write that fails ends the
// plugin's call where a stopped server would, with what was written before it kept.

/// Makes each write of a schedule fail from now on, once `when` holds. `when` is SQL over
/// the row to be written, `NEW`, and the database.
async fn stop_writing(r: &Rollout, when: &str) {
    let sql = if std::env::var_os("IOF_TEST_POSTGRES").is_some() {
        format!(
            "CREATE FUNCTION stopped() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
                 IF {when} THEN RAISE EXCEPTION 'stopped'; END IF; RETURN NEW; END $$;
             CREATE TRIGGER stopped BEFORE UPDATE ON plugin_storage
                 FOR EACH ROW EXECUTE FUNCTION stopped()"
        )
    } else {
        format!(
            "CREATE TRIGGER stopped BEFORE UPDATE ON plugin_storage WHEN {when}
             BEGIN SELECT RAISE(ABORT, 'stopped'); END"
        )
    };
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
        .execute(&mut *test_database::connection(&r.install.pool).await)
        .await
        .unwrap();
}

/// Writes work again, and the plugin starts again, as in the server that takes over.
async fn take_over(r: &Rollout) {
    let drop = if std::env::var_os("IOF_TEST_POSTGRES").is_some() {
        "DROP TRIGGER stopped ON plugin_storage; DROP FUNCTION stopped()"
    } else {
        "DROP TRIGGER stopped"
    };
    sqlx::raw_sql(drop)
        .execute(&mut *test_database::connection(&r.install.pool).await)
        .await
        .unwrap();
    r.install.enable("rollout-schedules", false).await;
    r.install.enable("rollout-schedules", true).await;
    r.install.plugins.run_due().await;
}

/// The values the schedules have given the flag, as the change log has them.
async fn steps_made(r: &Rollout) -> Vec<String> {
    let log = r.install.log("/v1/change-log").await;
    log.iter()
        .filter(|(_, kind, action, _)| kind == "plugin" && action == "set_setting")
        .map(|(.., detail)| detail["value"].as_str().unwrap().to_owned())
        .collect()
}

const THREE_STEPS: &[(u64, u64)] = &[(20, 0), (40, 60), (100, 0)];
const AT_FORTY: &str = "EXISTS (SELECT 1 FROM settings WHERE value = '40%')";

#[tokio::test]
async fn a_step_whose_record_was_lost_is_taken_once_and_the_schedule_goes_on() {
    let r = rollout().await;
    r.create(THREE_STEPS, 0, None).await;
    stop_writing(&r, AT_FORTY).await;
    r.pass(LOOK).await;
    assert_eq!(r.setting().await, "40%");

    take_over(&r).await;

    let schedule = r.schedule().await;
    assert_eq!(schedule["state"], "running", "{schedule}");
    assert_eq!(schedule["step"], 2, "{schedule}");
    r.pass(MINUTE).await;
    assert_eq!(r.setting().await, "100%");
    assert_eq!(steps_made(&r).await, ["20%", "40%", "100%"]);
}

#[tokio::test]
async fn a_flag_disabled_after_a_step_whose_record_was_lost_stops_the_schedule_at_that_step() {
    let r = rollout().await;
    r.create(THREE_STEPS, 0, None).await;
    stop_writing(&r, AT_FORTY).await;
    r.pass(LOOK).await;
    r.install
        .ok(Method::PUT, &format!("/v1/flags/{FLAG}/disable"), None)
        .await;

    take_over(&r).await;

    let schedule = r.schedule().await;
    assert_eq!(schedule["state"], "stopped", "{schedule}");
    assert_eq!(schedule["step"], 2, "{schedule}");
}

#[tokio::test]
async fn a_change_made_after_a_step_whose_record_was_lost_still_pauses_the_schedule() {
    let r = rollout().await;
    r.create(THREE_STEPS, 0, None).await;
    stop_writing(&r, AT_FORTY).await;
    r.pass(LOOK).await;
    let root = r.install.root.clone();
    put(
        &r,
        &root,
        &format!("/v1/flags/{FLAG}/settings/all"),
        json!({"value": "5%"}),
    )
    .await;

    take_over(&r).await;

    assert_eq!(r.state().await, "paused");
    assert_eq!(r.setting().await, "5%");
}

/// A schedule for all devices and one for the group `beta`, on the one flag.
async fn two_schedules(r: &Rollout) {
    r.install
        .ok(Method::POST, "/v1/groups", Some(json!({"name": "beta"})))
        .await;
    r.create(THREE_STEPS, 0, None).await;
    let steps = json!([{"percent": 60, "wait_seconds": 600}]);
    r.ok(
        "create",
        json!({"flag": FLAG, "group": "beta", "steps": steps, "confirmed_percent": 0}),
    )
    .await;
}

async fn states_and_steps(r: &Rollout) -> Vec<(String, u64)> {
    let listed = r.ok("list", json!({})).await;
    listed["schedules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|schedule| {
            (
                schedule["state"].as_str().unwrap().to_owned(),
                schedule["step"].as_u64().unwrap(),
            )
        })
        .collect()
}

#[tokio::test]
async fn a_lost_record_of_one_schedules_step_pauses_no_other_schedule_of_the_flag() {
    let r = rollout().await;
    two_schedules(&r).await;
    stop_writing(&r, AT_FORTY).await;
    r.pass(LOOK).await;

    take_over(&r).await;

    let running = |step| ("running".to_owned(), step);
    assert_eq!(states_and_steps(&r).await, [running(2), running(1)]);
}

#[tokio::test]
async fn a_step_that_was_not_yet_made_when_the_server_stopped_is_made_once() {
    let r = rollout().await;
    two_schedules(&r).await;
    // The write that tells the group's schedule the change is coming fails, so the first
    // schedule has the change written down and nobody has made it.
    stop_writing(&r, "NEW.key LIKE '%beta%'").await;
    r.pass(LOOK).await;
    assert_eq!(r.setting().await, "20%");

    take_over(&r).await;

    let running = |step| ("running".to_owned(), step);
    assert_eq!(states_and_steps(&r).await, [running(2), running(1)]);
    assert_eq!(steps_made(&r).await, ["20%", "60%", "40%"]);
}

// A restart, and a plugin that is off: IOF-208, IOF-209.

#[tokio::test]
async fn a_schedule_goes_on_after_the_server_restarts() {
    let r = rollout().await;
    r.create(&[(50, 60), (100, 0)], 100, None).await;
    let taken = r.taken_in().await;
    r.report_all(&taken, FlagState::Confirmed).await;
    r.pass(30_000).await;

    let again = Rollout {
        install: r.install.restarted().await,
        operator: r.operator.clone(),
    };
    assert_eq!(again.schedule().await["step"], 1);
    again.pass(30_000).await;

    assert_eq!(again.setting().await, "100%");
    assert_eq!(again.schedule().await["step"], 2);
}

#[tokio::test]
async fn a_schedule_waits_while_the_plugin_is_off_and_goes_on_when_it_is_on() {
    let r = rollout().await;
    r.create(&[(50, 60), (100, 0)], 0, None).await;

    r.install.enable("rollout-schedules", false).await;
    r.pass(10 * MINUTE).await;
    assert_eq!(r.setting().await, "50%");
    // With the plugin off nothing of it answers.
    let (status, _) = r.act(&r.operator, "list", json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    r.install.enable("rollout-schedules", true).await;
    r.install.plugins.run_due().await;
    assert_eq!(r.setting().await, "100%");
}

/// Renaming the project changes nothing of its schedules and schedule templates, and the plugin is
/// not started again. A new project of the old name has none of them (IOF-386).
#[tokio::test]
async fn a_schedule_and_a_schedule_template_go_on_in_their_project_under_its_new_name() {
    let r = rollout().await;
    r.ok("schedule-template-create", standard()).await;
    r.create(&[(50, 60), (100, 0)], 0, None).await;
    let generation = || async {
        let row: (i64, i64) = sqlx::query_as("SELECT generation, started FROM plugins")
            .fetch_one(r.install.pool.raw())
            .await
            .unwrap();
        row
    };
    let before = generation().await;
    let in_main = |token: String, action: &'static str| {
        let install = &r.install;
        async move {
            let path = format!("/v1/plugins/rollout-schedules/actions/{action}");
            let (status, answer) = install
                .call(&token, "main", Method::POST, &path, Some(json!({})))
                .await;
            assert_eq!(status, StatusCode::OK, "{action}: {answer}");
            answer
        }
    };

    let (status, answer) = r
        .install
        .call(
            &r.install.root,
            "default",
            Method::PUT,
            "/v1/projects/default/name",
            Some(json!({"name": "main"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{answer}");

    let listed = in_main(r.operator.clone(), "list").await;
    assert_eq!(listed["schedules"][0]["project"], "main", "{listed}");
    assert_eq!(listed["schedules"][0]["state"], "running");
    assert_eq!(
        in_main(r.operator.clone(), "schedule-template-list").await,
        json!({"schedule_templates": [standard_listed(&[])]})
    );
    r.pass(MINUTE).await;
    let (_, flags) = r
        .install
        .call(&r.install.root, "main", Method::GET, "/v1/flags", None)
        .await;
    let flag = flags["flags"]
        .as_array()
        .unwrap()
        .iter()
        .find(|flag| flag["name"] == FLAG)
        .unwrap();
    assert_eq!(flag["settings"]["all_devices"], "100%");
    assert_eq!(generation().await, before);

    r.install
        .ok(
            Method::POST,
            "/v1/projects",
            Some(json!({"name": "default"})),
        )
        .await;
    let mut both = grant();
    both["projects"] = json!(["main", "default"]);
    r.install.grant("rollout-schedules", both).await;
    r.install.plugins.run_due().await;
    let in_default = |action: &'static str| {
        let install = &r.install;
        async move {
            let path = format!("/v1/plugins/rollout-schedules/actions/{action}");
            let (status, answer) = install
                .call(
                    &install.root,
                    "default",
                    Method::POST,
                    &path,
                    Some(json!({})),
                )
                .await;
            assert_eq!(status, StatusCode::OK, "{action}: {answer}");
            answer
        }
    };
    assert_eq!(in_default("list").await, json!({"schedules": []}));
    assert_eq!(
        in_default("schedule-template-list").await,
        json!({"schedule_templates": []})
    );
}

#[tokio::test]
async fn nothing_of_schedules_is_there_until_the_plugin_is_installed_and_on() {
    let install = Install::new().await;
    let operator = key(&install, "oli", "project_admin").await;
    let path = "/v1/plugins/rollout-schedules/actions/list";

    let (status, _) = install
        .call(&operator, "default", Method::POST, path, Some(json!({})))
        .await;

    assert_eq!(status, StatusCode::NOT_FOUND);
    let listed = install.ok(Method::GET, "/v1/plugins", None).await;
    assert_eq!(listed["plugins"], json!([]));
}

// Schedule templates: design/rollout-schedules/decisions/2026-12-18-schedule-template-create-edit.md.

/// The schedule template `standard`: two steps, a share that must confirm and a revert limit.
fn standard() -> Value {
    json!({
        "name": "standard",
        "steps": [{"percent": 10, "wait_seconds": 60}, {"percent": 100, "wait_seconds": 0}],
        "confirmed_percent": 90,
        "revert_limit": 2,
    })
}

/// `standard` as `schedule-template-list` lists it, with the flag templates whose rollout
/// chooses it.
fn standard_listed(chosen_in: &[&str]) -> Value {
    let mut listed = standard();
    listed["chosen_in"] = json!(chosen_in);
    listed
}

const ROLLOUT: &str = "/v1/flags/new_ui/attachments/rollout-schedules/rollout";

/// Sets the flag's rollout to name `schedule_template`, or answers why it is refused.
async fn rollout_names(r: &Rollout, schedule_template: &str) -> (StatusCode, Value) {
    let body = json!({"schedule_template": schedule_template});
    r.install.send(Method::PUT, ROLLOUT, Some(body)).await
}

impl Rollout {
    async fn refused(&self, action: &str, body: Value) -> String {
        let (status, answer) = self.act(&self.operator, action, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{action}: {answer}");
        answer["error"].as_str().unwrap().to_owned()
    }
}

#[tokio::test]
async fn a_schedule_template_is_created_listed_edited_and_removed() {
    let r = rollout().await;
    assert_eq!(
        r.ok("schedule-template-list", json!({})).await,
        json!({"schedule_templates": []})
    );
    let made = r.ok("schedule-template-create", standard()).await;
    assert_eq!(made, standard());
    assert_eq!(
        r.ok("schedule-template-list", json!({})).await,
        json!({"schedule_templates": [standard_listed(&[])]})
    );
    // A name is created once, and edited with schedule-template-edit.
    let again = r.refused("schedule-template-create", standard()).await;
    assert!(
        again.contains("already a schedule template named \"standard\""),
        "{again}"
    );

    let mut changed = standard();
    changed["steps"] = json!([{"percent": 50, "wait_seconds": 3600}]);
    changed["revert_limit"] = Value::Null;
    r.ok("schedule-template-edit", changed.clone()).await;
    let listed = r.ok("schedule-template-list", json!({})).await;
    assert_eq!(listed["schedule_templates"][0]["steps"], changed["steps"]);
    assert_eq!(listed["schedule_templates"][0]["revert_limit"], Value::Null);
    let mut other = standard();
    other["name"] = json!("other");
    let missing = r.refused("schedule-template-edit", other).await;
    assert!(
        missing.contains("no schedule template is named \"other\""),
        "{missing}"
    );

    // What is not a schedule is not a schedule template either.
    for (wrong, says) in [
        (json!({"steps": []}), "at least one step"),
        (
            json!({"steps": [{"percent": 101, "wait_seconds": 0}]}),
            "0 to 100",
        ),
        (json!({"confirmed_percent": 101}), "confirmed_percent"),
        (json!({"name": "a b"}), "a schedule template's name"),
    ] {
        let mut body = standard();
        body["name"] = json!("wrong");
        for (key, value) in wrong.as_object().unwrap() {
            body[key] = value.clone();
        }
        let refused = r.refused("schedule-template-create", body).await;
        assert!(refused.contains(says), "{refused}");
    }

    r.ok("schedule-template-delete", json!({"name": "standard"}))
        .await;
    assert_eq!(
        r.ok("schedule-template-list", json!({})).await,
        json!({"schedule_templates": []})
    );
    let gone = r
        .refused("schedule-template-delete", json!({"name": "standard"}))
        .await;
    assert!(
        gone.contains("no schedule template is named \"standard\""),
        "{gone}"
    );
    // Schedule templates are no schedules.
    assert_eq!(r.ok("list", json!({})).await, json!({"schedules": []}));
}

#[tokio::test]
async fn a_schedule_created_from_a_schedule_template_keeps_its_steps_when_the_schedule_template_is_edited()
 {
    let r = rollout().await;
    r.ok("schedule-template-create", standard()).await;
    let created = r
        .ok(
            "create",
            json!({"flag": FLAG, "schedule_template": "standard"}),
        )
        .await;
    assert_eq!(created["schedule_template"], "standard");
    assert_eq!(created["steps"], standard()["steps"]);
    assert_eq!(created["confirmed_percent"], 90);
    assert_eq!(created["revert_limit"], 2);
    assert_eq!(r.setting().await, "10%");

    // Editing or removing the schedule template changes no schedule created from it.
    let mut changed = standard();
    changed["steps"] = json!([{"percent": 1, "wait_seconds": 1}]);
    r.ok("schedule-template-edit", changed).await;
    r.ok("schedule-template-delete", json!({"name": "standard"}))
        .await;
    let schedule = r.schedule().await;
    assert_eq!(schedule["steps"], standard()["steps"]);
    assert_eq!(schedule["schedule_template"], "standard");
    r.report_all(&r.taken_in().await, FlagState::Confirmed)
        .await;
    r.pass(MINUTE).await;
    assert_eq!(r.setting().await, "100%");
}

#[tokio::test]
async fn a_create_that_names_a_schedule_template_gives_nothing_of_its_own() {
    let r = rollout().await;
    r.ok("schedule-template-create", standard()).await;
    for extra in [
        json!({"steps": [{"percent": 50, "wait_seconds": 0}]}),
        json!({"confirmed_percent": 0}),
        json!({"revert_limit": 5}),
    ] {
        let mut body = json!({"flag": FLAG, "schedule_template": "standard"});
        for (key, value) in extra.as_object().unwrap() {
            body[key] = value.clone();
        }
        let refused = r.refused("create", body).await;
        assert!(refused.contains("names a schedule template"), "{refused}");
    }
    let unknown = r
        .refused("create", json!({"flag": FLAG, "schedule_template": "fast"}))
        .await;
    assert!(
        unknown.contains("no schedule template is named \"fast\""),
        "{unknown}"
    );
    // Steps given still need their share, as before schedule templates.
    let share = r
        .refused(
            "create",
            json!({"flag": FLAG, "steps": [{"percent": 50, "wait_seconds": 0}]}),
        )
        .await;
    assert!(share.contains("confirmed_percent"), "{share}");
    assert_eq!(r.ok("list", json!({})).await, json!({"schedules": []}));
    assert_eq!(r.setting().await, Value::Null);
}

#[tokio::test]
async fn a_create_with_neither_steps_nor_a_schedule_template_uses_the_one_its_flags_rollout_names()
{
    let r = rollout().await;
    r.ok("schedule-template-create", standard()).await;
    let bare = json!({"flag": FLAG});

    let none = r.refused("create", bare.clone()).await;
    assert!(
        none.contains(
            "give steps or a schedule template: the flag's rollout names no schedule template"
        ),
        "{none}"
    );
    // A rollout naming a schedule template the project lacks is refused when it is set.
    let (status, answer) = rollout_names(&r, "fast").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
    assert!(
        answer["error"]
            .as_str()
            .unwrap()
            .contains("refuses the attachment \"rollout\": no schedule template is named \"fast\""),
        "{answer}"
    );
    assert_eq!(r.setting().await, Value::Null);

    let (status, answer) = rollout_names(&r, "standard").await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{answer}");
    let created = r.ok("create", bare.clone()).await;
    assert_eq!(created["schedule_template"], "standard");
    assert_eq!(created["steps"], standard()["steps"]);
    assert_eq!(r.setting().await, "10%");

    // Steps or a schedule template given win over the rollout.
    let mut slow = standard();
    slow["name"] = json!("slow");
    slow["steps"] = json!([{"percent": 5, "wait_seconds": 600}]);
    r.ok("schedule-template-create", slow).await;
    r.on_flag("stop").await;
    let created = r
        .ok("create", json!({"flag": FLAG, "schedule_template": "slow"}))
        .await;
    assert_eq!(created["schedule_template"], "slow");
    assert_eq!(r.setting().await, "5%");

    // A schedule template removed after the rollout named it is found missing at the create.
    r.on_flag("stop").await;
    r.ok("schedule-template-delete", json!({"name": "standard"}))
        .await;
    let gone = r.refused("create", bare).await;
    assert!(
        gone.contains(
            "the flag's rollout names \"standard\", and no schedule template is named \"standard\""
        ),
        "{gone}"
    );
}

/// A flag template's rollout is checked when the template is saved, a flag made from it
/// shows it, and a bare create of that flag uses it (IOF-403).
#[tokio::test]
async fn a_flag_made_from_a_template_with_a_rollout_is_created_a_schedule_from_it() {
    let r = rollout().await;
    r.ok("schedule-template-create", standard()).await;
    let rollout = |name: &str| {
        json!([{"plugin": "rollout-schedules", "name": "rollout",
                "value": {"schedule_template": name}}])
    };
    let (status, answer) = r
        .install
        .send(
            Method::POST,
            "/v1/flag-templates",
            Some(json!({"name": "staged", "attachments": rollout("fast")})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
    assert!(
        answer["error"]
            .as_str()
            .unwrap()
            .contains("the plugin \"rollout-schedules\" refuses the attachment \"rollout\": no schedule template is named \"fast\""),
        "{answer}"
    );

    let made = r
        .install
        .ok(
            Method::POST,
            "/v1/flag-templates",
            Some(json!({"name": "staged", "attachments": rollout("standard")})),
        )
        .await;
    assert_eq!(made["attachments"][0]["title"], "Rollout");
    assert_eq!(
        made["attachments"][0]["value"],
        json!({"schedule_template": "standard"})
    );
    r.install
        .ok(
            Method::POST,
            "/v1/flags",
            Some(json!({"name": "staged_ui", "template": "staged"})),
        )
        .await;
    for device in DEVICES {
        report(&r.install, device, vec![]).await;
    }
    let flag = r.install.ok(Method::GET, "/v1/flags/staged_ui", None).await;
    assert_eq!(
        flag["attachments"][0]["value"],
        json!({"schedule_template": "standard"})
    );

    let created = r.ok("create", json!({"flag": "staged_ui"})).await;
    assert_eq!(created["schedule_template"], "standard");
    assert_eq!(created["steps"], standard()["steps"]);

    // The list says which flag templates choose each schedule template, from the plugin's
    // own attachment, so no one else need read it.
    r.install
        .ok(
            Method::POST,
            "/v1/flag-templates",
            Some(json!({"name": "bare"})),
        )
        .await;
    assert_eq!(
        r.ok("schedule-template-list", json!({})).await,
        json!({"schedule_templates": [standard_listed(&["staged"])]})
    );
    // A rollout whose schedule template is deleted since names one that is missing.
    r.ok("schedule-template-delete", json!({"name": "standard"}))
        .await;
    assert_eq!(
        r.ok("schedule-template-list", json!({})).await,
        json!({"schedule_templates": [], "missing": [{"name": "standard", "chosen_in": ["staged"]}]})
    );
}

#[tokio::test]
async fn schedule_template_for_answers_the_schedule_template_a_bare_create_would_use_or_why_none() {
    let r = rollout().await;
    r.ok("schedule-template-create", standard()).await;
    let asked = json!({"flag": FLAG});

    let none = r.ok("schedule-template-for", asked.clone()).await;
    assert_eq!(none["schedule_template"], Value::Null);
    assert!(
        none["reason"]
            .as_str()
            .unwrap()
            .contains("the flag's rollout names no schedule template"),
        "{none}"
    );

    assert_eq!(
        rollout_names(&r, "standard").await.0,
        StatusCode::NO_CONTENT
    );
    let found = r.ok("schedule-template-for", asked.clone()).await;
    assert_eq!(
        found,
        json!({"schedule_template": standard(), "reason": null})
    );
    // A create with neither takes the same one.
    let created = r.ok("create", asked).await;
    assert_eq!(created["schedule_template"], "standard");

    let missing = r
        .refused("schedule-template-for", json!({"flag": "nothing"}))
        .await;
    assert!(missing.contains("no flag is named"), "{missing}");

    // It changes nothing: a reader asks it, and the change log does not hear of it.
    let viewer = key(&r.install, "eve", "viewer").await;
    let (status, answer) = r
        .act(&viewer, "schedule-template-for", json!({"flag": FLAG}))
        .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["schedule_template"]["name"], "standard");
    let log = r.install.log("/v1/change-log").await;
    assert!(
        !log.iter()
            .any(|(_, _, _, detail)| detail["action"] == "schedule-template-for"),
        "{log:?}"
    );
}

/// The plugin attaches a rollout, whose schedule template is chosen from
/// `schedule-template-list`, and has no settings: no flag field is read (IOF-403).
#[tokio::test]
async fn the_plugin_attaches_a_rollout_and_reads_no_flag_field() {
    let r = rollout().await;
    let shown = r.install.show("rollout-schedules").await;
    assert_eq!(shown["settings_schema"], json!([]));
    let attachments = shown["attachments"].as_array().unwrap();
    assert_eq!(attachments.len(), 1);
    assert_eq!(attachments[0]["name"], "rollout");
    assert_eq!(attachments[0]["title"], "Rollout");
    let schedule_template = &attachments[0]["schema"]["properties"]["schedule_template"];
    assert_eq!(
        schedule_template["iof-choices"]["action"],
        "schedule-template-list"
    );
    assert_eq!(
        attachments[0]["schema"]["required"],
        json!(["schedule_template"])
    );
}

/// A schedule is created and a schedule template edited, under these names alone: the
/// actions offered, which the MCP server makes its tools of, are the new ones, and an old
/// name is no action of the plugin.
#[tokio::test]
async fn the_actions_say_create_and_schedule_template_and_the_old_names_are_gone() {
    let r = rollout().await;
    let (status, answer) = r
        .install
        .call(
            &r.operator,
            "default",
            Method::GET,
            "/v1/plugin-actions",
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let mut named: Vec<&str> = answer["actions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|action| action["plugin"] == "rollout-schedules")
        .map(|action| action["name"].as_str().unwrap())
        .collect();
    named.sort_unstable();
    assert_eq!(
        named,
        [
            "create",
            "edit",
            "list",
            "pause",
            "resume",
            "schedule-template-create",
            "schedule-template-delete",
            "schedule-template-edit",
            "schedule-template-for",
            "schedule-template-list",
            "stop",
        ]
    );
    for old in [
        "start",
        "preset-new",
        "preset-set",
        "preset-remove",
        "preset-list",
        "preset-for",
        "schedule-template-remove",
    ] {
        let (status, answer) = r.act(&r.operator, old, json!({"flag": FLAG})).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{old}: {answer}");
        assert!(
            answer["error"]
                .as_str()
                .unwrap()
                .contains(&format!("has the action \"{old}\"")),
            "{old}: {answer}"
        );
    }
}

/// `schedule-template-for` is offered on a flag's page, takes the flag alone and says it changes nothing,
/// so the web UI asks it without a confirmation (IOF-393).
#[tokio::test]
async fn schedule_template_for_is_described_as_a_flag_action_that_changes_nothing() {
    let r = rollout().await;
    let (status, answer) = r
        .install
        .call(
            &r.operator,
            "default",
            Method::GET,
            "/v1/plugin-actions",
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let described = answer["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|action| action["name"] == "schedule-template-for")
        .unwrap_or_else(|| panic!("{answer}"));
    assert_eq!(described["applies_to"], "flag");
    assert_eq!(described["changes"], false);
    assert_eq!(described["needs"], "reading");
    assert_eq!(described["input"]["required"], json!(["flag"]));
    let taken: Vec<&String> = described["input"]["properties"]
        .as_object()
        .unwrap()
        .keys()
        .collect();
    assert_eq!(taken, ["flag"]);
    let answered: Vec<&String> = described["result"]["properties"]
        .as_object()
        .unwrap()
        .keys()
        .collect();
    assert_eq!(answered, ["reason", "schedule_template"]);
}

/// A name of a schedule template that is there takes its choices from `schedule-template-list`, so each surface
/// offers the project's schedule templates, and the plugin still refuses one it does not hold: the
/// server does not check a value against the choices (IOF-393).
#[tokio::test]
async fn a_schedule_template_that_is_there_is_chosen_from_schedule_template_list_and_the_plugin_refuses_others()
 {
    let r = rollout().await;
    let (status, answer) = r
        .install
        .call(
            &r.operator,
            "default",
            Method::GET,
            "/v1/plugin-actions",
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let choices = |action: &str, property: &str| {
        answer["actions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|described| described["name"] == action)
            .unwrap_or_else(|| panic!("{answer}"))["input"]["properties"][property]["iof-choices"]
            .clone()
    };
    let listed = json!({"action": "schedule-template-list", "list": "schedule_templates", "value": "name",
                        "label": "name"});
    assert_eq!(choices("create", "schedule_template"), listed);
    assert_eq!(choices("schedule-template-edit", "name"), listed);
    assert_eq!(choices("schedule-template-delete", "name"), listed);
    assert_eq!(choices("schedule-template-create", "name"), Value::Null);

    r.ok("schedule-template-create", standard()).await;
    assert_eq!(
        r.ok("schedule-template-list", json!({})).await["schedule_templates"][0]["name"],
        "standard"
    );
    let unknown = r
        .refused("create", json!({"flag": FLAG, "schedule_template": "fast"}))
        .await;
    assert!(
        unknown.contains("no schedule template is named \"fast\""),
        "{unknown}"
    );
    let unknown = r
        .refused("schedule-template-delete", json!({"name": "fast"}))
        .await;
    assert!(
        unknown.contains("no schedule template is named \"fast\""),
        "{unknown}"
    );
}

#[tokio::test]
async fn managing_schedule_templates_needs_a_project_admin() {
    let r = rollout().await;
    let viewer = key(&r.install, "eve", "viewer").await;
    let own = key(&r.install, "owen", "editor").await;
    for token in [&viewer, &own] {
        for (action, body) in [
            ("schedule-template-create", standard()),
            ("schedule-template-edit", standard()),
            ("schedule-template-delete", json!({"name": "standard"})),
        ] {
            let (status, answer) = r.act(token, action, body).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{action}: {answer}");
        }
    }
    let (_, answer) = r.act(&own, "schedule-template-create", standard()).await;
    assert_eq!(
        answer["error"],
        "this needs a project admin, and the key \"owen\" is an editor"
    );
    // Anyone who may read devices reads them, and a connector does not.
    let (status, _) = r.act(&viewer, "schedule-template-list", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = r
        .act(&r.install.connector, "schedule-template-list", json!({}))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // The change log names who made it, with no flag.
    r.ok("schedule-template-create", standard()).await;
    let log = r.install.log("/v1/change-log").await;
    let (by, _, _, detail) = log
        .iter()
        .find(|(_, _, action, _)| action == "plugin_action")
        .unwrap();
    assert_eq!(by, "oli");
    assert_eq!(
        detail,
        &json!({"plugin": "rollout-schedules", "action": "schedule-template-create", "flag": null, "group": null})
    );
}

// Hooks and permissions: IOF-215, IOF-236.

async fn hook_that(install: &Install, answer: Value) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(matchers::method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(answer))
        .mount(&server)
        .await;
    let body = json!({"url": server.uri(), "timeout_ms": 5000, "on_no_answer": "deny"});
    install
        .ok(Method::POST, "/v1/decision-hooks", Some(body))
        .await;
    server
}

#[tokio::test]
async fn a_step_that_a_decision_hook_denies_does_not_take_effect_and_pauses_the_schedule() {
    let r = rollout().await;
    let hook = hook_that(&r.install, json!({"allow": true})).await;
    r.create(&[(10, 0), (50, 0)], 0, None).await;
    assert_eq!(r.setting().await, "10%");

    hook.reset().await;
    Mock::given(matchers::method("POST"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"allow": false, "reason": "release freeze"})),
        )
        .mount(&hook)
        .await;
    r.pass(LOOK).await;

    assert_eq!(r.setting().await, "10%");
    let paused = r.schedule().await;
    assert_eq!(paused["state"], "paused");
    let reason = paused["reason"].as_str().unwrap();
    assert!(
        reason.contains("the step to 50% was refused") && reason.contains("release freeze"),
        "{reason}"
    );
}

#[tokio::test]
async fn a_first_step_that_a_decision_hook_denies_creates_no_schedule() {
    let r = rollout().await;
    hook_that(
        &r.install,
        json!({"allow": false, "reason": "release freeze"}),
    )
    .await;

    let body = json!({"flag": FLAG, "steps": [{"percent": 10, "wait_seconds": 0}],
                      "confirmed_percent": 0});
    let (status, answer) = r.act(&r.operator, "create", body).await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        answer["error"].as_str().unwrap().contains("release freeze"),
        "{answer}"
    );
    assert_eq!(r.ok("list", json!({})).await, json!({"schedules": []}));
    assert_eq!(r.setting().await, Value::Null);
}

#[tokio::test]
async fn managing_a_schedule_needs_what_setting_the_flag_needs() {
    let r = rollout().await;
    r.install
        .ok(Method::POST, "/v1/groups", Some(json!({"name": "beta"})))
        .await;
    let viewer = key(&r.install, "eve", "viewer").await;
    let own = key(&r.install, "owen", "editor").await;
    let all = json!({"flag": FLAG, "steps": [{"percent": 10, "wait_seconds": 0}],
                     "confirmed_percent": 0});
    let group = json!({"flag": FLAG, "group": "beta", "steps": [{"percent": 10, "wait_seconds": 0}],
                       "confirmed_percent": 0});

    // A viewer reads the schedules and manages none, and a connector does neither.
    for action in ["create", "pause", "resume", "stop"] {
        let (status, answer) = r.act(&viewer, action, all.clone()).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{action}: {answer}");
    }
    let (status, _) = r.act(&viewer, "list", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = r.act(&r.install.connector, "list", json!({})).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // An editor who does not own the flag has none of its schedules.
    let (status, answer) = r.act(&own, "create", all.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    assert!(answer["error"].as_str().unwrap().contains(FLAG));
    assert_eq!(r.setting().await, Value::Null);
    // Once it owns it, it does.
    let keys = r.install.ok(Method::GET, "/v1/keys", None).await;
    let owen = keys["keys"]
        .as_array()
        .unwrap()
        .iter()
        .find(|key| key["name"] == "owen")
        .unwrap()["id"]
        .clone();
    let owners = format!("/v1/flags/{FLAG}/owners/key/{owen}");
    r.install.ok(Method::PUT, &owners, None).await;
    let (status, answer) = r.act(&own, "create", group.clone()).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let (status, _) = r
        .act(&own, "pause", json!({"flag": FLAG, "group": "beta"}))
        .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn a_plugin_without_the_role_for_a_step_pauses_instead_of_changing_anything() {
    let mut viewer = grant();
    viewer["role"] = json!("viewer");
    let r = rollout_with(viewer).await;

    let body = json!({"flag": FLAG, "steps": [{"percent": 10, "wait_seconds": 0}],
                      "confirmed_percent": 0});
    let (status, answer) = r.act(&r.operator, "create", body).await;

    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
    assert!(
        answer["error"].as_str().unwrap().contains("flags.set-all"),
        "{answer}"
    );
    assert_eq!(r.setting().await, Value::Null);
}

// Settings and status, and events.

#[tokio::test]
async fn each_schedules_step_and_why_it_waits_are_in_the_plugins_status() {
    let r = rollout().await;
    r.create(&[(50, 3600), (100, 0)], 90, None).await;
    r.pass(LOOK).await;

    let shown = r.install.show("rollout-schedules").await;
    assert_eq!(shown["state"], "running");
    let status = shown["status"].as_array().unwrap();
    assert_eq!(
        status[0],
        json!({"label": "schedules", "value": "1 running, 0 paused, 0 stopped, 0 done"})
    );
    assert_eq!(status[1]["label"], "default: new_ui for all devices");
    let value = status[1]["value"].as_str().unwrap();
    assert!(
        value.starts_with("running, step 1 of 2 (50%), waiting out the step's wait of 3600 s"),
        "{value}"
    );
}

#[tokio::test]
async fn a_schedule_tells_of_its_steps_pauses_and_stops_as_events() {
    let r = rollout().await;
    let listener = json!({"projects": ["default"], "events": ["plugin"], "storage_bytes": 65536});
    r.install.probe("listener", listener, json!({})).await;
    r.create(&[(50, 0), (100, 0)], 0, None).await;
    r.pass(LOOK).await;
    r.on_flag("pause").await;
    r.on_flag("resume").await;
    r.on_flag("stop").await;
    r.install.plugins.run_due().await;

    let heard = r.install.status("listener", "events").await.unwrap();
    let types: Vec<&str> = heard
        .lines()
        .map(|line| line.split(' ').next().unwrap())
        .collect();
    assert_eq!(
        types,
        [
            "plugin.rollout-schedules.created",
            "plugin.rollout-schedules.step",
            "plugin.rollout-schedules.paused",
            "plugin.rollout-schedules.resumed",
            "plugin.rollout-schedules.stopped",
        ]
    );
    assert!(
        heard.lines().nth(1).unwrap().contains("\"percent\":100"),
        "{heard}"
    );
}
