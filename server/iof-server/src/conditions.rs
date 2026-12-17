//! The conditions that define a group by fields (IOF-256 to IOF-259, IOF-385): their forms
//! as the API takes and gives them, the one line each is typed as, and the order of
//! versions. Whether a device meets them is the database view `group_members`, and for the
//! groups an import has not made yet [`Test::met_by`], which says the same.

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

pub use iof_protocol::condition_version::{is_version, version_order};

/// What a condition asks of a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Test {
    Equals(String),
    NotEquals(String),
    In(Vec<String>),
    NotIn(Vec<String>),
    /// Starts with one of these, compared as text, case included.
    StartsWith(Vec<String>),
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
            Test::StartsWith(prefixes) => prefixes.iter().any(|one| value.starts_with(one)),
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
                    ("starts_with", None, Some(values), None, None) => Test::StartsWith(values),
                    ("at_least", Some(value), None, None, None) => Test::AtLeast(value),
                    ("below", Some(value), None, None, None) => Test::Below(value),
                    ("range", None, None, Some(min), Some(max)) => Test::Range(min, max),
                    _ => {
                        return Err("a condition's op is equals, not_equals, at_least or below \
                                    with a value, in, not_in or starts_with with values, or \
                                    range with min and max"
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
                 name not in a,b, name^=a,b, name>=version, name<version or name range MIN..MAX"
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
        } else if let Some(values) = rest.strip_prefix("^=") {
            Test::StartsWith(listed(values))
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
        let listed = matches!(
            self.test,
            Test::In(_) | Test::NotIn(_) | Test::StartsWith(_)
        );
        if operands.iter().any(|value| value.is_empty()) {
            return Err(if listed {
                format!("a listed value of the field \"{field}\" is empty")
            } else {
                format!("the value of the field \"{field}\" is empty")
            });
        }
        if operands
            .iter()
            .any(|value| value.chars().any(char::is_control))
        {
            return Err(format!(
                "the value of the field \"{field}\" must be text with no control characters"
            ));
        }
        // So a list reads back from its line as it was given.
        if listed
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
            Test::StartsWith(_) => "starts_with",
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
            Test::In(values) | Test::NotIn(values) | Test::StartsWith(values) => {
                values.iter().map(String::as_str).collect()
            }
            Test::Range(min, max) => vec![min, max],
        }
    }

    /// The condition of a stored row, or `None` for a row no condition was stored as.
    pub fn stored(field: Option<String>, op: &str, operands: &str) -> Option<Self> {
        let mut operands: Vec<String> = serde_json::from_str(operands).ok()?;
        let test = match op {
            "in" => Test::In(operands),
            "not_in" => Test::NotIn(operands),
            "starts_with" => Test::StartsWith(operands),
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
            Test::In(values) | Test::NotIn(values) | Test::StartsWith(values) => {
                object["values"] = json!(values);
            }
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
    fn a_prefix_is_text_case_included_and_holds_no_wildcard() {
        let test = Test::StartsWith(vec!["ups_".to_owned(), "1FT".to_owned()]);
        for (value, met) in [
            ("ups_eu", true),
            ("ups_", true),
            ("1FTX", true),
            ("upsx", false),
            ("UPS_EU", false),
            ("1ft", false),
            ("ups", false),
        ] {
            assert_eq!(test.met_by(value), met, "{value}");
        }
    }

    #[test]
    fn a_prefix_follows_the_rules_of_a_list() {
        for line in ["vin^=", "vin^=1FT,", "vin^=a,,b", "firmware.version^=1"] {
            assert!(Condition::parse(line).is_err(), "{line}");
        }
        let spaced = json!({"field": "vin", "op": "starts_with", "values": [" 1FT"]});
        assert!(Condition::given(spaced).is_err());
        let comma = json!({"field": "vin", "op": "starts_with", "values": ["1F,T"]});
        assert!(Condition::given(comma).is_err());
        let one = json!({"field": "vin", "op": "starts_with", "value": "1FT"});
        assert!(Condition::given(one).is_err());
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
                "vin^=1FT",
                json!({"field": "vin", "op": "starts_with", "values": ["1FT"]}),
            ),
            (
                "database^=ups_,ups%",
                json!({"field": "database", "op": "starts_with", "values": ["ups_", "ups%"]}),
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
