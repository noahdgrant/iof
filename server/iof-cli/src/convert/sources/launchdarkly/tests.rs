use std::path::{Path, PathBuf};

use axum::Router;
use axum::extract::Path as Segments;
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::routing::get;
use serde_json::{Value, json};

use crate::convert::model::{Condition, Selects, Test};
use crate::convert::testing;

fn reader(context_kind: &str) -> super::Reader {
    super::Reader {
        environment: "production".to_owned(),
        context_kind: context_kind.to_owned(),
        firmware_version: Some("firmwareVersion".to_owned()),
        segments: None,
    }
}

/// The conditions the clause `clause` gives a reader of the context kind `device`, or why
/// IoF has none.
fn clause(clause: Value) -> Result<Vec<Condition>, String> {
    reader("device").condition(&serde_json::from_value(clause).unwrap())
}

fn one(field: &str, test: Test) -> Result<Vec<Condition>, String> {
    Ok(vec![Condition {
        field: field.to_owned(),
        test,
    }])
}

#[test]
fn in_becomes_equals_or_a_list_and_negated_its_opposite() {
    let tested = |values: Value, negate: bool| {
        clause(json!({"attribute": "region", "op": "in", "values": values,
                      "negate": negate, "contextKind": "device"}))
    };
    assert_eq!(tested(json!(["eu"]), false), one("region", Test::Equals("eu".into())));
    assert_eq!(tested(json!(["eu"]), true), one("region", Test::NotEquals("eu".into())));
    assert_eq!(
        tested(json!(["eu", "us"]), false),
        one("region", Test::In(vec!["eu".into(), "us".into()]))
    );
    assert_eq!(
        tested(json!(["eu", "us"]), true),
        one("region", Test::NotIn(vec!["eu".into(), "us".into()]))
    );
    assert_eq!(
        tested(json!([3]), false),
        Err("the clause region in, with the value 3, which is not text".to_owned())
    );
}

#[test]
fn sem_ver_less_than_becomes_below_the_highest_and_negated_at_least_it() {
    let tested = |values: Value, negate: bool| {
        clause(json!({"attribute": "firmwareVersion", "op": "semVerLessThan",
                      "values": values, "negate": negate, "contextKind": "device"}))
    };
    assert_eq!(
        tested(json!(["2.0.0", "10.1.0"]), false),
        one("firmware.version", Test::Below("10.1.0".into()))
    );
    assert_eq!(
        tested(json!(["2.0.0"]), true),
        one("firmware.version", Test::AtLeast("2.0.0".into()))
    );
    assert_eq!(
        tested(json!(["next"]), false),
        Err("the clause firmwareVersion semVerLessThan, with a value that is not a version"
            .to_owned())
    );
}

#[test]
fn starts_with_keeps_case_and_other_operators_have_no_equal() {
    assert_eq!(
        clause(json!({"attribute": "serial", "op": "startsWith", "values": ["SN-7"],
                      "contextKind": "device"})),
        one("serial", Test::StartsWith(vec!["SN-7".into()]))
    );
    for (op, negate) in [
        ("startsWith", true),
        ("endsWith", false),
        ("contains", false),
        ("matches", false),
        ("greaterThan", false),
        ("before", false),
        ("semVerEqual", false),
        ("semVerGreaterThan", false),
        ("semVerGreaterThan", true),
    ] {
        let shown = format!("the clause serial {}{op}", if negate { "not " } else { "" });
        assert_eq!(
            clause(json!({"attribute": "serial", "op": op, "values": ["7"], "negate": negate,
                          "contextKind": "device"})),
            Err(shown)
        );
    }
}

#[test]
fn a_clause_on_another_context_kind_has_no_equal() {
    assert_eq!(
        clause(json!({"attribute": "region", "op": "in", "values": ["eu"]})),
        Err("the clause region in, on the context kind \"user\"".to_owned())
    );
}

