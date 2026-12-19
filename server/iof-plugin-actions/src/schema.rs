//! The subset of JSON Schema a plugin describes an action's input and result in (IOF-393):
//! `type` of `object`, `string`, `integer`, `number`, `boolean` or `array`, `enum`,
//! `properties`, `required` and `items`, with `title`, `description` and `default`, and the
//! formats `iof-flag` and `iof-group`, and `iof-choices` on a string, which names a reading
//! action of the same plugin whose answer lists the string's choices. `{}` is any JSON. The
//! server refuses to install a plugin whose schema uses more, and refuses a request whose
//! body does not match its action's input before the plugin is called. See
//! design/plugins.md, "Actions". [`crate::Schema`] writes a schema in the subset.

use serde_json::{Map, Value};

/// The format of a string that names a flag of the project, which a form offers a flag
/// picker for.
pub const FLAG: &str = "iof-flag";

/// The format of a string that names a device group of the project.
pub const GROUP: &str = "iof-group";

/// The keyword of a string whose choices a reading action of the same plugin lists.
pub const CHOICES_FROM: &str = "iof-choices";

/// The most a schema may be, as text.
pub const LONGEST: usize = 64 * 1024;

/// How deep a schema nests.
const DEEPEST: usize = 16;

const TYPES: [&str; 6] = ["object", "string", "integer", "number", "boolean", "array"];
const FORMATS: [&str; 2] = [FLAG, GROUP];
/// The fields of `iof-choices`: the reading action, the answer's array property, and each
/// item's value and label properties.
const CHOICES: [&str; 4] = ["action", "list", "value", "label"];
const KEYWORDS: [&str; 10] = [
    "type",
    "enum",
    "properties",
    "required",
    "items",
    "title",
    "description",
    "default",
    "format",
    CHOICES_FROM,
];

/// The schema `text`, if it is JSON in the subset. `object` asks for an object at the top,
/// as an action's input is. The error says what in it is not.
pub fn checked(text: &str, object: bool) -> Result<Value, String> {
    if text.len() > LONGEST {
        return Err(format!("it is longer than {LONGEST} bytes"));
    }
    let schema: Value =
        serde_json::from_str(text).map_err(|error| format!("it is not JSON: {error}"))?;
    node(&schema, "", 0)?;
    if object && schema.get("type").and_then(Value::as_str) != Some("object") {
        return Err("it is not of \"type\": \"object\"".to_owned());
    }
    Ok(schema)
}

fn node(schema: &Value, path: &str, depth: usize) -> Result<(), String> {
    let at = &named(path, "the schema");
    if depth > DEEPEST {
        return Err(format!("{at} nests deeper than {DEEPEST}"));
    }
    let Some(keys) = schema.as_object() else {
        return Err(format!("{at} is not an object"));
    };
    if let Some(key) = keys.keys().find(|key| !KEYWORDS.contains(&key.as_str())) {
        return Err(format!(
            "{at} has \"{key}\", which is not in the subset: {}",
            KEYWORDS.join(", ")
        ));
    }
    for key in ["title", "description"] {
        if keys.get(key).is_some_and(|value| !value.is_string()) {
            return Err(format!("the \"{key}\" of {at} is not text"));
        }
    }
    let kind = match keys.get("type") {
        None => None,
        Some(Value::String(kind)) if TYPES.contains(&kind.as_str()) => Some(kind.as_str()),
        Some(other) => {
            return Err(format!(
                "the \"type\" of {at} is {other}, not one of {}",
                TYPES.join(", ")
            ));
        }
    };
    if let Some(choices) = keys.get("enum") {
        let fits = |choice: &Value| {
            (choice.is_string() || choice.is_number()) && kind.is_none_or(|kind| of(kind, choice))
        };
        match choices.as_array() {
            Some(choices) if !choices.is_empty() && choices.iter().all(fits) => {}
            _ => {
                return Err(format!(
                    "the \"enum\" of {at} is not a list of text or numbers of its type"
                ));
            }
        }
    }
    let only = |key: &str, of: &str| match keys.get(key) {
        Some(_) if kind != Some(of) => Err(format!("{at} has \"{key}\" and is not an {of}")),
        _ => Ok(()),
    };
    only("properties", "object")?;
    only("required", "object")?;
    only("items", "array")?;
    match keys.get("format") {
        None => {}
        Some(Value::String(format))
            if FORMATS.contains(&format.as_str()) && kind != Some("string") =>
        {
            return Err(format!("{at} has a \"format\" and is not a string"));
        }
        Some(Value::String(format)) if FORMATS.contains(&format.as_str()) => {}
        Some(other) => {
            return Err(format!(
                "the \"format\" of {at} is {other}, not one of {}",
                FORMATS.join(", ")
            ));
        }
    }
    if let Some(choices) = keys.get(CHOICES_FROM) {
        if kind != Some("string") {
            return Err(format!("{at} has \"iof-choices\" and is not a string"));
        }
        if keys.contains_key("enum") || keys.contains_key("format") {
            return Err(format!(
                "{at} has \"iof-choices\" and an \"enum\" or a \"format\", which give its \
                 choices another way"
            ));
        }
        let fields = choices.as_object().filter(|fields| {
            fields.len() == CHOICES.len()
                && CHOICES.iter().all(|field| {
                    fields
                        .get(*field)
                        .and_then(Value::as_str)
                        .is_some_and(|text| !text.is_empty())
                })
        });
        if fields.is_none() {
            return Err(format!(
                "the \"iof-choices\" of {at} is not an object of the text fields {}",
                CHOICES.join(", ")
            ));
        }
    }
    let empty = Map::new();
    let properties = match keys.get("properties") {
        None => &empty,
        Some(Value::Object(properties)) => properties,
        Some(_) => return Err(format!("the \"properties\" of {at} are not an object")),
    };
    for (name, property) in properties {
        node(property, &inside(path, name), depth + 1)?;
    }
    if let Some(required) = keys.get("required") {
        let names = required.as_array().filter(|names| {
            names.iter().all(|name| {
                name.as_str()
                    .is_some_and(|name| properties.contains_key(name))
            })
        });
        if names.is_none() {
            return Err(format!(
                "the \"required\" of {at} is not a list of the names of its \"properties\""
            ));
        }
    }
    match (kind, keys.get("items")) {
        (Some("array"), Some(items)) => node(items, &format!("{path}[]"), depth + 1)?,
        (Some("array"), None) => return Err(format!("{at} is an array with no \"items\"")),
        _ => {}
    }
    if let Some(default) = keys.get("default")
        && matches(schema, default, "").is_err()
    {
        return Err(format!("the \"default\" of {at} does not match it"));
    }
    Ok(())
}

