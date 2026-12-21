//! The lookup plugin (IOF-339 to IOF-342, IOF-344 to IOF-347, IOF-352): a project's field
//! source that asks an HTTP service the consumer runs about each device, shipped with
//! `iof-server`, with the actions `changed` and `try`. See "The lookup plugin" in
//! `design/lookup.md`, and `docs/lookup.md` for setting it up.
//!
//! The server makes a new instance for each call, so what the plugin remembers of a device,
//! what its last answered request said and when a request last got no answer, is in the
//! device's key of its project's storage. Calls for different devices run side by side, so
//! each writes only its own device's key, and a request that gets no answer also the
//! project's `last-failure`, which only the status reads, where the last call to write wins.
//!
//! A caller's mark that a device changed is in keys that only `changed` writes: the device's
//! `changed/<device>` and the project's `changed-all`, each a new random ID at each mark. A
//! request keeps the marks it saw before it was sent, and the device is due while they differ
//! from those now, so a mark made while a request is out still stands after it.

use hmac::{Hmac, KeyInit, Mac};
use iof_plugin::{
    Access, Action, Description, Plugin, Question, Request, Schema, Setting, SettingKind,
    StatusLine, Supplied, host, line, setting,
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

/// The project key of the last mark that every device changed.
const CHANGED_ALL: &str = "changed-all";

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
    /// The marks that request saw: a mark made since is not held back by it.
    #[serde(default)]
    failed_marks: Marks,
}

/// The marks that a device changed, as a request saw them before it was sent: each the ID
/// of the last mark, or `None` when there was none.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Marks {
    #[serde(default)]
    device: Option<String>,
    #[serde(default)]
    all: Option<String>,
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
    /// The marks it saw.
    #[serde(default)]
    marks: Marks,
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

fn changed_key(device: &str) -> String {
    format!("changed/{device}")
}

