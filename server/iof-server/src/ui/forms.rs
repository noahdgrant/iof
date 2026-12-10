//! The forms of the pages, and the changes they post to `/ui/change` with an `action`: a
//! new flag, and changes to groups, devices, roles, teams, flag owners, keys, the access of
//! keys and people, webhooks, decision hooks and plugins. The first post is answered with a
//! page that says what the change does; only the second, with `confirmed=yes`, makes the
//! API call. A page offers a form by the person's
//! access, and the API checks the change again. A change to a flag that already exists is
//! posted to the flag's own path, which also counts the devices it reaches.

use std::collections::BTreeMap;

use axum::extract::{Form, State};
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::Response;
use serde_json::{Value, json};

use super::{
    Session, Ui, escape, fields as custom, in_words, items, page, problem, see_other, segment,
};
use crate::conditions::Condition;

/// A form that posts `action`, with the hidden `fields`, the other `inputs` and a button.
pub(super) fn form(
    session: &Session,
    action: &str,
    fields: &[(&str, &str)],
    inputs: &str,
    button: &str,
) -> String {
    let hidden: String = [("action", action)]
        .iter()
        .chain(fields)
        .map(|(name, value)| {
            format!(
                "<input type=\"hidden\" name=\"{name}\" value=\"{}\">",
                escape(value)
            )
        })
        .collect();
    format!(
        "<form method=\"post\" action=\"{}\">{}{hidden}{inputs} {}</form>",
        session.href("/ui/change"),
        session.csrf_field(),
        super::button(button)
    )
}

pub(super) fn input(name: &str, label: &str, value: &str) -> String {
    format!(
        "<input name=\"{name}\" placeholder=\"{label}\" aria-label=\"{label}\" value=\"{}\">",
        escape(value)
    )
}

pub(super) fn checkbox(name: &str, value: &str, label: &str, checked: bool) -> String {
    format!(
        "<label><input type=\"checkbox\" name=\"{name}\" value=\"{}\"{}> {}</label>",
        escape(value),
        if checked { " checked" } else { "" },
        escape(label)
    )
}

/// A box for one value a line, filled with `lines`.
pub(super) fn textarea(name: &str, label: &str, lines: &[&str]) -> String {
    // A browser drops the first newline of a textarea, so one is added for it to drop.
    format!(
        "<textarea name=\"{name}\" aria-label=\"{label}\" placeholder=\"{label}\">\n{}</textarea>",
        escape(&lines.join("\n"))
    )
}

pub(super) fn table(headings: &[&str], rows: &str) -> String {
    let headings: String = headings
        .iter()
        .map(|heading| format!("<th>{heading}</th>"))
        .collect();
    format!("<table><thead><tr>{headings}</tr></thead><tbody>{rows}</tbody></table>")
}

/// What a posted form asks for: the API call, what it does in words (not yet escaped), and
/// the page it came from.
struct Planned {
    method: Method,
    path: String,
    body: Option<Value>,
    words: String,
    back: String,
    /// The page that follows, when the API answers with a secret to show this once.
    shows: Option<fn(&Session, &Value) -> Response>,
}

/// The values as a confirmation names them.
fn named(values: &[&str]) -> String {
    if values.is_empty() {
        "none".to_owned()
    } else {
        values.join(", ")
    }
}

/// The steps of a schedule as typed, one a line: a percent and the seconds to wait, such as
/// `25 3600`. A `%` or a `:` between them is allowed.
fn schedule_steps(text: &str) -> Result<Vec<Value>, String> {
    let wrong =
        |line: &str| format!("\"{line}\" is not a percent and a wait in seconds, such as 25 3600");
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| {
            let cleaned = line.replace(['%', ':'], " ");
            let mut words = cleaned.split_whitespace();
            let (Some(percent), Some(wait), None) = (words.next(), words.next(), words.next())
            else {
                return Err(wrong(line));
            };
            let percent: u8 = percent.parse().map_err(|_| wrong(line))?;
            if percent > 100 {
                return Err(format!("\"{line}\": a percent is 0 to 100"));
            }
            let wait: u64 = wait.parse().map_err(|_| wrong(line))?;
            Ok(json!({"percent": percent, "wait_seconds": wait}))
        })
        .collect()
}

