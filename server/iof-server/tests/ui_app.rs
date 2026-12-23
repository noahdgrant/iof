//! How the web application's files are served from `/` (IOF-166): the files here
//! stand in for a built application, so the tests need none. See "Building and shipping" and
//! "Safety of the pages" in design/ui.md.

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use iof_server::ui::app_router;
use tower::ServiceExt;

static BUILT: &[(&str, &[u8])] = &[
    (
        "index.html",
        b"<meta name=\"csp-nonce\" content=\"__CSP_NONCE__\">\
      <meta name=\"iof-not-for-production\" content=\"__NOT_FOR_PRODUCTION__\">\
      <div id=\"root\"></div>",
    ),
    ("assets/index-abc.js", b"export {};"),
    ("assets/index-abc.css", b"body {}"),
    ("assets/logo-abc.svg", b"<svg/>"),
    ("assets/favicon-abc.ico", b"\0\0"),
    ("THIRD-PARTY-LICENSES.txt", b"react (MIT)"),
];

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

impl Answer {
    fn header(&self, name: header::HeaderName) -> &str {
        self.headers[name].to_str().unwrap()
    }
}

async fn get(router: Router, path: &str) -> Answer {
    let response = router
        .oneshot(Request::get(path).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    Answer {
        status,
        headers,
        body: String::from_utf8_lossy(&bytes).into_owned(),
    }
}

/// The nonce the page carries for the components that add a style element.
fn nonce(page: &Answer) -> String {
    let after = page.body.split("content=\"").nth(1).unwrap();
    after.split('"').next().unwrap().to_owned()
}

#[tokio::test]
async fn every_path_that_is_no_file_is_answered_with_the_application() {
    for path in [
        "/",
        "/flags",
        "/flags/new-ui?q=a",
        "/sign-in",
        // The raw file would show its nonce's placeholder and be allowed to load nothing.
        "/index.html",
    ] {
        let page = get(app_router(BUILT, false), path).await;

        assert_eq!(page.status, StatusCode::OK, "{path}");
        assert_eq!(
            page.header(header::CONTENT_TYPE),
            "text/html; charset=utf-8"
        );
        assert_eq!(page.header(header::CACHE_CONTROL), "no-store", "{path}");
        assert!(page.body.contains("<div id=\"root\">"), "{path}");
        assert!(!page.body.contains("__CSP_NONCE__"), "{path}");
    }
}

#[tokio::test]
async fn each_page_has_a_policy_that_allows_only_this_server_and_a_nonce_of_its_own() {
    let first = get(app_router(BUILT, false), "/flags").await;
    let second = get(app_router(BUILT, false), "/flags").await;

    let made = nonce(&first);
    assert!(made.len() >= 22, "{made}");
    assert_ne!(made, nonce(&second));
    assert_eq!(
        first.header(header::CONTENT_SECURITY_POLICY),
        format!(
            "default-src 'none'; script-src 'self'; style-src 'self' 'nonce-{made}'; \
             img-src 'self'; font-src 'self'; connect-src 'self'; form-action 'self'; \
             frame-ancestors 'none'; base-uri 'none'"
        )
    );
    assert_eq!(first.header(header::X_CONTENT_TYPE_OPTIONS), "nosniff");
    assert_eq!(first.header(header::REFERRER_POLICY), "no-referrer");
    assert_eq!(first.header(header::X_FRAME_OPTIONS), "DENY");
}

#[tokio::test]
async fn a_file_named_for_its_content_is_cached_for_good() {
    for (path, kind) in [
        ("assets/index-abc.js", "text/javascript; charset=utf-8"),
        ("assets/index-abc.css", "text/css; charset=utf-8"),
        ("assets/logo-abc.svg", "image/svg+xml"),
        ("assets/favicon-abc.ico", "image/x-icon"),
    ] {
        let file = get(app_router(BUILT, false), &format!("/{path}")).await;

        assert_eq!(file.status, StatusCode::OK, "{path}");
        assert_eq!(file.header(header::CONTENT_TYPE), kind, "{path}");
        assert_eq!(
            file.header(header::CACHE_CONTROL),
            "public, max-age=31536000, immutable"
        );
        assert_eq!(file.header(header::X_CONTENT_TYPE_OPTIONS), "nosniff");
    }
}

#[tokio::test]
async fn the_licence_notices_are_served_and_not_cached() {
    let notices = get(app_router(BUILT, false), "/THIRD-PARTY-LICENSES.txt").await;

    assert_eq!(notices.status, StatusCode::OK);
    assert_eq!(
        notices.header(header::CONTENT_TYPE),
        "text/plain; charset=utf-8"
    );
    assert_eq!(notices.header(header::CACHE_CONTROL), "no-store");
    assert_eq!(notices.body, "react (MIT)");
}

#[tokio::test]
async fn an_unknown_route_of_another_interface_is_not_answered_with_a_page() {
    for path in [
        "/v1",
        "/v1/nope",
        "/health/nope",
        "/connector/v1/nope",
        "/mcp/nope",
        "/api",
        "//evil.example",
    ] {
        let none = get(app_router(BUILT, false), path).await;

        assert_eq!(none.status, StatusCode::NOT_FOUND, "{path}");
        assert!(!none.body.contains("<div id=\"root\">"), "{path}");
    }
}

#[tokio::test]
async fn an_asset_that_is_gone_is_not_found() {
    let gone = get(app_router(BUILT, false), "/assets/index-old.js").await;

    assert_eq!(gone.status, StatusCode::NOT_FOUND);
    assert_eq!(gone.header(header::CACHE_CONTROL), "no-store");
}

#[tokio::test]
async fn a_server_built_without_the_application_says_so() {
    for path in ["/", "/flags", "/assets/index-abc.js"] {
        let page = get(app_router(&[], false), path).await;

        assert_eq!(page.status, StatusCode::NOT_FOUND, "{path}");
        assert!(
            page.body.contains("built without the web application"),
            "{}",
            page.body
        );
    }
}

/// The demo image marks its server not for production, and every page says so (IOF-166).
#[tokio::test]
async fn the_page_says_whether_the_server_is_not_for_production() {
    for (marked, said) in [(false, "false"), (true, "true")] {
        let page = get(app_router(BUILT, marked), "/flags").await;

        assert!(
            page.body.contains(&format!(
                "<meta name=\"iof-not-for-production\" content=\"{said}\">"
            )),
            "{}",
            page.body
        );
    }
}
