//! What closing, reopening, unfreezing or deleting a flag does to devices, told before it is done
//! (IOF-266).

use iof_client::{Client, FlagChange, FlagDetail, FlagEffect, FlagState, Preview};

use crate::Error;

/// Tells what `change` does, as a warning once it is confirmed with `--yes`, and otherwise
/// as why it is not made.
pub(crate) async fn confirmed(
    client: &Client,
    name: &str,
    change: FlagChange<'_>,
    yes: bool,
) -> Result<(), Error> {
    let preview = client.preview_flag(name, &change).await?;
    let flag = client.flag(name).await?;
    let told = told(&flag, &change, &preview).join("\n  ");
    if yes {
        eprintln!("iof: this {told}");
        return Ok(());
    }
    Err(Error::CannotRun(format!(
        "this {told}\nrun it again with --yes to do it"
    )))
}

fn devices(count: u64) -> String {
    match count {
        1 => "1 device".to_owned(),
        _ => format!("{count} devices"),
    }
}

/// What the change is, then what there is to know of it, a line each.
fn told(flag: &FlagDetail, change: &FlagChange<'_>, preview: &Preview) -> Vec<String> {
    let name = &flag.name;
    let to = match change {
        FlagChange::State(state) => Some(*state),
        _ => None,
    };
    let unfreezes = matches!(change, FlagChange::Unfreeze);
    let mut lines = vec![match to {
        _ if unfreezes => format!("unfreezes flag \"{name}\""),
        Some(FlagState::Kept) => format!("closes flag \"{name}\" as kept"),
        Some(FlagState::Dropped) => format!("closes flag \"{name}\" as dropped"),
        Some(FlagState::Active) => format!("reopens flag \"{name}\""),
        None => format!(
            "deletes flag \"{name}\" with its settings, limits and retries, which is for one made \
             by mistake; `iof flag close` finishes with a flag and keeps its record"
        ),
    }];
    match &preview.effect {
        Some(effect) => lines.extend(counted(effect)),
        None => lines.push("your key may not read devices, so this can't say what they do".into()),
    }
    match to {
        Some(FlagState::Kept) => lines.push(
            "firmware without the flag runs the behaviour with no automatic revert, on devices \
             that reverted it too"
                .to_owned(),
        ),
        Some(FlagState::Active) => lines.push(format!("it returns to {}", settings(flag))),
        _ if unfreezes => lines.push(format!("it returns to {}", settings(flag))),
        _ => {}
    }
    if flag.frozen.is_some() && matches!(to, Some(FlagState::Kept | FlagState::Dropped)) {
        lines.push("it is frozen, and this ends the freeze".to_owned());
    }
    let turns_on = unfreezes || matches!(to, Some(FlagState::Kept | FlagState::Active));
    if flag.disabled.is_some() && turns_on {
        lines.push("it is disabled, so it stays off until it is enabled".to_owned());
    }
    match preview.name_stays_taken {
        Some(true) => lines.push(format!(
            "devices have declared it, so the name \"{name}\" is never used again"
        )),
        Some(false) => lines.push("no device has declared it, so its name is free again".into()),
        None => {}
    }
    lines
}

fn counted(effect: &FlagEffect) -> Vec<String> {
    let mut lines = vec![match (effect.turns_on, effect.turns_off) {
        (0, 0) => "no device changes at its next check-in".to_owned(),
        (on, 0) => format!("turns it on for {}", devices(on)),
        (0, off) => format!("turns it off for {}", devices(off)),
        (on, off) => format!(
            "turns it on for {} and off for {}",
            devices(on),
            devices(off)
        ),
    }];
    for (count, what) in [
        (effect.reverted, "reverted it"),
        (effect.on_trial, "on trial"),
        (effect.not_yet_reported, "on and not yet reported"),
    ] {
        if count > 0 {
            lines.push(format!("{what}: {}", devices(count)));
        }
    }
    if effect.declaring > 0 {
        let versions: Vec<String> = effect
            .versions
            .iter()
            .map(|one| {
                let version = one.firmware_version.as_deref().unwrap_or("unknown");
                format!("{version} ({})", one.devices)
            })
            .collect();
        lines.push(format!(
            "declared by {}, on firmware {}",
            devices(effect.declaring),
            versions.join(", ")
        ));
    }
    lines
}

/// The settings a reopened or unfrozen flag works by.
fn settings(flag: &FlagDetail) -> String {
    let settings = &flag.settings;
    let all = settings.all_devices.as_deref().unwrap_or("not set");
    let mut told = format!("its settings: all devices {all}");
    for (kind, values) in [("group", &settings.groups), ("device", &settings.devices)] {
        for (one, value) in values {
            told += &format!(", {kind} \"{one}\" {value}");
        }
    }
    told
}
