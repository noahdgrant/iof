//! `iof plugin act <plugin> <action>`: the action's inputs as options, made from the input
//! its plugin describes, with help made from its description, so a plugin's action needs no
//! code here (IOF-44, IOF-393). One argument that is a JSON object is the body as it is, for
//! scripts. A string whose `iof-choices` names a reading action of the plugin takes one of
//! what that action lists, which its help lists by label; where they can't be read, the
//! value is sent as it is and the plugin decides.
//!
//! A plugin's attachment of a flag or a template takes its value the same way, from options
//! its schema makes (IOF-403): `described` is then the attachment, with its schema as
//! `input`, its title as `description` and the command that sets it as `command`.

use std::collections::HashMap;

use clap::builder::{PossibleValue, PossibleValuesParser};
use clap::error::ErrorKind;
use clap::{Arg, ArgAction, ArgMatches, Command};
use iof_plugin_actions::schema::{CHOICES_FROM, FLAG, GROUP};
use serde_json::{Map, Value};

use crate::Error;

/// What the arguments ask for: the body to send, or the action's help.
#[derive(Debug, PartialEq)]
pub(crate) enum Asked {
    Body(Value),
    Help(String),
}

/// The option of the property `name`: its name with `-` for `_`, as other options are.
fn option(name: &str) -> String {
    name.replace('_', "-")
}

/// The reading actions whose answers list the choices of the strings of the action
/// `described`, each once, in the order its options are.
pub(crate) fn choice_actions(described: &Value) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for (_, schema, _) in properties(&described["input"]) {
        let item = if schema["type"] == "array" {
            &schema["items"]
        } else {
            schema
        };
        if let Some(action) = item[CHOICES_FROM]["action"].as_str()
            && !found.iter().any(|named| named == action)
        {
            found.push(action.to_owned());
        }
    }
    found
}

/// What `arguments` ask of the action `described`, as `GET /v1/plugin-actions` lists it.
/// `answers` holds what each reading action of [`choice_actions`] answered, where it did.
pub(crate) fn asked(
    described: &Value,
    arguments: &[String],
    answers: &HashMap<String, Value>,
) -> Result<Asked, Error> {
    if let [only] = arguments
        && only.trim_start().starts_with('{')
    {
        return match serde_json::from_str::<Value>(only) {
            Ok(body) if body.is_object() => Ok(Asked::Body(body)),
            _ => Err(Error::CannotRun(format!(
                "\"{only}\" is not a JSON object, which is the body as it is"
            ))),
        };
    }
    let command = command(described, answers);
    let matches = match command.clone().try_get_matches_from(arguments) {
        Ok(matches) => matches,
        Err(error) if error.kind() == ErrorKind::DisplayHelp => {
            return Ok(Asked::Help(error.render().to_string()));
        }
        Err(error) => return Err(Error::CannotRun(error.render().to_string())),
    };
    body(&described["input"], &matches).map(Asked::Body)
}

/// The properties of `input`, the required ones first, each in the order of their names.
fn properties(input: &Value) -> Vec<(&String, &Value, bool)> {
    let required: Vec<&str> = input["required"]
        .as_array()
        .map(|names| names.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut found: Vec<_> = input["properties"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, schema)| (name, schema, required.contains(&name.as_str())))
        .collect();
    found.sort_by_key(|(_, _, required)| !required);
    found
}

/// What a value of `schema` is, for help.
fn kind(schema: &Value) -> &'static str {
    match (schema["type"].as_str(), schema["format"].as_str()) {
        (_, Some(FLAG)) => "FLAG",
        (_, Some(GROUP)) => "GROUP",
        (Some("string"), _) => "TEXT",
        (Some("integer"), _) => "INTEGER",
        (Some("number"), _) => "NUMBER",
        (Some("boolean"), _) => "true|false",
        (Some("array"), _) => "VALUE",
        _ => "JSON",
    }
}

