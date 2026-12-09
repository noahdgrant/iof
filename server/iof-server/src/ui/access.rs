//! The pages for roles, teams, flag owners and the access of keys and people
//! (IOF-171 to IOF-179). See "In the web UI" in `design/roles/v1.6.md`. Their forms post
//! to `/ui/change`; see `forms`.

use axum::Router;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::Response;
use axum::routing::{get, post};
use serde_json::Value;

use super::forms::{self, checkbox, form, input, table, textarea};
use super::{Session, Ui, escape, items, page};
use crate::roles::{self, Permission};

pub(super) fn routes() -> Router<Ui> {
    Router::new()
        .route("/ui/roles", get(roles_page))
        .route("/ui/teams", get(teams_page))
        .route("/ui/access", get(access_page))
        // It also confirms a plugin's file, which only `max_body_bytes` bounds.
        .route(
            "/ui/change",
            post(forms::change).layer(DefaultBodyLimit::disable()),
        )
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

/// Whether the person is limited by neither groups nor flags.
fn everywhere(session: &Session) -> bool {
    session.caller.groups.is_none() && !session.caller.own_flags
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

async fn roles_page(State(ui): State<Ui>, headers: HeaderMap, uri: Uri) -> Response {
    let session = match ui.reading(&headers, &uri).await {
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

async fn teams_page(State(ui): State<Ui>, headers: HeaderMap, uri: Uri) -> Response {
    let session = match ui.reading(&headers, &uri).await {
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
        "<p class=\"empty\">No teams yet.</p>".to_owned()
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

const GROUPS_LABEL: &str = "groups, one a line; none for every device";

/// The form that makes a key with one of the roles `names`.
fn new_key_form(session: &Session, names: &[&str]) -> String {
    let roles: String = names
        .iter()
        .map(|name| format!("<option value=\"{0}\">{0}</option>", escape(name)))
        .collect();
    let inputs = format!(
        "{} <select name=\"kind\" aria-label=\"Kind of key\"><option value=\"operator\">operator</option>\
         <option value=\"connector\">connector</option></select> \
         <select name=\"role\" aria-label=\"Role\"><option value=\"\">no role, for a connector</option>{roles}</select> \
         {} {}",
        input("name", "name", ""),
        textarea("groups", GROUPS_LABEL, &[]),
        checkbox("own_flags", "yes", "only flags it owns", false)
    );
    let install = if session.caller.install_admin {
        format!(
            " {}",
            checkbox("install_admin", "yes", "install admin", false)
        )
    } else {
        String::new()
    };
    form(session, "key-new", &[], &(inputs + &install), "Review")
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
        "<select name=\"role\" aria-label=\"Role\">{options}</select> {} {}",
        textarea("groups", GROUPS_LABEL, &groups),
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

/// The form that makes a person an install admin, or stops them being one.
fn install_admin_form(session: &Session, person: &Value) -> String {
    if !session.caller.install_admin {
        return String::new();
    }
    let id = person["id"].to_string();
    let (value, button) = if person["install_admin"] == true {
        ("no", "Remove install admin")
    } else {
        ("yes", "Make install admin")
    };
    form(
        session,
        "install-admin",
        &[("id", &id), ("install_admin", value)],
        "",
        button,
    )
}

/// A key's or a person's role and limits in words.
fn described(holder: &Value) -> String {
    if holder["install_admin"] == true {
        return "install admin: admin in every project".to_owned();
    }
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

async fn access_page(State(ui): State<Ui>, headers: HeaderMap, uri: Uri) -> Response {
    let session = match ui.reading(&headers, &uri).await {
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
                // An install admin's role is not set in a project.
                let change = if person["install_admin"] == true {
                    String::new()
                } else {
                    access_form(&session, "person", person, &names)
                };
                format!(
                    "<tr><td>{}</td><td>{}</td><td>{}</td><td>{change}{}</td></tr>",
                    person["id"],
                    escape(text(&person["name"])),
                    described(person),
                    install_admin_form(&session, person)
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
            .filter(|key| key["revoked_at"].is_null())
            .map(|key| {
                let (access, change) = if key["install_admin"] == true {
                    (described(key), String::new())
                } else if key["kind"] == "connector" {
                    (
                        "connector: the check-in call only".to_owned(),
                        String::new(),
                    )
                } else {
                    (described(key), access_form(&session, "key", key, &names))
                };
                let id = key["id"].to_string();
                let revoke = form(&session, "key-revoke", &[("id", &id)], "", "Revoke");
                format!(
                    "<tr><td>{id}</td><td>{}</td><td>{access}</td><td>{change}{revoke}</td></tr>",
                    escape(text(&key["name"])),
                )
            })
            .collect();
        body.push_str("<h2>Keys</h2>");
        body.push_str(&table(&["ID", "Name", "Access", ""], &rows));
        body.push_str("<h2>New key</h2>");
        body.push_str(&new_key_form(&session, &names));
    }
    page(StatusCode::OK, "Access", Some(&session), &body)
}
