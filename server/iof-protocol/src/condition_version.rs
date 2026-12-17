//! The order of versions that a group's conditions compare by (IOF-258), shared by the
//! server and the `iof` tool: one or more numbers joined by `.`, compared number by number
//! as numbers, a missing number counting as 0, then a pre-release as SemVer 2.0.0 orders it.
//! Build metadata is left out, and every semantic version keeps its SemVer order. See
//! `design/fields.md`, "Groups defined by fields".
//!
//! A flag's firmware limits have a rule of their own, [`crate::flag_set::Version`], for what
//! the agent compares: numbers that each fit 64 bits, and no pre-release, which a limit
//! matches only exactly.

use core::cmp::Ordering;

/// A version as this order compares it: its numbers, each without the zeros it
/// starts with, and with the numbers that are 0 at the end left out, then the identifiers
/// of its pre-release. Build metadata is left out.
struct Version<'a> {
    numbers: Vec<&'a str>,
    pre_release: Vec<&'a str>,
}

/// Whether an identifier of a pre-release or build metadata is made of what SemVer allows.
fn identifier(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// Orders two whole numbers of any number of digits, neither starting with a zero.
fn number_order(a: &str, b: &str) -> Ordering {
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

impl<'a> Version<'a> {
    /// One or more numbers joined by `.`, then a pre-release and build metadata as SemVer
    /// 2.0.0 writes them.
    fn parse(text: &'a str) -> Option<Self> {
        let (rest, build) = match text.split_once('+') {
            Some((rest, build)) => (rest, Some(build)),
            None => (text, None),
        };
        if build.is_some_and(|build| !build.split('.').all(identifier)) {
            return None;
        }
        let (numbers, pre_release) = match rest.split_once('-') {
            Some((numbers, pre_release)) => (numbers, Some(pre_release)),
            None => (rest, None),
        };
        let mut kept = Vec::new();
        for number in numbers.split('.') {
            if !digits(number) {
                return None;
            }
            kept.push(number.trim_start_matches('0'));
        }
        while kept.last().is_some_and(|number| number.is_empty()) {
            kept.pop();
        }
        let pre_release: Vec<&str> =
            pre_release.map_or_else(Vec::new, |pre| pre.split('.').collect());
        let numeric_with_zero =
            |part: &&str| digits(part) && part.len() > 1 && part.starts_with('0');
        if pre_release
            .iter()
            .any(|part| !identifier(part) || numeric_with_zero(part))
        {
            return None;
        }
        Some(Self {
            numbers: kept,
            pre_release,
        })
    }

    fn order(&self, other: &Self) -> Ordering {
        // With the zeros at the end left out, a version that has more numbers is the later.
        let numbers = self
            .numbers
            .iter()
            .zip(&other.numbers)
            .map(|(a, b)| number_order(a, b))
            .find(|order| order.is_ne())
            .unwrap_or_else(|| self.numbers.len().cmp(&other.numbers.len()));
        numbers.then_with(
            || match (self.pre_release.is_empty(), other.pre_release.is_empty()) {
                (true, true) => Ordering::Equal,
                // A release is after its pre-releases.
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self
                    .pre_release
                    .iter()
                    .zip(&other.pre_release)
                    .map(|(a, b)| match (digits(a), digits(b)) {
                        (true, true) => number_order(a, b),
                        (true, false) => Ordering::Less,
                        (false, true) => Ordering::Greater,
                        (false, false) => a.cmp(b),
                    })
                    .find(|order| order.is_ne())
                    .unwrap_or_else(|| self.pre_release.len().cmp(&other.pre_release.len())),
            },
        )
    }
}

/// Whether `text` is a version: one or more numbers joined by `.`, then a pre-release and
/// build metadata as SemVer 2.0.0 writes them.
pub fn is_version(text: &str) -> bool {
    Version::parse(text).is_some()
}

/// Orders two texts as versions: number by number from the left, as numbers, a
/// missing number counting as 0, then pre-releases as SemVer orders them. Build metadata is
/// left out. What is no version sorts below every version, so `x >= '0-0'`, the lowest
/// version, says that `x` is one.
pub fn version_order(a: &str, b: &str) -> Ordering {
    match (Version::parse(a), Version::parse(b)) {
        (Some(a), Some(b)) => a.order(&b),
        (a, b) => a.is_some().cmp(&b.is_some()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semantic_version_order_takes_in_pre_releases_and_leaves_build_metadata_out() {
        // The order SemVer 2.0.0 gives as its example, with what is no version first. The
        // server's tests hold this and its databases to a longer list.
        let ascending = [
            "nightly",
            "0.0.0-0",
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
        ];
        for pair in ascending.windows(2) {
            assert_eq!(version_order(pair[0], pair[1]), Ordering::Less, "{pair:?}");
            assert_eq!(version_order(pair[1], pair[0]), Ordering::Greater);
        }
        assert_eq!(version_order("1.0.0+a", "1.0.0+b"), Ordering::Equal);
        assert_eq!(version_order("nightly", "v1.0.0"), Ordering::Equal);
    }

    #[test]
    fn dotted_numbers_compare_as_numbers_and_a_missing_one_is_zero() {
        assert_eq!(version_order("2.3", "2.3.0"), Ordering::Equal);
        assert_eq!(version_order("2024.01", "2024.1"), Ordering::Equal);
        assert_eq!(version_order("1.10", "1.9"), Ordering::Greater);
        assert_eq!(version_order("1.2.3.4", "1.2.3"), Ordering::Greater);
        assert_eq!(version_order("38.30-rc.1", "38.30.0"), Ordering::Less);
    }

    /// Every pair of a generated set of semantic versions keeps the order SemVer gives it.
    #[test]
    fn every_semantic_version_keeps_its_semver_order() {
        let numbers = ["0", "1", "2", "10", "18446744073709551615"];
        let pre_releases = [
            "",
            "-0",
            "-1",
            "-10",
            "-1.0",
            "-alpha",
            "-alpha.1",
            "-alpha.beta",
            "-alpha-1",
            "-beta.2",
            "-beta.11",
            "-rc.1",
            "--",
            "-Beta",
            "-0a",
        ];
        let mut versions = Vec::new();
        for major in numbers {
            for minor in &numbers[..4] {
                for patch in &numbers[..4] {
                    for pre_release in pre_releases {
                        versions.push(format!("{major}.{minor}.{patch}{pre_release}"));
                    }
                }
            }
        }
        versions.push("1.2.3+b.7".to_owned());
        versions.push("1.2.3-rc.1+001".to_owned());
        let parsed: Vec<semver::Version> = versions
            .iter()
            .map(|version| semver::Version::parse(version).unwrap())
            .collect();
        for (a, a_semver) in versions.iter().zip(&parsed) {
            assert!(is_version(a), "{a}");
            for (b, b_semver) in versions.iter().zip(&parsed) {
                assert_eq!(
                    version_order(a, b),
                    a_semver.cmp_precedence(b_semver),
                    "{a} and {b}"
                );
            }
        }
    }
}
