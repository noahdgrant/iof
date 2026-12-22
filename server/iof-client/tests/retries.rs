//! A call that fails for a reason that can pass is made again, only when repeating it is
//! safe and can't change the answer. A GET, and a preview, which only reads, is made again
//! after any such failure. A PUT or DELETE is made again only when the server can't have
//! applied it: no connection, a 429 or a 503. Any other POST is made once. The fake server
//! stands in for the operator API; the wait between attempts is zero, unless an answer's
//! `Retry-After` makes it longer.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use wiremock::matchers::{any, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use iof_client::{Client, Devices, Error, FlagChange, Limits, Preview, Scope, Setting};

/// How long a test's client waits for an answer. Every delayed answer takes far longer.
const TIMEOUT: Duration = Duration::from_secs(1);
const LONGER: Duration = Duration::from_secs(600);

fn client(server: &str) -> Client {
    Client::new(server, "key", Duration::ZERO, TIMEOUT).unwrap()
}

fn no_devices() -> Result<Devices, Error> {
    Ok(Devices { devices: vec![] })
}

/// A port nothing listens on: it was free a moment ago.
fn closed_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// A fake server that answers the first `times` calls of `verb route` with `first`, then
/// with 200 and `{"devices": []}`.
async fn after(verb: &str, route: &str, first: ResponseTemplate, times: u64) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method(verb))
        .and(path(route))
        .respond_with(first)
        .up_to_n_times(times)
        .mount(&server)
        .await;
    Mock::given(method(verb))
        .and(path(route))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"devices": []})))
        .mount(&server)
        .await;
    server
}

/// A fake server that answers `first` to the first `times` calls of `verb route`, then 200.
async fn flaky(verb: &str, route: &str, first: u16, times: u64) -> MockServer {
    let busy = ResponseTemplate::new(first).set_body_json(json!({"error": "busy"}));
    after(verb, route, busy, times).await
}

/// A server on a local port that answers each call with a 200 whose body breaks off, and
/// counts the calls.
fn breaking() -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let count = Arc::new(AtomicUsize::new(0));
    let counted = count.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            counted.fetch_add(1, Ordering::SeqCst);
            let mut request = [0; 4096];
            let _ = stream.read(&mut request);
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 100\r\n\r\n{\"dev",
            );
        }
    });
    (url, count)
}

async fn calls(server: &MockServer) -> usize {
    server.received_requests().await.unwrap().len()
}

fn busy(status: u16) -> Error {
    Error::Status {
        status,
        message: "busy".to_owned(),
    }
}

#[tokio::test]
async fn a_5xx_is_retried_until_it_passes() {
    let server = flaky("GET", "/v1/devices", 503, 2).await;
    assert_eq!(client(&server.uri()).devices().await, no_devices());
    assert_eq!(calls(&server).await, 3);
}

#[tokio::test]
async fn a_429_is_retried() {
    let server = flaky("PUT", "/v1/flags/f/disable", 429, 1).await;
    assert_eq!(client(&server.uri()).disable_flag("f").await, Ok(()));
    assert_eq!(calls(&server).await, 2);
}

#[tokio::test]
async fn a_503_with_retry_after_is_made_again_no_sooner_than_it_says() {
    let busy = ResponseTemplate::new(503)
        .insert_header("Retry-After", "1")
        .set_body_json(json!({"error": "busy"}));
    let server = after("PUT", "/v1/flags/f/disable", busy, 1).await;
    let started = std::time::Instant::now();
    assert_eq!(client(&server.uri()).disable_flag("f").await, Ok(()));
    assert!(started.elapsed() >= Duration::from_secs(1));
    assert_eq!(calls(&server).await, 2);
}

#[tokio::test]
async fn it_gives_up_after_three_attempts() {
    let server = flaky("DELETE", "/v1/devices/d", 503, 3).await;
    assert_eq!(
        client(&server.uri()).delete_device("d").await,
        Err(busy(503))
    );
    assert_eq!(calls(&server).await, 3);
}

#[tokio::test]
async fn each_retry_is_noticed_with_the_failed_attempts_number() {
    let server = flaky("DELETE", "/v1/devices/d", 503, 3).await;
    let noticed = Arc::new(Mutex::new(Vec::new()));
    let seen = noticed.clone();
    let client = client(&server.uri())
        .on_retry(move |error, attempt| seen.lock().unwrap().push((error.clone(), attempt)));
    assert_eq!(client.delete_device("d").await, Err(busy(503)));
    assert_eq!(*noticed.lock().unwrap(), [(busy(503), 1), (busy(503), 2)]);
}

#[tokio::test]
async fn a_post_is_made_once() {
    let server = flaky("POST", "/v1/flags", 503, 1).await;
    assert_eq!(
        client(&server.uri()).create_flag("f", "").await,
        Err(busy(503))
    );
    assert_eq!(calls(&server).await, 1);
}