/// The marks of the device now. One that can't be read is as if there were none.
fn marks(question: &Question) -> Marks {
    let read = |key: &str| match host::storage_get(Some(&question.project), key) {
        Ok(held) => held.map(|bytes| String::from_utf8_lossy(&bytes).into_owned()),
        Err(error) => {
            host::log(&format!("lookup: cannot read its storage: {error:?}"));
            None
        }
    };
    Marks {
        device: read(&changed_key(&question.device)),
        all: read(CHANGED_ALL),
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

/// Whether the device is to be asked about now (IOF-339, IOF-340): the server has no answer
/// of the plugin's for it, or dropped the last, the answer is older than `refresh_seconds`, a
/// field is named that the last request did not, its versions or the service's URL differ
/// from the last request's, or a caller marked it changed since; unless a request to the same
/// URL got no answer less than `retry_seconds` ago and no caller has marked it since.
fn due(question: &Question, kept: &Kept, marks: &Marks, setup: &Setup, now: i64) -> bool {
    if kept
        .failed_at
        .is_some_and(|failed| now.saturating_sub(failed) < setup.retry_ms)
        && kept.failed_url.as_deref() == Some(&setup.url)
        && kept.failed_marks == *marks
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
        || asked.marks != *marks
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

/// What IoF takes from an answer.
struct Taken {
    /// The values of the question's fields.
    values: Vec<(String, String)>,
    /// The names the answer gives that are none of them, which the server ignores.
    ignored: Vec<String>,
}

/// What IoF takes from a 200 answer's body, or why it is no answer. A name the question does
/// not ask about is left out, as the server would.
fn values(question: &Question, body: &[u8]) -> Result<Taken, String> {
    if body.len() > MOST_BODY {
        return Err(format!("its body is over {MOST_BODY} bytes"));
    }
    let answer: Answer = serde_json::from_slice(body)
        .map_err(|error| format!("its body is not {{\"fields\": {{...}}}}: {error}"))?;
    let mut taken: Vec<(String, String)> = Vec::new();
    let mut ignored: Vec<String> = Vec::new();
    for (name, value) in answer.fields.0 {
        if taken.iter().any(|(given, _)| *given == name) || ignored.contains(&name) {
            return Err(format!("it gives {name:?} more than once"));
        }
        if !question.fields.contains(&name) {
            ignored.push(name);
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
    Ok(Taken {
        values: taken,
        ignored,
    })
}

/// Asks the service about the device, once, and returns what IoF takes or why it gave no
/// answer.
fn ask(question: &Question, setup: &Setup, now: i64) -> Result<Taken, String> {
    answered(question, &send(question, setup, now)?)
}

/// What IoF takes from the service's response, or why it is no answer.
fn answered(question: &Question, response: &host::HttpResponse) -> Result<Taken, String> {
    match response.status {
        200 => values(question, &response.body),
        404 => Err("the service does not know it (404)".to_owned()),
        status => Err(format!("the service answered {status}")),
    }
}

/// Sends the service one request about the device, and returns its response, or why there
/// was none.
fn send(question: &Question, setup: &Setup, now: i64) -> Result<host::HttpResponse, String> {
    let mut body = json!({"project": question.project, "device_id": question.device});
    if let Some(firmware) = &question.firmware_version {
        body["firmware_version"] = json!(firmware);
    }
    if let Some(hardware) = &question.hardware_revision {
        body["hardware_revision"] = json!(hardware);
    }
    let body = body.to_string();
    let id = format!("lkp_{}", random_id()?);
    let timestamp = (now / 1000).to_string();
    let signature = sign(&setup.key, &id, &timestamp, &body);
    host::fetch(&host::HttpRequest {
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
    })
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

/// A new random ID, of one mark or one request.
fn random_id() -> Result<String, String> {
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|error| format!("no random ID: {error}"))?;
    Ok(hex::encode(random))
}

/// `changed` (IOF-340): marks the devices named, each one IoF knows, or every device, so
/// each is asked about at its next check-in, and answers what it marked.
fn changed(request: &Request) -> Result<Value, String> {
    let all = request.body["all"].as_bool().unwrap_or(false);
    let mut devices: Vec<&str> = Vec::new();
    for id in request.body["devices"].as_array().into_iter().flatten() {
        let id = id
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or("each of \"devices\" is a device's ID, which is not empty")?;
        if !devices.contains(&id) {
            devices.push(id);
        }
    }
    match (all, devices.is_empty()) {
        (true, false) => return Err("give \"devices\" or \"all\", not both".to_owned()),
        (false, true) => {
            return Err("give the \"devices\" that changed, or \"all\": true".to_owned());
        }
        _ => {}
    }
    // Only a device IoF knows is marked, so the marks are bounded by the project's devices,
    // in a storage every project the plugin is granted shares. All are checked before any is
    // marked.
    for device in &devices {
        read(
            &request.project,
            &format!("/v1/devices/{}", segment(device)),
        )?;
    }
    let mark = random_id()?;
    let project = Some(request.project.as_str());
    let written = if all {
        host::storage_set(project, CHANGED_ALL, mark.as_bytes())
    } else {
        devices.iter().try_for_each(|device| {
            host::storage_set(project, &changed_key(device), mark.as_bytes())
        })
    };
    // Those marked before a failure stay marked, and marking them again is harmless.
    written.map_err(|error| format!("cannot keep the mark: {error:?}"))?;
    Ok(json!({"all": all, "devices": devices}))
}

/// What the operator API answers a GET of `path` in `project`, or why it refused.
fn read(project: &str, path: &str) -> Result<Value, String> {
    let response = host::call(project, "GET", path, None)
        .map_err(|error| format!("cannot read {path}: {error:?}"))?;
    let body: Value = serde_json::from_str(&response.body).unwrap_or(Value::Null);
    match response.status {
        200 => Ok(body),
        status => Err(body["error"]
            .as_str()
            .map_or_else(|| format!("IoF answered {status} to {path}"), str::to_owned)),
    }
}

/// `id` as one segment of a path.
fn segment(id: &str) -> String {
    id.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// `try` (IOF-346): asks the service about one device as a check-in would, whatever is kept
/// of it, and answers the status and what IoF would take and ignore, storing nothing.
fn tried(request: &Request) -> Result<Value, String> {
    let setup = setup().map_err(|why| format!("it is not set up, so it asks nothing: {why}"))?;
    let device = request.body["device"]
        .as_str()
        .filter(|device| !device.is_empty())
        .ok_or("\"device\" is a device's ID, which is not empty")?;
    let project = request.project.as_str();
    let shown = read(project, &format!("/v1/devices/{}", segment(device)))?;
    let listed = read(project, "/v1/fields")?;
    let fields: Vec<String> = listed["plugin"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|name| name.as_str().map(str::to_owned))
        .collect();
    if fields.is_empty() {
        return Err(
            "the project has no field a plugin sets, so the plugin asks about no device".to_owned(),
        );
    }
    let version = |name: &str| shown[name].as_str().map(str::to_owned);
    let question = Question {
        project: project.to_owned(),
        device: device.to_owned(),
        firmware_version: version("firmware_version"),
        hardware_revision: version("hardware_revision"),
        fields,
        supplied_at: None,
    };
    let now = i64::try_from(host::now().map_err(|error| format!("no clock: {error:?}"))?)
        .unwrap_or(i64::MAX);
    let mut answer = json!({"device": device});
    let response = match send(&question, &setup, now) {
        Ok(response) => response,
        Err(why) => {
            answer["no_answer"] = json!(why);
            return Ok(answer);
        }
    };
    answer["status"] = json!(response.status);
    match answered(&question, &response) {
        Ok(taken) => {
            let takes: serde_json::Map<String, Value> = taken
                .values
                .into_iter()
                .map(|(name, value)| (name, json!(value)))
                .collect();
            answer["takes"] = Value::Object(takes);
            answer["ignored"] = json!(taken.ignored);
        }
        Err(why) => answer["no_answer"] = json!(why),
    }
    Ok(answer)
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
            actions: vec![
                Action::new(
                    "changed",
                    "Marks devices whose records changed, or every device, so each is asked \
                     about at its next check-in",
                    // What the service says decides which devices a group holds.
                    Access::ManagingGroups,
                    Schema::object()
                        .property(
                            "devices",
                            Schema::array(Schema::text())
                                .title("Devices")
                                .description("The IDs of the devices that changed"),
                        )
                        .property(
                            "all",
                            Schema::boolean()
                                .title("All")
                                .description("Every device of the project changed"),
                        ),
                )
                .answers(
                    Schema::object()
                        .required("all", Schema::boolean().title("All"))
                        .required("devices", Schema::array(Schema::text()).title("Devices")),
                ),
                // It stores nothing, but its request to the service is a POST, which an
                // action that changes nothing may not send.
                Action::new(
                    "try",
                    "Asks the service about one device now, and says what IoF would take and \
                     ignore, keeping nothing",
                    Access::ManagingGroups,
                    Schema::object().required(
                        "device",
                        Schema::text()
                            .title("Device")
                            .description("The device's ID"),
                    ),
                )
                .answers(
                    Schema::object()
                        .required("device", Schema::text().title("Device"))
                        .property("status", Schema::integer().title("Status"))
                        .property("takes", Schema::any().title("Takes"))
                        .property("ignored", Schema::array(Schema::text()).title("Ignored"))
                        .property("no_answer", Schema::text().title("No answer")),
                ),
            ],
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
        // Read before the request, so a mark made while it is out is newer than these.
        let marks = marks(&question);
        if !due(&question, &kept, &marks, &setup, now) {
            return Ok(Supplied::Unchanged);
        }
        match ask(&question, &setup, now) {
            Ok(taken) => {
                kept.asked = Some(Asked {
                    at: now,
                    supplied_before: question.supplied_at,
                    url: setup.url,
                    fields: question.fields.clone(),
                    firmware_version: question.firmware_version.clone(),
                    hardware_revision: question.hardware_revision.clone(),
                    marks,
                });
                kept.failed_at = None;
                kept.failed_url = None;
                kept.failed_marks = Marks::default();
                keep(&question, &kept);
                Ok(Supplied::Values(taken.values))
            }
            Err(why) => {
                host::log(&format!(
                    "lookup: no answer about device {:?} of project {:?}: {why}",
                    question.device, question.project
                ));
                kept.failed_at = Some(now);
                kept.failed_url = Some(setup.url.clone());
                kept.failed_marks = marks;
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

    fn act(request: Request) -> Result<String, String> {
        let answer = match request.action.as_str() {
            "changed" => changed(&request)?,
            "try" => tried(&request)?,
            other => return Err(format!("there is no action \"{other}\"")),
        };
        Ok(answer.to_string())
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