/// Where a schema [`checked`] passed names a reading action for a string's choices: the
/// path of each string with `iof-choices`, from `path`, and the action it names.
pub fn choices<'a>(schema: &'a Value, path: &str) -> Vec<(String, &'a str)> {
    let mut found = Vec::new();
    if let Some(action) = schema
        .get(CHOICES_FROM)
        .and_then(|choices| choices.get("action"))
        .and_then(Value::as_str)
    {
        found.push((path.to_owned(), action));
    }
    if let Some(properties) = schema.get("properties").and_then(Value::as_object) {
        for (name, property) in properties {
            found.extend(choices(property, &inside(path, name)));
        }
    }
    if let Some(items) = schema.get("items") {
        found.extend(choices(items, &format!("{path}[]")));
    }
    found
}

/// Whether two values are equal, a number by its value: `2.0` is `2`.
fn same(one: &Value, other: &Value) -> bool {
    match (one, other) {
        (Value::Number(one), Value::Number(other)) => {
            one == other || one.as_f64() == other.as_f64()
        }
        _ => one == other,
    }
}

/// Whether `value` is of the `type` `kind`. An integer is a number with no fraction, `1.0`
/// as well as `1`, as JSON Schema has it.
fn of(kind: &str, value: &Value) -> bool {
    match kind {
        "object" => value.is_object(),
        "string" => value.is_string(),
        "integer" => {
            value.is_i64()
                || value.is_u64()
                || value
                    .as_f64()
                    .is_some_and(|number| number.is_finite() && number.fract() == 0.0)
        }
        "number" => value.is_number(),
        "boolean" => value.is_boolean(),
        "array" => value.is_array(),
        _ => true,
    }
}

