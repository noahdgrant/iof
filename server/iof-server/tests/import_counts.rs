//! How many devices an import turns each flag on and off for, said before it is made
//! (IOF-320). See "The counts" in `design/import.md`.

use std::collections::BTreeMap;

use axum::http::{Method, StatusCode};
use serde_json::{Map, Value, json};

use iof_protocol::flag_set::{Limit, listed_on};
use iof_protocol::report::{Declared, FlagState, Full, Report, RevertReason, State};
use iof_server::config::SignerConfig;
use iof_server::sets::check_in;
use iof_server::signer::Signer;

// The support is shared with the tests of plugins, which use all of it.
#[allow(dead_code)]
#[path = "support/plugins.rs"]
mod support;
use support::Install;

const COUNTS: &str = "/v1/import/preview/counts";

/// A device as it reports itself, with the flags it declares and what it says of each.
#[derive(Clone)]
struct Device {
    id: String,
    firmware: &'static str,
    hardware: &'static str,
    declares: Vec<(String, Option<FlagState>)>,
}

impl Device {
    fn new(id: &str, firmware: &'static str, declares: &[&str]) -> Self {
        Self {
            id: id.to_owned(),
            firmware,
            hardware: "B",
            declares: declares
                .iter()
                .map(|flag| ((*flag).to_owned(), None))
                .collect(),
        }
    }

    fn report(&self) -> Report {
        let declared = self.declares.iter().map(|(name, _)| Declared {
            name: name.clone(),
            restart: false,
        });
        let states = self.declares.iter().filter_map(|(name, state)| {
            let state = (*state)?;
            let reverted = state == FlagState::Reverted;
            Some(State {
                name: name.clone(),
                state,
                waiting_for_restart: false,
                revert_reason: reverted.then_some(RevertReason::Reset),
                revert_number: reverted.then_some(1),
                confirmed_by_condition: false,
            })
        });
        Report {
            version: (1, 0),
            device_id: self.id.clone(),
            sequence: 1,
            held_set: None,
            full: Some(Full {
                firmware_version: self.firmware.to_owned(),
                hardware_revision: self.hardware.to_owned(),
                declared: declared.collect(),
            }),
            states: states.collect(),
            refusal: None,
            key_ids: Some(vec![1]),
            fields: None,
            take: None,
        }
    }

    /// Checks in, and gives the flags of `flags` its set then turns on for its firmware.
    async fn runs(
        &self,
        install: &Install,
        signer: &Signer,
        first: bool,
        flags: &[String],
    ) -> Vec<bool> {
        install.advance(1);
        let now = install.now.load(std::sync::atomic::Ordering::SeqCst);
        let report = first.then(|| self.report());
        let (pool, id) = (&install.pool, self.id.as_str());
        check_in(pool, Some(signer), "default", id, report.as_ref(), now)
            .await
            .unwrap();
        let set: Option<Vec<u8>> = sqlx::query_scalar(
            "SELECT bytes FROM device_sets WHERE project = 'default' AND device_id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .unwrap();
        let admits = |limits: Vec<Limit>| {
            limits.is_empty() || limits.iter().any(|limit| limit.admits(self.firmware))
        };
        let on = |flag: &String| {
            let listed = listed_on(set.as_ref()?, flag).unwrap();
            listed.map(admits)
        };
        flags.iter().map(|flag| on(flag).unwrap_or(false)).collect()
    }
}

fn signer(install: &Install) -> Signer {
    Signer::open(&SignerConfig::File {
        path: install.dir.path().join("signing.pem"),
        key_id: 1,
    })
    .unwrap()
}

/// What each device runs of each flag once all have checked in.
async fn fleet_runs(
    install: &Install,
    signer: &Signer,
    devices: &[Device],
    first: bool,
    flags: &[String],
) -> Vec<Vec<bool>> {
    let mut runs = Vec::new();
    for device in devices {
        runs.push(device.runs(install, signer, first, flags).await);
    }
    runs
}

/// The counts of `file` by flag, as how many it turns on and off for.
fn turns(answer: &Value) -> BTreeMap<String, (u64, u64)> {
    let flags = answer["flags"].as_array().unwrap().iter();
    flags
        .map(|counted| {
            let effect = &counted["effect"];
            let of = |count: &str| effect[count].as_u64().unwrap();
            let flag = counted["flag"].as_str().unwrap().to_owned();
            (flag, (of("turns_on"), of("turns_off")))
        })
        .collect()
}

/// Numbers that differ and are the same in each run, by xorshift.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, end: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % end
    }

    fn one_in(&mut self, times: u64) -> bool {
        self.below(times) == 0
    }

    fn of<T: Copy>(&mut self, given: &[T]) -> T {
        given[self.below(given.len() as u64) as usize]
    }
}

