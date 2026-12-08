//! The page of the install, for install admins: the projects, the form that creates one,
//! and the install's change log (IOF-186, IOF-232).

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::Response;

use super::forms::{form, input, table};
use super::{Ui, change_rows, escape, in_project, items, page};

pub(super) async fn projects_page(State(ui): State<Ui>, headers: HeaderMap, uri: Uri) -> Response {
    let session = match ui.reading(&headers, &uri).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    // The install's change log is read first: the API refuses it to anyone else.
    let log = match ui.read(&session, "/v1/install/change-log").await {
        Ok(log) => log,
        Err(response) => return response,
    };
    let listed = match ui.read(&session, "/v1/projects").await {
        Ok(listed) => listed,
        Err(response) => return response,
    };
    let rows: String = items(&listed["projects"])
        .map(|project| {
            let name = project["name"].as_str().unwrap_or_default();
            format!(
                "<tr><td><a href=\"{}\">{}</a></td></tr>",
                in_project("/ui/flags", name),
                escape(name)
            )
        })
        .collect();
    let mut body = table(&["Project"], &rows);
    body.push_str("<h2>New project</h2>");
    body.push_str(&form(
        &session,
        "project-new",
        &[],
        &input("name", "name", ""),
        "Review",
    ));
    body.push_str("<h2>Changes to the install</h2>");
    body.push_str(&change_rows(&log["entries"]));
    page(StatusCode::OK, "Projects", Some(&session), &body)
}
