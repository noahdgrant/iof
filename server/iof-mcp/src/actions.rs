//! A tool for each action of each plugin that is on in the connection's project (IOF-227,
//! IOF-347, IOF-393), made from what the plugin describes of it: its input is the tool's
//! input schema, and an action that says it changes nothing is a read-only tool. They are
//! read from `GET /v1/plugin-actions` each time the tools are listed or one is called, so a
//! plugin turned on or off is seen with no change here. A string whose `iof-choices` names
//! a reading action of the plugin is given what that action lists as its `enum`, with the
//! labels in its description, as the tools are listed; the keyword, which MCP clients do not
//! know, is not handed out.
//!
//! Each attachment a plugin granted the project declares is two tools more, one to set it
//! on a flag and one on a flag template (IOF-403), read from `GET /v1/plugin-attachments`
//! the same way: `<plugin>__<attachment>__flag` and `<plugin>__<attachment>__template`, whose
//! input is the flag's or the template's name and the attachment's schema as `value`.

use std::collections::HashMap;

use rmcp::model::{Tool, ToolAnnotations};
use serde_json::{Map, Value, json};

use crate::{Backend, Call, Request};

/// The operation that lists the actions, which a server before it does not have.
pub(crate) const LISTING: &str = "listPluginActions";

/// The operation that lists the attachments, which a server before it does not have.
pub(crate) const ATTACHMENTS: &str = "listPluginAttachments";

/// What a tool of a plugin calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Does {
    /// The action.
    Act,
    /// Sets the attachment of a flag, or of a flag template.
    Attach(On),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum On {
    Flag,
    Template,
}

impl On {
    /// The tool's input that names what the attachment is set on, and the API's path to it.
    fn names(self) -> (&'static str, &'static str) {
        match self {
            On::Flag => ("flag", "flags"),
            On::Template => ("template", "flag-templates"),
        }
    }
}

/// One plugin's action, or the setting of one of its attachments, as a tool.
pub(crate) struct Action {
    pub(crate) tool: Tool,
    plugin: String,
    name: String,
    does: Does,
}

/// The longest tool name some MCP clients take.
const LONGEST: usize = 64;

/// The tool's name: the plugin's and the action's, which are ASCII letters, digits, `-` and
/// `_` with no `_` at an end and no `__`, joined by `__`, which no operation of the API has
/// and which so names one action of one plugin. One longer than [`LONGEST`] is
/// [`shortened`].
fn named(plugin: &str, action: &str) -> String {
    let name = format!("{plugin}__{action}");
    if name.len() <= LONGEST {
        name
    } else {
        shortened(plugin, action)
    }
}

