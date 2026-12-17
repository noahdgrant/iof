//! balena: a fleet's environment variables and its devices', from balena's API (IOF-378,
//! IOF-384). Variables are text, so the operator names which are flags and which values
//! mean on and off. A fleet variable is the setting for all devices and a device's
//! variable is its own (IOF-381). docs/migrate-from-balena.md says how to run it.

use std::collections::BTreeMap;

use clap::{Arg, ArgAction, ArgGroup, Command};
use serde::Deserialize;
use serde_json::Value;

use crate::Error;
use crate::convert::api::Api;
use crate::convert::model::{DeviceState, Flag, Holdings, Note, Rule, Selects, Serve};
use crate::convert::source::{Credential, Secret};
use crate::convert::{Given, Reading, Source};

pub(super) static SOURCE: &dyn Source = &Balena;

const TOKEN: Credential = Credential {
    option: "token-file",
    variable: "BALENA_API_KEY",
    what: "balena API key",
};

/// The prefixes balena keeps for configuration variables, which set up the host OS and
/// the supervisor.
const CONFIGURATION: [&str; 2] = ["BALENA_", "RESIN_"];

struct Balena;

impl Source for Balena {
    fn name(&self) -> &'static str {
        "balena"
    }

    fn command(&self) -> Command {
        Command::new("balena")
            .about("Convert a balena fleet's environment variables and its devices'")
            .after_help(
                "Example:\n  iof convert balena --fleet acme/sensors --prefix FEATURE_ --on 1,true \
                 --off 0,false > fleet.json\n\n\
                 docs/migrate-from-balena.md in IoF's repository says what it reads.",
            )
            .arg(
                Arg::new("fleet")
                    .long("fleet")
                    .value_name("SLUG")
                    .help("The fleet, by its slug, such as acme/sensors, or its ID"),
            )
            .arg(
                Arg::new("flags")
                    .long("flags")
                    .value_name("NAMES")
                    .value_delimiter(',')
                    .action(ArgAction::Append)
                    .help("The variables that are flags, separated by commas"),
            )
            .arg(
                Arg::new("prefix")
                    .long("prefix")
                    .value_name("PREFIX")
                    .help("The variables whose names start with it are flags, named without it"),
            )
            .group(ArgGroup::new("which").args(["flags", "prefix"]))
            .arg(
                Arg::new("on")
                    .long("on")
                    .value_name("VALUES")
                    .value_delimiter(',')
                    .action(ArgAction::Append)
                    .help("The values that mean on, separated by commas, such as 1,true"),
            )
            .arg(
                Arg::new("off")
                    .long("off")
                    .value_name("VALUES")
                    .value_delimiter(',')
                    .action(ArgAction::Append)
                    .help("The values that mean off, separated by commas, such as 0,false"),
            )
            .arg(
                Arg::new("url")
                    .long("url")
                    .value_name("URL")
                    .default_value("https://api.balena-cloud.com")
                    .help("balena's API, or that of an openBalena of your own"),
            )
            .arg(TOKEN.arg())
    }

    fn read<'a>(&'a self, given: &'a Given) -> Reading<'a> {
        Box::pin(async move {
            let choice = Choice::of(given)?;
            let token = given.credential(&TOKEN)?;
            let url = given.text("url").expect("the URL has a default");
            let api = given
                .api(url)?
                .secret_header("authorization", &bearer(token.expose()))?;
            let fleet = fleet_id(&api, &choice.fleet).await?;
            let variables = Variables::fetch(&api, fleet).await?;
            Ok(choice.holdings(&variables))
        })
    }
}

/// The API key as balena's header takes it.
fn bearer(token: &str) -> Secret {
    Secret::new(format!("Bearer {token}"))
}

/// Which variables are flags, and which values mean on and off.
struct Choice {
    fleet: String,
    names: Option<Vec<String>>,
    prefix: Option<String>,
    on: Vec<String>,
    off: Vec<String>,
}

/// A value of a flag's variable, read with the operator's values.
#[derive(Clone, Copy, PartialEq)]
enum Reads {
    On,
    Off,
    Neither,
}

