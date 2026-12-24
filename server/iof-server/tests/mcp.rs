//! The MCP server at `/mcp`, used by the official MCP client over HTTP against the routes
//! the server serves, with keys of differing roles (IOF-227 to IOF-229). Each
//! test has its own server and database.

use iof_server_test_support::database as test_database;

use std::collections::{BTreeSet, HashMap};
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

use iof_server::database::Pool;
use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::service::{RoleClient, RunningService, ServiceExt};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use serde_json::{Value, json};

use iof_protocol::vectors;
use iof_server::config::SignerConfig;
use iof_server::plugins::{Options, Plugins};
use iof_server::roles::Role;
use iof_server::server::{App, routes};
use iof_server::signer::Signer;
use iof_server::{api, database, keys};

#[allow(dead_code)]
#[path = "support/forge.rs"]
mod forge;
use iof_server_test_support::component as support;
use iof_server_test_support::source;

type Client = RunningService<RoleClient, ()>;

struct Server {
    _dir: tempfile::TempDir,
    url: String,
    pool: Pool,
    /// alice, an admin of the default project.
    admin: String,
}

impl Server {
    async fn start() -> Self {
        Self::with(Options::default()).await
    }

    /// A server whose plugins are reached as `options` says.
    async fn with(options: Options) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let key = dir.path().join("signing.pem");
        std::fs::copy(vectors::path("keys/key-1-private.pem"), &key).unwrap();
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
        let signer = Signer::open(&SignerConfig::File {
            path: key,
            key_id: 1,
        })
        .unwrap();
        let path = test_database::database(dir.path());
        database::migrate(&path).await.unwrap();
        let pool = database::pool(&path).await.unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let clock: api::Clock = Arc::new(api::system_time);
        let plugins = Plugins::new(pool.clone(), clock, options);
        let app = App::new(pool.clone(), signer).plugins(plugins);
        let router = routes(Arc::new(app), false);
        tokio::spawn(async move { axum::serve(listener, router).await });
        let mut server = Self {
            _dir: dir,
            url,
            pool,
            admin: String::new(),
        };
        server.admin = server.key("alice", Role::ProjectAdmin).await;
        server
    }

    /// A new operator key of the default project.
    async fn key(&self, name: &str, role: Role) -> String {
        let mut connection = test_database::connection(&self.pool).await;
        let kind = keys::Kind::Operator;
        keys::create(&mut connection, name, kind, Some(role), "test", 0)
            .await
            .unwrap()
            .1
    }

    /// An MCP client that presents `key`, in `project` when it names one.
    async fn connect(&self, key: &str, project: Option<&str>) -> Client {
        let mut config = StreamableHttpClientTransportConfig::with_uri(format!("{}/mcp", self.url))
            .auth_header(key);
        if let Some(project) = project {
            config = config.custom_headers(HashMap::from([(
                "iof-project".parse().unwrap(),
                project.parse().unwrap(),
            )]));
        }
        ().serve(StreamableHttpClientTransport::from_config(config))
            .await
            .unwrap()
    }

    /// What `/mcp` answers a request to list the tools with these headers.
    async fn post(&self, headers: &[(&str, &str)]) -> (u16, String) {
        let mut request = reqwest::Client::new()
            .post(format!("{}/mcp", self.url))
            .header("accept", "application/json, text/event-stream")
            .json(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}));
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let response = request.send().await.unwrap();
        (response.status().as_u16(), response.text().await.unwrap())
    }

    async fn sql(&self, statement: &'static str) {
        sqlx::query(statement)
            .execute(&mut *test_database::connection(&self.pool).await)
            .await
            .unwrap();
    }
}

async fn call(client: &Client, tool: &str, arguments: Value) -> CallToolResult {
    let Value::Object(arguments) = arguments else {
        panic!("arguments are an object")
    };
    client
        .call_tool(CallToolRequestParams::new(tool.to_owned()).with_arguments(arguments))
        .await
        .unwrap()
}

/// The answer of a call that succeeded: its JSON, or null when the route sends no body.
async fn done(client: &Client, tool: &str, arguments: Value) -> Value {
    let result = call(client, tool, arguments).await;
    assert_ne!(result.is_error, Some(true), "{tool}: {:?}", result.content);
    result.structured_content.unwrap_or_default()
}

/// The status and sentence of a call the API refused.
async fn refused(client: &Client, tool: &str, arguments: Value) -> Value {
    let result = call(client, tool, arguments).await;
    assert_eq!(result.is_error, Some(true), "{tool} was not refused");
    result.structured_content.unwrap()
}

/// The `(by, action)` of each entry the log tool answers.
async fn entries(client: &Client, log: &str) -> Vec<(String, String)> {
    done(client, log, json!({})).await["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            let text = |key: &str| entry[key].as_str().unwrap().to_owned();
            (text("by"), text("action"))
        })
        .collect()
}

/// Every `operationId` of the operator API.
fn operations() -> BTreeSet<String> {
    let document: Value = serde_json::from_str(api::OPENAPI).unwrap();
    document["paths"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|path| path.as_object().unwrap().values())
        .filter_map(|operation| operation["operationId"].as_str().map(str::to_owned))
        .collect()
}

#[tokio::test]
async fn the_tools_are_the_actions_of_the_api() {
    let server = Server::start().await;
    let client = server.connect(&server.admin, None).await;
    let tools = client.list_all_tools().await.unwrap();
    let names: BTreeSet<String> = tools.iter().map(|tool| tool.name.to_string()).collect();
    assert_eq!(names, operations());
    assert!(names.contains("disableFlag") && names.contains("listDevices"));
    assert_eq!(
        client
            .peer_info()
            .unwrap()
            .server_info
            .clone()
            .unwrap()
            .name,
        "iof"
    );
}

#[tokio::test]
async fn a_read_answers_what_the_api_answers() {
    let server = Server::start().await;
    let client = server.connect(&server.admin, None).await;
    assert_eq!(
        done(&client, "listFlags", json!({})).await,
        json!({"flags": []})
    );
}

#[tokio::test]
async fn a_change_is_made_and_logged_under_the_key() {
    let server = Server::start().await;
    let bot = server.key("release-bot", Role::Editor).await;
    let client = server.connect(&bot, None).await;
    done(
        &client,
        "createFlag",
        json!({"body": {"name": "dark-mode"}}),
    )
    .await;
    done(&client, "disableFlag", json!({"name": "dark-mode"})).await;
    assert_eq!(
        entries(&client, "changeLog").await,
        [
            ("release-bot".to_owned(), "create_flag".to_owned()),
            ("release-bot".to_owned(), "disable_flag".to_owned()),
        ]
    );
}

/// IOF-368, IOF-373.
#[tokio::test]
async fn a_flag_is_created_with_its_limits() {
    let server = Server::start().await;
    let client = server.connect(&server.admin, None).await;
    let limits = json!({"firmware": [{"min": "2.1.0"}], "hardware": ["B"]});
    let created = done(
        &client,
        "createFlag",
        json!({"body": {"name": "dark-mode", "limits": limits}}),
    )
    .await;
    assert_eq!(created["limits"], limits);
}

