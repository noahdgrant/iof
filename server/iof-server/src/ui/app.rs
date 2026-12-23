//! The web application's files, served from `/`: every path that is no route of the server
//! and none of its interfaces. See "Building and shipping" and "Safety of the pages" in
//! `design/ui.md`.

use axum::Router;
use axum::http::{Method, StatusCode, Uri, header};
use axum::response::{Html, IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::STANDARD_NO_PAD;

use super::{LOADS_NOTHING, private, secured};

/// A file of the built application: its path from the application's root, and its content.
pub type File = (&'static str, &'static [u8]);

/// The first part of a path that belongs to the server's other interfaces, so that an
/// unknown route of one is not found, not answered with a page.
const SERVER_PATHS: &[&str] = &["api", "connector", "health", "mcp", "v1"];

/// Whether `path` may name a page of the application, on this server and no other.
pub(super) fn is_page(path: &str) -> bool {
    // A browser reads `\` as `/`, so `/\host` would name another site.
    path.strip_prefix('/').is_some_and(|rest| {
        let first = rest.split(['/', '?', '#']).next().unwrap_or_default();
        !rest.starts_with('/') && !rest.contains('\\') && !SERVER_PATHS.contains(&first)
    })
}

/// The application this server was built with, or nothing (`build.rs`).
pub(super) static BUILT: &[File] = include!(concat!(env!("OUT_DIR"), "/web_files.rs"));

/// What the built `index.html` holds where each answer writes its nonce.
const NONCE: &str = "__CSP_NONCE__";

/// What it holds where each answer writes whether the install is not for production, which
/// the application shows on every page.
const NOT_FOR_PRODUCTION: &str = "__NOT_FOR_PRODUCTION__";

/// Serves `files` as the application, wherever no route answers.
pub fn router(files: &'static [File], not_for_production: bool) -> Router {
    Router::new().fallback(move |method: Method, uri: Uri| async move {
        let path = uri.path();
        if !matches!(method, Method::GET | Method::HEAD) || !is_page(path) {
            return StatusCode::NOT_FOUND.into_response();
        }
        answer(files, path.trim_start_matches('/'), not_for_production)
    })
}

/// The file at `path`, or else the application's page, which shows the page the path names.
fn answer(files: &'static [File], path: &str, not_for_production: bool) -> Response {
    let file = |name: &str| files.iter().find(|(held, _)| *held == name);
    let Some((_, index)) = file("index.html") else {
        return plain(
            StatusCode::NOT_FOUND,
            "This server was built without the web application.\n",
        );
    };
    // Every file under `assets/` is named for its content, so one that is not held is gone,
    // and the page in its place would be taken for the script or stylesheet asked for.
    let hashed = path.starts_with("assets/");
    match file(path) {
        Some((name, content)) if *name != "index.html" => {
            let cache = if hashed {
                "public, max-age=31536000, immutable"
            } else {
                "no-store"
            };
            let typed = [(header::CONTENT_TYPE, content_type(name))];
            secured((typed, *content).into_response(), cache, LOADS_NOTHING)
        }
        None if hashed => plain(StatusCode::NOT_FOUND, "No such file.\n"),
        _ => page(index, not_for_production),
    }
}

/// The application's page, with a policy and a nonce of its own.
fn page(index: &[u8], not_for_production: bool) -> Response {
    let mut random = [0; 16];
    if getrandom::fill(&mut random).is_err() {
        return plain(
            StatusCode::INTERNAL_SERVER_ERROR,
            "The server could not make the page.\n",
        );
    }
    let nonce = STANDARD_NO_PAD.encode(random);
    let html = String::from_utf8_lossy(index)
        .replace(NONCE, &nonce)
        .replace(NOT_FOR_PRODUCTION, &not_for_production.to_string());
    let policy = format!(
        "default-src 'none'; script-src 'self'; style-src 'self' 'nonce-{nonce}'; \
         img-src 'self'; font-src 'self'; connect-src 'self'; form-action 'self'; \
         frame-ancestors 'none'; base-uri 'none'"
    );
    secured(Html(html).into_response(), "no-store", &policy)
}

pub(super) fn plain(status: StatusCode, message: &'static str) -> Response {
    private((status, message).into_response())
}

fn content_type(name: &str) -> &'static str {
    match name.rsplit_once('.').map(|(_, extension)| extension) {
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("ico") => "image/x-icon",
        Some("txt") => "text/plain; charset=utf-8",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    }
}
