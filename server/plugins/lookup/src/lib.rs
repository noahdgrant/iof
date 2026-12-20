//! The lookup plugin (IOF-339, IOF-341, IOF-342, IOF-344, IOF-352): a project's field source
//! that asks an HTTP service the consumer runs about each device, shipped with `iof-server`.
//! See "The lookup plugin" in `design/lookup.md`, and `docs/lookup.md` for setting it up.
//!
//! The server makes a new instance for each call, so what the plugin remembers of a device,
//! what its last answered request said and when a request last got no answer, is in the
//! device's key of its project's storage. Calls for different devices run side by side, so
//! each writes only its own device's key, and a request that gets no answer also the
//! project's `last-failure`, which only the status reads, where the last call to write wins.

use hmac::{Hmac, KeyInit, Mac};
use iof_plugin::{
    Description, Plugin, Question, Setting, SettingKind, StatusLine, Supplied, host, line, setting,
};
use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use sha2::Sha256;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;

/// The most an answer's body may hold.
const MOST_BODY: usize = 64 * 1024;

/// The project key that holds the last request that got no answer, for the status.
const LAST_FAILURE: &str = "last-failure";

/// The settings, as a system admin gave them.
struct Setup {
    url: String,
    /// The bytes the signature is keyed with.
    key: Vec<u8>,
    timeout_ms: u32,
    refresh_ms: i64,
    retry_ms: i64,
}

/// A whole number of 0 or more that the setting `name` holds, or why not.
fn whole(name: &str) -> Result<u64, String> {
    let given = setting(name).ok_or_else(|| format!("{name} is not set"))?;
    given
        .parse::<u64>()
        .map_err(|_| format!("{name} is not a whole number of 0 or more: {given:?}"))
}

/// The settings, or the first that is missing or wrong. Until all are set the plugin asks
/// nothing (IOF-341).
fn setup() -> Result<Setup, String> {
    let url = setting("url").ok_or("url is not set")?;
    // The server takes only true or false for it.
    let allow_http = setting("allow_http").as_deref() == Some("true");
    if !(url.starts_with("https://") || allow_http && url.starts_with("http://")) {
        return Err(if url.starts_with("http://") {
            "url is http, which needs allow_http = true".to_owned()
        } else {
            format!("url is not an https URL: {url:?}")
        });
    }
    let secret = setting("secret")
        .filter(|secret| !secret.is_empty())
        .ok_or("secret is not set")?;
    let timeout_ms = whole("timeout_ms")?;
    let timeout_ms = u32::try_from(timeout_ms)
        .ok()
        .filter(|ms| *ms > 0)
        .ok_or("timeout_ms is not above 0 and below 2^32")?;
    let seconds = |name| {
        whole(name)?
            .checked_mul(1000)
            .and_then(|ms| i64::try_from(ms).ok())
            .ok_or_else(|| format!("{name} is too large"))
    };
    Ok(Setup {
        url,
        key: key(&secret)?,
        timeout_ms,
        refresh_ms: seconds("refresh_seconds")?,
        retry_ms: seconds("retry_seconds")?,
    })
}

/// The bytes a signature is keyed with: those `whsec_` encodes, as Standard Webhooks'
/// libraries take a secret, or else the secret's own.
fn key(secret: &str) -> Result<Vec<u8>, String> {
    match secret.strip_prefix("whsec_") {
        Some(encoded) => BASE64
            .decode(encoded)
            .map_err(|_| "secret starts whsec_ and what follows is not base64".to_owned()),
        None => Ok(secret.as_bytes().to_vec()),
    }
}

/// What the plugin remembers of one device.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Kept {
    /// What the last request that was answered said, or `None` when none was.
    #[serde(default)]
    asked: Option<Asked>,
    /// When a request last got no answer, in Unix milliseconds, if one did since the last
    /// that was answered.
    #[serde(default)]
    failed_at: Option<i64>,
    /// The URL that request went to: a request to another is not held back by it.
    #[serde(default)]
    failed_url: Option<String>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Asked {
    /// When it was answered, in Unix milliseconds.
    at: i64,
    /// The question's `supplied_at` when it was asked. Once the server stores the values
    /// answered, a later question has another, so the same one again means the server
    /// dropped them, such as after its wait ran out.
    #[serde(default)]
    supplied_before: Option<i64>,
    url: String,
    fields: Vec<String>,
    firmware_version: Option<String>,
    hardware_revision: Option<String>,
}

fn device_key(device: &str) -> String {
    format!("device/{device}")
}

/// What the plugin keeps of the device. What can't be read is as if nothing were kept, so
/// the device is asked about.
fn kept(question: &Question) -> Kept {
    match host::storage_get(Some(&question.project), &device_key(&question.device)) {
        Ok(held) => held
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default(),
        Err(error) => {
            host::log(&format!("lookup: cannot read its storage: {error:?}"));
            Kept::default()
        }
    }
}

