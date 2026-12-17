//! The Azure IoT Hub device twin source: each device's flags, the booleans under a property
//! path of its twin, from the hub's query API or a file of twins (IOF-381, IOF-384).
//! docs/migrate-from-azure-twin.md says how to run it.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use clap::{Arg, ArgAction, Command};
use hmac::{Hmac, KeyInit, Mac};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::{Map, Value, json};
use sha2::Sha256;

use crate::Error;
use crate::convert::model::{Device, DeviceState, Flag, Holdings, Kind, Note};
use crate::convert::{Credential, Given, Reading, Secret, Source};

pub(super) static SOURCE: &dyn Source = &AzureTwin;

struct AzureTwin;

const CONNECTION_STRING: Credential = Credential {
    option: "connection-string-file",
    variable: "IOTHUB_CONNECTION_STRING",
    what: "IoT Hub connection string",
};

/// The version of IoT Hub's service API the query is made with.
const API_VERSION: &str = "2021-04-12";

/// How long the signature made for the calls is good for, in seconds.
const SIGNATURE_LIFETIME: u64 = 3600;

/// The header that carries the token for the next page of a query's results.
const CONTINUATION: &str = "x-ms-continuation";

/// What `encodeURIComponent` leaves as it is, as IoT Hub's signatures expect.
const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

impl Source for AzureTwin {
    fn name(&self) -> &'static str {
        "azure-twin"
    }

    fn command(&self) -> Command {
        Command::new("azure-twin")
            .about("Convert each device's flags from the device twins of an Azure IoT hub")
            .after_help(
                "Example:\n  iof convert azure-twin features > fleet.json\n  \
                 iof convert azure-twin features twins.json --tag site > fleet.json\n\n\
                 Without a file, it queries the hub with the connection string of a shared \
                 access policy that can read the registry. docs/migrate-from-azure-twin.md in \
                 IoF's repository says more.",
            )
            .arg(
                Arg::new("property")
                    .value_name("PROPERTY")
                    .required(true)
                    .help(
                        "The property under the twin's desired and reported properties that \
                         holds the flags, with a . between nested names, such as features",
                    ),
            )
            .arg(
                Arg::new("twins")
                    .value_name("FILE")
                    .help(
                        "A JSON array of twins, as `az iot hub query -q \"SELECT * FROM \
                         devices\"` prints it, or - to read standard input. Without it, the \
                         hub is queried",
                    ),
            )
            .arg(
                Arg::new("tag")
                    .long("tag")
                    .value_name("PATH")
                    .action(ArgAction::Append)
                    .help(
                        "A tag whose value becomes each device's value of a device field \
                         named by the tag's last name, such as location.region for region. \
                         Give it once for each tag",
                    ),
            )
            .arg(
                Arg::new("url")
                    .long("url")
                    .value_name("URL")
                    .conflicts_with("twins")
                    .help("The hub's URL. Without it, https:// and the connection string's HostName"),
            )
            .arg(CONNECTION_STRING.arg().conflicts_with("twins"))
    }

    fn read<'a>(&'a self, given: &'a Given) -> Reading<'a> {
        Box::pin(async move {
            let property = path(given.text("property").expect("the property is required"))?;
            let tags = tags(given)?;
            let twins = if given.text("twins").is_some() {
                let text = given.read_file("twins")?;
                let twins: Value = serde_json::from_str(&text).map_err(|error| {
                    Error::CannotRun(format!("the file of twins is not JSON: {error}"))
                })?;
                match twins {
                    Value::Array(twins) => twins,
                    _ => {
                        return Err(Error::CannotRun(
                            "the file of twins is not a JSON array of twins".to_owned(),
                        ));
                    }
                }
            } else {
                query_hub(given).await?
            };
            holdings(&twins, &property, &tags)
        })
    }
}

/// The names of a dotted path, each one a twin may hold.
fn path(text: &str) -> Result<Vec<String>, Error> {
    let names: Vec<String> = text.split('.').map(str::to_owned).collect();
    if names
        .iter()
        .any(|name| name.is_empty() || name.starts_with('$') || name.contains(' '))
    {
        return Err(Error::CannotRun(format!(
            "\"{text}\" is not a property path: give names with a . between them, none \
             empty, starting with $ or holding a space"
        )));
    }
    Ok(names)
}

/// A tag to carry: its path in the twin's tags, and the field its values go to.
struct Tag {
    path: Vec<String>,
    shown: String,
    field: String,
}

fn tags(given: &Given) -> Result<Vec<Tag>, Error> {
    let mut tags: Vec<Tag> = Vec::new();
    for text in given
        .matches
        .get_many::<String>("tag")
        .into_iter()
        .flatten()
    {
        let path = path(text)?;
        let field = path.last().expect("a path has a name").clone();
        if !field
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(Error::CannotRun(format!(
                "the tag {text} can't name a field: a field's name holds only letters, digits, \
                 - and _"
            )));
        }
        if let Some(other) = tags.iter().find(|tag| tag.field == field) {
            return Err(Error::CannotRun(format!(
                "the tags {} and {text} would both be the field {field}",
                other.shown
            )));
        }
        tags.push(Tag {
            path,
            shown: text.clone(),
            field,
        });
    }
    Ok(tags)
}

