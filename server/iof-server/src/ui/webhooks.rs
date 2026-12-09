//! The pages for webhooks, for a project's admins: the endpoints with the forms that
//! register, change and remove them, and each endpoint's latest deliveries (IOF-216,
//! IOF-220, IOF-230). The API refuses the pages' reads to anyone else. See "In the web UI"
//! in `design/webhooks/v1.md`.

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::Response;
use serde_json::Value;

use super::forms::{checkbox, form, input, table};
use super::{Session, Ui, escape, items, page, time};
use crate::webhooks::EVENT_TYPES;

/// A box for each event, those in `chosen` ticked.
fn events(chosen: &[&str]) -> String {
    EVENT_TYPES
        .iter()
        .map(|name| checkbox("event", name, name, chosen.contains(name)))
        .collect::<Vec<_>>()
        .join(" ")
}

/// One endpoint's row. With webhooks off it can still be removed, and not changed.
fn row(session: &Session, webhook: &Value, on: bool) -> String {
    let id = webhook["id"].as_i64().unwrap_or_default().to_string();
    let url = webhook["url"].as_str().unwrap_or_default();
    let chosen: Vec<&str> = items(&webhook["events"])
        .filter_map(Value::as_str)
        .collect();
    let mut changes = String::new();
    if on {
        let inputs = format!("{} {}", input("url", "URL", url), events(&chosen));
        changes.push_str(&format!(
            "<details><summary>Change</summary>{}</details>",
            form(session, "webhook-set", &[("id", &id)], &inputs, "Review")
        ));
    }
    changes.push_str(&form(
        session,
        "webhook-remove",
        &[("id", &id)],
        "",
        "Remove",
    ));
    format!(
        "<tr><td>{id}</td><td>{}</td><td>{}</td><td><a href=\"{}\">Deliveries</a></td>\
         <td>{changes}</td></tr>",
        escape(url),
        escape(&chosen.join(", ")),
        session.href(&format!("/ui/webhooks/{id}")),
    )
}

pub(super) async fn webhooks_page(State(ui): State<Ui>, headers: HeaderMap, uri: Uri) -> Response {
    let session = match ui.reading(&headers, &uri).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    let listed = match ui.read(&session, "/v1/webhooks").await {
        Ok(listed) => listed,
        Err(response) => return response,
    };
    let on = ui
        .sign_in
        .as_ref()
        .is_some_and(|sign_in| sign_in.webhooks.is_some());
    let rows: String = items(&listed["webhooks"])
        .map(|webhook| row(&session, webhook, on))
        .collect();
    let mut body = String::new();
    if !on {
        body.push_str(
            "<p class=\"problem\">Webhooks are off on this server: its configuration has no \
             <code>[webhooks]</code> table, so nothing is sent.</p>",
        );
    }
    if rows.is_empty() {
        body.push_str("<p class=\"empty\">No webhooks yet.</p>");
    } else {
        body.push_str(&table(&["ID", "URL", "Events", "", ""], &rows));
    }
    if on {
        let inputs = format!("{} {}", input("url", "https URL", ""), events(&[]));
        body.push_str("<h2>New webhook</h2>");
        body.push_str(&form(&session, "webhook-new", &[], &inputs, "Review"));
    }
    page(StatusCode::OK, "Webhooks", Some(&session), &body)
}

pub(super) async fn deliveries_page(
    State(ui): State<Ui>,
    headers: HeaderMap,
    uri: Uri,
    Path(id): Path<String>,
) -> Response {
    let session = match ui.reading(&headers, &uri).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    let path = format!("/v1/webhooks/{}/deliveries", super::segment(&id));
    let listed = match ui.read(&session, &path).await {
        Ok(listed) => listed,
        Err(response) => return response,
    };
    let when = |value: &Value| value.as_i64().map_or("—".to_owned(), time);
    let rows: String = items(&listed["deliveries"])
        .map(|delivery| {
            let text = |name: &str| escape(delivery[name].as_str().unwrap_or("—"));
            let status = delivery["response_status"]
                .as_i64()
                .map_or("—".to_owned(), |status| status.to_string());
            format!(
                "<tr><td>{}<br><small>{}</small></td><td>{}</td><td>{}</td><td>{}</td>\
                 <td>{}</td><td>{}</td><td>{status}</td><td>{}</td></tr>",
                text("type"),
                text("event_id"),
                text("state"),
                delivery["attempts"],
                when(&delivery["created_at"]),
                when(&delivery["last_attempt_at"]),
                when(&delivery["next_attempt_at"]),
                text("error"),
            )
        })
        .collect();
    let mut body = format!(
        "<p><a href=\"{}\">Back to webhooks</a></p>",
        session.href("/ui/webhooks")
    );
    if rows.is_empty() {
        body.push_str("<p class=\"empty\">No deliveries yet.</p>");
    } else {
        body.push_str("<p>The latest, newest first.</p>");
        body.push_str(&table(
            &[
                "Event",
                "State",
                "Attempts",
                "Queued",
                "Last attempt",
                "Next attempt",
                "Answer",
                "Error",
            ],
            &rows,
        ));
    }
    let title = format!("Deliveries of webhook {id}");
    page(StatusCode::OK, &title, Some(&session), &body)
}
