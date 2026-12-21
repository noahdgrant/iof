//! What closing, reopening, unfreezing or deleting a flag, adding or removing a standing
//! exclusion, or editing a field, does to devices, told before it is done (IOF-266, IOF-400,
//! IOF-407).

use iof_client::{
    Client, FieldEdit, FieldTarget, FlagChange, FlagDetail, FlagEffect, FlagState, KeptOff,
    Preview, StandingChange, StandingPreview,
};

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
    told_once(told(&flag, &change, &preview).join("\n  "), yes)
}

/// Tells what adding or removing the standing exclusion of `group` does to each flag, as a
/// warning once it is confirmed with `--yes`, and otherwise as why it is not made.
pub(crate) async fn standing(
    client: &Client,
    group: &str,
    change: StandingChange,
    yes: bool,
) -> Result<(), Error> {
    let preview = client.preview_standing_exclusion(group, change).await?;
    told_once(standing_told(change, &preview).join("\n  "), yes)
}

/// Tells what an edit of a field does to each flag, where it does any, as a warning once it is
/// confirmed with `--yes`, and otherwise as why it is not made.
pub(crate) async fn field(
    client: &Client,
    on: FieldTarget,
    name: &str,
    edit: &FieldEdit,
    yes: bool,
) -> Result<(), Error> {
    let preview = client.preview_field(on, name, edit).await?;
    if preview.flags.is_empty() {
        return Ok(());
    }
    let changed = devices(preview.devices);
    let mut lines = vec![format!(
        "edits the field \"{name}\", which changes {changed}"
    )];
    for of in &preview.flags {
        let counted = counted(&of.effect).join("; ");
        lines.push(format!("flag \"{}\": {counted}", of.flag));
    }
    if preview.flags.iter().any(|of| of.effect.turns_on > 0) {
        lines.push("each flag it turns on is put to the decision hooks".to_owned());
    }
    told_once(lines.join("\n  "), yes)
}

/// The warning of a confirmed change, or why one without `--yes` is not made.
fn told_once(told: String, yes: bool) -> Result<(), Error> {
    if yes {
        eprintln!("iof: this {told}");
        return Ok(());
    }
    Err(Error::CannotRun(format!(
        "this {told}\nrun it again with --yes to do it"
    )))
}

/// What the change to the standing exclusions is, then what it does to each flag, a line
/// each.
fn standing_told(change: StandingChange, preview: &StandingPreview) -> Vec<String> {
    let group = &preview.group;
    let held = devices(preview.devices);
    let mut lines = vec![match change {
        StandingChange::Add => format!(
            "makes group \"{group}\" a standing exclusion, which holds every flag off on its \
             {held}"
        ),
        StandingChange::Remove => format!(
            "removes standing exclusion \"{group}\", so each flag's settings decide again for \
             its {held}"
        ),
    }];
    if preview.flags.is_empty() {
        lines.push("no device changes at its next check-in".to_owned());
    }
    for of in &preview.flags {
        let kept = if of.closed_as_kept {
            ", closed as kept"
        } else {
            ""
        };
        let counted = counted(&of.effect).join("; ");
        lines.push(format!("flag \"{}\"{kept}: {counted}", of.flag));
    }
    if let Some(kept) = &preview.closed_as_kept {
        lines.push(format!(
            "closed as kept: {}; {}",
            kept.flags.join(", "),
            kept.note
        ));
    }
    if change == StandingChange::Remove && !preview.flags.is_empty() {
        lines.push("each flag it turns on is put to the decision hooks".to_owned());
    }
    lines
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
    for (when, kept_off) in [
        ("now", &effect.kept_off_now),
        ("then", &effect.kept_off_after),
    ] {
        let told: Vec<String> = kept_off.iter().filter_map(why).collect();
        if !told.is_empty() {
            lines.push(format!("{when} kept off by: {}", told.join(", ")));
        }
    }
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

/// What keeps some devices off, with how many, or `None` for the flag's closing or freeze,
/// which the move says already.
fn why(kept_off: &KeptOff) -> Option<String> {
    let what = match (kept_off.by.as_str(), &kept_off.group, &kept_off.setting) {
        ("dropped" | "frozen", ..) => return None,
        ("standing", Some(group), _) => format!("standing exclusion \"{group}\""),
        ("group", Some(group), Some(setting)) if setting == "off" => {
            format!("group \"{group}\" set off")
        }
        ("group", Some(group), Some(setting)) => format!("group \"{group}\" set to {setting}"),
        ("device", ..) => "their own setting".to_owned(),
        ("missing_field", ..) => "no value for a field that must be known".to_owned(),
        ("all_devices", ..) => "the setting for all devices".to_owned(),
        ("no_setting", ..) => "no setting".to_owned(),
        ("not_offered", ..) => "the flag's limits, disabling or a revert".to_owned(),
        (other, ..) => other.replace('_', " "),
    };
    Some(format!("{what} ({})", kept_off.devices))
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
