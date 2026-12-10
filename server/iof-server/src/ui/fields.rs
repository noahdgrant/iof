//! The page of the custom field definitions, and how the other pages show and take values,
//! one `name=value` a line, and a group's conditions, one a line (IOF-225, IOF-230,
//! IOF-256). See "In `iof-client`, `iof` and
//! the web UI" in `design/fields/decisions/2026-12-10-fields-devices-report.md`. Its forms
//! post to `/ui/change`; see `forms`.

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::Response;
use serde_json::{Map, Value};

use super::forms::{checkbox, form, input, table, textarea};
use super::{Session, Ui, escape, items, page};
use crate::conditions::Condition;
use crate::roles;

/// The `name=value` of each member of a JSON object, not escaped. A value that is not
/// there, such as the fields of a device with none, gives none.
fn lines(values: &Value) -> Vec<String> {
    values
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, value)| format!("{name}={}", value.as_str().unwrap_or_default()))
        .collect()
}

/// The values as a page shows them, joined by `between`, or a dash for none.
pub(super) fn shown(values: &Value, between: &str) -> String {
    let listed: Vec<String> = lines(values).iter().map(|line| escape(line)).collect();
    if listed.is_empty() {
        "—".to_owned()
    } else {
        listed.join(between)
    }
}

/// The values of a device as its page shows them, each with where it came from and when
/// (IOF-261), or a dash for none.
pub(super) fn sourced(values: &Value, sources: &Value) -> String {
    let listed: Vec<String> = values
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, value)| {
            let source = &sources[name.as_str()];
            let from = if source["source"] == "device" {
                "from the device"
            } else {
                "from an operator"
            };
            let at = source["at"]
                .as_i64()
                .map_or(String::new(), |at| format!(", {}", super::time(at)));
            let value = value.as_str().unwrap_or_default();
            let line = escape(&format!("{name}={value}"));
            format!("{line} <small>{from}{at}</small>")
        })
        .collect();
    if listed.is_empty() {
        "—".to_owned()
    } else {
        listed.join("<br>")
    }
}

/// The values of a device an operator set, which are those its form changes.
pub(super) fn operators(values: &Value, sources: &Value) -> Value {
    let set = values
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(name, _)| sources[name.as_str()]["source"] != "device")
        .map(|(name, value)| (name.clone(), value.clone()));
    Value::Object(set.collect())
}

/// The values in small type under a name in a table, or nothing for none.
pub(super) fn under(values: &Value) -> String {
    if values.is_object() {
        format!("<br><small>{}</small>", shown(values, "<br>"))
    } else {
        String::new()
    }
}

/// A box filled with `values`, so changing one keeps the rest.
pub(super) fn boxed(name: &str, values: &Value) -> String {
    let lines = lines(values);
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    textarea(name, "name=value, one a line", &lines)
}

/// The values a box holds, as the API takes them. A name ends at the first `=`, which no
/// field's name holds.
pub(super) fn parsed(text: &str) -> Result<Map<String, Value>, String> {
    let mut values = Map::new();
    for line in text.lines().filter(|line| !line.is_empty()) {
        let (name, value) = line
            .split_once('=')
            .ok_or_else(|| format!("\"{line}\" is not name=value"))?;
        if values.insert(name.to_owned(), value.into()).is_some() {
            return Err(format!("give the field {name} once"));
        }
    }
    Ok(values)
}

/// The conditions of a group as the API shows it, one line each, not escaped: those of its
/// `match` or of its `conditions`. A group that lists its devices has none.
pub(super) fn condition_lines(group: &Value) -> Vec<String> {
    let listed = items(&group["conditions"])
        .filter_map(|object| Condition::given(object.clone()).ok())
        .map(|condition| condition.line());
    lines(&group["match"]).into_iter().chain(listed).collect()
}

/// The form that makes a field definition.
fn new_form(session: &Session) -> String {
    let reported = checkbox(
        "reported",
        "yes",
        "reported by devices (device only)",
        false,
    );
    let inputs = format!(
        "<select name=\"on\" aria-label=\"On\"><option value=\"device\">device</option>\
         <option value=\"flag\">flag</option></select> {} {} {reported}",
        input("name", "name", ""),
        checkbox("version", "yes", "holds a version (device only)", false)
    );
    form(session, "field-new", &[], &inputs, "Review")
}

pub(super) async fn fields_page(State(ui): State<Ui>, headers: HeaderMap, uri: Uri) -> Response {
    let session = match ui.reading(&headers, &uri).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    let listed = match ui.read(&session, "/v1/fields").await {
        Ok(listed) => listed,
        Err(response) => return response,
    };
    let manages = roles::admin(&session.caller).is_ok() && !session.caller.own_flags;
    let rows: String = ["device", "flag"]
        .iter()
        .flat_map(|on| {
            items(&listed[*on])
                .filter_map(Value::as_str)
                .map(move |name| (*on, name))
        })
        .map(|(on, name)| {
            let remove = if manages {
                let hidden = [("on", on), ("name", name)];
                format!(
                    "<td>{}</td>",
                    form(&session, "field-remove", &hidden, "", "Remove")
                )
            } else {
                String::new()
            };
            let marked = |list: &str| on == "device" && items(&listed[list]).any(|v| v == name);
            let mut mark = String::new();
            if marked("versions") {
                mark.push_str(" <small>version</small>");
            }
            if marked("reported") {
                mark.push_str(" <small>reported by devices</small>");
            }
            format!(
                "<tr><td>{on}</td><td>{}{mark}</td>{remove}</tr>",
                escape(name)
            )
        })
        .collect();
    let mut body = if rows.is_empty() {
        "<p class=\"empty\">No custom fields yet.</p>".to_owned()
    } else if manages {
        table(&["On", "Field", ""], &rows)
    } else {
        table(&["On", "Field"], &rows)
    };
    if manages {
        body.push_str("<h2>New field</h2>");
        body.push_str(&new_form(&session));
    }
    page(StatusCode::OK, "Fields", Some(&session), &body)
}