/// The group a schedule form names, if it names one.
fn schedule_target(flag: &str, group: Option<&str>) -> String {
    match group {
        Some(group) => format!("the flag {flag} for the group {group}"),
        None => format!("the flag {flag} for all devices"),
    }
}

/// A plugin's two limits as typed. A limit left empty is what the plugin declares.
fn plugin_limits(memory: &str, timeout: &str) -> Result<(Option<u64>, Option<u64>), String> {
    let whole = |text: &str, what: &str| match text.trim() {
        "" => Ok(None),
        text => text
            .parse()
            .map(Some)
            .map_err(|_| format!("give the {what}, or leave it empty")),
    };
    Ok((
        whole(memory, "memory limit in whole bytes")?,
        whole(timeout, "time limit of a call in whole milliseconds")?,
    ))
}

/// What the limits of a plugin form say, a limit left empty being what it declares.
fn limits_words(limits: (Option<u64>, Option<u64>)) -> String {
    let memory = limits.0.map_or_else(
        || "the memory it declares".to_owned(),
        |bytes| format!("{bytes} bytes of memory"),
    );
    let timeout = limits.1.map_or_else(
        || "the time it declares".to_owned(),
        |ms| format!("{ms} ms"),
    );
    format!("{memory} and {timeout} for each call")
}

/// The route of an action of the rollout schedules plugin.
pub(super) fn schedule_path(action: &str) -> String {
    format!(
        "/v1/plugins/{}/actions/{action}",
        crate::plugins::ROLLOUT_SCHEDULES
    )
}

