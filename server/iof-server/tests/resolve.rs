//! Resolution of one flag on one device: the precedence steps of the server design and
//! the firmware and hardware limits, each as a table of literal cases.

use Setting::{Off, On};
use iof_protocol::flag_set::Protocol;
use iof_server::resolve::{
    GroupSetting, Inputs, Level, Limit, Outcome, Resolution, Setting, Version, closed,
    group_setting_for, keeps_some_off, percentage, resolve, setting_for, takes_in,
};

/// Groups' settings of on and off, as a group's setting.
fn of_groups(settings: &[Setting]) -> Vec<GroupSetting> {
    settings.iter().map(|&setting| setting.into()).collect()
}

fn version(numbers: &[u64]) -> Version {
    Version::from_numbers(numbers.to_vec()).unwrap()
}

/// A range from `min` to `max`, each dot-separated numbers or `None` for an open end.
fn range(min: Option<&str>, max: Option<&str>) -> Limit {
    Limit::Range {
        min: min.map(|text| Version::parse(text).unwrap()),
        max: max.map(|text| Version::parse(text).unwrap()),
    }
}

fn exact(text: &str) -> Limit {
    Limit::Exact(text.to_owned())
}

/// The device's own setting, its groups' settings, all devices' setting, and the result.
type SettingsCase = (
    Option<Setting>,
    &'static [Setting],
    Option<Setting>,
    Resolution,
);

/// A declared flag with nothing set and no limits.
fn declared() -> Inputs {
    Inputs {
        declared: true,
        ..Inputs::default()
    }
}

/// IOF-9, IOF-10, IOF-11: every combination of the three levels of setting.
#[test]
fn settings_resolve_device_then_groups_then_all_devices() {
    #[rustfmt::skip]
    let cases: &[SettingsCase] = &[
        // The device's own setting wins over its groups and all devices (IOF-9).
        (Some(On),  &[],        None,      Resolution::On(Level::Device)),
        (Some(On),  &[],        Some(On),  Resolution::On(Level::Device)),
        (Some(On),  &[],        Some(Off), Resolution::On(Level::Device)),
        (Some(On),  &[On],      None,      Resolution::On(Level::Device)),
        (Some(On),  &[On],      Some(On),  Resolution::On(Level::Device)),
        (Some(On),  &[On],      Some(Off), Resolution::On(Level::Device)),
        (Some(On),  &[Off],     None,      Resolution::On(Level::Device)),
        (Some(On),  &[Off],     Some(On),  Resolution::On(Level::Device)),
        (Some(On),  &[Off],     Some(Off), Resolution::On(Level::Device)),
        (Some(On),  &[On, Off], None,      Resolution::On(Level::Device)),
        (Some(On),  &[On, Off], Some(On),  Resolution::On(Level::Device)),
        (Some(On),  &[On, Off], Some(Off), Resolution::On(Level::Device)),
        (Some(Off), &[],        None,      Resolution::Off(Some(Level::Device))),
        (Some(Off), &[],        Some(On),  Resolution::Off(Some(Level::Device))),
        (Some(Off), &[],        Some(Off), Resolution::Off(Some(Level::Device))),
        (Some(Off), &[On],      None,      Resolution::Off(Some(Level::Device))),
        (Some(Off), &[On],      Some(On),  Resolution::Off(Some(Level::Device))),
        (Some(Off), &[On],      Some(Off), Resolution::Off(Some(Level::Device))),
        (Some(Off), &[Off],     None,      Resolution::Off(Some(Level::Device))),
        (Some(Off), &[Off],     Some(On),  Resolution::Off(Some(Level::Device))),
        (Some(Off), &[Off],     Some(Off), Resolution::Off(Some(Level::Device))),
        (Some(Off), &[On, Off], None,      Resolution::Off(Some(Level::Device))),
        (Some(Off), &[On, Off], Some(On),  Resolution::Off(Some(Level::Device))),
        (Some(Off), &[On, Off], Some(Off), Resolution::Off(Some(Level::Device))),
        // A group's setting wins over all devices (IOF-10).
        (None,      &[On],      None,      Resolution::On(Level::Group)),
        (None,      &[On],      Some(On),  Resolution::On(Level::Group)),
        (None,      &[On],      Some(Off), Resolution::On(Level::Group)),
        (None,      &[On, On],  Some(Off), Resolution::On(Level::Group)),
        (None,      &[Off],     None,      Resolution::Off(Some(Level::Group))),
        (None,      &[Off],     Some(On),  Resolution::Off(Some(Level::Group))),
        (None,      &[Off],     Some(Off), Resolution::Off(Some(Level::Group))),
        // Groups that disagree give off, in either order (IOF-11).
        (None,      &[On, Off], None,      Resolution::Off(Some(Level::Group))),
        (None,      &[On, Off], Some(On),  Resolution::Off(Some(Level::Group))),
        (None,      &[Off, On], Some(On),  Resolution::Off(Some(Level::Group))),
        (None,      &[On, Off], Some(Off), Resolution::Off(Some(Level::Group))),
        // The all-devices setting, then nothing: off.
        (None,      &[],        Some(On),  Resolution::On(Level::AllDevices)),
        (None,      &[],        Some(Off), Resolution::Off(Some(Level::AllDevices))),
        (None,      &[],        None,      Resolution::Off(None)),
    ];
    for (device, groups, all, expected) in cases {
        let inputs = Inputs {
            device_setting: *device,
            group_settings: of_groups(groups),
            all_devices_setting: *all,
            ..declared()
        };
        assert_eq!(
            resolve(&inputs),
            *expected,
            "device {device:?}, groups {groups:?}, all devices {all:?}"
        );
    }
}

