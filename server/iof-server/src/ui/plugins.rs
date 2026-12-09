//! The pages for plugins, for install admins: each plugin with its state, status, grant,
//! limits and settings, and the forms that install, change and remove one (IOF-198,
//! IOF-199, IOF-207, IOF-230). The API refuses the pages' reads to anyone else. See "Pages"
//! in `design/ui/v1.6.md`.

use axum::extract::{Multipart, Path, State};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::Response;
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::Value;

use super::forms::{checkbox, confirm, form, input, table, textarea};
use super::{Session, Ui, escape, items, page, problem, segment, time};
use crate::webhooks::EVENT_TYPES;

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn strings(value: &Value) -> Vec<&str> {
    items(value).filter_map(Value::as_str).collect()
}

fn number(value: &Value) -> String {
    value
        .as_u64()
        .map_or_else(String::new, |number| number.to_string())
}

/// A list of choices, with `chosen` selected.
fn select(name: &str, label: &str, options: &[(&str, &str)], chosen: &str) -> String {
    let options: String = options
        .iter()
        .map(|(value, shown)| {
            let selected = if *value == chosen { " selected" } else { "" };
            format!("<option value=\"{value}\"{selected}>{shown}</option>")
        })
        .collect();
    format!(
        "<select name=\"{}\" aria-label=\"{}\">{options}</select>",
        escape(name),
        escape(label)
    )
}

fn limit_inputs(memory: &str, timeout: &str) -> String {
    format!(
        "<label>Memory in bytes {}</label> <label>Time of a call in ms {}</label>",
        input("memory_bytes", "memory limit in bytes", memory),
        input("call_timeout_ms", "time limit of a call in ms", timeout),
    )
}

pub(super) async fn plugins_page(State(ui): State<Ui>, headers: HeaderMap, uri: Uri) -> Response {
    let session = match ui.reading(&headers, &uri).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    let listed = match ui.read(&session, "/v1/plugins").await {
        Ok(listed) => listed,
        Err(response) => return response,
    };
    let rows: String = items(&listed["plugins"])
        .map(|plugin| {
            let name = text(&plugin["name"]);
            format!(
                "<tr><td><a href=\"{}\">{}</a></td><td>{}</td><td>{}</td></tr>",
                session.href(&format!("/ui/plugins/{}", segment(name))),
                escape(name),
                escape(text(&plugin["state"])),
                escape(text(&plugin["summary"])),
            )
        })
        .collect();
    let mut body = if rows.is_empty() {
        "<p class=\"empty\">No plugins yet.</p>".to_owned()
    } else {
        table(&["Name", "State", "What it says it does"], &rows)
    };
    body.push_str(&format!(
        "<h2>Install a plugin</h2><p>A new plugin is off and granted nothing.</p>\
         <form method=\"post\" action=\"{}\" enctype=\"multipart/form-data\">{}\
         {} <input type=\"file\" name=\"file\" aria-label=\"component file\"> {} \
         {}</form>",
        session.href("/ui/plugins"),
        session.csrf_field(),
        input("name", "name", ""),
        limit_inputs("", ""),
        super::button("Review"),
    ));
    page(StatusCode::OK, "Plugins", Some(&session), &body)
}

/// Answers the install form with the confirmation every change has, holding the file.
pub(super) async fn install(
    State(ui): State<Ui>,
    headers: HeaderMap,
    uri: Uri,
    mut posted: Multipart,
) -> Response {
    let mut session = match ui.session(&headers, &uri).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    // `/ui/plugins` is also a page, but this answer holds the file: no theme switch.
    session.answers_post = true;
    let bad = |message: &str| problem(StatusCode::BAD_REQUEST, Some(&session), message);
    let mut fields = vec![("action".to_owned(), "plugin-install".to_owned())];
    loop {
        let field = match posted.next_field().await {
            Ok(Some(field)) => field,
            Ok(None) => break,
            Err(error) => return bad(&error.body_text()),
        };
        let name = field.name().unwrap_or_default().to_owned();
        let value = match field.bytes().await {
            Ok(value) => value,
            Err(error) => return bad(&error.body_text()),
        };
        match name.as_str() {
            "file" if value.is_empty() => return bad("choose the plugin's file"),
            "file" => fields.push(("component".to_owned(), BASE64.encode(value))),
            "csrf" | "name" | "memory_bytes" | "call_timeout_ms" => {
                fields.push((name, String::from_utf8_lossy(&value).into_owned()));
            }
            _ => {}
        }
    }
    if !fields.iter().any(|(name, _)| name == "component") {
        return bad("choose the plugin's file");
    }
    confirm(&session, &fields)
}

fn status(plugin: &Value) -> String {
    let rows: String = items(&plugin["status"])
        .map(|line| {
            format!(
                "<tr><th>{}</th><td><pre>{}</pre></td></tr>",
                escape(text(&line["label"])),
                escape(text(&line["value"])),
            )
        })
        .collect();
    if rows.is_empty() {
        "<p class=\"empty\">It says nothing yet.</p>".to_owned()
    } else {
        format!("<table><tbody>{rows}</tbody></table>")
    }
}

