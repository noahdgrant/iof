//! IoT Hub's twin REST API, where the connector writes IoF's answers (design/azure-twin.md,
//! The connector): `PATCH {hub}/twins/{id}` with the hub's shared access signature. A 429 or
//! a 5xx, and no answer, is tried again a few times, each wait twice the last; any other
//! status is the connector's or the operator's to fix, so it is not.

use std::future::Future;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};

use crate::device_server::log;
use crate::hub::Hub;

/// Writes a twin patch.
pub trait TwinApi: Send + Sync + 'static {
    /// Writes `body`, a twin patch, into the twin of `device_id`. An error says why it was
    /// not written, once nothing more is tried.
    fn patch(
        &self,
        device_id: &str,
        body: Vec<u8>,
    ) -> impl Future<Output = Result<(), String>> + Send;
}

/// The version of IoT Hub's service API the calls are made with.
const API_VERSION: &str = "2021-04-12";

/// How long the signature made for each call is good for, in seconds.
const SIGNATURE_LIFETIME: u64 = 3600;

/// How many times one patch is sent, at most.
pub const ATTEMPTS: u32 = 5;

/// What a device ID keeps as it is in the URL's path: letters, digits, `-`, `_`, `.` and `~`.
const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

/// The twin REST API of a hub, or of a stand-in for it.
pub struct RestTwins {
    client: reqwest::Client,
    url: String,
    hub: Hub,
    retry: Duration,
    retry_max: Duration,
}

impl RestTwins {
    /// Calls the hub at `url`, signing with `hub`'s key. Each call waits `timeout` for an
    /// answer; a patch tried again waits `retry`, doubling up to `retry_max`.
    pub fn new(
        url: &str,
        hub: Hub,
        retry: Duration,
        retry_max: Duration,
        timeout: Duration,
    ) -> Result<RestTwins, String> {
        let url = url.trim_end_matches('/');
        if !(url.starts_with("https://") || url.starts_with("http://")) || url.contains(['?', '#'])
        {
            return Err(format!(
                "{url:?} is not a hub's URL: give http:// or https:// and a host, with no query"
            ));
        }
        let client = reqwest::Client::builder()
            .timeout(timeout)
            .build()
            .map_err(|error| format!("cannot make an HTTP client: {error}"))?;
        Ok(RestTwins {
            client,
            url: url.to_owned(),
            hub,
            retry,
            retry_max,
        })
    }

    /// One call: `Ok(Ok(()))` when the hub took the patch, `Ok(Err(why))` for an answer
    /// worth trying again after, and `Err(why)` for one that is not.
    async fn send(&self, device_id: &str, body: &[u8]) -> Result<Result<(), String>, String> {
        let expiry = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            + SIGNATURE_LIFETIME;
        let url = format!(
            "{}/twins/{}?api-version={API_VERSION}",
            self.url,
            utf8_percent_encode(device_id, SEGMENT)
        );
        let answer = self
            .client
            .patch(url)
            .header("authorization", self.hub.signature(expiry))
            .header("content-type", "application/json")
            .body(body.to_vec())
            .send()
            .await;
        let response = match answer {
            Ok(response) => response,
            Err(error) => return Ok(Err(format!("no answer from IoT Hub ({error})"))),
        };
        let status = response.status();
        if status.is_success() {
            return Ok(Ok(()));
        }
        let text = response.text().await.unwrap_or_default();
        let text: String = text.chars().take(200).collect();
        let why = format!("IoT Hub answered {} {text}", status.as_u16());
        if status.as_u16() == 429 || status.is_server_error() {
            Ok(Err(why))
        } else {
            Err(why)
        }
    }
}

impl TwinApi for RestTwins {
    async fn patch(&self, device_id: &str, body: Vec<u8>) -> Result<(), String> {
        let mut wait = self.retry;
        let mut last = String::new();
        for attempt in 1..=ATTEMPTS {
            match self.send(device_id, &body).await? {
                Ok(()) => return Ok(()),
                Err(why) => last = why,
            }
            if attempt < ATTEMPTS {
                log(&format!(
                    "device {device_id:?}: {last}; writing its twin again in {} ms",
                    wait.as_millis()
                ));
                tokio::time::sleep(wait).await;
                wait = (wait * 2).min(self.retry_max);
            }
        }
        Err(format!("{last}, {ATTEMPTS} times"))
    }
}
