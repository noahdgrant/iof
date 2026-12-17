//! AWS IoT Device Shadow: each thing's flags, kept as booleans in a classic or named
//! shadow, read from AWS IoT's API or from the files the AWS CLI writes (IOF-378 to
//! IOF-384). Each thing's flags become its own device settings (IOF-381).
//! docs/migrate-from-aws-iot-shadow.md is its guide.

mod sigv4;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::SystemTime;

use clap::{Arg, ArgAction, Command};
use futures_util::{StreamExt, stream};
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::Error;
use crate::convert::api::Api;
use crate::convert::model::{Device, DeviceState, Flag, Holdings, Kind, Note};
use crate::convert::{Credential, Given, Reading, Source};
use sigv4::{Keys, Scope};

pub(super) static SOURCE: &dyn Source = &AwsIotShadow;

struct AwsIotShadow;

const ACCESS_KEY_ID: Credential = Credential {
    option: "access-key-id-file",
    variable: "AWS_ACCESS_KEY_ID",
    what: "AWS access key ID",
};

const SECRET_ACCESS_KEY: Credential = Credential {
    option: "secret-access-key-file",
    variable: "AWS_SECRET_ACCESS_KEY",
    what: "AWS secret access key",
};

const SESSION_TOKEN: Credential = Credential {
    option: "session-token-file",
    variable: "AWS_SESSION_TOKEN",
    what: "AWS session token",
};

/// The most things ListThings answers in one page.
const PAGE: u32 = 250;

/// How many shadows are read at once.
const AT_ONCE: usize = 8;

impl Source for AwsIotShadow {
    fn name(&self) -> &'static str {
        "aws-iot-shadow"
    }

    fn command(&self) -> Command {
        Command::new("aws-iot-shadow")
            .about("Convert the flags kept in each AWS IoT thing's shadow into its own settings")
            .after_help(
                "Example:\n  iof convert aws-iot-shadow --region eu-west-1 --shadow flags > fleet.json\n  \
                 iof convert aws-iot-shadow --things things.json --shadows shadows --path features\n\n\
                 Without --things, it reads AWS IoT's API with the credentials in \
                 AWS_ACCESS_KEY_ID, AWS_SECRET_ACCESS_KEY and AWS_SESSION_TOKEN, or in the files \
                 their options name. docs/migrate-from-aws-iot-shadow.md in IoF's repository is \
                 its guide.",
            )
            .arg(
                Arg::new("shadow")
                    .long("shadow")
                    .value_name("NAME")
                    .help("The named shadow that holds the flags. Without it, the classic shadow"),
            )
            .arg(Arg::new("path").long("path").value_name("PATH").help(
                "The keys, joined by dots, under the shadow's desired and reported state that \
                 hold the flags, such as features. Without it, the state itself",
            ))
            .arg(
                Arg::new("attribute")
                    .long("attribute")
                    .value_name("NAME")
                    .action(ArgAction::Append)
                    .help(
                        "Give each device the thing's attribute NAME as the value of a field of \
                         the same name. May be given more than once",
                    ),
            )
            .arg(
                Arg::new("things")
                    .long("things")
                    .value_name("FILE")
                    .requires("shadows")
                    .help(
                        "Read the things from this file, as `aws iot list-things` writes it, \
                         and not from the API",
                    ),
            )
            .arg(
                Arg::new("shadows")
                    .long("shadows")
                    .value_name("DIR")
                    .requires("things")
                    .help(
                        "The folder of each thing's shadow, as `aws iot-data get-thing-shadow` \
                         writes it, in THING.json",
                    ),
            )
            .arg(
                Arg::new("region")
                    .long("region")
                    .value_name("REGION")
                    .env("AWS_REGION")
                    .help("The AWS region of the things"),
            )
            .arg(
                Arg::new("thing-type")
                    .long("thing-type")
                    .value_name("TYPE")
                    .conflicts_with("things")
                    .help("Read only the things of this thing type"),
            )
            .arg(
                Arg::new("url")
                    .long("url")
                    .value_name("URL")
                    .conflicts_with("things")
                    .help("AWS IoT's API. Without it, https://iot.REGION.amazonaws.com"),
            )
            .arg(
                Arg::new("data-url")
                    .long("data-url")
                    .value_name("URL")
                    .conflicts_with("things")
                    .help(
                        "AWS IoT's data endpoint, which holds the shadows. Without it, the \
                         account's iot:Data-ATS endpoint, which the API gives",
                    ),
            )
            .arg(ACCESS_KEY_ID.arg().conflicts_with("things"))
            .arg(SECRET_ACCESS_KEY.arg().conflicts_with("things"))
            .arg(SESSION_TOKEN.arg().conflicts_with("things"))
    }

    fn read<'a>(&'a self, given: &'a Given) -> Reading<'a> {
        Box::pin(async move {
            let wanted = Wanted::of(given);
            let things = if given.text("things").is_some() {
                from_files(given)?
            } else {
                from_api(given, &wanted).await?
            };
            Ok(wanted.holdings(&things))
        })
    }
}

