//! The tools made from an OpenAPI document, listed and called by an MCP client over an
//! in-memory stream. The API behind them is a stand-in that records each call; the real
//! one is in the tests of `iof-server` and `iof`.

use std::sync::{Arc, Mutex};

use rmcp::model::{CallToolRequestParams, CallToolResult, Tool};
use rmcp::service::{RoleClient, RunningService, ServiceExt};
use serde_json::{Value, json};

use iof_mcp::{Answer, Backend, Call, Request, Server};

/// An API that records each call and answers what the test gave it.
#[derive(Clone)]
struct Fake {
    calls: Arc<Mutex<Vec<Call>>>,
    answer: Result<Answer, String>,
}

impl Backend for Fake {
    async fn call(&self, call: Call, _: &Request) -> Result<Answer, String> {
        self.calls.lock().unwrap().push(call);
        self.answer.clone()
    }
}

fn document() -> Value {
    json!({
        "openapi": "3.1.0",
        "paths": {
            "/v1/flags": {
                "get": {
                    "operationId": "listFlags",
                    "summary": "Every flag",
                    "description": "With its settings.",
                    "parameters": [{"$ref": "#/components/parameters/Project"}]
                },
                "post": {
                    "operationId": "createFlag",
                    "summary": "Create a flag",
                    "requestBody": {"required": true, "content": {"application/json": {
                        "schema": {"$ref": "#/components/schemas/NewFlag"}
                    }}}
                }
            },
            "/v1/keys/{id}/owners/{kind}": {
                "parameters": [
                    {"name": "id", "in": "path", "required": true, "schema": {"type": "integer"}}
                ],
                "delete": {
                    "operationId": "removeOwner",
                    "parameters": [
                        {"name": "kind", "in": "path", "required": true,
                         "description": "What the owner is", "schema": {"type": "string"}},
                        {"name": "limit", "in": "query", "schema": {"type": "integer"}},
                        {"name": "where", "in": "query",
                         "schema": {"type": "array", "items": {"type": "string"}}},
                        {"name": "session", "in": "cookie", "schema": {"type": "string"}}
                    ]
                }
            }
        },
        "components": {
            "parameters": {
                "Project": {"name": "IoF-Project", "in": "header",
                            "description": "The project", "schema": {"type": "string"}}
            },
            "schemas": {
                "NewFlag": {"type": "object", "properties": {"name": {"$ref": "#/components/schemas/Name"}}},
                "Name": {"type": "string"},
                "Unused": {"type": "string"}
            }
        }
    })
}

async fn client(document: &Value, fake: Fake) -> RunningService<RoleClient, ()> {
    let server = Server::new(document, fake).unwrap();
    let (near, far) = tokio::io::duplex(1 << 20);
    tokio::spawn(async move { server.serve(far).await.unwrap().waiting().await });
    ().serve(near).await.unwrap()
}

fn answering(answer: Result<Answer, String>) -> Fake {
    Fake {
        calls: Arc::default(),
        answer,
    }
}

fn ok(body: Value) -> Fake {
    answering(Ok(Answer {
        status: 200,
        body: Some(body),
    }))
}

async fn tools(document: &Value) -> Vec<Tool> {
    client(document, ok(json!({})))
        .await
        .list_all_tools()
        .await
        .unwrap()
}

async fn call(
    client: &RunningService<RoleClient, ()>,
    name: &'static str,
    arguments: Value,
) -> CallToolResult {
    let Value::Object(arguments) = arguments else {
        panic!("arguments are an object")
    };
    client
        .call_tool(CallToolRequestParams::new(name).with_arguments(arguments))
        .await
        .unwrap()
}

fn text(result: &CallToolResult) -> &str {
    &result.content[0].as_text().unwrap().text
}

