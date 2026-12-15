//! OIDC sign-in for people (IOF-163): the authorization code flow with PKCE, and the checks
//! IoF makes on the ID token. See "Sign-in" in `design/ui.md`.
//!
//! The provider's discovery document and its keys are read at each sign-in, so a provider
//! that rotates its keys needs nothing from the operator. Those reads change nothing, so a
//! failure that can pass is retried; the code exchange is made once, because a code can be
//! used only once.
//!
//! The client follows no redirect, and every endpoint discovery names must use https, but
//! for an `http://` issuer (allowed only on loopback with `insecure_http`), whose own
//! scheme, host and port its endpoints may share. So nothing, least of all the client
//! secret or a code, goes in the clear unless the issuer itself is plain HTTP on loopback.

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as BASE64URL;
use reqwest::redirect::Policy;
use reqwest::{Client, Response, StatusCode, Url};
use ring::signature::{self, RsaPublicKeyComponents, UnparsedPublicKey};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::signer::Credential;

/// How many times a read that fails for a reason that can pass is made before giving up.
const ATTEMPTS: u32 = 3;

/// The scopes IoF asks the provider for: an ID token, and the person's name in it.
const SCOPES: &str = "openid profile";

/// An OIDC provider and IoF's registration with it.
pub struct Provider {
    http: Client,
    issuer: String,
    client_id: String,
    secret: Credential,
    redirect_url: String,
    first_wait: Duration,
}

/// A sign-in that has begun: the provider's page to send the person to, and what the
/// callback must match.
#[derive(Debug)]
pub struct Start {
    pub url: String,
    pub state: String,
    pub nonce: String,
    pub verifier: String,
}

/// Who signed in, as the ID token says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub subject: String,
    /// The token's `name`, else `preferred_username`, else `email`, else the subject.
    pub name: String,
    /// The strings in the groups claim, or none when the token has no such claim.
    pub groups: Vec<String>,
}

#[derive(Deserialize)]
struct Discovery {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    jwks_uri: String,
}

#[derive(Deserialize)]
struct Tokens {
    id_token: String,
}

/// The provider's published keys, as a JWK set.
#[derive(Deserialize)]
pub struct Jwks {
    keys: Vec<Map<String, Value>>,
}

/// Why a read failed, and whether making it again can pass.
struct Failure {
    message: String,
    transient: bool,
}

impl Provider {
    /// `timeout` bounds each call to the provider. `first_wait` is the wait before the
    /// first retry of a read; each later wait doubles it.
    pub fn new(
        issuer: &str,
        client_id: &str,
        secret: Credential,
        redirect_url: &str,
        timeout: Duration,
        first_wait: Duration,
    ) -> Result<Self, String> {
        let http = Client::builder()
            .timeout(timeout)
            .connect_timeout(timeout)
            .redirect(Policy::none())
            .build()
            .map_err(|error| format!("cannot set up calls to the OIDC provider: {error}"))?;
        Ok(Self {
            http,
            issuer: issuer.to_owned(),
            client_id: client_id.to_owned(),
            secret,
            redirect_url: redirect_url.to_owned(),
            first_wait,
        })
    }

    /// The issuer, as the configuration names it and each ID token must.
    pub fn issuer(&self) -> &str {
        &self.issuer
    }

