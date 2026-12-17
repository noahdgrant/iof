//! Golioth: a project's device settings, from Golioth's management API (IOF-378, IOF-384).
//! Only boolean settings are flags (IOF-379). A setting's project value is the setting for
//! all devices, a blueprint's value a group's, on a device field `blueprint`, and a device's
//! value its own (IOF-381, IOF-382), which is Golioth's order of precedence.
//! docs/migrate-from-golioth.md says how to run it.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use clap::{Arg, Command};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::Error;
use crate::convert::api::Api;
use crate::convert::model::{
    Condition, Device as FieldValues, DeviceState, Flag, Holdings, Kind, Note, Rule, Selects,
    Serve, Test,
};
use crate::convert::source::Credential;
use crate::convert::{Given, Reading, Source};

pub(super) static SOURCE: &dyn Source = &Golioth;

const KEY: Credential = Credential {
    option: "api-key-file",
    variable: "GOLIOTH_API_KEY",
    what: "Golioth project API key",
};

/// The device field a blueprint's group conditions on.
const FIELD: &str = "blueprint";

/// The field's value for a device with no blueprint.
const NO_BLUEPRINT: &str = "none";

/// The data type of a setting that is a flag.
const BOOLEAN: &str = "boolean";

/// The most rows Golioth answers in a page.
const PER_PAGE: u32 = 100;

struct Golioth;

impl Source for Golioth {
    fn name(&self) -> &'static str {
        "golioth"
    }

    fn command(&self) -> Command {
        Command::new("golioth")
            .about("Convert a Golioth project's device settings")
            .after_help(
                "Example:\n  iof convert golioth acme-sensors > fleet.json\n\n\
                 It reads the project's settings, blueprints and devices with a project API \
                 key. docs/migrate-from-golioth.md in IoF's repository says what it reads.",
            )
            .arg(
                Arg::new("project")
                    .value_name("PROJECT")
                    .required(true)
                    .help("The project's ID, as the console shows it"),
            )
            .arg(
                Arg::new("url")
                    .long("url")
                    .value_name("URL")
                    .default_value("https://api.golioth.io")
                    .help("Golioth's management API"),
            )
            .arg(KEY.arg())
    }

    fn read<'a>(&'a self, given: &'a Given) -> Reading<'a> {
        Box::pin(async move {
            let project = given
                .text("project")
                .map(str::trim)
                .filter(|project| !project.is_empty())
                .ok_or_else(|| Error::CannotRun("name the project by its ID".to_owned()))?;
            let key = given.credential(&KEY)?;
            let url = given.text("url").expect("the URL has a default");
            let api = given.api(url)?.secret_header("x-api-key", &key)?;
            Ok(Project::fetch(&api, project).await?.holdings())
        })
    }
}

/// What the converter reads of a project.
struct Project {
    blueprints: Vec<Blueprint>,
    devices: Vec<Device>,
    /// Every setting at every level, by key and then ID.
    settings: Vec<Setting>,
}