/// IOF-371 to IOF-373.
#[tokio::test]
async fn the_limits_of_many_flags_are_narrowed_after_a_dry_run() {
    let server = Server::start().await;
    let client = server.connect(&server.admin, None).await;
    for name in ["radio-a", "radio-b"] {
        done(&client, "createFlag", json!({"body": {"name": name}})).await;
    }
    let body = json!({"flags": {"name": "radio-*"}, "limits": {"hardware": ["B"]}});
    let previewed = done(&client, "previewNarrowing", json!({"body": body})).await;
    assert_eq!(
        previewed["flags"].as_array().unwrap().len(),
        2,
        "{previewed}"
    );
    let narrowed = done(&client, "narrowLimits", json!({"body": body})).await;
    assert_eq!(narrowed["flags"][1]["after"], json!({"hardware": ["B"]}));
}

/// IOF-389 to IOF-391.
#[tokio::test]
async fn one_setting_is_given_to_many_flags_after_a_dry_run() {
    let server = Server::start().await;
    let client = server.connect(&server.admin, None).await;
    for name in ["radio-a", "radio-b"] {
        done(&client, "createFlag", json!({"body": {"name": name}})).await;
    }
    done(&client, "createGroup", json!({"body": {"name": "vip"}})).await;
    let body = json!({"flags": {"name": "radio-*"}, "group": "vip", "value": "off"});
    let previewed = done(&client, "previewSetFlags", json!({"body": body})).await;
    assert_eq!(
        previewed["flags"].as_array().unwrap().len(),
        2,
        "{previewed}"
    );
    let set = done(&client, "setFlags", json!({"body": body})).await;
    assert_eq!(
        set["flags"][1],
        json!({"flag": "radio-b", "before": "unset", "after": "off"})
    );
}

#[tokio::test]
async fn a_role_without_the_permission_is_refused_with_what_it_needed() {
    let server = Server::start().await;
    let viewer = server.key("dashboard", Role::Viewer).await;
    let client = server.connect(&viewer, None).await;
    let refusal = refused(
        &client,
        "createFlag",
        json!({"body": {"name": "dark-mode"}}),
    )
    .await;
    assert_eq!(refusal["status"], 403);
    let sentence = refusal["error"].as_str().unwrap();
    assert!(sentence.contains("flags.create"), "{sentence}");
    assert_eq!(
        done(&client, "listFlags", json!({})).await,
        json!({"flags": []})
    );
}

/// IOF-400: only a project admin manages standing exclusions, and every role reads them.
#[tokio::test]
async fn an_editor_is_refused_a_standing_exclusion() {
    let server = Server::start().await;
    let admin = server.connect(&server.admin, None).await;
    done(&admin, "createGroup", json!({"body": {"name": "lab"}})).await;
    let operator = server.key("release-bot", Role::Editor).await;
    let client = server.connect(&operator, None).await;

    let why = json!({"group": "lab", "body": {"why": "no new behaviour"}});
    let add = refused(&client, "addStandingExclusion", why.clone()).await;
    let preview = json!({"group": "lab", "body": {"change": "add"}});
    let preview = refused(&client, "previewStandingExclusion", preview).await;
    done(&admin, "addStandingExclusion", why).await;
    let remove = refused(&client, "removeStandingExclusion", json!({"group": "lab"})).await;

    for refusal in [add, preview, remove] {
        assert_eq!(refusal["status"], 403, "{refusal}");
        let sentence = refusal["error"].as_str().unwrap();
        assert!(
            sentence.contains("standing-exclusions.manage"),
            "{sentence}"
        );
    }
    let listed = done(&client, "listStandingExclusions", json!({})).await;
    assert_eq!(listed["standing_exclusions"][0]["group"], "lab", "{listed}");
}

#[tokio::test]
async fn an_editor_changes_only_the_flags_it_owns() {
    let server = Server::start().await;
    let admin = server.connect(&server.admin, None).await;
    done(&admin, "createFlag", json!({"body": {"name": "dark-mode"}})).await;
    let editor = server.key("beta-bot", Role::Editor).await;
    let client = server.connect(&editor, None).await;
    done(
        &client,
        "createFlag",
        json!({"body": {"name": "light-mode"}}),
    )
    .await;
    let on = json!({"value": "on"});
    done(
        &client,
        "setAllDevices",
        json!({"name": "light-mode", "body": on}),
    )
    .await;
    let refusal = refused(
        &client,
        "setAllDevices",
        json!({"name": "dark-mode", "body": on}),
    )
    .await;
    assert_eq!(refusal["status"], 403);
    assert_eq!(
        refusal["error"],
        "this needs ownership of the flag \"dark-mode\", and the key \"beta-bot\" is an editor, \
         who changes only the flags they or their teams own"
    );
}

#[tokio::test]
async fn the_api_refuses_what_it_would_refuse_anyway() {
    let server = Server::start().await;
    let client = server.connect(&server.admin, None).await;
    let refusal = refused(&client, "disableFlag", json!({"name": "no-such-flag"})).await;
    assert_eq!(refusal["status"], 404);
    let refusal = refused(&client, "createFlag", json!({"body": {"name": 3}})).await;
    assert_eq!(refusal["status"], 400);
}

#[tokio::test]
async fn a_name_stays_one_segment_of_the_path() {
    let server = Server::start().await;
    let client = server.connect(&server.admin, None).await;
    let name = "a/b ?c#d%2F..";
    done(&client, "createGroup", json!({"body": {"name": name}})).await;
    done(
        &client,
        "setGroupDevices",
        json!({"group": name, "body": {"devices": []}}),
    )
    .await;
    // A name made to look like another route reaches no other route.
    let refusal = refused(&client, "deleteFlag", json!({"name": "x/disable"})).await;
    assert_eq!(refusal["status"], 404);
}

#[tokio::test]
async fn a_request_without_a_live_operator_key_is_refused() {
    let server = Server::start().await;
    let mut connection = test_database::connection(&server.pool).await;
    let (_, connector) = keys::create(
        &mut connection,
        "lwm2m",
        keys::Kind::Connector,
        None,
        "alice",
        1,
    )
    .await
    .unwrap();
    drop(connection);
    for (headers, status, sentence) in [
        (vec![], 401, "key"),
        (vec![("authorization", "Bearer wrong")], 401, "key"),
        (
            vec![("authorization", format!("Bearer {connector}").as_str())],
            403,
            "a connector key reaches only the check-in call",
        ),
        (
            vec![
                ("authorization", format!("Bearer {}", server.admin).as_str()),
                ("iof-project", "elsewhere"),
            ],
            403,
            "elsewhere",
        ),
    ] {
        let (answered, body) = server.post(&headers).await;
        assert_eq!(answered, status, "{body}");
        let body: Value = serde_json::from_str(&body).unwrap();
        assert!(body["error"].as_str().unwrap().contains(sentence), "{body}");
    }
}

