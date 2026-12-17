use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use axum::Router;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::signature::{KeyPair, RSA_PKCS1_2048_8192_SHA256, UnparsedPublicKey};
use serde_json::{Value, json};

use super::expression::{Shape, shape};
use crate::convert::model::{Condition, Selects, Serve, Test};
use crate::convert::testing;

/// What the expression selects, with `app.version` as the firmware version.
fn read(expression: &str) -> Result<Shape, String> {
    let shared = BTreeSet::from(["shared".to_owned()]);
    shape(expression, Some("app.version"), &shared)
}

fn conditions(tests: Vec<(&str, Test)>) -> Shape {
    Shape {
        conditions: tests
            .into_iter()
            .map(|(field, test)| Condition {
                field: field.to_owned(),
                test,
            })
            .collect(),
        devices: None,
        percent: None,
    }
}

fn text(value: &str) -> String {
    value.to_owned()
}

#[test]
fn each_element_with_an_equal_becomes_its_condition() {
    assert_eq!(
        read("app.version.>=(['2.0.0']) && app.version.<(['3.0.0'])"),
        Ok(conditions(vec![(
            "firmware.version",
            Test::Range(text("2.0.0"), text("3.0.0"))
        )]))
    );
    assert_eq!(
        read("app.build >= '120'"),
        Ok(conditions(vec![("app_build", Test::AtLeast(text("120")))]))
    );
    assert_eq!(
        read("version(app.customSignal['bootloader']) < '1.4'"),
        Ok(conditions(vec![("bootloader", Test::Below(text("1.4")))]))
    );
    assert_eq!(
        read("app.customSignal['hardware'].exactlyMatches(['gw-2', 'gw-3']) && app.customSignal['site'] != 'lab'"),
        Ok(conditions(vec![
            ("hardware", Test::In(vec![text("gw-2"), text("gw-3")])),
            ("site", Test::NotEquals(text("lab"))),
        ]))
    );
    assert_eq!(
        read("app.customSignal['batch'] == 7"),
        Ok(conditions(vec![("batch", Test::Equals(text("7")))]))
    );
    assert_eq!(
        read("device.os == 'android' && device.country in ['de', 'fr'] && device.language in ['de-DE'] && app.id == '1:42:android:ab'"),
        Ok(conditions(vec![
            ("device_os", Test::Equals(text("android"))),
            ("device_country", Test::In(vec![text("de"), text("fr")])),
            ("device_language", Test::Equals(text("de-DE"))),
            ("app_id", Test::Equals(text("1:42:android:ab"))),
        ]))
    );
}

#[test]
fn installation_ids_are_devices_and_a_percent_is_a_share() {
    assert_eq!(
        read("app.firebaseInstallationId in ['fid-1', 'fid-2']"),
        Ok(Shape {
            conditions: Vec::new(),
            devices: Some(vec![text("fid-1"), text("fid-2")]),
            percent: None,
        })
    );
    let share = |expression| read(expression).map(|shape| (shape.percent, shape.is_share()));
    assert_eq!(share("percent <= 12.5"), Ok((Some(12.5), true)));
    assert_eq!(share("percent between 0 and 30"), Ok((Some(30.0), true)));
    assert_eq!(share("percent('mine') <= 5"), Ok((Some(5.0), true)));
    assert_eq!(
        share("device.os == 'ios' && percent <= 40"),
        Ok((Some(40.0), false))
    );
}

#[test]
fn an_element_with_no_equal_says_which() {
    let no_equal = |expression: &str| read(expression).unwrap_err();
    assert_eq!(
        no_equal("percent > 20"),
        "the element percent > 20, a percentage IoF can carry only as percent <= N or \
         between 0 and N, once"
    );
    assert_eq!(
        no_equal("percent between 20 and 60"),
        "the element percent between 20 and 60, a percentage IoF can carry only as \
         percent <= N or between 0 and N, once"
    );
    assert_eq!(
        no_equal("percent('shared') <= 10"),
        "the element percent('shared') <= 10, whose seed other conditions share to split \
         devices together"
    );
    assert_eq!(
        no_equal("app.version.>(['2.0'])"),
        "the element app.version.>(['2.0']), where IoF compares versions by at least (>=) \
         and below (<)"
    );
    assert_eq!(
        no_equal("app.userProperty['tier'].exactlyMatches(['gold'])"),
        "the element app.userProperty['tier'].exactlyMatches(['gold'])"
    );
    assert_eq!(
        no_equal("app.customSignal['site'].contains(['lab'])"),
        "the element app.customSignal['site'].contains(['lab'])"
    );
    assert_eq!(
        no_equal("app.customSignal['level'] > 3"),
        "the element app.customSignal['level'] > 3"
    );
    assert_eq!(
        no_equal("device.os == 'ios' || device.os == 'android'"),
        "the expression \"device.os == 'ios' || device.os == 'android'\", which joins with \
         || or !, where only && is documented"
    );
    assert_eq!(
        no_equal("app.firebaseInstallationId in ['a'] && device.os == 'ios'"),
        "the expression \"app.firebaseInstallationId in ['a'] && device.os == 'ios'\", which \
         joins a list of installation IDs to other elements, which one group can't hold"
    );
    assert_eq!(
        no_equal("device.os == 'ios"),
        "the expression \"device.os == 'ios\", which IoF can't read"
    );
}