    /// Begins a sign-in: makes its state, nonce and PKCE verifier, and the URL of the
    /// provider's sign-in page.
    pub async fn start(&self) -> Result<Start, String> {
        let discovery = self.discovery().await?;
        let (state, nonce, verifier) = (random()?, random()?, random()?);
        let mut url = Url::parse(&discovery.authorization_endpoint).map_err(|error| {
            format!(
                "the OIDC provider's authorization endpoint {} is not a URL: {error}",
                discovery.authorization_endpoint
            )
        })?;
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &self.client_id)
            .append_pair("redirect_uri", &self.redirect_url)
            .append_pair("scope", SCOPES)
            .append_pair("state", &state)
            .append_pair("nonce", &nonce)
            .append_pair("code_challenge", &challenge(&verifier))
            .append_pair("code_challenge_method", "S256");
        Ok(Start {
            url: url.into(),
            state,
            nonce,
            verifier,
        })
    }

    /// Ends a sign-in: exchanges the code for an ID token and checks the token. `now` is
    /// Unix seconds. `groups_claim` names the claim that lists the person's groups.
    pub async fn finish(
        &self,
        code: &str,
        verifier: &str,
        nonce: &str,
        now: i64,
        groups_claim: Option<&str>,
    ) -> Result<Identity, String> {
        let discovery = self.discovery().await?;
        let response = self
            .http
            .post(&discovery.token_endpoint)
            .basic_auth(&self.client_id, Some(self.secret.secret()))
            .form(&[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", &self.redirect_url),
                ("code_verifier", verifier),
            ])
            .send()
            .await
            .map_err(|error| {
                format!(
                    "cannot reach the OIDC provider's token endpoint {}: {error}",
                    discovery.token_endpoint
                )
            })?;
        if !response.status().is_success() {
            return Err(format!(
                "the OIDC provider's token endpoint {} {}",
                discovery.token_endpoint,
                answered(&response)
            ));
        }
        let tokens: Tokens = response.json().await.map_err(|error| {
            format!("the OIDC provider's token answer has no ID token IoF can read: {error}")
        })?;
        let jwks: Jwks = self.read(&discovery.jwks_uri).await?;
        let claims = verify(
            &tokens.id_token,
            &jwks,
            &self.issuer,
            &self.client_id,
            nonce,
            now,
        )?;
        Ok(identity(&claims, groups_claim))
    }

    async fn discovery(&self) -> Result<Discovery, String> {
        let url = format!(
            "{}/.well-known/openid-configuration",
            self.issuer.trim_end_matches('/')
        );
        let discovery: Discovery = self.read(&url).await?;
        if discovery.issuer != self.issuer {
            return Err(format!(
                "the OIDC provider at {url} names its issuer {}, not {}",
                discovery.issuer, self.issuer
            ));
        }
        check_endpoints(&discovery)?;
        Ok(discovery)
    }

    /// Reads JSON from `url`, retrying a dropped connection, a timeout, a 5xx or a 429
    /// with a doubling wait. Every other failure is returned at once.
    async fn read<T: DeserializeOwned>(&self, url: &str) -> Result<T, String> {
        let mut wait = self.first_wait;
        let mut attempt = 1;
        loop {
            match self.attempt(url).await {
                Ok(answer) => return Ok(answer),
                Err(failure) if failure.transient && attempt < ATTEMPTS => {
                    eprintln!(
                        "iof-server: {}; retrying ({attempt} of {ATTEMPTS})",
                        failure.message
                    );
                    tokio::time::sleep(wait).await;
                    wait *= 2;
                    attempt += 1;
                }
                Err(failure) => return Err(failure.message),
            }
        }
    }

    async fn attempt<T: DeserializeOwned>(&self, url: &str) -> Result<T, Failure> {
        let response = self.http.get(url).send().await.map_err(|error| Failure {
            message: format!("cannot reach the OIDC provider at {url}: {error}"),
            transient: error.is_connect() || error.is_timeout(),
        })?;
        let status = response.status();
        if !status.is_success() {
            return Err(Failure {
                message: format!("the OIDC provider at {url} {}", answered(&response)),
                transient: status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS,
            });
        }
        response.json().await.map_err(|error| Failure {
            message: format!("the OIDC provider at {url} gave an answer IoF cannot read: {error}"),
            transient: error.is_timeout(),
        })
    }
}

/// What a provider's answer that is not a success was, naming a redirect IoF did not follow.
fn answered(response: &Response) -> String {
    let status = response.status();
    if !status.is_redirection() {
        return format!("answered {status}");
    }
    let location = response
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("nowhere");
    format!("answered {status}, a redirect to {location} that IoF does not follow")
}

/// Refuses discovery's endpoints unless each uses https or, for a plain HTTP issuer, the
/// issuer's own scheme, host and port. `discovery.issuer` is the configured issuer.
fn check_endpoints(discovery: &Discovery) -> Result<(), String> {
    let origin = |url: &str| Url::parse(url).ok().map(|url| url.origin());
    let issuer = Url::parse(&discovery.issuer).ok();
    let plain_issuer = issuer.as_ref().filter(|issuer| issuer.scheme() == "http");
    for (name, endpoint) in [
        ("authorization endpoint", &discovery.authorization_endpoint),
        ("token endpoint", &discovery.token_endpoint),
        ("keys (jwks_uri)", &discovery.jwks_uri),
    ] {
        let https = Url::parse(endpoint).is_ok_and(|url| url.scheme() == "https");
        let own = plain_issuer.is_some_and(|issuer| origin(endpoint) == Some(issuer.origin()));
        if !(https || own) {
            let or = match plain_issuer {
                Some(_) => format!(
                    ", or http:// to the issuer {}'s host and port",
                    discovery.issuer
                ),
                None => String::new(),
            };
            return Err(format!(
                "the OIDC provider's {name} {endpoint} is refused: it must use https{or}"
            ));
        }
    }
    Ok(())
}

