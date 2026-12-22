//! `iof mcp` run as an MCP client runs it: the built binary, its settings in the
//! environment, spoken to over stdin and stdout by the official client, against a real
//! operator API on a local port (IOF-227 to IOF-229). Each test has its own server.

use iof_server_test_support::database as test_database;

use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::State;
use axum::http::{StatusCode, Uri};
use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::service::{RoleClient, RunningService, ServiceExt};
use serde_json::{Value, json};
use tokio::process::{Child, Command};

use iof_client::Client;
use iof_server::roles::Role;
use iof_server::{api, database, keys};

struct Server {
    _dir: tempfile::TempDir,
    url: String,
    pool: iof_server::database::Pool,
}

impl Server {
    async fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = test_database::database(dir.path());
        database::migrate(&path).await.unwrap();
        let pool = database::pool(&path).await.unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let router = api::router(pool.clone(), false, Arc::new(|| 1), Vec::new());
        tokio::spawn(async move { axum::serve(listener, router).await });
        Self {
            _dir: dir,
            url,
            pool,
        }
    }

    async fn key(&self, name: &str, role: Role) -> String {
        let mut connection = test_database::fixture(&self.pool).await;
        let kind = keys::Kind::Operator;
        let (_, key) = keys::create(&mut connection, name, kind, Some(role), "test", 0)
            .await
            .unwrap();
        connection.commit().await.unwrap();
        key
    }

    fn iof(&self, key: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_iof"));
        command
            .arg("mcp")
            .env_clear()
            .env("IOF_SERVER", &self.url)
            .env("IOF_KEY", key)
            .kill_on_drop(true);
        command
    }

    /// The operator API's own client, which looks at the server without `iof`.
    fn client(&self, key: &str) -> Client {
        let second = Duration::from_secs(1);
        Client::new(&self.url, key, second, 30 * second).unwrap()
    }

    /// The names of the flags `project` holds.
    async fn flags(&self, key: &str, project: &str) -> Vec<String> {
        let client = self.client(key).in_project(project).unwrap();
        let listed = client.flags().await.unwrap();
        listed.flags.into_iter().map(|flag| flag.name).collect()
    }

    /// `iof mcp` with `key`, and the MCP client connected to it.
    async fn connect(&self, key: &str) -> (Child, RunningService<RoleClient, ()>) {
        connect(self.iof(key)).await
    }
}

/// Runs `iof mcp` as `command` says, and connects the MCP client to it.
async fn connect(mut command: Command) -> (Child, RunningService<RoleClient, ()>) {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let pipes = (child.stdout.take().unwrap(), child.stdin.take().unwrap());
    (child, ().serve(pipes).await.unwrap())
}

