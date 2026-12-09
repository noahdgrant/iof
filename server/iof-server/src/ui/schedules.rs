//! The page for rollout schedules: each schedule with its step, why it waits and the forms
//! that pause, resume and stop it, and the form that starts one (IOF-210, IOF-213,
//! IOF-230). It is offered only where the rollout schedules plugin is on, and the API holds
//! each change to what setting the flag needs (IOF-236). See "In the web UI" in
//! `design/rollout-schedules/v1.md`.

use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::Response;
use serde_json::{Value, json};

use super::forms::{form, input, schedule_path, table, textarea};
use crate::roles::{self, Permission};

use super::{Session, Ui, escape, in_words, items, page, problem};

/// A schedule's target: the flag, and the group when it is for one.
fn target(schedule: &Value) -> String {
    let flag = escape(schedule["flag"].as_str().unwrap_or_default());
    match schedule["group"].as_str() {
        Some(group) => format!("{flag} for the group {}", escape(group)),
        None => format!("{flag} for all devices"),
    }
}

/// Whether the person holds a permission to set flags. Without one, a page offers no form,
/// as the other pages do; the API holds each change to the group and flag it names.
fn may_set(session: &Session) -> bool {
    [Permission::FlagsSet, Permission::FlagsSetAll]
        .into_iter()
        .any(|permission| roles::permission(&session.caller, permission).is_ok())
}

fn row(session: &Session, schedule: &Value) -> String {
    let flag = schedule["flag"].as_str().unwrap_or_default();
    let group = schedule["group"].as_str().unwrap_or_default();
    let state = schedule["state"].as_str().unwrap_or_default();
    let steps: Vec<String> = items(&schedule["steps"])
        .map(|step| {
            format!(
                "{}% then {} s",
                step["percent"].as_u64().unwrap_or_default(),
                step["wait_seconds"].as_u64().unwrap_or_default()
            )
        })
        .collect();
    let why = match state {
        "running" => schedule["waiting"].as_str().unwrap_or_default(),
        _ => schedule["reason"].as_str().unwrap_or_default(),
    };
    let revert_limit = schedule["revert_limit"]
        .as_u64()
        .map_or("none".to_owned(), |limit| limit.to_string());
    let button = |action: &str, label: &str| {
        form(
            session,
            action,
            &[("flag", flag), ("group", group)],
            "",
            label,
        )
    };
    let forms = match state {
        _ if !may_set(session) => String::new(),
        "running" => format!(
            "{}{}",
            button("schedule-pause", "Pause"),
            button("schedule-stop", "Stop")
        ),
        "paused" => format!(
            "{}{}",
            button("schedule-resume", "Resume"),
            button("schedule-stop", "Stop")
        ),
        _ => String::new(),
    };
    format!(
        "<tr><td>{}</td><td>{}</td><td>step {} of {}, at {}%</td><td>{}</td>\
         <td>{}</td><td>{}%, revert limit {}</td><td>{forms}</td></tr>",
        target(schedule),
        escape(state),
        schedule["step"].as_u64().unwrap_or_default(),
        steps.len(),
        schedule["percent"].as_u64().unwrap_or_default(),
        escape(why),
        escape(&steps.join("; ")),
        schedule["confirmed_percent"].as_u64().unwrap_or_default(),
        escape(&revert_limit),
    )
}

pub(super) async fn schedules_page(State(ui): State<Ui>, headers: HeaderMap, uri: Uri) -> Response {
    let session = match ui.reading(&headers, &uri).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    // Nothing of schedules appears where the plugin is not on.
    if !session.schedules {
        return problem(StatusCode::NOT_FOUND, Some(&session), "no page is here");
    }
    let listed = match ui
        .call(
            &session,
            Method::POST,
            &schedule_path("list"),
            Some(json!({})),
        )
        .await
    {
        Ok(listed) => listed,
        Err((status, message)) => return problem(status, Some(&session), &message),
    };
    let rows: String = items(&listed["schedules"])
        .map(|schedule| row(&session, schedule))
        .collect();
    let mut body = in_words(&session);
    body.push_str(
        "<p>A schedule moves a percentage rollout through its steps. Each step is an ordinary \
         change of the flag, made under the plugin's name. Any other change to the flag pauses \
         the schedule, and a kill stops it.</p>",
    );
    if rows.is_empty() {
        body.push_str("<p class=\"empty\">No schedules yet.</p>");
    } else {
        body.push_str(&table(
            &[
                "Flag",
                "State",
                "Step",
                "Why",
                "Steps",
                "Share and limit",
                "",
            ],
            &rows,
        ));
    }
    if !may_set(&session) {
        return page(StatusCode::OK, "Rollout schedules", Some(&session), &body);
    }
    body.push_str("<h2>New schedule</h2>");
    body.push_str(&form(
        &session,
        "schedule-start",
        &[],
        &format!(
            "{} {} {} {} {}",
            input("flag", "flag", ""),
            input("group", "group (blank for all devices)", ""),
            textarea("steps", "one step a line: percent and wait in seconds", &[]),
            input("confirmed_percent", "share that must confirm, 0 to 100", ""),
            input(
                "revert_limit",
                "revert limit in devices (blank for none)",
                ""
            ),
        ),
        "Review",
    ));
    page(StatusCode::OK, "Rollout schedules", Some(&session), &body)
}