const FLAGS: u64 = 7;
const GROUPS: u64 = 4;
const DEVICES: u64 = 25;
const SITES: [&str; 3] = ["oslo", "bergen", "lab"];
const VERSIONS: [&str; 6] = ["0.9.0", "1.0.0-rc.1", "1.0.0", "1.0.0+b2", "1.5.0", "2.0.0"];

fn any_fleet(numbers: &mut Numbers) -> Vec<Device> {
    const STATES: [Option<FlagState>; 6] = [
        None,
        None,
        Some(FlagState::Off),
        Some(FlagState::OnTrial),
        Some(FlagState::Confirmed),
        Some(FlagState::Reverted),
    ];
    (0..DEVICES)
        .map(|number| Device {
            id: format!("d{number}"),
            firmware: numbers.of(&["1.0.0", "1.5.0", "2.0.0-rc.1", "2.0.0", "nightly"]),
            hardware: numbers.of(&["A", "B"]),
            declares: (0..FLAGS)
                .filter_map(|flag| {
                    let state = numbers.of(&STATES);
                    (!numbers.one_in(5)).then(|| (format!("f{flag}"), state))
                })
                .collect(),
        })
        .collect()
}

fn any_condition(numbers: &mut Numbers) -> Value {
    let version = numbers.of(&VERSIONS);
    // Prefixes that LIKE would take as patterns, or as any case, hold the import's count to
    // the database's exact comparison.
    let prefixes = numbers.of(&[&["os"][..], &["o_", "berg"], &["OSLO", "la%"], &["lab"]]);
    match numbers.below(10) {
        0 => json!({"field": "site", "op": "equals", "value": numbers.of(&SITES)}),
        1 => json!({"field": "site", "op": "not_equals", "value": numbers.of(&SITES)}),
        2 => json!({"field": "site", "op": "in", "values": ["oslo", "bergen"]}),
        3 => json!({"field": "site", "op": "not_in", "values": ["oslo", "bergen"]}),
        4 => json!({"field": "modem", "op": "at_least", "value": version}),
        5 => json!({"field": "modem", "op": "below", "value": version}),
        6 => json!({"field": "modem", "op": "range", "min": "1.0.0-rc.1", "max": "1.5.0"}),
        7 => json!({"field": "firmware.version", "op": "at_least", "value": version}),
        8 => json!({"field": "site", "op": "starts_with", "values": prefixes}),
        _ => json!({"field": "firmware.version", "op": "below", "value": version}),
    }
}

fn any_group(numbers: &mut Numbers, name: String) -> Value {
    if numbers.one_in(3) {
        let devices = (0..DEVICES + 5).filter(|_| numbers.one_in(3));
        let devices: Vec<String> = devices.map(|number| format!("d{number}")).collect();
        return json!({"name": name, "devices": devices});
    }
    let conditions: Vec<Value> = (0..=numbers.below(2))
        .map(|_| any_condition(numbers))
        .collect();
    json!({"name": name, "conditions": conditions, "any": numbers.one_in(2)})
}

