//! The web application's files under `/ui/next`, where it is built up beside the pages the
//! server renders until it takes `/ui`. See "Building and shipping", "Safety of the pages"
//! and "Rollout and back-out" in `design/ui.md`.

use axum::Router;
use axum::extract::Path;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use base64::Engine;
use base64::engine::general_purpose::STANDARD_NO_PAD;

/// A file of the built application: its path from the application's root, and its content.
pub type File = (&'static str, &'static [u8]);

/// Where the application is served.
pub(super) const BASE: &str = "/ui/next";

/// The application this server was built with, or nothing (`build.rs`).
pub(super) static BUILT: &[File] = include!(concat!(env!("OUT_DIR"), "/web_files.rs"));

/// What the built `index.html` holds where each answer writes its nonce.
const NONCE: &str = "__CSP_NONCE__";

/// The routes that serve `files` as the application.
pub fn router(files: &'static [File]) -> Router {
    let index = move || async move { answer(files, "") };
    Router::new()
        .route(BASE, get(index))
        .route(&format!("{BASE}/"), get(index))
        .route(
            &format!("{BASE}/{{*path}}"),
            get(move |Path(path): Path<String>| async move { answer(files, &path) }),
        )
}

/// The file at `path`, or else the application's page, which shows the page the path names.
fn answer(files: &'static [File], path: &str) -> Response {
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
            secured(
                (StatusCode::OK, *content).into_response(),
                content_type(name),
                cache,
                POLICY,
            )
        }
        None if hashed => plain(StatusCode::NOT_FOUND, "No such file.\n"),
        _ => page(index),
    }
}

/// What an answer that is no page of the application may load: nothing.
const POLICY: &str = "default-src 'none'; frame-ancestors 'none'; base-uri 'none'";

/// The application's page, with a policy and a nonce of its own.
fn page(index: &[u8]) -> Response {
    let mut random = [0; 16];
    if getrandom::fill(&mut random).is_err() {
        return plain(
            StatusCode::INTERNAL_SERVER_ERROR,
            "The server could not make the page.\n",
        );
    }
    let nonce = STANDARD_NO_PAD.encode(random);
    let html = String::from_utf8_lossy(index).replace(NONCE, &nonce);
    let policy = format!(
        "default-src 'none'; script-src 'self'; style-src 'self' 'nonce-{nonce}'; \
         img-src 'self'; font-src 'self'; connect-src 'self'; form-action 'self'; \
         frame-ancestors 'none'; base-uri 'none'"
    );
    secured(
        (StatusCode::OK, html).into_response(),
        "text/html; charset=utf-8",
        "no-store",
        &policy,
    )
}

fn plain(status: StatusCode, message: &'static str) -> Response {
    secured(
        (status, message).into_response(),
        "text/plain; charset=utf-8",
        "no-store",
        POLICY,
    )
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

/// `response` as the type it is, neither framed, sniffed nor sent on as a referrer.
fn secured(mut response: Response, content_type: &str, cache: &str, policy: &str) -> Response {
    let headers = response.headers_mut();
    for (name, value) in [
        (header::CONTENT_TYPE, content_type),
        (header::CACHE_CONTROL, cache),
        (header::CONTENT_SECURITY_POLICY, policy),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::X_FRAME_OPTIONS, "DENY"),
    ] {
        // Each is this module's own words, or base64.
        if let Ok(value) = HeaderValue::from_str(value) {
            headers.insert(name, value);
        }
    }
    response
}
