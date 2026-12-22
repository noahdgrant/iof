//! What a change does when the server has no socket left to ask a decision hook with
//! (IOF-222, IOF-223). It runs in a process of its own with few files to open, while the
//! hook runs in this one, so only the server is short of them.

use iof_server_test_support::database as test_database;

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use tower::ServiceExt;

use iof_server::decision_hooks::Settings;
use iof_server::{api, database, keys};

/// The URL of the hook, for the process that is short of files.
const HOOK: &str = "IOF_TEST_HOOK_URL";

#[tokio::test]
async fn a_hook_that_could_not_be_asked_lets_nothing_through() {
    if let Ok(hook) = std::env::var(HOOK) {
        return short_of_files(&hook).await;
    }
    // It denies only the device d7, so a change it was not asked about shows.
    let answer = |axum::Json(question): axum::Json<Value>| async move {
        axum::Json(json!({"allow": question["data"]["device"] != "d7"}))
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let service = Router::new().route("/", axum::routing::post(answer));
    tokio::spawn(async move { axum::serve(listener, service).await });

    let test = std::env::current_exe().unwrap();
    let run = tokio::task::spawn_blocking(move || {
        std::process::Command::new("sh")
            .args(["-c", "ulimit -n 120 && exec \"$0\" --nocapture"])
            .arg(test)
            .env(HOOK, url)
            .output()
            .unwrap()
    });
    let run = run.await.unwrap();
    assert!(
        run.status.success(),
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
}

async fn short_of_files(hook: &str) {
    let dir = tempfile::tempdir().unwrap();
    let path = test_database::database(dir.path());
    database::migrate(&path).await.unwrap();
    let pool = database::pool(&path).await.unwrap();
    let mut connection = test_database::connection(&pool).await;
    let (_, key) = keys::create_system_admin(&mut connection, "root", "test", 1)
        .await
        .unwrap();
    drop(connection);
    let settings = Settings {
        allow_http: true,
        request_timeout: None,
        first_wait: Duration::from_millis(100),
    };
    let router = api::router_deciding(pool, false, Arc::new(|| 1), Vec::new(), settings);
    let call = async |method: &str, path: &str, body: Value| -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {key}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let response = router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX).await;
        (
            status,
            serde_json::from_slice(&body.unwrap()).unwrap_or_default(),
        )
    };
    let registered = json!({"url": hook, "timeout_ms": 20_000, "on_no_answer": "allow"});
    assert!(
        call("POST", "/v1/decision-hooks", registered)
            .await
            .0
            .is_success()
    );
    // Files the server opens at its first use stay open, so they are opened now.
    let first = json!({"version": 1, "flags": [{"name": "f"}]});
    assert_eq!(call("POST", "/v1/import", first).await.0, StatusCode::OK);

    let devices: serde_json::Map<String, Value> =
        (0..16).map(|n| (format!("d{n}"), json!("on"))).collect();
    let file = json!({"version": 1, "flags": [{"name": "f", "settings": {"devices": devices}}]});
    let mut unasked = 0;
    // The last time runs out while the server waits to try again, with no attempt sent.
    for (free, timeout_ms) in [
        (0, 20_000),
        (2, 20_000),
        (4, 20_000),
        (6, 20_000),
        (12, 20_000),
        (0, 150),
    ] {
        let registered = json!({"url": hook, "timeout_ms": timeout_ms, "on_no_answer": "allow"});
        let changed = call("PUT", "/v1/decision-hooks/1", registered).await;
        assert!(changed.0.is_success(), "{}", changed.1);
        let mut taken = Vec::new();
        while let Ok(file) = std::fs::File::open("/dev/null") {
            taken.push(file);
        }
        taken.truncate(taken.len() - free);
        let imported = call("POST", "/v1/import", file.clone()).await;
        let path = "/v1/flags/f/settings/devices/d7";
        let set = call("PUT", path, json!({"value": "on"})).await;
        drop(taken);
        for (status, answer) in [imported, set] {
            assert!(!status.is_success(), "{free} free: {status} {answer}");
            unasked += u32::from(status == StatusCode::SERVICE_UNAVAILABLE);
        }
        let (_, log) = call("GET", "/v1/change-log", Value::Null).await;
        assert!(!log.to_string().contains("hook_unanswered"), "{log}");
    }
    assert!(unasked > 0, "no hook was left unasked");
}