impl Choice {
    fn of(given: &Given) -> Result<Self, Error> {
        let list = |id: &str| -> Vec<String> {
            given
                .matches
                .get_many::<String>(id)
                .into_iter()
                .flatten()
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
                .collect()
        };
        let fleet = given
            .text("fleet")
            .map(str::trim)
            .filter(|fleet| !fleet.is_empty())
            .ok_or_else(|| {
                Error::CannotRun("name the fleet with --fleet, by its slug or its ID".to_owned())
            })?
            .to_owned();
        let names = given.matches.contains_id("flags").then(|| list("flags"));
        let prefix = given.text("prefix").map(str::to_owned);
        if names.as_ref().is_none_or(Vec::is_empty) && prefix.as_deref().unwrap_or("").is_empty() {
            return Err(Error::CannotRun(
                "name the variables that are flags with --flags or --prefix".to_owned(),
            ));
        }
        let (on, off) = (list("on"), list("off"));
        if let Some(both) = on.iter().find(|value| off.contains(value)) {
            return Err(Error::CannotRun(format!(
                "the value \"{both}\" is given both for on and for off"
            )));
        }
        if on.is_empty() || off.is_empty() {
            return Err(Error::CannotRun(
                "give the values that mean on with --on and those that mean off with --off"
                    .to_owned(),
            ));
        }
        Ok(Self {
            fleet,
            names,
            prefix,
            on,
            off,
        })
    }

    /// The flag a variable is, if it is one.
    fn flag<'a>(&self, variable: &'a str) -> Option<&'a str> {
        match (&self.names, &self.prefix) {
            (Some(names), _) => names
                .iter()
                .any(|name| name == variable)
                .then_some(variable),
            (_, Some(prefix)) => variable
                .strip_prefix(prefix.as_str())
                .filter(|name| !name.is_empty()),
            _ => None,
        }
    }

    fn reads(&self, value: &str) -> Reads {
        if self.on.iter().any(|on| on == value) {
            Reads::On
        } else if self.off.iter().any(|off| off == value) {
            Reads::Off
        } else {
            Reads::Neither
        }
    }

    /// What the variables hold, by balena's order of precedence: a device's service
    /// variable, then a device's variable, then a fleet's service variable, then a fleet's
    /// variable.
    fn holdings(&self, variables: &Variables) -> Holdings {
        let mut flags: BTreeMap<String, Building> = BTreeMap::new();
        let mut gaps = Vec::new();
        let mut warnings = Vec::new();

        for variable in &variables.configuration {
            if let Some(name) = self.flag(&variable.name) {
                gaps.push(configuration(name, &variable.name, variable.device.as_deref()));
            }
        }
        for variable in &variables.fleet {
            let Some(name) = self.flag(&variable.name) else {
                continue;
            };
            if is_configuration(&variable.name) {
                gaps.push(configuration(name, &variable.name, None));
                continue;
            }
            let flag = at(&mut flags, name);
            match self.reads(&variable.value) {
                Reads::On => flag.default = Some(Serve::On),
                Reads::Off => flag.default = Some(Serve::Off),
                Reads::Neither => gaps.push(Note {
                    flag: Some(name.to_owned()),
                    detail: format!(
                        "the fleet's value \"{}\" of {} is neither on nor off, so the setting \
                         for all devices is left out",
                        variable.value, variable.name
                    ),
                }),
            }
        }
        for variable in &variables.fleet_services {
            let Some(name) = self.flag(&variable.name) else {
                continue;
            };
            // It overrides the fleet's variable for one service, which IoF can't select: as a
            // rule IoF has no equal for, the report lists it, and the default is left out
            // unless what it serves holds nothing back.
            let serves = match self.reads(&variable.value) {
                Reads::On => Serve::On,
                Reads::Off | Reads::Neither => Serve::Off,
            };
            at(&mut flags, name).rules.push(Rule {
                name: format!("the {} service's {}", variable.service, variable.name),
                selects: Selects::NoEqual(
                    "a service variable, which sets one service's containers".to_owned(),
                ),
                serves,
            });
        }
        for variable in &variables.devices {
            let Some(name) = self.flag(&variable.name) else {
                continue;
            };
            if is_configuration(&variable.name) {
                gaps.push(configuration(name, &variable.name, Some(&variable.device)));
                continue;
            }
            let on = match self.reads(&variable.value) {
                Reads::On => true,
                Reads::Off => false,
                Reads::Neither => {
                    gaps.push(Note {
                        flag: Some(name.to_owned()),
                        detail: format!(
                            "the device \"{}\"'s value \"{}\" of {} is neither on nor off, so \
                             it is left out and the device is written off",
                            variable.device, variable.value, variable.name
                        ),
                    });
                    false
                }
            };
            at(&mut flags, name).devices.insert(variable.device.clone(), on);
        }
        for variable in &variables.device_services {
            let Some(name) = self.flag(&variable.name) else {
                continue;
            };
            let (device, service) = (&variable.device, &variable.service);
            let reads = self.reads(&variable.value);
            let written = if reads == Reads::On {
                ""
            } else {
                ", so the device is written off"
            };
            gaps.push(Note {
                flag: Some(name.to_owned()),
                detail: format!(
                    "the device \"{device}\"'s service variable {} of the service \
                     \"{service}\" applies to that service's container only{written}",
                    variable.name
                ),
            });
            if reads != Reads::On {
                at(&mut flags, name).devices.insert(device.clone(), false);
            }
        }
        if let Some(names) = &self.names {
            for name in names {
                let found = flags.contains_key(name)
                    || gaps.iter().any(|gap| gap.flag.as_deref() == Some(name));
                if !found {
                    warnings.push(Note {
                        flag: Some(name.clone()),
                        detail: "no variable of the fleet or its devices has this name".to_owned(),
                    });
                }
            }
        }
        Holdings {
            flags: flags
                .into_iter()
                .map(|(name, building)| building.flag(name))
                .collect(),
            gaps,
            warnings,
            devices: Vec::new(),
        }
    }
}