/// What the operator asked for.
struct Wanted {
    shadow: Option<String>,
    path: Vec<String>,
    attributes: Vec<String>,
}

impl Wanted {
    fn of(given: &Given) -> Self {
        Self {
            shadow: given.text("shadow").map(str::to_owned),
            path: given
                .text("path")
                .map(|path| {
                    path.split('.')
                        .filter(|key| !key.is_empty())
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
            attributes: given
                .matches
                .get_many::<String>("attribute")
                .map(|names| names.cloned().collect())
                .unwrap_or_default(),
        }
    }

    /// The shadow, for the report.
    fn shadow(&self) -> String {
        match &self.shadow {
            Some(name) => format!("shadow named \"{name}\""),
            None => "classic shadow".to_owned(),
        }
    }

    /// Where in a state the flags are, for the report.
    fn place(&self, state: &str) -> String {
        std::iter::once(state)
            .chain(self.path.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(".")
    }

    /// The flags a thing desires and reports, or `None`, with a gap or a warning, when its
    /// shadow holds none at the path.
    fn sides<'s>(
        &self,
        id: &str,
        shadow: &'s Value,
        holdings: &mut Holdings,
    ) -> Option<(&'s Flags, &'s Flags)> {
        static EMPTY: std::sync::LazyLock<Flags> = std::sync::LazyLock::new(Map::new);
        let mut sides = [None, None];
        for (at, side) in ["desired", "reported"].into_iter().enumerate() {
            let mut held = shadow.get("state").and_then(|state| state.get(side));
            for key in &self.path {
                held = held.and_then(|value| value.get(key));
            }
            match held {
                None | Some(Value::Null) => {}
                Some(Value::Object(flags)) => sides[at] = Some(flags),
                Some(other) => {
                    holdings.gaps.push(Note {
                        flag: None,
                        detail: format!(
                            "the thing \"{id}\" has {other} at {}, which is not an object of \
                             flags, so it has no settings of its own",
                            self.place(side)
                        ),
                    });
                    return None;
                }
            }
        }
        if sides == [None, None] {
            holdings.warnings.push(Note {
                flag: None,
                detail: format!(
                    "the thing \"{id}\" has no flags at {} or {}",
                    self.place("desired"),
                    self.place("reported")
                ),
            });
            return None;
        }
        let [desired, reported] = sides.map(|side| side.unwrap_or(&EMPTY));
        Some((desired, reported))
    }

    /// What the things hold, in the shape every source answers with.
    fn holdings(&self, things: &[Thing]) -> Holdings {
        let mut holdings = Holdings::default();
        let mut flags: BTreeMap<String, Vec<DeviceState>> = BTreeMap::new();
        let mut found: BTreeSet<&str> = BTreeSet::new();
        for thing in things {
            let id = &thing.name;
            let fields: BTreeMap<String, String> = self
                .attributes
                .iter()
                .filter_map(|name| {
                    let value = thing.attributes.get(name)?;
                    found.insert(name);
                    Some((name.clone(), value.clone()))
                })
                .collect();
            if !fields.is_empty() {
                holdings.devices.push(Device {
                    id: id.clone(),
                    fields,
                });
            }
            let Some(shadow) = &thing.shadow else {
                holdings.gaps.push(Note {
                    flag: None,
                    detail: format!(
                        "the thing \"{id}\" has no {}, so it has no settings of its own",
                        self.shadow()
                    ),
                });
                continue;
            };
            let Some((desired, reported)) = self.sides(id, shadow, &mut holdings) else {
                continue;
            };
            let names: BTreeSet<&String> = desired
                .keys()
                .filter(|name| present(desired, name).is_some())
                .chain(reported.keys().filter(|name| present(reported, name).is_some()))
                .collect();
            for name in names {
                let states = flags.entry(name.clone()).or_default();
                let wants = present(desired, name);
                let has = present(reported, name);
                let Some(on) = wants.or(has).and_then(Value::as_bool) else {
                    let value = wants.or(has).expect("one side holds it");
                    let side = if wants.is_some() { "desired" } else { "reported" };
                    holdings.gaps.push(Note {
                        flag: Some(name.clone()),
                        detail: format!(
                            "the thing \"{id}\" has {value} as its {side} state, which is not \
                             true or false, so its setting is left out"
                        ),
                    });
                    continue;
                };
                states.push(DeviceState {
                    id: id.clone(),
                    on,
                });
                if wants.is_some() && wants != has {
                    let reports = match has {
                        Some(value) => format!("reports {value}"),
                        None => "reports nothing".to_owned(),
                    };
                    holdings.warnings.push(Note {
                        flag: Some(name.clone()),
                        detail: format!(
                            "the thing \"{id}\" {reports} but desires {on}, which it has not \
                             applied yet: the file gives it {}",
                            if on { "on" } else { "off" }
                        ),
                    });
                }
            }
        }
        for name in &self.attributes {
            if !found.contains(name.as_str()) {
                holdings.warnings.push(Note {
                    flag: None,
                    detail: format!("no thing has the attribute \"{name}\""),
                });
            }
        }
        holdings.flags = flags
            .into_iter()
            .map(|(name, devices)| Flag {
                kind: if name.trim().is_empty() {
                    Kind::Other("its name is empty".to_owned())
                } else {
                    Kind::OnOff
                },
                name,
                description: None,
                rules: Vec::new(),
                default: None,
                devices,
            })
            .collect();
        holdings
    }
}

/// A side of a state at the path: each flag's value by its name.
type Flags = Map<String, Value>;

/// The value of `name` in a side of a state. A null is none: it is how a shadow deletes one.
fn present<'a>(side: &'a Map<String, Value>, name: &str) -> Option<&'a Value> {
    side.get(name).filter(|value| !value.is_null())
}