/// A preview changes nothing, so it is made again like a GET, though it is a POST.
#[tokio::test]
async fn a_preview_is_retried_after_a_502() {
    let route = "/v1/flags/dark-mode/preview";
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(route))
        .respond_with(ResponseTemplate::new(502))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(route))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"reach": "all_devices"})))
        .mount(&server)
        .await;

    let answer = client(&server.uri())
        .preview_flag("dark-mode", &FlagChange::Disable)
        .await;

    assert_eq!(
        answer,
        Ok(Preview {
            reach: "all_devices".to_owned(),
            devices: None,
            picked: None,
            effect: None,
            keeps: None,
            name_stays_taken: None,
        })
    );
    assert_eq!(calls(&server).await, 2);
}

/// `request` is told the route and not what it does, so it must know which only read. The
/// server's OpenAPI document says which do, and `iof mcp` tells its client the same.
#[tokio::test]
async fn request_retries_after_a_502_exactly_the_routes_the_document_says_only_read() {
    let document = concat!(env!("CARGO_MANIFEST_DIR"), "/../iof-server/openapi.json");
    let document: Value = serde_json::from_slice(&std::fs::read(document).unwrap()).unwrap();
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(502))
        .mount(&server)
        .await;
    let client = client(&server.uri());

    let mut reading_posts = Vec::new();
    for (route, item) in document["paths"].as_object().unwrap() {
        let Some(path) = route.strip_prefix("/v1/") else {
            continue;
        };
        let path: Vec<&str> = path.split('/').collect();
        for (verb, described) in item.as_object().unwrap() {
            if !["delete", "get", "patch", "post", "put"].contains(&verb.as_str()) {
                continue;
            }
            let reads = verb == "get" || described["x-iof-read-only"] == true;
            if reads && verb != "get" {
                reading_posts.push(format!("{verb} {route}"));
            }
            let before = calls(&server).await;
            let _ = client
                .request(&verb.to_uppercase(), &path, &[], None, None)
                .await;
            let made = calls(&server).await - before;
            assert_eq!(made > 1, reads, "{verb} {route}: {made} calls");
        }
    }
    assert_eq!(
        reading_posts,
        [
            "post /v1/fields/{on}/{name}/preview",
            "post /v1/flag-limits/narrowing/preview",
            "post /v1/flag-settings/preview",
            "post /v1/flag-templates/{name}/preview",
            "post /v1/flags/{name}/preview",
            "post /v1/import/preview",
            "post /v1/import/preview/counts",
            "post /v1/standing-exclusions/{group}/preview",
        ]
    );
}

/// A plugin names its own actions, so one called "preview" is not taken for a read.
#[tokio::test]
async fn a_plugin_action_named_preview_is_made_once() {
    let route = "/v1/plugins/schedules/actions/preview";
    let server = flaky("POST", route, 502, 1).await;

    let _ = client(&server.uri())
        .plugin_action("schedules", "preview", &json!({}))
        .await;

    assert_eq!(calls(&server).await, 1);
}

#[tokio::test]
async fn a_preview_that_keeps_failing_was_not_applied() {
    let server = flaky("POST", "/v1/flags/dark-mode/preview", 502, 3).await;

    let answer = client(&server.uri())
        .preview_flag("dark-mode", &FlagChange::Delete { force: false })
        .await;

    assert_eq!(answer, Err(busy(502)));
}

#[tokio::test]
async fn a_4xx_is_not_retried() {
    let server = flaky("GET", "/v1/devices", 404, 1).await;
    assert_eq!(
        client(&server.uri()).devices().await,
        Err(Error::NotFound("busy".to_owned()))
    );
    assert_eq!(calls(&server).await, 1);
}

#[tokio::test]
async fn a_refused_connection_is_unreachable() {
    let result = client(&format!("http://127.0.0.1:{}", closed_port()))
        .devices()
        .await;
    let Err(Error::Unreachable(message)) = result else {
        panic!("{result:?}");
    };
    assert!(
        message.starts_with("no answer from the server: "),
        "{message}"
    );
}

#[tokio::test]
async fn a_timeout_of_a_get_is_retried() {
    let slow = ResponseTemplate::new(200).set_delay(LONGER);
    let server = after("GET", "/v1/devices", slow, 1).await;
    assert_eq!(client(&server.uri()).devices().await, no_devices());
    assert_eq!(calls(&server).await, 2);
}

/// A count that ran out of time is made once: it reads the whole fleet, so made again it
/// would take as long.
#[tokio::test]
async fn a_count_that_ran_out_of_time_is_made_once() {
    let route = "/v1/import/preview/counts";
    for late in [
        ResponseTemplate::new(200).set_delay(LONGER),
        ResponseTemplate::new(504),
    ] {
        let server = after("POST", route, late, 1).await;
        let counted = client(&server.uri()).count_import("{}", None).await;
        let error = counted.unwrap_err();
        assert!(!matches!(error, Error::MaybeApplied(_)), "{error}");
        assert_eq!(calls(&server).await, 1, "{error}");
    }
}

