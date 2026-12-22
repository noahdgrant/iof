//! The connector: it calls IoF's check-in call for each check-in, one device's calls in
//! order and one at a time, as "Connector interface" in design/protocol.md says, and
//! hands IoF's answers to whoever passes them on to the device.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use tokio::sync::{mpsc, watch};

use crate::fields::DeviceFields;
use crate::topic::DeviceId;

/// What the connector needs to call IoF. Each value depends on the fleet, so none has a
/// default.
#[derive(Clone, Debug)]
pub struct Settings {
    /// IoF's base URL, such as `https://iof.example`.
    pub iof_url: IofUrl,
    /// The connector key, sent only as the check-in call's bearer token.
    pub connector_key: ConnectorKey,
    /// How long to wait before calling IoF again after 429, 5xx or no answer. Each wait
    /// for the same check-in doubles. An answer's `Retry-After` makes that wait longer,
    /// never shorter.
    pub retry: Duration,
    /// The longest wait between calls for one check-in.
    pub retry_max: Duration,
    /// How long to wait for IoF to answer one call.
    pub timeout: Duration,
    /// How the connector finds out a device's fields; `DeviceFields::new(device_fields)`
    /// sends none until you write [`crate::device_fields`].
    pub fields: DeviceFields,
}

/// What IoF answered that the device must be told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// A flag set, exactly as IoF signed it.
    Set(Vec<u8>),
    /// IoF refused the report with 400; the report is dropped.
    Refusal,
}

/// IoF's base URL, checked when the connector starts, so that a call that cannot be made
/// is about the device and never about the operator's setup.
#[derive(Clone, Debug)]
pub struct IofUrl(String);

impl IofUrl {
    /// `text` as IoF's base URL: an `http` or `https` URL with no query or fragment, that
    /// an HTTP client can send.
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
        // The check reqwest makes before it sends, made here so that a device whose URL
        // fails it is refused before its check-in is queued.
        http::Uri::try_from(url.as_str()).ok().map(|_| url)
    }
}

/// The connector key, checked when the connector starts, so that a call that cannot be made
/// is about the device and never about the operator's setup.
#[derive(Clone)]
pub struct ConnectorKey(String);

