//! The service signer: a signing service the operator runs, so the key never reaches IoF
//! (IOF-134). The calls are in "Signer" in `design/server/v1.1.md`.

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use reqwest::{Client, RequestBuilder, StatusCode};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::Credential;

/// How many times a call that fails for a reason that can pass is made before giving up.
const ATTEMPTS: u32 = 3;

/// A signing service at a URL, called with a bearer credential.
pub struct ServiceSigner {
    client: Client,
    url: String,
    credential: Credential,
    first_wait: Duration,
}

#[derive(Deserialize)]
struct Keys {
    keys: Vec<Key>,
}

#[derive(Deserialize)]
struct Key {
    id: u64,
}

#[derive(Serialize)]
struct SignRequest {
    key_id: u64,
    bytes: String,
}

#[derive(Deserialize)]
struct SignResponse {
    signature: String,
}

/// Why a call failed, and whether making it again can pass.
struct Failure {
    message: String,
    transient: bool,
}

impl ServiceSigner {
    /// `timeout` bounds each attempt, from connecting to the last byte of the answer.
    /// `first_wait` is the wait before the first retry; each later wait doubles it.
    pub fn new(
        url: &str,
        credential: Credential,
        timeout: Duration,
        first_wait: Duration,
    ) -> Result<Self, String> {
        let client = Client::builder()
            .timeout(timeout)
            .connect_timeout(timeout)
            .build()
            .map_err(|error| format!("cannot set up calls to the signing service: {error}"))?;
        Ok(Self {
            client,
            url: url.trim_end_matches('/').to_string(),
            credential,
            first_wait,
        })
    }

    /// The service's URL, without a trailing `/`.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// `GET {url}/keys`.
    pub async fn keys(&self) -> Result<Vec<u64>, String> {
        let keys: Keys = self.call("keys", |client, url| client.get(url)).await?;
        Ok(keys.keys.into_iter().map(|key| key.id).collect())
    }

    /// `POST {url}/sign`. Signing the same bytes twice is harmless, so it is retried.
    pub async fn sign(&self, key_id: u64, bytes: &[u8]) -> Result<[u8; 64], String> {
        let request = SignRequest {
            key_id,
            bytes: BASE64.encode(bytes),
        };
        let response: SignResponse = self
            .call("sign", |client, url| client.post(url).json(&request))
            .await?;
        let url = self.route("sign");
        let signature = BASE64.decode(&response.signature).map_err(|error| {
            format!("the signing service at {url} returned a signature that is not base64: {error}")
        })?;
        let length = signature.len();
        signature.try_into().map_err(|_| {
            format!("the signing service at {url} returned a signature of {length} bytes, not 64")
        })
    }

    fn route(&self, route: &str) -> String {
        format!("{}/{route}", self.url)
    }

    /// Makes a call, retrying a dropped connection, a timeout, a 5xx or a 429 with a
    /// doubling wait. Every other failure is returned at once.
    async fn call<T: DeserializeOwned>(
        &self,
        route: &str,
        request: impl Fn(&Client, &str) -> RequestBuilder,
    ) -> Result<T, String> {
        let url = self.route(route);
        let mut wait = self.first_wait;
        let mut attempt = 1;
        loop {
            let builder = request(&self.client, &url).bearer_auth(self.credential.secret());
            match Self::attempt(builder, &url).await {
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

    async fn attempt<T: DeserializeOwned>(
        builder: RequestBuilder,
        url: &str,
    ) -> Result<T, Failure> {
        let response = builder.send().await.map_err(|error| Failure {
            message: format!("cannot reach the signing service at {url}: {error}"),
            transient: error.is_connect() || error.is_timeout(),
        })?;
        let status = response.status();
        if !status.is_success() {
            return Err(Failure {
                message: format!("the signing service at {url} answered {status}"),
                transient: status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS,
            });
        }
        response.json().await.map_err(|error| Failure {
            message: format!(
                "the signing service at {url} gave an answer IoF cannot read: {error}"
            ),
            transient: error.is_timeout(),
        })
    }
}
