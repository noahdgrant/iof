//! What a plugin's actions and attachments are, in one place for the server, the MCP server,
//! `iof` and the plugins (IOF-393, IOF-403): an [`Action`] and an [`Attachment`],
//! their schemas in the subset of [`schema`], written with the types of [`Schema`], the
//! check the server makes of them at install, [`checked`], and the reading of a string's
//! choices from an answer, [`choices()`]. The JSON is what the plugin interface carries and
//! what `GET /v1/plugin-actions` lists. See design/plugins.md, "Actions".

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

mod choices;
pub mod schema;
mod typed;

pub use choices::{Choice, choices};
pub use typed::{
    Any, Array, Boolean, Chosen, Integer, Listed, Named, Number, Object, OneOf, Schema, Text,
};

/// How much of what a plugin says of an action is kept.
const LONGEST: usize = 2000;

/// What an operator must be allowed to do to call an action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    Reading,
    SettingAFlag,
    /// `groups.manage`, limited to no groups.
    ManagingGroups,
}

/// Where an action is offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    /// The project: the plugin's page.
    Project,
    /// One flag, which its input's `flag` names: a section of that flag's page.
    Flag,
}

/// One action a plugin describes, which operators call. A plugin built for an interface
/// before 0.4.0 described no more than its name, description and needs: its action takes
/// any object and answers any JSON, and is said to change something, though such a plugin
/// does not run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Action {
    name: String,
    description: String,
    needs: Access,
    #[serde(default = "project")]
    applies_to: Placement,
    #[serde(default = "any_object")]
    input: Value,
    #[serde(default = "any")]
    result: Value,
    #[serde(default = "changes")]
    changes: bool,
}

fn project() -> Placement {
    Placement::Project
}

fn any_object() -> Value {
    json!({"type": "object"})
}

fn any() -> Value {
    json!({})
}

fn changes() -> bool {
    true
}

impl Action {
    /// The action `name`, which takes `input` and is offered on the plugin's page, answers
    /// any JSON and changes something, until said otherwise.
    pub fn new(name: &str, description: &str, needs: Access, input: Object) -> Action {
        Action {
            name: name.to_owned(),
            description: description.to_owned(),
            needs,
            applies_to: Placement::Project,
            input: Schema::from(input).into_value(),
            result: any(),
            changes: true,
        }
    }

    /// Offered on the page of the flag its input's required `flag` names.
    pub fn on_a_flag(mut self) -> Self {
        self.applies_to = Placement::Flag;
        self
    }

    /// It answers `result`.
    pub fn answers(mut self, result: impl Into<Schema>) -> Self {
        self.result = result.into().into_value();
        self
    }

    /// It only reads: it runs with no confirmation, and the server refuses it what would
    /// change anything.
    pub fn changes_nothing(mut self) -> Self {
        self.changes = false;
        self
    }

    /// ASCII letters, digits, `-` and `_`, with no `_` at either end and no `__`.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn needs(&self) -> Access {
        self.needs
    }

    pub fn applies_to(&self) -> Placement {
        self.applies_to
    }

    /// A JSON Schema of the request's body, in the subset of [`schema`].
    pub fn input(&self) -> &Value {
        &self.input
    }

    /// A JSON Schema of the answer, in the same subset.
    pub fn result(&self) -> &Value {
        &self.result
    }

    /// Whether it changes anything. One that does not is refused what would.
    pub fn changes(&self) -> bool {
        self.changes
    }
}

/// Data a plugin attaches to flags and flag templates (IOF-403): its name, its title and
/// the JSON Schema of its value, in the subset of an action's input. See design/plugins.md,
/// "Attachments".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    name: String,
    title: String,
    schema: Value,
}

impl Attachment {
    /// The attachment `name`, whose section of a flag's page and a template's form is
    /// headed `title`, and whose value is of `schema`.
    pub fn new(name: &str, title: &str, schema: Object) -> Attachment {
        Attachment {
            name: name.to_owned(),
            title: title.to_owned(),
            schema: Schema::from(schema).into_value(),
        }
    }

    /// As an action's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    /// A JSON Schema of the value, in the subset of an action's input.
    pub fn schema(&self) -> &Value {
        &self.schema
    }
}

/// An action as the plugin interface carries it, its schemas as text, before [`checked`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrittenAction {
    pub name: String,
    pub description: String,
    pub needs: Access,
    pub applies_to: Placement,
    pub input: String,
    pub result: String,
    pub changes: bool,
}

/// An attachment as the plugin interface carries it, before [`checked`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrittenAttachment {
    pub name: String,
    pub title: String,
    pub schema: String,
}

