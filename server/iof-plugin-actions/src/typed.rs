//! A schema in the subset of [`crate::schema`], written with types: each kind has only the
//! keywords the subset gives it, so a misspelt keyword or format, `items` on an object or
//! `iof-choices` beside an `enum` does not compile. What the types cannot hold, such as a
//! `default` that is not one of an `enum`'s choices or an option name `iof` keeps, the
//! check at install still refuses.

use std::fmt;

use serde_json::{Map, Value, json};

use crate::schema::{CHOICES_FROM, FLAG, GROUP};

/// A schema in the subset, as the interface carries it: [`Schema::to_string`] is its JSON.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Schema(Map<String, Value>);

impl Schema {
    /// `{}`: any JSON.
    pub fn any() -> Any {
        Any(Map::new())
    }

    /// An object, whose properties are given with [`Object::property`] and
    /// [`Object::required`].
    pub fn object() -> Object {
        Object(typed("object"))
    }

    /// Any text.
    pub fn text() -> Text {
        Text(typed("string"))
    }

    /// The name of a flag of the project, which a form offers a flag picker for.
    pub fn flag() -> Named {
        Named(formatted(FLAG))
    }

    /// The name of a device group of the project, which a form offers a group picker for.
    pub fn group() -> Named {
        Named(formatted(GROUP))
    }

    /// Text that is one of `choices`.
    pub fn one_of<'a>(choices: impl IntoIterator<Item = &'a str>) -> OneOf {
        let mut keys = typed("string");
        keys.insert("enum".to_owned(), choices.into_iter().collect());
        OneOf(keys)
    }

    /// A number with no fraction.
    pub fn integer() -> Integer {
        Integer(typed("integer"))
    }

    pub fn number() -> Number {
        Number(typed("number"))
    }

    pub fn boolean() -> Boolean {
        Boolean(typed("boolean"))
    }

    /// A list, each item of `items`.
    pub fn array(items: impl Into<Schema>) -> Array {
        let mut keys = typed("array");
        keys.insert("items".to_owned(), items.into().into_value());
        Array(keys)
    }

    /// The schema as JSON.
    pub fn into_value(self) -> Value {
        Value::Object(self.0)
    }
}

impl fmt::Display for Schema {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", Value::Object(self.0.clone()))
    }
}

fn typed(kind: &str) -> Map<String, Value> {
    let mut keys = Map::new();
    keys.insert("type".to_owned(), json!(kind));
    keys
}

fn formatted(format: &str) -> Map<String, Value> {
    let mut keys = typed("string");
    keys.insert("format".to_owned(), json!(format));
    keys
}

/// Where a string's choices are listed: in the answer of the plugin's reading action
/// `action`, the items of its array `list`, each sent as its `value` and read as its
/// `label`. The action needs only reading, changes nothing and requires no input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Listed<'a> {
    pub action: &'a str,
    pub list: &'a str,
    pub value: &'a str,
    pub label: &'a str,
}

