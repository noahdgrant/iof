//! Writing an IoF plugin in Rust: implement [`Plugin`] and name the type with [`export!`].
//! The interface is `wit/plugin.wit`, and the plugin guide, `docs/plugins.md`, says what
//! a plugin may do.
//!
//! The server makes a new instance for each call, so nothing kept in memory lasts: use
//! [`host::storage_set`].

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
pub use bindings::{Decision, Description, Setting, SettingKind, StatusLine};

/// An event the server sends a plugin, and a question it asks a decision hook.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Event {
    /// The same when the same event is sent again.
    pub id: String,
    /// Such as `flag.killed`.
    #[serde(rename = "type")]
    pub event_type: String,
    /// Unix milliseconds.
    pub created_at: i64,
    pub project: String,
    pub data: Value,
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

    fn status() -> Vec<StatusLine> {
        Vec::new()
    }
}

fn event(text: &str) -> Result<Event, String> {
    serde_json::from_str(text).map_err(|error| format!("the server sent no event: {error}"))
}

impl<T: Plugin> bindings::Guest for T {
    fn describe() -> Description {
        <T as Plugin>::describe()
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

    fn status() -> Vec<StatusLine> {
        <T as Plugin>::status()
    }
}

/// Makes the type, which implements [`Plugin`], the component's plugin.
#[macro_export]
macro_rules! export {
    ($plugin:ident) => {
        $crate::bindings::export_world!($plugin with_types_in $crate::bindings);
    };
}

/// The plugin's setting `name`, as an install admin gave it.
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