/// The DELETE may have been applied before the answer was lost. Made again, it would be
/// refused with a 404, so it is made once and says it may have been applied.
#[tokio::test]
async fn a_timeout_of_a_delete_is_not_retried() {
    let server = MockServer::start().await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(204).set_delay(LONGER))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({"error": "no such flag"})))
        .mount(&server)
        .await;
    let result = client(&server.uri()).enable_flag("f").await;
    let Err(Error::MaybeApplied(message)) = result else {
        panic!("{result:?}");
    };
    assert!(
        message.starts_with("no answer from the server: "),
        "{message}"
    );
    assert!(
        message.ends_with("; it may have been applied, so check before running it again"),
        "{message}"
    );
    assert_eq!(calls(&server).await, 1);
}

#[tokio::test]
async fn a_502_of_a_put_is_not_retried_and_may_have_been_applied() {
    let server = flaky("PUT", "/v1/flags/f/settings/all", 502, 1).await;
    let error = client(&server.uri())
        .set_flag("f", Scope::AllDevices, Setting::On)
        .await
        .unwrap_err();
    assert_eq!(
        error,
        Error::MaybeApplied(
            "the server answered 502: busy; it may have been applied, so check before \
             running it again"
                .to_owned()
        )
    );
    assert_eq!(error.status(), None);
    assert_eq!(calls(&server).await, 1);
}

#[tokio::test]
async fn a_504_of_a_delete_is_not_retried_and_may_have_been_applied() {
    let server = flaky("DELETE", "/v1/flags/f/disable", 504, 1).await;
    assert_eq!(
        client(&server.uri()).enable_flag("f").await,
        Err(Error::MaybeApplied(
            "the server answered 504: busy; it may have been applied, so check before \
             running it again"
                .to_owned()
        ))
    );
    assert_eq!(calls(&server).await, 1);
}

#[tokio::test]
async fn a_502_of_a_get_is_retried() {
    let server = flaky("GET", "/v1/devices", 502, 1).await;
    assert_eq!(client(&server.uri()).devices().await, no_devices());
    assert_eq!(calls(&server).await, 2);
}

#[tokio::test]
async fn a_broken_answer_to_a_get_is_retried_until_it_gives_up() {
    let (url, count) = breaking();
    assert_eq!(
        client(&url).devices().await,
        Err(Error::Unreachable(format!(
            "the server's answer broke off: error decoding response body for url ({url}/v1/devices)"
        )))
    );
    assert_eq!(count.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn a_broken_answer_to_a_put_is_not_retried() {
    let (url, count) = breaking();
    assert_eq!(
        client(&url).disable_flag("f").await,
        Err(Error::MaybeApplied(format!(
            "the server's answer broke off: error decoding response body for url \
             ({url}/v1/flags/f/disable); it may have been applied, so check before running it again"
        )))
    );
    assert_eq!(count.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_5xx_that_is_not_json_is_retried_until_it_passes() {
    let html = ResponseTemplate::new(503).set_body_string("<html>Service Unavailable</html>");
    let server = after("GET", "/v1/devices", html, 2).await;
    assert_eq!(client(&server.uri()).devices().await, no_devices());
    assert_eq!(calls(&server).await, 3);
}

#[tokio::test]
async fn a_4xx_that_is_not_json_is_refused_with_no_reason() {
    let text = ResponseTemplate::new(413).set_body_string("Request Entity Too Large");
    let server = after("PUT", "/v1/flags/f/limits", text, 1).await;
    assert_eq!(
        client(&server.uri())
            .set_limits("f", &Limits::default())
            .await,
        Err(Error::Status {
            status: 413,
            message: "no reason given".to_owned()
        })
    );
    assert_eq!(calls(&server).await, 1);
}

#[tokio::test]
async fn an_answer_that_is_not_json_is_invalid() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html>"))
        .mount(&server)
        .await;
    assert_eq!(
        client(&server.uri()).devices().await,
        Err(Error::InvalidAnswer(format!(
            "the server's answer (200 OK) is not JSON; is {}/ an IoF server?",
            server.uri()
        )))
    );
}

#[tokio::test]
async fn an_answer_of_another_shape_is_invalid() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"devices": [1]})))
        .mount(&server)
        .await;
    let result = client(&server.uri()).devices().await;
    let Err(Error::InvalidAnswer(message)) = result else {
        panic!("{result:?}");
    };
    assert!(
        message.starts_with("the server's answer (200 OK) is not the one the operator API gives: "),
        "{message}"
    );
}

#[tokio::test]
async fn a_server_under_a_path_keeps_it() {
    let server = flaky("GET", "/iof/v1/devices", 503, 1).await;
    let base = format!("{}/iof/", server.uri());
    assert_eq!(client(&base).devices().await, no_devices());
}
