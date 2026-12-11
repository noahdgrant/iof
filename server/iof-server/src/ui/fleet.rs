//! The pages of the fleet: the groups, the devices and each device, with the forms that
//! change them. Where a person may change what they may not read, the page offers the
//! forms with the group or device typed in, since the API allows the change.

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::Response;
use serde_json::Value;

use super::forms::{form, input, table, textarea};
use super::{Session, Ui, escape, fields, items, page, segment, time};
use crate::roles::{self, Permission};

/// The form that sets a group's devices: of `group`, filled with its `members`, or of a
/// group the person names.
fn members_form(session: &Session, group: Option<&str>, members: &[&str]) -> String {
    let boxed = textarea("devices", "device IDs, one a line", members);
    match group {
        Some(group) => form(
            session,
            "group-devices",
            &[("group", group)],
            &boxed,
            "Set devices",
        ),
        None => {
            let inputs = format!("{} {boxed}", input("group", "group", ""));
            form(session, "group-devices", &[], &inputs, "Set devices")
        }
    }
}

/// The form that defines a group by fields: `group`, filled with its `conditions` and
/// whether `any` of them is enough, or a group the person names.
fn match_form(session: &Session, group: Option<&str>, conditions: &[String], any: bool) -> String {
    let lines: Vec<&str> = conditions.iter().map(String::as_str).collect();
    let selected = if any { " selected" } else { "" };
    let boxed = format!(
        "{} <select name=\"combine\" aria-label=\"Combine\"><option value=\"all\">all of them\
         </option><option value=\"any\"{selected}>any of them</option></select>",
        textarea("match", "condition, one a line", &lines)
    );
    match group {
        Some(group) => form(
            session,
            "group-match",
            &[("group", group)],
            &boxed,
            "Set match",
        ),
        None => {
            let inputs = format!("{} {boxed}", input("group", "group", ""));
            form(session, "group-match", &[], &inputs, "Set match")
        }
    }
}

/// The form that sets a device's fields: of `device`, filled with its `values`, or of a
/// device the person names.
fn values_form(session: &Session, device: Option<&str>, values: &Value) -> String {
    let boxed = fields::boxed("fields", values);
    match device {
        Some(device) => form(
            session,
            "device-fields",
            &[("device", device)],
            &boxed,
            "Set fields",
        ),
        None => {
            let inputs = format!("{} {boxed}", input("device", "device ID", ""));
            form(session, "device-fields", &[], &inputs, "Set fields")
        }
    }
}

pub(super) async fn groups_page(State(ui): State<Ui>, headers: HeaderMap, uri: Uri) -> Response {
    let session = match ui.reading(&headers, &uri).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    let reads = roles::has(&session.caller, Permission::DevicesRead);
    let manages =
        session.caller.groups.is_none() && roles::has(&session.caller, Permission::GroupsManage);
    let mut body = String::new();
    if reads || !manages {
        let listed = match ui.read(&session, "/v1/groups").await {
            Ok(listed) => listed,
            Err(response) => return response,
        };
        let rows: String = items(&listed["groups"])
            .map(|group| {
                let name = group["name"].as_str().unwrap_or_default();
                let members: Vec<&str> =
                    items(&group["devices"]).filter_map(Value::as_str).collect();
                let shown: Vec<String> = members.iter().map(|device| escape(device)).collect();
                let conditions = fields::condition_lines(group);
                let any = group["any"] == true;
                let matched = !conditions.is_empty();
                // A group lists devices or is defined by fields, so it is offered the
                // forms for what it is, and an empty one both.
                let change = if manages {
                    let mut forms = String::new();
                    if !matched {
                        forms.push_str(&members_form(&session, Some(name), &members));
                    }
                    if matched || members.is_empty() {
                        forms.push_str(&match_form(&session, Some(name), &conditions, any));
                    }
                    format!("<td>{forms}</td>")
                } else {
                    String::new()
                };
                let defined = if matched {
                    let words = if any { "match any" } else { "match" };
                    format!(
                        "<br><small>{words}: {}</small>",
                        escape(&conditions.join("; "))
                    )
                } else {
                    String::new()
                };
                format!(
                    "<tr><td>{}{defined}</td><td>{}</td><td>{}</td>{change}</tr>",
                    escape(name),
                    members.len(),
                    if shown.is_empty() {
                        "—".to_owned()
                    } else {
                        shown.join(", ")
                    }
                )
            })
            .collect();
        body = if rows.is_empty() {
            "<p class=\"empty\">No groups you can see.</p>".to_owned()
        } else if manages {
            table(&["Group", "Devices", "Members", ""], &rows)
        } else {
            table(&["Group", "Devices", "Members"], &rows)
        };
    }
    if manages {
        body.push_str("<h2>New group</h2>");
        body.push_str(&form(
            &session,
            "group-new",
            &[],
            &input("name", "name", ""),
            "Review",
        ));
        if !reads {
            body.push_str("<h2>A group's devices</h2>");
            body.push_str(&members_form(&session, None, &[]));
            body.push_str("<h2>A group's match</h2>");
            body.push_str(&match_form(&session, None, &[], false));
        }
    }
    page(StatusCode::OK, "Groups", Some(&session), &body)
}