#[tokio::test]
async fn a_revoked_key_is_refused_at_its_next_request() {
    let server = Server::start().await;
    let bot = server.key("release-bot", Role::Editor).await;
    let client = server.connect(&bot, None).await;
    done(&client, "listFlags", json!({})).await;
    server
        .sql("UPDATE api_keys SET revoked_at = 1 WHERE name = 'release-bot'")
        .await;
    assert!(
        client
            .call_tool(CallToolRequestParams::new("listFlags"))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_request_from_a_web_page_is_refused() {
    let server = Server::start().await;
    let bearer = format!("Bearer {}", server.admin);
    let key = ("authorization", bearer.as_str());
    let (status, body) = server.post(&[key]).await;
    assert_eq!(status, 200, "{body}");
    let (status, _) = server.post(&[key, ("origin", "https://example.net")]).await;
    assert_eq!(status, 403);
}

#[tokio::test]
async fn a_call_acts_in_the_project_it_or_the_connection_names() {
    let server = Server::start().await;
    let mut connection = test_database::connection(&server.pool).await;
    let (_, root) = keys::create_system_admin(&mut connection, "root", "test", 0)
        .await
        .unwrap();
    drop(connection);
    let client = server.connect(&root, None).await;
    done(
        &client,
        "createProject",
        json!({"body": {"name": "sensor"}}),
    )
    .await;
    let new = json!({"project": "sensor", "body": {"name": "in-sensor"}});
    done(&client, "createFlag", new).await;
    assert_eq!(
        done(&client, "listFlags", json!({})).await["flags"],
        json!([])
    );
    let sensor = server.connect(&root, Some("sensor")).await;
    let listed = done(&sensor, "listFlags", json!({})).await;
    assert_eq!(listed["flags"][0]["name"], "in-sensor");
    let named = done(&sensor, "listFlags", json!({"project": "default"})).await;
    assert_eq!(named["flags"], json!([]));

    // A key of one project is refused another, as the API refuses it.
    let admin = server.connect(&server.admin, None).await;
    let refusal = refused(&admin, "listFlags", json!({"project": "sensor"})).await;
    assert_eq!(refusal["status"], 403);
    let result = call(&admin, "listFlags", json!({"project": "a\nb"})).await;
    assert_eq!(result.is_error, Some(true));
    assert_eq!(
        result.content[0].as_text().unwrap().text,
        "\"a\\nb\" cannot be sent as a project name"
    );
}

/// A project that requires templates refuses a flag made without one through a tool.
#[tokio::test]
async fn a_tool_cannot_create_a_flag_without_a_template_where_one_is_required() {
    let server = Server::start().await;
    let client = server.connect(&server.admin, None).await;
    let template = json!({"name": "radio", "description": "A radio change"});
    done(&client, "createFlagTemplate", json!({"body": template})).await;
    let on = json!({"body": {"required": true}});
    done(&client, "setFlagTemplateRequirement", on).await;
    let bare = json!({"body": {"name": "bare"}});
    let refusal = refused(&client, "createFlag", bare).await;
    assert_eq!(refusal["status"], 400);
    let flag = json!({"body": {"name": "new-radio", "template": "radio"}});
    let made = done(&client, "createFlag", flag).await;
    assert_eq!(made["template"], "radio");
}

/// A change made through a tool is put to the project's decision hooks, as any other is.
#[tokio::test]
async fn a_decision_hook_can_refuse_a_tool_call() {
    let server = Server::start().await;
    let client = server.connect(&server.admin, None).await;
    done(&client, "createFlag", json!({"body": {"name": "f"}})).await;
    // Nothing listens on this port, so the hook's rule for no answer decides.
    let hook = json!({"url": "https://127.0.0.1:9", "timeout_ms": 1000, "on_no_answer": "deny"});
    done(&client, "createDecisionHook", json!({"body": hook})).await;

    let on = json!({"name": "f", "body": {"value": "on"}});
    let refusal = refused(&client, "setAllDevices", on).await;

    assert_eq!(refusal["status"], 403, "{refusal}");
    assert!(
        refusal["error"].as_str().unwrap().contains("hook"),
        "{refusal}"
    );
}

/// IOF-227 and IOF-229: a tool for each action of the API, each change among them logged.
#[tokio::test]
async fn every_action_is_called_through_its_tool_and_every_change_is_logged() {
    // A repository whose releases a plugin is installed and updated from.
    let published = source::Source::start();
    let releases = forge::FakeForge::new();
    let signer = source::Publisher::new();
    let mut options = Options::default();
    options.sources.roots = vec![published.root.clone()];
    options.sources.forge = releases.clone();
    let server = Server::with(options).await;
    let mut connection = test_database::connection(&server.pool).await;
    let (root_id, root) = keys::create_system_admin(&mut connection, "root", "test", 0)
        .await
        .unwrap();
    let identity = iof_server::oidc::Identity {
        subject: "sub-bo".to_owned(),
        name: "bo".to_owned(),
        groups: vec![],
    };
    drop(connection);
    let person = iof_server::people::sign_in(
        &server.pool,
        "https://id.example",
        &identity,
        &[],
        1,
        i64::MAX,
    )
    .await
    .unwrap()
    .person;
    server
        .sql("INSERT INTO devices (id, first_check_in, last_check_in) VALUES ('pump-3', 1, 2)")
        .await;
    let client = server.connect(&root, None).await;
    let mut called = BTreeSet::new();
    let mut run = async |tool: &str, arguments: Value| {
        called.insert(tool.to_owned());
        // A preview only reads, though it is a POST.
        let read = tool.starts_with("list")
            || tool.starts_with("preview")
            || tool.starts_with("count")
            || tool.starts_with("get")
            || tool.starts_with("read")
            || tool.starts_with("show")
            || tool.starts_with("export")
            || tool.ends_with("hangeLog");
        let logs = async || {
            let mut all = entries(&client, "changeLog").await;
            all.extend(entries(&client, "installChangeLog").await);
            all
        };
        let before = logs().await.len();
        let answer = done(&client, tool, arguments).await;
        let after = logs().await;
        if read {
            assert_eq!(after.len(), before, "{tool} logged a change");
        } else {
            assert!(after.len() > before, "{tool} logged nothing");
            assert!(
                after.iter().all(|(by, _)| by == "root"),
                "{tool}: {after:?}"
            );
        }
        answer
    };

    run("getOpenApi", json!({})).await;
    let file = json!({"version": 1, "groups": [{"name": "imported"}]});
    run("previewImport", json!({"body": file})).await;
    run("countImport", json!({"body": file})).await;
    run("importProject", json!({"body": file})).await;
    assert_eq!(
        run("exportProject", json!({})).await["groups"],
        json!([{"name": "imported", "devices": []}])
    );
    run("createFlag", json!({"body": {"name": "f"}})).await;
    let batch = json!({"flags": [{"name": "f2"}, {"name": "f3", "description": "Three"}]});
    run("createFlags", json!({"body": batch})).await;
    run("listFlags", json!({})).await;
    run("showFlag", json!({"name": "f"})).await;
    run("showFlagStatus", json!({"name": "f"})).await;
    run("showFlagReverts", json!({"name": "f"})).await;
    run(
        "setLimits",
        json!({"name": "f", "body": {"hardware": ["B"]}}),
    )
    .await;
    let narrowing = json!({"flags": {"names": ["f"]}, "limits": {"hardware": ["B"]}});
    run("previewNarrowing", json!({"body": narrowing})).await;
    run("narrowLimits", json!({"body": narrowing})).await;
    run("createGroup", json!({"body": {"name": "g"}})).await;
    run(
        "setGroupDevices",
        json!({"group": "g", "body": {"devices": ["pump-3"]}}),
    )
    .await;
    run(
        "editGroupDevices",
        json!({"group": "g", "body": {"add": ["pump-4"], "remove": ["pump-3"]}}),
    )
    .await;
    run("listGroupDevices", json!({"group": "g"})).await;
    let setting = json!({"flags": {"names": ["f"]}, "group": "g", "value": "off"});
    run("previewSetFlags", json!({"body": setting})).await;
    run("setFlags", json!({"body": setting})).await;
    // IOF-400.
    for change in ["add", "remove"] {
        if change == "remove" {
            let why = json!({"group": "g", "body": {"why": "no new behaviour"}});
            run("addStandingExclusion", why).await;
            let listed = run("listStandingExclusions", json!({})).await;
            assert_eq!(listed["standing_exclusions"][0]["group"], "g", "{listed}");
        }
        let previewed = json!({"group": "g", "body": {"change": change}});
        let previewed = run("previewStandingExclusion", previewed).await;
        assert_eq!(previewed["group"], "g", "{previewed}");
    }
    run("removeStandingExclusion", json!({"group": "g"})).await;
    run("listGroups", json!({})).await;
    run(
        "createField",
        json!({"body": {"on": "device", "name": "site"}}),
    )
    .await;
    run(
        "createField",
        json!({"body": {"on": "flag", "name": "ticket"}}),
    )
    .await;
    run("listFields", json!({})).await;
    run(
        "setDeviceFields",
        json!({"id": "pump-3", "body": {"fields": {"site": "oslo"}}}),
    )
    .await;
    run(
        "setFlagFields",
        json!({"name": "f", "body": {"fields": {"ticket": "12"}}}),
    )
    .await;
    run("createGroup", json!({"body": {"name": "matched"}})).await;
    run(
        "setGroupMatch",
        json!({"group": "matched", "body": {"match": {"site": "oslo"}}}),
    )
    .await;
    run(
        "setGroupMatch",
        json!({"group": "matched", "body": {
            "conditions": ["site!=bergen", {"field": "firmware.version", "op": "at_least", "value": "1.0.0"}],
            "any": true,
        }}),
    )
    .await;
    for conditions in [
        json!(["site in oslo,bergen", "site not in tromso"]),
        json!([
            {"field": "site", "op": "in", "values": ["oslo", "bergen"]},
            {"field": "site", "op": "not_in", "values": ["tromso"]},
        ]),
    ] {
        run(
            "setGroupMatch",
            json!({"group": "matched", "body": {"conditions": conditions}}),
        )
        .await;
        let listed = run("listGroups", json!({})).await;
        let matched = listed["groups"]
            .as_array()
            .unwrap()
            .iter()
            .find(|group| group["name"] == "matched")
            .unwrap();
        assert_eq!(
            (&matched["conditions"], &matched["devices"]),
            (
                &json!([
                    {"field": "site", "op": "in", "values": ["oslo", "bergen"]},
                    {"field": "site", "op": "not_in", "values": ["tromso"]},
                ]),
                &json!(["pump-3"])
            )
        );
    }
    // IOF-385: prefixes, compared as text, case included, `_` only itself.
    for (conditions, members) in [
        (json!(["site^=os"]), json!(["pump-3"])),
        (json!(["site^=b_,o_,osl"]), json!(["pump-3"])),
        (json!(["site^=oslo"]), json!(["pump-3"])),
        (json!(["site^=OS,o%"]), json!([])),
        (
            json!([{"field": "site", "op": "starts_with", "values": ["ber", "o"]}]),
            json!(["pump-3"]),
        ),
    ] {
        run(
            "setGroupMatch",
            json!({"group": "matched", "body": {"conditions": conditions}}),
        )
        .await;
        let listed = run("listGroups", json!({})).await;
        let matched = listed["groups"]
            .as_array()
            .unwrap()
            .iter()
            .find(|group| group["name"] == "matched")
            .unwrap();
        assert_eq!(matched["devices"], members, "{conditions}");
        assert_eq!(matched["conditions"][0]["op"], "starts_with");
    }
    run("deleteField", json!({"on": "flag", "name": "ticket"})).await;
    run(
        "createField",
        json!({"body": {"on": "device", "name": "region", "connector": true,
                        "must_be_known": false, "makes_groups": true, "max_groups": 9}}),
    )
    .await;
    run(
        "editField",
        json!({"on": "device", "name": "region", "body": {"makes_groups": false}}),
    )
    .await;
    run(
        "createField",
        json!({"body": {"on": "device", "name": "tier", "choices": ["vip"]}}),
    )
    .await;
    run(
        "previewField",
        json!({"on": "device", "name": "tier", "body": {"must_be_known": true}}),
    )
    .await;
    run(
        "editField",
        json!({"on": "device", "name": "tier",
               "body": {"name": "plan", "choices": ["standard", "vip"]}}),
    )
    .await;
    run("createGroup", json!({"body": {"name": "spare"}})).await;
    run("deleteGroup", json!({"group": "spare"})).await;
    run(
        "setAllDevices",
        json!({"name": "f", "body": {"value": "on"}}),
    )
    .await;
    run(
        "setGroup",
        json!({"name": "f", "group": "g", "body": {"value": "50%"}}),
    )
    .await;
    run(
        "setDevice",
        json!({"name": "f", "device": "pump-3", "body": {"value": "on"}}),
    )
    .await;
    let previewed = run(
        "previewFlagChange",
        json!({"name": "f", "body": {"change": "disable"}}),
    )
    .await;
    assert_eq!(
        (&previewed["reach"], &previewed["devices"]),
        (&json!("all_devices"), &json!(1))
    );
    assert!(previewed["effect"]["turns_off"].is_u64(), "{previewed}");
    run("freezeFlag", json!({"name": "f"})).await;
    run("unfreezeFlag", json!({"name": "f"})).await;
    run("disableFlag", json!({"name": "f"})).await;
    run("enableFlag", json!({"name": "f"})).await;
    run(
        "setFlagState",
        json!({"name": "f", "body": {"state": "kept"}}),
    )
    .await;
    run("listStaleFlags", json!({"kept_days": 0})).await;
    run("listDevices", json!({})).await;
    run("showDevice", json!({"id": "pump-3"})).await;
    run("requestReport", json!({"id": "pump-3"})).await;
    server
        .sql(
            "INSERT INTO device_flags (device_id, flag, state, revert_reason, revert_number)
             VALUES ('pump-3', 'f', 'reverted', 'reset', 1)",
        )
        .await;
    run("retry", json!({"name": "f", "body": {"device": "pump-3"}})).await;
    let key = run(
        "createKey",
        json!({"body": {"name": "k", "kind": "operator", "role": "viewer"}}),
    )
    .await["id"]
        .clone();
    run("listKeys", json!({})).await;
    run(
        "setKeyAccess",
        json!({"id": key, "body": {"role": "project_admin"}}),
    )
    .await;
    run("listPeople", json!({})).await;
    run(
        "setPersonAccess",
        json!({"id": person, "body": {"role": "viewer"}}),
    )
    .await;
    run(
        "setSystemAdmin",
        json!({"id": person, "body": {"system_admin": true}}),
    )
    .await;
    let team = run("createTeam", json!({"body": {"name": "t"}})).await["id"].clone();
    run("editTeam", json!({"id": team, "body": {"name": "u"}})).await;
    run(
        "setTeamMembers",
        json!({"id": team, "body": {"members": [{"kind": "key", "id": root_id}]}}),
    )
    .await;
    run("listTeams", json!({})).await;
    let owner = json!({"name": "f", "kind": "team", "id": team});
    run("addFlagOwner", owner.clone()).await;
    run("removeFlagOwner", owner).await;
    run("deleteTeam", json!({"id": team})).await;
    let hook = run(
        "createWebhook",
        json!({"body": {"url": "https://hooks.example/iof", "events": ["flag.disabled"]}}),
    )
    .await["id"]
        .clone();
    run(
        "editWebhook",
        json!({"id": hook, "body": {"url": "https://hooks.example/two", "events": ["flag.disabled"]}}),
    )
    .await;
    run("listWebhooks", json!({})).await;
    run("listWebhookDeliveries", json!({"id": hook})).await;
    run("deleteWebhook", json!({"id": hook})).await;
    let rule = |url: &str| json!({"url": url, "timeout_ms": 100, "on_no_answer": "deny"});
    let hook = run(
        "createDecisionHook",
        json!({"body": rule("https://decide.example/iof")}),
    )
    .await["id"]
        .clone();
    run(
        "editDecisionHook",
        json!({"id": hook, "body": rule("https://decide.example/two")}),
    )
    .await;
    run("listDecisionHooks", json!({})).await;
    run("deleteDecisionHook", json!({"id": hook})).await;
    run("revokeKey", json!({"id": key})).await;
    run("deleteDevice", json!({"id": "pump-3"})).await;
    run("deleteFlag", json!({"name": "f"})).await;
    let component = base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        wat::parse_str(include_str!("support/text.wat")).unwrap(),
    );
    let limits = json!({"memory_bytes": 1_048_576, "call_timeout_ms": 5_000});
    let mut plugin = limits.clone();
    plugin["name"] = json!("p");
    plugin["component"] = json!(component);
    let publisher = json!({
        "name": "acme",
        "key": "RWQBAgMEBQYHCAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8g",
        "fingerprint": "ae216c2ef5247a3782c135efa279a3e4cdc61094270f5d2be58c6204b7a612c9",
    });
    run("addPublisher", json!({"body": publisher})).await;
    run("listPublishers", json!({})).await;
    run("removePublisher", json!({"name": "acme"})).await;
    run("installPlugin", json!({"body": plugin})).await;
    run("listPlugins", json!({})).await;
    run("showPlugin", json!({"name": "p"})).await;
    run("setPluginLimits", json!({"name": "p", "body": limits})).await;
    run("setPluginGrant", json!({"name": "p", "body": {}})).await;
    run(
        "setPluginSettings",
        json!({"name": "p", "body": {"settings": {}}}),
    )
    .await;
    run(
        "setPluginEnabled",
        json!({"name": "p", "body": {"enabled": true}}),
    )
    .await;
    run("deletePlugin", json!({"name": "p"})).await;

    let trusted = json!({
        "name": "signer",
        "key": signer.key,
        "fingerprint": signer.fingerprint,
    });
    run("addPublisher", json!({"body": trusted})).await;
    let probe_bytes = support::component("probe");
    let release = |version: &str| {
        releases.release(
            &published,
            "acme/watch",
            version,
            &[forge::Published {
                plugin: "probe",
                component: &probe_bytes,
                signature: signer.sign(&probe_bytes, "probe", version),
            }],
        );
    };
    release("1.0.0");
    let released = json!({"name": "r", "source": "github:acme/watch@1.0.0"});
    run("installPlugin", json!({"body": released})).await;
    release("1.1.0");
    run("upgradePlugin", json!({"name": "r", "body": {}})).await;
    // A plugin that makes no change of its own, asked for an action that is a change.
    let mut probe = json!({"memory_bytes": 33_554_432, "call_timeout_ms": 60_000});
    probe["name"] = json!("q");
    probe["component"] = json!(base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        support::component("probe"),
    ));
    run("installPlugin", json!({"body": probe})).await;
    run(
        "setPluginGrant",
        json!({"name": "q", "body": {"projects": ["default"]}}),
    )
    .await;
    run(
        "setPluginEnabled",
        json!({"name": "q", "body": {"enabled": true}}),
    )
    .await;
    run("createFlag", json!({"body": {"name": "g2"}})).await;
    run(
        "actPlugin",
        json!({"name": "q", "action": "change", "body": {"flag": "g2"}}),
    )
    .await;
    let found = run("listGuides", json!({"q": "quasarbloom"})).await;
    assert_eq!(found["guides"][0]["plugin"], "q", "{found}");
    run("readGuide", json!({"name": "zephyr"})).await;
    run("readPluginGuide", json!({"plugin": "q"})).await;
    run("listReleaseNotes", json!({})).await;
    run(
        "readReleaseNotes",
        json!({"version": env!("CARGO_PKG_VERSION")}),
    )
    .await;
    let listed = run("listPluginActions", json!({})).await;
    assert_eq!(listed["actions"][2]["name"], "tune", "{listed}");
    let declared = run("listPluginAttachments", json!({})).await;
    assert_eq!(declared["attachments"][0]["name"], "note", "{declared}");
    let note = |name: &str| {
        json!({"name": name, "plugin": "q", "attachment": "note",
                                   "body": {"text": "hello"}})
    };
    run("setFlagAttachment", note("g2")).await;
    let named = |name: &str| json!({"name": name, "plugin": "q", "attachment": "note"});
    run("removeFlagAttachment", named("g2")).await;
    let template = json!({"name": "radio", "description": "A radio change"});
    run("createFlagTemplate", json!({"body": template})).await;
    run("listFlagTemplates", json!({})).await;
    run("setFlagTemplateAttachment", note("radio")).await;
    run("removeFlagTemplateAttachment", named("radio")).await;
    run(
        "editFlagTemplate",
        json!({"name": "radio", "body": {"description": "Changed"}}),
    )
    .await;
    assert_eq!(
        run("showFlagTemplate", json!({"name": "radio"})).await["description"],
        "Changed"
    );
    let previewed = json!({"name": "radio", "body": {"flag": "new-radio"}});
    let previewed = run("previewFlagTemplate", previewed).await;
    assert!(previewed["effect"]["turns_on"].is_u64(), "{previewed}");
    let flag = json!({"name": "new-radio", "template": "radio"});
    assert_eq!(
        run("createFlag", json!({"body": flag})).await["template"],
        "radio"
    );
    assert_eq!(
        run("showFlagTemplateRequirement", json!({})).await["required"],
        false
    );
    let required = |required| json!({"body": {"required": required}});
    run("setFlagTemplateRequirement", required(true)).await;
    run("setFlagTemplateRequirement", required(false)).await;
    run("deleteFlagTemplate", json!({"name": "radio"})).await;
    run("createProject", json!({"body": {"name": "sensor"}})).await;
    let renamed = json!({"name": "sensor", "body": {"name": "meters"}});
    assert_eq!(run("renameProject", renamed).await["name"], "meters");
    run("listProjects", json!({})).await;
    assert_eq!(run("showProject", json!({})).await["name"], "default");
    run("changeLog", json!({})).await;
    run("installChangeLog", json!({})).await;

    assert_eq!(called, operations());
}

