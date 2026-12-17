use std::path::{Path, PathBuf};

use axum::Router;
use axum::extract::{Path as UrlPath, Query};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::get;
use serde_json::{Value, json};

use crate::convert::model::{Condition, Flag, Rule, Selects, Serve, Test};
use crate::convert::testing;

/// The one flag of a document whose feature `f` is `enabled` in the environment and has an
/// override of each segment, in their order.
fn flag(enabled: bool, segments: Value) -> Flag {
    let document = json!({
        "api_key": "client-key",
        "feature_states": [{"feature": {"id": 1, "name": "f", "type": "STANDARD"},
                            "enabled": enabled, "feature_state_value": null,
                            "feature_segment": null, "multivariate_feature_state_values": []}],
        "identity_overrides": [],
        "project": {"segments": segments},
    });
    let document: super::Document = serde_json::from_value(document).unwrap();
    super::holdings(&document, Some("fw")).flags.remove(0)
}

/// A segment with these rules whose override of `f`, at `priority`, is `enabled`.
fn segment(id: u64, rules: Value, enabled: bool, priority: i64) -> Value {
    json!({
        "id": id, "name": format!("s{id}"), "rules": rules,
        "feature_states": [{"feature": {"id": 1, "name": "f", "type": "STANDARD"},
                            "enabled": enabled, "feature_state_value": null,
                            "feature_segment": {"priority": priority},
                            "multivariate_feature_state_values": []}],
    })
}

/// The one rule a segment of these rules gives, when its override is on.
fn selects(rules: Value) -> Selects {
    let flag = flag(false, json!([segment(1, rules, true, 0)]));
    let [rule] = &flag.rules[..] else {
        panic!("one rule, not {:?}", flag.rules)
    };
    rule.selects.clone()
}

fn all(conditions: Value) -> Value {
    json!([{"type": "ALL", "rules": [], "conditions": conditions}])
}

fn condition(field: &str, test: Test) -> Condition {
    Condition {
        field: field.to_owned(),
        test,
    }
}

fn text(value: &str) -> String {
    value.to_owned()
}