/// A flag on at every level, on a device inside every limit.
fn on_everywhere() -> Inputs {
    Inputs {
        declared: true,
        hardware_limits: vec!["B".to_owned()],
        hardware_revision: Some("B".to_owned()),
        device_setting: Some(On),
        group_settings: vec![GroupSetting::On],
        all_devices_setting: Some(On),
        firmware_limits: vec![range(Some("1.0.0"), Some("2.0.0"))],
        firmware_version: Some("1.5.0".to_owned()),
        ..Inputs::default()
    }
}

/// IOF-13, IOF-14, IOF-78, IOF-79, IOF-81 and the steps before the settings: what each
/// one gives on its own and which wins when two apply.
#[test]
fn steps_before_the_settings_win_in_order() {
    fn hardware_outside(i: &mut Inputs) {
        i.hardware_revision = Some("A".to_owned());
    }
    fn firmware_outside(i: &mut Inputs) {
        i.firmware_version = Some("2.0.1".to_owned());
    }
    fn undeclared(i: &mut Inputs) {
        i.declared = false;
    }
    fn disabled(i: &mut Inputs) {
        i.disabled = true;
    }
    fn reverted(i: &mut Inputs) {
        i.reverted_without_retry = true;
    }
    fn keeps(i: &mut Inputs) {
        i.frozen = Some(true);
    }
    fn left_out(i: &mut Inputs) {
        i.frozen = Some(false);
    }
    fn set_off(i: &mut Inputs) {
        i.device_setting = Some(Off);
    }

    type Change = fn(&mut Inputs);
    #[rustfmt::skip]
    let cases: Vec<(&str, Vec<Change>, Resolution)> = vec![
        ("inside every limit",             vec![],                                     Resolution::On(Level::Device)),
        // A frozen flag is on for the devices it keeps alone, whatever its settings say.
        ("frozen on it",                   vec![keeps as Change],                               Resolution::On(Level::Frozen)),
        ("frozen on it, set off",          vec![keeps as Change, set_off as Change],            Resolution::On(Level::Frozen)),
        ("frozen on others",               vec![left_out as Change],                            Resolution::Off(Some(Level::Frozen))),
        ("frozen on it and disabled",      vec![keeps as Change, disabled as Change],           Resolution::Disabled),
        ("frozen on it and reverted",      vec![keeps as Change, reverted as Change],           Resolution::Reverted),
        ("frozen on it, outside hardware", vec![keeps as Change, hardware_outside as Change],   Resolution::OutsideHardwareLimits),
        ("frozen on it, outside firmware", vec![keeps as Change, firmware_outside as Change],   Resolution::OutsideFirmwareLimits(Level::Frozen)),
        ("frozen on it and undeclared",    vec![keeps as Change, undeclared as Change],         Resolution::Unsupported),
        ("undeclared",                     vec![undeclared as Change],                          Resolution::Unsupported),
        ("undeclared and disabled",          vec![undeclared as Change, disabled as Change],                 Resolution::Unsupported),
        ("undeclared, outside both limits",vec![undeclared as Change, hardware_outside as Change, firmware_outside as Change], Resolution::Unsupported),
        ("disabled",                         vec![disabled as Change],                              Resolution::Disabled),
        ("disabled, outside hardware",       vec![disabled as Change, hardware_outside as Change],           Resolution::Disabled),
        ("disabled and reverted",            vec![disabled as Change, reverted as Change],                   Resolution::Disabled),
        ("disabled, outside firmware",       vec![disabled as Change, firmware_outside as Change],           Resolution::Disabled),
        ("outside hardware",               vec![hardware_outside as Change],                    Resolution::OutsideHardwareLimits),
        ("outside hardware, reverted",     vec![hardware_outside as Change, reverted as Change],         Resolution::OutsideHardwareLimits),
        ("outside both limits",            vec![hardware_outside as Change, firmware_outside as Change], Resolution::OutsideHardwareLimits),
        ("reverted",                       vec![reverted as Change],                            Resolution::Reverted),
        ("reverted, outside firmware",     vec![reverted as Change, firmware_outside as Change],         Resolution::Reverted),
        ("outside firmware",               vec![firmware_outside as Change],                    Resolution::OutsideFirmwareLimits(Level::Device)),
    ];
    for (name, changes, expected) in cases {
        let mut inputs = on_everywhere();
        for change in changes {
            change(&mut inputs);
        }
        assert_eq!(resolve(&inputs), expected, "{name}");
    }
}