#[test]
fn the_key_alone_is_a_list_of_devices_and_beside_others_has_no_equal() {
    let clauses = |value: Value| -> Vec<super::Clause> { serde_json::from_value(value).unwrap() };
    let key = json!({"attribute": "key", "op": "in", "values": ["pump-1", "pump-2"],
                     "contextKind": "device"});
    assert_eq!(
        reader("device").selects(&clauses(json!([key]))),
        vec![(
            None,
            Selects::Devices(vec!["pump-1".into(), "pump-2".into()])
        )]
    );
    let region = json!({"attribute": "region", "op": "in", "values": ["eu"],
                        "contextKind": "device"});
    assert_eq!(
        reader("device").selects(&clauses(json!([key, region]))),
        vec![(
            None,
            Selects::NoEqual("the clause key in, beside other clauses".to_owned())
        )]
    );
}

#[test]
fn a_flags_file_that_holds_part_of_the_list_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("flags.json");
    std::fs::write(&path, r#"{"items": [], "totalCount": 3}"#).unwrap();
    assert_eq!(
        super::pages::<super::LdFlag>("flags", &[path])
            .err()
            .unwrap()
            .to_string(),
        "the flags files hold 0 of 3 flags: give a file for each page"
    );
}

/// The cases read from files; `api` is read from the REST API's stand-in.
#[test]
fn the_samples_convert_to_their_golden_files_and_a_dry_run_accepts_them() {
    let samples = testing::samples("launchdarkly");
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

/// How many items the stand-in answers in a page, fewer than the source asks for, as the
/// API may.
const STAND_IN_PAGE: usize = 2;

/// LaunchDarkly's REST API as far as the source calls it: the flags of the case's
/// `flags.json` and the segments of its `segments.json`, for the project `firmware` and the
/// environment `production`, a page at a time, for the token in its `env`.
fn stand_in(case: &Path) -> Router {
    let read = |file: &str| -> Vec<Value> {
        let list: Value =
            serde_json::from_str(&std::fs::read_to_string(case.join(file)).unwrap()).unwrap();
        list["items"].as_array().unwrap().clone()
    };
    let flags = read("flags.json");
    let segments = read("segments.json");
    let token = std::fs::read_to_string(case.join("env"))
        .unwrap()
        .trim()
        .strip_prefix("LD_ACCESS_TOKEN=")
        .unwrap()
        .to_owned();
    let allowed = move |headers: &HeaderMap| {
        let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
        header("authorization") == Some(token.as_str())
            && header("ld-api-version") == Some(super::API_VERSION)
    };
    let flags_allowed = allowed.clone();
    Router::new()
        .route(
            "/api/v2/flags/{project}",
            get(
                move |Segments(project): Segments<String>, uri: Uri, headers: HeaderMap| {
                    let answer = if !flags_allowed(&headers) {
                        (StatusCode::UNAUTHORIZED, Value::Null)
                    } else if project != "firmware"
                        || query(&uri, "env") != Some("production")
                        || query(&uri, "summary") != Some("0")
                        || query(&uri, "filter") != Some("filterEnv:production")
                    {
                        (StatusCode::BAD_REQUEST, Value::Null)
                    } else {
                        (StatusCode::OK, page(&flags, &uri))
                    };
                    async move { (answer.0, axum::Json(answer.1)) }
                },
            ),
        )
        .route(
            "/api/v2/segments/{project}/{environment}",
            get(
                move |Segments((project, environment)): Segments<(String, String)>,
                      uri: Uri,
                      headers: HeaderMap| {
                    let answer = if !allowed(&headers) {
                        (StatusCode::UNAUTHORIZED, Value::Null)
                    } else if project != "firmware" || environment != "production" {
                        (StatusCode::NOT_FOUND, Value::Null)
                    } else {
                        (StatusCode::OK, page(&segments, &uri))
                    };
                    async move { (answer.0, axum::Json(answer.1)) }
                },
            ),
        )
}

/// The value of the query parameter `name`.
fn query<'a>(uri: &'a Uri, name: &str) -> Option<&'a str> {
    uri.query()?
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value)
}

/// The page of `items` at the URI's offset, with a link to the next when there is one.
fn page(items: &[Value], uri: &Uri) -> Value {
    let offset: usize = query(uri, "offset").unwrap_or("0").parse().unwrap();
    let end = (offset + STAND_IN_PAGE).min(items.len());
    let mut links = json!({"self": {"href": uri.to_string()}});
    if end < items.len() {
        let next = uri
            .to_string()
            .replace(&format!("offset={offset}"), &format!("offset={end}"));
        links["next"] = json!({"href": next});
    }
    json!({"items": items[offset..end], "totalCount": items.len(), "_links": links})
}
