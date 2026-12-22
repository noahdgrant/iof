//! The check-in call, as "Connector interface" in design/protocol.md defines it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

use crate::fields::DeviceFields;

/// What the gateway needs to call IoF. Each value depends on the fleet, so none has a
/// default.
#[derive(Clone, Debug)]
pub struct Settings {
    /// IoF's base URL, such as `https://iof.example`.
    pub iof_url: IofUrl,
    /// The connector key, sent only as the check-in call's bearer token.
    pub connector_key: ConnectorKey,
    /// How many times to make one check-in call before giving up on it, at least 1. A
    /// report the gateway gives up on stays pending on the device.
    pub attempts: u32,
    /// How long to wait before calling IoF again after 429, 5xx or no answer. Each wait
    /// for the same check-in doubles. An answer's `Retry-After` makes that wait longer,
    /// never shorter.
    pub retry: Duration,
    /// How long to wait for IoF to answer one call.
    pub timeout: Duration,
    /// How the gateway finds out a device's fields; `DeviceFields::new(device_fields)`
    /// sends none until you write [`crate::fields::device_fields`].
    pub fields: DeviceFields,
}

/// IoF's base URL, checked when the gateway starts, so that a call that cannot be made is
/// about the device and never about the operator's setup.
#[derive(Clone, Debug)]
pub struct IofUrl(String);

impl IofUrl {
    /// `text` as IoF's base URL: an `http` or `https` URL with no query or fragment.
    pub fn new(text: &str) -> Result<IofUrl, String> {
        let url =
            reqwest::Url::parse(text).map_err(|error| format!("{text:?} is not a URL: {error}"))?;
        if !matches!(url.scheme(), "http" | "https")
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(format!(
                "{text:?} is not IoF's base URL: it needs http or https, and no query or fragment"
            ));
        }
        let base = IofUrl(url.as_str().trim_end_matches('/').to_owned());
        base.check_in("a")
            .map(|_| base.clone())
            .ok_or_else(|| format!("{text:?} is too long for an HTTP client to send"))
    }

    /// The check-in call's URL for `device_id`, or `None` when an HTTP client cannot send
    /// it, as when the ID is too long.
    fn check_in(&self, device_id: &str) -> Option<String> {
        let url = format!(
            "{}/connector/v1/devices/{}/check-ins",
            self.0,
            path_segment(device_id)
        );
        http::Uri::try_from(url.as_str()).ok().map(|_| url)
    }
}

/// The connector key: printable ASCII without spaces, which a header can carry.
#[derive(Clone)]
pub struct ConnectorKey(String);

impl ConnectorKey {
    /// The error never holds the key.
    pub fn new(text: &str) -> Result<ConnectorKey, String> {
        if !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_graphic()) {
            Ok(ConnectorKey(text.to_owned()))
        } else {
            Err("may hold only printable ASCII without spaces".to_owned())
        }
    }
}

impl std::fmt::Debug for ConnectorKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ConnectorKey(..)")
    }
}

/// What IoF answered that the device must be told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// A flag set, exactly as IoF signed it.
    Set(Vec<u8>),
    /// IoF took the check-in and has nothing to deliver.
    Nothing,
    /// IoF refused the report with 400.
    Refusal,
}

/// Why a check-in has no answer. The report, if any, stays pending on the device.
#[derive(Debug, PartialEq, Eq)]
pub enum Failed {
    /// IoF gave an answer the operator has to act on; the gateway calls IoF no more, for
    /// any device, until it is restarted.
    Halted(String),
    /// The call failed `attempts` times, or can never be made for this device.
    GaveUp(String),
}

/// Makes the check-in call.
pub struct Iof {
    settings: Settings,
    http: reqwest::Client,
    halted: AtomicBool,
}

impl Iof {
    pub fn new(settings: Settings) -> Iof {
        let http = reqwest::Client::builder()
            // The key goes to IoF's URL and nowhere else.
            .redirect(reqwest::redirect::Policy::none())
            .timeout(settings.timeout)
            .build()
            .expect("the HTTP client's settings are fixed");
        Iof {
            settings,
            http,
            halted: AtomicBool::new(false),
        }
    }

    /// Calls IoF for one check-in, with `report` or with nothing, and sorts its answer as
    /// the protocol design's table does: tries again after 429, 5xx and no answer, up to
    /// `attempts` calls.
    pub async fn check_in(&self, device_id: &str, report: Option<&[u8]>) -> Result<Answer, Failed> {
        // A URL drops such a path segment, so IoF could not be told which device it is.
        if matches!(device_id, "" | "." | "..") {
            return Err(Failed::GaveUp(format!(
                "the device ID {device_id:?} cannot be one segment of a URL"
            )));
        }
        let url = self.settings.iof_url.check_in(device_id).ok_or_else(|| {
            Failed::GaveUp(format!(
                "the device ID {device_id:?} makes a URL longer than an HTTP client sends"
            ))
        })?;
        let mut wait = self.settings.retry;
        let mut last = String::new();
        for attempt in 1..=self.settings.attempts {
            if self.halted.load(Ordering::SeqCst) {
                return Err(Failed::Halted("the gateway has stopped calling IoF".into()));
            }
            let retry_after = match self.call(device_id, &url, report).await {
                Ok(Called::Answer(answer)) => return Ok(answer),
                Ok(Called::Again(retry_after)) => retry_after,
                Err(failed) => return Err(self.settle(failed)),
            };
            last = format!("attempt {attempt} of {}", self.settings.attempts);
            log(&format!("device {device_id:?}: {last} failed"));
            if attempt < self.settings.attempts {
                // A server that turns a fleet away answers 503 with Retry-After, so calling
                // sooner would only add to what it can't serve.
                tokio::time::sleep(retry_after.map_or(wait, |after| after.max(wait))).await;
                wait *= 2;
            }
        }
        Err(Failed::GaveUp(format!(
            "IoF did not take the check-in ({last})"
        )))
    }

