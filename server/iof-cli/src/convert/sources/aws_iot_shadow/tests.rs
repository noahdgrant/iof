use std::path::{Path, PathBuf};

use axum::Router;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use super::sigv4::{self, Keys, Scope};
use crate::convert::{Secret, testing};

/// The folder that holds a case's stand-in for the API. A case without one reads files.
const STAND_IN: &str = "stand-in";

/// The page token the stand-in's first page of things ends with, which needs encoding.
const NEXT_TOKEN: &str = "AAEAAWfl+2x/aBc=";

#[test]
fn the_samples_convert_to_their_golden_files_and_a_dry_run_accepts_them() {
    let samples = testing::samples("aws_iot_shadow");
    let mut cases: Vec<PathBuf> = std::fs::read_dir(&samples)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir())
        .collect();
    cases.sort();
    assert!(cases.iter().any(|case| case.join(STAND_IN).is_dir()));
    for case in cases {
        if case.join(STAND_IN).is_dir() {
            let url = start(&case);
            let more = ["--url".to_owned(), url.clone(), "--data-url".to_owned(), url];
            testing::check_sample(super::SOURCE, &case, &more);
        } else {
            testing::check_sample(super::SOURCE, &case, &[]);
        }
    }
}

/// The case's `env`, by name.
fn env(case: &Path) -> Vec<(String, String)> {
    std::fs::read_to_string(case.join("env"))
        .unwrap()
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

/// Starts the stand-in for AWS IoT's API and data endpoint on a thread of its own, and
/// answers its URL. It answers from the case's `stand-in` folder, and refuses a call whose
/// signature is not the one the case's credentials make of the call as it arrived.
fn start(case: &Path) -> String {
    let folder = case.join(STAND_IN);
    let env = env(case);
    let variable = |name: &str| {
        env.iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
            .unwrap()
    };
    let keys = std::sync::Arc::new((
        variable("AWS_ACCESS_KEY_ID"),
        variable("AWS_SECRET_ACCESS_KEY"),
        variable("AWS_SESSION_TOKEN"),
    ));
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async move {
            let router = Router::new().fallback(move |request: Request| {
                let folder = folder.clone();
                let keys = keys.clone();
                async move { answer(&folder, &keys, request) }
            });
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            sender
                .send(format!("http://{}", listener.local_addr().unwrap()))
                .unwrap();
            axum::serve(listener, router).await.unwrap();
        });
    });
    receiver.recv().unwrap()
}

fn answer(folder: &Path, keys: &(String, String, String), request: Request) -> Response {
    let path = request.uri().path().to_owned();
    let query = request.uri().query().unwrap_or_default().to_owned();
    let service = if path.starts_with("/things/") {
        "iotdata"
    } else {
        "iot"
    };
    if let Err(why) = check_signature(keys, service, &request) {
        let body = json!({"message": why});
        return (StatusCode::FORBIDDEN, axum::Json(body)).into_response();
    }
    let read = |file: PathBuf| -> Option<Value> {
        let text = std::fs::read_to_string(file).ok()?;
        Some(serde_json::from_str(&text).unwrap())
    };
    let pairs: Vec<(&str, &str)> = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .collect();
    let param = |name: &str| {
        pairs
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| *value)
    };
    if path == "/things" {
        assert_eq!(param("maxResults"), Some("250"));
        assert_eq!(param("thingTypeName"), Some("pump-controller"));
        let page = match param("nextToken") {
            None => "things-1.json",
            Some(token) => {
                assert_eq!(token, sigv4::encode(NEXT_TOKEN));
                "things-2.json"
            }
        };
        return axum::Json(read(folder.join(page)).unwrap()).into_response();
    }
    if let Some(thing) = path
        .strip_prefix("/things/")
        .and_then(|rest| rest.strip_suffix("/shadow"))
    {
        assert_eq!(param("name"), Some("flags"));
        return match read(folder.join("shadows").join(format!("{thing}.json"))) {
            Some(shadow) => axum::Json(shadow).into_response(),
            None => {
                let body = json!({"code": 404, "message": "No shadow exists with name: 'flags'"});
                (StatusCode::NOT_FOUND, axum::Json(body)).into_response()
            }
        };
    }
    StatusCode::NOT_FOUND.into_response()
}

/// Signs the call as it arrived, with the headers it says it signed, and compares.
fn check_signature(
    keys: &(String, String, String),
    service: &str,
    request: &Request,
) -> Result<(), String> {
    let header = |name: &str| {
        request
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .ok_or(format!("no {name} header"))
    };
    if header("x-amz-security-token")? != keys.2 {
        return Err("the security token is not the case's".to_owned());
    }
    let authorization = header("authorization")?;
    let signed = authorization
        .split_once("SignedHeaders=")
        .and_then(|(_, rest)| rest.split_once(','))
        .ok_or("no SignedHeaders")?
        .0;
    let headers: Vec<(String, String)> = signed
        .split(';')
        .map(|name| Ok((name.to_owned(), header(name)?.to_owned())))
        .collect::<Result<_, String>>()?;
    let expected = sigv4::authorization(
        &sigv4::Request {
            method: request.method().as_str(),
            path: request.uri().path(),
            query: request.uri().query().unwrap_or_default(),
            headers: &headers,
            body: b"",
        },
        &Keys {
            access_key_id: Secret::new(keys.0.clone()),
            secret_access_key: Secret::new(keys.1.clone()),
            session_token: None,
        },
        &Scope {
            region: "eu-west-1",
            service,
        },
        header("x-amz-date")?,
    );
    if authorization == expected {
        Ok(())
    } else {
        Err(format!("the signature does not match: {authorization}"))
    }
}

#[test]
fn a_things_file_of_only_its_first_page_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("things.json"),
        r#"{"things": [], "nextToken": "AAEA"}"#,
    )
    .unwrap();
    std::fs::create_dir(dir.path().join("shadows")).unwrap();
    let matches = crate::convert::command(super::SOURCE)
        .no_binary_name(true)
        .try_get_matches_from(["--things", "things.json", "--shadows", "shadows"])
        .unwrap();
    let given = crate::convert::Given::new(
        matches,
        dir.path().to_path_buf(),
        Box::new(|_| None),
        std::time::Duration::ZERO,
    );
    let error = super::from_files(&given).err().unwrap().to_string();
    assert!(error.contains("nextToken"), "{error}");
}

#[test]
fn the_data_endpoint_is_the_address_describe_endpoint_gives() {
    let answer = json!({"endpointAddress": "a1b2c3d4e5f6g7-ats.iot.eu-west-1.amazonaws.com"});
    assert_eq!(
        super::data_endpoint(&answer).unwrap(),
        "https://a1b2c3d4e5f6g7-ats.iot.eu-west-1.amazonaws.com"
    );
    assert!(super::data_endpoint(&json!({})).is_err());
}

#[test]
fn without_credentials_it_stops_before_any_call() {
    let matches = crate::convert::command(super::SOURCE)
        .no_binary_name(true)
        .try_get_matches_from(["--region", "eu-west-1", "--url", "http://127.0.0.1:9"])
        .unwrap();
    let given = crate::convert::Given::new(
        matches,
        PathBuf::from("."),
        Box::new(|_| None),
        std::time::Duration::ZERO,
    );
    let wanted = super::Wanted::of(&given);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let error = runtime
        .block_on(super::from_api(&given, &wanted))
        .err()
        .unwrap()
        .to_string();
    assert_eq!(
        error,
        "no AWS access key ID: set AWS_ACCESS_KEY_ID or pass --access-key-id-file FILE"
    );
}
