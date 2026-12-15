//! OIDC sign-in (IOF-163): the provider calls and the checks on the ID token, against a
//! test provider. See "Sign-in" in design/ui.md.

#[path = "support/provider.rs"]
mod provider;

use std::time::Duration;

use iof_server::oidc::{Identity, Jwks, Provider, verify};
use iof_server::signer::Credential;
use provider::{CLIENT_ID, CLIENT_SECRET, TestProvider};
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

/// Unix seconds when each test runs.
const NOW: i64 = 1_764_633_600;

fn jwks(provider: &TestProvider) -> Jwks {
    serde_json::from_value(provider.jwks()).unwrap()
}

fn check(provider: &TestProvider, token: &str) -> Result<serde_json::Map<String, Value>, String> {
    verify(
        token,
        &jwks(provider),
        &provider.issuer,
        CLIENT_ID,
        "n-1",
        NOW,
    )
}

fn credential() -> Credential {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("secret");
    std::fs::write(&file, format!("{CLIENT_SECRET}\n")).unwrap();
    std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    Credential::read(&file).unwrap()
}

fn client(provider: &TestProvider) -> Provider {
    Provider::new(
        &provider.issuer,
        CLIENT_ID,
        credential(),
        "https://iof.example/callback",
        Duration::from_secs(5),
        Duration::ZERO,
    )
    .unwrap()
}

#[tokio::test]
async fn accepts_a_token_signed_with_es256_or_rs256() {
    let provider = TestProvider::unpublished().await;
    let claims = provider.claims("ann", "n-1", NOW + 60);

    let es = check(&provider, &provider.es256(&claims)).unwrap();
    let rs = check(&provider, &provider.rs256(&claims)).unwrap();

    assert_eq!(es["sub"], "ann");
    assert_eq!(rs["sub"], "ann");
}

#[tokio::test]
async fn refuses_a_token_with_a_wrong_part() {
    let provider = TestProvider::unpublished().await;
    let good = provider.claims("ann", "n-1", NOW + 60);
    let with = |name: &str, value: Value| {
        let mut claims = good.clone();
        claims[name] = value;
        provider.es256(&claims)
    };
    let without_sub = {
        let mut claims = good.clone();
        claims.as_object_mut().unwrap().remove("sub");
        provider.es256(&claims)
    };
    let tampered = {
        let token = provider.es256(&good);
        let parts: Vec<&str> = token.split('.').collect();
        let other = provider.es256(&provider.claims("bob", "n-1", NOW + 60));
        let other: Vec<&str> = other.split('.').collect();
        format!("{}.{}.{}", parts[0], other[1], parts[2])
    };
    let unsigned = {
        use base64::Engine;
        let encode = |value: Value| {
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(value.to_string())
        };
        format!(
            "{}.{}.",
            encode(json!({"alg": "none"})),
            encode(good.clone())
        )
    };
    let cases = [
        (
            "tampered",
            tampered,
            "its signature does not match the provider's key",
        ),
        (
            "unsigned",
            unsigned,
            "its algorithm \"none\" is not RS256 or ES256",
        ),
        (
            "unknown key",
            provider.es256_with(json!({"alg": "ES256", "kid": "ec-9"}), &good),
            "the provider publishes no key that matches it",
        ),
        (
            "key of the other type",
            provider.es256_with(json!({"alg": "ES256", "kid": "rsa-1"}), &good),
            "the provider publishes no key that matches it",
        ),
        (
            "not a token",
            "abc".to_owned(),
            "it is not three base64url parts",
        ),
        (
            "not JSON",
            "a.b.c".to_owned(),
            "a part is not base64url JSON",
        ),
        (
            "issuer",
            with("iss", json!("https://other.example")),
            "its issuer is not",
        ),
        (
            "audience",
            with("aud", json!("someone-else")),
            "its audience leaves out the client iof-ui",
        ),
        (
            "several audiences",
            with("aud", json!([CLIENT_ID, "someone-else"])),
            "it has several audiences and was not issued to iof-ui",
        ),
        ("expired", with("exp", json!(NOW)), "it has expired"),
        (
            "nonce",
            with("nonce", json!("n-2")),
            "its nonce is not the one this sign-in sent",
        ),
        ("subject", without_sub, "it names no subject"),
    ];

    for (case, token, why) in cases {
        let refused = check(&provider, &token).unwrap_err();
        assert!(
            refused.starts_with("the ID token is refused: ") && refused.contains(why),
            "{case}: {refused}"
        );
    }
}