    fn settle(&self, failed: Failed) -> Failed {
        if let Failed::Halted(why) = &failed {
            self.halted.store(true, Ordering::SeqCst);
            log(&format!(
                "{why}, so the gateway has stopped calling IoF. Fix it and restart the gateway."
            ));
        }
        failed
    }

    /// One call: an answer, or one worth repeating.
    async fn call(
        &self,
        device_id: &str,
        url: &str,
        report: Option<&[u8]>,
    ) -> Result<Called, Failed> {
        let mut body = serde_json::Map::new();
        if let Some(report) = report {
            body.insert("report".into(), STANDARD.encode(report).into());
        }
        if let Some(fields) = self.settings.fields.of(device_id).await {
            body.insert("fields".into(), serde_json::json!(fields));
        }
        let body = serde_json::Value::Object(body);
        let sent = self
            .http
            .post(url)
            .bearer_auth(&self.settings.connector_key.0)
            .header("Content-Type", "application/json")
            .body(body.to_string())
            .send()
            .await;
        let answered = match sent {
            Ok(response) => {
                let status = response.status().as_u16();
                let after = retry_after(response.headers());
                response.bytes().await.map(|body| (status, after, body))
            }
            Err(error) => Err(error),
        };
        let (status, after, body) = match answered {
            Ok(answered) => answered,
            Err(error) if error.is_builder() => {
                return Err(Failed::GaveUp(format!(
                    "the call to IoF could not be made ({error})"
                )));
            }
            Err(error) => {
                log(&format!("IoF did not answer ({error})"));
                return Ok(Called::Again(None));
            }
        };
        match status {
            200 => Ok(Called::Answer(match flag_set(&body) {
                Some(Some(set)) => Answer::Set(set),
                Some(None) => Answer::Nothing,
                None => {
                    // Telling the device its report was delivered would drop it.
                    log("IoF answered 200 with a body that is not a check-in answer");
                    return Ok(Called::Again(None));
                }
            })),
            400 => {
                log(&format!("IoF refused the report: {}", reason(&body)));
                Ok(Called::Answer(Answer::Refusal))
            }
            413 | 414 => Err(Failed::GaveUp(format!(
                "IoF answered {status}: the report or the device ID is larger than IoF takes"
            ))),
            429 | 500..=599 => {
                log(&format!("IoF answered {status}"));
                Ok(Called::Again(after))
            }
            401 | 403 => Err(Failed::Halted(format!(
                "IoF answered {status} ({}): the connector key is wrong or revoked",
                reason(&body)
            ))),
            _ => Err(Failed::Halted(format!(
                "IoF answered {status} ({}): IoF's URL may be wrong",
                reason(&body)
            ))),
        }
    }
}

/// What one call came to, when it is not a failure to give up on.
enum Called {
    Answer(Answer),
    /// Worth making again, after at least the `Retry-After` IoF gave, if it gave one.
    Again(Option<Duration>),
}

/// How long an answer's `Retry-After` says to wait, when it gives a whole number of
/// seconds, as IoF does. An HTTP date, which IoF never sends, is ignored.
fn retry_after(headers: &http::HeaderMap) -> Option<Duration> {
    let seconds = headers.get(http::header::RETRY_AFTER)?.to_str().ok()?;
    seconds.trim().parse().ok().map(Duration::from_secs)
}

/// The flag set in a check-in answer: `Some(None)` when it has none, `None` when the body
/// is not a check-in answer.
fn flag_set(body: &[u8]) -> Option<Option<Vec<u8>>> {
    let answer: serde_json::Value = serde_json::from_slice(body).ok()?;
    match answer.as_object()?.get("flag_set") {
        None | Some(serde_json::Value::Null) => Some(None),
        Some(encoded) => STANDARD.decode(encoded.as_str()?).ok().map(Some),
    }
}

/// The sentence an error answer carries, `{"error": "<sentence>"}`.
fn reason(body: &[u8]) -> String {
    serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .and_then(|answer| answer.get("error")?.as_str().map(str::to_owned))
        .unwrap_or_else(|| "no reason given".to_owned())
}

/// `text` as one URL path segment: every byte but the unreserved ones percent-encoded.
fn path_segment(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

pub(crate) fn log(message: &str) {
    eprintln!("iof-ble-gateway: {message}");
}
