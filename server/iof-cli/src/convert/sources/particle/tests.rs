use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::Router;
use axum::http::{HeaderMap, StatusCode, Uri};

use crate::convert::api::Api;
use crate::convert::source::Secret;
use crate::convert::testing;

/// The product every sample is, by its ID and its slug.
const PRODUCT: &str = "21734";
const SLUG: &str = "acme-sensors-v2";

/// The header the token in every sample's `env` or token file makes.
const HEADER: &str = "Bearer 5c1e9a7d3f2b4806a1c9e3d7b5f20468ac13e79b";

/// A stand-in for Particle's API that answers from the files in `api`: `env.json` for the
/// product's environment, `env-<device>.json` for a device's, and `devices-<page>.json` for
/// a page of the product's devices. It refuses a call without the samples' token, and
/// answers 404 for another product and for a file it lacks, as for a device with no
/// environment of its own.
async fn stand_in(api: PathBuf) -> String {
    let router = Router::new().fallback(move |uri: Uri, headers: HeaderMap| {
        let api = api.clone();
        async move {
            let token = headers.get("authorization").and_then(|v| v.to_str().ok());
            if token != Some(HEADER) {
                return (StatusCode::UNAUTHORIZED, "{}".to_owned());
            }
            let Some(rest) = uri.path().strip_prefix("/v1/products/") else {
                return (StatusCode::NOT_FOUND, "{}".to_owned());
            };
            let (product, rest) = rest.split_once('/').unwrap_or((rest, ""));
            if product != PRODUCT && product != SLUG {
                return (StatusCode::NOT_FOUND, "{}".to_owned());
            }
            let file = match rest.split_once('/') {
                None if rest == "env" => "env.json".to_owned(),
                Some(("env", device)) => format!("env-{device}.json"),
                None if rest == "devices" => {
                    let query = uri.query().unwrap_or_default();
                    assert!(query.contains("perPage=100"), "{query}");
                    let page = query
                        .split('&')
                        .find_map(|pair| pair.strip_prefix("page="))
                        .unwrap_or("1");
                    format!("devices-{page}.json")
                }
                _ => return (StatusCode::NOT_FOUND, "{}".to_owned()),
            };
            match std::fs::read_to_string(api.join(&file)) {
                Ok(text) => (StatusCode::OK, text),
                Err(_) => (StatusCode::NOT_FOUND, format!("{{\"error\": \"no {file}\"}}")),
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
    let samples = testing::samples("particle");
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
fn a_product_the_token_cannot_read_is_named() {
    let api_folder = testing::samples("particle").join("product/api");
    let (runtime, url) = started(&api_folder);
    let api = Api::new(&url, Duration::ZERO)
        .unwrap()
        .secret_header("authorization", &Secret::new(HEADER.to_owned()))
        .unwrap();
    let error = runtime
        .block_on(super::Fetched::fetch(&api, "acme-other"))
        .err()
        .unwrap();
    assert_eq!(
        error.to_string(),
        "Particle has no product \"acme-other\" that the token can read"
    );
}

#[test]
fn a_product_that_is_not_an_id_or_a_slug_is_refused() {
    assert!(super::product("acme-sensors-v2").is_ok());
    assert!(super::product("21734").is_ok());
    assert_eq!(
        super::product("acme/../x").unwrap_err().to_string(),
        "\"acme/../x\" is not a Particle product's ID or slug"
    );
    assert!(super::product(" ").is_err());
}
