//! Works out one flag on one device. See "Resolving a device's flags" in
//! `design/server.md`.

use sha2::{Digest, Sha256};

/// An operator's setting for a flag at one level. An unset setting is `None` where it is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    On,
    Off,
}

/// How a closed flag was closed (IOF-263). See `design/lifecycle.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The behaviour stays in the firmware, so the flag is on.
    Kept,
    /// The behaviour leaves the firmware, so the flag is off.
    Dropped,
}

/// How the stored lifecycle state `state` closes a flag, or `None` for `active`. A state
/// this server does not know is read as dropped, since off is the safe state.
pub fn closed(state: &str) -> Option<Outcome> {
    match state {
        "active" => None,
        "kept" => Some(Outcome::Kept),
        _ => Some(Outcome::Dropped),
    }
}

/// What turned a flag on or off: the level whose setting did, its closing or its freeze.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// The flag is closed as kept, which is on whatever its settings say.
    Closed,
    /// The flag is frozen: on for the devices it keeps and off for every other (IOF-269).
    Frozen,
    Device,
    /// The device has no value for a field that must be known, which a group that sets the
    /// flag off for some uses (IOF-343).
    MissingField,
    Group,
    AllDevices,
}

pub use iof_protocol::flag_set::{Limit, Protocol, Version};

/// The percentage a setting's text gives, such as 25 for `25%`: a whole number from 0 to
/// 100 with no sign, space or leading zero, so one percentage is written one way.
pub fn percentage(text: &str) -> Option<u8> {
    let share: u8 = text.strip_suffix('%')?.parse().ok()?;
    (share <= 100 && format!("{share}%") == text).then_some(share)
}

/// Whether `share` percent of `flag` takes in the device `device` (IOF-180). The bucket is
/// the first eight bytes of SHA-256 over the flag name's length, the name and the device
/// ID, modulo 100, and the device is in when it is below `share`. So raising a percentage
/// keeps every device already in (IOF-181). Changing this moves devices of rollouts under
/// way: see `design/percentage.md`.
pub fn takes_in(flag: &str, device: &str, share: u8) -> bool {
    let mut hash = Sha256::new();
    hash.update((flag.len() as u32).to_be_bytes());
    hash.update(flag);
    hash.update(device);
    let digest = hash.finalize();
    let first: [u8; 8] = digest[..8].try_into().expect("a digest has 32 bytes");
    u64::from_be_bytes(first) % 100 < u64::from(share)
}

/// What a stored setting of `flag`, `on`, `off` or a percentage, comes to on one device
/// (IOF-57). Anything else is off, the safe state.
pub fn setting_for(value: &str, flag: &str, device: &str) -> Setting {
    let on = value == "on" || percentage(value).is_some_and(|share| takes_in(flag, device, share));
    if on { Setting::On } else { Setting::Off }
}

/// Whether the stored setting `value` of a group keeps the flag off on some of the group's
/// devices, so that a device that may be one is kept off too (IOF-343): anything but on and
/// 100%.
pub fn keeps_some_off(value: &str) -> bool {
    value != "on" && percentage(value) != Some(100)
}

/// Whether `value` is inside `limits`. An empty list is no limit and admits anything, as a
/// flag with no rows in `flag_limits` has none. A device that hasn't reported the value is
/// outside any limit, so the flag stays off.
pub(crate) fn inside<T>(
    limits: &[T],
    value: Option<&str>,
    matches: impl Fn(&T, &str) -> bool,
) -> bool {
    limits.is_empty() || value.is_some_and(|value| limits.iter().any(|limit| matches(limit, value)))
}

/// What resolution reads for one device and one flag.
#[derive(Debug, Clone, Default)]
pub struct Inputs {
    /// The device's firmware declares the flag.
    pub declared: bool,
    /// How the flag was closed, or `None` for an active flag (IOF-265).
    pub closed: Option<Outcome>,
    pub disabled: bool,
    /// For a frozen flag, whether the device is one that keeps it (IOF-270).
    pub frozen: Option<bool>,
    /// The hardware revisions the flag is limited to. Empty is no hardware limit.
    pub hardware_limits: Vec<String>,
    /// The revision the device last reported, `None` before it reports one.
    pub hardware_revision: Option<String>,
    /// IoF knows the device reverted the flag, and no retry exists.
    pub reverted_without_retry: bool,
    pub device_setting: Option<Setting>,
    /// The device has no value for a field that must be known, and a group that uses the
    /// field sets the flag off or to a percentage under 100% (IOF-343).
    pub missing_field: bool,
    /// The setting of each of the device's groups that sets the flag.
    pub group_settings: Vec<Setting>,
    pub all_devices_setting: Option<Setting>,
    /// The firmware versions the flag is limited to. Empty is no firmware limit.
    pub firmware_limits: Vec<Limit>,
    /// The version the device last reported, `None` before it reports one.
    pub firmware_version: Option<String>,
    /// The protocol the device's agent last reported, which says which limits it can be
    /// sent and which firmware versions it matches to a range (IOF-98).
    pub protocol: Protocol,
}