macro_rules! kinds {
    ($($(#[$doc:meta])* $kind:ident),* $(,)?) => {
        $(
            $(#[$doc])*
            #[derive(Debug, Clone, PartialEq)]
            pub struct $kind(Map<String, Value>);

            impl $kind {
                /// What a form heads it with.
                pub fn title(mut self, title: &str) -> Self {
                    self.0.insert("title".to_owned(), json!(title));
                    self
                }

                /// What a form says of it.
                pub fn description(mut self, description: &str) -> Self {
                    self.0.insert("description".to_owned(), json!(description));
                    self
                }
            }

            impl From<$kind> for Schema {
                fn from(kind: $kind) -> Schema {
                    Schema(kind.0)
                }
            }

            impl fmt::Display for $kind {
                fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    write!(f, "{}", Value::Object(self.0.clone()))
                }
            }
        )*
    };
}

kinds!(
    /// Any JSON.
    Any,
    /// An object, as an action's input and an attachment's value are at the top.
    Object,
    /// Text, which may take its choices from a reading action.
    Text,
    /// Text whose choices a reading action lists.
    Chosen,
    /// The name of a flag or a group.
    Named,
    /// Text that is one of a list.
    OneOf,
    Integer,
    Number,
    Boolean,
    Array,
);

macro_rules! defaults {
    ($($kind:ident: $of:ty),* $(,)?) => {
        $(
            impl $kind {
                /// What a form fills in, and `iof` sends, when it is not given.
                pub fn default(mut self, value: $of) -> Self {
                    self.0.insert("default".to_owned(), json!(value));
                    self
                }
            }
        )*
    };
}

defaults!(
    Any: Value,
    Object: Map<String, Value>,
    Text: &str,
    Chosen: &str,
    Named: &str,
    OneOf: &str,
    Integer: i64,
    Number: f64,
    Boolean: bool,
    Array: Vec<Value>,
);

impl Integer {
    /// An integer that is one of `choices`.
    pub fn one_of(mut self, choices: impl IntoIterator<Item = i64>) -> Self {
        self.0
            .insert("enum".to_owned(), choices.into_iter().collect());
        self
    }
}

impl Number {
    /// A number that is one of `choices`.
    pub fn one_of(mut self, choices: impl IntoIterator<Item = f64>) -> Self {
        self.0
            .insert("enum".to_owned(), choices.into_iter().collect());
        self
    }
}

impl Text {
    /// Text whose choices `listed` says where to find.
    pub fn choices_from(mut self, listed: Listed<'_>) -> Chosen {
        self.0.insert(
            CHOICES_FROM.to_owned(),
            json!({"action": listed.action, "list": listed.list, "value": listed.value,
                   "label": listed.label}),
        );
        Chosen(self.0)
    }
}

impl Object {
    /// The property `name`, which may be left out or null.
    pub fn property(mut self, name: &str, schema: impl Into<Schema>) -> Self {
        self.properties()
            .insert(name.to_owned(), schema.into().into_value());
        self
    }

    /// The property `name`, which must be given.
    pub fn required(mut self, name: &str, schema: impl Into<Schema>) -> Self {
        self = self.property(name, schema);
        let required = self
            .0
            .entry("required")
            .or_insert_with(|| Value::Array(Vec::new()));
        if let Value::Array(names) = required
            && !names.iter().any(|named| named == name)
        {
            names.push(json!(name));
        }
        self
    }

    fn properties(&mut self) -> &mut Map<String, Value> {
        let properties = self
            .0
            .entry("properties")
            .or_insert_with(|| Value::Object(Map::new()));
        match properties {
            Value::Object(properties) => properties,
            _ => unreachable!("only an object is put there"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema;

    /// What the types write is the JSON the check at install takes, keyword for keyword.
    #[test]
    fn a_schema_written_with_types_is_the_json_the_check_takes() {
        let listed = Listed {
            action: "places",
            list: "places",
            value: "id",
            label: "name",
        };
        let written = Schema::object()
            .required("flag", Schema::flag().title("Flag"))
            .property("group", Schema::group().title("Group"))
            .property(
                "note",
                Schema::text()
                    .title("Note")
                    .description("Any words")
                    .default("hello"),
            )
            .required("count", Schema::integer().title("Count").default(3))
            .property("share", Schema::number().default(0.5))
            .property("loud", Schema::boolean().default(false))
            .property("speed", Schema::one_of(["slow", "fast"]).default("slow"))
            .property("place", Schema::text().title("Place").choices_from(listed))
            .property("anything", Schema::any())
            .property(
                "steps",
                Schema::array(
                    Schema::object().required("percent", Schema::integer().title("Percent")),
                )
                .title("Steps"),
            );
        let expected = json!({
            "type": "object",
            "required": ["flag", "count"],
            "properties": {
                "flag": {"type": "string", "format": "iof-flag", "title": "Flag"},
                "group": {"type": "string", "format": "iof-group", "title": "Group"},
                "note": {"type": "string", "title": "Note", "description": "Any words",
                         "default": "hello"},
                "count": {"type": "integer", "title": "Count", "default": 3},
                "share": {"type": "number", "default": 0.5},
                "loud": {"type": "boolean", "default": false},
                "speed": {"type": "string", "enum": ["slow", "fast"], "default": "slow"},
                "place": {"type": "string", "title": "Place",
                          "iof-choices": {"action": "places", "list": "places", "value": "id",
                                          "label": "name"}},
                "anything": {},
                "steps": {"type": "array", "title": "Steps", "items": {
                    "type": "object", "required": ["percent"],
                    "properties": {"percent": {"type": "integer", "title": "Percent"}}}},
            },
        });
        assert_eq!(Schema::from(written.clone()).into_value(), expected);
        assert_eq!(
            schema::checked(&written.to_string(), true).unwrap(),
            expected
        );
        assert_eq!(Schema::any().to_string(), "{}");
    }

    /// Each keyword the subset gives a kind, the types write, and the check takes.
    #[test]
    fn every_keyword_of_each_kind_can_be_written() {
        let listed = Listed {
            action: "places",
            list: "places",
            value: "id",
            label: "name",
        };
        let written = Schema::object()
            .title("Body")
            .description("All of it")
            .default(Map::from_iter([("level".to_owned(), json!(2))]))
            .property(
                "anything",
                Schema::any()
                    .title("Anything")
                    .description("Any JSON")
                    .default(json!([1])),
            )
            .property("level", Schema::integer().one_of([1, 2, 3]).default(2))
            .property("share", Schema::number().one_of([0.5, 1.0]).default(0.5))
            .property("flag", Schema::flag().default("dark"))
            .property("group", Schema::group().default("beta"))
            .property("place", Schema::text().choices_from(listed).default("lab"))
            .property(
                "tags",
                Schema::array(Schema::text()).default(vec![json!("a")]),
            );
        let expected = json!({
            "type": "object", "title": "Body", "description": "All of it",
            "default": {"level": 2},
            "properties": {
                "anything": {"title": "Anything", "description": "Any JSON", "default": [1]},
                "level": {"type": "integer", "enum": [1, 2, 3], "default": 2},
                "share": {"type": "number", "enum": [0.5, 1.0], "default": 0.5},
                "flag": {"type": "string", "format": "iof-flag", "default": "dark"},
                "group": {"type": "string", "format": "iof-group", "default": "beta"},
                "place": {"type": "string", "default": "lab",
                          "iof-choices": {"action": "places", "list": "places", "value": "id",
                                          "label": "name"}},
                "tags": {"type": "array", "items": {"type": "string"}, "default": ["a"]},
            },
        });
        assert_eq!(
            schema::checked(&written.to_string(), true).unwrap(),
            expected
        );
    }

    #[test]
    fn a_property_required_twice_is_required_once() {
        let written = Schema::object()
            .required("a", Schema::text())
            .required("a", Schema::integer());
        assert_eq!(
            Schema::from(written).into_value(),
            json!({"type": "object", "required": ["a"], "properties": {"a": {"type": "integer"}}})
        );
    }
}