/// What the twins hold: each device's flags under `property`, and the values of `tags`.
fn holdings(twins: &[Value], property: &[String], tags: &[Tag]) -> Result<Holdings, Error> {
    let shown = property.join(".");
    let mut flags: BTreeMap<String, Flag> = BTreeMap::new();
    let mut devices: Vec<Device> = Vec::new();
    let mut gaps: Vec<Note> = Vec::new();
    let mut warnings: Vec<Note> = Vec::new();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for twin in twins {
        let Some(device) = twin.get("deviceId").and_then(Value::as_str) else {
            return Err(Error::CannotRun(
                "a twin has no deviceId: give twins as IoT Hub's query answers them".to_owned(),
            ));
        };
        let desired = at(twin, &["properties", "desired"], property);
        let reported = at(twin, &["properties", "reported"], property);
        if let Some(module) = twin.get("moduleId").and_then(Value::as_str) {
            if desired.is_some() || reported.is_some() {
                gaps.push(Note {
                    flag: None,
                    detail: format!(
                        "the module twin \"{device}/{module}\" holds {shown}, which is not \
                         carried: IoF's flags are a device's, not a module's"
                    ),
                });
            }
            continue;
        }
        if !seen.insert(device) {
            return Err(Error::CannotRun(format!(
                "the device \"{device}\" has two twins"
            )));
        }
        let fields = tag_values(twin, device, tags, &mut warnings);
        if !fields.is_empty() {
            devices.push(Device {
                id: device.to_owned(),
                fields,
            });
        }
        let objects = [("desired", desired), ("reported", reported)].map(|(side, value)| {
            match value {
                None => Ok(None),
                Some(Value::Object(object)) => Ok(Some(object)),
                Some(other) => Err(format!(
                    "the device \"{device}\" has the {side} {shown} {other}, which is not an \
                     object of flags, so none of its flags is carried"
                )),
            }
        });
        let [desired, reported] = match objects {
            [Err(detail), _] | [_, Err(detail)] => {
                gaps.push(Note { flag: None, detail });
                continue;
            }
            [Ok(desired), Ok(reported)] => [desired, reported],
        };
        if desired.is_none() && reported.is_none() {
            gaps.push(Note {
                flag: None,
                detail: format!(
                    "the device \"{device}\" has no desired or reported {shown}, so it has no \
                     flag of its own"
                ),
            });
            continue;
        }
        let names: BTreeSet<&String> = [desired, reported]
            .into_iter()
            .flatten()
            .flat_map(Map::keys)
            .filter(|name| !name.starts_with('$'))
            .collect();
        for name in names {
            let wanted = desired.and_then(|object| present(object.get(name)));
            let runs = reported.and_then(|object| present(object.get(name)));
            let Some(value) = wanted.or(runs) else {
                continue;
            };
            if wanted != runs {
                warnings.push(Note {
                    flag: Some(name.clone()),
                    detail: differs(device, wanted, runs),
                });
            }
            let flag = flags.entry(name.clone()).or_insert_with(|| Flag {
                name: name.clone(),
                description: None,
                kind: Kind::OnOff,
                rules: Vec::new(),
                default: None,
                devices: Vec::new(),
            });
            match value {
                Value::Bool(on) => flag.devices.push(DeviceState {
                    id: device.to_owned(),
                    on: *on,
                }),
                other => {
                    if flag.kind == Kind::OnOff {
                        flag.kind = Kind::Other(format!(
                            "its value for the device \"{device}\" is {other}, not a boolean"
                        ));
                    }
                }
            }
        }
    }
    Ok(Holdings {
        flags: flags.into_values().collect(),
        gaps,
        warnings,
        devices,
    })
}

/// The value at `start` and then `path` in `twin`, unless it is absent or null.
fn at<'v>(twin: &'v Value, start: &[&str], path: &[String]) -> Option<&'v Value> {
    let mut value = twin;
    for name in start.iter().copied().chain(path.iter().map(String::as_str)) {
        value = value.get(name)?;
    }
    present(Some(value))
}

/// A value, unless it is absent or null: a twin's null is a property removed.
fn present(value: Option<&Value>) -> Option<&Value> {
    value.filter(|value| !value.is_null())
}

/// Says that a device's desired and reported value of a flag differ, and which is written.
fn differs(device: &str, wanted: Option<&Value>, runs: Option<&Value>) -> String {
    match (wanted, runs) {
        (Some(wanted), Some(runs)) => format!(
            "the device \"{device}\" has the desired value {wanted} and reported {runs}: the \
             desired value is written"
        ),
        (Some(wanted), None) => format!(
            "the device \"{device}\" has the desired value {wanted} and reports none: the \
             desired value is written"
        ),
        (None, Some(runs)) => format!(
            "the device \"{device}\" has no desired value and reports {runs}: the reported \
             value is written"
        ),
        (None, None) => unreachable!("a flag with no value is skipped"),
    }
}

