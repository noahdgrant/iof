//! Editing a field's definition, every part of it (IOF-407). See "Edit a field" in
//! `design/fields.md`.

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

const TIER: &str = "/v1/fields/device/tier";

/// A server with the flag `radio`, on for all devices and off for the group `vips` of the
/// devices whose `tier`, a field operators set, is `vip`: `d1` is one, `d2` is `standard`,
/// and `d3` and `d4` have no tier. All have checked in declaring `radio`.
struct Fleet(Install);

impl std::ops::Deref for Fleet {
    type Target = Install;

    fn deref(&self) -> &Install {
        &self.0
    }
}

impl Fleet {
    async fn new() -> Self {
        Self::of(json!({"on": "device", "name": "tier"})).await
    }

    async fn of(tier: Value) -> Self {
        let fleet = Self(Install::new().await);
        fleet.flag("radio").await;
        fleet.done(Method::POST, "/v1/fields", tier).await;
        for device in ["d1", "d2", "d3", "d4"] {
            fleet.reports(device, 1, None).await;
        }
        let groups = "/v1/groups";
        fleet
            .done(Method::POST, groups, json!({"name": "vips"}))
            .await;
        let vips = json!({"match": {"tier": "vip"}});
        fleet.done(Method::PUT, "/v1/groups/vips/match", vips).await;
        fleet.set("all", "on").await;
        fleet.set("groups/vips", "off").await;
        fleet
    }

    /// A fleet whose `d1` and `d2` have the tiers operators gave them.
    async fn tiered() -> Self {
        let fleet = Self::new().await;
        fleet.tier("d1", "vip").await;
        fleet.tier("d2", "standard").await;
        fleet
    }

    async fn done(&self, method: Method, path: &str, body: Value) -> Value {
        self.ok(method, path, Some(body)).await
    }

    async fn read(&self, path: &str) -> Value {
        self.ok(Method::GET, path, None).await
    }

    async fn edit(&self, path: &str, edit: Value) {
        self.done(Method::PATCH, path, edit).await;
    }

    /// Why the edit, and its preview, are refused with `status`.
    async fn not_edited(&self, status: StatusCode, path: &str, edit: Value) -> String {
        let said = self
            .refused(status, Method::PATCH, path, Some(edit.clone()))
            .await;
        let preview = format!("{path}/preview");
        let previewed = self
            .refused(status, Method::POST, &preview, Some(edit))
            .await;
        assert_eq!(said, previewed);
        said
    }

    async fn set(&self, target: &str, value: &str) {
        let path = format!("/v1/flags/radio/settings/{target}");
        self.done(Method::PUT, &path, json!({"value": value})).await;
    }

    async fn tier(&self, device: &str, tier: &str) {
        let path = format!("/v1/devices/{device}/fields");
        self.done(Method::PUT, &path, json!({"fields": {"tier": tier}}))
            .await;
    }

    async fn device(&self, device: &str) -> Value {
        self.read(&format!("/v1/devices/{device}")).await
    }

    async fn members(&self, group: &str) -> Value {
        let listed = self.read("/v1/groups").await;
        let mut groups = listed["groups"].as_array().unwrap().iter();
        groups.find(|found| found["name"] == group).unwrap()["devices"].clone()
    }

    async fn logged(&self) -> Vec<Value> {
        let log = self.read("/v1/change-log?action=edit_field").await;
        let entries = log["entries"].as_array().unwrap().iter();
        entries.map(|entry| entry["detail"].clone()).collect()
    }

    fn signer(&self) -> Signer {
        let key = self.dir.path().join("signing.pem");
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
        Signer::open(&SignerConfig::File {
            path: key,
            key_id: 1,
        })
        .unwrap()
    }

    /// `device` checks in with a full report, which carries `fields` when given, and gives
    /// whether its set has `radio` on.
    async fn reports(&self, device: &str, sequence: u64, fields: Option<&[(&str, &str)]>) -> bool {
        self.advance(1);
        let now = self.now.load(std::sync::atomic::Ordering::SeqCst);
        let report = Report {
            version: (1, 0),
            device_id: device.to_owned(),
            sequence,
            held_set: None,
            full: Some(Full {
                firmware_version: "1.0.0".to_owned(),
                hardware_revision: "B".to_owned(),
                declared: vec![Declared {
                    name: "radio".to_owned(),
                    restart: false,
                }],
            }),
            states: Vec::new(),
            refusal: None,
            key_ids: Some(vec![1]),
            fields: fields.map(|fields| {
                let owned = |(name, value): &(&str, &str)| ((*name).into(), (*value).into());
                fields.iter().map(owned).collect()
            }),
            take: None,
        };
        let signer = self.signer();
        check_in(
            &self.pool,
            Some(&signer),
            "default",
            device,
            Some(&report),
            now,
        )
        .await
        .unwrap();
        let set: Vec<u8> = sqlx::query_scalar(
            "SELECT bytes FROM device_sets WHERE project = 'default' AND device_id = $1",
        )
        .bind(device)
        .fetch_one(self.pool.raw())
        .await
        .unwrap();
        listed_on(&set, "radio").unwrap().is_some()
    }

