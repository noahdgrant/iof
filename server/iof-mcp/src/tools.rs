//! The tools, from the OpenAPI document. A tool is named by the operation's `operationId`
//! and takes its path, query and header parameters by name (the project header as
//! `project`) and its JSON request body as `body`.

use std::collections::{BTreeMap, BTreeSet};

use rmcp::model::{Tool, ToolAnnotations};
use serde_json::{Map, Value, json};

use crate::Call;

const SCHEMAS: &str = "#/components/schemas/";
const METHODS: [&str; 5] = ["delete", "get", "patch", "post", "put"];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Place {
    Path,
    Query,
    Project,
}

#[derive(Debug)]
struct Parameter {
    name: String,
    place: Place,
    /// Whether it takes a list, each value of which is sent as a parameter of its own.
    list: bool,
}

/// One operation of the API, and its tool.
#[derive(Debug)]
pub(crate) struct Operation {
    pub(crate) tool: Tool,
    method: String,
    /// The path's segments after `/v1`, a parameter as `{name}`.
    path: Vec<String>,
    parameters: Vec<Parameter>,
    takes_body: bool,
    required: BTreeSet<String>,
}

/// Every operation under `/v1`, ordered by name.
pub(crate) fn operations(document: &Value) -> Result<Vec<Operation>, String> {
    let paths = document["paths"]
        .as_object()
        .ok_or("the OpenAPI document has no paths")?;
    let mut found = BTreeMap::new();
    for (path, item) in paths {
        let Some(route) = path.strip_prefix("/v1/") else {
            continue;
        };
        for method in METHODS {
            let Some(described) = item.get(method) else {
                continue;
            };
            let operation = operation(document, route, method, item, described)?;
            let name = operation.tool.name.to_string();
            if found.insert(name.clone(), operation).is_some() {
                return Err(format!("two operations are named {name}"));
            }
        }
    }
    Ok(found.into_values().collect())
}

fn operation(
    document: &Value,
    route: &str,
    method: &str,
    item: &Value,
    described: &Value,
) -> Result<Operation, String> {
    let name = described["operationId"]
        .as_str()
        .ok_or_else(|| format!("{} /v1/{route} has no operationId", method.to_uppercase()))?;
    let mut properties = Map::new();
    let mut required = BTreeSet::new();
    let mut parameters = Vec::new();
    let mut add = |argument: &str, schema: Value, needed: bool| {
        if properties.insert(argument.to_owned(), schema).is_some() {
            return Err(format!("{name} takes two arguments named \"{argument}\""));
        }
        if needed {
            required.insert(argument.to_owned());
        }
        Ok(())
    };
    let listed = [&item["parameters"], &described["parameters"]];
    for parameter in listed.into_iter().filter_map(Value::as_array).flatten() {
        let parameter = resolved(document, parameter)?;
        let Some(sent_as) = parameter["name"].as_str() else {
            continue;
        };
        let (argument, place) = match parameter["in"].as_str() {
            Some("path") => (sent_as, Place::Path),
            Some("query") => (sent_as, Place::Query),
            Some("header") if sent_as.eq_ignore_ascii_case("IoF-Project") => {
                ("project", Place::Project)
            }
            _ => continue,
        };
        let mut schema = parameter.get("schema").cloned().unwrap_or(json!({}));
        if let (Some(schema), Some(description)) =
            (schema.as_object_mut(), parameter.get("description"))
        {
            schema.insert("description".to_owned(), description.clone());
        }
        let needed = place == Place::Path || parameter["required"] == true;
        let list = place == Place::Query && schema["type"] == "array";
        add(argument, schema, needed)?;
        parameters.push(Parameter {
            name: argument.to_owned(),
            place,
            list,
        });
    }
    let body = &described["requestBody"];
    let body_schema = body["content"]["application/json"].get("schema");
    if let Some(schema) = body_schema {
        add("body", schema.clone(), body["required"] == true)?;
    }

    let mut input = Map::new();
    input.insert("type".to_owned(), json!("object"));
    let mut properties = Value::Object(properties);
    let definitions = definitions(document, &mut properties)?;
    input.insert("properties".to_owned(), properties);
    if !required.is_empty() {
        input.insert("required".to_owned(), json!(required));
    }
    input.insert("additionalProperties".to_owned(), json!(false));
    if !definitions.is_empty() {
        input.insert("$defs".to_owned(), Value::Object(definitions));
    }

    let words: Vec<&str> = ["summary", "description"]
        .into_iter()
        .filter_map(|key| described[key].as_str())
        .collect();
    // A route that changes nothing though it is not a GET is marked in the document.
    let read_only = method == "get" || described["x-iof-read-only"] == true;
    let tool = Tool::new(name.to_owned(), words.join("\n\n"), input)
        .with_annotations(ToolAnnotations::new().read_only(read_only));
    Ok(Operation {
        tool,
        method: method.to_uppercase(),
        path: route.split('/').map(str::to_owned).collect(),
        parameters,
        takes_body: body_schema.is_some(),
        required,
    })
}

