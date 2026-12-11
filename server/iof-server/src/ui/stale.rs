//! The stale flags page: the report of `/v1/stale-flags`, with the definition of stale the
//! person gives in its form (IOF-267). Nothing is stored and nothing is filled in.

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::Response;
use serde_json::Value;

use super::forms::{input, table};
use super::{Ui, badge, button, escape, items, page, segment, state_badge, time};
use crate::keys::DEFAULT_PROJECT;

/// The report's criteria, and what the form calls each.
const CRITERIA: [(&str, &str); 7] = [
    ("active_days", "days active"),
    ("made_default_days", "days made default"),
    ("deprecated_days", "days deprecated"),
    ("retired_days", "days retired"),
    ("on_at_least", "on at least %"),
    ("on_at_most", "on at most %"),
    ("not_declared_from", "not declared from version"),
];

pub(super) async fn stale_page(
    State(ui): State<Ui>,
    headers: HeaderMap,
    uri: Uri,
    Query(given): Query<Vec<(String, String)>>,
) -> Response {
    let session = match ui.reading(&headers, &uri).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    let value = |name: &str| {
        given
            .iter()
            .find(|(key, _)| key == name)
            .map_or("", |(_, value)| value.trim())
    };
    // An empty box is no criterion.
    let query: Vec<String> = CRITERIA
        .iter()
        .filter(|(name, _)| !value(name).is_empty())
        .map(|(name, _)| format!("{name}={}", segment(value(name))))
        .collect();
    let path = format!("/v1/stale-flags?{}", query.join("&"));
    let report = match ui.read(&session, &path).await {
        Ok(report) => report,
        Err(response) => return response,
    };
    let mut boxes: String = CRITERIA
        .iter()
        .map(|(name, label)| {
            format!(
                "<label>{label} {}</label> ",
                input(name, label, value(name))
            )
        })
        .collect();
    let project = &session.caller.project;
    if project != DEFAULT_PROJECT {
        boxes.push_str(&format!(
            "<input type=\"hidden\" name=\"project\" value=\"{}\">",
            escape(project)
        ));
    }
    let rows: String = items(&report["flags"]).map(row).collect();
    let listed = if rows.is_empty() {
        "<p class=\"empty\">No flags yet.</p>".to_owned()
    } else {
        table(
            &[
                "Flag",
                "State",
                "In it since",
                "On",
                "Declared by firmware",
                "Stale",
            ],
            &rows,
        )
    };
    let body = format!(
        "<p>A flag is stale when it meets anything you give here. IoF sets no default.</p>\
         <form method=\"get\" action=\"/ui/stale\">{boxes}{}</form>{listed}",
        button("Report"),
    );
    page(StatusCode::OK, "Stale flags", Some(&session), &body)
}

fn row(flag: &Value) -> String {
    let on = match flag["on_percent"].as_u64() {
        Some(percent) => format!("{percent}% ({} of {})", flag["on"], flag["declaring"]),
        None => "no device declares it".to_owned(),
    };
    let versions: Vec<String> = items(&flag["versions"])
        .map(|version| {
            format!(
                "{} ({})",
                escape(version["firmware_version"].as_str().unwrap_or("unknown")),
                version["devices"]
            )
        })
        .collect();
    let met: Vec<String> = items(&flag["stale"])
        .filter_map(Value::as_str)
        .map(|met| {
            // The report calls whichever limit on days it met "age".
            let label = match CRITERIA.iter().find(|(name, _)| *name == met) {
                Some((_, label)) => (*label).to_owned(),
                None => {
                    let state = flag["state"].as_str().unwrap_or_default();
                    format!("days {}", state.replace('_', " "))
                }
            };
            badge("warn", &escape(&label))
        })
        .collect();
    format!(
        "<tr><td><strong>{}</strong></td><td>{}</td><td>{}<br><small>{} days</small></td>\
         <td>{on}</td><td>{}</td><td>{}</td></tr>",
        escape(flag["name"].as_str().unwrap_or_default()),
        state_badge(flag["state"].as_str().unwrap_or_default()),
        time(flag["state_since"].as_i64().unwrap_or_default()),
        flag["age_days"],
        versions.join(", "),
        met.join(" "),
    )
}