fn keep(question: &Question, kept: &Kept) {
    let bytes = serde_json::to_vec(kept).unwrap_or_default();
    if let Err(error) = host::storage_set(
        Some(&question.project),
        &device_key(&question.device),
        &bytes,
    ) {
        // A full storage forgets: the device is asked about again at its next check-in.
        host::log(&format!(
            "lookup: cannot keep what it knows of device {:?}: {error:?}",
            question.device
        ));
    }
}

/// Whether the device is to be asked about now (IOF-339): the server has no answer of the
/// plugin's for it, or dropped the last, the answer is older than `refresh_seconds`, a field
/// is named that the last request did not, or its versions or the service's URL differ from
/// the last request's; unless a request to the same URL got no answer less than
/// `retry_seconds` ago.
fn due(question: &Question, kept: &Kept, setup: &Setup, now: i64) -> bool {
    if kept
        .failed_at
        .is_some_and(|failed| now.saturating_sub(failed) < setup.retry_ms)
        && kept.failed_url.as_deref() == Some(&setup.url)
    {
        return false;
    }
    // The server has values from no answer of the plugin's, or the plugin remembers none.
    let (Some(supplied_at), Some(asked)) = (question.supplied_at, &kept.asked) else {
        return true;
    };
    asked.supplied_before == Some(supplied_at)
        || now.saturating_sub(asked.at) >= setup.refresh_ms
        || question
            .fields
            .iter()
            .any(|field| !asked.fields.contains(field))
        || asked.firmware_version != question.firmware_version
        || asked.hardware_revision != question.hardware_revision
        || asked.url != setup.url
}

/// The pairs of a JSON object in the order given, its names repeated as given.
struct Pairs(Vec<(String, Value)>);

impl<'de> Deserialize<'de> for Pairs {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Each;
        impl<'de> Visitor<'de> for Each {
            type Value = Pairs;
            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("an object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Pairs, A::Error> {
                let mut pairs = Vec::new();
                while let Some(pair) = map.next_entry()? {
                    pairs.push(pair);
                }
                Ok(Pairs(pairs))
            }
        }
        deserializer.deserialize_map(Each)
    }
}

#[derive(Deserialize)]
struct Answer {
    fields: Pairs,
}

/// The values a 200 answer's body gives for the question's fields, or why it is no answer.
/// A name the question does not ask about is left out, as the server would.
fn values(question: &Question, body: &[u8]) -> Result<Vec<(String, String)>, String> {
    if body.len() > MOST_BODY {
        return Err(format!("its body is over {MOST_BODY} bytes"));
    }
    let answer: Answer = serde_json::from_slice(body)
        .map_err(|error| format!("its body is not {{\"fields\": {{...}}}}: {error}"))?;
    let mut taken: Vec<(String, String)> = Vec::new();
    for (name, value) in answer.fields.0 {
        if taken.iter().any(|(given, _)| *given == name) {
            return Err(format!("it gives {name:?} more than once"));
        }
        if !question.fields.contains(&name) {
            continue;
        }
        match value {
            Value::String(text) if !text.is_empty() && !text.chars().any(char::is_control) => {
                taken.push((name, text));
            }
            _ => {
                return Err(format!(
                    "the value of {name:?} is not text with no control characters"
                ));
            }
        }
    }
    Ok(taken)
}

/// Asks the service about the device, once, and returns the values it gave or why it gave
/// no answer.
fn ask(question: &Question, setup: &Setup, now: i64) -> Result<Vec<(String, String)>, String> {
    let mut body = json!({"project": question.project, "device_id": question.device});
    if let Some(firmware) = &question.firmware_version {
        body["firmware_version"] = json!(firmware);
    }
    if let Some(hardware) = &question.hardware_revision {
        body["hardware_revision"] = json!(hardware);
    }
    let body = body.to_string();
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|error| format!("no random ID: {error}"))?;
    let id = format!("lkp_{}", hex::encode(random));
    let timestamp = (now / 1000).to_string();
    let signature = sign(&setup.key, &id, &timestamp, &body);
    let response = host::fetch(&host::HttpRequest {
        method: "POST".to_owned(),
        url: setup.url.clone(),
        headers: vec![
            ("content-type".to_owned(), "application/json".to_owned()),
            ("webhook-id".to_owned(), id),
            ("webhook-timestamp".to_owned(), timestamp),
            ("webhook-signature".to_owned(), signature),
        ],
        body: Some(body.into_bytes()),
        timeout_ms: Some(setup.timeout_ms),
    })
    .map_err(|error| match error {
        host::Error::NotGranted(why) | host::Error::Failed(why) => why,
    })?;
    match response.status {
        200 => values(question, &response.body),
        404 => Err("the service does not know it (404)".to_owned()),
        status => Err(format!("the service answered {status}")),
    }
}