/// A thing, its attributes and its shadow, if it has the one asked for.
struct Thing {
    name: String,
    attributes: BTreeMap<String, String>,
    shadow: Option<Value>,
}

/// A page of ListThings, which `aws iot list-things` also writes.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Things {
    things: Vec<Listed>,
    #[serde(default)]
    next_token: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    thing_name: String,
    #[serde(default)]
    attributes: BTreeMap<String, String>,
}

fn things(what: &str, value: Value) -> Result<Things, Error> {
    serde_json::from_value(value).map_err(|error| {
        Error::CannotRun(format!("{what} is not a list of things as AWS IoT gives it: {error}"))
    })
}

/// The things of `--things`, each with its shadow from `--shadows`, if there.
fn from_files(given: &Given) -> Result<Vec<Thing>, Error> {
    let text = given.read_file("things")?;
    let value = serde_json::from_str(&text)
        .map_err(|error| Error::CannotRun(format!("the things file is not JSON: {error}")))?;
    let listed = things("the things file", value)?;
    if listed.next_token.is_some() {
        return Err(Error::CannotRun(
            "the things file has a nextToken, so it holds only the first page: write it with \
             `aws iot list-things` and no --max-items"
                .to_owned(),
        ));
    }
    let folder = given.path("shadows").expect("--things requires --shadows");
    listed
        .things
        .into_iter()
        .map(|listed| {
            let shadow = shadow_file(&folder, &listed.thing_name)?;
            Ok(Thing {
                name: listed.thing_name,
                attributes: listed.attributes,
                shadow,
            })
        })
        .collect()
}