    /// Whether `radio` resolves on for each of the four devices.
    async fn on(&self) -> Vec<bool> {
        let mut on = Vec::new();
        for device in ["d1", "d2", "d3", "d4"] {
            let shown = self.device(device).await;
            let flags = shown["flags"].as_array().unwrap();
            let radio = flags.iter().find(|flag| flag["name"] == "radio").unwrap();
            on.push(radio["resolution"] == "on");
        }
        on
    }
}

/// A service registered as a decision hook that answers every question with `allow`.
async fn deciding(fleet: &Fleet, allow: bool) -> MockServer {
    let service = MockServer::start().await;
    answering(&service, allow).await;
    let hook = json!({"url": service.uri(), "timeout_ms": 5000, "on_no_answer": "deny"});
    fleet.done(Method::POST, "/v1/decision-hooks", hook).await;
    service
}

async fn answering(service: &MockServer, allow: bool) {
    service.reset().await;
    let answer = json!({"allow": allow, "reason": "audit"});
    Mock::given(matchers::method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(answer))
        .mount(service)
        .await;
}

async fn asked(service: &MockServer) -> Vec<Value> {
    let requests = service.received_requests().await.unwrap();
    let bodies = requests.iter().map(|request| &request.body);
    bodies
        .map(|body| serde_json::from_slice(body).unwrap())
        .collect()
}

#[tokio::test]
async fn a_renamed_device_field_keeps_its_values_conditions_and_marks() {
    let fleet = Fleet::tiered().await;
    fleet
        .edit(TIER, json!({"choices": ["standard", "vip"]}))
        .await;
    let before = fleet.on().await;
    let given = fleet.device("d1").await["field_sources"]["tier"]["at"].clone();

    fleet.edit(TIER, json!({"name": "plan"})).await;
    assert_eq!(
        fleet.read("/v1/fields").await,
        json!({"device": ["plan"], "flag": [],
               "choices": {"device": {"plan": ["standard", "vip"]}}})
    );
    let device = fleet.device("d1").await;
    assert_eq!(device["fields"], json!({"plan": "vip"}));
    assert_eq!(
        device["field_sources"],
        json!({"plan": {"source": "operator", "at": given}})
    );
    assert_eq!(fleet.members("vips").await, json!(["d1"]));
    assert_eq!(fleet.on().await, before);
    assert_eq!(
        fleet.logged().await[1],
        json!({"on": "device", "name": "tier",
               "before": {"on": "device", "name": "tier", "choices": ["standard", "vip"]},
               "after": {"on": "device", "name": "plan", "choices": ["standard", "vip"]}})
    );
    // The old name is free, and no field's any more.
    fleet
        .refused(
            StatusCode::NOT_FOUND,
            Method::PATCH,
            TIER,
            Some(json!({"version": true})),
        )
        .await;
    let again = json!({"on": "device", "name": "tier"});
    fleet.done(Method::POST, "/v1/fields", again).await;
    assert_eq!(fleet.device("d1").await["fields"], json!({"plan": "vip"}));
}

#[tokio::test]
async fn a_taken_or_malformed_name_is_refused_and_a_flag_fields_is_another() {
    let fleet = Fleet::new().await;
    let other = json!({"on": "device", "name": "site"});
    fleet.done(Method::POST, "/v1/fields", other).await;
    let ticket = json!({"on": "flag", "name": "ticket"});
    fleet.done(Method::POST, "/v1/fields", ticket).await;
    let said = fleet
        .not_edited(StatusCode::CONFLICT, TIER, json!({"name": "site"}))
        .await;
    assert_eq!(said, "a device field named \"site\" already exists");
    let said = fleet
        .not_edited(StatusCode::BAD_REQUEST, TIER, json!({"name": "a.b"}))
        .await;
    assert!(said.contains("ASCII letters"), "{said}");
    fleet.edit(TIER, json!({"name": "ticket"})).await;
    assert!(
        fleet.logged().await[0]["after"]["name"] == "ticket",
        "a flag field's name is not a device field's"
    );
}