/// The string member `name` of a JWK.
fn text<'a>(key: &'a Map<String, Value>, name: &str) -> Option<&'a str> {
    key.get(name).and_then(Value::as_str)
}

/// 32 random bytes, base64url without padding.
fn random() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|error| format!("cannot read random bytes: {error}"))?;
    Ok(BASE64URL.encode(bytes))
}

/// The PKCE S256 challenge of `verifier`.
fn challenge(verifier: &str) -> String {
    BASE64URL.encode(Sha256::digest(verifier.as_bytes()))
}

fn identity(claims: &Map<String, Value>, groups_claim: Option<&str>) -> Identity {
    let text = |name: &str| claims.get(name).and_then(Value::as_str).map(str::to_owned);
    let subject = text("sub").unwrap_or_default();
    let name = ["name", "preferred_username", "email"]
        .into_iter()
        .find_map(|claim| text(claim).filter(|value| !value.trim().is_empty()))
        .unwrap_or_else(|| subject.clone());
    let groups = groups_claim
        .and_then(|claim| claims.get(claim))
        .and_then(Value::as_array)
        .map(|groups| {
            groups
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    Identity {
        subject,
        name,
        groups,
    }
}

/// Checks an ID token's signature against the provider's keys, and its issuer, audience,
/// expiry, nonce and subject, and returns its claims. `now` is Unix seconds. Only RS256
/// and ES256 signatures are accepted, so an unsigned token (`alg` `none`) is refused.
pub fn verify(
    token: &str,
    jwks: &Jwks,
    issuer: &str,
    client_id: &str,
    nonce: &str,
    now: i64,
) -> Result<Map<String, Value>, String> {
    let refused = |why: &str| Err(format!("the ID token is refused: {why}"));
    let parts: Vec<&str> = token.split('.').collect();
    let [header, payload, signature] = parts[..] else {
        return refused("it is not three base64url parts");
    };
    let decode = |part: &str| -> Option<Map<String, Value>> {
        serde_json::from_slice(&BASE64URL.decode(part).ok()?).ok()
    };
    let (Some(header_json), Some(claims), Ok(signature)) =
        (decode(header), decode(payload), BASE64URL.decode(signature))
    else {
        return refused("a part is not base64url JSON");
    };
    let alg = header_json.get("alg").and_then(Value::as_str).unwrap_or("");
    let kty = match alg {
        "RS256" => "RSA",
        "ES256" => "EC",
        other => return refused(&format!("its algorithm \"{other}\" is not RS256 or ES256")),
    };
    let kid = header_json.get("kid").and_then(Value::as_str);
    let fits = |key: &&Map<String, Value>| {
        text(key, "kty") == Some(kty)
            && text(key, "alg").is_none_or(|own| own == alg)
            && text(key, "use").is_none_or(|own| own == "sig")
    };
    let candidates: Vec<&Map<String, Value>> = jwks.keys.iter().filter(fits).collect();
    let key = match kid {
        Some(kid) => candidates
            .into_iter()
            .find(|key| text(key, "kid") == Some(kid)),
        None if candidates.len() == 1 => candidates.into_iter().next(),
        None => None,
    };
    let Some(key) = key else {
        return refused("the provider publishes no key that matches it");
    };
    let signed = format!("{header}.{payload}");
    let part = |name: &str| text(key, name).and_then(|value| BASE64URL.decode(value).ok());
    let good = match alg {
        "RS256" => match (part("n"), part("e")) {
            (Some(n), Some(e)) => RsaPublicKeyComponents { n, e }
                .verify(
                    &signature::RSA_PKCS1_2048_8192_SHA256,
                    signed.as_bytes(),
                    &signature,
                )
                .is_ok(),
            _ => false,
        },
        _ => match (text(key, "crv"), part("x"), part("y")) {
            (Some("P-256"), Some(x), Some(y)) if x.len() == 32 && y.len() == 32 => {
                let point = [&[4u8][..], &x, &y].concat();
                UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, point)
                    .verify(signed.as_bytes(), &signature)
                    .is_ok()
            }
            _ => false,
        },
    };
    if !good {
        return refused("its signature does not match the provider's key");
    }
    let claim = |name: &str| claims.get(name);
    if claim("iss").and_then(Value::as_str) != Some(issuer) {
        return refused(&format!("its issuer is not {issuer}"));
    }
    let audience: Vec<&str> = match claim("aud") {
        Some(Value::String(one)) => vec![one.as_str()],
        Some(Value::Array(many)) => many.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    if !audience.contains(&client_id) {
        return refused(&format!("its audience leaves out the client {client_id}"));
    }
    if audience.len() > 1 && claim("azp").and_then(Value::as_str) != Some(client_id) {
        return refused(&format!(
            "it has several audiences and was not issued to {client_id}"
        ));
    }
    if claim("exp")
        .and_then(Value::as_i64)
        .is_none_or(|exp| exp <= now)
    {
        return refused("it has expired");
    }
    if claim("nonce").and_then(Value::as_str) != Some(nonce) {
        return refused("its nonce is not the one this sign-in sent");
    }
    if claim("sub")
        .and_then(Value::as_str)
        .is_none_or(|sub| sub.is_empty())
    {
        return refused("it names no subject");
    }
    Ok(claims)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn discovery(issuer: &str, authorization: &str, token: &str, jwks: &str) -> Discovery {
        Discovery {
            issuer: issuer.to_owned(),
            authorization_endpoint: authorization.to_owned(),
            token_endpoint: token.to_owned(),
            jwks_uri: jwks.to_owned(),
        }
    }

    #[test]
    fn an_https_issuer_takes_https_endpoints_on_any_host() {
        let https = discovery(
            "https://idp.example",
            "https://login.idp.example/authorize",
            "https://api.idp.example/token",
            "https://keys.idp.example/jwks",
        );

        assert_eq!(check_endpoints(&https), Ok(()));
    }

    #[test]
    fn an_https_issuer_refuses_an_endpoint_over_plain_http() {
        let issuer = "https://idp.example";
        let https = "https://idp.example/x";
        let plain = "http://idp.example/x";

        for (refused, case) in [
            (plain, discovery(issuer, plain, https, https)),
            (plain, discovery(issuer, https, plain, https)),
            (plain, discovery(issuer, https, https, plain)),
        ] {
            let error = check_endpoints(&case).unwrap_err();
            assert!(error.contains(refused), "{error}");
        }
    }

    #[test]
    fn a_plain_http_issuer_takes_plain_http_endpoints_only_on_its_own_host_and_port() {
        let issuer = "http://localhost:5556/dex";
        let own = discovery(
            issuer,
            "http://localhost:5556/dex/auth",
            "http://localhost:5556/dex/token",
            "http://localhost:5556/dex/keys",
        );
        let other_port = discovery(
            issuer,
            "http://localhost:5556/dex/auth",
            "http://localhost:5557/dex/token",
            "http://localhost:5556/dex/keys",
        );
        let other_host = discovery(
            issuer,
            "http://idp.example/auth",
            "http://localhost:5556/dex/token",
            "http://localhost:5556/dex/keys",
        );

        assert_eq!(check_endpoints(&own), Ok(()));
        assert!(check_endpoints(&other_port).unwrap_err().contains(":5557"));
        assert!(
            check_endpoints(&other_host)
                .unwrap_err()
                .contains("idp.example")
        );
    }

    #[test]
    fn the_challenge_is_the_rfc_7636_example() {
        // RFC 7636, appendix B.
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn the_name_falls_back_through_the_claims_to_the_subject() {
        let claims = |value: Value| value.as_object().unwrap().clone();

        let named = identity(
            &claims(serde_json::json!({"sub": "s", "name": "Ann", "email": "a@x"})),
            None,
        );
        let user = identity(
            &claims(serde_json::json!({"sub": "s", "name": " ", "preferred_username": "ann"})),
            None,
        );
        let mail = identity(
            &claims(serde_json::json!({"sub": "s", "email": "a@x"})),
            None,
        );
        let bare = identity(&claims(serde_json::json!({"sub": "s"})), None);

        assert_eq!(
            [named.name, user.name, mail.name, bare.name],
            ["Ann", "ann", "a@x", "s"]
        );
    }

    #[test]
    fn the_groups_are_the_strings_in_the_named_claim() {
        let claims = serde_json::json!({"sub": "s", "roles": ["lab", 3, "beta"]});
        let claims = claims.as_object().unwrap();

        assert_eq!(identity(claims, Some("roles")).groups, ["lab", "beta"]);
        assert!(identity(claims, Some("groups")).groups.is_empty());
        assert!(identity(claims, None).groups.is_empty());
    }
}