/// The shadow in `folder/THING.json`, or `None` when there is no such file.
fn shadow_file(folder: &Path, thing: &str) -> Result<Option<Value>, Error> {
    let path = folder.join(format!("{thing}.json"));
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(Error::CannotRun(format!(
                "cannot read {}: {error}",
                path.display()
            )));
        }
    };
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|error| Error::CannotRun(format!("{} is not JSON: {error}", path.display())))
}

/// The things AWS IoT's API lists, each with its shadow.
async fn from_api(given: &Given, wanted: &Wanted) -> Result<Vec<Thing>, Error> {
    let region = given.text("region").ok_or_else(|| {
        Error::CannotRun("give the things' AWS region with --region or AWS_REGION".to_owned())
    })?;
    let session_token = if given.path(SESSION_TOKEN.option).is_some() {
        Some(given.credential(&SESSION_TOKEN)?)
    } else {
        given.credential(&SESSION_TOKEN).ok()
    };
    let keys = Keys {
        access_key_id: given.credential(&ACCESS_KEY_ID)?,
        secret_access_key: given.credential(&SECRET_ACCESS_KEY)?,
        session_token,
    };
    let keys = std::rc::Rc::new(keys);
    let url = given
        .text("url")
        .map_or_else(|| format!("https://iot.{region}.amazonaws.com"), str::to_owned);
    let control = signed(given.api(&url)?, &keys, region, "iot");
    let data_url = match given.text("data-url") {
        Some(url) => url.to_owned(),
        None => data_endpoint(&control.get("endpoint?endpointType=iot%3AData-ATS").await?)?,
    };
    let data = signed(given.api(&data_url)?, &keys, region, "iotdata");

    let mut listed = Vec::new();
    let mut next: Option<String> = None;
    loop {
        let mut path = format!("things?maxResults={PAGE}");
        if let Some(thing_type) = given.text("thing-type") {
            path.push_str(&format!("&thingTypeName={}", sigv4::encode(thing_type)));
        }
        if let Some(token) = &next {
            path.push_str(&format!("&nextToken={}", sigv4::encode(token)));
        }
        let page = things(&format!("{url}'s answer"), control.get(&path).await?)?;
        listed.extend(page.things);
        next = page.next_token.filter(|token| !token.is_empty());
        if next.is_none() {
            break;
        }
    }

    let query = wanted
        .shadow
        .as_ref()
        .map(|name| format!("?name={}", sigv4::encode(name)))
        .unwrap_or_default();
    let data = &data;
    let query = &query;
    stream::iter(listed)
        .map(|listed| async move {
            let path = format!("things/{}/shadow{query}", sigv4::encode(&listed.thing_name));
            Ok(Thing {
                shadow: data.find(&path).await?,
                name: listed.thing_name,
                attributes: listed.attributes,
            })
        })
        .buffered(AT_ONCE)
        .collect::<Vec<Result<Thing, Error>>>()
        .await
        .into_iter()
        .collect()
}

/// `api`, signing each call for `service` in `region`.
fn signed(api: Api, keys: &std::rc::Rc<Keys>, region: &str, service: &'static str) -> Api {
    let keys = keys.clone();
    let region = region.to_owned();
    api.signer(Box::new(move |request| {
        let scope = Scope {
            region: &region,
            service,
        };
        sigv4::sign(request, &keys, &scope, SystemTime::now())
    }))
}

/// The data endpoint's URL, from DescribeEndpoint's answer.
fn data_endpoint(answer: &Value) -> Result<String, Error> {
    answer
        .get("endpointAddress")
        .and_then(Value::as_str)
        .filter(|address| !address.is_empty())
        .map(|address| format!("https://{address}"))
        .ok_or_else(|| {
            Error::CannotRun(
                "AWS IoT gave no data endpoint: give it with --data-url".to_owned(),
            )
        })
}

#[cfg(test)]
mod tests;