fn any_flag(numbers: &mut Numbers, name: String) -> Value {
    let mut flag = json!({"name": name});
    let state = numbers.of(&["", "", "", "active", "active", "kept", "dropped"]);
    if !state.is_empty() {
        flag["state"] = json!(state);
    }
    if !["kept", "dropped"].contains(&state) {
        let mut settings = Map::new();
        if numbers.one_in(2) {
            let value = numbers.of(&["on", "off", "0%", "30%", "70%", "100%"]);
            settings.insert("all_devices".to_owned(), json!(value));
        }
        let mut groups = Map::new();
        for group in 0..GROUPS {
            if numbers.one_in(3) {
                let value = json!(numbers.of(&["on", "on", "off", "50%"]));
                groups.insert(format!("g{group}"), value);
            }
        }
        let mut devices = Map::new();
        for device in 0..DEVICES + 5 {
            if numbers.one_in(8) {
                devices.insert(format!("d{device}"), json!(numbers.of(&["on", "off"])));
            }
        }
        settings.insert("groups".to_owned(), Value::Object(groups));
        settings.insert("devices".to_owned(), Value::Object(devices));
        flag["settings"] = Value::Object(settings);
        match numbers.below(8) {
            0 => flag["disabled"] = json!(true),
            1 => flag["frozen"] = json!(true),
            _ => {}
        }
    }
    if numbers.one_in(3) {
        let firmware = match numbers.below(3) {
            0 => json!([]),
            1 => json!([{"min": "1.5.0"}]),
            _ => json!([{"exact": "nightly"}, {"max": "1.0.0"}]),
        };
        let hardware = if numbers.one_in(3) {
            json!(["A"])
        } else {
            json!([])
        };
        flag["limits"] = json!({"firmware": firmware, "hardware": hardware});
    }
    flag
}

/// A file that changes some of everything.
fn any_file(numbers: &mut Numbers, all: bool) -> Value {
    let mut some = |count: u64, one_in: u64| -> Vec<u64> {
        (0..count)
            .filter(|_| all || numbers.one_in(one_in))
            .collect()
    };
    let (groups, flags, devices) = (some(GROUPS, 3), some(FLAGS, 3), some(DEVICES + 5, 6));
    let groups: Vec<Value> = groups
        .iter()
        .map(|group| any_group(numbers, format!("g{group}")))
        .collect();
    let flags: Vec<Value> = flags
        .iter()
        .map(|flag| any_flag(numbers, format!("f{flag}")))
        .collect();
    let devices: Vec<Value> = devices
        .iter()
        .map(|device| {
            let mut fields = Map::new();
            if numbers.one_in(2) {
                fields.insert("site".to_owned(), json!(numbers.of(&SITES)));
            }
            if numbers.one_in(2) {
                let modem = numbers.of(&["1.0.0-rc.1", "1.0.0", "1.6.0", "unknown"]);
                fields.insert("modem".to_owned(), json!(modem));
            }
            json!({"id": format!("d{device}"), "fields": fields})
        })
        .collect();
    json!({
        "version": 1,
        "fields": [{"on": "device", "name": "site", "must_be_known": true},
                   {"on": "device", "name": "modem", "version": true}],
        "groups": groups, "flags": flags, "devices": devices,
    })
}

