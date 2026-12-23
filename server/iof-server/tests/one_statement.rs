//! A check-in that changes nothing costs the database one statement, outside a transaction.
//! See "A check-in that changes nothing" in `design/server.md`. On SQLite, and on PostgreSQL
//! where `IOF_TEST_POSTGRES` is set.
//!
//! It counts every statement of the process, so it is the only test of this file.

use iof_server_test_support::database as test_database;

use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Value, json};
use tower::ServiceExt;
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

use iof_protocol::vectors;
use iof_server::config::SignerConfig;
use iof_server::database::{self, Pool};
use iof_server::keys::{self, Kind};
use iof_server::server::{App, refusing, routes};
use iof_server::signer::Signer;

static STATEMENTS: AtomicUsize = AtomicUsize::new(0);

/// Counts the statements sqlx says it ran.
struct Counting;

impl Subscriber for Counting {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.target() == "sqlx::query"
    }

    fn event(&self, _: &Event<'_>) {
        STATEMENTS.fetch_add(1, Ordering::SeqCst);
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}
    fn record_follows_from(&self, _: &Id, _: &Id) {}
    fn enter(&self, _: &Id) {}
    fn exit(&self, _: &Id) {}
}

struct Server {
    routes: Router,
    pool: Pool,
    connector: String,
}

impl Server {
    /// The answer to a check-in of device `d`, and how many statements it took.
    async fn check_in(&self, body: &Value) -> (Value, usize) {
        self.settled().await;
        let before = STATEMENTS.load(Ordering::SeqCst);
        let request = Request::post("/connector/v1/devices/d/check-ins")
            .header("authorization", format!("Bearer {}", self.connector))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let response = self.routes.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let answer = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        self.settled().await;
        let statements = STATEMENTS.load(Ordering::SeqCst) - before;
        (serde_json::from_slice(&answer).unwrap(), statements)
    }

    /// Waits until each connection is back in the pool, which is after its last statement
    /// has been counted.
    async fn settled(&self) {
        let mut all = Vec::new();
        for _ in 0..self.pool.raw().options().get_max_connections() {
            all.push(self.pool.raw().acquire().await.unwrap());
        }
    }

    /// On PostgreSQL, whether the last thing the copy's connections for requests did was to
    /// read outside a transaction: a `BEGIN` is not among the statements counted.
    async fn began_nothing(&self) -> bool {
        let Some(mut other) = test_database::holder(&self.pool).await else {
            return true;
        };
        let last: Vec<String> = sqlx::query_scalar(
            "SELECT query FROM pg_stat_activity
             WHERE datname = current_database() AND application_name = $1
             ORDER BY state_change DESC LIMIT 1",
        )
        .bind(database::locks::APPLICATION)
        .fetch_all(&mut other)
        .await
        .unwrap();
        last.iter()
            .all(|query| query.starts_with("SELECT p.settings_version"))
    }
}

#[tokio::test]
async fn a_check_in_that_changes_nothing_runs_one_statement_and_begins_no_transaction() {
    tracing::subscriber::set_global_default(Counting).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let key = dir.path().join("signing.pem");
    std::fs::copy(vectors::path("keys/key-1-private.pem"), &key).unwrap();
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
    let signer = Signer::open(&SignerConfig::File {
        path: key,
        key_id: 1,
    })
    .unwrap();
    let location = test_database::database(dir.path());
    database::migrate(&location).await.unwrap();
    let pool = database::pool(&location).await.unwrap();
    let mut connection = test_database::connection(&pool).await;
    let (_, connector) = keys::create(&mut connection, "lwm2m", Kind::Connector, None, "a", 1)
        .await
        .unwrap();
    drop(connection);
    // Something of each kind that a check-in reads.
    test_database::write(
        &pool,
        "INSERT INTO flags (name, created_at) VALUES ('f', 1), ('g', 1);
         INSERT INTO settings (flag, scope, scope_id, value) VALUES ('f', 'all', '', '50%');
         INSERT INTO groups (name, created_at) VALUES ('listed', 1), ('met', 1);
         INSERT INTO settings (flag, scope, scope_id, value) VALUES
             ('f', 'group', 'listed', 'on'), ('g', 'group', 'met', 'on');
         INSERT INTO field_definitions (project, target, name, created_at, connector, makes_groups)
             VALUES ('default', 'device', 'site', 1, 1, 1);
         INSERT INTO group_conditions (group_name, position, name, op, operands)
             VALUES ('met', 1, 'site', 'equals', '[\"oslo\"]')",
    )
    .await;
    let app = Arc::new(App::new(pool.clone(), signer));
    let (wait, timeout) = (Duration::from_secs(30), Duration::from_secs(60));
    let server = Server {
        routes: refusing(routes(app, false), wait, timeout),
        pool,
        connector,
    };
    let report = BASE64.encode(vectors::read("report/ok-full.hex"));
    let reported = json!({"report": report, "fields": {"site": "oslo"}});

    let (first, in_full) = server.check_in(&reported).await;
    assert!(first["flag_set"].is_string(), "{first}");
    assert!(in_full > 5, "{in_full} statements were counted");
    for body in [&reported, &json!({"fields": {"site": "oslo"}}), &json!({})] {
        // Without fields the device keeps its values.
        let (answer, statements) = server.check_in(body).await;
        assert_eq!((&answer, statements), (&first, 1), "{body}");
        assert!(server.began_nothing().await, "{body}");
    }

    test_database::write(
        &server.pool,
        "INSERT INTO disabled_flags (flag, disabled_by, disabled_at) VALUES ('f', 'a', 1)",
    )
    .await;
    let (_, changed) = server.check_in(&json!({})).await;
    let (_, after) = server.check_in(&json!({})).await;
    assert!(changed > 1);
    assert_eq!(after, 1);
}
