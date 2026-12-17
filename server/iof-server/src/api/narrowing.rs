//! Narrowing a flag's limits by others, so it may run only where both allow (IOF-369,
//! IOF-370). See "Narrowing limits" in `design/server.md`.

use super::{FirmwareLimit, Limits};
use crate::decision_hooks::reaches_older_agents;
use crate::resolve::{Limit, Version};

/// Why a narrowing is refused: what it would leave a flag nothing of to run on, or that it
/// would let agents before [2, 1] run a flag its limits keep off there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Emptied {
    Firmware,
    Hardware,
    Both,
    /// The flag's limits hold a range end an agent before [2, 1] can't be sent, so the flag
    /// is off on every such agent, and the narrowed ones hold none (IOF-98). A narrowing
    /// only moves devices toward off, so this is a change of limits to make instead.
    OlderAgents,
}

impl Emptied {
    /// Why narrowing the limits of `flag` is refused.
    pub(super) fn refusal(self, flag: &str) -> String {
        let what = match self {
            Self::Firmware => "no firmware version",
            Self::Hardware => "no hardware revision",
            Self::Both => "no firmware version and no hardware revision",
            Self::OlderAgents => {
                return format!(
                    "narrowing the limits of the flag \"{flag}\" would let agents before \
                     protocol version [2, 1] run it: they can't be sent its current limits, so \
                     it is off on them. Change its limits instead"
                );
            }
        };
        format!("narrowing the limits of the flag \"{flag}\" would leave it {what} to run on")
    }
}

impl Limits {
    /// These limits narrowed by `by`: each firmware version and hardware revision that both
    /// allow. An empty list allows any, so it takes the other's. Both must have passed
    /// [`Limits::rows`].
    pub(super) fn narrowed(&self, by: &Limits) -> Result<Limits, Emptied> {
        let firmware = narrowed_firmware(&self.firmware, &by.firmware);
        let hardware = narrowed_hardware(&self.hardware, &by.hardware);
        match (firmware, hardware) {
            (Some(firmware), Some(hardware)) => Ok(Limits { firmware, hardware }),
            (None, Some(_)) => Err(Emptied::Firmware),
            (Some(_), None) => Err(Emptied::Hardware),
            (None, None) => Err(Emptied::Both),
        }
    }

    /// The limits of a flag that exists narrowed by `by`, as [`Limits::narrowed`] narrows
    /// them, and refused when agents before [2, 1] could be sent the result but not these:
    /// they run the flag off now, so the narrowing would turn it on there. A new flag, made
    /// from a template, turns nothing on, so it narrows with [`Limits::narrowed`] alone.
    pub(super) fn narrowed_existing(&self, by: &Limits) -> Result<Limits, Emptied> {
        let narrowed = self.narrowed(by)?;
        if reaches_older_agents(&read(&self.firmware), &read(&narrowed.firmware)) {
            return Err(Emptied::OlderAgents);
        }
        Ok(narrowed)
    }
}

/// The firmware limits both lists allow, or `None` when they share no version.
fn narrowed_firmware(
    ours: &[FirmwareLimit],
    theirs: &[FirmwareLimit],
) -> Option<Vec<FirmwareLimit>> {
    if ours.is_empty() || theirs.is_empty() {
        return Some(if ours.is_empty() { theirs } else { ours }.to_vec());
    }
    let mut kept: Vec<FirmwareLimit> = Vec::new();
    let found = ours
        .iter()
        .flat_map(|one| theirs.iter().filter_map(move |other| both(one, other)));
    for limit in found {
        if kept.iter().any(|held| covers(held, &limit)) {
            continue;
        }
        kept.retain(|held| !covers(&limit, held));
        kept.push(limit);
    }
    (!kept.is_empty()).then_some(kept)
}

/// The hardware revisions both lists allow, or `None` when they share none.
fn narrowed_hardware(ours: &[String], theirs: &[String]) -> Option<Vec<String>> {
    if ours.is_empty() || theirs.is_empty() {
        return Some(if ours.is_empty() { theirs } else { ours }.to_vec());
    }
    let mut kept: Vec<String> = Vec::new();
    for revision in ours.iter().filter(|revision| theirs.contains(revision)) {
        if !kept.contains(revision) {
            kept.push(revision.clone());
        }
    }
    (!kept.is_empty()).then_some(kept)
}

/// The versions both limits allow, or `None` for none. An exact version stays where the
/// other admits it, so a version in any other form stays only where both name it exactly.
fn both(one: &FirmwareLimit, other: &FirmwareLimit) -> Option<FirmwareLimit> {
    match (&one.exact, &other.exact) {
        (Some(text), _) => admits(other, text).then(|| one.clone()),
        (None, Some(text)) => admits(one, text).then(|| other.clone()),
        (None, None) => {
            let min = end(&one.min, &other.min, std::cmp::max);
            let max = end(&one.max, &other.max, std::cmp::min);
            if let (Some(low), Some(high)) = (&min, &max)
                && version(low) > version(high)
            {
                return None;
            }
            Some(FirmwareLimit {
                exact: None,
                min,
                max,
            })
        }
    }
}

