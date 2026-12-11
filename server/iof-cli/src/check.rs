//! `iof flag check`: a firmware's flag files against the server's flags (IOF-268). The
//! folder is read as the firmware build reads it: one file a flag, `NAME.live` or
//! `NAME.restart` (`design/agent/v1.6.md`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use iof_client::{Client, FlagState};
use serde_json::{Value, json};

use crate::Error;

/// The names of the flags the folder declares. A folder the build would not read is
/// refused, so a wrong folder never passes.
fn declared(folder: &Path) -> Result<BTreeSet<String>, Error> {
    let unread = |error: std::io::Error| {
        Error::CannotRun(format!(
            "cannot read the folder of flag files {}: {error}",
            folder.display()
        ))
    };
    let mut names = BTreeSet::new();
    let mut wrong = Vec::new();
    for entry in std::fs::read_dir(folder).map_err(unread)? {
        let file = entry.map_err(unread)?.file_name();
        let file = file.to_string_lossy();
        match file.rsplit_once('.') {
            Some((name, "live" | "restart")) if flag_name(name) => {
                names.insert(name.to_owned());
            }
            _ => wrong.push(file.into_owned()),
        }
    }
    wrong.sort();
    if !wrong.is_empty() {
        return Err(Error::CannotRun(format!(
            "{} holds files that are not flag files, NAME.live or NAME.restart: {}",
            folder.display(),
            wrong.join(", ")
        )));
    }
    if names.is_empty() {
        return Err(Error::CannotRun(format!(
            "{} holds no flag file",
            folder.display()
        )));
    }
    Ok(names)
}

/// A letter, then letters, digits, `.`, `_` and `-`, as the build requires.
fn flag_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// Each declared flag with its state, or an error naming every one that is retired or
/// that the server does not have.
pub(crate) async fn flags(client: &Client, folder: &Path) -> Result<Option<Value>, Error> {
    let declared = declared(folder)?;
    let states: BTreeMap<String, FlagState> = client
        .flags()
        .await?
        .flags
        .into_iter()
        .map(|flag| (flag.name, flag.state))
        .collect();
    let mut passed = Vec::new();
    let mut failed = Vec::new();
    for name in declared {
        match states.get(&name) {
            None => failed.push(format!("\n  {name}: unknown to the server")),
            Some(FlagState::Retired) => failed.push(format!("\n  {name}: retired")),
            Some(state) => passed.push(json!({"name": name, "state": state})),
        }
    }
    if failed.is_empty() {
        Ok(Some(json!({"flags": passed})))
    } else {
        Err(Error::Check(format!(
            "{} declares flags the firmware must drop or the server must have:{}",
            folder.display(),
            failed.concat()
        )))
    }
}