fn settings_form(session: &Session, name: &str, plugin: &Value) -> String {
    let inputs: String = items(&plugin["settings_schema"])
        .map(|field| {
            let setting = text(&field["name"]);
            let named = format!("setting:{setting}");
            let given = text(&plugin["settings"][setting]);
            let control = match text(&field["kind"]) {
                "boolean" => select(
                    &named,
                    setting,
                    &[("", "not set"), ("true", "true"), ("false", "false")],
                    given,
                ),
                "number" => input(&escape(&named), &escape(setting), given),
                _ => textarea(
                    &escape(&named),
                    &escape(setting),
                    &given.lines().collect::<Vec<_>>(),
                ),
            };
            format!(
                "<p><strong>{}</strong>: {}<br>{control}</p>",
                escape(setting),
                escape(text(&field["description"])),
            )
        })
        .collect();
    if inputs.is_empty() {
        return "<p class=\"empty\">It takes no settings.</p>".to_owned();
    }
    form(
        session,
        "plugin-settings",
        &[("name", name)],
        &inputs,
        "Review",
    )
}

fn grant_form(session: &Session, name: &str, grant: &Value) -> String {
    let events: Vec<&str> = strings(&grant["events"]);
    let chosen: String = EVENT_TYPES
        .iter()
        .map(|event| checkbox("event", event, event, events.contains(event)))
        .collect();
    let inputs = [
        textarea(
            "projects",
            "projects, one a line",
            &strings(&grant["projects"]),
        ),
        input("role", "role, or empty for none", text(&grant["role"])),
        textarea(
            "groups",
            "limited to these groups, one a line",
            &strings(&grant["groups"]),
        ),
        checkbox(
            "own_flags",
            "yes",
            "only the flags it owns",
            grant["own_flags"] == true,
        ),
        format!("<fieldset><legend>Events it receives</legend>{chosen}</fieldset>"),
        input(
            "storage_bytes",
            "storage in bytes, or empty for none",
            &number(&grant["storage_bytes"]),
        ),
        checkbox("clock", "yes", "a clock and timers", grant["clock"] == true),
        textarea(
            "hosts",
            "hosts it may reach, one a line",
            &strings(&grant["hosts"]),
        ),
        select(
            "hook",
            "decision hook",
            &[
                ("", "not a decision hook"),
                ("allow", "a decision hook: allow when it has failed"),
                ("deny", "a decision hook: deny when it has failed"),
            ],
            text(&grant["decision_hook"]["on_no_answer"]),
        ),
    ]
    .into_iter()
    // A box that is filled no longer shows its hint, so each has a name beside it.
    .zip([
        "Projects",
        "Role",
        "Groups",
        "",
        "",
        "Storage in bytes",
        "",
        "Hosts",
        "Decision hook",
    ])
    .map(|(control, label)| match label {
        "" => format!("<p>{control}</p>"),
        _ => format!("<p><strong>{label}</strong><br>{control}</p>"),
    })
    .collect::<String>();
    form(
        session,
        "plugin-grant",
        &[("name", name)],
        &inputs,
        "Review",
    )
}

pub(super) async fn plugin_page(
    State(ui): State<Ui>,
    headers: HeaderMap,
    uri: Uri,
    Path(name): Path<String>,
) -> Response {
    let session = match ui.reading(&headers, &uri).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    let plugin = match ui
        .read(&session, &format!("/v1/plugins/{}", segment(&name)))
        .await
    {
        Ok(plugin) => plugin,
        Err(response) => return response,
    };
    let enabled = plugin["enabled"] == true;
    let failure = plugin["failure"]["reason"].as_str().map(|reason| {
        format!(
            "<p class=\"problem\">Failed at {}: {}</p>",
            time(plugin["failure"]["at"].as_i64().unwrap_or_default()),
            escape(reason),
        )
    });
    let switch = |to: &str, label: &str| {
        form(
            &session,
            "plugin-enable",
            &[("name", &name), ("enabled", to)],
            "",
            label,
        )
    };
    let mut body = format!(
        "<p>{}</p><p>State: <strong>{}</strong></p>{}<p><small>SHA-256 {}</small></p>",
        escape(text(&plugin["summary"])),
        escape(text(&plugin["state"])),
        failure.as_deref().unwrap_or_default(),
        escape(text(&plugin["sha256"])),
    );
    if !enabled {
        body.push_str(&switch("yes", "Turn on"));
    } else {
        body.push_str(&switch("no", "Turn off"));
        if failure.is_some() {
            body.push_str(&switch("yes", "Run it again"));
        }
    }
    body.push_str("<h2>Status</h2>");
    body.push_str(&status(&plugin));
    body.push_str("<h2>Settings</h2>");
    body.push_str(&settings_form(&session, &name, &plugin));
    body.push_str("<h2>Grant</h2>");
    body.push_str(&grant_form(&session, &name, &plugin["grant"]));
    body.push_str("<h2>Limits</h2>");
    body.push_str(&form(
        &session,
        "plugin-limits",
        &[("name", &name)],
        &limit_inputs(
            &number(&plugin["memory_bytes"]),
            &number(&plugin["call_timeout_ms"]),
        ),
        "Review",
    ));
    body.push_str("<h2>Remove</h2>");
    body.push_str(&form(
        &session,
        "plugin-remove",
        &[("name", &name)],
        "",
        "Remove",
    ));
    page(
        StatusCode::OK,
        &format!("Plugin {name}"),
        Some(&session),
        &body,
    )
}