/// The end of two ranges' ends that `pick` chooses, keeping its text; an open end takes the
/// other.
fn end(
    one: &Option<String>,
    other: &Option<String>,
    pick: fn(Version, Version) -> Version,
) -> Option<String> {
    match (one, other) {
        (Some(a), Some(b)) => Some(if pick(version(a), version(b)) == version(a) {
            a.clone()
        } else {
            b.clone()
        }),
        (end, None) | (None, end) => end.clone(),
    }
}

/// Whether every version `inner` allows `outer` allows too.
fn covers(outer: &FirmwareLimit, inner: &FirmwareLimit) -> bool {
    match (&outer.exact, &inner.exact) {
        (_, Some(text)) => admits(outer, text),
        (Some(_), None) => false,
        (None, None) => {
            let low = |limit: &FirmwareLimit| limit.min.as_deref().map(version);
            let high = |limit: &FirmwareLimit| limit.max.as_deref().map(version);
            let from = match (low(outer), low(inner)) {
                (None, _) => true,
                (Some(_), None) => false,
                (Some(a), Some(b)) => a <= b,
            };
            let to = match (high(outer), high(inner)) {
                (None, _) => true,
                (Some(_), None) => false,
                (Some(a), Some(b)) => b <= a,
            };
            from && to
        }
    }
}

/// Whether `limit` admits the firmware version `text`, as a device's check-in reads it.
fn admits(limit: &FirmwareLimit, text: &str) -> bool {
    as_limit(limit).admits(text)
}

fn as_limit(limit: &FirmwareLimit) -> Limit {
    match &limit.exact {
        Some(exact) => Limit::Exact(exact.clone()),
        None => Limit::Range {
            min: limit.min.as_deref().map(version),
            max: limit.max.as_deref().map(version),
        },
    }
}

fn read(limits: &[FirmwareLimit]) -> Vec<Limit> {
    limits.iter().map(as_limit).collect()
}