fn plan(fields: &[(String, String)]) -> Result<Planned, String> {
    let all = |name: &'static str| {
        fields
            .iter()
            .filter(move |(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    };
    let one = |name: &'static str| all(name).next().unwrap_or_default();
    let number = |name: &'static str| -> Result<i64, String> {
        one(name)
            .trim()
            .parse()
            .map_err(|_| format!("\"{}\" is not an ID", one(name)))
    };
    // An empty field is left out.
    let optional = |name: &'static str| Some(one(name).trim()).filter(|value| !value.is_empty());
    let planned = |method, path, body, words, back: &str| {
        Ok(Planned {
            method,
            path,
            body,
            words,
            back: back.to_owned(),
            shows: None,
        })
    };
    let lines =
        |name: &'static str| -> Vec<&str> { one(name).lines().filter(|l| !l.is_empty()).collect() };
    // A name that goes into the API's path, which an empty one would not reach.
    let required = |name: &'static str| -> Result<&str, String> {
        Some(one(name))
            .filter(|value| !value.is_empty())
            .ok_or_else(|| format!("name the {name}"))
    };
    let permissions: Vec<&str> = all("permission").collect();
    let held = if permissions.is_empty() {
        "no permissions".to_owned()
    } else {
        permissions.join(", ")
    };
    match one("action") {
        "flag-new" => planned(
            Method::POST,
            "/v1/flags".to_owned(),
            Some(json!({"name": one("name"), "description": one("description")})),
            format!(
                "Create the flag {}. It is off on every device until someone sets it.",
                one("name")
            ),
            "/ui/flags",
        ),
        "group-new" => planned(
            Method::POST,
            "/v1/groups".to_owned(),
            Some(json!({"name": one("name")})),
            format!("Make the group {}, with no devices yet.", one("name")),
            "/ui/groups",
        ),
        "group-devices" => {
            let group = required("group")?;
            let members = lines("devices");
            let named = named(&members);
            planned(
                Method::PUT,
                format!("/v1/groups/{}/devices", segment(group)),
                Some(json!({"devices": members})),
                format!(
                    "Set the devices of the group {group} to: {named}. The group's settings, and \
                     anyone limited to the group, then reach these devices and no others."
                ),
                "/ui/groups",
            )
        }
        "field-new" => {
            let (on, name) = (one("on"), one("name"));
            let version = one("version") == "yes";
            let reported = one("reported") == "yes";
            let holds = match (version, reported) {
                (true, true) => ", which holds a version devices report",
                (true, false) => ", which holds a version",
                (false, true) => ", which devices report",
                (false, false) => "",
            };
            planned(
                Method::POST,
                "/v1/fields".to_owned(),
                Some(json!({"on": on, "name": name, "version": version, "reported": reported})),
                format!("Define the {on} field {name}{holds}."),
                "/ui/fields",
            )
        }
        "field-remove" => {
            let (on, name) = (required("on")?, required("name")?);
            planned(
                Method::DELETE,
                format!("/v1/fields/{}/{}", segment(on), segment(name)),
                None,
                format!("Remove the {on} field {name}, with its value on every {on} that has one."),
                "/ui/fields",
            )
        }
        "device-fields" => {
            let device = required("device")?;
            let values = custom::parsed(one("fields"))?;
            planned(
                Method::PUT,
                format!("/v1/devices/{}/fields", segment(device)),
                Some(json!({"fields": values})),
                format!(
                    "Set the fields of the device {device} to: {}. It joins and leaves the groups \
                     defined by fields to match.",
                    named(&lines("fields"))
                ),
                "/ui/devices",
            )
        }
        "flag-fields" => {
            let flag = required("flag")?;
            let values = custom::parsed(one("fields"))?;
            planned(
                Method::PUT,
                format!("/v1/flags/{}/fields", segment(flag)),
                Some(json!({"fields": values})),
                format!(
                    "Set the fields of the flag {flag} to: {}.",
                    named(&lines("fields"))
                ),
                "/ui/flags",
            )
        }
        "group-match" => {
            let group = required("group")?;
            let typed = lines("match");
            let conditions: Vec<Value> = typed
                .iter()
                .map(|line| Condition::parse(line).map(|condition| condition.object()))
                .collect::<Result<_, _>>()?;
            let any = one("combine") == "any";
            let words = if conditions.is_empty() {
                format!("Remove the match of the group {group}. It then has no devices.")
            } else {
                let meet = if any { "any" } else { "all" };
                format!(
                    "Define the group {group} by: {}. It holds the devices that meet {meet} of \
                     these, and the group's settings, and anyone limited to the group, then reach \
                     those and no others.",
                    // A list holds commas, so conditions are parted by semicolons.
                    typed.join("; ")
                )
            };
            planned(
                Method::PUT,
                format!("/v1/groups/{}/match", segment(group)),
                Some(json!({"conditions": conditions, "any": any})),
                words,
                "/ui/groups",
            )
        }
        "device-remove" => {
            let device = required("device")?;
            planned(
                Method::DELETE,
                format!("/v1/devices/{}", segment(device)),
                None,
                format!(
                    "Remove the device {device}: its record, its own settings and its group \
                     membership. If it checks in again it appears as a new device."
                ),
                "/ui/devices",
            )
        }
        "report-request" => {
            let device = required("device")?;
            planned(
                Method::POST,
                format!("/v1/devices/{}/report-requests", segment(device)),
                None,
                format!("Ask the device {device} for a full report at its next check-in."),
                "/ui/devices",
            )
        }
        "project-new" => planned(
            Method::POST,
            "/v1/projects".to_owned(),
            Some(json!({"name": one("name")})),
            format!(
                "Create the project {}, with no flags, devices or keys. Its devices get flag \
                 sets once the server's configuration gives it a signing key.",
                one("name")
            ),
            "/ui/projects",
        ),
        "install-admin" => {
            let id = number("id")?;
            let install_admin = one("install_admin") == "yes";
            let words = if install_admin {
                format!(
                    "Make the person {id} an install admin: the admin role in every project, \
                     and managing people, projects and the install."
                )
            } else {
                format!(
                    "Stop the person {id} being an install admin. They keep the roles they \
                     were given in each project."
                )
            };
            planned(
                Method::PUT,
                format!("/v1/people/{id}/install-admin"),
                Some(json!({"install_admin": install_admin})),
                words,
                "/ui/access",
            )
        }
        "key-new" => {
            let (name, kind, role) = (one("name"), one("kind"), one("role"));
            let groups = lines("groups");
            let own_flags = one("own_flags") == "yes";
            let mut body = json!({"name": name, "kind": kind});
            let mut words = format!("Make the {kind} key {name}");
            if one("install_admin") == "yes" {
                body["install_admin"] = json!(true);
                words = format!(
                    "Make the install admin key {name}, with the admin role in every project"
                );
            }
            if !role.is_empty() {
                body["role"] = json!(role);
                words.push_str(&format!(" with the role {role}"));
            }
            if !groups.is_empty() {
                body["groups"] = json!(groups);
                words.push_str(&format!(", for the groups {}", groups.join(", ")));
            }
            if own_flags {
                body["own_flags"] = json!(true);
                words.push_str(", for only the flags it owns");
            }
            words.push_str(". The next page shows the key, this once.");
            planned(
                Method::POST,
                "/v1/keys".to_owned(),
                Some(body),
                words,
                "/ui/access",
            )
            .map(|planned| Planned {
                shows: Some(new_key),
                ..planned
            })
        }
        "key-revoke" => {
            let id = number("id")?;
            planned(
                Method::DELETE,
                format!("/v1/keys/{id}"),
                None,
                format!(
                    "Revoke the key {id}. Every request that uses it is refused from then on, and \
                     it can't be restored."
                ),
                "/ui/access",
            )
        }
        "role-new" => planned(
            Method::POST,
            "/v1/roles".to_owned(),
            Some(json!({"name": one("name"), "permissions": permissions})),
            format!("Make the role {} with {held}.", one("name")),
            "/ui/roles",
        ),
        "role-set" => planned(
            Method::PUT,
            format!("/v1/roles/{}", segment(one("name"))),
            Some(json!({"permissions": permissions})),
            format!(
                "Give the role {} exactly {held}, at once for every key, person and sign-in \
                 mapping that has it.",
                one("name")
            ),
            "/ui/roles",
        ),
        "role-remove" => planned(
            Method::DELETE,
            format!("/v1/roles/{}", segment(one("name"))),
            None,
            format!("Delete the role {}.", one("name")),
            "/ui/roles",
        ),
        "team-new" => planned(
            Method::POST,
            "/v1/teams".to_owned(),
            Some(json!({"name": one("name"), "provider_group": optional("provider_group")})),
            format!("Make the team {}.", one("name")),
            "/ui/teams",
        ),
        "team-edit" => {
            let id = number("id")?;
            let linked = optional("provider_group").map_or_else(
                || "linked to no provider group".to_owned(),
                |group| format!("linked to the provider group {group}"),
            );
            planned(
                Method::PUT,
                format!("/v1/teams/{id}"),
                Some(json!({"name": one("name"), "provider_group": optional("provider_group")})),
                format!("Name the team {id} {}, {linked}.", one("name")),
                "/ui/teams",
            )
        }
        "team-members" => {
            let id = number("id")?;
            let members = one("members")
                .split_whitespace()
                .map(|member| {
                    member
                        .split_once(':')
                        .and_then(|(kind, id)| {
                            let id: i64 = id.parse().ok()?;
                            Some(json!({"kind": kind, "id": id}))
                        })
                        .ok_or_else(|| format!("\"{member}\" is not key:ID or person:ID"))
                })
                .collect::<Result<Vec<_>, _>>()?;
            let named = optional("members").unwrap_or("nobody");
            planned(
                Method::PUT,
                format!("/v1/teams/{id}/members"),
                Some(json!({"members": members})),
                format!("Set the members added by hand to the team {id}: {named}."),
                "/ui/teams",
            )
        }
        "team-remove" => {
            let id = number("id")?;
            planned(
                Method::DELETE,
                format!("/v1/teams/{id}"),
                None,
                format!("Delete the team {id}."),
                "/ui/teams",
            )
        }
        action @ ("owner-add" | "owner-remove") => {
            let (flag, kind, id) = (one("flag"), one("kind"), number("id")?);
            let (method, words) = if action == "owner-add" {
                (
                    Method::PUT,
                    format!("Make the {kind} {id} an owner of the flag {flag}."),
                )
            } else {
                (
                    Method::DELETE,
                    format!("Take the {kind} {id} off the owners of the flag {flag}."),
                )
            };
            let path = format!("/v1/flags/{}/owners/{}/{id}", segment(flag), segment(kind));
            planned(method, path, None, words, "/ui/flags")
        }
        "access" => {
            let id = number("id")?;
            let (kind, collection) = match one("kind") {
                "key" => ("key", "keys"),
                "person" => ("person", "people"),
                _ => return Err("choose a key or a person".to_owned()),
            };
            let groups = lines("groups");
            let own_flags = one("own_flags") == "yes";
            let devices = if groups.is_empty() {
                "every device".to_owned()
            } else {
                format!("the groups {}", groups.join(", "))
            };
            let flags = if own_flags {
                "only the flags it owns"
            } else {
                "every flag"
            };
            let mut body = json!({"role": one("role"), "own_flags": own_flags});
            if !groups.is_empty() {
                body["groups"] = json!(groups);
            }
            planned(
                Method::PUT,
                format!("/v1/{collection}/{id}/access"),
                Some(body),
                format!(
                    "Give the {kind} {id} the role {}, for {devices} and {flags}.",
                    one("role")
                ),
                "/ui/access",
            )
        }
        "webhook-new" => {
            let (url, events) = (one("url"), all("event").collect::<Vec<_>>());
            planned(
                Method::POST,
                "/v1/webhooks".to_owned(),
                Some(json!({"url": url, "events": events})),
                format!(
                    "Register the webhook {url} for {}. The next page shows its secret, this once.",
                    events.join(", ")
                ),
                "/ui/webhooks",
            )
            .map(|planned| Planned {
                shows: Some(new_secret),
                ..planned
            })
        }
        "webhook-set" => {
            let id = number("id")?;
            let (url, events) = (one("url"), all("event").collect::<Vec<_>>());
            planned(
                Method::PUT,
                format!("/v1/webhooks/{id}"),
                Some(json!({"url": url, "events": events})),
                format!(
                    "Send the webhook {id} to {url}, for {}. Its secret stays.",
                    events.join(", ")
                ),
                "/ui/webhooks",
            )
        }
        "webhook-remove" => {
            let id = number("id")?;
            planned(
                Method::DELETE,
                format!("/v1/webhooks/{id}"),
                None,
                format!("Remove the webhook {id}, with its secret and its deliveries."),
                "/ui/webhooks",
            )
        }
        action @ ("hook-new" | "hook-set") => {
            let url = one("url");
            // Neither has a default, so a form that leaves one out is refused here.
            let timeout: u64 = one("timeout_ms")
                .trim()
                .parse()
                .map_err(|_| "give the timeout in whole milliseconds".to_owned())?;
            let rule = match one("on_no_answer") {
                rule @ ("allow" | "deny") => rule,
                _ => return Err("choose what to do when the hook does not answer".to_owned()),
            };
            let body = Some(json!({"url": url, "timeout_ms": timeout, "on_no_answer": rule}));
            let asked = format!(
                "before a change that can turn a flag on. A change waits {timeout} ms for its \
                 answer, and with none the rule is to {rule} the change."
            );
            if action == "hook-new" {
                planned(
                    Method::POST,
                    "/v1/decision-hooks".to_owned(),
                    body,
                    format!(
                        "Ask the decision hook {url} {asked} The next page shows its secret, \
                         this once."
                    ),
                    "/ui/decision-hooks",
                )
                .map(|planned| Planned {
                    shows: Some(new_hook_secret),
                    ..planned
                })
            } else {
                let id = number("id")?;
                planned(
                    Method::PUT,
                    format!("/v1/decision-hooks/{id}"),
                    body,
                    format!("Ask the decision hook {id} at {url} {asked} Its secret stays."),
                    "/ui/decision-hooks",
                )
            }
        }
        "hook-remove" => {
            let id = number("id")?;
            planned(
                Method::DELETE,
                format!("/v1/decision-hooks/{id}"),
                None,
                format!(
                    "Remove the decision hook {id}. No change is put to it again, and its secret \
                     is gone."
                ),
                "/ui/decision-hooks",
            )
        }
        "schedule-start" => {
            let flag = required("flag")?;
            let steps = schedule_steps(one("steps"))?;
            // No share is assumed: a form that leaves it out is refused.
            let confirmed: u8 = one("confirmed_percent")
                .trim()
                .parse()
                .ok()
                .filter(|share| *share <= 100)
                .ok_or_else(|| {
                    "give the share of a step's devices that must confirm, 0 to 100".to_owned()
                })?;
            let mut body = json!({"flag": flag, "steps": steps, "confirmed_percent": confirmed});
            let mut words = format!(
                "Give {} a schedule of {} steps. It sets the first now, and takes each next one \
                 after its wait, once {confirmed}% of the step's devices have confirmed the flag.",
                schedule_target(flag, optional("group")),
                steps.len()
            );
            if let Some(group) = optional("group") {
                body["group"] = json!(group);
            }
            if let Some(limit) = optional("revert_limit") {
                let limit: u64 = limit
                    .parse()
                    .map_err(|_| "give the revert limit in whole devices".to_owned())?;
                body["revert_limit"] = json!(limit);
                words.push_str(&format!(
                    " It pauses when more than {limit} of them have reverted it."
                ));
            } else {
                words.push_str(" With no revert limit it never pauses itself on reverts.");
            }
            planned(
                Method::POST,
                schedule_path("start"),
                Some(body),
                words,
                "/ui/schedules",
            )
        }
        action @ ("schedule-pause" | "schedule-resume" | "schedule-stop") => {
            let flag = required("flag")?;
            let target = schedule_target(flag, optional("group"));
            let (verb, words) = match action {
                "schedule-pause" => (
                    "pause",
                    format!("Pause the schedule of {target}. It takes no step until resumed."),
                ),
                "schedule-resume" => (
                    "resume",
                    format!(
                        "Resume the schedule of {target} from the flag as it is now. It sets \
                         nothing, and waits its step's time again."
                    ),
                ),
                _ => (
                    "stop",
                    format!(
                        "Stop the schedule of {target} for good. The flag's setting stays as it is."
                    ),
                ),
            };
            let body = json!({"flag": flag, "group": optional("group")});
            planned(
                Method::POST,
                schedule_path(verb),
                Some(body),
                words,
                "/ui/schedules",
            )
        }
        "plugin-install" => {
            let name = optional("name");
            let limits = plugin_limits(one("memory_bytes"), one("call_timeout_ms"))?;
            let (called, back) = match name {
                Some(name) => (
                    format!("under the name {name}"),
                    format!("/ui/plugins/{}", segment(name)),
                ),
                None => (
                    "under the name it declares".to_owned(),
                    "/ui/plugins".to_owned(),
                ),
            };
            let mut body = json!({
                "name": name,
                "memory_bytes": limits.0,
                "call_timeout_ms": limits.1,
            });
            let from = match (optional("component"), optional("source")) {
                (Some(component), None) => {
                    body["component"] = json!(component);
                    body["signature"] = json!(optional("signature"));
                    String::new()
                }
                (None, Some(source)) if optional("signature").is_none() => {
                    body["source"] = json!(source);
                    format!(" from {source}, with the checksum and signature beside it")
                }
                (None, Some(_)) => {
                    return Err(
                        "a signature file goes with a component file, not with a URL".to_owned(),
                    );
                }
                _ => return Err("give the plugin's file or its URL, not both".to_owned()),
            };
            planned(
                Method::POST,
                "/v1/plugins".to_owned(),
                Some(body),
                format!(
                    "Install the plugin {called}{from}, held to {}. It is off and granted \
                     nothing until you turn it on and grant it.",
                    limits_words(limits)
                ),
                &back,
            )
        }
        "publisher-add" => {
            let (name, key) = (required("name")?, one("key").trim());
            let fingerprint = crate::plugins::source::fingerprint(key).ok_or_else(|| {
                "give the second line of the publisher's minisign.pub as its key".to_owned()
            })?;
            planned(
                Method::POST,
                "/v1/publishers".to_owned(),
                Some(json!({"name": name, "key": key, "fingerprint": fingerprint})),
                format!(
                    "Trust the publisher {name}, whose key has the fingerprint {fingerprint}. \
                     Check it with the publisher before you confirm: a plugin it signs can then \
                     be installed."
                ),
                "/ui/plugins",
            )
        }
        "publisher-remove" => {
            let name = required("name")?;
            let mut removal = planned(
                Method::DELETE,
                format!("/v1/publishers/{}", segment(name)),
                None,
                format!(
                    "Stop trusting the publisher {name}. The plugins it signed stay installed, \
                     and on or off as they are."
                ),
                "/ui/plugins",
            )?;
            removal.shows = Some(publisher_removed);
            Ok(removal)
        }
        "plugin-update" => {
            let name = required("name")?;
            let publisher = optional("publisher").map(str::trim);
            let signer = publisher.map_or_else(
                || "the same publisher".to_owned(),
                |print| format!("the publisher with the fingerprint {print}"),
            );
            planned(
                Method::POST,
                format!("/v1/plugins/{}/update", segment(name)),
                Some(json!({"publisher": publisher})),
                format!(
                    "Update the plugin {name} to the newest release of its repository, signed \
                     by {signer}. Its grant and settings stay."
                ),
                &format!("/ui/plugins/{}", segment(name)),
            )
        }
        "plugin-limits" => {
            let name = required("name")?;
            let limits = plugin_limits(one("memory_bytes"), one("call_timeout_ms"))?;
            planned(
                Method::PUT,
                format!("/v1/plugins/{}/limits", segment(name)),
                Some(json!({"memory_bytes": limits.0, "call_timeout_ms": limits.1})),
                format!(
                    "Hold the plugin {name} to {}. A failed plugin runs again.",
                    limits_words(limits)
                ),
                &format!("/ui/plugins/{}", segment(name)),
            )
        }
        "plugin-enable" => {
            let name = required("name")?;
            let enabled = one("enabled") == "yes";
            let words = if enabled {
                format!("Turn on the plugin {name}. It then does what it is granted.")
            } else {
                format!("Turn off the plugin {name}. It stops, and is no longer a decision hook.")
            };
            planned(
                Method::PUT,
                format!("/v1/plugins/{}/enabled", segment(name)),
                Some(json!({"enabled": enabled})),
                words,
                &format!("/ui/plugins/{}", segment(name)),
            )
        }
        "plugin-settings" => {
            let name = required("name")?;
            // A setting left empty is not set. A browser ends a line with two characters.
            let settings: BTreeMap<&str, String> = fields
                .iter()
                .filter_map(|(key, value)| Some((key.strip_prefix("setting:")?, value)))
                .filter(|(_, value)| !value.is_empty())
                .map(|(key, value)| (key, value.replace("\r\n", "\n")))
                .collect();
            let named = settings.keys().copied().collect::<Vec<_>>().join(", ");
            let words = if named.is_empty() {
                format!("Give the plugin {name} no settings.")
            } else {
                format!("Give the plugin {name} these settings, and no others: {named}.")
            };
            planned(
                Method::PUT,
                format!("/v1/plugins/{}/settings", segment(name)),
                Some(json!({"settings": settings})),
                words,
                &format!("/ui/plugins/{}", segment(name)),
            )
        }
        "plugin-grant" => {
            let name = required("name")?;
            let words = |name| -> Vec<&str> {
                lines(name)
                    .into_iter()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .collect()
            };
            let (projects, groups, hosts) = (words("projects"), words("groups"), words("hosts"));
            let events: Vec<&str> = all("event").collect();
            let storage = optional("storage_bytes")
                .map(|bytes| {
                    bytes
                        .parse::<u64>()
                        .map_err(|_| "give the storage in whole bytes".to_owned())
                })
                .transpose()?;
            let hook = optional("hook").map(|rule| json!({"on_no_answer": rule}));
            let body = json!({
                "projects": projects,
                "role": optional("role"),
                "groups": (!groups.is_empty()).then_some(&groups),
                "own_flags": one("own_flags") == "yes",
                "events": events,
                "storage_bytes": storage,
                "clock": one("clock") == "yes",
                "hosts": hosts,
                "decision_hook": hook,
            });
            planned(
                Method::PUT,
                format!("/v1/plugins/{}/grant", segment(name)),
                Some(body.clone()),
                format!("Grant the plugin {name} exactly this, and nothing else: {body}"),
                &format!("/ui/plugins/{}", segment(name)),
            )
        }
        "plugin-remove" => {
            let name = required("name")?;
            planned(
                Method::DELETE,
                format!("/v1/plugins/{}", segment(name)),
                None,
                format!("Remove the plugin {name}, with its grant, settings and storage."),
                "/ui/plugins",
            )
        }
        _ => Err("this form asks for no change IoF knows".to_owned()),
    }
}

