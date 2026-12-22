//! What a key's page and a person's page read: when a key was last used, and the change log
//! of one holder by ID (design/ui.md, "A page for each thing in a list").

use axum::http::{Method, StatusCode};
use iof_server_test_support::database as test_database;
use serde_json::{Value, json};

// The support is shared with the tests of plugins, which use all of it.
#[allow(dead_code)]
#[path = "support/plugins.rs"]
mod support;
use support::Install;

const MINUTE: i64 = 60_000;

async fn made(install: &Install, name: &str) -> (i64, String) {
    let body = json!({"name": name, "kind": "operator", "role": "project_admin"});
    let created = install.ok(Method::POST, "/v1/keys", Some(body)).await;
    (
        created["id"].as_i64().unwrap(),
        created["key"].as_str().unwrap().to_owned(),
    )
}

async fn last_used(install: &Install, id: i64) -> Value {
    let keys = install.ok(Method::GET, "/v1/keys", None).await;
    let key = keys["keys"]
        .as_array()
        .unwrap()
        .iter()
        .find(|key| key["id"] == id)
        .unwrap()
        .clone();
    key["last_used_at"].clone()
}

#[tokio::test]
async fn a_key_has_no_last_use_until_it_makes_a_call_and_it_is_noted_once_a_minute() {
    let install = Install::new().await;
    let (id, token) = made(&install, "bob").await;
    assert_eq!(last_used(&install, id).await, Value::Null);

    let first = install.now.load(std::sync::atomic::Ordering::SeqCst);
    let (status, _) = install
        .call(&token, "default", Method::GET, "/v1/flags", None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(last_used(&install, id).await, json!(first));

    // A call within the minute leaves the note as it was.
    install.advance(MINUTE / 2);
    install
        .call(&token, "default", Method::GET, "/v1/flags", None)
        .await;
    assert_eq!(last_used(&install, id).await, json!(first));

    // One after it moves it.
    install.advance(MINUTE);
    install
        .call(&token, "default", Method::GET, "/v1/flags", None)
        .await;
    assert_eq!(last_used(&install, id).await, json!(first + MINUTE * 3 / 2));
}

#[tokio::test]
async fn a_call_within_the_minute_writes_nothing() {
    let install = Install::new().await;
    let (id, token) = made(&install, "bob").await;
    install
        .call(&token, "default", Method::GET, "/v1/flags", None)
        .await;
    // Taken away behind the server's back, the note is not written again within the
    // minute, since the server remembers it made one and asks the database nothing.
    sqlx::query("UPDATE api_keys SET last_used_at = NULL WHERE id = $1")
        .bind(id)
        .execute(&mut *test_database::connection(&install.pool).await)
        .await
        .unwrap();
    install.advance(MINUTE / 2);
    install
        .call(&token, "default", Method::GET, "/v1/flags", None)
        .await;
    assert_eq!(last_used(&install, id).await, Value::Null);

    install.advance(MINUTE);
    install
        .call(&token, "default", Method::GET, "/v1/flags", None)
        .await;
    assert!(last_used(&install, id).await.is_i64());
}

#[tokio::test]
async fn a_use_another_copy_of_the_server_noted_is_the_one_remembered() {
    let install = Install::new().await;
    let (id, token) = made(&install, "bob").await;
    let first = install.now.load(std::sync::atomic::Ordering::SeqCst);
    install
        .call(&token, "default", Method::GET, "/v1/flags", None)
        .await;
    // Another copy notes a use a minute and a half later.
    let theirs = first + MINUTE * 3 / 2;
    sqlx::query("UPDATE api_keys SET last_used_at = $2 WHERE id = $1")
        .bind(id)
        .bind(theirs)
        .execute(&mut *test_database::connection(&install.pool).await)
        .await
        .unwrap();
    // This copy's call soon after writes nothing, since that note is within the minute.
    install.advance(MINUTE * 5 / 3);
    install
        .call(&token, "default", Method::GET, "/v1/flags", None)
        .await;
    assert_eq!(last_used(&install, id).await, json!(theirs));
    // A call over a minute after the other copy's note writes its own, which it would not
    // if it had remembered the time of its own call above, less than a minute before.
    install.advance(MINUTE * 11 / 12);
    install
        .call(&token, "default", Method::GET, "/v1/flags", None)
        .await;
    assert_eq!(
        last_used(&install, id).await,
        json!(first + MINUTE * 5 / 3 + MINUTE * 11 / 12)
    );
}

/// Runs each of `statements` on the test's database.
async fn run(install: &Install, statements: &[&'static str]) {
    for statement in statements {
        sqlx::query(*statement)
            .execute(&mut *test_database::connection(&install.pool).await)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn a_note_that_fails_is_tried_again_only_after_the_minute() {
    let install = Install::new().await;
    let (id, token) = made(&install, "bob").await;
    // The database refuses the note, as a locked one would.
    let postgres = std::env::var("IOF_TEST_POSTGRES").is_ok();
    if postgres {
        run(
            &install,
            &[
                "CREATE FUNCTION refuse_use() RETURNS trigger AS \
                 'BEGIN RAISE EXCEPTION ''locked''; END' LANGUAGE plpgsql",
                "CREATE TRIGGER refuse_use BEFORE UPDATE OF last_used_at ON api_keys \
                 FOR EACH ROW EXECUTE FUNCTION refuse_use()",
            ],
        )
        .await;
    } else {
        run(
            &install,
            &[
                "CREATE TRIGGER refuse_use BEFORE UPDATE OF last_used_at ON api_keys \
               BEGIN SELECT RAISE(ABORT, 'locked'); END",
            ],
        )
        .await;
    }
    let (status, _) = install
        .call(&token, "default", Method::GET, "/v1/flags", None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(last_used(&install, id).await, Value::Null);

    // Taken back, the refusal is not met again until the minute is out.
    let undone = if postgres {
        "DROP TRIGGER refuse_use ON api_keys"
    } else {
        "DROP TRIGGER refuse_use"
    };
    run(&install, &[undone]).await;
    install.advance(MINUTE / 2);
    install
        .call(&token, "default", Method::GET, "/v1/flags", None)
        .await;
    assert_eq!(last_used(&install, id).await, Value::Null);
    install.advance(MINUTE);
    install
        .call(&token, "default", Method::GET, "/v1/flags", None)
        .await;
    assert!(last_used(&install, id).await.is_i64());
}

#[tokio::test]
async fn a_use_noted_ahead_of_this_servers_clock_is_held_as_now() {
    let install = Install::new().await;
    let (id, token) = made(&install, "bob").await;
    // Another copy, whose clock runs ten minutes ahead, notes a use.
    let now = install.now.load(std::sync::atomic::Ordering::SeqCst);
    sqlx::query("UPDATE api_keys SET last_used_at = $2 WHERE id = $1")
        .bind(id)
        .bind(now + 10 * MINUTE)
        .execute(&mut *test_database::connection(&install.pool).await)
        .await
        .unwrap();
    install
        .call(&token, "default", Method::GET, "/v1/flags", None)
        .await;
    // Held as now, the note keeps the calls of the next minute from writing: one made after
    // the note is taken away writes nothing.
    run(&install, &["UPDATE api_keys SET last_used_at = NULL"]).await;
    install.advance(MINUTE / 2);
    install
        .call(&token, "default", Method::GET, "/v1/flags", None)
        .await;
    assert_eq!(last_used(&install, id).await, Value::Null);
}

#[tokio::test]
async fn a_call_its_role_does_not_allow_still_notes_a_use() {
    let install = Install::new().await;
    let body = json!({"name": "watcher", "kind": "operator", "role": "viewer"});
    let created = install.ok(Method::POST, "/v1/keys", Some(body)).await;
    let (id, token) = (
        created["id"].as_i64().unwrap(),
        created["key"].as_str().unwrap(),
    );
    let (status, _) = install
        .call(
            token,
            "default",
            Method::POST,
            "/v1/groups",
            Some(json!({"name": "lab"})),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // The key was checked and made a call, which its role refused: it is still in use.
    assert!(last_used(&install, id).await.is_i64());
}

#[tokio::test]
async fn a_refused_call_notes_no_use() {
    let install = Install::new().await;
    let (id, token) = made(&install, "bob").await;
    install
        .ok(Method::DELETE, &format!("/v1/keys/{id}"), None)
        .await;
    let (status, _) = install
        .call(&token, "default", Method::GET, "/v1/flags", None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(last_used(&install, id).await, Value::Null);
}

#[tokio::test]
async fn a_connectors_check_in_notes_its_use() {
    let install = Install::new().await;
    install.check_in().await;
    let keys = install.ok(Method::GET, "/v1/keys", None).await;
    let connector = keys["keys"]
        .as_array()
        .unwrap()
        .iter()
        .find(|key| key["name"] == "lwm2m")
        .unwrap();
    assert!(connector["last_used_at"].is_i64(), "{connector}");
}

async fn log_of(install: &Install, query: &str) -> (StatusCode, Value) {
    install
        .send(Method::GET, &format!("/v1/change-log{query}"), None)
        .await
}

#[tokio::test]
async fn the_change_log_is_asked_for_one_holder_by_its_id() {
    let install = Install::new().await;
    let (bob, token) = made(&install, "bob").await;
    let (carol, other) = made(&install, "carol").await;
    for (token, group) in [(&token, "lab"), (&other, "field")] {
        let (status, answer) = install
            .call(
                token,
                "default",
                Method::POST,
                "/v1/groups",
                Some(json!({"name": group})),
            )
            .await;
        assert!(status.is_success(), "{answer}");
    }

    let (status, answer) = log_of(&install, &format!("?by_kind=key&by_id={bob}")).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let entries = answer["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 1, "{answer}");
    assert_eq!(entries[0]["by"], "bob");
    assert_eq!(entries[0]["action"], "create_group");

    // Another holder's ID, and a kind with no such holder, find nothing.
    let (_, answer) = log_of(&install, &format!("?by_kind=person&by_id={carol}")).await;
    assert_eq!(answer["entries"], json!([]));
}

#[tokio::test]
async fn a_half_a_holder_or_a_holder_that_does_not_fit_is_refused() {
    let install = Install::new().await;
    for query in [
        "?by_kind=key",
        "?by_id=1",
        "?by_kind=team&by_id=1",
        "?by_kind=key&by_id=one",
    ] {
        let (status, answer) = log_of(&install, query).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}: {answer}");
    }
}

#[tokio::test]
async fn a_key_and_a_person_are_listed_by_their_id() {
    let install = Install::new().await;
    let (bob, _) = made(&install, "bob").await;
    made(&install, "carol").await;

    let keys = install
        .ok(Method::GET, &format!("/v1/keys?id={bob}"), None)
        .await;
    let names: Vec<&str> = keys["keys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|key| key["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["bob"]);

    let people = install.ok(Method::GET, "/v1/people?id=9999", None).await;
    assert_eq!(people["people"], json!([]));

    let (status, _) = install.send(Method::GET, "/v1/keys?id=bob", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