#[tokio::test]
async fn each_operation_is_a_tool_with_its_summary_and_schema() {
    let tools = tools(&document()).await;
    let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_ref()).collect();
    assert_eq!(names, ["createFlag", "listFlags", "removeOwner"]);

    assert_eq!(
        tools[1].description.as_deref(),
        Some("Every flag\n\nWith its settings.")
    );
    assert_eq!(
        serde_json::to_value(&tools[1].input_schema).unwrap(),
        json!({
            "type": "object",
            "properties": {"project": {"type": "string", "description": "The project"}},
            "additionalProperties": false
        })
    );
    assert_eq!(
        serde_json::to_value(&tools[0].input_schema).unwrap(),
        json!({
            "type": "object",
            "properties": {"body": {"$ref": "#/$defs/NewFlag"}},
            "required": ["body"],
            "additionalProperties": false,
            "$defs": {
                "NewFlag": {"type": "object", "properties": {"name": {"$ref": "#/$defs/Name"}}},
                "Name": {"type": "string"}
            }
        })
    );
    assert_eq!(
        serde_json::to_value(&tools[2].input_schema).unwrap(),
        json!({
            "type": "object",
            "properties": {
                "id": {"type": "integer"},
                "kind": {"type": "string", "description": "What the owner is"},
                "limit": {"type": "integer"},
                "where": {"type": "array", "items": {"type": "string"}}
            },
            "required": ["id", "kind"],
            "additionalProperties": false
        })
    );
}

#[tokio::test]
async fn only_a_get_is_marked_read_only() {
    let tools = tools(&document()).await;
    let read_only: Vec<Option<bool>> = tools
        .iter()
        .map(|tool| tool.annotations.as_ref().and_then(|a| a.read_only_hint))
        .collect();
    assert_eq!(read_only, [Some(false), Some(true), Some(false)]);
}

#[tokio::test]
async fn a_route_added_to_the_document_is_a_tool_that_calls_it() {
    let mut document = document();
    document["paths"]["/v1/flags/{name}/notes"] = json!({"put": {
        "operationId": "addNote",
        "parameters": [{"name": "name", "in": "path", "required": true, "schema": {"type": "string"}}]
    }});
    let fake = answering(Ok(Answer {
        status: 204,
        body: None,
    }));
    let client = client(&document, fake.clone()).await;
    let listed = client.list_all_tools().await.unwrap();
    assert!(listed.iter().any(|tool| tool.name == "addNote"));

    let result = call(&client, "addNote", json!({"name": "dark mode"})).await;
    assert_ne!(result.is_error, Some(true));
    assert_eq!(text(&result), "Done.");
    assert_eq!(
        *fake.calls.lock().unwrap(),
        [Call {
            method: "PUT".to_owned(),
            path: vec!["flags".into(), "dark mode".into(), "notes".into()],
            query: vec![],
            project: None,
            body: None,
        }]
    );
}

#[tokio::test]
async fn the_arguments_become_the_path_query_project_and_body() {
    let fake = ok(json!({"flags": []}));
    let client = client(&document(), fake.clone()).await;
    let result = call(
        &client,
        "removeOwner",
        json!({"id": 3, "kind": "team", "limit": 5}),
    )
    .await;
    assert_eq!(result.structured_content, Some(json!({"flags": []})));
    call(&client, "listFlags", json!({"project": "sensor"})).await;
    call(&client, "createFlag", json!({"body": {"name": "a"}})).await;
    // Each value of a list is a parameter of its own, and one value needs no list.
    for given in [json!(["a=1", "b=2"]), json!("a=1"), json!([])] {
        let arguments = json!({"id": 3, "kind": "team", "where": given});
        call(&client, "removeOwner", arguments).await;
    }

    let calls = fake.calls.lock().unwrap();
    assert_eq!(calls[0].method, "DELETE");
    assert_eq!(calls[0].path, ["keys", "3", "owners", "team"]);
    assert_eq!(calls[0].query, [("limit".to_owned(), "5".to_owned())]);
    assert_eq!(calls[1].project.as_deref(), Some("sensor"));
    assert_eq!(calls[2].body, Some(json!({"name": "a"})));
    let asked = |line: &str| ("where".to_owned(), line.to_owned());
    assert_eq!(calls[3].query, [asked("a=1"), asked("b=2")]);
    assert_eq!(calls[4].query, [asked("a=1")]);
    assert_eq!(calls[5].query, []);
}

#[tokio::test]
async fn a_refusal_of_the_api_is_a_failed_call_that_says_why() {
    let fake = answering(Ok(Answer {
        status: 403,
        body: Some(json!({"error": "this needs the permission flags.create"})),
    }));
    let client = client(&document(), fake).await;
    let result = call(&client, "createFlag", json!({"body": {}})).await;
    assert_eq!(result.is_error, Some(true));
    assert_eq!(
        result.structured_content,
        Some(json!({"status": 403, "error": "this needs the permission flags.create"}))
    );
}