impl From<&Action> for WrittenAction {
    fn from(action: &Action) -> WrittenAction {
        WrittenAction {
            name: action.name.clone(),
            description: action.description.clone(),
            needs: action.needs,
            applies_to: action.applies_to,
            input: action.input.to_string(),
            result: action.result.to_string(),
            changes: action.changes,
        }
    }
}

impl From<&Attachment> for WrittenAttachment {
    fn from(attachment: &Attachment) -> WrittenAttachment {
        WrittenAttachment {
            name: attachment.name.clone(),
            title: attachment.title.clone(),
            schema: attachment.schema.to_string(),
        }
    }
}

/// `text` fit to show in a terminal or a page: no control character but a new line, and at
/// most `most` characters.
pub fn shown(text: &str, most: usize) -> String {
    text.chars()
        .map(|c| if c.is_control() && c != '\n' { ' ' } else { c })
        .take(most)
        .collect()
}

/// Whether `name` can name a plugin, an action or an attachment: ASCII letters, digits, `-`
/// and `_`, with no `_` at either end and no `__`, so that the MCP server's
/// `<plugin>__<action>` names one action of one plugin (IOF-393).
pub fn valid_name(name: &str) -> bool {
    word(name) && !name.starts_with('_') && !name.ends_with('_') && !name.contains("__")
}

/// What a name of a plugin, an action or an attachment may be, for a refusal.
pub const NAMES: &str = "use ASCII letters, digits, \"-\" and \"_\", with no \"_\" at either \
                         end and no \"__\"";