/// The rules of the boolean parameter with these conditional values, under conditions
/// named by their expressions, and its default.
fn flag(default: Value, conditional: Value) -> (Option<Serve>, Vec<(Selects, Serve)>) {
    let conditional = conditional.as_object().unwrap();
    let template = json!({
        "conditions": conditional.keys().map(|expression| json!({
            "name": expression, "expression": expression,
        })).collect::<Vec<_>>(),
        "parameters": {"f": {
            "defaultValue": default,
            "conditionalValues": conditional,
            "valueType": "BOOLEAN",
        }},
    });
    let flag = super::holdings(&serde_json::from_value(template).unwrap(), None)
        .flags
        .remove(0);
    let rules = flag
        .rules
        .into_iter()
        .map(|rule| (rule.selects, rule.serves))
        .collect();
    (flag.default, rules)
}

#[test]
fn a_percent_alone_serving_true_is_a_share_of_every_device_where_the_default_is_false() {
    assert_eq!(
        flag(json!({"value": "false"}), json!({"percent <= 20": {"value": "true"}})),
        (Some(Serve::Percent(20)), vec![])
    );
    let (default, rules) = flag(
        json!({"value": "true"}),
        json!({"percent <= 20": {"value": "true"}}),
    );
    assert_eq!(default, Some(Serve::On));
    assert!(matches!(rules[..], [(Selects::NoEqual(_), Serve::On)]));
    let (default, rules) = flag(
        json!({"value": "true"}),
        json!({"percent <= 20": {"value": "no"}}),
    );
    assert_eq!(default, Some(Serve::On));
    assert!(matches!(rules[..], [(Selects::NoEqual(_), Serve::Off)]));
}

#[test]
fn values_are_read_as_an_app_reads_them() {
    for (value, serve) in [
        ("TRUE", Serve::On),
        ("y", Serve::On),
        ("1", Serve::On),
        ("Off", Serve::Off),
        ("", Serve::Off),
    ] {
        assert_eq!(flag(json!({"value": value}), json!({})).0, Some(serve));
    }
    let (_, rules) = flag(
        json!({"value": "false"}),
        json!({"device.os == 'ios'": {"value": "maybe"}}),
    );
    assert_eq!(
        rules,
        vec![(
            Selects::NoEqual(
                "the value \"maybe\", which an app reads as neither true nor false".to_owned()
            ),
            Serve::Off
        )]
    );
    let (_, rules) = flag(
        json!({"value": "false"}),
        json!({"device.os == 'ios'": {"rolloutValue": {"rolloutId": "r", "value": "true", "percent": 30}}}),
    );
    assert_eq!(
        rules,
        vec![(
            Selects::Conditions {
                any: false,
                conditions: vec![Condition {
                    field: "device_os".to_owned(),
                    test: Test::Equals(text("ios")),
                }],
            },
            Serve::Percent(30)
        )]
    );
}

/// The file cases; `api` is read from the REST API's stand-in.
#[test]
fn the_samples_convert_to_their_golden_files_and_a_dry_run_accepts_them() {
    let samples = testing::samples("firebase_remote_config");
    let mut cases: Vec<PathBuf> = std::fs::read_dir(&samples)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir())
        .collect();
    cases.sort();
    assert!(cases.len() > 1, "{} holds too few cases", samples.display());
    for case in cases {
        if case.file_name().is_some_and(|name| name == "api") {
            let dir = tempfile::tempdir().unwrap();
            let url = stand_in_url(&case);
            let path = dir.path().join("key.json");
            std::fs::write(&path, service_account(&case, &url).to_string()).unwrap();
            testing::check_sample(
                super::SOURCE,
                &case,
                &[
                    "--url".into(),
                    url,
                    "--service-account-file".into(),
                    path.display().to_string(),
                ],
            );
        } else {
            testing::check_sample(super::SOURCE, &case, &[]);
        }
    }
}