#[tokio::test]
async fn a_renamed_flag_field_keeps_its_values_on_flags_and_in_templates() {
    let fleet = Fleet::new().await;
    for name in ["ticket", "area"] {
        let field = json!({"on": "flag", "name": name});
        fleet.done(Method::POST, "/v1/fields", field).await;
    }
    let values = json!({"fields": {"ticket": "A-1", "area": "radio"}});
    fleet
        .done(Method::PUT, "/v1/flags/radio/fields", values.clone())
        .await;
    let template = json!({"name": "standard", "fields": values["fields"]});
    fleet
        .done(Method::POST, "/v1/flag-templates", template)
        .await;

    fleet
        .edit("/v1/fields/flag/ticket", json!({"name": "issue"}))
        .await;
    let renamed = json!({"issue": "A-1", "area": "radio"});
    assert_eq!(fleet.read("/v1/flags/radio").await["fields"], renamed);
    let templates = fleet.read("/v1/flag-templates").await;
    assert_eq!(templates["templates"][0]["fields"], renamed, "{templates}");
    // The template still makes a flag.
    let made = json!({"name": "beam", "template": "standard"});
    fleet.done(Method::POST, "/v1/flags", made).await;
    assert_eq!(fleet.read("/v1/flags/beam").await["fields"], renamed);
    let said = fleet
        .not_edited(
            StatusCode::BAD_REQUEST,
            "/v1/fields/flag/issue",
            json!({"version": true}),
        )
        .await;
    assert_eq!(said, "only a device field is marked as a version");
}

#[tokio::test]
async fn a_field_stays_a_version_while_a_group_compares_it() {
    let fleet = Fleet::new().await;
    fleet.edit(TIER, json!({"version": true})).await;
    fleet
        .done(Method::POST, "/v1/groups", json!({"name": "new"}))
        .await;
    let newer = json!({"conditions": ["tier>=2.0"]});
    fleet.done(Method::PUT, "/v1/groups/new/match", newer).await;
    let said = fleet
        .not_edited(StatusCode::CONFLICT, TIER, json!({"version": false}))
        .await;
    assert_eq!(
        said,
        "these groups compare versions of the field \"tier\", so it stays a version: \"new\"; \
         change their conditions first"
    );
    // `vips` asks only whether it equals a value, which any text can.
    let none = json!({"conditions": []});
    fleet.done(Method::PUT, "/v1/groups/new/match", none).await;
    fleet.edit(TIER, json!({"version": false})).await;
    assert_eq!(fleet.read("/v1/fields").await.get("versions"), None);
}

/// Every value stays when another source sets the field, until that source gives one.
#[tokio::test]
async fn a_value_stays_when_the_field_is_given_another_source() {
    let fleet = Fleet::tiered().await;
    let before = fleet.on().await;
    fleet.edit(TIER, json!({"reported": true})).await;
    assert_eq!(fleet.members("vips").await, json!(["d1"]));
    assert_eq!(fleet.on().await, before);
    let source = fleet.device("d1").await["field_sources"]["tier"].clone();
    assert_eq!(source["source"], "device");
    assert_eq!(source["given_by"], "operator");
    let given = source["at"].clone();
    let refused = json!({"fields": {"tier": "basic"}});
    fleet
        .refused(
            StatusCode::CONFLICT,
            Method::PUT,
            "/v1/devices/d1/fields",
            Some(refused),
        )
        .await;

    // The same value from the new source is then its own, given when it came.
    fleet.reports("d1", 2, Some(&[("tier", "vip")])).await;
    let source = fleet.device("d1").await["field_sources"]["tier"].clone();
    assert_eq!(source.get("given_by"), None, "{source}");
    assert_ne!(source["at"], given);

    // A check-in that leaves the field out keeps the value the operator gave, so no
    // device leaves a group, and nothing turns on, that no hook was asked about.
    fleet.reports("d2", 2, Some(&[])).await;
    let source = fleet.device("d2").await["field_sources"]["tier"].clone();
    assert_eq!(source["given_by"], "operator", "{source}");
    assert_eq!(fleet.device("d2").await["fields"]["tier"], "standard");
    assert_eq!(fleet.on().await, before);

    // Back with operators, d1's value is the device's and d2's the operator's again.
    fleet.edit(TIER, json!({"reported": false})).await;
    let sources = |device: Value| device["field_sources"]["tier"].clone();
    assert_eq!(sources(fleet.device("d1").await)["given_by"], "device");
    assert_eq!(
        sources(fleet.device("d2").await).get("given_by"),
        None,
        "the value an operator gave"
    );
    fleet.tier("d1", "vip").await;
    assert_eq!(sources(fleet.device("d1").await).get("given_by"), None);
    assert_eq!(fleet.members("vips").await, json!(["d1"]));
}

