use std::path::{Path, PathBuf};

use axum::Router;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use serde_json::{Value, json};

use crate::convert::model::{Condition, Test};
use crate::convert::testing;

/// The conditions the constraint `constraint` gives, or why IoF has none.
fn constraint(constraint: Value) -> Result<Vec<Condition>, String> {
    let reader = super::Reader {
        environment: "production".to_owned(),
        firmware_version: None,
        segments: None,
    };
    reader.condition(&serde_json::from_value(constraint).unwrap())
}

#[test]
fn str_starts_with_becomes_a_prefix_condition_only_when_it_keeps_case() {
    let starts = |values: Value, inverted: bool, case_insensitive: bool| {
        constraint(json!({"contextName": "serialNumber", "operator": "STR_STARTS_WITH",
                          "values": values, "inverted": inverted,
                          "caseInsensitive": case_insensitive}))
    };
    assert_eq!(
        starts(json!(["SN-7", "SN-8"]), false, false),
        Ok(vec![Condition {
            field: "serialNumber".to_owned(),
            test: Test::StartsWith(vec!["SN-7".to_owned(), "SN-8".to_owned()]),
        }])
    );
    assert_eq!(
        starts(json!(["SN-7"]), false, true),
        Err("the constraint serialNumber STR_STARTS_WITH, which ignores case".to_owned())
    );
    assert_eq!(
        starts(json!(["SN-7"]), true, false),
        Err("the constraint serialNumber NOT STR_STARTS_WITH".to_owned())
    );
}

/// The cases read from a file; `api` is read from the Admin API's stand-in.
#[test]
fn the_samples_convert_to_their_golden_files_and_a_dry_run_accepts_them() {
    let samples = testing::samples("unleash");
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

/// Unleash's Admin API as far as the source calls it: the export of the case's
/// `export.json` for the environment `production` of the project `firmware`, and the
/// segments of its `segments.json`, for the token in its `env`.
fn stand_in(case: &Path) -> Router {
    let read = |file: &str| -> Value {
        serde_json::from_str(&std::fs::read_to_string(case.join(file)).unwrap()).unwrap()
    };
    let export = read("export.json");
    let segments = read("segments.json");
    let token = std::fs::read_to_string(case.join("env"))
        .unwrap()
        .trim()
        .strip_prefix("UNLEASH_TOKEN=")
        .unwrap()
        .to_owned();
    let allowed = move |headers: &HeaderMap| {
        headers.get("authorization").and_then(|v| v.to_str().ok()) == Some(token.as_str())
    };
    let export_allowed = allowed.clone();
    Router::new()
        .route(
            "/api/admin/features-batch/export",
            post(move |headers: HeaderMap, axum::Json(query): axum::Json<Value>| {
                let answer = if !export_allowed(&headers) {
                    (StatusCode::UNAUTHORIZED, Value::Null)
                } else if query["environment"] != "production"
                    || query["project"] != "firmware"
                    || query["downloadFile"] != false
                {
                    (StatusCode::BAD_REQUEST, query)
                } else {
                    (StatusCode::OK, export.clone())
                };
                async move { (answer.0, axum::Json(answer.1)) }
            }),
        )
        .route(
            "/api/admin/segments",
            get(move |headers: HeaderMap| {
                let answer = if allowed(&headers) {
                    (StatusCode::OK, segments.clone())
                } else {
                    (StatusCode::UNAUTHORIZED, Value::Null)
                };
                async move { (answer.0, axum::Json(answer.1)) }
            }),
        )
}

#[test]
fn an_export_of_another_environment_is_refused() {
    let export: super::Export = serde_json::from_str(
        r#"{"features": [], "featureStrategies": [],
            "featureEnvironments": [{"name": "a", "enabled": true, "featureName": "a", "environment": "staging"}]}"#,
    )
    .unwrap();
    let reader = super::Reader {
        environment: "production".to_owned(),
        firmware_version: None,
        segments: None,
    };
    assert_eq!(
        reader.holdings(export).unwrap_err().to_string(),
        "the export is of the environment \"staging\", not \"production\": export that one"
    );
}
