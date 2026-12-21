use std::path::Path;

use axum::Router;
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use serde_json::{Value, json};

use super::{Hub, Secret};
use crate::convert::testing;

/// The twins a stand-in for the hub answers with, two to a page.
const PAGE: usize = 2;

/// Each case under `samples/`. A case with `hub.json` reads the hub's query API, from a
/// stand-in that answers with the twins in it; any other reads its file of twins.
#[test]
fn the_samples_convert_to_their_golden_files_and_a_dry_run_accepts_them() {
    let samples = testing::samples("azure_twin");
    let mut cases: Vec<_> = std::fs::read_dir(&samples)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir())
        .collect();
    cases.sort();
    assert!(cases.iter().any(|case| case.join("hub.json").is_file()));
    assert!(cases.iter().any(|case| !case.join("hub.json").is_file()));
    for case in cases {
        if case.join("hub.json").is_file() {
            let (url, _runtime) = stand_in(&case);
            testing::check_sample(super::SOURCE, &case, &["--url".to_owned(), url]);
        } else {
            testing::check_sample(super::SOURCE, &case, &[]);
        }
    }
}

/// Starts a stand-in for IoT Hub's query API on a local port, on a runtime of its own,
/// answering with the case's `hub.json`: `devices`, the device twins, and `modules`, the
/// module twins.
fn stand_in(case: &Path) -> (String, tokio::runtime::Runtime) {
    let hub: Value =
        serde_json::from_str(&std::fs::read_to_string(case.join("hub.json")).unwrap()).unwrap();
    let router = Router::new().route(
        "/devices/query",
        post(move |uri: Uri, headers: HeaderMap, body: axum::Json<Value>| {
            let hub = hub.clone();
            async move { answer(&hub, &uri, &headers, &body) }
        }),
    );
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    runtime.spawn(async move { axum::serve(listener, router).await });
    (url, runtime)
}

/// One page of the twins the query selects, with a continuation token when more follow,
/// as IoT Hub answers `POST /devices/query`.
fn answer(hub: &Value, uri: &Uri, headers: &HeaderMap, body: &Value) -> Response {
    if uri.query() != Some("api-version=2021-04-12") {
        return (StatusCode::BAD_REQUEST, "no api-version").into_response();
    }
    let authorization = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if !(authorization
        .starts_with("SharedAccessSignature sr=contoso-fleet.azure-devices.net&sig=")
        && authorization.ends_with("&skn=registryRead"))
    {
        return (StatusCode::UNAUTHORIZED, "not signed").into_response();
    }
    let twins = match body["query"].as_str() {
        Some("SELECT * FROM devices") => hub["devices"].as_array().unwrap(),
        Some("SELECT * FROM devices.modules") => hub["modules"].as_array().unwrap(),
        _ => return (StatusCode::BAD_REQUEST, "an unknown query").into_response(),
    };
    let start: usize = headers
        .get("x-ms-continuation")
        .map_or(0, |token| token.to_str().unwrap().parse().unwrap());
    let end = (start + PAGE).min(twins.len());
    let page = axum::Json(Value::Array(twins[start..end].to_vec()));
    if end < twins.len() {
        ([("x-ms-continuation", end.to_string())], page).into_response()
    } else {
        page.into_response()
    }
}

/// A key and an expiry signed by an implementation of its own: Python's `hmac`, `base64`
/// and `urllib.parse.quote`.
#[test]
fn a_signature_is_the_hub_and_the_expiry_signed_with_the_key() {
    let hub = Hub::parse(&Secret::new(
        "HostName=Contoso-Fleet.azure-devices.net;SharedAccessKeyName=registryRead;\
         SharedAccessKey=c2VjcmV0LWtleS1mb3ItdGhlLXRlc3QtMDEyMzQ1Njc4OQ=="
            .to_owned(),
    ))
    .unwrap();
    assert_eq!(
        hub.signature(1_767_225_600),
        "SharedAccessSignature sr=contoso-fleet.azure-devices.net\
         &sig=kgPuUUhqNC3kuJdTZblJecIFe3Dzj4HYSVycP7niSOg%3D&se=1767225600&skn=registryRead"
    );
}

/// The same signer over a policy name that needs percent-encoding. The connector's copy,
/// connectors/azure-twin/src/hub.rs, checks the same two vectors.
#[test]
fn a_policy_name_is_percent_encoded_in_the_signature() {
    let hub = Hub::parse(&Secret::new(
        "HostName=fleet-2.azure-devices.net;SharedAccessKeyName=read & write/1;\
         SharedAccessKey=c2VjcmV0LWtleS1mb3ItdGhlLXRlc3QtMDEyMzQ1Njc4OQ=="
            .to_owned(),
    ))
    .unwrap();
    assert_eq!(
        hub.signature(1_798_761_600),
        "SharedAccessSignature sr=fleet-2.azure-devices.net\
             &sig=YZqe4cKqvsarxCNS1PaK4HYGN7P%2FmbZBYqjmB99c%2BBk%3D&se=1798761600\
             &skn=read%20%26%20write%2F1"
    );
}

#[test]
fn a_connection_string_that_is_not_a_hubs_is_refused_without_quoting_it() {
    let refused = |text: &str| {
        Hub::parse(&Secret::new(text.to_owned()))
            .err()
            .unwrap()
            .to_string()
    };
    assert_eq!(
        refused("HostName=h.azure-devices.net;DeviceId=d1;SharedAccessKey=c2VjcmV0"),
        "the IoT Hub connection string is a device's: give the hub's, of a shared access \
         policy that can read the registry"
    );
    assert_eq!(
        refused("HostName=h.azure-devices.net;SharedAccessKey=c2VjcmV0"),
        "the IoT Hub connection string has no SharedAccessKeyName"
    );
    let error = refused("HostName=h;SharedAccessKeyName=n;SharedAccessKey=not*base64");
    assert_eq!(
        error,
        "the IoT Hub connection string's SharedAccessKey is not base64"
    );
    assert!(!refused("secret-without-parts").contains("secret"));
}

#[test]
fn a_twin_with_no_device_id_and_a_device_with_two_are_refused() {
    let property = super::path("features").unwrap();
    let refused = |twins: Value| {
        super::holdings(twins.as_array().unwrap(), &property, &[])
            .err()
            .unwrap()
            .to_string()
    };
    assert!(refused(json!([{"properties": {}}])).contains("no deviceId"));
    assert_eq!(
        refused(json!([{"deviceId": "a"}, {"deviceId": "a"}])),
        "the device \"a\" has two twins"
    );
}

#[test]
fn a_property_path_is_names_a_twin_may_hold() {
    assert_eq!(
        super::path("config.flags").unwrap(),
        ["config".to_owned(), "flags".to_owned()]
    );
    for bad in ["", "config..flags", "$metadata", "a b"] {
        assert!(super::path(bad).is_err(), "{bad}");
    }
}