#[tokio::test]
async fn a_change_made_through_a_tool_pauses_a_rollout_schedule() {
    let server = Server::start().await;
    let mut connection = test_database::connection(&server.pool).await;
    let (_, root) = keys::create_system_admin(&mut connection, "root", "test", 0)
        .await
        .unwrap();
    drop(connection);
    let client = server.connect(&root, None).await;
    let component = base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        support::component("rollout_schedules"),
    );
    let installed = json!({
        "name": "rollout-schedules", "component": component,
        "memory_bytes": 33_554_432, "call_timeout_ms": 60_000,
    });
    done(&client, "installPlugin", json!({"body": installed})).await;
    let grant = json!({
        "projects": ["default"], "role": "project_admin", "clock": true, "storage_bytes": 1_048_576,
        "events": ["flag.setting_set", "flag.limits_set", "flag.disabled", "flag.enabled"],
    });
    let name = "rollout-schedules";
    done(
        &client,
        "setPluginGrant",
        json!({"name": name, "body": grant}),
    )
    .await;
    done(
        &client,
        "setPluginEnabled",
        json!({"name": name, "body": {"enabled": true}}),
    )
    .await;
    done(&client, "createFlag", json!({"body": {"name": "radio"}})).await;
    let clock: iof_server::api::Clock = Arc::new(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64
    });
    let plugins = iof_server::plugins::Plugins::new(
        server.pool.clone(),
        clock,
        iof_server::plugins::Options::default(),
    );
    plugins.run_due().await;
    // A tool for each of the plugin's actions, under the names it describes, and none under
    // the names they replace.
    let tools: Vec<String> = client
        .list_all_tools()
        .await
        .unwrap()
        .into_iter()
        .map(|tool| tool.name.to_string())
        .filter(|tool| tool.starts_with("rollout-schedules__"))
        .collect();
    let mut tools: Vec<&str> = tools.iter().map(String::as_str).collect();
    tools.sort_unstable();
    assert_eq!(
        tools,
        [
            "rollout-schedules__create",
            "rollout-schedules__edit",
            "rollout-schedules__list",
            "rollout-schedules__pause",
            "rollout-schedules__resume",
            "rollout-schedules__rollout__flag",
            "rollout-schedules__rollout__template",
            "rollout-schedules__schedule-template-create",
            "rollout-schedules__schedule-template-delete",
            "rollout-schedules__schedule-template-edit",
            "rollout-schedules__schedule-template-for",
            "rollout-schedules__schedule-template-list",
            "rollout-schedules__stop",
        ]
    );
    let steps = json!([{"percent": 10, "wait_seconds": 3600}, {"percent": 50, "wait_seconds": 0}]);
    let create = json!({"flag": "radio", "steps": steps, "confirmed_percent": 100});
    let act =
        |action: &'static str, body: Value| json!({"name": name, "action": action, "body": body});
    done(&client, "actPlugin", act("create", create)).await;
    let state = async || {
        let listed = done(&client, "actPlugin", act("list", json!({}))).await;
        listed["schedules"][0].clone()
    };
    assert_eq!(state().await["state"], "running");

    // Each schedule action is a tool of its own too, which edits the schedule and pauses,
    // resumes and lists it (IOF-410, IOF-213).
    let edit = json!({"flag": "radio", "step": 1, "confirmed_percent": 90,
                      "steps": [{"percent": 10, "wait_seconds": 60}, {"percent": 25, "wait_seconds": 0}]});
    let edited = done(&client, "rollout-schedules__edit", edit).await;
    assert_eq!(edited["steps"][1]["percent"], 25, "{edited}");
    assert_eq!(edited["confirmed_percent"], 90, "{edited}");
    let paused = done(
        &client,
        "rollout-schedules__pause",
        json!({"flag": "radio"}),
    )
    .await;
    assert_eq!(paused["state"], "paused", "{paused}");
    let resumed = done(
        &client,
        "rollout-schedules__resume",
        json!({"flag": "radio"}),
    )
    .await;
    assert_eq!(resumed["state"], "running", "{resumed}");
    let listed = done(&client, "rollout-schedules__list", json!({})).await;
    assert_eq!(
        listed["schedules"][0]["steps"][1]["percent"], 25,
        "{listed}"
    );

    done(
        &client,
        "setAllDevices",
        json!({"name": "radio", "body": {"value": "off"}}),
    )
    .await;
    plugins.run_due().await;

    let paused = state().await;
    assert_eq!(paused["state"], "paused", "{paused}");
    assert!(
        paused["reason"]
            .as_str()
            .unwrap()
            .contains("root changed the flag"),
        "{paused}"
    );
}