#[tokio::test]
async fn what_the_new_source_cannot_have_is_refused_until_the_same_edit_drops_it() {
    let fleet = Fleet::new().await;
    fleet
        .edit(TIER, json!({"choices": ["standard", "vip"]}))
        .await;
    let bad = StatusCode::BAD_REQUEST;
    let connector = json!({"connector": true, "must_be_known": false});
    let said = fleet.not_edited(bad, TIER, connector).await;
    assert!(said.contains("\"choices\": []"), "{said}");
    let silent = json!({"connector": true, "choices": []});
    let said = fleet.not_edited(bad, TIER, silent).await;
    assert_eq!(
        said,
        "a field the connector sets must say whether it must be known"
    );
    let two = json!({"connector": true, "plugin": true, "must_be_known": false, "choices": []});
    let said = fleet.not_edited(bad, TIER, two).await;
    assert!(said.contains("one source"), "{said}");

    let making = json!({"connector": true, "must_be_known": false, "choices": [],
                        "makes_groups": true, "max_groups": 3});
    fleet.edit(TIER, making).await;
    // The plugin's field makes groups as the connector's does; an operator's makes none.
    fleet
        .edit(TIER, json!({"plugin": true, "max_groups": null}))
        .await;
    let listed = fleet.read("/v1/fields").await;
    assert_eq!(listed["plugin"], json!(["tier"]));
    assert_eq!(listed.get("connector"), None);
    assert_eq!(listed["makes_groups"], json!({"tier": {}}));
    let said = fleet.not_edited(bad, TIER, json!({"plugin": false})).await;
    assert!(said.contains("\"makes_groups\": false"), "{said}");
    fleet
        .edit(TIER, json!({"plugin": false, "makes_groups": false}))
        .await;
    assert_eq!(
        fleet.read("/v1/fields").await,
        json!({"device": ["tier"], "flag": []})
    );
}

/// A field that must be known holds `d3` and `d4`, which have no tier, off `radio`.
#[tokio::test]
async fn a_change_to_whether_it_must_be_known_is_counted_before_it_is_made() {
    let fleet = Fleet::tiered().await;
    assert_eq!(fleet.on().await, [false, true, true, true]);
    let preview = async |edit: Value| {
        fleet
            .done(Method::POST, &format!("{TIER}/preview"), edit)
            .await
    };
    let marking = json!({"must_be_known": true, "name": "plan"});
    let found = preview(marking.clone()).await;
    assert_eq!(found["devices_without_value"], 2);
    assert_eq!(found["devices"], 2);
    assert_eq!(found["flags"][0]["flag"], "radio");
    assert_eq!(found["flags"][0]["effect"]["turns_off"], 2);
    assert_eq!(found["flags"][0]["effect"]["turns_on"], 0);
    assert_eq!(fleet.on().await, [false, true, true, true], "only counted");
    assert!(fleet.logged().await.is_empty());

    // It only turns devices off, so a hook that would deny it is not asked.
    let service = deciding(&fleet, false).await;
    fleet.edit(TIER, marking).await;
    assert_eq!(fleet.on().await, [false, true, false, false]);
    assert!(asked(&service).await.is_empty());

    let found = fleet
        .done(
            Method::POST,
            "/v1/fields/device/plan/preview",
            json!({"must_be_known": false}),
        )
        .await;
    assert_eq!(found["flags"][0]["effect"]["turns_on"], 2);
    // An edit of anything else changes no device.
    let found = fleet
        .done(
            Method::POST,
            "/v1/fields/device/plan/preview",
            json!({"version": true}),
        )
        .await;
    assert_eq!(
        found,
        json!({"devices_without_value": 2, "devices": 0, "flags": []})
    );
    assert!(asked(&service).await.is_empty());
}