/// IOF-14: a flag the firmware doesn't declare is unsupported even when nothing else is set.
#[test]
fn an_undeclared_flag_with_nothing_set_is_unsupported() {
    assert_eq!(resolve(&Inputs::default()), Resolution::Unsupported);
}

/// A flag's hardware limits, the device's revision, and the result. An empty list is no
/// hardware limit.
type HardwareCase = (&'static [&'static str], Option<&'static str>, Resolution);

#[test]
fn hardware_limits() {
    #[rustfmt::skip]
    let cases: &[HardwareCase] = &[
        (&[],           Some("A"), Resolution::On(Level::Device)),
        (&[],           None,      Resolution::On(Level::Device)),
        (&["A"],        Some("A"), Resolution::On(Level::Device)),
        (&["A", "B"],   Some("B"), Resolution::On(Level::Device)),
        (&["A"],        Some("B"), Resolution::OutsideHardwareLimits),
        (&["A"],        Some("a"), Resolution::OutsideHardwareLimits),
        // A device that hasn't reported its revision is outside any hardware limit.
        (&["A"],        None,      Resolution::OutsideHardwareLimits),
    ];
    for (limits, revision, expected) in cases {
        let inputs = Inputs {
            hardware_limits: limits.iter().map(|s| s.to_string()).collect(),
            hardware_revision: revision.map(str::to_owned),
            device_setting: Some(On),
            ..declared()
        };
        assert_eq!(
            resolve(&inputs),
            *expected,
            "{limits:?}, revision {revision:?}"
        );
    }
}

