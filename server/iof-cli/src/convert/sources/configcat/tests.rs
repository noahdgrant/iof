use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::http::{StatusCode, Uri};
use serde_json::{Value, json};

use crate::convert::model::{Condition, DeviceState, Holdings, Rule, Selects, Serve, Test};
use crate::convert::testing;

/// What a config JSON of these settings and segments holds, with `AppVersion` read as the
/// firmware version.
fn holdings(settings: Value, segments: Value) -> Holdings {
    let config = json!({"p": {"u": "https://cdn-global.configcat.com", "r": 0, "s": "salt"},
                        "s": segments, "f": settings});
    super::read(&super::parse(&config.to_string()).unwrap(), Some("AppVersion"))
}

/// The rules of the one boolean flag `f` whose one targeting rule has these conditions and
/// serves on.
fn rules(conditions: Value, segments: Value) -> Vec<Rule> {
    let settings = json!({
        "off": {"t": 0, "v": {"b": false}},
        "on": {"t": 0, "v": {"b": true}},
        "f": {"t": 0, "v": {"b": false},
              "r": [{"c": conditions, "s": {"v": {"b": true}}}]},
    });
    let mut holdings = holdings(settings, segments);
    let flag = holdings.flags.remove(0);
    assert_eq!(flag.name, "f");
    flag.rules
}

fn user(attribute: &str, comparator: u8, value: Value) -> Value {
    let mut condition = json!({"a": attribute, "c": comparator});
    let member = if value.is_array() { "l" } else { "s" };
    condition[member] = value;
    json!({"u": condition})
}

fn field(name: &str, test: Test) -> Condition {
    Condition {
        field: name.to_owned(),
        test,
    }
}

fn conditions(conditions: Vec<Condition>) -> Selects {
    Selects::Conditions {
        any: false,
        conditions,
    }
}