/// The counts are what the devices' check-ins then give, whatever a file changes together,
/// a field that must be known among them:
/// settings at each level, limits, groups by list and by condition, the values that fill
/// them, and flags disabled, frozen, closed and reopened, with reverts beneath them.
#[tokio::test]
async fn the_counts_are_what_check_ins_give_once_the_file_is_imported() {
    let flags: Vec<String> = (0..FLAGS).map(|flag| format!("f{flag}")).collect();
    let (mut compared, mut on, mut off) = (0, 0, 0);
    for seed in 1..=3 {
        let mut numbers = Numbers(0x9E37_79B9_7F4A_7C15 ^ (seed << 32));
        let install = Install::new().await;
        let signer = signer(&install);
        let devices = any_fleet(&mut numbers);
        let mut before = vec![vec![false; flags.len()]; devices.len()];
        for step in 0..10 {
            let file = any_file(&mut numbers, step == 0);
            let (status, answer) = install
                .send(Method::POST, "/v1/import/preview", Some(file.clone()))
                .await;
            if status == StatusCode::BAD_REQUEST {
                // Such as a setting of a closed flag. Opens what no import does.
                for flag in &flags {
                    let path = format!("/v1/flags/{flag}");
                    let active = Some(json!({"state": "active"}));
                    for (method, way, body) in [
                        (Method::DELETE, "disable", None),
                        (Method::DELETE, "freeze", None),
                        (Method::PUT, "state", active),
                    ] {
                        install.send(method, &format!("{path}/{way}"), body).await;
                    }
                }
                before = fleet_runs(&install, &signer, &devices, false, &flags).await;
                continue;
            }
            assert_eq!(status, StatusCode::OK, "{answer}");
            let digest = answer["digest"].as_str().unwrap();
            let path = format!("{COUNTS}?expected={digest}");
            let counts = install.ok(Method::POST, &path, Some(file.clone())).await;
            install
                .ok(Method::POST, "/v1/import", Some(file.clone()))
                .await;

            // Nobody has checked in before the first, so it has no before.
            let after = fleet_runs(&install, &signer, &devices, step == 0, &flags).await;
            if step > 0 {
                let mut expected: BTreeMap<String, (u64, u64)> = BTreeMap::new();
                for (was, is) in before.iter().zip(&after) {
                    for (flag, name) in flags.iter().enumerate() {
                        let turned = expected.entry(name.clone()).or_default();
                        turned.0 += u64::from(is[flag] && !was[flag]);
                        turned.1 += u64::from(was[flag] && !is[flag]);
                    }
                }
                let counted = turns(&counts);
                for (flag, turned) in &expected {
                    // One that is not counted is one the file can't reach.
                    let counted = counted.get(flag).copied().unwrap_or_default();
                    assert_eq!(counted, *turned, "{flag}, step {step} of {seed}: {file}");
                }
                // The status of each flag says the same of the devices as they are.
                for (flag, name) in flags.iter().enumerate() {
                    let path = format!("/v1/flags/{name}/status");
                    let (status, answer) = install.send(Method::GET, &path, None).await;
                    if status == StatusCode::NOT_FOUND {
                        continue;
                    }
                    let on = after.iter().filter(|runs| runs[flag]).count();
                    assert_eq!(
                        answer["on_for"], on,
                        "{name}, step {step} of {seed}: {file}"
                    );
                }
                compared += 1;
                on += expected.values().map(|turned| turned.0).sum::<u64>();
                off += expected.values().map(|turned| turned.1).sum::<u64>();
            }
            before = after;
        }
    }
    // Not all of them were refused, or changed nothing.
    assert!(
        compared > 10 && on > 50 && off > 50,
        "{compared} {on} {off}"
    );
}

/// A project whose flags are set for the group `oslo`, whose devices have that `site`.
async fn with_a_site() -> Install {
    let install = Install::new().await;
    let file = json!({
        "version": 1,
        "fields": [{"on": "device", "name": "site"}],
        "groups": [{"name": "oslo", "match": {"site": "oslo"}}],
        "flags": [{"name": "radio", "settings": {"groups": {"oslo": "on"}}}, {"name": "beacon"}],
        "devices": [{"id": "d1", "fields": {"site": "oslo"}}],
    });
    install.ok(Method::POST, "/v1/import", Some(file)).await;
    let signer = signer(&install);
    for (id, firmware) in [("d1", "1.0.0"), ("d2", "1.0.0"), ("d3", "2.0.0")] {
        let device = Device::new(id, firmware, &["radio", "beacon", "sonar"]);
        device.runs(&install, &signer, true, &[]).await;
    }
    install
}

