//! The pages for plugins, for install admins: each plugin with its state, status, grant,
//! limits and settings, and the forms that install, change and remove one (IOF-198,
//! IOF-199, IOF-207, IOF-230), and the publishers whose signatures are trusted (IOF-309,
//! IOF-312). The API refuses the pages' reads to anyone else. See "Pages" in
//! `design/ui.md`.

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

/// A size as a person reads it: whole MiB or KiB when it is, bytes when it is not.
fn bytes(count: u64) -> String {
    match count {
        0 => "0 bytes".to_owned(),
        count if count % (1 << 20) == 0 => format!("{} MiB", count >> 20),
        count if count % (1 << 10) == 0 => format!("{} KiB", count >> 10),
        count => format!("{count} bytes"),
    }
}

/// Who signed a plugin, such as "acme", or "unsigned".
fn signed_by(plugin: &Value) -> String {
    let signed = &plugin["signed_by"];
    if signed.is_null() {
        return "unsigned".to_owned();
    }
    let untrusted = if signed["trusted"] == true {
        ""
    } else {
        ", whose key is no longer trusted"
    };
    format!(
        "signed by {}, version {}{untrusted}",
        text(&signed["publisher"]),
        text(&plugin["version"])
    )
}

/// The trusted publishers, each but IoF's own with a button that removes it, and the form
/// that adds one.
fn publishers(session: &Session, listed: &Value) -> String {
    let rows: String = items(&listed["publishers"])
        .map(|publisher| {
            let name = text(&publisher["name"]);
            let remove = if publisher["built_in"] == true {
                "built in".to_owned()
            } else {
                form(session, "publisher-remove", &[("name", name)], "", "Remove")
            };
            format!(
                "<tr><td>{}</td><td><code>{}</code></td><td>{remove}</td></tr>",
                escape(name),
                escape(text(&publisher["fingerprint"])),
            )
        })
        .collect();
    let mut body = "<h2>Publishers</h2><p>A plugin is installed from a URL or a repository's \
                    release only when one of these signed it.</p>"
        .to_owned();
    if rows.is_empty() {
        body.push_str("<p class=\"empty\">No publisher is trusted yet.</p>");
    } else {
        body.push_str(&table(&["Name", "Fingerprint", ""], &rows));
    }
    let inputs = format!(
        "{} <label>The second line of its minisign.pub {}</label>",
        input("name", "publisher name", ""),
        input("key", "publisher key", ""),
    );
    body.push_str(&form(session, "publisher-add", &[], &inputs, "Add"));
    body
}

/// What a plugin declares it needs, such as "asks for 64 MiB and 500 ms per call".
fn asks_for(plugin: &Value) -> String {
    let declared = &plugin["declared"];
    format!(
        "asks for {} and {} ms per call",
        bytes(declared["memory_bytes"].as_u64().unwrap_or_default()),
        declared["call_timeout_ms"].as_u64().unwrap_or_default(),
    )
}

/// What a plugin's calls used, such as "peak memory 3 MiB, slowest call 12 ms".
fn used(plugin: &Value) -> String {
    format!(
        "peak memory {}, slowest call {} ms",
        bytes(
            plugin["used"]["peak_memory_bytes"]
                .as_u64()
                .unwrap_or_default()
        ),
        plugin["used"]["slowest_call_ms"]
            .as_u64()
            .unwrap_or_default(),
    )
}

fn limit_inputs(memory: &str, timeout: &str) -> String {
    format!(
        "<label>Memory in bytes, empty for what it asks for {}</label> \
         <label>Time of a call in ms, empty for what it asks for {}</label>",
        input("memory_bytes", "memory limit in bytes", memory),
        input("call_timeout_ms", "time limit of a call in ms", timeout),
    )
}