#[tokio::test]
async fn accepts_several_audiences_when_issued_to_iof() {
    let provider = TestProvider::unpublished().await;
    let mut claims = provider.claims("ann", "n-1", NOW + 60);
    claims["aud"] = json!([CLIENT_ID, "someone-else"]);
    claims["azp"] = json!(CLIENT_ID);

    assert!(check(&provider, &provider.es256(&claims)).is_ok());
}

#[tokio::test]
async fn accepts_a_token_without_a_key_id_when_one_key_fits() {
    let provider = TestProvider::unpublished().await;
    let token = provider.es256_with(
        json!({"alg": "ES256"}),
        &provider.claims("ann", "n-1", NOW + 60),
    );

    assert!(check(&provider, &token).is_ok());
}

#[tokio::test]
async fn start_sends_the_person_to_the_provider_with_pkce() {
    let provider = TestProvider::start().await;

    let start = client(&provider).start().await.unwrap();

    let url = reqwest::Url::parse(&start.url).unwrap();
    let query: std::collections::HashMap<String, String> = url.query_pairs().into_owned().collect();
    assert_eq!(url.path(), "/authorize");
    assert_eq!(query["response_type"], "code");
    assert_eq!(query["client_id"], CLIENT_ID);
    assert_eq!(query["redirect_uri"], "https://iof.example/callback");
    assert_eq!(query["scope"], "openid profile");
    assert_eq!(query["state"], start.state);
    assert_eq!(query["nonce"], start.nonce);
    assert_eq!(query["code_challenge_method"], "S256");
    assert_eq!(query["code_challenge"].len(), 43);
    assert_ne!(start.state, start.nonce);
    assert_ne!(start.verifier, start.state);
}

#[tokio::test]
async fn start_refuses_a_provider_that_names_another_issuer() {
    let provider = TestProvider::unpublished().await;
    let mut discovery = provider.discovery();
    discovery["issuer"] = json!("https://other.example");
    Mock::given(method("GET"))
        .and(path("/.well-known/openid-configuration"))
        .respond_with(ResponseTemplate::new(200).set_body_json(discovery))
        .mount(&provider.server)
        .await;

    let refused = client(&provider).start().await.unwrap_err();

    assert!(
        refused.contains("names its issuer https://other.example"),
        "{refused}"
    );
}

#[tokio::test]
async fn finish_exchanges_the_code_and_reads_the_identity() {
    let provider = TestProvider::start().await;
    let mut claims = provider.claims("ann", "n-1", NOW + 60);
    claims["name"] = json!("Ann");
    claims["groups"] = json!(["iof-lab"]);
    provider.answer_code("c-1", &provider.rs256(&claims)).await;

    let identity = client(&provider)
        .finish("c-1", "verifier", "n-1", NOW, Some("groups"))
        .await
        .unwrap();

    assert_eq!(
        identity,
        Identity {
            subject: "ann".to_owned(),
            name: "Ann".to_owned(),
            groups: vec!["iof-lab".to_owned()],
        }
    );
}

#[tokio::test]
async fn finish_fails_when_the_provider_refuses_the_code() {
    let provider = TestProvider::start().await;
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(ResponseTemplate::new(400))
        .expect(1)
        .mount(&provider.server)
        .await;

    let refused = client(&provider)
        .finish("c-1", "verifier", "n-1", NOW, None)
        .await
        .unwrap_err();

    assert!(refused.contains("answered 400 Bad Request"), "{refused}");
}

#[tokio::test]
async fn finish_refuses_a_token_whose_nonce_is_not_this_sign_ins() {
    let provider = TestProvider::start().await;
    let claims = provider.claims("ann", "n-other", NOW + 60);
    provider.answer_code("c-1", &provider.es256(&claims)).await;

    let refused = client(&provider)
        .finish("c-1", "verifier", "n-1", NOW, None)
        .await
        .unwrap_err();

    assert!(refused.contains("its nonce"), "{refused}");
}

/// The discovery document fails once with `failure`, then answers.
async fn discovery_fails_once(provider: &TestProvider, failure: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path("/.well-known/openid-configuration"))
        .respond_with(failure)
        .up_to_n_times(1)
        .mount(&provider.server)
        .await;
    provider.publish().await;
}