/// The lookup plugin's `try` and `changed` are tools, which only a project admin may call
/// (IOF-345, IOF-347).
#[tokio::test]
async fn the_lookup_plugins_actions_are_tools_a_project_admin_alone_may_call() {
    let service = wiremock::MockServer::start().await;
    wiremock::Mock::given(wiremock::matchers::method("POST"))
        .respond_with(
            wiremock::ResponseTemplate::new(200)
                .set_body_json(json!({"fields": {"channel": "beta", "tier": "vip"}})),
        )
        .mount(&service)
        .await;
    let server = Server::start().await;
    let mut connection = test_database::connection(&server.pool).await;
    let (_, root) = keys::create_system_admin(&mut connection, "root", "test", 0)
        .await
        .unwrap();
    drop(connection);
    let client = server.connect(&root, None).await;
    let component = base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        support::component("lookup"),
    );
    let installed = json!({
        "name": "lookup", "component": component,
        "memory_bytes": 33_554_432, "call_timeout_ms": 10_000,
    });
    done(&client, "installPlugin", json!({"body": installed})).await;
    let grant = json!({
        "projects": ["default"], "role": "viewer", "clock": true, "storage_bytes": 1_048_576,
        "hosts": [service.address().to_string()],
        "field_source": {"timeout_ms": 5000, "max_concurrent": 2},
    });
    done(
        &client,
        "setPluginGrant",
        json!({"name": "lookup", "body": grant}),
    )
    .await;
    let settings = json!({
        "url": format!("{}/devices", service.uri()), "secret": "s3cret", "timeout_ms": "2000",
        "refresh_seconds": "3600", "retry_seconds": "60", "allow_http": "true",
    });
    done(
        &client,
        "setPluginSettings",
        json!({"name": "lookup", "body": {"settings": settings}}),
    )
    .await;
    done(
        &client,
        "setPluginEnabled",
        json!({"name": "lookup", "body": {"enabled": true}}),
    )
    .await;
    let field = json!({"on": "device", "name": "channel", "plugin": true, "must_be_known": false});
    done(&client, "createField", json!({"body": field})).await;
    server
        .sql("INSERT INTO devices (id, first_check_in, last_check_in) VALUES ('d1', 0, 0)")
        .await;
    let plugins = Plugins::new(
        server.pool.clone(),
        Arc::new(api::system_time),
        Options::default(),
    );
    plugins.run_due().await;
    let mut tools: Vec<String> = client
        .list_all_tools()
        .await
        .unwrap()
        .into_iter()
        .map(|tool| tool.name.to_string())
        .filter(|tool| tool.starts_with("lookup__"))
        .collect();
    tools.sort_unstable();
    assert_eq!(tools, ["lookup__changed", "lookup__try"]);

    let admin = server.connect(&server.admin, None).await;
    assert_eq!(
        done(&admin, "lookup__try", json!({"device": "d1"})).await,
        json!({"device": "d1", "status": 200, "takes": {"channel": "beta"}, "ignored": ["tier"]})
    );
    assert_eq!(
        done(&admin, "lookup__changed", json!({"devices": ["d1"]})).await,
        json!({"all": false, "devices": ["d1"]})
    );
    assert_eq!(
        done(&admin, "lookup__changed", json!({"all": true})).await,
        json!({"all": true, "devices": []})
    );
    let neither = refused(&admin, "lookup__changed", json!({})).await;
    assert_eq!(neither["status"], 400, "{neither}");
    for (name, role, called) in [
        ("eve", Role::Viewer, "a viewer"),
        ("bea", Role::Editor, "an editor"),
    ] {
        let key = server.key(name, role).await;
        let client = server.connect(&key, None).await;
        for (tool, arguments) in [
            ("lookup__try", json!({"device": "d1"})),
            ("lookup__changed", json!({"all": true})),
        ] {
            let refusal = refused(&client, tool, arguments).await;
            assert_eq!(refusal["status"], 403, "{tool}: {refusal}");
            assert_eq!(
                refusal["error"],
                format!(
                    "this needs the permission groups.manage, and the key \"{name}\" is {called}"
                ),
                "{tool}"
            );
        }
    }
    // Only the project admin's try asked the service.
    assert_eq!(service.received_requests().await.unwrap().len(), 1);
}