/// The flag `name` as it is being built.
fn at<'a>(flags: &'a mut BTreeMap<String, Building>, name: &str) -> &'a mut Building {
    flags.entry(name.to_owned()).or_default()
}

fn is_configuration(name: &str) -> bool {
    CONFIGURATION.iter().any(|prefix| name.starts_with(prefix))
}

fn configuration(flag: &str, variable: &str, device: Option<&str>) -> Note {
    let whose = device.map_or("the fleet's".to_owned(), |device| {
        format!("the device \"{device}\"'s")
    });
    Note {
        flag: Some(flag.to_owned()),
        detail: format!(
            "{whose} {variable} is a configuration variable, which sets up the host OS or \
             the supervisor and is no flag"
        ),
    }
}

/// A flag as the variables build it.
#[derive(Default)]
struct Building {
    rules: Vec<Rule>,
    default: Option<Serve>,
    /// Each device's own state, by UUID.
    devices: BTreeMap<String, bool>,
}

impl Building {
    fn flag(self, name: String) -> Flag {
        Flag {
            name,
            description: None,
            kind: Default::default(),
            rules: self.rules,
            default: self.default,
            devices: self
                .devices
                .into_iter()
                .map(|(id, on)| DeviceState { id, on })
                .collect(),
        }
    }
}

/// A fleet's or a device's variable, or a configuration variable.
struct Variable {
    name: String,
    value: String,
    /// The device's UUID, for one of a device's.
    device: Option<String>,
}

/// A device's variable.
struct DeviceVariable {
    name: String,
    value: String,
    device: String,
}

/// A fleet's service variable.
struct ServiceVariable {
    name: String,
    value: String,
    service: String,
}

/// A device's service variable.
struct DeviceServiceVariable {
    name: String,
    value: String,
    device: String,
    service: String,
}

/// Every variable of a fleet and its devices.
struct Variables {
    fleet: Vec<Variable>,
    configuration: Vec<Variable>,
    fleet_services: Vec<ServiceVariable>,
    devices: Vec<DeviceVariable>,
    device_services: Vec<DeviceServiceVariable>,
}

/// An answer of balena's API, whose rows are under `d`.
#[derive(Deserialize)]
struct Answer<T> {
    d: Vec<T>,
}

#[derive(Deserialize)]
struct Row {
    name: String,
    value: String,
    #[serde(default)]
    device: Option<Vec<Uuid>>,
    #[serde(default)]
    service: Option<Vec<Service>>,
    #[serde(default)]
    service_install: Option<Vec<Install>>,
}

#[derive(Deserialize)]
struct Uuid {
    uuid: String,
}

#[derive(Deserialize)]
struct Service {
    service_name: String,
}

#[derive(Deserialize)]
struct Install {
    device: Vec<Uuid>,
    #[serde(rename = "installs__service")]
    service: Vec<Service>,
}

impl Row {
    fn device(&self, resource: &str) -> Result<String, Error> {
        one(self.device.as_deref(), resource, "device").map(|device| device.uuid.clone())
    }

    fn service(&self, resource: &str) -> Result<String, Error> {
        one(self.service.as_deref(), resource, "service")
            .map(|service| service.service_name.clone())
    }

    fn install(&self, resource: &str) -> Result<(String, String), Error> {
        let install = one(self.service_install.as_deref(), resource, "service_install")?;
        let device = one(Some(install.device.as_slice()), resource, "device")?;
        let service = one(Some(install.service.as_slice()), resource, "installs__service")?;
        Ok((device.uuid.clone(), service.service_name.clone()))
    }
}

/// The one row an expanded link holds.
fn one<'a, T>(link: Option<&'a [T]>, resource: &str, name: &str) -> Result<&'a T, Error> {
    link.and_then(<[T]>::first)
        .ok_or_else(|| {
            Error::CannotRun(format!(
                "balena's API answered a {resource} with no {name}"
            ))
        })
}