#[test]
fn each_condition_with_an_equal_becomes_its_field_condition() {
    let one = |operator: &str, property: &str, value: &str| {
        selects(all(
            json!([{"operator": operator, "property_": property, "value": value}]),
        ))
    };
    let conditions = |conditions| Selects::Conditions {
        any: false,
        conditions,
    };
    assert_eq!(
        one("EQUAL", "site", "oslo"),
        conditions(vec![condition("site", Test::Equals(text("oslo")))])
    );
    assert_eq!(
        one("NOT_EQUAL", "site", "oslo"),
        conditions(vec![condition("site", Test::NotEquals(text("oslo")))])
    );
    assert_eq!(
        one("IN", "site", "oslo,bergen"),
        conditions(vec![condition(
            "site",
            Test::In(vec![text("oslo"), text("bergen")])
        )])
    );
    assert_eq!(
        one("IN", "site", r#"["oslo","bergen"]"#),
        conditions(vec![condition(
            "site",
            Test::In(vec![text("oslo"), text("bergen")])
        )])
    );
    assert_eq!(
        one("GREATER_THAN_INCLUSIVE", "fw", "2.1.0:semver"),
        conditions(vec![condition(
            "firmware.version",
            Test::AtLeast(text("2.1.0"))
        )])
    );
    assert_eq!(
        one("LESS_THAN", "modem", "1.4:semver"),
        conditions(vec![condition("modem", Test::Below(text("1.4")))])
    );
    assert_eq!(
        one("IN", "$.identity.identifier", "dev-1,dev-2"),
        Selects::Devices(vec![text("dev-1"), text("dev-2")])
    );
}

#[test]
fn a_condition_with_no_equal_names_itself() {
    let one = |operator: &str, value: &str| {
        selects(all(
            json!([{"operator": operator, "property_": "rssi", "value": value}]),
        ))
    };
    for (operator, value) in [
        ("GREATER_THAN", "3"),
        ("LESS_THAN_INCLUSIVE", "3"),
        ("GREATER_THAN_INCLUSIVE", "3"),
        ("EQUAL", "1.0.0:semver"),
        ("CONTAINS", "a"),
        ("REGEX", "a.*"),
        ("MODULO", "2|0"),
        ("IS_SET", ""),
    ] {
        assert_eq!(
            one(operator, value),
            Selects::NoEqual(format!("the condition rssi {operator}"))
        );
    }
}

#[test]
fn a_none_rule_negates_an_equal_or_a_list_and_nothing_else() {
    let none = |conditions: Value| {
        selects(json!([{"type": "NONE", "rules": [], "conditions": conditions}]))
    };
    assert_eq!(
        none(
            json!([{"operator": "EQUAL", "property_": "site", "value": "lab"},
                     {"operator": "IN", "property_": "batch", "value": "7,8"}])
        ),
        Selects::Conditions {
            any: false,
            conditions: vec![
                condition("site", Test::NotEquals(text("lab"))),
                condition("batch", Test::NotIn(vec![text("7"), text("8")])),
            ],
        }
    );
    assert_eq!(
        none(json!([{"operator": "LESS_THAN", "property_": "fw", "value": "2.0.0:semver"}])),
        Selects::NoEqual(text("the condition fw LESS_THAN in a NONE rule"))
    );
}

#[test]
fn an_any_rule_alone_is_one_group_and_one_nested_in_all_a_group_for_each_branch() {
    assert_eq!(
        selects(json!([{"type": "ANY", "rules": [], "conditions": [
            {"operator": "EQUAL", "property_": "site", "value": "oslo"},
            {"operator": "EQUAL", "property_": "site", "value": "bergen"}]}])),
        Selects::Conditions {
            any: true,
            conditions: vec![
                condition("site", Test::Equals(text("oslo"))),
                condition("site", Test::Equals(text("bergen"))),
            ],
        }
    );
    let flag = flag(
        false,
        json!([segment(
            1,
            json!([{"type": "ALL", "conditions": [], "rules": [
                {"type": "ANY", "rules": [], "conditions": [
                    {"operator": "EQUAL", "property_": "board", "value": "b2"}]},
                {"type": "ANY", "rules": [], "conditions": [
                    {"operator": "EQUAL", "property_": "site", "value": "oslo"},
                    {"operator": "EQUAL", "property_": "site", "value": "bergen"}]}]}]),
            true,
            0
        )]),
    );
    let branches: Vec<(&str, Selects)> = flag
        .rules
        .iter()
        .map(|rule| (rule.name.as_str(), rule.selects.clone()))
        .collect();
    let both = |site: &str| Selects::Conditions {
        any: false,
        conditions: vec![
            condition("board", Test::Equals(text("b2"))),
            condition("site", Test::Equals(text(site))),
        ],
    };
    assert_eq!(
        branches,
        vec![
            ("segment s1, branch 1", both("oslo")),
            ("segment s1, branch 2", both("bergen")),
        ]
    );
}

#[test]
fn segments_come_in_their_priority_lowest_first() {
    let site =
        |value: &str| all(json!([{"operator": "EQUAL", "property_": "site", "value": value}]));
    let flag = flag(
        true,
        json!([
            segment(1, site("a"), true, 2),
            segment(2, site("b"), false, 0)
        ]),
    );
    let names: Vec<(&str, Serve)> = flag
        .rules
        .iter()
        .map(|rule| (rule.name.as_str(), rule.serves))
        .collect();
    assert_eq!(
        names,
        vec![("segment s2", Serve::Off), ("segment s1", Serve::On)]
    );
    assert_eq!(flag.default, Some(Serve::On));
}

#[test]
fn a_split_is_a_percentage_when_its_override_is_on_and_has_no_equal_when_off() {
    let split = |value: &str| {
        json!([{"type": "ALL", "rules": [], "conditions": [
            {"operator": "EQUAL", "property_": "site", "value": "oslo"},
            {"operator": "PERCENTAGE_SPLIT", "property_": null, "value": value}]}])
    };
    let rules = |enabled: bool, value: &str| -> Vec<Rule> {
        flag(false, json!([segment(1, split(value), enabled, 0)])).rules
    };
    let oslo = vec![condition("site", Test::Equals(text("oslo")))];
    assert_eq!(rules(true, "25")[0].serves, Serve::Percent(25));
    assert_eq!(
        rules(true, "25")[0].selects,
        Selects::Conditions {
            any: false,
            conditions: oslo.clone()
        }
    );
    assert_eq!(rules(true, "33.3")[0].serves, Serve::Percent(33));
    assert_eq!(rules(true, "100")[0].serves, Serve::On);
    assert_eq!(rules(true, "0"), Vec::new());
    assert_eq!(rules(false, "100")[0].serves, Serve::Off);
    assert!(matches!(rules(false, "25")[0].selects, Selects::NoEqual(_)));

    // A split with no other condition is the environment's share.
    let alone = json!([{"type": "ALL", "rules": [], "conditions": [
        {"operator": "PERCENTAGE_SPLIT", "value": "20"}]}]);
    let flag = flag(false, json!([segment(1, alone, true, 0)]));
    assert_eq!(flag.rules, Vec::new());
    assert_eq!(flag.default, Some(Serve::Percent(20)));
}

#[test]
fn a_feature_with_a_value_anywhere_is_not_on_or_off() {
    let mut overridden = segment(1, all(json!([])), true, 0);
    overridden["feature_states"][0]["feature_state_value"] = json!("blue");
    assert_eq!(
        flag(true, json!([overridden])).kind,
        crate::convert::model::Kind::Other(text(
            "its value is \"blue\" in the segment \"s1\", which firmware may read"
        ))
    );
}

#[test]
fn a_file_is_refused_unless_it_holds_the_identity_overrides() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("environment.json"),
        r#"{"api_key": "k", "feature_states": [], "project": {"segments": []}}"#,
    )
    .unwrap();
    let matches = crate::convert::command(super::SOURCE)
        .no_binary_name(true)
        .try_get_matches_from(["environment.json"])
        .unwrap();
    let given = crate::convert::Given::new(
        matches,
        dir.path().to_path_buf(),
        Box::new(|_| None),
        std::time::Duration::ZERO,
    );
    let error = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(super::SOURCE.read(&given))
        .unwrap_err();
    assert!(
        error.to_string().contains("--identity-overrides-in-file"),
        "{error}"
    );
}