/// IoF's guides and the project's plugins' guides are resources, read through the API, with
/// each link to another guide as its URI (IOF-398).
#[tokio::test]
async fn the_guides_are_resources_and_a_plugins_is_gone_once_it_is_removed() {
    use rmcp::model::{ReadResourceRequestParams, ResourceContents};

    let server = Server::start().await;
    let mut connection = test_database::connection(&server.pool).await;
    let (_, root) = keys::create_system_admin(&mut connection, "root", "test", 0)
        .await
        .unwrap();
    drop(connection);
    let installer = server.connect(&root, None).await;
    let probe = json!({
        "name": "probe",
        "memory_bytes": 33_554_432,
        "call_timeout_ms": 60_000,
        "component": base64::Engine::encode(
            &base64::engine::general_purpose::STANDARD,
            support::component("probe"),
        ),
    });
    done(&installer, "installPlugin", json!({"body": probe})).await;
    let grant = json!({"name": "probe", "body": {"projects": ["default"]}});
    done(&installer, "setPluginGrant", grant).await;

    let client = server.connect(&server.admin, None).await;
    let uris = async || -> Vec<String> {
        let listed = client.list_resources(None).await.unwrap();
        listed
            .resources
            .into_iter()
            .map(|resource| resource.uri)
            .collect()
    };
    let listed = uris().await;
    assert_eq!(listed.len(), iof_guides::all().len() + 1, "{listed:?}");
    assert!(listed.contains(&"iof://guides/zephyr".to_owned()));
    assert!(listed.contains(&"iof://plugin-guides/probe".to_owned()));

    // IoF's guides come group by group, each marked with its group; the plugin's has none.
    let resources = client.list_resources(None).await.unwrap().resources;
    let ours: Vec<_> = resources
        .iter()
        .filter(|resource| resource.uri.starts_with("iof://guides/"))
        .collect();
    assert_eq!(ours.len(), iof_guides::all().len());
    let mut groups: Vec<&str> = Vec::new();
    for (resource, guide) in ours.iter().zip(iof_guides::all()) {
        assert_eq!(resource.uri, format!("iof://guides/{}", guide.name));
        let group = guide.group().name();
        let meta = resource.meta.as_ref().expect("a guide's metadata");
        assert_eq!(meta.0["group"], group, "{}", resource.uri);
        let description = resource.description.as_deref().unwrap_or_default();
        assert!(
            description.starts_with(&format!("{group}: ")),
            "{description}"
        );
        if groups.last() != Some(&group) {
            groups.push(group);
        }
    }
    assert_eq!(
        groups,
        [
            "Learn IoF",
            "Operate a fleet",
            "Run the server",
            "Add to firmware",
            "Connect devices",
            "Extend IoF",
            "Migrate",
        ]
    );
    let theirs = resources
        .iter()
        .find(|resource| resource.uri == "iof://plugin-guides/probe")
        .unwrap();
    assert!(
        theirs
            .description
            .as_deref()
            .unwrap()
            .starts_with("The probe plugin's guide."),
        "{theirs:?}"
    );
    assert!(theirs.meta.is_none(), "{theirs:?}");
    let missing = client
        .read_resource(ReadResourceRequestParams::new(
            "iof://guides/hardware-tests",
        ))
        .await;
    assert!(missing.is_err(), "{missing:?}");

    let read = async |uri: &str| -> String {
        let read = client
            .read_resource(ReadResourceRequestParams::new(uri))
            .await
            .unwrap();
        match &read.contents[0] {
            ResourceContents::TextResourceContents { text, .. } => text.clone(),
            other => panic!("{other:?}"),
        }
    };
    for guide in iof_guides::all() {
        let text = read(&format!("iof://guides/{}", guide.name)).await;
        assert!(
            text.starts_with(guide.source.lines().next().unwrap()),
            "{}",
            guide.name
        );
    }
    assert!(
        read("iof://guides/esp-idf")
            .await
            .contains("](iof://guides/firmware)")
    );
    let guide = read("iof://plugin-guides/probe").await;
    assert!(guide.contains("quasarbloom"), "{guide}");
    assert!(
        guide.contains("](iof://guides/plugins#write-your-own)"),
        "{guide}"
    );
    let found = done(&client, "listGuides", json!({"q": "quasarbloom"})).await;
    assert_eq!(found["guides"][0]["name"], "probe", "{found}");

    done(&installer, "deletePlugin", json!({"name": "probe"})).await;
    assert!(
        !uris()
            .await
            .contains(&"iof://plugin-guides/probe".to_owned())
    );
    let gone = client
        .read_resource(ReadResourceRequestParams::new("iof://plugin-guides/probe"))
        .await;
    assert!(gone.is_err());
}