/// The device's value of each tag asked for that it has.
fn tag_values(
    twin: &Value,
    device: &str,
    tags: &[Tag],
    warnings: &mut Vec<Note>,
) -> BTreeMap<String, String> {
    let mut fields = BTreeMap::new();
    for tag in tags {
        let text = match at(twin, &["tags"], &tag.path) {
            None => continue,
            Some(Value::String(text)) => text.clone(),
            Some(value @ (Value::Number(_) | Value::Bool(_))) => value.to_string(),
            Some(other) => {
                warnings.push(Note {
                    flag: None,
                    detail: format!(
                        "the device \"{device}\" has the tag {} {other}, which is not one \
                         value, so it has no value of the field {}",
                        tag.shown, tag.field
                    ),
                });
                continue;
            }
        };
        fields.insert(tag.field.clone(), text);
    }
    fields
}

/// Every twin in the hub: the devices' and then the modules', for the report.
async fn query_hub(given: &Given) -> Result<Vec<Value>, Error> {
    let hub = Hub::parse(&given.credential(&CONNECTION_STRING)?)?;
    let url = given
        .text("url")
        .map_or_else(|| format!("https://{}", hub.host), str::to_owned);
    let expiry = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::CannotRun("this computer's clock is before 1970".to_owned()))?
        .as_secs()
        + SIGNATURE_LIFETIME;
    let token = Secret::new(hub.signature(expiry));
    let api = given
        .api(&url)?
        .secret_header("authorization", &token)?;
    let mut twins = query(&api, "SELECT * FROM devices").await?;
    twins.extend(query(&api, "SELECT * FROM devices.modules").await?);
    Ok(twins)
}

/// Every twin the query answers, page by page.
async fn query(api: &crate::convert::api::Api, sql: &str) -> Result<Vec<Value>, Error> {
    let path = format!("devices/query?api-version={API_VERSION}");
    let body = json!({ "query": sql });
    let mut twins = Vec::new();
    let mut continuation: Option<String> = None;
    loop {
        let headers: Vec<(&'static str, &str)> = continuation
            .as_deref()
            .map(|token| (CONTINUATION, token))
            .into_iter()
            .collect();
        let (page, answered) = api.post_paged(&path, &body, &headers).await?;
        let Value::Array(page) = page else {
            return Err(Error::CannotRun(format!(
                "the hub answered \"{sql}\" with what is not an array of twins"
            )));
        };
        twins.extend(page);
        continuation = answered
            .get(CONTINUATION)
            .and_then(|value| value.to_str().ok())
            .filter(|token| !token.is_empty())
            .map(str::to_owned);
        if continuation.is_none() {
            return Ok(twins);
        }
    }
}

/// A hub's connection string, as its shared access policy gives it.
struct Hub {
    host: String,
    key_name: String,
    key: Vec<u8>,
}

impl Hub {
    /// Reads `HostName=...;SharedAccessKeyName=...;SharedAccessKey=...`. Its errors never
    /// quote it.
    fn parse(secret: &Secret) -> Result<Self, Error> {
        let what = CONNECTION_STRING.what;
        let mut parts: BTreeMap<&str, &str> = BTreeMap::new();
        for part in secret.expose().trim().split(';').filter(|part| !part.is_empty()) {
            let (name, value) = part.split_once('=').ok_or_else(|| {
                Error::CannotRun(format!("the {what} is not name=value parts with ; between"))
            })?;
            parts.insert(name.trim(), value.trim());
        }
        if parts.contains_key("DeviceId") {
            return Err(Error::CannotRun(format!(
                "the {what} is a device's: give the hub's, of a shared access policy that can \
                 read the registry"
            )));
        }
        let part = |name: &str| {
            parts
                .get(name)
                .filter(|value| !value.is_empty())
                .map(|value| (*value).to_owned())
                .ok_or_else(|| Error::CannotRun(format!("the {what} has no {name}")))
        };
        let host = part("HostName")?;
        let key_name = part("SharedAccessKeyName")?;
        let key = STANDARD.decode(part("SharedAccessKey")?).map_err(|_| {
            Error::CannotRun(format!("the {what}'s SharedAccessKey is not base64"))
        })?;
        Ok(Self {
            host,
            key_name,
            key,
        })
    }

    /// The shared access signature for the hub that is good until `expiry`, in Unix
    /// seconds: the hub's name and the expiry, signed with the key by HMAC-SHA256.
    fn signature(&self, expiry: u64) -> String {
        let resource = utf8_percent_encode(&self.host.to_ascii_lowercase(), COMPONENT).to_string();
        let mut mac =
            Hmac::<Sha256>::new_from_slice(&self.key).expect("HMAC takes a key of any length");
        mac.update(format!("{resource}\n{expiry}").as_bytes());
        let signature = STANDARD.encode(mac.finalize().into_bytes());
        format!(
            "SharedAccessSignature sr={resource}&sig={}&se={expiry}&skn={}",
            utf8_percent_encode(&signature, COMPONENT),
            utf8_percent_encode(&self.key_name, COMPONENT)
        )
    }
}

#[cfg(test)]
mod tests;
