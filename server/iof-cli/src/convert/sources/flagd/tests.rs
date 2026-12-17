use serde_json::json;

use crate::convert::model::{Condition, Holdings, Rule, Selects, Serve, Test};
use crate::convert::testing;

#[test]
fn the_samples_convert_to_their_golden_files_and_a_dry_run_accepts_them() {
    testing::check_samples(super::SOURCE, &testing::samples("flagd"));
}

/// What a file of one boolean flag with this targeting holds.
fn holdings(targeting: serde_json::Value, firmware: Option<&str>) -> Holdings {
    let file = json!({
        "$evaluators": {"inOslo": {"==": [{"var": "site"}, "oslo"]}},
        "flags": {"f": {
            "state": "ENABLED",
            "variants": {"on": true, "off": false},
            "defaultVariant": "off",
            "targeting": targeting,
        }},
    });
    super::read(&file.to_string(), firmware).unwrap()
}

/// The rules of the one flag the targeting `if [condition, "on", "off"]` gives.
fn rule(condition: serde_json::Value) -> Selects {
    let flag = holdings(json!({"if": [condition, "on", "off"]}), Some("fw"))
        .flags
        .remove(0);
    assert_eq!(flag.default, Some(Serve::Off));
    let [rule] = &flag.rules[..] else {
        panic!("one rule, not {:?}", flag.rules)
    };
    rule.selects.clone()
}

fn tests(any: bool, tests: Vec<(&str, Test)>) -> Selects {
    Selects::Conditions {
        any,
        conditions: tests
            .into_iter()
            .map(|(field, test)| Condition {
                field: field.to_owned(),
                test,
            })
            .collect(),
    }
}

fn no_equal(detail: &str) -> Selects {
    Selects::NoEqual(detail.to_owned())
}

#[test]
fn each_comparison_becomes_its_field_condition() {
    let text = |value: &str| value.to_owned();
    assert_eq!(
        rule(json!({"==": ["oslo", {"var": "site"}]})),
        tests(false, vec![("site", Test::Equals(text("oslo")))])
    );
    assert_eq!(
        rule(json!({"!==": [{"var": ["rev"]}, 3]})),
        tests(false, vec![("rev", Test::NotEquals(text("3")))])
    );
    assert_eq!(
        rule(json!({"!": {"in": [{"var": "site"}, ["lab", "store"]]}})),
        tests(false, vec![("site", Test::NotIn(vec![text("lab"), text("store")]))])
    );
    assert_eq!(
        rule(json!({"or": [{"$ref": "inOslo"}, {"in": [{"var": "site"}, ["bergen"]]}]})),
        tests(
            true,
            vec![
                ("site", Test::Equals(text("oslo"))),
                ("site", Test::In(vec![text("bergen")])),
            ]
        )
    );
    assert_eq!(
        rule(json!({"or": [
            {"==": [{"var": "targetingKey"}, "s-1"]},
            {"in": [{"var": "targetingKey"}, ["s-2", "s-3"]]},
        ]})),
        Selects::Devices(vec![text("s-1"), text("s-2"), text("s-3")])
    );
}

#[test]
fn each_sem_ver_operator_keeps_flagd_order() {
    let version = |operator: &str, version: &str| {
        rule(json!({"sem_ver": [{"var": "fw"}, operator, version]}))
    };
    let fw = |test| ("firmware.version", test);
    let text = |value: &str| value.to_owned();
    assert_eq!(
        version("=", "v1.2"),
        tests(false, vec![fw(Test::Range(text("1.2.0"), text("1.2.0")))])
    );
    assert_eq!(
        version("!=", "1.2.0"),
        tests(
            true,
            vec![fw(Test::Below(text("1.2.0"))), fw(Test::AtLeast(text("1.2.1-0")))]
        )
    );
    assert_eq!(
        version(">", "1.2.0-rc.1"),
        tests(false, vec![fw(Test::AtLeast(text("1.2.0-rc.1.0")))])
    );
    assert_eq!(
        version("<=", "1.2.0+build.7"),
        tests(false, vec![fw(Test::Below(text("1.2.1-0")))])
    );
    assert_eq!(
        version("~", "1.2.9"),
        tests(
            false,
            vec![fw(Test::AtLeast(text("1.2.0-0"))), fw(Test::Below(text("1.3.0-0")))]
        )
    );
    assert_eq!(
        version("^", "0.4.0"),
        tests(
            false,
            vec![fw(Test::AtLeast(text("0.0.0-0"))), fw(Test::Below(text("1.0.0-0")))]
        )
    );
    assert_eq!(
        version(">=", "latest"),
        no_equal("the version \"latest\", which is not semantic")
    );
}