fn texts(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

#[test]
fn each_comparator_with_an_equal_becomes_its_field_condition() {
    let one = |condition: Value| {
        let rules = rules(json!([condition]), json!([]));
        assert_eq!(rules.len(), 1, "{rules:?}");
        rules[0].selects.clone()
    };
    let text = |value: &str| value.to_owned();
    assert_eq!(
        one(user("Country", 0, json!(["NO", "SE"]))),
        conditions(vec![field("Country", Test::In(texts(&["NO", "SE"])))])
    );
    assert_eq!(
        one(user("Country", 0, json!(["NO"]))),
        conditions(vec![field("Country", Test::Equals(text("NO")))])
    );
    assert_eq!(
        one(user("Country", 1, json!(["NO", "SE"]))),
        conditions(vec![field("Country", Test::NotIn(texts(&["NO", "SE"])))])
    );
    assert_eq!(
        one(user("Site", 28, json!("oslo"))),
        conditions(vec![field("Site", Test::Equals(text("oslo")))])
    );
    assert_eq!(
        one(user("Site", 29, json!("oslo"))),
        conditions(vec![field("Site", Test::NotEquals(text("oslo")))])
    );
    assert_eq!(
        one(user("Serial", 30, json!(["SN-7", "SN-8"]))),
        conditions(vec![field("Serial", Test::StartsWith(texts(&["SN-7", "SN-8"])))])
    );
    assert_eq!(
        one(user("AppVersion", 9, json!(" 2.4.0 "))),
        conditions(vec![field("firmware.version", Test::AtLeast(text("2.4.0")))])
    );
    assert_eq!(
        one(user("Modem", 6, json!("1.2.0"))),
        conditions(vec![field("Modem", Test::Below(text("1.2.0")))])
    );
}

#[test]
fn at_least_and_below_on_one_attribute_become_a_range() {
    let rules = rules(
        json!([user("AppVersion", 6, json!("3.0.0")), user("Site", 28, json!("oslo")),
               user("AppVersion", 9, json!("2.0.0"))]),
        json!([]),
    );
    assert_eq!(
        rules[0].selects,
        conditions(vec![
            field("firmware.version", Test::Range("2.0.0".into(), "3.0.0".into())),
            field("Site", Test::Equals("oslo".into())),
        ])
    );
}

#[test]
fn a_comparator_with_no_equal_is_named() {
    let detail = |condition: Value| match &rules(json!([condition]), json!([]))[0].selects {
        Selects::NoEqual(what) => what.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(detail(user("Email", 2, json!(["@a"]))), "Email CONTAINS ANY OF");
    assert_eq!(detail(user("AppVersion", 8, json!("1.0.0"))), "AppVersion > (semver)");
    assert_eq!(detail(user("Serial", 31, json!(["SN"]))), "Serial NOT STARTS WITH ANY OF");
    assert_eq!(
        detail(user("Email", 20, json!("ab12"))),
        "Email EQUALS (hashed), whose values the config JSON holds only as salted hashes"
    );
    assert_eq!(
        detail(user("Identifier", 1, json!(["d1"]))),
        "Identifier IS NOT ONE OF, on the device's ID, which no field holds"
    );
    assert_eq!(
        detail(json!({"x": {}})),
        "a condition ConfigCat's config JSON does not define"
    );
}

#[test]
fn a_segment_joins_its_conditions_and_not_in_it_is_a_branch_for_each() {
    let segments = json!([{"n": "Beta sites", "r": [
        {"a": "Site", "c": 0, "l": ["oslo", "bergen"]},
        {"a": "Ring", "c": 28, "s": "beta"},
    ]}]);
    let site = field("Site", Test::In(texts(&["oslo", "bergen"])));
    let ring = field("Ring", Test::Equals("beta".into()));
    let model = field("Model", Test::Equals("x2".into()));
    let rules_in = rules(
        json!([user("Model", 28, json!("x2")), {"s": {"s": 0, "c": 0}}]),
        segments.clone(),
    );
    assert_eq!(
        rules_in[0].selects,
        conditions(vec![model.clone(), site, ring])
    );
    let not_in = rules(
        json!([user("Model", 28, json!("x2")), {"s": {"s": 0, "c": 1}}]),
        segments,
    );
    let names: Vec<&str> = not_in.iter().map(|rule| rule.name.as_str()).collect();
    assert_eq!(
        names,
        ["targeting rule 1, branch 1 of 2", "targeting rule 1, branch 2 of 2"]
    );
    assert_eq!(
        not_in[0].selects,
        conditions(vec![
            model.clone(),
            field("Site", Test::NotIn(texts(&["oslo", "bergen"])))
        ])
    );
    assert_eq!(
        not_in[1].selects,
        conditions(vec![model, field("Ring", Test::NotEquals("beta".into()))])
    );
    assert!(not_in.iter().all(|rule| rule.serves == Serve::On));
}

#[test]
fn a_prerequisite_reduces_when_its_value_is_the_same_for_every_device() {
    let on = |flag: &str, comparator: u8, value: bool| {
        json!({"p": {"f": flag, "c": comparator, "v": {"b": value}}})
    };
    // Met for every device: the rule serves on for every device.
    let settings = |condition: Value| {
        json!({
            "base": {"t": 0, "v": {"b": true}},
            "varies": {"t": 0, "v": {"b": false},
                       "r": [{"c": [user("Site", 28, json!("oslo"))], "s": {"v": {"b": true}}}]},
            "f": {"t": 0, "v": {"b": false},
                  "r": [{"c": [condition], "s": {"v": {"b": true}}}]},
        })
    };
    let flag = |condition: Value| {
        holdings(settings(condition), json!([]))
            .flags
            .into_iter()
            .find(|flag| flag.name == "f")
            .unwrap()
    };
    let met = flag(on("base", 0, true));
    assert_eq!((met.rules.len(), met.default), (0, Some(Serve::On)));
    let never = flag(on("base", 1, true));
    assert_eq!((never.rules.len(), never.default), (0, Some(Serve::Off)));
    let varies = flag(on("varies", 0, true));
    assert_eq!(
        varies.rules[0].selects,
        Selects::NoEqual(
            "the prerequisite flag \"varies\", whose value is not the same for every device"
                .to_owned()
        )
    );
}

#[test]
fn device_id_lists_ahead_of_every_other_rule_are_device_settings() {
    let settings = json!({"f": {"t": 0, "v": {"b": false}, "r": [
        {"c": [user("Identifier", 0, json!(["d1", "d2"]))], "s": {"v": {"b": true}}},
        {"c": [user("Identifier", 28, json!("d3"))], "s": {"v": {"b": false}}},
        {"c": [user("Site", 28, json!("oslo"))], "s": {"v": {"b": true}}},
        {"c": [user("Identifier", 0, json!(["d4"]))], "s": {"v": {"b": true}}},
    ]}});
    let flag = holdings(settings, json!([])).flags.remove(0);
    let state = |id: &str, on| DeviceState { id: id.to_owned(), on };
    assert_eq!(
        flag.devices,
        vec![state("d1", true), state("d2", true), state("d3", false)]
    );
    assert_eq!(flag.rules.len(), 2);
    assert_eq!(flag.rules[1].selects, Selects::Devices(texts(&["d4"])));
}

/// The cases read from a file; `download` is downloaded from the CDN's stand-in.
#[test]
fn the_samples_convert_to_their_golden_files_and_a_dry_run_accepts_them() {
    let samples = testing::samples("configcat");
    let mut cases: Vec<PathBuf> = std::fs::read_dir(&samples)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir())
        .collect();
    cases.sort();
    assert!(cases.len() > 1, "{} holds too few cases", samples.display());
    for case in cases {
        if case.file_name().is_some_and(|name| name == "download") {
            let (url, _) = stand_in_url(&case);
            testing::check_sample(super::SOURCE, &case, &["--url".into(), url]);
        } else {
            testing::check_sample(super::SOURCE, &case, &[]);
        }
    }
}

/// Starts the stand-in on its own thread and runtime, for as long as the test runs, and
/// answers its URL and the paths it was asked for.
fn stand_in_url(case: &Path) -> (String, Arc<Mutex<Vec<String>>>) {
    let case = case.to_path_buf();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let kept = asked.clone();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async move {
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                let url = format!("http://{}", listener.local_addr().unwrap());
                sender.send(url.clone()).unwrap();
                axum::serve(listener, stand_in(&case, &url, kept))
                    .await
                    .unwrap();
            });
    });
    (receiver.recv().unwrap(), asked)
}