#[tokio::test]
async fn a_field_that_need_no_longer_be_known_is_put_to_the_hooks_for_each_flag_it_turns_on() {
    let fleet = Fleet::tiered().await;
    fleet.edit(TIER, json!({"must_be_known": true})).await;
    fleet.flag("beam").await;
    let service = deciding(&fleet, false).await;
    let release = json!({"must_be_known": false, "name": "plan"});
    let said = fleet
        .refused(
            StatusCode::FORBIDDEN,
            Method::PATCH,
            TIER,
            Some(release.clone()),
        )
        .await;
    assert!(said.contains("denied the change: audit"), "{said}");
    let questions = asked(&service).await;
    assert_eq!(questions.len(), 1, "{questions:?}");
    assert_eq!(questions[0]["type"], "field.may_be_unknown");
    let data = &questions[0]["data"];
    assert_eq!(data["flag"], "radio");
    assert_eq!(data["field"], "tier");
    assert_eq!(data["turns_on"], 2);
    assert_eq!(fleet.on().await, [false, true, false, false]);
    let listed = fleet.read("/v1/fields").await;
    assert_eq!(listed["must_be_known"], json!(["tier"]), "nothing changed");
    let denied = fleet.read("/v1/change-log?action=deny_change").await;
    assert_eq!(denied["entries"][0]["detail"]["flag"], "radio", "{denied}");

    answering(&service, true).await;
    fleet.edit(TIER, release).await;
    assert_eq!(asked(&service).await.len(), 1);
    assert_eq!(fleet.on().await, [false, true, true, true]);
    assert_eq!(fleet.read("/v1/fields").await["device"], json!(["plan"]));
}

/// Where every device has a value, nothing turns on and nothing is asked.
#[tokio::test]
async fn a_release_that_turns_nothing_on_asks_nothing() {
    let fleet = Fleet::tiered().await;
    fleet.edit(TIER, json!({"must_be_known": true})).await;
    fleet.tier("d3", "standard").await;
    fleet.tier("d4", "standard").await;
    let service = deciding(&fleet, false).await;
    fleet.edit(TIER, json!({"must_be_known": false})).await;
    assert!(asked(&service).await.is_empty());
}

