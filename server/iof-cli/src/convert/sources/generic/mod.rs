//! The generic source: flags kept in a file or table of the consumer's own, as CSV or JSON
//! of flag, state, percentage and devices (IOF-384). docs/migrate-from-generic.md describes
//! the format.

use std::collections::BTreeMap;

use clap::{Arg, Command};
use serde::Deserialize;
use serde_json::Value;

use crate::Error;
use crate::convert::csv::Table;
use crate::convert::model::{DeviceState, Flag, Holdings, Kind, Serve};
use crate::convert::{Given, Reading, Source};

pub(super) static SOURCE: &dyn Source = &Generic;

struct Generic;

impl Source for Generic {
    fn name(&self) -> &'static str {
        "generic"
    }

    fn command(&self) -> Command {
        Command::new("generic")
            .about("Convert flags kept in a CSV or JSON file of flag, state, percentage and devices")
            .after_help(
                "Example:\n  iof convert generic flags.csv > fleet.json\n\n\
                 docs/migrate-from-generic.md in IoF's repository describes the format.",
            )
            .arg(
                Arg::new("file")
                    .value_name("FILE")
                    .required(true)
                    .help("The file, or - to read standard input"),
            )
            .arg(
                Arg::new("format")
                    .long("format")
                    .value_parser(["csv", "json"])
                    .help("The file's format. Without it, the file's extension"),
            )
    }

    fn read<'a>(&'a self, given: &'a Given) -> Reading<'a> {
        Box::pin(async move {
            let path = given.path("file").expect("the file is required");
            let format = match given.text("format") {
                Some(format) => format.to_owned(),
                None => path
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .map(str::to_ascii_lowercase)
                    .filter(|extension| extension == "csv" || extension == "json")
                    .ok_or_else(|| {
                        Error::CannotRun(
                            "give --format csv or --format json, as the file's name does not \
                             end in .csv or .json"
                                .to_owned(),
                        )
                    })?,
            };
            let text = given.read_file("file")?;
            let flags = if format == "csv" {
                from_csv(&text)?
            } else {
                from_json(&text)?
            };
            Ok(Holdings {
                flags: flags.into_iter().map(Entry::flag).collect(),
                ..Holdings::default()
            })
        })
    }
}

/// A flag as the file gives it, before it is checked.
#[derive(Default)]
struct Entry {
    name: String,
    description: Option<String>,
    /// The state for every device, as given.
    state: Option<State>,
    percentage: Option<u8>,
    devices: Vec<(String, State)>,
}

/// A state as given: on, off, or something else, shown as it was written.
enum State {
    On,
    Off,
    Other(String),
}

impl State {
    fn of_text(text: &str) -> Self {
        match text.trim().to_ascii_lowercase().as_str() {
            "on" | "true" => State::On,
            "off" | "false" => State::Off,
            _ => State::Other(format!("\"{}\"", text.trim())),
        }
    }

    fn of_json(value: &Value) -> Self {
        match value {
            Value::Bool(true) => State::On,
            Value::Bool(false) => State::Off,
            Value::String(text) => Self::of_text(text),
            other => State::Other(other.to_string()),
        }
    }
}

impl Entry {
    /// The flag, in the shape every source answers with. A state that is not on or off
    /// anywhere makes the flag one whose values are not.
    fn flag(self) -> Flag {
        let mut other = None;
        if let Some(State::Other(shown)) = &self.state {
            other = Some(format!("its state is {shown}"));
        }
        for (id, state) in &self.devices {
            if let (None, State::Other(shown)) = (&other, state) {
                other = Some(format!("its state for the device \"{id}\" is {shown}"));
            }
        }
        let default = match (&self.state, self.percentage) {
            (Some(State::On), Some(share)) => Some(Serve::Percent(share)),
            (Some(State::On), None) => Some(Serve::On),
            (Some(State::Off), _) => Some(Serve::Off),
            _ => None,
        };
        Flag {
            name: self.name,
            description: self.description,
            kind: other.map_or(Kind::OnOff, Kind::Other),
            rules: Vec::new(),
            default,
            devices: self
                .devices
                .into_iter()
                .filter_map(|(id, state)| match state {
                    State::On => Some(DeviceState { id, on: true }),
                    State::Off => Some(DeviceState { id, on: false }),
                    State::Other(_) => None,
                })
                .collect(),
        }
    }

