//! Particle: a product's environment variables and its devices' own, from Particle's API
//! (IOF-378, IOF-384). A variable whose every value is `true` or `false`, the strings
//! `System.getEnv` reads as a boolean, is a flag (IOF-379): the product's value, its own or
//! inherited from the organization or Sandbox, is the setting for all devices, and a
//! device's own value is that device's (IOF-381). What was last rolled out is read, since
//! that is what devices were sent. docs/migrate-from-particle.md says how to run it.

use std::collections::{BTreeMap, BTreeSet};

use clap::{Arg, Command};
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::Error;
use crate::convert::api::Api;
use crate::convert::model::{DeviceState, Flag, Holdings, Kind, Note, Serve};
use crate::convert::source::{Credential, Secret};
use crate::convert::{Given, Reading, Source};

pub(super) static SOURCE: &dyn Source = &Particle;

const TOKEN: Credential = Credential {
    option: "token-file",
    variable: "PARTICLE_ACCESS_TOKEN",
    what: "Particle access token",
};

/// The devices asked for in each page of the product's devices.
const PER_PAGE: u32 = 100;

/// The layer Particle names for the defaults built into the firmware.
const FIRMWARE: &str = "Firmware";

struct Particle;

impl Source for Particle {
    fn name(&self) -> &'static str {
        "particle"
    }

    fn command(&self) -> Command {
        Command::new("particle")
            .about("Convert a Particle product's environment variables and its devices'")
            .after_help(
                "Example:\n  iof convert particle acme-sensors > fleet.json\n\n\
                 docs/migrate-from-particle.md in IoF's repository says what it reads.",
            )
            .arg(
                Arg::new("product")
                    .value_name("PRODUCT")
                    .required(true)
                    .help("The product, by its ID or its slug"),
            )
            .arg(
                Arg::new("url")
                    .long("url")
                    .value_name("URL")
                    .default_value("https://api.particle.io")
                    .help("Particle's API"),
            )
            .arg(TOKEN.arg())
    }

    fn read<'a>(&'a self, given: &'a Given) -> Reading<'a> {
        Box::pin(async move {
            let product = product(given.text("product").expect("the product is required"))?;
            let token = given.credential(&TOKEN)?;
            let url = given.text("url").expect("the URL has a default");
            let api = given
                .api(url)?
                .secret_header("authorization", &bearer(token.expose()))?;
            Ok(Fetched::fetch(&api, &product).await?.holdings())
        })
    }
}

/// The access token as Particle's header takes it.
fn bearer(token: &str) -> Secret {
    Secret::new(format!("Bearer {token}"))
}

/// The product as given, if it can be an ID or a slug, so it is safe in a URL's path.
fn product(text: &str) -> Result<String, Error> {
    let trimmed = text.trim();
    if !trimmed.is_empty() && trimmed.bytes().all(is_name_byte) {
        Ok(trimmed.to_owned())
    } else {
        Err(Error::CannotRun(format!(
            "\"{text}\" is not a Particle product's ID or slug"
        )))
    }
}

fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'
}

/// The environment of the product or of one device, as Particle's API answers it.
#[derive(Deserialize, Default)]
struct Environment {
    /// What was last rolled out, which is what devices were sent; none before the first
    /// rollout.
    #[serde(default)]
    last_snapshot: Option<Layers>,
    /// What is set now, rolled out or not.
    #[serde(default)]
    latest: Option<Layers>,
    /// What the device last reported, for a device that has.
    #[serde(default)]
    on_device: Option<OnDevice>,
}

/// The variables of one scope: its own, and those it inherits from a wider one.
#[derive(Deserialize, Default)]
struct Layers {
    #[serde(default, deserialize_with = "or_empty")]
    own: BTreeMap<String, Own>,
    #[serde(default, deserialize_with = "or_empty")]
    inherited: BTreeMap<String, Inherited>,
}

#[derive(Deserialize)]
struct Own {
    value: String,
}

#[derive(Deserialize)]
struct Inherited {
    /// The layer it comes from: Organization, Sandbox, Product or Firmware.
    from: String,
    value: String,
}

#[derive(Deserialize)]
struct OnDevice {
    #[serde(default, deserialize_with = "or_empty")]
    rendered: BTreeMap<String, String>,
}

/// A map that may be null or missing, as empty.
fn or_empty<'de, D, T>(deserializer: D) -> Result<BTreeMap<String, T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(Option::deserialize(deserializer)?.unwrap_or_default())
}