/// Each action of a plugin on in the project is a tool of its own, made from what the
/// plugin describes, with no code for that plugin in the MCP server (IOF-393).
#[tokio::test]
async fn each_action_of_a_plugin_on_in_the_project_is_a_tool_with_its_input() {
    let server = Server::start().await;
    let mut connection = test_database::connection(&server.pool).await;
    let (_, root) = keys::create_system_admin(&mut connection, "root", "test", 0)
        .await
        .unwrap();
    drop(connection);
    let client = server.connect(&root, None).await;
    let component = base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        support::component("probe"),
    );
    let installed = json!({"name": "watch", "component": component,
                           "memory_bytes": 33_554_432, "call_timeout_ms": 60_000});
    done(&client, "installPlugin", json!({"body": installed})).await;
    let grant = json!({"projects": ["default"], "role": "project_admin"});
    done(
        &client,
        "setPluginGrant",
        json!({"name": "watch", "body": grant}),
    )
    .await;
    done(
        &client,
        "setPluginEnabled",
        json!({"name": "watch", "body": {"enabled": true}}),
    )
    .await;
    done(&client, "createFlag", json!({"body": {"name": "radio"}})).await;
    let operator = server.key("oli", Role::ProjectAdmin).await;
    let client = server.connect(&operator, None).await;

    let tools = client.list_all_tools().await.unwrap();
    let tune = tools
        .iter()
        .find(|tool| tool.name == "watch__tune")
        .unwrap();
    let input = Value::Object((*tune.input_schema).clone());
    assert_eq!(input["required"], json!(["flag", "count"]));
    assert_eq!(input["properties"]["other"]["format"], "iof-flag");
    // `place` takes what `places` lists, as an enum, and no other property changes.
    assert_eq!(
        input["properties"]["place"],
        json!({"type": "string", "title": "Place", "enum": ["everywhere"],
               "description": "One of: everywhere (Everywhere)"})
    );
    assert_eq!(
        input["properties"]["speed"],
        json!({"type": "string", "title": "Speed", "enum": ["slow", "fast"], "default": "slow"})
    );
    let look = tools
        .iter()
        .find(|tool| tool.name == "watch__look")
        .unwrap();
    assert_eq!(
        look.annotations.as_ref().unwrap().read_only_hint,
        Some(true)
    );

    let answer = done(
        &client,
        "watch__tune",
        json!({"flag": "radio", "count": 2, "speed": "fast", "steps": [{"percent": 5}]}),
    )
    .await;
    assert_eq!(answer["by"], "oli");
    assert_eq!(answer["body"]["speed"], "fast");
    // The server holds the arguments to the action's input.
    let said = refused(&client, "watch__tune", json!({"flag": "radio"})).await;
    assert_eq!(said["status"], 400);
    assert!(
        said["error"]
            .as_str()
            .unwrap()
            .contains("\"count\" is required")
    );
}