/// Whether the person may set a device's fields: they decide which devices groups hold.
fn sets_fields(session: &Session) -> bool {
    session.caller.groups.is_none() && roles::has(&session.caller, Permission::GroupsManage)
}

/// The names of the device's flags for which `pick` gives some text, each with it.
fn flags_where(device: &Value, pick: impl Fn(&Value) -> Option<String>) -> String {
    let listed: Vec<String> = items(&device["flags"])
        .filter_map(|flag| {
            let name = escape(flag["name"].as_str().unwrap_or_default());
            pick(flag).map(|text| {
                if text.is_empty() {
                    name
                } else {
                    format!("{name} ({text})")
                }
            })
        })
        .collect();
    if listed.is_empty() {
        "—".to_owned()
    } else {
        listed.join("<br>")
    }
}

pub(super) async fn devices_page(State(ui): State<Ui>, headers: HeaderMap, uri: Uri) -> Response {
    let session = match ui.reading(&headers, &uri).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    let reads = roles::has(&session.caller, Permission::DevicesRead);
    let removes = roles::has(&session.caller, Permission::DevicesRemove);
    let asks = roles::has(&session.caller, Permission::DevicesRequestReport);
    let labels = sets_fields(&session);
    // A device in a group or with a setting may never have checked in, so removing one by
    // its ID is always offered.
    let by_id = |action: &str, heading: &str| {
        let inputs = input("device", "device ID", "");
        format!(
            "<h2>{heading}</h2>{}",
            form(&session, action, &[], &inputs, "Review")
        )
    };
    let mut forms = String::new();
    if removes {
        forms.push_str(&by_id("device-remove", "Remove a device"));
    }
    if !reads && asks {
        forms.push_str(&by_id("report-request", "Ask a device for a full report"));
    }
    if !reads && labels {
        forms.push_str("<h2>A device's fields</h2>");
        forms.push_str(&values_form(&session, None, &Value::Null));
    }
    if !reads && !forms.is_empty() {
        return page(StatusCode::OK, "Devices", Some(&session), &forms);
    }
    let listed = match ui.read(&session, "/v1/devices").await {
        Ok(listed) => listed,
        Err(response) => return response,
    };
    let text = |value: &Value| value.as_str().map_or("—".to_owned(), escape);
    let rows: String = items(&listed["devices"])
        .map(|device| {
            let held = device["held_set"]
                .as_i64()
                .map_or("none".to_owned(), |set| format!("set {set}"));
            let refusal = match device["refusal"].as_object() {
                Some(refusal) => format!(
                    "{} set {}: {}",
                    super::badge("crit", "refused"),
                    refusal["set"].as_i64().unwrap_or_default(),
                    escape(refusal["reason"].as_str().unwrap_or_default())
                ),
                None => "—".to_owned(),
            };
            let reverted = flags_where(device, |flag| {
                (flag["state"] == "reverted").then(|| {
                    flag["revert_reason"]
                        .as_str()
                        .map(escape)
                        .unwrap_or_default()
                })
            });
            let on = flags_where(device, |flag| {
                matches!(flag["state"].as_str(), Some("on_trial" | "confirmed"))
                    .then(|| escape(flag["state"].as_str().unwrap_or_default()).replace('_', " "))
            });
            let pending = flags_where(device, |flag| {
                if flag["waiting_for_restart"] == true {
                    Some("waiting for a restart".to_owned())
                } else {
                    (flag["pending"] == true).then(String::new)
                }
            });
            let id = device["id"].as_str().unwrap_or_default();
            let carried = fields::under(&device["fields"]);
            // The worst of what the device reports: a refused set, a reverted flag, a change
            // it has yet to apply, or nothing wrong.
            let health = if device["refusal"].is_object() {
                super::state_badge("refused")
            } else if items(&device["flags"]).any(|flag| flag["state"] == "reverted") {
                super::state_badge("reverted")
            } else if items(&device["flags"]).any(|flag| flag["pending"] == true) {
                super::state_badge("pending")
            } else {
                super::badge("good", "healthy")
            };
            format!(
                "<tr><td><a href=\"{}\">{}</a>{carried}</td><td>{health}</td><td>{}</td><td>{}</td><td>{}</td><td>{held}</td><td>{refusal}</td>\
                 <td>{on}</td><td>{reverted}</td><td>{pending}</td></tr>",
                session.href(&format!("/ui/devices/{}", segment(id))),
                escape(id),
                text(&device["firmware_version"]),
                text(&device["hardware_revision"]),
                time(device["last_check_in"].as_i64().unwrap_or_default()),
            )
        })
        .collect();
    let body = if rows.is_empty() {
        "<p class=\"empty\">No devices you can see have checked in.</p>".to_owned()
    } else {
        format!(
            "<table><thead><tr><th>Device</th><th>Health</th><th>Firmware</th><th>Hardware</th>\
             <th>Last check-in</th><th>Held set</th><th>Refusal</th><th>On</th><th>Reverted</th>\
             <th>Pending</th></tr></thead><tbody>{rows}</tbody></table>"
        )
    };
    page(StatusCode::OK, "Devices", Some(&session), &(body + &forms))
}

