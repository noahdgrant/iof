//! What the schedules read of the project through the operator API, once for each look.

use std::collections::{HashMap, HashSet};

use iof_plugin::host;
use serde_json::Value;

/// `text` as one segment of a path, so no name reaches another route.
pub fn segment(text: &str) -> String {
    text.bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-_~".contains(&byte) {
                (byte as char).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

/// Calls the operator API: the status, and the body as JSON, or null when it is none.
pub fn call(
    project: &str,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Result<(u16, Value), String> {
    let body = body.map(Value::to_string);
    let answer = host::call(project, method, path, body.as_deref())
        .map_err(|error| format!("{method} {path}: {error:?}"))?;
    let body = serde_json::from_str(&answer.body).unwrap_or(Value::Null);
    Ok((answer.status, body))
}

/// A hash to tell that a flag's configuration is not as it was left. It is not a defence
/// against anyone, only a change detector. FNV-1a over the JSON, whose keys are sorted.
fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Whether the flag is disabled. A server that does not say is an error, not a no: a
/// schedule must never run on past a flag an operator disabled.
pub fn disabled(flag: &Value) -> Result<bool, String> {
    is(flag, "disabled")
}

/// Whether the flag is frozen, as [`disabled`] says it. It is no part of the
/// [`fingerprint`], so a step whose record was lost is found taken on a flag frozen since.
pub fn frozen(flag: &Value) -> Result<bool, String> {
    is(flag, "frozen")
}

fn is(flag: &Value, what: &str) -> Result<bool, String> {
    match flag.get(what) {
        Some(since) => Ok(!since.is_null()),
        None => Err(format!(
            "the server does not say whether the flag is {what}"
        )),
    }
}

/// The part of a flag that decides what devices run: its settings, limits and whether it is disabled.
pub fn fingerprint(flag: &Value) -> u64 {
    let part = serde_json::json!({
        "settings": flag["settings"],
        "limits": flag["limits"],
        "disabled": flag["disabled"],
    });
    hash(&part.to_string())
}

#[derive(Default)]
pub struct Reader {
    flags: HashMap<String, Vec<Value>>,
    devices: HashMap<String, Vec<Value>>,
    groups: HashMap<String, Vec<Value>>,
}

fn listed(project: &str, path: &str, name: &str) -> Result<Vec<Value>, String> {
    let (status, body) = call(project, "GET", path, None)?;
    if status != 200 {
        return Err(format!("{path} answered {status}"));
    }
    Ok(body[name].as_array().cloned().unwrap_or_default())
}

impl Reader {
    /// Reads the flag again after a change.
    pub fn forget_flags(&mut self) {
        self.flags.clear();
    }

    pub fn flag(&mut self, project: &str, name: &str) -> Result<Option<Value>, String> {
        if !self.flags.contains_key(project) {
            self.flags
                .insert(project.to_owned(), listed(project, "/v1/flags", "flags")?);
        }
        Ok(self.flags[project]
            .iter()
            .find(|flag| flag["name"] == name)
            .cloned())
    }

    pub fn devices(&mut self, project: &str) -> Result<&[Value], String> {
        if !self.devices.contains_key(project) {
            self.devices.insert(
                project.to_owned(),
                listed(project, "/v1/devices", "devices")?,
            );
        }
        Ok(&self.devices[project])
    }

    /// The IDs of the devices a group holds, which need not have checked in.
    pub fn group(&mut self, project: &str, name: &str) -> Result<HashSet<String>, String> {
        if !self.groups.contains_key(project) {
            self.groups
                .insert(project.to_owned(), listed(project, "/v1/groups", "groups")?);
        }
        Ok(self.groups[project]
            .iter()
            .filter(|group| group["name"] == name)
            .flat_map(|group| group["devices"].as_array().into_iter().flatten())
            .filter_map(|device| device.as_str().map(str::to_owned))
            .collect())
    }
}