impl Layers {
    /// The value devices of this scope get from the cloud: its own, else one it inherits
    /// from a wider scope. A default built into the firmware is not the cloud's.
    fn cloud(&self, name: &str) -> Option<&str> {
        self.own
            .get(name)
            .map(|own| own.value.as_str())
            .or_else(|| {
                self.inherited
                    .get(name)
                    .filter(|inherited| inherited.from != FIRMWARE)
                    .map(|inherited| inherited.value.as_str())
            })
    }

    fn own(&self, name: &str) -> Option<&str> {
        self.own.get(name).map(|own| own.value.as_str())
    }

    /// The firmware's default, when that is what it inherits.
    fn firmware(&self, name: &str) -> Option<&str> {
        self.inherited
            .get(name)
            .filter(|inherited| inherited.from == FIRMWARE)
            .map(|inherited| inherited.value.as_str())
    }

    fn names(&self) -> impl Iterator<Item = &String> {
        self.own.keys().chain(self.inherited.keys())
    }
}

#[derive(Deserialize)]
struct DeviceList {
    devices: Vec<ListedDevice>,
    meta: Meta,
}

#[derive(Deserialize)]
struct ListedDevice {
    id: String,
}

#[derive(Deserialize)]
struct Meta {
    total_pages: u32,
}

fn parse<T: for<'de> Deserialize<'de>>(what: &str, value: Value) -> Result<T, Error> {
    serde_json::from_value(value).map_err(|error| {
        Error::CannotRun(format!(
            "Particle's API answered {what} in a shape IoF does not know: {error}"
        ))
    })
}

/// The product's environment and each of its devices'.
struct Fetched {
    product: Environment,
    /// Each device's environment by its ID, in the order of the IDs.
    devices: Vec<(String, Environment)>,
}

impl Fetched {
    async fn fetch(api: &Api, product: &str) -> Result<Self, Error> {
        let answer = api
            .find(&format!("v1/products/{product}/env"))
            .await?
            .ok_or_else(|| {
                Error::CannotRun(format!(
                    "Particle has no product \"{product}\" that the token can read"
                ))
            })?;
        let environment = parse("the product's environment", answer)?;

        let mut ids = Vec::new();
        let mut page = 1;
        loop {
            let answer = api
                .get(&format!(
                    "v1/products/{product}/devices?page={page}&perPage={PER_PAGE}"
                ))
                .await?;
            let list: DeviceList = parse("the product's devices", answer)?;
            ids.extend(list.devices.into_iter().map(|device| device.id));
            if page >= list.meta.total_pages {
                break;
            }
            page += 1;
        }
        ids.sort();
        ids.dedup();

        let mut devices = Vec::new();
        for id in ids {
            if id.is_empty() || !id.bytes().all(is_name_byte) {
                return Err(Error::CannotRun(format!(
                    "Particle's API answered a device ID \"{id}\" that is not one"
                )));
            }
            // A device with no environment of its own may have none to answer.
            let environment = match api.find(&format!("v1/products/{product}/env/{id}")).await? {
                Some(answer) => parse(&format!("the device \"{id}\"'s environment"), answer)?,
                None => Environment::default(),
            };
            devices.push((id, environment));
        }
        Ok(Self {
            product: environment,
            devices,
        })
    }

    /// What the product's and its devices' variables hold, each variable by its name.
    fn holdings(&self) -> Holdings {
        let mut names = BTreeSet::new();
        let environments =
            std::iter::once(&self.product).chain(self.devices.iter().map(|(_, env)| env));
        for environment in environments {
            for layers in [&environment.last_snapshot, &environment.latest]
                .into_iter()
                .flatten()
            {
                names.extend(layers.names());
            }
        }
        let mut holdings = Holdings::default();
        for name in names {
            self.variable(name, &mut holdings);
        }
        holdings
    }

