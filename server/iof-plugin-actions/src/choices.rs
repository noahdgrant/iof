//! A string's choices in a reading action's answer, where its `iof-choices` says to find
//! them (IOF-393). The MCP server and `iof plugin act` read them here, so the two read an
//! answer one way; the web UI reads them the same way in TypeScript.

use std::collections::HashSet;

use serde_json::Value;

/// One of a string's choices: what is sent, and what a person reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

/// The choices in `answer`, a reading action's, where the `iof-choices` of a string, `from`,
/// says to find them: the items of its array `list`, each with its text `value` and `label`.
/// An item with no text value is left out, as is a value given again, and one with no label
/// is labelled by its value.
pub fn choices(from: &Value, answer: &Value) -> Vec<Choice> {
    let field = |key: &str| from[key].as_str().unwrap_or_default();
    let text = |item: &Value, key: &str| {
        item.get(key)
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    };
    let mut seen = HashSet::new();
    answer
        .get(field("list"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let value = text(item, field("value"))?;
            if !seen.insert(value.clone()) {
                return None;
            }
            let label = text(item, field("label")).unwrap_or_else(|| value.clone());
            Some(Choice { value, label })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn choices_are_the_items_of_the_list_the_keyword_names() {
        let from = json!({"action": "places", "list": "places", "value": "id", "label": "name"});
        let answer = json!({"places": [{"id": "beta", "name": "Group beta"}, {"id": "lab"},
            {"id": "", "name": "Nameless"}, {"id": 3}, "loose", {"id": "gamma", "name": ""},
            {"id": "beta", "name": "Again"}]});
        let choice = |value: &str, label: &str| Choice {
            value: value.to_owned(),
            label: label.to_owned(),
        };
        assert_eq!(
            choices(&from, &answer),
            [
                choice("beta", "Group beta"),
                choice("lab", "lab"),
                choice("gamma", "gamma")
            ]
        );
        for nothing in [json!(null), json!([]), json!({"places": "x"})] {
            assert!(choices(&from, &nothing).is_empty());
        }
    }
}
