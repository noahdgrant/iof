use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use axum::Router;
use axum::extract::Query;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::get;
use serde_json::{Value, json};

use super::{Branch, Reader};
use crate::convert::model::{Condition, Test};
use crate::convert::testing;

fn reader() -> Reader {
    Reader {
        environment: "production".to_owned(),
        device_id: "id".to_owned(),
        firmware_version: Some("fwVersion".to_owned()),
        groups: None,
    }
}

fn on(field: &str, test: Test) -> Condition {
    Condition {
        field: field.to_owned(),
        test,
    }
}

fn conditions(conditions: Vec<Condition>) -> Branch {
    Branch {
        devices: None,
        conditions,
    }
}

#[test]
fn each_operator_with_an_equal_becomes_its_condition() {
    let read = |condition: Value| reader().condition(&condition.to_string());
    assert_eq!(
        read(json!({"region": "eu", "tier": {"$ne": 3}, "beta": true})),
        Ok(vec![conditions(vec![
            on("beta", Test::Equals("true".to_owned())),
            on("region", Test::Equals("eu".to_owned())),
            on("tier", Test::NotEquals("3".to_owned())),
        ])])
    );
    assert_eq!(
        read(json!({"site": {"$in": ["a", "b"]}, "batch": {"$nin": ["B7"]}})),
        Ok(vec![conditions(vec![
            on("batch", Test::NotEquals("B7".to_owned())),
            on("site", Test::In(vec!["a".to_owned(), "b".to_owned()])),
        ])])
    );
    assert_eq!(
        read(json!({"fwVersion": {"$vgte": "2.1", "$vlt": "3.0"}, "hw": {"$vlt": "4"}})),
        Ok(vec![conditions(vec![
            on(
                "firmware.version",
                Test::Range("2.1".to_owned(), "3.0".to_owned())
            ),
            on("hw", Test::Below("4".to_owned())),
        ])])
    );
    assert_eq!(read(json!({})), Ok(vec![Branch::default()]));
    assert_eq!(reader().condition(""), Ok(vec![Branch::default()]));
}

#[test]
fn a_flat_or_becomes_a_branch_each_and_an_and_joins() {
    let read = |condition: Value| reader().condition(&condition.to_string());
    assert_eq!(
        read(json!({"model": "X1", "$or": [{"country": "CA"}, {"country": "MX"}]})),
        Ok(vec![
            conditions(vec![
                on("country", Test::Equals("CA".to_owned())),
                on("model", Test::Equals("X1".to_owned())),
            ]),
            conditions(vec![
                on("country", Test::Equals("MX".to_owned())),
                on("model", Test::Equals("X1".to_owned())),
            ]),
        ])
    );
    assert_eq!(
        read(json!({"$and": [{"a": "1"}, {"b": "2"}]})),
        Ok(vec![conditions(vec![
            on("a", Test::Equals("1".to_owned())),
            on("b", Test::Equals("2".to_owned())),
        ])])
    );
    assert_eq!(
        read(json!({"$or": [{"$and": [{"a": "1"}]}]})),
        Err("$and nested more than one level deep".to_owned())
    );
}

#[test]
fn an_operator_with_no_equal_is_named() {
    let read = |condition: Value| reader().condition(&condition.to_string());
    for (condition, why) in [
        (json!({"v": {"$veq": "1.0"}}), "the operator $veq on \"v\""),
        (json!({"v": {"$vgt": "1.0"}}), "the operator $vgt on \"v\""),
        (json!({"n": {"$gt": 3}}), "the operator $gt on \"n\""),
        (json!({"s": {"$regex": "^a"}}), "the operator $regex on \"s\""),
        (json!({"s": {"$exists": true}}), "the operator $exists on \"s\""),
        (json!({"$not": {"a": "1"}}), "the operator $not"),
        (json!({"$nor": [{"a": "1"}]}), "the operator $nor"),
        (
            json!({"tags": ["a"]}),
            "a condition on \"tags\" that matches a whole object or list",
        ),
    ] {
        assert_eq!(read(condition.clone()), Err(why.to_owned()), "{condition}");
    }
    assert_eq!(
        reader().condition("[1]"),
        Err("the condition [1], which is not a JSON object".to_owned())
    );
}