/// The limit a form shows as typed: empty when no install admin gave one.
fn overridden(plugin: &Value, limit: &str) -> String {
    let given = &plugin["given"][limit];
    if given.is_null() {
        String::new()
    } else {
        number(given)
    }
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
                "<tr><td><a href=\"{}\">{}</a></td><td>{}</td><td>{}</td><td>{}</td>\
                 <td>{}</td><td>{}</td></tr>",
                session.href(&format!("/ui/plugins/{}", segment(name))),
                escape(name),
                escape(text(&plugin["state"])),
                escape(&asks_for(plugin)),
                escape(&used(plugin)),
                escape(text(&plugin["summary"])),
                escape(&signed_by(plugin)),
            )
        })
        .collect();
    let trusted = match ui.read(&session, "/v1/publishers").await {
        Ok(trusted) => trusted,
        Err(response) => return response,
    };
    let mut body = if rows.is_empty() {
        "<p class=\"empty\">No plugins yet.</p>".to_owned()
    } else {
        table(
            &[
                "Name",
                "State",
                "Needs",
                "Used",
                "What it says it does",
                "Publisher",
            ],
            &rows,
        )
    };
    body.push_str(&format!(
        "<h2>Install a plugin</h2><p>A new plugin is off and granted nothing. It is held to the \
         memory and time it asks for, unless you give others. It is installed under the name it \
         declares, unless you give a name. Give its file, the https URL the server is to \
         download it from, with the .sha256 and .minisig files beside it, or a repository's \
         release as github:owner/repo@version.</p>\
         <form method=\"post\" action=\"{}\" enctype=\"multipart/form-data\">{}\
         {} <label>Component file <input type=\"file\" name=\"file\" \
         aria-label=\"component file\"></label> \
         <label>Its signature, if it has one <input type=\"file\" name=\"signature\" \
         aria-label=\"signature file\"></label> <label>Or its URL or release {}</label> {} {}</form>",
        session.href("/ui/plugins"),
        session.csrf_field(),
        input("name", "name", ""),
        input("source", "URL", ""),
        limit_inputs("", ""),
        super::button("Review"),
    ));
    body.push_str(&publishers(&session, &trusted));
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
            // A file input that was left alone sends a part with nothing in it.
            "file" | "signature" | "source" if value.is_empty() => {}
            "file" => fields.push(("component".to_owned(), BASE64.encode(value))),
            "csrf" | "name" | "source" | "signature" | "memory_bytes" | "call_timeout_ms" => {
                fields.push((name, String::from_utf8_lossy(&value).into_owned()));
            }
            _ => {}
        }
    }
    let given = |wanted: &str| fields.iter().any(|(name, _)| name == wanted);
    if !given("component") && !given("source") {
        return bad("choose the plugin's file, or give its URL");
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
    let from = plugin["source"]
        .as_str()
        .map_or_else(|| "a file".to_owned(), |source| source.to_owned());
    let fingerprint = plugin["signed_by"]["fingerprint"]
        .as_str()
        .map_or_else(String::new, |print| format!(", key {print}"));
    body.push_str(&format!(
        "<p>Installed from {}; {}{}.</p>",
        escape(&from),
        escape(&signed_by(&plugin)),
        escape(&fingerprint),
    ));
    if from.starts_with(crate::plugins::forge::SCHEME) {
        body.push_str(&form(
            &session,
            "plugin-update",
            &[("name", &name)],
            &format!(
                "<label>Another trusted publisher's fingerprint, if it changed its key {}</label>",
                input("publisher", "new publisher's fingerprint", ""),
            ),
            "Update",
        ));
    }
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
    body.push_str(&format!(
        "<p>This plugin {}. It is held to {} and {} ms per call. So far its calls used: {}.</p>",
        escape(&asks_for(&plugin)),
        bytes(plugin["memory_bytes"].as_u64().unwrap_or_default()),
        plugin["call_timeout_ms"].as_u64().unwrap_or_default(),
        escape(&used(&plugin)),
    ));
    body.push_str(&form(
        &session,
        "plugin-limits",
        &[("name", &name)],
        &limit_inputs(
            &overridden(&plugin, "memory_bytes"),
            &overridden(&plugin, "call_timeout_ms"),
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
