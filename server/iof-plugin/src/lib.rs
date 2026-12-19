//! Writing an IoF plugin in Rust: implement [`Plugin`] and name the type with [`export!`].
//! The interface is `wit/plugin.wit`, and the plugin guide, `docs/plugins.md`, says what
//! a plugin may do.
//!
//! The server makes a new instance for each call, so nothing kept in memory lasts: use
//! [`host::storage_set`].
//!
//! An action's input and result, and an attachment's value, are written with the types of
//! [`Schema`], so a description outside the subset the server takes does not compile where
//! the types can tell (IOF-393, IOF-403). They are `iof-plugin-actions`', which the server, `iof` and
//! the MCP server read descriptions with.

use serde::Deserialize;
use serde_json::Value;

/// The bindings generated from the interface. [`export!`] needs them public.
#[doc(hidden)]
pub mod bindings {
    wit_bindgen::generate!({
        world: "plugin",
        path: "wit",
        pub_export_macro: true,
        export_macro_name: "export_world",
        default_bindings_module: "iof_plugin::bindings",
    });
}

pub use bindings::iof::plugin::host;
pub use bindings::{Decision, Setting, SettingKind, StatusLine, Supplied};
pub use iof_plugin_actions::{
    Access, Action, Any, Array, Attachment, Boolean, Chosen, Integer, Listed, Named, Number,
    Object, OneOf, Placement, Schema, Text,
};

/// What a plugin says of itself when it is installed and each time it is turned on.
#[derive(Debug, Clone)]
pub struct Description {
    pub summary: String,
    pub settings: Vec<Setting>,
    pub actions: Vec<Action>,
    /// A guide to the plugin, in Markdown, starting with a `#` title.
    pub guide: Option<String>,
    /// What it attaches to flags and flag templates, no two of one name.
    pub attachments: Vec<Attachment>,
}

impl From<Description> for bindings::Description {
    fn from(description: Description) -> bindings::Description {
        bindings::Description {
            summary: description.summary,
            settings: description.settings,
            actions: description.actions.iter().map(action).collect(),
            guide: description.guide,
            attachments: description
                .attachments
                .iter()
                .map(|attachment| bindings::Attachment {
                    name: attachment.name().to_owned(),
                    title: attachment.title().to_owned(),
                    schema: attachment.schema().to_string(),
                })
                .collect(),
        }
    }
}

/// An action as the interface carries it, its schemas as JSON text.
fn action(action: &Action) -> bindings::Action {
    bindings::Action {
        name: action.name().to_owned(),
        description: action.description().to_owned(),
        needs: match action.needs() {
            Access::Reading => bindings::Access::Reading,
            Access::SettingAFlag => bindings::Access::SettingAFlag,
            Access::ManagingGroups => bindings::Access::ManagingGroups,
        },
        applies_to: match action.applies_to() {
            Placement::Project => bindings::Placement::Project,
            Placement::Flag => bindings::Placement::Flag,
        },
        input: action.input().to_string(),
        result: action.result().to_string(),
        changes: action.changes(),
    }
}

/// An event the server sends a plugin, and a question it asks a decision hook.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Event {
    /// The same when the same event is sent again.
    pub id: String,
    /// Such as `flag.disabled`.
    #[serde(rename = "type")]
    pub event_type: String,
    /// Unix milliseconds.
    pub created_at: i64,
    pub project: String,
    pub data: Value,
}

/// What an operator may do in a project (`design/roles.md`). A system admin is a project
/// admin in every project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Reads flags, devices, groups, fields and the change log.
    Viewer,
    /// A viewer that also creates flags and changes those they or one of their teams own.
    Member,
    /// Everything in the project.
    ProjectAdmin,
}

/// An operator's request for one of a plugin's actions.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Request {
    /// The name of the action, as the plugin described it.
    pub action: String,
    /// The name the plugin is installed under, as a flag's attachments name it.
    pub plugin: String,
    pub project: String,
    /// Who asked, and whether a person or a key.
    pub by: String,
    pub by_kind: String,
    /// The operator's level in the project. The server has already held the operator to
    /// the action's `needs`.
    #[serde(default)]
    pub level: Option<Level>,
    /// The operator's JSON.
    pub body: Value,
}

/// What the server asks a project's field source about a device at its check-in.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Question {
    pub project: String,
    pub device: String,
    /// What the device reported, or `None` when IoF does not know it.
    #[serde(default)]
    pub firmware_version: Option<String>,
    #[serde(default)]
    pub hardware_revision: Option<String>,
    /// The project's fields that a plugin sets: the names an answer's values may have.
    pub fields: Vec<String>,
    /// When the plugin last answered values for the device, in Unix milliseconds, or `None`
    /// when it never has.
    pub supplied_at: Option<i64>,
}

/// One of the plugin's attachments about to be set on a flag or a flag template, which
/// [`Plugin::check_attachment`] may refuse.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Check {
    /// The attachment's name, as the plugin described it.
    pub attachment: String,
    pub project: String,
    /// The flag it is set on, or `None` when it is set on a template.
    #[serde(default)]
    pub flag: Option<String>,
    /// The template it is set on, or `None` when it is set on a flag.
    #[serde(default)]
    pub template: Option<String>,
    /// The value, which matches the attachment's schema.
    pub value: Value,
}

/// What a plugin does. Only `describe` has to be written. An error from `start`,
/// `on_event`, `on_timer` or `decide` stops the plugin, which is then shown as failed.
pub trait Plugin {
    fn describe() -> Description;

    /// Called once each time the plugin is turned on, and after its grant, limits or
    /// settings change.
    fn start() -> Result<(), String> {
        Ok(())
    }

