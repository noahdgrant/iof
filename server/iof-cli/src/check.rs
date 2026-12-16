//! `iof flag check`: a firmware's flag files against the server's flags (IOF-268), and
//! `iof flag sync`, which creates the flags the files declare that the server lacks
//! (IOF-374 to IOF-376). The folder is read as the firmware build reads it: one file a
//! flag, `NAME.live` or `NAME.restart` (`design/agent.md`, Firmware interface).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use iof_client::{Client, FirmwareLimit, FlagState, Limits, NamedFlag};
use serde_json::{Value, json};

use crate::Error;

/// The flags the folder declares, each with the first comment line of its file. A folder
/// the build would not read is refused, so a wrong folder never passes.
fn declared(folder: &Path) -> Result<BTreeMap<String, String>, Error> {
    let unread = |error: std::io::Error| {
        Error::CannotRun(format!(
            "cannot read the folder of flag files {}: {error}",
            folder.display()
        ))
    };
    let mut names = BTreeMap::new();
    let mut wrong = Vec::new();
    for entry in std::fs::read_dir(folder).map_err(unread)? {
        let path = entry.map_err(unread)?.path();
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        match file.rsplit_once('.') {
            Some((name, "live" | "restart")) if flag_name(name) => {
                let text = std::fs::read_to_string(&path).map_err(|error| {
                    Error::CannotRun(format!("cannot read {}: {error}", path.display()))
                })?;
                names.insert(name.to_owned(), description(&text));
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

/// The text of a flag file's first comment line, which says what the flag turns on, or
/// empty when it has none. A `#` alone is passed over.
fn description(text: &str) -> String {
    text.lines()
        .filter_map(|line| line.trim().strip_prefix('#'))
        .map(str::trim)
        .find(|comment| !comment.is_empty())
        .unwrap_or_default()
        .to_owned()
}

/// A letter, then letters, digits, `.`, `_` and `-`, as the build requires.
fn flag_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// Each declared flag with its state, or an error naming every one the server does not have.
/// A closed flag is warned of, and with `strict` fails too.
pub(crate) async fn flags(
    client: &Client,
    folder: &Path,
    strict: bool,
) -> Result<Option<Value>, Error> {
    let declared: BTreeSet<String> = declared(folder)?.into_keys().collect();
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
        let Some(state) = states.get(&name) else {
            failed.push(format!("\n  {name}: unknown to the server"));
            continue;
        };
        if let Some(closed) = closed(&name, *state) {
            if strict {
                failed.push(format!("\n  {closed}"));
            } else {
                eprintln!("iof: warning: {closed}");
            }
        }
        passed.push(json!({"name": name, "state": state}));
    }
    if failed.is_empty() {
        Ok(Some(json!({"flags": passed})))
    } else {
        let or_closed = if strict { " or that are closed" } else { "" };
        Err(Error::Check(format!(
            "{} declares flags the server does not have{or_closed}:{}",
            folder.display(),
            failed.concat()
        )))
    }
}

/// What to do about a declared flag that is closed, or `None` for an active one.
fn closed(name: &str, state: FlagState) -> Option<String> {
    let behaviour = match state {
        FlagState::Active => return None,
        FlagState::Kept => "keep",
        FlagState::Dropped => "delete",
    };
    Some(format!(
        "{name}: closed as {}: remove its check and {behaviour} the behaviour",
        state.as_str()
    ))
}

/// What `iof flag sync` is asked to do beside the folder.
pub(crate) struct Sync<'a> {
    /// The flag template each new flag starts from.
    pub template: Option<&'a str>,
    /// The first firmware version each new flag may run on.
    pub min_firmware: Option<&'a str>,
    /// Say what it would create, and create nothing.
    pub dry_run: bool,
}

/// Creates, off and in one change, each flag the folder declares that the project lacks,
/// and changes no other (IOF-374, IOF-375). Warns of each declared flag that is closed, and
/// notes each active flag the folder no longer declares, which it leaves to a person
/// (IOF-376).
pub(crate) async fn sync(
    client: &Client,
    folder: &Path,
    asked: &Sync<'_>,
) -> Result<Option<Value>, Error> {
    let declared = declared(folder)?;
    let states: BTreeMap<String, FlagState> = client
        .flags()
        .await?
        .flags
        .into_iter()
        .map(|flag| (flag.name, flag.state))
        .collect();
    let mut new = Vec::new();
    let mut closed_ones = Vec::new();
    for (name, description) in &declared {
        match states.get(name) {
            None => new.push(NamedFlag {
                name,
                description: Some(description),
            }),
            Some(&state) => {
                if let Some(closed) = closed(name, state) {
                    eprintln!("iof: warning: {closed}");
                    closed_ones.push(json!({"name": name, "state": state}));
                }
            }
        }
    }
    let undeclared: Vec<&String> = states
        .iter()
        .filter(|(name, state)| **state == FlagState::Active && !declared.contains_key(*name))
        .map(|(name, _)| name)
        .collect();
    for name in &undeclared {
        eprintln!(
            "iof: note: {name}: active, and no longer declared: when no firmware declares it, \
             close it as kept or dropped"
        );
    }

    if !new.is_empty() {
        match asked.template {
            None if client.template_requirement().await?.required => {
                return Err(Error::Check(
                    "the project requires every new flag to be created from a flag template: \
                     give one with --template"
                        .to_owned(),
                ));
            }
            // A template that does not exist fails the dry run as it would the sync.
            Some(template) if asked.dry_run => {
                client.template(template).await?;
            }
            _ => {}
        }
        if !asked.dry_run {
            let limits = Limits {
                firmware: asked
                    .min_firmware
                    .map(|min| FirmwareLimit::Range {
                        min: Some(min.to_owned()),
                        max: None,
                    })
                    .into_iter()
                    .collect(),
                hardware: Vec::new(),
            };
            client.create_flags(&new, asked.template, &limits).await?;
        }
    }
    let new: Vec<Value> = new
        .iter()
        .map(|flag| json!({"name": flag.name, "description": flag.description}))
        .collect();
    Ok(Some(json!({
        "dry_run": asked.dry_run,
        "new": new,
        "closed": closed_ones,
        "undeclared": undeclared,
    })))
}
