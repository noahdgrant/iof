//! The page for decision hooks, for a project's admins: each hook with the forms that
//! change and remove it, and the form that registers one (IOF-221, IOF-230). The API
//! refuses the page's read to anyone else. See "In the web UI" in
//! `design/decision-hooks/v1.1.md`.

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::Response;
use serde_json::Value;

use super::forms::{form, input, table};
use super::{Session, Ui, escape, items, page};

/// The boxes of a hook's form. The rule starts unchosen on a new hook, since neither
/// choice is a safe one to make for the operator.
fn inputs(url: &str, timeout: &str, rule: &str) -> String {
    let options: String = [
        ("", "if it does not answer…"),
        ("allow", "allow the change"),
        ("deny", "deny the change"),
    ]
    .iter()
    .map(|(value, label)| {
        let selected = if *value == rule { " selected" } else { "" };
        format!("<option value=\"{value}\"{selected}>{label}</option>")
    })
    .collect();
    format!(
        "{} {} <select name=\"on_no_answer\" aria-label=\"With no answer\">{options}</select>",
        input("url", "https URL", url),
        input("timeout_ms", "timeout in ms", timeout),
    )
}

fn row(session: &Session, hook: &Value) -> String {
    let id = hook["id"].as_i64().unwrap_or_default().to_string();
    let url = hook["url"].as_str().unwrap_or_default();
    let timeout = hook["timeout_ms"].as_u64().unwrap_or_default().to_string();
    let rule = hook["on_no_answer"].as_str().unwrap_or_default();
    let change = form(
        session,
        "hook-set",
        &[("id", &id)],
        &inputs(url, &timeout, rule),
        "Review",
    );
    let remove = form(session, "hook-remove", &[("id", &id)], "", "Remove");
    format!(
        "<tr><td>{id}</td><td>{}</td><td>{timeout} ms</td><td>{}</td>\
         <td><details><summary>Change</summary>{change}</details>{remove}</td></tr>",
        escape(url),
        escape(rule),
    )
}

pub(super) async fn hooks_page(State(ui): State<Ui>, headers: HeaderMap, uri: Uri) -> Response {
    let session = match ui.reading(&headers, &uri).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    let listed = match ui.read(&session, "/v1/decision-hooks").await {
        Ok(listed) => listed,
        Err(response) => return response,
    };
    let rows: String = items(&listed["hooks"])
        .map(|hook| row(&session, hook))
        .collect();
    let mut body = "<p>Each hook is asked before a change that can turn a flag on takes effect. \
         A kill and turning a flag off are never held back.</p>"
        .to_owned();
    if rows.is_empty() {
        body.push_str("<p class=\"empty\">No decision hooks yet.</p>");
    } else {
        body.push_str(&table(&["ID", "URL", "Timeout", "No answer", ""], &rows));
    }
    body.push_str("<h2>New decision hook</h2>");
    body.push_str(&form(
        &session,
        "hook-new",
        &[],
        &inputs("", "", ""),
        "Review",
    ));
    page(StatusCode::OK, "Decision hooks", Some(&session), &body)
}