/// ConfigCat's CDN as far as the source calls it, for the SDK key in the case's `env`: at
/// the base URL, a config JSON that forces the download on to `<base>/eu`, as one of a
/// config kept in the EU does; there, the case's `config_v6.json`.
fn stand_in(case: &Path, base: &str, asked: Arc<Mutex<Vec<String>>>) -> Router {
    let config: Value =
        serde_json::from_str(&std::fs::read_to_string(case.join("config_v6.json")).unwrap())
            .unwrap();
    let key = std::fs::read_to_string(case.join("env"))
        .unwrap()
        .trim()
        .strip_prefix("CONFIGCAT_SDK_KEY=")
        .unwrap()
        .to_owned();
    let redirect = json!({"p": {"u": format!("{base}/eu"), "r": 2, "s": "salt"}});
    Router::new().fallback(move |uri: Uri| {
        asked.lock().unwrap().push(uri.path().to_owned());
        let file = format!("/configuration-files/{key}/config_v6.json");
        let answer = if uri.path() == file {
            (StatusCode::OK, redirect.clone())
        } else if uri.path() == format!("/eu{file}") {
            (StatusCode::OK, config.clone())
        } else {
            (StatusCode::NOT_FOUND, Value::Null)
        };
        async move { (answer.0, axum::Json(answer.1)) }
    })
}

#[test]
fn a_download_with_a_wrong_key_names_no_key() {
    let case = testing::samples("configcat").join("download");
    let (url, asked) = stand_in_url(&case);
    let matches = crate::convert::command(super::SOURCE)
        .no_binary_name(true)
        .try_get_matches_from(["--download", "--url", &url])
        .unwrap();
    let given = crate::convert::Given::new(
        matches,
        case,
        Box::new(|_| Some("configcat-sdk-1/wrong/k3y".to_owned())),
        std::time::Duration::ZERO,
    );
    let error = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(super::download(&given))
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("404"), "{error}");
    assert!(!error.contains("k3y"), "{error}");
    assert_eq!(
        *asked.lock().unwrap(),
        ["/configuration-files/configcat-sdk-1/wrong/k3y/config_v6.json"]
    );
}