/// The account's email.
const EMAIL: &str = "iof-convert@fleet-prod.iam.gserviceaccount.com";

/// A service account's key file, as Google gives it, with the case's `test-key.pem`, a key
/// made for this test alone, and the stand-in's token endpoint.
fn service_account(case: &Path, url: &str) -> Value {
    json!({
        "type": "service_account",
        "project_id": "fleet-prod",
        "private_key_id": "0a1b2c3d4e5f60718293a4b5c6d7e8f901234567",
        "private_key": std::fs::read_to_string(case.join("test-key.pem")).unwrap(),
        "client_email": EMAIL,
        "token_uri": format!("{url}/token"),
    })
}

/// The access token the stand-in gives for a well signed assertion.
const ACCESS_TOKEN: &str = "ya29.stand-in";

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
                let url = format!("http://{}", listener.local_addr().unwrap());
                sender.send(url.clone()).unwrap();
                axum::serve(listener, stand_in(&case, &url)).await.unwrap();
            });
    });
    receiver.recv().unwrap()
}

/// Google's token endpoint and Remote Config's REST API as far as the source calls them:
/// an access token for an assertion the case's `test-key.pem` signed, and the case's
/// `template.json` as the project `fleet-prod`'s, for that token.
fn stand_in(case: &Path, url: &str) -> Router {
    let key = service_account(case, url);
    let template: Value =
        serde_json::from_str(&std::fs::read_to_string(case.join("template.json")).unwrap())
            .unwrap();
    let pem: String = key["private_key"]
        .as_str()
        .unwrap()
        .lines()
        .filter(|line| !line.starts_with("-----"))
        .collect();
    let der = base64::engine::general_purpose::STANDARD
        .decode(pem)
        .unwrap();
    let public = ring::signature::RsaKeyPair::from_pkcs8(&der)
        .unwrap()
        .public_key()
        .as_ref()
        .to_vec();
    let email = EMAIL.to_owned();
    let audience = format!("{url}/token");
    Router::new()
        .route(
            "/token",
            post(move |headers: HeaderMap, body: String| {
                let answer = token(&headers, &body, &public, &email, &audience);
                async move { answer }
            }),
        )
        .route(
            "/v1/projects/fleet-prod/remoteConfig",
            get(move |headers: HeaderMap| {
                let bearer = format!("Bearer {ACCESS_TOKEN}");
                let answer = if headers.get("authorization").and_then(|v| v.to_str().ok())
                    == Some(bearer.as_str())
                {
                    (StatusCode::OK, axum::Json(template.clone()))
                } else {
                    (StatusCode::UNAUTHORIZED, axum::Json(Value::Null))
                };
                async move { answer }
            }),
        )
}

/// The token endpoint's answer: a token only for an assertion signed with the key, by
/// the account, for the scope and for this endpoint.
fn token(
    headers: &HeaderMap,
    body: &str,
    public: &[u8],
    email: &str,
    audience: &str,
) -> (StatusCode, axum::Json<Value>) {
    let refused = (StatusCode::BAD_REQUEST, axum::Json(json!({"error": "invalid_grant"})));
    if headers.get("content-type").and_then(|v| v.to_str().ok())
        != Some("application/x-www-form-urlencoded")
    {
        return refused;
    }
    let Some(assertion) = body
        .strip_prefix("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer&assertion=")
    else {
        return refused;
    };
    let Some((signed, signature)) = assertion.rsplit_once('.') else {
        return refused;
    };
    let signature = URL_SAFE_NO_PAD.decode(signature).unwrap();
    if UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, public)
        .verify(signed.as_bytes(), &signature)
        .is_err()
    {
        return refused;
    }
    let claims = signed.split('.').nth(1).unwrap();
    let claims: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(claims).unwrap()).unwrap();
    if claims["iss"] != email
        || claims["aud"] != audience
        || claims["scope"] != "https://www.googleapis.com/auth/firebase.remoteconfig"
        || claims["exp"].as_u64() != claims["iat"].as_u64().map(|iat| iat + 3600)
    {
        return refused;
    }
    (
        StatusCode::OK,
        axum::Json(json!({"access_token": ACCESS_TOKEN, "expires_in": 3599, "token_type": "Bearer"})),
    )
}