async fn call(
    client: &RunningService<RoleClient, ()>,
    tool: &'static str,
    arguments: Value,
) -> CallToolResult {
    let Value::Object(arguments) = arguments else {
        panic!("arguments are an object")
    };
    client
        .call_tool(CallToolRequestParams::new(tool).with_arguments(arguments))
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn it_lists_the_servers_actions_and_calls_them_with_the_key() {
    let server = Server::start().await;
    let (mut child, client) = server
        .connect(&server.key("release-bot", Role::Editor).await)
        .await;
    let tools = client.list_all_tools().await.unwrap();
    assert!(tools.iter().any(|tool| tool.name == "listFlags"));
    assert!(tools.iter().any(|tool| tool.name == "disableFlag"));

    let made = call(
        &client,
        "createFlag",
        json!({"body": {"name": "dark-mode"}}),
    )
    .await;
    assert_eq!(
        made.structured_content,
        Some(json!({"name": "dark-mode", "description": "", "created_at": 1}))
    );
    call(&client, "disableFlag", json!({"name": "dark-mode"})).await;
    let log = call(&client, "changeLog", json!({})).await;
    let log = log.structured_content.unwrap();
    assert_eq!(log["entries"][1]["action"], "disable_flag");
    assert_eq!(log["entries"][1]["by"], "release-bot");

    // Closing stdin ends the server.
    client.cancel().await.unwrap();
    assert_eq!(child.wait().await.unwrap().code(), Some(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_or_a_person_is_listed_by_its_id() {
    let server = Server::start().await;
    let key = server.key("admin", Role::ProjectAdmin).await;
    server.key("nightly", Role::Viewer).await;
    let mut connection = server.pool.acquire().await.unwrap();
    let mut people = Vec::new();
    for name in ["Ann", "Bo"] {
        let identity = iof_server::oidc::Identity {
            subject: format!("sub-{name}"),
            name: name.to_owned(),
            groups: vec![],
        };
        let id =
            iof_server::people::sign_in(&mut connection, "https://id.example", &identity, &[], 0)
                .await
                .unwrap();
        people.push(id);
    }
    drop(connection);
    let (_child, client) = server.connect(&key).await;

    let keys = call(&client, "listKeys", json!({"id": 2})).await;
    let keys = keys.structured_content.unwrap();
    assert_eq!(keys["keys"].as_array().unwrap().len(), 1, "{keys}");
    assert_eq!(keys["keys"][0]["name"], "nightly");
    let found = call(&client, "listPeople", json!({"id": people[1]})).await;
    let found = found.structured_content.unwrap();
    assert_eq!(found["people"].as_array().unwrap().len(), 1, "{found}");
    assert_eq!(found["people"][0]["name"], "Bo");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_call_answers_the_apis_refusal() {
    let server = Server::start().await;
    let (_child, client) = server
        .connect(&server.key("dashboard", Role::Viewer).await)
        .await;
    let refused = call(
        &client,
        "createFlag",
        json!({"body": {"name": "dark-mode"}}),
    )
    .await;
    assert_eq!(refused.is_error, Some(true));
    let refusal = refused.structured_content.unwrap();
    assert_eq!(refusal["status"], 403);
    let sentence = refusal["error"].as_str().unwrap();
    assert!(sentence.contains("flags.create"), "{sentence}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_acts_in_the_tools_project_else_iof_project() {
    let server = Server::start().await;
    let mut connection = test_database::fixture(&server.pool).await;
    let (_, root) = keys::create_system_admin(&mut connection, "root", "test", 0)
        .await
        .unwrap();
    connection.commit().await.unwrap();
    for name in ["pump", "sensor"] {
        server.client(&root).create_project(name).await.unwrap();
    }
    let mut command = server.iof(&root);
    command.env("IOF_PROJECT", "pump");
    let (_child, client) = connect(command).await;

    call(&client, "createFlag", json!({"body": {"name": "unnamed"}})).await;
    let named = json!({"project": "sensor", "body": {"name": "named"}});
    call(&client, "createFlag", named).await;

    assert_eq!(server.flags(&root, "pump").await, ["unnamed"]);
    assert_eq!(server.flags(&root, "sensor").await, ["named"]);
    assert_eq!(server.flags(&root, "default").await, [""; 0]);
}

/// No route of the operator API takes a query yet, so a stand-in server offers one.
#[tokio::test(flavor = "multi_thread")]
async fn a_tools_query_reaches_the_server() {
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let document = json!({"openapi": "3.1.0", "paths": {"/v1/things": {"get": {
        "operationId": "listThings",
        "parameters": [{"name": "limit", "in": "query", "schema": {"type": "integer"}}]
    }}}});
    let router = axum::Router::new()
        .route(
            "/v1/openapi.json",
            axum::routing::get(move || async move { axum::Json(document) }),
        )
        .route(
            "/v1/things",
            axum::routing::get(
                |State(asked): State<Arc<Mutex<Vec<String>>>>, uri: Uri| async move {
                    asked.lock().unwrap().push(uri.to_string());
                    axum::Json(json!({}))
                },
            ),
        )
        .with_state(asked.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await });

    let mut command = Command::new(env!("CARGO_BIN_EXE_iof"));
    command
        .arg("mcp")
        .env_clear()
        .env("IOF_SERVER", url)
        .env("IOF_KEY", "any")
        .kill_on_drop(true);
    let (_child, client) = connect(command).await;
    call(&client, "listThings", json!({"limit": 1})).await;

    assert_eq!(*asked.lock().unwrap(), ["/v1/things?limit=1"]);
}

/// A preview is a POST that changes nothing. A stand-in server with the real OpenAPI
/// document fails the first one.
#[tokio::test(flavor = "multi_thread")]
async fn a_preview_tool_is_read_only_and_is_retried_after_a_502() {
    let document = concat!(env!("CARGO_MANIFEST_DIR"), "/../iof-server/openapi.json");
    let document: Value = serde_json::from_slice(&std::fs::read(document).unwrap()).unwrap();
    let asked: Arc<Mutex<u32>> = Arc::default();
    let router = axum::Router::new()
        .route(
            "/v1/openapi.json",
            axum::routing::get(move || async move { axum::Json(document) }),
        )
        .route(
            "/v1/flags/dark-mode/preview",
            axum::routing::post(|State(asked): State<Arc<Mutex<u32>>>| async move {
                let mut asked = asked.lock().unwrap();
                *asked += 1;
                let status = if *asked == 1 { 502 } else { 200 };
                (
                    StatusCode::from_u16(status).unwrap(),
                    axum::Json(json!({"reach": "all_devices", "devices": 3})),
                )
            }),
        )
        .with_state(asked.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await });

    let mut command = Command::new(env!("CARGO_BIN_EXE_iof"));
    command
        .arg("mcp")
        .env_clear()
        .env("IOF_SERVER", url)
        .env("IOF_KEY", "any")
        .kill_on_drop(true);
    let (_child, client) = connect(command).await;

    let tools = client.list_all_tools().await.unwrap();
    let read_only = |name: &str| {
        let tool = tools.iter().find(|tool| tool.name == name).unwrap();
        tool.annotations.as_ref().unwrap().read_only_hint
    };
    assert_eq!(read_only("previewFlagChange"), Some(true));
    assert_eq!(read_only("previewStandingExclusion"), Some(true));
    assert_eq!(read_only("disableFlag"), Some(false));

    let previewed = call(
        &client,
        "previewFlagChange",
        json!({"name": "dark-mode", "body": {"change": "disable"}}),
    )
    .await;
    assert_eq!(
        previewed.structured_content,
        Some(json!({"reach": "all_devices", "devices": 3}))
    );
    assert_eq!(*asked.lock().unwrap(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_the_server_refuses_stops_it() {
    let server = Server::start().await;
    let output = server.iof("wrong").output().await.unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, b"");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.starts_with("iof: the server refused the request (401): "),
        "{stderr}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_key_it_does_not_run() {
    let server = Server::start().await;
    let output = server.iof("").output().await.unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "iof: no operator key: set IOF_KEY\n"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_leaves_without_connecting_exits_2() {
    let server = Server::start().await;
    let key = server.key("release-bot", Role::Editor).await;
    let output = server
        .iof(&key)
        .stdin(Stdio::null())
        .output()
        .await
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(output.stdout, b"");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.starts_with("iof: the MCP client did not connect: "),
        "{stderr}"
    );
}
