//! A tool for each action of each plugin that is on in the connection's project (IOF-227,
//! IOF-347, IOF-393), made from what the plugin describes of it: its input is the tool's
//! input schema, and an action that says it changes nothing is a read-only tool. They are
//! read from `GET /v1/plugin-actions` each time the tools are listed or one is called, so a
//! plugin turned on or off is seen with no change here.

use rmcp::model::{Tool, ToolAnnotations};
use serde_json::{Map, Value};

use crate::{Backend, Call, Request};

/// The operation that lists the actions, which a server before it does not have.
pub(crate) const LISTING: &str = "listPluginActions";

/// One plugin's action, as a tool.
pub(crate) struct Action {
    pub(crate) tool: Tool,
    plugin: String,
    name: String,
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

/// The actions of the plugins on in the connection's project. One that can't be read, or
/// a refusal, is no tools: the operations' tools still work.
pub(crate) async fn listed<B: Backend>(backend: &B, request: &Request) -> Vec<Action> {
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
    for described in listed {
        let (Some(plugin), Some(name), Some(input)) = (
            described["plugin"].as_str(),
            described["name"].as_str(),
            described["input"].as_object(),
        ) else {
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
        let tool = Tool::new(tool_name, words, input.clone()).with_annotations(
            ToolAnnotations::new().read_only(described["changes"] == Value::Bool(false)),
        );
        actions.push(Action {
            tool,
            plugin: plugin.to_owned(),
            name: name.to_owned(),
        });
    }
    actions
}

impl Action {
    /// The call that runs the action with the tool call's arguments as its body, which the
    /// server holds to the action's input.
    pub(crate) fn call(&self, arguments: Map<String, Value>) -> Call {
        Call {
            method: "POST".to_owned(),
            path: vec![
                "plugins".to_owned(),
                self.plugin.clone(),
                "actions".to_owned(),
                self.name.clone(),
            ],
            query: Vec::new(),
            project: None,
            body: Some(Value::Object(arguments)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