    /// Adds what the variable `name` holds to `holdings`.
    fn variable(&self, name: &str, holdings: &mut Holdings) {
        let product = rolled_out(&self.product);
        let for_all = product.cloud(name);

        // Every value the cloud sets, at each layer, whether a wider one hides it or not.
        let mut values: Vec<(String, &str)> = Vec::new();
        if let Some(value) = product.own(name) {
            values.push(("the product's".to_owned(), value));
        }
        if let Some(inherited) = product.inherited.get(name)
            && inherited.from != FIRMWARE
        {
            values.push((layer(&inherited.from), &inherited.value));
        }
        for (id, environment) in &self.devices {
            if let Some(value) = rolled_out(environment).own(name) {
                values.push((format!("the device \"{id}\"'s"), value));
            }
        }
        let others: Vec<String> = values
            .iter()
            .filter(|(_, value)| serve(value).is_none())
            .map(|(whose, value)| format!("{whose} value \"{value}\""))
            .collect();
        let is_flag = !values.is_empty() && others.is_empty();

        if !values.is_empty() {
            let kind = if others.is_empty() {
                Kind::OnOff
            } else {
                let verb = if others.len() == 1 { "is" } else { "are" };
                Kind::Other(format!(
                    "{} {verb} neither true nor false",
                    others.join(" and ")
                ))
            };
            let devices = if is_flag {
                self.devices
                    .iter()
                    .filter_map(|(id, environment)| {
                        rolled_out(environment).own(name).map(|value| DeviceState {
                            id: id.clone(),
                            on: value == "true",
                        })
                    })
                    .collect()
            } else {
                Vec::new()
            };
            holdings.flags.push(Flag {
                name: name.to_owned(),
                description: None,
                kind,
                rules: Vec::new(),
                default: if is_flag { for_all.and_then(serve) } else { None },
                devices,
            });
        }

        // A default built into the firmware reaches a device the cloud gives no value.
        if others.is_empty() && for_all.is_none() {
            let product_default = product.firmware(name);
            if let Some(value) = product_default {
                holdings.gaps.push(firmware(name, "the product's", value));
            }
            for (id, environment) in &self.devices {
                let layers = rolled_out(environment);
                if layers.own(name).is_some() {
                    continue;
                }
                if let Some(value) = layers.firmware(name)
                    && Some(value) != product_default
                {
                    holdings
                        .gaps
                        .push(firmware(name, &format!("the device \"{id}\"'s"), value));
                }
            }
        }

        // A change not rolled out yet, which the converter does not read.
        let mut changed = |whose: String, rolled: Option<&str>, now: Option<&str>| {
            let either_is_boolean = [rolled, now].into_iter().flatten().any(|v| serve(v).is_some());
            if rolled != now && either_is_boolean {
                holdings.warnings.push(Note {
                    flag: Some(name.to_owned()),
                    detail: format!(
                        "{whose} latest value is {} but its rolled-out value is {}: the \
                         rolled-out value is read, as that is what devices were sent",
                        shown(now),
                        shown(rolled)
                    ),
                });
            }
        };
        changed(
            "the product's".to_owned(),
            for_all,
            latest(&self.product).cloud(name),
        );
        for (id, environment) in &self.devices {
            changed(
                format!("the device \"{id}\"'s"),
                rolled_out(environment).own(name),
                latest(environment).own(name),
            );
        }

        // A device that reports another value than the rollout gives it.
        if is_flag {
            for (id, environment) in &self.devices {
                let Some(on_device) = &environment.on_device else {
                    continue;
                };
                let layers = rolled_out(environment);
                let given = layers
                    .own(name)
                    .or(for_all)
                    .or_else(|| layers.firmware(name));
                let reported = on_device.rendered.get(name).map(String::as_str);
                if reported != given {
                    holdings.warnings.push(Note {
                        flag: Some(name.to_owned()),
                        detail: format!(
                            "the device \"{id}\" last reported {} and the rollout gives it \
                             {}: Particle applies a new value when the device restarts",
                            shown(reported),
                            shown(given)
                        ),
                    });
                }
            }
        }
    }
}

/// No variables, for a scope with no snapshot or no latest.
static EMPTY: Layers = Layers {
    own: BTreeMap::new(),
    inherited: BTreeMap::new(),
};

/// What was last rolled out to the scope.
fn rolled_out(environment: &Environment) -> &Layers {
    environment.last_snapshot.as_ref().unwrap_or(&EMPTY)
}

/// What is set for the scope now.
fn latest(environment: &Environment) -> &Layers {
    environment.latest.as_ref().unwrap_or(&EMPTY)
}

/// What a value serves, if it is one `System.getEnv` reads as a boolean.
fn serve(value: &str) -> Option<Serve> {
    match value {
        "true" => Some(Serve::On),
        "false" => Some(Serve::Off),
        _ => None,
    }
}

/// The layer a value is inherited from, for the report.
fn layer(from: &str) -> String {
    match from {
        "Organization" => "the organization's".to_owned(),
        "Sandbox" => "the Sandbox's".to_owned(),
        "Product" => "the product's".to_owned(),
        other => format!("the {other} layer's"),
    }
}

fn shown(value: Option<&str>) -> String {
    value.map_or("none".to_owned(), |value| format!("\"{value}\""))
}

fn firmware(name: &str, whose: &str, value: &str) -> Note {
    Note {
        flag: Some(name.to_owned()),
        detail: format!(
            "{whose} firmware default \"{value}\" is left out: it is built into the firmware, \
             differs by firmware version and is no setting in the cloud, so the flag is off \
             in IoF until it is set"
        ),
    }
}

#[cfg(test)]
mod tests;