/// What a `$ref` into the document names, or the value itself.
fn resolved<'a>(document: &'a Value, value: &'a Value) -> Result<&'a Value, String> {
    let Some(reference) = value["$ref"].as_str() else {
        return Ok(value);
    };
    reference
        .strip_prefix('#')
        .and_then(|pointer| document.pointer(pointer))
        .ok_or_else(|| format!("the OpenAPI document has no {reference}"))
}

/// Points every schema reference in `schema` at `$defs`, and returns the definitions it
/// reaches, so a tool's input schema stands alone.
fn definitions(document: &Value, schema: &mut Value) -> Result<Map<String, Value>, String> {
    fn point(value: &mut Value, wanted: &mut Vec<String>) {
        match value {
            Value::Object(map) => {
                for (key, value) in map {
                    match value.as_str().and_then(|text| text.strip_prefix(SCHEMAS)) {
                        Some(name) if key == "$ref" => {
                            wanted.push(name.to_owned());
                            *value = json!(format!("#/$defs/{name}"));
                        }
                        _ => point(value, wanted),
                    }
                }
            }
            Value::Array(values) => values.iter_mut().for_each(|v| point(v, wanted)),
            _ => {}
        }
    }
    let mut wanted = Vec::new();
    point(schema, &mut wanted);
    let mut definitions = Map::new();
    while let Some(name) = wanted.pop() {
        if definitions.contains_key(&name) {
            continue;
        }
        let reference = json!({"$ref": format!("{SCHEMAS}{name}")});
        let mut definition = resolved(document, &reference)?.clone();
        point(&mut definition, &mut wanted);
        definitions.insert(name, definition);
    }
    Ok(definitions)
}

/// The text a path or a query carries for a string or an integer.
fn text(value: Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text),
        Value::Number(number) if !number.is_f64() => Some(number.to_string()),
        _ => None,
    }
}

impl Operation {
    /// The call a tool call's arguments make. An argument the tool does not take is
    /// refused, so a misspelt `project` can't change the key's own project instead.
    pub(crate) fn call(&self, mut arguments: Map<String, Value>) -> Result<Call, String> {
        let tool = &self.tool.name;
        if let Some(name) = self
            .required
            .iter()
            .find(|name| !arguments.contains_key(*name))
        {
            return Err(format!("{tool} needs the argument \"{name}\""));
        }
        let mut call = Call {
            method: self.method.clone(),
            path: Vec::new(),
            query: Vec::new(),
            project: None,
            body: None,
        };
        if self.takes_body {
            call.body = arguments.remove("body");
        }
        let mut path = BTreeMap::new();
        for parameter in &self.parameters {
            let Some(value) = arguments.remove(&parameter.name) else {
                continue;
            };
            let name = &parameter.name;
            let value = match value {
                Value::Array(values) if parameter.list => {
                    for value in values {
                        let value = text(value).ok_or_else(|| {
                            format!("\"{name}\" must be a list of strings or integers")
                        })?;
                        call.query.push((name.clone(), value));
                    }
                    continue;
                }
                value => value,
            };
            let text =
                text(value).ok_or_else(|| format!("\"{name}\" must be a string or an integer"))?;
            match parameter.place {
                Place::Path if text.is_empty() => {
                    return Err(format!("\"{name}\" must not be empty"));
                }
                Place::Path => {
                    path.insert(format!("{{{name}}}"), text);
                }
                Place::Query => call.query.push((name.clone(), text)),
                Place::Project => call.project = Some(text),
            }
        }
        if let Some(name) = arguments.keys().next() {
            return Err(format!("{tool} takes no argument \"{name}\""));
        }
        call.path = self
            .path
            .iter()
            .map(|segment| path.get(segment).unwrap_or(segment).clone())
            .collect();
        Ok(call)
    }
}