/// Not empty, and only ASCII letters, digits, `-` and `_`.
fn word(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// The actions and attachments a plugin described, as the server keeps them, once each is
/// seen to be as the server takes it at install (IOF-393, IOF-403): each name a name and
/// its own, each schema in the subset, each input's properties options `iof` can take, an
/// action for a flag taking that flag, and each string's choices named from a reading
/// action. A description is cut to what is kept. The error says what is not, as a sentence
/// that starts "it describes".
pub fn checked(
    actions: Vec<WrittenAction>,
    attachments: Vec<WrittenAttachment>,
) -> Result<(Vec<Action>, Vec<Attachment>), String> {
    let mut named = HashSet::new();
    let actions = actions
        .into_iter()
        .map(|action| {
            if !valid_name(&action.name) {
                return Err(format!(
                    "it describes the action {:?}, which cannot name an action: {NAMES}",
                    shown(&action.name, 100)
                ));
            }
            if !named.insert(action.name.clone()) {
                return Err(format!(
                    "it describes the action {:?}, which is not a name of its own",
                    shown(&action.name, 100)
                ));
            }
            checked_action(action)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut attached = HashSet::new();
    let attachments = attachments
        .into_iter()
        .map(|attachment| {
            if !attached.insert(attachment.name.clone()) {
                return Err(format!(
                    "it describes the attachment {:?}, which is not a name of its own",
                    shown(&attachment.name, 100)
                ));
            }
            checked_attachment(attachment)
        })
        .collect::<Result<Vec<_>, _>>()?;
    choices_named(&actions, &attachments)?;
    Ok((actions, attachments))
}

/// Refuses an input whose property names `iof plugin act` can't take as options: each is a
/// name, none starts with `-` or `_`, which would make an option of `--` and more, none is
/// `help`, and no two are the same once `_` is `-` (IOF-393).
fn optional(input: &Value) -> Result<(), String> {
    let Some(properties) = input.get("properties").and_then(Value::as_object) else {
        return Ok(());
    };
    let mut options = HashSet::new();
    for name in properties.keys() {
        if !word(name) {
            return Err(format!(
                "the property {:?}, which is not a name: use ASCII letters, digits, \"-\" and \
                 \"_\"",
                shown(name, 100)
            ));
        }
        let option = name.replace('_', "-");
        if option.starts_with('-') {
            return Err(format!(
                "the property {name:?}, whose option starts with \"-\" once \"_\" is \"-\""
            ));
        }
        if ["help", "project", "server"].contains(&name.as_str()) {
            return Err(format!(
                "the property {name:?}, which iof keeps for its own option --{name}"
            ));
        }
        if !options.insert(option) {
            return Err(format!(
                "the property {name:?}, which is another's once \"_\" is \"-\", as iof's \
                 options are"
            ));
        }
    }
    Ok(())
}

/// The action a plugin described, once its input and result are seen to be in the subset
/// of [`schema`], and an action for one flag to take that flag (IOF-393).
fn checked_action(action: WrittenAction) -> Result<Action, String> {
    let refused = |why: String| {
        format!(
            "it describes the action {:?} with {why}",
            shown(&action.name, 100)
        )
    };
    let input = schema::checked(&action.input, true)
        .map_err(|why| refused(format!("an input that is not a schema IoF reads: {why}")))?;
    optional(&input).map_err(|why| refused(format!("an input with {why}")))?;
    let result = schema::checked(&action.result, false)
        .map_err(|why| refused(format!("a result that is not a schema IoF reads: {why}")))?;
    let takes_a_flag = input["properties"]["flag"]["format"] == schema::FLAG
        && input["required"]
            .as_array()
            .is_some_and(|required| required.contains(&json!("flag")));
    if action.applies_to == Placement::Flag && !takes_a_flag {
        return Err(refused(format!(
            "a place on a flag's page and an input whose required \"flag\" is not of the \
             format {}",
            schema::FLAG
        )));
    }
    Ok(Action {
        description: shown(&action.description, LONGEST),
        needs: action.needs,
        applies_to: action.applies_to,
        input,
        result,
        changes: action.changes,
        name: action.name,
    })
}

/// Refuses actions whose input or result names, for a string's choices, an action of the
/// plugin that is missing, does not need only reading, says it changes something or needs
/// an input property, so that each surface can run it with no body to list the choices
/// (IOF-393).
fn choices_named(actions: &[Action], attachments: &[Attachment]) -> Result<(), String> {
    let schemas = actions
        .iter()
        .flat_map(|action| {
            [&action.input, &action.result].map(|schema| ("action", &action.name, schema))
        })
        .chain(
            attachments
                .iter()
                .map(|attachment| ("attachment", &attachment.name, &attachment.schema)),
        );
    for (kind, of, schema) in schemas {
        for (path, name) in schema::choices(schema, "") {
            let refused = |why: &str| {
                format!(
                    "it describes the {kind} {:?}, whose {:?} takes its choices from {:?}, \
                     {why}",
                    shown(of, 100),
                    shown(&path, 100),
                    shown(name, 100)
                )
            };
            let Some(listing) = actions.iter().find(|listing| listing.name == name) else {
                return Err(refused("which it does not describe"));
            };
            if listing.needs != Access::Reading {
                return Err(refused("which needs more than reading"));
            }
            if listing.changes {
                return Err(refused("which says it changes something"));
            }
            if listing.input["required"]
                .as_array()
                .is_some_and(|required| !required.is_empty())
            {
                return Err(refused("which needs an input property"));
            }
        }
    }
    Ok(())
}

/// The attachment a plugin described, once its name is seen to be one and its schema to be
/// in the subset of an action's input, with properties `iof` can take as options (IOF-403).
fn checked_attachment(attachment: WrittenAttachment) -> Result<Attachment, String> {
    let refused = |why: String| {
        format!(
            "it describes the attachment {:?} with {why}",
            shown(&attachment.name, 100)
        )
    };
    if !valid_name(&attachment.name) {
        return Err(format!(
            "it describes the attachment {:?}, which cannot name an attachment: {NAMES}",
            shown(&attachment.name, 100)
        ));
    }
    let schema = schema::checked(&attachment.schema, true)
        .map_err(|why| refused(format!("a schema that is not one IoF reads: {why}")))?;
    optional(&schema).map_err(|why| refused(format!("a schema with {why}")))?;
    let title = shown(&attachment.title, 100);
    if title.trim().is_empty() {
        return Err(refused("no title".to_owned()));
    }
    Ok(Attachment {
        name: attachment.name,
        title,
        schema,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(applies_to: Placement, input: Value, result: &str) -> WrittenAction {
        WrittenAction {
            name: "tune".to_owned(),
            description: "Tunes".to_owned(),
            needs: Access::SettingAFlag,
            applies_to,
            input: input.to_string(),
            result: result.to_owned(),
            changes: false,
        }
    }

    fn action(written: WrittenAction) -> Result<Action, String> {
        checked(vec![written], Vec::new()).map(|(mut actions, _)| actions.remove(0))
    }

    /// An action is installed only with an input and a result IoF reads, and one for a flag
    /// only when it takes that flag (IOF-393).
    #[test]
    fn an_action_is_described_in_the_subset_and_one_for_a_flag_takes_it() {
        let flag = json!({"type": "object", "required": ["flag"],
                          "properties": {"flag": {"type": "string", "format": "iof-flag"}}});
        let kept = action(written(Placement::Flag, flag.clone(), "{}")).unwrap();
        assert_eq!(kept.applies_to(), Placement::Flag);
        assert_eq!(kept.input(), &flag);
        assert!(!kept.changes());
        for (applies_to, input, result, said) in [
            (
                Placement::Project,
                json!({"type": "string"}),
                "{}",
                "an input",
            ),
            (
                Placement::Project,
                json!({"type": "object"}),
                "{\"$ref\":\"x\"}",
                "a result",
            ),
            (
                Placement::Flag,
                json!({"type": "object"}),
                "{}",
                "a flag's page",
            ),
            (
                Placement::Flag,
                json!({"type": "object", "properties": {"flag": {"type": "string",
                       "format": "iof-flag"}}}),
                "{}",
                "a flag's page",
            ),
        ] {
            let refused = action(written(applies_to, input, result)).unwrap_err();
            assert!(refused.contains(said), "{refused}");
        }
    }

    /// Two actions of one name, or a name that is not one, are refused, and a description
    /// is kept with no control character (IOF-393).
    #[test]
    fn each_action_has_a_name_of_its_own() {
        let any = json!({"type": "object"});
        let mut bad = written(Placement::Project, any.clone(), "{}");
        bad.name = "a__b".to_owned();
        assert!(action(bad).unwrap_err().contains("cannot name an action"));
        let one = written(Placement::Project, any.clone(), "{}");
        let refused = checked(vec![one.clone(), one.clone()], Vec::new()).unwrap_err();
        assert!(refused.contains("not a name of its own"), "{refused}");
        let mut loud = one;
        loud.description = "a\u{1b}b".to_owned();
        assert_eq!(action(loud).unwrap().description(), "a b");
    }

    /// A string's choices come from a reading action of the same plugin that changes
    /// nothing and needs no input property (IOF-393).
    #[test]
    fn a_strings_choices_come_from_a_reading_action_that_needs_no_input() {
        let lister = |needs, changes, input: Value| Action {
            name: "kinds".to_owned(),
            description: String::new(),
            needs,
            applies_to: Placement::Project,
            input,
            result: json!({}),
            changes,
        };
        let naming = |name: &str| Action {
            name: "pick".to_owned(),
            description: String::new(),
            needs: Access::SettingAFlag,
            applies_to: Placement::Project,
            input: json!({"type": "object", "properties": {"kind": {"type": "string",
                "iof-choices": {"action": name, "list": "kinds", "value": "id",
                                "label": "name"}}}}),
            result: json!({}),
            changes: true,
        };
        let any = json!({"type": "object"});
        let reads = lister(Access::Reading, false, any.clone());
        assert!(choices_named(&[naming("kinds"), reads.clone()], &[]).is_ok());
        let optional = json!({"type": "object", "properties": {"n": {"type": "integer"}}});
        assert!(
            choices_named(
                &[naming("kinds"), lister(Access::Reading, false, optional)],
                &[]
            )
            .is_ok()
        );
        let flag = json!({"type": "object", "required": ["flag"],
                          "properties": {"flag": {"type": "string", "format": "iof-flag"}}});
        for (actions, said) in [
            (
                vec![naming("other"), reads.clone()],
                "which it does not describe",
            ),
            (
                vec![
                    naming("kinds"),
                    lister(Access::SettingAFlag, false, any.clone()),
                ],
                "which needs more than reading",
            ),
            (
                vec![naming("kinds"), lister(Access::Reading, true, any.clone())],
                "which says it changes something",
            ),
            (
                vec![naming("kinds"), lister(Access::Reading, false, flag)],
                "which needs an input property",
            ),
            (vec![naming("pick")], "which needs more than reading"),
        ] {
            let refused = choices_named(&actions, &[]).unwrap_err();
            assert!(refused.contains(said), "{refused}");
            assert!(refused.contains("\"kind\""), "{refused}");
        }
    }

    /// A plugin's and an action's names have no `_` at an end and no `__`, so that
    /// `<plugin>__<action>` names one action of one plugin (IOF-393).
    #[test]
    fn a_name_joined_to_another_by_two_underscores_names_one_pair() {
        for name in ["watch", "rollout-schedules", "a_b", "a-", "-a", "A1"] {
            assert!(valid_name(name), "{name}");
        }
        for name in ["", "a_", "_a", "a__b", "_", "a b", "a.b"] {
            assert!(!valid_name(name), "{name}");
        }
    }

    /// An input's properties are each an option of `iof plugin act`: a name, not `help`,
    /// `project` or `server`, and no two the same once `_` is `-` (IOF-393).
    #[test]
    fn an_input_whose_properties_iof_cannot_take_as_options_is_refused() {
        let input = |properties: Value| json!({"type": "object", "properties": properties});
        let kept = action(written(
            Placement::Project,
            input(json!({"note": {"type": "string"}, "wait_seconds": {"type": "integer"}})),
            "{}",
        ));
        assert!(kept.is_ok());
        for (properties, said) in [
            (json!({"help": {"type": "string"}}), "\"help\""),
            (json!({"project": {"type": "string"}}), "--project"),
            (json!({"server": {"type": "string"}}), "--server"),
            (
                json!({"a_b": {"type": "string"}, "a-b": {"type": "string"}}),
                "once \"_\" is \"-\"",
            ),
            (json!({"a b": {"type": "string"}}), "not a name"),
            (json!({"": {"type": "string"}}), "not a name"),
            (json!({"_x": {"type": "string"}}), "starts with \"-\""),
            (json!({"-x": {"type": "string"}}), "starts with \"-\""),
        ] {
            let refused = action(written(Placement::Project, input(properties), "{}")).unwrap_err();
            assert!(refused.contains(said), "{refused}");
        }
    }

    /// An attachment has a name, a title and a schema of an object in the subset, and no
    /// two have one name; its choices are named as an action's are (IOF-403).
    #[test]
    fn an_attachment_is_named_titled_and_in_the_subset() {
        let schema = json!({"type": "object", "properties": {"text": {"type": "string"}}});
        let attachment = |name: &str, title: &str, schema: &Value| WrittenAttachment {
            name: name.to_owned(),
            title: title.to_owned(),
            schema: schema.to_string(),
        };
        let (_, kept) = checked(Vec::new(), vec![attachment("note", "Note", &schema)]).unwrap();
        assert_eq!(kept[0].schema(), &schema);
        let listed = json!({"type": "object", "properties": {"place": {"type": "string",
            "iof-choices": {"action": "places", "list": "places", "value": "id",
                            "label": "name"}}}});
        for (attachments, said) in [
            (vec![attachment("a__b", "Note", &schema)], "cannot name"),
            (vec![attachment("note", " ", &schema)], "no title"),
            (
                vec![attachment("note", "Note", &json!({"type": "string"}))],
                "not one IoF reads",
            ),
            (
                vec![
                    attachment("note", "Note", &schema),
                    attachment("note", "Again", &schema),
                ],
                "not a name of its own",
            ),
            (
                vec![attachment("note", "Note", &listed)],
                "which it does not describe",
            ),
        ] {
            let refused = checked(Vec::new(), attachments).unwrap_err();
            assert!(refused.contains(said), "{refused}");
        }
    }

    /// What the types write, as the interface carries it, passes the check unchanged.
    #[test]
    fn an_action_written_with_types_passes_the_check() {
        let places = Action::new("places", "Lists places", Access::Reading, Schema::object())
            .answers(Schema::object().required(
                "places",
                Schema::array(Schema::object().property("id", Schema::text())),
            ))
            .changes_nothing();
        let tune = Action::new(
            "tune",
            "Tunes a flag",
            Access::SettingAFlag,
            Schema::object().required("flag", Schema::flag()).property(
                "place",
                Schema::text().choices_from(Listed {
                    action: "places",
                    list: "places",
                    value: "id",
                    label: "id",
                }),
            ),
        )
        .on_a_flag();
        let note = Attachment::new(
            "note",
            "Note",
            Schema::object().required("text", Schema::text()),
        );
        let (actions, attachments) =
            checked(vec![(&places).into(), (&tune).into()], vec![(&note).into()]).unwrap();
        assert_eq!(actions, [places, tune]);
        assert_eq!(attachments, [note]);
    }

    /// The JSON is what the server has always kept and listed, and an action described for
    /// an interface before 0.4.0 reads as one that takes any object.
    #[test]
    fn an_action_is_the_json_it_has_always_been() {
        let tune = Action::new("tune", "Tunes", Access::SettingAFlag, Schema::object());
        assert_eq!(
            serde_json::to_value(&tune).unwrap(),
            json!({"name": "tune", "description": "Tunes", "needs": "setting_a_flag",
                   "applies_to": "project", "input": {"type": "object"}, "result": {},
                   "changes": true})
        );
        let old: Action = serde_json::from_value(
            json!({"name": "tune", "description": "Tunes", "needs": "setting_a_flag"}),
        )
        .unwrap();
        assert_eq!(old, tune);
    }

    #[test]
    fn what_a_plugin_says_is_cut_short_and_keeps_no_control_character() {
        assert_eq!(shown("a\u{1b}[2Jb\nc\td", 100), "a [2Jb\nc d");
        assert_eq!(shown(&"é".repeat(10), 4), "éééé");
    }
}