impl ConnectorKey {
    /// `text` as the connector key: printable ASCII without spaces, which a header can carry.
    /// The error never holds the key.
    pub fn new(text: &str) -> Result<ConnectorKey, String> {
        if text.bytes().all(|byte| byte.is_ascii_graphic()) {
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

/// Why the connector did not take a check-in.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// The device's ID makes a check-in URL longer than an HTTP client sends, so IoF cannot
    /// be told which device it is.
    UrlTooLong,
    /// The connector has stopped calling IoF for this device until it is restarted, so the
    /// check-in would only wait in memory.
    DeviceStopped,
    /// The connector has stopped calling IoF for every device until it is restarted, so
    /// the check-in would only wait in memory.
    Halted,
}

#[derive(Default)]
struct Devices {
    /// Each device with check-ins waiting, oldest first. A device is here while its worker
    /// runs, and stays after the connector stops calling IoF for it, so that the check-ins
    /// it had are kept and no new worker starts.
    queues: HashMap<String, VecDeque<Option<Vec<u8>>>>,
    /// The devices the connector has stopped calling IoF for. Their later check-ins are
    /// refused, so that a stopped device's queue cannot grow.
    stopped: HashSet<String>,
}

/// The outcome of one call to IoF.
enum Outcome {
    Answer(Answer),
    Nothing,
    /// Call again, after at least the `Retry-After` IoF gave, if it gave one.
    Retry(Option<Duration>),
    Halt,
}

/// Calls IoF for each check-in. Cloning it gives another handle to the same connector.
#[derive(Clone)]
pub struct Connector {
    inner: Arc<Inner>,
}

struct Inner {
    settings: Settings,
    http: reqwest::Client,
    devices: Mutex<Devices>,
    answers: mpsc::UnboundedSender<(String, Answer)>,
    /// Set when IoF gave an answer the operator has to act on; nothing calls IoF after.
    halted: AtomicBool,
    stopped: watch::Sender<bool>,
}

impl Connector {
    /// Returns the connector and the answers it gets for devices, in the order IoF gave
    /// them for each device.
    pub fn new(settings: Settings) -> (Connector, mpsc::UnboundedReceiver<(String, Answer)>) {
        let http = reqwest::Client::builder()
            // The key goes to IoF's URL and nowhere else.
            .redirect(reqwest::redirect::Policy::none())
            .timeout(settings.timeout)
            .build()
            .expect("the HTTP client's settings are fixed");
        let (answers, received) = mpsc::unbounded_channel();
        let inner = Inner {
            settings,
            http,
            devices: Mutex::new(Devices::default()),
            answers,
            halted: AtomicBool::new(false),
            stopped: watch::Sender::new(false),
        };
        (
            Connector {
                inner: Arc::new(inner),
            },
            received,
        )
    }

    /// Queues a check-in for `device_id`, with a report or with nothing to report, or
    /// refuses it when IoF's URL cannot name the device or the connector has stopped
    /// calling IoF for it or for every device. It must be called from inside a Tokio runtime.
    pub fn check_in(&self, device_id: &DeviceId, report: Option<Vec<u8>>) -> Result<(), Refused> {
        let device_id = device_id.as_str();
        let url = self
            .inner
            .settings
            .iof_url
            .check_in(device_id)
            .ok_or(Refused::UrlTooLong)?;
        if self.halted() {
            return Err(Refused::Halted);
        }
        let mut devices = self.inner.devices.lock().unwrap();
        if devices.stopped.contains(device_id) {
            return Err(Refused::DeviceStopped);
        }
        let queues = &mut devices.queues;
        if let Some(waiting) = queues.get_mut(device_id) {
            waiting.push_back(report);
            return Ok(());
        }
        queues.insert(device_id.to_owned(), VecDeque::from([report]));
        tokio::spawn(self.clone().run(device_id.to_owned(), url));
        Ok(())
    }

    /// Stops calling IoF. Check-ins IoF has not answered are kept, in memory.
    pub fn stop(&self) {
        self.inner.stopped.send_replace(true);
    }

    /// Whether IoF gave an answer the operator has to act on, a wrong or revoked key or an
    /// answer the protocol does not list, so the connector calls IoF no more, for any
    /// device, until it is restarted, and later check-ins are refused. 413 and 414 stop
    /// only the device they are about, and its later check-ins are refused.
    pub fn halted(&self) -> bool {
        self.inner.halted.load(Ordering::SeqCst)
    }

    /// Makes one device's calls in order, and ends when its queue is empty, so that a
    /// device that stops checking in leaves no task behind.
    async fn run(self, device_id: String, url: String) {
        let inner = &self.inner;
        let mut stopped = inner.stopped.subscribe();
        loop {
            let report = inner.devices.lock().unwrap().queues[&device_id][0].clone();
            let mut wait = inner.settings.retry;
            let outcome = loop {
                if inner.halted.load(Ordering::SeqCst) || *stopped.borrow() {
                    // Keeps the check-in: a connector that stops keeps what IoF has not taken.
                    return;
                }
                match self.call(&device_id, &url, report.as_deref()).await {
                    Outcome::Retry(retry_after) => {
                        // A server that turns a fleet away answers 503 with Retry-After,
                        // so calling sooner would only add to what it can't serve.
                        let this_wait = retry_after.map_or(wait, |after| after.max(wait));
                        log(&format!(
                            "device {device_id:?}: will try again in {} ms",
                            this_wait.as_millis()
                        ));
                        tokio::select! {
                            () = tokio::time::sleep(this_wait) => {}
                            _ = stopped.wait_for(|stopped| *stopped) => {}
                        }
                        wait = (wait * 2).min(inner.settings.retry_max);
                    }
                    // Keeps the device's check-ins, and its place in the queues, so no
                    // other worker calls IoF for it.
                    Outcome::Halt => return,
                    outcome => break outcome,
                }
            };
            if let Outcome::Answer(answer) = outcome {
                // A closed receiver means nobody is passing answers on any more; the next
                // check-in fetches the set again.
                let _ = inner.answers.send((device_id.clone(), answer));
            }
            let queues = &mut inner.devices.lock().unwrap().queues;
            let waiting = queues.get_mut(&device_id).unwrap();
            waiting.pop_front();
            if waiting.is_empty() {
                queues.remove(&device_id);
                return;
            }
        }
    }

    /// Makes one check-in call and sorts IoF's answer as the protocol design's answer
    /// table does.
    async fn call(&self, device_id: &str, url: &str, report: Option<&[u8]>) -> Outcome {
        let settings = &self.inner.settings;
        let mut body = serde_json::Map::new();
        if let Some(report) = report {
            body.insert("report".into(), STANDARD.encode(report).into());
        }
        if let Some(fields) = settings.fields.of(device_id).await {
            body.insert("fields".into(), serde_json::json!(fields));
        }
        let body = serde_json::Value::Object(body);
        let sent = self
            .inner
            .http
            .post(url)
            .bearer_auth(&settings.connector_key.0)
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
            // IoF's URL and the key are checked types and the device's URL was checked
            // before its check-in was queued, so a call the client still cannot make is
            // about this device. Trying again would fail the same way.
            Err(error) if error.is_builder() => {
                return self.halt_device(
                    device_id,
                    &format!("the call to IoF could not be made ({error})"),
                );
            }
            Err(error) => {
                log(&format!(
                    "device {device_id:?}: IoF did not answer ({error})"
                ));
                return Outcome::Retry(None);
            }
        };
        match status {
            200 => match flag_set(&body) {
                Some(Some(flag_set)) => Outcome::Answer(Answer::Set(flag_set)),
                Some(None) => Outcome::Nothing,
                None => {
                    // IoF took the report, so it is not sent again; the next check-in
                    // fetches the set.
                    log(&format!(
                        "device {device_id:?}: IoF answered 200 with a body that is not a check-in answer"
                    ));
                    Outcome::Nothing
                }
            },
            400 => {
                log(&format!(
                    "device {device_id:?}: IoF refused the report: {}",
                    reason(&body)
                ));
                Outcome::Answer(Answer::Refusal)
            }
            // The protocol design does not list these, so the report is kept (rule 2:
            // "Keep a report until it gets 200 or 400"). Each is about this device's call,
            // the report or the ID being larger than IoF takes, so the connector stops
            // calling IoF for this device only.
            413 => self.halt_device(
                device_id,
                "IoF answered 413: the report is larger than IoF takes",
            ),
            414 => self.halt_device(
                device_id,
                "IoF answered 414: the device ID makes a URL longer than IoF takes",
            ),
            429 | 500..=599 => {
                log(&format!("device {device_id:?}: IoF answered {status}"));
                Outcome::Retry(after)
            }
            // 401 and 403 mean the key is wrong or revoked. Any other answer is one the
            // protocol does not list, and repeating it would hide it. Either way the
            // operator has to act, and the check-ins wait for them.
            401 | 403 => self.halt(&format!(
                "IoF answered {status} ({}): the connector key is wrong or revoked",
                reason(&body)
            )),
            _ => self.halt(&format!(
                "IoF answered {status} ({}): IoF's URL may be wrong",
                reason(&body)
            )),
        }
    }

    fn halt(&self, why: &str) -> Outcome {
        self.inner.halted.store(true, Ordering::SeqCst);
        log(&format!(
            "{why}, so the connector has stopped calling IoF. Fix it and restart the connector."
        ));
        Outcome::Halt
    }

    /// Stops calling IoF for `device_id`, because of an answer the operator has to act on
    /// that is about this device alone. The check-ins it has queued are kept, and later
    /// ones refused.
    fn halt_device(&self, device_id: &str, why: &str) -> Outcome {
        self.inner
            .devices
            .lock()
            .unwrap()
            .stopped
            .insert(device_id.to_owned());
        log(&format!(
            "device {device_id:?}: {why}, so the connector has stopped calling IoF for this device, keeps the check-ins it had and drops later ones. Fix it and restart the connector."
        ));
        Outcome::Halt
    }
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

/// How long an answer's `Retry-After` says to wait, when it gives a whole number of
/// seconds, as IoF does. An HTTP date, which IoF never sends, is ignored.
fn retry_after(headers: &http::HeaderMap) -> Option<Duration> {
    let seconds = headers.get(http::header::RETRY_AFTER)?.to_str().ok()?;
    seconds.trim().parse().ok().map(Duration::from_secs)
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
    eprintln!("iof-mqtt-connector: {message}");
}