/// Moving d1 out of the group and d2 and d3 into it turns `radio` off and on, though the
/// file does not name it. A device that has not checked in is none yet.
#[tokio::test]
async fn a_flag_the_file_does_not_name_is_counted_where_its_groups_change() {
    let install = with_a_site().await;
    let file = json!({
        "version": 1,
        "flags": [{"name": "beacon", "description": "Only words"},
                  {"name": "sonar", "settings": {"groups": {"oslo": "on"}}}],
        "devices": [{"id": "d1", "fields": {"site": "lab"}}, {"id": "d2", "fields": {"site": "oslo"}},
                    {"id": "d3", "fields": {"site": "oslo"}}, {"id": "d4", "fields": {"site": "oslo"}}],
    });
    let log = install.log("/v1/change-log").await.len();

    let counts = install.ok(Method::POST, COUNTS, Some(file)).await;

    // Nothing else sets `radio` for the devices that come and go, and `sonar` is new.
    let effect = |on: u64, off: u64, kept_off_now: Value, kept_off_after: Value| {
        json!({
            "turns_on": on, "turns_off": off, "reverted": 0, "on_trial": 0,
            "not_yet_reported": off, "declaring": 3,
            "versions": [{"firmware_version": "1.0.0", "devices": 2},
                         {"firmware_version": "2.0.0", "devices": 1}],
            "kept_off_now": kept_off_now, "kept_off_after": kept_off_after,
        })
    };
    let unset = |devices: u64| json!([{"by": "no_setting", "devices": devices}]);
    let new = json!([{"by": "not_offered", "devices": 2}]);
    assert_eq!(
        counts,
        json!({"flags": [
            {"flag": "radio", "effect": effect(2, 1, unset(2), unset(1))},
            {"flag": "sonar", "effect": effect(2, 0, new, json!([]))},
        ]})
    );
    assert_eq!(install.log("/v1/change-log").await.len(), log);
}

#[tokio::test]
async fn a_file_that_reaches_no_device_has_no_flag_to_count() {
    let install = with_a_site().await;
    for file in [
        json!({"version": 1}),
        json!({"version": 1, "groups": [{"name": "new", "devices": ["d1"]}],
               "flags": [{"name": "new"}]}),
    ] {
        let counts = install.ok(Method::POST, COUNTS, Some(file)).await;
        assert_eq!(counts, json!({"flags": []}));
    }
}

/// Counting is refused to whoever may not import the file, and to one who may not read
/// devices, whatever the file holds.
#[tokio::test]
async fn only_a_caller_that_may_import_and_read_devices_is_told_the_counts() {
    let install = with_a_site().await;
    let roles = [
        ("blind", json!(["flags.set-all", "flags.set"])),
        ("closer", json!(["flags.close", "devices.read"])),
    ];
    for (name, permissions) in roles {
        let role = json!({"name": name, "permissions": permissions});
        install.ok(Method::POST, "/v1/roles", Some(role)).await;
    }
    let file =
        json!({"version": 1, "flags": [{"name": "radio", "settings": {"all_devices": "on"}}]});
    for (access, needed) in [
        (json!({"role": "blind"}), "devices.read"),
        (json!({"role": "closer"}), "flags.set-all"),
        (json!({"role": "viewer"}), "flags.create"),
        (json!({"role": "operator", "groups": ["oslo"]}), "limited"),
        (json!({"role": "operator", "own_flags": true}), "own"),
    ] {
        let mut key = access.clone();
        key["name"] = json!(access.to_string());
        key["kind"] = json!("operator");
        let key = install.ok(Method::POST, "/v1/keys", Some(key)).await;
        let key = key["key"].as_str().unwrap();
        let (status, answer) = install
            .call(key, "default", Method::POST, COUNTS, Some(file.clone()))
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{access}: {answer}");
        assert!(
            answer["error"].as_str().unwrap().contains(needed),
            "{access}: {answer}"
        );
        assert_eq!(answer.get("flags"), None);
    }
}