/// Whether `value` matches `schema`, which [`checked`] passed. The error names where in
/// `value` it does not, from `path`, which is empty for the request's whole body. An object's property that is not required may be null,
/// as it may be left out, and one the schema does not name is let through, as JSON Schema
/// does.
pub fn matches(schema: &Value, value: &Value, path: &str) -> Result<(), String> {
    let at = &named(path, "the body");
    if let Some(choices) = schema.get("enum").and_then(Value::as_array)
        && !choices.iter().any(|choice| same(choice, value))
    {
        let choices: Vec<String> = choices.iter().map(Value::to_string).collect();
        return Err(format!("{at} is one of {}", choices.join(", ")));
    }
    let Some(kind) = schema.get("type").and_then(Value::as_str) else {
        return Ok(());
    };
    if !of(kind, value) {
        let article = if matches!(kind, "object" | "integer" | "array") {
            "an"
        } else {
            "a"
        };
        let what = match schema.get("format").and_then(Value::as_str) {
            Some(FLAG) => "a flag's name".to_owned(),
            Some(GROUP) => "a group's name".to_owned(),
            _ => format!("{article} {kind}"),
        };
        return Err(format!("{at} is {what}"));
    }
    if let (Some(given), Some(properties)) = (
        value.as_object(),
        schema.get("properties").and_then(Value::as_object),
    ) {
        let required: Vec<&str> = schema
            .get("required")
            .and_then(Value::as_array)
            .map(|names| names.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        for name in &required {
            if matches!(given.get(*name), None | Some(Value::Null)) {
                return Err(format!("{} is required", named(&inside(path, name), "")));
            }
        }
        for (name, property) in properties {
            match given.get(name) {
                None | Some(Value::Null) => {}
                Some(value) => matches(property, value, &inside(path, name))?,
            }
        }
    }
    if let (Some(items), Some(schema)) = (value.as_array(), schema.get("items")) {
        for (index, item) in items.iter().enumerate() {
            matches(schema, item, &format!("{path}[{index}]"))?;
        }
    }
    Ok(())
}

/// The path of the property `name` of what `path` names: `steps` at the top, and
/// `steps[0].percent` inside.
fn inside(path: &str, name: &str) -> String {
    if path.is_empty() {
        name.to_owned()
    } else {
        format!("{path}.{name}")
    }
}

/// `path` in quotes, or `top` for the empty path.
fn named(path: &str, top: &str) -> String {
    if path.is_empty() {
        top.to_owned()
    } else {
        format!("\"{path}\"")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn input() -> Value {
        checked(
            &json!({
                "type": "object",
                "required": ["flag", "steps"],
                "properties": {
                    "flag": {"type": "string", "format": "iof-flag", "title": "Flag"},
                    "group": {"type": "string", "format": "iof-group"},
                    "kind": {"type": "string", "enum": ["fast", "slow"], "default": "slow"},
                    "count": {"type": "integer", "default": 3},
                    "share": {"type": "number"},
                    "on": {"type": "boolean"},
                    "anything": {},
                    "steps": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "required": ["percent"],
                            "properties": {"percent": {"type": "integer"}}
                        }
                    }
                }
            })
            .to_string(),
            true,
        )
        .unwrap()
    }

    #[test]
    fn a_schema_in_the_subset_is_kept() {
        assert_eq!(input()["properties"]["kind"]["default"], "slow");
        assert!(checked("{}", false).is_ok());
        assert!(checked(r#"{"type":"array","items":{"type":"string"}}"#, false).is_ok());
        assert!(checked(r#"{"type":"integer","enum":[1,2.0]}"#, false).is_ok());
        assert!(checked(r#"{"enum":["a",1.5]}"#, false).is_ok());
        let level = checked(r#"{"type":"integer","enum":[1,2]}"#, false).unwrap();
        assert_eq!(matches(&level, &json!(2.0), ""), Ok(()));
        assert!(matches(&level, &json!(3), "").is_err());
    }

    /// A string can name a reading action whose answer lists its choices (IOF-393), and a
    /// body is not checked against them: the plugin knows what it holds.
    #[test]
    fn a_string_can_name_the_action_that_lists_its_choices() {
        let named = json!({"action": "schedule-template-list", "list": "schedule_templates", "value": "name",
                           "label": "title"});
        let schema = checked(
            &json!({"type": "object", "properties": {
                "schedule_template": {"type": "string", "iof-choices": named},
                "steps": {"type": "array", "items": {"type": "object", "properties": {
                    "kind": {"type": "string", "iof-choices": named}}}},
            }})
            .to_string(),
            true,
        )
        .unwrap();
        assert_eq!(
            schema["properties"]["schedule_template"]["iof-choices"],
            named
        );
        assert_eq!(
            choices(&schema, ""),
            [
                ("schedule_template".to_owned(), "schedule-template-list"),
                ("steps[].kind".to_owned(), "schedule-template-list"),
            ]
        );
        let body = json!({"schedule_template": "not one of them"});
        assert_eq!(matches(&schema, &body, ""), Ok(()));
        for (named, said) in [
            (json!("schedule-template-list"), "not an object"),
            (json!({"action": "schedule-template-list"}), "not an object"),
            (
                json!({"action": "schedule-template-list", "list": "schedule_templates", "value": "name",
                       "label": ""}),
                "not an object",
            ),
            (
                json!({"action": "schedule-template-list", "list": "schedule_templates", "value": "name",
                       "label": 1}),
                "not an object",
            ),
            (
                json!({"action": "a", "list": "b", "value": "c", "label": "d", "more": "e"}),
                "not an object",
            ),
        ] {
            let schema = json!({"type": "string", "iof-choices": named}).to_string();
            let refused = checked(&schema, false).unwrap_err();
            assert!(refused.contains(said), "{schema}: {refused}");
        }
        let fine = json!({"action": "a", "list": "b", "value": "c", "label": "d"});
        for (schema, said) in [
            (
                json!({"type": "integer", "iof-choices": fine}),
                "not a string",
            ),
            (json!({"iof-choices": fine}), "not a string"),
            (
                json!({"type": "string", "enum": ["x"], "iof-choices": fine}),
                "another way",
            ),
            (
                json!({"type": "string", "format": "iof-flag", "iof-choices": fine}),
                "another way",
            ),
        ] {
            let refused = checked(&schema.to_string(), false).unwrap_err();
            assert!(refused.contains(said), "{schema}: {refused}");
        }
    }

    #[test]
    fn a_schema_that_uses_more_than_the_subset_is_refused() {
        for (schema, said) in [
            ("not json", "not JSON"),
            ("[]", "not an object"),
            (r#"{"type":"string"}"#, "\"type\": \"object\""),
            (
                r#"{"type":"object","additionalProperties":false}"#,
                "additionalProperties",
            ),
            (r#"{"type":"null"}"#, "not one of"),
            (r#"{"type":["string","null"]}"#, "not one of"),
            (
                r##"{"type":"object","properties":{"a":{"$ref":"#/x"}}}"##,
                "$ref",
            ),
            (r#"{"type":"object","required":["a"]}"#, "\"required\""),
            (r#"{"type":"array"}"#, "no \"items\""),
            (r#"{"type":"string","properties":{}}"#, "is not an object"),
            (r#"{"type":"integer","format":"iof-flag"}"#, "not a string"),
            (r#"{"type":"string","format":"email"}"#, "\"format\""),
            (r#"{"type":"string","enum":[1]}"#, "\"enum\""),
            (r#"{"type":"object","enum":[{}]}"#, "\"enum\""),
            (r#"{"type":"array","items":{},"enum":[[1]]}"#, "\"enum\""),
            (r#"{"enum":[null]}"#, "\"enum\""),
            (r#"{"enum":[]}"#, "\"enum\""),
            (r#"{"type":"integer","default":"x"}"#, "\"default\""),
            (r#"{"type":"string","title":3}"#, "\"title\""),
        ] {
            let object = said == "\"type\": \"object\"";
            let refused = checked(schema, object).unwrap_err();
            assert!(refused.contains(said), "{schema}: {refused}");
        }
        let deep =
            format!("{}{}", r#"{"type":"array","items":"#.repeat(20), "{}") + &"}".repeat(20);
        assert!(checked(&deep, false).unwrap_err().contains("deeper"));
        let long = format!(r#"{{"description":"{}"}}"#, "x".repeat(LONGEST));
        assert!(checked(&long, false).unwrap_err().contains("longer"));
    }

    #[test]
    fn a_body_that_matches_passes() {
        let schema = input();
        for body in [
            json!({"flag": "dark", "steps": []}),
            json!({"flag": "dark", "group": null, "steps": [{"percent": 5}], "kind": "fast",
                   "count": 2, "share": 0.5, "on": true, "anything": [1, {}], "other": 1}),
            json!({"flag": "dark", "steps": [{"percent": 5.0}], "count": 2.0}),
            json!({"flag": "dark", "steps": [], "share": 1}),
        ] {
            assert_eq!(matches(&schema, &body, ""), Ok(()), "{body}");
        }
    }

    #[test]
    fn a_body_that_does_not_match_says_where() {
        let schema = input();
        for (body, said) in [
            (json!([]), "the body is an object"),
            (json!({"steps": []}), "\"flag\" is required"),
            (json!({"flag": null, "steps": []}), "\"flag\" is required"),
            (json!({"flag": 3, "steps": []}), "\"flag\" is a flag's name"),
            (
                json!({"flag": "a", "steps": [], "group": 1}),
                "\"group\" is a group's name",
            ),
            (
                json!({"flag": "a", "steps": [], "kind": "x"}),
                "\"kind\" is one of \"fast\", \"slow\"",
            ),
            (
                json!({"flag": "a", "steps": [], "count": 1.5}),
                "\"count\" is an integer",
            ),
            (
                json!({"flag": "a", "steps": [], "share": "1"}),
                "\"share\" is a number",
            ),
            (
                json!({"flag": "a", "steps": [], "on": "yes"}),
                "\"on\" is a boolean",
            ),
            (json!({"flag": "a", "steps": {}}), "\"steps\" is an array"),
            (
                json!({"flag": "a", "steps": [{}]}),
                "\"steps[0].percent\" is required",
            ),
            (
                json!({"flag": "a", "steps": [{"percent": "5"}]}),
                "\"steps[0].percent\" is an integer",
            ),
        ] {
            let refused = matches(&schema, &body, "").unwrap_err();
            assert!(refused.contains(said), "{body}: {refused}");
        }
    }
}
