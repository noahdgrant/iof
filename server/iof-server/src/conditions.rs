//! The conditions that define a group by fields (IOF-256 to IOF-259): their forms as the API
//! takes and gives them, the one line each is typed as, and the order of versions.
//! Whether a device meets them is the database view `group_members`, and for the groups an
//! import has not made yet [`Test::met_by`], which says the same.

use std::cmp::Ordering;

use serde::Deserialize;
use serde_json::{Map, Value, json};

/// How a condition names the device's firmware version, which is no custom field: no
/// field's name holds a `.`.
pub const FIRMWARE_VERSION: &str = "firmware.version";

/// Whether a field can hold `value`: text that is not empty and has no control character.
pub fn is_value(value: &str) -> bool {
    !value.is_empty() && !value.chars().any(char::is_control)
}

/// The name of the database's collation of versions: see `version_order`.
pub const COLLATION: &str = "iof_version";

/// A version as a condition compares it (IOF-258): its numbers, each without the zeros it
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

/// Whether `text` is a version that a condition can compare.
pub fn is_version(text: &str) -> bool {
    Version::parse(text).is_some()
}

/// Orders two texts as versions (IOF-258): number by number from the left, as numbers, a
/// missing number counting as 0, then pre-releases as SemVer orders them. Build metadata is
/// left out. What is no version sorts below every version, so `x >= '0-0'`, the lowest
/// version, says that `x` is one.
pub fn version_order(a: &str, b: &str) -> Ordering {
    match (Version::parse(a), Version::parse(b)) {
        (Some(a), Some(b)) => a.order(&b),
        (a, b) => a.is_some().cmp(&b.is_some()),
    }
}

/// What a condition asks of a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Test {
    Equals(String),
    NotEquals(String),
    In(Vec<String>),
    NotIn(Vec<String>),
    AtLeast(String),
    Below(String),
    /// Both ends are in it, as in a flag's firmware limits.
    Range(String, String),
}

impl Test {
    /// Whether a field that has `value` passes. One with no value passes no test. What is no
    /// version sorts below every version, so it is neither at least one nor, here, below one.
    pub(crate) fn met_by(&self, value: &str) -> bool {
        match self {
            Test::Equals(wanted) => value == wanted,
            Test::NotEquals(other) => value != other,
            Test::In(values) => values.iter().any(|one| one == value),
            Test::NotIn(values) => values.iter().all(|one| one != value),
            Test::AtLeast(least) => version_order(value, least).is_ge(),
            Test::Below(end) => is_version(value) && version_order(value, end).is_lt(),
            Test::Range(min, max) => {
                version_order(value, min).is_ge() && version_order(value, max).is_le()
            }
        }
    }
}

/// One condition on a device: on a field, or on its firmware version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Condition {
    pub field: String,
    pub test: Test,
}

/// A condition as an object, with what its `op` takes.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Parts {
    field: String,
    op: String,
    value: Option<String>,
    values: Option<Vec<String>>,
    min: Option<String>,
    max: Option<String>,
}

fn name_byte(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
}

impl Condition {
    /// A condition as the API takes it: a line of text, or an object.
    pub fn given(given: Value) -> Result<Self, String> {
        match given {
            Value::String(line) => Self::parse(&line),
            object => {
                let parts: Parts = serde_json::from_value(object)
                    .map_err(|error| format!("a condition does not fit: {error}"))?;
                let test = match (
                    parts.op.as_str(),
                    parts.value,
                    parts.values,
                    parts.min,
                    parts.max,
                ) {
                    ("equals", Some(value), None, None, None) => Test::Equals(value),
                    ("not_equals", Some(value), None, None, None) => Test::NotEquals(value),
                    ("in", None, Some(values), None, None) => Test::In(values),
                    ("not_in", None, Some(values), None, None) => Test::NotIn(values),
                    ("at_least", Some(value), None, None, None) => Test::AtLeast(value),
                    ("below", Some(value), None, None, None) => Test::Below(value),
                    ("range", None, None, Some(min), Some(max)) => Test::Range(min, max),
                    _ => {
                        return Err("a condition's op is equals, not_equals, at_least or below \
                                    with a value, in or not_in with values, or range with min \
                                    and max"
                            .to_owned());
                    }
                };
                Self {
                    field: parts.field,
                    test,
                }
                .checked()
            }
        }
    }