/// A range end, which [`Limits::rows`] has checked is a version.
fn version(text: &str) -> Version {
    Version::parse(text).expect("a checked range end is a version")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exact(text: &str) -> FirmwareLimit {
        FirmwareLimit {
            exact: Some(text.to_owned()),
            min: None,
            max: None,
        }
    }

    fn range(min: Option<&str>, max: Option<&str>) -> FirmwareLimit {
        FirmwareLimit {
            exact: None,
            min: min.map(str::to_owned),
            max: max.map(str::to_owned),
        }
    }

    fn limits(firmware: Vec<FirmwareLimit>, hardware: &[&str]) -> Limits {
        Limits {
            firmware,
            hardware: hardware.iter().map(|one| (*one).to_owned()).collect(),
        }
    }

    #[test]
    fn no_limits_narrowed_by_others_takes_them_and_none_changes_nothing() {
        let some = limits(vec![range(Some("2.0.0"), None)], &["B"]);
        assert_eq!(Limits::default().narrowed(&some), Ok(some.clone()));
        assert_eq!(some.narrowed(&Limits::default()), Ok(some.clone()));
    }

    #[test]
    fn ranges_narrow_to_their_overlap() {
        let ours = limits(vec![range(Some("1.0.0"), Some("2.5.0"))], &[]);
        let theirs = limits(vec![range(Some("2.1.0"), None)], &[]);
        let both = limits(vec![range(Some("2.1.0"), Some("2.5.0"))], &[]);
        assert_eq!(ours.narrowed(&theirs), Ok(both.clone()));
        assert_eq!(theirs.narrowed(&ours), Ok(both));
    }

    #[test]
    fn a_range_inside_another_is_kept_whole() {
        let ours = limits(vec![range(Some("1.0.0"), None)], &[]);
        let theirs = limits(vec![range(Some("1.2.0"), Some("1.4.0"))], &[]);
        assert_eq!(ours.narrowed(&theirs), Ok(theirs));
    }

    #[test]
    fn a_single_version_stays_where_the_other_admits_it() {
        let ours = limits(vec![exact("1.5.0"), exact("3.0.0")], &[]);
        let theirs = limits(vec![range(Some("1.0.0"), Some("2.0.0"))], &[]);
        assert_eq!(
            ours.narrowed(&theirs),
            Ok(limits(vec![exact("1.5.0")], &[]))
        );
    }

    #[test]
    fn a_free_form_version_stays_only_where_both_name_it() {
        let ours = limits(vec![exact("nightly-7"), range(Some("1.0.0"), None)], &[]);
        let by_range = limits(vec![range(Some("1.2.0"), None)], &[]);
        assert_eq!(
            ours.narrowed(&by_range),
            Ok(limits(vec![range(Some("1.2.0"), None)], &[]))
        );
        let by_name = limits(vec![exact("nightly-7")], &[]);
        assert_eq!(ours.narrowed(&by_name), Ok(by_name.clone()));
    }

    #[test]
    fn what_another_part_already_allows_is_not_listed_twice() {
        let ours = limits(vec![range(Some("1.0.0"), None), exact("1.5.0")], &[]);
        let theirs = limits(vec![range(Some("1.2.0"), None), exact("1.5.0")], &[]);
        assert_eq!(
            ours.narrowed(&theirs),
            Ok(limits(vec![range(Some("1.2.0"), None)], &[]))
        );
    }

    #[test]
    fn ends_of_any_number_of_numbers_narrow_as_versions() {
        let ours = limits(vec![range(Some("38.30"), Some("38.40"))], &[]);
        let theirs = limits(vec![range(Some("38.30.0.5"), None)], &[]);
        assert_eq!(
            ours.narrowed(&theirs),
            Ok(limits(vec![range(Some("38.30.0.5"), Some("38.40"))], &[]))
        );
        let four = limits(vec![range(Some("1.2.3.4"), Some("1.2.3.9"))], &[]);
        let later = limits(vec![range(Some("1.2.4"), None)], &[]);
        assert_eq!(four.narrowed(&later), Err(Emptied::Firmware));
        // A missing number counts as 0, so 2.3 is in a range from 2.3.0.
        let single = limits(vec![exact("2.3")], &[]);
        let from = limits(vec![range(Some("2.3.0"), None)], &[]);
        assert_eq!(single.narrowed(&from), Ok(single.clone()));
        // A pre-release is in no range.
        let rc = limits(vec![exact("2.3.1-rc.1")], &[]);
        assert_eq!(rc.narrowed(&from), Err(Emptied::Firmware));
    }

    /// Limits an agent before [2, 1] can't be sent keep the flag off on every such agent,
    /// so a narrowing whose result it can be sent would turn the flag on there: refused.
    #[test]
    fn a_narrowing_that_older_agents_could_be_sent_where_before_they_could_not_is_refused() {
        let long = limits(vec![range(Some("1.0.0"), Some("1.2.3.4"))], &[]);
        let by = limits(vec![range(None, Some("1.2.0"))], &[]);
        assert_eq!(long.narrowed_existing(&by), Err(Emptied::OlderAgents));
        assert_eq!(
            Emptied::OlderAgents.refusal("new-radio"),
            "narrowing the limits of the flag \"new-radio\" would let agents before protocol \
             version [2, 1] run it: they can't be sent its current limits, so it is off on them. \
             Change its limits instead"
        );
        // A new flag from a template turns nothing on, so its limits narrow.
        assert_eq!(
            long.narrowed(&by),
            Ok(limits(vec![range(Some("1.0.0"), Some("1.2.0"))], &[]))
        );
        // A result with nothing to run on says so first.
        let later = limits(vec![range(Some("2.0"), None)], &[]);
        assert_eq!(long.narrowed_existing(&later), Err(Emptied::Firmware));
        // Still too long for them, or long only by zeros: narrowed.
        let still = limits(vec![range(None, Some("1.2.3.3"))], &[]);
        assert_eq!(
            long.narrowed_existing(&still),
            Ok(limits(vec![range(Some("1.0.0"), Some("1.2.3.3"))], &[]))
        );
        let zeros = limits(vec![range(Some("1.0.0.0"), None)], &[]);
        assert_eq!(
            zeros.narrowed(&by),
            Ok(limits(vec![range(Some("1.0.0.0"), Some("1.2.0"))], &[]))
        );
    }

    #[test]
    fn hardware_narrows_to_the_revisions_both_name() {
        let ours = limits(Vec::new(), &["A", "B", "C"]);
        let theirs = limits(Vec::new(), &["C", "B", "D"]);
        assert_eq!(ours.narrowed(&theirs), Ok(limits(Vec::new(), &["B", "C"])));
    }

    #[test]
    fn a_narrowing_that_leaves_nothing_names_what_is_empty() {
        let one_x = limits(vec![range(Some("1.0.0"), Some("1.99.99"))], &["A"]);
        let later = limits(vec![range(Some("2.1.0"), None)], &["A"]);
        assert_eq!(one_x.narrowed(&later), Err(Emptied::Firmware));
        let other_board = limits(Vec::new(), &["B"]);
        assert_eq!(one_x.narrowed(&other_board), Err(Emptied::Hardware));
        let neither = limits(vec![exact("2.2.0")], &["B"]);
        assert_eq!(one_x.narrowed(&neither), Err(Emptied::Both));
        assert_eq!(
            Emptied::Firmware.refusal("new-radio"),
            "narrowing the limits of the flag \"new-radio\" would leave it no firmware \
             version to run on"
        );
    }
}