/// One device: what it reported, how each flag resolves for it, and the forms that ask it
/// for a report and remove it.
pub(super) async fn device_page(
    State(ui): State<Ui>,
    headers: HeaderMap,
    uri: Uri,
    Path(id): Path<String>,
) -> Response {
    let session = match ui.reading(&headers, &uri).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    let device = match ui
        .read(&session, &format!("/v1/devices/{}", segment(&id)))
        .await
    {
        Ok(device) => device,
        Err(response) => return response,
    };
    let text = |value: &Value| value.as_str().map_or("—".to_owned(), escape);
    let at = |value: &Value| value.as_i64().map_or("—".to_owned(), time);
    let list = |value: &Value| {
        let listed: Vec<String> = items(value)
            .map(|item| item.as_str().map_or_else(|| item.to_string(), escape))
            .collect();
        if listed.is_empty() {
            "—".to_owned()
        } else {
            listed.join(", ")
        }
    };
    let facts = [
        ("Firmware", text(&device["firmware_version"])),
        ("Hardware", text(&device["hardware_revision"])),
        (
            "Protocol",
            device["protocol_version"]
                .as_array()
                .map_or("—".to_owned(), |version| {
                    let parts: Vec<String> = version.iter().map(Value::to_string).collect();
                    parts.join(".")
                }),
        ),
        ("Signing key IDs", list(&device["key_ids"])),
        ("First check-in", at(&device["first_check_in"])),
        ("Last check-in", at(&device["last_check_in"])),
        (
            "Held set",
            device["held_set"]
                .as_i64()
                .map_or("none".to_owned(), |set| format!("set {set}")),
        ),
        (
            "Refusal",
            device["refusal"]
                .as_object()
                .map_or("—".to_owned(), |refusal| {
                    format!(
                        "set {} refused: {}",
                        refusal["set"],
                        text(&refusal["reason"])
                    )
                }),
        ),
        (
            "Full report asked for",
            if device["full_report_requested"] == true {
                "yes".to_owned()
            } else {
                "no".to_owned()
            },
        ),
        ("Declared flags IoF lacks", list(&device["unknown_flags"])),
        (
            "Fields",
            fields::sourced(&device["fields"], &device["field_sources"]),
        ),
    ];
    let facts: String = facts
        .iter()
        .map(|(name, value)| format!("<dt>{name}</dt><dd>{value}</dd>"))
        .collect();
    let rows: String = items(&device["flags"])
        .map(|flag| {
            let level = flag["level"].as_str().map_or(String::new(), |level| {
                format!(" <small>({})</small>", escape(level).replace('_', " "))
            });
            let reason = flag["revert_reason"]
                .as_str()
                .map_or(String::new(), |reason| format!(" ({})", escape(reason)));
            // Who ended the trial, when it was not the firmware (IOF-294).
            let by = if flag["confirmed_by_condition"] == true {
                " <small>(by its condition)</small>"
            } else {
                ""
            };
            let pending = if flag["waiting_for_restart"] == true {
                "waiting for a restart"
            } else if flag["pending"] == true {
                "pending"
            } else {
                "—"
            };
            format!(
                "<tr><td>{}</td><td>{}{level}</td><td>{}{reason}{by}</td><td>{pending}</td></tr>",
                text(&flag["name"]),
                flag["resolution"]
                    .as_str()
                    .map_or("—".to_owned(), super::state_badge),
                flag["state"]
                    .as_str()
                    .map_or("—".to_owned(), super::state_badge),
            )
        })
        .collect();
    let mut body = format!(
        "<dl>{facts}</dl>{}",
        table(&["Flag", "Resolves to", "Reported", "Pending"], &rows)
    );
    let hidden = [("device", id.as_str())];
    if sets_fields(&session) {
        let set = fields::operators(&device["fields"], &device["field_sources"]);
        body.push_str(&values_form(&session, Some(&id), &set));
    }
    if roles::has(&session.caller, Permission::DevicesRequestReport) {
        body.push_str(&form(
            &session,
            "report-request",
            &hidden,
            "",
            "Ask for a full report",
        ));
    }
    if roles::has(&session.caller, Permission::DevicesRemove) {
        body.push_str(&form(
            &session,
            "device-remove",
            &hidden,
            "",
            "Remove the device",
        ));
    }
    page(
        StatusCode::OK,
        &format!("Device {id}"),
        Some(&session),
        &body,
    )
}
