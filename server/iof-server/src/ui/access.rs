//! The pages for roles, teams, flag owners and the access of keys and people
//! (IOF-171 to IOF-179). See "In the web UI" in `design/roles/v1.1.md`.
//!
//! Every form posts to `/ui/change` with its `action`. The first post is answered with a
//! page that says what the change does; only the second, with `confirmed=yes`, makes the
//! API call. As on the other pages, a form is offered by the person's access, and the API
//! checks the change again.

use axum::Router;
use axum::extract::{Form, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use serde_json::{Value, json};

use super::{Session, Ui, escape, items, page, problem, see_other, segment};
use crate::roles::{self, Permission};

pub(super) fn routes() -> Router<Ui> {
    Router::new()
        .route("/ui/roles", get(roles_page))
        .route("/ui/teams", get(teams_page))
        .route("/ui/access", get(access_page))
        .route("/ui/change", post(change))
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

/// Whether the person is limited by neither groups nor flags.
fn everywhere(session: &Session) -> bool {
    session.caller.groups.is_none() && !session.caller.own_flags
}

/// A form that posts `action`, with the hidden `fields`, the other `inputs` and a button.
fn form(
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
        "<form method=\"post\" action=\"/ui/change\">{}{hidden}{inputs} <button>{button}</button></form>",
        session.csrf_field()
    )
}

fn input(name: &str, label: &str, value: &str) -> String {
    format!(
        "<input name=\"{name}\" placeholder=\"{label}\" aria-label=\"{label}\" value=\"{}\">",
        escape(value)
    )
}

fn checkbox(name: &str, value: &str, label: &str, checked: bool) -> String {
    format!(
        "<label><input type=\"checkbox\" name=\"{name}\" value=\"{}\"{}> {}</label>",
        escape(value),
        if checked { " checked" } else { "" },
        escape(label)
    )
}

fn table(headings: &[&str], rows: &str) -> String {
    let headings: String = headings
        .iter()
        .map(|heading| format!("<th>{heading}</th>"))
        .collect();
    format!("<table><thead><tr>{headings}</tr></thead><tbody>{rows}</tbody></table>")
}

/// A flag's owners, with the forms that change them when `changes`.
pub(super) fn owners(session: &Session, flag: &str, owners: &Value, changes: bool) -> String {
    let mut listed: Vec<String> = items(owners)
        .map(|owner| {
            let (kind, id) = (text(&owner["kind"]), owner["id"].to_string());
            let remove = if changes {
                form(
                    session,
                    "owner-remove",
                    &[("flag", flag), ("kind", kind), ("id", &id)],
                    "",
                    "Remove owner",
                )
            } else {
                String::new()
            };
            format!(
                "{} {} <small>({id})</small>{remove}",
                escape(kind),
                escape(text(&owner["name"]))
            )
        })
        .collect();
    if listed.is_empty() {
        listed.push("—".to_owned());
    }
    if changes {
        let inputs = format!(
            "<select name=\"kind\" aria-label=\"Kind of owner\"><option value=\"team\">team</option>\
             <option value=\"person\">person</option><option value=\"key\">key</option></select> {}",
            input("id", "ID", "")
        );
        listed.push(form(
            session,
            "owner-add",
            &[("flag", flag)],
            &inputs,
            "Add owner",
        ));
    }
    listed.join("<br>")
}

async fn roles_page(State(ui): State<Ui>, headers: HeaderMap) -> Response {
    let session = match ui.session(&headers).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    let listed = match ui.read(&session, "/v1/roles").await {
        Ok(listed) => listed,
        Err(response) => return response,
    };
    let manages = everywhere(&session) && roles::has(&session.caller, Permission::RolesManage);
    let boxes = |held: &[&str]| -> String {
        Permission::ALL
            .iter()
            .map(|permission| {
                let name = permission.as_str();
                checkbox("permission", name, name, held.contains(&name))
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    let rows: String = items(&listed["roles"])
        .map(|role| {
            let name = text(&role["name"]);
            let held: Vec<&str> = items(&role["permissions"]).map(text).collect();
            let forms = if role["built_in"] == true {
                "built in".to_owned()
            } else if manages {
                form(
                    &session,
                    "role-set",
                    &[("name", name)],
                    &boxes(&held),
                    "Review",
                ) + &form(&session, "role-remove", &[("name", name)], "", "Delete")
            } else {
                String::new()
            };
            format!(
                "<tr><td>{}</td><td>{}</td><td>{forms}</td></tr>",
                escape(name),
                escape(&held.join(", "))
            )
        })
        .collect();
    let mut body = table(&["Role", "Permissions", ""], &rows);
    if manages {
        let inputs = format!("{} {}", input("name", "name", ""), boxes(&[]));
        body.push_str("<h2>New role</h2>");
        body.push_str(&form(&session, "role-new", &[], &inputs, "Review"));
    }
    page(StatusCode::OK, "Roles", Some(&session), &body)
}

async fn teams_page(State(ui): State<Ui>, headers: HeaderMap) -> Response {
    let session = match ui.session(&headers).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    let listed = match ui.read(&session, "/v1/teams").await {
        Ok(listed) => listed,
        Err(response) => return response,
    };
    let manages = everywhere(&session) && roles::has(&session.caller, Permission::TeamsManage);
    let rows: String = items(&listed["teams"])
        .map(|team| {
            let id = team["id"].to_string();
            let (name, group) = (text(&team["name"]), text(&team["provider_group"]));
            let members: Vec<String> = items(&team["members"])
                .map(|member| {
                    let from = if member["from_provider"] == true {
                        ", from the provider group"
                    } else {
                        ""
                    };
                    format!(
                        "{} {} <small>({}{from})</small>",
                        escape(text(&member["kind"])),
                        escape(text(&member["name"])),
                        member["id"]
                    )
                })
                .collect();
            let forms = if manages {
                let by_hand: Vec<String> = items(&team["members"])
                    .filter(|member| member["by_hand"] == true)
                    .map(|member| format!("{}:{}", text(&member["kind"]), member["id"]))
                    .collect();
                let edit = format!(
                    "{} {}",
                    input("name", "name", name),
                    input("provider_group", "provider group", group)
                );
                let set = input("members", "key:1 person:2", &by_hand.join(" "));
                form(
                    &session,
                    "team-edit",
                    &[("id", &id)],
                    &edit,
                    "Rename or link",
                ) + &form(
                    &session,
                    "team-members",
                    &[("id", &id)],
                    &set,
                    "Set members",
                ) + &form(&session, "team-remove", &[("id", &id)], "", "Delete")
            } else {
                String::new()
            };
            format!(
                "<tr><td>{id}</td><td>{}</td><td>{}</td><td>{}</td><td>{forms}</td></tr>",
                escape(name),
                if group.is_empty() {
                    "—".to_owned()
                } else {
                    escape(group)
                },
                members.join("<br>")
            )
        })
        .collect();
    let mut body = if rows.is_empty() {
        "<p>No teams yet.</p>".to_owned()
    } else {
        table(&["ID", "Team", "Provider group", "Members", ""], &rows)
    };
    if manages {
        let inputs = format!(
            "{} {}",
            input("name", "name", ""),
            input("provider_group", "provider group", "")
        );
        body.push_str("<h2>New team</h2>");
        body.push_str(&form(&session, "team-new", &[], &inputs, "Review"));
    }
    page(StatusCode::OK, "Teams", Some(&session), &body)
}

/// The form that replaces the role and limits of a key or person, filled with what it has,
/// so a change to one of the three keeps the other two.
fn access_form(session: &Session, kind: &str, holder: &Value, names: &[&str]) -> String {
    let id = holder["id"].to_string();
    let options: String = names
        .iter()
        .map(|name| {
            let selected = if holder["role"] == *name {
                " selected"
            } else {
                ""
            };
            format!("<option value=\"{0}\"{selected}>{0}</option>", escape(name))
        })
        .collect();
    let groups: Vec<&str> = items(&holder["groups"]).map(text).collect();
    let inputs = format!(
        "<select name=\"role\" aria-label=\"Role\">{options}</select> \
         <textarea name=\"groups\" aria-label=\"Groups, one a line\" \
         placeholder=\"groups, one a line; none for every device\">\n{}</textarea> {}",
        escape(&groups.join("\n")),
        checkbox(
            "own_flags",
            "yes",
            "only flags it owns",
            holder["own_flags"] == true
        )
    );
    form(
        session,
        "access",
        &[("kind", kind), ("id", &id)],
        &inputs,
        "Review",
    )
}

/// A key's or a person's role and limits in words.
fn described(holder: &Value) -> String {
    let role = holder["role"].as_str().unwrap_or("no role");
    let groups: Vec<&str> = items(&holder["groups"]).map(text).collect();
    let devices = if groups.is_empty() {
        "every device".to_owned()
    } else {
        format!("the groups {}", groups.join(", "))
    };
    let flags = if holder["own_flags"] == true {
        "its own flags"
    } else {
        "every flag"
    };
    escape(&format!("{role}, for {devices} and {flags}"))
}

async fn access_page(State(ui): State<Ui>, headers: HeaderMap) -> Response {
    let session = match ui.session(&headers).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    let people = roles::has(&session.caller, Permission::PeopleManage);
    let keys = roles::has(&session.caller, Permission::KeysManage);
    let listed = match ui.read(&session, "/v1/roles").await {
        Ok(listed) => listed,
        Err(response) => return response,
    };
    let names: Vec<&str> = items(&listed["roles"])
        .map(|role| text(&role["name"]))
        .collect();
    let mut body = String::new();
    // A person with neither permission is shown the API's refusal.
    if people || !keys {
        let listed = match ui.read(&session, "/v1/people").await {
            Ok(listed) => listed,
            Err(response) => return response,
        };
        let rows: String = items(&listed["people"])
            .map(|person| {
                format!(
                    "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                    person["id"],
                    escape(text(&person["name"])),
                    described(person),
                    access_form(&session, "person", person, &names)
                )
            })
            .collect();
        body.push_str("<h2>People</h2>");
        body.push_str(&table(&["ID", "Name", "Access", ""], &rows));
    }
    if keys {
        let listed = match ui.read(&session, "/v1/keys").await {
            Ok(listed) => listed,
            Err(response) => return response,
        };
        let rows: String = items(&listed["keys"])
            .filter(|key| key["kind"] == "operator" && key["revoked_at"].is_null())
            .map(|key| {
                format!(
                    "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                    key["id"],
                    escape(text(&key["name"])),
                    described(key),
                    access_form(&session, "key", key, &names)
                )
            })
            .collect();
        body.push_str("<h2>Keys</h2>");
        body.push_str(&table(&["ID", "Name", "Access", ""], &rows));
    }
    page(StatusCode::OK, "Access", Some(&session), &body)
}

/// What a posted form asks for: the API call, what it does in words (not yet escaped), and
/// the page it came from.
struct Planned {
    method: Method,
    path: String,
    body: Option<Value>,
    words: String,
    back: &'static str,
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
    let planned = |method, path, body, words, back| {
        Ok(Planned {
            method,
            path,
            body,
            words,
            back,
        })
    };
    let permissions: Vec<&str> = all("permission").collect();
    let held = if permissions.is_empty() {
        "no permissions".to_owned()
    } else {
        permissions.join(", ")
    };
    match one("action") {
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
            let groups: Vec<&str> = one("groups")
                .lines()
                .filter(|group| !group.is_empty())
                .collect();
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
        _ => Err("this form asks for no change IoF knows".to_owned()),
    }
}

async fn change(
    State(ui): State<Ui>,
    headers: HeaderMap,
    Form(fields): Form<Vec<(String, String)>>,
) -> Response {
    let session = match ui.session(&headers).await {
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
        return problem(
            StatusCode::FORBIDDEN,
            Some(&session),
            "this form did not come from this server's page; go back and try again",
        );
    }
    let planned = match plan(&fields) {
        Ok(planned) => planned,
        Err(message) => return problem(StatusCode::BAD_REQUEST, Some(&session), &message),
    };
    if field("confirmed") == "yes" {
        return match ui
            .call(&session, planned.method, &planned.path, planned.body)
            .await
        {
            Ok(_) => see_other(planned.back, None),
            Err((status, message)) => problem(status, Some(&session), &message),
        };
    }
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
        "<p>{}</p><form method=\"post\" action=\"/ui/change\">{hidden}\
         <input type=\"hidden\" name=\"confirmed\" value=\"yes\">\
         <button>Confirm</button> <a href=\"{}\">Cancel</a></form>",
        escape(&planned.words),
        planned.back
    );
    page(StatusCode::OK, "Confirm the change", Some(&session), &body)
}