/// A flag's firmware limits, the device's version, and whether it is inside them. An empty
/// list is no firmware limit.
type FirmwareCase = (Vec<Limit>, Option<&'static str>, bool);

/// IOF-78, IOF-79, IOF-98, IOF-99: a flag set on is outside its firmware limits unless one
/// limit matches the device's version.
#[test]
fn firmware_limits() {
    let in_range = range(Some("1.2.0"), Some("1.4.0"));
    #[rustfmt::skip]
    let cases: Vec<FirmwareCase> = vec![
        (vec![],                                        Some("anything"), true),
        (vec![],                                        None,             true),
        // At and around each end of a range (IOF-98).
        (vec![in_range.clone()],                        Some("1.1.9"),    false),
        (vec![in_range.clone()],                        Some("1.2.0"),    true),
        (vec![in_range.clone()],                        Some("1.2.1"),    true),
        (vec![in_range.clone()],                        Some("1.3.99"),   true),
        (vec![in_range.clone()],                        Some("1.4.0"),    true),
        (vec![in_range.clone()],                        Some("1.4.1"),    false),
        (vec![in_range.clone()],                        Some("0.9.9"),    false),
        (vec![in_range.clone()],                        Some("2.0.0"),    false),
        // Each part compares as a number, not as text.
        (vec![range(Some("1.2.0"), Some("1.10.0"))],       Some("1.9.0"),  true),
        (vec![range(Some("1.2.0"), Some("1.10.0"))],       Some("1.10.0"), true),
        (vec![range(Some("1.2.0"), Some("1.10.0"))],       Some("1.11.0"), false),
        (vec![range(Some("1.2.0"), Some("1.10.0"))],       Some("01.09.000"), true),
        // Open ends.
        (vec![range(Some("1.2.0"), None)],            Some("1.1.9"),    false),
        (vec![range(Some("1.2.0"), None)],            Some("1.2.0"),    true),
        (vec![range(Some("1.2.0"), None)],            Some("99.0.0"),   true),
        (vec![range(None, Some("1.4.0"))],            Some("0.0.0"),    true),
        (vec![range(None, Some("1.4.0"))],            Some("1.4.0"),    true),
        (vec![range(None, Some("1.4.0"))],            Some("1.4.1"),    false),
        (vec![range(None, None)],                       Some("0.0.0"),    true),
        // Versions and ends of two, three and four numbers, a missing number counting as 0
        // (IOF-98).
        (vec![range(Some("38.30"), Some("38.40"))],   Some("38.29.99"),  false),
        (vec![range(Some("38.30"), Some("38.40"))],   Some("38.30"),     true),
        (vec![range(Some("38.30"), Some("38.40"))],   Some("38.30.0"),   true),
        (vec![range(Some("38.30"), Some("38.40"))],   Some("38.40.0.0"), true),
        (vec![range(Some("38.30"), Some("38.40"))],   Some("38.40.0.1"), false),
        (vec![range(Some("38.30"), Some("38.40"))],   Some("38.41"),     false),
        (vec![range(Some("1.2.3.4"), Some("1.2.3.9"))], Some("1.2.3"),   false),
        (vec![range(Some("1.2.3.4"), Some("1.2.3.9"))], Some("1.2.3.3"), false),
        (vec![range(Some("1.2.3.4"), Some("1.2.3.9"))], Some("1.2.3.4"), true),
        (vec![range(Some("1.2.3.4"), Some("1.2.3.9"))], Some("1.2.3.9"), true),
        (vec![range(Some("1.2.3.4"), Some("1.2.3.9"))], Some("1.2.3.10"), false),
        (vec![range(Some("1.2.3.4"), Some("1.2.3.9"))], Some("1.2.4"),   false),
        (vec![range(None, None)],                       Some("1.2"),      true),
        (vec![range(None, None)],                       Some("1.2.3.4"),  true),
        // A range matches only dot-separated numbers: a pre-release is listed exactly.
        (vec![range(None, None)],                       Some("dev-build"), false),
        (vec![range(Some("1.2.3"), None)],              Some("1.2.4-rc.1"), false),
        (vec![exact("1.2.4-rc.1")],                     Some("1.2.4-rc.1"), true),
        (vec![range(None, None)],                       Some("1.2."),     false),
        (vec![range(None, None)],                       Some("v1.2.3"),   false),
        (vec![range(None, None)],                       Some("1.2.3-rc1"), false),
        (vec![range(None, None)],                       Some("+1.2.3"),   false),
        (vec![range(None, None)],                       Some(" 1.2.3"),   false),
        (vec![range(None, None)],                       Some("1..3"),     false),
        (vec![range(None, None)],                       Some(""),         false),
        (vec![range(None, None)],                       Some("18446744073709551616.0.0"), false),
        // Any other form is listed exactly (IOF-99).
        (vec![exact("2024-r7")],                        Some("2024-r7"),  true),
        (vec![exact("2024-r7")],                        Some("2024-r8"),  false),
        (vec![exact("2024-r7")],                        Some("2024-R7"),  false),
        (vec![exact("1.2.3")],                          Some("1.2.3"),    true),
        (vec![exact("1.2.3")],                          Some("1.2.4"),    false),
        // Single versions and ranges together: any one matching is enough.
        (vec![exact("lab"), range(Some("2.0.0"), Some("2.0.5"))],       Some("lab"),   true),
        (vec![exact("lab"), range(Some("2.0.0"), Some("2.0.5"))],       Some("2.0.3"), true),
        (vec![exact("lab"), range(Some("2.0.0"), Some("2.0.5"))],       Some("1.0.0"), false),
        // A device that hasn't reported its version is outside any firmware limit.
        (vec![range(None, None)],                       None,             false),
    ];
    for (limits, firmware, inside) in cases {
        let inputs = Inputs {
            firmware_limits: limits.clone(),
            firmware_version: firmware.map(str::to_owned),
            device_setting: Some(On),
            protocol: Protocol::V2_1,
            ..declared()
        };
        let expected = if inside {
            Resolution::On(Level::Device)
        } else {
            Resolution::OutsideFirmwareLimits(Level::Device)
        };
        assert_eq!(
            resolve(&inputs),
            expected,
            "{limits:?}, version {firmware:?}"
        );
    }
}

/// IOF-78, IOF-81: outside the firmware limits, IoF names the level that set the flag on,
/// and a flag set off stays plainly off.
#[test]
fn outside_firmware_limits_names_the_level_that_set_it_on() {
    #[rustfmt::skip]
    let cases: &[SettingsCase] = &[
        (Some(On),  &[],    None,     Resolution::OutsideFirmwareLimits(Level::Device)),
        (None,      &[On],  None,     Resolution::OutsideFirmwareLimits(Level::Group)),
        (None,      &[],    Some(On), Resolution::OutsideFirmwareLimits(Level::AllDevices)),
        (Some(Off), &[On],  Some(On), Resolution::Off(Some(Level::Device))),
        (None,      &[],    None,     Resolution::Off(None)),
    ];
    for (device, groups, all, expected) in cases {
        let inputs = Inputs {
            device_setting: *device,
            group_settings: of_groups(groups),
            all_devices_setting: *all,
            firmware_limits: vec![exact("2.0.0")],
            firmware_version: Some("1.0.0".to_owned()),
            ..declared()
        };
        assert_eq!(
            resolve(&inputs),
            *expected,
            "{device:?}, {groups:?}, {all:?}"
        );
    }
}

/// IOF-13, IOF-78, IOF-79, IOF-81: disabling a flag, a hardware limit, an unretried revert or a
/// firmware limit keeps a flag off when a group or all devices set it on.
#[test]
fn a_group_or_all_devices_setting_never_beats_a_disable_a_limit_or_a_revert() {
    fn hardware_outside(i: &mut Inputs) {
        i.hardware_limits = vec!["A".to_owned()];
        i.hardware_revision = Some("B".to_owned());
    }
    fn firmware_outside(i: &mut Inputs) {
        i.firmware_limits = vec![exact("2.0.0")];
        i.firmware_version = Some("1.0.0".to_owned());
    }
    fn disabled(i: &mut Inputs) {
        i.disabled = true;
    }
    fn reverted(i: &mut Inputs) {
        i.reverted_without_retry = true;
    }

    type Change = fn(&mut Inputs);
    #[rustfmt::skip]
    let cases: Vec<(&[Setting], Option<Setting>, Change, Resolution)> = vec![
        (&[On], None,     disabled,           Resolution::Disabled),
        (&[On], Some(On), disabled,           Resolution::Disabled),
        (&[],   Some(On), disabled,           Resolution::Disabled),
        (&[On], None,     hardware_outside, Resolution::OutsideHardwareLimits),
        (&[On], Some(On), hardware_outside, Resolution::OutsideHardwareLimits),
        (&[],   Some(On), hardware_outside, Resolution::OutsideHardwareLimits),
        (&[On], None,     reverted,         Resolution::Reverted),
        (&[On], Some(On), reverted,         Resolution::Reverted),
        (&[],   Some(On), reverted,         Resolution::Reverted),
        (&[On], None,     firmware_outside, Resolution::OutsideFirmwareLimits(Level::Group)),
        (&[On], Some(On), firmware_outside, Resolution::OutsideFirmwareLimits(Level::Group)),
        (&[],   Some(On), firmware_outside, Resolution::OutsideFirmwareLimits(Level::AllDevices)),
    ];
    for (groups, all, change, expected) in cases {
        let mut inputs = Inputs {
            group_settings: of_groups(groups),
            all_devices_setting: all,
            ..declared()
        };
        change(&mut inputs);
        assert_eq!(resolve(&inputs), expected, "{inputs:?}");
    }
}

/// The unit's rule: no setting of on, the device's own or a group's or all devices', beats
/// disabling a flag, a hardware limit, an unretried revert or a firmware limit, over every
/// combination of the other inputs.
#[test]
fn a_device_setting_never_beats_a_disable_a_limit_or_a_revert() {
    let settings = [None, Some(On), Some(Off)];
    use GroupSetting::NotTakenIn;
    let groups: [&[GroupSetting]; 8] = [
        &[],
        &[GroupSetting::On],
        &[GroupSetting::Off],
        &[GroupSetting::On, GroupSetting::Off],
        &[GroupSetting::On, GroupSetting::On],
        &[NotTakenIn],
        &[GroupSetting::On, NotTakenIn],
        &[GroupSetting::Off, NotTakenIn],
    ];
    let hardware = [
        (vec![], false),
        (vec!["B".to_owned()], false),
        (vec!["A".to_owned()], true),
    ];
    let firmware = [
        (vec![], false),
        (vec![exact("1.0.0")], false),
        (vec![exact("9.9.9")], true),
    ];
    let mut checked = 0;
    let mut blocked_on = 0;
    for disabled in [false, true] {
        for reverted in [false, true] {
            for (missing_field, (hardware_limits, hardware_outside)) in [false, true]
                .into_iter()
                .flat_map(|missing| hardware.iter().map(move |limits| (missing, limits)))
            {
                for (firmware_limits, firmware_outside) in &firmware {
                    for device_setting in settings {
                        for group_settings in groups {
                            for all_devices_setting in settings {
                                let inputs = Inputs {
                                    declared: true,
                                    standing: false,
                                    closed: None,
                                    disabled,
                                    frozen: None,
                                    hardware_limits: hardware_limits.clone(),
                                    hardware_revision: Some("B".to_owned()),
                                    reverted_without_retry: reverted,
                                    missing_field,
                                    device_setting,
                                    group_settings: group_settings.to_vec(),
                                    all_devices_setting,
                                    firmware_limits: firmware_limits.clone(),
                                    firmware_version: Some("1.0.0".to_owned()),
                                    protocol: Protocol::V2_1,
                                };
                                let blocked =
                                    disabled || reverted || *hardware_outside || *firmware_outside;
                                // On when some level sets it on and nothing blocks it: the
                                // device's own setting, else off for a missing field that must be
                                // known, else the groups (any off wins, else any on), else all
                                // devices.
                                let set_on = match device_setting {
                                    Some(setting) => setting == On,
                                    None if missing_field => false,
                                    None if group_settings.is_empty() => {
                                        all_devices_setting == Some(On)
                                    }
                                    None => {
                                        !group_settings.contains(&GroupSetting::Off)
                                            && group_settings.contains(&GroupSetting::On)
                                    }
                                };
                                let resolution = resolve(&inputs);
                                assert_eq!(
                                    resolution.is_on(),
                                    set_on && !blocked,
                                    "{inputs:?} gave {resolution:?}"
                                );
                                if set_on && blocked {
                                    blocked_on += 1;
                                }
                                checked += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    assert_eq!(checked, 2 * 2 * 2 * 3 * 3 * 3 * 8 * 3);
    // 34 of the 72 combinations of settings set the flag on, and 24, those with the device's
    // own on, where a field is missing; 32 of the 36 of disabled, revert and limits block it.
    assert_eq!(blocked_on, (34 + 24) * 32);
}

/// A group's setting holds off devices that may be its own unless it turns all of them on.
#[test]
fn only_on_and_100_percent_keep_no_device_off() {
    for (value, expected) in [
        ("on", false),
        ("100%", false),
        ("off", true),
        ("0%", true),
        ("99%", true),
        ("0100%", true),
    ] {
        assert_eq!(keeps_some_off(value), expected, "{value}");
    }
}

/// What a device runs, and what its flag set lists on with the flag's firmware limits for
/// the device to enforce (IOF-80).
#[test]
fn what_runs_and_what_the_set_lists_on() {
    #[rustfmt::skip]
    let cases = [
        (Resolution::Unsupported,                               false, false),
        (Resolution::Disabled,                                    false, false),
        (Resolution::OutsideHardwareLimits,                     false, false),
        (Resolution::Reverted,                                  false, false),
        (Resolution::OutsideFirmwareLimits(Level::Group),       false, true),
        (Resolution::On(Level::AllDevices),                     true,  true),
        (Resolution::Off(Some(Level::Device)),                  false, false),
        (Resolution::Off(None),                                 false, false),
    ];
    for (resolution, on, listed) in cases {
        assert_eq!(resolution.is_on(), on, "{resolution:?} runs");
        assert_eq!(resolution.listed_on(), listed, "{resolution:?} listed");
    }
}

/// IOF-81, IOF-98: an agent before [2, 1] runs a flag off where it can't be sent the
/// flag's limits, or where its firmware version is not three numbers and so matches no
/// range, and resolution says so.
#[test]
fn firmware_limits_as_an_older_agent_matches_them() {
    #[rustfmt::skip]
    let cases: Vec<(Vec<Limit>, &str, bool, bool)> = vec![
        // Limits, firmware, inside for an agent before [2, 1], and at [2, 1].
        (vec![range(Some("1.2.3.4"), None)],  "2.0.0",     false, true),
        (vec![range(Some("38.0"), None)],     "38.30",     false, true),
        (vec![range(Some("38.0"), None)],     "38.30.0",   true,  true),
        (vec![range(Some("1.2.3.0"), None)],  "1.2.3",     true,  true),
        (vec![exact("38.30")],                "38.30",     true,  true),
        (vec![exact("38.30"), range(Some("1.2.3.4"), None)], "38.30", false, true),
        (vec![],                              "38.30",     true,  true),
    ];
    for (limits, firmware, older, newer) in cases {
        for (protocol, inside) in [
            (Protocol::V1, older),
            (Protocol::V2, older),
            (Protocol::V2_1, newer),
        ] {
            let inputs = Inputs {
                firmware_limits: limits.clone(),
                firmware_version: Some(firmware.to_owned()),
                device_setting: Some(On),
                protocol,
                ..declared()
            };
            let expected = if inside {
                Resolution::On(Level::Device)
            } else {
                Resolution::OutsideFirmwareLimits(Level::Device)
            };
            assert_eq!(
                resolve(&inputs),
                expected,
                "{limits:?}, version {firmware}, {protocol:?}"
            );
        }
    }
}

#[test]
fn version_parse() {
    #[rustfmt::skip]
    let cases = [
        ("1.2.3",      Some(version(&[1, 2, 3]))),
        ("0.0.0",      Some(version(&[0, 0, 0]))),
        ("10.20.30",   Some(version(&[10, 20, 30]))),
        ("18446744073709551615.0.0", Some(version(&[u64::MAX, 0, 0]))),
        ("18446744073709551616.0.0", None),
        ("1.2",        Some(version(&[1, 2]))),
        ("1.2.3.4",    Some(version(&[1, 2, 3, 4]))),
        ("7",          Some(version(&[7]))),
        ("1.2.3-rc.1", None),
        ("1.2.-3",     None),
        ("1.2.3 ",     None),
        ("a.b.c",      None),
        ("",           None),
    ];
    for (text, expected) in cases {
        assert_eq!(Version::parse(text), expected, "{text:?}");
    }
}

/// The devices `d1` to `d10` a percentage of `flag` takes in.
fn slice(flag: &str, share: u8) -> Vec<String> {
    (1..=10)
        .map(|n| format!("d{n}"))
        .filter(|device| takes_in(flag, device, share))
        .collect()
}

/// IOF-180: the devices taken in follow from the device's ID and the flag's name alone, so
/// they are the same after a restart. The expected buckets were worked out apart from this
/// code: SHA-256 of the flag name's length in four bytes, the name and the device ID, its
/// first eight bytes as a number, modulo 100.
#[test]
fn a_percentage_takes_in_the_same_devices_every_time() {
    // new_ui: d1 29, d2 13, d3 26, d4 28, d5 6, d6 66, d7 30, d8 2, d9 14, d10 73.
    assert_eq!(slice("new_ui", 29), ["d2", "d3", "d4", "d5", "d8", "d9"]);
    assert_eq!(
        slice("new_ui", 30),
        ["d1", "d2", "d3", "d4", "d5", "d8", "d9"]
    );
    // The boundary between the name and the ID is part of what is hashed: 4 and 30.
    assert!(takes_in("ab", "c", 5));
    assert!(!takes_in("a", "bc", 30));
    assert!(takes_in("a", "bc", 31));
}

/// IOF-180: two flags at one percentage take in different devices.
#[test]
fn two_flags_at_one_percentage_take_in_different_devices() {
    assert_eq!(
        slice("new_ui", 30),
        ["d1", "d2", "d3", "d4", "d5", "d8", "d9"]
    );
    assert_eq!(slice("new_radio", 30), ["d2", "d4", "d10"]);
}

/// IOF-181: raising a percentage keeps every device already in. 0% takes in none and 100%
/// takes in every one.
#[test]
fn raising_a_percentage_keeps_every_device_already_in() {
    let devices: Vec<String> = (0..500).map(|n| format!("sensor-{n}")).collect();
    let mut before: Vec<&String> = Vec::new();

    for share in 0..=100 {
        let now: Vec<&String> = devices
            .iter()
            .filter(|device| takes_in("new_ui", device, share))
            .collect();
        assert!(
            before.iter().all(|device| now.contains(device)),
            "{share}% dropped a device"
        );
        if share == 0 {
            assert!(now.is_empty());
        }
        before = now;
    }

    assert_eq!(before.len(), 500);
}

#[test]
fn a_percentage_is_a_whole_number_from_0_to_100_written_one_way() {
    for (text, share) in [("0%", 0), ("5%", 5), ("25%", 25), ("100%", 100)] {
        assert_eq!(percentage(text), Some(share), "{text}");
    }
    for text in [
        "", "%", "25", "on", "101%", "256%", "1000%", "-1%", "+5%", "05%", "00%", "5.5%", " 5%",
        "5 %", "5%%",
    ] {
        assert_eq!(percentage(text), None, "{text:?}");
    }
}

/// IOF-57: a percentage comes to on or off for each device of its target. A value that is
/// none of the three is off, the safe state.
#[test]
fn a_stored_setting_comes_to_on_or_off_on_one_device() {
    assert_eq!(setting_for("on", "new_ui", "d1"), On);
    assert_eq!(setting_for("off", "new_ui", "d1"), Off);
    // d1 is bucket 29 of new_ui.
    assert_eq!(setting_for("30%", "new_ui", "d1"), On);
    assert_eq!(setting_for("29%", "new_ui", "d1"), Off);
    assert_eq!(setting_for("101%", "new_ui", "d1"), Off);
}

/// IOF-57: a group's percentage turns the flag on for a member it takes in, and is not
/// taken in, not off, for the others. A value that is none of the three is off.
#[test]
fn a_groups_stored_setting_on_one_device() {
    assert_eq!(group_setting_for("on", "new_ui", "d1"), GroupSetting::On);
    assert_eq!(group_setting_for("off", "new_ui", "d1"), GroupSetting::Off);
    // d1 is bucket 29 of new_ui.
    assert_eq!(group_setting_for("30%", "new_ui", "d1"), GroupSetting::On);
    assert_eq!(
        group_setting_for("29%", "new_ui", "d1"),
        GroupSetting::NotTakenIn
    );
    assert_eq!(
        group_setting_for("0%", "new_ui", "d1"),
        GroupSetting::NotTakenIn
    );
    assert_eq!(group_setting_for("101%", "new_ui", "d1"), GroupSetting::Off);
}

/// IOF-57, IOF-11: a device in a group at on, at off or at a percentage, and in another
/// group at a percentage that does or does not take it in, under all devices unset, on and at
/// a percentage. A percentage that does not take the device in leaves it to its other groups,
/// and a group at a percentage that takes it in for none keeps all devices from deciding.
#[test]
fn a_groups_percentage_leaves_a_device_it_does_not_take_in_to_its_other_groups() {
    // d1 is bucket 29 of new_ui: 30% takes it in, 29% and 0% do not.
    #[rustfmt::skip]
    let cases: &[(&[&str], Option<&str>, bool)] = &[
        // A group at on, with a percentage that takes the device in or does not: on.
        (&["on", "30%"],  None,         true),
        (&["on", "29%"],  None,         true),
        (&["on", "0%"],   None,         true),
        (&["on", "29%"],  Some("on"),   true),
        (&["on", "29%"],  Some("off"),  true),
        (&["on", "29%"],  Some("30%"),  true),
        (&["on", "29%"],  Some("29%"),  true),
        // A group at off wins, whatever the percentage (IOF-11).
        (&["off", "30%"], None,         false),
        (&["off", "29%"], None,         false),
        (&["off", "30%"], Some("on"),   false),
        (&["off", "30%"], Some("30%"),  false),
        // Two percentages: on when either takes the device in.
        (&["30%", "29%"], None,         true),
        (&["29%", "30%"], Some("off"),  true),
        (&["29%", "30%"], Some("29%"),  true),
        (&["29%", "0%"],  None,         false),
        // Taken in by none of its groups: off, and all devices does not decide.
        (&["29%", "0%"],  Some("on"),   false),
        (&["29%", "0%"],  Some("30%"),  false),
        (&["29%"],        Some("on"),   false),
        (&["0%"],         Some("100%"), false),
        // With no group setting, all devices decide.
        (&[],             Some("on"),   true),
        (&[],             Some("30%"),  true),
        (&[],             Some("29%"),  false),
    ];
    for (groups, all, on) in cases {
        let inputs = Inputs {
            group_settings: groups
                .iter()
                .map(|value| group_setting_for(value, "new_ui", "d1"))
                .collect(),
            all_devices_setting: all.map(|value| setting_for(value, "new_ui", "d1")),
            ..declared()
        };
        let resolution = resolve(&inputs);
        assert_eq!(resolution.is_on(), *on, "groups {groups:?}, all {all:?}");
        let level = if groups.is_empty() {
            Level::AllDevices
        } else {
            Level::Group
        };
        let expected = if *on {
            Resolution::On(level)
        } else {
            Resolution::Off(Some(level))
        };
        assert_eq!(resolution, expected, "groups {groups:?}, all {all:?}");
    }
}

/// IOF-265: nothing turns a flag closed as dropped on, a device's own setting included, and
/// it is left out of the set rather than listed as disabled.
#[test]
fn a_flag_closed_as_dropped_is_off_whatever_its_settings_say() {
    for disabled in [false, true] {
        let inputs = Inputs {
            declared: true,
            closed: Some(Outcome::Dropped),
            disabled,
            device_setting: Some(On),
            group_settings: vec![GroupSetting::On],
            all_devices_setting: Some(On),
            ..Inputs::default()
        };

        let resolution = resolve(&inputs);

        assert_eq!(resolution, Resolution::Dropped);
        assert!(!resolution.is_on());
        assert!(!resolution.listed_on());
    }
}

/// IOF-265: a flag closed as kept is on whatever its settings say, and only what turns any
/// flag off turns it off.
#[test]
fn a_flag_closed_as_kept_is_on_unless_disabled_reverted_or_outside_its_limits() {
    let kept = Inputs {
        declared: true,
        closed: Some(Outcome::Kept),
        hardware_revision: Some("B".to_owned()),
        firmware_version: Some("1.0.0".to_owned()),
        ..Inputs::default()
    };
    for setting in [None, Some(On), Some(Off)] {
        for group_settings in [vec![], of_groups(&[On, Off])] {
            let inputs = Inputs {
                device_setting: setting,
                group_settings,
                all_devices_setting: setting,
                ..kept.clone()
            };
            let resolution = resolve(&inputs);
            assert_eq!(resolution, Resolution::On(Level::Closed), "{inputs:?}");
            assert!(resolution.is_on() && resolution.listed_on());
        }
    }
    let cases = [
        (
            Inputs {
                declared: false,
                ..kept.clone()
            },
            Resolution::Unsupported,
        ),
        (
            Inputs {
                disabled: true,
                ..kept.clone()
            },
            Resolution::Disabled,
        ),
        (
            Inputs {
                hardware_limits: vec!["A".to_owned()],
                ..kept.clone()
            },
            Resolution::OutsideHardwareLimits,
        ),
        (
            Inputs {
                reverted_without_retry: true,
                ..kept.clone()
            },
            Resolution::Reverted,
        ),
        (
            Inputs {
                firmware_limits: vec![exact("9.9.9")],
                ..kept.clone()
            },
            Resolution::OutsideFirmwareLimits(Level::Closed),
        ),
    ];
    for (inputs, expected) in cases {
        assert_eq!(resolve(&inputs), expected);
    }
}

#[test]
fn a_stored_state_the_server_does_not_know_is_read_as_dropped() {
    assert_eq!(closed("active"), None);
    assert_eq!(closed("kept"), Some(Outcome::Kept));
    assert_eq!(closed("dropped"), Some(Outcome::Dropped));
    assert_eq!(closed("frozen"), Some(Outcome::Dropped));
}

/// IOF-400: a device a standing exclusion holds gets the flag off before every step but the
/// flag not being declared, whatever turns it on otherwise.
#[test]
fn a_standing_exclusion_keeps_a_device_off_before_every_other_step() {
    let held = |inputs: Inputs| Inputs {
        standing: true,
        ..inputs
    };
    let standing = Resolution::Off(Some(Level::Standing));
    let cases: Vec<(&str, Inputs)> = vec![
        (
            "its own setting on",
            Inputs {
                device_setting: Some(On),
                ..declared()
            },
        ),
        (
            "a group on",
            Inputs {
                group_settings: of_groups(&[On]),
                ..declared()
            },
        ),
        (
            "all devices on",
            Inputs {
                all_devices_setting: Some(On),
                ..declared()
            },
        ),
        (
            "closed as kept",
            Inputs {
                closed: closed("kept"),
                ..declared()
            },
        ),
        (
            "a freeze that keeps it",
            Inputs {
                frozen: Some(true),
                ..declared()
            },
        ),
        (
            "100% of all devices",
            Inputs {
                all_devices_setting: Some(setting_for("100%", "radio", "d1")),
                ..declared()
            },
        ),
        (
            "100% of a group",
            Inputs {
                group_settings: vec![group_setting_for("100%", "radio", "d1")],
                ..declared()
            },
        ),
        (
            "closed as dropped",
            Inputs {
                closed: closed("dropped"),
                ..declared()
            },
        ),
        (
            "disabled",
            Inputs {
                disabled: true,
                ..declared()
            },
        ),
        (
            "reverted",
            Inputs {
                reverted_without_retry: true,
                ..declared()
            },
        ),
    ];
    for (case, inputs) in cases {
        assert_eq!(resolve(&held(inputs)), standing, "{case}");
    }
    let undeclared = Inputs {
        standing: true,
        device_setting: Some(On),
        ..Inputs::default()
    };
    assert_eq!(resolve(&undeclared), Resolution::Unsupported);
}