/// The outcome for one device and one flag, with the reason an operator is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    /// The firmware doesn't declare the flag: left out of the set (IOF-13, IOF-14).
    Unsupported,
    /// Off and left out, as a deleted flag is: the flag is closed as dropped.
    Dropped,
    /// Off, and listed in the set as disabled.
    Disabled,
    /// Off and left out: the device's hardware revision is outside the flag's limits.
    OutsideHardwareLimits,
    /// Off and left out: the device reverted the flag and no retry exists.
    Reverted,
    /// The level's setting is on, but the device's firmware version is outside the flag's
    /// limits as its agent matches them, so the device runs it off (IOF-78, IOF-79, IOF-81).
    /// The set still lists the flag on with its limits, so the device enforces them after a
    /// firmware change, unless its agent can't be sent them (IOF-98).
    OutsideFirmwareLimits(Level),
    /// On, by this level.
    On(Level),
    /// Off, set by this level, or by nothing when `None`.
    Off(Option<Level>),
}

impl Resolution {
    /// The device runs the flag on.
    pub fn is_on(self) -> bool {
        matches!(self, Self::On(_))
    }

    /// The flag set lists the flag on, with its firmware limits, when its agent can be sent
    /// them ([`Protocol::carries`]).
    pub fn listed_on(self) -> bool {
        matches!(self, Self::On(_) | Self::OutsideFirmwareLimits(_))
    }
}

/// Resolves one flag on one device: the first step of the server design that matches
/// decides, then the firmware limits turn an on into off.
pub fn resolve(inputs: &Inputs) -> Resolution {
    if !inputs.declared {
        return Resolution::Unsupported;
    }
    if inputs.closed == Some(Outcome::Dropped) {
        return Resolution::Dropped;
    }
    if inputs.disabled {
        return Resolution::Disabled;
    }
    let hardware = inside(
        &inputs.hardware_limits,
        inputs.hardware_revision.as_deref(),
        |limit: &String, revision| limit == revision,
    );
    if !hardware {
        return Resolution::OutsideHardwareLimits;
    }
    if inputs.reverted_without_retry {
        return Resolution::Reverted;
    }
    let (setting, level) = match settings(inputs) {
        Some(decided) => decided,
        None => return Resolution::Off(None),
    };
    match setting {
        Setting::Off => Resolution::Off(Some(level)),
        Setting::On => {
            // An agent that can't be sent the limits doesn't get the flag, and one before
            // [2, 1] matches a range only to a firmware version of three numbers.
            let protocol = inputs.protocol;
            let firmware = protocol.carries(&inputs.firmware_limits)
                && inside(
                    &inputs.firmware_limits,
                    inputs.firmware_version.as_deref(),
                    |limit: &Limit, firmware| limit.admits_on(firmware, protocol),
                );
            if firmware {
                Resolution::On(level)
            } else {
                Resolution::OutsideFirmwareLimits(level)
            }
        }
    }
}

/// On for a flag closed as kept, what its freeze says for a frozen one, and else what its
/// settings say.
fn settings(inputs: &Inputs) -> Option<(Setting, Level)> {
    if inputs.closed == Some(Outcome::Kept) {
        return Some((Setting::On, Level::Closed));
    }
    if let Some(keeps) = inputs.frozen {
        let setting = if keeps { Setting::On } else { Setting::Off };
        return Some((setting, Level::Frozen));
    }
    decided(
        inputs.device_setting,
        inputs.missing_field,
        &inputs.group_settings,
        inputs.all_devices_setting,
    )
}

/// The device's own setting, then off for a missing field that must be known, then its
/// groups' (any off wins, IOF-11), then all devices'.
pub(crate) fn decided(
    device: Option<Setting>,
    missing_field: bool,
    groups: &[Setting],
    all_devices: Option<Setting>,
) -> Option<(Setting, Level)> {
    if let Some(setting) = device {
        return Some((setting, Level::Device));
    }
    if missing_field {
        return Some((Setting::Off, Level::MissingField));
    }
    if groups.contains(&Setting::Off) {
        return Some((Setting::Off, Level::Group));
    }
    if groups.contains(&Setting::On) {
        return Some((Setting::On, Level::Group));
    }
    all_devices.map(|setting| (setting, Level::AllDevices))
}