#[tokio::test]
async fn a_refusal_without_a_reason_says_so() {
    let fake = answering(Ok(Answer {
        status: 502,
        body: None,
    }));
    let client = client(&document(), fake).await;
    let result = call(&client, "listFlags", json!({})).await;
    assert_eq!(
        result.structured_content,
        Some(json!({"status": 502, "error": "no reason given"}))
    );
}

#[tokio::test]
async fn a_call_that_gets_no_answer_is_a_failed_call() {
    let client = client(
        &document(),
        answering(Err("no answer from the server".to_owned())),
    )
    .await;
    let result = call(&client, "listFlags", json!({})).await;
    assert_eq!(result.is_error, Some(true));
    assert_eq!(text(&result), "no answer from the server");
}

#[tokio::test]
async fn wrong_arguments_are_refused_before_any_call() {
    let fake = ok(json!({}));
    let client = client(&document(), fake.clone()).await;
    for (name, arguments, why) in [
        (
            "listFlags",
            json!({"projct": "sensor"}),
            "listFlags takes no argument \"projct\"",
        ),
        (
            "listFlags",
            json!({"body": {}}),
            "listFlags takes no argument \"body\"",
        ),
        (
            "listFlags",
            json!({"project": 3.5}),
            "\"project\" must be a string or an integer",
        ),
        (
            "removeOwner",
            json!({"id": 3}),
            "removeOwner needs the argument \"kind\"",
        ),
        (
            "removeOwner",
            json!({"id": 3, "kind": ""}),
            "\"kind\" must not be empty",
        ),
        (
            "removeOwner",
            json!({"id": 3, "kind": ["a"]}),
            "\"kind\" must be a string or an integer",
        ),
        (
            "removeOwner",
            json!({"id": 3, "kind": "team", "where": [["a=1"]]}),
            "\"where\" must be a list of strings or integers",
        ),
        (
            "createFlag",
            json!({}),
            "createFlag needs the argument \"body\"",
        ),
    ] {
        let result = call(&client, name, arguments).await;
        assert_eq!(result.is_error, Some(true), "{why}");
        assert_eq!(text(&result), why);
    }
    assert!(fake.calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_tool_that_does_not_exist_is_a_protocol_error() {
    let client = client(&document(), ok(json!({}))).await;
    let refused = client
        .call_tool(CallToolRequestParams::new("dropTables"))
        .await
        .unwrap_err();
    assert!(
        refused
            .to_string()
            .contains("no tool is named \"dropTables\""),
        "{refused}"
    );
}

#[test]
fn a_document_that_cannot_make_tools_is_refused() {
    let refusal = |document: Value| Server::new(&document, ok(json!({}))).err().unwrap();
    assert_eq!(refusal(json!({})), "the OpenAPI document has no paths");
    assert_eq!(
        refusal(json!({"paths": {"/v1/a": {"get": {}}}})),
        "GET /v1/a has no operationId"
    );
    assert_eq!(
        refusal(json!({"paths": {
            "/v1/a": {"get": {"operationId": "a"}},
            "/v1/b": {"get": {"operationId": "a"}}
        }})),
        "two operations are named a"
    );
    assert_eq!(
        refusal(json!({"paths": {"/v1/a": {"get": {"operationId": "a",
            "parameters": [{"$ref": "#/components/parameters/Missing"}]}}}})),
        "the OpenAPI document has no #/components/parameters/Missing"
    );
    assert_eq!(
        refusal(
            json!({"paths": {"/v1/a/{body}": {"post": {"operationId": "a",
            "parameters": [{"name": "body", "in": "path", "required": true}],
            "requestBody": {"content": {"application/json": {"schema": {}}}}}}}})
        ),
        "a takes two arguments named \"body\""
    );
}

/// An API that lists two plugin actions and answers a call of one with what it was given.
#[derive(Clone, Default)]
struct Plugins {
    calls: Arc<Mutex<Vec<Call>>>,
}

impl Backend for Plugins {
    async fn call(&self, call: Call, _: &Request) -> Result<Answer, String> {
        self.calls.lock().unwrap().push(call.clone());
        let body = match call.path.as_slice() {
            [listing] if listing == "plugin-actions" => json!({"actions": [
                {"plugin": "watch", "name": "look", "description": "Looks",
                 "needs": "reading", "applies_to": "project", "changes": false,
                 "input": {"type": "object"}, "result": {"type": "object"}},
                {"plugin": "watch", "name": "tune", "description": "Tunes",
                 "needs": "setting_a_flag", "applies_to": "flag", "changes": true,
                 "input": {"type": "object", "required": ["flag"], "properties": {
                     "flag": {"type": "string", "format": "iof-flag"},
                     "count": {"type": "integer", "default": 3},
                     "place": {"type": "string", "description": "Where",
                               "iof-choices": {"action": "places", "list": "places",
                                               "value": "id", "label": "name"}},
                     "kind": {"type": "string", "iof-choices": {"action": "broken",
                              "list": "kinds", "value": "id", "label": "id"}}}},
                 "result": {}},
            ]}),
            [_, _, _, listing] if listing == "places" => {
                json!({"places": [{"id": "beta", "name": "Group beta"}, {"id": "lab"}]})
            }
            [_, _, _, listing] if listing == "broken" => {
                return Ok(Answer {
                    status: 409,
                    body: Some(json!({"error": "the plugin has failed"})),
                });
            }
            _ => json!({"given": call.body}),
        };
        Ok(Answer {
            status: 200,
            body: Some(body),
        })
    }
}

fn listing_actions() -> Value {
    let mut document = document();
    document["paths"]["/v1/plugin-actions"] = json!({"get": {"operationId": "listPluginActions"}});
    document
}

/// Each action of a plugin on in the project is a tool whose input is the action's, with no
/// code for that plugin here (IOF-393).
#[tokio::test]
async fn each_plugin_action_is_a_tool_with_its_input() {
    let backend = Plugins::default();
    let server = Server::new(&listing_actions(), backend.clone()).unwrap();
    let (near, far) = tokio::io::duplex(1 << 20);
    tokio::spawn(async move { server.serve(far).await.unwrap().waiting().await });
    let client = ().serve(near).await.unwrap();

    let tools = client.list_all_tools().await.unwrap();
    let tune = tools
        .iter()
        .find(|tool| tool.name == "watch__tune")
        .unwrap();
    assert_eq!(
        Value::Object((*tune.input_schema).clone())["properties"]["count"],
        json!({"type": "integer", "default": 3})
    );
    assert!(tune.description.as_deref().unwrap().starts_with("Tunes"));
    let look = tools
        .iter()
        .find(|tool| tool.name == "watch__look")
        .unwrap();
    assert_eq!(
        look.annotations.as_ref().unwrap().read_only_hint,
        Some(true)
    );
    assert_eq!(
        tune.annotations.as_ref().unwrap().read_only_hint,
        Some(false)
    );

    // A string's choices are what the plugin's reading action lists, as an enum, and one
    // whose action fails stays plain text; neither carries the keyword (IOF-393).
    let input = Value::Object((*tune.input_schema).clone());
    assert_eq!(
        input["properties"]["place"],
        json!({"type": "string", "enum": ["beta", "lab"],
               "description": "Where. One of: beta (Group beta), lab"})
    );
    assert_eq!(input["properties"]["kind"], json!({"type": "string"}));
    let look = Value::Object((*look.input_schema).clone());
    assert_eq!(look, json!({"type": "object"}));
    let read: Vec<Vec<String>> = backend
        .calls
        .lock()
        .unwrap()
        .iter()
        .filter(|call| call.method == "POST")
        .map(|call| call.path.clone())
        .collect();
    assert_eq!(
        read,
        [
            ["plugins", "watch", "actions", "broken"],
            ["plugins", "watch", "actions", "places"]
        ]
    );

    let result = call(&client, "watch__tune", json!({"flag": "radio", "count": 2})).await;
    assert_eq!(
        result.structured_content,
        Some(json!({"given": {"flag": "radio", "count": 2}}))
    );
    let made = backend.calls.lock().unwrap().last().cloned().unwrap();
    assert_eq!(made.method, "POST");
    assert_eq!(made.path, ["plugins", "watch", "actions", "tune"]);
}

/// A server whose API does not list plugins' actions offers its operations alone.
#[tokio::test]
async fn an_api_that_lists_no_actions_offers_no_action_tools() {
    let backend = Plugins::default();
    let server = Server::new(&document(), backend.clone()).unwrap();
    let (near, far) = tokio::io::duplex(1 << 20);
    tokio::spawn(async move { server.serve(far).await.unwrap().waiting().await });
    let client = ().serve(near).await.unwrap();

    let tools = client.list_all_tools().await.unwrap();
    assert!(tools.iter().all(|tool| !tool.name.contains("__")));
    assert!(backend.calls.lock().unwrap().is_empty());
}