#[tokio::test]
async fn counts_held_to_a_dry_run_are_refused_once_the_project_changed() {
    let install = with_a_site().await;
    let file =
        json!({"version": 1, "flags": [{"name": "radio", "settings": {"all_devices": "on"}}]});
    let preview = install
        .ok(Method::POST, "/v1/import/preview", Some(file.clone()))
        .await;
    let held = format!("{COUNTS}?expected={}", preview["digest"].as_str().unwrap());
    let counts = install.ok(Method::POST, &held, Some(file.clone())).await;
    assert_eq!(turns(&counts)["radio"], (2, 0));

    install.set_all("radio", "off").await;
    let why = install
        .refused(StatusCode::CONFLICT, Method::POST, &held, Some(file))
        .await;
    assert!(why.contains("has changed since the dry run"), "{why}");
}

/// A fleet of several parts, whose group comes to hold every device and none by turns while
/// it is counted: the answer is of one of the two, and never some of each.
#[tokio::test]
async fn a_large_fleet_is_counted_whole_and_of_one_project_however_it_changes() {
    const COUNT: u64 = 12_001;
    let install = Install::new().await;
    let file = json!({
        "version": 1,
        "fields": [{"on": "device", "name": "site"}],
        "groups": [{"name": "new", "conditions": ["firmware.version<2.0.0"]}],
        "flags": [{"name": "radio", "settings": {"groups": {"new": "on"}}}],
    });
    install.ok(Method::POST, "/v1/import", Some(file)).await;
    let ids: Vec<String> = (0..COUNT).map(|number| format!("d{number:05}")).collect();
    sqlx::query(
        "INSERT INTO devices (id, first_check_in, last_check_in, firmware_version,
             hardware_revision, declared_flags)
         SELECT value, 1, 1, '1.0.0', 'B', '[[\"radio\",false]]' FROM json_each($1)",
    )
    .bind(json!(ids).to_string())
    .execute(&install.pool)
    .await
    .unwrap();
    let file = json!({"version": 1, "flags": [{"name": "radio", "disabled": true}]});
    let counts = install.ok(Method::POST, COUNTS, Some(file.clone())).await;
    assert_eq!(turns(&counts)["radio"], (0, COUNT));

    let counting = install.ok(Method::POST, COUNTS, Some(file));
    let changing = async {
        for end in ["0.1.0", "2.0.0", "0.1.0", "2.0.0", "0.1.0"] {
            let body = json!({"conditions": [format!("firmware.version<{end}")]});
            let path = "/v1/groups/new/match";
            install.ok(Method::PUT, path, Some(body)).await;
            tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        }
    };
    let (counts, ()) = tokio::join!(counting, changing);
    let off = turns(&counts)["radio"].1;
    assert!(off == 0 || off == COUNT, "{off}");
}

/// The counts of a file with a value outside its field's choices are refused at its line, as
/// its import is (IOF-401).
#[tokio::test]
async fn the_counts_of_a_file_with_a_value_outside_the_choices_are_refused_at_its_line() {
    let install = with_a_site().await;
    let list = json!({"choices": ["oslo", "bergen"]});
    install
        .ok(Method::PUT, "/v1/fields/device/site/choices", Some(list))
        .await;
    // The file is sent on one line.
    let file = json!({"version": 1, "devices": [{"id": "d2", "fields": {"site": "Oslo"}}]});
    let (status, answer) = install.send(Method::POST, COUNTS, Some(file)).await;
    let reason = "line 1: \"Oslo\" is not one of the choices of the field \"site\": \"oslo\", \
                  \"bergen\"";
    assert_eq!(
        (status, answer),
        (StatusCode::BAD_REQUEST, json!({"error": reason, "line": 1}))
    );
}
