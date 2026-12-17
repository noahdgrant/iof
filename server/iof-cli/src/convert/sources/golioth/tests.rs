use std::collections::HashMap;
use std::path::{Path, PathBuf};

use axum::{Json, Router};
use axum::http::{HeaderMap, StatusCode, Uri};
use serde_json::{Value, json};

use crate::convert::testing;

/// The project every sample is.
const PROJECT: &str = "acme-sensors";

/// The API key in every sample's `env`.
const KEY: &str = "gk_4f8a2c6e0b1d3e5f7a9c";

/// How many rows the stand-in answers in a page, whatever was asked, so the samples page.
const PAGE: usize = 2;

/// The rows of `<api>/<name>.json`.
fn rows(api: &Path, name: &str) -> Vec<Value> {
    let text = std::fs::read_to_string(api.join(format!("{name}.json"))).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// Whether a row's `name` field is set to something.
fn set(row: &Value, name: &str) -> Option<String> {
    row.get(name)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

/// A page of `rows`, as Golioth answers a list that pages, counted from page 0.
fn page(rows: &[Value], query: &HashMap<String, String>) -> Value {
    let at: usize = query.get("page").map_or(0, |page| page.parse().unwrap());
    let list: Vec<&Value> = rows.iter().skip(at * PAGE).take(PAGE).collect();
    json!({"list": list, "page": at, "perPage": PAGE, "total": rows.len()})
}

/// A stand-in for Golioth's management API, answering from `<api>/blueprints.json`,
/// `devices.json` and `settings.json`. It refuses a call without the samples' key. Its
/// settings without a filter are the project's alone, the narrowest Golioth may answer, so
/// a source that does not ask for each blueprint's and device's misses them.
async fn stand_in(api: PathBuf) -> String {
    let router = Router::new().fallback(
        move |uri: Uri, headers: HeaderMap| {
            let api = api.clone();
            async move {
                let query: HashMap<String, String> = uri
                    .query()
                    .unwrap_or_default()
                    .split('&')
                    .filter_map(|pair| pair.split_once('='))
                    .map(|(key, value)| (key.to_owned(), value.to_owned()))
                    .collect();
                let key = headers.get("x-api-key").and_then(|v| v.to_str().ok());
                if key != Some(KEY) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({"message": "unauthorized"})));
                }
                let Some(resource) = uri
                    .path()
                    .strip_prefix(&format!("/v1/projects/{PROJECT}/"))
                else {
                    return (StatusCode::NOT_FOUND, Json(json!({"message": "no project"})));
                };
                match resource {
                    "blueprints" | "devices" => {
                        (StatusCode::OK, Json(page(&rows(&api, resource), &query)))
                    }
                    "settings" => {
                        let level = |row: &Value| {
                            (set(row, "blueprintId"), set(row, "deviceId"))
                        };
                        let wanted = (
                            query.get("blueprintId").cloned(),
                            query.get("deviceId").cloned(),
                        );
                        let list: Vec<Value> = rows(&api, "settings")
                            .into_iter()
                            .filter(|row| {
                                let (blueprint, device) = level(row);
                                match &wanted {
                                    (None, None) => blueprint.is_none() && device.is_none(),
                                    (Some(_), _) => blueprint == wanted.0 && device.is_none(),
                                    (_, Some(_)) => device == wanted.1,
                                }
                            })
                            .collect();
                        let total = list.len();
                        (StatusCode::OK, Json(json!({"list": list, "total": total})))
                    }
                    _ => (StatusCode::NOT_FOUND, Json(json!({"message": "not found"}))),
                }
            }
        },
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await });
    url
}

/// Starts a stand-in on a runtime of its own, which lives as long as the answer.
fn started(api: &Path) -> (tokio::runtime::Runtime, String) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let url = runtime.block_on(stand_in(api.to_path_buf()));
    (runtime, url)
}

#[test]
fn the_samples_convert_to_their_golden_files_and_a_dry_run_accepts_them() {
    let samples = testing::samples("golioth");
    let mut cases: Vec<PathBuf> = std::fs::read_dir(&samples)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir())
        .collect();
    cases.sort();
    assert!(!cases.is_empty());
    for case in cases {
        let (_runtime, url) = started(&case.join("api"));
        testing::check_sample(super::SOURCE, &case, &["--url".into(), url]);
    }
}

#[test]
fn a_project_the_key_cannot_read_is_named() {
    let (runtime, url) = started(&testing::samples("golioth").join("project/api"));
    let api = crate::convert::api::Api::new(&url, std::time::Duration::ZERO)
        .unwrap()
        .secret_header(
            "x-api-key",
            &crate::convert::source::Secret::new(KEY.to_owned()),
        )
        .unwrap();
    let error = runtime
        .block_on(super::Project::fetch(&api, "other"))
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("/v1/projects/other/blueprints"), "{error}");
    assert!(error.contains("404"), "{error}");
}

#[test]
fn a_path_segment_is_encoded() {
    assert_eq!(super::encode("acme sensors/1"), "acme%20sensors%2F1");
    assert_eq!(super::encode("a-b_c.d~9"), "a-b_c.d~9");
}

#[test]
fn a_blueprint_is_named_by_its_id_where_its_name_would_be_ambiguous() {
    let blueprint = |id: &str, name: &str| super::Blueprint {
        id: id.to_owned(),
        name: name.to_owned(),
    };
    let labels = super::labels(&[
        blueprint("b1", "tracker"),
        blueprint("b2", "tracker"),
        blueprint("b3", "none"),
        blueprint("b4", ""),
        blueprint("b5", "gateway"),
    ]);
    let got: Vec<&str> = ["b1", "b2", "b3", "b4", "b5"]
        .iter()
        .map(|id| labels[*id].as_str())
        .collect();
    assert_eq!(got, ["b1", "b2", "b3", "b4", "gateway"]);
}

#[test]
fn a_setting_of_a_device_the_project_does_not_list_is_kept_by_its_id() {
    let project = super::Project {
        blueprints: Vec::new(),
        devices: Vec::new(),
        settings: vec![super::Setting {
            id: "s1".to_owned(),
            key: "NEW_RADIO".to_owned(),
            data_type: "boolean".to_owned(),
            value: json!(false),
            blueprint_id: None,
            device_id: Some("65b0c1d2e3f4a5b6c7d8e9ff".to_owned()),
        }],
    };
    let holdings = project.holdings();
    assert_eq!(
        holdings.flags[0].devices,
        [crate::convert::model::DeviceState {
            id: "65b0c1d2e3f4a5b6c7d8e9ff".to_owned(),
            on: false,
        }]
    );
    assert!(holdings.warnings[0].detail.contains("do not include"));
}