/// The start of the plugin's and the action's names joined, and a mark of the whole, in
/// [`LONGEST`] characters: the same each time, and another for any other pair but by a
/// chance of one in 2^32.
fn shortened(plugin: &str, action: &str) -> String {
    // FNV-1a, which is the same in every build.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in plugin.bytes().chain([0]).chain(action.bytes()) {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    let mark = format!("-{:08x}", hash & 0xffff_ffff);
    let name = format!("{plugin}__{action}");
    let kept = name.len().min(LONGEST - mark.len());
    format!("{}{mark}", &name[..kept])
}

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
/// `iof plugin act` reads them here too, so the two read an answer one way.
pub fn choices(from: &Value, answer: &Value) -> Vec<Choice> {
    let field = |key: &str| from[key].as_str().unwrap_or_default();
    let text = |item: &Value, key: &str| {
        item.get(key)
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    };
    let mut seen = std::collections::HashSet::new();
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

/// The call of the action `action` of `plugin` with no body, which lists choices.
fn listing(plugin: &str, action: &str) -> Call {
    Call {
        method: "POST".to_owned(),
        path: vec![
            "plugins".to_owned(),
            plugin.to_owned(),
            "actions".to_owned(),
            action.to_owned(),
        ],
        query: Vec::new(),
        project: None,
        body: Some(json!({})),
    }
}

/// The answers of the reading actions `input` names for its strings' choices, each read
/// once. One that fails or is refused is left out, and its strings stay plain text.
async fn listed_choices<B: Backend>(
    backend: &B,
    request: &Request,
    plugin: &str,
    input: &Value,
    answers: &mut HashMap<String, Option<Value>>,
) {
    let mut named = Vec::new();
    names(input, &mut named);
    for action in named {
        if answers.contains_key(&action) {
            continue;
        }
        let answer = backend
            .call(listing(plugin, &action), request)
            .await
            .ok()
            .filter(|answer| answer.status == 200)
            .and_then(|answer| answer.body);
        answers.insert(action, answer);
    }
}

/// The actions a schema names for its strings' choices.
fn names(schema: &Value, found: &mut Vec<String>) {
    if let Some(action) = schema["iof-choices"]["action"].as_str() {
        found.push(action.to_owned());
    }
    for property in schema["properties"].as_object().into_iter().flatten() {
        names(property.1, found);
    }
    if let Some(items) = schema.get("items") {
        names(items, found);
    }
}

/// `schema` with no `iof-choices`, and with each string's choices that `answers` holds as
/// its `enum` and their labels in its description.
fn offered(schema: &Value, answers: &HashMap<String, Option<Value>>) -> Value {
    let Some(keys) = schema.as_object() else {
        return schema.clone();
    };
    let mut kept = keys.clone();
    if let Some(from) = kept.remove("iof-choices") {
        let answer = from["action"]
            .as_str()
            .and_then(|action| answers.get(action))
            .and_then(Option::as_ref);
        let listed = answer
            .map(|answer| choices(&from, answer))
            .unwrap_or_default();
        if !listed.is_empty() {
            let labels: Vec<String> = listed
                .iter()
                .map(|choice| {
                    if choice.label == choice.value {
                        choice.value.clone()
                    } else {
                        format!("{} ({})", choice.value, choice.label)
                    }
                })
                .collect();
            let said = kept
                .get("description")
                .and_then(Value::as_str)
                .map(|said| format!("{said}. "))
                .unwrap_or_default();
            kept.insert(
                "description".to_owned(),
                Value::String(format!("{said}One of: {}", labels.join(", "))),
            );
            kept.insert(
                "enum".to_owned(),
                listed
                    .into_iter()
                    .map(|choice| Value::String(choice.value))
                    .collect(),
            );
        }
    }
    if let Some(Value::Object(properties)) = kept.get_mut("properties") {
        for property in properties.values_mut() {
            *property = offered(property, answers);
        }
    }
    if let Some(items) = kept.get_mut("items") {
        *items = offered(items, answers);
    }
    Value::Object(kept)
}

/// The actions of the plugins on in the connection's project. One that can't be read, or
/// a refusal, is no tools: the operations' tools still work. With `choices`, each string's
/// choices are read and offered; without, as for a call, none is read.
pub(crate) async fn listed<B: Backend>(
    backend: &B,
    request: &Request,
    choices: bool,
) -> Vec<Action> {
    let call = Call {
        method: "GET".to_owned(),
        path: vec!["plugin-actions".to_owned()],
        query: Vec::new(),
        project: None,
        body: None,
    };
    let Ok(answer) = backend.call(call, request).await else {
        return Vec::new();
    };
    let Some(listed) = answer
        .body
        .as_ref()
        .filter(|_| answer.status == 200)
        .and_then(|body| body["actions"].as_array())
    else {
        return Vec::new();
    };
    let mut actions: Vec<Action> = Vec::new();
    let mut answers = HashMap::new();
    for described in listed {
        let (Some(plugin), Some(name), Some(_)) = (
            described["plugin"].as_str(),
            described["name"].as_str(),
            described["input"].as_object(),
        ) else {
            continue;
        };
        let answers = answers.entry(plugin.to_owned()).or_default();
        if choices {
            listed_choices(backend, request, plugin, &described["input"], answers).await;
        }
        let Value::Object(input) = offered(&described["input"], answers) else {
            continue;
        };
        let taken = |tool_name: &str| actions.iter().any(|action| action.tool.name == tool_name);
        let mut tool_name = named(plugin, name);
        if taken(&tool_name) {
            // A server that let in names with `_` at an end or `__` can give two pairs one
            // name: the second is told apart by its mark.
            eprintln!(
                "iof-mcp: the action {name} of the plugin {plugin} would be the tool \
                 {tool_name}, as another action is: it is offered as {}",
                shortened(plugin, name)
            );
            tool_name = shortened(plugin, name);
            if taken(&tool_name) {
                eprintln!(
                    "iof-mcp: the action {name} of the plugin {plugin} is not offered: the \
                     tool {tool_name} is another action's"
                );
                continue;
            }
        }
        let words = format!(
            "{} (an action of the plugin {plugin}; its result: {})",
            described["description"].as_str().unwrap_or_default(),
            described["result"]
        );
        let tool = Tool::new(tool_name, words, input).with_annotations(
            ToolAnnotations::new().read_only(described["changes"] == Value::Bool(false)),
        );
        actions.push(Action {
            tool,
            plugin: plugin.to_owned(),
            name: name.to_owned(),
            does: Does::Act,
        });
    }
    actions
}

/// The tools that set the attachments the plugins granted the connection's project declare,
/// two for each, as [`listed`] makes the actions' (IOF-403). One that can't be read is no
/// tools.
pub(crate) async fn attached<B: Backend>(
    backend: &B,
    request: &Request,
    choices: bool,
) -> Vec<Action> {
    let call = Call {
        method: "GET".to_owned(),
        path: vec!["plugin-attachments".to_owned()],
        query: Vec::new(),
        project: None,
        body: None,
    };
    let Ok(answer) = backend.call(call, request).await else {
        return Vec::new();
    };
    let Some(listed) = answer
        .body
        .as_ref()
        .filter(|_| answer.status == 200)
        .and_then(|body| body["attachments"].as_array())
    else {
        return Vec::new();
    };
    let mut tools = Vec::new();
    let mut answers = HashMap::new();
    for declared in listed {
        let (Some(plugin), Some(name), Some(_)) = (
            declared["plugin"].as_str(),
            declared["name"].as_str(),
            declared["schema"].as_object(),
        ) else {
            continue;
        };
        let answers = answers.entry(plugin.to_owned()).or_default();
        if choices {
            listed_choices(backend, request, plugin, &declared["schema"], answers).await;
        }
        let schema = offered(&declared["schema"], answers);
        let title = declared["title"].as_str().unwrap_or(name);
        for on in [On::Flag, On::Template] {
            let (input, _) = on.names();
            let format = match on {
                On::Flag => json!({"type": "string", "format": "iof-flag"}),
                On::Template => json!({"type": "string"}),
            };
            let Value::Object(taken) = json!({
                "type": "object",
                "required": [input, "value"],
                "properties": {input: format, "value": schema},
            }) else {
                continue;
            };
            let words = format!(
                "Sets {title}, the attachment {name} of the plugin {plugin}, of a {}. The \
                 plugin checks the value while it is on",
                match on {
                    On::Flag => "flag",
                    On::Template => "flag template, which no flag made from it changes",
                }
            );
            let tool_name = named(plugin, &format!("{name}__{input}"));
            tools.push(Action {
                tool: Tool::new(tool_name, words, taken)
                    .with_annotations(ToolAnnotations::new().read_only(false)),
                plugin: plugin.to_owned(),
                name: name.to_owned(),
                does: Does::Attach(on),
            });
        }
    }
    tools
}

impl Action {
    /// The call that runs the action with the tool call's arguments as its body, which the
    /// server holds to the action's input.
    /// For an attachment, the call that sets it on what the arguments name to their
    /// `value`.
    pub(crate) fn call(&self, mut arguments: Map<String, Value>) -> Call {
        let (method, path, body) = match self.does {
            Does::Act => (
                "POST",
                vec![
                    "plugins".to_owned(),
                    self.plugin.clone(),
                    "actions".to_owned(),
                    self.name.clone(),
                ],
                Value::Object(arguments),
            ),
            Does::Attach(on) => {
                let (input, collection) = on.names();
                let named = match arguments.remove(input) {
                    Some(Value::String(named)) => named,
                    _ => String::new(),
                };
                let value = arguments.remove("value").unwrap_or(Value::Null);
                (
                    "PUT",
                    vec![
                        collection.to_owned(),
                        named,
                        "attachments".to_owned(),
                        self.plugin.clone(),
                        self.name.clone(),
                    ],
                    value,
                )
            }
        };
        Call {
            method: method.to_owned(),
            path,
            query: Vec::new(),
            project: None,
            body: Some(body),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// The keyword is not handed out, and a string whose choices were read takes them as
    /// its `enum`, with their labels in its description.
    #[test]
    fn a_string_with_choices_read_is_offered_them_as_an_enum() {
        let from = json!({"action": "places", "list": "places", "value": "id", "label": "name"});
        let input = json!({"type": "object", "properties": {
            "place": {"type": "string", "title": "Place", "iof-choices": from},
            "kinds": {"type": "array", "items": {"type": "string", "description": "A kind",
                      "iof-choices": {"action": "kinds", "list": "kinds", "value": "id",
                                      "label": "id"}}},
            "note": {"type": "string"},
        }});
        let answers = HashMap::from([
            (
                "places".to_owned(),
                Some(json!({"places": [{"id": "beta", "name": "Group beta"}]})),
            ),
            ("kinds".to_owned(), None),
        ]);
        assert_eq!(
            offered(&input, &answers),
            json!({"type": "object", "properties": {
                "place": {"type": "string", "title": "Place", "enum": ["beta"],
                          "description": "One of: beta (Group beta)"},
                "kinds": {"type": "array", "items": {"type": "string",
                                                     "description": "A kind"}},
                "note": {"type": "string"},
            }})
        );
    }

    #[test]
    fn a_short_pair_is_its_names_joined() {
        assert_eq!(named("watch", "tune"), "watch__tune");
        let longest = format!("{}__{}", "p".repeat(31), "a".repeat(31));
        assert_eq!(named(&"p".repeat(31), &"a".repeat(31)), longest);
    }

    /// Some MCP clients take no tool name longer than 64 characters.
    #[test]
    fn a_long_pair_is_shortened_to_a_name_of_its_own() {
        let plugin = "p".repeat(40);
        let one = named(&plugin, &"a".repeat(40));
        let other = named(&plugin, &format!("{}b", "a".repeat(39)));
        assert_eq!(one.len(), LONGEST);
        assert_eq!(other.len(), LONGEST);
        assert_ne!(one, other);
        assert_eq!(one, named(&plugin, &"a".repeat(40)));
        assert!(one.starts_with(&format!("{plugin}__aaa")));
    }

    #[test]
    fn pairs_that_join_alike_are_told_apart_when_shortened() {
        assert_eq!(named("a_", "b"), named("a", "_b"));
        assert_ne!(shortened("a_", "b"), shortened("a", "_b"));
    }
}