#[test]
fn the_device_id_attribute_lists_devices() {
    let read = |condition: Value| reader().condition(&condition.to_string());
    assert_eq!(
        read(json!({"id": {"$in": ["d1", "d2"]}})),
        Ok(vec![Branch {
            devices: Some(vec!["d1".to_owned(), "d2".to_owned()]),
            conditions: Vec::new(),
        }])
    );
    assert_eq!(
        read(json!({"id": {"$ne": "d1"}})),
        Err("the attribute \"id\" tested other than by a value or a list".to_owned())
    );
}

#[test]
fn a_prerequisite_is_met_by_a_parent_that_is_the_same_for_every_device() {
    assert_eq!(super::met(r#"{"value": true}"#, &json!(true)), Some(true));
    assert_eq!(super::met(r#"{"value": true}"#, &Value::Null), Some(false));
    assert_eq!(
        super::met(r#"{"value": {"$exists": true}}"#, &json!(false)),
        Some(true)
    );
    assert_eq!(super::met(r#"{"value": {"$gt": 1}}"#, &json!(2)), None);
}

/// The cases read from a file; `api` is read from the REST API's stand-in.
#[test]
fn the_samples_convert_to_their_golden_files_and_a_dry_run_accepts_them() {
    let samples = testing::samples("growthbook");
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
                    .send(format!("http://{}/api", listener.local_addr().unwrap()))
                    .unwrap();
                axum::serve(listener, stand_in(&case)).await.unwrap();
            });
    });
    receiver.recv().unwrap()
}

/// GrowthBook's REST API as far as the source calls it: the case's `features.json` for the
/// project `prj_firmware` and its `saved-groups.json`, for the key in its `env`. It answers
/// two at a time whatever the limit asked, as an API may, so the source must follow its
/// pages.
fn stand_in(case: &Path) -> Router {
    let read = |file: &str| -> Vec<Value> {
        serde_json::from_str(&std::fs::read_to_string(case.join(file)).unwrap()).unwrap()
    };
    let features = read("features.json");
    let groups = read("saved-groups.json");
    let key = std::fs::read_to_string(case.join("env"))
        .unwrap()
        .trim()
        .strip_prefix("GROWTHBOOK_API_KEY=")
        .unwrap()
        .to_owned();
    let bearer = format!("Bearer {key}");
    let list = move |items: Vec<Value>, member: &'static str, project: bool| {
        let bearer = bearer.clone();
        get(
            move |headers: HeaderMap, Query(query): Query<BTreeMap<String, String>>| {
                let allowed = headers.get("authorization").and_then(|v| v.to_str().ok())
                    == Some(bearer.as_str());
                let offset: usize = query["offset"].parse().unwrap();
                let answer = if !allowed {
                    (StatusCode::UNAUTHORIZED, Value::Null)
                } else if query["limit"] != "100"
                    || project && query.get("projectId").map(String::as_str) != Some("prj_firmware")
                {
                    (StatusCode::BAD_REQUEST, json!(query))
                } else {
                    let page: Vec<Value> = items.iter().skip(offset).take(2).cloned().collect();
                    let next = offset + page.len();
                    let more = next < items.len();
                    (
                        StatusCode::OK,
                        json!({
                            member: page, "limit": 2, "offset": offset, "count": page.len(),
                            "total": items.len(), "hasMore": more,
                            "nextOffset": if more { json!(next) } else { Value::Null },
                        }),
                    )
                };
                async move { (answer.0, axum::Json(answer.1)) }
            },
        )
    };
    Router::new()
        .route("/api/v2/features", list(features, "features", true))
        .route("/api/v1/saved-groups", list(groups, "savedGroups", false))
}

#[test]
fn an_environment_no_feature_has_is_refused() {
    let features: Vec<super::Feature> = serde_json::from_value(json!([
        {"id": "a", "environments": {"prod": {"enabled": true, "defaultValue": "true"}}}
    ]))
    .unwrap();
    assert_eq!(
        reader().holdings(&features).unwrap_err().to_string(),
        "no feature has the environment \"production\"; they have \"prod\""
    );
}