/// IOF-401: the tool sets a field's choices, and a value outside them is refused through the
/// tool as the API refuses it.
#[tokio::test]
async fn a_tool_sets_a_fields_choices_and_a_value_outside_them_is_refused() {
    let server = Server::start().await;
    let client = server.connect(&server.admin, None).await;
    done(
        &client,
        "createField",
        json!({"body": {"on": "flag", "name": "state"}}),
    )
    .await;
    let choices = json!({"on": "flag", "name": "state", "body": {"choices": ["open", "done"]}});
    done(&client, "editField", choices).await;
    assert_eq!(
        done(&client, "listFields", json!({})).await["choices"],
        json!({"flag": {"state": ["open", "done"]}})
    );
    done(&client, "createFlag", json!({"body": {"name": "radio"}})).await;

    let value = json!({"name": "radio", "body": {"fields": {"state": "later"}}});
    let refusal = refused(&client, "setFlagFields", value).await;
    assert_eq!(refusal["status"], 400);
    assert_eq!(
        refusal["error"],
        "\"later\" is not one of the choices of the field \"state\": \"open\", \"done\""
    );
}

/// IOF-403: each attachment a plugin on in the project declares is a tool for a flag and one
/// for a flag template, with the attachment's schema as its value, and the plugin's refusal
/// comes back through the tool as the API gives it.
#[tokio::test]
async fn an_attachment_is_set_through_its_tool_and_a_refused_value_says_why() {
    let server = Server::start().await;
    let mut connection = test_database::connection(&server.pool).await;
    let (_, root) = keys::create_system_admin(&mut connection, "root", "test", 0)
        .await
        .unwrap();
    drop(connection);
    let client = server.connect(&root, None).await;
    let component = base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        support::component("probe"),
    );
    let installed = json!({"name": "watch", "component": component,
                           "memory_bytes": 33_554_432, "call_timeout_ms": 60_000});
    done(&client, "installPlugin", json!({"body": installed})).await;
    let grant = json!({"projects": ["default"], "role": "project_admin"});
    let granted = json!({"name": "watch", "body": grant});
    done(&client, "setPluginGrant", granted).await;
    let enabled = json!({"name": "watch", "body": {"enabled": true}});
    done(&client, "setPluginEnabled", enabled).await;
    done(&client, "createFlag", json!({"body": {"name": "radio"}})).await;
    let client = server.connect(&server.admin, None).await;

    let tools = client.list_all_tools().await.unwrap();
    let tool = |name: &str| {
        tools
            .iter()
            .find(|tool| tool.name == name)
            .map(|tool| Value::Object((*tool.input_schema).clone()))
            .unwrap()
    };
    let input = tool("watch__note__flag");
    assert_eq!(input["required"], json!(["flag", "value"]));
    assert_eq!(input["properties"]["flag"]["format"], "iof-flag");
    assert_eq!(input["properties"]["value"]["required"], json!(["text"]));
    assert_eq!(
        input["properties"]["value"]["properties"]["place"]["enum"],
        json!(["everywhere"])
    );
    assert_eq!(
        tool("watch__note__template")["required"],
        json!(["template", "value"])
    );

    let note = json!({"text": "hello", "place": "everywhere"});
    done(
        &client,
        "watch__note__flag",
        json!({"flag": "radio", "value": note}),
    )
    .await;
    assert_eq!(
        done(&client, "showFlag", json!({"name": "radio"})).await["attachments"][0]["value"],
        note
    );

    let refusal = refused(
        &client,
        "watch__note__flag",
        json!({"flag": "radio", "value": {"text": "refuse"}}),
    )
    .await;
    assert_eq!(refusal["status"], 400);
    assert_eq!(
        refusal["error"],
        "the plugin \"watch\" refuses the attachment \"note\": the probe refuses the note of radio"
    );
}