    fn on_event(event: Event) -> Result<(), String> {
        let _ = event;
        Ok(())
    }

    fn on_timer(name: String) -> Result<(), String> {
        let _ = name;
        Ok(())
    }

    /// Asked when the plugin is granted as a decision hook. One that does not write this
    /// fails when asked, so the operator's rule for it applies.
    fn decide(question: Event) -> Result<Decision, String> {
        let _ = question;
        Err("this plugin does not decide".to_owned())
    }

    /// Asked at a device's check-in when the plugin is granted as its project's field
    /// source. [`Supplied::Values`] replaces every value of the project's fields that a
    /// plugin sets; [`Supplied::Unchanged`] keeps them. An error stops the plugin. One that
    /// does not write this keeps every device's values.
    fn supply(question: Question) -> Result<Supplied, String> {
        let _ = question;
        Ok(Supplied::Unchanged)
    }

    /// An operator asks for one of the actions the plugin described, and the server has
    /// held them to its `needs`. The JSON returned is their answer. An error is a refusal
    /// they are told of, and does not stop the plugin.
    fn act(request: Request) -> Result<String, String> {
        let _ = request;
        Err("this plugin has no actions".to_owned())
    }

    /// Asked before one of the plugin's attachments is set on a flag or a template. An
    /// error refuses the value, for that reason. It may only read. One that does not write
    /// this takes every value its schema takes.
    fn check_attachment(check: Check) -> Result<(), String> {
        let _ = check;
        Ok(())
    }

    fn status() -> Vec<StatusLine> {
        Vec::new()
    }
}

fn event(text: &str) -> Result<Event, String> {
    serde_json::from_str(text).map_err(|error| format!("the server sent no event: {error}"))
}

impl<T: Plugin> bindings::Guest for T {
    fn describe() -> bindings::Description {
        <T as Plugin>::describe().into()
    }

    fn start() -> Result<(), String> {
        <T as Plugin>::start()
    }

    fn on_event(text: String) -> Result<(), String> {
        <T as Plugin>::on_event(event(&text)?)
    }

    fn on_timer(name: String) -> Result<(), String> {
        <T as Plugin>::on_timer(name)
    }

    fn decide(question: String) -> Result<Decision, String> {
        <T as Plugin>::decide(event(&question)?)
    }

    fn supply(question: String) -> Result<Supplied, String> {
        let question = serde_json::from_str(&question)
            .map_err(|error| format!("the server sent no question: {error}"))?;
        <T as Plugin>::supply(question)
    }

    fn act(request: String) -> Result<String, String> {
        let request = serde_json::from_str(&request)
            .map_err(|error| format!("the server sent no request: {error}"))?;
        <T as Plugin>::act(request)
    }

    fn check_attachment(request: String) -> Result<(), String> {
        let check = serde_json::from_str(&request)
            .map_err(|error| format!("the server sent no check: {error}"))?;
        <T as Plugin>::check_attachment(check)
    }

    fn status() -> Vec<StatusLine> {
        <T as Plugin>::status()
    }
}

/// The bytes of a needs declaration, for [`export!`].
#[doc(hidden)]
pub const fn needs_bytes<const N: usize>(text: &str) -> [u8; N] {
    let text = text.as_bytes();
    let mut bytes = [0; N];
    let mut at = 0;
    while at < N {
        bytes[at] = text[at];
        at += 1;
    }
    bytes
}

/// Makes the type, which implements [`Plugin`], the component's plugin, and declares its
/// name and what each call of it needs: the most memory it holds, in bytes, and the longest
/// it runs, in milliseconds. The name is a string literal and the others are number
/// literals. The server reads them from the component, so whoever installs it gives
/// neither a name nor numbers, and it refuses a component that declares none.
///
/// ```ignore
/// iof_plugin::export!(Mine, name = "mine", memory_bytes = 67108864, call_timeout_ms = 500);
/// ```
#[macro_export]
macro_rules! export {
    ($plugin:ident, name = $name:literal, memory_bytes = $memory:literal, call_timeout_ms = $timeout:literal $(,)?) => {
        $crate::bindings::export_world!($plugin with_types_in $crate::bindings);

        const _: () = {
            const NEEDS: &str = concat!(
                "{\"name\":\"",
                $name,
                // The version of wit/plugin.wit, as `the_declared_interface_is_the_wits` holds.
                "\",\"interface\":\"0.6.0\",\"memory_bytes\":",
                $memory,
                ",\"call_timeout_ms\":",
                $timeout,
                "}"
            );
            #[used]
            #[unsafe(link_section = "iof:plugin-needs")]
            static DECLARED: [u8; NEEDS.len()] = $crate::needs_bytes::<{ NEEDS.len() }>(NEEDS);
        };
    };
}

/// The plugin's setting `name`, as a system admin gave it.
pub fn setting(name: &str) -> Option<String> {
    host::settings()
        .into_iter()
        .find_map(|(given, value)| (given == name).then_some(value))
}

/// A status line.
pub fn line(label: &str, value: impl ToString) -> StatusLine {
    StatusLine {
        label: label.to_owned(),
        value: value.to_string(),
    }
}

#[cfg(test)]
mod tests {
    /// [`export!`] writes the version as a literal, since `concat!` takes nothing else.
    #[test]
    fn the_declared_interface_is_the_wits() {
        let wit = include_str!("../wit/plugin.wit");
        let version = wit
            .lines()
            .find_map(|line| line.strip_prefix("package iof:plugin@")?.strip_suffix(';'))
            .unwrap();
        let written = format!(r#"\"interface\":\"{version}\""#);
        assert!(include_str!("lib.rs").contains(&written), "{written}");
    }
}