/// A field changed while the hooks decide is not written over.
#[tokio::test]
async fn an_edit_decided_over_another_is_refused() {
    let fleet = Fleet::tiered().await;
    fleet.edit(TIER, json!({"must_be_known": true})).await;
    let service = MockServer::start().await;
    let slow = ResponseTemplate::new(200)
        .set_body_json(json!({"allow": true}))
        .set_delay(std::time::Duration::from_secs(2));
    Mock::given(matchers::method("POST"))
        .respond_with(slow)
        .mount(&service)
        .await;
    let hook = json!({"url": service.uri(), "timeout_ms": 30000, "on_no_answer": "deny"});
    fleet.done(Method::POST, "/v1/decision-hooks", hook).await;
    let release = fleet.send(Method::PATCH, TIER, Some(json!({"must_be_known": false})));
    let meanwhile = async {
        while asked(&service).await.is_empty() {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        fleet.edit(TIER, json!({"version": true})).await;
    };
    let ((status, said), ()) = tokio::join!(release, meanwhile);
    assert_eq!(status, StatusCode::CONFLICT, "{said}");
    assert_eq!(
        fleet.read("/v1/fields").await["must_be_known"],
        json!(["tier"])
    );
}

/// A device that comes to be held while the hooks decide is more than they were asked about.
#[tokio::test]
async fn a_release_that_turns_on_more_than_the_hooks_were_asked_about_is_refused() {
    let fleet = Fleet::tiered().await;
    fleet.edit(TIER, json!({"must_be_known": true})).await;
    let service = MockServer::start().await;
    let slow = ResponseTemplate::new(200)
        .set_body_json(json!({"allow": true}))
        .set_delay(std::time::Duration::from_secs(2));
    Mock::given(matchers::method("POST"))
        .respond_with(slow)
        .mount(&service)
        .await;
    let hook = json!({"url": service.uri(), "timeout_ms": 30000, "on_no_answer": "deny"});
    fleet.done(Method::POST, "/v1/decision-hooks", hook).await;
    let release = fleet.send(Method::PATCH, TIER, Some(json!({"must_be_known": false})));
    let meanwhile = async {
        while asked(&service).await.is_empty() {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        fleet.reports("d5", 1, None).await;
    };
    let ((status, said), ()) = tokio::join!(release, meanwhile);
    assert_eq!(status, StatusCode::CONFLICT, "{said}");
    assert_eq!(
        fleet.read("/v1/fields").await["must_be_known"],
        json!(["tier"])
    );
}

/// An edit that says what it read is refused once someone else has changed it, so it
/// writes over no one's change.
#[tokio::test]
async fn an_edit_made_from_what_has_since_changed_is_refused() {
    let fleet = Fleet::new().await;
    let choices = json!({"choices": ["standard", "vip"], "was": {"choices": []}});
    fleet.edit(TIER, choices).await;
    let stale = json!({"choices": ["gold"], "was": {"choices": []}});
    let said = fleet.not_edited(StatusCode::CONFLICT, TIER, stale).await;
    assert!(said.contains("changed since it was read"), "{said}");
    let listed = fleet.read("/v1/fields").await;
    assert_eq!(
        listed["choices"]["device"]["tier"],
        json!(["standard", "vip"])
    );

    // All that the web UI read of it, which leaves out nothing.
    let read = json!({"version": false, "reported": false, "connector": false,
                      "plugin": false, "must_be_known": false, "makes_groups": false,
                      "max_groups": null, "choices": ["standard", "vip"]});
    fleet
        .edit(TIER, json!({"version": true, "was": read.clone()}))
        .await;
    let said = fleet
        .not_edited(
            StatusCode::CONFLICT,
            TIER,
            json!({"choices": [], "was": read.clone()}),
        )
        .await;
    assert!(said.contains("tier"), "{said}");
    let nested = json!({"version": false, "was": {"was": {}}});
    fleet
        .not_edited(StatusCode::BAD_REQUEST, TIER, nested)
        .await;
}

/// What the web UI reads of each kind of field, unchanged, lets its edit through.
#[tokio::test]
async fn an_edit_from_an_unchanged_read_of_any_kind_of_field_is_made() {
    let fleet = Fleet::new().await;
    let kinds = [
        json!({"on": "device", "name": "zone", "connector": true, "must_be_known": false}),
        json!({"on": "device", "name": "site", "connector": true, "must_be_known": true,
               "makes_groups": true, "max_groups": 25}),
        json!({"on": "device", "name": "area", "connector": true, "must_be_known": false,
               "makes_groups": true}),
        json!({"on": "device", "name": "build", "reported": true, "version": true}),
        json!({"on": "device", "name": "plan", "choices": ["gold", "basic"]}),
        json!({"on": "device", "name": "channel", "plugin": true, "must_be_known": false}),
        json!({"on": "flag", "name": "ticket"}),
    ];
    for kind in kinds {
        fleet.done(Method::POST, "/v1/fields", kind.clone()).await;
        let given = |part: &str| kind.get(part).cloned();
        let read = json!({
            "version": given("version").unwrap_or(json!(false)),
            "reported": given("reported").unwrap_or(json!(false)),
            "connector": given("connector").unwrap_or(json!(false)),
            "plugin": given("plugin").unwrap_or(json!(false)),
            "must_be_known": given("must_be_known").unwrap_or(json!(false)),
            "makes_groups": given("makes_groups").unwrap_or(json!(false)),
            "max_groups": given("max_groups").unwrap_or(Value::Null),
            "choices": given("choices").unwrap_or(json!([])),
        });
        let path = format!(
            "/v1/fields/{}/{}",
            kind["on"].as_str().unwrap(),
            kind["name"].as_str().unwrap()
        );
        fleet.edit(&path, json!({"was": read})).await;
    }
    // A read no field could have is refused as such, not as one to read again.
    for malformed in [
        json!({"max_groups": 0}),
        json!({"name": "a=b"}),
        json!({"choices": ["a", "a"]}),
        json!({"connector": true, "plugin": true}),
    ] {
        let edit = json!({"was": malformed});
        fleet.not_edited(StatusCode::BAD_REQUEST, TIER, edit).await;
    }
}

#[tokio::test]
async fn an_edit_that_changes_nothing_is_not_logged_and_an_unknown_part_is_refused() {
    let fleet = Fleet::new().await;
    for same in [
        json!({}),
        json!({"name": "tier", "version": false, "choices": []}),
    ] {
        fleet.edit(TIER, same).await;
    }
    assert!(fleet.logged().await.is_empty());
    let on = json!({"on": "flag"});
    fleet.not_edited(StatusCode::BAD_REQUEST, TIER, on).await;
}