pub(super) async fn change(
    State(ui): State<Ui>,
    headers: HeaderMap,
    uri: Uri,
    Form(fields): Form<Vec<(String, String)>>,
) -> Response {
    let session = match ui.session(&headers, &uri).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    let field = |name: &str| {
        fields
            .iter()
            .find(|(key, _)| key == name)
            .map_or("", |(_, value)| value.as_str())
    };
    if field("csrf") != session.csrf() {
        return not_of_this_server(&session);
    }
    if field("confirmed") == "yes" {
        let planned = match plan(&fields) {
            Ok(planned) => planned,
            Err(message) => return problem(StatusCode::BAD_REQUEST, Some(&session), &message),
        };
        return match ui
            .call(&session, planned.method, &planned.path, planned.body)
            .await
        {
            Ok(answer) => match planned.shows {
                Some(shows) => shows(&session, &answer),
                None => see_other(&session.href(&planned.back), None),
            },
            Err((status, message)) => problem(status, Some(&session), &message),
        };
    }
    confirm(&session, &fields)
}

/// The page that says what the change `fields` asks for does, and posts it again as
/// confirmed.
pub(super) fn confirm(session: &Session, fields: &[(String, String)]) -> Response {
    if !fields
        .iter()
        .any(|(name, value)| name == "csrf" && *value == session.csrf())
    {
        return not_of_this_server(session);
    }
    let planned = match plan(fields) {
        Ok(planned) => planned,
        Err(message) => return problem(StatusCode::BAD_REQUEST, Some(session), &message),
    };
    let hidden: String = fields
        .iter()
        .map(|(name, value)| {
            format!(
                "<input type=\"hidden\" name=\"{}\" value=\"{}\">",
                escape(name),
                escape(value)
            )
        })
        .collect();
    let body = format!(
        "<div class=\"dialog\">{}<p>{}</p><form method=\"post\" action=\"{}\">{hidden}\
         <input type=\"hidden\" name=\"confirmed\" value=\"yes\">\
         {} <a href=\"{}\">Cancel</a></form></div>",
        in_words(session),
        escape(&planned.words),
        session.href("/ui/change"),
        super::button("Confirm"),
        session.href(&planned.back)
    );
    page(StatusCode::OK, "Confirm the change", Some(session), &body)
}