    /// The condition one line says, such as `site!=oslo`. The values of a list are split at
    /// commas, and the spaces around each are dropped.
    pub fn parse(line: &str) -> Result<Self, String> {
        let bad = || {
            format!(
                "\"{line}\" is not a condition: give name=value, name!=value, name in a,b, \
                 name not in a,b, name>=version, name<version or name range MIN..MAX"
            )
        };
        let end = line.find(|c| !name_byte(c)).ok_or_else(bad)?;
        let (field, rest) = line.split_at(end);
        let listed = |values: &str| -> Vec<String> {
            values
                .split(',')
                .map(|value| value.trim().to_owned())
                .collect()
        };
        let text = str::to_owned;
        let test = if let Some(value) = rest.strip_prefix("!=") {
            Test::NotEquals(text(value))
        } else if let Some(value) = rest.strip_prefix(">=") {
            Test::AtLeast(text(value))
        } else if let Some(value) = rest.strip_prefix('<') {
            Test::Below(text(value))
        } else if let Some(value) = rest.strip_prefix('=') {
            Test::Equals(text(value))
        } else if let Some(values) = rest.strip_prefix(" in ") {
            Test::In(listed(values))
        } else if let Some(values) = rest.strip_prefix(" not in ") {
            Test::NotIn(listed(values))
        } else if let Some(range) = rest.strip_prefix(" range ") {
            let (min, max) = range.split_once("..").ok_or_else(bad)?;
            Test::Range(text(min), text(max))
        } else {
            return Err(bad());
        };
        if field.is_empty() {
            return Err(bad());
        }
        Self {
            field: field.to_owned(),
            test,
        }
        .checked()
    }

    /// Refuses a condition whose operands do not fit its test. Whether its field is
    /// defined, and marked as a version, is the project's to say.
    fn checked(self) -> Result<Self, String> {
        let field = &self.field;
        let operands = self.operands();
        if operands.is_empty() {
            return Err(format!("list at least one value of the field \"{field}\""));
        }
        if operands
            .iter()
            .any(|value| value.is_empty() || value.chars().any(char::is_control))
        {
            return Err(format!(
                "the value of the field \"{field}\" must be text with no control characters"
            ));
        }
        // So a list reads back from its line as it was given.
        if matches!(self.test, Test::In(_) | Test::NotIn(_))
            && operands
                .iter()
                .any(|value| value.contains(',') || value.trim() != *value)
        {
            return Err(format!(
                "a listed value of the field \"{field}\" has no comma and no space at either end"
            ));
        }
        if self.compares_versions() {
            if let Some(bad) = operands.iter().find(|version| !is_version(version)) {
                return Err(format!("\"{bad}\" is not a version"));
            }
            if let Test::Range(min, max) = &self.test
                && version_order(min, max) == Ordering::Greater
            {
                return Err(format!(
                    "the range {min} to {max} has its ends the wrong way round"
                ));
            }
        } else if field == FIRMWARE_VERSION {
            return Err(format!(
                "{FIRMWARE_VERSION} is only compared: with >=, < or a range"
            ));
        }
        Ok(self)
    }

    pub fn compares_versions(&self) -> bool {
        matches!(
            self.test,
            Test::AtLeast(_) | Test::Below(_) | Test::Range(..)
        )
    }

