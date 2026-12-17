use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::Router;
use axum::http::{HeaderMap, StatusCode, Uri};

use crate::convert::api::Api;
use crate::convert::source::Secret;
use crate::convert::testing;

/// The fleet every sample is, by its ID and its slug.
const FLEET: &str = "1834212";
const SLUG: &str = "acme/sensors";

/// The header the API key in every sample's `env` makes.
const HEADER: &str = "Bearer 9f2c4e7a1b3d5f60718293a4b5c6d7e8";

/// `text` with each `%XX` decoded.
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' && at + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[at + 1..at + 3]).unwrap();
            out.push(u8::from_str_radix(hex, 16).unwrap());
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

/// A stand-in for balena's API that answers each resource with `<api>/<resource>.json`. It
/// refuses a call without the samples' key, and answers no rows to a query of another
/// fleet.
async fn stand_in(api: PathBuf) -> String {
    let router = Router::new().fallback(move |uri: Uri, headers: HeaderMap| {
        let api = api.clone();
        async move {
            let key = headers.get("authorization").and_then(|v| v.to_str().ok());
            if key != Some(HEADER) {
                return (StatusCode::UNAUTHORIZED, "Unauthorized".to_owned());
            }
            let query = decode(uri.query().unwrap_or_default());
            let resource = uri.path().trim_start_matches("/v7/");
            let ours = if resource == "application" {
                query.contains(&format!("slug eq '{SLUG}'"))
            } else {
                query.contains(&format!(" eq {FLEET}"))
            };
            if !ours {
                return (StatusCode::OK, r#"{"d": []}"#.to_owned());
            }
            match std::fs::read_to_string(api.join(format!("{resource}.json"))) {
                Ok(text) => (StatusCode::OK, text),
                Err(_) => (StatusCode::NOT_FOUND, format!("no {resource}")),
            }
        }
    });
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
    let samples = testing::samples("balena");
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
fn a_fleet_the_key_cannot_read_is_named() {
    let api_folder = testing::samples("balena").join("prefix/api");
    let (runtime, url) = started(&api_folder);
    let api = Api::new(&url, Duration::ZERO)
        .unwrap()
        .secret_header("authorization", &Secret::new(HEADER.to_owned()))
        .unwrap();
    let error = runtime
        .block_on(super::fleet_id(&api, "acme/other"))
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "balena has no fleet \"acme/other\" that the API key can read"
    );
    assert_eq!(
        runtime.block_on(super::fleet_id(&api, "Acme/Sensors")).unwrap(),
        1_834_212
    );
}

#[test]
fn a_query_value_is_encoded() {
    assert_eq!(
        super::encode("slug eq 'a&b#c'"),
        "slug%20eq%20%27a%26b%23c%27"
    );
    assert_eq!(
        super::encode("device($select=uuid)"),
        "device($select=uuid)"
    );
}

#[test]
fn a_value_given_for_on_and_off_is_refused() {
    let matches = crate::convert::command(super::SOURCE)
        .no_binary_name(true)
        .try_get_matches_from([
            "--fleet", SLUG, "--prefix", "FEATURE_", "--on", "1,yes", "--off", "0,yes",
        ])
        .unwrap();
    let given = crate::convert::Given::new(
        matches,
        PathBuf::from("."),
        Box::new(|_| None),
        Duration::ZERO,
    );
    assert_eq!(
        super::Choice::of(&given).err().unwrap().to_string(),
        "the value \"yes\" is given both for on and for off"
    );
}