fn not_of_this_server(session: &Session) -> Response {
    problem(
        StatusCode::FORBIDDEN,
        Some(session),
        "this form did not come from this server's page; go back and try again",
    )
}

/// Names the plugins a removed publisher signed, which stay installed.
fn publisher_removed(session: &Session, answer: &Value) -> Response {
    let signed: Vec<&str> = items(&answer["plugins"])
        .filter_map(Value::as_str)
        .collect();
    let body = format!(
        "<p>The publisher is no longer trusted. Plugins it signed, still installed: {}.</p>\
         <p><a href=\"{}\">Back to plugins</a></p>",
        escape(&named(&signed)),
        session.href("/ui/plugins"),
    );
    page(StatusCode::OK, "Publisher removed", Some(session), &body)
}

/// The one page that shows a new key: IoF keeps only its fingerprint.
fn new_key(session: &Session, answer: &Value) -> Response {
    let body = format!(
        "<p>Copy the key {} now. IoF shows it only this once.</p><p><code>{}</code></p>\
         <p><a href=\"{}\">Back to access</a></p>",
        escape(answer["name"].as_str().unwrap_or_default()),
        escape(answer["key"].as_str().unwrap_or_default()),
        session.href("/ui/access"),
    );
    page(StatusCode::OK, "New key", Some(session), &body)
}

/// The one page that shows a new webhook's secret.
fn new_secret(session: &Session, answer: &Value) -> Response {
    let body = format!(
        "<p>Copy the secret of the webhook {} now, for the receiver to verify deliveries with. \
         IoF shows it only this once.</p><p><code>{}</code></p>\
         <p><a href=\"{}\">Back to webhooks</a></p>",
        answer["id"],
        escape(answer["secret"].as_str().unwrap_or_default()),
        session.href("/ui/webhooks"),
    );
    page(StatusCode::OK, "New webhook", Some(session), &body)
}

/// The one page that shows a new decision hook's secret.
fn new_hook_secret(session: &Session, answer: &Value) -> Response {
    let body = format!(
        "<p>Copy the secret of the decision hook {} now, for the service to verify questions \
         with. IoF shows it only this once.</p><p><code>{}</code></p>\
         <p><a href=\"{}\">Back to decision hooks</a></p>",
        answer["id"],
        escape(answer["secret"].as_str().unwrap_or_default()),
        session.href("/ui/decision-hooks"),
    );
    page(StatusCode::OK, "New decision hook", Some(session), &body)
}