#[tokio::test]
async fn retries_a_read_the_provider_answers_with_a_server_error() {
    let provider = TestProvider::unpublished().await;
    discovery_fails_once(&provider, ResponseTemplate::new(503)).await;

    assert!(client(&provider).start().await.is_ok());
}

#[tokio::test]
async fn retries_a_read_the_provider_rate_limits() {
    let provider = TestProvider::unpublished().await;
    discovery_fails_once(&provider, ResponseTemplate::new(429)).await;

    assert!(client(&provider).start().await.is_ok());
}

#[tokio::test]
async fn does_not_retry_a_read_the_provider_does_not_have() {
    let provider = TestProvider::unpublished().await;
    Mock::given(method("GET"))
        .and(path("/.well-known/openid-configuration"))
        .respond_with(ResponseTemplate::new(404))
        .expect(1)
        .mount(&provider.server)
        .await;

    let refused = client(&provider).start().await.unwrap_err();

    assert!(refused.contains("answered 404 Not Found"), "{refused}");
}

#[tokio::test]
async fn fails_on_a_provider_it_cannot_reach() {
    let unreachable = Provider::new(
        "http://127.0.0.1:1",
        CLIENT_ID,
        credential(),
        "https://iof.example/callback",
        Duration::from_secs(5),
        Duration::ZERO,
    )
    .unwrap();

    let refused = unreachable.start().await.unwrap_err();

    assert!(
        refused.starts_with("cannot reach the OIDC provider at http://127.0.0.1:1/"),
        "{refused}"
    );
}

/// The provider's discovery document, with `endpoint` set to `url`.
async fn publish_with(provider: &TestProvider, endpoint: &str, url: &str) {
    let mut discovery = provider.discovery();
    discovery[endpoint] = json!(url);
    Mock::given(method("GET"))
        .and(path("/.well-known/openid-configuration"))
        .respond_with(ResponseTemplate::new(200).set_body_json(discovery))
        .mount(&provider.server)
        .await;
    Mock::given(method("GET"))
        .and(path("/jwks"))
        .respond_with(ResponseTemplate::new(200).set_body_json(provider.jwks()))
        .mount(&provider.server)
        .await;
}

#[tokio::test]
async fn start_refuses_an_authorization_endpoint_over_plain_http_on_another_host() {
    let provider = TestProvider::unpublished().await;
    publish_with(
        &provider,
        "authorization_endpoint",
        "http://idp.example/authorize",
    )
    .await;

    let refused = client(&provider).start().await.unwrap_err();

    assert!(
        refused.contains("http://idp.example/authorize"),
        "{refused}"
    );
}

#[tokio::test]
async fn finish_refuses_a_token_endpoint_over_plain_http_and_sends_it_nothing() {
    let provider = TestProvider::unpublished().await;
    let elsewhere = wiremock::MockServer::start().await;
    let token_endpoint = format!("{}/token", elsewhere.uri());
    publish_with(&provider, "token_endpoint", &token_endpoint).await;

    let refused = client(&provider)
        .finish("c-1", "verifier", "n-1", NOW, None)
        .await
        .unwrap_err();

    assert!(refused.contains(&token_endpoint), "{refused}");
    assert!(elsewhere.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn does_not_follow_a_redirect_from_the_discovery_document() {
    let provider = TestProvider::unpublished().await;
    let elsewhere = TestProvider::start().await;
    Mock::given(method("GET"))
        .and(path("/.well-known/openid-configuration"))
        .respond_with(ResponseTemplate::new(302).insert_header(
            "location",
            format!("{}/.well-known/openid-configuration", elsewhere.issuer),
        ))
        .mount(&provider.server)
        .await;

    let refused = client(&provider).start().await.unwrap_err();

    assert!(refused.contains("redirect"), "{refused}");
    assert!(
        elsewhere
            .server
            .received_requests()
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn does_not_follow_a_redirect_from_the_token_endpoint() {
    let provider = TestProvider::start().await;
    let elsewhere = wiremock::MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(
            ResponseTemplate::new(307)
                .insert_header("location", format!("{}/token", elsewhere.uri())),
        )
        .mount(&provider.server)
        .await;

    let refused = client(&provider)
        .finish("c-1", "verifier", "n-1", NOW, None)
        .await
        .unwrap_err();

    assert!(refused.contains("redirect"), "{refused}");
    assert!(elsewhere.received_requests().await.unwrap().is_empty());
}
