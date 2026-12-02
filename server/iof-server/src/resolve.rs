//! Works out one flag on one device. See "Resolving a device's flags" in
//! `design/server/v1.md`.

/// An operator's setting for a flag at one level. An unset setting is `None` where it is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    On,
    Off,
}

/// The level whose setting decided a flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Device,
    Group,
    AllDevices,
}

/// A firmware version of the form major.minor.patch, the only form a range compares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl Version {
    /// Reads exactly three dot-separated runs of digits. Any other text is not a `Version`
    /// and can match a limit only exactly.
    pub fn parse(text: &str) -> Option<Self> {
        let number = |part: &str| {
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            part.parse().ok()
        };
        let mut parts = text.split('.');
        let version = Self {
            major: number(parts.next()?)?,
            minor: number(parts.next()?)?,
            patch: number(parts.next()?)?,
        };
        parts.next().is_none().then_some(version)
    }
}

/// One entry in a flag's firmware limits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FirmwareLimit {
    /// Matches only this exact text (IOF-99).
    Exact(String),
    /// Matches a major.minor.patch version between the ends, both included. `None` leaves
    /// that end open (IOF-98).
    Range {
        min: Option<Version>,
        max: Option<Version>,
    },
}

impl FirmwareLimit {
    fn matches(&self, firmware: &str) -> bool {
        match self {
            Self::Exact(text) => text == firmware,
            Self::Range { min, max } => Version::parse(firmware).is_some_and(|version| {
                min.is_none_or(|min| min <= version) && max.is_none_or(|max| version <= max)
            }),
        }
    }
}

/// Whether `value` is inside `limits`. An empty list is no limit and admits anything, as a
/// flag with no rows in `flag_limits` has none. A device that hasn't reported the value is
/// outside any limit, so the flag stays off.
fn inside<T>(limits: &[T], value: Option<&str>, matches: impl Fn(&T, &str) -> bool) -> bool {
    limits.is_empty() || value.is_some_and(|value| limits.iter().any(|limit| matches(limit, value)))
}

/// What resolution reads for one device and one flag.
#[derive(Debug, Clone, Default)]
pub struct Inputs {
    /// The device's firmware declares the flag.
    pub declared: bool,
    pub killed: bool,
    /// The hardware revisions the flag is limited to. Empty is no hardware limit.
    pub hardware_limits: Vec<String>,
    /// The revision the device last reported, `None` before it reports one.
    pub hardware_revision: Option<String>,
    /// IoF knows the device reverted the flag, and no retry exists.
    pub reverted_without_retry: bool,
    pub device_setting: Option<Setting>,
    /// The setting of each of the device's groups that sets the flag.
    pub group_settings: Vec<Setting>,
    pub all_devices_setting: Option<Setting>,
    /// The firmware versions the flag is limited to. Empty is no firmware limit.
    pub firmware_limits: Vec<FirmwareLimit>,
    /// The version the device last reported, `None` before it reports one.
    pub firmware_version: Option<String>,
}

/// The outcome for one device and one flag, with the reason an operator is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    /// The firmware doesn't declare the flag: left out of the set (IOF-13, IOF-14).
    Unsupported,
    /// Off, and listed in the set as killed.
    Killed,
    /// Off and left out: the device's hardware revision is outside the flag's limits.
    OutsideHardwareLimits,
    /// Off and left out: the device reverted the flag and no retry exists.
    Reverted,
    /// The level's setting is on, but the device's firmware version is outside the flag's
    /// limits, so the device runs it off (IOF-78, IOF-79, IOF-81). The set still lists the
    /// flag on with its limits, so the device enforces them after a firmware change.
    OutsideFirmwareLimits(Level),
    /// On, set by this level.
    On(Level),
    /// Off, set by this level, or by nothing when `None`.
    Off(Option<Level>),
}

impl Resolution {
    /// The device runs the flag on.
    pub fn is_on(self) -> bool {
        matches!(self, Self::On(_))
    }

    /// The flag set lists the flag on, with its firmware limits.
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
    if inputs.killed {
        return Resolution::Killed;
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
            let firmware = inside(
                &inputs.firmware_limits,
                inputs.firmware_version.as_deref(),
                FirmwareLimit::matches,
            );
            if firmware {
                Resolution::On(level)
            } else {
                Resolution::OutsideFirmwareLimits(level)
            }
        }
    }
}

/// The device's own setting, then its groups' (any off wins, IOF-11), then all devices'.
fn settings(inputs: &Inputs) -> Option<(Setting, Level)> {
    if let Some(setting) = inputs.device_setting {
        return Some((setting, Level::Device));
    }
    let groups = &inputs.group_settings;
    if groups.contains(&Setting::Off) {
        return Some((Setting::Off, Level::Group));
    }
    if groups.contains(&Setting::On) {
        return Some((Setting::On, Level::Group));
    }
    inputs
        .all_devices_setting
        .map(|setting| (setting, Level::AllDevices))
}