    /// The test's name, as the API and the database have it.
    pub fn op(&self) -> &'static str {
        match self.test {
            Test::Equals(_) => "equals",
            Test::NotEquals(_) => "not_equals",
            Test::In(_) => "in",
            Test::NotIn(_) => "not_in",
            Test::AtLeast(_) => "at_least",
            Test::Below(_) => "below",
            Test::Range(..) => "range",
        }
    }

    /// The values the test is against, a range's as its two ends.
    pub fn operands(&self) -> Vec<&str> {
        match &self.test {
            Test::Equals(value)
            | Test::NotEquals(value)
            | Test::AtLeast(value)
            | Test::Below(value) => vec![value],
            Test::In(values) | Test::NotIn(values) => values.iter().map(String::as_str).collect(),
            Test::Range(min, max) => vec![min, max],
        }
    }

    /// The condition of a stored row, or `None` for a row no condition was stored as.
    pub fn stored(field: Option<String>, op: &str, operands: &str) -> Option<Self> {
        let mut operands: Vec<String> = serde_json::from_str(operands).ok()?;
        let test = match op {
            "in" => Test::In(operands),
            "not_in" => Test::NotIn(operands),
            "range" => {
                let max = operands.pop()?;
                Test::Range(operands.pop()?, max)
            }
            _ => {
                let value = operands.pop()?;
                match op {
                    "equals" => Test::Equals(value),
                    "not_equals" => Test::NotEquals(value),
                    "at_least" => Test::AtLeast(value),
                    "below" => Test::Below(value),
                    _ => return None,
                }
            }
        };
        Some(Self {
            field: field.unwrap_or_else(|| FIRMWARE_VERSION.to_owned()),
            test,
        })
    }

    /// The object the API gives.
    pub fn object(&self) -> Value {
        let mut object = json!({"field": self.field, "op": self.op()});
        match &self.test {
            Test::In(values) | Test::NotIn(values) => object["values"] = json!(values),
            Test::Range(min, max) => {
                object["min"] = json!(min);
                object["max"] = json!(max);
            }
            _ => object["value"] = json!(self.operands()[0]),
        }
        object
    }
}

/// How a group's conditions read in its JSON and in the change log: as `match`, the values
/// by field, when each is that a different field equals a value and all must hold; as
/// `conditions`, with `any` when one is enough, otherwise. A group with none has `match`
/// empty.
pub fn shown(conditions: &[Condition], any: bool) -> Map<String, Value> {
    let mut equals = Map::new();
    let plain = !any
        && conditions.iter().all(|condition| match &condition.test {
            Test::Equals(value) => equals
                .insert(condition.field.clone(), json!(value))
                .is_none(),
            _ => false,
        });
    let mut shown = Map::new();
    if plain {
        shown.insert("match".to_owned(), Value::Object(equals));
    } else {
        let listed: Vec<Value> = conditions.iter().map(Condition::object).collect();
        shown.insert("conditions".to_owned(), json!(listed));
        if any {
            shown.insert("any".to_owned(), json!(true));
        }
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semantic_version_order_takes_in_pre_releases_and_leaves_build_metadata_out() {
        // The order SemVer 2.0.0 gives as its example, with what is no version first. The
        // tests of the server hold this and the database to a longer list.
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

    #[test]
    fn each_line_reads_as_its_condition_and_writes_back_the_same() {
        for (line, object) in [
            (
                "site=oslo",
                json!({"field": "site", "op": "equals", "value": "oslo"}),
            ),
            (
                "site=a=b!",
                json!({"field": "site", "op": "equals", "value": "a=b!"}),
            ),
            (
                "site!=oslo",
                json!({"field": "site", "op": "not_equals", "value": "oslo"}),
            ),
            (
                "site in oslo,new york",
                json!({"field": "site", "op": "in", "values": ["oslo", "new york"]}),
            ),
            (
                "site not in oslo",
                json!({"field": "site", "op": "not_in", "values": ["oslo"]}),
            ),
            (
                "firmware.version>=2.3.0-rc.1",
                json!({"field": "firmware.version", "op": "at_least", "value": "2.3.0-rc.1"}),
            ),
            (
                "build<3.0.0",
                json!({"field": "build", "op": "below", "value": "3.0.0"}),
            ),
            (
                "build range 1.0.0..2.0.0",
                json!({"field": "build", "op": "range", "min": "1.0.0", "max": "2.0.0"}),
            ),
        ] {
            let parsed = Condition::parse(line).unwrap();
            assert_eq!(parsed.object(), object, "{line}");
            assert_eq!(Condition::given(object).unwrap(), parsed);
        }
    }
}