fn command(described: &Value, answers: &HashMap<String, Value>) -> Command {
    let plugin = described["plugin"].as_str().unwrap_or_default();
    let action = described["name"].as_str().unwrap_or_default();
    let called = described["command"].as_str().map_or_else(
        || format!("iof plugin act {plugin} {action}"),
        str::to_owned,
    );
    let mut command = Command::new(called.clone())
        .no_binary_name(true)
        .about(
            described["description"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
        )
        .after_help(format!(
            "Or give the body as one JSON object, as in {called} '{{...}}'"
        ));
    for (name, schema, required) in properties(&described["input"]) {
        let item = if schema["type"] == "array" {
            &schema["items"]
        } else {
            schema
        };
        let words: Vec<&str> = ["title", "description"]
            .into_iter()
            .filter_map(|key| schema[key].as_str())
            .collect();
        let mut help = words.join(": ");
        if schema["type"] == "array" {
            help.push_str(" (one value each time it is given)");
        }
        if let Some(default) = schema.get("default") {
            help.push_str(&format!(" [default: {default}]"));
        }
        let mut arg = Arg::new(name.clone())
            .long(option(name))
            .value_name(kind(item))
            .help(help.trim().to_owned())
            .required(required && schema.get("default").is_none());
        arg = if schema["type"] == "array" {
            arg.action(ArgAction::Append)
        } else if item["type"] == "boolean" {
            arg.num_args(0..=1).default_missing_value("true")
        } else {
            arg
        };
        let choices: Option<Vec<String>> = item["enum"].as_array().map(|choices| {
            choices
                .iter()
                .map(|choice| choice.as_str().map_or(choice.to_string(), str::to_owned))
                .collect()
        });
        if let Some(choices) = choices {
            arg = arg.value_parser(PossibleValuesParser::new(choices));
        } else if let Some(from) = item.get(CHOICES_FROM) {
            let listed = from["action"]
                .as_str()
                .and_then(|action| answers.get(action))
                .map(|answer| iof_plugin_actions::choices(from, answer))
                .unwrap_or_default();
            if !listed.is_empty() {
                let values = listed.into_iter().map(|choice| {
                    let value = PossibleValue::new(choice.value.clone());
                    if choice.label == choice.value {
                        value
                    } else {
                        value.help(choice.label)
                    }
                });
                arg = arg.value_parser(PossibleValuesParser::new(values));
            }
        }
        command = command.arg(arg);
    }
    command
}

/// The body the options make, with the default of each property not given.
fn body(input: &Value, matches: &ArgMatches) -> Result<Value, Error> {
    let mut body = Map::new();
    for (name, schema, _) in properties(input) {
        let given: Vec<&String> = matches
            .get_many::<String>(name)
            .map(Iterator::collect)
            .unwrap_or_default();
        let value = if given.is_empty() {
            match schema.get("default") {
                Some(default) => default.clone(),
                None => continue,
            }
        } else if schema["type"] == "array" {
            Value::Array(
                given
                    .iter()
                    .map(|text| value(name, &schema["items"], text))
                    .collect::<Result<_, _>>()?,
            )
        } else {
            value(name, schema, given[0])?
        };
        body.insert(name.clone(), value);
    }
    Ok(Value::Object(body))
}

/// The JSON of `text`, given for `--name`, as `schema` takes it.
fn value(name: &str, schema: &Value, text: &str) -> Result<Value, Error> {
    let wrong = |what: &str| {
        Error::CannotRun(format!(
            "--{} takes {what}, and \"{text}\" is not",
            option(name)
        ))
    };
    if let Some(choices) = schema["enum"].as_array()
        && let Some(choice) = choices
            .iter()
            .find(|choice| choice.as_str().map_or(choice.to_string(), str::to_owned) == text)
    {
        return Ok(choice.clone());
    }
    match schema["type"].as_str() {
        Some("string") => Ok(Value::String(text.to_owned())),
        Some("integer") => text
            .parse::<i64>()
            .map(Value::from)
            .map_err(|_| wrong("a whole number")),
        Some("number") => text
            .parse::<f64>()
            .ok()
            .and_then(serde_json::Number::from_f64)
            .map(Value::Number)
            .ok_or_else(|| wrong("a number")),
        Some("boolean") => text
            .parse::<bool>()
            .map(Value::Bool)
            .map_err(|_| wrong("true or false")),
        _ => serde_json::from_str(text).map_err(|_| wrong("JSON")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tune() -> Value {
        json!({
            "plugin": "watch",
            "name": "tune",
            "description": "Takes a field of each kind",
            "input": {
                "type": "object",
                "required": ["flag", "count"],
                "properties": {
                    "flag": {"type": "string", "format": "iof-flag", "title": "Flag"},
                    "group": {"type": "string", "format": "iof-group"},
                    "note": {"type": "string", "title": "Note", "default": "hello"},
                    "count": {"type": "integer", "default": 3},
                    "share": {"type": "number"},
                    "loud": {"type": "boolean"},
                    "speed": {"type": "string", "enum": ["slow", "fast"]},
                    "tags": {"type": "array", "items": {"type": "string"}},
                    "steps": {"type": "array", "items": {"type": "object",
                              "properties": {"percent": {"type": "integer"}}}},
                    "wait_seconds": {"type": "integer"},
                },
            },
        })
    }

    fn asked(described: &Value, arguments: &[String]) -> Result<Asked, Error> {
        super::asked(described, arguments, &HashMap::new())
    }

    fn args(text: &str) -> Vec<String> {
        text.split(' ').map(str::to_owned).collect()
    }

    #[test]
    fn each_kind_of_input_is_an_option() {
        let given = asked(
            &tune(),
            &args(
                "--flag radio --group beta --share 0.5 --loud --speed fast --tags a --tags b \
                 --steps {\"percent\":5} --wait-seconds 60",
            ),
        )
        .unwrap();
        assert_eq!(
            given,
            Asked::Body(json!({
                "flag": "radio", "group": "beta", "note": "hello", "count": 3, "share": 0.5,
                "loud": true, "speed": "fast", "tags": ["a", "b"], "steps": [{"percent": 5}],
                "wait_seconds": 60,
            }))
        );
        let Asked::Body(off) = asked(&tune(), &args("--flag radio --loud false")).unwrap() else {
            panic!("a body")
        };
        assert_eq!(off["loud"], false);
    }

    /// With no options the defaults are still sent, as the web form sends them.
    #[test]
    fn no_options_send_the_defaults() {
        let mut described = tune();
        described["input"]["required"] = json!(["count"]);
        assert_eq!(
            asked(&described, &[]).unwrap(),
            Asked::Body(json!({"note": "hello", "count": 3}))
        );
    }

    #[test]
    fn a_json_object_is_the_body_as_it_is() {
        assert_eq!(
            asked(&tune(), &[r#"{"flag":"radio"}"#.to_owned()]).unwrap(),
            Asked::Body(json!({"flag": "radio"}))
        );
        assert!(asked(&tune(), &["{1".to_owned()]).is_err());
    }

    #[test]
    fn help_is_made_from_the_description() {
        let Asked::Help(help) = asked(&tune(), &args("--help")).unwrap() else {
            panic!("help")
        };
        for said in [
            "Takes a field of each kind",
            "--flag <FLAG>",
            "--group <GROUP>",
            "--note <TEXT>",
            "[default: \"hello\"]",
            "[possible values: slow, fast]",
            "--wait-seconds <INTEGER>",
            "iof plugin act watch tune '{...}'",
        ] {
            assert!(help.contains(said), "{said}: {help}");
        }
    }

    fn picking() -> Value {
        json!({
            "plugin": "watch",
            "name": "pick",
            "description": "Picks a place",
            "input": {"type": "object", "properties": {
                "place": {"type": "string", "title": "Place", "iof-choices": {"action": "places",
                          "list": "places", "value": "id", "label": "name"}},
            }},
        })
    }

    /// A string's choices come from the reading action its schema names: its help lists
    /// them by label and a value not among them is refused with the list (IOF-393).
    #[test]
    fn a_strings_choices_are_listed_and_held_to() {
        assert_eq!(choice_actions(&picking()), ["places"]);
        let answers = HashMap::from([(
            "places".to_owned(),
            json!({"places": [{"id": "beta", "name": "Group beta"}, {"id": "lab"}]}),
        )]);
        let Asked::Help(help) = super::asked(&picking(), &args("--help"), &answers).unwrap() else {
            panic!("help")
        };
        for said in ["beta: Group beta", "lab"] {
            assert!(help.contains(said), "{said}: {help}");
        }
        assert_eq!(
            super::asked(&picking(), &args("--place beta"), &answers).unwrap(),
            Asked::Body(json!({"place": "beta"}))
        );
        let Err(Error::CannotRun(refused)) =
            super::asked(&picking(), &args("--place gamma"), &answers)
        else {
            panic!("gamma was not refused")
        };
        assert!(refused.contains("gamma"), "{refused}");
        assert!(refused.contains("beta, lab"), "{refused}");
        // With no choices read, the value is sent as it is and the plugin decides.
        assert_eq!(
            asked(&picking(), &args("--place gamma")).unwrap(),
            Asked::Body(json!({"place": "gamma"}))
        );
    }

    #[test]
    fn what_does_not_fit_is_refused_before_it_is_sent() {
        for (given, said) in [
            ("--count 3", "--flag <FLAG>"),
            ("--flag radio --count x", "a whole number"),
            ("--flag radio --share x", "a number"),
            ("--flag radio --speed warp", "warp"),
            ("--flag radio --steps x", "JSON"),
            ("--flag radio --nope 1", "--nope"),
        ] {
            let Err(Error::CannotRun(refused)) = asked(&tune(), &args(given)) else {
                panic!("{given} was not refused")
            };
            assert!(refused.contains(said), "{given}: {refused}");
        }
    }
}