impl Variables {
    async fn fetch(api: &Api, fleet: u64) -> Result<Self, Error> {
        let of_devices = format!("device/any(d:d/belongs_to__application eq {fleet})");
        let fleet_rows = rows(
            api,
            "application_environment_variable",
            &format!("application eq {fleet}"),
            "",
        )
        .await?;
        let fleet_configuration = rows(
            api,
            "application_config_variable",
            &format!("application eq {fleet}"),
            "",
        )
        .await?;
        let service_rows = rows(
            api,
            "service_environment_variable",
            &format!("service/any(s:s/application eq {fleet})"),
            "service($select=service_name)",
        )
        .await?;
        let device_rows = rows(
            api,
            "device_environment_variable",
            &of_devices,
            "device($select=uuid)",
        )
        .await?;
        let device_configuration = rows(
            api,
            "device_config_variable",
            &of_devices,
            "device($select=uuid)",
        )
        .await?;
        let install_rows = rows(
            api,
            "device_service_environment_variable",
            &format!(
                "service_install/any(si:si/device/any(d:d/belongs_to__application eq {fleet}))"
            ),
            "service_install($select=id;$expand=device($select=uuid),\
             installs__service($select=service_name))",
        )
        .await?;

        let mut configuration: Vec<Variable> = fleet_configuration
            .into_iter()
            .map(|row| Variable {
                name: row.name,
                value: row.value,
                device: None,
            })
            .collect();
        for row in device_configuration {
            let device = row.device("device_config_variable")?;
            configuration.push(Variable {
                name: row.name,
                value: row.value,
                device: Some(device),
            });
        }
        let mut fleet_services = Vec::new();
        for row in service_rows {
            let service = row.service("service_environment_variable")?;
            fleet_services.push(ServiceVariable {
                name: row.name,
                value: row.value,
                service,
            });
        }
        let mut devices = Vec::new();
        for row in device_rows {
            let device = row.device("device_environment_variable")?;
            devices.push(DeviceVariable {
                name: row.name,
                value: row.value,
                device,
            });
        }
        let mut device_services = Vec::new();
        for row in install_rows {
            let (device, service) = row.install("device_service_environment_variable")?;
            device_services.push(DeviceServiceVariable {
                name: row.name,
                value: row.value,
                device,
                service,
            });
        }
        let mut variables = Variables {
            fleet: fleet_rows
                .into_iter()
                .map(|row| Variable {
                    name: row.name,
                    value: row.value,
                    device: None,
                })
                .collect(),
            configuration,
            fleet_services,
            devices,
            device_services,
        };
        variables.sort();
        Ok(variables)
    }

    /// In one order whatever order the API answers in, so the report is the same each run.
    fn sort(&mut self) {
        self.fleet.sort_by(|a, b| a.name.cmp(&b.name));
        self.configuration
            .sort_by(|a, b| (&a.device, &a.name).cmp(&(&b.device, &b.name)));
        self.fleet_services
            .sort_by(|a, b| (&a.name, &a.service).cmp(&(&b.name, &b.service)));
        self.devices
            .sort_by(|a, b| (&a.name, &a.device).cmp(&(&b.name, &b.device)));
        self.device_services.sort_by(|a, b| {
            (&a.name, &a.device, &a.service).cmp(&(&b.name, &b.device, &b.service))
        });
    }
}

/// The rows of `resource` that `filter` selects, with `expand` expanded when given.
async fn rows(api: &Api, resource: &str, filter: &str, expand: &str) -> Result<Vec<Row>, Error> {
    let mut path = format!("v7/{resource}?$filter={}", encode(filter));
    if !expand.is_empty() {
        path.push_str(&format!("&$expand={}", encode(expand)));
    }
    let answer = api.get(&path).await?;
    parse(resource, answer).map(|answer: Answer<Row>| answer.d)
}

fn parse<T: for<'de> Deserialize<'de>>(resource: &str, value: Value) -> Result<T, Error> {
    serde_json::from_value(value).map_err(|error| {
        Error::CannotRun(format!(
            "balena's API answered {resource} in a shape IoF does not know: {error}"
        ))
    })
}

/// The fleet's ID, from its ID or its slug.
async fn fleet_id(api: &Api, fleet: &str) -> Result<u64, Error> {
    if let Ok(id) = fleet.parse::<u64>() {
        return Ok(id);
    }
    #[derive(Deserialize)]
    struct Fleet {
        id: u64,
    }
    let filter = format!("slug eq '{}'", fleet.to_ascii_lowercase().replace('\'', "''"));
    let path = format!("v7/application?$filter={}&$select=id", encode(&filter));
    let answer: Answer<Fleet> = parse("application", api.get(&path).await?)?;
    answer
        .d
        .first()
        .map(|fleet| fleet.id)
        .ok_or_else(|| {
            Error::CannotRun(format!(
                "balena has no fleet \"{fleet}\" that the API key can read"
            ))
        })
}

/// `text` as a query value: each byte but a letter, a digit and `-._~()/,;=$:` encoded.
fn encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~()/,;=$:".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests;