#[test]
fn starts_with_becomes_a_prefix_condition() {
    assert_eq!(
        rule(json!({"starts_with": [{"var": "serial"}, "SN-7"]})),
        tests(false, vec![("serial", Test::StartsWith(vec!["SN-7".to_owned()]))])
    );
    assert_eq!(
        rule(json!({"!": {"starts_with": [{"var": "serial"}, "SN-7"]}})),
        no_equal("\"!\" of a starts_with")
    );
    assert_eq!(
        rule(json!({"starts_with": [{"var": "targetingKey"}, "s-"]})),
        no_equal("starts_with on targetingKey")
    );
    assert_eq!(
        rule(json!({"starts_with": ["SN-7", {"var": "serial"}]})),
        no_equal("starts_with that is not of a property and a text")
    );
}

#[test]
fn what_iof_has_no_equal_for_is_said() {
    assert_eq!(
        rule(json!({"ends_with": [{"var": "site"}, "-lab"]})),
        no_equal("the JsonLogic operator \"ends_with\"")
    );
    assert_eq!(
        rule(json!({"in": ["lab", {"var": "site"}]})),
        no_equal("\"in\" on text, which tests for a part of it")
    );
    assert_eq!(
        rule(json!({"!=": [{"var": "targetingKey"}, "s-1"]})),
        no_equal("a test that targetingKey is not one value")
    );
    assert_eq!(
        rule(json!({"or": [{"$ref": "inOslo"}, {"and": [
            {"==": [{"var": "a"}, "1"]},
            {"==": [{"var": "b"}, "2"]},
        ]}]})),
        no_equal("an \"and\" inside an \"or\"")
    );
    assert_eq!(
        rule(json!({"and": [{"$ref": "inOslo"}, {"==": [{"var": "targetingKey"}, "s-1"]}]})),
        no_equal("an \"and\" of targetingKey with another property")
    );
    assert_eq!(
        rule(json!({"==": [{"var": ["site", "oslo"]}, "oslo"]})),
        no_equal("the property \"site\" with a value for when it is missing")
    );
}

#[test]
fn branches_are_rules_in_first_match_order() {
    let flag = holdings(
        json!({"if": [
            {"$ref": "inOslo"},
            {"if": [{"==": [{"var": "rev"}, "C"]}, "off", {"fractional": [["on", 1], ["off", 3]]}]},
            {"==": [{"var": "site"}, "lab"]},
            null,
            "on",
        ]}),
        None,
    )
    .flags
    .remove(0);
    let site = |value: &str| ("site", Test::Equals(value.to_owned()));
    let rev = ("rev", Test::Equals("C".to_owned()));
    let rule = |name: &str, selects, serves| Rule {
        name: name.to_owned(),
        selects,
        serves,
    };
    assert_eq!(
        flag.rules,
        vec![
            rule("branch 1 > branch 1", tests(false, vec![site("oslo"), rev]), Serve::Off),
            rule("branch 1 > else", tests(false, vec![site("oslo")]), Serve::Percent(25)),
            rule("branch 2", tests(false, vec![site("lab")]), Serve::Off),
        ]
    );
    assert_eq!(flag.default, Some(Serve::On));
}

#[test]
fn a_fractional_share_that_is_not_whole_is_rounded_down_with_a_warning() {
    let holdings = holdings(json!({"fractional": [["on", 1], ["off", 2]]}), None);
    assert_eq!(holdings.flags[0].default, Some(Serve::Percent(33)));
    assert_eq!(
        holdings.warnings[0].detail,
        "a fractional turns it on for 1 of 3 parts, which is written as 33%, as IoF takes \
         whole percentages"
    );
}

#[test]
fn a_mistake_in_the_file_is_refused_naming_the_flag() {
    let refused = |flag: serde_json::Value| {
        let file = json!({"flags": {"f": flag}});
        super::read(&file.to_string(), None).unwrap_err().to_string()
    };
    assert_eq!(
        refused(json!({"state": "ENABLED", "variants": {"on": true}, "defaultVariant": "off"})),
        "the flag \"f\" has the defaultVariant \"off\", which is not one of its variants"
    );
    assert_eq!(
        refused(json!({"state": "ON", "variants": {"on": true}})),
        "the flag \"f\" has the state \"ON\": it is ENABLED or DISABLED"
    );
    assert_eq!(
        refused(json!({"state": "ENABLED", "variants": {"on": true}, "targeting": {"$ref": "x"}})),
        "the flag \"f\" refers to the evaluator \"x\", which the file's $evaluators lack"
    );
}