#[derive(Deserialize)]
struct Blueprint {
    id: String,
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Device {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    blueprint_id: Option<String>,
    #[serde(default)]
    metadata: Option<Metadata>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Metadata {
    #[serde(default)]
    last_settings_status: Option<SettingsStatus>,
}

/// What the device last said of its settings.
#[derive(Deserialize)]
struct SettingsStatus {
    #[serde(default)]
    status: String,
    #[serde(default)]
    errors: Vec<SettingError>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SettingError {
    #[serde(default)]
    key: String,
    /// 0 is a sync that succeeded.
    #[serde(default)]
    code: i64,
    #[serde(default)]
    code_description: String,
}

/// A setting's value at one level: the project's, a blueprint's or a device's.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Setting {
    id: String,
    key: String,
    #[serde(default)]
    data_type: String,
    #[serde(default)]
    value: Value,
    #[serde(default)]
    blueprint_id: Option<String>,
    #[serde(default)]
    device_id: Option<String>,
}

/// A row with an ID, so a page Golioth answers twice is counted once.
trait Row: DeserializeOwned {
    fn id(&self) -> &str;
}

impl Row for Blueprint {
    fn id(&self) -> &str {
        &self.id
    }
}

impl Row for Device {
    fn id(&self) -> &str {
        &self.id
    }
}

impl Row for Setting {
    fn id(&self) -> &str {
        &self.id
    }
}

#[derive(Deserialize)]
struct Page<T> {
    #[serde(default = "Vec::new")]
    list: Vec<T>,
    #[serde(default)]
    total: Option<u64>,
}

/// An ID Golioth leaves empty or out, as none.
fn set(id: &Option<String>) -> Option<&str> {
    id.as_deref().filter(|id| !id.is_empty())
}

impl Project {
    async fn fetch(api: &Api, project: &str) -> Result<Self, Error> {
        let base = format!("v1/projects/{}", encode(project));
        let blueprints: Vec<Blueprint> = paged(api, &format!("{base}/blueprints")).await?;
        let devices: Vec<Device> = paged(api, &format!("{base}/devices")).await?;
        // Without a filter Golioth may answer the project's values alone, so each
        // blueprint's and each device's are asked for too, and each is kept once.
        let path = format!("{base}/settings");
        let mut settings: BTreeMap<String, Setting> = BTreeMap::new();
        let mut keep = |rows: Vec<Setting>| {
            for row in rows {
                settings.entry(row.id.clone()).or_insert(row);
            }
        };
        keep(list(api, &path).await?);
        for blueprint in &blueprints {
            let filtered = format!("{path}?blueprintId={}", encode(&blueprint.id));
            keep(list(api, &filtered).await?);
        }
        for device in &devices {
            let filtered = format!("{path}?deviceId={}", encode(&device.id));
            keep(list(api, &filtered).await?);
        }
        let mut settings: Vec<Setting> = settings.into_values().collect();
        settings.sort_by(|a, b| (&a.key, &a.id).cmp(&(&b.key, &b.id)));
        Ok(Self {
            blueprints,
            devices,
            settings,
        })
    }

    /// What the project holds, by Golioth's precedence: a device's value, then its
    /// blueprint's, then the project's.
    fn holdings(&self) -> Holdings {
        let labels = labels(&self.blueprints);
        let label = |id: &str| labels.get(id).cloned().unwrap_or_else(|| id.to_owned());
        let names: HashMap<&str, &str> = self
            .devices
            .iter()
            .map(|device| (device.id.as_str(), name(device)))
            .collect();
        let mut gaps = Vec::new();
        let mut warnings = Vec::new();

        let mut keys: BTreeMap<&str, Vec<&Setting>> = BTreeMap::new();
        for setting in &self.settings {
            keys.entry(&setting.key).or_default().push(setting);
        }
        let mut flags = Vec::new();
        let mut grouped = false;
        let mut unlisted = BTreeSet::new();
        for (key, settings) in &keys {
            let other = settings
                .iter()
                .map(|setting| setting.data_type.as_str())
                .find(|data_type| *data_type != BOOLEAN);
            if let Some(data_type) = other {
                flags.push(Flag {
                    name: (*key).to_owned(),
                    description: None,
                    kind: Kind::Other(kind(data_type)),
                    rules: Vec::new(),
                    default: None,
                    devices: Vec::new(),
                });
                continue;
            }
            let mut flag = Flag {
                name: (*key).to_owned(),
                description: None,
                kind: Kind::OnOff,
                rules: Vec::new(),
                default: None,
                devices: Vec::new(),
            };
            for setting in settings {
                let on = setting.value.as_bool();
                let value = &setting.value;
                if let Some(device) = set(&setting.device_id) {
                    let id = match names.get(device) {
                        Some(name) => (*name).to_owned(),
                        None => {
                            unlisted.insert(device.to_owned());
                            device.to_owned()
                        }
                    };
                    if on.is_none() {
                        gaps.push(Note {
                            flag: Some((*key).to_owned()),
                            detail: format!(
                                "the device \"{id}\"'s value {value} is not a boolean, so the \
                                 device is written off"
                            ),
                        });
                    }
                    flag.devices.push(DeviceState {
                        id,
                        on: on.unwrap_or(false),
                    });
                } else if let Some(blueprint) = set(&setting.blueprint_id) {
                    let label = label(blueprint);
                    if on.is_none() {
                        gaps.push(Note {
                            flag: Some((*key).to_owned()),
                            detail: format!(
                                "the blueprint \"{label}\"'s value {value} is not a boolean, so \
                                 its devices are written off"
                            ),
                        });
                    }
                    grouped = true;
                    flag.rules.push(Rule {
                        name: format!("blueprint \"{label}\""),
                        selects: Selects::Conditions {
                            any: false,
                            conditions: vec![Condition {
                                field: FIELD.to_owned(),
                                test: Test::Equals(label),
                            }],
                        },
                        serves: if on == Some(true) {
                            Serve::On
                        } else {
                            Serve::Off
                        },
                    });
                } else {
                    match on {
                        Some(on) => flag.default = Some(if on { Serve::On } else { Serve::Off }),
                        None => gaps.push(Note {
                            flag: Some((*key).to_owned()),
                            detail: format!(
                                "the project's value {value} is not a boolean, so the setting \
                                 for all devices is left out"
                            ),
                        }),
                    }
                }
            }
            flag.rules.sort_by(|a, b| a.name.cmp(&b.name));
            flags.push(flag);
        }
        for device in unlisted {
            warnings.push(Note {
                flag: None,
                detail: format!(
                    "the project's devices do not include \"{device}\", which has a setting of \
                     its own, so it is written by its Golioth ID"
                ),
            });
        }
        let converted: BTreeSet<&str> = flags
            .iter()
            .filter(|flag| flag.kind == Kind::OnOff)
            .map(|flag| flag.name.as_str())
            .collect();
        for device in &self.devices {
            warnings.extend(sync(device, &converted));
        }
        // A blueprint's group needs every device's blueprint, a device with none included,
        // so each device resolves as it did in Golioth.
        let devices = if grouped {
            self.devices
                .iter()
                .map(|device| FieldValues {
                    id: name(device).to_owned(),
                    fields: BTreeMap::from([(
                        FIELD.to_owned(),
                        set(&device.blueprint_id)
                            .map_or_else(|| NO_BLUEPRINT.to_owned(), label),
                    )]),
                })
                .collect()
        } else {
            Vec::new()
        };
        Holdings {
            flags,
            gaps,
            warnings,
            devices,
        }
    }
}

/// The device's name, which firmware usually authenticates with, or its ID when it has none.
fn name(device: &Device) -> &str {
    if device.name.is_empty() {
        &device.id
    } else {
        &device.name
    }
}

/// What a device last said of its settings that means it may run other values today.
fn sync(device: &Device, converted: &BTreeSet<&str>) -> Vec<Note> {
    let Some(status) = device
        .metadata
        .as_ref()
        .and_then(|metadata| metadata.last_settings_status.as_ref())
    else {
        return Vec::new();
    };
    let name = name(device);
    let mut notes = Vec::new();
    if status.status == "out-of-sync" {
        notes.push(Note {
            flag: None,
            detail: format!(
                "the device \"{name}\" was out of sync with its settings when it last \
                 reported, so it may run other values today"
            ),
        });
    }
    for error in &status.errors {
        if error.code != 0 && converted.contains(error.key.as_str()) {
            let what = if error.code_description.is_empty() {
                format!("code {}", error.code)
            } else {
                format!("code {}, {}", error.code, error.code_description)
            };
            notes.push(Note {
                flag: Some(error.key.clone()),
                detail: format!(
                    "the device \"{name}\" reported an error for this setting ({what}), so it \
                     may run another value today"
                ),
            });
        }
    }
    notes
}

/// What a setting's values are, for the report.
fn kind(data_type: &str) -> String {
    match data_type {
        "integer" => "its values are integers".to_owned(),
        "float" => "its values are numbers".to_owned(),
        "string" => "its values are strings".to_owned(),
        other => format!("its values are of the type \"{other}\""),
    }
}

/// Each blueprint's value of the field by its ID: its name, or its ID where the name is
/// empty, `none`, or another blueprint's too.
fn labels(blueprints: &[Blueprint]) -> HashMap<String, String> {
    let mut count: HashMap<&str, usize> = HashMap::new();
    for blueprint in blueprints {
        *count.entry(blueprint.name.as_str()).or_default() += 1;
    }
    blueprints
        .iter()
        .map(|blueprint| {
            let name = blueprint.name.as_str();
            let ambiguous = name.is_empty() || name == NO_BLUEPRINT || count[name] > 1;
            let label = if ambiguous { &blueprint.id } else { &blueprint.name };
            (blueprint.id.clone(), label.clone())
        })
        .collect()
}

/// The rows of a list that is not paged.
async fn list<T: Row>(api: &Api, path: &str) -> Result<Vec<T>, Error> {
    Ok(parse::<Page<T>>(path, api.get(path).await?)?.list)
}

/// Every row of a list Golioth pages, each once. It stops at the total Golioth gives, or
/// at a page with no row, and refuses a list whose pages never end.
async fn paged<T: Row>(api: &Api, path: &str) -> Result<Vec<T>, Error> {
    let mut rows: Vec<T> = Vec::new();
    let mut seen = BTreeSet::new();
    let mut idle = 0;
    for page in 0.. {
        let at = format!("{path}?page={page}&perPage={PER_PAGE}");
        let answer: Page<T> = parse(&at, api.get(&at).await?)?;
        if answer.list.is_empty() {
            break;
        }
        let before = rows.len();
        for row in answer.list {
            if seen.insert(row.id().to_owned()) {
                rows.push(row);
            }
        }
        if answer.total.is_some_and(|total| rows.len() as u64 >= total) {
            break;
        }
        // A first page asked for twice, as an API counting from 1 may answer, adds nothing
        // once; twice in a row, the pages do not end.
        idle = if rows.len() == before { idle + 1 } else { 0 };
        if idle > 1 {
            return Err(Error::CannotRun(format!(
                "Golioth's API answered the same rows again for {path}"
            )));
        }
    }
    Ok(rows)
}

fn parse<T: DeserializeOwned>(path: &str, value: Value) -> Result<T, Error> {
    serde_json::from_value(value).map_err(|error| {
        Error::CannotRun(format!(
            "Golioth's API answered {path} in a shape IoF does not know: {error}"
        ))
    })
}

/// `text` as a path segment or a query value: each byte but a letter, a digit and `-._~`
/// encoded.
fn encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests;