    /// Checks what one flag's state and percentage say together.
    fn check(&self, place: &str) -> Result<(), Error> {
        if self.percentage.is_some() && !matches!(self.state, Some(State::On)) {
            return Err(Error::CannotRun(format!(
                "{place}: a percentage needs the state on, for the share of devices it is on for"
            )));
        }
        Ok(())
    }
}

/// The columns of the CSV form.
const COLUMNS: [&str; 5] = ["flag", "state", "percentage", "device", "description"];

fn from_csv(text: &str) -> Result<Vec<Entry>, Error> {
    let table = Table::parse("the file", text)?;
    if let Some(unknown) = table.header.iter().find(|name| !COLUMNS.contains(&name.as_str())) {
        return Err(Error::CannotRun(format!(
            "the file has a column \"{unknown}\": the columns are {}",
            COLUMNS.join(", ")
        )));
    }
    let column = |name| table.column(name);
    let (Some(flag), Some(state)) = (column("flag"), column("state")) else {
        return Err(Error::CannotRun(
            "the file needs the columns flag and state".to_owned(),
        ));
    };
    let mut entries: Vec<Entry> = Vec::new();
    for row in &table.rows {
        let place = format!("the file, line {}", row.line);
        let cell = |index: Option<usize>| {
            index
                .map(|index| row.cells[index].trim())
                .filter(|cell| !cell.is_empty())
        };
        let name = cell(Some(flag))
            .ok_or_else(|| Error::CannotRun(format!("{place}: no flag")))?
            .to_owned();
        let at = match entries.iter().position(|entry| entry.name == name) {
            Some(at) => at,
            None => {
                entries.push(Entry {
                    name: name.clone(),
                    ..Entry::default()
                });
                entries.len() - 1
            }
        };
        let entry = &mut entries[at];
        let given = State::of_text(cell(Some(state)).unwrap_or(""));
        let percentage = cell(column("percentage"))
            .map(|text| percentage(text.trim_end_matches('%').trim(), &place))
            .transpose()?;
        let description = cell(column("description"));
        if let Some(device) = cell(column("device")) {
            if percentage.is_some() || description.is_some() {
                return Err(Error::CannotRun(format!(
                    "{place}: a device's row has no percentage and no description"
                )));
            }
            if entry.devices.iter().any(|(id, _)| id == device) {
                return Err(Error::CannotRun(format!(
                    "{place}: the device \"{device}\" is given twice for \"{name}\""
                )));
            }
            entry.devices.push((device.to_owned(), given));
        } else {
            if entry.state.is_some() {
                return Err(Error::CannotRun(format!(
                    "{place}: \"{name}\" has a row with no device already"
                )));
            }
            entry.state = Some(given);
            entry.percentage = percentage;
            entry.description = description.map(str::to_owned);
            entry.check(&place)?;
        }
    }
    Ok(entries)
}

/// The JSON form.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JsonFile {
    flags: Vec<JsonFlag>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JsonFlag {
    flag: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    state: Option<Value>,
    #[serde(default)]
    percentage: Option<Value>,
    #[serde(default)]
    devices: BTreeMap<String, Value>,
}

fn from_json(text: &str) -> Result<Vec<Entry>, Error> {
    let file: JsonFile = serde_json::from_str(text)
        .map_err(|error| Error::CannotRun(format!("the file does not fit the format: {error}")))?;
    let mut entries: Vec<Entry> = Vec::new();
    for flag in file.flags {
        let place = format!("the flag \"{}\"", flag.flag);
        if flag.flag.trim().is_empty() {
            return Err(Error::CannotRun("a flag has no name".to_owned()));
        }
        if entries.iter().any(|entry| entry.name == flag.flag) {
            return Err(Error::CannotRun(format!("{place} is given twice")));
        }
        let percentage = flag
            .percentage
            .map(|value| percentage(&value.to_string(), &place))
            .transpose()?;
        let entry = Entry {
            name: flag.flag,
            description: flag.description,
            state: flag.state.as_ref().map(State::of_json),
            percentage,
            devices: flag
                .devices
                .iter()
                .map(|(id, state)| (id.clone(), State::of_json(state)))
                .collect(),
        };
        entry.check(&place)?;
        entries.push(entry);
    }
    Ok(entries)
}

/// A whole percentage from 0 to 100.
fn percentage(text: &str, place: &str) -> Result<u8, Error> {
    text.parse::<u8>()
        .ok()
        .filter(|share| *share <= 100)
        .ok_or_else(|| {
            Error::CannotRun(format!(
                "{place}: the percentage {text} is not a whole number from 0 to 100"
            ))
        })
}

#[cfg(test)]
mod tests;