/// The Standard Webhooks signature, `v1,<base64 HMAC-SHA256>` of `<id>.<timestamp>.<body>`.
fn sign(key: &[u8], id: &str, timestamp: &str, body: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC takes a key of any length");
    mac.update(format!("{id}.{timestamp}.{body}").as_bytes());
    format!("v1,{}", BASE64.encode(mac.finalize().into_bytes()))
}

/// The scheme and host of `url`, such as `https://directory.example.net`.
fn origin(url: &str) -> &str {
    let host = url.find("://").map_or(0, |at| at + 3);
    let end = url[host..]
        .find(['/', '?', '#'])
        .map_or(url.len(), |at| host + at);
    &url[..end]
}

struct Lookup;

impl Plugin for Lookup {
    fn describe() -> Description {
        let setting = |name: &str, description: &str, kind| Setting {
            name: name.to_owned(),
            description: description.to_owned(),
            kind,
        };
        Description {
            summary: "Asks your HTTP service about each device at its check-in, for the values \
                      of the fields a plugin sets"
                .to_owned(),
            settings: vec![
                setting(
                    "url",
                    "Your service: https, or http with allow_http",
                    SettingKind::Text,
                ),
                setting("secret", "Signs each request", SettingKind::Text),
                setting(
                    "timeout_ms",
                    "How long one request may take, under the grant's field source timeout",
                    SettingKind::Number,
                ),
                setting(
                    "refresh_seconds",
                    "How long an answer stays good; 0 asks at every check-in",
                    SettingKind::Number,
                ),
                setting(
                    "retry_seconds",
                    "How long after no answer before the same device is asked about again",
                    SettingKind::Number,
                ),
                setting(
                    "allow_http",
                    "Allow a url that is http; false when left out",
                    SettingKind::Boolean,
                ),
            ],
            actions: Vec::new(),
            guide: None,
            attachments: Vec::new(),
        }
    }

    /// Answers the service's values when the device is due and the service answers, and
    /// otherwise `unchanged`, so the device keeps its values (IOF-342).
    fn supply(question: Question) -> Result<Supplied, String> {
        let Ok(setup) = setup() else {
            return Ok(Supplied::Unchanged);
        };
        let now = i64::try_from(host::now().map_err(|error| format!("no clock: {error:?}"))?)
            .unwrap_or(i64::MAX);
        let mut kept = kept(&question);
        if !due(&question, &kept, &setup, now) {
            return Ok(Supplied::Unchanged);
        }
        match ask(&question, &setup, now) {
            Ok(values) => {
                kept.asked = Some(Asked {
                    at: now,
                    supplied_before: question.supplied_at,
                    url: setup.url,
                    fields: question.fields.clone(),
                    firmware_version: question.firmware_version.clone(),
                    hardware_revision: question.hardware_revision.clone(),
                });
                kept.failed_at = None;
                kept.failed_url = None;
                keep(&question, &kept);
                Ok(Supplied::Values(values))
            }
            Err(why) => {
                host::log(&format!(
                    "lookup: no answer about device {:?} of project {:?}: {why}",
                    question.device, question.project
                ));
                kept.failed_at = Some(now);
                kept.failed_url = Some(setup.url.clone());
                keep(&question, &kept);
                let failure = json!({"at": now, "device": question.device, "why": why});
                let _ = host::storage_set(
                    Some(&question.project),
                    LAST_FAILURE,
                    failure.to_string().as_bytes(),
                );
                Ok(Supplied::Unchanged)
            }
        }
    }

    fn status() -> Vec<StatusLine> {
        let mut status = vec![match setup() {
            // Its origin alone, since the rest of a URL may hold a token.
            Ok(setup) => line("service", origin(&setup.url)),
            Err(why) => line("service", format!("not set up, so it asks nothing: {why}")),
        }];
        for project in host::projects() {
            let Ok(Some(bytes)) = host::storage_get(Some(&project), LAST_FAILURE) else {
                continue;
            };
            let Ok(failure) = serde_json::from_slice::<Value>(&bytes) else {
                continue;
            };
            status.push(line(
                &format!("{project}: last no answer"),
                format!(
                    "at {} ms, device {}: {}",
                    failure["at"],
                    failure["device"],
                    failure["why"].as_str().unwrap_or_default()
                ),
            ));
        }
        status
    }
}

iof_plugin::export!(
    Lookup,
    name = "lookup",
    memory_bytes = 33554432,
    call_timeout_ms = 10000
);
