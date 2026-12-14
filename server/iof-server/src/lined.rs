//! JSON whose values know the line they start on, so a refusal can name it.

use std::collections::HashSet;

use serde::de::{DeserializeOwned, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::value::RawValue;

/// Why something in the text is refused, and on which line, counted from 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub line: usize,
    pub message: String,
}

impl Refusal {
    pub fn new(line: usize, message: impl Into<String>) -> Self {
        Self {
            line,
            message: message.into(),
        }
    }

    /// `serde_json`'s error in a text that starts on `first`, without the position it
    /// gives in that text.
    fn within(first: usize, error: &serde_json::Error) -> Self {
        let text = error.to_string();
        let message = text
            .rsplit_once(" at line ")
            .map_or(text.as_str(), |(message, _)| message);
        // The line is 0 for an error of no place in the text.
        Self::new(first + error.line().saturating_sub(1), message)
    }
}

/// A text, and where its lines end.
pub struct Text<'a> {
    text: &'a str,
    ends: Vec<usize>,
}

impl<'a> Text<'a> {
    pub fn new(text: &'a str) -> Self {
        Self {
            text,
            ends: text.match_indices('\n').map(|(at, _)| at).collect(),
        }
    }

    /// The text of `bytes`, or the line of the first byte that is not UTF-8.
    pub fn of(bytes: &'a [u8]) -> Result<Self, Refusal> {
        match std::str::from_utf8(bytes) {
            Ok(text) => Ok(Self::new(text)),
            Err(error) => {
                let before = &bytes[..error.valid_up_to()];
                let line = 1 + before.iter().filter(|byte| **byte == b'\n').count();
                Err(Refusal::new(line, "this is not UTF-8 text"))
            }
        }
    }

    /// The one value the text holds. Once this succeeds, all of it is well-formed JSON.
    pub fn value(&'a self) -> Result<At<'a>, Refusal> {
        let raw: &RawValue =
            serde_json::from_str(self.text).map_err(|error| Refusal::within(1, &error))?;
        Ok(At {
            raw: raw.get(),
            text: self,
        })
    }
}

/// A value in a text.
#[derive(Clone, Copy)]
pub struct At<'a> {
    raw: &'a str,
    text: &'a Text<'a>,
}

impl<'a> At<'a> {
    /// The line the value starts on.
    pub fn line(&self) -> usize {
        // `raw` borrows from the text, so the distance is its place there.
        let at = self.raw.as_ptr() as usize - self.text.text.as_ptr() as usize;
        1 + self.text.ends.partition_point(|end| *end < at)
    }

    fn refusal(&self, error: &serde_json::Error) -> Refusal {
        Refusal::within(self.line(), error)
    }

    /// The value as a `T`.
    pub fn read<T: DeserializeOwned>(&self) -> Result<T, Refusal> {
        serde_json::from_str(self.raw).map_err(|error| self.refusal(&error))
    }

    fn inside(&self, raw: &'a RawValue) -> Self {
        Self {
            raw: raw.get(),
            text: self.text,
        }
    }

    /// The items of a list.
    pub fn list(&self) -> Result<Vec<At<'a>>, Refusal> {
        let items: Vec<&'a RawValue> =
            serde_json::from_str(self.raw).map_err(|error| self.refusal(&error))?;
        Ok(items.into_iter().map(|raw| self.inside(raw)).collect())
    }

    /// Whether the value is an object.
    pub fn is_object(&self) -> bool {
        self.raw.starts_with('{')
    }

    /// The members of an object in the order the text has them. A name given again is
    /// refused, since only one of the two could be meant, and left out of the members, so
    /// that the rest can still be read.
    pub fn members(&self, refusals: &mut Vec<Refusal>) -> Result<Vec<(String, At<'a>)>, Refusal> {
        let Members(given) =
            serde_json::from_str(self.raw).map_err(|error| self.refusal(&error))?;
        let mut seen = HashSet::new();
        let mut members = Vec::new();
        for (name, raw) in given {
            let value = self.inside(raw);
            if seen.contains(&name) {
                let message = format!("\"{name}\" is given twice");
                refusals.push(Refusal::new(value.line(), message));
                continue;
            }
            seen.insert(name.clone());
            members.push((name, value));
        }
        Ok(members)
    }
}

struct Members<'a>(Vec<(String, &'a RawValue)>);

impl<'de> Deserialize<'de> for Members<'de> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct InOrder;
        impl<'de> Visitor<'de> for InOrder {
            type Value = Members<'de>;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut members = Vec::new();
                while let Some(member) = map.next_entry()? {
                    members.push(member);
                }
                Ok(Members(members))
            }
        }
        deserializer.deserialize_map(InOrder)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The members of an object that names each once.
    fn members(at: At<'_>) -> Vec<(String, At<'_>)> {
        let mut refusals = Vec::new();
        let members = at.members(&mut refusals).unwrap();
        assert_eq!(refusals, []);
        members
    }

    #[test]
    fn each_value_knows_the_line_it_starts_on() {
        let text = Text::new("\n{\n \"a\": [1,\n\n  2], \"b\":\n   {\"c\": true}}\n");
        let members = members(text.value().unwrap());
        let names: Vec<&str> = members.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["a", "b"]);
        let (a, b) = (members[0].1, members[1].1);
        assert_eq!((a.line(), b.line()), (3, 6));
        let lines: Vec<usize> = a.list().unwrap().iter().map(At::line).collect();
        assert_eq!(lines, [3, 5]);
        assert!(self::members(b)[0].1.read::<bool>().unwrap());
    }

    #[test]
    fn a_refusal_names_the_line_of_the_text_and_not_of_the_value() {
        let broken = Text::new("{\n\"a\": 1,\n}");
        assert_eq!(broken.value().err().unwrap().line, 3);

        let text = Text::new("{\n\"a\":\n[\n\"x\",\n5]}");
        let a = members(text.value().unwrap())[0].1;
        assert_eq!(
            a.read::<Vec<String>>().unwrap_err(),
            Refusal::new(5, "invalid type: integer `5`, expected a string")
        );

        let twice = Text::new("{\"a\": 1,\n\"a\": 2}");
        let mut refusals = Vec::new();
        let kept = twice.value().unwrap().members(&mut refusals).unwrap();
        assert_eq!(refusals, [Refusal::new(2, "\"a\" is given twice")]);
        assert_eq!((kept.len(), kept[0].1.read::<u8>().unwrap()), (1, 1));
        assert_eq!(Text::of(b"{\n\xff}").err().unwrap().line, 2);
    }
}