/// The cases read from a file; `api` is read from the stand-in for Flagsmith's API.
#[test]
fn the_samples_convert_to_their_golden_files_and_a_dry_run_accepts_them() {
    let samples = testing::samples("flagsmith");
    let mut cases: Vec<PathBuf> = std::fs::read_dir(&samples)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir())
        .collect();
    cases.sort();
    assert!(cases.len() > 1, "{} holds too few cases", samples.display());
    for case in cases {
        if case.file_name().is_some_and(|name| name == "api") {
            let url = stand_in_url(&case);
            testing::check_sample(super::SOURCE, &case, &["--url".into(), url]);
        } else {
            testing::check_sample(super::SOURCE, &case, &[]);
        }
    }
}

/// Starts the stand-in on its own thread and runtime, for as long as the test runs, and
/// answers its URL.
fn stand_in_url(case: &Path) -> String {
    let case = case.to_path_buf();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async move {
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                sender
                    .send(format!("http://{}", listener.local_addr().unwrap()))
                    .unwrap();
                axum::serve(listener, stand_in(&case)).await.unwrap();
            });
    });
    receiver.recv().unwrap()
}

/// Flagsmith's API as far as the source calls it: the case's `environment.json` for the
/// environment key in its `env`, and the identity overrides of its `overrides.json`, by
/// feature ID, for the Admin API key in its `env`.
fn stand_in(case: &Path) -> Router {
    let read = |file: &str| -> Value {
        serde_json::from_str(&std::fs::read_to_string(case.join(file)).unwrap()).unwrap()
    };
    let document = read("environment.json");
    let overrides = read("overrides.json");
    let env = std::fs::read_to_string(case.join("env")).unwrap();
    let variable = |name: &str| {
        env.lines()
            .find_map(|line| line.strip_prefix(&format!("{name}=")))
            .unwrap()
            .to_owned()
    };
    let environment_key = variable("FLAGSMITH_ENVIRONMENT_KEY");
    let admin = format!("Api-Key {}", variable("FLAGSMITH_API_KEY"));
    let client_key = document["api_key"].as_str().unwrap().to_owned();
    let header = |headers: &HeaderMap, name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    };
    Router::new()
        .route(
            "/api/v1/environment-document/",
            get(move |headers: HeaderMap| {
                let answer =
                    if header(&headers, "x-environment-key").as_ref() == Some(&environment_key) {
                        (StatusCode::OK, document.clone())
                    } else {
                        (StatusCode::UNAUTHORIZED, Value::Null)
                    };
                async move { (answer.0, axum::Json(answer.1)) }
            }),
        )
        .route(
            "/api/v1/environments/{key}/edge-identity-overrides",
            get(
                move |UrlPath(key): UrlPath<String>,
                      Query(query): Query<std::collections::HashMap<String, String>>,
                      headers: HeaderMap| {
                    let answer = if header(&headers, "authorization").as_ref() != Some(&admin) {
                        (StatusCode::UNAUTHORIZED, Value::Null)
                    } else if key != client_key {
                        (StatusCode::NOT_FOUND, Value::Null)
                    } else {
                        let feature = query.get("feature").cloned().unwrap_or_default();
                        let results = overrides[feature.as_str()].clone();
                        let results = if results.is_null() {
                            json!([])
                        } else {
                            results
                        };
                        (StatusCode::OK, json!({"results": results}))
                    };
                    async move { (answer.0, axum::Json(answer.1)) }
                },
            ),
        )
}
