//! Whether a value fits a schema of the OpenAPI document.

use serde_json::Value;

/// Adds to `errors` each way `value`, at `at`, does not fit `schema`. It knows the parts of
/// JSON Schema the document uses: `$ref`, `oneOf`, `enum`, `type`, `required`,
/// `properties`, `additionalProperties`, `items`, `minItems` and `maxItems`.
pub fn misfits(
    document: &Value,
    schema: &Value,
    value: &Value,
    at: &str,
    errors: &mut Vec<String>,
) {
    if let Some(reference) = schema["$ref"].as_str() {
        let name = reference.trim_start_matches("#/components/schemas/");
        let target = &document["components"]["schemas"][name];
        assert!(!target.is_null(), "{at}: no schema {reference}");
        return misfits(document, target, value, at, errors);
    }
    if let Some(options) = schema["oneOf"].as_array() {
        let fitting = options
            .iter()
            .filter(|option| {
                let mut inner = Vec::new();
                misfits(document, option, value, at, &mut inner);
                inner.is_empty()
            })
            .count();
        if fitting != 1 {
            errors.push(format!("{at}: {value} fits {fitting} of oneOf"));
        }
        return;
    }
    if let Some(allowed) = schema["enum"].as_array()
        && !allowed.contains(value)
    {
        errors.push(format!("{at}: {value} is not one of {allowed:?}"));
    }
    let types: Vec<&str> = match &schema["type"] {
        Value::String(one) => vec![one.as_str()],
        Value::Array(many) => many.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    let is = |kind: &str| match kind {
        "null" => value.is_null(),
        "boolean" => value.is_boolean(),
        "integer" => value.is_i64() || value.is_u64(),
        "number" => value.is_number(),
        "string" => value.is_string(),
        "array" => value.is_array(),
        "object" => value.is_object(),
        _ => panic!("{at}: unknown type {kind}"),
    };
    if !types.is_empty() && !types.iter().any(|kind| is(kind)) {
        errors.push(format!("{at}: {value} is not of type {types:?}"));
        return;
    }
    if let Some(object) = value.as_object() {
        for name in schema["required"].as_array().into_iter().flatten() {
            let name = name.as_str().unwrap();
            if !object.contains_key(name) {
                errors.push(format!("{at}: lacks {name}"));
            }
        }
        for (name, member) in object {
            let at = format!("{at}.{name}");
            match (&schema["properties"][name], &schema["additionalProperties"]) {
                (Value::Null, Value::Bool(false)) => {
                    errors.push(format!("{at}: not in the schema"))
                }
                (Value::Null, Value::Object(_)) => misfits(
                    document,
                    &schema["additionalProperties"],
                    member,
                    &at,
                    errors,
                ),
                (Value::Null, _) => {
                    if schema["properties"].is_object() {
                        errors.push(format!("{at}: not in the schema"));
                    }
                }
                (property, _) => misfits(document, property, member, &at, errors),
            }
        }
    }
    if let Some(items) = value.as_array() {
        let length = items.len() as u64;
        if schema["minItems"].as_u64().is_some_and(|min| length < min)
            || schema["maxItems"].as_u64().is_some_and(|max| length > max)
        {
            errors.push(format!("{at}: {length} items"));
        }
        if !schema["items"].is_null() {
            for (index, item) in items.iter().enumerate() {
                misfits(
                    document,
                    &schema["items"],
                    item,
                    &format!("{at}[{index}]"),
                    errors,
                );
            }
        }
    }
}
